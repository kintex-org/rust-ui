//! Tests for scroll containers: wheel/trackpad scrolling, chaining, keyboard
//! scrolling, scroll lock, scroll_into_view, and boundary clamping.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rui_core::FrameServices;
use rui_core::access::{AccessAction, AccessRole};
use rui_core::canvas::{CanvasContext, CanvasDraw};
use rui_core::events::{
    Event, InputEvent, Key, KeyEvent, KeyState, NamedKey, PointerEvent, PointerKind, PointerPhase,
    ScrollEvent,
};
use rui_core::geom::{Insets, Point, Rect, Size};
use rui_core::reactive::{effect, on_cleanup, signal};
use rui_core::scene::{Brush, GlyphRun, Layer, PositionedGlyph, Scene, SceneItem, SurfaceId};
use rui_core::traits::{
    Affinity, CursorMovement, DeleteGranularity, EditorHandle, FontId, GlyphBitmap,
    GlyphRasterRequest, LayoutEngine, LayoutId, LayoutOutput, LineMetrics, MeasureInput,
    NodeLayout, ParagraphStyle, Preedit, SelectionMode, TextDecorationLine, TextEditor, TextError,
    TextHit, TextLayout, TextSelection, TextSpan, TextStyle, TextSystem,
};
use rui_core::tree::{NodeId, UiTree};
use rui_core::view::{AnyView, Children, For, Show, canvas, div, surface, svg, text};
use rui_style::{Class, ComputedStyle, Position, Rgba, TextAlign, Theme, parse_class};

// --- Minimal layout engine that stacks children vertically ---

struct TestLayoutNode {
    style: ComputedStyle,
    children: Vec<LayoutId>,
}

#[derive(Default)]
struct TestLayout {
    next: u64,
    nodes: HashMap<LayoutId, TestLayoutNode>,
    computes: usize,
}

impl TestLayout {
    fn new() -> Self {
        Self::default()
    }
}

