//! Backend implementations that connect a running app to the inspect server.
//!
//! Two hosts share one core over `UiTree` and the frame services:
//!
//! - [`HeadlessInspect`] drives a `rui_test::HeadlessApp` directly, so tests
//!   use the inspect tools without network. Input runs through the same
//!   pointer and key events `rui-test` dispatches, and frames are pumped
//!   through the headless app itself.
//! - [`WindowInspect`] is started by `rui::app::App` when `RUI_INSPECT` is
//!   set; it polls the server on the UI thread and pumps frames through
//!   `FrameServices`, mirroring the headless pump.
//!
//! Reads (tree, query, wait_for, state) and the class-patch construction are
//! shared functions over the tree and its accessibility map, so both hosts
//! answer with the same semantics.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once, Weak};
use std::task::Waker;
use std::time::{Duration, Instant};

use rui_core::FrameServices;
use rui_core::access::{AccessNode, AccessUpdate};
use rui_core::events::{
    InputEvent, Key, KeyEvent, KeyState, Modifiers, PointerEvent, PointerPhase, ScrollEvent,
};
use rui_core::geom::{Point, Rect as CoreRect, Size};
use rui_core::hot_patch::{HotLocation, HotPatch};
use rui_core::reactive::run_ready_tasks;
use rui_core::scene::{Image, Scene};
use rui_core::traits::Renderer;
use rui_core::tree::{DirtyFlags, Node, NodeId, NodeKind, UiTree};
use rui_layout::TaffyLayoutEngine;
use rui_render::{WgpuRenderer, image_to_png};
use rui_test::{Command, CommandResult, HeadlessApp, parse_key_name, role_name};
use rui_text::ParleyTextSystem;

use rui_inspect::{
    BackendError, Element, InspectBackend, InspectConfig, InspectError, InspectServer, LogBuffer,
    LogKind, LogLocation, LogsPage, LogsRequest, ModifierState, Query, Rect, Screenshot,
    ScreenshotRequest, SetClassRequest, SetClassResult, SignalValue, SourceLocation, StateRequest,
    StateSnapshot, Target, TreeNode, TreeRequest, WaitForOutcome, generate_token,
};

use crate::inspect::{RUI8800_NO_SOURCE_LOCATION, RUI8801_CLASS_PATCH_REJECTED};
use crate::style::{Theme, parse_class};

/// Number of log entries the window wiring retains for the `logs` tool.
const LOG_CAPACITY: usize = 256;

/// Converts a core rectangle into the serializable inspect rectangle.
fn inspect_rect(rect: CoreRect) -> Rect {
    Rect::new(
        rect.origin.x,
        rect.origin.y,
        rect.size.width,
        rect.size.height,
    )
}

/// Converts an inspect rectangle into a core rectangle.
fn core_rect(rect: Rect) -> CoreRect {
    CoreRect::new(rect.x, rect.y, rect.width, rect.height)
}

/// Converts inspect modifier flags into core modifiers.
fn modifiers_from_inspect(state: ModifierState) -> Modifiers {
    Modifiers {
        shift: state.shift,
        control: state.control,
        alt: state.alt,
        meta: state.meta,
        caps_lock: state.caps_lock,
    }
}

/// Returns whether an element satisfies every filter of the query.
fn matches_query(query: &Query, element: &Element) -> bool {
    query
        .role
        .as_deref()
        .is_none_or(|role| element.role == role)
        && query
            .name
            .as_deref()
            .is_none_or(|name| element.name.as_deref() == Some(name))
        && query
            .text
            .as_deref()
            .is_none_or(|text| element.text.as_deref() == Some(text))
        && query
            .test_id
            .as_deref()
            .is_none_or(|test_id| element.test_id.as_deref() == Some(test_id))
}

/// Collects every visible element in document order.
///
/// This mirrors the walk `rui_test::HeadlessApp` uses for its own queries:
/// tree roots and their children, with the accessibility map of the last
/// frame as the source of roles, names, bounds, and states. Nodes without an
/// accessibility entry are hidden and skipped, but their children are still
/// visited. Overlay layers (dialogs, menus, tooltips, toasts) live under
/// their own root and are visited like any other content; hidden layers are
/// absent from the access map already.
fn collect_elements(tree: &UiTree, access: &BTreeMap<NodeId, AccessNode>) -> Vec<Element> {
    let mut out = Vec::new();
    for root in tree.roots() {
        collect_into(tree, access, *root, &mut out);
    }
    if let Some(overlay) = tree.overlay_root() {
        collect_into(tree, access, overlay, &mut out);
    }
    out
}

fn collect_into(
    tree: &UiTree,
    access: &BTreeMap<NodeId, AccessNode>,
    id: NodeId,
    out: &mut Vec<Element>,
) {
    if let Some(node_access) = access.get(&id) {
        let text = match tree.node(id).map(Node::kind) {
            Some(NodeKind::Text { content }) => Some(content.get()),
            _ => None,
        };
        out.push(Element {
            id: id.0,
            role: role_name(node_access.role).to_string(),
            name: node_access.label.clone(),
            text,
            value: node_access.value.clone(),
            text_selection: node_access
                .editor_selection
                .map(|selection| (selection.anchor, selection.focus)),
            test_id: node_access.test_id.clone(),
            bounds: inspect_rect(node_access.bounds),
            focused: node_access.focused,
            disabled: node_access.disabled,
        });
    }
    if let Some(node) = tree.node(id) {
        for child in node.children() {
            collect_into(tree, access, *child, out);
        }
    }
}

/// Returns every visible element matching the query in document order.
fn query_elements(
    tree: &UiTree,
    access: &BTreeMap<NodeId, AccessNode>,
    query: &Query,
) -> Vec<Element> {
    collect_elements(tree, access)
        .into_iter()
        .filter(|element| matches_query(query, element))
        .collect()
}

/// Resolves a query to exactly one element or fails with a clear message.
fn resolve_unique(
    tree: &UiTree,
    access: &BTreeMap<NodeId, AccessNode>,
    query: &Query,
) -> Result<Element, BackendError> {
    let matches = query_elements(tree, access, query);
    match matches.len() {
        1 => Ok(matches.into_iter().next().expect("length checked")),
        0 => Err(BackendError::new(format!("no element matches {query}"))),
        count => Err(BackendError::new(format!(
            "{count} elements match {query}; narrow the query"
        ))),
    }
}

/// Resolves a pointer target to a point in window logical pixels.
fn resolve_target(
    tree: &UiTree,
    access: &BTreeMap<NodeId, AccessNode>,
    target: &Target,
) -> Result<Point, BackendError> {
    match target {
        Target::Query { query } => {
            let element = resolve_unique(tree, access, query)?;
            let bounds = element.bounds;
            Ok(Point::new(
                bounds.x + bounds.width / 2.0,
                bounds.y + bounds.height / 2.0,
            ))
        }
        Target::Point { x, y } => {
            if !x.is_finite() || !y.is_finite() {
                return Err(BackendError::new(format!(
                    "point must be finite, got ({x}, {y})"
                )));
            }
            Ok(Point::new(*x, *y))
        }
    }
}

