//! GPU-free harness: drives `UiTree` with stub layout and text backends.
//!
//! The review proofs must run without a window or GPU, so these tests use the
//! same pattern as `rui-core/tests/core_tree.rs`: a stub `LayoutEngine` that
//! stacks children vertically with sizes from the computed style, and a stub
//! `TextSystem` for text-free views.

// Each integration test binary compiles this module on its own; not every
// binary uses every helper.
#![allow(dead_code)]

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rui_core::access::{AccessAction, AccessNode};
use rui_core::events::{
    InputEvent, Key, KeyEvent, KeyState, MouseButton, MouseButtons, NamedKey, PointerEvent,
    PointerPhase,
};
use rui_core::geom::{Point, Rect, Size};
use rui_core::scene::GlyphRun;
use rui_core::traits::{
    Affinity, AvailableSpace, FontId, GlyphBitmap, GlyphRasterRequest, LayoutEngine, LayoutId,
    LayoutOutput, LineMetrics, MeasureInput, NodeLayout, ParagraphStyle, TextDecorationLine,
    TextEditor, TextError, TextHit, TextLayout, TextSpan, TextSystem,
};
use rui_core::tree::UiTree;
use rui_core::view::View;
use rui_core::{FrameServices, NodeId};
use rui_style::ComputedStyle;

/// Vertical stacking layout: every node takes its width and height from the
/// computed style (falling back to the available width and zero height), and
/// children stack below each other at x = 0.
#[derive(Default)]
pub struct StubLayout {
    next: u64,
    nodes: HashMap<LayoutId, StubNode>,
    removed: u32,
}

struct StubNode {
    style: ComputedStyle,
    children: Vec<LayoutId>,
    measured: bool,
}

impl LayoutEngine for StubLayout {
    fn create_node(&mut self, style: &ComputedStyle) -> LayoutId {
        self.next += 1;
        let id = LayoutId(self.next);
        self.nodes.insert(
            id,
            StubNode {
                style: style.clone(),
                children: Vec::new(),
                measured: false,
            },
        );
        id
    }

    fn update_node(&mut self, id: LayoutId, style: &ComputedStyle) {
        if let Some(node) = self.nodes.get_mut(&id) {
            node.style = style.clone();
        }
    }

    fn remove_node(&mut self, id: LayoutId) {
        self.removed += 1;
        self.nodes.remove(&id);
    }

    fn set_children(&mut self, parent: LayoutId, children: &[LayoutId]) {
        if let Some(node) = self.nodes.get_mut(&parent) {
            node.children = children.to_vec();
        }
    }

    fn mark_dirty(&mut self, _id: LayoutId) {}

    fn mark_measured(&mut self, id: LayoutId, measured: bool) {
        if let Some(node) = self.nodes.get_mut(&id) {
            node.measured = measured;
        }
    }

    fn compute(
        &mut self,
        root: LayoutId,
        available: Size,
        _scale: f32,
        measure: &mut dyn FnMut(MeasureInput) -> Size,
    ) -> LayoutOutput {
        fn walk(
            layout: &StubLayout,
            id: LayoutId,
            origin: Point,
            available: Size,
            output: &mut LayoutOutput,
            measure: &mut dyn FnMut(MeasureInput) -> Size,
        ) -> Size {
            let Some(node) = layout.nodes.get(&id) else {
                return Size::ZERO;
            };
            let mut width = node
                .style
                .width
                .resolve(16.0, available.width)
                .unwrap_or(available.width);
            let mut height = node
                .style
                .height
                .resolve(16.0, available.height)
                .unwrap_or(0.0);
            if node.measured {
                let measured = measure(MeasureInput {
                    node: id,
                    available_width: AvailableSpace::Definite(width),
                    available_height: AvailableSpace::MaxContent,
                });
                width = measured.width;
                height = measured.height;
            }
            let size = Size::new(width, height);
            output
                .nodes
                .insert(id, NodeLayout::new(Rect::from_origin_size(origin, size)));
            let mut y = 0.0;
            for child in &node.children {
                let child_size = walk(layout, *child, Point::new(0.0, y), size, output, measure);
                y += child_size.height;
            }
            size
        }

        let mut output = LayoutOutput::new(available);
        let root_size = walk(self, root, Point::ZERO, available, &mut output, measure);
        output.root_size = root_size;
        output
    }
}