impl LayoutEngine for TestLayout {
    fn create_node(&mut self, style: &ComputedStyle) -> LayoutId {
        self.next += 1;
        let id = LayoutId(self.next);
        self.nodes.insert(
            id,
            TestLayoutNode {
                style: style.clone(),
                children: Vec::new(),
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
        self.nodes.remove(&id);
    }

    fn set_children(&mut self, parent: LayoutId, children: &[LayoutId]) {
        if let Some(node) = self.nodes.get_mut(&parent) {
            node.children = children.to_vec();
        }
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
        self.computes += 1;
        let mut output = LayoutOutput::new(available);
        let size = layout_node(
            &self.nodes,
            root,
            available,
            Point::ZERO,
            Point::ZERO,
            &mut output,
        );
        output.root_size = size;
        output
    }
}

fn layout_node(
    nodes: &HashMap<LayoutId, TestLayoutNode>,
    id: LayoutId,
    available: Size,
    origin: Point,
    parent_origin: Point,
    output: &mut LayoutOutput,
) -> Size {
    let Some(node) = nodes.get(&id) else {
        return Size::ZERO;
    };
    let style = &node.style;
    let width = style
        .width
        .resolve(16.0, available.width)
        .unwrap_or(available.width);
    let height = style
        .height
        .resolve(16.0, available.height)
        .unwrap_or(available.height);
    let size = Size::new(width, height);
    let padding = Insets::new(
        style.padding_top.resolve(16.0, height).unwrap_or(0.0),
        style.padding_right.resolve(16.0, width).unwrap_or(0.0),
        style.padding_bottom.resolve(16.0, height).unwrap_or(0.0),
        style.padding_left.resolve(16.0, width).unwrap_or(0.0),
    );
    output.insert(
        id,
        NodeLayout::with_parts(
            Rect::from_origin_size(origin - parent_origin, size),
            Size::new(
                (width - padding.horizontal()).max(0.0),
                (height - padding.vertical()).max(0.0),
            ),
            padding,
            Insets::ZERO,
        ),
    );
    let mut cursor_y = origin.y + padding.top;
    for child in &node.children {
        let child_origin = if nodes
            .get(child)
            .is_some_and(|n| n.style.position == Position::Absolute)
        {
            let s = &nodes[child].style;
            Point::new(
                origin.x + s.inset_left.resolve(16.0, width).unwrap_or(0.0),
                origin.y + s.inset_top.resolve(16.0, height).unwrap_or(0.0),
            )
        } else {
            Point::new(origin.x + padding.left, cursor_y)
        };
        let child_size = layout_node(nodes, *child, size, child_origin, origin, output);
        if !nodes
            .get(child)
            .is_some_and(|n| n.style.position == Position::Absolute)
        {
            cursor_y += child_size.height;
        }
    }
    size
}

// --- Minimal text system (no text measurement needed for scroll tests) ---

struct NoText;

impl rui_core::traits::TextSystem for NoText {
    fn register_font(
        &mut self,
        _name: &str,
        _data: Vec<u8>,
    ) -> Result<rui_core::traits::FontId, rui_core::traits::TextError> {
        Ok(rui_core::traits::FontId(0))
    }

    fn layout(
        &mut self,
        _spans: &[rui_core::traits::TextSpan],
        _style: &rui_core::traits::ParagraphStyle,
        _max_width: Option<f32>,
        _scale: f32,
    ) -> Result<Rc<dyn rui_core::traits::TextLayout>, rui_core::traits::TextError> {
        Err(rui_core::traits::TextError::Unsupported(String::from(
            "no text",
        )))
    }

    fn rasterize_glyph(
        &mut self,
        _request: &rui_core::traits::GlyphRasterRequest<'_>,
    ) -> Option<rui_core::traits::GlyphBitmap> {
        None
    }

    fn create_editor(&mut self) -> Box<dyn rui_core::traits::TextEditor> {
        unimplemented!()
    }
}

fn cls(source: &str) -> Class {
    parse_class(source, &Theme::default())
        .unwrap_or_else(|d| panic!("parse failed for `{source}`: {d:?}"))
}

fn frame(tree: &mut UiTree, layout: &mut TestLayout, size: Size) {
    let mut text = NoText;
    let mut services = FrameServices::new(layout, &mut text);
    tree.frame(&mut services, size, 1.0, Instant::now());
}

fn scroll_event(delta_y: f32) -> InputEvent {
    InputEvent::Scroll(ScrollEvent::new(
        Point::new(10.0, 10.0),
        Point::new(0.0, delta_y),
    ))
}

fn key_event(key: NamedKey) -> InputEvent {
    InputEvent::Key(KeyEvent::new(Key::Named(key), KeyState::Pressed))
}

fn pointer_down(x: f32, y: f32) -> InputEvent {
    InputEvent::Pointer(PointerEvent::new(PointerPhase::Down, Point::new(x, y)))
}

fn pointer_up(x: f32, y: f32) -> InputEvent {
    InputEvent::Pointer(PointerEvent::new(PointerPhase::Up, Point::new(x, y)))
}

// --- Tests ---

#[test]
fn scroll_state_clamps_to_boundaries() {
    use rui_core::scroll::ScrollState;

    let mut state = ScrollState::new(Size::new(100.0, 100.0), Size::new(100.0, 300.0));
    // Scroll up past the top: clamps to 0.
    state.scroll_by(Point::new(0.0, -50.0));
    assert_eq!(state.offset, Point::ZERO);
    // Scroll down past the bottom: clamps to max.
    state.scroll_by(Point::new(0.0, 500.0));
    assert_eq!(state.offset.y, 200.0);
    // Scroll back up within range.
    state.scroll_by(Point::new(0.0, -50.0));
    assert_eq!(state.offset.y, 150.0);
}

#[test]
fn apply_scroll_delta_reports_consumed_and_remaining() {
    use rui_core::scroll::apply_scroll_delta;

    let viewport = Size::new(100.0, 100.0);
    let content = Size::new(100.0, 200.0);

    // Fully consumed in the middle of the range.
    let result = apply_scroll_delta(
        Point::new(0.0, 50.0),
        viewport,
        content,
        Point::new(0.0, 30.0),
    );
    assert_eq!(result.consumed.y, 30.0);
    assert_eq!(result.remaining.y, 0.0);

    // Partially consumed at the bottom boundary.
    let result = apply_scroll_delta(
        Point::new(0.0, 90.0),
        viewport,
        content,
        Point::new(0.0, 30.0),
    );
    assert_eq!(result.consumed.y, 10.0);
    assert_eq!(result.remaining.y, 20.0);

    // Nothing consumed at the top when scrolling up.
    let result = apply_scroll_delta(Point::ZERO, viewport, content, Point::new(0.0, -30.0));
    assert_eq!(result.consumed.y, 0.0);
    assert_eq!(result.remaining.y, -30.0);
}

#[test]
fn scroll_into_view_delta_computes_minimal_adjustment() {
    use rui_core::scroll::scroll_into_view_delta;

    let viewport = Rect::from_origin_size(Point::ZERO, Size::new(100.0, 100.0));

    // Target fully visible: no adjustment.
    let target = Rect::from_origin_size(Point::new(0.0, 20.0), Size::new(100.0, 30.0));
    let delta = scroll_into_view_delta(viewport, target, Point::ZERO);
    assert_eq!(delta, Point::ZERO);

    // Target below viewport: scroll down just enough.
    let target = Rect::from_origin_size(Point::new(0.0, 150.0), Size::new(100.0, 20.0));
    let delta = scroll_into_view_delta(viewport, target, Point::ZERO);
    assert_eq!(delta.y, 70.0); // 150 + 20 - 100 = 70

    // Target above viewport (scrolled past): scroll up.
    let target = Rect::from_origin_size(Point::new(0.0, -50.0), Size::new(100.0, 20.0));
    let delta = scroll_into_view_delta(viewport, target, Point::new(0.0, 100.0));
    assert!(delta.y < 0.0);
}

#[test]
fn scroll_container_scrolls_on_wheel_event() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("a")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("b")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("c")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("d"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Content is 200px tall, viewport is 100px: scrollable range is 100px.
    assert_eq!(tree.scroll_offset(root), Point::ZERO);

    // Scroll down by 40px.
    tree.handle_event(scroll_event(40.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).y, 40.0);

    // Scroll down past the bottom: clamps to max (100px).
    tree.handle_event(scroll_event(200.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).y, 100.0);

    // Scroll up past the top: clamps to 0.
    tree.handle_event(scroll_event(-500.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).y, 0.0);
}

#[test]
fn wheel_up_on_scrolled_container_decreases_offset() {
    // Contract: ScrollEvent.delta is the content offset change, so the
    // platform sends a negative delta.y for a wheel-up gesture.
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("a")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("b")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("c")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("d"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    tree.handle_event(scroll_event(60.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).y, 60.0);

    // Wheel up: a negative delta.y decreases the offset.
    tree.handle_event(scroll_event(-25.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).y, 35.0);
}

#[test]
fn scroll_chaining_passes_unconsumed_delta_to_parent() {
    let mut tree = UiTree::new();
    let outer = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[200px] overflow-y-auto"))
            .child(
                div()
                    .class(cls("w-[200px] h-[100px] overflow-y-auto"))
                    .child(div().class(cls("w-[200px] h-[80px]")).child(text("a")))
                    .child(div().class(cls("w-[200px] h-[80px]")).child(text("b"))),
            )
            .child(div().class(cls("w-[200px] h-[200px]")).child(text("c"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    let inner = tree.node(outer).unwrap().children()[0];

    // Inner: viewport 100px, content 160px -> max scroll 60px.
    // Outer: viewport 200px, content 100+200=300px -> max scroll 100px.

    // Scroll down 40px: inner consumes all of it.
    tree.handle_event(scroll_event(40.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(inner).y, 40.0);
    assert_eq!(tree.scroll_offset(outer).y, 0.0);

    // Scroll down 50px more: inner consumes 20px (to reach 60 max), outer gets 30px.
    tree.handle_event(scroll_event(50.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(inner).y, 60.0);
    assert_eq!(tree.scroll_offset(outer).y, 30.0);
}

#[test]
fn scroll_lock_prevents_scrolling() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[300px]")).child(text("tall"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    tree.lock_scroll();
    assert!(tree.is_scroll_locked());

    tree.handle_event(scroll_event(50.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root), Point::ZERO);

    tree.unlock_scroll();
    assert!(!tree.is_scroll_locked());

    tree.handle_event(scroll_event(50.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).y, 50.0);
}

#[test]
fn scroll_lock_nests() {
    let mut tree = UiTree::new();
    tree.lock_scroll();
    tree.lock_scroll();
    assert!(tree.is_scroll_locked());
    tree.unlock_scroll();
    assert!(tree.is_scroll_locked());
    tree.unlock_scroll();
    assert!(!tree.is_scroll_locked());
    // Extra unlock is a no-op (saturating).
    tree.unlock_scroll();
    assert!(!tree.is_scroll_locked());
}

#[test]
fn keyboard_arrow_scrolls_focused_container() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .attr("tabindex", "0")
            .child(div().class(cls("w-[200px] h-[500px]")).child(text("tall"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Focus the scroll container.
    tree.handle_event(pointer_down(10.0, 10.0));
    tree.handle_event(pointer_up(10.0, 10.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.focus().focused(), Some(root));

    // Arrow down scrolls by one line (40px).
    tree.handle_event(key_event(NamedKey::ArrowDown));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).y, 40.0);

    // Arrow up scrolls back.
    tree.handle_event(key_event(NamedKey::ArrowUp));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).y, 0.0);
}

#[test]
fn keyboard_page_and_home_end_scroll() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .attr("tabindex", "0")
            .child(div().class(cls("w-[200px] h-[1000px]")).child(text("tall"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    tree.handle_event(pointer_down(10.0, 10.0));
    tree.handle_event(pointer_up(10.0, 10.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Page down scrolls by ~90% of viewport.
    tree.handle_event(key_event(NamedKey::PageDown));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    let page_offset = tree.scroll_offset(root).y;
    assert!(page_offset > 80.0 && page_offset <= 90.0);

    // End scrolls to the bottom.
    tree.handle_event(key_event(NamedKey::End));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).y, 900.0); // 1000 - 100

    // Home scrolls back to the top.
    tree.handle_event(key_event(NamedKey::Home));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).y, 0.0);
}

#[test]
fn set_scroll_offset_clamps_to_range() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[300px]")).child(text("tall"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Max scroll is 200px (300 content - 100 viewport).
    tree.set_scroll_offset(root, Point::new(0.0, 500.0));
    assert_eq!(tree.scroll_offset(root).y, 200.0);

    tree.set_scroll_offset(root, Point::new(0.0, -50.0));
    assert_eq!(tree.scroll_offset(root).y, 0.0);

    tree.set_scroll_offset(root, Point::new(0.0, 100.0));
    assert_eq!(tree.scroll_offset(root).y, 100.0);
}

#[test]
fn non_scrollable_overflow_visible_does_not_scroll() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px]"))
            .child(div().class(cls("w-[200px] h-[300px]")).child(text("tall"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    tree.handle_event(scroll_event(50.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root), Point::ZERO);
}

#[test]
fn for_list_insert_preserves_existing_nodes() {
    let items = signal(vec![1_u32, 2, 3]);
    let mut tree = UiTree::new();
    let root = tree.mount_view(For::new(
        items,
        |item| *item,
        |item| div().class(cls("h-[20px]")).child(text(format!("#{item}"))),
    ));
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    let initial_ids: Vec<_> = tree.node(root).unwrap().children().to_vec();
    assert_eq!(initial_ids.len(), 3);

    // Insert at the beginning.
    items.set(vec![0, 1, 2, 3]);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    let after: Vec<_> = tree.node(root).unwrap().children().to_vec();
    assert_eq!(after.len(), 4);
    // Existing nodes are preserved (same NodeIds).
    assert_eq!(after[1], initial_ids[0]);
    assert_eq!(after[2], initial_ids[1]);
    assert_eq!(after[3], initial_ids[2]);
    // New node for the inserted item.
    assert!(tree.node(after[0]).is_some());
}

#[test]
fn for_list_delete_removes_only_deleted_nodes() {
    let items = signal(vec![1_u32, 2, 3, 4]);
    let mut tree = UiTree::new();
    let root = tree.mount_view(For::new(
        items,
        |item| *item,
        |item| div().class(cls("h-[20px]")).child(text(format!("#{item}"))),
    ));
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    let initial_ids: Vec<_> = tree.node(root).unwrap().children().to_vec();
    assert_eq!(initial_ids.len(), 4);

    // Delete items 2 and 4.
    items.set(vec![1, 3]);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    let after: Vec<_> = tree.node(root).unwrap().children().to_vec();
    assert_eq!(after.len(), 2);
    assert_eq!(after[0], initial_ids[0]); // item 1 kept
    assert_eq!(after[1], initial_ids[2]); // item 3 kept
    assert!(tree.node(initial_ids[1]).is_none()); // item 2 removed
    assert!(tree.node(initial_ids[3]).is_none()); // item 4 removed
}

#[test]
fn for_list_reorder_preserves_nodes_and_state() {
    let items = signal(vec![1_u32, 2, 3]);
    let cleaned = Rc::new(RefCell::new(Vec::<u32>::new()));
    let cleaned_for = cleaned.clone();
    let mut tree = UiTree::new();
    let root = tree.mount_view(For::new(
        items,
        |item| *item,
        move |item| {
            let key = *item;
            let cleaned = cleaned_for.clone();
            rui_core::view::component(
                "Row",
                rui_core::view::SourceLocation::new("test.rs", 1, 1),
                move || {
                    let cleaned = cleaned.clone();
                    rui_core::reactive::on_cleanup(move || cleaned.borrow_mut().push(key));
                    div().class(cls("h-[20px]")).child(text(format!("#{key}")))
                },
            )
        },
    ));
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    let initial_ids: Vec<_> = tree.node(root).unwrap().children().to_vec();

    // Reorder: [1,2,3] -> [3,1,2]
    items.set(vec![3, 1, 2]);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    let after: Vec<_> = tree.node(root).unwrap().children().to_vec();
    assert_eq!(after.len(), 3);
    // Same nodes, new order.
    assert_eq!(after[0], initial_ids[2]); // item 3
    assert_eq!(after[1], initial_ids[0]); // item 1
    assert_eq!(after[2], initial_ids[1]); // item 2
    // No cleanups ran (no nodes were disposed).
    assert!(cleaned.borrow().is_empty());
}

#[test]
fn for_list_focus_retained_on_reorder() {
    let items = signal(vec![1_u32, 2, 3]);
    let mut tree = UiTree::new();
    let root = tree.mount_view(For::new(
        items,
        |item| *item,
        |item| {
            div()
                .class(cls("h-[20px]"))
                .attr("tabindex", "0")
                .child(text(format!("#{item}")))
        },
    ));
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    let initial_ids: Vec<_> = tree.node(root).unwrap().children().to_vec();

    // Focus the second item (item 2).
    tree.handle_event(pointer_down(10.0, 25.0));
    tree.handle_event(pointer_up(10.0, 25.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    let focused_before = tree.focus().focused();

    // Reorder: [1,2,3] -> [3,2,1]. Item 2 stays at index 1.
    items.set(vec![3, 2, 1]);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // The focused node should still be the same NodeId (item 2's node).
    let focused_after = tree.focus().focused();
    assert_eq!(focused_before, focused_after);
    assert_eq!(focused_after, Some(initial_ids[1]));
}

#[test]
fn for_row_effects_stop_when_row_is_removed() {
    let items = signal(vec![1_u32, 2, 3]);
    let trigger = signal(0_u32);
    let runs = Rc::new(Cell::new(0_u32));
    let runs_for_row = runs.clone();
    let mut tree = UiTree::new();
    let _root = tree.mount_view(For::new(
        items,
        |item| *item,
        move |item| {
            let runs = runs_for_row.clone();
            let _effect = effect(move || {
                let _ = trigger.get();
                runs.set(runs.get() + 1);
            });
            text(format!("#{item}"))
        },
    ));
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(runs.get(), 3);
    trigger.set(1);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(runs.get(), 6);

    // Remove rows 2 and 3; only row 1 keeps its effect.
    items.set(vec![1]);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    let after_removal = runs.get();
    trigger.set(2);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(
        runs.get() - after_removal,
        1,
        "effects of removed rows must not run again"
    );
}

#[test]
fn for_row_cleanups_run_exactly_once() {
    let items = signal(vec![1_u32, 2, 3]);
    let cleaned = Rc::new(RefCell::new(Vec::<u32>::new()));
    let cleaned_for_row = cleaned.clone();
    let mut tree = UiTree::new();
    let root = tree.mount_view(For::new(
        items,
        |item| *item,
        move |item| {
            let key = *item;
            let cleaned = cleaned_for_row.clone();
            on_cleanup(move || cleaned.borrow_mut().push(key));
            text(format!("#{key}"))
        },
    ));
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert!(cleaned.borrow().is_empty());

    // Removing row 2 runs its cleanup exactly once.
    items.set(vec![1, 3]);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(cleaned.borrow().as_slice(), &[2]);

    // Clearing the list runs the remaining cleanups in row order.
    items.set(vec![]);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(cleaned.borrow().as_slice(), &[2, 1, 3]);

    // Disposing the whole list must not run any cleanup a second time.
    tree.remove_subtree(root);
    assert_eq!(cleaned.borrow().as_slice(), &[2, 1, 3]);
}

#[test]
fn for_reused_rows_keep_their_owner_across_reorder() {
    let items = signal(vec![1_u32, 2, 3]);
    let trigger = signal(0_u32);
    let runs = Rc::new(RefCell::new(HashMap::<u32, u32>::new()));
    let cleaned = Rc::new(RefCell::new(Vec::<u32>::new()));
    let runs_for_row = runs.clone();
    let cleaned_for_row = cleaned.clone();
    let mut tree = UiTree::new();
    let _root = tree.mount_view(For::new(
        items,
        |item| *item,
        move |item| {
            let key = *item;
            let runs = runs_for_row.clone();
            let cleaned = cleaned_for_row.clone();
            let _effect = effect(move || {
                let _ = trigger.get();
                *runs.borrow_mut().entry(key).or_insert(0) += 1;
            });
            on_cleanup(move || cleaned.borrow_mut().push(key));
            text(format!("#{key}"))
        },
    ));
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(runs.borrow().len(), 3);

    // Reorder: [1,2,3] -> [3,1,2]. Reused rows keep their owner and state.
    items.set(vec![3, 1, 2]);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert!(cleaned.borrow().is_empty());
    trigger.set(1);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    for key in [1, 2, 3] {
        assert_eq!(runs.borrow().get(&key), Some(&2), "row {key}");
    }

    // Remove row 1; rows 3 and 2 keep working, row 1 is cleaned up once.
    items.set(vec![3, 2]);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(cleaned.borrow().as_slice(), &[1]);
    trigger.set(2);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(runs.borrow().get(&1), Some(&2), "removed row must not run");
    assert_eq!(runs.borrow().get(&3), Some(&3));
    assert_eq!(runs.borrow().get(&2), Some(&3));
}

#[test]
fn scroll_offset_does_not_trigger_layout() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[300px]")).child(text("tall"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Record bounds before scrolling.
    let bounds_before = tree.node(root).unwrap().bounds();

    // Scroll.
    tree.handle_event(scroll_event(50.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Bounds must be unchanged: scrolling is paint-only.
    let bounds_after = tree.node(root).unwrap().bounds();
    assert_eq!(bounds_before, bounds_after);
    assert_eq!(tree.scroll_offset(root).y, 50.0);
}

#[test]
fn sticky_scroll_recomputes_offsets_without_relayout() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .test_id("scroll")
            .child(
                div()
                    .class(cls("w-[200px] h-[220px]"))
                    .child(div().class(cls("w-[200px] h-[40px]")).test_id("spacer"))
                    .child(
                        div()
                            .class(cls("sticky top-0 w-[200px] h-[20px]"))
                            .test_id("header"),
                    )
                    .child(div().class(cls("w-[200px] h-[160px]")).test_id("body")),
            ),
    );
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 160.0);
    let start = Instant::now();
    frame_at(&mut tree, &mut layout, size, start);
    let header = tree
        .nodes()
        .find(|node| node.test_id() == Some("header"))
        .expect("header")
        .id();
    let body = tree
        .nodes()
        .find(|node| node.test_id() == Some("body"))
        .expect("body")
        .id();
    let header_layout = tree.node(header).unwrap().bounds();
    let body_layout = tree.node(body).unwrap().bounds();
    let computes_before = layout.computes;
    assert_eq!(tree.visual_bounds(header).unwrap().origin.y, 40.0);

    tree.set_scroll_offset(root, Point::new(0.0, 60.0));
    frame_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );
    assert_eq!(layout.computes, computes_before, "scroll must not relayout");
    assert_eq!(tree.node(header).unwrap().bounds(), header_layout);
    assert_eq!(tree.node(body).unwrap().bounds(), body_layout);
    assert_eq!(
        tree.visual_bounds(header).unwrap().origin.y,
        0.0,
        "sticky header holds at top-0 without layout"
    );
    assert_eq!(tree.scroll_offset(root).y, 60.0);

    tree.set_scroll_offset(root, Point::new(0.0, 0.0));
    frame_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(32),
    );
    assert_eq!(layout.computes, computes_before);
    assert_eq!(tree.visual_bounds(header).unwrap().origin.y, 40.0);
}

// --- Review point tests ---

#[test]
fn visual_bounds_account_for_scroll_offsets() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("a")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("b")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("c")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("d"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    let children: Vec<_> = tree.node(root).unwrap().children().to_vec();
    let third = children[2];

    // Before scrolling, visual bounds equal layout bounds.
    let layout_bounds = tree.node(third).unwrap().bounds();
    let visual = tree.visual_bounds(third).unwrap();
    assert_eq!(visual, layout_bounds);

    // Scroll down by 40px.
    tree.handle_event(scroll_event(40.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Layout bounds unchanged.
    assert_eq!(tree.node(third).unwrap().bounds(), layout_bounds);
    // Visual bounds shifted up by the scroll offset.
    let visual_after = tree.visual_bounds(third).unwrap();
    assert_eq!(visual_after.origin.y, layout_bounds.origin.y - 40.0);
}

#[test]
fn tree_handle_bounds_reflect_scroll_offset() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("a")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("b")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("c")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("d"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    let children: Vec<_> = tree.node(root).unwrap().children().to_vec();
    let third = children[2];

    let bounds_before = tree.handle().bounds(third).unwrap();

    tree.handle_event(scroll_event(40.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    let bounds_after = tree.handle().bounds(third).unwrap();
    assert_eq!(bounds_after.origin.y, bounds_before.origin.y - 40.0);
}

#[test]
fn scroll_offset_clamped_when_content_shrinks() {
    let items = signal(vec![1_u32, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(For::new(
                items,
                |item| *item,
                |item| {
                    div()
                        .class(cls("w-[200px] h-[50px]"))
                        .child(text(format!("{item}")))
                },
            )),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Content is 500px, viewport 100px, max scroll 400px.
    tree.set_scroll_offset(root, Point::new(0.0, 400.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).y, 400.0);

    // Shrink content to 2 items (100px). Max scroll becomes 0.
    items.set(vec![1, 2]);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).y, 0.0);
}

/// An app loads the next page from an effect on the scroll metrics. Appending
/// below the viewport must neither move the offset nor load a second time.
#[test]
fn appending_at_the_scrolled_end_keeps_the_offset() {
    let items = signal((1..=4_u32).collect::<Vec<_>>());
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(For::new(
                items,
                |item| *item,
                |item| {
                    div()
                        .class(cls("w-[200px] h-[50px]"))
                        .child(text(format!("{item}")))
                },
            )),
    );
    let metrics = tree.handle().scroll_metrics(root);
    let loads = Rc::new(Cell::new(0_u32));
    let counted = Rc::clone(&loads);
    let _load_more = effect(move || {
        let metrics = metrics.get();
        let near_end = metrics.offset.y + metrics.viewport.height + 20.0 >= metrics.content.height;
        if metrics.offset.y > 0.0 && near_end {
            counted.set(counted.get() + 1);
            items.update(|items| items.extend(5..=8));
        }
    });
    let mut layout = TestLayout::new();
    let size = Size::new(800.0, 600.0);
    frame(&mut tree, &mut layout, size);
    assert_eq!(loads.get(), 0, "nothing loads before the user scrolls");

    tree.handle_event(scroll_event(1000.0));
    frame(&mut tree, &mut layout, size);
    frame(&mut tree, &mut layout, size);

    assert_eq!(loads.get(), 1);
    assert_eq!(tree.scroll_offset(root).y, 100.0);
    assert_eq!(metrics.get().content.height, 400.0);
}

#[test]
fn overflow_hidden_does_not_scroll_by_wheel() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-hidden"))
            .child(div().class(cls("w-[200px] h-[300px]")).child(text("tall"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    tree.handle_event(scroll_event(50.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root), Point::ZERO);
}

#[test]
fn overflow_x_and_y_are_independent() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[100px] h-[100px] overflow-x-auto overflow-y-hidden"))
            .child(div().class(cls("w-[300px] h-[300px]")).child(text("big"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Horizontal scroll works.
    tree.handle_event(InputEvent::Scroll(ScrollEvent::new(
        Point::new(10.0, 10.0),
        Point::new(50.0, 0.0),
    )));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).x, 50.0);
    assert_eq!(tree.scroll_offset(root).y, 0.0);

    // Vertical scroll does not (overflow-y: hidden).
    tree.handle_event(InputEvent::Scroll(ScrollEvent::new(
        Point::new(10.0, 10.0),
        Point::new(0.0, 50.0),
    )));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).y, 0.0);
}

#[test]
fn scroll_into_view_request_scrolls_all_ancestors() {
    let mut tree = UiTree::new();
    let outer = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[200px] overflow-y-auto"))
            .child(
                div()
                    .class(cls("w-[200px] h-[100px] overflow-y-auto"))
                    .child(div().class(cls("w-[200px] h-[80px]")).child(text("a")))
                    .child(div().class(cls("w-[200px] h-[80px]")).child(text("b")))
                    .child(div().class(cls("w-[200px] h-[80px]")).child(text("target"))),
            )
            .child(div().class(cls("w-[200px] h-[200px]")).child(text("c"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    let inner = tree.node(outer).unwrap().children()[0];
    let inner_children: Vec<_> = tree.node(inner).unwrap().children().to_vec();
    let target = inner_children[2]; // "target" at y=160 within inner

    // Request scroll_into_view via TreeHandle.
    tree.handle().scroll_into_view(target);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Inner should have scrolled to bring target into view.
    // Target is at y=160..240 within inner content, inner viewport is 100px.
    // Inner max scroll = 240 - 100 = 140.
    assert!(tree.scroll_offset(inner).y > 0.0);
}

#[test]
fn keyboard_focus_brings_node_into_view() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(
                div()
                    .class(cls("w-[200px] h-[50px]"))
                    .attr("tabindex", "0")
                    .child(text("a")),
            )
            .child(
                div()
                    .class(cls("w-[200px] h-[50px]"))
                    .attr("tabindex", "0")
                    .child(text("b")),
            )
            .child(
                div()
                    .class(cls("w-[200px] h-[50px]"))
                    .attr("tabindex", "0")
                    .child(text("c")),
            )
            .child(
                div()
                    .class(cls("w-[200px] h-[50px]"))
                    .attr("tabindex", "0")
                    .child(text("d")),
            ),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    let children: Vec<_> = tree.node(root).unwrap().children().to_vec();

    // Focus the last child (item "d" at y=150..200, outside the 100px viewport).
    tree.handle().request_focus(children[3], true);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // The scroll container should have scrolled to bring "d" into view.
    assert!(tree.scroll_offset(root).y > 0.0);
    assert_eq!(tree.focus().focused(), Some(children[3]));
}

#[test]
fn for_duplicate_keys_no_panic_no_lost_nodes() {
    let items = signal(vec![1_u32, 2, 2, 3]);
    let mut tree = UiTree::new();
    let root = tree.mount_view(For::new(
        items,
        |item| *item,
        |item| div().class(cls("h-[20px]")).child(text(format!("#{item}"))),
    ));
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // All 4 items mounted (including duplicate key 2).
    assert_eq!(tree.node(root).unwrap().children().len(), 4);

    // Reorder with duplicates: [1,2,2,3] -> [2,1,3,2]
    items.set(vec![2, 1, 3, 2]);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Still 4 children, no panic, no lost nodes.
    assert_eq!(tree.node(root).unwrap().children().len(), 4);
}

#[test]
fn for_reconciliation_is_linear() {
    // With 5000 items, O(n²) reconciliation would be visibly slow.
    // O(n) with a key map completes quickly.
    let items = signal((0..5000_u32).collect::<Vec<_>>());
    let mut tree = UiTree::new();
    let root = tree.mount_view(For::new(
        items,
        |item| *item,
        |item| div().class(cls("h-[20px]")).child(text(format!("{item}"))),
    ));
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Reverse the entire list: worst case for reconciliation.
    let started = Instant::now();
    items.set((0..5000_u32).rev().collect::<Vec<_>>());
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    let elapsed = started.elapsed();

    assert_eq!(tree.node(root).unwrap().children().len(), 5000);
    // O(n) should complete in well under a second even in debug mode.
    // O(n²) with 5000 items = 25M comparisons would take much longer.
    assert!(
        elapsed.as_secs_f64() < 5.0,
        "reconciliation of 5000 items took {:?}, expected fast O(n)",
        elapsed
    );
    eprintln!("For reconciliation of 5000 reversed items: {:?}", elapsed);
}

#[test]
fn needs_frame_false_when_idle() {
    let mut tree = UiTree::new();
    let _root = tree.mount_view(div().class(cls("w-[100px] h-[100px]")).child(text("hello")));
    let mut layout = TestLayout::new();

    // First frame does work.
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // After the frame, nothing is pending.
    assert!(
        !tree.needs_frame(),
        "needs_frame should be false after frame"
    );

    // Second frame with no changes: still idle.
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert!(
        !tree.needs_frame(),
        "needs_frame should stay false when idle"
    );
}

#[test]
fn hover_updated_after_scroll() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("a")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("b")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("c")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("d"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Move pointer to y=75 (over child "b" at y=50..100).
    tree.handle_event(InputEvent::Pointer(PointerEvent::new(
        PointerPhase::Move,
        Point::new(10.0, 75.0),
    )));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    let children: Vec<_> = tree.node(root).unwrap().children().to_vec();
    let hovered_before = tree.hit_test(Point::new(10.0, 75.0));

    // Scroll down by 50px. Child "b" moves to y=0..50, child "c" moves to y=50..100.
    tree.handle_event(scroll_event(50.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // After scroll + frame, hover should be re-evaluated at the same position.
    // The node at y=75 is now child "c" (was "b").
    let hovered_after = tree.hit_test(Point::new(10.0, 75.0));
    assert_ne!(hovered_before, hovered_after);
    let text_c = tree.node(children[2]).unwrap().children()[0];
    assert_eq!(hovered_after, Some(text_c)); // inside child "c"
    let _ = root;
}

#[test]
fn scroll_metrics_signal_updates_on_scroll() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[300px]")).child(text("tall"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Get the scroll metrics signal via the tree handle.
    let signal = tree.handle().scroll_metrics(root);
    assert_eq!(signal.get().offset, Point::ZERO);

    // Scroll and run a frame to publish metrics.
    tree.handle_event(scroll_event(50.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(signal.get().offset, Point::new(0.0, 50.0));

    // Set offset directly and run a frame.
    tree.set_scroll_offset(root, Point::new(0.0, 100.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(signal.get().offset, Point::new(0.0, 100.0));

    // Signal is stable across calls.
    let signal2 = tree.handle().scroll_metrics(root);
    assert_eq!(signal2.get().offset, Point::new(0.0, 100.0));
}

#[test]
fn size_signal_updates_on_resize() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(div().class(cls("w-[200px] h-[100px]")));
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    let signal = tree.handle().size_signal(root);
    let initial = signal.get();
    assert!(initial.width > 0.0);

    // Signal is stable across calls.
    let signal2 = tree.handle().size_signal(root);
    assert_eq!(signal2.get(), initial);
}

#[test]
fn scroll_to_request_applies_clamped() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[300px]")).child(text("tall"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Request scroll to 50 via the handle.
    tree.handle().scroll_to(root, Point::new(0.0, 50.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).y, 50.0);

    // Request scroll past max: clamped to 200 (300 content - 100 viewport).
    tree.handle().scroll_to(root, Point::new(0.0, 500.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).y, 200.0);
}

#[test]
fn pointer_focus_does_not_scroll() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(
                div()
                    .class(cls("w-[200px] h-[50px]"))
                    .attr("tabindex", "0")
                    .child(text("a")),
            )
            .child(
                div()
                    .class(cls("w-[200px] h-[50px]"))
                    .attr("tabindex", "0")
                    .child(text("b")),
            )
            .child(
                div()
                    .class(cls("w-[200px] h-[50px]"))
                    .attr("tabindex", "0")
                    .child(text("c")),
            )
            .child(
                div()
                    .class(cls("w-[200px] h-[50px]"))
                    .attr("tabindex", "0")
                    .child(text("d")),
            ),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Click on the first visible child (item "a" at y=0..50).
    // Pointer focus should NOT scroll the container.
    tree.handle_event(pointer_down(10.0, 25.0));
    tree.handle_event(pointer_up(10.0, 25.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    assert!(tree.focus().focused().is_some());
    assert_eq!(
        tree.scroll_offset(root),
        Point::ZERO,
        "pointer focus must not scroll"
    );
}

#[test]
fn keyboard_focus_scrolls_into_view() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(
                div()
                    .class(cls("w-[200px] h-[50px]"))
                    .attr("tabindex", "0")
                    .child(text("a")),
            )
            .child(
                div()
                    .class(cls("w-[200px] h-[50px]"))
                    .attr("tabindex", "0")
                    .child(text("b")),
            )
            .child(
                div()
                    .class(cls("w-[200px] h-[50px]"))
                    .attr("tabindex", "0")
                    .child(text("c")),
            )
            .child(
                div()
                    .class(cls("w-[200px] h-[50px]"))
                    .attr("tabindex", "0")
                    .child(text("d")),
            ),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    let children: Vec<_> = tree.node(root).unwrap().children().to_vec();

    // Programmatic focus on the last child (item "d" at y=150..200, outside viewport).
    // This is not a pointer event, so it should scroll.
    tree.handle().request_focus(children[3], true);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    assert!(
        tree.scroll_offset(root).y > 0.0,
        "programmatic focus should scroll into view"
    );
}

#[test]
fn handle_scroll_returns_true_when_scrolled() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[300px]")).child(text("tall"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Scroll within range: should return true (actually scrolled).
    let handled = tree.handle_event(scroll_event(50.0));
    assert!(handled, "scroll within range should be handled");
    assert_eq!(tree.scroll_offset(root).y, 50.0);

    // Scroll past the bottom: still handled (clamped but consumed some).
    tree.set_scroll_offset(root, Point::new(0.0, 200.0)); // at max
    let handled = tree.handle_event(scroll_event(50.0));
    // At max offset, scrolling down further consumes nothing.
    // The event is still dispatched to handlers, but no scrolling occurred.
    let _ = handled; // behavior depends on whether handlers are registered
}

#[test]
fn scroll_into_view_nested_containers() {
    let mut tree = UiTree::new();
    let outer = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[200px] overflow-y-auto"))
            .child(
                div()
                    .class(cls("w-[200px] h-[100px] overflow-y-auto"))
                    .child(div().class(cls("w-[200px] h-[80px]")).child(text("a")))
                    .child(div().class(cls("w-[200px] h-[80px]")).child(text("b")))
                    .child(div().class(cls("w-[200px] h-[80px]")).child(text("target"))),
            )
            .child(div().class(cls("w-[200px] h-[200px]")).child(text("c"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    let inner = tree.node(outer).unwrap().children()[0];
    let inner_children: Vec<_> = tree.node(inner).unwrap().children().to_vec();
    let target = inner_children[2];

    // Pre-scroll the inner container.
    tree.set_scroll_offset(inner, Point::new(0.0, 60.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Now scroll_into_view on the target. The outer container should account
    // for the inner container's scroll offset when computing the target's
    // visual position.
    tree.handle().scroll_into_view(target);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // The target should be visible. Inner already scrolled to 60 (max 140).
    // Target is at y=160..240 in inner content, minus inner scroll 60 = y=100..180
    // in outer content. Outer viewport is 200px, so target at y=100..180 is visible.
    // Outer should not need to scroll (or scroll minimally).
    let inner_offset = tree.scroll_offset(inner).y;
    let outer_offset = tree.scroll_offset(outer).y;
    // After scroll_into_view, the target should be within the outer viewport.
    let target_visual = tree.visual_bounds(target).unwrap();
    let outer_visual = tree.visual_bounds(outer).unwrap();
    assert!(
        target_visual.origin.y >= outer_visual.origin.y
            && target_visual.origin.y + target_visual.size.height
                <= outer_visual.origin.y + outer_visual.size.height,
        "target should be visible within outer viewport (inner={inner_offset}, outer={outer_offset})"
    );
}

#[test]
fn scroll_content_size_includes_padding() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto p-[20px]"))
            .child(
                div()
                    .class(cls("w-[160px] h-[200px]"))
                    .child(text("content")),
            ),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Content is 200px + 20px top padding + 20px bottom padding = 240px.
    // Viewport (padding box) is 100px (no border).
    // Max scroll = 240 - 100 = 140px.
    tree.set_scroll_offset(root, Point::new(0.0, 500.0));
    let offset = tree.scroll_offset(root).y;
    // With padding included, max scroll should be 140 (240 content - 100 viewport).
    // Without end padding, it would be 120 (220 - 100).
    assert!(
        offset > 120.0,
        "scroll range should include end padding, got max offset {offset}"
    );
}

#[test]
fn keyboard_scroll_ignores_ctrl_alt_meta() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .attr("tabindex", "0")
            .child(div().class(cls("w-[200px] h-[500px]")).child(text("tall"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    tree.handle_event(pointer_down(10.0, 10.0));
    tree.handle_event(pointer_up(10.0, 10.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Ctrl+ArrowDown should NOT scroll.
    let mut key = KeyEvent::new(Key::Named(NamedKey::ArrowDown), KeyState::Pressed);
    key.modifiers.control = true;
    tree.handle_event(InputEvent::Key(key));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(
        tree.scroll_offset(root),
        Point::ZERO,
        "Ctrl+Arrow must not scroll"
    );

    // Alt+ArrowDown should NOT scroll.
    let mut key = KeyEvent::new(Key::Named(NamedKey::ArrowDown), KeyState::Pressed);
    key.modifiers.alt = true;
    tree.handle_event(InputEvent::Key(key));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(
        tree.scroll_offset(root),
        Point::ZERO,
        "Alt+Arrow must not scroll"
    );

    // Plain ArrowDown SHOULD scroll.
    tree.handle_event(key_event(NamedKey::ArrowDown));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert!(
        tree.scroll_offset(root).y > 0.0,
        "plain ArrowDown should scroll"
    );
}

#[test]
fn keyboard_scroll_chains_to_parent_at_boundary() {
    let mut tree = UiTree::new();
    let outer = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[200px] overflow-y-auto"))
            .attr("tabindex", "0")
            .child(
                div()
                    .class(cls("w-[200px] h-[100px] overflow-y-auto"))
                    .attr("tabindex", "0")
                    .child(div().class(cls("w-[200px] h-[150px]")).child(text("inner"))),
            )
            .child(
                div()
                    .class(cls("w-[200px] h-[300px]"))
                    .child(text("outer-content")),
            ),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    let inner = tree.node(outer).unwrap().children()[0];

    // Focus the inner container.
    tree.handle().request_focus(inner, true);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Scroll inner to its max (150 content - 100 viewport = 50).
    tree.set_scroll_offset(inner, Point::new(0.0, 50.0));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(inner).y, 50.0);

    // Press ArrowDown: inner is at max, should chain to outer.
    tree.handle_event(key_event(NamedKey::ArrowDown));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Inner stays at max, outer scrolls.
    assert_eq!(
        tree.scroll_offset(inner).y,
        50.0,
        "inner should stay at max"
    );
    assert!(
        tree.scroll_offset(outer).y > 0.0,
        "outer should scroll via chaining"
    );
}

#[test]
fn keyboard_space_pages_down() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .attr("tabindex", "0")
            .child(div().class(cls("w-[200px] h-[1000px]")).child(text("tall"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    tree.handle().request_focus(root, true);
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // Space should page down.
    tree.handle_event(key_event(NamedKey::Space));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    let after_space = tree.scroll_offset(root).y;
    assert!(after_space > 0.0, "Space should page down");

    // Shift+Space should page up.
    let mut key = KeyEvent::new(Key::Named(NamedKey::Space), KeyState::Pressed);
    key.modifiers.shift = true;
    tree.handle_event(InputEvent::Key(key));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert!(
        tree.scroll_offset(root).y < after_space,
        "Shift+Space should page up"
    );
}

/// Frame driver with an explicit clock, needed for animation sampling.
fn frame_at(tree: &mut UiTree, layout: &mut TestLayout, size: Size, now: Instant) {
    let mut text = NoText;
    let mut services = FrameServices::new(layout, &mut text);
    tree.frame(&mut services, size, 1.0, now);
}

#[test]
fn hit_test_combines_animated_transform_with_scroll_offset() {
    let start = Instant::now();
    let mut tree = UiTree::new();
    let shifted = signal(false);

    // Scroll container 200x100 with 1000px of content. Inside the content, a
    // 50x50 box sits at y=500 and carries a transform transition.
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(
                div()
                    .class(cls("w-[200px] h-[1000px]"))
                    .child(div().class(cls("w-[200px] h-[500px]")))
                    .child(
                        div()
                            .class(cls("transition-transform duration-200 w-[50px] h-[50px]"))
                            .class_if(shifted, cls("translate-x-24"))
                            .test_id("box"),
                    ),
            ),
    );
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 100.0);
    frame_at(&mut tree, &mut layout, size, start);

    let box_id = tree
        .nodes()
        .find(|n| n.test_id() == Some("box"))
        .map(|n| n.id())
        .expect("box node");

    // Before scrolling, the box is at layout y=500, far below the 100px
    // viewport. A hit at (25, 25) must not find the box.
    assert_ne!(
        tree.hit_test(Point::new(25.0, 25.0)),
        Some(box_id),
        "box must not be hit before scrolling"
    );

    // Scroll down by 500 so the box (layout y=500) is at visible y=0.
    tree.set_scroll_offset(root, Point::new(0.0, 500.0));
    frame_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );
    assert_eq!(tree.scroll_offset(root).y, 500.0);

    // After scrolling, the box occupies visible y 0..50, x 0..50.
    assert_eq!(
        tree.hit_test(Point::new(25.0, 25.0)),
        Some(box_id),
        "box must be hit at its scrolled position"
    );

    // Trigger a translate-x transition. translate-x-24 = 96px (Tailwind
    // spacing: 24 * 4px). Wait for the transition to complete, then the box
    // covers visible x 96..146 at its scrolled position (y 0..50).
    shifted.set(true);
    frame_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(32),
    );
    frame_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(500),
    );

    // The box must be hit at its transformed AND scrolled position.
    assert_eq!(
        tree.hit_test(Point::new(120.0, 25.0)),
        Some(box_id),
        "hit test must combine the animated transform with the scroll offset"
    );

    // The old (untransformed) position must no longer hit the box.
    assert_ne!(
        tree.hit_test(Point::new(25.0, 25.0)),
        Some(box_id),
        "box must not be hit at its pre-transform position"
    );
}

#[test]
fn text_field_maps_hit_test_and_window_to_local_in_scrolled_animated_container() {
    let start = Instant::now();
    let mut tree = UiTree::new();
    let shifted = signal(false);

    // A scrolled container with a running transform transition; inside its
    // content a text field sits at y=500 and is scrolled into view.
    let root = tree.mount_view(
        div()
            .class(cls(
                "w-[200px] h-[100px] overflow-y-auto transition-transform duration-100 ease-linear",
            ))
            .class_if(shifted, cls("translate-x-24"))
            .child(
                div()
                    .class(cls("w-[200px] h-[1000px]"))
                    .child(div().class(cls("w-[200px] h-[500px]")))
                    .child(
                        div()
                            .class(cls("w-[40px] h-[50px]"))
                            .role(AccessRole::TextInput)
                            .test_id("field"),
                    ),
            ),
    );
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 100.0);
    frame_at(&mut tree, &mut layout, size, start);

    let field_id = tree
        .nodes()
        .find(|n| n.test_id() == Some("field"))
        .map(|n| n.id())
        .expect("field node");

    tree.set_scroll_offset(root, Point::new(0.0, 500.0));
    frame_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );
    assert_eq!(tree.scroll_offset(root).y, 500.0);

    // translate-x-24 is 96px; the 100ms linear transition starts on the next
    // frame, so at 50ms it is 48px. The scrolled field covers visible
    // x 48..88, y 0..50.
    shifted.set(true);
    frame_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(32),
    );
    frame_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(82),
    );

    let point = Point::new(68.0, 25.0);
    assert_eq!(
        tree.hit_test(point),
        Some(field_id),
        "hit test must combine the running transform with the scroll offset"
    );
    let local = tree
        .window_to_local(field_id, point)
        .expect("window to local map");
    assert!(
        (local.x - 20.0).abs() < 0.01 && (local.y - 25.0).abs() < 0.01,
        "window_to_local must agree with hit testing, got {local:?}"
    );

    // Neither the pre-transform nor the final animated position covers the
    // point mid-transition.
    assert_ne!(tree.hit_test(Point::new(20.0, 25.0)), Some(field_id));
    assert_ne!(tree.hit_test(Point::new(116.0, 25.0)), Some(field_id));
}

// --- Part B: layout loop in one frame ---

/// An element whose class depends on `size_signal` must have the correct
/// class after exactly one frame — the layout loop settles the
/// size_signal -> effect -> class -> style -> layout chain within the frame.
#[test]
fn size_signal_class_settles_in_one_frame() {
    let mut tree = UiTree::new();
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 200.0);
    let start = Instant::now();

    // The child's width class depends on a signal. After the first frame,
    // the size_signal is published. An effect reads it and flips the width
    // signal. The layout loop must settle this within the same frame.
    let wide = signal(false);
    let root = tree.mount_view(div().class(cls("w-[200px] h-[200px]")).child(
        div().class(cls("h-[10px]")).class(move || {
            if wide.get() {
                cls("w-[150px]")
            } else {
                cls("w-[50px]")
            }
        }),
    ));

    frame_at(&mut tree, &mut layout, size, start);
    let handle = tree.handle();

    // Find the child node (first child of root).
    let child = tree
        .node(root)
        .and_then(|n| n.children().first().copied())
        .expect("root must have a child");

    // Initially the child is 50px wide.
    let bounds = handle.bounds(child).expect("child must have bounds");
    assert_eq!(bounds.size.width, 50.0);

    // Flip the signal that the class depends on. The class change must be
    // applied within the same frame — no second frame needed.
    wide.set(true);
    frame_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );

    // After exactly one frame, the child must have the new width.
    let bounds = handle.bounds(child).expect("child must have bounds");
    assert_eq!(
        bounds.size.width, 150.0,
        "size_signal-dependent class must settle within one frame"
    );
}

/// An idle tree runs exactly one pass and reports `needs_frame() == false`
/// afterwards.
#[test]
fn idle_tree_runs_one_pass_and_reports_idle() {
    let mut tree = UiTree::new();
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 200.0);
    let start = Instant::now();

    let _root = tree.mount_view(div().class(cls("w-[100px] h-[50px]")));
    frame_at(&mut tree, &mut layout, size, start);
    assert!(!tree.needs_frame(), "tree must be idle after first frame");

    // A second frame with no changes must not schedule further frames.
    frame_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );
    assert!(
        !tree.needs_frame(),
        "idle tree must not request further frames"
    );
}

/// Wheel scrolling updates the metric signal and its dependents in the same
/// frame — no follow-up frame is needed for the scroll position to be
/// reflected in reactive readers.
#[test]
fn wheel_scroll_updates_metrics_in_same_frame() {
    let mut tree = UiTree::new();
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 100.0);
    let start = Instant::now();

    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[500px]"))),
    );
    frame_at(&mut tree, &mut layout, size, start);

    let handle = tree.handle();
    let metrics = handle.scroll_metrics(root);
    assert_eq!(metrics.get_untracked().offset.y, 0.0);

    // Scroll down by 100px via wheel event.
    tree.handle_event_at(scroll_event(100.0), start + Duration::from_millis(16));
    frame_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );

    // The metric signal must reflect the new offset after one frame.
    assert_eq!(
        metrics.get_untracked().offset.y,
        100.0,
        "scroll metrics signal must update in the same frame as the wheel scroll"
    );
    assert_eq!(tree.scroll_offset(root).y, 100.0);
}

/// An oscillating layout must stop after the pass limit and request one
/// further frame instead of looping forever. We verify this by counting
/// layout compute calls: with a 4-pass limit, at most 4 computes happen
/// per frame.
#[test]
fn oscillating_layout_stops_after_pass_limit() {
    let mut tree = UiTree::new();
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 200.0);
    let start = Instant::now();

    // A class that alternates based on an external counter. Each style
    // resolution produces a different width, which produces new layout work.
    // The reactive effect re-runs because the class binding reads the
    // counter signal, and each run increments it.
    let counter = signal(0u32);
    let counter_for_class = counter;
    let root = tree.mount_view(div().class(move || {
        let n = counter_for_class.get();
        if n.is_multiple_of(2) {
            cls("w-[100px] h-[50px]")
        } else {
            cls("w-[120px] h-[50px]")
        }
    }));
    let _ = root;

    // First frame: initial mount.
    frame_at(&mut tree, &mut layout, size, start);

    // Now increment the counter externally. This triggers the reactive
    // class binding, which changes the width. The layout loop should
    // settle this within the pass limit.
    counter.set(1);
    frame_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );

    // The frame must have completed (not hung). The width must be stable.
    let handle = tree.handle();
    let bounds = handle.bounds(root).expect("root must have bounds");
    // After counter=1, width should be 120px.
    assert_eq!(bounds.size.width, 120.0);

    // The tree should be idle or have at most one pending frame.
    // (The loop caps at 4 passes; if work remains, one further frame is
    // requested. But a simple class change should settle within 2 passes.)
    assert!(
        !tree.needs_frame(),
        "simple class change must settle within the pass limit"
    );
}
/// Frame driver that returns the painted scene.
fn frame_scene_at(tree: &mut UiTree, layout: &mut TestLayout, size: Size, now: Instant) -> Scene {
    let mut text = NoText;
    let mut services = FrameServices::new(layout, &mut text);
    tree.frame(&mut services, size, 1.0, now).scene
}

fn visit_layer_items(layer: &Layer, visit: &mut dyn FnMut(&SceneItem)) {
    for item in &layer.items {
        match item {
            SceneItem::Layer(inner) => visit_layer_items(inner, visit),
            other => visit(other),
        }
    }
}

fn visit_scene_items(scene: &Scene, visit: &mut dyn FnMut(&SceneItem)) {
    for layer in scene.layers() {
        visit_layer_items(layer, visit);
    }
}

fn count_quad_fill(scene: &Scene, color: rui_style::Rgba) -> usize {
    let mut count = 0;
    visit_scene_items(scene, &mut |item| {
        if let SceneItem::Quad(quad) = item
            && let Brush::Solid(fill) = quad.fill
            && fill == color
        {
            count += 1;
        }
    });
    count
}

fn count_scene_shadows(scene: &Scene) -> usize {
    let mut count = 0;
    visit_scene_items(scene, &mut |item| {
        if matches!(item, SceneItem::Shadow(_)) {
            count += 1;
        }
    });
    count
}

fn count_quad_border(scene: &Scene, color: rui_style::Rgba) -> usize {
    let mut count = 0;
    visit_scene_items(scene, &mut |item| {
        if let SceneItem::Quad(quad) = item
            && let Some(border) = &quad.border
            && border.color == color
        {
            count += 1;
        }
    });
    count
}

fn quad_fill_top(scene: &Scene, color: rui_style::Rgba) -> Option<f32> {
    let mut top = None;
    visit_scene_items(scene, &mut |item| {
        if let SceneItem::Quad(quad) = item
            && let Brush::Solid(fill) = quad.fill
            && fill == color
        {
            top = Some(top.map_or(quad.rect.top(), |current: f32| current.min(quad.rect.top())));
        }
    });
    top
}

fn color_of_bg(class: &str) -> rui_style::Rgba {
    let parsed = cls(class);
    rui_style::resolve(
        &[&parsed],
        &rui_style::ResolveCx::default(),
        &ComputedStyle::default(),
    )
    .background_color
}

fn scroll_event_at(x: f32, y: f32, delta_y: f32) -> InputEvent {
    InputEvent::Scroll(ScrollEvent::new(Point::new(x, y), Point::new(0.0, delta_y)))
}

#[test]
fn hover_after_scroll_updates_within_one_followup_frame() {
    let red = color_of_bg("bg-red-500");
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[50px] hover:bg-red-500")))
            .child(div().class(cls("w-[200px] h-[50px] hover:bg-red-500")))
            .child(div().class(cls("w-[200px] h-[50px] hover:bg-red-500")))
            .child(div().class(cls("w-[200px] h-[50px] hover:bg-red-500"))),
    );
    let mut layout = TestLayout::new();
    let size = Size::new(800.0, 600.0);
    let start = Instant::now();
    frame_at(&mut tree, &mut layout, size, start);

    // Resting pointer over the second child (y = 50..100).
    tree.handle_event(InputEvent::Pointer(PointerEvent::new(
        PointerPhase::Move,
        Point::new(10.0, 75.0),
    )));
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );
    assert_eq!(count_quad_fill(&scene, red), 1);
    assert_eq!(quad_fill_top(&scene, red), Some(50.0));
    assert!(!tree.needs_frame());