/// Builds one semantic tree node with classes, layout, and source location.
///
/// Nodes without an accessibility entry are marked hidden and fall back to
/// the plain node data. `max_depth` limits nesting: the root is depth 0 and
/// children are included while their depth is below the limit.
fn build_tree_node(
    tree: &UiTree,
    access: &BTreeMap<NodeId, AccessNode>,
    id: NodeId,
    depth: u32,
    max_depth: Option<u32>,
) -> TreeNode {
    let node = tree.node(id);
    let node_access = access.get(&id);
    let (role, name, value, test_id, bounds, focused, disabled) = match node_access {
        Some(node_access) => (
            role_name(node_access.role).to_string(),
            node_access.label.clone(),
            node_access.value.clone(),
            node_access.test_id.clone(),
            inspect_rect(node_access.bounds),
            node_access.focused,
            node_access.disabled,
        ),
        None => (
            node.and_then(Node::role)
                .map(role_name)
                .unwrap_or("generic")
                .to_string(),
            node.and_then(Node::label),
            None,
            node.and_then(Node::test_id).map(str::to_string),
            node.map(|node| inspect_rect(tree.visual_bounds(id).unwrap_or(node.bounds())))
                .unwrap_or_default(),
            false,
            false,
        ),
    };
    let text = node.and_then(|node| match node.kind() {
        NodeKind::Text { content } => Some(content.get()),
        _ => None,
    });
    let classes = node
        .map(|node| {
            node.classes()
                .iter()
                .map(|class| class.source().to_string())
                .collect()
        })
        .unwrap_or_default();
    let source = node
        .and_then(Node::source_location)
        .map(|location| SourceLocation {
            file: location.file.to_string(),
            line: location.line,
            column: Some(location.column),
        });
    let children = if max_depth.is_some_and(|max| depth >= max) {
        Vec::new()
    } else {
        node.map(|node| {
            node.children()
                .iter()
                .map(|child| build_tree_node(tree, access, *child, depth + 1, max_depth))
                .collect()
        })
        .unwrap_or_default()
    };
    TreeNode {
        id: id.0,
        role,
        name,
        text,
        value,
        test_id,
        classes,
        bounds,
        focused,
        disabled,
        hidden: node_access.is_none(),
        source,
        children,
    }
}

/// Builds the semantic tree for the `tree` tool.
///
/// Without an overlay layer the document root is returned directly. When a
/// portal mounted an overlay layer, both roots sit under a synthetic wrapper
/// node (id 0, role `window`; real node ids start at 1), so dialogs, menus,
/// and tooltips appear in the tree like any other content. The document roots
/// keep depth 0 for `max_depth`; the wrapper itself is not counted.
fn build_tree(
    tree: &UiTree,
    access: &BTreeMap<NodeId, AccessNode>,
    request: &TreeRequest,
) -> Result<TreeNode, BackendError> {
    let root = tree
        .root()
        .ok_or_else(|| BackendError::new("the app has no mounted root"))?;
    let main = build_tree_node(tree, access, root, 0, request.max_depth);
    let Some(overlay) = tree.overlay_root() else {
        return Ok(main);
    };
    let layer = build_tree_node(tree, access, overlay, 0, request.max_depth);
    Ok(TreeNode {
        id: 0,
        role: String::from("window"),
        name: None,
        text: None,
        value: None,
        test_id: None,
        classes: Vec::new(),
        bounds: main.bounds,
        focused: false,
        disabled: false,
        hidden: false,
        source: None,
        children: vec![main, layer],
    })
}

/// Reads the signals the reactive core exposes for the `state` tool.
///
/// The core enumerates the signals owned directly by the tree owner (created
/// while the root view mounts). Signals owned by component child owners or
/// created before the mount are not enumerable through the public core API
/// yet; they do not appear in the snapshot.
fn state_snapshot(tree: &UiTree, request: &StateRequest) -> StateSnapshot {
    let mut signals = Vec::new();
    for info in tree.owner().signals() {
        let path = info.name.unwrap_or_else(|| format!("#{}", info.id));
        if let Some(filter) = &request.path
            && !path.starts_with(filter.as_str())
        {
            continue;
        }
        let debug = info.debug_value.unwrap_or_default();
        signals.push(SignalValue::from_debug(path, &debug));
    }
    StateSnapshot { signals }
}

/// Builds the hot patches that replace the class list of `node`.
///
/// Class changes run through the hot-reload override mechanism, which
/// addresses nodes by their compiled source location. The first class binding
/// is replaced with the new text and any further bindings are removed, so the
/// result is the complete replacement list the tool promises. An empty class
/// string removes every binding. Style parser diagnostics are pushed into the
/// log buffer as style warnings before the error is returned.
fn class_patches(
    node: &Node,
    class: &str,
    logs: &LogBuffer,
) -> Result<Vec<HotPatch>, BackendError> {
    let location = node.source_location().ok_or_else(|| {
        BackendError::with_code(
            RUI8800_NO_SOURCE_LOCATION,
            format!(
                "set_class target #{} has no source location; build the view with view! \
                 or set .source_location(...) so the class patch can address the node",
                node.id().0
            ),
        )
    })?;
    let target = HotLocation::from_source(location);
    let classes = node.classes();
    if class.trim().is_empty() {
        return Ok(classes
            .iter()
            .map(|class| HotPatch::Class {
                target: target.clone(),
                old: Some(class.source().to_string()),
                new: None,
            })
            .collect());
    }
    if let Err(diagnostics) = parse_class(class, &Theme::default()) {
        for diagnostic in &diagnostics {
            logs.push(LogKind::StyleWarning, diagnostic.to_string());
        }
        let summary = diagnostics
            .iter()
            .map(|diagnostic| diagnostic.to_string())
            .collect::<Vec<_>>()
            .join("; ");
        return Err(BackendError::with_code(
            RUI8801_CLASS_PATCH_REJECTED,
            format!("class `{class}` does not parse: {summary}"),
        ));
    }
    let mut patches = Vec::new();
    match classes.split_first() {
        Some((first, rest)) => {
            patches.push(HotPatch::Class {
                target: target.clone(),
                old: Some(first.source().to_string()),
                new: Some(class.to_string()),
            });
            for other in rest {
                patches.push(HotPatch::Class {
                    target: target.clone(),
                    old: Some(other.source().to_string()),
                    new: None,
                });
            }
        }
        None => patches.push(HotPatch::Class {
            target,
            old: None,
            new: Some(class.to_string()),
        }),
    }
    Ok(patches)
}

/// Applies the patches and turns a rejected report into a backend error.
fn apply_class_patches(tree: &mut UiTree, patches: Vec<HotPatch>) -> Result<(), BackendError> {
    let report = tree.apply_hot_patches(patches);
    if report.is_complete() {
        return Ok(());
    }
    Err(BackendError::with_code(
        RUI8801_CLASS_PATCH_REJECTED,
        format!("class patch was not applied: {report:?}"),
    ))
}

fn dispatch_pointer(tree: &mut UiTree, phase: PointerPhase, point: Point, now: Instant) {
    let event = InputEvent::Pointer(PointerEvent::new(phase, point));
    tree.handle_event_at(event, now);
}

/// Dispatches a full click (move, down, up) at the point.
fn dispatch_click(tree: &mut UiTree, point: Point, now: Instant) {
    dispatch_pointer(tree, PointerPhase::Move, point, now);
    dispatch_pointer(tree, PointerPhase::Down, point, now);
    dispatch_pointer(tree, PointerPhase::Up, point, now);
}

fn dispatch_key_event(
    tree: &mut UiTree,
    key: Key,
    text: Option<String>,
    modifiers: Modifiers,
    state: KeyState,
    now: Instant,
) {
    let event = KeyEvent {
        physical_key: key.clone(),
        key_without_modifiers: key.clone(),
        key,
        state,
        modifiers,
        text,
        repeat: false,
        is_composing: false,
    };
    tree.handle_event_at(InputEvent::Key(event), now);
}

/// Types text as a sequence of character key events, like `rui-test` does.
fn dispatch_text(tree: &mut UiTree, text: &str, now: Instant) {
    for ch in text.chars() {
        let character = ch.to_string();
        dispatch_key_event(
            tree,
            Key::Character(character.clone()),
            Some(character.clone()),
            Modifiers::NONE,
            KeyState::Pressed,
            now,
        );
        dispatch_key_event(
            tree,
            Key::Character(character),
            None,
            Modifiers::NONE,
            KeyState::Released,
            now,
        );
    }
}

