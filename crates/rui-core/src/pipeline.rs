//! Frame pipeline services and frame output.

use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rui_style::{
    Class, ComputedStyle, CursorStyle, Display, GradientDirection, Length, LineHeight, Overflow,
    Position, ResolveCx, Rgba, States, TextAlign, TextOverflow, TransitionProperties, WhiteSpace,
};

use crate::access::{
    AccessChecked, AccessInvalid, AccessLive, AccessNode, AccessOrientation, AccessRole,
    AccessTextPosition, AccessTextSelection, AccessUpdate,
};
use crate::anim::{
    AnimProperty, AnimValue, FlightMotion, LayoutMotion, NodeAnimations, RectTransition,
    anim_keyframes_with_theme, duration_from_ms, extract_targets, keyframe_start,
    warn_unknown_animation,
};
use crate::canvas::{CanvasCommand, CanvasContext};
use crate::events::Event;
use crate::geom::{Affine, Corners, Insets, Point, Rect, Size};
use crate::hash::{FastMap, FastSet};
use crate::reactive::{Prop, replace_observer_deps, run_observed_versions, untrack};
use crate::scene::{
    Blur, Border, Brush, Clip, GlyphRun, Glyphs, Gradient, GradientStop, ImagePrimitive,
    ImageSource, Layer, LayerId, PathCommand, PathPrimitive, PositionedGlyph, Quad, Scene,
    SceneItem, Shadow, Surface,
};
use crate::text_selection::{selection_highlight, sync_selection};
use crate::traits::{
    Affinity, AvailableSpace, Cursor, EditorHandle, InlineSpanPadding, LayoutEngine, LayoutId,
    LayoutOutput, MeasureInput, NodeLayout, ParagraphStyle, TextLayout, TextSelection, TextSpan,
    TextStyle, TextSystem,
};
use crate::tree::{
    DirtyFlags, Node, NodeId, NodeKind, PresenceExit, PresenceLifecycle, UiTree, VisualAccum,
    child_visual_offset, root_visual_offset, shrink_corners, sort_paint_order, style_clip_corners,
    style_has_clip, style_transform, transform_is_identity, transform_to_affine,
    visual_offset_from_parent_origin,
};

/// Backend services borrowed during [`UiTree::frame`].
///
/// # Example
///
/// ```rust
/// use rui_core::traits::{LayoutEngine, TextSystem};
/// use rui_core::FrameServices;
///
/// fn make<'a>(layout: &'a mut dyn LayoutEngine, text: &'a mut dyn TextSystem) -> FrameServices<'a> {
///     FrameServices::new(layout, text)
/// }
/// ```
pub struct FrameServices<'a> {
    /// Layout engine implementation.
    pub layout: &'a mut dyn LayoutEngine,
    /// Text system implementation used for measuring and shaping text.
    pub text: &'a mut dyn TextSystem,
}

impl<'a> FrameServices<'a> {
    /// Creates frame services from a layout engine and text system.
    ///
    /// ```rust
    /// use rui_core::traits::{LayoutEngine, TextSystem};
    /// use rui_core::FrameServices;
    ///
    /// fn make<'a>(layout: &'a mut dyn LayoutEngine, text: &'a mut dyn TextSystem) -> FrameServices<'a> {
    ///     FrameServices::new(layout, text)
    /// }
    /// ```
    pub fn new(layout: &'a mut dyn LayoutEngine, text: &'a mut dyn TextSystem) -> Self {
        Self { layout, text }
    }
}

/// Result of advancing the UI tree by one frame.
///
/// # Example
///
/// ```rust
/// use rui_core::FrameOutput;
///
/// let output = FrameOutput::default();
/// assert!(output.scene.is_empty());
/// assert!(output.next_wakeup.is_none());
/// assert!(!output.changed);
/// ```
#[derive(Default)]
pub struct FrameOutput {
    /// Whether this frame applied real tree or state work, such as style,
    /// layout, structure, input, presence, or a tree-changing timer callback.
    /// Animation-only sampling, caret blink phase toggles, and bare redraw
    /// requests do not count.
    pub changed: bool,
    /// Display list to render.
    pub scene: Scene,
    /// Accessibility nodes changed in this frame.
    pub a11y: AccessUpdate,
    /// Optional absolute deadline for the next animation wakeup.
    pub next_wakeup: Option<Instant>,
    /// Cursor shape requested by the hovered element.
    pub cursor: Cursor,
    /// IME candidate window rectangle in window logical pixels.
    pub ime_area: Option<Rect>,
}

impl std::fmt::Debug for FrameOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrameOutput")
            .field("changed", &self.changed)
            .field("scene_layers", &self.scene.layers().len())
            .field("a11y_nodes", &self.a11y.nodes.len())
            .field("next_wakeup", &self.next_wakeup)
            .field("cursor", &self.cursor)
            .field("ime_area", &self.ime_area)
            .finish()
    }
}

#[derive(Default)]
pub(crate) struct PipelineState {
    pub(crate) roots: FastMap<NodeId, RootState>,
    /// The `now` of the tree's first frame: the epoch that endless keyframe
    /// animations without a delay align their start to (see
    /// [`keyframe_start`]), so every root of the tree shares one clock. `None`
    /// until the first frame ran; `reset_for_new_tree` clears it, so a new
    /// tree starts a new clock.
    animation_epoch: Option<Instant>,
    paint: FastMap<NodeId, CachedPaint>,
    orphan_layout_removals: Vec<LayoutId>,
    orphan_access_removals: Vec<NodeId>,
    pub(crate) presence_removals: Vec<NodeId>,
    /// Exit watches cancelled while a root is framed; applied in
    /// `finish_root` like `presence_removals`.
    pub(crate) exit_removals: Vec<NodeId>,
    /// Whether a root state is outside `roots` because its frame is running.
    framing: bool,
    /// Nodes removed while a root is framed. The frame owns that root's state,
    /// so it applies them itself.
    deferred_removals: Vec<NodeId>,
}

impl PipelineState {
    pub(crate) fn reset_for_new_tree(&mut self) -> PipelineState {
        let mut fresh = PipelineState {
            orphan_layout_removals: std::mem::take(&mut self.orphan_layout_removals),
            orphan_access_removals: std::mem::take(&mut self.orphan_access_removals),
            ..PipelineState::default()
        };
        for (_, state) in self.roots.drain() {
            fresh.orphan_state(state);
        }
        fresh
    }

    /// Drops the pipeline state of a removed subtree in every root that knows
    /// its nodes. The root that laid a node out need not be the one it hangs
    /// below now: portal layers live in the overlay root, and a detached
    /// subtree has no framed root at all. Node ids are never reused, so asking
    /// every root is safe.
    pub(crate) fn record_removed_set(&mut self, subtree: &[NodeId]) {
        for id in subtree {
            self.paint.remove(id);
        }
        for state in self.roots.values_mut() {
            state.record_removed_nodes(subtree);
        }
        if self.framing {
            self.deferred_removals.extend_from_slice(subtree);
        }
    }

    /// Orphans the pipeline state of a removed document root, if it had one.
    /// Must run before [`PipelineState::record_removed_set`] so the orphaned
    /// state does not receive the removal pass.
    pub(crate) fn orphan_removed_root(&mut self, root_id: NodeId) {
        if let Some(state) = self.roots.remove(&root_id) {
            self.orphan_state(state);
        }
    }

    /// Queues everything a dropped root still holds in the layout engine and
    /// the accessibility tree for removal by the next frame.
    fn orphan_state(&mut self, state: RootState) {
        self.orphan_layout_removals
            .extend(state.layout_ids.into_values());
        self.orphan_layout_removals.extend(state.synthetic_root);
        self.orphan_layout_removals
            .extend(state.pending_layout_removals);
        self.orphan_access_removals
            .extend(state.access_nodes.into_keys());
        self.orphan_access_removals.extend(state.access_removed);
    }

    /// Takes the state of a root out of the map for the duration of its frame.
    fn begin_root(&mut self, root_id: NodeId) -> RootState {
        self.framing = true;
        self.roots.remove(&root_id).unwrap_or_default()
    }

    /// Applies the removals made since the frame started or since the last
    /// call to the state of the root being framed.
    fn apply_deferred_removals(&mut self, state: &mut RootState) {
        if !self.deferred_removals.is_empty() {
            let removed = std::mem::take(&mut self.deferred_removals);
            state.record_removed_nodes(&removed);
        }
    }

    /// Stores the state of a framed root again, or releases it when the root
    /// was removed during its own frame.
    fn finish_root(&mut self, root_id: NodeId, mut state: RootState, alive: bool) {
        self.framing = false;
        self.apply_deferred_removals(&mut state);
        let removals = std::mem::take(&mut self.presence_removals);
        state
            .presence_exits
            .retain(|exit| !removals.contains(&exit.fragment));
        let exit_removals = std::mem::take(&mut self.exit_removals);
        state
            .exit_watches
            .retain(|watch| !exit_removals.contains(&watch.node));
        if let Some(extra) = self.roots.remove(&root_id) {
            state.presence_exits.extend(extra.presence_exits);
        }
        if alive {
            self.roots.insert(root_id, state);
        } else {
            self.orphan_state(state);
        }
    }
}

impl RootState {
    /// Returns the laid-out text of a node and, for rich text, the source node
    /// of each span.
    pub(crate) fn text_layout(&self, id: NodeId) -> Option<(&Rc<dyn TextLayout>, &[NodeId])> {
        let cached = self.text_layouts.get(&id)?;
        Some((cached.layout.as_ref()?, &cached.span_nodes))
    }

    /// Returns the selection rectangles of a text layout owner.
    fn highlight_rects(&self, id: NodeId, layout: &dyn TextLayout, origin: Point) -> Vec<Rect> {
        self.highlights
            .get(&id)
            .into_iter()
            .flatten()
            .flat_map(|range| layout.selection_rects(range.clone()))
            .map(|rect| rect.translate(origin))
            .collect()
    }

    /// Returns whether removed layout or accessibility nodes still need to be
    /// reported in a frame output.
    pub(crate) fn has_cleanup_work(&self) -> bool {
        !self.pending_layout_removals.is_empty() || !self.access_removed.is_empty()
    }

    /// Drops all per-node pipeline state for the removed `subtree`, including
    /// pending `Presence` exits whose fragment was removed.
    fn record_removed_nodes(&mut self, subtree: &[NodeId]) {
        for id in subtree {
            if let Some(layout_id) = self.layout_ids.remove(id) {
                self.layout_states.remove(&layout_id);
                self.layout_nodes.remove(&layout_id);
                self.pending_layout_removals.push(layout_id);
            }
            self.text_layouts.remove(id);
            self.text_touched.remove(id);
            self.rich_geometry.remove(id);
            self.highlights.remove(id);
            self.canvas.remove(id);
            self.resize_notified.remove(id);
            self.animations.remove(id);
            if self.caret.as_ref().is_some_and(|caret| caret.node == *id) {
                self.caret = None;
            }
            if self.access_nodes.remove(id).is_some() {
                self.access_removed.push(*id);
            }
        }
        self.presence_exits
            .retain(|exit| !subtree.contains(&exit.fragment));
    }
}

#[derive(Clone, Copy)]
struct AbsoluteLayout {
    rect: Rect,
    content_size: Size,
    padding: Insets,
    border: Insets,
}

#[derive(Default)]
pub(crate) struct RootState {
    layout_ids: FastMap<NodeId, LayoutId>,
    layout_states: FastMap<LayoutId, LayoutNodeState>,
    layout_nodes: FastMap<LayoutId, NodeId>,
    root_layout: Option<LayoutId>,
    synthetic_root: Option<LayoutId>,
    text_layouts: FastMap<NodeId, CachedText>,
    /// Text nodes whose sized variants were touched during this frame.
    text_touched: FastSet<NodeId>,
    rich_geometry: FastMap<NodeId, CachedRichGeometry>,
    canvas: FastMap<NodeId, CachedCanvas>,
    /// Last (content size, border-box size, scale bits) notified to each
    /// node's resize handlers.
    resize_notified: FastMap<NodeId, (Size, Size, u32)>,
    /// Caret blink state of the focused editor node.
    caret: Option<CaretState>,
    pending_layout_removals: Vec<LayoutId>,
    last_size: Option<Size>,
    last_scale: Option<f32>,
    /// The timestamp of the last frame, so removals between frames can
    /// sample animation velocities at a meaningful time.
    pub(crate) last_now: Option<Instant>,
    scene: Option<Scene>,
    cursor: Cursor,
    ime_area: Option<Rect>,
    access_nodes: FastMap<NodeId, AccessNode>,
    access_removed: Vec<NodeId>,
    last_access_focus: Option<NodeId>,
    snapshot: Option<PipelineSnapshot>,
    interaction: InteractionStyle,
    pub(crate) animations: FastMap<NodeId, NodeAnimations>,
    animation_order: Vec<NodeId>,
    /// Pending `Presence` exits checked once per frame after the animation
    /// step.
    pub(crate) presence_exits: Vec<PresenceExit>,
    /// Pending `For`/`Show`/`Switch` item exits checked once per frame after
    /// the animation step.
    pub(crate) exit_watches: Vec<crate::tree::ExitWatch>,
    /// Set by `step_animations`: true when any animation is past its delay and
    /// still running, meaning frames must keep coming.
    pub(crate) animations_active: bool,
    /// Frame request generation this root was last framed at.
    pub(crate) framed_generation: u64,
    /// Forces one more frame for this root, for example after a Presence
    /// warmup frame that was just cleared.
    pub(crate) pending_frame: bool,
    /// Scroll revision last published into the shared bounds snapshot.
    published_scroll_revision: u64,
    /// Selected byte ranges per text layout owner.
    pub(crate) highlights: FastMap<NodeId, Vec<std::ops::Range<usize>>>,
    /// Paint bounds memoized across frames; see [`PaintBounds`].
    paint_bounds: PaintBounds,
    /// Cached node list of this root in document order, rebuilt only when the
    /// tree structure revision changes.
    ids: Rc<Vec<NodeId>>,
    /// Membership set of [`RootState::ids`].
    set: Rc<FastSet<NodeId>>,
    /// Tree structure revision the cached list was built at.
    ids_revision: u64,
    /// Nodes whose `repainted_last_frame` flag is set. The next painted frame
    /// resets the flags of the nodes it does not repaint from this set, so
    /// neither frame walks the whole subtree for the bookkeeping.
    repainted: FastSet<NodeId>,
}

struct LayoutNodeState {
    /// Style the engine node was last synced from. The same allocation means
    /// the style is unchanged and needs no field comparison.
    synced: Rc<ComputedStyle>,
    children: Vec<LayoutId>,
}

struct CachedTextVariant {
    key: TextLayoutKey,
    size: Size,
    layout: Option<Rc<dyn TextLayout>>,
}

struct CachedText {
    /// The explicitly selected final layout used by paint and geometry.
    key: TextLayoutKey,
    size: Size,
    layout: Option<Rc<dyn TextLayout>>,
    /// Source text node of each span, in document order (empty for non-rich
    /// text nodes and editor placeholders).
    span_nodes: Vec<NodeId>,
    /// Sized results retained while layout tries different sizing modes.
    variants: Vec<CachedTextVariant>,
    /// Last definite width requested, retained when trimming between frames.
    last_definite_width: Option<f32>,
}

/// Compares the paragraph settings that share sized variants. Overflow is
/// excluded because min-content measurement forces `Clip` while the final
/// painted width may use ellipsis; the full variant key still distinguishes
/// those layouts.
fn same_paragraph_content(a: &ParagraphStyle, b: &ParagraphStyle) -> bool {
    a.align == b.align
        && a.max_lines == b.max_lines
        && a.line_height == b.line_height
        && a.white_space == b.white_space
        && a.tabular_numbers == b.tabular_numbers
}

/// Compares the content and paragraph settings that share sized variants.
fn same_text_content(a: &TextLayoutKey, b: &TextLayoutKey) -> bool {
    a.spans == b.spans && a.scale == b.scale && same_paragraph_content(&a.paragraph, &b.paragraph)
}

impl CachedText {
    fn new(
        key: TextLayoutKey,
        size: Size,
        layout: Option<Rc<dyn TextLayout>>,
        span_nodes: Vec<NodeId>,
    ) -> Self {
        let last_definite_width = key.max_width;
        let variant = CachedTextVariant {
            key: key.clone(),
            size,
            layout: layout.clone(),
        };
        Self {
            key,
            size,
            layout,
            span_nodes,
            variants: vec![variant],
            last_definite_width,
        }
    }

    /// Whether a request belongs to this cache generation. Full paragraph
    /// settings remain part of each variant key.
    fn same_content(&self, key: &TextLayoutKey) -> bool {
        same_text_content(&self.key, key)
    }

    fn find(&self, key: &TextLayoutKey) -> Option<&CachedTextVariant> {
        self.variants.iter().find(|variant| variant.key == *key)
    }

    fn note_width(&mut self, width: Option<f32>) {
        if width.is_some() {
            self.last_definite_width = width;
        }
    }

    fn insert_variant(
        &mut self,
        key: TextLayoutKey,
        size: Size,
        layout: Option<Rc<dyn TextLayout>>,
    ) {
        self.note_width(key.max_width);
        if let Some(existing) = self.variants.iter_mut().find(|variant| variant.key == key) {
            existing.size = size;
            existing.layout = layout.clone();
            if self.key == key {
                self.size = size;
                self.layout = layout;
            }
            return;
        }
        self.variants.push(CachedTextVariant { key, size, layout });
    }

    /// Selects the layout that paint, selection, and rich geometry must read.
    fn activate(&mut self, key: &TextLayoutKey) -> bool {
        let Some((key, size, layout)) = self
            .find(key)
            .map(|variant| (variant.key.clone(), variant.size, variant.layout.clone()))
        else {
            return false;
        };
        self.note_width(key.max_width);
        self.key = key;
        self.size = size;
        self.layout = layout;
        true
    }

    /// Keeps the intrinsic sizes, the last definite width, and the active
    /// painted layout. No variants are evicted while a frame is running.
    fn trim(&mut self) {
        let paragraph = self.key.paragraph.clone();
        let last_definite = self.last_definite_width;
        self.variants.retain(|variant| {
            same_paragraph_content(&paragraph, &variant.key.paragraph)
                && (variant.key.max_width.is_none()
                    || variant.key.max_width == Some(0.0)
                    || (last_definite.is_some() && variant.key.max_width == last_definite))
        });
        if self.variants.is_empty() {
            self.variants.push(CachedTextVariant {
                key: self.key.clone(),
                size: self.size,
                layout: self.layout.clone(),
            });
        }
    }
}

/// Most nodes a layout pass refreshes selectively. Larger change sets walk the
/// whole subtree, which costs less than collecting the affected paths.
const SELECTIVE_REFRESH_LIMIT: usize = 64;

fn trim_text_layouts(state: &mut RootState) {
    for id in state.text_touched.drain() {
        if let Some(cached) = state.text_layouts.get_mut(&id) {
            cached.trim();
        }
    }
}

/// Boxes of the inline nodes of one rich text, relative to its content origin.
///
/// Kept apart from [`CachedText`], which stores several sized results while
/// the layout engine tries different widths.
struct CachedRichGeometry {
    /// Layout the boxes were computed from. Holding it keeps the pointer
    /// comparison valid.
    layout: Rc<dyn TextLayout>,
    span_nodes: Vec<NodeId>,
    inline_nodes: Vec<InlineNode>,
    /// Selection rectangles of every span of the layout.
    span_rects: Vec<Vec<Rect>>,
    boxes: Vec<InlineBoxes>,
}

/// What the geometry of a rich text reads from one inline node.
#[derive(Clone, Copy, PartialEq)]
struct InlineNode {
    id: NodeId,
    parent: Option<NodeId>,
    hidden: bool,
    padding: (f32, f32),
}

/// Bounds of an inline node and its line fragments relative to these bounds.
struct InlineBoxes {
    id: NodeId,
    bounds: Rect,
    fragments: Vec<Rect>,
}

/// Cached canvas draw output for one node.
struct CachedCanvas {
    /// Content size the draw closure was called with.
    size: Size,
    /// Scale factor the items were shaped at.
    scale: f32,
    /// Invalidation generation the commands were recorded at.
    generation: u64,
    /// Recorded draw commands.
    commands: Vec<CanvasCommand>,
    /// Scene items in content-local coordinates.
    items: Vec<SceneItem>,
}

/// Blink state of the caret in the focused editor node.
///
/// The caret blinks with a one-second period (500 ms visible, 500 ms hidden)
/// measured from `epoch`, which resets when the focused editor node changes.
/// Frames are only requested at phase toggles, so an unfocused tree never
/// renders caret frames.
struct CaretState {
    node: NodeId,
    epoch: Instant,
    visible: bool,
    /// Text and selection at the epoch; any change restarts the blink phase
    /// so the caret is visible while the user types or moves.
    text: String,
    selection: TextSelection,
}

/// Caret blink period in milliseconds.
const CARET_BLINK_MS: u128 = 1000;

/// Returns whether the node's editor currently shows a caret: the editor
/// exists, the selection is collapsed, and no IME preedit hides the cursor.
fn editor_caret_showable(node: &Node) -> bool {
    if node.computed_style.display == Display::None {
        return false;
    }
    let Some(editor) = node.editor() else {
        return false;
    };
    let editor = editor.borrow();
    if editor
        .preedit()
        .is_some_and(|preedit| preedit.cursor.is_none())
    {
        return false;
    }
    editor.selection().is_collapsed()
}

/// Returns the caret visibility phase at `now` for an epoch.
fn caret_phase(epoch: Instant, now: Instant) -> bool {
    let elapsed = now.saturating_duration_since(epoch).as_millis();
    (elapsed % CARET_BLINK_MS) < CARET_BLINK_MS / 2
}

/// Returns the instant of the next caret phase toggle.
fn caret_next_toggle(epoch: Instant, now: Instant) -> Instant {
    let half = CARET_BLINK_MS / 2;
    let elapsed = now.saturating_duration_since(epoch).as_millis();
    let remaining = half - (elapsed % half);
    now + Duration::from_millis(remaining as u64)
}

#[derive(Clone, PartialEq)]
struct SpanLayoutKey {
    text: String,
    style: TextStyle,
    padding_left: f32,
    padding_right: f32,
}

#[derive(Clone, PartialEq)]
struct TextLayoutKey {
    spans: Vec<SpanLayoutKey>,
    paragraph: ParagraphStyle,
    max_width: Option<f32>,
    scale: f32,
}

#[derive(Clone)]
enum CachedPaint {
    Direct(Vec<SceneItem>),
    Layered(Layer),
}

#[derive(Clone, Copy, PartialEq)]
struct PipelineSnapshot {
    focused: Option<NodeId>,
    focus_visible: bool,
    hovered: Option<NodeId>,
    pressed: Option<NodeId>,
    dark: bool,
    reduced_motion: bool,
    font_scale: f32,
    window_width: f32,
}

impl PipelineSnapshot {
    /// Returns whether both snapshots agree on everything outside pointer and
    /// focus state. These inputs can affect the style of any node, so a change
    /// restyles the whole root.
    fn same_environment(&self, other: &Self) -> bool {
        self.dark == other.dark
            && self.reduced_motion == other.reduced_motion
            && self.font_scale == other.font_scale
            && self.window_width == other.window_width
    }
}

/// Pointer and focus state the styles of a root were last resolved with.
#[derive(Default)]
struct InteractionStyle {
    /// The hovered node and its ancestors.
    hover_chain: FastSet<NodeId>,
    /// The pressed node and its ancestors.
    active_chain: FastSet<NodeId>,
    focused: Option<NodeId>,
    focus_visible: bool,
}

impl InteractionStyle {
    /// Builds the state for `snapshot` and marks exactly the nodes whose
    /// `hover`, `active`, `focus`, `focus-visible` or `group-hover` condition
    /// changed since `previous` for style resolution.
    fn refresh(tree: &mut UiTree, previous: &Self, snapshot: &PipelineSnapshot) -> Self {
        let next = Self {
            hover_chain: ancestor_chain(tree, snapshot.hovered),
            active_chain: ancestor_chain(tree, snapshot.pressed),
            focused: snapshot.focused,
            focus_visible: snapshot.focus_visible,
        };
        for id in previous.hover_chain.symmetric_difference(&next.hover_chain) {
            tree.mark_node_dirty(*id, DirtyFlags::STYLE);
            // `group-hover` reaches every descendant of a hovered group.
            if tree.node(*id).is_some_and(node_is_group) {
                for member in collect_subtree_ids(tree, *id) {
                    tree.mark_node_dirty(member, DirtyFlags::STYLE);
                }
            }
        }
        for id in previous
            .active_chain
            .symmetric_difference(&next.active_chain)
        {
            tree.mark_node_dirty(*id, DirtyFlags::STYLE);
        }
        if previous.focused != next.focused || previous.focus_visible != next.focus_visible {
            for id in previous.focused.into_iter().chain(next.focused) {
                tree.mark_node_dirty(id, DirtyFlags::STYLE);
            }
        }
        next
    }
}

pub(crate) fn run_frame(
    tree: &mut UiTree,
    services: &mut FrameServices<'_>,
    size: Size,
    scale: f32,
    now: Instant,
) -> FrameOutput {
    run_frame_root(tree, None, services, size, scale, now)
}

pub(crate) fn run_frame_root(
    tree: &mut UiTree,
    root: Option<NodeId>,
    services: &mut FrameServices<'_>,
    size: Size,
    scale: f32,
    now: Instant,
) -> FrameOutput {
    // The first frame starts the clock that endless keyframe animations
    // without a delay align to. It lives once per tree, not per root, so the
    // document and the overlay root share one phase.
    if tree.pipeline.animation_epoch.is_none() {
        tree.pipeline.animation_epoch = Some(now);
    }
    tree.begin_frame();
    tree.run_due_timers(now);
    tree.apply_requests();
    let scroll_wakeup = tree.step_selection_scroll(now);
    if root.is_none() && tree.overlay_has_work() {
        let initial_force = tree.force_frame;
        let initial_force_changed = tree.force_frame_changed;
        let main = frame_single_root(tree, services, size, scale, now, None);
        let main_force = tree.force_frame;
        let main_force_changed = tree.force_frame_changed;
        tree.sync_overlay_dirty(size);
        let overlay_root = tree.overlay_root;
        let (overlay, overlay_force, overlay_force_changed) = match overlay_root {
            Some(root_id) => {
                // Let the overlay root see the frame request too, but keep the
                // force state each root leaves behind so neither run clears a
                // forced frame requested by the other.
                tree.force_frame = initial_force;
                tree.force_frame_changed = initial_force_changed;
                let output = frame_single_root(tree, services, size, scale, now, Some(root_id));
                (output, tree.force_frame, tree.force_frame_changed)
            }
            None => (FrameOutput::default(), false, false),
        };
        tree.force_frame = main_force || overlay_force;
        tree.force_frame_changed = main_force_changed || overlay_force_changed;
        tree.end_frame();
        let mut output = merge_frame_outputs(main, overlay);
        let timer_wakeup = tree
            .next_timer_wakeup()
            .into_iter()
            .chain(scroll_wakeup)
            .min();
        output.next_wakeup = match (output.next_wakeup, timer_wakeup) {
            (Some(left), Some(right)) => Some(left.min(right)),
            (left, right) => left.or(right),
        };
        return output;
    }
    let mut output = frame_single_root(tree, services, size, scale, now, root);
    tree.end_frame();
    let timer_wakeup = tree
        .next_timer_wakeup()
        .into_iter()
        .chain(scroll_wakeup)
        .min();
    output.next_wakeup = match (output.next_wakeup, timer_wakeup) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (left, right) => left.or(right),
    };
    output
}

fn frame_single_root(
    tree: &mut UiTree,
    services: &mut FrameServices<'_>,
    size: Size,
    scale: f32,
    now: Instant,
    root: Option<NodeId>,
) -> FrameOutput {
    let selected = match root {
        Some(id) => Some(id),
        None => tree.roots.first().copied(),
    };
    let Some(root_id) = selected.filter(|id| tree.node(*id).is_some()) else {
        if let Some(missing) = root
            && let Some(state) = tree.pipeline.roots.remove(&missing)
        {
            tree.pipeline.orphan_state(state);
        }
        let orphans = std::mem::take(&mut tree.pipeline.orphan_layout_removals);
        for layout_id in orphans {
            services.layout.remove_node(layout_id);
        }
        tree.pipeline.orphan_access_removals.clear();
        tree.force_frame = false;
        tree.force_frame_changed = false;
        return FrameOutput::default();
    };
    let mut state = tree.pipeline.begin_root(root_id);
    let output = frame_root_inner(tree, &mut state, services, root_id, size, scale, now);
    state.framed_generation = tree.shared.borrow().frame_begin_generation;
    let alive = tree.node(root_id).is_some();
    tree.pipeline.finish_root(root_id, state, alive);
    output
}

fn merge_frame_outputs(main: FrameOutput, overlay: FrameOutput) -> FrameOutput {
    let FrameOutput {
        changed,
        mut scene,
        mut a11y,
        next_wakeup,
        cursor,
        ime_area,
    } = main;
    let FrameOutput {
        changed: overlay_changed,
        scene: overlay_scene,
        a11y: overlay_a11y,
        next_wakeup: overlay_wakeup,
        cursor: overlay_cursor,
        ime_area: overlay_ime,
    } = overlay;
    // Layers without items or clips draw nothing. Appending them would copy
    // the whole main scene through Arc::make_mut for no visual change, so
    // they are skipped: an overlay whose menus are all closed merges for
    // free instead of deep-copying the main scene every frame.
    for layer in overlay_scene.layers() {
        if layer.items.is_empty() && layer.clips.is_empty() {
            continue;
        }
        scene.push_layer(layer.clone());
    }
    a11y.nodes.extend(overlay_a11y.nodes);
    a11y.moved.extend(overlay_a11y.moved);
    a11y.removed.extend(overlay_a11y.removed);
    // One place decides the merged focus: a newly focused node beats a
    // cleared focus, and a clear in either root only wins when neither root
    // reports a focused node.
    let focus = overlay_a11y.focus.or(a11y.focus);
    if let Some(focus) = focus {
        a11y.focus = Some(focus);
        a11y.focus_cleared = false;
    } else {
        a11y.focus = None;
        a11y.focus_cleared = a11y.focus_cleared || overlay_a11y.focus_cleared;
    }
    let next_wakeup = match (next_wakeup, overlay_wakeup) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (left, right) => left.or(right),
    };
    let cursor = if overlay_cursor != Cursor::Default {
        overlay_cursor
    } else {
        cursor
    };
    let ime_area = overlay_ime.or(ime_area);
    FrameOutput {
        changed: changed || overlay_changed,
        scene,
        a11y,
        next_wakeup,
        cursor,
        ime_area,
    }
}