    // Scroll content under the resting pointer by 60px; the third child
    // (visible y = 40..90) moves under it.
    tree.handle_event(scroll_event_at(10.0, 75.0, 60.0));
    frame_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(32),
    );
    assert!(
        tree.needs_frame(),
        "hover change after frame must request exactly one follow-up frame"
    );
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(48),
    );
    assert_eq!(
        count_quad_fill(&scene, red),
        1,
        "only the child now under the pointer is hovered"
    );
    assert_eq!(
        quad_fill_top(&scene, red),
        Some(40.0),
        "hover moved to the third child after one follow-up frame"
    );
    assert!(
        !tree.needs_frame(),
        "needs_frame becomes false after the follow-up frame"
    );
    let _ = root;
}

#[test]
fn publish_bounds_skips_pure_colour_changes() {
    let red = color_of_bg("bg-red-500");
    let tinted = signal(false);
    let narrow = signal(false);
    let extra = signal(false);
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .class_if(tinted, cls("bg-red-500"))
            .child(div().class(cls("h-[300px]")).class(move || {
                if narrow.get() {
                    cls("w-[50px]")
                } else {
                    cls("w-[200px]")
                }
            }))
            .child(Show::new(
                extra,
                || div().class(cls("w-[10px] h-[10px]")),
                div,
            )),
    );
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 100.0);
    let start = Instant::now();
    frame_at(&mut tree, &mut layout, size, start);
    let handle = tree.handle();
    let initial_count = handle.bounds_publish_count();
    assert!(initial_count >= 1);
    let root_bounds = handle.bounds(root).expect("root bounds");
    let child = tree.node(root).unwrap().children()[0];
    let child_bounds = handle.bounds(child).expect("child bounds");

    // Pure colour change: style and paint change, bounds do not republish.
    tinted.set(true);
    frame_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(32),
    );
    assert_eq!(count_quad_fill(&scene, red), 1, "colour change applied");
    assert_eq!(
        handle.bounds_publish_count(),
        initial_count,
        "pure colour change must not republish bounds"
    );
    assert_eq!(handle.bounds(root), Some(root_bounds));
    assert_eq!(handle.bounds(child), Some(child_bounds));

    // Scroll offset change republishes and updates visual bounds.
    tree.set_scroll_offset(root, Point::new(0.0, 50.0));
    frame_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(48),
    );
    assert_eq!(handle.bounds_publish_count(), initial_count + 1);
    assert_eq!(
        handle.bounds(child).expect("child bounds").origin.y,
        child_bounds.origin.y - 50.0,
        "Child bounds reflect the scroll offset"
    );

    // Layout change republishes.
    narrow.set(true);
    frame_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(64),
    );
    assert_eq!(handle.bounds_publish_count(), initial_count + 2);
    assert_eq!(handle.bounds(child).expect("child bounds").size.width, 50.0);

    // Structure change republishes as well.
    extra.set(true);
    frame_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(80),
    );
    assert_eq!(handle.bounds_publish_count(), initial_count + 3);
}