/// Zero-size text layout for text-free test views.
struct FakeTextLayout;

impl TextLayout for FakeTextLayout {
    fn size(&self) -> Size {
        Size::ZERO
    }

    fn glyph_runs(&self) -> Vec<GlyphRun> {
        Vec::new()
    }

    fn hit_test(&self, _point: Point) -> Option<TextHit> {
        None
    }

    fn caret_rect(&self, _byte_index: usize, _affinity: Affinity) -> Option<Rect> {
        None
    }

    fn selection_rects(&self, _range: std::ops::Range<usize>) -> Vec<Rect> {
        Vec::new()
    }

    fn lines(&self) -> &[LineMetrics] {
        &[]
    }

    fn decorations(&self) -> Vec<TextDecorationLine> {
        Vec::new()
    }
}

/// Text system that never shapes real text.
pub struct FakeText;

impl TextSystem for FakeText {
    fn register_font(&mut self, _name: &str, _data: Vec<u8>) -> Result<FontId, TextError> {
        Err(TextError::Unsupported(String::from("stub")))
    }

    fn layout(
        &mut self,
        _spans: &[TextSpan],
        _paragraph: &ParagraphStyle,
        _max_width: Option<f32>,
        _scale: f32,
    ) -> Result<Rc<dyn TextLayout>, TextError> {
        Ok(Rc::new(FakeTextLayout))
    }

    fn rasterize_glyph(&mut self, _request: &GlyphRasterRequest<'_>) -> Option<GlyphBitmap> {
        None
    }

    fn create_editor(&mut self) -> Box<dyn TextEditor> {
        unimplemented!("stub text system creates no editors")
    }
}

/// UiTree plus stub services and a cumulative accessibility tree.
pub struct TreeHarness {
    pub tree: UiTree,
    layout: StubLayout,
    text: FakeText,
    a11y: HashMap<NodeId, AccessNode>,
    now: Instant,
}

impl TreeHarness {
    /// Mounts `root` and runs the first frame.
    pub fn new(root: impl View) -> Self {
        let mut tree = UiTree::new();
        tree.mount_view(root);
        let mut harness = Self {
            tree,
            layout: StubLayout::default(),
            text: FakeText,
            a11y: HashMap::new(),
            now: Instant::now(),
        };
        harness.frame();
        harness
    }

    /// Runs one frame and merges the accessibility update into the collection.
    pub fn frame(&mut self) {
        self.frame_with(Size::new(640.0, 480.0));
    }

    /// Runs one frame at an explicit window size.
    pub fn frame_with(&mut self, size: Size) {
        let _ = self.frame_output_with(size);
    }

    /// Runs one frame and returns its output.
    pub fn frame_output(&mut self) -> rui_core::FrameOutput {
        self.frame_output_with(Size::new(640.0, 480.0))
    }

    /// Runs one frame at an explicit window size and returns its output.
    pub fn frame_output_with(&mut self, size: Size) -> rui_core::FrameOutput {
        self.now += Duration::from_millis(16);
        self.frame_at_now(size)
    }

    /// Runs one frame at the current virtual time without advancing it.
    pub fn frame_at_now(&mut self, size: Size) -> rui_core::FrameOutput {
        let mut services = FrameServices::new(&mut self.layout, &mut self.text);
        let output = self.tree.frame(&mut services, size, 1.0, self.now);
        for node in &output.a11y.nodes {
            self.a11y.insert(node.id, node.clone());
        }
        for id in &output.a11y.removed {
            self.a11y.remove(id);
        }
        output
    }

    /// Advances the virtual clock without framing.
    pub fn advance(&mut self, duration: Duration) {
        self.now += duration;
    }

    /// Returns the current virtual time.
    pub fn now(&self) -> Instant {
        self.now
    }

    /// Returns how many layout nodes the stub engine removed so far.
    pub fn removed_layouts(&self) -> u32 {
        self.layout.removed
    }