fn frame_root_inner(
    tree: &mut UiTree,
    state: &mut RootState,
    services: &mut FrameServices<'_>,
    root: NodeId,
    size: Size,
    scale: f32,
    now: Instant,
) -> FrameOutput {
    trim_text_layouts(state);
    // The node list of a root only changes when the tree structure changes,
    // so it is cached per root and rebuilt solely at a new revision. A fresh
    // root state has an empty list, which never matches a live root.
    if state.ids_revision != tree.structure_revision || state.ids.is_empty() {
        state.ids = Rc::new(collect_subtree_ids(tree, root));
        state.set = Rc::new(state.ids.iter().copied().collect());
        state.ids_revision = tree.structure_revision;
    }
    let mut subtree_ids = Rc::clone(&state.ids);
    let mut subtree_set = Rc::clone(&state.set);
    state.last_now = Some(now);

    let mut snapshot = PipelineSnapshot {
        focused: tree.focus.focused().filter(|id| subtree_set.contains(id)),
        focus_visible: tree.focus.focus_visible(),
        hovered: tree.hovered.filter(|id| subtree_set.contains(id)),
        pressed: tree.pressed.filter(|id| subtree_set.contains(id)),
        dark: tree.dark_mode,
        reduced_motion: tree.reduced_motion,
        font_scale: tree.font_scale,
        window_width: size.width,
    };
    let snapshot_changed = state.snapshot != Some(snapshot);
    if snapshot_changed {
        let previous = state.snapshot;
        if previous.is_none_or(|previous| !previous.same_environment(&snapshot)) {
            for id in subtree_ids.iter() {
                tree.mark_node_dirty(*id, DirtyFlags::STYLE);
            }
        }
        if let Some(previous) = previous {
            if previous.focused != snapshot.focused {
                if let Some(old) = previous.focused
                    && subtree_set.contains(&old)
                {
                    tree.mark_node_dirty(old, DirtyFlags::ACCESS);
                }
                if let Some(new) = snapshot.focused {
                    tree.mark_node_dirty(new, DirtyFlags::ACCESS);
                }
            }
        } else if let Some(new) = snapshot.focused {
            tree.mark_node_dirty(new, DirtyFlags::ACCESS);
        }
        state.snapshot = Some(snapshot);
    }

    let dirty_before_caret = tree.dirty_nodes.iter().any(|id| {
        subtree_set.contains(id)
            && tree
                .node(*id)
                .is_some_and(|node| !node.dirty.is_empty() || node.paint_subtree_dirty)
    });

    // Caret blink: track the focused editor node, repaint on phase toggles, and
    // report the next toggle as the frame wakeup. Without a focused editor that
    // shows a caret there is no wakeup, so an idle tree renders no frames.
    let caret_node = snapshot
        .focused
        .filter(|id| tree.node(*id).is_some_and(editor_caret_showable));
    let mut caret_moved = false;
    let mut caret_paint_dirty = false;
    let mut caret_real_change = false;
    let caret_wakeup = if let Some(id) = caret_node {
        let editor = tree.node(id).and_then(|node| node.editor());
        let reset = state.caret.as_ref().is_none_or(|caret| {
            caret.node != id
                || editor.as_ref().is_some_and(|editor| {
                    let editor = editor.borrow();
                    editor.selection() != caret.selection || editor.text() != caret.text
                })
        });
        if reset {
            caret_moved = true;
            caret_paint_dirty = true;
            caret_real_change = true;
            // The text is copied only when the caret restarts, not every frame.
            let (text, selection) = editor
                .map(|editor| {
                    let editor = editor.borrow();
                    (editor.text().to_string(), editor.selection())
                })
                .unzip();
            state.caret = Some(CaretState {
                node: id,
                epoch: now,
                visible: true,
                text: text.unwrap_or_default(),
                selection: selection.unwrap_or_default(),
            });
            tree.mark_node_dirty(id, DirtyFlags::PAINT);
        } else if let Some(caret) = &mut state.caret {
            let phase = caret_phase(caret.epoch, now);
            if phase != caret.visible {
                caret.visible = phase;
                caret_paint_dirty = true;
                tree.mark_node_dirty(id, DirtyFlags::PAINT);
            }
        }
        let epoch = state.caret.as_ref().map(|caret| caret.epoch).unwrap_or(now);
        Some(caret_next_toggle(epoch, now))
    } else {
        if let Some(caret) = state.caret.take() {
            caret_paint_dirty = true;
            caret_real_change = true;
            tree.mark_node_dirty(caret.node, DirtyFlags::PAINT);
        }
        None
    };

    let any_dirty = dirty_before_caret || caret_paint_dirty;
    let animations_running = state
        .animations
        .values()
        .any(|anims| anims.is_animating(now));
    // A Presence exit whose subtree contains animation state on another root
    // (for example an overlay fade) must still be processed by the root that
    // owns the exit once those animations are idle.
    let presence_exit_ready = state.presence_exits.iter().any(|exit| {
        if exit.warmup {
            return true;
        }
        if exit.desired.get() {
            return false;
        }
        let child = exit.current.borrow().as_ref().copied();
        match child {
            Some(id) if tree.node(id).is_some() && tree.node(exit.fragment).is_some() => {
                subtree_animations_idle_at(tree, state, id, now)
            }
            _ => true,
        }
    });
    let changed = snapshot_changed
        || tree.force_frame
        || state.pending_frame
        || any_dirty
        || presence_exit_ready
        || state.scene.is_none()
        || !state.pending_layout_removals.is_empty()
        || !tree.pipeline.orphan_layout_removals.is_empty()
        || !state.access_removed.is_empty()
        || !tree.pipeline.orphan_access_removals.is_empty();
    let mut reported_changed = snapshot_changed
        || (tree.force_frame && tree.force_frame_changed)
        || state.pending_frame
        || dirty_before_caret
        || caret_real_change
        || presence_exit_ready
        || state.scene.is_none()
        || !state.pending_layout_removals.is_empty()
        || !tree.pipeline.orphan_layout_removals.is_empty()
        || !state.access_removed.is_empty()
        || !tree.pipeline.orphan_access_removals.is_empty();
    // `animations_active` was set by the previous frame's `step_animations`.
    // When true, this frame must run `step_animations` again to sample the
    // animations and clean up finished ones; otherwise the flag would stay
    // stale and `needs_frame()` would never return to idle.
    if !changed && !animations_running && !state.animations_active {
        // No arriving node claimed the shared-element records left by
        // removals; drop them so a later mount does not fly from stale bounds.
        tree.shared_elements.clear();
        #[cfg(debug_assertions)]
        {
            debug_check_subtree_cache(tree, root, subtree_ids.as_slice());
            debug_check_dirty_list(tree);
            debug_check_incremental_indexes(tree, state, subtree_ids.as_slice());
        }
        return FrameOutput {
            changed: false,
            scene: state.scene.clone().unwrap_or_default(),
            a11y: AccessUpdate::default(),
            next_wakeup: caret_wakeup,
            cursor: state.cursor,
            ime_area: state.ime_area,
        };
    }
    state.pending_frame = false;
    // Without a change the frame only samples running animations. Work that an
    // idle frame does not do then has nothing to find either, unless the frame
    // itself changes something along the way.
    let only_animations = !changed && state.presence_exits.is_empty();
    let start_scroll_revision = tree.scroll_revision();

    // Animation stepping and presence exits run once per frame, after the
    // first style resolution (they detect changed transition targets in the
    // freshly resolved ComputedStyle), not once per pass.
    let mut anim_wakeup: Option<Instant> = None;
    let mut presence_warmup_cleared = false;
    let mut transform_settled = false;
    // Window resize or scale change: layout motion records a fresh baseline
    // instead of animating from the old bounds. Captured before the loop,
    // which updates last_size and last_scale when layout runs.
    let environment_changed = state.last_size != Some(size) || state.last_scale != Some(scale);
    reported_changed |= environment_changed;

    // Tailwind's preflight sets line-height 1.5 on the root element; nodes
    // without their own text-* or leading-* class inherit this multiplier.
    let root_inherited = ComputedStyle {
        line_height: LineHeight::Multiplier(1.5),
        ..ComputedStyle::default()
    };

    // Layout loop: style -> layout -> content sizes -> clamping -> publish
    // metrics and sizes -> flush effects -> apply requests. Repeat while this
    // produced new style or layout work, at most 4 passes. Paint runs once
    // with the final state after the loop.
    const MAX_LAYOUT_PASSES: usize = 4;
    let mut pass = 0;
    let mut work_remaining = true;
    let mut structure_changed = false;
    let mut layout_ran = false;
    while pass < MAX_LAYOUT_PASSES && work_remaining {
        pass += 1;
        work_remaining = false;
        // Effects of the previous pass may have removed nodes; this pass then
        // frees their layout nodes as well.
        tree.pipeline.apply_deferred_removals(state);

        if !only_animations || pass > 1 {
            state.interaction = InteractionStyle::refresh(tree, &state.interaction, &snapshot);
            #[cfg(debug_assertions)]
            let style_before =
                check_incremental_paths().then(|| debug_style_snapshot(tree, &subtree_ids));
            #[cfg(debug_assertions)]
            let style_paths = if tree.force_full_pipeline {
                subtree_set.as_ref().clone()
            } else {
                style_dirty_paths(tree, &subtree_set)
            };
            #[cfg(not(debug_assertions))]
            let style_paths = style_dirty_paths(tree, &subtree_set);
            let style_ctx = StyleCtx::new(&state.interaction, &snapshot, &style_paths);
            resolve_style_tree(tree, root, &root_inherited, false, false, false, &style_ctx);
            #[cfg(debug_assertions)]
            if let Some(before) = &style_before {
                debug_check_style_paths(tree, before, &style_paths);
            }
        }
        if tree.clear_invalid_focus(&subtree_set) {
            snapshot.focused = tree.focus.focused().filter(|id| subtree_set.contains(id));
            snapshot.focus_visible = tree.focus.focus_visible();
            state.snapshot = Some(snapshot);
            state.interaction = InteractionStyle::refresh(tree, &state.interaction, &snapshot);
            #[cfg(debug_assertions)]
            let style_before =
                check_incremental_paths().then(|| debug_style_snapshot(tree, &subtree_ids));
            #[cfg(debug_assertions)]
            let style_paths = if tree.force_full_pipeline {
                subtree_set.as_ref().clone()
            } else {
                style_dirty_paths(tree, &subtree_set)
            };
            #[cfg(not(debug_assertions))]
            let style_paths = style_dirty_paths(tree, &subtree_set);
            let style_ctx = StyleCtx::new(&state.interaction, &snapshot, &style_paths);
            resolve_style_tree(tree, root, &root_inherited, false, false, false, &style_ctx);
            #[cfg(debug_assertions)]
            if let Some(before) = &style_before {
                debug_check_style_paths(tree, before, &style_paths);
            }
        }
        // Focus moves queued by `Switch` branch changes run once the branch
        // subtree has been style-resolved, so focus targets are chosen
        // against current styles (a freshly unhidden keep-alive branch still
        // carries stale `display: none` before this point).
        tree.process_branch_focus_requests(&subtree_set);
        tree.apply_overlay_constraints(size);

        // Overlay content that is currently measured naturally (position
        // dropped for a re-measure) must not write the unconstrained layout
        // back into the tree: bounds, clamping, publishing and caret scrolling
        // keep using the last constrained state until the constrained layout
        // for the new position has run.
        let mut natural_skip = FastSet::default();
        let mut measuring_content = Vec::new();
        if tree.overlay_root == Some(root) {
            measuring_content = tree.natural_measuring_content();
            for content in &measuring_content {
                let mut ids = Vec::new();
                tree.collect_subtree(*content, &mut ids);
                natural_skip.extend(ids);
            }
        }

        if pass == 1 {
            let motion_ids = motion_candidate_ids(tree, state, &subtree_ids);
            let (wakeup, settled) =
                step_animations(tree, state, &motion_ids, &subtree_set, only_animations, now);
            anim_wakeup = wakeup;
            transform_settled = settled;
            presence_warmup_cleared = process_presence_exits(tree, state, now);
            if process_exit_watches(tree, state, now) {
                presence_warmup_cleared = true;
            }
        }

        let has_orphans = !tree.pipeline.orphan_layout_removals.is_empty();
        let layout_dirty = state.root_layout.is_none()
            || !state.pending_layout_removals.is_empty()
            || has_orphans
            || state.last_size != Some(size)
            || state.last_scale != Some(scale)
            || tree.dirty_nodes.iter().any(|id| {
                subtree_set.contains(id)
                    && tree.node(*id).is_some_and(|node| {
                        node.layout_style_dirty
                            || node
                                .dirty
                                .intersects(DirtyFlags::LAYOUT | DirtyFlags::CHILDREN)
                    })
            });

        layout_ran |= layout_dirty;
        if layout_dirty {
            let mut orphans = std::mem::take(&mut tree.pipeline.orphan_layout_removals);
            let root_is_fragment = tree.node(root).is_some_and(|node| node.is_fragment());
            #[cfg(debug_assertions)]
            let force_full_pipeline = tree.force_full_pipeline;
            #[cfg(not(debug_assertions))]
            let force_full_pipeline = false;
            // Removing a node marks its old parent CHILDREN dirty, so removals
            // are on the dirty paths and need no pass over the whole tree.
            let incremental = !force_full_pipeline
                && state.root_layout.is_some()
                && state.last_size == Some(size)
                && state.last_scale == Some(scale)
                && natural_skip.is_empty();
            let layout_paths = incremental.then(|| layout_dirty_paths(tree, &subtree_set));
            #[cfg(debug_assertions)]
            let sync_before = check_incremental_paths().then(|| debug_layout_sync_snapshot(state));
            let root_layout_id = {
                let mut sync = LayoutSync {
                    tree,
                    state,
                    engine: &mut *services.layout,
                    layout_paths: layout_paths.as_ref(),
                };
                if root_is_fragment {
                    let children = sync.tree.effective_children(root);
                    let single = children.len() == 1;
                    let mut desired = Vec::new();
                    for child in children {
                        if sync.tree.node(child).is_some() {
                            let layout_id = if single {
                                sync.sync_root_node(child, size)
                            } else {
                                sync.sync_node(child)
                            };
                            if let Some(layout_id) = layout_id {
                                desired.push(layout_id);
                            }
                        }
                    }
                    if desired.len() == 1 {
                        if let Some(synthetic) = sync.state.synthetic_root.take() {
                            sync.state.layout_states.remove(&synthetic);
                            sync.state.pending_layout_removals.push(synthetic);
                        }
                        desired[0]
                    } else {
                        let mut root_style = ComputedStyle::default();
                        stretch_root_style(&mut root_style, size);
                        let synthetic = match sync.state.synthetic_root {
                            Some(existing) if sync.state.layout_states.contains_key(&existing) => {
                                if let Some(state) = sync.state.layout_states.get_mut(&existing)
                                    && layout_styles_differ(&state.synced, &root_style)
                                {
                                    sync.engine.update_node(existing, &root_style);
                                    state.synced = Rc::new(root_style);
                                }
                                existing
                            }
                            _ => {
                                let id = sync.engine.create_node(&root_style);
                                sync.state.layout_states.insert(
                                    id,
                                    LayoutNodeState {
                                        synced: Rc::new(root_style),
                                        children: Vec::new(),
                                    },
                                );
                                sync.state.synthetic_root = Some(id);
                                id
                            }
                        };
                        sync.set_children_if_changed(synthetic, &desired);
                        synthetic
                    }
                } else {
                    if let Some(synthetic) = sync.state.synthetic_root.take() {
                        sync.state.layout_states.remove(&synthetic);
                        sync.state.pending_layout_removals.push(synthetic);
                    }
                    match sync.sync_root_node(root, size) {
                        Some(layout_id) => layout_id,
                        None => {
                            tree.pipeline.orphan_layout_removals.append(&mut orphans);
                            state.root_layout = None;
                            state.last_size = Some(size);
                            state.last_scale = Some(scale);
                            return FrameOutput::default();
                        }
                    }
                }
            };
            state.root_layout = Some(root_layout_id);
            #[cfg(debug_assertions)]
            if let Some(before) = &sync_before {
                debug_check_layout_sync_paths(tree, state, before, layout_paths.as_ref());
            }

            let mut removals = Vec::new();
            removals.append(&mut state.pending_layout_removals);
            removals.append(&mut orphans);
            let mut seen = FastSet::default();
            for layout_id in removals {
                if seen.insert(layout_id) {
                    services.layout.remove_node(layout_id);
                }
            }

            let output = {
                let tree_ref: &UiTree = tree;
                let layout_nodes = &state.layout_nodes;
                let text_layouts = &mut state.text_layouts;
                let text_touched = &mut state.text_touched;
                let text: &mut dyn TextSystem = &mut *services.text;
                let layout: &mut dyn LayoutEngine = &mut *services.layout;
                layout.compute(root_layout_id, size, scale, &mut |input| {
                    measure_node(
                        tree_ref,
                        layout_nodes,
                        text_layouts,
                        text_touched,
                        text,
                        input,
                        scale,
                    )
                })
            };

            let mut boxes = FastMap::default();
            collect_layout_boxes(root_layout_id, Point::ZERO, &output, state, &mut boxes);
            let mut bounds_changed = Vec::new();
            let mut parts_changed = Vec::new();
            for (layout_id, layout) in &boxes {
                let Some(node_id) = state.layout_nodes.get(layout_id).copied() else {
                    continue;
                };
                if natural_skip.contains(&node_id) {
                    // Natural measuring pass: keep the last constrained bounds
                    // and only capture the measured size for placement.
                    if measuring_content.contains(&node_id) {
                        tree.note_natural_size(node_id, layout.rect.size);
                    }
                    continue;
                }
                let mut bounds = false;
                let mut parts = false;
                if let Some(node) = tree.node_mut(node_id) {
                    if node.bounds != layout.rect {
                        node.bounds = layout.rect;
                        bounds = true;
                    }
                    if node.layout_content_size != layout.content_size
                        || node.layout_padding != layout.padding
                        || node.layout_border != layout.border
                    {
                        node.layout_content_size = layout.content_size;
                        node.layout_padding = layout.padding;
                        node.layout_border = layout.border;
                        parts = true;
                    }
                }
                if bounds || parts {
                    tree.bump_hit_revision();
                }
                if bounds {
                    bounds_changed.push(node_id);
                } else if parts {
                    parts_changed.push(node_id);
                }
            }
            for id in bounds_changed.iter().copied() {
                tree.mark_node_dirty(id, DirtyFlags::PAINT | DirtyFlags::ACCESS);
            }
            for id in parts_changed.iter().copied() {
                tree.mark_node_dirty(id, DirtyFlags::PAINT);
            }
            // Only nodes carrying dirty state can hold these flags, so the
            // dirty list replaces the walk over the whole subtree.
            let layout_dirty_nodes: Vec<NodeId> = tree
                .dirty_nodes
                .iter()
                .filter(|id| subtree_set.contains(*id))
                .copied()
                .collect();
            let mut text_candidates: FastSet<NodeId> = bounds_changed
                .iter()
                .chain(parts_changed.iter())
                .copied()
                .collect();
            text_candidates.extend(layout_dirty_nodes.iter().copied().filter(|id| {
                tree.node(*id).is_some_and(|node| {
                    node.layout_style_dirty
                        || node
                            .dirty
                            .intersects(DirtyFlags::LAYOUT | DirtyFlags::CHILDREN)
                })
            }));
            let text_changes = refresh_text_layouts(
                tree,
                state,
                services.text,
                &boxes,
                scale,
                TextRefreshScope {
                    skip: &natural_skip,
                    candidates: &text_candidates,
                    full: !incremental,
                },
            );

            let changed = std::iter::once(root)
                .chain(text_candidates.iter().copied())
                .chain(text_changes);
            let fragment_changes = refresh_derived_boxes(
                tree,
                root,
                &subtree_ids,
                &subtree_set,
                &natural_skip,
                changed,
            );
            for id in fragment_changes {
                tree.mark_node_dirty(id, DirtyFlags::PAINT | DirtyFlags::ACCESS);
            }
            for id in layout_dirty_nodes {
                tree.remove_dirty_flags(id, DirtyFlags::LAYOUT | DirtyFlags::CHILDREN);
                tree.set_layout_style_dirty(id, false);
            }
            state.last_size = Some(size);
            state.last_scale = Some(scale);
            // Children may have changed the scrollable extent; re-clamp all offsets.
            tree.clamp_all_scroll_offsets();
        }

        // A re-measured overlay settles once the constrained layout for its
        // new position ran: from here clamping, publishing and caret scrolling
        // see the real constrained geometry again.
        if tree.overlay_root == Some(root) {
            tree.settle_overlay_measuring(layout_dirty);
        }

        // Sticky offsets depend on the latest layout and clamped scroll
        // offsets, and are recomputed even when only scrolling changed.
        tree.update_sticky_offsets(root);

        if tree.overlay_root == Some(root)
            && tree.resolve_overlay_positions(size, &state.animations)
        {
            work_remaining = true;
        }

        // Typing or moving the caret scrolls it into view in every scrollable
        // ancestor. Only a caret movement triggers this, so a later wheel
        // scroll by the user is not undone until the caret moves again. While
        // the focused node sits in an overlay that is measured naturally, the
        // scroll is deferred to the pass after the constrained layout ran.
        if caret_moved {
            let focused = snapshot.focused.filter(|id| tree.node(*id).is_some());
            let deferred = focused.is_some_and(|id| tree.in_measuring_subtree(id));
            if !deferred {
                if let Some(focused) = focused
                    && let Some(rect) = caret_window_rect(tree, state, focused)
                {
                    tree.scroll_rect_into_view(focused, rect);
                }
                caret_moved = false;
            }
        }

        // Publish bounds and metrics so reactive dependents see fresh values.
        // The publish functions collect changes under the shared borrow, release
        // it, then set signals — effects run outside the borrow. Bounds are
        // only republished when layout, scroll offsets, or structure changed.
        let bounds_dirty = layout_dirty
            || structure_changed
            || state.published_scroll_revision != tree.scroll_revision();
        if bounds_dirty {
            tree.publish_bounds(root);
            state.published_scroll_revision = tree.scroll_revision();
            structure_changed = false;
        }
        tree.publish_metrics(&subtree_set);

        // Flush effects scheduled by the signal updates, then apply any requests
        // they produced (child updates, invalidations, focus, scroll). This is
        // what lets a size_signal-dependent class settle within the same frame.
        // `frame_requested` is saved and restored: apply_requests consumes it,
        // but a frame request made during a frame must survive to the next
        // frame (contract checked by frame_request_during_frame_survives_and_notifies).
        let saved_frame_requested = tree.shared.borrow().frame_requested;
        tree.apply_requests();
        {
            let mut shared = tree.shared.borrow_mut();
            shared.frame_requested = shared.frame_requested || saved_frame_requested;
        }

        // Requests may have changed the tree structure; recompute the subtree
        // only when the structure revision moved.
        if tree.structure_revision != state.ids_revision {
            let new_subtree_ids = collect_subtree_ids(tree, root);
            state.ids_revision = tree.structure_revision;
            if new_subtree_ids.as_slice() != subtree_ids.as_slice() {
                structure_changed = true;
                reported_changed = true;
                state.ids = Rc::new(new_subtree_ids);
                state.set = Rc::new(state.ids.iter().copied().collect());
                subtree_ids = Rc::clone(&state.ids);
                subtree_set = Rc::clone(&state.set);
                snapshot = PipelineSnapshot {
                    focused: tree.focus.focused().filter(|id| subtree_set.contains(id)),
                    focus_visible: tree.focus.focus_visible(),
                    hovered: tree.hovered.filter(|id| subtree_set.contains(id)),
                    pressed: tree.pressed.filter(|id| subtree_set.contains(id)),
                    dark: tree.dark_mode,
                    reduced_motion: tree.reduced_motion,
                    font_scale: tree.font_scale,
                    window_width: size.width,
                };
                state.snapshot = Some(snapshot);
                work_remaining = true;
                continue;
            }
        }
        // Applying requests can restore focus (closing or exiting a layer).
        // Refresh the snapshot so focus styling and accessibility see it in
        // this frame instead of waiting for the next one.
        let refreshed = PipelineSnapshot {
            focused: tree.focus.focused().filter(|id| subtree_set.contains(id)),
            focus_visible: tree.focus.focus_visible(),
            hovered: tree.hovered.filter(|id| subtree_set.contains(id)),
            pressed: tree.pressed.filter(|id| subtree_set.contains(id)),
            dark: tree.dark_mode,
            reduced_motion: tree.reduced_motion,
            font_scale: tree.font_scale,
            window_width: size.width,
        };
        if refreshed != snapshot {
            reported_changed = true;
            if !refreshed.same_environment(&snapshot) {
                for id in subtree_ids.iter() {
                    tree.mark_node_dirty(*id, DirtyFlags::STYLE);
                }
            }
            snapshot = refreshed;
            state.snapshot = Some(snapshot);
            // The next pass restyles the nodes the interaction change affects.
            work_remaining = true;
        }

        // Check whether this pass produced new style or layout work.
        let has_style_or_layout_work = tree.dirty_nodes.iter().any(|id| {
            subtree_set.contains(id)
                && tree.node(*id).is_some_and(|node| {
                    node.layout_style_dirty
                        || node.dirty.intersects(
                            DirtyFlags::STYLE | DirtyFlags::LAYOUT | DirtyFlags::CHILDREN,
                        )
                })
        });
        let has_pending_requests = {
            let shared = tree.shared.borrow();
            !shared.invalidations.is_empty()
                || !shared.focus_requests.is_empty()
                || !shared.scroll_requests.is_empty()
                || !shared.scroll_to_requests.is_empty()
                || !shared.child_updates.is_empty()
        };
        if has_style_or_layout_work || has_pending_requests {
            work_remaining = true;
        }
    } // end layout loop

    // If work remains after the pass limit, request one further frame instead
    // of looping forever; an oscillating layout must not block the frame.
    if work_remaining {
        tree.force_frame = true;
        tree.force_frame_changed = true;
    }

    tree.pipeline.apply_deferred_removals(state);

    // Layout motion runs after the layout loop and before paint: the bounds
    // are final, and the painted offset and size derive from the fresh
    // layout. Its wakeup joins the animation wakeup, and an active layout
    // transition keeps frames coming like any other animation.
    let motion_ids = motion_candidate_ids(tree, state, &subtree_ids);
    let (layout_wakeup, layout_active) = step_layout_motion(
        tree,
        state,
        &motion_ids,
        now,
        environment_changed,
        layout_ran,
    );
    anim_wakeup = match (anim_wakeup, layout_wakeup) {
        (Some(current), Some(layout)) => Some(current.min(layout)),
        (None, layout) => layout,
        (current, None) => current,
    };
    if layout_active {
        state.animations_active = true;
    }

    // Shared-element flights claim records left by removed nodes and keep
    // frames coming like any other animation.
    let motion_ids = motion_candidate_ids(tree, state, &subtree_ids);
    let (flight_wakeup, flight_active) = step_shared_flights(tree, state, &motion_ids, now);
    anim_wakeup = match (anim_wakeup, flight_wakeup) {
        (Some(current), Some(flight)) => Some(current.min(flight)),
        (None, flight) => flight,
        (current, None) => current,
    };
    if flight_active {
        state.animations_active = true;
    }

    sync_selection(tree, state, root, layout_ran);

    // Re-run canvas draw closures whose content size or tracked signals
    // changed and rebuild their scene items before the paint phase.
    // The bounds memo persists across frames; it is taken out of the state
    // for the duration of the frame like the paint cache below.
    let mut paint_bounds = std::mem::take(&mut state.paint_bounds);
    paint_bounds.epoch = paint_bounds.epoch.wrapping_add(1);
    refresh_canvas_draws(
        tree,
        state,
        services.text,
        scale,
        &subtree_set,
        &mut paint_bounds,
    );

    // Notify resize handlers about content-box size or scale changes.
    if !only_animations || layout_ran || pass > 1 {
        dispatch_resize_events(tree, state, scale, &subtree_ids);
    }

    let paint_dirty = state.scene.is_none()
        || tree.dirty_nodes.iter().any(|id| {
            subtree_set.contains(id)
                && tree.node(*id).is_some_and(|node| {
                    node.dirty.intersects(DirtyFlags::PAINT) || node.paint_subtree_dirty
                })
        });
    let scene = if paint_dirty {
        prepare_editors(tree, state, services.text, &subtree_ids, scale);
        let mut cache = std::mem::take(&mut tree.pipeline.paint);
        // Drop cached output of every paint-dirty node before painting, even
        // when the node is culled or clipped out this frame, so a stale entry
        // cannot reappear when it scrolls or switches back into view. Only
        // dirty nodes can hold paint-dirty entries.
        for id in tree.dirty_nodes.iter() {
            let drop = match tree.node(*id) {
                Some(node) => node.dirty.intersects(DirtyFlags::PAINT) || node.paint_subtree_dirty,
                None => true,
            };
            if drop {
                cache.remove(id);
            }
        }
        // Drop the memoized bounds of the same nodes for the same reason.
        paint_bounds.drop_dirty(tree);
        let mut root_layer = Layer::new(LayerId::ROOT);
        if tree.node(root).is_some_and(|node| node.is_fragment()) {
            let mut children: Vec<NodeId> = paint_children(tree, root);
            sort_paint_order(tree, &mut children);
            let root_foreground = tree
                .node(root)
                .map(|node| node.computed_style.foreground)
                .unwrap_or(Rgba::BLACK);
            for child in children {
                // Shared-element flights paint last in the root layer.
                if state
                    .animations
                    .get(&child)
                    .is_some_and(|anims| anims.flight.is_some())
                {
                    continue;
                }
                let offset = tree
                    .node(child)
                    .map(root_visual_offset)
                    .unwrap_or(Point::ZERO);
                paint_node(
                    tree,
                    state,
                    &mut cache,
                    &mut paint_bounds,
                    child,
                    PaintForeground {
                        inherited: None,
                        parent: root_foreground,
                    },
                    None,
                    offset,
                    &mut root_layer.items,
                );
            }
        } else {
            let (offset, root_foreground) = tree
                .node(root)
                .map(|node| (root_visual_offset(node), node.computed_style.foreground))
                .unwrap_or((Point::ZERO, Rgba::BLACK));
            paint_node(
                tree,
                state,
                &mut cache,
                &mut paint_bounds,
                root,
                PaintForeground {
                    inherited: None,
                    parent: root_foreground,
                },
                None,
                offset,
                &mut root_layer.items,
            );
        }
        // Shared-element flights paint last in the root layer: above the
        // tree content but below overlay layers, so a dialog still covers a
        // flight in the main tree. The flight uses the ancestors' transforms
        // but not their clips or opacity, so the node flies over clipping
        // ancestors.
        let root_foreground = tree
            .node(root)
            .map(|node| node.computed_style.foreground)
            .unwrap_or(Rgba::BLACK);
        let flying: Vec<NodeId> = state
            .animations
            .iter()
            .filter(|(id, anims)| {
                anims.flight.is_some() && subtree_set.contains(*id) && tree.node(**id).is_some()
            })
            .map(|(id, _)| *id)
            .collect();
        for id in flying {
            let Some(affine) = tree.parent_chain_affine(id, Some(&state.animations)) else {
                continue;
            };
            let Some(flight) = state
                .animations
                .get(&id)
                .and_then(|anims| anims.flight.as_ref())
            else {
                continue;
            };
            // The natural parent-space offset; motion_adjusted adds the
            // flight delta, so the node paints at the sampled rect.
            let offset = Point::new(flight.target[0], flight.target[1]);
            let mut layer = Layer::new(LayerId(id.0 | (1_u64 << 63)));
            if affine != Affine::IDENTITY {
                layer.transform = affine;
            }
            paint_node(
                tree,
                state,
                &mut cache,
                &mut paint_bounds,
                id,
                PaintForeground {
                    inherited: None,
                    parent: root_foreground,
                },
                None,
                offset,
                &mut layer.items,
            );
            root_layer.items.push(SceneItem::Layer(layer));
        }
        let mut scene = Scene::new();
        scene.push_layer(root_layer);
        // The nodes repainted this frame are exactly the dirty nodes of this
        // root whose paint state was set when the paint ran. Nodes that
        // repainted last frame but not this one are reset from the remembered
        // set, so neither direction walks the whole subtree.
        let mut repainted_now: FastSet<NodeId> = FastSet::default();
        for id in tree.dirty_nodes.iter() {
            if !subtree_set.contains(id) {
                continue;
            }
            let repainted = tree.node(*id).is_some_and(|node| {
                node.paint_subtree_dirty || node.dirty.intersects(DirtyFlags::PAINT)
            });
            if repainted {
                repainted_now.insert(*id);
            }
        }
        for id in state.repainted.difference(&repainted_now) {
            if let Some(node) = tree.node_mut(*id) {
                node.repainted_last_frame = false;
            }
        }
        for id in &repainted_now {
            if let Some(node) = tree.node_mut(*id) {
                node.repainted_last_frame = true;
            }
            tree.remove_dirty_flags(*id, DirtyFlags::PAINT);
            tree.set_paint_subtree_dirty(*id, false);
        }
        state.repainted = repainted_now;
        tree.pipeline.paint = cache;
        state.scene = Some(scene.clone());
        // A scroll request applied after the loop's publish (or a structure
        // change while painting) leaves the bounds snapshot stale; republish
        // only when one of those actually happened.
        if structure_changed || state.published_scroll_revision != tree.scroll_revision() {
            tree.publish_bounds(root);
            state.published_scroll_revision = tree.scroll_revision();
        }
        scene
    } else {
        state.scene.clone().unwrap_or_default()
    };
    {
        let mut shared = tree.shared.borrow_mut();
        shared.painted_node_count = shared
            .painted_node_count
            .wrapping_add(paint_bounds.painted_nodes);
        shared.paint_bounds_count = shared
            .paint_bounds_count
            .wrapping_add(paint_bounds.evaluations);
    }
    // Return the memo to the root state with per-frame counters reset; the
    // entries themselves persist into the next frame.
    paint_bounds.painted_nodes = 0;
    paint_bounds.evaluations = 0;
    state.paint_bounds = paint_bounds;

    let cursor = hovered_cursor(tree, snapshot.hovered);
    let ime_area = snapshot.focused.and_then(|id| {
        // Prefer the editor's caret-following IME area; fall back to the
        // painted bounds for text inputs without an editor.
        editor_ime_area(tree, id, &state.animations).or_else(|| {
            tree.visual_bounds_framing(id, &state.animations)
                .filter(|_| tree.node(id).is_some_and(is_text_input))
        })
    });
    state.cursor = cursor;
    state.ime_area = ime_area;

    let final_focused = tree.focus.focused().filter(|id| subtree_set.contains(id));
    let access_unchanged = only_animations
        && state.presence_exits.is_empty()
        && pass == 1
        && !layout_ran
        && !work_remaining
        && !tree.force_frame
        && !transform_settled
        && final_focused == state.last_access_focus
        && tree.scroll_revision() == start_scroll_revision
        && state.access_removed.is_empty()
        && tree.pipeline.orphan_access_removals.is_empty()
        && !tree.dirty_nodes.iter().any(|id| {
            subtree_set.contains(id)
                && tree
                    .node(*id)
                    .is_some_and(|node| node.dirty.intersects(DirtyFlags::ACCESS))
        });
    let a11y = if access_unchanged {
        AccessUpdate::default()
    } else {
        update_access(tree, state, &subtree_ids, final_focused, root)
    };
    reported_changed |= tree.force_frame_changed || structure_changed;
    // Keep force_frame set when the loop hit its pass limit with work left,
    // or when a presence exit warmup was cleared and needs a follow-up frame
    // to check whether the subtree can be removed.
    if !work_remaining && !presence_warmup_cleared {
        tree.force_frame = false;
        tree.force_frame_changed = false;
    }
    trim_text_layouts(state);
    #[cfg(debug_assertions)]
    {
        debug_check_subtree_cache(tree, root, subtree_ids.as_slice());
        debug_check_dirty_list(tree);
        debug_check_incremental_indexes(tree, state, subtree_ids.as_slice());
    }
    // Drop shared-element records no arriving node claimed this frame.
    tree.shared_elements.clear();
    FrameOutput {
        changed: reported_changed,
        scene,
        a11y,
        next_wakeup: caret_wakeup.into_iter().chain(anim_wakeup).min(),
        cursor,
        ime_area,
    }
}

/// Verifies in debug builds that the cached node list of a root still matches
/// a fresh collection, so a missed structure revision bump fails loudly in
/// the test suite instead of silently corrupting a frame.
#[cfg(debug_assertions)]
fn debug_check_subtree_cache(tree: &UiTree, root: NodeId, ids: &[NodeId]) {
    let fresh = collect_subtree_ids_uncached(tree, root);
    debug_assert_eq!(
        fresh.as_slice(),
        ids,
        "cached subtree list diverged from a fresh collection"
    );
}

/// Verifies in debug builds that the dirty list holds exactly the nodes
/// carrying dirty state, so a write that bypasses the membership-maintaining
/// methods fails loudly in the test suite.
#[cfg(debug_assertions)]
fn debug_check_dirty_list(tree: &UiTree) {
    for node in tree.nodes.iter().flatten() {
        let listed = tree.dirty_nodes.contains(&node.id);
        let dirty = !node.dirty.is_empty() || node.paint_subtree_dirty || node.layout_style_dirty;
        debug_assert_eq!(
            listed, dirty,
            "dirty list membership diverged for node {:?}",
            node.id
        );
    }
    for id in &tree.dirty_nodes {
        debug_assert!(
            tree.node(*id).is_some(),
            "dirty list holds the dead node {id:?}"
        );
    }
}

/// Verifies in debug builds that the incremental indexes contain every live
/// node that needs them. Motion membership is deliberately conservative, so
/// extra entries are allowed; scroll membership must exactly match non-zero
/// offsets because clamping relies on it for both insertion and removal.
#[cfg(debug_assertions)]
fn debug_check_incremental_indexes(tree: &UiTree, state: &RootState, subtree_ids: &[NodeId]) {
    for id in subtree_ids {
        let Some(node) = tree.node(*id) else {
            continue;
        };
        let candidate = node.layout_id.is_some()
            || !node.computed_style.transition.properties.is_empty()
            || node.computed_style.animation.is_some()
            || state.animations.contains_key(id);
        debug_assert!(
            !candidate || tree.motion_nodes.contains(id) || state.animations.contains_key(id),
            "motion index misses node {id:?}"
        );
    }
    for node in tree.nodes.iter().flatten() {
        debug_assert_eq!(
            tree.scrolled_nodes.contains(&node.id),
            node.scroll_offset != Point::ZERO,
            "scroll index membership diverged for node {:?}",
            node.id
        );
    }
    for id in &tree.scrolled_nodes {
        debug_assert!(
            tree.node(*id).is_some(),
            "scroll index holds dead node {id:?}"
        );
    }
}

/// Whether to run the O(n) incremental equivalence assertions on every frame.
///
/// Always enabled in unit tests and opt-in elsewhere through
/// `RUI_CHECK_INCREMENTAL=1`, so ordinary debug runs of applications neither
/// pay for the snapshots nor risk a panic inside a frame.
#[cfg(debug_assertions)]
fn check_incremental_paths() -> bool {
    #[cfg(test)]
    {
        true
    }
    #[cfg(not(test))]
    {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ENABLED.get_or_init(|| {
            std::env::var("RUI_CHECK_INCREMENTAL")
                .is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
        })
    }
}

/// Captures the computed styles before a debug-build style pass so it can
/// verify that dirty style paths cover every node whose style changes.
#[cfg(debug_assertions)]
fn debug_style_snapshot(tree: &UiTree, subtree_ids: &[NodeId]) -> Vec<(NodeId, Rc<ComputedStyle>)> {
    subtree_ids
        .iter()
        .filter_map(|id| {
            tree.node(*id)
                .map(|node| (*id, Rc::clone(&node.computed_style)))
        })
        .collect()
}

/// Verifies in debug builds that a style change only happened on a dirty path
/// or below an ancestor on one, matching full style resolution.
#[cfg(debug_assertions)]
fn debug_check_style_paths(
    tree: &UiTree,
    before: &[(NodeId, Rc<ComputedStyle>)],
    style_paths: &FastSet<NodeId>,
) {
    for (id, previous) in before {
        let Some(node) = tree.node(*id) else {
            continue;
        };
        if Rc::ptr_eq(previous, &node.computed_style) {
            continue;
        }
        let mut current = Some(*id);
        let mut on_path = false;
        while let Some(current_id) = current {
            if style_paths.contains(&current_id) {
                on_path = true;
                break;
            }
            current = tree.node(current_id).and_then(|node| node.parent);
        }
        debug_assert!(
            on_path,
            "style resolution changed node {id:?} outside dirty paths"
        );
    }
}

/// Captures layout synchronization state before a debug-build layout pass.
#[cfg(debug_assertions)]
fn debug_layout_sync_snapshot(
    state: &RootState,
) -> Vec<(LayoutId, Rc<ComputedStyle>, Vec<LayoutId>)> {
    state
        .layout_states
        .iter()
        .map(|(id, node_state)| {
            (
                *id,
                Rc::clone(&node_state.synced),
                node_state.children.clone(),
            )
        })
        .collect()
}

/// Verifies in debug builds that layout synchronization only changed nodes on
/// dirty layout paths, matching full synchronization.
#[cfg(debug_assertions)]
fn debug_check_layout_sync_paths(
    tree: &UiTree,
    state: &RootState,
    before: &[(LayoutId, Rc<ComputedStyle>, Vec<LayoutId>)],
    layout_paths: Option<&FastSet<NodeId>>,
) {
    let Some(paths) = layout_paths else {
        return;
    };
    for (layout_id, synced, children) in before {
        if Some(*layout_id) == state.synthetic_root {
            continue;
        }
        let Some(current) = state.layout_states.get(layout_id) else {
            continue;
        };
        if Rc::ptr_eq(synced, &current.synced) && *children == current.children {
            continue;
        }
        let Some(&node_id) = state.layout_nodes.get(layout_id) else {
            continue;
        };
        let mut current_node = Some(node_id);
        let mut on_path = false;
        while let Some(id) = current_node {
            if paths.contains(&id) {
                on_path = true;
                break;
            }
            current_node = tree.node(id).and_then(|node| node.parent);
        }
        debug_assert!(
            on_path,
            "layout sync changed node {node_id:?} outside dirty paths"
        );
    }
}

/// Verifies in debug builds that a selective refresh left every fragment union
/// and scroll extent as a pass over the whole subtree computes it.
#[cfg(debug_assertions)]
fn debug_check_derived_boxes(tree: &mut UiTree, subtree_ids: &[NodeId]) {
    for id in subtree_ids.iter().rev().copied() {
        let Some(node) = tree.node(id) else {
            continue;
        };
        let selective_size = node.scroll_content_size;
        if node.is_fragment() {
            debug_assert_eq!(
                node.bounds,
                fragment_bounds(tree, id),
                "selective fragment bounds diverged from a full pass for node {id:?}"
            );
        }
        tree.compute_scroll_content_size(id);
        let full_size = tree
            .node(id)
            .map_or(Size::ZERO, |node| node.scroll_content_size);
        debug_assert_eq!(
            selective_size, full_size,
            "selective scroll extent diverged from a full pass for node {id:?}"
        );
    }
}

/// Returns the document-ordered nodes that can need motion processing. The
/// empty fast path avoids a whole-subtree scan for ordinary static trees.
/// Candidates retain document order; live nodes that stop declaring motion
/// stay indexed conservatively.
fn motion_candidate_ids(tree: &UiTree, state: &RootState, subtree_ids: &[NodeId]) -> Vec<NodeId> {
    #[cfg(debug_assertions)]
    if tree.force_full_pipeline {
        return subtree_ids.to_vec();
    }
    if tree.motion_nodes.is_empty() && state.animations.is_empty() {
        return Vec::new();
    }
    subtree_ids
        .iter()
        .filter(|id| tree.motion_nodes.contains(*id) || state.animations.contains_key(*id))
        .copied()
        .collect()
}