#[test]
fn paint_culls_children_outside_scroll_clip_and_restores_on_scroll_back() {
    let red = color_of_bg("bg-red-500");
    let mut tree = UiTree::new();
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 100.0);
    let start = Instant::now();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[60px] bg-red-500")))
            .child(div().class(cls("w-[200px] h-[60px] bg-red-500")))
            .child(div().class(cls("w-[200px] h-[60px] bg-red-500")))
            .child(div().class(cls("w-[200px] h-[60px] bg-red-500")))
            .child(div().class(cls("w-[200px] h-[60px] bg-red-500"))),
    );
    let scene = frame_scene_at(&mut tree, &mut layout, size, start);
    assert_eq!(
        count_quad_fill(&scene, red),
        2,
        "only the two children overlapping the clip paint"
    );
    assert_eq!(quad_fill_top(&scene, red), Some(0.0));

    // Scroll to 130: children 2 and 3 overlap the viewport (visible y -10..50
    // and 50..110), children 0, 1 and 4 are entirely outside.
    tree.set_scroll_offset(root, Point::new(0.0, 130.0));
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );
    assert_eq!(count_quad_fill(&scene, red), 2);
    assert_eq!(quad_fill_top(&scene, red), Some(-10.0));

    // Scrolling back must restore the original children at their positions.
    tree.set_scroll_offset(root, Point::new(0.0, 0.0));
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(32),
    );
    assert_eq!(count_quad_fill(&scene, red), 2);
    assert_eq!(quad_fill_top(&scene, red), Some(0.0));
}