/// Presses and releases one named key with held modifiers.
fn dispatch_named_key(
    tree: &mut UiTree,
    name: &str,
    modifiers: ModifierState,
    now: Instant,
) -> Result<(), BackendError> {
    let (key, text) = parse_key_name(name).map_err(BackendError::new)?;
    let modifiers = modifiers_from_inspect(modifiers);
    dispatch_key_event(tree, key.clone(), text, modifiers, KeyState::Pressed, now);
    dispatch_key_event(tree, key, None, modifiers, KeyState::Released, now);
    Ok(())
}

fn dispatch_scroll(
    tree: &mut UiTree,
    point: Point,
    dx: f32,
    dy: f32,
    now: Instant,
) -> Result<(), BackendError> {
    if !dx.is_finite() || !dy.is_finite() {
        return Err(BackendError::new(format!(
            "scroll delta must be finite, got ({dx}, {dy})"
        )));
    }
    let event = ScrollEvent::new(point, Point::new(dx, dy));
    tree.handle_event_at(InputEvent::Scroll(event), now);
    Ok(())
}

/// Presses at `from`, moves to `to` in `steps` moves, and releases.
fn dispatch_drag(tree: &mut UiTree, from: Point, to: Point, steps: u32, now: Instant) {
    dispatch_pointer(tree, PointerPhase::Move, from, now);
    dispatch_pointer(tree, PointerPhase::Down, from, now);
    let steps = steps.max(1);
    for step in 1..=steps {
        let t = step as f32 / steps as f32;
        let point = Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
        dispatch_pointer(tree, PointerPhase::Move, point, now);
    }
    dispatch_pointer(tree, PointerPhase::Up, to, now);
}

/// Crops a captured image to an element rectangle in logical pixels.
fn crop_image(image: &Image, rect: CoreRect, scale: f32) -> Result<Image, BackendError> {
    let left = (rect.origin.x * scale).floor().max(0.0) as u32;
    let top = (rect.origin.y * scale).floor().max(0.0) as u32;
    let right = ((rect.origin.x + rect.size.width) * scale)
        .ceil()
        .min(image.width as f32) as u32;
    let bottom = ((rect.origin.y + rect.size.height) * scale)
        .ceil()
        .min(image.height as f32) as u32;
    if right <= left || bottom <= top {
        return Err(BackendError::new(format!(
            "element bounds {rect:?} are empty at scale {scale}"
        )));
    }
    let width = right - left;
    let height = bottom - top;
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for row in top..bottom {
        let start = ((row * image.width + left) * 4) as usize;
        let end = start + (width * 4) as usize;
        data.extend_from_slice(&image.data[start..end]);
    }
    Ok(Image {
        width,
        height,
        data,
    })
}

/// Merges a frame's accessibility update into a pending flush for the
/// platform adapter.
///
/// Several frames can accumulate before one flush, and consumers apply
/// `nodes`, then `moved`, then `removed`. A later full node therefore
/// supersedes earlier moves and removals of the same id, and a later removal
/// supersedes earlier nodes and moves; the merge drops the superseded entries
/// so the accumulated update applies in the same order the frames produced.
fn merge_a11y(target: &mut AccessUpdate, source: &AccessUpdate) {
    if source.is_empty() {
        return;
    }
    let source_node_ids: BTreeSet<_> = source.nodes.iter().map(|node| node.id).collect();
    let source_removed_ids: BTreeSet<_> = source.removed.iter().copied().collect();
    // A full node in this frame supersedes earlier moves and removals.
    target.moved.retain(|(id, _)| !source_node_ids.contains(id));
    target.removed.retain(|id| !source_node_ids.contains(id));
    // A removal in this frame supersedes earlier nodes and moves.
    target
        .nodes
        .retain(|node| !source_removed_ids.contains(&node.id));
    target
        .moved
        .retain(|(id, _)| !source_removed_ids.contains(id));
    target.nodes.extend(source.nodes.iter().cloned());
    target.moved.extend(source.moved.iter().copied());
    target.removed.extend(source.removed.iter().copied());
    if source.focus.is_some() {
        target.focus = source.focus;
    }
    target.focus_cleared |= source.focus_cleared;
}

/// Inspect backend for a [`HeadlessApp`], for tests without network.
///
/// The backend borrows the app and drives it through the same events and
/// frames `rui-test` uses: input is dispatched as pointer and key events into
/// the tree, and every call pumps pending frames through the app itself, so
/// counters, virtual clock, and dialog queue stay consistent with direct
/// `HeadlessApp` use. Reads walk the tree together with the app's
/// accessibility map, the same source `HeadlessApp::query` matches against.
///
/// # Example
///
/// ```no_run
/// # rui::debug_doctest! {
/// use std::sync::Arc;
/// use rui::Size;
/// use rui::inspect::{HeadlessInspect, InspectBackend, LogBuffer, Query, TreeRequest};
/// use rui::test::HeadlessApp;
/// use rui::{div, text};
///
/// let mut app = HeadlessApp::new(Size::new(320.0, 200.0), 1.0, div().child(text("Hi")))
///     .expect("a wgpu adapter is available");
/// let logs = Arc::new(LogBuffer::new(16));
/// let mut backend = HeadlessInspect::new(&mut app, logs);
/// let tree = backend.tree(&TreeRequest::default()).expect("tree");
/// assert!(!tree.children.is_empty() || tree.role == "generic");
/// let matches = backend.query(&Query::new().text("Hi")).expect("query");
/// assert_eq!(matches.len(), 1);
/// # }
/// ```
pub struct HeadlessInspect<'a> {
    app: &'a mut HeadlessApp,
    logs: Arc<LogBuffer>,
}

impl<'a> HeadlessInspect<'a> {
    /// Creates a backend driving `app`, collecting log entries into `logs`.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # rui::debug_doctest! {
    /// use std::sync::Arc;
    /// use rui::Size;
    /// use rui::inspect::{HeadlessInspect, LogBuffer};
    /// use rui::test::HeadlessApp;
    /// use rui::div;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div())
    ///     .expect("a wgpu adapter is available");
    /// let logs = Arc::new(LogBuffer::new(16));
    /// let backend = HeadlessInspect::new(&mut app, Arc::clone(&logs));
    /// assert_eq!(backend.log_buffer().capacity(), 16);
    /// # }
    /// ```
    pub fn new(app: &'a mut HeadlessApp, logs: Arc<LogBuffer>) -> Self {
        Self { app, logs }
    }

    /// Returns the log buffer this backend reads the `logs` tool from.
    ///
    /// Named `log_buffer` so it does not shadow [`InspectBackend::logs`].
    ///
    /// # Example
    ///
    /// ```no_run
    /// # rui::debug_doctest! {
    /// use std::sync::Arc;
    /// use rui::Size;
    /// use rui::inspect::{HeadlessInspect, LogBuffer, LogKind};
    /// use rui::test::HeadlessApp;
    /// use rui::div;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div())
    ///     .expect("a wgpu adapter is available");
    /// let logs = Arc::new(LogBuffer::new(16));
    /// let backend = HeadlessInspect::new(&mut app, Arc::clone(&logs));
    /// backend.log_buffer().push(LogKind::Panic, "boom");
    /// assert_eq!(logs.len(), 1);
    /// # }
    /// ```
    pub fn log_buffer(&self) -> &LogBuffer {
        &self.logs
    }

    /// Returns the driven app for assertions between backend calls.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # rui::debug_doctest! {
    /// use std::sync::Arc;
    /// use rui::Size;
    /// use rui::inspect::{HeadlessInspect, LogBuffer};
    /// use rui::test::HeadlessApp;
    /// use rui::div;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div())
    ///     .expect("a wgpu adapter is available");
    /// let logs = Arc::new(LogBuffer::new(16));
    /// let backend = HeadlessInspect::new(&mut app, logs);
    /// assert_eq!(backend.app().size(), Size::new(100.0, 100.0));
    /// # }
    /// ```
    pub fn app(&self) -> &HeadlessApp {
        self.app
    }