/// Advances all running animations by sampling them at `now`.
///
/// For each node in the subtree this detects changed transition targets in the
/// freshly resolved [`ComputedStyle`], starts or retargets transitions, samples
/// running transitions and keyframe animations, and marks nodes paint-dirty when
/// a sampled value changed. Only [`DirtyFlags::PAINT`] is set, never layout.
///
/// Returns the earliest wakeup time across all running animations, which the
/// caller uses as [`FrameOutput::next_wakeup`], and whether a transform
/// animation settled this frame: its sampled value was cleared because the
/// transition or keyframe animation finished, so the painted position jumps to
/// the final value and accessibility must publish once more.
fn step_animations(
    tree: &mut UiTree,
    state: &mut RootState,
    subtree_ids: &[NodeId],
    subtree_set: &FastSet<NodeId>,
    only_known: bool,
    now: Instant,
) -> (Option<Instant>, bool) {
    let reduced_motion = tree.reduced_motion;
    // The tree's shared clock for endless keyframe animations; `None` when no
    // frame ran yet (a direct call in a unit test), which falls back to `now`.
    let animation_epoch = tree.pipeline.animation_epoch;
    let mut next_wakeup: Option<Instant> = None;
    let mut any_active = false;
    let mut transform_settled = false;
    let mut to_remove = Vec::new();

    // Children consult their ancestors' foreground transitions. Keep the
    // order from style resolution when sampling only known animations.
    let order = if only_known {
        std::mem::take(&mut state.animation_order)
    } else {
        state.animation_order.clear();
        Vec::new()
    };
    let ids = if only_known { &order[..] } else { subtree_ids };
    for &id in ids {
        if only_known && !subtree_set.contains(&id) {
            continue;
        }
        let Some(node) = tree.node(id) else {
            continue;
        };
        let style = &node.computed_style;
        let has_transition = !style.transition.properties.is_empty();
        let has_animation = style.animation.is_some();
        let has_running = state.animations.contains_key(&id);

        if !has_transition && !has_animation && !has_running {
            continue;
        }

        if !only_known {
            state.animation_order.push(id);
        }

        // Nodes that are display:none (or inside such a subtree) must not keep
        // frames coming. Clear their animations and realign the recorded
        // targets with the hidden style, so re-showing the node does not start
        // a spurious transition from a stale target.
        if node_is_hidden(tree, id) {
            if let Some(anims) = state.animations.get_mut(&id) {
                anims.clear_all();
                anims.sync_targets(style);
            }
            if !has_transition && !has_animation {
                to_remove.push(id);
            }
            continue;
        }

        // A foreground change that only inherits an ancestor's animated color
        // must not start a second, delayed transition on the child.
        let foreground_inherited = inherited_foreground_animating(tree, state, id, now);
        let anims = state.animations.entry(id).or_default();

        if reduced_motion {
            // Jump to the end state: clear running animations and sync targets
            // so re-enabling motion does not start a spurious transition. When
            // samples were cleared, mark paint-dirty so the cached paint does
            // not keep showing the intermediate value.
            let had_samples = anims.has_samples();
            anims.clear_all();
            anims.sync_targets(style);
            if had_samples {
                tree.mark_node_dirty(id, DirtyFlags::PAINT);
            }
            if anims.is_empty() && !anims.has_samples() {
                to_remove.push(id);
            }
            continue;
        }

        // Detect target changes and start or retarget transitions. Two cases
        // only record the target instead of starting a transition: a
        // foreground that only inherits an ancestor's animated color, and
        // currentColor-derived colors (border, outline, ring without their own
        // color class), which follow the effective foreground at paint time
        // instead of running a second, delayed transition.
        let targets = extract_targets(style);
        for property in AnimProperty::ALL {
            let index = property as usize;
            let Some(target) = targets[index].clone() else {
                continue;
            };
            let current_color_derived = match property {
                AnimProperty::BorderColor => style.border_color == style.foreground,
                AnimProperty::OutlineColor => style.outline_color == style.foreground,
                AnimProperty::RingColor => style.ring_color == style.foreground,
                _ => false,
            };
            if (property == AnimProperty::Foreground && foreground_inherited)
                || current_color_derived
            {
                anims.record_target(property, target);
            } else {
                anims.set_target(property, target, &style.transition, now);
            }
        }

        // Sync the keyframe animation with the style's animation descriptor.
        // The full descriptor (name, duration, delay, easing, iterations) is
        // compared, so a finished finite animation does not restart every
        // frame and parameter changes take effect.
        match &style.animation {
            Some(animation) => {
                let current = anims.keyframe_descriptor();
                let changed = current.as_ref() != Some(animation);
                if changed {
                    if let Some(keyframes) = anim_keyframes_with_theme(
                        animation.name,
                        style.animation_keyframes.as_ref(),
                    ) {
                        // Endless animations without a delay join the tree's
                        // shared clock instead of restarting at zero on every
                        // mount; everything else starts at `now`.
                        let start = animation_epoch
                            .map_or(now, |epoch| keyframe_start(animation, epoch, now));
                        anims.start_keyframe(keyframes, animation, start);
                    } else {
                        // Unknown animation name: warn once per name.
                        warn_unknown_animation(animation.name);
                        anims.stop_keyframe();
                    }
                } else if style.animation_keyframes.is_some()
                    && let Some(keyframes) = anim_keyframes_with_theme(
                        animation.name,
                        style.animation_keyframes.as_ref(),
                    )
                {
                    anims.retarget_keyframe(keyframes);
                }
            }
            None => {
                if anims.keyframe_descriptor().is_some() {
                    anims.stop_keyframe();
                    anims.clear_finished_keyframe();
                }
            }
        }

        // Sample running animations; mark paint-dirty when values moved. Nodes
        // inside an exiting subtree hold a finished keyframe's end value until
        // removal, so the exit never flashes back to the computed style.
        let exiting = node_in_exiting_subtree(tree, id);
        let foreground_before = anims.sampled(AnimProperty::Foreground);
        let transform_before = anims.sampled(AnimProperty::Transform);
        let changed = anims.sample(now, exiting);
        let foreground_after = anims.sampled(AnimProperty::Foreground);
        if transform_before.is_some() && anims.sampled(AnimProperty::Transform).is_none() {
            // A transform animation finished this frame: the painted position
            // jumps to the final value, so accessibility must publish once
            // more even on an otherwise animation-only frame.
            transform_settled = true;
        }
        if changed {
            tree.mark_node_dirty(id, DirtyFlags::PAINT);
        }
        if foreground_before != foreground_after {
            // Descendants without their own color inherit the animated
            // foreground; their cached paint must be refreshed too. Mark the
            // ancestors as well so a enclosing rich-text container repaints
            // even if the animation change was reported separately.
            tree.mark_node_dirty(id, DirtyFlags::PAINT);
            mark_subtree_paint_dirty(tree, id);
        }

        if anims.is_active(now) {
            any_active = true;
        }

        if let Some(wakeup) = anims.next_wakeup(now) {
            next_wakeup = Some(match next_wakeup {
                Some(current) => current.min(wakeup),
                None => wakeup,
            });
        }

        // Drop entries only when the node no longer declares transitions or
        // animations and nothing is running or sampled. Entries for nodes with
        // transition config stay so target changes are detected across frames.
        if !has_transition && !has_animation && anims.is_empty() && !anims.has_samples() {
            to_remove.push(id);
        }
    }

    for id in to_remove {
        state.animations.remove(&id);
    }

    if only_known {
        state.animation_order = order;
    }
    state
        .animation_order
        .retain(|id| state.animations.contains_key(id) && subtree_set.contains(id));
    state.animations_active = any_active;
    (next_wakeup, transform_settled)
}

/// Advances layout motion for nodes opted into `transition-layout`.
///
/// Runs once per frame after the layout loop and before paint: each opted-in
/// node's bounds are compared with its last measured bounds relative to its
/// motion origin, a transition is started or retargeted when they differ, and
/// running transitions are sampled. Sampling marks only [`DirtyFlags::PAINT`],
/// never layout: position changes dirty the placing ancestor so the node's
/// cached paint is reused at the new offset, and size changes also dirty the
/// node itself.
///
/// Returns the earliest wakeup across running layout transitions and whether
/// any is past its delay and still running.
fn step_layout_motion(
    tree: &mut UiTree,
    state: &mut RootState,
    subtree_ids: &[NodeId],
    now: Instant,
    environment_changed: bool,
    layout_ran: bool,
) -> (Option<Instant>, bool) {
    let reduced_motion = tree.reduced_motion;
    let mut next_wakeup: Option<Instant> = None;
    let mut any_active = false;
    for &id in subtree_ids {
        // A shared-element flight takes over the node's geometry; the layout
        // slot records a fresh baseline when the flight ends.
        if state
            .animations
            .get(&id)
            .is_some_and(|anims| anims.flight.is_some())
        {
            continue;
        }
        let (opted_in, transition_style) = {
            let Some(node) = tree.node(id) else {
                continue;
            };
            let style = &node.computed_style;
            (
                style
                    .transition
                    .properties
                    .contains(TransitionProperties::LAYOUT),
                style.transition,
            )
        };
        let has_state = state
            .animations
            .get(&id)
            .is_some_and(|anims| anims.layout.is_some());
        if !opted_in && !has_state {
            continue;
        }
        // Hidden subtrees, reduced motion, and a removed opt-in jump to the
        // layout bounds: drop the motion state so a re-show, re-enable, or
        // re-add records a fresh baseline instead of animating from stale
        // bounds.
        if reduced_motion || !opted_in || node_is_hidden(tree, id) {
            if let Some(anims) = state.animations.get_mut(&id) {
                let had_sampled = anims
                    .layout
                    .as_ref()
                    .is_some_and(|layout| layout.sampled.is_some());
                anims.layout = None;
                if had_sampled {
                    mark_layout_motion_dirty(tree, id, true, true);
                }
            }
            continue;
        }
        let origin = motion_origin(tree, id);
        let origin_scroll_now = origin
            .and_then(|ancestor| tree.node(ancestor))
            .map(|ancestor| ancestor.scroll_offset)
            .unwrap_or(Point::ZERO);
        let raw = relative_bounds(tree, id, origin);
        let anims = state.animations.entry(id).or_default();
        let layout = anims.layout.get_or_insert_with(LayoutMotion::default);
        if layout.origin != origin {
            layout.origin = origin;
            layout.origin_scroll = origin_scroll_now;
            layout.scroll_correction = Point::ZERO;
            layout.needs_baseline = true;
        }
        // A scroll correction applied in the same frame as a reflow (a
        // VirtualList keeping its keyed anchor) moves the layout bounds and
        // the scroll offset by the same amount. Absorbing the delta into the
        // measurement space keeps anchored rows still; the adjusted
        // measurement never goes past zero.
        if layout_ran && origin.is_some() {
            layout.scroll_correction = Point::new(
                layout.scroll_correction.x + (origin_scroll_now.x - layout.origin_scroll.x),
                layout.scroll_correction.y + (origin_scroll_now.y - layout.origin_scroll.y),
            );
        }
        layout.origin_scroll = origin_scroll_now;
        let mut measured = raw;
        measured[0] = (raw[0] - layout.scroll_correction.x).max(0.0);
        measured[1] = (raw[1] - layout.scroll_correction.y).max(0.0);
        if environment_changed || layout.needs_baseline || transition_style.duration_ms <= 0.0 {
            let had_sampled = layout.sampled.is_some();
            layout.target = measured;
            layout.transition = None;
            layout.sampled = None;
            layout.needs_baseline = false;
            if had_sampled {
                mark_layout_motion_dirty(tree, id, true, true);
            }
            continue;
        }
        if measured != layout.target {
            let duration = duration_from_ms(transition_style.duration_ms);
            let delay = duration_from_ms(transition_style.delay_ms.max(0.0));
            match layout.transition.as_mut() {
                // Retargeting keeps the displayed value and carries velocity
                // over when the new timing is a spring without delay.
                Some(running) => {
                    running.retarget(measured, now, duration, delay, transition_style.easing);
                }
                None => {
                    let from = layout.sampled.unwrap_or(layout.target);
                    layout.transition = Some(
                        RectTransition::new(
                            from,
                            measured,
                            now,
                            duration,
                            delay,
                            transition_style.easing,
                        )
                        .with_initial_velocity([0.0; 4]),
                    );
                }
            }
            layout.target = measured;
        }
        let Some(transition) = layout.transition.as_ref() else {
            continue;
        };
        if transition.is_done(now) {
            let had_sampled = layout.sampled.take().is_some();
            layout.transition = None;
            if had_sampled {
                // The displayed rect snaps the last rest delta to the layout
                // bounds; repaint once at the final position.
                mark_layout_motion_dirty(tree, id, true, true);
            }
            continue;
        }
        let value = transition.sample(now);
        let previous = layout.sampled.replace(value);
        if previous != Some(value) {
            let position_changed =
                previous.is_none_or(|old| old[0] != value[0] || old[1] != value[1]);
            let size_changed = previous.is_none_or(|old| old[2] != value[2] || old[3] != value[3]);
            mark_layout_motion_dirty(tree, id, position_changed, size_changed);
        }
        if transition.is_active(now) {
            any_active = true;
        }
        let wakeup = transition.wakeup_time(now);
        next_wakeup = Some(match next_wakeup {
            Some(current) => current.min(wakeup),
            None => wakeup,
        });
    }
    (next_wakeup, any_active)
}

/// Logs once per identifier when two live nodes share a `layout_id`; the
/// last mounted node wins the shared-element flight.
fn warn_duplicate_layout_id(layout_id: &str) {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    static WARNED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let warned = WARNED.get_or_init(|| Mutex::new(HashSet::new()));
    let mut guard = warned.lock().unwrap_or_else(|e| e.into_inner());
    if guard.insert(layout_id.to_string()) {
        eprintln!(
            "rust-ui: duplicate layout_id `{layout_id}` on two live nodes; \
             the last mounted node wins the shared-element flight"
        );
    }
}

/// Shared-element flights: an arriving node carrying a `layout_id` and the
/// `transition-layout` class claims the record a removed node with the same
/// identifier left this frame and flies from those window bounds to its own.
/// Runs after the layout loop like layout motion, so the bounds are final.
/// The flight rect lives in the arriving node's parent space and rides along
/// when an ancestor moves; the paint phase maps it back to window space
/// through the parent chain's affine.
fn step_shared_flights(
    tree: &mut UiTree,
    state: &mut RootState,
    subtree_ids: &[NodeId],
    now: Instant,
) -> (Option<Instant>, bool) {
    let reduced_motion = tree.reduced_motion;
    let mut next_wakeup: Option<Instant> = None;
    let mut any_active = false;

    // Duplicate live identifiers: the last mounted node (largest id) claims
    // the record and a warning is logged once per identifier.
    let mut claimants: FastMap<String, (usize, NodeId)> = FastMap::default();
    if !reduced_motion {
        for &id in subtree_ids {
            let Some(node) = tree.node(id) else {
                continue;
            };
            let Some(layout_id) = node.layout_id.as_ref() else {
                continue;
            };
            if !node
                .computed_style
                .transition
                .properties
                .contains(TransitionProperties::LAYOUT)
            {
                continue;
            }
            if state
                .animations
                .get(&id)
                .is_some_and(|anims| anims.flight.is_some())
            {
                continue;
            }
            let entry = claimants.entry(layout_id.clone()).or_insert((0, id));
            entry.0 += 1;
            if id.0 > entry.1.0 {
                entry.1 = id;
            }
        }
        for (layout_id, (count, _)) in &claimants {
            if *count > 1 {
                warn_duplicate_layout_id(layout_id);
            }
        }
    }

    for &id in subtree_ids {
        if reduced_motion {
            // Reduced motion jumps: drop any flight and repaint at the
            // layout bounds.
            let had_flight = state
                .animations
                .get_mut(&id)
                .and_then(|anims| anims.flight.take())
                .is_some();
            if had_flight {
                tree.mark_node_dirty(id, DirtyFlags::PAINT);
            }
            continue;
        }

        // Claim a record left by a removed node with the same identifier.
        let claim = {
            let Some(node) = tree.node(id) else {
                continue;
            };
            let Some(layout_id) = node.layout_id.clone() else {
                continue;
            };
            if state
                .animations
                .get(&id)
                .is_some_and(|anims| anims.flight.is_some())
            {
                None
            } else {
                match claimants.get(&layout_id) {
                    Some((_, winner)) if *winner == id => tree
                        .shared_elements
                        .get(&layout_id)
                        .copied()
                        .map(|record| (layout_id, record)),
                    _ => None,
                }
            }
        };
        if let Some((layout_id, record)) = claim {
            tree.shared_elements.remove(&layout_id);
            let Some(affine) = tree.parent_chain_affine(id, Some(&state.animations)) else {
                continue;
            };
            let Some(inverse) = affine.inverse() else {
                continue;
            };
            let Some(node) = tree.node(id) else {
                continue;
            };
            let Some(parent) = node.parent.and_then(|parent| tree.node(parent)) else {
                continue;
            };
            let style = node.computed_style.transition;
            if style.duration_ms <= 0.0 {
                // `duration-0` turns the transition off: no flight, and the
                // unclaimed record drops at the end of the frame.
                continue;
            }
            let old = transform_rect_affine(record.window_rect, inverse);
            let from = [old.origin.x, old.origin.y, old.size.width, old.size.height];
            let offset = child_visual_offset(parent, node);
            let to = [
                offset.x,
                offset.y,
                node.bounds.size.width,
                node.bounds.size.height,
            ];
            // Carry the removed node's velocity into the parent space
            // through the inverse affine's linear part.
            let origin = inverse.transform_point(Point::ZERO);
            let velocity = record.velocity;
            let v_xy = inverse.transform_point(Point::new(velocity[0], velocity[1]));
            let v_wh = inverse.transform_point(Point::new(velocity[2], velocity[3]));
            let duration = duration_from_ms(style.duration_ms);
            let delay = duration_from_ms(style.delay_ms.max(0.0));
            let transition = RectTransition::new(from, to, now, duration, delay, style.easing)
                .with_initial_velocity([
                    v_xy.x - origin.x,
                    v_xy.y - origin.y,
                    v_wh.x - origin.x,
                    v_wh.y - origin.y,
                ]);
            let anims = state.animations.entry(id).or_default();
            anims.flight = Some(FlightMotion {
                transition,
                target: to,
                sampled: from,
            });
            // The flight takes over from any running layout motion; when it
            // ends, the layout slot records a fresh baseline.
            if let Some(layout) = anims.layout.as_mut() {
                layout.transition = None;
                layout.sampled = None;
                layout.needs_baseline = true;
            }
            tree.mark_node_dirty(id, DirtyFlags::PAINT);
        }

        // Sample a running flight, retarget when layout moved the natural
        // rect, and finish when the transition ends.
        let has_flight = state
            .animations
            .get(&id)
            .is_some_and(|anims| anims.flight.is_some());
        if !has_flight {
            continue;
        }
        let Some(node) = tree.node(id) else {
            continue;
        };
        let Some(parent) = node.parent.and_then(|parent| tree.node(parent)) else {
            continue;
        };
        let offset = child_visual_offset(parent, node);
        let natural = [
            offset.x,
            offset.y,
            node.bounds.size.width,
            node.bounds.size.height,
        ];
        let style = node.computed_style.transition;
        let (done, previous) = {
            let anims = state.animations.get(&id).expect("flight checked above");
            let flight = anims.flight.as_ref().expect("flight checked above");
            (flight.transition.is_done(now), flight.sampled)
        };
        if done {
            if let Some(anims) = state.animations.get_mut(&id) {
                anims.flight = None;
                if let Some(layout) = anims.layout.as_mut() {
                    layout.needs_baseline = true;
                }
            }
            // The node returns to its normal place: repaint it and its
            // ancestors so the normal traversal picks it up again.
            tree.mark_node_dirty(id, DirtyFlags::PAINT);
            continue;
        }
        if let Some(anims) = state.animations.get_mut(&id)
            && let Some(flight) = anims.flight.as_mut()
            && natural != flight.target
        {
            let duration = duration_from_ms(style.duration_ms);
            let delay = duration_from_ms(style.delay_ms.max(0.0));
            flight
                .transition
                .retarget(natural, now, duration, delay, style.easing);
            flight.target = natural;
        }
        let (value, active, wakeup) = {
            let anims = state.animations.get(&id).expect("flight checked above");
            let flight = anims.flight.as_ref().expect("flight checked above");
            (
                flight.transition.sample(now),
                flight.transition.is_active(now),
                flight.transition.wakeup_time(now),
            )
        };
        if let Some(anims) = state.animations.get_mut(&id)
            && let Some(flight) = anims.flight.as_mut()
        {
            flight.sampled = value;
        }
        if value != previous {
            tree.mark_node_dirty(id, DirtyFlags::PAINT);
        }
        if active {
            any_active = true;
        }
        next_wakeup = Some(match next_wakeup {
            Some(current) => current.min(wakeup),
            None => wakeup,
        });
    }
    (next_wakeup, any_active)
}

/// Returns the ancestor a node's layout motion is measured against: the
/// nearest ancestor opted into `transition-layout` or scrollable by style, so
/// user scrolling never triggers motion and nested motion does not add up
/// twice. `None` means root space (absolute bounds).
fn motion_origin(tree: &UiTree, id: NodeId) -> Option<NodeId> {
    let mut current = tree.node(id).and_then(|node| node.parent());
    let mut guard = 0_usize;
    while let Some(ancestor) = current {
        guard += 1;
        if guard > 1024 {
            break;
        }
        let Some(node) = tree.node(ancestor) else {
            break;
        };
        let style = &node.computed_style;
        if style
            .transition
            .properties
            .contains(TransitionProperties::LAYOUT)
        {
            return Some(ancestor);
        }
        if matches!(style.overflow_x, Overflow::Scroll | Overflow::Auto)
            || matches!(style.overflow_y, Overflow::Scroll | Overflow::Auto)
        {
            return Some(ancestor);
        }
        current = node.parent();
    }
    None
}

/// Measures `id`'s bounds relative to its motion origin as components
/// (origin x, origin y, width, height). Root space measures absolute bounds.
fn relative_bounds(tree: &UiTree, id: NodeId, origin: Option<NodeId>) -> [f32; 4] {
    let Some(node) = tree.node(id) else {
        return [0.0; 4];
    };
    let base = origin
        .and_then(|ancestor| tree.node(ancestor))
        .map(|ancestor| ancestor.bounds.origin)
        .unwrap_or(Point::ZERO);
    [
        node.bounds.origin.x - base.x,
        node.bounds.origin.y - base.y,
        node.bounds.size.width,
        node.bounds.size.height,
    ]
}

/// Marks the paint dirty for a layout motion change: the placing ancestor
/// (the nearest non-fragment ancestor, whose paint loop places the node) for
/// position changes, and the node itself for size changes.
fn mark_layout_motion_dirty(
    tree: &mut UiTree,
    id: NodeId,
    position_changed: bool,
    size_changed: bool,
) {
    if size_changed {
        tree.mark_node_dirty(id, DirtyFlags::PAINT);
    }
    if !position_changed && !size_changed {
        return;
    }
    let mut current = tree.node(id).and_then(|node| node.parent());
    let mut guard = 0_usize;
    while let Some(ancestor) = current {
        guard += 1;
        if guard > 1024 {
            break;
        }
        let Some(node) = tree.node(ancestor) else {
            break;
        };
        if !node.is_fragment() {
            tree.mark_node_dirty(ancestor, DirtyFlags::PAINT);
            break;
        }
        current = node.parent();
    }
}

/// Returns the offset and painted size of `id` including any running layout
/// motion: the motion delta is added to `offset`, and the painted size
/// replaces the layout `size` of the node's own box.
fn motion_adjusted(state: &RootState, id: NodeId, offset: Point, size: Size) -> (Point, Size) {
    match state
        .animations
        .get(&id)
        .and_then(|anims| anims.layout_offset())
    {
        Some((delta, painted)) => (Point::new(offset.x + delta.x, offset.y + delta.y), painted),
        None => (offset, size),
    }
}

/// Returns whether the node is inside a subtree marked as exiting by
/// `Presence`, checking ancestors so nodes mounted after the exit began are
/// covered too.
fn node_in_exiting_subtree(tree: &UiTree, id: NodeId) -> bool {
    let mut current = Some(id);
    let mut guard = 0_usize;
    while let Some(check) = current {
        let Some(node) = tree.node(check) else {
            return false;
        };
        if node.presence_exiting {
            return true;
        }
        guard += 1;
        if guard > 1024 {
            return false;
        }
        current = node.parent();
    }
    false
}

/// Returns whether the ancestor that `id` inherits its foreground from is
/// currently animating it. Children inheriting the color follow the ancestor's
/// animated value instead of running a second transition on their own.
fn inherited_foreground_animating(
    tree: &UiTree,
    state: &RootState,
    id: NodeId,
    now: Instant,
) -> bool {
    let Some(node) = tree.node(id) else {
        return false;
    };
    if node.computed_style.has_own_foreground {
        return false;
    }
    let foreground = node.computed_style.foreground;
    let mut current = node.parent();
    let mut guard = 0_usize;
    while let Some(ancestor) = current {
        let Some(ancestor_node) = tree.node(ancestor) else {
            return false;
        };
        if ancestor_node.computed_style.foreground != foreground {
            return false;
        }
        if state
            .animations
            .get(&ancestor)
            .is_some_and(|anims| anims.property_animating(AnimProperty::Foreground, now))
        {
            return true;
        }
        if ancestor_node.computed_style.has_own_foreground {
            return false;
        }
        guard += 1;
        if guard > 1024 {
            return false;
        }
        current = ancestor_node.parent();
    }
    false
}

/// Marks the whole subtree paint-dirty so descendants repaint when an
/// inherited animated value (the foreground) changes.
fn mark_subtree_paint_dirty(tree: &mut UiTree, id: NodeId) {
    let mut stack = vec![id];
    while let Some(current) = stack.pop() {
        let Some(node) = tree.node(current) else {
            continue;
        };
        let children: Vec<NodeId> = node.children().to_vec();
        tree.set_paint_subtree_dirty(current, true);
        stack.extend(children);
    }
}

/// Advances pending `Presence` exits: removes subtrees whose exit animations
/// have finished at `now` and disposes their owners. The bound is the end of
/// the running finite animations in the exiting subtree, so long exits are
/// never cut off and a pure delay phase does not poll every frame.
fn process_presence_exits(tree: &mut UiTree, state: &mut RootState, now: Instant) -> bool {
    let mut warmup_cleared = false;
    let mut index = 0;
    while index < state.presence_exits.len() {
        let (fragment, current, mounted_owner, lifecycle, desired) = {
            let exit = &state.presence_exits[index];
            (
                exit.fragment,
                Rc::clone(&exit.current),
                Rc::clone(&exit.mounted_owner),
                Rc::clone(&exit.state),
                Rc::clone(&exit.desired),
            )
        };
        // A pending re-entry cancels the exit in the next child update.
        if desired.get() {
            index += 1;
            continue;
        }
        if state.presence_exits[index].warmup {
            state.presence_exits[index].warmup = false;
            // The exit needs one more frame to check whether the subtree can
            // be removed. Keep this root scheduled even when several roots
            // share one frame.
            state.pending_frame = true;
            warmup_cleared = true;
            index += 1;
            continue;
        }
        let child = current.borrow().as_ref().copied();
        let alive =
            child.is_some_and(|id| tree.node(id).is_some()) && tree.node(fragment).is_some();
        if !alive {
            state.presence_exits.remove(index);
            continue;
        }
        let child = child.expect("checked above");
        if !subtree_animations_idle_at(tree, state, child, now) {
            index += 1;
            continue;
        }
        let finished = state.presence_exits.remove(index);
        if let Some(visible) = finished.visible {
            // The child stays mounted; the owner of the signal hides it in the
            // next frame.
            lifecycle.set(PresenceLifecycle::Closed);
            visible.set(false);
            state.pending_frame = true;
            continue;
        }
        // Exit finished: remove the subtree and dispose the owner exactly once.
        if let Some(old) = current.borrow_mut().take() {
            tree.remove_subtree(old);
            tree.pipeline.apply_deferred_removals(state);
        }
        if let Some(owner) = mounted_owner.borrow_mut().take() {
            owner.dispose();
        }
        tree.replace_children(fragment, &[]);
        lifecycle.set(PresenceLifecycle::Closed);
    }
    warmup_cleared
}

/// Checks pending `For`/`Show`/`Switch` item exits once per frame after the
/// animation step: when the exiting subtree has no finite animation running,
/// the pipeline removes the node and disposes its owner exactly once.
/// Returns whether a warmup frame was cleared, which keeps the root
/// scheduled for one more frame like a `Presence` exit.
fn process_exit_watches(tree: &mut UiTree, state: &mut RootState, now: Instant) -> bool {
    let mut warmup_cleared = false;
    let mut index = 0;
    while index < state.exit_watches.len() {
        let node = state.exit_watches[index].node;
        if tree.node(node).is_none() {
            // Removed by other means; the owner disposal is idempotent.
            let watch = state.exit_watches.remove(index);
            watch.owner.dispose();
            continue;
        }
        if state.exit_watches[index].warmup {
            // The exit styles resolve and their transitions start in this
            // frame's style pass; check again in the next frame.
            state.exit_watches[index].warmup = false;
            state.pending_frame = true;
            warmup_cleared = true;
            index += 1;
            continue;
        }
        if tree.reduced_motion || subtree_animations_idle_at(tree, state, node, now) {
            let watch = state.exit_watches.remove(index);
            tree.remove_subtree(node);
            tree.pipeline.apply_deferred_removals(state);
            watch.owner.dispose();
            continue;
        }
        index += 1;
    }
    warmup_cleared
}

/// Returns whether no finite animation in the subtree rooted at `id` is still
/// running at `now`, checking both the framed root state and the stored ones.
fn subtree_animations_idle_at(tree: &UiTree, state: &RootState, id: NodeId, now: Instant) -> bool {
    let mut stack = vec![id];
    let mut visited = FastSet::default();
    while let Some(current) = stack.pop() {
        if !visited.insert(current) {
            continue;
        }
        if state
            .animations
            .get(&current)
            .is_some_and(|anims| anims.has_finite_running_at(now))
        {
            return false;
        }
        for other in tree.pipeline.roots.values() {
            if other
                .animations
                .get(&current)
                .is_some_and(|anims| anims.has_finite_running_at(now))
            {
                return false;
            }
        }
        if let Some(node) = tree.node(current) {
            stack.extend(node.children().iter().copied());
            if let Some(overlay_id) = node.overlay
                && let Some(content) = tree.overlay_content_for(overlay_id)
            {
                stack.push(content);
            }
        }
    }
    true
}

/// Collects the nodes whose published accessibility data may be outdated for
/// any reason other than their position.
///
/// A node is stale when it was marked [`DirtyFlags::ACCESS`], appeared or
/// disappeared, gained or lost the focus, owns an editor, or refers to another
/// node by id. Names and child lists derive from descendants, so all ancestors
/// of a changed node are stale as well.
fn stale_access_nodes(
    tree: &UiTree,
    state: &RootState,
    subtree_ids: &[NodeId],
    hidden: &FastSet<NodeId>,
    suppressed: &FastSet<NodeId>,
    focused: Option<NodeId>,
) -> FastSet<NodeId> {
    let mut stale = FastSet::default();
    for id in subtree_ids {
        let Some(node) = tree.node(*id) else {
            continue;
        };
        let published = state.access_nodes.contains_key(id);
        // Hidden and suppressed nodes are never published, so a node whose
        // publication matches its exclusion is unchanged; comparing only
        // against `hidden` would mark every suppressed node stale each frame.
        let excluded = hidden.contains(id) || suppressed.contains(id);
        let changed = node.dirty.intersects(DirtyFlags::ACCESS)
            || published == excluded
            || focused == Some(*id)
            || state.last_access_focus == Some(*id)
            || node.editor.is_some()
            || node.attributes.iter().any(|binding| {
                matches!(
                    binding.name.as_ref(),
                    "aria-labelledby" | "aria-describedby" | "aria-activedescendant"
                )
            });
        if !changed {
            continue;
        }
        let mut current = Some(*id);
        while let Some(ancestor) = current {
            if !stale.insert(ancestor) {
                break;
            }
            current = tree.node(ancestor).and_then(|node| node.parent);
        }
    }
    stale
}

fn update_access(
    tree: &mut UiTree,
    state: &mut RootState,
    subtree_ids: &[NodeId],
    focused: Option<NodeId>,
    root: NodeId,
) -> AccessUpdate {
    let mut update = AccessUpdate::new();
    let hidden = hidden_access_nodes(tree, root);
    let suppressed = suppressed_access_nodes(tree, root, &hidden);
    let stale = stale_access_nodes(tree, state, subtree_ids, &hidden, &suppressed, focused);
    let mut run_owners = FastSet::default();
    // Ancestors of the current node with the visual offsets accumulated for
    // their children and the forward map from their border-box local space to
    // window space. The map stays unset while no transform occurs, so
    // untransformed nodes keep the scrolled rect bit-identical. `subtree_ids`
    // is in document order, so the parent of every node is still on the stack
    // when the node is reached.
    let mut scrolled: Vec<(NodeId, VisualAccum, Option<Affine>)> = Vec::new();
    for id in subtree_ids {
        let Some(node) = tree.node(*id) else {
            continue;
        };
        while scrolled
            .last()
            .is_some_and(|(ancestor, _, _)| Some(*ancestor) != node.parent)
        {
            scrolled.pop();
        }
        let (offsets, parent_forward, parent_origin) = match scrolled.last() {
            Some((parent_id, offsets, forward)) => {
                let origin = tree.node(*parent_id).map_or(Point::ZERO, |parent| {
                    Point::new(
                        parent.bounds.origin.x + parent.scroll_offset.x,
                        parent.bounds.origin.y + parent.scroll_offset.y,
                    )
                });
                (*offsets, *forward, origin)
            }
            None => (VisualAccum::default(), None, Point::ZERO),
        };
        // The painted box composes the same transform walk painting and hit
        // testing use; without a transform it is the scrolled rect. Layout
        // motion moves the painted box, and the accessibility bounds follow
        // it like hit testing does.
        let (motion_delta, motion_size) = state
            .animations
            .get(id)
            .and_then(|anims| anims.layout_offset())
            .unzip();
        let size = motion_size.unwrap_or(node.bounds.size);
        let mut offset = visual_offset_from_parent_origin(node, parent_origin);
        if let Some(delta) = motion_delta {
            offset = Point::new(offset.x + delta.x, offset.y + delta.y);
        }
        let transform = effective_node_transform(state, *id, &node.computed_style, size);
        let identity = transform_is_identity(&transform);
        let forward = match parent_forward {
            None if identity => None,
            None => {
                // First transform in the chain: seed the map with the scrolled
                // origin, so the composition starts from the position the
                // untransformed walk would publish.
                let mut origin = offsets.rect(node).origin;
                if let Some(delta) = motion_delta {
                    origin = Point::new(origin.x + delta.x, origin.y + delta.y);
                }
                Some(
                    transform_to_affine(&transform, size)
                        .then(Affine::translate(origin.x, origin.y)),
                )
            }
            Some(map) => {
                let step = if identity {
                    Affine::translate(offset.x, offset.y)
                } else {
                    transform_to_affine(&transform, size)
                        .then(Affine::translate(offset.x, offset.y))
                };
                Some(step.then(map))
            }
        };
        if !node.children.is_empty() {
            let mut child_offsets = offsets.descend(node);
            if let Some(delta) = motion_delta {
                child_offsets.motion = Point::new(
                    child_offsets.motion.x + delta.x,
                    child_offsets.motion.y + delta.y,
                );
            }
            scrolled.push((*id, child_offsets, forward));
        }
        if hidden.contains(id) || suppressed.contains(id) {
            if state.access_nodes.remove(id).is_some() {
                state.access_removed.push(*id);
            }
            continue;
        }
        let bounds = match forward {
            None => {
                let mut rect = offsets.rect(node);
                if let Some(painted) = motion_size {
                    rect = Rect::from_origin_size(rect.origin, painted);
                }
                if let Some(delta) = motion_delta {
                    rect = Rect::from_origin_size(
                        Point::new(rect.origin.x + delta.x, rect.origin.y + delta.y),
                        rect.size,
                    );
                }
                rect
            }
            Some(map) => transform_rect_affine(Rect::from_origin_size(Point::ZERO, size), map),
        };
        if !stale.contains(id)
            && let Some(cached) = state.access_nodes.get_mut(id)
        {
            // Nothing the node publishes changed except possibly its
            // position, for example inside a scrolled container. Send a bare
            // move instead of a full copy; consumers apply it to their
            // stored node.
            if cached.bounds != bounds {
                cached.bounds = bounds;
                update.moved.push((*id, bounds));
            }
            continue;
        }
        let dirty = node.dirty.intersects(DirtyFlags::ACCESS);
        let candidate = build_access_node(tree, *id, node, bounds, &hidden, &suppressed);
        let differs = state.access_nodes.get(id) != Some(&candidate);
        let mut changed_run = None;
        if node.editor.is_some() {
            // The text run carries the value, character metrics and the target
            // of the field's selection. Rewriting it costs a shaped layout, so
            // it is only rebuilt when the field or its layout changed;
            // otherwise the published run is reused.
            let run_id = text_run_id(*id);
            if dirty
                || differs
                || node.dirty.intersects(DirtyFlags::LAYOUT)
                || !state.access_nodes.contains_key(&run_id)
            {
                if let Some(run) = build_access_text_run(tree, *id, &candidate) {
                    run_owners.insert(*id);
                    if state.access_nodes.get(&run_id) != Some(&run) {
                        changed_run = Some((run_id, run));
                    }
                }
            } else {
                run_owners.insert(*id);
            }
        }
        if differs {
            state.access_nodes.insert(*id, candidate.clone());
        }
        if dirty || differs {
            update.upsert(candidate);
        }
        if let Some((run_id, run)) = changed_run {
            state.access_nodes.insert(run_id, run.clone());
            update.upsert(run);
        }
    }
    // Retire runs whose field was removed, hidden or lost its editor. Runs live
    // in the same cache, so a reset of the root reports them as removals too.
    let retired: Vec<NodeId> = state
        .access_nodes
        .keys()
        .copied()
        .filter(|id| text_run_owner(*id).is_some_and(|owner| !run_owners.contains(&owner)))
        .collect();
    for id in retired {
        state.access_nodes.remove(&id);
        update.remove(id);
    }
    for id in subtree_ids {
        tree.remove_dirty_flags(*id, DirtyFlags::ACCESS);
    }
    for id in state.access_removed.drain(..) {
        update.remove(id);
    }
    for id in tree.pipeline.orphan_access_removals.drain(..) {
        update.remove(id);
    }
    if state.last_access_focus != focused {
        match focused {
            Some(id) => update.focus = Some(id),
            None => update.clear_focus(),
        }
        state.last_access_focus = focused;
    }
    update
}

struct StyleCtx<'a> {
    hover_chain: &'a FastSet<NodeId>,
    active_chain: &'a FastSet<NodeId>,
    style_paths: &'a FastSet<NodeId>,
    focused: Option<NodeId>,
    focus_visible: bool,
    window_width: f32,
    dark: bool,
    reduced_motion: bool,
    font_scale: f32,
}

impl<'a> StyleCtx<'a> {
    fn new(
        interaction: &'a InteractionStyle,
        snapshot: &PipelineSnapshot,
        style_paths: &'a FastSet<NodeId>,
    ) -> Self {
        Self {
            hover_chain: &interaction.hover_chain,
            active_chain: &interaction.active_chain,
            style_paths,
            focused: interaction.focused,
            focus_visible: interaction.focus_visible,
            window_width: snapshot.window_width,
            dark: snapshot.dark,
            reduced_motion: snapshot.reduced_motion,
            font_scale: snapshot.font_scale,
        }
    }
}

/// Returns the nodes on the ancestor paths of STYLE-dirty nodes in this root.
/// Clean subtrees outside these paths do not need a style visit unless an
/// inherited or interaction trigger explicitly reaches them.
fn style_dirty_paths(tree: &UiTree, subtree_set: &FastSet<NodeId>) -> FastSet<NodeId> {
    let mut paths = FastSet::default();
    for id in tree.dirty_nodes.iter().copied() {
        if !subtree_set.contains(&id)
            || !tree
                .node(id)
                .is_some_and(|node| node.dirty.intersects(DirtyFlags::STYLE))
        {
            continue;
        }
        let mut current = Some(id);
        while let Some(current_id) = current {
            if !subtree_set.contains(&current_id) || !paths.insert(current_id) {
                break;
            }
            current = tree.node(current_id).and_then(|node| node.parent);
        }
    }
    paths
}