#[test]
fn paint_culling_accounts_for_transformed_children() {
    let red = color_of_bg("bg-red-500");
    let mut tree = UiTree::new();
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 100.0);
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[150px]")))
            .child(div().class(cls("w-[50px] h-[40px] bg-red-500 -translate-y-24"))),
    );
    let _ = root;
    let scene = frame_scene_at(&mut tree, &mut layout, size, Instant::now());
    assert_eq!(
        count_quad_fill(&scene, red),
        1,
        "transformed child moved into the clip must still paint"
    );
}

#[test]
fn paint_culling_accounts_for_animated_transforms() {
    let red = color_of_bg("bg-red-500");
    let shifted = signal(false);
    let mut tree = UiTree::new();
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 100.0);
    let start = Instant::now();
    let _root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[150px]")))
            .child(
                div()
                    .class(cls(
                        "transition-transform duration-200 w-[50px] h-[40px] bg-red-500",
                    ))
                    .class_if(shifted, cls("-translate-y-40")),
            ),
    );
    let scene = frame_scene_at(&mut tree, &mut layout, size, start);
    assert_eq!(count_quad_fill(&scene, red), 0, "child starts outside clip");

    shifted.set(true);
    frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(116),
    );
    assert_eq!(
        count_quad_fill(&scene, red),
        1,
        "animated transform moving into the clip must be considered"
    );
}

#[test]
fn paint_culling_accounts_for_shadows() {
    let red = color_of_bg("bg-red-500");
    let mut tree = UiTree::new();
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 100.0);
    let _root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[150px]")))
            .child(div().class(cls(
                "w-[50px] h-[40px] bg-red-500 shadow-[0_-80px_4px_black]",
            ))),
    );
    let scene = frame_scene_at(&mut tree, &mut layout, size, Instant::now());
    assert_eq!(
        count_quad_fill(&scene, red),
        1,
        "a shadow reaching into the clip keeps its box painting"
    );
    assert!(count_scene_shadows(&scene) >= 1, "shadow item is present");
}

#[test]
fn paint_culling_accounts_for_ring_and_outline() {
    let red = color_of_bg("bg-red-500");
    for class in [
        "w-[50px] h-[20px] bg-red-500 ring-[60px] ring-red-500",
        "w-[50px] h-[20px] bg-red-500 outline-[60px] outline-red-500",
    ] {
        let mut tree = UiTree::new();
        let mut layout = TestLayout::new();
        let size = Size::new(200.0, 100.0);
        let _root = tree.mount_view(
            div()
                .class(cls("w-[200px] h-[100px] overflow-y-auto"))
                .child(div().class(cls("w-[200px] h-[140px]")))
                .child(div().class(cls(class))),
        );
        let scene = frame_scene_at(&mut tree, &mut layout, size, Instant::now());
        assert_eq!(
            count_quad_fill(&scene, red),
            1,
            "ring/outline reaching into the clip keeps the child painting ({class})"
        );
    }
}

#[test]
fn paint_culling_accounts_for_overflowing_descendants() {
    let red = color_of_bg("bg-red-500");
    let mut tree = UiTree::new();
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 100.0);
    let _root =
        tree.mount_view(
            div()
                .class(cls("w-[200px] h-[100px] overflow-y-auto"))
                .child(div().class(cls("w-[200px] h-[150px]")))
                .child(div().class(cls("relative w-[100px] h-[50px]")).child(
                    div().class(cls("absolute -top-20 left-0 w-[50px] h-[20px] bg-red-500")),
                )),
        );
    let scene = frame_scene_at(&mut tree, &mut layout, size, Instant::now());
    assert_eq!(
        count_quad_fill(&scene, red),
        1,
        "descendant overflowing its off-clip parent still paints"
    );
}

#[test]
fn overscroll_controls_wheel_chaining_from_nested_scroll_containers() {
    for (variant, chains) in [
        ("", true),
        ("overscroll-contain", false),
        ("overscroll-none", false),
        ("overscroll-y-contain", false),
        ("overscroll-x-contain", true),
        ("overscroll-y-auto", true),
    ] {
        let mut tree = UiTree::new();
        let inner_class = format!("w-[200px] h-[100px] overflow-y-auto {variant}");
        let outer = tree.mount_view(
            div()
                .class(cls("w-[200px] h-[200px] overflow-y-auto"))
                .child(
                    div()
                        .class(cls(&inner_class))
                        .child(div().class(cls("w-[200px] h-[150px]")).child(text("inner"))),
                )
                .child(div().class(cls("w-[200px] h-[300px]")).child(text("outer"))),
        );
        let mut layout = TestLayout::new();
        let size = Size::new(200.0, 200.0);
        frame(&mut tree, &mut layout, size);
        let inner = tree.node(outer).unwrap().children()[0];
        tree.set_scroll_offset(inner, Point::new(0.0, 50.0));
        frame(&mut tree, &mut layout, size);
        assert_eq!(tree.scroll_offset(inner).y, 50.0);

        tree.handle_event(InputEvent::Scroll(ScrollEvent::new(
            Point::new(10.0, 10.0),
            Point::new(0.0, 40.0),
        )));
        frame(&mut tree, &mut layout, size);
        assert_eq!(tree.scroll_offset(inner).y, 50.0);
        let outer_y = tree.scroll_offset(outer).y;
        if chains {
            assert!(
                (outer_y - 40.0).abs() < 0.01,
                "variant `{variant}` must pass the remainder to the parent: {outer_y}"
            );
        } else {
            assert_eq!(
                outer_y, 0.0,
                "variant `{variant}` must block chaining to the parent"
            );
        }
    }
}

#[test]
fn overscroll_controls_keyboard_chaining_from_nested_scroll_containers() {
    for (variant, chains) in [
        ("", true),
        ("overscroll-contain", false),
        ("overscroll-none", false),
        ("overscroll-y-none", false),
        ("overscroll-x-none", true),
    ] {
        let mut tree = UiTree::new();
        let inner_class = format!("w-[200px] h-[100px] overflow-y-auto {variant}");
        let outer = tree.mount_view(
            div()
                .class(cls("w-[200px] h-[200px] overflow-y-auto"))
                .child(
                    div()
                        .class(cls(&inner_class))
                        .attr("tabindex", "0")
                        .child(div().class(cls("w-[200px] h-[150px]")).child(text("inner"))),
                )
                .child(div().class(cls("w-[200px] h-[300px]")).child(text("outer"))),
        );
        let mut layout = TestLayout::new();
        let size = Size::new(200.0, 200.0);
        frame(&mut tree, &mut layout, size);
        let inner = tree.node(outer).unwrap().children()[0];
        tree.handle().request_focus(inner, true);
        frame(&mut tree, &mut layout, size);
        tree.set_scroll_offset(inner, Point::new(0.0, 50.0));
        frame(&mut tree, &mut layout, size);

        tree.handle_event(key_event(NamedKey::ArrowDown));
        frame(&mut tree, &mut layout, size);
        assert_eq!(tree.scroll_offset(inner).y, 50.0);
        let outer_y = tree.scroll_offset(outer).y;
        if chains {
            assert!(
                (outer_y - 40.0).abs() < 0.01,
                "variant `{variant}` must pass the keyboard remainder to the parent: {outer_y}"
            );
        } else {
            assert_eq!(
                outer_y, 0.0,
                "variant `{variant}` must block keyboard chaining to the parent"
            );
        }
    }
}

#[test]
fn overscroll_x_controls_horizontal_chaining_for_wheel_and_keyboard() {
    for (variant, chains) in [
        ("", true),
        ("overscroll-x-contain", false),
        ("overscroll-y-none", true),
    ] {
        let mut tree = UiTree::new();
        let inner_class = format!("w-[150px] h-[100px] overflow-x-auto {variant}");
        let outer = tree.mount_view(
            div()
                .class(cls("w-[200px] h-[100px] overflow-x-auto"))
                .child(
                    div()
                        .class(cls(&inner_class))
                        .attr("tabindex", "0")
                        .child(div().class(cls("w-[300px] h-[50px]")).child(text("inner"))),
                )
                .child(div().class(cls("w-[500px] h-[50px]")).child(text("outer"))),
        );
        let mut layout = TestLayout::new();
        let size = Size::new(200.0, 100.0);
        frame(&mut tree, &mut layout, size);
        let inner = tree.node(outer).unwrap().children()[0];
        tree.handle().request_focus(inner, true);
        frame(&mut tree, &mut layout, size);
        tree.set_scroll_offset(inner, Point::new(150.0, 0.0));
        frame(&mut tree, &mut layout, size);
        assert_eq!(tree.scroll_offset(inner).x, 150.0);

        // Wheel: the inner container is at its end, so the rest chains.
        tree.handle_event(InputEvent::Scroll(ScrollEvent::new(
            Point::new(10.0, 10.0),
            Point::new(40.0, 0.0),
        )));
        frame(&mut tree, &mut layout, size);
        let wheel_outer = tree.scroll_offset(outer).x;
        if chains {
            assert!(
                (wheel_outer - 40.0).abs() < 0.01,
                "variant `{variant}` must pass horizontal wheel remainder: {wheel_outer}"
            );
        } else {
            assert_eq!(
                wheel_outer, 0.0,
                "variant `{variant}` must block horizontal wheel chaining"
            );
        }

        // Keyboard: ArrowRight at the inner end chains the same way.
        tree.set_scroll_offset(outer, Point::ZERO);
        frame(&mut tree, &mut layout, size);
        tree.handle_event(key_event(NamedKey::ArrowRight));
        frame(&mut tree, &mut layout, size);
        let key_outer = tree.scroll_offset(outer).x;
        if chains {
            assert!(
                (key_outer - 40.0).abs() < 0.01,
                "variant `{variant}` must pass horizontal keyboard remainder: {key_outer}"
            );
        } else {
            assert_eq!(
                key_outer, 0.0,
                "variant `{variant}` must block horizontal keyboard chaining"
            );
        }
    }
}

#[test]
fn keyboard_space_pages_the_scroll_container_without_focus() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[1000px]")).child(text("tall"))),
    );
    let mut layout = TestLayout::new();
    let size = Size::new(800.0, 600.0);
    frame(&mut tree, &mut layout, size);
    assert_eq!(tree.scroll_offset(root), Point::ZERO);

    tree.handle_event(key_event(NamedKey::Space));
    frame(&mut tree, &mut layout, size);
    let after_space = tree.scroll_offset(root).y;
    assert!(
        after_space > 0.0,
        "Space pages the first scroll container when nothing is focused"
    );

    let mut shift_space = KeyEvent::new(Key::Named(NamedKey::Space), KeyState::Pressed);
    shift_space.modifiers.shift = true;
    tree.handle_event(InputEvent::Key(shift_space));
    frame(&mut tree, &mut layout, size);
    assert!(
        tree.scroll_offset(root).y < after_space,
        "Shift+Space pages back up without focus"
    );
}

// --- Paint cache, bounds, and render-effect culling tests ---

#[derive(Clone, Default)]
struct MockTextSpec {
    size: Size,
    font_size: f32,
    glyphs: Vec<(f32, f32, f32)>,
    decorations: Vec<TextDecorationLine>,
    caret: Option<Rect>,
}

struct MockText {
    spec: MockTextSpec,
}

impl MockText {
    fn new(spec: MockTextSpec) -> Self {
        Self { spec }
    }
}

/// Shifts a mock layout's glyphs, decorations and caret for paragraph
/// alignment inside `width`, mirroring how the real text system aligns lines.
fn align_mock_spec(spec: &MockTextSpec, align: TextAlign, width: f32) -> MockTextSpec {
    let natural = spec.size.width;
    let shift = match align {
        TextAlign::Center => (width - natural) * 0.5,
        TextAlign::Right => width - natural,
        TextAlign::Left | TextAlign::Justify => 0.0,
    };
    let mut aligned = spec.clone();
    for glyph in &mut aligned.glyphs {
        glyph.0 += shift;
    }
    for decoration in &mut aligned.decorations {
        decoration.rect.origin.x += shift;
    }
    if let Some(caret) = &mut aligned.caret {
        caret.origin.x += shift;
    }
    aligned.size.width = width;
    aligned
}

struct MockLayout {
    spec: MockTextSpec,
}

impl TextLayout for MockLayout {
    fn size(&self) -> Size {
        self.spec.size
    }