    /// Starts an inspect server in front of this backend.
    ///
    /// The server binds `127.0.0.1` with the given config; the waker is a
    /// no-op because the test thread polls explicitly through
    /// [`HeadlessInspectServer::poll`].
    ///
    /// # Example
    ///
    /// ```no_run
    /// # rui::debug_doctest! {
    /// use std::sync::Arc;
    /// use rui::Size;
    /// use rui::inspect::{HeadlessInspect, InspectConfig, LogBuffer, generate_token};
    /// use rui::test::HeadlessApp;
    /// use rui::div;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div())
    ///     .expect("a wgpu adapter is available");
    /// let logs = Arc::new(LogBuffer::new(16));
    /// let backend = HeadlessInspect::new(&mut app, logs);
    /// let config = InspectConfig::new(0, generate_token());
    /// let mut server = backend.serve(config).expect("inspect server");
    /// assert!(server.base_url().starts_with("http://127.0.0.1:"));
    /// server.shutdown();
    /// # }
    /// ```
    pub fn serve(self, config: InspectConfig) -> Result<HeadlessInspectServer<'a>, InspectError> {
        let server = InspectServer::start(config, || {})?;
        Ok(HeadlessInspectServer {
            server,
            backend: self,
        })
    }

    /// Pumps pending frames through the app so reads see the current state.
    fn refresh(&mut self) -> Result<(), BackendError> {
        self.app
            .advance_time(Duration::ZERO)
            .map_err(|error| BackendError::new(error.to_string()))?;
        Ok(())
    }

    /// Returns the currently visible elements after pumping pending frames.
    fn elements(&mut self) -> Result<Vec<Element>, BackendError> {
        self.refresh()?;
        Ok(collect_elements(self.app.tree(), self.app.access_map()))
    }
}

impl InspectBackend for HeadlessInspect<'_> {
    fn tree(&mut self, request: &TreeRequest) -> Result<TreeNode, BackendError> {
        self.refresh()?;
        build_tree(self.app.tree(), self.app.access_map(), request)
    }

    fn query(&mut self, query: &Query) -> Result<Vec<Element>, BackendError> {
        let elements = self.elements()?;
        Ok(elements
            .into_iter()
            .filter(|element| matches_query(query, element))
            .collect())
    }

    fn click(&mut self, target: &Target) -> Result<(), BackendError> {
        self.refresh()?;
        let point = resolve_target(self.app.tree(), self.app.access_map(), target)?;
        let now = self.app.now();
        dispatch_click(self.app.tree_mut(), point, now);
        self.refresh()
    }

    fn type_text(&mut self, text: &str) -> Result<(), BackendError> {
        let now = self.app.now();
        dispatch_text(self.app.tree_mut(), text, now);
        self.refresh()
    }

    fn key(&mut self, key: &str, modifiers: ModifierState) -> Result<(), BackendError> {
        let now = self.app.now();
        dispatch_named_key(self.app.tree_mut(), key, modifiers, now)?;
        self.refresh()
    }

    fn scroll(&mut self, target: &Target, dx: f32, dy: f32) -> Result<(), BackendError> {
        self.refresh()?;
        let point = resolve_target(self.app.tree(), self.app.access_map(), target)?;
        let now = self.app.now();
        dispatch_scroll(self.app.tree_mut(), point, dx, dy, now)?;
        self.refresh()
    }

    fn drag(&mut self, from: &Target, to: &Target, steps: u32) -> Result<(), BackendError> {
        self.refresh()?;
        let start = resolve_target(self.app.tree(), self.app.access_map(), from)?;
        let end = resolve_target(self.app.tree(), self.app.access_map(), to)?;
        let now = self.app.now();
        dispatch_drag(self.app.tree_mut(), start, end, steps, now);
        self.refresh()
    }

    fn screenshot(&mut self, request: &ScreenshotRequest) -> Result<Screenshot, BackendError> {
        self.refresh()?;
        match &request.element {
            None => match self.app.execute(Command::Screenshot) {
                Ok(CommandResult::Screenshot { width, height, png }) => {
                    Ok(Screenshot { width, height, png })
                }
                Ok(_) => Err(BackendError::new(
                    "screenshot command returned an unexpected result",
                )),
                Err(error) => Err(BackendError::new(error.to_string())),
            },
            Some(query) => {
                let element = resolve_unique(self.app.tree(), self.app.access_map(), query)?;
                let image = self
                    .app
                    .screenshot()
                    .map_err(|error| BackendError::new(error.to_string()))?;
                let cropped = crop_image(&image, core_rect(element.bounds), self.app.scale())?;
                let png =
                    image_to_png(&cropped).map_err(|error| BackendError::new(error.to_string()))?;
                Ok(Screenshot {
                    width: cropped.width,
                    height: cropped.height,
                    png,
                })
            }
        }
    }

    fn state(&mut self, request: &StateRequest) -> Result<StateSnapshot, BackendError> {
        self.refresh()?;
        Ok(state_snapshot(self.app.tree(), request))
    }

    fn set_class(&mut self, request: &SetClassRequest) -> Result<SetClassResult, BackendError> {
        self.refresh()?;
        let element = resolve_unique(self.app.tree(), self.app.access_map(), &request.target)?;
        let node_id = NodeId(element.id);
        let patches = {
            let node = self
                .app
                .tree()
                .node(node_id)
                .ok_or_else(|| BackendError::new("set_class target is not mounted"))?;
            class_patches(node, &request.class, &self.logs)?
        };
        apply_class_patches(self.app.tree_mut(), patches)?;
        let screenshot = self.screenshot(&ScreenshotRequest::default())?;
        Ok(SetClassResult {
            element_id: element.id,
            class: request.class.clone(),
            screenshot,
        })
    }

    fn wait_for(&mut self, query: &Query) -> Result<WaitForOutcome, BackendError> {
        let elements = self.elements()?;
        let mut matches = elements
            .into_iter()
            .filter(|element| matches_query(query, element));
        match (matches.next(), matches.next()) {
            (Some(element), None) => Ok(WaitForOutcome::Matched(element)),
            _ => Ok(WaitForOutcome::Pending),
        }
    }

    fn logs(&mut self, request: &LogsRequest) -> Result<LogsPage, BackendError> {
        Ok(self.logs.read(request))
    }
}

/// A running inspect server in front of a [`HeadlessInspect`] backend.
///
/// The test thread owns both halves: it calls [`HeadlessInspectServer::poll`]
/// to drain queued tool calls into the backend, while HTTP clients talk to
/// the server thread. Drop or [`HeadlessInspectServer::shutdown`] stops the
/// server and frees the port.
///
/// # Example
///
/// ```no_run
/// # rui::debug_doctest! {
/// use std::sync::Arc;
/// use rui::Size;
/// use rui::inspect::{HeadlessInspect, InspectConfig, LogBuffer, generate_token};
/// use rui::test::HeadlessApp;
/// use rui::div;
///
/// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div())
///     .expect("a wgpu adapter is available");
/// let logs = Arc::new(LogBuffer::new(16));
/// let backend = HeadlessInspect::new(&mut app, logs);
/// let config = InspectConfig::new(0, generate_token());
/// let mut server = backend.serve(config).expect("inspect server");
/// assert_eq!(server.poll(), 0);
/// server.shutdown();
/// # }
/// ```
pub struct HeadlessInspectServer<'a> {
    server: InspectServer,
    backend: HeadlessInspect<'a>,
}

impl<'a> HeadlessInspectServer<'a> {
    /// Drains queued tool calls into the backend; returns how many ran.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # rui::debug_doctest! {
    /// use std::sync::Arc;
    /// use rui::Size;
    /// use rui::inspect::{HeadlessInspect, InspectConfig, LogBuffer, generate_token};
    /// use rui::test::HeadlessApp;
    /// use rui::div;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div())
    ///     .expect("a wgpu adapter is available");
    /// let logs = Arc::new(LogBuffer::new(16));
    /// let backend = HeadlessInspect::new(&mut app, logs);
    /// let mut server = backend
    ///     .serve(InspectConfig::new(0, generate_token()))
    ///     .expect("server");
    /// assert_eq!(server.poll(), 0, "no client has sent a request");
    /// # }
    /// ```
    pub fn poll(&mut self) -> usize {
        self.server.poll(&mut self.backend)
    }