fn resolve_style_tree(
    tree: &mut UiTree,
    id: NodeId,
    inherited: &ComputedStyle,
    inherited_trigger: bool,
    group_hover: bool,
    hidden: bool,
    ctx: &StyleCtx<'_>,
) {
    let Some(node) = tree.node(id) else {
        return;
    };
    let dirty_style = node.dirty.intersects(DirtyFlags::STYLE);
    if !dirty_style
        && !inherited_trigger
        && !group_hover
        && !hidden
        && !ctx.style_paths.contains(&id)
    {
        return;
    }
    tree.style_resolve_visits
        .set(tree.style_resolve_visits.get().wrapping_add(1));
    // Keep-alive branches hide through this flag: every node in an inactive
    // branch resolves to `display: none`, which removes the subtree from
    // layout, paint, hit testing, focus traversal, and the accessibility
    // tree while its reactive state stays alive. The flag threads down the
    // recursion so later-mounted children inherit it as well.
    let hidden = hidden || node.keep_alive_hidden;
    if node.is_fragment() {
        let mut new_style = ComputedStyle::inherit_from(inherited);
        if hidden {
            new_style.display = Display::None;
        }
        let mut child_trigger = false;
        if new_style != *node.computed_style {
            child_trigger = inheritable_changed(&node.computed_style, &new_style);
            if let Some(node_mut) = tree.node_mut(id) {
                node_mut.computed_style = Rc::new(new_style);
                tree.bump_hit_revision();
            }
        }
        if dirty_style {
            tree.remove_dirty_flags(id, DirtyFlags::STYLE);
        }
        resolve_child_styles(tree, id, child_trigger, group_hover, hidden, ctx);
        tree.sync_motion_node(id);
        return;
    }
    let in_hover_chain = ctx.hover_chain.contains(&id);
    if dirty_style || inherited_trigger {
        let (new_style, is_group) = {
            let mut classes = node.classes();
            if !node.inline_style.decls().is_empty() {
                classes.push(node.inline_style.clone().into_class());
            }
            let is_group = classes.iter().any(Class::is_group);
            let attrs = node.attributes();
            let data: Vec<(&str, &str)> = attrs
                .iter()
                .filter_map(|(name, value)| {
                    name.strip_prefix("data-").map(|key| (key, value.as_ref()))
                })
                .collect();
            let states = States {
                hover: in_hover_chain,
                focus: ctx.focused == Some(id),
                focus_visible: ctx.focused == Some(id) && ctx.focus_visible,
                active: ctx.active_chain.contains(&id),
                disabled: node.is_disabled(),
                group_hover,
                exiting: node.presence_exiting,
            };
            let cx = ResolveCx {
                states,
                attributes: &data,
                window_width: ctx.window_width,
                dark: ctx.dark,
                rem_px: 16.0 * ctx.font_scale,
                reduced_motion: ctx.reduced_motion,
            };
            let class_refs: Vec<&Class> = classes.iter().collect();
            let mut new_style = rui_style::resolve(&class_refs, &cx, inherited);
            if hidden {
                new_style.display = Display::None;
            }
            (new_style, is_group)
        };
        let mut child_trigger = false;
        if new_style != *node.computed_style {
            let old_style = Rc::clone(&node.computed_style);
            let layout_changed = layout_styles_differ(&old_style, &new_style);
            let was_sticky = old_style.position == Position::Sticky;
            let is_sticky = new_style.position == Position::Sticky;
            if was_sticky != is_sticky {
                tree.track_sticky_transition(was_sticky, is_sticky);
            }
            // C20: reset scroll offset on axes that become overflow:visible.
            let reset_x = old_style.overflow_x != rui_style::Overflow::Visible
                && new_style.overflow_x == rui_style::Overflow::Visible;
            let reset_y = old_style.overflow_y != rui_style::Overflow::Visible
                && new_style.overflow_y == rui_style::Overflow::Visible;
            child_trigger = inheritable_changed(&old_style, &new_style);
            let mut flags = DirtyFlags::PAINT;
            if layout_changed {
                flags = flags.union(DirtyFlags::LAYOUT | DirtyFlags::ACCESS);
            }
            if crate::tree::hit_test_style_changed(&old_style, &new_style) {
                tree.bump_hit_revision();
            }
            if let Some(node_mut) = tree.node_mut(id) {
                node_mut.computed_style = Rc::new(new_style);
                if was_sticky && !is_sticky {
                    node_mut.sticky_offset = Point::ZERO;
                }
                if reset_x {
                    node_mut.scroll_offset.x = 0.0;
                }
                if reset_y {
                    node_mut.scroll_offset.y = 0.0;
                }
            }
            if reset_x || reset_y {
                tree.sync_scrolled_node(id);
            }
            if layout_changed {
                tree.set_layout_style_dirty(id, true);
                tree.mark_rich_text_ancestor_layout_dirty(id);
            }
            tree.add_dirty_flags(id, flags);
            tree.mark_paint_ancestors(id);
        }
        tree.remove_dirty_flags(id, DirtyFlags::STYLE);
        let child_group_hover = group_hover || (in_hover_chain && is_group);
        resolve_child_styles(tree, id, child_trigger, child_group_hover, hidden, ctx);
    } else {
        let child_group_hover = group_hover || (in_hover_chain && node_is_group(node));
        resolve_child_styles(tree, id, false, child_group_hover, hidden, ctx);
    }
    tree.sync_motion_node(id);
}

/// Resolves the styles of all children of `parent` against its current style.
fn resolve_child_styles(
    tree: &mut UiTree,
    parent: NodeId,
    inherited_trigger: bool,
    group_hover: bool,
    hidden: bool,
    ctx: &StyleCtx<'_>,
) {
    let Some(node) = tree.node(parent) else {
        return;
    };
    if node.children.is_empty() && node.exiting_children.is_empty() {
        return;
    }
    let style = Rc::clone(&node.computed_style);
    // Style resolution never changes the tree structure, so the child lists
    // can be read by index instead of being copied. Exiting children resolve
    // too, so their `exit:` classes apply while they fade.
    let mut index = 0;
    loop {
        let child = {
            let Some(node) = tree.node(parent) else {
                break;
            };
            match node.children.get(index) {
                Some(child) => Some(*child),
                None => node
                    .exiting_children
                    .get(index - node.children.len())
                    .copied(),
            }
        };
        let Some(child) = child else {
            break;
        };
        resolve_style_tree(
            tree,
            child,
            &style,
            inherited_trigger,
            group_hover,
            hidden,
            ctx,
        );
        index += 1;
    }
}

fn node_is_group(node: &Node) -> bool {
    node.classes().iter().any(Class::is_group)
}

fn inheritable_changed(old: &ComputedStyle, new: &ComputedStyle) -> bool {
    ComputedStyle::inherit_from(old) != ComputedStyle::inherit_from(new)
}

/// Stretches the auto axes of a window root to the window size.
///
/// The mounted root represents the window content: auto width and height fill
/// the window, while explicit lengths (pixels, percent, min/max/fit content)
/// and min/max constraints keep their meaning.
fn stretch_root_style(style: &mut ComputedStyle, size: Size) {
    if style.width == Length::Auto {
        style.width = Length::Px(size.width);
    }
    if style.height == Length::Auto {
        style.height = Length::Px(size.height);
    }
}

/// Returns whether two styles differ in a property that affects layout.
fn layout_styles_differ(a: &ComputedStyle, b: &ComputedStyle) -> bool {
    a != b && layout_style_key(a) != layout_style_key(b)
}

fn layout_style_key(style: &ComputedStyle) -> ComputedStyle {
    let mut key = style.clone();
    key.z_index = 0;
    key.object_fit = Default::default();
    key.text_decoration = Default::default();
    key.background_color = Rgba::TRANSPARENT;
    key.gradient_direction = GradientDirection::default();
    key.gradient_from = None;
    key.gradient_from_position = 0.0;
    key.gradient_via = None;
    key.gradient_via_position = None;
    key.gradient_to = None;
    key.gradient_to_position = 100.0;
    key.border_color = Rgba::BLACK;
    key.border_top_left_radius = Length::Px(0.0);
    key.border_top_right_radius = Length::Px(0.0);
    key.border_bottom_right_radius = Length::Px(0.0);
    key.border_bottom_left_radius = Length::Px(0.0);
    key.outline_width = 0.0;
    key.outline_color = Rgba::BLACK;
    key.outline_offset = 0.0;
    key.ring_width = 0.0;
    key.ring_color = Rgba::BLACK;
    key.ring_offset = 0.0;
    key.shadows.clear();
    key.opacity = 1.0;
    key.blur = 0.0;
    key.backdrop_blur = 0.0;
    key.transform = Default::default();
    key.transition = Default::default();
    key.animation = None;
    key.cursor = CursorStyle::default();
    key.pointer_events = Default::default();
    key.user_select = Default::default();
    key.has_own_user_select = false;
    key.foreground = Rgba::BLACK;
    key.has_own_foreground = false;
    key.overscroll_x = Default::default();
    key.overscroll_y = Default::default();
    key
}

/// Returns ancestor paths of nodes that need layout synchronization.
fn layout_dirty_paths(tree: &UiTree, subtree_set: &FastSet<NodeId>) -> FastSet<NodeId> {
    let mut paths = FastSet::default();
    for id in tree.dirty_nodes.iter().copied() {
        if !subtree_set.contains(&id)
            || !tree.node(id).is_some_and(|node| {
                node.layout_style_dirty
                    || node
                        .dirty
                        .intersects(DirtyFlags::LAYOUT | DirtyFlags::CHILDREN)
            })
        {
            continue;
        }
        let mut current = Some(id);
        while let Some(current_id) = current {
            if !subtree_set.contains(&current_id) || !paths.insert(current_id) {
                break;
            }
            current = tree.node(current_id).and_then(|node| node.parent);
        }
    }
    paths
}

struct LayoutSync<'a> {
    tree: &'a mut UiTree,
    state: &'a mut RootState,
    engine: &'a mut dyn LayoutEngine,
    /// `None` retains the full sync path for environment and cleanup work.
    layout_paths: Option<&'a FastSet<NodeId>>,
}

impl LayoutSync<'_> {
    fn sync_node(&mut self, id: NodeId) -> Option<LayoutId> {
        self.sync_node_with(id, None)
    }

    /// Syncs the window root, stretching its auto axes to the window size.
    fn sync_root_node(&mut self, id: NodeId, size: Size) -> Option<LayoutId> {
        self.sync_node_with(id, Some(size))
    }

    fn sync_node_with(&mut self, id: NodeId, stretch: Option<Size>) -> Option<LayoutId> {
        if let Some(paths) = self.layout_paths
            && !paths.contains(&id)
        {
            return self.state.layout_ids.get(&id).copied();
        }
        self.tree
            .layout_sync_visits
            .set(self.tree.layout_sync_visits.get().wrapping_add(1));
        let (measured, replaced, mut style, layout_dirty, style_dirty) = {
            let node = self.tree.node(id)?;
            if node.is_fragment() {
                return None;
            }
            let measured = matches!(
                node.kind,
                NodeKind::Text { .. }
                    | NodeKind::RichText
                    | NodeKind::Image { .. }
                    | NodeKind::Svg { .. }
            ) || node.editor.is_some();
            let replaced = matches!(node.kind, NodeKind::Image { .. } | NodeKind::Svg { .. });
            (
                measured,
                replaced,
                Rc::clone(&node.computed_style),
                node.dirty.intersects(DirtyFlags::LAYOUT),
                node.layout_style_dirty,
            )
        };
        if let Some(size) = stretch {
            stretch_root_style(Rc::make_mut(&mut style), size);
        }
        let layout_id = if let Some(existing) = self.state.layout_ids.get(&id).copied() {
            let stored = self.state.layout_states.get_mut(&existing);
            let changed = style_dirty
                || stored.as_ref().is_none_or(|state| {
                    !Rc::ptr_eq(&state.synced, &style)
                        && layout_styles_differ(&state.synced, &style)
                });
            if changed {
                self.engine.update_node(existing, &style);
            }
            if let Some(state) = stored {
                state.synced = style;
            }
            if style_dirty {
                self.tree.set_layout_style_dirty(id, false);
            }
            if measured && layout_dirty {
                self.engine.mark_dirty(existing);
            }
            existing
        } else {
            let created = self.engine.create_node(&style);
            self.state.layout_ids.insert(id, created);
            self.state.layout_nodes.insert(created, id);
            self.state.layout_states.insert(
                created,
                LayoutNodeState {
                    synced: style,
                    children: Vec::new(),
                },
            );
            if measured {
                self.engine.mark_measured(created, true);
            }
            if replaced {
                self.engine.mark_replaced(created, true);
            }
            self.tree.set_layout_style_dirty(id, false);
            created
        };
        if self
            .tree
            .node(id)
            .is_some_and(|node| matches!(node.kind, NodeKind::RichText))
        {
            self.set_children_if_changed(layout_id, &[]);
            return Some(layout_id);
        }
        let child_ids = self.tree.effective_children(id);
        let mut desired = Vec::new();
        for child in child_ids {
            if self
                .tree
                .node(child)
                .is_some_and(|node| !node.is_fragment())
                && let Some(child_layout) = self.sync_node(child)
            {
                desired.push(child_layout);
            }
        }
        self.set_children_if_changed(layout_id, &desired);
        Some(layout_id)
    }

    fn set_children_if_changed(&mut self, parent: LayoutId, desired: &[LayoutId]) {
        let current = self
            .state
            .layout_states
            .get(&parent)
            .map(|state| state.children.as_slice())
            .unwrap_or_default();
        if current == desired {
            return;
        }
        self.engine.set_children(parent, desired);
        if let Some(state) = self.state.layout_states.get_mut(&parent) {
            state.children = desired.to_vec();
        } else {
            self.state.layout_states.insert(
                parent,
                LayoutNodeState {
                    synced: Rc::default(),
                    children: desired.to_vec(),
                },
            );
        }
    }
}

fn text_layout_request(node: &Node) -> Option<(String, TextStyle, ParagraphStyle)> {
    let NodeKind::Text { content } = &node.kind else {
        return None;
    };
    let content = untrack(|| content.get());
    let (text_style, paragraph) = text_style_request(node);
    Some((content, text_style, paragraph))
}

/// Builds the text and paragraph style of a node from its computed style.
fn text_style_request(node: &Node) -> (TextStyle, ParagraphStyle) {
    let style = &node.computed_style;
    let mut text_style = TextStyle::new(style.font_size, style.foreground);
    text_style.font_family = if style.font_family.is_empty() {
        None
    } else {
        Some(style.font_family.to_string())
    };
    text_style.font_weight = style.font_weight;
    text_style.font_style = style.font_style;
    text_style.decoration = style.text_decoration;
    text_style.letter_spacing = style.letter_spacing;
    text_style.line_height = style.line_height;
    let paragraph = ParagraphStyle {
        align: style.text_align,
        max_lines: style.line_clamp.map(|lines| lines as usize),
        line_height: style.line_height,
        white_space: style.white_space,
        text_overflow: style.text_overflow,
        tabular_numbers: false,
    };
    (text_style, paragraph)
}

fn text_style_key(style: &TextStyle) -> TextStyle {
    let mut key_style = style.clone();
    key_style.color = Rgba::BLACK;
    key_style
}

fn text_layout_key(
    content: &str,
    style: &TextStyle,
    paragraph: &ParagraphStyle,
    max_width: Option<f32>,
    scale: f32,
) -> TextLayoutKey {
    TextLayoutKey {
        spans: vec![SpanLayoutKey {
            text: content.to_string(),
            style: text_style_key(style),
            padding_left: 0.0,
            padding_right: 0.0,
        }],
        paragraph: paragraph.clone(),
        max_width,
        scale,
    }
}

fn rich_text_layout_key(
    spans: &[TextSpan],
    padding: &[InlineSpanPadding],
    paragraph: &ParagraphStyle,
    max_width: Option<f32>,
    scale: f32,
) -> TextLayoutKey {
    TextLayoutKey {
        spans: spans
            .iter()
            .enumerate()
            .map(|(index, span)| {
                let pad = padding.get(index).copied().unwrap_or_default();
                SpanLayoutKey {
                    text: span.text.clone(),
                    style: text_style_key(&span.style),
                    padding_left: pad.left,
                    padding_right: pad.right,
                }
            })
            .collect(),
        paragraph: paragraph.clone(),
        max_width,
        scale,
    }
}

/// Shapes text spans, using the padding-aware path only when needed.
fn shape_text_spans(
    text: &mut dyn TextSystem,
    spans: &[TextSpan],
    padding: &[InlineSpanPadding],
    paragraph: &ParagraphStyle,
    max_width: Option<f32>,
    scale: f32,
) -> (Size, Option<Rc<dyn TextLayout>>) {
    let result = if padding.iter().any(|pad| pad.left > 0.0 || pad.right > 0.0) {
        text.layout_with_inline_padding(spans, padding, paragraph, max_width, scale)
    } else {
        text.layout(spans, paragraph, max_width, scale)
    };
    match result {
        Ok(layout) => {
            let size = layout.size();
            (size, Some(layout))
        }
        Err(_) => (Size::ZERO, None),
    }
}

struct RichTextRequest {
    spans: Vec<TextSpan>,
    padding: Vec<InlineSpanPadding>,
    span_nodes: Vec<NodeId>,
    paragraph: ParagraphStyle,
}

fn resolve_inline_padding_length(length: Length) -> f32 {
    match length {
        Length::Px(value) => value.max(0.0),
        Length::Rem(value) => (value * 16.0).max(0.0),
        _ => 0.0,
    }
}

fn inline_horizontal_padding(style: &ComputedStyle) -> (f32, f32) {
    (
        resolve_inline_padding_length(style.padding_left),
        resolve_inline_padding_length(style.padding_right),
    )
}

fn rich_node_hidden(node: &Node) -> bool {
    node.computed_style.display == Display::None || node.keep_alive_hidden || node.presence_exiting
}

fn collect_rich_node(
    tree: &UiTree,
    id: NodeId,
    spans: &mut Vec<TextSpan>,
    padding: &mut Vec<InlineSpanPadding>,
    span_nodes: &mut Vec<NodeId>,
) -> Option<(usize, usize)> {
    let node = tree.node(id)?;
    if rich_node_hidden(node) {
        return None;
    }
    match &node.kind {
        NodeKind::Text { content } => {
            let content = untrack(|| content.get());
            let (style, _) = text_style_request(node);
            let index = spans.len();
            spans.push(TextSpan::new(content, style));
            padding.push(InlineSpanPadding::ZERO);
            span_nodes.push(id);
            Some((index, index))
        }
        NodeKind::Fragment => {
            let mut range: Option<(usize, usize)> = None;
            for child in node.children.iter().copied() {
                if let Some((first, last)) =
                    collect_rich_node(tree, child, spans, padding, span_nodes)
                {
                    range = Some(match range {
                        Some((start, _)) => (start, last),
                        None => (first, last),
                    });
                }
            }
            range
        }
        _ => {
            let mut range: Option<(usize, usize)> = None;
            for child in node.children.iter().copied() {
                if let Some((first, last)) =
                    collect_rich_node(tree, child, spans, padding, span_nodes)
                {
                    range = Some(match range {
                        Some((start, _)) => (start, last),
                        None => (first, last),
                    });
                }
            }
            if let Some((first, last)) = range {
                let (left, right) = inline_horizontal_padding(&node.computed_style);
                padding[first].left += left;
                padding[last].right += right;
            }
            range
        }
    }
}

fn collect_rich_text_request(tree: &UiTree, node: &Node) -> RichTextRequest {
    let (_, paragraph) = text_style_request(node);
    let mut spans = Vec::new();
    let mut padding = Vec::new();
    let mut span_nodes = Vec::new();
    for child in node.children.iter().copied() {
        let _ = collect_rich_node(tree, child, &mut spans, &mut padding, &mut span_nodes);
    }
    RichTextRequest {
        spans,
        padding,
        span_nodes,
        paragraph,
    }
}

/// One line fragment of an inline node in rich-text layout coordinates.
#[derive(Clone, Copy)]
struct LineFragment {
    top: f32,
    height: f32,
    left: f32,
    right: f32,
}

fn fragments_on_same_line(a: LineFragment, b: LineFragment) -> bool {
    if (a.top - b.top).abs() < 0.5 {
        return true;
    }
    let a_bottom = a.top + a.height;
    let b_bottom = b.top + b.height;
    a.height > 0.0 && b.height > 0.0 && a.top < b_bottom && b.top < a_bottom
}

fn merge_line_fragments(target: &mut Vec<LineFragment>, source: &[LineFragment]) {
    for fragment in source {
        if let Some(existing) = target
            .iter_mut()
            .find(|existing| fragments_on_same_line(**existing, *fragment))
        {
            existing.left = existing.left.min(fragment.left);
            existing.right = existing.right.max(fragment.right);
        } else {
            target.push(*fragment);
        }
    }
    target.sort_by(|a, b| a.top.total_cmp(&b.top));
}

fn line_boxes(layout: &dyn TextLayout) -> Vec<(f32, f32)> {
    let mut boxes = Vec::new();
    let mut top = 0.0_f32;
    for line in layout.lines() {
        boxes.push((top, line.height));
        top += line.height;
    }
    boxes
}

fn line_index_for_y(boxes: &[(f32, f32)], y: f32) -> usize {
    if boxes.is_empty() {
        return 0;
    }
    for (index, (top, height)) in boxes.iter().enumerate() {
        if y < top + height {
            return index;
        }
    }
    boxes.len() - 1
}

fn span_line_fragments(rects: &[Rect], boxes: &[(f32, f32)]) -> Vec<LineFragment> {
    let mut fragments = Vec::new();
    for rect in rects {
        if rect.size.width <= 0.0 || rect.size.height <= 0.0 {
            continue;
        }
        let (top, height) = if boxes.is_empty() {
            (rect.top(), rect.size.height)
        } else {
            let line = line_index_for_y(boxes, rect.top() + rect.size.height * 0.5);
            boxes[line]
        };
        merge_line_fragments(
            &mut fragments,
            &[LineFragment {
                top,
                height,
                left: rect.left(),
                right: rect.right(),
            }],
        );
    }
    fragments
}

fn collect_inline_fragments(
    tree: &UiTree,
    parent: NodeId,
    boxes: &[(f32, f32)],
    span_rects: &[Vec<Rect>],
    span_index_by_node: &FastMap<NodeId, usize>,
    fragments_by_node: &mut FastMap<NodeId, Vec<LineFragment>>,
) -> Vec<LineFragment> {
    let mut result = Vec::new();
    let Some(node) = tree.node(parent) else {
        return result;
    };
    for child_id in node.children.iter().copied() {
        let Some(child) = tree.node(child_id) else {
            continue;
        };
        if rich_node_hidden(child) {
            continue;
        }
        match &child.kind {
            NodeKind::Fragment => {
                let fragments = collect_inline_fragments(
                    tree,
                    child_id,
                    boxes,
                    span_rects,
                    span_index_by_node,
                    fragments_by_node,
                );
                merge_line_fragments(&mut result, &fragments);
            }
            NodeKind::Text { .. } => {
                let fragments = span_index_by_node
                    .get(&child_id)
                    .and_then(|index| span_rects.get(*index))
                    .map(|rects| span_line_fragments(rects, boxes))
                    .unwrap_or_default();
                fragments_by_node.insert(child_id, fragments.clone());
                merge_line_fragments(&mut result, &fragments);
            }
            _ => {
                let mut fragments = collect_inline_fragments(
                    tree,
                    child_id,
                    boxes,
                    span_rects,
                    span_index_by_node,
                    fragments_by_node,
                );
                if !fragments.is_empty() {
                    let (left, right) = inline_horizontal_padding(&child.computed_style);
                    fragments.sort_by(|a, b| a.top.total_cmp(&b.top));
                    if let Some(first) = fragments.first_mut() {
                        first.left -= left;
                    }
                    if let Some(last) = fragments.last_mut() {
                        last.right += right;
                    }
                }
                fragments_by_node.insert(child_id, fragments.clone());
                merge_line_fragments(&mut result, &fragments);
            }
        }
    }
    result
}

fn rect_union_opt(rects: &[Rect]) -> Rect {
    let mut iter = rects.iter().copied();
    let Some(first) = iter.next() else {
        return Rect::ZERO;
    };
    iter.fold(first, rect_union)
}

#[cfg(test)]
thread_local! {
    static RICH_GEOMETRY_COMPUTATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Key rebuilds for plain text nodes in `refresh_text_layouts`; the
    /// static-content fast path must not take this path when nothing changed.
    static TEXT_KEY_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Access node builds in `build_access_node`; tests use the counter to
    /// prove suppressed nodes do not stale their ancestors in every frame.
    static ACCESS_NODE_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Node lookups while layout passes derive fragment bounds and scroll
    /// extents; ordering the nodes must not add a walk to the root per node.
    static DERIVED_BOX_LOOKUPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Lists the inline nodes of a rich text in document order.
fn collect_inline_nodes(tree: &UiTree, parent: NodeId, nodes: &mut Vec<InlineNode>) {
    let Some(node) = tree.node(parent) else {
        return;
    };
    for id in node.children.iter().copied() {
        let Some(child) = tree.node(id) else {
            continue;
        };
        nodes.push(InlineNode {
            id,
            parent: child.parent,
            hidden: rich_node_hidden(child),
            padding: inline_horizontal_padding(&child.computed_style),
        });
        collect_inline_nodes(tree, id, nodes);
    }
}

/// Computes the boxes of all inline nodes relative to the content origin.
fn compute_rich_text_geometry(
    tree: &UiTree,
    rich_id: NodeId,
    layout: &dyn TextLayout,
    span_rects: &[Vec<Rect>],
    span_nodes: &[NodeId],
) -> Vec<InlineBoxes> {
    #[cfg(test)]
    RICH_GEOMETRY_COMPUTATIONS.with(|count| count.set(count.get() + 1));
    let Some(rich) = tree.node(rich_id) else {
        return Vec::new();
    };
    let boxes = line_boxes(layout);
    let mut span_index_by_node = FastMap::default();
    for (index, node) in span_nodes.iter().enumerate() {
        span_index_by_node.insert(*node, index);
    }
    let mut fragments_by_node = FastMap::default();
    let _ = collect_inline_fragments(
        tree,
        rich_id,
        &boxes,
        span_rects,
        &span_index_by_node,
        &mut fragments_by_node,
    );
    let mut descendants = Vec::new();
    for child in rich.children.iter().copied() {
        tree.collect_subtree(child, &mut descendants);
    }
    let mut updates = Vec::new();
    for id in descendants {
        let Some(node) = tree.node(id) else {
            continue;
        };
        if node.is_fragment() {
            continue;
        }
        let fragments = fragments_by_node.get(&id).map(Vec::as_slice).unwrap_or(&[]);
        let relative: Vec<Rect> = fragments
            .iter()
            .filter_map(|fragment| {
                let width = (fragment.right - fragment.left).max(0.0);
                if width <= 0.0 || fragment.height <= 0.0 {
                    return None;
                }
                Some(Rect::new(
                    fragment.left,
                    fragment.top,
                    width,
                    fragment.height,
                ))
            })
            .collect();
        let bounds = rect_union_opt(&relative);
        let fragments = relative
            .iter()
            .map(|rect| {
                Rect::new(
                    rect.left() - bounds.left(),
                    rect.top() - bounds.top(),
                    rect.size.width,
                    rect.size.height,
                )
            })
            .collect();
        updates.push(InlineBoxes {
            id,
            bounds,
            fragments,
        });
    }
    updates
}

/// Recomputes the inline boxes of a rich text unless its layout and inline
/// nodes are the ones they were computed from.
fn refresh_rich_geometry(tree: &UiTree, state: &mut RootState, id: NodeId) {
    let Some(text) = state.text_layouts.get(&id) else {
        return;
    };
    let Some(layout) = text.layout.as_ref() else {
        state.rich_geometry.remove(&id);
        return;
    };
    let mut inline_nodes = Vec::new();
    collect_inline_nodes(tree, id, &mut inline_nodes);
    if state.rich_geometry.get(&id).is_some_and(|cached| {
        Rc::ptr_eq(&cached.layout, layout)
            && cached.span_nodes == text.span_nodes
            && cached.inline_nodes == inline_nodes
    }) {
        return;
    }
    let span_rects = layout.span_rects();
    let boxes =
        compute_rich_text_geometry(tree, id, layout.as_ref(), &span_rects, &text.span_nodes);
    state.rich_geometry.insert(
        id,
        CachedRichGeometry {
            layout: Rc::clone(layout),
            span_nodes: text.span_nodes.clone(),
            inline_nodes,
            span_rects,
            boxes,
        },
    );
}

/// Moves the cached inline boxes to the content origin of their rich text and
/// returns the nodes whose bounds or fragments changed.
///
/// Every box is compared, so bounds that were shifted elsewhere are corrected.
fn apply_rich_geometry(tree: &mut UiTree, state: &RootState, id: NodeId) -> Vec<NodeId> {
    let mut changed = Vec::new();
    let (Some(rich), Some(cached)) = (tree.node(id), state.rich_geometry.get(&id)) else {
        return changed;
    };
    let origin = Point::new(
        rich.bounds.origin.x + rich.layout_border.left + rich.layout_padding.left,
        rich.bounds.origin.y + rich.layout_border.top + rich.layout_padding.top,
    );
    for inline in &cached.boxes {
        let Some(node) = tree.node_mut(inline.id) else {
            continue;
        };
        // Nodes without a visible fragment keep empty bounds at zero.
        let bounds = if inline.fragments.is_empty() {
            Rect::ZERO
        } else {
            Rect::new(
                origin.x + inline.bounds.origin.x,
                origin.y + inline.bounds.origin.y,
                inline.bounds.size.width,
                inline.bounds.size.height,
            )
        };
        if node.bounds != bounds || node.inline_fragments != inline.fragments {
            node.bounds = bounds;
            node.inline_fragments.clone_from(&inline.fragments);
            changed.push(inline.id);
            tree.bump_hit_revision();
        }
    }
    changed
}

/// Measures a replaced element (image or SVG) from its intrinsic size.
///
/// Returns `None` for nodes that are not replaced elements. The source mapping
/// mirrors the paint pass through [`ImageSource::from`]. The intrinsic size comes from
/// the tree's image sizer service; without one, or when the source has no
/// readable size, the node measures zero like before.
fn measure_replaced(tree: &UiTree, node: &Node, input: &MeasureInput) -> Option<Size> {
    let source = match &node.kind {
        NodeKind::Image { src, .. } => {
            let src = untrack(|| src.get());
            if src.is_empty() {
                return Some(Size::ZERO);
            }
            ImageSource::from(src)
        }
        NodeKind::Svg { markup } => {
            let markup = untrack(|| markup.get());
            if markup.is_empty() {
                return Some(Size::ZERO);
            }
            ImageSource::Svg(Arc::from(markup.as_str()))
        }
        _ => return None,
    };
    let intrinsic = tree.image_sizer.as_ref().and_then(|sizer| sizer(&source));
    Some(replaced_size(&node.computed_style, intrinsic, input))
}

/// Computes the measured size of a replaced element.
///
/// Without style width or height the intrinsic size applies; with one given
/// side the other follows the intrinsic aspect ratio; with both given sides
/// the style sizes apply. A missing or empty intrinsic size measures zero.
fn replaced_size(style: &ComputedStyle, intrinsic: Option<Size>, input: &MeasureInput) -> Size {
    let Some(intrinsic) = intrinsic else {
        return Size::ZERO;
    };
    if intrinsic.width <= 0.0 || intrinsic.height <= 0.0 {
        return Size::ZERO;
    }
    let width = given_side(style.width, input.available_width);
    let height = given_side(style.height, input.available_height);
    match (width, height) {
        (Some(width), Some(height)) => Size::new(width, height),
        (Some(width), None) => Size::new(width, width * intrinsic.height / intrinsic.width),
        (None, Some(height)) => Size::new(height * intrinsic.width / intrinsic.height, height),
        (None, None) => intrinsic,
    }
}

/// Returns a style length as a definite logical-pixel size.
///
/// Percentages resolve through the layout engine, which reports the resolved
/// value as definite available space; keyword sizes are not definite here.
fn given_side(length: Length, available: AvailableSpace) -> Option<f32> {
    match length {
        Length::Px(value) => Some(value),
        Length::Rem(value) => Some(value * 16.0),
        Length::Percent(_) => available.resolve(),
        _ => None,
    }
}

fn measure_node(
    tree: &UiTree,
    layout_nodes: &FastMap<LayoutId, NodeId>,
    text_layouts: &mut FastMap<NodeId, CachedText>,
    touched: &mut FastSet<NodeId>,
    text: &mut dyn TextSystem,
    input: MeasureInput,
    scale: f32,
) -> Size {
    let Some(node_id) = layout_nodes.get(&input.node).copied() else {
        return Size::ZERO;
    };
    let Some(node) = tree.node(node_id) else {
        return Size::ZERO;
    };
    if let Some(size) = measure_replaced(tree, node, &input) {
        return size;
    }
    if let Some(editor) = node.editor() {
        return measure_editor(&editor, node, input.available_width);
    }
    if matches!(node.kind, NodeKind::RichText) {
        let mut request = collect_rich_text_request(tree, node);
        if input.available_width == AvailableSpace::MinContent {
            request.paragraph.text_overflow = TextOverflow::Clip;
        }
        let max_width = input.available_width.resolve();
        let key = rich_text_layout_key(
            &request.spans,
            &request.padding,
            &request.paragraph,
            max_width,
            scale,
        );
        if let Some(cached) = text_layouts.get_mut(&node_id)
            && cached.same_content(&key)
        {
            if let Some(size) = cached.find(&key).map(|variant| variant.size) {
                cached.span_nodes = request.span_nodes;
                return size;
            }
            let (size, layout) = shape_text_spans(
                text,
                &request.spans,
                &request.padding,
                &request.paragraph,
                max_width,
                scale,
            );
            cached.span_nodes = request.span_nodes;
            touched.insert(node_id);
            cached.insert_variant(key, size, layout);
            return size;
        }
        let (size, layout) = shape_text_spans(
            text,
            &request.spans,
            &request.padding,
            &request.paragraph,
            max_width,
            scale,
        );
        touched.insert(node_id);
        text_layouts.insert(
            node_id,
            CachedText::new(key, size, layout, request.span_nodes),
        );
        return size;
    }
    let Some((content, text_style, mut paragraph)) = text_layout_request(node) else {
        return Size::ZERO;
    };
    if input.available_width == AvailableSpace::MinContent {
        paragraph.text_overflow = TextOverflow::Clip;
    }
    let max_width = input.available_width.resolve();
    let key = text_layout_key(&content, &text_style, &paragraph, max_width, scale);
    if let Some(cached) = text_layouts.get_mut(&node_id)
        && cached.same_content(&key)
    {
        if let Some(size) = cached.find(&key).map(|variant| variant.size) {
            return size;
        }
        let span = TextSpan::new(content, text_style);
        let (size, layout) = match text.layout(&[span], &paragraph, max_width, scale) {
            Ok(layout) => {
                let size = layout.size();
                (size, Some(layout))
            }
            Err(_) => (Size::ZERO, None),
        };
        touched.insert(node_id);
        cached.insert_variant(key, size, layout);
        return size;
    }
    let span = TextSpan::new(content, text_style);
    let (size, layout) = match text.layout(&[span], &paragraph, max_width, scale) {
        Ok(layout) => {
            let size = layout.size();
            (size, Some(layout))
        }
        Err(_) => (Size::ZERO, None),
    };
    touched.insert(node_id);
    text_layouts.insert(node_id, CachedText::new(key, size, layout, Vec::new()));
    size
}

/// Measures an editor node by shaping its current text at the requested width.
///
/// Single-line editors (role `TextInput`) never wrap; multi-line editors wrap
/// at the available width. `MinContent` shapes at width zero, which yields the
/// longest unbreakable word, mirroring the text-node convention. The
/// measurement leaves the live editor's own width untouched when the editor
/// supports non-mutating measurement, so a flex row asking several widths does
/// not reshape the whole buffer per width.
fn measure_editor(editor: &EditorHandle, node: &Node, available: AvailableSpace) -> Size {
    let single_line = is_single_line(node);
    let width = match (single_line, available) {
        (true, AvailableSpace::MinContent) => Some(0.0),
        (true, _) => None,
        (false, AvailableSpace::Definite(width)) => Some(width.max(0.0)),
        (false, AvailableSpace::MinContent) => Some(0.0),
        (false, AvailableSpace::MaxContent) => None,
    };
    let mut editor = editor.borrow_mut();
    let (text_style, _) = text_style_request(node);
    if editor.style() != &text_style {
        editor.set_style(text_style);
    }
    editor.set_alignment(node.computed_style.text_align);
    editor.set_wrap(!single_line);
    if let Some(size) = editor.measure(width) {
        return size;
    }
    editor.set_width(width);
    editor
        .layout()
        .map(|layout| layout.size())
        .unwrap_or(Size::ZERO)
}

/// Selects which nodes `refresh_text_layouts` re-checks after layout.
struct TextRefreshScope<'a> {
    skip: &'a FastSet<NodeId>,
    candidates: &'a FastSet<NodeId>,
    full: bool,
}

impl TextRefreshScope<'_> {
    fn includes(&self, id: &NodeId) -> bool {
        !self.skip.contains(id) && (self.full || self.candidates.contains(id))
    }
}

fn refresh_text_layouts(
    tree: &mut UiTree,
    state: &mut RootState,
    text: &mut dyn TextSystem,
    boxes: &FastMap<LayoutId, AbsoluteLayout>,
    scale: f32,
    scope: TextRefreshScope<'_>,
) -> Vec<NodeId> {
    let mut targets = Vec::new();
    for (layout_id, node_id) in &state.layout_nodes {
        if !scope.includes(node_id) {
            continue;
        }
        if let Some(layout) = boxes.get(layout_id) {
            targets.push((*node_id, *layout));
        }
    }
    let mut rich_texts = Vec::new();
    for (node_id, layout) in targets {
        let Some(node) = tree.node(node_id) else {
            continue;
        };
        if node.computed_style.display == Display::None {
            continue;
        }
        let content_width =
            (layout.rect.size.width - layout.padding.horizontal() - layout.border.horizontal())
                .max(0.0);
        let max_width = Some(content_width);
        if matches!(node.kind, NodeKind::RichText) {
            let mut request = collect_rich_text_request(tree, node);
            let key = rich_text_layout_key(
                &request.spans,
                &request.padding,
                &request.paragraph,
                max_width,
                scale,
            );
            let mut activated = false;
            let reused = state.text_layouts.get_mut(&node_id).is_some_and(|cached| {
                if !cached.same_content(&key)
                    || !cached
                        .find(&key)
                        .is_some_and(|variant| variant.layout.is_some())
                {
                    return false;
                }
                activated = cached.key != key;
                cached.activate(&key);
                cached.span_nodes = std::mem::take(&mut request.span_nodes);
                true
            });
            if !reused || activated {
                state.text_touched.insert(node_id);
            }
            if !reused {
                let (size, layout) = shape_text_spans(
                    text,
                    &request.spans,
                    &request.padding,
                    &request.paragraph,
                    max_width,
                    scale,
                );
                if let Some(cached) = state.text_layouts.get_mut(&node_id)
                    && cached.same_content(&key)
                {
                    cached.insert_variant(key.clone(), size, layout);
                    cached.activate(&key);
                    cached.span_nodes = std::mem::take(&mut request.span_nodes);
                } else {
                    state.text_layouts.insert(
                        node_id,
                        CachedText::new(key, size, layout, std::mem::take(&mut request.span_nodes)),
                    );
                }
            }
            refresh_rich_geometry(tree, state, node_id);
            rich_texts.push(node_id);
            continue;
        }
        let NodeKind::Text { content } = &node.kind else {
            continue;
        };
        let (text_style, paragraph) = text_style_request(node);
        // Static content cannot change between frames, so it is compared
        // against the cached key by reference: when style, width, and scale
        // are unchanged too, the content clone and key rebuild are skipped.
        // Signal, memo, and closure content has no safe cheap change check
        // and keeps the evaluated path below.
        if let Prop::Value(static_content) = content
            && let Some(cached) = state.text_layouts.get(&node_id)
            && cached.layout.is_some()
            && let [span] = cached.key.spans.as_slice()
            && span.text == static_content.as_str()
            && span.style == text_style_key(&text_style)
            && span.padding_left == 0.0
            && span.padding_right == 0.0
            && cached.key.paragraph == paragraph
            && cached.key.max_width == max_width
            && cached.key.scale == scale
        {
            continue;
        }
        #[cfg(test)]
        TEXT_KEY_BUILDS.with(|count| count.set(count.get() + 1));
        let content = untrack(|| content.get());
        let key = text_layout_key(&content, &text_style, &paragraph, max_width, scale);
        let mut activated = false;
        let reused = state.text_layouts.get_mut(&node_id).is_some_and(|cached| {
            if !cached.same_content(&key)
                || !cached
                    .find(&key)
                    .is_some_and(|variant| variant.layout.is_some())
            {
                return false;
            }
            activated = cached.key != key;
            cached.activate(&key);
            true
        });
        if reused {
            if activated {
                state.text_touched.insert(node_id);
            }
            continue;
        }
        state.text_touched.insert(node_id);
        let span = TextSpan::new(content, text_style);
        let (size, layout) = match text.layout(&[span], &paragraph, max_width, scale) {
            Ok(layout) => {
                let size = layout.size();
                (size, Some(layout))
            }
            Err(_) => (Size::ZERO, None),
        };
        if let Some(cached) = state.text_layouts.get_mut(&node_id)
            && cached.same_content(&key)
        {
            cached.insert_variant(key.clone(), size, layout);
            cached.activate(&key);
        } else {
            state
                .text_layouts
                .insert(node_id, CachedText::new(key, size, layout, Vec::new()));
        }
    }
    let mut changed = Vec::new();
    for id in rich_texts {
        changed.extend(apply_rich_geometry(tree, state, id));
    }
    for id in &changed {
        tree.mark_node_dirty(*id, DirtyFlags::PAINT | DirtyFlags::ACCESS);
    }
    changed
}