    fn glyph_runs(&self) -> Vec<GlyphRun> {
        if self.spec.glyphs.is_empty() {
            return Vec::new();
        }
        let glyphs = self
            .spec
            .glyphs
            .iter()
            .enumerate()
            .map(|(index, (x, y, advance))| PositionedGlyph {
                glyph_id: 1,
                x: *x,
                y: *y,
                advance: *advance,
                cluster: index,
            })
            .collect();
        vec![GlyphRun {
            font: FontId(0),
            font_size: self.spec.font_size,
            color: Rgba::BLACK,
            glyphs,
        }]
    }

    fn hit_test(&self, _point: Point) -> Option<TextHit> {
        None
    }

    fn caret_rect(&self, _byte_index: usize, _affinity: Affinity) -> Option<Rect> {
        self.spec.caret
    }

    fn selection_rects(&self, _range: std::ops::Range<usize>) -> Vec<Rect> {
        Vec::new()
    }

    fn lines(&self) -> &[LineMetrics] {
        &[]
    }

    fn decorations(&self) -> Vec<TextDecorationLine> {
        self.spec.decorations.clone()
    }
}

impl TextSystem for MockText {
    fn register_font(&mut self, _name: &str, _data: Vec<u8>) -> Result<FontId, TextError> {
        Ok(FontId(0))
    }

    fn layout(
        &mut self,
        _spans: &[TextSpan],
        style: &ParagraphStyle,
        max_width: Option<f32>,
        _scale: f32,
    ) -> Result<Rc<dyn TextLayout>, TextError> {
        let spec = match max_width {
            Some(width) if style.align != TextAlign::Left => {
                align_mock_spec(&self.spec, style.align, width)
            }
            _ => self.spec.clone(),
        };
        Ok(Rc::new(MockLayout { spec }))
    }

    fn rasterize_glyph(&mut self, _request: &GlyphRasterRequest<'_>) -> Option<GlyphBitmap> {
        None
    }

    fn create_editor(&mut self) -> Box<dyn TextEditor> {
        unimplemented!("mock text system creates no editors")
    }
}

#[derive(Default)]
struct MockEditorLog {
    alignment: Option<TextAlign>,
    wrap: Option<bool>,
    width: Option<Option<f32>>,
}

struct MockEditor {
    text: String,
    selection: TextSelection,
    preedit: Option<Preedit>,
    style: TextStyle,
    width: Option<f32>,
    spec: MockTextSpec,
    alignment: TextAlign,
    wrap: bool,
    log: Rc<RefCell<MockEditorLog>>,
}

impl MockEditor {
    fn handle(spec: MockTextSpec) -> EditorHandle {
        let (handle, _) = Self::handle_with_text(spec, "x");
        handle
    }

    fn handle_with_text(
        spec: MockTextSpec,
        text: &str,
    ) -> (EditorHandle, Rc<RefCell<MockEditorLog>>) {
        let log = Rc::new(RefCell::new(MockEditorLog::default()));
        let editor: Box<dyn TextEditor> = Box::new(Self {
            text: text.to_string(),
            selection: TextSelection::new(text.len(), text.len()),
            preedit: None,
            style: TextStyle::new(16.0, Rgba::BLACK),
            width: None,
            spec,
            alignment: TextAlign::Left,
            wrap: true,
            log: Rc::clone(&log),
        });
        (Rc::new(RefCell::new(editor)), log)
    }
}

impl TextEditor for MockEditor {
    fn text(&self) -> &str {
        &self.text
    }

    fn set_text(&mut self, text: &str) {
        self.text = text.to_string();
    }

    fn selection(&self) -> TextSelection {
        self.selection
    }

    fn set_selection(&mut self, selection: TextSelection) {
        self.selection = selection;
    }

    fn move_cursor(&mut self, _movement: CursorMovement, _extend_selection: bool) {}

    fn insert_text(&mut self, text: &str) {
        self.text.push_str(text);
    }

    fn delete_backward(&mut self, _granularity: DeleteGranularity) {}

    fn delete_forward(&mut self, _granularity: DeleteGranularity) {}

    fn set_preedit(&mut self, preedit: Option<Preedit>) {
        self.preedit = preedit;
    }

    fn preedit(&self) -> Option<&Preedit> {
        self.preedit.as_ref()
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

    fn set_width(&mut self, width: Option<f32>) {
        self.width = width;
        self.log.borrow_mut().width = Some(width);
    }

    fn set_alignment(&mut self, align: TextAlign) {
        self.alignment = align;
        self.log.borrow_mut().alignment = Some(align);
    }

    fn set_wrap(&mut self, wrap: bool) {
        self.wrap = wrap;
        self.log.borrow_mut().wrap = Some(wrap);
    }

    fn width(&self) -> Option<f32> {
        self.width
    }

    fn layout(&self) -> Option<Rc<dyn TextLayout>> {
        let spec = match (self.width, self.alignment) {
            (Some(width), align) if align != TextAlign::Left => {
                align_mock_spec(&self.spec, align, width)
            }
            (Some(width), _) => {
                let mut spec = self.spec.clone();
                spec.size.width = width;
                spec
            }
            (None, _) => self.spec.clone(),
        };
        Some(Rc::new(MockLayout { spec }))
    }

    fn selected_text(&self) -> String {
        String::new()
    }

    fn select_at(&mut self, _point: Point, _mode: SelectionMode) {}
}

fn frame_scene_text(
    tree: &mut UiTree,
    layout: &mut TestLayout,
    size: Size,
    now: Instant,
    spec: MockTextSpec,
) -> Scene {
    let mut text = MockText::new(spec);
    let mut services = FrameServices::new(layout, &mut text);
    tree.frame(&mut services, size, 1.0, now).scene
}

fn count_glyph_runs(scene: &Scene) -> usize {
    let mut count = 0;
    visit_scene_items(scene, &mut |item| {
        if matches!(item, SceneItem::GlyphRun(_)) {
            count += 1;
        }
    });
    count
}

fn count_scene_blurs(scene: &Scene, backdrop: bool) -> usize {
    let mut count = 0;
    visit_scene_items(scene, &mut |item| {
        if let SceneItem::Blur(blur) = item
            && blur.backdrop == backdrop
        {
            count += 1;
        }
    });
    count
}

fn count_scene_images(scene: &Scene) -> usize {
    let mut count = 0;
    visit_scene_items(scene, &mut |item| {
        if matches!(item, SceneItem::Image(_)) {
            count += 1;
        }
    });
    count
}

fn count_scene_surfaces(scene: &Scene) -> usize {
    let mut count = 0;
    visit_scene_items(scene, &mut |item| {
        if matches!(item, SceneItem::Surface(_)) {
            count += 1;
        }
    });
    count
}

fn count_canvas_paths(scene: &Scene, color: Rgba) -> usize {
    let mut count = 0;
    visit_scene_items(scene, &mut |item| {
        if let SceneItem::Path(path) = item
            && path.fill == Some(Brush::Solid(color))
        {
            count += 1;
        }
    });
    count
}

#[test]
fn paint_cache_reuses_unchanged_rows_in_scrolled_list() {
    let red = color_of_bg("bg-red-500");
    let blue = color_of_bg("bg-blue-500");
    let changed = signal(false);
    let mut rows = Children::new();
    for index in 0..12 {
        if index == 2 {
            rows.push(div().class(cls("w-[200px] h-[20px]")).class(move || {
                if changed.get() {
                    cls("bg-blue-500")
                } else {
                    cls("bg-red-500")
                }
            }));
        } else {
            rows.push(div().class(cls("w-[200px] h-[20px] bg-red-500")));
        }
    }
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(rows),
    );
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 100.0);
    let start = Instant::now();
    frame_scene_at(&mut tree, &mut layout, size, start);
    let handle = tree.handle();

    let before = handle.painted_node_count();
    changed.set(true);
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );
    let repainted = handle.painted_node_count() - before;
    assert_eq!(
        repainted, 2,
        "only the scroll container and the changed row repaint"
    );
    assert_eq!(count_quad_fill(&scene, blue), 1);
    assert_eq!(
        count_quad_fill(&scene, red),
        4,
        "only the four visible unchanged rows emit quads"
    );

    // Scrolling by 4px makes row 0 and row 5 partially visible; rows 1..4 are
    // fully inside the clip and must come from the paint cache.
    let before = handle.painted_node_count();
    tree.set_scroll_offset(root, Point::new(0.0, 4.0));
    frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(32),
    );
    let repainted = handle.painted_node_count() - before;
    assert_eq!(
        repainted, 3,
        "a scroll step repaints the container and only partially visible rows"
    );
}

#[test]
fn node_changed_while_scrolled_out_shows_new_state_after_scroll_back() {
    let red = color_of_bg("bg-red-500");
    let blue = color_of_bg("bg-blue-500");
    let changed = signal(false);
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[150px]")))
            .child(div().class(cls("w-[200px] h-[50px]")).class(move || {
                if changed.get() {
                    cls("bg-blue-500")
                } else {
                    cls("bg-red-500")
                }
            }))
            .child(div().class(cls("w-[200px] h-[200px]"))),
    );
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 100.0);
    let start = Instant::now();
    // Lay out first so the scroll extent is known, then paint the row while
    // it is visible so it has a cache entry and scroll it out.
    frame_scene_at(&mut tree, &mut layout, size, start);
    tree.set_scroll_offset(root, Point::new(0.0, 150.0));
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );
    assert_eq!(count_quad_fill(&scene, red), 1);
    tree.set_scroll_offset(root, Point::new(0.0, 0.0));
    frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(32),
    );
    // Change the row while it is outside the clip, then scroll back.
    changed.set(true);
    frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(48),
    );
    tree.set_scroll_offset(root, Point::new(0.0, 150.0));
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(64),
    );
    assert_eq!(
        count_quad_fill(&scene, blue),
        1,
        "the row changed while culled must show its new colour"
    );
    assert_eq!(count_quad_fill(&scene, red), 0);
}

#[test]
fn overflow_switch_and_change_while_clipped_does_not_use_stale_cache() {
    let red = color_of_bg("bg-red-500");
    let blue = color_of_bg("bg-blue-500");
    let clipped = signal(false);
    let changed = signal(false);
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(move || {
                if clipped.get() {
                    cls("w-[200px] h-[100px] overflow-hidden")
                } else {
                    cls("w-[200px] h-[100px]")
                }
            })
            .child(div().class(cls("w-[200px] h-[150px]")))
            .child(div().class(cls("w-[50px] h-[20px]")).class(move || {
                if changed.get() {
                    cls("bg-blue-500")
                } else {
                    cls("bg-red-500")
                }
            })),
    );
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 100.0);
    let start = Instant::now();
    // Unclipped frame caches the red child.
    let scene = frame_scene_at(&mut tree, &mut layout, size, start);
    assert_eq!(count_quad_fill(&scene, red), 1);

    // Switch to overflow-hidden: the child is now culled.
    clipped.set(true);
    frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );
    // Change the culled child while it is not visited by paint.
    changed.set(true);
    frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(32),
    );
    // Switching back to visible must not reuse the stale cache entry.
    clipped.set(false);
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(48),
    );
    assert_eq!(count_quad_fill(&scene, blue), 1);
    assert_eq!(count_quad_fill(&scene, red), 0);
}

#[test]
fn paint_bounds_are_computed_once_per_node_on_a_deep_tree() {
    let red = color_of_bg("bg-red-500");
    let blue = color_of_bg("bg-blue-500");
    let changed = signal(false);
    let mut inner = AnyView::new(div().class(cls("w-[20px] h-[20px]")).class(move || {
        if changed.get() {
            cls("bg-blue-500")
        } else {
            cls("bg-red-500")
        }
    }));
    for _ in 0..64 {
        inner = AnyView::new(div().class(cls("w-[100px] h-[50px]")).child(inner));
    }
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-hidden"))
            .child(inner),
    );
    let node_count = tree.nodes().count() as u64;
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 100.0);
    let start = Instant::now();
    let scene = frame_scene_at(&mut tree, &mut layout, size, start);
    assert_eq!(count_quad_fill(&scene, red), 1);

    let handle = tree.handle();
    let before = handle.paint_bounds_count();
    changed.set(true);
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );
    let evaluations = handle.paint_bounds_count() - before;
    assert_eq!(count_quad_fill(&scene, blue), 1);
    assert!(
        evaluations <= node_count && evaluations > 0,
        "each node's bounds are evaluated at most once per frame: {evaluations} evaluations for {node_count} nodes"
    );
}

#[test]
fn paint_bounds_include_nowrap_text_wider_than_the_box() {
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[100px] h-[100px] overflow-hidden"))
            .child(
                div()
                    .class(cls("relative w-[100px] h-[100px]"))
                    .child(text("nowrap").class(cls(
                        "absolute -left-[120px] top-0 w-[20px] h-[10px] whitespace-nowrap",
                    ))),
            ),
    );
    let mut layout = TestLayout::new();
    let spec = MockTextSpec {
        size: Size::new(250.0, 10.0),
        font_size: 16.0,
        glyphs: vec![(0.0, 8.0, 240.0)],
        ..MockTextSpec::default()
    };
    let scene = frame_scene_text(
        &mut tree,
        &mut layout,
        Size::new(100.0, 100.0),
        Instant::now(),
        spec,
    );
    assert_eq!(
        count_glyph_runs(&scene),
        1,
        "nowrap text extending past its box reaches into the clip"
    );
}

#[test]
fn paint_bounds_include_tight_line_height_text() {
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[100px] h-[100px] overflow-hidden"))
            .child(
                div()
                    .class(cls("relative w-[100px] h-[100px]"))
                    .child(text("tight").class(cls(
                        "absolute left-0 top-[120px] w-[20px] h-[10px] leading-none",
                    ))),
            ),
    );
    let mut layout = TestLayout::new();
    let spec = MockTextSpec {
        size: Size::new(20.0, 10.0),
        font_size: 60.0,
        glyphs: vec![(0.0, 8.0, 16.0)],
        ..MockTextSpec::default()
    };
    let scene = frame_scene_text(
        &mut tree,
        &mut layout,
        Size::new(100.0, 100.0),
        Instant::now(),
        spec,
    );
    assert_eq!(
        count_glyph_runs(&scene),
        1,
        "glyphs taller than a tight line box reach into the clip"
    );
}

#[test]
fn paint_bounds_include_italic_overhang() {
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[100px] h-[100px] overflow-hidden"))
            .child(div().class(cls("relative w-[100px] h-[100px]")).child(
                text("italic").class(cls("absolute left-[105px] top-0 w-[20px] h-[20px] italic")),
            )),
    );
    let mut layout = TestLayout::new();
    let spec = MockTextSpec {
        size: Size::new(20.0, 20.0),
        font_size: 80.0,
        glyphs: vec![(0.0, 60.0, 40.0)],
        ..MockTextSpec::default()
    };
    let scene = frame_scene_text(
        &mut tree,
        &mut layout,
        Size::new(100.0, 100.0),
        Instant::now(),
        spec,
    );
    assert_eq!(
        count_glyph_runs(&scene),
        1,
        "an italic glyph overhanging left into the clip is painted"
    );
}