    /// Returns the base URL with the actual bound port.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # rui::debug_doctest! {
    /// use std::sync::Arc;
    /// use rui::Size;
    /// use rui::inspect::{HeadlessInspect, InspectConfig, LogBuffer, generate_token};
    /// use rui::test::HeadlessApp;
    /// use rui::div;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div())
    ///     .expect("a wgpu adapter is available");
    /// let logs = Arc::new(LogBuffer::new(16));
    /// let backend = HeadlessInspect::new(&mut app, logs);
    /// let server = backend
    ///     .serve(InspectConfig::new(0, generate_token()))
    ///     .expect("server");
    /// assert!(server.base_url().starts_with("http://127.0.0.1:"));
    /// # }
    /// ```
    pub fn base_url(&self) -> String {
        self.server.base_url()
    }

    /// Returns the actual socket address the server listens on.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # rui::debug_doctest! {
    /// use std::sync::Arc;
    /// use rui::Size;
    /// use rui::inspect::{HeadlessInspect, InspectConfig, LogBuffer, generate_token};
    /// use rui::test::HeadlessApp;
    /// use rui::div;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div())
    ///     .expect("a wgpu adapter is available");
    /// let logs = Arc::new(LogBuffer::new(16));
    /// let backend = HeadlessInspect::new(&mut app, logs);
    /// let server = backend
    ///     .serve(InspectConfig::new(0, generate_token()))
    ///     .expect("server");
    /// assert_eq!(server.local_addr().ip().to_string(), "127.0.0.1");
    /// # }
    /// ```
    pub fn local_addr(&self) -> SocketAddr {
        self.server.local_addr()
    }

    /// Returns the configuration with the actual bound port.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # rui::debug_doctest! {
    /// use std::sync::Arc;
    /// use rui::Size;
    /// use rui::inspect::{HeadlessInspect, InspectConfig, LogBuffer, generate_token};
    /// use rui::test::HeadlessApp;
    /// use rui::div;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div())
    ///     .expect("a wgpu adapter is available");
    /// let logs = Arc::new(LogBuffer::new(16));
    /// let backend = HeadlessInspect::new(&mut app, logs);
    /// let server = backend
    ///     .serve(InspectConfig::new(0, generate_token()))
    ///     .expect("server");
    /// assert_eq!(server.config().port, server.local_addr().port());
    /// # }
    /// ```
    pub fn config(&self) -> &InspectConfig {
        self.server.config()
    }

    /// Returns the backend mutably, for direct tool calls next to HTTP ones.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # rui::debug_doctest! {
    /// use std::sync::Arc;
    /// use rui::Size;
    /// use rui::inspect::{HeadlessInspect, InspectBackend, InspectConfig, LogBuffer, Query, generate_token};
    /// use rui::test::HeadlessApp;
    /// use rui::{div, text};
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div().child(text("Hi")))
    ///     .expect("a wgpu adapter is available");
    /// let logs = Arc::new(LogBuffer::new(16));
    /// let backend = HeadlessInspect::new(&mut app, logs);
    /// let mut server = backend
    ///     .serve(InspectConfig::new(0, generate_token()))
    ///     .expect("server");
    /// let matches = server
    ///     .backend_mut()
    ///     .query(&Query::new().text("Hi"))
    ///     .expect("query");
    /// assert_eq!(matches.len(), 1);
    /// # }
    /// ```
    pub fn backend_mut(&mut self) -> &mut HeadlessInspect<'a> {
        &mut self.backend
    }

    /// Stops the server, joins its thread, and frees the port.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # rui::debug_doctest! {
    /// use std::sync::Arc;
    /// use rui::Size;
    /// use rui::inspect::{HeadlessInspect, InspectConfig, LogBuffer, generate_token};
    /// use rui::test::HeadlessApp;
    /// use rui::div;
    ///
    /// let mut app = HeadlessApp::new(Size::new(100.0, 100.0), 1.0, div())
    ///     .expect("a wgpu adapter is available");
    /// let logs = Arc::new(LogBuffer::new(16));
    /// let backend = HeadlessInspect::new(&mut app, logs);
    /// let mut server = backend
    ///     .serve(InspectConfig::new(0, generate_token()))
    ///     .expect("server");
    /// let port = server.local_addr().port();
    /// server.shutdown();
    /// assert!(std::net::TcpListener::bind(("127.0.0.1", port)).is_ok());
    /// # }
    /// ```
    pub fn shutdown(&mut self) {
        self.server.shutdown();
    }
}

/// The app parts the window backend drives for one poll.
pub(crate) struct WindowFrame<'a> {
    pub tree: &'a mut UiTree,
    pub layout: &'a mut TaffyLayoutEngine,
    pub text: &'a mut ParleyTextSystem,
    /// The renderer, still `None` while its background initialization is
    /// pending; the app joins it before polling when a window exists.
    pub renderer: &'a mut Option<WgpuRenderer>,
    pub size: Size,
    pub scale: f32,
}

/// What the app does with the outcome of one window poll.
pub(crate) struct WindowPoll {
    /// Number of tool calls the backend executed.
    pub handled: usize,
    /// Accessibility changes the backend consumed from its frames.
    pub a11y: AccessUpdate,
    /// Whether the window should redraw because a backend frame ran.
    pub redraw: bool,
}

/// Inspect server state owned by the window app runner.
pub(crate) struct WindowInspect {
    server: InspectServer,
    logs: Arc<LogBuffer>,
    access: BTreeMap<NodeId, AccessNode>,
    scene: Scene,
    initialized: bool,
    pending_a11y: AccessUpdate,
    redraw_needed: bool,
    connection_file: PathBuf,
}

/// Returns whether `RUI_INSPECT` asks for an inspect server.
pub(crate) fn env_requested() -> bool {
    env_port().is_some()
}

/// Parses `RUI_INSPECT`: unset, empty, `0`, `false`, `off`, or `no` disable
/// the server; `1`, `true`, `on`, or `yes` select a random free port; any
/// other number selects that port.
fn env_port() -> Option<u16> {
    std::env::var("RUI_INSPECT")
        .ok()
        .and_then(|value| parse_inspect_value(&value))
}

/// Parses one `RUI_INSPECT` value; see [`env_port`].
fn parse_inspect_value(value: &str) -> Option<u16> {
    let trimmed = value.trim();
    if trimmed.is_empty() || matches!(trimmed, "0" | "false" | "off" | "no") {
        return None;
    }
    // Truthy words first: "1" must mean "random port", not privileged port 1.
    if matches!(trimmed, "1" | "true" | "on" | "yes") {
        return Some(0);
    }
    if let Ok(port) = trimmed.parse::<u16>() {
        return Some(port);
    }
    eprintln!("rust-ui: ignoring unrecognized RUI_INSPECT value {value:?}");
    None
}

/// Starts the window inspect server when `RUI_INSPECT` is set.
///
/// The session token is announced exactly once: it is written to a
/// user-only file (0600 on Unix) together with the URL, and stdout names the
/// URL and the file path without the token. The token never appears in log
/// lines or error messages. When the connection file cannot be written, the
/// server is not started rather than leaking the token to stdout. Panics are
/// forwarded into the log buffer through a chained panic hook.
pub(crate) fn start_window_inspect(waker: Waker) -> Option<WindowInspect> {
    let port = env_port()?;
    let config = InspectConfig::new(port, generate_token());
    let server = match InspectServer::start(config, move || waker.wake_by_ref()) {
        Ok(server) => server,
        Err(error) => {
            eprintln!("rust-ui: inspect server failed to start: {error}");
            return None;
        }
    };
    let logs = Arc::new(LogBuffer::new(LOG_CAPACITY));
    install_panic_hook(Arc::clone(&logs));
    let connection_file = connection_file_path();
    if let Err(error) =
        write_connection_file(&connection_file, &server.base_url(), &server.config().token)
    {
        eprintln!(
            "rust-ui: inspect server not started: cannot write {}: {error}",
            connection_file.display()
        );
        return None;
    }
    println!(
        "rust-ui: inspect server on {} (session token in {})",
        server.base_url(),
        connection_file.display()
    );
    Some(WindowInspect {
        server,
        logs,
        access: BTreeMap::new(),
        scene: Scene::new(),
        initialized: false,
        pending_a11y: AccessUpdate::new(),
        redraw_needed: false,
        connection_file,
    })
}