/// Re-runs canvas draw closures whose content size or tracked signals changed
/// and rebuilds their scene items.
///
/// Runs after layout so the content size is current. Signals read inside a
/// draw closure are committed to the node's invalidation effect; when one of
/// them changes, the effect marks the node paint-dirty and the next frame
/// re-runs the draw here. Without a signal or size change the closure is not
/// called again; a scale change only reshapes the recorded text commands.
fn refresh_canvas_draws(
    tree: &mut UiTree,
    state: &mut RootState,
    text: &mut dyn TextSystem,
    scale: f32,
    subtree_set: &FastSet<NodeId>,
    paint_bounds: &mut PaintBounds,
) {
    // Only canvas nodes can redraw, so the canvas list replaces the walk over
    // the whole subtree.
    let canvas_ids: Vec<NodeId> = tree
        .canvas_nodes
        .iter()
        .filter(|id| subtree_set.contains(*id))
        .copied()
        .collect();
    for id in canvas_ids.iter() {
        let extracted = tree.node(*id).and_then(|node| match &node.kind {
            NodeKind::Canvas(draw) if node.computed_style.display != Display::None => {
                Some((draw.clone(), node.layout_content_size))
            }
            _ => None,
        });
        let Some((draw, size)) = extracted else {
            continue;
        };
        let generation = draw.state.generation.get();
        let cached = state.canvas.get(id);
        let redraw =
            cached.is_none_or(|cached| cached.size != size || cached.generation != generation);
        let reshape = redraw || cached.is_none_or(|cached| cached.scale != scale);
        if !reshape {
            continue;
        }
        if cached.is_none() {
            // The first draw establishes the content bounds needed for culling.
            if node_incoming_clip(tree, state, *id).is_none() {
                continue;
            }
        } else if node_is_culled(tree, state, paint_bounds, *id) {
            // A canvas outside every clip is not redrawn while culled; the
            // pending generation is picked up when it scrolls back into view.
            continue;
        }
        let mut commands = None;
        if redraw {
            let mut ctx = CanvasContext::new();
            match draw.state.effect_id.get() {
                Some(observer) => {
                    // Track the signals the closure reads and subscribe the
                    // invalidation effect to them.
                    let ((), deps) = run_observed_versions(observer, || {
                        draw.invoke(&mut ctx, size);
                    });
                    replace_observer_deps(observer, deps);
                }
                None => draw.invoke(&mut ctx, size),
            }
            commands = Some(ctx.finish());
        }
        let commands = commands.unwrap_or_else(|| {
            cached
                .map(|cached| cached.commands.clone())
                .unwrap_or_default()
        });
        let items = build_canvas_items(&commands, text, scale);
        state.canvas.insert(
            *id,
            CachedCanvas {
                size,
                scale,
                generation,
                commands,
                items,
            },
        );
        // The paint phase must re-emit this node with the new items.
        tree.mark_node_dirty(*id, DirtyFlags::PAINT);
        paint_bounds.invalidate_path(tree, *id);
    }
}

/// Notifies `on:resize` handlers whose content-box size, border-box size, or
/// scale factor changed since the last notification.
///
/// Runs after layout on every frame; the change check against
/// [`RootState::resize_notified`] means the first layout notifies and an
/// unchanged frame does not, so handlers cannot trigger an endless frame
/// loop by themselves. The event still carries the content size; handlers read
/// the border box from the node's published bounds, which layout publishes
/// before this dispatch. Moving a node without resizing it does not notify.
fn dispatch_resize_events(
    tree: &mut UiTree,
    state: &mut RootState,
    scale: f32,
    subtree_ids: &[NodeId],
) {
    for id in subtree_ids {
        let extracted = tree.node(*id).and_then(|node| {
            if node.computed_style.display == Display::None {
                return None;
            }
            let has_handler = node
                .handlers
                .iter()
                .any(|(event, _)| *event == Event::Resize);
            has_handler.then_some((node.layout_content_size, node.bounds.size))
        });
        let Some((size, border_box)) = extracted else {
            continue;
        };
        let key = (size, border_box, scale.to_bits());
        if state.resize_notified.get(id) == Some(&key) {
            continue;
        }
        state.resize_notified.insert(*id, key);
        tree.dispatch_resize(*id, size, scale);
    }
}

/// Converts recorded canvas commands into scene items in content-local
/// coordinates, shaping text commands through the text system.
fn build_canvas_items(
    commands: &[CanvasCommand],
    text: &mut dyn TextSystem,
    scale: f32,
) -> Vec<SceneItem> {
    let mut items = Vec::new();
    for command in commands {
        match command {
            CanvasCommand::Path(path) => items.push(SceneItem::Path(path.clone())),
            CanvasCommand::Text(text_command) => {
                let span = TextSpan::new(text_command.text.clone(), text_command.style.clone());
                // Canvas text does not wrap and preserves whitespace verbatim.
                let paragraph = ParagraphStyle {
                    white_space: WhiteSpace::Pre,
                    ..ParagraphStyle::default()
                };
                let Ok(layout) = text.layout(&[span], &paragraph, None, scale) else {
                    continue;
                };
                // Glyph positions are relative to the layout top; shift them
                // so the first line's baseline lands on the command origin,
                // matching web canvas `fillText` baseline semantics.
                let baseline = layout
                    .lines()
                    .first()
                    .map(|line| line.baseline)
                    .unwrap_or(0.0);
                for mut run in layout.glyph_runs() {
                    // The layout cache keys ignore color, so a run can carry
                    // the color of an earlier shape; paint the command's
                    // color. Color emoji runs render from the color atlas,
                    // whose shader ignores the run color.
                    run.color = text_command.style.color;
                    run.glyphs.translate(Point::new(
                        text_command.origin.x,
                        text_command.origin.y - baseline,
                    ));
                    items.push(SceneItem::GlyphRun(run));
                }
            }
        }
    }
    items
}

/// Synchronizes an editor node with its computed style and content width,
/// scrolls the editor's own content minimally so the caret stays visible,
/// centers a single line vertically in the field, and returns whether the
/// field is empty plus the editor scroll offset.
fn sync_editor_parts(node: &Node, editor_handle: &EditorHandle) -> (bool, Point) {
    let single_line = is_single_line(node);
    let content_width = (node.bounds.size.width
        - node.layout_padding.horizontal()
        - node.layout_border.horizontal())
    .max(0.0);
    let content_height =
        (node.bounds.size.height - node.layout_padding.vertical() - node.layout_border.vertical())
            .max(0.0);
    let mut editor = editor_handle.borrow_mut();
    // Sync the editor style with the node's computed style so typography
    // classes shape the editor text like plain text nodes.
    let (text_style, _) = text_style_request(node);
    if editor.style() != &text_style {
        editor.set_style(text_style);
    }
    editor.set_alignment(node.computed_style.text_align);
    editor.set_wrap(!single_line);
    editor.set_width(Some(content_width));
    let layout = editor.layout();
    let selection = editor.selection();
    // A field with an active preedit is not empty: the composition lives in
    // the editor buffer while `text()` reports only the committed text, so
    // the placeholder must not be shaped.
    let empty = editor.text().is_empty() && editor.preedit().is_none();
    // Scroll the content so the caret stays visible. The offset lives on the
    // editor itself, so it travels with the primitive instead of pipeline
    // state shared with the general scroll system.
    let mut offset = editor.scroll_offset();
    if let Some(layout) = &layout {
        let focus = selection.focus;
        let caret = layout
            .caret_rect(focus, Affinity::Downstream)
            .or_else(|| layout.caret_rect(focus, Affinity::Upstream));
        if let Some(caret) = caret {
            if caret.left() < offset.x {
                offset.x = caret.left();
            } else if caret.right() > offset.x + content_width {
                offset.x = caret.right() - content_width;
            }
            if caret.top() < offset.y {
                offset.y = caret.top();
            } else if caret.bottom() > offset.y + content_height {
                offset.y = caret.bottom() - content_height;
            }
        }
        let (min_x, max_x) = editor_content_x_scroll_bounds(layout.as_ref(), content_width);
        let max_y = (layout.size().height - content_height).max(0.0);
        offset.x = offset.x.clamp(min_x, max_x);
        offset.y = offset.y.clamp(0.0, max_y);
        // A single line sits in the vertical middle of the field, like a native
        // input. The offset is negative in a taller field and positive when
        // the padding leaves less than a line, so the caret never shifts the
        // text off center. It moves text, placeholder, caret, selection, IME
        // area and pointer mapping together; whole pixels keep the glyphs on
        // the pixel grid.
        let slack = content_height - layout.size().height;
        if single_line {
            offset.y = -(slack / 2.0).round();
        }
    } else {
        offset = Point::ZERO;
    }
    editor.set_scroll_offset(offset);
    (empty, offset)
}

/// Returns the focused editor's caret rectangle in window coordinates,
/// reflecting the editor's internal scroll offset (updated here) and all
/// ancestor scroll offsets and transforms.
fn caret_window_rect(tree: &UiTree, state: &RootState, id: NodeId) -> Option<Rect> {
    let node = tree.node(id)?;
    if node.computed_style.display == Display::None {
        return None;
    }
    let editor_handle = node.editor()?;
    let (_, offset) = sync_editor_parts(node, &editor_handle);
    let origin = Point::new(
        node.layout_border.left + node.layout_padding.left - offset.x,
        node.layout_border.top + node.layout_padding.top - offset.y,
    );
    let map = tree
        .window_to_local_affine_framing(id, &state.animations)?
        .then(Affine::translate(-origin.x, -origin.y));
    let to_window = map.inverse()?;
    let caret = {
        let editor = editor_handle.borrow();
        let layout = editor.layout()?;
        let focus = editor.selection().focus;
        layout
            .caret_rect(focus, Affinity::Downstream)
            .or_else(|| layout.caret_rect(focus, Affinity::Upstream))?
    };
    let left = caret.left();
    let top = caret.top();
    let right = left + caret.size.width.max(1.0);
    let bottom = top + caret.size.height;
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for corner in [
        Point::new(left, top),
        Point::new(right, top),
        Point::new(left, bottom),
        Point::new(right, bottom),
    ] {
        let mapped = to_window.transform_point(corner);
        min_x = min_x.min(mapped.x);
        min_y = min_y.min(mapped.y);
        max_x = max_x.max(mapped.x);
        max_y = max_y.max(mapped.y);
    }
    Some(Rect::new(min_x, min_y, max_x - min_x, max_y - min_y))
}

/// Prepares editor nodes for painting: sets the final wrap width, adjusts the
/// scroll offset so the caret stays visible, publishes the layout origin used
/// to map pointer positions into editor coordinates, and shapes the
/// placeholder of empty editors.
fn prepare_editors(
    tree: &UiTree,
    state: &mut RootState,
    text: &mut dyn TextSystem,
    subtree_ids: &[NodeId],
    scale: f32,
) {
    for id in subtree_ids {
        let Some(node) = tree.node(*id) else {
            continue;
        };
        let Some(editor_handle) = node.editor() else {
            continue;
        };
        if node.computed_style.display == Display::None {
            continue;
        }
        let single_line = is_single_line(node);
        let content_width = (node.bounds.size.width
            - node.layout_padding.horizontal()
            - node.layout_border.horizontal())
        .max(0.0);
        let (empty, offset) = sync_editor_parts(node, &editor_handle);
        // Publish the window-to-layout map: the inverse ancestor transform
        // chain plus the content origin minus scroll offset in node-local
        // space, so pointer mapping and the IME area agree with hit-testing.
        // The framing variant sees the animations of the root being framed,
        // which is out of `pipeline.roots` while the frame runs.
        let origin = Point::new(
            node.layout_border.left + node.layout_padding.left - offset.x,
            node.layout_border.top + node.layout_padding.top - offset.y,
        );
        if let Some(chain) = tree.window_to_local_affine_framing(*id, &state.animations) {
            let map = chain.then(Affine::translate(-origin.x, -origin.y));
            tree.shared.borrow_mut().layout_origins.insert(*id, map);
        }
        if !empty {
            state.text_layouts.remove(id);
            state.text_touched.remove(id);
            continue;
        }
        let placeholder = node
            .attribute("placeholder")
            .map(|value| value.into_owned())
            .filter(|value| !value.is_empty());
        let Some(placeholder) = placeholder else {
            state.text_layouts.remove(id);
            state.text_touched.remove(id);
            continue;
        };
        let (text_style, mut paragraph) = text_style_request(node);
        if single_line {
            paragraph.white_space = WhiteSpace::NoWrap;
        }
        let max_width = Some(content_width);
        let key = text_layout_key(&placeholder, &text_style, &paragraph, max_width, scale);
        state.text_touched.insert(*id);
        let reused = state.text_layouts.get_mut(id).is_some_and(|cached| {
            if !cached.same_content(&key)
                || !cached
                    .find(&key)
                    .is_some_and(|variant| variant.layout.is_some())
            {
                return false;
            }
            cached.activate(&key);
            true
        });
        if reused {
            continue;
        }
        let span = TextSpan::new(placeholder, text_style);
        let mut shape = |paragraph: &ParagraphStyle| match text.layout(
            std::slice::from_ref(&span),
            paragraph,
            max_width,
            scale,
        ) {
            Ok(layout) => {
                let size = layout.size();
                (size, Some(layout))
            }
            Err(_) => (Size::ZERO, None),
        };
        let (mut size, mut layout) = shape(&paragraph);
        // A single-line placeholder wider than the field starts at the left
        // edge like typed text instead of being aligned off that edge.
        if single_line
            && paragraph.align != TextAlign::Left
            && layout.as_ref().is_some_and(|layout| {
                layout
                    .glyph_runs()
                    .iter()
                    .any(|run| run.glyphs.iter().any(|glyph| glyph.x < -0.01))
            })
        {
            paragraph.align = TextAlign::Left;
            (size, layout) = shape(&paragraph);
        }
        if let Some(cached) = state.text_layouts.get_mut(id)
            && cached.same_content(&key)
        {
            cached.insert_variant(key.clone(), size, layout);
            cached.activate(&key);
        } else {
            state
                .text_layouts
                .insert(*id, CachedText::new(key, size, layout, Vec::new()));
        }
    }
}

/// Returns the minimum and maximum horizontal scroll offsets that keep every
/// painted glyph reachable. Alignment shifts lines relative to the content box
/// (a right-to-left line that overflows starts left of zero), so the bounds
/// come from the painted glyph extents instead of the natural layout width.
fn editor_content_x_scroll_bounds(layout: &dyn TextLayout, content_width: f32) -> (f32, f32) {
    let mut left = f32::INFINITY;
    let mut right = f32::NEG_INFINITY;
    for run in layout.glyph_runs() {
        for glyph in &run.glyphs {
            left = left.min(glyph.x);
            right = right.max(glyph.x + glyph.advance);
        }
    }
    if left.is_finite() && right.is_finite() {
        (left.min(0.0), (right - content_width).max(0.0))
    } else {
        (0.0, 0.0)
    }
}

fn collect_layout_boxes(
    layout_id: LayoutId,
    parent_origin: Point,
    output: &LayoutOutput,
    state: &RootState,
    boxes: &mut FastMap<LayoutId, AbsoluteLayout>,
) {
    let layout = output
        .get(layout_id)
        .unwrap_or_else(|| NodeLayout::new(Rect::ZERO));
    let origin = parent_origin + layout.rect.origin;
    boxes.insert(
        layout_id,
        AbsoluteLayout {
            rect: Rect::from_origin_size(origin, layout.rect.size),
            content_size: layout.content_size,
            padding: layout.padding,
            border: layout.border,
        },
    );
    if let Some(node_state) = state.layout_states.get(&layout_id) {
        for child in node_state.children.iter().copied() {
            collect_layout_boxes(child, origin, output, state, boxes);
        }
    }
}

fn rect_union(a: Rect, b: Rect) -> Rect {
    Rect::from_min_max(
        Point::new(a.left().min(b.left()), a.top().min(b.top())),
        Point::new(a.right().max(b.right()), a.bottom().max(b.bottom())),
    )
}

pub(crate) fn rect_intersection(a: Rect, b: Rect) -> Option<Rect> {
    let min_x = a.left().max(b.left());
    let min_y = a.top().max(b.top());
    let max_x = a.right().min(b.right());
    let max_y = a.bottom().min(b.bottom());
    if max_x < min_x || max_y < min_y {
        None
    } else {
        Some(Rect::from_min_max(
            Point::new(min_x, min_y),
            Point::new(max_x, max_y),
        ))
    }
}

fn rects_overlap(a: Rect, b: Rect) -> bool {
    a.left() < b.right() && b.left() < a.right() && a.top() < b.bottom() && b.top() < a.bottom()
}

fn rect_contains(outer: Rect, inner: Rect) -> bool {
    inner.left() >= outer.left()
        && inner.right() <= outer.right()
        && inner.top() >= outer.top()
        && inner.bottom() <= outer.bottom()
}

/// Spread of a `blur-*` filter beyond the element's painted box, shared by
/// bounds calculation and clip propagation to the element's content/children.
fn blur_margin(blur: f32) -> f32 {
    if blur > 0.0 {
        (blur * 3.0).ceil().max(1.0)
    } else {
        0.0
    }
}

fn expand_rect(rect: Rect, amount: f32) -> Rect {
    if !(amount.is_finite() && amount > 0.0) {
        return rect;
    }
    Rect::new(
        rect.left() - amount,
        rect.top() - amount,
        rect.size.width + amount * 2.0,
        rect.size.height + amount * 2.0,
    )
}

pub(crate) fn transform_rect_affine(rect: Rect, map: Affine) -> Rect {
    let corners = [
        Point::new(rect.left(), rect.top()),
        Point::new(rect.right(), rect.top()),
        Point::new(rect.right(), rect.bottom()),
        Point::new(rect.left(), rect.bottom()),
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for corner in corners {
        let mapped = map.transform_point(corner);
        min_x = min_x.min(mapped.x);
        min_y = min_y.min(mapped.y);
        max_x = max_x.max(mapped.x);
        max_y = max_y.max(mapped.y);
    }
    Rect::from_min_max(Point::new(min_x, min_y), Point::new(max_x, max_y))
}

fn effective_node_transform(
    state: &RootState,
    id: NodeId,
    style: &ComputedStyle,
    size: Size,
) -> rui_style::Transform {
    if let Some(anims) = state.animations.get(&id)
        && let Some(AnimValue::Transform(transform)) = anims.sampled(AnimProperty::Transform)
    {
        return transform.resolve(size);
    }
    style.transform
}

/// Memoized paint bounds, kept across frames in [`RootState`], plus the
/// counters exposed through [`TreeHandle::painted_node_count`] and
/// [`TreeHandle::paint_bounds_count`].
///
/// Each node's local bounds are evaluated at most once per frame and reused
/// for culling, cache decisions and canvas visibility. Entries survive frames
/// so an unchanged subtree is not measured again; the frame drops the entries
/// of paint-dirty nodes before painting (mirroring the drop of cached paint
/// output), and [`paint_local_bounds`] serves an older entry only while the
/// node is clean.
#[derive(Default)]
struct PaintBounds {
    /// Indexed by the low 32 bits of `NodeId` (node index + 1). Each entry
    /// stores the full identifier, because a slot is reused by a later node
    /// generation, and the frame epoch it was stored in; the outer `None`
    /// means not evaluated, `Some((_, None, _))` means hidden.
    local: Vec<Option<(NodeId, Option<Rect>, u64)>>,
    /// Frame epoch, incremented once per frame; an entry stored in the
    /// current frame is always fresh.
    epoch: u64,
    evaluations: u64,
    painted_nodes: u64,
}

impl PaintBounds {
    fn slot(id: NodeId) -> usize {
        (id.0 & 0xFFFF_FFFF) as usize
    }

    fn cached(&self, id: NodeId) -> Option<(Option<Rect>, u64)> {
        let slot = Self::slot(id);
        if slot == 0 {
            return None;
        }
        match self.local.get(slot) {
            Some(Some((stored, value, epoch))) if *stored == id => Some((*value, *epoch)),
            _ => None,
        }
    }

    fn store(&mut self, id: NodeId, value: Option<Rect>) {
        let slot = Self::slot(id);
        if slot == 0 {
            return;
        }
        if slot >= self.local.len() {
            self.local.resize(slot + 1, None);
        }
        self.local[slot] = Some((id, value, self.epoch));
    }

    fn local_bounds(&mut self, tree: &UiTree, state: &RootState, id: NodeId) -> Option<Rect> {
        paint_local_bounds(tree, state, id, self)
    }

    /// Drops the cached bounds of every node that is gone or paint-dirty, so
    /// a stale entry cannot reappear when the node scrolls or switches back
    /// into view. Mirrors the drop of cached paint output before the paint
    /// phase and uses the same dirty signal as [`paint_node`]. Only dirty
    /// nodes can hold paint-dirty entries; dead nodes never match a stored
    /// identifier because slots store the full id with its generation.
    fn drop_dirty(&mut self, tree: &UiTree) {
        for id in &tree.dirty_nodes {
            let drop = match tree.node(*id) {
                Some(node) => node.dirty.intersects(DirtyFlags::PAINT) || node.paint_subtree_dirty,
                None => true,
            };
            if !drop {
                continue;
            }
            let slot = Self::slot(*id);
            if let Some(entry) = self.local.get_mut(slot)
                && entry.as_ref().is_some_and(|(stored, _, _)| stored == id)
            {
                *entry = None;
            }
        }
    }

    /// Drops cached bounds for a node and its ancestors after its content
    /// bounds changed, for example after a canvas redraw.
    fn invalidate_path(&mut self, tree: &UiTree, id: NodeId) {
        let mut current = Some(id);
        let mut guard = 0_usize;
        while let Some(node_id) = current {
            let slot = Self::slot(node_id);
            if let Some(entry) = self.local.get_mut(slot) {
                *entry = None;
            }
            guard += 1;
            if guard > tree.nodes.len() + 1 {
                break;
            }
            current = tree.node(node_id).and_then(|node| node.parent());
        }
    }
}

/// Paint bounds of a glyph run translated by `origin`, including a
/// conservative margin for italic overhang and ascenders/descenders that
/// leave the line box.
fn glyph_run_paint_bounds(run: &GlyphRun, origin: Point) -> Option<Rect> {
    let font_size = run.font_size.max(0.0);
    let margin = font_size * 0.35 + 2.0;
    let ascent = font_size + 2.0;
    let descent = font_size * 0.35 + 2.0;
    let mut bounds: Option<Rect> = None;
    for glyph in &run.glyphs {
        let x0 = origin.x + glyph.x - margin;
        let x1 = origin.x + glyph.x + glyph.advance.max(0.0) + margin;
        let baseline = origin.y + glyph.y;
        let rect = Rect::from_min_max(
            Point::new(x0, baseline - ascent),
            Point::new(x1, baseline + descent),
        );
        bounds = Some(match bounds {
            Some(existing) => rect_union(existing, rect),
            None => rect,
        });
    }
    bounds
}

/// Conservative bounds of a text layout translated by `origin`: its layout
/// box, glyph extents and decorations.
fn text_layout_paint_bounds(layout: &dyn TextLayout, origin: Point) -> Option<Rect> {
    let mut bounds = Rect::from_origin_size(origin, layout.size());
    for run in layout.glyph_runs() {
        if let Some(rect) = glyph_run_paint_bounds(&run, origin) {
            bounds = rect_union(bounds, rect);
        }
    }
    for decoration in layout.decorations() {
        bounds = rect_union(bounds, decoration.rect.translate(origin));
    }
    Some(bounds)
}

fn path_paint_bounds(path: &PathPrimitive, origin: Point) -> Option<Rect> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for command in &path.commands {
        let points: &[Point] = match command {
            PathCommand::MoveTo(point) => std::slice::from_ref(point),
            PathCommand::LineTo(point) => std::slice::from_ref(point),
            PathCommand::QuadTo(control, point) => &[*control, *point],
            PathCommand::CubicTo(c0, c1, point) => &[*c0, *c1, *point],
            PathCommand::Close => &[],
        };
        for point in points {
            min_x = min_x.min(point.x);
            min_y = min_y.min(point.y);
            max_x = max_x.max(point.x);
            max_y = max_y.max(point.y);
        }
    }
    if !(min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite()) {
        return None;
    }
    let pad = path
        .stroke
        .as_ref()
        .map(|stroke| stroke.width.abs() * 0.5 + 1.0)
        .unwrap_or(0.0);
    Some(Rect::from_min_max(
        Point::new(origin.x + min_x - pad, origin.y + min_y - pad),
        Point::new(origin.x + max_x + pad, origin.y + max_y + pad),
    ))
}

/// Bounds of one cached canvas scene item translated by `origin`.
fn canvas_item_paint_bounds(item: &SceneItem, origin: Point) -> Option<Rect> {
    match item {
        SceneItem::Path(path) => path_paint_bounds(path, origin),
        SceneItem::GlyphRun(run) => glyph_run_paint_bounds(run, origin),
        _ => None,
    }
}

/// Returns the rectangular clip/border-inset box of a node.
pub(crate) fn node_clip_rect(size: Size, border: Insets) -> Rect {
    Rect::new(
        border.left,
        border.top,
        (size.width - border.horizontal()).max(0.0),
        (size.height - border.vertical()).max(0.0),
    )
}

/// Returns the caret rectangle at the position `paint_editor_content` draws it:
/// clamped into the padding box for small overflows, otherwise its true
/// position clipped by the surrounding clip.
fn painted_caret_rect(caret: Rect, origin: Point, padding_box: Rect) -> Rect {
    let width = caret.size.width.max(1.0);
    let left = clamp_caret_left(caret.left() + origin.x, width, padding_box);
    Rect::new(left, caret.top() + origin.y, width, caret.size.height)
}

/// Paintable content of an editor node: its shaped layout, aligned
/// placeholder for an empty field, selection and clamped caret. Bounds
/// calculation and painting both use this so they agree on the content origin,
/// aligned text and placeholder, and the caret's painted position.
struct EditorPaintContent {
    origin: Point,
    layout: Rc<dyn TextLayout>,
    placeholder: Option<Rc<dyn TextLayout>>,
    selection: TextSelection,
    empty: bool,
    caret: Option<Rect>,
}

fn editor_paint_content(
    state: &RootState,
    id: NodeId,
    editor_handle: &EditorHandle,
    content_origin: Point,
    padding_box: Rect,
) -> Option<EditorPaintContent> {
    let editor = editor_handle.borrow();
    let layout = editor.layout()?;
    let offset = editor.scroll_offset();
    let origin = Point::new(content_origin.x - offset.x, content_origin.y - offset.y);
    let selection = editor.selection();
    let empty = editor.text().is_empty() && editor.preedit().is_none();
    let placeholder = if empty {
        state
            .text_layouts
            .get(&id)
            .and_then(|cached| cached.layout.as_ref())
            .cloned()
    } else {
        None
    };
    let caret = layout
        .caret_rect(selection.focus, Affinity::Downstream)
        .or_else(|| layout.caret_rect(selection.focus, Affinity::Upstream))
        .map(|caret| painted_caret_rect(caret, origin, padding_box));
    Some(EditorPaintContent {
        origin,
        layout,
        placeholder,
        selection,
        empty,
        caret,
    })
}