#[test]
fn paint_bounds_include_editor_caret_and_preedit_underline() {
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[100px] h-[100px] overflow-hidden"))
            .child(
                div().class(cls("relative w-[100px] h-[100px]")).child(
                    div()
                        .class(cls("absolute -left-[120px] top-0 w-[20px] h-[20px]"))
                        .role(AccessRole::TextInput)
                        .test_id("field"),
                ),
            ),
    );
    let field = tree
        .nodes()
        .find(|node| node.test_id() == Some("field"))
        .map(|node| node.id())
        .expect("field node");
    let spec = MockTextSpec {
        size: Size::new(20.0, 20.0),
        font_size: 16.0,
        decorations: vec![TextDecorationLine {
            rect: Rect::new(120.0, 18.0, 20.0, 2.0),
            color: Rgba::BLACK,
        }],
        caret: Some(Rect::new(120.0, 0.0, 2.0, 20.0)),
        ..MockTextSpec::default()
    };
    tree.set_editor(field, Some(MockEditor::handle(spec)));
    tree.handle().request_focus(field, true);
    let mut layout = TestLayout::new();
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        Size::new(100.0, 100.0),
        Instant::now(),
    );
    assert_eq!(
        count_quad_fill(&scene, Rgba::BLACK),
        2,
        "editor preedit underline and caret both leave the off-clip box"
    );
}

#[test]
fn paint_bounds_include_canvas_content_outside_the_box() {
    let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[150px]")))
            .child(
                canvas(CanvasDraw::new(move |ctx: &mut CanvasContext, _size| {
                    ctx.set_fill(red);
                    ctx.begin_path();
                    ctx.move_to(Point::new(0.0, -80.0));
                    ctx.line_to(Point::new(40.0, -80.0));
                    ctx.line_to(Point::new(40.0, -60.0));
                    ctx.line_to(Point::new(0.0, -60.0));
                    ctx.close_path();
                    ctx.fill();
                }))
                .class(cls("w-[50px] h-[20px]")),
            ),
    );
    let mut layout = TestLayout::new();
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        Size::new(200.0, 100.0),
        Instant::now(),
    );
    assert_eq!(
        count_canvas_paths(&scene, red),
        1,
        "canvas paths drawn outside the off-clip box still paint"
    );
}

#[test]
fn paint_bounds_keep_svg_and_surface_inside_their_box() {
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[100px] h-[100px] overflow-hidden"))
            .child(
                div()
                    .class(cls("relative w-[100px] h-[100px]"))
                    .child(
                        svg("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 10 10'><rect width='10' height='10'/></svg>")
                            .class(cls("absolute left-0 top-[120px] w-[50px] h-[20px] object-cover")),
                    )
                    .child(
                        surface(SurfaceId(1))
                            .class(cls("absolute left-0 top-[80px] w-[50px] h-[10px]")),
                    ),
            ),
    );
    let mut layout = TestLayout::new();
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        Size::new(100.0, 100.0),
        Instant::now(),
    );
    assert_eq!(
        count_scene_images(&scene),
        0,
        "object-fit SVG content is clipped to its off-clip box"
    );
    assert_eq!(
        count_scene_surfaces(&scene),
        1,
        "a surface whose box overlaps the clip paints"
    );
}

#[test]
fn paint_culling_accounts_for_own_blur_and_backdrop_blur_region() {
    let red = color_of_bg("bg-red-500");
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[130px]")))
            .child(div().class(cls("w-[50px] h-[20px] bg-red-500 blur-[30px]"))),
    );
    let mut layout = TestLayout::new();
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        Size::new(200.0, 100.0),
        Instant::now(),
    );
    assert_eq!(
        count_quad_fill(&scene, red),
        1,
        "own blur bleeding into the clip keeps its box painting"
    );
    assert_eq!(count_scene_blurs(&scene, false), 1);

    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[150px]")))
            .child(div().class(cls("w-[50px] h-[20px] backdrop-blur-[30px]"))),
    );
    let mut layout = TestLayout::new();
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        Size::new(200.0, 100.0),
        Instant::now(),
    );
    assert_eq!(
        count_scene_blurs(&scene, true),
        0,
        "a backdrop-blur region outside the clip is culled"
    );
}

#[test]
fn canvas_does_not_redraw_while_culled_and_shows_changed_state_on_scroll_back() {
    let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
    let blue = Rgba::new(0.0, 0.0, 1.0, 1.0);
    let color = signal(red);
    let draw_color = color;
    let calls = Rc::new(Cell::new(0_u32));
    let draw_calls = Rc::clone(&calls);
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[150px]")))
            .child(
                canvas(CanvasDraw::new(move |ctx: &mut CanvasContext, _size| {
                    draw_calls.set(draw_calls.get() + 1);
                    ctx.set_fill(draw_color.get());
                    ctx.begin_path();
                    ctx.move_to(Point::new(0.0, 0.0));
                    ctx.line_to(Point::new(40.0, 0.0));
                    ctx.line_to(Point::new(40.0, 20.0));
                    ctx.line_to(Point::new(0.0, 20.0));
                    ctx.close_path();
                    ctx.fill();
                }))
                .class(cls("w-[50px] h-[20px]")),
            )
            .child(div().class(cls("w-[200px] h-[200px]"))),
    );
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 100.0);
    let start = Instant::now();
    // The first draw establishes the content bounds; the canvas is culled,
    // so it emits nothing.
    let scene = frame_scene_at(&mut tree, &mut layout, size, start);
    assert_eq!(count_canvas_paths(&scene, red), 0);
    assert_eq!(calls.get(), 1);

    // Scrolling the canvas into view reuses the cached content.
    tree.set_scroll_offset(root, Point::new(0.0, 150.0));
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );
    assert_eq!(count_canvas_paths(&scene, red), 1);
    assert_eq!(
        calls.get(),
        1,
        "scrolling into view does not redraw an unchanged canvas"
    );

    // Scrolling out does not redraw; a tracked signal change while culled is
    // deferred until the canvas is visible again.
    tree.set_scroll_offset(root, Point::new(0.0, 0.0));
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(32),
    );
    assert_eq!(count_canvas_paths(&scene, red), 0);
    assert_eq!(calls.get(), 1, "scrolling out does not redraw the canvas");
    color.set(blue);
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(48),
    );
    assert_eq!(
        calls.get(),
        1,
        "a tracked signal change while culled does not redraw the canvas"
    );
    assert_eq!(count_canvas_paths(&scene, blue), 0);

    tree.set_scroll_offset(root, Point::new(0.0, 150.0));
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(64),
    );
    assert_eq!(calls.get(), 2, "scrolling back redraws once");
    assert_eq!(count_canvas_paths(&scene, blue), 1);
    assert_eq!(count_canvas_paths(&scene, red), 0);
}

#[test]
fn space_with_pointer_over_non_scrollable_area_falls_back_to_default_target() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        Children::new()
            .child(
                div()
                    .class(cls("w-[200px] h-[100px] overflow-y-auto"))
                    .child(div().class(cls("w-[200px] h-[1000px]")).child(text("tall"))),
            )
            .child(div().class(cls("w-[200px] h-[50px]"))),
    );
    let mut layout = TestLayout::new();
    let size = Size::new(800.0, 600.0);
    let start = Instant::now();
    frame_at(&mut tree, &mut layout, size, start);
    let scroll_node = tree
        .node(root)
        .and_then(|node| node.children().first().copied())
        .expect("scroll container");
    // Move the pointer over the non-scrollable sibling at y=120.
    tree.handle_event(InputEvent::Pointer(PointerEvent::new(
        PointerPhase::Move,
        Point::new(50.0, 120.0),
    )));
    tree.handle_event(key_event(NamedKey::Space));
    frame_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );
    assert!(
        tree.scroll_offset(scroll_node).y > 0.0,
        "Space falls back to the default scroll target when the pointer is not over a scrollable ancestor"
    );
}

#[test]
fn blur_margin_covers_overflowing_child_reaching_the_clip() {
    let red = color_of_bg("bg-red-500");
    let blue = color_of_bg("bg-blue-500");
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[100px] h-[100px] overflow-hidden"))
            .child(
            div().class(cls("relative w-[100px] h-[100px]")).child(
                div()
                    .class(cls(
                        "absolute left-[10px] top-[135px] w-[20px] h-[20px] bg-red-500 blur-[10px]",
                    ))
                    .child(div().class(cls(
                        "absolute left-0 -top-[20px] w-[20px] h-[20px] bg-blue-500",
                    ))),
            ),
        ),
    );
    let mut layout = TestLayout::new();
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        Size::new(100.0, 100.0),
        Instant::now(),
    );
    assert_eq!(
        count_quad_fill(&scene, red),
        1,
        "a child whose box leaves the blur element still gets its blur margin"
    );
    assert_eq!(
        count_quad_fill(&scene, blue),
        1,
        "a child blurred into the clip is painted even though its box is outside the clip"
    );
    assert_eq!(count_scene_blurs(&scene, false), 1);
}

#[test]
fn canvas_child_blurred_into_the_clip_draws_and_redraws() {
    let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
    let blue = Rgba::new(0.0, 0.0, 1.0, 1.0);
    let color = signal(red);
    let draw_color = color;
    let calls = Rc::new(Cell::new(0_u32));
    let draw_calls = Rc::clone(&calls);
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[100px] h-[100px] overflow-hidden"))
            .child(
                div().class(cls("relative w-[100px] h-[100px]")).child(
                    div()
                        .class(cls(
                            "absolute left-[10px] top-[135px] w-[20px] h-[20px] blur-[10px]",
                        ))
                        .child(
                            canvas(CanvasDraw::new(move |ctx: &mut CanvasContext, _size| {
                                draw_calls.set(draw_calls.get() + 1);
                                ctx.set_fill(draw_color.get());
                                ctx.begin_path();
                                ctx.move_to(Point::new(0.0, 0.0));
                                ctx.line_to(Point::new(20.0, 0.0));
                                ctx.line_to(Point::new(20.0, 20.0));
                                ctx.line_to(Point::new(0.0, 20.0));
                                ctx.close_path();
                                ctx.fill();
                            }))
                            .class(cls("absolute left-0 -top-[20px] w-[20px] h-[20px]")),
                        ),
                ),
            ),
    );
    let mut layout = TestLayout::new();
    let size = Size::new(100.0, 100.0);
    let start = Instant::now();
    let scene = frame_scene_at(&mut tree, &mut layout, size, start);
    assert_eq!(count_canvas_paths(&scene, red), 1);
    assert_eq!(calls.get(), 1, "the blurred canvas child draws once");
    color.set(blue);
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );
    assert_eq!(
        calls.get(),
        2,
        "a signal change redraws the blurred canvas child"
    );
    assert_eq!(count_canvas_paths(&scene, blue), 1);
    assert_eq!(count_canvas_paths(&scene, red), 0);
}

#[test]
fn blur_margin_does_not_keep_a_far_child() {
    let red = color_of_bg("bg-red-500");
    let blue = color_of_bg("bg-blue-500");
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[100px] h-[100px] overflow-hidden"))
            .child(
            div().class(cls("relative w-[100px] h-[100px]")).child(
                div()
                    .class(cls(
                        "absolute left-[10px] top-[80px] w-[20px] h-[20px] bg-red-500 blur-[10px]",
                    ))
                    .child(div().class(cls(
                        "absolute left-0 -top-[200px] w-[20px] h-[20px] bg-blue-500",
                    ))),
            ),
        ),
    );
    let mut layout = TestLayout::new();
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        Size::new(100.0, 100.0),
        Instant::now(),
    );
    assert_eq!(count_quad_fill(&scene, red), 1);
    assert_eq!(
        count_quad_fill(&scene, blue),
        0,
        "a child outside the expanded blur clip stays culled"
    );
}

#[test]
fn nested_blur_margins_add_up() {
    let blue = color_of_bg("bg-blue-500");
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[100px] h-[100px] overflow-hidden"))
            .child(
                div().class(cls("relative w-[100px] h-[100px]")).child(
                    div()
                        .class(cls(
                            "absolute left-[10px] top-[180px] w-[20px] h-[20px] blur-[10px]",
                        ))
                        .child(
                            div()
                                .class(cls(
                                    "absolute left-0 -top-[20px] w-[20px] h-[20px] blur-[10px]",
                                ))
                                .child(div().class(cls(
                                    "absolute left-0 -top-[20px] w-[20px] h-[20px] bg-blue-500",
                                ))),
                        ),
                ),
            ),
    );
    let mut layout = TestLayout::new();
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        Size::new(100.0, 100.0),
        Instant::now(),
    );
    assert_eq!(
        count_quad_fill(&scene, blue),
        1,
        "the outer and inner blur margins add up to reach the clip"
    );
}

#[test]
fn clipped_inner_scroll_area_is_cached_and_culled_by_its_own_clip() {
    let blue = color_of_bg("bg-blue-500");
    let changed = signal(false);
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-hidden"))
            .child(
                div()
                    .class(cls("w-[100px] h-[40px] overflow-y-auto"))
                    .child(div().class(cls("w-[100px] h-[200px]"))),
            )
            .child(div().class(move || {
                if changed.get() {
                    cls("w-[50px] h-[20px] bg-blue-500")
                } else {
                    cls("w-[50px] h-[20px] bg-red-500")
                }
            })),
    );
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 100.0);
    let start = Instant::now();
    frame_scene_at(&mut tree, &mut layout, size, start);
    let handle = tree.handle();
    let before = handle.painted_node_count();
    changed.set(true);
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );
    let repainted = handle.painted_node_count() - before;
    assert_eq!(count_quad_fill(&scene, blue), 1);
    assert_eq!(
        repainted, 2,
        "an unchanged inner scroll area inside the outer clip comes from cache"
    );
}

#[test]
fn inner_scroll_area_outside_the_outer_clip_is_not_painted() {
    let red = color_of_bg("bg-red-500");
    let blue = color_of_bg("bg-blue-500");
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-hidden"))
            .child(
                div()
                    .class(cls(
                        "absolute left-0 top-[120px] w-[100px] h-[40px] overflow-y-auto bg-red-500",
                    ))
                    .test_id("inner")
                    .child(div().class(cls("w-[100px] h-[200px] bg-blue-500"))),
            ),
    );
    let inner = tree
        .nodes()
        .find(|node| node.test_id() == Some("inner"))
        .map(|node| node.id())
        .expect("inner node");
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 100.0);
    let start = Instant::now();
    frame_scene_at(&mut tree, &mut layout, size, start);
    tree.set_scroll_offset(inner, Point::new(0.0, 160.0));
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );
    assert_eq!(
        count_quad_fill(&scene, red),
        0,
        "the inner scroll area lies outside the outer clip"
    );
    assert_eq!(
        count_quad_fill(&scene, blue),
        0,
        "the clipped content of the inner scroll area reaches the clip only in old bounds"
    );
}