impl WindowInspect {
    /// Applies one frame's accessibility update to the backend map.
    ///
    /// The app runner calls this after its own redraws, so the map sees every
    /// frame, not only the ones the inspect pump drives. Without it the map
    /// drifts behind changes the app framed first, for example a toast that
    /// auto-dismisses on a timer between two tool calls.
    pub(crate) fn merge_access_update(&mut self, update: &AccessUpdate) {
        for node in &update.nodes {
            self.access.insert(node.id, node.clone());
        }
        for (id, bounds) in &update.moved {
            if let Some(node) = self.access.get_mut(id) {
                node.bounds = *bounds;
            }
        }
        for id in &update.removed {
            self.access.remove(id);
        }
    }

    /// Polls the server once against the app parts and reports the outcome.
    pub(crate) fn poll(&mut self, frame: &mut WindowFrame<'_>) -> WindowPoll {
        let WindowInspect {
            server,
            logs,
            access,
            scene,
            initialized,
            pending_a11y,
            redraw_needed,
            ..
        } = self;
        let mut backend = WindowBackend {
            tree: frame.tree,
            layout: frame.layout,
            text: frame.text,
            renderer: frame.renderer,
            access,
            scene,
            size: frame.size,
            scale: frame.scale,
            logs,
            initialized,
            pending_a11y,
            redraw_needed,
        };
        let handled = server.poll(&mut backend);
        WindowPoll {
            handled,
            a11y: std::mem::take(pending_a11y),
            redraw: std::mem::take(redraw_needed),
        }
    }
}

impl Drop for WindowInspect {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.connection_file);
    }
}

/// Backend over the window app's tree, services, and renderer.
///
/// Frames are pumped through `FrameServices` exactly like the headless pump:
/// ready tasks run first, a frame runs only when the tree reports work, and
/// the accessibility map and scene of the last frame are kept for reads and
/// captures. Accessibility changes are merged into a pending flush so the app
/// forwards them to the platform adapter after the poll.
struct WindowBackend<'a> {
    tree: &'a mut UiTree,
    layout: &'a mut TaffyLayoutEngine,
    text: &'a mut ParleyTextSystem,
    renderer: &'a mut Option<WgpuRenderer>,
    access: &'a mut BTreeMap<NodeId, AccessNode>,
    scene: &'a mut Scene,
    size: Size,
    scale: f32,
    logs: &'a LogBuffer,
    initialized: &'a mut bool,
    pending_a11y: &'a mut AccessUpdate,
    redraw_needed: &'a mut bool,
}

impl WindowBackend<'_> {
    /// Runs ready tasks and advances the tree by one frame when it has work.
    fn pump(&mut self) {
        run_ready_tasks();
        if *self.initialized && !self.tree.needs_frame() {
            return;
        }
        if !*self.initialized {
            // The app may already have framed the initial accessibility tree
            // in its own redraw before the first inspect poll; those
            // incremental updates never reached this map. Mark every node
            // access-dirty so the first pumped frame re-emits the whole tree.
            let handle = self.tree.handle();
            for node in self.tree.nodes() {
                handle.invalidate(node.id(), DirtyFlags::ACCESS);
            }
        }
        let output = {
            let mut services = FrameServices::new(&mut *self.layout, &mut *self.text);
            self.tree
                .frame(&mut services, self.size, self.scale, Instant::now())
        };
        for node in &output.a11y.nodes {
            self.access.insert(node.id, node.clone());
        }
        for (id, bounds) in &output.a11y.moved {
            if let Some(node) = self.access.get_mut(id) {
                node.bounds = *bounds;
            }
        }
        for id in &output.a11y.removed {
            self.access.remove(id);
        }
        merge_a11y(self.pending_a11y, &output.a11y);
        *self.scene = output.scene;
        *self.initialized = true;
        *self.redraw_needed = true;
    }

    /// Returns the visible elements after pumping pending frames.
    fn elements(&mut self) -> Vec<Element> {
        self.pump();
        collect_elements(self.tree, self.access)
    }

    /// Captures the last frame offscreen, optionally cropped to a rectangle.
    fn capture(&mut self, crop: Option<CoreRect>) -> Result<Screenshot, BackendError> {
        self.pump();
        let Some(renderer) = self.renderer.as_mut() else {
            return Err(BackendError::new(
                "screenshot unavailable: renderer initialization is still pending",
            ));
        };
        let image = renderer
            .capture(self.scene, self.size, self.scale, &mut *self.text)
            .map_err(|error| BackendError::new(format!("screenshot capture failed: {error}")))?;
        let image = match crop {
            Some(rect) => crop_image(&image, rect, self.scale)?,
            None => image,
        };
        let png = image_to_png(&image).map_err(|error| {
            BackendError::new(format!("screenshot PNG encoding failed: {error}"))
        })?;
        Ok(Screenshot {
            width: image.width,
            height: image.height,
            png,
        })
    }
}

impl InspectBackend for WindowBackend<'_> {
    fn tree(&mut self, request: &TreeRequest) -> Result<TreeNode, BackendError> {
        self.pump();
        build_tree(self.tree, self.access, request)
    }

    fn query(&mut self, query: &Query) -> Result<Vec<Element>, BackendError> {
        Ok(self
            .elements()
            .into_iter()
            .filter(|element| matches_query(query, element))
            .collect())
    }

    fn click(&mut self, target: &Target) -> Result<(), BackendError> {
        self.pump();
        let point = resolve_target(self.tree, self.access, target)?;
        dispatch_click(self.tree, point, Instant::now());
        self.pump();
        Ok(())
    }

    fn type_text(&mut self, text: &str) -> Result<(), BackendError> {
        dispatch_text(self.tree, text, Instant::now());
        self.pump();
        Ok(())
    }

    fn key(&mut self, key: &str, modifiers: ModifierState) -> Result<(), BackendError> {
        dispatch_named_key(self.tree, key, modifiers, Instant::now())?;
        self.pump();
        Ok(())
    }

    fn scroll(&mut self, target: &Target, dx: f32, dy: f32) -> Result<(), BackendError> {
        self.pump();
        let point = resolve_target(self.tree, self.access, target)?;
        dispatch_scroll(self.tree, point, dx, dy, Instant::now())?;
        self.pump();
        Ok(())
    }

    fn drag(&mut self, from: &Target, to: &Target, steps: u32) -> Result<(), BackendError> {
        self.pump();
        let start = resolve_target(self.tree, self.access, from)?;
        let end = resolve_target(self.tree, self.access, to)?;
        dispatch_drag(self.tree, start, end, steps, Instant::now());
        self.pump();
        Ok(())
    }

    fn screenshot(&mut self, request: &ScreenshotRequest) -> Result<Screenshot, BackendError> {
        let crop = match &request.element {
            Some(query) => {
                self.pump();
                let element = resolve_unique(self.tree, self.access, query)?;
                Some(core_rect(element.bounds))
            }
            None => None,
        };
        self.capture(crop)
    }

    fn state(&mut self, request: &StateRequest) -> Result<StateSnapshot, BackendError> {
        self.pump();
        Ok(state_snapshot(self.tree, request))
    }

    fn set_class(&mut self, request: &SetClassRequest) -> Result<SetClassResult, BackendError> {
        self.pump();
        let element = resolve_unique(self.tree, self.access, &request.target)?;
        let node_id = NodeId(element.id);
        let patches = {
            let node = self
                .tree
                .node(node_id)
                .ok_or_else(|| BackendError::new("set_class target is not mounted"))?;
            class_patches(node, &request.class, self.logs)?
        };
        apply_class_patches(self.tree, patches)?;
        let screenshot = self.capture(None)?;
        Ok(SetClassResult {
            element_id: element.id,
            class: request.class.clone(),
            screenshot,
        })
    }

    fn wait_for(&mut self, query: &Query) -> Result<WaitForOutcome, BackendError> {
        let mut matches = self
            .elements()
            .into_iter()
            .filter(|element| matches_query(query, element));
        match (matches.next(), matches.next()) {
            (Some(element), None) => Ok(WaitForOutcome::Matched(element)),
            _ => Ok(WaitForOutcome::Pending),
        }
    }

    fn logs(&mut self, request: &LogsRequest) -> Result<LogsPage, BackendError> {
        Ok(self.logs.read(request))
    }
}