fn compute_paint_local_bounds(
    tree: &UiTree,
    state: &RootState,
    id: NodeId,
    paint_bounds: &mut PaintBounds,
) -> Option<Rect> {
    let node = tree.node(id)?;
    // Layout motion paints the node's own box at the animated size.
    let (_, size) = motion_adjusted(state, id, Point::ZERO, node.bounds.size);
    let mut animated_style;
    let style = if let Some(anims) = state.animations.get(&id) {
        animated_style = ComputedStyle::clone(&node.computed_style);
        anims.apply_to_style(&mut animated_style, size);
        &animated_style
    } else {
        &node.computed_style
    };
    if style.display == Display::None {
        return None;
    }
    let mut bounds = Rect::new(0.0, 0.0, size.width, size.height);
    for shadow in &style.shadows {
        if shadow.inset {
            continue;
        }
        let blur_extent = shadow.blur.max(0.0) * 3.0;
        let spread = shadow.spread.abs();
        let min_x = shadow.offset_x - spread - blur_extent;
        let min_y = shadow.offset_y - spread - blur_extent;
        let max_x = shadow.offset_x + size.width + spread + blur_extent;
        let max_y = shadow.offset_y + size.height + spread + blur_extent;
        bounds = rect_union(
            bounds,
            Rect::from_min_max(Point::new(min_x, min_y), Point::new(max_x, max_y)),
        );
    }
    if style.ring_width > 0.0 && style.ring_color.a > 0.0 {
        bounds = expand_rect(bounds, (style.ring_offset + style.ring_width).max(0.0));
    }
    if style.outline_width > 0.0 && style.outline_color.a > 0.0 {
        bounds = expand_rect(
            bounds,
            (style.outline_offset + style.outline_width).max(0.0),
        );
    }
    let content_origin = Point::new(
        node.layout_border.left + node.layout_padding.left,
        node.layout_border.top + node.layout_padding.top,
    );
    let own_clip = style_has_clip(style).then(|| node_clip_rect(size, node.layout_border));
    let mut content_bounds: Option<Rect> = None;
    let mut include = |rect: Rect| {
        content_bounds = Some(match content_bounds {
            Some(existing) => rect_union(existing, rect),
            None => rect,
        });
    };
    if let Some(editor_handle) = node.editor() {
        let padding_box = node_clip_rect(size, node.layout_border);
        if let Some(content) =
            editor_paint_content(state, id, &editor_handle, content_origin, padding_box)
        {
            let origin = content.origin;
            if content.empty {
                if let Some(placeholder) = &content.placeholder
                    && let Some(rect) = text_layout_paint_bounds(placeholder.as_ref(), origin)
                {
                    include(rect);
                }
            } else {
                if let Some(rect) = text_layout_paint_bounds(content.layout.as_ref(), origin) {
                    include(rect);
                }
                if !content.selection.is_collapsed() {
                    for rect in content
                        .layout
                        .selection_rects(content.selection.normalized())
                    {
                        include(rect.translate(origin));
                    }
                }
            }
            if let Some(caret) = content.caret {
                include(caret);
            }
        }
    } else {
        match &node.kind {
            NodeKind::Text { .. } => {
                if let Some(cached) = state.text_layouts.get(&id)
                    && let Some(layout) = &cached.layout
                    && let Some(rect) = text_layout_paint_bounds(layout.as_ref(), content_origin)
                {
                    include(rect);
                    for rect in state.highlight_rects(id, layout.as_ref(), content_origin) {
                        include(rect);
                    }
                }
            }
            NodeKind::RichText => {
                let rich_origin = Point::new(
                    content_origin.x - node.scroll_offset.x,
                    content_origin.y - node.scroll_offset.y,
                );
                if let Some(cached) = state.text_layouts.get(&id) {
                    if let Some(layout) = &cached.layout
                        && let Some(rect) = text_layout_paint_bounds(layout.as_ref(), rich_origin)
                    {
                        include(rect);
                        for rect in state.highlight_rects(id, layout.as_ref(), rich_origin) {
                            include(rect);
                        }
                    }
                    let mut inline_ids = Vec::new();
                    collect_rich_inline_elements(tree, id, &mut inline_ids);
                    for inline_id in inline_ids {
                        let Some(inline) = tree.node(inline_id) else {
                            continue;
                        };
                        if inline.inline_fragments.is_empty() {
                            continue;
                        }
                        let style = &inline.computed_style;
                        let ring_grow = if style.ring_width > 0.0 && style.ring_color.a > 0.0 {
                            style.ring_offset + style.ring_width
                        } else {
                            0.0
                        };
                        let outline_grow =
                            if style.outline_width > 0.0 && style.outline_color.a > 0.0 {
                                style.outline_offset + style.outline_width
                            } else {
                                0.0
                            };
                        let grow = ring_grow.max(outline_grow);
                        for fragment in &inline.inline_fragments {
                            let rect =
                                inline_fragment_rect(inline, node, node.scroll_offset, *fragment);
                            include(expand_rect(rect, grow));
                        }
                    }
                }
            }
            NodeKind::Canvas(_) => {
                if let Some(cached) = state.canvas.get(&id) {
                    for item in &cached.items {
                        if let Some(rect) = canvas_item_paint_bounds(item, content_origin) {
                            include(rect);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let content_bounds = match (content_bounds, own_clip) {
        (Some(rect), Some(clip)) => rect_intersection(rect, clip),
        (Some(rect), None) => Some(rect),
        _ => None,
    };
    if let Some(rect) = content_bounds {
        bounds = rect_union(bounds, rect);
    }
    let is_rich_text = matches!(node.kind, NodeKind::RichText);
    for child in if is_rich_text {
        Vec::new()
    } else {
        tree.effective_children(id)
    } {
        let Some(child_node) = tree.node(child) else {
            continue;
        };
        let Some(child_bounds) = paint_local_bounds(tree, state, child, paint_bounds) else {
            continue;
        };
        let child_size = child_node.bounds.size;
        let transform =
            effective_node_transform(state, child, &child_node.computed_style, child_size);
        let offset = child_visual_offset(node, child_node);
        let map =
            transform_to_affine(&transform, child_size).then(Affine::translate(offset.x, offset.y));
        let child_bounds = transform_rect_affine(child_bounds, map);
        let child_bounds = match own_clip {
            Some(clip) => rect_intersection(child_bounds, clip),
            None => Some(child_bounds),
        };
        if let Some(child_bounds) = child_bounds {
            bounds = rect_union(bounds, child_bounds);
        }
    }
    // A `blur-*` filter expands the element's whole painted subtree, including
    // overflowing text and children, so the blur margin applies to the union
    // of everything painted rather than only to the element's own box.
    if style.blur > 0.0 {
        bounds = expand_rect(bounds, blur_margin(style.blur));
    }
    Some(bounds)
}

/// Conservative paint bounds of a node's subtree in the node's local
/// border-box coordinates (before the node's own transform), including outer
/// shadows, rings, outlines, blur spread, text and canvas content extents,
/// transformed children and descendants that overflow their parent's box.
/// Returns `None` for a hidden subtree. Results are memoized in `paint_bounds`
/// across frames: an entry stored earlier in the same frame is always fresh,
/// and an older entry is served only while the node is clean. The frame drops
/// the entries of paint-dirty nodes before painting, after every mutation of
/// the frame, so each node is evaluated at most once per frame that changes
/// it and a stale entry cannot survive into the next frame.
fn paint_local_bounds(
    tree: &UiTree,
    state: &RootState,
    id: NodeId,
    paint_bounds: &mut PaintBounds,
) -> Option<Rect> {
    if let Some((cached, epoch)) = paint_bounds.cached(id) {
        let clean = tree.node(id).is_some_and(|node| {
            !node.dirty.intersects(DirtyFlags::PAINT) && !node.paint_subtree_dirty
        });
        if epoch == paint_bounds.epoch || clean {
            return cached;
        }
    }
    paint_bounds.evaluations += 1;
    let bounds = compute_paint_local_bounds(tree, state, id, paint_bounds);
    paint_bounds.store(id, bounds);
    bounds
}

/// Returns the incoming clip of `id` in its local coordinates, mirroring the
/// clip propagation in `paint_node`. The outer `None` means an ancestor hides
/// the node entirely (display none or an empty clip).
fn node_incoming_clip(tree: &UiTree, state: &RootState, id: NodeId) -> Option<Option<Rect>> {
    let mut chain = Vec::new();
    let mut current = Some(id);
    while let Some(cur) = current {
        let node = tree.node(cur)?;
        chain.push(cur);
        current = node.parent();
    }
    chain.reverse();
    let mut incoming: Option<Rect> = None;
    for (index, &cur) in chain.iter().enumerate() {
        let node = tree.node(cur)?;
        let (_, size) = motion_adjusted(state, cur, Point::ZERO, node.bounds.size);
        let mut animated_style;
        let style = if let Some(anims) = state.animations.get(&cur) {
            animated_style = ComputedStyle::clone(&node.computed_style);
            anims.apply_to_style(&mut animated_style, size);
            &animated_style
        } else {
            &node.computed_style
        };
        if style.display == Display::None {
            return None;
        }
        let Some(&next) = chain.get(index + 1) else {
            return Some(incoming);
        };
        // A blur filter lets content just outside an ancestor clip bleed into
        // it, so the clip passed to children grows by this node's blur margin
        // before the node's own clip is applied unexpanded.
        let expanded_incoming = match incoming {
            Some(clip) if style.blur > 0.0 => Some(expand_rect(clip, blur_margin(style.blur))),
            other => other,
        };
        let children_clip = if style_has_clip(style) {
            let clip_rect = node_clip_rect(size, node.layout_border);
            match expanded_incoming {
                Some(existing) => rect_intersection(existing, clip_rect),
                None => Some(clip_rect),
            }
        } else {
            expanded_incoming
        };
        if let Some(clip) = children_clip
            && !(clip.size.width > 0.0 && clip.size.height > 0.0)
        {
            return None;
        }
        let child_node = tree.node(next)?;
        let (offset, child_size) = motion_adjusted(
            state,
            next,
            child_visual_offset(node, child_node),
            child_node.bounds.size,
        );
        let transform =
            effective_node_transform(state, next, &child_node.computed_style, child_size);
        let map =
            transform_to_affine(&transform, child_size).then(Affine::translate(offset.x, offset.y));
        incoming = children_clip.and_then(|parent_clip| {
            map.inverse()
                .map(|inverse| transform_rect_affine(parent_clip, inverse))
        });
    }
    Some(incoming)
}

/// Returns whether a node is currently hidden by an ancestor clip or display
/// none, using the cached paint bounds for its own overlap test.
fn node_is_culled(
    tree: &UiTree,
    state: &RootState,
    paint_bounds: &mut PaintBounds,
    id: NodeId,
) -> bool {
    match node_incoming_clip(tree, state, id) {
        None => true,
        Some(None) => false,
        Some(Some(clip)) => {
            let Some(local) = paint_bounds.local_bounds(tree, state, id) else {
                return true;
            };
            !rects_overlap(local, clip)
        }
    }
}

/// Finds the span that contains a byte of the laid-out text.
struct SpanLookup {
    /// Non-empty span ranges in text order with their span index.
    spans: Vec<(std::ops::Range<usize>, usize)>,
}

impl SpanLookup {
    fn new(ranges: &[std::ops::Range<usize>]) -> Self {
        let mut spans: Vec<_> = ranges
            .iter()
            .enumerate()
            .filter(|(_, range)| range.start < range.end)
            .map(|(index, range)| (range.clone(), index))
            .collect();
        spans.sort_by_key(|(range, _)| range.start);
        Self { spans }
    }

    /// Returns the span at `byte`. The end of a span belongs to it when no
    /// other span starts there.
    fn find(&self, byte: usize) -> Option<usize> {
        let next = self.spans.partition_point(|(range, _)| range.start <= byte);
        let (range, index) = self.spans.get(next.checked_sub(1)?)?;
        (byte <= range.end).then_some(*index)
    }
}

fn collect_rich_inline_elements(tree: &UiTree, parent: NodeId, out: &mut Vec<NodeId>) {
    let Some(node) = tree.node(parent) else {
        return;
    };
    for child_id in node.children.iter().copied() {
        let Some(child) = tree.node(child_id) else {
            continue;
        };
        if rich_node_hidden(child) {
            continue;
        }
        match &child.kind {
            NodeKind::Fragment => collect_rich_inline_elements(tree, child_id, out),
            NodeKind::Text { .. } => {}
            _ => {
                out.push(child_id);
                collect_rich_inline_elements(tree, child_id, out);
            }
        }
    }
}

fn rich_decoration_color(
    span_fragments: &[Vec<Rect>],
    span_colors: &[Rgba],
    fallback: Rgba,
    rect: Rect,
) -> Rgba {
    let center_x = rect.left() + rect.size.width * 0.5;
    let center_y = rect.top() + rect.size.height * 0.5;
    for (index, fragments) in span_fragments.iter().enumerate() {
        for fragment in fragments {
            let vertical_slack = fragment.size.height * 0.5 + 1.0;
            if center_x >= fragment.left() - 0.5
                && center_x <= fragment.right() + 0.5
                && center_y >= fragment.top() - vertical_slack
                && center_y <= fragment.bottom() + vertical_slack
            {
                return span_colors.get(index).copied().unwrap_or(fallback);
            }
        }
    }
    fallback
}

/// Resolved foreground and animated style of one rich-text inline node.
struct RichNodePaint {
    color: Rgba,
    style: Option<ComputedStyle>,
}

fn resolve_rich_node_paint(
    tree: &UiTree,
    state: &RootState,
    id: NodeId,
    foreground: PaintForeground,
    resolved: &mut FastMap<NodeId, RichNodePaint>,
) {
    let Some(node) = tree.node(id) else {
        return;
    };
    if rich_node_hidden(node) {
        return;
    }
    if node.is_fragment() {
        for child in node.children.iter().copied() {
            resolve_rich_node_paint(tree, state, child, foreground, resolved);
        }
        return;
    }
    let base_style = &node.computed_style;
    let anims = state.animations.get(&id);
    let resolved_foreground =
        resolve_paint_foreground(base_style, anims, node.bounds.size, foreground);
    resolved.insert(
        id,
        RichNodePaint {
            color: resolved_foreground.effective,
            style: resolved_foreground.style,
        },
    );
    let child_foreground = PaintForeground {
        inherited: resolved_foreground
            .animated
            .then_some(resolved_foreground.effective),
        parent: base_style.foreground,
    };
    for child in node.children.iter().copied() {
        resolve_rich_node_paint(tree, state, child, child_foreground, resolved);
    }
}

fn inline_fragment_rect(node: &Node, rich: &Node, scroll_offset: Point, fragment: Rect) -> Rect {
    let base = Point::new(
        node.bounds.origin.x - rich.bounds.origin.x - scroll_offset.x + node.sticky_offset.x,
        node.bounds.origin.y - rich.bounds.origin.y - scroll_offset.y + node.sticky_offset.y,
    );
    fragment.translate(base)
}

/// Paints selection rectangles behind text.
fn push_highlights(
    rects: impl IntoIterator<Item = Rect>,
    style: &ComputedStyle,
    items: &mut Vec<SceneItem>,
) {
    let fill = Brush::Solid(selection_highlight(style));
    items.extend(rects.into_iter().map(|rect| {
        SceneItem::Quad(Quad {
            rect,
            radii: Corners::ZERO,
            fill: fill.clone(),
            border: None,
        })
    }));
}

#[allow(clippy::too_many_arguments)]
fn paint_rich_text_content(
    tree: &UiTree,
    state: &RootState,
    rich_id: NodeId,
    node: &Node,
    style: &ComputedStyle,
    foreground: PaintForeground,
    content_origin: Point,
    content_items: &mut Vec<SceneItem>,
) {
    let Some(cached) = state.text_layouts.get(&rich_id) else {
        return;
    };
    let Some(layout) = cached.layout.as_ref() else {
        return;
    };
    let scroll_offset = node.scroll_offset;
    let origin = Point::new(
        content_origin.x - scroll_offset.x,
        content_origin.y - scroll_offset.y,
    );
    let span_nodes = &cached.span_nodes;
    let span_ranges = layout.span_ranges();
    let mut resolved_paint: FastMap<NodeId, RichNodePaint> = FastMap::default();
    for child in node.children.iter().copied() {
        resolve_rich_node_paint(tree, state, child, foreground, &mut resolved_paint);
    }
    let span_colors: Vec<Rgba> = (0..span_nodes.len())
        .map(|index| {
            span_nodes
                .get(index)
                .and_then(|node_id| resolved_paint.get(node_id))
                .map(|resolved| resolved.color)
                .or_else(|| {
                    span_nodes
                        .get(index)
                        .and_then(|node_id| tree.node(*node_id))
                        .map(|node| node.computed_style.foreground)
                })
                .unwrap_or(style.foreground)
        })
        .collect();
    let mut inline_ids = Vec::new();
    collect_rich_inline_elements(tree, rich_id, &mut inline_ids);

    // Inline element backgrounds and borders paint below the text, outer
    // before inner.
    for inline_id in &inline_ids {
        let Some(inline) = tree.node(*inline_id) else {
            continue;
        };
        if inline.inline_fragments.is_empty() {
            continue;
        }
        let inline_style = resolved_paint
            .get(inline_id)
            .and_then(|resolved| resolved.style.as_ref())
            .unwrap_or(&inline.computed_style);
        let border_widths = Insets::new(
            inline_style.border_top_width,
            inline_style.border_right_width,
            inline_style.border_bottom_width,
            inline_style.border_left_width,
        );
        let has_border = border_widths.horizontal() > 0.0 || border_widths.vertical() > 0.0;
        let border = (has_border && inline_style.border_color.a > 0.0).then_some(Border {
            widths: border_widths,
            color: inline_style.border_color,
        });
        for fragment in &inline.inline_fragments {
            let rect = inline_fragment_rect(inline, node, scroll_offset, *fragment);
            if rect.size.width <= 0.0 || rect.size.height <= 0.0 {
                continue;
            }
            let radii = style_clip_corners(inline_style, rect.size);
            let fill = if let Some(gradient) = inline_style.background_gradient() {
                Some(Brush::LinearGradient(gradient_brush(&gradient, rect.size)))
            } else if inline_style.background_color.a > 0.0 {
                Some(Brush::Solid(inline_style.background_color))
            } else {
                None
            };
            if fill.is_some() || border.is_some() {
                content_items.push(SceneItem::Quad(Quad {
                    rect,
                    radii,
                    fill: fill.unwrap_or(Brush::Solid(Rgba::TRANSPARENT)),
                    border,
                }));
            }
        }
    }

    push_highlights(
        state.highlight_rects(rich_id, layout.as_ref(), origin),
        style,
        content_items,
    );

    // Glyph runs, splitting at span color boundaries so one shaped layout can
    // paint multiple colors without reshaping.
    let spans = SpanLookup::new(span_ranges);
    for run in layout.glyph_runs() {
        let color_of = |glyph: &PositionedGlyph| {
            spans
                .find(glyph.cluster)
                .and_then(|index| span_colors.get(index).copied())
                .unwrap_or(style.foreground)
        };
        let mut push = |color: Rgba, mut glyphs: Glyphs| {
            glyphs.translate(origin);
            content_items.push(SceneItem::GlyphRun(GlyphRun {
                font: run.font,
                font_size: run.font_size,
                color,
                glyphs,
            }));
        };
        let Some(mut color) = run.glyphs.first().as_ref().map(color_of) else {
            continue;
        };
        if run.glyphs.iter().all(|glyph| color_of(&glyph) == color) {
            // One color: the picture shares the shaped glyphs.
            push(color, run.glyphs.clone());
            continue;
        }
        let mut glyphs = Vec::new();
        for glyph in &run.glyphs {
            let next = color_of(&glyph);
            if next != color {
                push(color, std::mem::take(&mut glyphs).into());
                color = next;
            }
            glyphs.push(glyph);
        }
        push(color, glyphs.into());
    }

    // Decorations use the color of the span they underline or strike through.
    // Their rectangles are known from the layout pass of the same layout.
    let decorations = layout.decorations();
    let computed;
    let span_fragments: &[Vec<Rect>] = match state.rich_geometry.get(&rich_id) {
        _ if decorations.is_empty() => &[],
        Some(cached) if Rc::ptr_eq(&cached.layout, layout) => &cached.span_rects,
        _ => {
            computed = layout.span_rects();
            &computed
        }
    };
    for decoration in decorations {
        let color = rich_decoration_color(
            span_fragments,
            &span_colors,
            style.foreground,
            decoration.rect,
        );
        content_items.push(SceneItem::Quad(Quad {
            rect: decoration.rect.translate(origin),
            radii: Corners::ZERO,
            fill: Brush::Solid(color),
            border: None,
        }));
    }

    // Inline rings and outlines paint above the text and follow each line
    // fragment of the element (focus rings on wrapped links).
    for inline_id in &inline_ids {
        let Some(inline) = tree.node(*inline_id) else {
            continue;
        };
        if inline.inline_fragments.is_empty() {
            continue;
        }
        let inline_style = resolved_paint
            .get(inline_id)
            .and_then(|resolved| resolved.style.as_ref())
            .unwrap_or(&inline.computed_style);
        if inline_style.ring_width <= 0.0 && inline_style.outline_width <= 0.0 {
            continue;
        }
        for fragment in &inline.inline_fragments {
            let rect = inline_fragment_rect(inline, node, scroll_offset, *fragment);
            if rect.size.width <= 0.0 || rect.size.height <= 0.0 {
                continue;
            }
            let radii = style_clip_corners(inline_style, rect.size);
            if inline_style.ring_width > 0.0 && inline_style.ring_color.a > 0.0 {
                let grow = inline_style.ring_offset + inline_style.ring_width;
                content_items.push(SceneItem::Quad(Quad {
                    rect: Rect::new(
                        rect.left() - grow,
                        rect.top() - grow,
                        rect.size.width + 2.0 * grow,
                        rect.size.height + 2.0 * grow,
                    ),
                    radii: expand_corners(radii, grow),
                    fill: Brush::Solid(Rgba::TRANSPARENT),
                    border: Some(Border {
                        widths: Insets::all(inline_style.ring_width),
                        color: inline_style.ring_color,
                    }),
                }));
            }
            if inline_style.outline_width > 0.0 && inline_style.outline_color.a > 0.0 {
                let grow = inline_style.outline_offset + inline_style.outline_width;
                content_items.push(SceneItem::Quad(Quad {
                    rect: Rect::new(
                        rect.left() - grow,
                        rect.top() - grow,
                        rect.size.width + 2.0 * grow,
                        rect.size.height + 2.0 * grow,
                    ),
                    radii: expand_corners(radii, grow),
                    fill: Brush::Solid(Rgba::TRANSPARENT),
                    border: Some(Border {
                        widths: Insets::all(inline_style.outline_width),
                        color: inline_style.outline_color,
                    }),
                }));
            }
        }
    }
}

#[derive(Clone, Copy)]
struct PaintForeground {
    inherited: Option<Rgba>,
    parent: Rgba,
}

/// Effective foreground and computed paint style after applying sampled
/// animations and inherited/currentColor foreground rules.
struct ResolvedPaintForeground {
    effective: Rgba,
    animated: bool,
    style: Option<ComputedStyle>,
}

fn resolve_paint_foreground(
    base_style: &ComputedStyle,
    anims: Option<&NodeAnimations>,
    size: Size,
    foreground: PaintForeground,
) -> ResolvedPaintForeground {
    let inherited_foreground = foreground.inherited;
    let parent_foreground = foreground.parent;
    // Resolve the effective foreground. Children without their own color
    // follow an ancestor's animated foreground instead of their computed
    // value, so inherited text color animates with the parent and never runs
    // a second, delayed transition. Colors defaulting to `currentColor`
    // (border, outline, ring) follow the effective foreground as well.
    let own_foreground = anims
        .and_then(|a| a.sampled(AnimProperty::Foreground))
        .and_then(|value| match value {
            AnimValue::Color(color) => Some(color),
            _ => None,
        });
    let own_border_sample = anims.is_some_and(|a| a.sampled(AnimProperty::BorderColor).is_some());
    let own_outline_sample = anims.is_some_and(|a| a.sampled(AnimProperty::OutlineColor).is_some());
    let own_ring_sample = anims.is_some_and(|a| a.sampled(AnimProperty::RingColor).is_some());
    let inherits_foreground =
        !base_style.has_own_foreground && base_style.foreground == parent_foreground;
    let (effective, animated) = match (inherits_foreground, inherited_foreground, own_foreground) {
        (true, Some(inherited), _) => (inherited, true),
        (_, _, Some(own)) => (own, true),
        _ => (base_style.foreground, false),
    };
    let border_follows =
        animated && !own_border_sample && base_style.border_color == base_style.foreground;
    let outline_follows =
        animated && !own_outline_sample && base_style.outline_color == base_style.foreground;
    let ring_follows =
        animated && !own_ring_sample && base_style.ring_color == base_style.foreground;
    let foreground_override_needed = effective != base_style.foreground
        || (border_follows && effective != base_style.border_color)
        || (outline_follows && effective != base_style.outline_color)
        || (ring_follows && effective != base_style.ring_color);
    let style = if anims.is_some() || foreground_override_needed {
        let mut style = ComputedStyle::clone(base_style);
        if let Some(a) = anims {
            a.apply_to_style(&mut style, size);
        }
        style.foreground = effective;
        if border_follows {
            style.border_color = effective;
        }
        if outline_follows {
            style.outline_color = effective;
        }
        if ring_follows {
            style.ring_color = effective;
        }
        Some(style)
    } else {
        None
    };
    ResolvedPaintForeground {
        effective,
        animated,
        style,
    }
}

/// Children to paint for `id`: the live children with fragments flattened,
/// plus the exiting children of `id` and of flattened fragments, which paint
/// behind the live nodes (the stable paint-order sort keeps them first among
/// equal keys). Exiting nodes keep painting while their exit animation runs
/// even when their parent is a flattened fragment, which `effective_children`
/// would skip.
fn paint_children(tree: &UiTree, id: NodeId) -> Vec<NodeId> {
    fn collect_live(tree: &UiTree, id: NodeId, out: &mut Vec<NodeId>, depth: usize) {
        if depth > 1024 {
            return;
        }
        let Some(node) = tree.node(id) else {
            return;
        };
        for child in &node.children {
            match tree.node(*child) {
                Some(child_node) if child_node.is_fragment() => {
                    collect_live(tree, *child, out, depth + 1);
                }
                Some(_) => out.push(*child),
                None => {}
            }
        }
    }
    fn collect_exiting(tree: &UiTree, id: NodeId, out: &mut Vec<NodeId>, depth: usize) {
        if depth > 1024 {
            return;
        }
        let Some(node) = tree.node(id) else {
            return;
        };
        for child in &node.exiting_children {
            if tree.node(*child).is_some() {
                out.push(*child);
            }
        }
        for child in &node.children {
            if tree
                .node(*child)
                .is_some_and(|child_node| child_node.is_fragment())
            {
                collect_exiting(tree, *child, out, depth + 1);
            }
        }
    }
    let mut out = Vec::new();
    collect_exiting(tree, id, &mut out, 0);
    collect_live(tree, id, &mut out, 0);
    out
}

#[allow(clippy::too_many_arguments)]
fn paint_node(
    tree: &UiTree,
    state: &RootState,
    cache: &mut FastMap<NodeId, CachedPaint>,
    paint_bounds: &mut PaintBounds,
    id: NodeId,
    foreground: PaintForeground,
    clip: Option<Rect>,
    offset: Point,
    out: &mut Vec<SceneItem>,
) {
    let Some(node) = tree.node(id) else {
        return;
    };
    let base_style = &node.computed_style;
    // Layout motion moves the node at paint time: the placement offset gains
    // the motion delta and the node's own box uses the painted size.
    let (offset, size) = motion_adjusted(state, id, offset, node.bounds.size);
    let anims = state.animations.get(&id);
    let resolved_foreground = resolve_paint_foreground(base_style, anims, size, foreground);
    let effective_foreground = resolved_foreground.effective;
    let foreground_animated = resolved_foreground.animated;
    let style: &ComputedStyle = resolved_foreground.style.as_ref().unwrap_or(base_style);
    if style.display == Display::None {
        cache.remove(&id);
        return;
    }
    // A node whose paint bounds lie completely inside the incoming clip is
    // unaffected by that clip: treat it as unclipped so it can use and fill
    // the paint cache. Only partially visible nodes take the uncached path.
    let active_clip = match clip {
        Some(incoming_clip) => {
            let Some(local_bounds) = paint_bounds.local_bounds(tree, state, id) else {
                cache.remove(&id);
                return;
            };
            if !rects_overlap(local_bounds, incoming_clip) {
                return;
            }
            if rect_contains(incoming_clip, local_bounds) {
                None
            } else {
                Some(incoming_clip)
            }
        }
        None => None,
    };
    let cacheable = active_clip.is_none();
    let dirty = node.dirty.intersects(DirtyFlags::PAINT) || node.paint_subtree_dirty;
    if cacheable
        && !dirty
        && let Some(cached) = cache.get(&id)
    {
        place_cached(cached.clone(), offset, out);
        return;
    }
    paint_bounds.painted_nodes = paint_bounds.painted_nodes.wrapping_add(1);
    let radii = style_clip_corners(style, size);
    let border_widths = node.layout_border;
    let needs_clip = style_has_clip(style);
    let clip_rect = node_clip_rect(size, border_widths);
    let clip_radii = shrink_corners(radii, border_widths);
    let mut outer_items = Vec::new();
    for shadow in &style.shadows {
        if shadow.inset {
            continue;
        }
        outer_items.push(SceneItem::Shadow(Shadow {
            rect: Rect::new(0.0, 0.0, size.width, size.height),
            radii,
            offset: Point::new(shadow.offset_x, shadow.offset_y),
            blur: shadow.blur,
            spread: shadow.spread,
            color: shadow.color,
            inset: false,
        }));
    }
    if style.ring_width > 0.0 && style.ring_color.a > 0.0 {
        let grow = style.ring_offset + style.ring_width;
        outer_items.push(SceneItem::Quad(Quad {
            rect: Rect::new(
                -grow,
                -grow,
                size.width + 2.0 * grow,
                size.height + 2.0 * grow,
            ),
            radii: expand_corners(radii, grow),
            fill: Brush::Solid(Rgba::TRANSPARENT),
            border: Some(Border {
                widths: Insets::all(style.ring_width),
                color: style.ring_color,
            }),
        }));
    }
    if style.backdrop_blur > 0.0 {
        outer_items.push(SceneItem::Blur(Blur {
            rect: Rect::new(0.0, 0.0, size.width, size.height),
            radii,
            radius: style.backdrop_blur,
            backdrop: true,
        }));
    }
    let has_border = border_widths.horizontal() > 0.0 || border_widths.vertical() > 0.0;
    let border = if has_border && style.border_color.a > 0.0 {
        Some(Border {
            widths: border_widths,
            color: style.border_color,
        })
    } else {
        None
    };
    let fill = if let Some(gradient) = style.background_gradient() {
        Some(Brush::LinearGradient(gradient_brush(&gradient, size)))
    } else if style.background_color.a > 0.0 {
        Some(Brush::Solid(style.background_color))
    } else {
        None
    };
    if fill.is_some() || border.is_some() {
        outer_items.push(SceneItem::Quad(Quad {
            rect: Rect::new(0.0, 0.0, size.width, size.height),
            radii,
            fill: fill.unwrap_or(Brush::Solid(Rgba::TRANSPARENT)),
            border,
        }));
    }
    for shadow in &style.shadows {
        if !shadow.inset {
            continue;
        }
        outer_items.push(SceneItem::Shadow(Shadow {
            rect: Rect::new(0.0, 0.0, size.width, size.height),
            radii,
            offset: Point::new(shadow.offset_x, shadow.offset_y),
            blur: shadow.blur,
            spread: shadow.spread,
            color: shadow.color,
            inset: true,
        }));
    }
    let padding_box = clip_rect;
    let content_origin = Point::new(
        border_widths.left + node.layout_padding.left,
        border_widths.top + node.layout_padding.top,
    );
    let mut content_items = Vec::new();
    if let Some(editor_handle) = node.editor() {
        paint_editor_content(
            state,
            id,
            &editor_handle,
            content_origin,
            padding_box,
            style,
            &mut content_items,
        );
    } else {
        match &node.kind {
            NodeKind::Text { .. } => {
                if let Some(cached) = state.text_layouts.get(&id)
                    && let Some(layout) = &cached.layout
                {
                    push_highlights(
                        state.highlight_rects(id, layout.as_ref(), content_origin),
                        style,
                        &mut content_items,
                    );
                    for mut run in layout.glyph_runs() {
                        run.color = style.foreground;
                        run.glyphs.translate(content_origin);
                        content_items.push(SceneItem::GlyphRun(run));
                    }
                    for decoration in layout.decorations() {
                        content_items.push(SceneItem::Quad(Quad {
                            rect: decoration.rect.translate(content_origin),
                            radii: Corners::ZERO,
                            fill: Brush::Solid(style.foreground),
                            border: None,
                        }));
                    }
                }
            }
            NodeKind::RichText => {
                let child_foreground = PaintForeground {
                    inherited: foreground_animated.then_some(effective_foreground),
                    parent: base_style.foreground,
                };
                paint_rich_text_content(
                    tree,
                    state,
                    id,
                    node,
                    style,
                    child_foreground,
                    content_origin,
                    &mut content_items,
                );
            }
            NodeKind::Svg { markup } => {
                let markup = untrack(|| markup.get());
                if !markup.is_empty() {
                    content_items.push(SceneItem::Image(ImagePrimitive {
                        rect: Rect::new(0.0, 0.0, size.width, size.height),
                        radii,
                        source: ImageSource::Svg(Arc::from(markup.as_str())),
                        fit: style.object_fit,
                        tint: Some(style.foreground),
                    }));
                }
            }
            NodeKind::Image { src, .. } => {
                let src = untrack(|| src.get());
                if !src.is_empty() {
                    content_items.push(SceneItem::Image(ImagePrimitive {
                        rect: Rect::new(0.0, 0.0, size.width, size.height),
                        radii,
                        source: ImageSource::from(src),
                        fit: style.object_fit,
                        tint: Some(style.foreground),
                    }));
                }
            }
            NodeKind::Canvas(_) => {
                // Canvas items live in content-local coordinates; the surrounding
                // layer machinery applies clipping (including rounded corners),
                // transform, and opacity.
                if let Some(cached) = state.canvas.get(&id) {
                    for item in &cached.items {
                        let mut item = item.clone();
                        translate_scene_item(&mut item, content_origin);
                        content_items.push(item);
                    }
                }
            }
            NodeKind::Surface(surface_id) => {
                // The surface fills the content box; the surrounding layer
                // machinery applies clipping (including rounded corners),
                // transform, and opacity.
                let padding = node.layout_padding;
                let insets = Insets {
                    top: border_widths.top + padding.top,
                    right: border_widths.right + padding.right,
                    bottom: border_widths.bottom + padding.bottom,
                    left: border_widths.left + padding.left,
                };
                let content_size = Size::new(
                    (size.width - insets.horizontal()).max(0.0),
                    (size.height - insets.vertical()).max(0.0),
                );
                content_items.push(SceneItem::Surface(Surface {
                    id: untrack(|| surface_id.get()),
                    rect: Rect::from_origin_size(content_origin, content_size),
                    radii: shrink_corners(radii, insets),
                    opacity: 1.0,
                }));
            }
            _ => {}
        }
    }
    let mut children: Vec<NodeId> = if matches!(node.kind, NodeKind::RichText) {
        Vec::new()
    } else {
        paint_children(tree, id)
    };
    sort_paint_order(tree, &mut children);
    let child_inherited = if foreground_animated {
        Some(effective_foreground)
    } else {
        None
    };
    // A blur filter lets content just outside the incoming clip bleed into
    // it. Expand the incoming clip by the blur margin for content and children
    // first, then intersect with the element's own clip, which stays
    // unexpanded.
    let expanded_clip = clip.map(|incoming| {
        if style.blur > 0.0 {
            expand_rect(incoming, blur_margin(style.blur))
        } else {
            incoming
        }
    });
    let children_clip = if needs_clip {
        match expanded_clip {
            Some(existing) => rect_intersection(existing, clip_rect),
            None => Some(clip_rect),
        }
    } else {
        expanded_clip
    };
    let children_clip_visible =
        children_clip.is_none_or(|rect| rect.size.width > 0.0 && rect.size.height > 0.0);
    if children_clip_visible {
        for child in children.iter().copied() {
            let Some(child_node) = tree.node(child) else {
                continue;
            };
            // Shared-element flights paint last in the root layer instead of
            // at their normal place.
            if state
                .animations
                .get(&child)
                .is_some_and(|anims| anims.flight.is_some())
            {
                continue;
            }
            let offset = child_visual_offset(node, child_node);
            let child_clip = children_clip.and_then(|parent_clip| {
                let (child_offset, child_size) =
                    motion_adjusted(state, child, offset, child_node.bounds.size);
                let transform =
                    effective_node_transform(state, child, &child_node.computed_style, child_size);
                let map = transform_to_affine(&transform, child_size)
                    .then(Affine::translate(child_offset.x, child_offset.y));
                map.inverse()
                    .map(|inverse| transform_rect_affine(parent_clip, inverse))
            });
            paint_node(
                tree,
                state,
                cache,
                paint_bounds,
                child,
                PaintForeground {
                    inherited: child_inherited,
                    parent: base_style.foreground,
                },
                child_clip,
                offset,
                &mut content_items,
            );
        }
    }
    let mut items = outer_items;
    if needs_clip {
        let mut inner = Layer::new(LayerId(id.0.saturating_mul(2).saturating_add(1)));
        inner.clips.push(Clip {
            rect: clip_rect,
            radii: clip_radii,
        });
        inner.items = content_items.into();
        items.push(SceneItem::Layer(inner));
    } else {
        items.extend(content_items);
    }
    if style.outline_width > 0.0 && style.outline_color.a > 0.0 {
        let grow = style.outline_offset + style.outline_width;
        items.push(SceneItem::Quad(Quad {
            rect: Rect::new(
                -grow,
                -grow,
                size.width + 2.0 * grow,
                size.height + 2.0 * grow,
            ),
            radii: expand_corners(radii, grow),
            fill: Brush::Solid(Rgba::TRANSPARENT),
            border: Some(Border {
                widths: Insets::all(style.outline_width),
                color: style.outline_color,
            }),
        }));
    }
    if style.blur > 0.0 {
        items.push(SceneItem::Blur(Blur {
            rect: Rect::new(0.0, 0.0, size.width, size.height),
            radii,
            radius: style.blur,
            backdrop: false,
        }));
    }
    let needs_transform = !transform_is_identity(&style.transform);
    let needs_opacity = style.opacity < 1.0;
    // A `blur-*` filter applies to the element's own content only, so the
    // element needs its own layer instead of being flattened into the parent.
    let needs_blur = style.blur > 0.0;
    // A backdrop blur samples what lies behind the element in the enclosing
    // layer. The element needs its own layer for that: flattened into an
    // ancestor's offscreen layer, the renderer could not tell which pass
    // holds the backdrop. At opacity one with a pure translation the layer
    // still draws directly in the enclosing pass, so nothing changes there.
    let needs_backdrop = style.backdrop_blur > 0.0;
    let cached = if needs_transform || needs_opacity || needs_clip || needs_blur || needs_backdrop {
        let mut outer = Layer::new(LayerId(id.0.saturating_mul(2)));
        if needs_transform {
            outer.transform = style_transform(style, size);
        }
        if needs_opacity {
            outer.opacity = style.opacity;
        }
        outer.items = items.into();
        CachedPaint::Layered(outer)
    } else {
        CachedPaint::Direct(items)
    };
    // Every ancestor of a changing node repaints along with it. While a change
    // keeps going (scrolling, an animation), a copy of the whole flattened
    // output would be thrown away in the next frame, so it is not made.
    let changing_below = node.repainted_last_frame
        && children.iter().any(|child| {
            tree.node(*child).is_some_and(|node| {
                node.paint_subtree_dirty || node.dirty.intersects(DirtyFlags::PAINT)
            })
        });
    if cacheable && !changing_below {
        cache.insert(id, cached.clone());
    }
    place_cached(cached, offset, out);
}

/// Clamps a caret's left edge into the padding box, but only when the caret
/// overflows an edge by at most its own width plus a small rounding tolerance.
/// That is the case the clamp exists for: a minimum-width caret at the line end
/// sits just past the visible field box and is pulled back in without moving
/// the text. A caret far outside the box (for example because of a large
/// horizontal scroll offset) keeps its true position and is cut off by the
/// clip instead of sticking to the field edge.
fn clamp_caret_left(true_left: f32, width: f32, padding_box: Rect) -> f32 {
    const TOLERANCE: f32 = 1.0;
    if true_left < padding_box.left() {
        if padding_box.left() - true_left <= width + TOLERANCE {
            padding_box.left()
        } else {
            true_left
        }
    } else if true_left + width > padding_box.right() {
        if true_left + width - padding_box.right() <= width + TOLERANCE {
            (padding_box.right() - width).max(padding_box.left())
        } else {
            true_left
        }
    } else {
        true_left
    }
}

/// Paints an editor node's content: the placeholder of an empty editor, or the
/// text glyph runs with the selection highlight behind them, decorations (the
/// IME preedit underline), and the blinking caret. Everything is translated by
/// the content origin minus the editor's scroll offset.
///
/// The selection highlight and the dimmed placeholder derive from the
/// foreground color because the style system has no selection or placeholder
/// color tokens yet.
fn paint_editor_content(
    state: &RootState,
    id: NodeId,
    editor_handle: &EditorHandle,
    content_origin: Point,
    padding_box: Rect,
    style: &ComputedStyle,
    content_items: &mut Vec<SceneItem>,
) {
    let Some(content) = editor_paint_content(state, id, editor_handle, content_origin, padding_box)
    else {
        return;
    };
    let origin = content.origin;
    let selection = content.selection;
    if content.empty {
        if let Some(placeholder) = &content.placeholder {
            let color = Rgba::new(
                style.foreground.r,
                style.foreground.g,
                style.foreground.b,
                style.foreground.a * 0.60,
            );
            for mut run in placeholder.glyph_runs() {
                run.color = color;
                run.glyphs.translate(origin);
                content_items.push(SceneItem::GlyphRun(run));
            }
        }
    } else {
        if !selection.is_collapsed() {
            let rects = content.layout.selection_rects(selection.normalized());
            push_highlights(
                rects.into_iter().map(|rect| rect.translate(origin)),
                style,
                content_items,
            );
        }
        for mut run in content.layout.glyph_runs() {
            run.color = style.foreground;
            run.glyphs.translate(origin);
            content_items.push(SceneItem::GlyphRun(run));
        }
        for decoration in content.layout.decorations() {
            content_items.push(SceneItem::Quad(Quad {
                rect: decoration.rect.translate(origin),
                radii: Corners::ZERO,
                fill: Brush::Solid(style.foreground),
                border: None,
            }));
        }
    }
    // The caret is painted on both paths: an empty focused field shows it
    // where the first character would appear, a composing field inside the
    // composition.
    let caret_visible = state
        .caret
        .as_ref()
        .is_some_and(|caret| caret.node == id && caret.visible);
    if caret_visible && let Some(caret) = content.caret {
        content_items.push(SceneItem::Quad(Quad {
            rect: caret,
            radii: Corners::ZERO,
            fill: Brush::Solid(style.foreground),
            border: None,
        }));
    }
}

fn place_cached(cached: CachedPaint, offset: Point, out: &mut Vec<SceneItem>) {
    match cached {
        CachedPaint::Direct(mut items) => {
            for item in &mut items {
                translate_scene_item(item, offset);
            }
            if out.is_empty() {
                *out = items;
            } else {
                out.append(&mut items);
            }
        }
        CachedPaint::Layered(layer) => {
            let mut item = SceneItem::Layer(layer);
            translate_scene_item(&mut item, offset);
            out.push(item);
        }
    }
}

fn translate_scene_item(item: &mut SceneItem, offset: Point) {
    match item {
        SceneItem::Quad(quad) => {
            quad.rect = quad.rect.translate(offset);
            translate_brush(&mut quad.fill, offset);
        }
        SceneItem::Shadow(shadow) => shadow.rect = shadow.rect.translate(offset),
        SceneItem::GlyphRun(run) => {
            run.glyphs.translate(offset);
        }
        SceneItem::Image(image) => image.rect = image.rect.translate(offset),
        SceneItem::Path(path) => {
            for command in &mut path.commands {
                translate_path_command(command, offset);
            }
            if let Some(fill) = &mut path.fill {
                translate_brush(fill, offset);
            }
        }
        SceneItem::Blur(blur) => blur.rect = blur.rect.translate(offset),
        SceneItem::Surface(surface) => surface.rect = surface.rect.translate(offset),
        SceneItem::Layer(layer) => {
            layer.transform = layer.transform.then(Affine::translate(offset.x, offset.y));
            for clip in &mut layer.clips {
                clip.rect = clip.rect.translate(offset);
            }
        }
    }
}

/// Moves a gradient along with the shape it fills; its points share the
/// coordinate space of the shape.
fn translate_brush(brush: &mut Brush, offset: Point) {
    if let Brush::LinearGradient(gradient) = brush {
        gradient.start = gradient.start + offset;
        gradient.end = gradient.end + offset;
    }
}

fn translate_path_command(command: &mut PathCommand, offset: Point) {
    match command {
        PathCommand::MoveTo(point) | PathCommand::LineTo(point) => *point = *point + offset,
        PathCommand::QuadTo(control, end) => {
            *control = *control + offset;
            *end = *end + offset;
        }
        PathCommand::CubicTo(first, second, end) => {
            *first = *first + offset;
            *second = *second + offset;
            *end = *end + offset;
        }
        PathCommand::Close => {}
    }
}

fn gradient_brush(gradient: &rui_style::LinearGradient, size: Size) -> Gradient {
    let radians = gradient.direction.angle_deg().to_radians();
    let dx = radians.sin();
    let dy = -radians.cos();
    let center = Point::new(size.width * 0.5, size.height * 0.5);
    let length = size.width * dx.abs() + size.height * dy.abs();
    let start = Point::new(center.x - dx * length * 0.5, center.y - dy * length * 0.5);
    let end = Point::new(center.x + dx * length * 0.5, center.y + dy * length * 0.5);
    let mut stops = vec![GradientStop {
        offset: (gradient.from_position / 100.0).clamp(0.0, 1.0),
        color: gradient.from,
    }];
    if let Some(via) = gradient.via {
        stops.push(GradientStop {
            offset: (gradient.via_position.unwrap_or(50.0) / 100.0).clamp(0.0, 1.0),
            color: via,
        });
    }
    stops.push(GradientStop {
        offset: (gradient.to_position / 100.0).clamp(0.0, 1.0),
        color: gradient.to,
    });
    stops.sort_by(|a, b| a.offset.total_cmp(&b.offset));
    Gradient { start, end, stops }
}

fn hidden_access_nodes(tree: &UiTree, root: NodeId) -> FastSet<NodeId> {
    fn walk(tree: &UiTree, id: NodeId, inherited: bool, out: &mut FastSet<NodeId>) {
        let Some(node) = tree.node(id) else {
            return;
        };
        let hidden = inherited || node_hides_access(node);
        if hidden {
            out.insert(id);
        }
        for child in &node.children {
            walk(tree, *child, hidden, out);
        }
    }
    let mut hidden = FastSet::default();
    if let Some(overlay_root) = tree.overlay_root
        && overlay_root == root
    {
        let top_modal = tree.top_modal_index();
        for (index, (_placeholder, layer, _modal, priority)) in
            tree.overlay_layers().iter().enumerate()
        {
            let below_modal = *priority == crate::overlay::OverlayPriority::Normal
                && top_modal.is_some_and(|cutoff| index < cutoff);
            walk(tree, *layer, below_modal, &mut hidden);
        }
        return hidden;
    }
    let modal_open = tree.has_modal_overlay();
    walk(tree, root, modal_open, &mut hidden);
    hidden
}

fn node_hides_access(node: &Node) -> bool {
    if node.computed_style.display == Display::None {
        return true;
    }
    if node.presence_exiting {
        return true;
    }
    node.attribute("aria-hidden")
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("true"))
}

/// Returns whether the node is `display: none` or inside a `display: none`
/// subtree. Used by `step_animations` to skip hidden nodes.
fn node_is_hidden(tree: &UiTree, id: NodeId) -> bool {
    let mut current = Some(id);
    let mut guard = 0_usize;
    while let Some(check) = current {
        let Some(node) = tree.node(check) else {
            return false;
        };
        if node.computed_style.display == Display::None {
            return true;
        }
        guard += 1;
        if guard > 1024 {
            return false;
        }
        current = node.parent();
    }
    false
}

fn build_access_node(
    tree: &UiTree,
    id: NodeId,
    node: &Node,
    bounds: Rect,
    hidden: &FastSet<NodeId>,
    suppressed: &FastSet<NodeId>,
) -> AccessNode {
    #[cfg(test)]
    ACCESS_NODE_BUILDS.with(|count| count.set(count.get() + 1));
    let role = node.resolved_role();
    let mut access = AccessNode::new(id, role);
    let attrs = node.attributes();
    let attr = |name: &str| -> Option<String> {
        attrs
            .iter()
            .rev()
            .find(|(key, _)| key.as_ref() == name)
            .map(|(_, value)| value.to_string())
    };
    let kind_label = match &node.kind {
        NodeKind::Image { alt, .. } => {
            let alt = untrack(|| alt.get());
            if alt.is_empty() { None } else { Some(alt) }
        }
        NodeKind::Text { content } => {
            let text = untrack(|| content.get());
            if text.is_empty() { None } else { Some(text) }
        }
        _ => None,
    };
    let contents = kind_label.or_else(|| attr("alt")).or_else(|| {
        if role_uses_contents(role) {
            let text = if inside_rich_text(tree, id) && !matches!(node.kind, NodeKind::Text { .. })
            {
                collect_rich_text(tree, id, hidden)
            } else {
                collect_text(tree, id, hidden)
            };
            if text.is_empty() { None } else { Some(text) }
        } else {
            None
        }
    });
    // Static text carries its content in `value`, not `label`: AccessKit reads
    // the text of a `Role::Label` node from `Node::value`. An explicit label
    // (prop or `aria-label`) remains the accessible name.
    // An empty one names nothing, as in ARIA.
    let explicit_label = node
        .label()
        .filter(|label| !label.is_empty())
        .or_else(|| attr("aria-label").filter(|label| !label.is_empty()));
    let referenced_label =
        attr("aria-labelledby").and_then(|ids| referenced_text(tree, &ids, hidden));
    let referenced_description =
        attr("aria-describedby").and_then(|ids| referenced_text(tree, &ids, hidden));
    let (label, text_value) = if role == AccessRole::StaticText {
        (explicit_label.or(referenced_label), contents)
    } else {
        (explicit_label.or(referenced_label).or(contents), None)
    };
    access.label = label;
    access.description = attr("aria-description")
        .or_else(|| attr("title"))
        .or(referenced_description);
    access.value = attr("value")
        .or_else(|| attr("aria-valuenow"))
        .or(text_value);
    if let Some(editor_handle) = node.editor() {
        let editor = editor_handle.borrow();
        access.obscured = editor.is_obscured();
        if access.obscured {
            // Obscured text is never exposed to assistive technology.
            access.value = None;
        } else {
            access.value = Some(editor.text().to_string());
            if editor.preedit().is_none() {
                access.editor_selection = Some(editor.selection());
            }
        }
    }
    access.numeric_value = attr("aria-valuenow").and_then(|value| value.trim().parse::<f64>().ok());
    access.min_numeric_value =
        attr("aria-valuemin").and_then(|value| value.trim().parse::<f64>().ok());
    access.max_numeric_value =
        attr("aria-valuemax").and_then(|value| value.trim().parse::<f64>().ok());
    // ARIA has no step attribute; rust-ui exposes it as `data-a11y-step`.
    access.numeric_value_step =
        attr("data-a11y-step").and_then(|value| value.trim().parse::<f64>().ok());
    access.numeric_value_jump =
        attr("data-a11y-big-step").and_then(|value| value.trim().parse::<f64>().ok());
    access.orientation = attr("aria-orientation").and_then(|value| {
        match value.trim().to_ascii_lowercase().as_str() {
            "horizontal" => Some(AccessOrientation::Horizontal),
            "vertical" => Some(AccessOrientation::Vertical),
            _ => None,
        }
    });
    access.live =
        attr("aria-live").and_then(|value| match value.trim().to_ascii_lowercase().as_str() {
            "off" => Some(AccessLive::Off),
            "polite" => Some(AccessLive::Polite),
            "assertive" => Some(AccessLive::Assertive),
            _ => None,
        });
    access.modal = attr("aria-modal")
        .and_then(|value| parse_bool_value(&value))
        .unwrap_or(false);
    access.invalid =
        attr("aria-invalid").and_then(|value| match value.trim().to_ascii_lowercase().as_str() {
            "true" | "1" => Some(AccessInvalid::True),
            "grammar" => Some(AccessInvalid::Grammar),
            "spelling" => Some(AccessInvalid::Spelling),
            _ => None,
        });
    access.bounds = bounds;
    access.disabled = node.is_disabled();
    access.focusable = node.is_focusable();
    access.focused = tree.focus.is_focused(id);
    access.expanded = attr("aria-expanded").and_then(|value| parse_bool_value(&value));
    access.selected = attr("aria-selected").and_then(|value| parse_bool_value(&value));
    access.active_descendant = attr("aria-activedescendant")
        .as_deref()
        .and_then(|dom_id| resolve_dom_id(tree, dom_id));
    access.checked = checked_state(&attrs, role);
    access.test_id = node.test_id().map(str::to_string);
    access.actions = tree.access_actions(id);
    access.children = node
        .children
        .iter()
        .copied()
        .filter(|child| !hidden.contains(child) && !suppressed.contains(child))
        .collect();
    // AccessKit resolves text selections only against nodes with the text-run
    // role, so every editable field publishes a synthetic run child. The field
    // names it as a child even while a preedit suppresses the selection, so a
    // published run always has a parent.
    if let Some(editor_handle) = node.editor()
        && !access.obscured
    {
        let run = text_run_id(id);
        access.children.push(run);
        if let Some(selection) = access.editor_selection {
            // The editor selection rests on the editor's character
            // boundaries (grapheme clusters for the parley editor), so the
            // run's character grid must come from the editor as well.
            let boundaries = character_boundaries(&editor_handle.borrow().character_lengths());
            let index = |byte: usize| character_index(&boundaries, byte);
            access.text_selection = Some(AccessTextSelection::new(
                AccessTextPosition::new(run, index(selection.anchor)),
                AccessTextPosition::new(run, index(selection.focus)),
            ));
        }
    }
    access
}

pub(crate) fn resolve_dom_id(tree: &UiTree, dom_id: &str) -> Option<NodeId> {
    if dom_id.is_empty() {
        return None;
    }
    tree.nodes()
        .find(|node| {
            // Compare names first: resolving a binding may run a closure.
            node.attributes
                .iter()
                .filter(|binding| binding.name.as_ref() == "id")
                .filter_map(|binding| binding.resolved())
                .any(|(_, value)| value.as_ref() == dom_id)
        })
        .map(|node| node.id())
}

/// Bit that marks synthetic accessibility nodes, which have no tree node of
/// their own.
///
/// Tree identifiers pack a 32-bit slot index and a 32-bit generation, so the
/// highest bit never occurs in a real identifier.
const SYNTHETIC_ACCESS_BIT: u64 = 1 << 63;

/// Returns the identifier of the accessibility text run of an editable node.
fn text_run_id(id: NodeId) -> NodeId {
    NodeId(id.0 | SYNTHETIC_ACCESS_BIT)
}

/// Returns the editable node a synthetic accessibility identifier belongs to.
fn text_run_owner(id: NodeId) -> Option<NodeId> {
    (id.0 & SYNTHETIC_ACCESS_BIT != 0).then_some(NodeId(id.0 & !SYNTHETIC_ACCESS_BIT))
}

/// Returns the UTF-8 byte offsets at which the selectable characters start,
/// derived from their byte lengths as reported by the editor.
///
/// A character is the smallest unit the editor can select (a grapheme
/// cluster for the parley editor), matching the grid AccessKit index
/// selections by.
fn character_boundaries(lengths: &[u8]) -> Vec<usize> {
    let mut boundaries = Vec::with_capacity(lengths.len());
    let mut start = 0;
    for length in lengths {
        boundaries.push(start);
        start += usize::from(*length);
    }
    boundaries
}

/// Returns the character index for the byte offset `byte`: the index of the
/// character starting at or after the offset, and the character count for an
/// offset at the text end. Editor selections always rest on character
/// boundaries, so mid-character offsets do not occur.
fn character_index(boundaries: &[usize], byte: usize) -> usize {
    boundaries.partition_point(|start| *start < byte)
}

/// Returns the character indices at which words of `text` start.
///
/// A word starts at the first non-whitespace character after whitespace. The
/// first character always starts a word, which AccessKit permits and which
/// keeps leading whitespace inside a word instead of outside all of them.
/// Indices beyond `u8::MAX` are dropped because AccessKit transports word
/// starts as single bytes.
fn word_starts(text: &str, boundaries: &[usize]) -> Vec<u8> {
    let mut starts = Vec::new();
    let mut after_space = true;
    for (index, start) in boundaries.iter().enumerate() {
        let Some(character) = text[*start..].chars().next() else {
            continue;
        };
        let space = character.is_whitespace();
        if after_space
            && !space
            && index != 0
            && let Ok(index) = u8::try_from(index)
        {
            starts.push(index);
        }
        after_space = space;
    }
    if !boundaries.is_empty() {
        starts.insert(0, 0);
    }
    starts
}

/// Returns the layout-local horizontal position and advance width of each
/// character of `text`.
///
/// Positions come from the glyph clusters of the shaped layout; characters
/// without glyphs, such as line breaks, fall back to their caret rectangle.
fn character_advances(
    text: &str,
    boundaries: &[usize],
    layout: &dyn TextLayout,
) -> (Vec<f32>, Vec<f32>) {
    let mut clusters: FastMap<usize, (f32, f32)> = FastMap::default();
    for run in layout.glyph_runs() {
        for glyph in &run.glyphs {
            let entry = clusters.entry(glyph.cluster).or_insert((glyph.x, 0.0));
            entry.0 = entry.0.min(glyph.x);
            entry.1 += glyph.advance;
        }
    }
    let mut positions = Vec::with_capacity(boundaries.len());
    let mut widths = Vec::with_capacity(boundaries.len());
    for (index, start) in boundaries.iter().enumerate() {
        if let Some((position, width)) = clusters.get(start) {
            positions.push(*position);
            widths.push(*width);
            continue;
        }
        let position = caret_left(layout, *start);
        let end = boundaries.get(index + 1).copied().unwrap_or(text.len());
        let width = match (position, caret_left(layout, end)) {
            (Some(position), Some(next)) => (next - position).max(0.0),
            _ => 0.0,
        };
        positions.push(position.unwrap_or(0.0));
        widths.push(width);
    }
    (positions, widths)
}

/// Returns the left edge of the caret at a byte offset in layout pixels.
fn caret_left(layout: &dyn TextLayout, byte: usize) -> Option<f32> {
    layout
        .caret_rect(byte, Affinity::Downstream)
        .or_else(|| layout.caret_rect(byte, Affinity::Upstream))
        .map(|rect| rect.left())
}

/// Maps layout-local character positions and widths into the coordinate
/// space of the run's bounds: the published window-to-layout map sends
/// window points to layout coordinates, so its inverse sends the layout-local
/// metrics to the window, through the node position, scroll offset and
/// ancestor transforms. Without a map the metrics stay empty rather than
/// published in the wrong coordinate space.
fn map_character_metrics(
    tree: &UiTree,
    id: NodeId,
    bounds: Rect,
    positions: &mut [f32],
    widths: &mut [f32],
) -> bool {
    let map = tree.shared.borrow().layout_origins.get(&id).copied();
    let Some(to_window) = map.and_then(|map| map.inverse()) else {
        return false;
    };
    let origin = to_window.transform_point(Point::ZERO);
    let unit = to_window.transform_point(Point::new(1.0, 0.0));
    let scale_x = (unit.x - origin.x).abs();
    for (position, width) in positions.iter_mut().zip(widths.iter_mut()) {
        *position = to_window.transform_point(Point::new(*position, 0.0)).x - bounds.origin.x;
        *width *= scale_x;
    }
    true
}

/// Builds the accessibility text run of an editable node.
///
/// Returns `None` for nodes without an editor and for obscured (password)
/// fields, which never publish their text. Positions and widths stay empty
/// while an IME preedit is active, because the shaped layout then describes
/// text the value does not contain yet.
fn build_access_text_run(tree: &UiTree, id: NodeId, access: &AccessNode) -> Option<AccessNode> {
    let node = tree.node(id)?;
    let editor = node.editor()?;
    let editor = editor.borrow();
    if editor.is_obscured() {
        return None;
    }
    let text = editor.text();
    let mut run = AccessNode::new(text_run_id(id), AccessRole::TextRun);
    run.value = Some(text.to_string());
    run.bounds = access.bounds;
    let lengths = editor.character_lengths();
    let boundaries = character_boundaries(&lengths);
    run.character_lengths = lengths;
    run.word_starts = word_starts(text, &boundaries);
    if editor.preedit().is_none()
        && let Some(layout) = editor.layout()
    {
        let (mut positions, mut widths) = character_advances(text, &boundaries, layout.as_ref());
        if map_character_metrics(tree, id, run.bounds, &mut positions, &mut widths) {
            run.character_positions = positions;
            run.character_widths = widths;
        }
    }
    Some(run)
}

fn role_uses_contents(role: AccessRole) -> bool {
    matches!(
        role,
        AccessRole::Button
            | AccessRole::Link
            | AccessRole::Heading
            | AccessRole::Checkbox
            | AccessRole::Radio
            | AccessRole::Switch
            | AccessRole::Tab
            | AccessRole::MenuItem
            | AccessRole::MenuItemCheckbox
            | AccessRole::MenuItemRadio
            | AccessRole::Option
            | AccessRole::ListItem
            | AccessRole::Cell
            | AccessRole::ColumnHeader
            | AccessRole::RowHeader
            | AccessRole::TreeItem
            | AccessRole::StaticText
    )
}

fn inside_rich_text(tree: &UiTree, id: NodeId) -> bool {
    let mut current = tree.node(id).and_then(|node| node.parent);
    let mut guard = 0_usize;
    while let Some(ancestor) = current {
        guard += 1;
        if guard > tree.nodes.len() + 1 {
            break;
        }
        let Some(node) = tree.node(ancestor) else {
            break;
        };
        if matches!(node.kind, NodeKind::RichText) {
            return true;
        }
        current = node.parent;
    }
    false
}

fn collect_rich_text(tree: &UiTree, id: NodeId, hidden: &FastSet<NodeId>) -> String {
    fn walk(tree: &UiTree, id: NodeId, hidden: &FastSet<NodeId>, out: &mut String) {
        if hidden.contains(&id) {
            return;
        }
        let Some(node) = tree.node(id) else {
            return;
        };
        if let NodeKind::Text { content } = &node.kind {
            let text = untrack(|| content.get());
            out.push_str(&text);
        }
        for child in &node.children {
            walk(tree, *child, hidden, out);
        }
    }
    let mut out = String::new();
    walk(tree, id, hidden, &mut out);
    out
}

/// Inline descendants of a rich-text element whose role consumes its contents
/// (links, buttons, headings) are represented by that element's own accessible
/// node, so their text is not emitted a second time.
fn suppressed_access_nodes(
    tree: &UiTree,
    root: NodeId,
    hidden: &FastSet<NodeId>,
) -> FastSet<NodeId> {
    fn walk(
        tree: &UiTree,
        id: NodeId,
        hidden: &FastSet<NodeId>,
        suppressed: &mut FastSet<NodeId>,
        in_rich: bool,
        consuming: bool,
    ) {
        let Some(node) = tree.node(id) else {
            return;
        };
        if hidden.contains(&id) {
            return;
        }
        if consuming {
            suppressed.insert(id);
        }
        let is_rich = matches!(node.kind, NodeKind::RichText);
        let in_rich = in_rich || is_rich;
        let role = node.resolved_role();
        let consumes = in_rich
            && !is_rich
            && !node.is_fragment()
            && role_uses_contents(role)
            && role != AccessRole::StaticText;
        let child_consuming = consuming || consumes;
        for child in &node.children {
            walk(tree, *child, hidden, suppressed, in_rich, child_consuming);
        }
    }
    let mut suppressed = FastSet::default();
    walk(tree, root, hidden, &mut suppressed, false, false);
    suppressed
}

fn collect_text(tree: &UiTree, id: NodeId, hidden: &FastSet<NodeId>) -> String {
    fn walk(tree: &UiTree, id: NodeId, hidden: &FastSet<NodeId>, out: &mut String) {
        if hidden.contains(&id) {
            return;
        }
        let Some(node) = tree.node(id) else {
            return;
        };
        if let NodeKind::Text { content } = &node.kind {
            let text = untrack(|| content.get());
            if !text.is_empty() {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(&text);
            }
        }
        for child in &node.children {
            walk(tree, *child, hidden, out);
        }
    }
    let mut out = String::new();
    walk(tree, id, hidden, &mut out);
    out
}

/// Resolves a space-separated `aria-labelledby` or `aria-describedby`
/// reference list to the combined text of the referenced nodes.
fn referenced_text(tree: &UiTree, ids: &str, hidden: &FastSet<NodeId>) -> Option<String> {
    let mut out = String::new();
    for reference in ids.split_whitespace() {
        let Some(target) = tree
            .nodes()
            .find(|node| node.attribute("id").is_some_and(|id| id == reference))
        else {
            continue;
        };
        let text = collect_text(tree, target.id(), hidden);
        if text.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&text);
    }
    if out.is_empty() { None } else { Some(out) }
}

fn parse_bool_value(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

fn checked_state(
    attrs: &[(Cow<'static, str>, Cow<'static, str>)],
    role: AccessRole,
) -> Option<AccessChecked> {
    for (name, value) in attrs.iter().rev() {
        let name = name.as_ref();
        if matches!(name, "aria-checked" | "aria-pressed" | "checked") {
            let value = value.as_ref().trim().to_ascii_lowercase();
            let checked = match value.as_str() {
                "mixed" => AccessChecked::Mixed,
                "true" | "1" | "" | "checked" => AccessChecked::True,
                "false" | "0" => AccessChecked::False,
                _ => match parse_bool_value(&value) {
                    Some(true) => AccessChecked::True,
                    _ => AccessChecked::False,
                },
            };
            return Some(checked);
        }
    }
    if matches!(
        role,
        AccessRole::Checkbox
            | AccessRole::Switch
            | AccessRole::Radio
            | AccessRole::MenuItemCheckbox
            | AccessRole::MenuItemRadio
    ) {
        Some(AccessChecked::False)
    } else {
        None
    }
}

/// Returns whether an editor node holds a single line of text. A combobox field
/// is a text input with another role.
fn is_single_line(node: &Node) -> bool {
    matches!(
        node.resolved_role(),
        AccessRole::TextInput | AccessRole::ComboBox
    )
}

/// Returns whether typed text belongs to the node: text fields and comboboxes,
/// including a select-only combobox without an editor.
pub(crate) fn is_text_input(node: &Node) -> bool {
    node.resolved_role() == AccessRole::ComboBox || is_text_field(node)
}

/// Returns whether the node itself edits text. `aria-autocomplete` tells an
/// editable combobox from a select-only one.
pub(crate) fn is_text_field(node: &Node) -> bool {
    if node.editor.is_some()
        || node.attribute("aria-autocomplete").is_some()
        || matches!(
            node.resolved_role(),
            AccessRole::TextInput | AccessRole::MultilineTextInput
        )
    {
        return true;
    }
    if node.attribute("contenteditable").is_some() {
        return true;
    }
    matches!(&node.kind, NodeKind::Element { tag } if tag.as_ref() == "input" || tag.as_ref() == "textarea")
}

/// Returns the window-space IME candidate area of a focused text input: the
/// caret rectangle of its editor, mapped through the node position, the
/// editor's scroll offset and the ancestor transforms, so the candidate
/// window follows the text cursor. Focused text inputs without an editor fall
/// back to their painted bounds. `animations` holds the current frame's
/// animations, so the area agrees with what the frame paints.
fn editor_ime_area(
    tree: &UiTree,
    id: NodeId,
    animations: &FastMap<NodeId, NodeAnimations>,
) -> Option<Rect> {
    let node = tree.node(id)?;
    if node.computed_style.display == Display::None || !is_text_input(node) {
        return None;
    }
    let Some(editor_handle) = node.editor() else {
        return tree.visual_bounds_framing(id, animations);
    };
    let caret = {
        let editor = editor_handle.borrow();
        let layout = editor.layout()?;
        let focus = editor.selection().focus;
        layout
            .caret_rect(focus, Affinity::Downstream)
            .or_else(|| layout.caret_rect(focus, Affinity::Upstream))?
    };
    // The published map sends window points to layout coordinates; its inverse
    // sends the layout-local caret rect to the window, through the node
    // position, scroll offset and ancestor transforms.
    let map = tree.shared.borrow().layout_origins.get(&id).copied()?;
    let to_window = map.inverse()?;
    let left = caret.left();
    let top = caret.top();
    let right = left + caret.size.width.max(1.0);
    let bottom = top + caret.size.height;
    // Map all four corners and take the axis-aligned bounding box, so scaled
    // or rotated ancestors stay correct.
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for corner in [
        Point::new(left, top),
        Point::new(right, top),
        Point::new(left, bottom),
        Point::new(right, bottom),
    ] {
        let mapped = to_window.transform_point(corner);
        min_x = min_x.min(mapped.x);
        min_y = min_y.min(mapped.y);
        max_x = max_x.max(mapped.x);
        max_y = max_y.max(mapped.y);
    }
    Some(Rect::new(min_x, min_y, max_x - min_x, max_y - min_y))
}

pub(crate) fn hovered_cursor(tree: &UiTree, hovered: Option<NodeId>) -> Cursor {
    let cursor = hovered
        .and_then(|id| tree.node(id))
        .filter(|node| node.computed_style.display != Display::None)
        .map(|node| map_cursor(node.computed_style.cursor))
        .unwrap_or(Cursor::Default);
    if cursor == Cursor::Default && tree.shows_text_cursor(hovered) {
        Cursor::Text
    } else {
        cursor
    }
}

fn map_cursor(cursor: CursorStyle) -> Cursor {
    match cursor {
        CursorStyle::Default => Cursor::Default,
        CursorStyle::Pointer => Cursor::Pointer,
        CursorStyle::Text => Cursor::Text,
        CursorStyle::Crosshair => Cursor::Crosshair,
        CursorStyle::Move => Cursor::Move,
        CursorStyle::NotAllowed => Cursor::NotAllowed,
        CursorStyle::Grab => Cursor::Grab,
        CursorStyle::Grabbing => Cursor::Grabbing,
        CursorStyle::ResizeHorizontal => Cursor::ResizeHorizontal,
        CursorStyle::ResizeVertical => Cursor::ResizeVertical,
        CursorStyle::ResizeNwSe => Cursor::ResizeNwSe,
        CursorStyle::ResizeNeSw => Cursor::ResizeNeSw,
        CursorStyle::Wait => Cursor::Wait,
        CursorStyle::Progress => Cursor::Progress,
        CursorStyle::Help => Cursor::Help,
    }
}

/// Updates the boxes that derive from child boxes after a layout pass: the
/// bounds of fragments, which are the union of their children, and the scroll
/// extent of every node. Returns the fragments whose bounds changed.
///
/// Only changed nodes and their ancestors can need an update. Large change
/// sets, and the overlay root, whose content moves without a layout change,
/// use the reverse document order of the whole subtree instead. Both orders
/// visit children before their parents.
fn refresh_derived_boxes(
    tree: &mut UiTree,
    root: NodeId,
    subtree_ids: &[NodeId],
    subtree_set: &FastSet<NodeId>,
    skip: &FastSet<NodeId>,
    changed: impl Iterator<Item = NodeId>,
) -> Vec<NodeId> {
    #[cfg(test)]
    let lookups_before = crate::tree::NODE_LOOKUPS.with(std::cell::Cell::get);
    #[cfg(debug_assertions)]
    let force_full_pipeline = tree.force_full_pipeline;
    #[cfg(not(debug_assertions))]
    let force_full_pipeline = false;
    let selective = if force_full_pipeline || tree.overlay_root == Some(root) {
        None
    } else {
        changed_ancestors_bottom_up(tree, subtree_set, changed)
    };
    #[cfg(debug_assertions)]
    let check = selective.is_some() && check_incremental_paths();
    let bottom_up = selective.unwrap_or_else(|| subtree_ids.iter().rev().copied().collect());

    let mut fragment_changes = Vec::new();
    for id in bottom_up {
        if !skip.contains(&id) && tree.node(id).is_some_and(|node| node.is_fragment()) {
            let bounds = fragment_bounds(tree, id);
            if let Some(node) = tree.node_mut(id)
                && node.bounds != bounds
            {
                node.bounds = bounds;
                fragment_changes.push(id);
                tree.bump_hit_revision();
            }
        }
        tree.compute_scroll_content_size(id);
    }
    #[cfg(test)]
    DERIVED_BOX_LOOKUPS.with(|count| {
        let lookups = crate::tree::NODE_LOOKUPS.with(std::cell::Cell::get);
        count.set(count.get() + lookups - lookups_before);
    });
    #[cfg(debug_assertions)]
    if check {
        debug_check_derived_boxes(tree, subtree_ids);
    }
    fragment_changes
}

/// Returns the changed nodes and all their ancestors within the framed root,
/// children before parents, or `None` when more than
/// [`SELECTIVE_REFRESH_LIMIT`] nodes are affected.
fn changed_ancestors_bottom_up(
    tree: &UiTree,
    subtree_set: &FastSet<NodeId>,
    changed: impl Iterator<Item = NodeId>,
) -> Option<Vec<NodeId>> {
    let mut seen = FastSet::default();
    let mut order = Vec::new();
    for id in changed {
        let path_start = order.len();
        let mut current = Some(id);
        while let Some(current_id) = current {
            if !subtree_set.contains(&current_id) || !seen.insert(current_id) {
                break;
            }
            if order.len() == SELECTIVE_REFRESH_LIMIT {
                return None;
            }
            order.push(current_id);
            current = tree.node(current_id).and_then(|node| node.parent);
        }
        // A path ends at the root or below a node of an earlier path, so with
        // every path stored top-down each parent precedes its children.
        order[path_start..].reverse();
    }
    order.reverse();
    Some(order)
}

/// Returns the union of the non-empty child bounds of a fragment.
fn fragment_bounds(tree: &UiTree, id: NodeId) -> Rect {
    let Some(node) = tree.node(id) else {
        return Rect::ZERO;
    };
    node.children
        .iter()
        .filter_map(|child| tree.node(*child))
        .map(|child| child.bounds)
        .filter(|rect| rect.size.width > 0.0 || rect.size.height > 0.0)
        .reduce(rect_union)
        .unwrap_or(Rect::ZERO)
}

fn collect_subtree_ids(tree: &UiTree, root: NodeId) -> Vec<NodeId> {
    let out = collect_subtree_ids_uncached(tree, root);
    tree.structure_scan_visits.set(
        tree.structure_scan_visits
            .get()
            .wrapping_add(out.len() as u64),
    );
    out
}

/// Collects the subtree without touching the visit counter; the debug cache
/// check uses this so the counter measures only production collections.
fn collect_subtree_ids_uncached(tree: &UiTree, root: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(current) = stack.pop() {
        let Some(node) = tree.node(current) else {
            continue;
        };
        out.push(current);
        for child in node.children.iter().rev().copied() {
            stack.push(child);
        }
        for child in node.exiting_children.iter().rev().copied() {
            stack.push(child);
        }
    }
    out
}

fn ancestor_chain(tree: &UiTree, start: Option<NodeId>) -> FastSet<NodeId> {
    let mut chain = FastSet::default();
    let mut current = start;
    let limit = tree.nodes.len() + 2;
    let mut guard = 0_usize;
    while let Some(id) = current {
        if !chain.insert(id) {
            break;
        }
        guard += 1;
        if guard > limit {
            break;
        }
        current = tree.node(id).and_then(|node| node.parent);
    }
    chain
}

fn expand_corners(corners: Corners, amount: f32) -> Corners {
    fn grow(radius: f32, amount: f32) -> f32 {
        if radius <= 0.0 { 0.0 } else { radius + amount }
    }
    Corners::new(
        grow(corners.top_left, amount),
        grow(corners.top_right, amount),
        grow(corners.bottom_right, amount),
        grow(corners.bottom_left, amount),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{View, div};

    fn padding_box() -> Rect {
        Rect::new(10.0, 10.0, 100.0, 20.0)
    }

    #[test]
    fn caret_inside_padding_box_keeps_its_position() {
        assert_eq!(clamp_caret_left(50.0, 1.0, padding_box()), 50.0);
    }

    #[test]
    fn caret_overflowing_left_by_its_width_is_clamped() {
        // True left edge at 9.0, width 1.0: overflows the left edge (10.0) by
        // exactly its own width, the line-end case the clamp exists for.
        assert_eq!(clamp_caret_left(9.0, 1.0, padding_box()), 10.0);
    }

    #[test]
    fn caret_overflowing_left_within_tolerance_is_clamped() {
        // Overflow of width + 0.5 stays within the rounding tolerance.
        assert_eq!(clamp_caret_left(8.5, 1.0, padding_box()), 10.0);
    }

    #[test]
    fn caret_far_left_of_padding_box_keeps_its_true_position() {
        // Overflow of width + 2.0 exceeds the tolerance: no clamping, the
        // clip cuts the caret off instead of sticking it to the field edge.
        assert_eq!(clamp_caret_left(7.0, 1.0, padding_box()), 7.0);
        assert_eq!(clamp_caret_left(-400.0, 1.0, padding_box()), -400.0);
    }

    #[test]
    fn caret_overflowing_right_by_its_width_is_clamped() {
        // Right edge of the padding box is 110.0; a width-1 caret at 110.0
        // overflows by exactly its width.
        assert_eq!(clamp_caret_left(110.0, 1.0, padding_box()), 109.0);
    }

    #[test]
    fn caret_far_right_of_padding_box_keeps_its_true_position() {
        assert_eq!(clamp_caret_left(112.0, 1.0, padding_box()), 112.0);
        assert_eq!(clamp_caret_left(500.0, 1.0, padding_box()), 500.0);
    }

    #[test]
    fn caret_in_degenerate_narrow_box_clamps_to_left_edge() {
        // Box narrower than the caret: the right branch must not produce a
        // left edge left of the padding box.
        let narrow = Rect::new(10.0, 10.0, 0.5, 20.0);
        assert_eq!(clamp_caret_left(10.5, 2.0, narrow), 10.0);
    }

    /// Frames the tree once with stub backends.
    fn stub_frame(tree: &mut UiTree, layout: &mut CountingLayout, text: &mut MonoText) {
        let mut services = FrameServices::new(layout, text);
        tree.frame(&mut services, Size::new(400.0, 200.0), 1.0, Instant::now());
    }

    #[test]
    fn animation_steps_follow_document_order_after_reordering() {
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().child(div()).child(div()));
        let children = tree.node(root).unwrap().children();
        let ids = [root, children[1], children[0]];
        let set = ids.iter().copied().collect();
        for id in ids {
            Rc::make_mut(&mut tree.node_mut(id).unwrap().computed_style).animation = Some(
                rui_style::Animation::new("spin", 600.0, rui_style::Easing::Linear),
            );
        }
        let mut state = RootState::default();
        let now = Instant::now();
        for only_known in [false, true] {
            step_animations(&mut tree, &mut state, &ids, &set, only_known, now);
            assert_eq!(state.animation_order, ids);
        }
    }

    #[test]
    fn resting_root_reuses_its_cached_node_list() {
        let mut tree = UiTree::new();
        tree.mount_view(
            div()
                .child(crate::view::text("a"))
                .child(crate::view::text("b")),
        );
        let mut layout = CountingLayout::default();
        let mut text_sys = MonoText::default();
        stub_frame(&mut tree, &mut layout, &mut text_sys);
        stub_frame(&mut tree, &mut layout, &mut text_sys);
        let before = tree.structure_scan_visits.get();
        stub_frame(&mut tree, &mut layout, &mut text_sys);
        assert_eq!(
            tree.structure_scan_visits.get(),
            before,
            "a frame without structure change collects no subtree"
        );
    }

    #[test]
    fn removing_a_subtree_rebuilds_the_cached_node_list() {
        let mut tree = UiTree::new();
        let root = tree.mount_view(
            div()
                .child(crate::view::text("a"))
                .child(crate::view::text("b")),
        );
        let mut layout = CountingLayout::default();
        let mut text_sys = MonoText::default();
        stub_frame(&mut tree, &mut layout, &mut text_sys);
        let before = tree.structure_scan_visits.get();
        let removed = tree.node(root).unwrap().children()[1];
        tree.remove_subtrees(&[removed]);
        stub_frame(&mut tree, &mut layout, &mut text_sys);
        assert!(
            tree.structure_scan_visits.get() > before,
            "the removal recollects the subtree"
        );
        assert_eq!(tree.node(root).unwrap().children().len(), 1);
        assert!(tree.node(removed).is_none());
    }

    #[test]
    fn reordering_children_rebuilds_the_cached_node_list() {
        let mut tree = UiTree::new();
        let root = tree.mount_view(
            div()
                .child(crate::view::text("a"))
                .child(crate::view::text("b")),
        );
        let mut layout = CountingLayout::default();
        let mut text_sys = MonoText::default();
        stub_frame(&mut tree, &mut layout, &mut text_sys);
        let before = tree.structure_scan_visits.get();
        let children = tree.node(root).unwrap().children().to_vec();
        tree.replace_children(root, &[children[1], children[0]]);
        stub_frame(&mut tree, &mut layout, &mut text_sys);
        assert!(
            tree.structure_scan_visits.get() > before,
            "the reorder recollects the subtree"
        );
        assert_eq!(
            tree.node(root).unwrap().children(),
            &[children[1], children[0]]
        );
    }

    #[test]
    fn mounting_a_portal_rebuilds_the_overlay_root_list() {
        let mut tree = UiTree::new();
        let root = tree.mount_view(div());
        let mut layout = CountingLayout::default();
        let mut text_sys = MonoText::default();
        stub_frame(&mut tree, &mut layout, &mut text_sys);
        assert!(tree.overlay_root().is_none());
        let before = tree.structure_scan_visits.get();
        tree.mount_child(
            root,
            crate::overlay::Portal::new().child(crate::view::text("overlay")),
        );
        stub_frame(&mut tree, &mut layout, &mut text_sys);
        assert!(
            tree.structure_scan_visits.get() > before,
            "the portal mount recollects the subtrees"
        );
        let overlay_root = tree
            .overlay_root()
            .expect("the portal mounts an overlay root");
        assert_eq!(
            tree.node(overlay_root).unwrap().children().len(),
            1,
            "one portal layer hangs below the root"
        );
        // A resting frame keeps both cached lists.
        let before = tree.structure_scan_visits.get();
        stub_frame(&mut tree, &mut layout, &mut text_sys);
        assert_eq!(
            tree.structure_scan_visits.get(),
            before,
            "a resting frame collects no subtree, overlay root included"
        );
    }

    #[test]
    fn dirty_list_tracks_flag_writes() {
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().child(crate::view::text("a")));
        let child = tree.node(root).unwrap().children()[0];
        assert!(
            tree.dirty_nodes.contains(&child),
            "a fresh node starts dirty"
        );
        let mut layout = CountingLayout::default();
        let mut text_sys = MonoText::default();
        stub_frame(&mut tree, &mut layout, &mut text_sys);
        stub_frame(&mut tree, &mut layout, &mut text_sys);
        assert!(
            tree.dirty_nodes.is_empty(),
            "a settled tree holds no dirty nodes"
        );
        tree.mark_node_dirty(child, DirtyFlags::STYLE);
        assert!(
            tree.dirty_nodes.contains(&child),
            "marking a clean node enters the list"
        );
        tree.remove_dirty_flags(child, DirtyFlags::STYLE);
        assert!(
            !tree.dirty_nodes.contains(&child),
            "clearing the last flag leaves the list"
        );
        tree.set_paint_subtree_dirty(child, true);
        assert!(tree.dirty_nodes.contains(&child));
        tree.set_paint_subtree_dirty(child, false);
        assert!(!tree.dirty_nodes.contains(&child));
        tree.set_layout_style_dirty(child, true);
        assert!(tree.dirty_nodes.contains(&child));
        tree.set_layout_style_dirty(child, false);
        assert!(!tree.dirty_nodes.contains(&child));
    }

    /// Layout engine that only tracks which nodes are alive. Every node fills
    /// the available size.
    #[derive(Default)]
    struct CountingLayout {
        next: u64,
        nodes: FastMap<LayoutId, Vec<LayoutId>>,
        /// Places siblings twenty pixels apart for incremental equivalence tests.
        stack: bool,
    }

    impl LayoutEngine for CountingLayout {
        fn create_node(&mut self, _style: &ComputedStyle) -> LayoutId {
            self.next += 1;
            self.nodes.insert(LayoutId(self.next), Vec::new());
            LayoutId(self.next)
        }

        fn update_node(&mut self, _id: LayoutId, _style: &ComputedStyle) {}

        fn remove_node(&mut self, id: LayoutId) {
            assert!(self.nodes.remove(&id).is_some(), "removed {id:?} twice");
        }

        fn set_children(&mut self, parent: LayoutId, children: &[LayoutId]) {
            self.nodes.insert(parent, children.to_vec());
        }

        fn mark_dirty(&mut self, _id: LayoutId) {}

        fn mark_measured(&mut self, _id: LayoutId, _measured: bool) {}

        fn compute(
            &mut self,
            root: LayoutId,
            available: Size,
            _scale: f32,
            _measure: &mut dyn FnMut(MeasureInput) -> Size,
        ) -> LayoutOutput {
            let mut output = LayoutOutput::new(available);
            let mut stack = vec![(root, Point::ZERO)];
            while let Some((id, origin)) = stack.pop() {
                output.insert(
                    id,
                    NodeLayout::new(Rect::from_origin_size(origin, available)),
                );
                for (index, child) in self
                    .nodes
                    .get(&id)
                    .into_iter()
                    .flatten()
                    .copied()
                    .enumerate()
                {
                    let origin = if self.stack {
                        Point::new(0.0, index as f32 * 20.0)
                    } else {
                        Point::ZERO
                    };
                    stack.push((child, origin));
                }
            }
            output
        }
    }

    /// Text system without fonts.
    struct NoText;

    impl TextSystem for NoText {
        fn register_font(
            &mut self,
            _name: &str,
            _data: Vec<u8>,
        ) -> Result<crate::traits::FontId, crate::traits::TextError> {
            Err(crate::traits::TextError::Layout(String::new()))
        }

        fn layout(
            &mut self,
            _spans: &[TextSpan],
            _paragraph: &ParagraphStyle,
            _max_width: Option<f32>,
            _scale: f32,
        ) -> Result<Rc<dyn TextLayout>, crate::traits::TextError> {
            Err(crate::traits::TextError::Layout(String::new()))
        }

        fn rasterize_glyph(
            &mut self,
            _request: &crate::traits::GlyphRasterRequest<'_>,
        ) -> Option<crate::traits::GlyphBitmap> {
            None
        }

        fn create_editor(&mut self) -> Box<dyn crate::traits::TextEditor> {
            unreachable!("these tests have no editors")
        }
    }

    /// Frames `tree` at `width`; a new width changes every observed size, so
    /// size effects run inside this frame.
    fn frame_at(tree: &mut UiTree, layout: &mut CountingLayout, width: f32) {
        let mut text = NoText;
        let mut services = FrameServices::new(layout, &mut text);
        let _ = tree.frame(&mut services, Size::new(width, 100.0), 1.0, Instant::now());
    }

    /// Entries in every per-node and per-layout map of all roots.
    fn state_entries(tree: &UiTree) -> usize {
        tree.pipeline
            .roots
            .values()
            .map(|state| {
                state.layout_ids.len()
                    + state.layout_states.len()
                    + state.layout_nodes.len()
                    + state.text_layouts.len()
                    + state.rich_geometry.len()
                    + state.canvas.len()
                    + state.resize_notified.len()
                    + state.access_nodes.len()
                    + state.animations.len()
                    + state.highlights.len()
                    + state.pending_layout_removals.len()
                    + state.access_removed.len()
            })
            .sum::<usize>()
            + tree.pipeline.orphan_layout_removals.len()
            + tree.pipeline.orphan_access_removals.len()
    }

    /// A list of labelled rows that is mounted anew whenever `size` changes.
    fn rebuilt_on_resize(
        size: crate::reactive::Signal<Option<crate::reactive::Signal<Size>>>,
    ) -> impl View {
        div().child(move || {
            let _ = size.get().map(|size| size.get());
            div()
                .role(AccessRole::List)
                .child(vec![crate::view::text("a"), crate::view::text("b")])
        })
    }

    fn assert_stable_over_resizes(tree: &mut UiTree, layout: &mut CountingLayout) {
        for step in 0..4 {
            frame_at(tree, layout, 200.0 + step as f32);
        }
        let layouts = layout.nodes.len();
        let entries = state_entries(tree);
        for step in 0..100 {
            frame_at(tree, layout, 300.0 + step as f32);
        }
        assert_eq!(layout.nodes.len(), layouts, "layout nodes leaked");
        assert_eq!(state_entries(tree), entries, "root state leaked");
        for _ in 0..2 {
            frame_at(tree, layout, 399.0);
        }
        assert!(!tree.needs_frame(), "cleanup keeps requesting frames");
    }

    #[test]
    fn subtrees_replaced_during_a_frame_release_their_layout_state() {
        let mut tree = UiTree::new();
        let mut layout = CountingLayout::default();
        let size = crate::reactive::signal(None);
        let root = tree.mount_view(rebuilt_on_resize(size));
        size.set(Some(tree.handle().size_signal(root)));
        assert_stable_over_resizes(&mut tree, &mut layout);
    }

    #[test]
    fn overlay_content_replaced_during_a_frame_releases_its_layout_state() {
        let mut tree = UiTree::new();
        let mut layout = CountingLayout::default();
        // The main root drives the overlay content and the other way round, so
        // removals reach the root that is not being framed as well.
        let main_size = crate::reactive::signal(None);
        let overlay_size = crate::reactive::signal(None);
        let probe = crate::view::NodeRef::new();
        let root = tree.mount_view(
            div().child(rebuilt_on_resize(overlay_size)).child(
                crate::overlay::Portal::new().child(
                    div()
                        .node_ref(probe.clone())
                        .child(rebuilt_on_resize(main_size))
                        .child(rebuilt_on_resize(overlay_size)),
                ),
            ),
        );
        main_size.set(Some(tree.handle().size_signal(root)));
        let content = probe.id().expect("overlay content");
        overlay_size.set(Some(tree.handle().size_signal(content)));
        assert_stable_over_resizes(&mut tree, &mut layout);
    }

    #[test]
    fn removing_a_detached_subtree_cleans_the_root_that_laid_it_out() {
        let mut tree = UiTree::new();
        let mut layout = CountingLayout::default();
        let root = tree.mount_view(div().child(div().child(div())));
        frame_at(&mut tree, &mut layout, 200.0);
        let child = tree.node(root).expect("root").children()[0];
        // No frame visits the new parent, so the layout nodes of the moved
        // subtree still belong to the old root.
        let mut cx = crate::tree::BuildCx::new(&mut tree);
        let detached = cx.create_node(NodeKind::Fragment);
        cx.append_child(detached, child);
        frame_at(&mut tree, &mut layout, 200.0);
        assert!(!tree.needs_frame());

        tree.remove_subtree(child);
        assert!(tree.needs_frame(), "the cleanup needs a frame");
        frame_at(&mut tree, &mut layout, 200.0);
        assert!(!tree.needs_frame(), "one frame is enough");
        assert_eq!(layout.nodes.len(), 1);
        assert_eq!(tree.pipeline.roots[&root].layout_nodes.len(), 1);
    }

    #[test]
    fn a_root_removed_while_it_is_framed_becomes_orphaned() {
        let mut tree = UiTree::new();
        let mut layout = CountingLayout::default();
        let root = tree.mount_view(div().child(div()));
        frame_at(&mut tree, &mut layout, 200.0);
        // The frame holds the state outside the map while it runs.
        let state = tree.pipeline.begin_root(root);
        tree.remove_subtree(root);
        tree.pipeline.finish_root(root, state, false);
        assert!(tree.pipeline.roots.is_empty());
        frame_at(&mut tree, &mut layout, 200.0);
        assert!(layout.nodes.is_empty());
        assert_eq!(state_entries(&tree), 0);
    }

    /// One line with ten pixels per byte, shared per text like the real cache.
    struct MonoLayout {
        text: String,
        ranges: Vec<std::ops::Range<usize>>,
    }

    impl TextLayout for MonoLayout {
        fn size(&self) -> Size {
            Size::new(self.text.len() as f32 * 10.0, 20.0)
        }

        fn glyph_runs(&self) -> Vec<GlyphRun> {
            Vec::new()
        }

        fn hit_test(&self, _point: Point) -> Option<crate::traits::TextHit> {
            None
        }

        fn caret_rect(
            &self,
            _byte_index: usize,
            _affinity: crate::traits::Affinity,
        ) -> Option<Rect> {
            None
        }

        fn selection_rects(&self, range: std::ops::Range<usize>) -> Vec<Rect> {
            vec![Rect::new(
                range.start as f32 * 10.0,
                0.0,
                range.len() as f32 * 10.0,
                20.0,
            )]
        }

        fn lines(&self) -> &[crate::traits::LineMetrics] {
            &[]
        }

        fn span_ranges(&self) -> &[std::ops::Range<usize>] {
            &self.ranges
        }
    }

    #[derive(Default)]
    struct MonoText {
        layouts: Vec<Rc<MonoLayout>>,
        calls: usize,
    }

    impl TextSystem for MonoText {
        fn register_font(
            &mut self,
            _name: &str,
            _data: Vec<u8>,
        ) -> Result<crate::traits::FontId, crate::traits::TextError> {
            Err(crate::traits::TextError::Layout(String::new()))
        }

        fn layout(
            &mut self,
            spans: &[TextSpan],
            _paragraph: &ParagraphStyle,
            _max_width: Option<f32>,
            _scale: f32,
        ) -> Result<Rc<dyn TextLayout>, crate::traits::TextError> {
            self.calls += 1;
            let mut text = String::new();
            let mut ranges = Vec::new();
            for span in spans {
                let start = text.len();
                text.push_str(&span.text);
                ranges.push(start..text.len());
            }
            if let Some(layout) = self
                .layouts
                .iter()
                .find(|layout| layout.text == text && layout.ranges == ranges)
            {
                let layout: Rc<dyn TextLayout> = layout.clone();
                return Ok(layout);
            }
            let layout = Rc::new(MonoLayout { text, ranges });
            self.layouts.push(Rc::clone(&layout));
            Ok(layout)
        }

        fn rasterize_glyph(
            &mut self,
            _request: &crate::traits::GlyphRasterRequest<'_>,
        ) -> Option<crate::traits::GlyphBitmap> {
            None
        }

        fn create_editor(&mut self) -> Box<dyn crate::traits::TextEditor> {
            unreachable!("these tests have no editors")
        }
    }

    #[test]
    fn inline_geometry_is_computed_once_per_layout() {
        let content = crate::reactive::signal(String::from("ab"));
        let run = crate::NodeRef::new();
        let mut tree = UiTree::new();
        let rich = tree.mount_view(
            crate::view::rich_text()
                .child(crate::view::text(move || content.get()))
                .child(div().node_ref(run.clone()).child(crate::view::text("cd"))),
        );
        let mut layout = CountingLayout::default();
        let mut text = MonoText::default();
        let mut frame = |tree: &mut UiTree| {
            let before = RICH_GEOMETRY_COMPUTATIONS.with(std::cell::Cell::get);
            tree.mark_node_dirty(rich, DirtyFlags::LAYOUT);
            let mut services = FrameServices::new(&mut layout, &mut text);
            let _ = tree.frame(&mut services, Size::new(200.0, 100.0), 1.0, Instant::now());
            RICH_GEOMETRY_COMPUTATIONS.with(std::cell::Cell::get) - before
        };
        let run = {
            assert!(frame(&mut tree) >= 1, "the first layout computes");
            run.id().unwrap()
        };
        let expected = Rect::new(20.0, 0.0, 20.0, 20.0);
        assert_eq!(tree.node(run).unwrap().bounds, expected);

        assert_eq!(frame(&mut tree), 0, "nothing changed");

        // Bounds that something else moved are put back without computing.
        tree.node_mut(run).unwrap().bounds.origin.x += 7.0;
        assert_eq!(frame(&mut tree), 0);
        assert_eq!(tree.node(run).unwrap().bounds, expected);

        content.set(String::from("abc"));
        assert_eq!(frame(&mut tree), 1, "a new text computes once");
        assert_eq!(tree.node(run).unwrap().bounds.origin.x, 30.0);
    }

    #[test]
    fn suppressed_rich_text_nodes_do_not_stale_their_ancestors() {
        let content = crate::reactive::signal(String::from("wrapped link words"));
        let link_ref = crate::NodeRef::new();
        let mut tree = UiTree::new();
        let root = tree.mount_view(
            crate::view::rich_text()
                .child(crate::view::text("Read "))
                .child(
                    div()
                        .role(crate::access::AccessRole::Link)
                        .node_ref(link_ref.clone())
                        .child(crate::view::text(move || content.get())),
                ),
        );
        let mut layout = CountingLayout::default();
        let mut text = MonoText::default();
        let mut frame = |tree: &mut UiTree| {
            let before = ACCESS_NODE_BUILDS.with(std::cell::Cell::get);
            let mut services = FrameServices::new(&mut layout, &mut text);
            let output = tree.frame(&mut services, Size::new(400.0, 200.0), 1.0, Instant::now());
            (
                output,
                ACCESS_NODE_BUILDS.with(std::cell::Cell::get) - before,
            )
        };
        let (first, _) = frame(&mut tree);
        // The link publishes with its combined text; the text leaf inside it
        // is suppressed and never published.
        let link = link_ref.id().expect("link bound");
        let published: FastSet<NodeId> = first.a11y.nodes.iter().map(|node| node.id).collect();
        assert!(published.contains(&link), "the link is published");
        let link_text = tree.node(link).unwrap().children()[0];
        assert!(
            !published.contains(&link_text),
            "the text leaf inside the link is suppressed"
        );
        // A working frame that changes nothing about accessibility must not
        // rebuild the ancestors of the suppressed leaf.
        tree.mark_node_dirty(root, DirtyFlags::PAINT);
        let (second, builds) = frame(&mut tree);
        assert_eq!(
            builds, 0,
            "a suppressed node does not stale its ancestors in a working frame"
        );
        assert!(second.a11y.is_empty());
        // A text change inside the link still republishes the link's label.
        content.set(String::from("changed words"));
        let (third, builds) = frame(&mut tree);
        assert!(builds >= 1, "a text change rebuilds the link");
        let label = third
            .a11y
            .nodes
            .iter()
            .find(|node| node.id == link)
            .and_then(|node| node.label.clone());
        assert_eq!(label.as_deref(), Some("changed words"));
    }

    #[test]
    fn span_lookup_equals_a_scan_of_all_ranges() {
        fn scan(ranges: &[std::ops::Range<usize>], byte: usize) -> Option<usize> {
            ranges
                .iter()
                .position(|range| range.contains(&byte))
                .or_else(|| {
                    ranges
                        .iter()
                        .rposition(|range| range.end == byte && !range.is_empty())
                })
        }
        // Empty spans keep `0..0`, and collapsed text can leave gaps.
        let ranges = [0..0, 0..3, 3..4, 0..0, 6..9, 9..9, 9..12];
        let lookup = SpanLookup::new(&ranges);
        for byte in 0..15 {
            assert_eq!(lookup.find(byte), scan(&ranges, byte), "byte {byte}");
        }
        assert_eq!(SpanLookup::new(&[]).find(0), None);
    }

    /// Shaped run with the color of the first shape for a given text, like
    /// the real layout cache whose keys ignore color.
    struct ColorLayout {
        text: String,
        color: Rgba,
    }

    impl TextLayout for ColorLayout {
        fn size(&self) -> Size {
            Size::new(self.text.len() as f32 * 10.0, 20.0)
        }

        fn glyph_runs(&self) -> Vec<GlyphRun> {
            vec![GlyphRun {
                font: crate::traits::FontId(0),
                font_size: 16.0,
                color: self.color,
                glyphs: vec![crate::scene::PositionedGlyph {
                    glyph_id: 1,
                    x: 0.0,
                    y: 0.0,
                    advance: 10.0,
                    cluster: 0,
                }]
                .into(),
            }]
        }

        fn hit_test(&self, _point: Point) -> Option<crate::traits::TextHit> {
            None
        }

        fn caret_rect(
            &self,
            _byte_index: usize,
            _affinity: crate::traits::Affinity,
        ) -> Option<Rect> {
            None
        }

        fn selection_rects(&self, _range: std::ops::Range<usize>) -> Vec<Rect> {
            Vec::new()
        }

        fn lines(&self) -> &[crate::traits::LineMetrics] {
            &[]
        }
    }

    /// Text system whose layout cache keys on the text only, ignoring color.
    #[derive(Default)]
    struct ColorCacheText {
        layouts: Vec<Rc<ColorLayout>>,
    }

    impl TextSystem for ColorCacheText {
        fn register_font(
            &mut self,
            _name: &str,
            _data: Vec<u8>,
        ) -> Result<crate::traits::FontId, crate::traits::TextError> {
            Err(crate::traits::TextError::Layout(String::new()))
        }

        fn layout(
            &mut self,
            spans: &[TextSpan],
            _paragraph: &ParagraphStyle,
            _max_width: Option<f32>,
            _scale: f32,
        ) -> Result<Rc<dyn TextLayout>, crate::traits::TextError> {
            let text = spans[0].text.clone();
            if let Some(layout) = self.layouts.iter().find(|layout| layout.text == text) {
                let layout: Rc<dyn TextLayout> = layout.clone();
                return Ok(layout);
            }
            let layout = Rc::new(ColorLayout {
                text,
                color: spans[0].style.color,
            });
            self.layouts.push(Rc::clone(&layout));
            Ok(layout)
        }

        fn rasterize_glyph(
            &mut self,
            _request: &crate::traits::GlyphRasterRequest<'_>,
        ) -> Option<crate::traits::GlyphBitmap> {
            None
        }

        fn create_editor(&mut self) -> Box<dyn crate::traits::TextEditor> {
            unreachable!("these tests have no editors")
        }
    }

    #[test]
    fn canvas_text_paints_the_command_color() {
        let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
        let blue = Rgba::new(0.0, 0.0, 1.0, 1.0);
        let command = |color: Rgba| {
            CanvasCommand::Text(crate::canvas::CanvasText {
                text: String::from("hi"),
                origin: Point::new(4.0, 12.0),
                style: TextStyle::new(16.0, color),
            })
        };
        let run_color = |items: &[SceneItem]| {
            items
                .iter()
                .find_map(|item| match item {
                    SceneItem::GlyphRun(run) => Some(run.color),
                    _ => None,
                })
                .expect("glyph run")
        };
        let mut text = ColorCacheText::default();
        // The second command differs only in color, so the color-ignoring
        // cache returns the first shape; the items must still paint blue.
        let first = build_canvas_items(&[command(red)], &mut text, 1.0);
        let second = build_canvas_items(&[command(blue)], &mut text, 1.0);
        assert_eq!(run_color(&first), red);
        assert_eq!(
            run_color(&second),
            blue,
            "canvas text kept the color of the first shape"
        );
    }

    /// Editor that records how the pipeline measures it.
    struct MeasureEditor {
        log: Rc<std::cell::RefCell<MeasureLog>>,
        style: TextStyle,
    }

    #[derive(Default)]
    struct MeasureLog {
        measured_widths: Vec<Option<f32>>,
        set_width_calls: usize,
        layout_calls: usize,
    }

    impl crate::traits::TextEditor for MeasureEditor {
        fn text(&self) -> &str {
            ""
        }

        fn set_text(&mut self, _text: &str) {}

        fn selection(&self) -> TextSelection {
            TextSelection::default()
        }

        fn set_selection(&mut self, _selection: TextSelection) {}

        fn move_cursor(&mut self, _movement: crate::traits::CursorMovement, _extend: bool) {}

        fn insert_text(&mut self, _text: &str) {}

        fn delete_backward(&mut self, _granularity: crate::traits::DeleteGranularity) {}

        fn delete_forward(&mut self, _granularity: crate::traits::DeleteGranularity) {}

        fn set_preedit(&mut self, _preedit: Option<crate::traits::Preedit>) {}

        fn preedit(&self) -> Option<&crate::traits::Preedit> {
            None
        }

        fn undo(&mut self) {}

        fn redo(&mut self) {}

        fn select_all(&mut self) {}

        fn set_style(&mut self, style: TextStyle) {
            self.style = style;
        }

        fn style(&self) -> &TextStyle {
            &self.style
        }

        fn set_width(&mut self, _width: Option<f32>) {
            self.log.borrow_mut().set_width_calls += 1;
        }

        fn width(&self) -> Option<f32> {
            None
        }

        fn layout(&self) -> Option<Rc<dyn TextLayout>> {
            self.log.borrow_mut().layout_calls += 1;
            None
        }

        fn selected_text(&self) -> String {
            String::new()
        }

        fn select_at(&mut self, _point: Point, _mode: crate::traits::SelectionMode) {}

        fn measure(&self, width: Option<f32>) -> Option<Size> {
            self.log.borrow_mut().measured_widths.push(width);
            Some(Size::new(42.0, 20.0))
        }
    }

    #[test]
    fn measure_editor_prefers_non_mutating_measurement() {
        let log = Rc::new(std::cell::RefCell::new(MeasureLog::default()));
        let handle: EditorHandle = Rc::new(std::cell::RefCell::new(Box::new(MeasureEditor {
            log: Rc::clone(&log),
            style: TextStyle::new(16.0, Rgba::BLACK),
        })));
        let mut tree = UiTree::new();
        let id = tree.create_node(NodeKind::Element {
            tag: Cow::Borrowed("div"),
        });
        tree.node_mut(id).unwrap().role = Some(AccessRole::TextInput);
        tree.set_editor(id, Some(Rc::clone(&handle)));
        let node = tree.node(id).unwrap();
        let size = measure_editor(&handle, node, AvailableSpace::MinContent);
        assert_eq!(size, Size::new(42.0, 20.0));
        let log = log.borrow();
        assert_eq!(log.measured_widths, vec![Some(0.0)]);
        assert_eq!(
            log.set_width_calls, 0,
            "measuring moved the live editor's width"
        );
        assert_eq!(log.layout_calls, 0, "measuring shaped the live editor");
    }

    #[test]
    fn static_text_skips_key_rebuilds_but_relayouts_on_change() {
        let mut tree = UiTree::new();
        let id = tree.create_node(NodeKind::Text {
            content: Prop::value(String::from("hello")),
        });
        let mut state = RootState::default();
        state.layout_nodes.insert(LayoutId(1), id);
        let mut boxes = FastMap::default();
        boxes.insert(
            LayoutId(1),
            AbsoluteLayout {
                rect: Rect::new(0.0, 0.0, 100.0, 20.0),
                content_size: Size::new(100.0, 20.0),
                padding: Insets::ZERO,
                border: Insets::ZERO,
            },
        );
        let mut text = MonoText::default();
        let mut refresh = |tree: &mut UiTree,
                           state: &mut RootState,
                           boxes: &FastMap<LayoutId, AbsoluteLayout>,
                           scale: f32| {
            let before = TEXT_KEY_BUILDS.with(std::cell::Cell::get);
            refresh_text_layouts(
                tree,
                state,
                &mut text,
                boxes,
                scale,
                TextRefreshScope {
                    skip: &FastSet::default(),
                    candidates: &FastSet::default(),
                    full: true,
                },
            );
            TEXT_KEY_BUILDS.with(std::cell::Cell::get) - before
        };
        assert_eq!(
            refresh(&mut tree, &mut state, &boxes, 1.0),
            1,
            "the first refresh builds the key"
        );
        assert_eq!(
            refresh(&mut tree, &mut state, &boxes, 1.0),
            0,
            "unchanged static text skips the content clone and key rebuild"
        );
        // A style change must rebuild the key and re-shape.
        Rc::make_mut(&mut tree.node_mut(id).unwrap().computed_style).font_size = 20.0;
        assert_eq!(
            refresh(&mut tree, &mut state, &boxes, 1.0),
            1,
            "a style change rebuilds the key"
        );
        // A width change must rebuild the key and re-shape.
        boxes.get_mut(&LayoutId(1)).unwrap().rect = Rect::new(0.0, 0.0, 50.0, 20.0);
        assert_eq!(
            refresh(&mut tree, &mut state, &boxes, 1.0),
            1,
            "a width change rebuilds the key"
        );
        // A scale change must rebuild the key and re-shape.
        assert_eq!(
            refresh(&mut tree, &mut state, &boxes, 2.0),
            1,
            "a scale change rebuilds the key"
        );
        assert_eq!(
            refresh(&mut tree, &mut state, &boxes, 2.0),
            0,
            "unchanged static text skips the key rebuild again"
        );
    }

    #[test]
    fn measure_node_reuses_sized_layouts_within_one_pass() {
        let mut tree = UiTree::new();
        let id = tree.create_node(NodeKind::Text {
            content: Prop::value(String::from("hello")),
        });
        let mut layout_nodes = FastMap::default();
        layout_nodes.insert(LayoutId(1), id);
        let mut text_layouts = FastMap::default();
        let mut touched = FastSet::default();
        let mut text = MonoText::default();
        macro_rules! measure {
            ($available_width:expr) => {
                measure_node(
                    &tree,
                    &layout_nodes,
                    &mut text_layouts,
                    &mut touched,
                    &mut text,
                    MeasureInput {
                        node: LayoutId(1),
                        available_width: $available_width,
                        available_height: AvailableSpace::MaxContent,
                    },
                    1.0,
                )
            };
        }

        measure!(AvailableSpace::Definite(100.0));
        measure!(AvailableSpace::MinContent);
        measure!(AvailableSpace::Definite(100.0));
        measure!(AvailableSpace::MinContent);
        measure!(AvailableSpace::MaxContent);
        measure!(AvailableSpace::MaxContent);

        assert_eq!(
            text.calls, 3,
            "each distinct sizing key shapes once; alternating keys must not evict earlier results"
        );

        touched.clear();
        measure!(AvailableSpace::Definite(100.0));
        measure!(AvailableSpace::MinContent);
        measure!(AvailableSpace::MaxContent);
        assert_eq!(text.calls, 3);
        assert!(
            touched.is_empty(),
            "pure cache hits must not schedule frame-end trimming"
        );
    }

    #[test]
    fn text_variant_trim_preserves_overflow_modes_but_drops_old_paragraphs() {
        let style = TextStyle::new(16.0, Rgba::BLACK);
        let key = |paragraph: ParagraphStyle, max_width| {
            text_layout_key("hello", &style, &paragraph, max_width, 1.0)
        };
        let final_paragraph = ParagraphStyle {
            text_overflow: TextOverflow::Ellipsis,
            ..ParagraphStyle::default()
        };
        let final_key = key(final_paragraph.clone(), Some(100.0));
        let mut cached = CachedText::new(final_key.clone(), Size::ZERO, None, Vec::new());
        let min_key = key(
            ParagraphStyle {
                text_overflow: TextOverflow::Clip,
                ..final_paragraph
            },
            Some(0.0),
        );
        assert!(
            cached.same_content(&min_key),
            "min-content Clip and final ellipsis share one cache generation"
        );
        cached.insert_variant(min_key.clone(), Size::ZERO, None);
        assert!(cached.activate(&final_key));
        cached.trim();
        assert!(cached.find(&min_key).is_some());

        for index in 0..16 {
            let next = key(
                ParagraphStyle {
                    line_height: LineHeight::Px(index as f32),
                    ..ParagraphStyle::default()
                },
                None,
            );
            cached.insert_variant(next.clone(), Size::ZERO, None);
            assert!(cached.activate(&next));
            cached.trim();
            assert_eq!(
                cached.variants.len(),
                1,
                "a new paragraph generation must not accumulate intrinsic variants"
            );
        }
    }

    /// Node lookups for fragment bounds and scroll extents, per row, in the
    /// frame that mounts `rows` rows of nested fragments below `depth` wrappers
    /// into a settled tree.
    fn mount_lookups_per_row(rows: usize, depth: usize) -> u64 {
        use crate::view::{AnyView, Children, Fragment};

        let mut tree = UiTree::new();
        let root = tree.mount_view(div());
        let mut layout = CountingLayout {
            stack: true,
            ..CountingLayout::default()
        };
        let mut text = MonoText::default();
        let size = Size::new(320.0, 240.0);
        let start = Instant::now();
        equivalence_frame(&mut tree, &mut layout, &mut text, size, 1.0, start);

        let mut content = div();
        for _ in 0..rows {
            content = content.child(Fragment::new(
                Children::new().child(div().child(Fragment::new(Children::new().child(div())))),
            ));
        }
        let mut content = AnyView::new(content);
        for _ in 0..depth {
            content = AnyView::new(div().child(content));
        }
        tree.mount_child(root, content);
        let before = DERIVED_BOX_LOOKUPS.with(std::cell::Cell::get);
        let now = start + std::time::Duration::from_millis(16);
        equivalence_frame(&mut tree, &mut layout, &mut text, size, 1.0, now);
        (DERIVED_BOX_LOOKUPS.with(std::cell::Cell::get) - before) / rows as u64
    }

    #[test]
    fn mounting_fragments_derives_boxes_without_walking_to_the_root() {
        let base = mount_lookups_per_row(200, 4);
        for (rows, depth) in [(2_000, 4), (2_000, 40)] {
            let lookups = mount_lookups_per_row(rows, depth);
            assert!(
                lookups <= base + base / 5,
                "{lookups} node lookups per row for {rows} rows at depth {depth}, {base} for 200 rows at depth 4"
            );
        }
    }

    fn equivalence_class(source: &str) -> rui_style::Class {
        rui_style::parse_class(source, &rui_style::Theme::default()).expect("valid test class")
    }

    fn equivalence_row(index: usize) -> impl View {
        div()
            .class(equivalence_class(
                "flex items-start gap-2 border-b border-zinc-200 p-1",
            ))
            .child(
                crate::view::text(format!("marker-{index}"))
                    .class(equivalence_class("w-4 shrink-0")),
            )
            .child(
                crate::view::rich_text()
                    .class(equivalence_class("flex-1 min-w-0 text-sm text-zinc-900"))
                    .child(crate::view::text(format!(
                        "row-{index} has rich text that changes during the seeded equivalence run."
                    )))
                    .child(
                        div()
                            .class(equivalence_class("underline"))
                            .child(crate::view::text(format!("inline-{index}"))),
                    ),
            )
    }

    fn equivalence_view() -> impl View {
        let mut root = div().class(equivalence_class("flex h-40 w-80 flex-col overflow-y-auto"));
        for index in 0..12 {
            let row = equivalence_row(index);
            if index % 4 == 0 {
                root = root.child(crate::view::Fragment::new(
                    crate::view::Children::new().child(crate::view::Fragment::new(
                        crate::view::Children::new().child(row),
                    )),
                ));
            } else {
                root = root.child(row);
            }
        }
        root
    }

    fn equivalence_random(state: &mut u64) -> u64 {
        *state = (*state)
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        *state
    }

    fn equivalence_pick(ids: &[NodeId], random: &mut u64) -> Option<NodeId> {
        if ids.is_empty() {
            None
        } else {
            Some(ids[(equivalence_random(random) as usize) % ids.len()])
        }
    }

    /// Applies one deterministic mutation and returns the next random state.
    fn equivalence_mutate(tree: &mut UiTree, root: NodeId, seed: u64, step: usize) -> u64 {
        let mut random = seed;
        let ids = collect_subtree_ids_uncached(tree, root);
        match equivalence_random(&mut random) % 8 {
            0 | 1 => {
                let parents: Vec<NodeId> = ids
                    .iter()
                    .copied()
                    .filter(|id| {
                        // A row holds rich text, which must not nest.
                        !inside_rich_text(tree, *id)
                            && tree.node(*id).is_some_and(|node| {
                                matches!(&node.kind, NodeKind::Element { .. } | NodeKind::Fragment)
                            })
                    })
                    .collect();
                if let Some(parent) = equivalence_pick(&parents, &mut random) {
                    let serial = equivalence_random(&mut random) as usize;
                    let mounted = tree.mount_child(parent, equivalence_row(serial));
                    let mut children = tree.node(parent).unwrap().children().to_vec();
                    children.retain(|id| *id != mounted);
                    let index = (equivalence_random(&mut random) as usize) % (children.len() + 1);
                    children.insert(index, mounted);
                    tree.replace_children(parent, &children);
                }
            }
            2 => {
                let candidates: Vec<NodeId> =
                    ids.iter().copied().filter(|id| *id != root).collect();
                if let Some(id) = equivalence_pick(&candidates, &mut random) {
                    tree.remove_subtrees(&[id]);
                }
            }
            3 => {
                let parents: Vec<NodeId> = ids
                    .iter()
                    .copied()
                    .filter(|id| tree.node(*id).is_some_and(|node| node.children().len() > 1))
                    .collect();
                if let Some(parent) = equivalence_pick(&parents, &mut random) {
                    let mut children = tree.node(parent).unwrap().children().to_vec();
                    children.reverse();
                    tree.replace_children(parent, &children);
                }
            }
            4 => {
                const CLASSES: &[&str] = &[
                    "p-2",
                    "p-4",
                    "opacity-50",
                    "opacity-100",
                    "bg-zinc-100",
                    "text-sm",
                    "text-lg",
                    "hidden",
                    "flex",
                    "transition-opacity duration-150",
                    "animate-spin",
                    "sticky top-0",
                ];
                if let Some(id) = equivalence_pick(&ids, &mut random) {
                    let source =
                        CLASSES[(equivalence_random(&mut random) as usize) % CLASSES.len()];
                    if let Some(node) = tree.node_mut(id) {
                        node.classes = vec![crate::tree::ClassBinding::always(Prop::value(
                            equivalence_class(source),
                        ))];
                    }
                    tree.mark_node_dirty(id, DirtyFlags::STYLE);
                }
            }
            5 => {
                let texts: Vec<NodeId> = ids
                    .iter()
                    .copied()
                    .filter(|id| {
                        tree.node(*id)
                            .is_some_and(|node| matches!(node.kind, NodeKind::Text { .. }))
                    })
                    .collect();
                if let Some(id) = equivalence_pick(&texts, &mut random) {
                    let serial = equivalence_random(&mut random) as usize;
                    if let Some(node) = tree.node_mut(id)
                        && let NodeKind::Text { content } = &mut node.kind
                    {
                        *content = Prop::value(format!("changed-{step}-{serial} with new text"));
                    }
                    tree.mark_node_dirty(
                        id,
                        DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS,
                    );
                }
            }
            6 => {
                let offset = (equivalence_random(&mut random) % 120) as f32;
                tree.set_scroll_offset(root, Point::new(0.0, offset));
            }
            _ => {
                let candidates: Vec<NodeId> =
                    ids.iter().copied().filter(|id| *id != root).collect();
                if let Some(id) = equivalence_pick(&candidates, &mut random) {
                    let hidden = equivalence_random(&mut random) % 2 == 0;
                    tree.set_subtree_keep_alive_hidden(id, hidden);
                }
            }
        }
        random
    }

    fn equivalence_frame(
        tree: &mut UiTree,
        layout: &mut CountingLayout,
        text: &mut MonoText,
        size: Size,
        scale: f32,
        now: Instant,
    ) -> FrameOutput {
        let mut services = FrameServices::new(layout, text);
        tree.frame(&mut services, size, scale, now)
    }

    fn assert_equivalent_frame(
        incremental: &UiTree,
        full: &UiTree,
        root: NodeId,
        incremental_output: &FrameOutput,
        full_output: &FrameOutput,
        step: usize,
    ) {
        assert_eq!(
            incremental_output.changed, full_output.changed,
            "changed flag diverged at step {step}"
        );
        assert_eq!(
            incremental_output.scene, full_output.scene,
            "scene diverged at step {step}"
        );
        assert_eq!(
            incremental_output.a11y, full_output.a11y,
            "accessibility update diverged at step {step}"
        );
        assert_eq!(
            incremental_output.next_wakeup, full_output.next_wakeup,
            "wakeup diverged at step {step}"
        );
        assert_eq!(incremental_output.cursor, full_output.cursor);
        assert_eq!(incremental_output.ime_area, full_output.ime_area);

        let incremental_ids = collect_subtree_ids_uncached(incremental, root);
        let full_ids = collect_subtree_ids_uncached(full, root);
        assert_eq!(
            incremental_ids, full_ids,
            "node ids diverged at step {step}"
        );
        let incremental_boxes = incremental.shared.borrow();
        let full_boxes = full.shared.borrow();
        for id in incremental_ids {
            let a = incremental.node(id).unwrap();
            let b = full.node(id).unwrap();
            assert_eq!(
                a.computed_style.as_ref(),
                b.computed_style.as_ref(),
                "computed style diverged for node {id:?} at step {step}"
            );
            assert_eq!(
                a.bounds, b.bounds,
                "bounds diverged for node {id:?} at step {step}"
            );
            assert_eq!(
                a.layout_content_size, b.layout_content_size,
                "content size diverged for node {id:?} at step {step}"
            );
            assert_eq!(
                a.scroll_content_size, b.scroll_content_size,
                "scroll extent diverged for node {id:?} at step {step}"
            );
            assert_eq!(
                a.scroll_offset, b.scroll_offset,
                "scroll offset diverged for node {id:?} at step {step}"
            );
            assert_eq!(
                a.repainted_last_frame, b.repainted_last_frame,
                "repaint bookkeeping diverged for node {id:?} at step {step}"
            );
            let a = incremental_boxes
                .boxes
                .get(&id)
                .expect("incremental published box");
            let b = full_boxes.boxes.get(&id).expect("full published box");
            assert_eq!(
                a.bounds, b.bounds,
                "published bounds diverged at step {step}"
            );
            assert_eq!(
                a.padding, b.padding,
                "published padding diverged at step {step}"
            );
            assert_eq!(
                a.content, b.content,
                "published content diverged at step {step}"
            );
            assert_eq!(a.order, b.order, "document order diverged at step {step}");
        }
    }

    /// Rows inside a fragment in a scroll container, so removing a row changes both derived boxes.
    fn fragment_list_view() -> impl View {
        let mut rows = crate::view::Children::new();
        for index in 0..6 {
            rows = rows.child(div().child(crate::view::text(format!("row-{index}"))));
        }
        div()
            .class(equivalence_class("flex h-10 w-80 flex-col overflow-y-auto"))
            .child(crate::view::Fragment::new(rows))
    }

    #[test]
    fn removing_rows_from_a_fragment_matches_a_forced_full_pass() {
        let mut incremental = UiTree::new();
        let mut full = UiTree::new();
        full.force_full_pipeline = true;
        let root = incremental.mount_view(fragment_list_view());
        assert_eq!(root, full.mount_view(fragment_list_view()));
        let fragment = incremental.node(root).unwrap().children()[0];
        let layout = || CountingLayout {
            stack: true,
            ..CountingLayout::default()
        };
        let (mut incremental_layout, mut full_layout) = (layout(), layout());
        let (mut incremental_text, mut full_text) = (MonoText::default(), MonoText::default());
        let size = Size::new(320.0, 240.0);
        let start = Instant::now();
        equivalence_frame(
            &mut incremental,
            &mut incremental_layout,
            &mut incremental_text,
            size,
            1.0,
            start,
        );
        equivalence_frame(
            &mut full,
            &mut full_layout,
            &mut full_text,
            size,
            1.0,
            start,
        );

        // A middle row, the last row, then every remaining one.
        for (step, index) in [2, 4, 0, 0, 0, 0].into_iter().enumerate() {
            let row = incremental.node(fragment).unwrap().children()[index];
            let before = (
                incremental.node(fragment).unwrap().bounds,
                incremental.node(root).unwrap().scroll_content_size,
            );
            incremental.remove_subtree(row);
            full.remove_subtree(row);
            let now = start + std::time::Duration::from_millis(16 * (step as u64 + 1));
            let incremental_output = equivalence_frame(
                &mut incremental,
                &mut incremental_layout,
                &mut incremental_text,
                size,
                1.0,
                now,
            );
            let full_output =
                equivalence_frame(&mut full, &mut full_layout, &mut full_text, size, 1.0, now);
            assert_equivalent_frame(
                &incremental,
                &full,
                root,
                &incremental_output,
                &full_output,
                step,
            );
            let after = (
                incremental.node(fragment).unwrap().bounds,
                incremental.node(root).unwrap().scroll_content_size,
            );
            assert_ne!(before.0, after.0, "fragment bounds at step {step}");
            assert!(
                after.1.height <= before.1.height,
                "scroll extent at step {step}"
            );
        }
        assert_eq!(incremental.node(fragment).unwrap().bounds, Rect::ZERO);
        assert!(
            incremental.layout_sync_visits() < full.layout_sync_visits(),
            "the removals took the incremental path"
        );
    }

    #[test]
    fn seeded_incremental_frames_match_forced_full_passes() {
        for seed in [
            0x4d59_5df4_d0f3_3173,
            0x9e37_79b9_7f4a_7c15,
            0x2545_f491_4f6c_dd1d,
            7,
        ] {
            assert_seeded_frames_match(seed);
        }
    }

    fn assert_seeded_frames_match(seed: u64) {
        let mut incremental = UiTree::new();
        let mut full = UiTree::new();
        full.force_full_pipeline = true;
        let incremental_root = incremental.mount_view(equivalence_view());
        let full_root = full.mount_view(equivalence_view());
        assert_eq!(incremental_root, full_root);
        let mut incremental_layout = CountingLayout {
            stack: true,
            ..CountingLayout::default()
        };
        let mut full_layout = CountingLayout {
            stack: true,
            ..CountingLayout::default()
        };
        let mut incremental_text = MonoText::default();
        let mut full_text = MonoText::default();
        let start = Instant::now();
        let size = Size::new(320.0, 240.0);
        let incremental_output = equivalence_frame(
            &mut incremental,
            &mut incremental_layout,
            &mut incremental_text,
            size,
            1.0,
            start,
        );
        let full_output = equivalence_frame(
            &mut full,
            &mut full_layout,
            &mut full_text,
            size,
            1.0,
            start,
        );
        assert_equivalent_frame(
            &incremental,
            &full,
            incremental_root,
            &incremental_output,
            &full_output,
            0,
        );

        let mut random = seed;
        for step in 1..64 {
            let next = equivalence_mutate(&mut incremental, incremental_root, random, step);
            let full_next = equivalence_mutate(&mut full, full_root, random, step);
            assert_eq!(next, full_next);
            random = next;
            let now = start + std::time::Duration::from_millis(step as u64 * 16);
            let size = if step % 16 == 0 {
                Size::new(300.0 + (step % 3) as f32 * 20.0, 240.0)
            } else {
                size
            };
            let scale = if step % 24 == 0 { 1.5 } else { 1.0 };
            let incremental_output = equivalence_frame(
                &mut incremental,
                &mut incremental_layout,
                &mut incremental_text,
                size,
                scale,
                now,
            );
            let full_output = equivalence_frame(
                &mut full,
                &mut full_layout,
                &mut full_text,
                size,
                scale,
                now,
            );
            assert_equivalent_frame(
                &incremental,
                &full,
                incremental_root,
                &incremental_output,
                &full_output,
                step,
            );
        }
    }
}