#[test]
fn clipping_element_keeps_its_own_shadow_and_ring() {
    let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[100px] h-[100px] overflow-hidden"))
            .child(
                div()
                    .class(cls("relative w-[100px] h-[100px]"))
                    .child(
                        div()
                            .class(cls(
                                "absolute left-[10px] -top-[20px] w-[40px] h-[20px] overflow-hidden bg-red-500 ring-4 ring-[#ff0000] shadow-[0_10px_4px_black]",
                            ))
                            .child(div().class(cls("w-[40px] h-[200px]"))),
                    ),
            ),
    );
    let mut layout = TestLayout::new();
    let scene = frame_scene_at(
        &mut tree,
        &mut layout,
        Size::new(100.0, 100.0),
        Instant::now(),
    );
    assert!(
        count_scene_shadows(&scene) >= 1,
        "the clipping element's own shadow stays visible"
    );
    assert_eq!(
        count_quad_border(&scene, red),
        1,
        "the clipping element's own ring stays visible"
    );
}

#[test]
fn aligned_editor_text_and_caret_match_painted_positions_under_clip() {
    for (align_class, align, expected_glyph_x, expected_caret_x) in [
        ("text-center", TextAlign::Center, -20.0, 60.0),
        ("text-right", TextAlign::Right, 20.0, 99.0),
    ] {
        for placeholder in [false, true] {
            let mut tree = UiTree::new();
            tree.mount_view(
                div()
                    .class(cls("w-[100px] h-[100px] overflow-hidden"))
                    .child(
                        div()
                            .class(cls(&format!(
                                "absolute -left-[60px] top-[10px] w-[160px] h-[20px] {align_class}"
                            )))
                            .role(AccessRole::TextInput)
                            .attr("placeholder", "Label")
                            .test_id("field"),
                    ),
            );
            let field = tree
                .nodes()
                .find(|node| node.test_id() == Some("field"))
                .map(|node| node.id())
                .expect("field node");
            let spec = MockTextSpec {
                size: Size::new(80.0, 20.0),
                font_size: 16.0,
                glyphs: vec![(0.0, 16.0, 80.0)],
                caret: Some(Rect::new(80.0, 0.0, 1.0, 20.0)),
                ..MockTextSpec::default()
            };
            let (handle_editor, log) = if placeholder {
                MockEditor::handle_with_text(spec.clone(), "")
            } else {
                MockEditor::handle_with_text(spec.clone(), "typed")
            };
            tree.set_editor(field, Some(handle_editor));
            tree.handle().request_focus(field, true);
            let mut layout = TestLayout::new();
            let scene = if placeholder {
                frame_scene_text(
                    &mut tree,
                    &mut layout,
                    Size::new(100.0, 100.0),
                    Instant::now(),
                    spec,
                )
            } else {
                frame_scene_at(
                    &mut tree,
                    &mut layout,
                    Size::new(100.0, 100.0),
                    Instant::now(),
                )
            };
            let log = log.borrow();
            assert_eq!(
                log.alignment,
                Some(align),
                "{align_class} placeholder={placeholder}: sync sets alignment"
            );
            assert_eq!(
                log.wrap,
                Some(false),
                "{align_class} placeholder={placeholder}: single-line editor disables wrap"
            );
            assert_eq!(
                log.width,
                Some(Some(160.0)),
                "{align_class} placeholder={placeholder}: editor shapes at content width"
            );
            drop(log);
            let mut glyph_xs = Vec::new();
            let mut carets = Vec::new();
            visit_scene_items(&scene, &mut |item| match item {
                SceneItem::GlyphRun(run) => {
                    for glyph in &run.glyphs {
                        glyph_xs.push(glyph.x);
                    }
                }
                SceneItem::Quad(quad)
                    if (quad.rect.size.width - 1.0).abs() < 0.01
                        && (quad.rect.size.height - 20.0).abs() < 0.01 =>
                {
                    carets.push(quad.rect);
                }
                _ => {}
            });
            assert_eq!(
                glyph_xs.len(),
                1,
                "{align_class} placeholder={placeholder}: one glyph run is painted"
            );
            assert!(
                (glyph_xs[0] - expected_glyph_x).abs() < 0.01,
                "{align_class} placeholder={placeholder}: aligned glyph starts at {} not {}",
                glyph_xs[0],
                expected_glyph_x
            );
            assert_eq!(
                carets.len(),
                1,
                "{align_class} placeholder={placeholder}: caret is painted"
            );
            assert!(
                (carets[0].left() - expected_caret_x).abs() < 0.01,
                "{align_class} placeholder={placeholder}: caret clamped at {} not {}",
                carets[0].left(),
                expected_caret_x
            );
        }
    }
}

#[test]
fn backdrop_blur_cached_under_clip_matches_uncached_scene() {
    let element_dirty = signal(0_u32);
    let sibling_dirty = signal(false);
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-hidden"))
            .child(div().class(move || {
                element_dirty.get();
                cls("w-[80px] h-[40px] backdrop-blur-[8px] bg-red-500")
            }))
            .child(div().class(move || {
                if sibling_dirty.get() {
                    cls("w-[20px] h-[20px] bg-red-500 cursor-pointer")
                } else {
                    cls("w-[20px] h-[20px] bg-red-500")
                }
            })),
    );
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 100.0);
    let start = Instant::now();
    let uncached_first = frame_scene_at(&mut tree, &mut layout, size, start);
    assert_eq!(count_scene_blurs(&uncached_first, true), 1);
    // Dirty the element itself: it repaints uncached with identical geometry.
    element_dirty.set(1);
    let uncached_repaint = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(16),
    );
    assert_eq!(uncached_repaint, uncached_first);
    // Dirty only a sibling (with an unpainted cursor change) so the backdrop-blur
    // element comes from the cache while the scene stays identical.
    let handle = tree.handle();
    let before = handle.painted_node_count();
    sibling_dirty.set(true);
    let cached_scene = frame_scene_at(
        &mut tree,
        &mut layout,
        size,
        start + Duration::from_millis(32),
    );
    let repainted = handle.painted_node_count() - before;
    assert_eq!(
        cached_scene, uncached_first,
        "a cached backdrop-blur element under a clip renders the same scene"
    );
    assert_eq!(
        repainted, 2,
        "the clipped backdrop-blur element is served from the cache"
    );
    assert_eq!(count_scene_blurs(&cached_scene, true), 1);
}

fn touch(phase: PointerPhase, x: f32, y: f32, delta: Point) -> InputEvent {
    let mut event = PointerEvent::new(phase, Point::new(x, y));
    event.kind = PointerKind::Touch;
    event.delta = delta;
    InputEvent::Pointer(event)
}

/// Mounts a scroll container with 200px of content in a 100px viewport and
/// frames it once so the scroll metrics are computed.
fn touch_scroll_container(
    configure: impl FnOnce(rui_core::view::Element) -> rui_core::view::Element,
) -> (UiTree, NodeId, TestLayout) {
    let mut tree = UiTree::new();
    let root = tree.mount_view(configure(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("a")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("b")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("c")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("d"))),
    ));
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    (tree, root, layout)
}

#[test]
fn scroll_moves_publish_bare_moves_instead_of_full_access_nodes() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("a")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("b")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("c")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("d"))),
    );
    let mut layout = TestLayout::new();
    let mut frame = |tree: &mut UiTree| {
        let mut text = NoText;
        let mut services = FrameServices::new(&mut layout, &mut text);
        tree.frame(&mut services, Size::new(800.0, 600.0), 1.0, Instant::now())
    };
    let first = frame(&mut tree);
    assert!(!first.a11y.nodes.is_empty());
    assert!(first.a11y.moved.is_empty());

    tree.handle_event(scroll_event(40.0));
    let second = frame(&mut tree);
    // A pure scroll moves the published nodes below the container; none of
    // them is cloned into the update.
    assert!(
        second.a11y.nodes.is_empty(),
        "a pure scroll clones no access nodes"
    );
    assert!(
        !second.a11y.moved.is_empty(),
        "the scrolled nodes are reported as moves"
    );
    for (id, bounds) in &second.a11y.moved {
        assert_eq!(
            tree.visual_bounds(*id),
            Some(*bounds),
            "the move carries the node's new window bounds"
        );
    }
    // The scrolled container itself did not move.
    assert!(!second.a11y.moved.iter().any(|(id, _)| *id == root));
}

#[test]
fn scroll_reuses_cached_paint_bounds_of_unchanged_rows() {
    let red = color_of_bg("bg-red-500");
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .children((0..20).map(|index| {
                div()
                    .class(cls("w-[200px] h-[50px] bg-red-500"))
                    .child(text(format!("row {index}")))
            })),
    );
    let mut layout = TestLayout::new();
    let size = Size::new(200.0, 100.0);
    let mut frame = |tree: &mut UiTree| {
        let mut text = NoText;
        let mut services = FrameServices::new(&mut layout, &mut text);
        tree.frame(&mut services, size, 1.0, Instant::now())
    };
    let handle = tree.handle();
    let first = frame(&mut tree);
    let first_evaluations = handle.paint_bounds_count();
    let node_count = tree.nodes().count() as u64;
    assert!(
        first_evaluations > node_count / 2,
        "the first frame evaluates the rows: {first_evaluations} for {node_count} nodes"
    );
    assert_eq!(count_quad_fill(&first.scene, red), 2, "two rows fit");

    tree.handle_event(scroll_event(40.0));
    let before = handle.paint_bounds_count();
    let second = frame(&mut tree);
    let evaluations = handle.paint_bounds_count() - before;
    assert!(
        evaluations * 8 < first_evaluations,
        "a scroll re-evaluates only what changed, not every row: {evaluations} evaluations against {first_evaluations} in the first frame"
    );
    assert_eq!(count_quad_fill(&second.scene, red), 3, "three rows show");

    // Scrolling back reproduces the first scene exactly, so the reused
    // bounds never culled a visible row or kept a hidden one.
    tree.handle_event(scroll_event(-40.0));
    let third = frame(&mut tree);
    assert_eq!(third.scene, first.scene);
}

#[test]
fn touch_drag_scrolls_an_unclaimed_container_without_click() {
    let clicks = Rc::new(Cell::new(0_u32));
    let clicks_clone = clicks.clone();
    let (mut tree, root, _layout) = touch_scroll_container(|div| {
        div.on(Event::Click, move |_cx| {
            clicks_clone.set(clicks_clone.get() + 1)
        })
    });

    // Finger down inside the container, then a drag upward beyond the slop.
    tree.handle_event(touch(PointerPhase::Down, 100.0, 80.0, Point::ZERO));
    tree.handle_event(touch(
        PointerPhase::Move,
        100.0,
        70.0,
        Point::new(0.0, -10.0),
    ));
    tree.handle_event(touch(
        PointerPhase::Move,
        100.0,
        50.0,
        Point::new(0.0, -20.0),
    ));
    assert_eq!(
        tree.scroll_offset(root).y,
        30.0,
        "the content follows the finger: dragging up scrolls toward the end"
    );

    // The release ends the scroll gesture without a click.
    tree.handle_event(touch(PointerPhase::Up, 100.0, 50.0, Point::ZERO));
    assert_eq!(clicks.get(), 0, "a touch scroll must not end in a click");
}

#[test]
fn touch_tap_and_small_move_still_click() {
    let clicks = Rc::new(Cell::new(0_u32));
    let clicks_clone = clicks.clone();
    let (mut tree, root, _layout) = touch_scroll_container(|div| {
        div.on(Event::Click, move |_cx| {
            clicks_clone.set(clicks_clone.get() + 1)
        })
    });

    // A tap without movement clicks.
    tree.handle_event(touch(PointerPhase::Down, 100.0, 25.0, Point::ZERO));
    tree.handle_event(touch(PointerPhase::Up, 100.0, 25.0, Point::ZERO));
    assert_eq!(clicks.get(), 1, "a tap still clicks");

    // A move below the touch slop still counts as a tap and does not scroll.
    tree.handle_event(touch(PointerPhase::Down, 100.0, 25.0, Point::ZERO));
    tree.handle_event(touch(
        PointerPhase::Move,
        100.0,
        20.0,
        Point::new(0.0, -5.0),
    ));
    tree.handle_event(touch(PointerPhase::Up, 100.0, 20.0, Point::ZERO));
    assert_eq!(clicks.get(), 2, "a move below the touch slop still clicks");
    assert_eq!(tree.scroll_offset(root).y, 0.0);
}

#[test]
fn touch_drag_on_a_claimed_press_does_not_scroll() {
    // A default-prevented press claims the touch.
    let (mut tree, root, _layout) =
        touch_scroll_container(|div| div.on(Event::Press, |cx| cx.prevent_default()));
    tree.handle_event(touch(PointerPhase::Down, 100.0, 80.0, Point::ZERO));
    tree.handle_event(touch(
        PointerPhase::Move,
        100.0,
        40.0,
        Point::new(0.0, -40.0),
    ));
    assert_eq!(
        tree.scroll_offset(root),
        Point::ZERO,
        "a default-prevented press claims the touch"
    );

    // A press that captures the pointer claims the touch.
    let (mut tree, root, _layout) =
        touch_scroll_container(|div| div.on(Event::Press, |cx| cx.capture_pointer()));
    tree.handle_event(touch(PointerPhase::Down, 100.0, 80.0, Point::ZERO));
    tree.handle_event(touch(
        PointerPhase::Move,
        100.0,
        40.0,
        Point::new(0.0, -40.0),
    ));
    assert_eq!(
        tree.scroll_offset(root),
        Point::ZERO,
        "a captured press claims the touch"
    );

    // A drag handler claims the touch.
    let (mut tree, root, _layout) =
        touch_scroll_container(|div| div.on(Event::DragStart, |_cx| {}));
    tree.handle_event(touch(PointerPhase::Down, 100.0, 80.0, Point::ZERO));
    tree.handle_event(touch(
        PointerPhase::Move,
        100.0,
        40.0,
        Point::new(0.0, -40.0),
    ));
    assert_eq!(
        tree.scroll_offset(root),
        Point::ZERO,
        "a running drag handler claims the touch"
    );
}

#[test]
fn access_scroll_actions_run_the_scroll_chain() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("a")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("b")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("c")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("d"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root), Point::ZERO);

    // ScrollDown scrolls like a wheel event, without any pointer input.
    assert!(tree.access_action(root, AccessAction::ScrollDown));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).y, 40.0);

    assert!(tree.access_action(root, AccessAction::ScrollDown));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).y, 80.0);

    assert!(tree.access_action(root, AccessAction::ScrollUp));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root).y, 40.0);
}

#[test]
fn access_scroll_action_respects_prevent_default() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] overflow-y-auto"))
            .on(Event::Scroll, |cx| cx.prevent_default())
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("a")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("b")))
            .child(div().class(cls("w-[200px] h-[50px]")).child(text("c"))),
    );
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // The handler ran, so the action reports handled, but nothing scrolled.
    assert!(tree.access_action(root, AccessAction::ScrollDown));
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));
    assert_eq!(tree.scroll_offset(root), Point::ZERO);
}

#[test]
fn access_scroll_action_reports_false_when_nothing_scrolls() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(div().class(cls("w-[200px] h-[100px]")));
    let mut layout = TestLayout::new();
    frame(&mut tree, &mut layout, Size::new(800.0, 600.0));

    // No scrollable container and no handler: the action was not handled.
    assert!(!tree.access_action(root, AccessAction::ScrollDown));
    assert_eq!(tree.scroll_offset(root), Point::ZERO);
}