/// Returns the path of the connection file holding URL and session token.
fn connection_file_path() -> PathBuf {
    if let Some(path) = std::env::var_os("RUI_INSPECT_FILE") {
        return PathBuf::from(path);
    }
    std::env::temp_dir().join(format!("rui-inspect-{}.txt", std::process::id()))
}

/// Writes URL and token as `key=value` lines with user-only permissions.
fn write_connection_file(path: &Path, url: &str, token: &str) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    writeln!(file, "url={url}")?;
    writeln!(file, "token={token}")?;
    Ok(())
}

/// Forwards panics into every registered log buffer, then runs the previous
/// hook so default panic output is preserved.
fn install_panic_hook(logs: Arc<LogBuffer>) {
    static BUFFERS: Mutex<Vec<Weak<LogBuffer>>> = Mutex::new(Vec::new());
    static ONCE: Once = Once::new();
    BUFFERS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(Arc::downgrade(&logs));
    ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let message = panic_message(info);
            let location = info.location().map(|location| LogLocation {
                file: location.file().to_string(),
                line: location.line(),
            });
            let buffers = BUFFERS
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            for buffer in buffers.iter().filter_map(Weak::upgrade) {
                buffer.push_with_location(LogKind::Panic, message.clone(), location.clone());
            }
            previous(info);
        }));
    });
}