    /// Dispatches one key event and runs a frame.
    pub fn key_event(&mut self, key: Key, state: KeyState, repeat: bool) {
        let mut event = KeyEvent::new(key, state);
        event.repeat = repeat;
        self.tree.handle_event_at(InputEvent::Key(event), self.now);
        self.frame();
    }

    /// Presses and releases a named key without repeat.
    pub fn key(&mut self, key: NamedKey) {
        self.key_event(Key::Named(key), KeyState::Pressed, false);
        self.key_event(Key::Named(key), KeyState::Released, false);
    }

    /// Presses and releases a named key with modifiers.
    pub fn key_with(&mut self, key: NamedKey, modifiers: rui_core::events::Modifiers) {
        for state in [KeyState::Pressed, KeyState::Released] {
            let mut event = KeyEvent::new(Key::Named(key), state);
            event.modifiers = modifiers;
            self.tree.handle_event_at(InputEvent::Key(event), self.now);
        }
        self.frame();
    }

    /// Dispatches any input event and runs a frame.
    pub fn dispatch(&mut self, event: InputEvent) {
        self.tree.handle_event_at(event, self.now);
        self.frame();
    }

    /// Dispatches one pointer event and runs a frame.
    pub fn pointer(&mut self, phase: PointerPhase, point: Point, pressed: bool) {
        self.pointer_with_button(phase, point, MouseButton::Left, pressed);
    }

    /// Dispatches one pointer event with an explicit button and runs a frame.
    pub fn pointer_with_button(
        &mut self,
        phase: PointerPhase,
        point: Point,
        button: MouseButton,
        pressed: bool,
    ) {
        let mut event = PointerEvent::new(phase, point);
        event.button = Some(button);
        event.buttons = match button {
            MouseButton::Left => MouseButtons {
                left: pressed,
                ..MouseButtons::default()
            },
            MouseButton::Right => MouseButtons {
                right: pressed,
                ..MouseButtons::default()
            },
            MouseButton::Middle => MouseButtons {
                middle: pressed,
                ..MouseButtons::default()
            },
            _ => MouseButtons::default(),
        };
        self.tree
            .handle_event_at(InputEvent::Pointer(event), self.now);
        self.frame();
    }

    /// Presses and releases at the center of the node's bounds.
    pub fn click(&mut self, id: NodeId) {
        let center = self
            .tree
            .node(id)
            .map(|node| node.bounds().center())
            .unwrap_or(Point::ZERO);
        self.pointer(PointerPhase::Down, center, true);
        self.pointer(PointerPhase::Up, center, false);
    }

    /// Runs an accessibility action on a node and runs a frame.
    pub fn access_action(&mut self, id: NodeId, action: AccessAction) -> bool {
        let handled = self.tree.access_action(id, action);
        self.frame();
        handled
    }

    /// Removes a subtree and runs a frame.
    pub fn remove(&mut self, id: NodeId) {
        self.tree.remove_subtree(id);
        self.frame();
    }

    /// Removes the component scope node enclosing the node with the given test
    /// id, the way conditional rendering unmounts a component subtree, and runs
    /// a frame.
    pub fn remove_component(&mut self, test_id: &str) {
        let Some(mut id) = self.find(test_id) else {
            return;
        };
        loop {
            let Some(node) = self.tree.node(id) else {
                return;
            };
            if node.is_fragment() {
                break;
            }
            match node.parent() {
                Some(parent) => id = parent,
                None => return,
            }
        }
        self.remove(id);
    }

    /// Reads an evaluated attribute of a node.
    pub fn attr(&self, id: NodeId, name: &str) -> Option<String> {
        self.tree
            .node(id)?
            .attributes()
            .into_iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.to_string())
    }

    /// Finds a node id by test id, including nodes hidden from accessibility.
    pub fn find(&self, test_id: &str) -> Option<NodeId> {
        self.tree
            .nodes()
            .find(|node| node.test_id() == Some(test_id))
            .map(|node| node.id())
    }

    /// Returns the collected accessibility node for a test id.
    pub fn a11y(&self, test_id: &str) -> Option<&AccessNode> {
        self.a11y
            .values()
            .find(|node| node.test_id.as_deref() == Some(test_id))
    }

    /// Returns the currently focused node.
    pub fn focused(&self) -> Option<NodeId> {
        self.tree.focus().focused()
    }
}