fn panic_message(info: &std::panic::PanicHookInfo<'_>) -> String {
    if let Some(message) = info.payload().downcast_ref::<&str>() {
        return (*message).to_string();
    }
    if let Some(message) = info.payload().downcast_ref::<String>() {
        return message.clone();
    }
    String::from("panic with a non-string payload")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(role: &str, test_id: Option<&str>) -> Element {
        Element {
            id: 1,
            role: role.to_string(),
            name: None,
            text: None,
            value: None,
            text_selection: None,
            test_id: test_id.map(str::to_string),
            bounds: Rect::new(0.0, 0.0, 10.0, 10.0),
            focused: false,
            disabled: false,
        }
    }

    #[test]
    fn query_matching_requires_every_set_filter() {
        let button = element("button", Some("save"));
        assert!(matches_query(&Query::new(), &button));
        assert!(matches_query(&Query::new().role("button"), &button));
        assert!(matches_query(&Query::new().test_id("save"), &button));
        assert!(!matches_query(&Query::new().role("link"), &button));
        assert!(!matches_query(&Query::new().test_id("other"), &button));
        assert!(!matches_query(&Query::new().name("Save"), &button));
    }

    #[test]
    fn crop_image_extracts_the_scaled_element_rect() {
        let image = Image {
            width: 4,
            height: 4,
            data: (0..4 * 4 * 4).collect(),
        };
        // Logical rect (0.5, 0.5, 1.0, 1.0) at scale 2 covers physical
        // pixels (1, 1) to (3, 3): a 2x2 crop starting at byte 20.
        let rect = CoreRect::new(0.5, 0.5, 1.0, 1.0);
        let cropped = crop_image(&image, rect, 2.0).expect("crop");
        assert_eq!((cropped.width, cropped.height), (2, 2));
        let expected: Vec<u8> = (20..28).chain(36..44).collect();
        assert_eq!(cropped.data, expected);
        let rect = CoreRect::new(0.0, 0.0, 1.0, 1.0);
        let cropped = crop_image(&image, rect, 1.0).expect("crop");
        assert_eq!((cropped.width, cropped.height), (1, 1));
        assert_eq!(cropped.data.len(), 4);
    }

    #[test]
    fn crop_image_rejects_empty_bounds() {
        let image = Image {
            width: 2,
            height: 2,
            data: vec![0; 2 * 2 * 4],
        };
        let outside = CoreRect::new(10.0, 10.0, 1.0, 1.0);
        assert!(crop_image(&image, outside, 1.0).is_err());
    }

    #[test]
    fn merge_a11y_combines_nodes_removals_and_focus() {
        let mut target = AccessUpdate::new();
        let mut source = AccessUpdate::new();
        source.upsert(AccessNode::new(
            NodeId(1),
            rui_core::access::AccessRole::Button,
        ));
        source.remove(NodeId(2));
        source.focus = Some(NodeId(1));
        merge_a11y(&mut target, &source);
        assert_eq!(target.nodes.len(), 1);
        assert_eq!(target.removed, vec![NodeId(2)]);
        assert_eq!(target.focus, Some(NodeId(1)));
        merge_a11y(&mut target, &AccessUpdate::new());
        assert_eq!(target.nodes.len(), 1, "empty updates change nothing");
    }

    fn node_with_bounds(id: u64, x: f32) -> AccessNode {
        let mut node = AccessNode::new(NodeId(id), rui_core::access::AccessRole::Generic);
        node.bounds = CoreRect::new(x, 0.0, 10.0, 10.0);
        node
    }

    #[test]
    fn merge_a11y_later_full_node_supersedes_earlier_move() {
        // Frame 1: the node only moves. Frame 2: it changes and is published
        // in full. Consumers apply nodes before moved, so without dropping
        // the stale move the stored bounds would regress to the old position.
        let mut target = AccessUpdate::new();
        let mut frame1 = AccessUpdate::new();
        frame1
            .moved
            .push((NodeId(1), CoreRect::new(0.0, 0.0, 10.0, 10.0)));
        merge_a11y(&mut target, &frame1);
        let mut frame2 = AccessUpdate::new();
        frame2.upsert(node_with_bounds(1, 50.0));
        merge_a11y(&mut target, &frame2);
        assert_eq!(target.nodes.len(), 1);
        assert_eq!(target.nodes[0].bounds, CoreRect::new(50.0, 0.0, 10.0, 10.0));
        assert!(
            target.moved.is_empty(),
            "the full node supersedes the earlier move"
        );
    }

    #[test]
    fn merge_a11y_later_move_supersedes_earlier_full_node() {
        // The opposite order already works: consumers apply the move after
        // the node, so the newer bounds win.
        let mut target = AccessUpdate::new();
        let mut frame1 = AccessUpdate::new();
        frame1.upsert(node_with_bounds(1, 0.0));
        merge_a11y(&mut target, &frame1);
        let mut frame2 = AccessUpdate::new();
        frame2
            .moved
            .push((NodeId(1), CoreRect::new(50.0, 0.0, 10.0, 10.0)));
        merge_a11y(&mut target, &frame2);
        assert_eq!(target.nodes.len(), 1);
        assert_eq!(
            target.moved,
            vec![(NodeId(1), CoreRect::new(50.0, 0.0, 10.0, 10.0))]
        );
    }

    #[test]
    fn merge_a11y_later_full_node_supersedes_earlier_removal() {
        // Frame 1: the node is removed. Frame 2: it reappears and is
        // published in full. Consumers apply removed after nodes, so without
        // dropping the stale removal the node would end up deleted.
        let mut target = AccessUpdate::new();
        let mut frame1 = AccessUpdate::new();
        frame1.remove(NodeId(1));
        merge_a11y(&mut target, &frame1);
        let mut frame2 = AccessUpdate::new();
        frame2.upsert(node_with_bounds(1, 50.0));
        merge_a11y(&mut target, &frame2);
        assert_eq!(target.nodes.len(), 1);
        assert!(
            target.removed.is_empty(),
            "the full node supersedes the earlier removal"
        );
    }

    #[test]
    fn merge_a11y_later_removal_supersedes_earlier_node_and_move() {
        // Frame 1: the node is published. Frame 2: it moves. Frame 3: it is
        // removed. The removal must win over both earlier entries.
        let mut target = AccessUpdate::new();
        let mut frame1 = AccessUpdate::new();
        frame1.upsert(node_with_bounds(1, 0.0));
        merge_a11y(&mut target, &frame1);
        let mut frame2 = AccessUpdate::new();
        frame2
            .moved
            .push((NodeId(1), CoreRect::new(50.0, 0.0, 10.0, 10.0)));
        merge_a11y(&mut target, &frame2);
        let mut frame3 = AccessUpdate::new();
        frame3.remove(NodeId(1));
        merge_a11y(&mut target, &frame3);
        assert!(
            target.nodes.is_empty(),
            "the removal supersedes the earlier node"
        );
        assert!(
            target.moved.is_empty(),
            "the removal supersedes the earlier move"
        );
        assert_eq!(target.removed, vec![NodeId(1)]);
    }

    #[test]
    fn inspect_env_values_parse_to_ports() {
        assert_eq!(parse_inspect_value(""), None);
        assert_eq!(parse_inspect_value("0"), None);
        assert_eq!(parse_inspect_value("false"), None);
        assert_eq!(parse_inspect_value("off"), None);
        assert_eq!(parse_inspect_value("no"), None);
        assert_eq!(parse_inspect_value("1"), Some(0), "1 means a random port");
        assert_eq!(parse_inspect_value("true"), Some(0));
        assert_eq!(parse_inspect_value("on"), Some(0));
        assert_eq!(parse_inspect_value("yes"), Some(0));
        assert_eq!(parse_inspect_value("9229"), Some(9229));
        assert_eq!(parse_inspect_value(" 8080 "), Some(8080));
        assert_eq!(parse_inspect_value("nope"), None);
    }

    #[test]
    fn inspect_modifiers_map_every_flag() {
        let modifiers = modifiers_from_inspect(ModifierState {
            shift: true,
            control: false,
            alt: true,
            meta: false,
            caps_lock: true,
        });
        assert!(modifiers.shift);
        assert!(!modifiers.control);
        assert!(modifiers.alt);
        assert!(!modifiers.meta);
        assert!(modifiers.caps_lock);
    }

    /// Runs one `tree` tool call against a `WindowInspect` whose app already
    /// framed the tree once, like the first redraw does before any agent
    /// connects, and returns the response body.
    fn window_tree_response(tree: &mut UiTree) -> String {
        use std::io::Read as _;

        let mut layout = TaffyLayoutEngine::new();
        let mut text = ParleyTextSystem::without_system_fonts();
        let token = generate_token();
        let server =
            InspectServer::start(InspectConfig::new(0, token.clone()), || {}).expect("server");
        let addr = server.local_addr();
        let mut inspect = WindowInspect {
            server,
            logs: Arc::new(LogBuffer::new(8)),
            access: BTreeMap::new(),
            scene: Scene::new(),
            initialized: false,
            pending_a11y: AccessUpdate::new(),
            redraw_needed: false,
            connection_file: std::env::temp_dir().join(format!(
                "rui-inspect-backend-test-{}.txt",
                std::process::id()
            )),
        };
        let mut renderer: Option<WgpuRenderer> = None;

        let (tx, rx) = std::sync::mpsc::channel();
        let client = std::thread::spawn(move || {
            let body = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"tree\",\"arguments\":{}}}";
            let request = format!(
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                addr.port(),
                token,
                body.len(),
                body
            );
            let mut stream = std::net::TcpStream::connect(addr).expect("connect");
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .expect("read timeout");
            stream.write_all(request.as_bytes()).expect("write");
            let mut response = Vec::new();
            let _ = stream.read_to_end(&mut response);
            let _ = tx.send(String::from_utf8_lossy(&response).to_string());
        });

        let deadline = Instant::now() + Duration::from_secs(10);
        let mut response = String::new();
        while Instant::now() < deadline {
            let mut frame = WindowFrame {
                tree: &mut *tree,
                layout: &mut layout,
                text: &mut text,
                renderer: &mut renderer,
                size: Size::new(320.0, 240.0),
                scale: 1.0,
            };
            inspect.poll(&mut frame);
            if let Ok(found) = rx.try_recv() {
                response = found;
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        inspect.server.shutdown();
        client.join().expect("client thread");
        response
    }

    #[test]
    fn window_poll_sees_the_tree_after_the_app_framed_it() {
        // The app's own redraw consumed the initial accessibility tree before
        // the first inspect poll; the backend must still answer with the full
        // tree instead of an all-hidden one.
        let mut tree = UiTree::new();
        tree.mount_view(
            rui_core::view::div()
                .role(rui_core::access::AccessRole::Button)
                .label("Save")
                .test_id("save")
                .child(rui_core::view::text("Save")),
        );
        let mut layout = TaffyLayoutEngine::new();
        let mut text = ParleyTextSystem::without_system_fonts();
        {
            let mut services = FrameServices::new(&mut layout, &mut text);
            tree.frame(&mut services, Size::new(320.0, 240.0), 1.0, Instant::now());
        }

        let response = window_tree_response(&mut tree);
        assert!(response.contains("Save"), "tree response: {response}");
        // The inner tree JSON is escaped inside the JSON-RPC body.
        assert!(
            response.contains("\"hidden\":false") || response.contains("\\\"hidden\\\":false"),
            "no node may stay hidden: {response}"
        );
    }

    #[test]
    fn merged_app_frames_keep_the_window_map_current() {
        // A frame the app drives itself (here: a signal change framed outside
        // the inspect pump) must reach the backend map through
        // `merge_access_update`, or the next tool call answers stale data.
        let count = rui_core::reactive::signal(0_u32);
        let mut tree = UiTree::new();
        tree.mount_view(
            rui_core::view::div().child(move || rui_core::view::text(count.get().to_string())),
        );
        let mut layout = TaffyLayoutEngine::new();
        let mut text = ParleyTextSystem::without_system_fonts();
        {
            let mut services = FrameServices::new(&mut layout, &mut text);
            tree.frame(&mut services, Size::new(320.0, 240.0), 1.0, Instant::now());
        }

        let mut inspect = WindowInspect {
            server: InspectServer::start(InspectConfig::new(0, generate_token()), || {})
                .expect("server"),
            logs: Arc::new(LogBuffer::new(8)),
            access: BTreeMap::new(),
            scene: Scene::new(),
            initialized: true,
            pending_a11y: AccessUpdate::new(),
            redraw_needed: false,
            connection_file: std::env::temp_dir().join(format!(
                "rui-inspect-backend-test-{}.txt",
                std::process::id()
            )),
        };
        assert!(inspect.access.is_empty(), "the map starts empty");

        // The app frames a change and forwards the update like `redraw` does.
        count.set(1);
        let output = {
            let mut services = FrameServices::new(&mut layout, &mut text);
            tree.frame(&mut services, Size::new(320.0, 240.0), 1.0, Instant::now())
        };
        assert!(!output.a11y.is_empty(), "the change produced an update");
        inspect.merge_access_update(&output.a11y);
        assert!(
            !inspect.access.is_empty(),
            "the merged update fills the map"
        );
        inspect.server.shutdown();
    }
}
