//! Integration tests for the retained tree, view builders, frame pipeline,
//! events, focus, accessibility, and multiple roots, all without a window or GPU.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rui_core::FrameOutput;
use rui_core::FrameServices;
use rui_core::access::{
    AccessAction, AccessChecked, AccessInvalid, AccessLive, AccessOrientation, AccessRole,
};
use rui_core::events::{
    AccessEvent, Event, FileDropEvent, ImeEvent, InputEvent, Key, KeyEvent, KeyState, Modifiers,
    MouseButton, NamedKey, PointerEvent, PointerKind, PointerPhase, WindowEvent,
};
use rui_core::focus::FocusScope;
use rui_core::geom::{Affine, Corners, Insets, Point, Rect, Size};
use rui_core::overlay::Portal;
use rui_core::reactive::{Owner, effect, on_cleanup, provide_context, signal, use_context};
use rui_core::scene::{Brush, Clip, GlyphRun, LayerId, PositionedGlyph, Quad, SceneItem};
use rui_core::traits::{
    Affinity, AvailableSpace, Cursor, FontId, GlyphBitmap, GlyphRasterRequest, LayoutEngine,
    LayoutId, LayoutOutput, LineMetrics, MeasureInput, NodeLayout, ParagraphStyle, SystemSettings,
    TextDecorationLine, TextEditor, TextError, TextHit, TextLayout, TextSpan, TextSystem,
    WindowCommand,
};
use rui_core::tree::{BuildCx, ColorScheme, DirtyFlags, NodeId, NodeKind, TreeHandle, UiTree};
use rui_core::view::{
    AnyView, Children, ElementPatch, For, NodeRef, Show, SourceLocation, Switch, View, component,
    div, rich_text, text,
};
use rui_style::{Class, ComputedStyle, Display, Position, Rgba, Theme, parse_class};

#[derive(Clone)]
struct StubLayoutNode {
    style: ComputedStyle,
    children: Vec<LayoutId>,
    measured: bool,
}

#[derive(Default)]
struct StubLayout {
    next: u64,
    nodes: HashMap<LayoutId, StubLayoutNode>,
    creates: usize,
    updates: usize,
    removes: usize,
    set_children_calls: usize,
    compute_calls: usize,
    mark_dirty_calls: usize,
    ops: Vec<String>,
}

impl StubLayout {
    fn new() -> Self {
        Self::default()
    }
}

impl LayoutEngine for StubLayout {
    fn create_node(&mut self, style: &ComputedStyle) -> LayoutId {
        self.next += 1;
        let id = LayoutId(self.next);
        self.creates += 1;
        self.nodes.insert(
            id,
            StubLayoutNode {
                style: style.clone(),
                children: Vec::new(),
                measured: false,
            },
        );
        self.ops.push(format!("create {id:?}"));
        id
    }

    fn update_node(&mut self, id: LayoutId, style: &ComputedStyle) {
        self.updates += 1;
        if let Some(node) = self.nodes.get_mut(&id) {
            node.style = style.clone();
        }
        self.ops.push(format!("update {id:?}"));
    }

    fn remove_node(&mut self, id: LayoutId) {
        self.removes += 1;
        assert!(self.nodes.remove(&id).is_some(), "remove unknown {id:?}");
        self.ops.push(format!("remove {id:?}"));
    }

    fn set_children(&mut self, parent: LayoutId, children: &[LayoutId]) {
        self.set_children_calls += 1;
        if let Some(node) = self.nodes.get_mut(&parent) {
            node.children = children.to_vec();
        }
        self.ops
            .push(format!("set_children {parent:?} {children:?}"));
    }

    fn mark_dirty(&mut self, id: LayoutId) {
        self.mark_dirty_calls += 1;
        self.ops.push(format!("mark_dirty {id:?}"));
    }

    fn mark_measured(&mut self, id: LayoutId, measured: bool) {
        if let Some(node) = self.nodes.get_mut(&id) {
            node.measured = measured;
        }
        self.ops.push(format!("mark_measured {id:?} {measured}"));
    }

    fn compute(
        &mut self,
        root: LayoutId,
        available: Size,
        _scale: f32,
        measure: &mut dyn FnMut(MeasureInput) -> Size,
    ) -> LayoutOutput {
        self.compute_calls += 1;
        let mut output = LayoutOutput::new(available);
        let nodes = &self.nodes;
        let size = layout_node(
            nodes,
            root,
            available,
            Point::ZERO,
            Point::ZERO,
            &mut output,
            measure,
        );
        output.root_size = size;
        output
    }
}

fn layout_node(
    nodes: &HashMap<LayoutId, StubLayoutNode>,
    id: LayoutId,
    available: Size,
    parent_origin: Point,
    origin_abs: Point,
    output: &mut LayoutOutput,
    measure: &mut dyn FnMut(MeasureInput) -> Size,
) -> Size {
    let Some(node) = nodes.get(&id) else {
        return Size::ZERO;
    };
    let style = node.style.clone();
    let mut width = style
        .width
        .resolve(16.0, available.width)
        .unwrap_or(available.width);
    let mut height = style
        .height
        .resolve(16.0, available.height)
        .unwrap_or(available.height);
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
    let rel_origin = Point::new(
        origin_abs.x - parent_origin.x,
        origin_abs.y - parent_origin.y,
    );
    let padding = Insets::new(
        style.padding_top.resolve(16.0, height).unwrap_or(0.0),
        style.padding_right.resolve(16.0, width).unwrap_or(0.0),
        style.padding_bottom.resolve(16.0, height).unwrap_or(0.0),
        style.padding_left.resolve(16.0, width).unwrap_or(0.0),
    );
    let border = Insets::new(
        style.border_top_width.max(0.0),
        style.border_right_width.max(0.0),
        style.border_bottom_width.max(0.0),
        style.border_left_width.max(0.0),
    );
    let content_size = Size::new(
        (width - padding.horizontal() - border.horizontal()).max(0.0),
        (height - padding.vertical() - border.vertical()).max(0.0),
    );
    output.insert(
        id,
        NodeLayout::with_parts(
            Rect::from_origin_size(rel_origin, size),
            content_size,
            padding,
            border,
        ),
    );
    let padding_left = padding.left;
    let padding_top = padding.top;
    let mut cursor_y = padding_top;
    for child in &node.children {
        let Some(child_node) = nodes.get(child) else {
            continue;
        };
        let child_style = child_node.style.clone();
        let (x, y) = if child_style.position == Position::Absolute {
            let x = child_style
                .inset_left
                .resolve(16.0, width)
                .or_else(|| {
                    child_style
                        .inset_right
                        .resolve(16.0, width)
                        .map(|right| width - right)
                })
                .unwrap_or(0.0);
            let y = child_style
                .inset_top
                .resolve(16.0, height)
                .or_else(|| {
                    child_style
                        .inset_bottom
                        .resolve(16.0, height)
                        .map(|bottom| height - bottom)
                })
                .unwrap_or(0.0);
            (x, y)
        } else {
            (padding_left, cursor_y)
        };
        let child_origin = Point::new(origin_abs.x + x, origin_abs.y + y);
        let child_size = layout_node(
            nodes,
            *child,
            size,
            origin_abs,
            child_origin,
            output,
            measure,
        );
        if child_style.position != Position::Absolute {
            cursor_y += child_size.height;
        }
    }
    size
}

#[derive(Default)]
struct FakeText {
    layout_calls: usize,
    texts: Vec<String>,
    decorations: Vec<TextDecorationLine>,
    layout_widths: Vec<Option<f32>>,
    align_to_width: bool,
    /// Byte offsets where the stub layout starts a new line.
    line_breaks: Vec<usize>,
    /// Byte ranges of spans returned from the last layout.
    span_ranges: Vec<Range<usize>>,
}

struct FakeTextLayout {
    size: Size,
    font_size: f32,
    glyph_x: f32,
    decorations: Vec<TextDecorationLine>,
    text: String,
    span_ranges: Vec<Range<usize>>,
    lines: Vec<LineMetrics>,
}

impl TextLayout for FakeTextLayout {
    fn size(&self) -> Size {
        self.size
    }

    fn glyph_runs(&self) -> Vec<GlyphRun> {
        vec![GlyphRun {
            font: FontId(0),
            font_size: self.font_size,
            color: Rgba::BLACK,
            glyphs: vec![PositionedGlyph {
                glyph_id: 1,
                x: self.glyph_x,
                y: self.font_size,
                advance: 8.0,
                cluster: 0,
            }]
            .into(),
        }]
    }

    fn hit_test(&self, _point: Point) -> Option<TextHit> {
        None
    }

    fn caret_rect(&self, _byte_index: usize, _affinity: Affinity) -> Option<Rect> {
        None
    }

    fn selection_rects(&self, range: Range<usize>) -> Vec<Rect> {
        let mut rects = Vec::new();
        let mut top = 0.0_f32;
        for line in &self.lines {
            let start = range.start.max(line.range.start);
            let end = range.end.min(line.range.end);
            if start < end {
                rects.push(Rect::new(
                    (start.saturating_sub(line.range.start)) as f32 * 8.0,
                    top,
                    (end - start) as f32 * 8.0,
                    line.height,
                ));
            }
            top += line.height;
        }
        rects
    }

    fn lines(&self) -> &[LineMetrics] {
        &self.lines
    }

    fn text(&self) -> &str {
        &self.text
    }

    fn span_ranges(&self) -> &[Range<usize>] {
        &self.span_ranges
    }

    fn decorations(&self) -> Vec<TextDecorationLine> {
        self.decorations.clone()
    }
}

impl TextSystem for FakeText {
    fn register_font(&mut self, _name: &str, _data: Vec<u8>) -> Result<FontId, TextError> {
        Err(TextError::Unsupported(String::from("stub")))
    }

    fn layout(
        &mut self,
        spans: &[TextSpan],
        _paragraph: &ParagraphStyle,
        max_width: Option<f32>,
        _scale: f32,
    ) -> Result<Rc<dyn TextLayout>, TextError> {
        self.layout_calls += 1;
        self.layout_widths.push(max_width);
        let content: String = spans.iter().map(|span| span.text.as_str()).collect();
        self.texts.push(content.clone());
        let font_size = spans
            .first()
            .map(|span| span.style.font_size)
            .unwrap_or(16.0);
        let width = content.chars().count() as f32 * 8.0;
        let glyph_x = if self.align_to_width {
            max_width.unwrap_or(width) - width
        } else {
            0.0
        };
        let mut span_ranges = Vec::with_capacity(spans.len());
        let mut offset = 0usize;
        for span in spans {
            let end = offset + span.text.len();
            span_ranges.push(offset..end);
            offset = end;
        }
        self.span_ranges = span_ranges.clone();
        let mut line_ranges = Vec::new();
        let mut start = 0usize;
        let mut breaks = self.line_breaks.clone();
        breaks.sort_unstable();
        for line_break in breaks {
            let line_break = line_break.min(content.len());
            if line_break > start {
                line_ranges.push(start..line_break);
                start = line_break;
            }
        }
        if start < content.len() || line_ranges.is_empty() {
            line_ranges.push(start..content.len());
        }
        let lines: Vec<LineMetrics> = line_ranges
            .iter()
            .map(|range| LineMetrics {
                range: range.clone(),
                baseline: font_size,
                height: font_size,
            })
            .collect();
        let height = font_size * lines.len() as f32;
        Ok(Rc::new(FakeTextLayout {
            size: Size::new(width, height),
            font_size,
            glyph_x,
            decorations: self.decorations.clone(),
            text: content,
            span_ranges,
            lines,
        }))
    }

    fn rasterize_glyph(&mut self, _request: &GlyphRasterRequest<'_>) -> Option<GlyphBitmap> {
        None
    }

    fn create_editor(&mut self) -> Box<dyn TextEditor> {
        unimplemented!("stub text system creates no editors")
    }
}

fn cls(source: &str) -> Class {
    parse_class(source, &Theme::default())
        .unwrap_or_else(|diagnostics| panic!("parse failed for `{source}`: {diagnostics:?}"))
}

fn frame_size(
    tree: &mut UiTree,
    layout: &mut StubLayout,
    text: &mut FakeText,
    size: Size,
) -> FrameOutput {
    let mut services = FrameServices::new(layout, text);
    tree.frame(&mut services, size, 1.0, Instant::now())
}

fn frame(tree: &mut UiTree, layout: &mut StubLayout, text: &mut FakeText) -> FrameOutput {
    frame_size(tree, layout, text, Size::new(800.0, 600.0))
}

fn frame_root_size(
    tree: &mut UiTree,
    root: NodeId,
    layout: &mut StubLayout,
    text: &mut FakeText,
    size: Size,
) -> FrameOutput {
    let mut services = FrameServices::new(layout, text);
    tree.frame_root(root, &mut services, size, 1.0, Instant::now())
}

fn text_contents(tree: &UiTree) -> Vec<String> {
    tree.nodes()
        .filter_map(|node| match node.kind() {
            NodeKind::Text { content } => Some(content.get()),
            _ => None,
        })
        .collect()
}

fn ordered_text_contents(tree: &UiTree, root: NodeId) -> Vec<String> {
    fn walk(tree: &UiTree, id: NodeId, out: &mut Vec<String>) {
        let Some(node) = tree.node(id) else {
            return;
        };
        if let NodeKind::Text { content } = node.kind() {
            out.push(content.get());
        }
        for child in node.children() {
            walk(tree, *child, out);
        }
    }
    let mut out = Vec::new();
    walk(tree, root, &mut out);
    out
}

fn attr_value(tree: &UiTree, id: NodeId, name: &str) -> Option<String> {
    tree.node(id)?
        .attributes()
        .into_iter()
        .find(|(key, _)| key.as_ref() == name)
        .map(|(_, value)| value.into_owned())
}

fn flush_requests(tree: &mut UiTree) {
    tree.handle_event(InputEvent::ModifiersChanged(Modifiers::new(
        true, false, false, false,
    )));
}

fn pointer(phase: PointerPhase, x: f32, y: f32) -> InputEvent {
    let mut event = PointerEvent::new(phase, Point::new(x, y));
    event.button =
        matches!(phase, PointerPhase::Down | PointerPhase::Up).then_some(MouseButton::Left);
    event.buttons.left = matches!(phase, PointerPhase::Down | PointerPhase::Move);
    InputEvent::Pointer(event)
}

fn key_event(key: Key, state: KeyState, modifiers: Modifiers) -> InputEvent {
    let mut event = KeyEvent::new(key, state);
    event.modifiers = modifiers;
    InputEvent::Key(event)
}

fn tab_event(shift: bool) -> InputEvent {
    key_event(
        Key::Named(NamedKey::Tab),
        KeyState::Pressed,
        Modifiers::new(shift, false, false, false),
    )
}

fn collect_quads(items: &[SceneItem], out: &mut Vec<Quad>) {
    for item in items {
        match item {
            SceneItem::Quad(quad) => out.push(quad.clone()),
            SceneItem::Layer(layer) => collect_quads(&layer.items, out),
            _ => {}
        }
    }
}

fn quads_of(items: &[SceneItem]) -> Vec<Quad> {
    let mut out = Vec::new();
    collect_quads(items, &mut out);
    out
}

fn collect_glyphs(items: &[SceneItem], out: &mut Vec<GlyphRun>) {
    for item in items {
        match item {
            SceneItem::GlyphRun(run) => out.push(run.clone()),
            SceneItem::Layer(layer) => collect_glyphs(&layer.items, out),
            _ => {}
        }
    }
}

fn glyphs_of(items: &[SceneItem]) -> Vec<GlyphRun> {
    let mut out = Vec::new();
    collect_glyphs(items, &mut out);
    out
}

fn solid_u8(brush: &Brush) -> [u8; 4] {
    match brush {
        Brush::Solid(color) => color.to_u8(),
        other => panic!("expected solid brush, got {other:?}"),
    }
}

fn abs_box(x: f32, y: f32, width: f32, height: f32, extra: &str) -> rui_core::view::Element {
    let source = if extra.is_empty() {
        format!("absolute left-[{x}px] top-[{y}px] w-[{width}px] h-[{height}px]")
    } else {
        format!("absolute left-[{x}px] top-[{y}px] w-[{width}px] h-[{height}px] {extra}")
    };
    div().class(cls(&source))
}

struct ReadOnMount(rui_core::reactive::Signal<u32>);

impl View for ReadOnMount {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let _ = self.0.get();
        cx.create_node(NodeKind::Fragment)
    }
}

#[test]
fn dynamic_closure_rebuilds_on_signal_change() {
    let label = signal(1_u32);
    let mut tree = UiTree::new();
    let root = tree.mount_view(move || {
        let value = label.get();
        div()
            .class(cls("w-[80px] h-[20px]"))
            .attr("data-value", value.to_string())
            .child(text(format!("v{value}")))
    });
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let first = tree.node(root).unwrap().children()[0];
    assert_eq!(attr_value(&tree, first, "data-value").as_deref(), Some("1"));
    assert_eq!(text_contents(&tree), vec!["v1"]);

    label.set(2);
    frame(&mut tree, &mut layout, &mut text);
    let second = tree.node(root).unwrap().children()[0];
    assert_ne!(first, second);
    assert!(tree.node(first).is_none());
    assert_eq!(
        attr_value(&tree, second, "data-value").as_deref(),
        Some("2")
    );
    assert_eq!(text_contents(&tree), vec!["v2"]);

    label.set(3);
    frame(&mut tree, &mut layout, &mut text);
    let third = tree.node(root).unwrap().children()[0];
    assert_ne!(second, third);
    assert!(tree.node(second).is_none());
    assert_eq!(text_contents(&tree), vec!["v3"]);
}

#[test]
fn for_view_rebuilds_and_preserves_keyed_nodes_and_state() {
    let items = signal(vec![1_u32, 2_u32, 3_u32]);
    let cleaned = Rc::new(RefCell::new(Vec::<u32>::new()));
    let cleaned_for = cleaned.clone();
    let mut tree = UiTree::new();
    let root = tree.mount_view(For::new(
        items,
        |item| *item,
        move |item| {
            let key = *item;
            let cleaned = cleaned_for.clone();
            component("Item", SourceLocation::new("list.rs", 1, 1), move || {
                let cleaned = cleaned.clone();
                on_cleanup(move || cleaned.borrow_mut().push(key));
                div()
                    .class(cls("w-[60px] h-[20px]"))
                    .child(text(format!("#{key}")))
            })
        },
    ));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let ids = tree.node(root).unwrap().children().to_vec();
    assert_eq!(ids.len(), 3);
    assert_eq!(ordered_text_contents(&tree, root), vec!["#1", "#2", "#3"]);

    items.set(vec![3, 1, 2]);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(
        tree.node(root).unwrap().children(),
        &[ids[2], ids[0], ids[1]]
    );
    assert_eq!(ordered_text_contents(&tree, root), vec!["#3", "#1", "#2"]);
    for id in &ids {
        assert!(tree.node(*id).is_some());
    }
    assert!(cleaned.borrow().is_empty());

    items.set(vec![3, 1, 4]);
    frame(&mut tree, &mut layout, &mut text);
    let after = tree.node(root).unwrap().children().to_vec();
    assert_eq!(after.len(), 3);
    assert_eq!(after[0], ids[2]);
    assert_eq!(after[1], ids[0]);
    assert_ne!(after[2], ids[1]);
    assert!(tree.node(ids[1]).is_none());
    assert_eq!(&*cleaned.borrow(), &[2_u32]);
    assert_eq!(ordered_text_contents(&tree, root), vec!["#3", "#1", "#4"]);

    items.set(vec![9]);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(&*cleaned.borrow(), &[2_u32, 3, 1, 4]);
    assert_eq!(tree.node(root).unwrap().children().len(), 1);
    assert_eq!(ordered_text_contents(&tree, root), vec!["#9"]);

    tree.remove_subtree(root);
    assert_eq!(&*cleaned.borrow(), &[2_u32, 3, 1, 4, 9]);
}

#[test]
fn show_view_switches_branches_on_signal_change() {
    let open = signal(true);
    let child_calls = Rc::new(Cell::new(0_u32));
    let fallback_calls = Rc::new(Cell::new(0_u32));
    let child_count = child_calls.clone();
    let fallback_count = fallback_calls.clone();
    let mut tree = UiTree::new();
    let root = tree.mount_view(Show::new(
        open,
        move || {
            child_count.set(child_count.get() + 1);
            div().class(cls("w-[40px] h-[20px]")).child(text("open"))
        },
        move || {
            fallback_count.set(fallback_count.get() + 1);
            div().class(cls("w-[40px] h-[20px]")).child(text("closed"))
        },
    ));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let first = tree.node(root).unwrap().children()[0];
    assert_eq!(text_contents(&tree), vec!["open"]);
    assert_eq!(child_calls.get(), 1);
    assert_eq!(fallback_calls.get(), 0);

    open.set(false);
    frame(&mut tree, &mut layout, &mut text);
    let second = tree.node(root).unwrap().children()[0];
    assert_ne!(first, second);
    assert!(tree.node(first).is_none());
    assert_eq!(text_contents(&tree), vec!["closed"]);
    assert_eq!(fallback_calls.get(), 1);

    open.set(true);
    frame(&mut tree, &mut layout, &mut text);
    let third = tree.node(root).unwrap().children()[0];
    assert_ne!(second, third);
    assert!(tree.node(second).is_none());
    assert_eq!(text_contents(&tree), vec!["open"]);
    assert_eq!(child_calls.get(), 2);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TestScreen {
    List,
    Form,
    Help,
}

#[test]
fn switch_view_mounts_the_matching_case_and_fallback() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        Switch::new(TestScreen::List)
            .case(TestScreen::List, || text("list"))
            .case(TestScreen::Form, || text("form"))
            .fallback(|| text("?")),
    );
    assert!(tree.node(root).unwrap().is_fragment());
    assert_eq!(text_contents(&tree), vec!["list"]);

    let mut tree = UiTree::new();
    let root = tree.mount_view(
        Switch::new(TestScreen::Help)
            .case(TestScreen::List, || text("list"))
            .fallback(|| text("?")),
    );
    assert_eq!(tree.node(root).unwrap().children().len(), 1);
    assert_eq!(text_contents(&tree), vec!["?"]);

    // Without a fallback an unmatched key mounts nothing.
    let mut tree = UiTree::new();
    let root =
        tree.mount_view(Switch::new(TestScreen::Help).case(TestScreen::List, || text("list")));
    assert_eq!(tree.node(root).unwrap().children().len(), 0);
    assert!(text_contents(&tree).is_empty());
}

#[test]
fn switch_view_switches_cases_on_signal_change() {
    let screen = signal(TestScreen::List);
    let list_calls = Rc::new(Cell::new(0_u32));
    let form_calls = Rc::new(Cell::new(0_u32));
    let list_count = list_calls.clone();
    let form_count = form_calls.clone();
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        Switch::new(screen)
            .case(TestScreen::List, move || {
                list_count.set(list_count.get() + 1);
                div().class(cls("w-[40px] h-[20px]")).child(text("list"))
            })
            .case(TestScreen::Form, move || {
                form_count.set(form_count.get() + 1);
                div().class(cls("w-[40px] h-[20px]")).child(text("form"))
            })
            .fallback(|| text("?")),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let first = tree.node(root).unwrap().children()[0];
    assert_eq!(text_contents(&tree), vec!["list"]);
    assert_eq!(list_calls.get(), 1);
    assert_eq!(form_calls.get(), 0);

    screen.set(TestScreen::Form);
    frame(&mut tree, &mut layout, &mut text);
    let second = tree.node(root).unwrap().children()[0];
    assert_ne!(first, second);
    assert!(tree.node(first).is_none());
    assert_eq!(text_contents(&tree), vec!["form"]);
    assert_eq!(form_calls.get(), 1);

    // An unmatched key mounts the fallback.
    screen.set(TestScreen::Help);
    frame(&mut tree, &mut layout, &mut text);
    let third = tree.node(root).unwrap().children()[0];
    assert_ne!(second, third);
    assert!(tree.node(second).is_none());
    assert_eq!(text_contents(&tree), vec!["?"]);
}

#[test]
fn switch_view_disposes_the_old_branch_owner() {
    let screen = signal(TestScreen::List);
    let trigger = signal(0_u32);
    let cleanups = Rc::new(RefCell::new(Vec::new()));
    let ticks = Rc::new(Cell::new(0_u32));
    let list_cleanups = cleanups.clone();
    let form_cleanups = cleanups.clone();
    let list_ticks = ticks.clone();
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        Switch::new(screen)
            .case(TestScreen::List, move || {
                let cleanups = list_cleanups.clone();
                on_cleanup(move || cleanups.borrow_mut().push("list"));
                let ticks = list_ticks.clone();
                let _effect = effect(move || {
                    let _ = trigger.get();
                    ticks.set(ticks.get() + 1);
                });
                div().class(cls("w-[40px] h-[20px]")).child(text("list"))
            })
            .case(TestScreen::Form, move || {
                let cleanups = form_cleanups.clone();
                on_cleanup(move || cleanups.borrow_mut().push("form"));
                div().class(cls("w-[40px] h-[20px]")).child(text("form"))
            }),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(ticks.get(), 1);
    assert!(cleanups.borrow().is_empty());

    screen.set(TestScreen::Form);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(&*cleanups.borrow(), &["list"]);
    assert_eq!(text_contents(&tree), vec!["form"]);

    // The disposed branch's effect must not run anymore.
    trigger.set(1);
    assert_eq!(
        ticks.get(),
        1,
        "effects of the old branch must stop running"
    );
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(ticks.get(), 1);

    tree.remove_subtree(root);
    assert_eq!(&*cleanups.borrow(), &["list", "form"]);
}

#[test]
fn switch_view_only_rebuilds_when_the_key_changes() {
    let screen = signal(TestScreen::List);
    let other = signal(0_u32);
    let list_calls = Rc::new(Cell::new(0_u32));
    let form_calls = Rc::new(Cell::new(0_u32));
    let list_count = list_calls.clone();
    let form_count = form_calls.clone();
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        Switch::new(screen)
            .case(TestScreen::List, move || {
                let _ = other.get();
                list_count.set(list_count.get() + 1);
                div().class(cls("w-[40px] h-[20px]")).child(text("list"))
            })
            .case(TestScreen::Form, move || {
                form_count.set(form_count.get() + 1);
                div().class(cls("w-[40px] h-[20px]")).child(text("form"))
            }),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let first = tree.node(root).unwrap().children()[0];
    assert_eq!(list_calls.get(), 1);

    // Setting an equal value re-runs the effect but must not rebuild.
    screen.set(TestScreen::List);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(
        tree.node(root).unwrap().children()[0],
        first,
        "unchanged key must keep the mounted branch"
    );
    assert_eq!(list_calls.get(), 1);
    assert_eq!(form_calls.get(), 0);

    // Reads inside the branch closures are untracked.
    other.set(5);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(
        list_calls.get(),
        1,
        "branch closures must evaluate untracked"
    );
    assert_eq!(tree.node(root).unwrap().children()[0], first);

    // List -> Form -> List before the frame keeps the existing subtree.
    screen.set(TestScreen::Form);
    screen.set(TestScreen::List);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(
        tree.node(root).unwrap().children()[0],
        first,
        "A -> B -> A before the frame keeps the existing subtree"
    );
    // The Form closure ran once eagerly when the key changed, like Show
    // evaluates its branches, but its subtree was never mounted.
    assert_eq!(form_calls.get(), 1);
    assert_eq!(ordered_text_contents(&tree, root), vec!["list"]);

    screen.set(TestScreen::Form);
    frame(&mut tree, &mut layout, &mut text);
    let second = tree.node(root).unwrap().children()[0];
    assert_ne!(second, first);
    assert!(tree.node(first).is_none());
    assert_eq!(ordered_text_contents(&tree, root), vec!["form"]);
}

#[test]
fn switch_keep_alive_preserves_scroll_offset_and_builds_lazily() {
    let screen = signal(TestScreen::List);
    let list_calls = Rc::new(Cell::new(0_u32));
    let form_calls = Rc::new(Cell::new(0_u32));
    let list_count = list_calls.clone();
    let form_count = form_calls.clone();
    let scroller_ref = NodeRef::new();
    let scroller_in = scroller_ref.clone();
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        Switch::new(screen)
            .case(TestScreen::List, move || {
                list_count.set(list_count.get() + 1);
                div()
                    .class(cls("w-[200px] h-[100px] overflow-y-auto"))
                    .node_ref(scroller_in.clone())
                    .child(div().class(cls("w-[200px] h-[300px]")).child(text("tall")))
            })
            .case(TestScreen::Form, move || {
                form_count.set(form_count.get() + 1);
                div().class(cls("w-[200px] h-[100px]")).child(text("form"))
            })
            .keep_alive(),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let scroller = scroller_ref.id().unwrap();
    let list_root = tree.node(root).unwrap().children()[0];
    assert_eq!(list_calls.get(), 1);
    assert_eq!(
        form_calls.get(),
        0,
        "inactive branches are built lazily on first activation"
    );

    tree.set_scroll_offset(scroller, Point::new(0.0, 120.0));
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(tree.scroll_offset(scroller).y, 120.0);

    // Switch away: the list branch stays mounted but hidden.
    screen.set(TestScreen::Form);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(form_calls.get(), 1);
    assert_eq!(tree.node(root).unwrap().children().len(), 2);
    assert!(tree.node(list_root).is_some());
    assert_eq!(
        tree.node(list_root).unwrap().computed_style().display,
        Display::None
    );
    assert_eq!(
        tree.scroll_offset(scroller).y,
        120.0,
        "hiding a keep-alive branch must not clamp its scroll offset"
    );

    // Switch back: the existing subtree is re-shown, not rebuilt.
    screen.set(TestScreen::List);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(list_calls.get(), 1, "a cached branch is not rebuilt");
    assert_eq!(form_calls.get(), 1);
    assert_eq!(tree.node(root).unwrap().children()[0], list_root);
    assert_ne!(
        tree.node(list_root).unwrap().computed_style().display,
        Display::None
    );
    assert_eq!(tree.scroll_offset(scroller).y, 120.0);
}

#[test]
fn switch_keep_alive_hidden_branch_gets_no_clicks_and_no_focus() {
    let screen = signal(TestScreen::List);
    let list_button_ref = NodeRef::new();
    let list_button_in = list_button_ref.clone();
    let form_button_ref = NodeRef::new();
    let form_button_in = form_button_ref.clone();
    let clicks = Rc::new(Cell::new(0_u32));
    let list_clicks = clicks.clone();
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div().class(cls("w-[400px] h-[300px]")).child(
            Switch::new(screen)
                .case(TestScreen::List, move || {
                    let clicks = list_clicks.clone();
                    abs_box(0.0, 0.0, 100.0, 20.0, "")
                        .attr("tabindex", "0")
                        .node_ref(list_button_in.clone())
                        .on(Event::Click, move |_cx| clicks.set(clicks.get() + 1))
                })
                .case(TestScreen::Form, move || {
                    abs_box(0.0, 40.0, 100.0, 20.0, "")
                        .attr("tabindex", "0")
                        .node_ref(form_button_in.clone())
                })
                .keep_alive(),
        ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let list_button = list_button_ref.id().unwrap();

    // The visible branch receives clicks.
    assert_eq!(tree.hit_test(Point::new(50.0, 10.0)), Some(list_button));
    tree.handle_event(pointer(PointerPhase::Down, 50.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Up, 50.0, 10.0));
    assert_eq!(clicks.get(), 1);

    // Switch away: the list branch is hidden but still mounted.
    screen.set(TestScreen::Form);
    frame(&mut tree, &mut layout, &mut text);
    let form_button = form_button_ref.id().unwrap();
    assert!(tree.node(list_button).is_some());
    assert_eq!(
        tree.node(list_button).unwrap().computed_style().display,
        Display::None
    );

    // The switch moved focus into the new branch.
    assert_eq!(tree.focus().focused(), Some(form_button));

    // The hidden branch is excluded from hit testing, so the click reaches
    // the container instead and the branch's handler does not run.
    assert_eq!(tree.hit_test(Point::new(50.0, 10.0)), Some(root));
    tree.handle_event(pointer(PointerPhase::Down, 50.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Up, 50.0, 10.0));
    assert_eq!(
        clicks.get(),
        1,
        "a hidden keep-alive branch must not receive clicks"
    );

    // The visible branch still receives clicks.
    assert_eq!(tree.hit_test(Point::new(50.0, 50.0)), Some(form_button));

    // Tab traversal wraps within the visible branch and never enters the
    // hidden one.
    tree.focus_mut().focus(form_button, false);
    tree.handle_event(tab_event(false));
    assert_eq!(
        tree.focus().focused(),
        Some(form_button),
        "tab must not move focus into the hidden branch"
    );
    tree.handle_event(tab_event(true));
    assert_eq!(tree.focus().focused(), Some(form_button));
}

#[test]
fn switch_moves_focus_into_the_new_branch_on_change() {
    let screen = signal(TestScreen::List);
    let list_button_ref = NodeRef::new();
    let list_button_in = list_button_ref.clone();
    let form_first_ref = NodeRef::new();
    let form_first_in = form_first_ref.clone();
    let form_autofocus_ref = NodeRef::new();
    let form_autofocus_in = form_autofocus_ref.clone();
    let mut tree = UiTree::new();
    let _root = tree.mount_view(
        div().class(cls("w-[400px] h-[300px]")).child(
            Switch::new(screen)
                .case(TestScreen::List, move || {
                    abs_box(0.0, 0.0, 100.0, 20.0, "")
                        .attr("tabindex", "0")
                        .node_ref(list_button_in.clone())
                })
                .case(TestScreen::Form, move || {
                    div()
                        .child(
                            abs_box(0.0, 0.0, 100.0, 20.0, "")
                                .attr("tabindex", "0")
                                .node_ref(form_first_in.clone()),
                        )
                        .child(
                            abs_box(0.0, 40.0, 100.0, 20.0, "")
                                .attr("tabindex", "0")
                                .attr("autofocus", true)
                                .node_ref(form_autofocus_in.clone()),
                        )
                }),
        ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let list_button = list_button_ref.id().unwrap();

    // Focus inside the old branch moves into the new branch, preferring the
    // element with the autofocus attribute over document order.
    tree.focus_mut().focus(list_button, false);
    screen.set(TestScreen::Form);
    frame(&mut tree, &mut layout, &mut text);
    let form_first = form_first_ref.id().unwrap();
    let form_autofocus = form_autofocus_ref.id().unwrap();
    assert_eq!(tree.focus().focused(), Some(form_autofocus));
    assert_ne!(tree.focus().focused(), Some(form_first));

    // Switching back rebuilds the list branch (no keep-alive) and moves
    // focus to its first focusable element in document order.
    screen.set(TestScreen::List);
    frame(&mut tree, &mut layout, &mut text);
    let rebuilt_list_button = list_button_ref.id().unwrap();
    assert_ne!(rebuilt_list_button, list_button);
    assert_eq!(tree.focus().focused(), Some(rebuilt_list_button));
}

#[test]
fn switch_focus_on_change_false_leaves_focus_untouched() {
    let screen = signal(TestScreen::List);
    let list_button_ref = NodeRef::new();
    let list_button_in = list_button_ref.clone();
    let form_button_ref = NodeRef::new();
    let form_button_in = form_button_ref.clone();
    let mut tree = UiTree::new();
    let _root = tree.mount_view(
        div().class(cls("w-[400px] h-[300px]")).child(
            Switch::new(screen)
                .case(TestScreen::List, move || {
                    abs_box(0.0, 0.0, 100.0, 20.0, "")
                        .attr("tabindex", "0")
                        .node_ref(list_button_in.clone())
                })
                .case(TestScreen::Form, move || {
                    abs_box(0.0, 40.0, 100.0, 20.0, "")
                        .attr("tabindex", "0")
                        .node_ref(form_button_in.clone())
                })
                .keep_alive()
                .focus_on_change(false),
        ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let list_button = list_button_ref.id().unwrap();

    tree.focus_mut().focus(list_button, false);
    screen.set(TestScreen::Form);
    frame(&mut tree, &mut layout, &mut text);
    let form_button = form_button_ref.id().unwrap();
    // The old branch is hidden, so its focus is dropped, but no focus move
    // into the new branch is requested.
    assert_eq!(tree.focus().focused(), None);
    assert_ne!(tree.focus().focused(), Some(form_button));
}

#[test]
fn switch_keep_alive_restores_focus_when_returning_to_a_branch() {
    let screen = signal(TestScreen::List);
    let list_first_ref = NodeRef::new();
    let list_first_in = list_first_ref.clone();
    let list_second_ref = NodeRef::new();
    let list_second_in = list_second_ref.clone();
    let form_button_ref = NodeRef::new();
    let form_button_in = form_button_ref.clone();
    let mut tree = UiTree::new();
    let _root = tree.mount_view(
        div().class(cls("w-[400px] h-[300px]")).child(
            Switch::new(screen)
                .case(TestScreen::List, move || {
                    div()
                        .child(
                            abs_box(0.0, 0.0, 100.0, 20.0, "")
                                .attr("tabindex", "0")
                                .node_ref(list_first_in.clone()),
                        )
                        .child(
                            abs_box(0.0, 40.0, 100.0, 20.0, "")
                                .attr("tabindex", "0")
                                .node_ref(list_second_in.clone()),
                        )
                })
                .case(TestScreen::Form, move || {
                    abs_box(0.0, 0.0, 100.0, 20.0, "")
                        .attr("tabindex", "0")
                        .node_ref(form_button_in.clone())
                })
                .keep_alive(),
        ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let list_first = list_first_ref.id().unwrap();
    let list_second = list_second_ref.id().unwrap();

    // Focus the second element of the list branch, then switch away.
    tree.focus_mut().focus(list_second, false);
    screen.set(TestScreen::Form);
    frame(&mut tree, &mut layout, &mut text);
    let form_button = form_button_ref.id().unwrap();
    assert_eq!(tree.focus().focused(), Some(form_button));

    // Switching back restores the element that held focus in the list branch.
    screen.set(TestScreen::List);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(tree.focus().focused(), Some(list_second));
    assert_ne!(tree.focus().focused(), Some(list_first));
}

#[test]
fn switch_announces_the_new_branch_via_a_polite_live_region() {
    let screen = signal(TestScreen::List);
    let list_ref = NodeRef::new();
    let list_in = list_ref.clone();
    let form_ref = NodeRef::new();
    let form_in = form_ref.clone();
    let mut tree = UiTree::new();
    let _root = tree.mount_view(
        Switch::new(screen)
            .case(TestScreen::List, move || {
                div()
                    .class(cls("w-[200px] h-[100px]"))
                    .node_ref(list_in.clone())
                    .child(text("list"))
            })
            .case(TestScreen::Form, move || {
                div()
                    .class(cls("w-[200px] h-[100px]"))
                    .node_ref(form_in.clone())
                    .child(text("form"))
            }),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let first = frame(&mut tree, &mut layout, &mut text);
    let list = list_ref.id().unwrap();

    // The initial mount is not a screen change and gets no live region.
    let initial = first
        .a11y
        .nodes
        .iter()
        .find(|node| node.id == list)
        .expect("list container missing from the access tree");
    assert_eq!(initial.live, None);

    // A branch change annotates the new branch container with a polite live
    // region so assistive technology announces the screen change.
    screen.set(TestScreen::Form);
    let second = frame(&mut tree, &mut layout, &mut text);
    let form = form_ref.id().unwrap();
    let announced = second
        .a11y
        .nodes
        .iter()
        .find(|node| node.id == form)
        .expect("form container missing from the access tree");
    assert_eq!(announced.live, Some(AccessLive::Polite));
    assert_eq!(
        attr_value(&tree, form, "aria-live").as_deref(),
        Some("polite")
    );
}

#[test]
fn color_scheme_override_reresolves_dark_variants_and_updates_the_signal() {
    let dark_ref = NodeRef::new();
    let mut tree = UiTree::new();
    let _root = tree.mount_view(div().class(cls("w-[400px] h-[300px]")).child(
        abs_box(0.0, 0.0, 100.0, 40.0, "bg-[#000000] dark:bg-[#0000ff]").node_ref(dark_ref.clone()),
    ));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let dark = dark_ref.id().unwrap();
    let background = |tree: &UiTree| {
        tree.node(dark)
            .unwrap()
            .computed_style()
            .background_color
            .to_u8()
    };

    // The reactive signal follows the effective scheme.
    let scheme = tree.color_scheme();
    assert_eq!(scheme.get(), ColorScheme::Light);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let seen_effect = seen.clone();
    let _effect = effect(move || seen_effect.borrow_mut().push(scheme.get()));
    assert_eq!(&*seen.borrow(), &[ColorScheme::Light]);
    assert_eq!(background(&tree), [0, 0, 0, 255]);

    // The override re-resolves the dark: class in the next frame.
    tree.set_color_scheme(Some(ColorScheme::Dark));
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(background(&tree), [0, 0, 255, 255]);
    assert_eq!(scheme.get(), ColorScheme::Dark);
    assert_eq!(&*seen.borrow(), &[ColorScheme::Light, ColorScheme::Dark]);

    // Platform reports do not change the effective scheme while the
    // override is active.
    tree.handle_event(InputEvent::Window(WindowEvent::ThemeChanged(false)));
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(background(&tree), [0, 0, 255, 255]);
    assert_eq!(scheme.get(), ColorScheme::Dark);

    // Removing the override follows the platform report again (light).
    tree.set_color_scheme(None);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(background(&tree), [0, 0, 0, 255]);
    assert_eq!(scheme.get(), ColorScheme::Light);

    // Without an override the platform report drives the scheme.
    tree.handle_event(InputEvent::Window(WindowEvent::ThemeChanged(true)));
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(background(&tree), [0, 0, 255, 255]);
    assert_eq!(scheme.get(), ColorScheme::Dark);

    // TreeHandle queues the override; it applies when requests are processed
    // at the end of the next event dispatch.
    let handle = tree.handle();
    assert_eq!(handle.color_scheme().get(), ColorScheme::Dark);
    handle.set_color_scheme(Some(ColorScheme::Light));
    assert_eq!(
        scheme.get(),
        ColorScheme::Dark,
        "queued override must not apply before requests are processed"
    );
    tree.handle_event(InputEvent::ModifiersChanged(Modifiers::NONE));
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(background(&tree), [0, 0, 0, 255]);
    assert_eq!(scheme.get(), ColorScheme::Light);
    assert_eq!(
        &*seen.borrow(),
        &[
            ColorScheme::Light,
            ColorScheme::Dark,
            ColorScheme::Light,
            ColorScheme::Dark,
            ColorScheme::Light
        ]
    );
}

#[test]
fn component_bodies_and_child_mounts_run_untracked() {
    let trigger = signal(0_u32);
    let body_signal = signal(0_u32);
    let child_signal = signal(0_u32);
    let mount_signal = signal(0_u32);
    let outer_runs = Rc::new(Cell::new(0_u32));
    let tree_slot: Rc<RefCell<Option<UiTree>>> = Rc::new(RefCell::new(None));
    let runs = outer_runs.clone();
    let slot = tree_slot.clone();
    let _outer = effect(move || {
        let _ = trigger.get();
        runs.set(runs.get() + 1);
        if slot.borrow().is_none() {
            let mut tree = UiTree::new();
            tree.mount_view(div().class(cls("w-[200px] h-[100px]")).child(component(
                "Body",
                SourceLocation::new("app.rs", 1, 1),
                move || {
                    let _ = body_signal.get();
                    div()
                        .child(text(move || body_signal.get().to_string()))
                        .child(move || {
                            let _ = child_signal.get();
                            text("child")
                        })
                        .child(ReadOnMount(mount_signal))
                },
            )));
            *slot.borrow_mut() = Some(tree);
        }
    });
    assert_eq!(outer_runs.get(), 1);
    body_signal.set(1);
    child_signal.set(2);
    mount_signal.set(9);
    assert_eq!(
        outer_runs.get(),
        1,
        "body and child mount reads must not subscribe the outer effect"
    );

    let mut slot = tree_slot.borrow_mut();
    let mut tree = slot.take().expect("tree mounted");
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(text_contents(&tree), vec!["1", "child"]);
    *slot = Some(tree);
    assert_eq!(outer_runs.get(), 1);
}

#[test]
fn owner_drop_disposes_scope_and_cuts_context_lookup() {
    let parent = Owner::new();
    let cleanups = Rc::new(Cell::new(0_u32));
    let cleanup = cleanups.clone();
    parent.with(|| {
        provide_context(41_u32);
        on_cleanup(move || cleanup.set(cleanup.get() + 1));
    });
    let child = parent.child();
    assert_eq!(child.with(use_context::<u32>), Some(41));
    drop(parent);
    assert_eq!(cleanups.get(), 1);
    assert_eq!(child.with(use_context::<u32>), None);
    child.dispose();
    assert_eq!(cleanups.get(), 1);

    let scope = Owner::new();
    let handle = scope.clone();
    let scope_cleanups = Rc::new(Cell::new(0_u32));
    let scope_cleanup = scope_cleanups.clone();
    scope.with(|| on_cleanup(move || scope_cleanup.set(scope_cleanup.get() + 1)));
    drop(scope);
    assert_eq!(scope_cleanups.get(), 0);
    drop(handle);
    assert_eq!(scope_cleanups.get(), 1);
}

#[test]
fn removed_subtree_cleanup_runs_once_and_stops_effects() {
    let value = signal(0_u32);
    let effect_runs = Rc::new(Cell::new(0_u32));
    let cleanups = Rc::new(Cell::new(0_u32));
    let mut tree = UiTree::new();
    let seen = effect_runs.clone();
    let cleanup = cleanups.clone();
    let root = tree.mount_view(div().child(component(
        "Owned",
        SourceLocation::new("app.rs", 1, 1),
        move || {
            let seen = seen.clone();
            let cleanup = cleanup.clone();
            on_cleanup(move || cleanup.set(cleanup.get() + 1));
            effect(move || {
                let _ = value.get();
                seen.set(seen.get() + 1);
            });
            div()
        },
    )));
    assert_eq!(effect_runs.get(), 1);
    assert_eq!(cleanups.get(), 0);
    tree.remove_subtree(root);
    assert_eq!(cleanups.get(), 1);
    assert_eq!(effect_runs.get(), 1);
    tree.remove_subtree(root);
    assert_eq!(cleanups.get(), 1);
    value.set(1);
    assert_eq!(effect_runs.get(), 1, "removed effects must stay stopped");

    let reset_cleanups = Rc::new(Cell::new(0_u32));
    let reset_cleanup = reset_cleanups.clone();
    let _first = tree.mount_view(component(
        "First",
        SourceLocation::new("app.rs", 2, 1),
        move || {
            on_cleanup(move || reset_cleanup.set(reset_cleanup.get() + 1));
            div()
        },
    ));
    assert_eq!(reset_cleanups.get(), 0);
    tree.mount_view(div());
    assert_eq!(reset_cleanups.get(), 1);
}

#[test]
fn layout_compute_runs_only_when_layout_is_dirty() {
    let background = signal(cls("w-[100px] h-[50px] bg-[#ff0000]"));
    let text_color = signal(cls("text-[#ff0000]"));
    let mut tree = UiTree::new();
    let root_ref = NodeRef::new();
    let text_ref = NodeRef::new();
    let root = tree.mount_view(
        div()
            .node_ref(root_ref.clone())
            .class(background)
            .child(text("Label").node_ref(text_ref.clone()).class(text_color)),
    );
    let text_id = text_ref.id().expect("text node");
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let first = frame(&mut tree, &mut layout, &mut text);
    assert_eq!(layout.compute_calls, 1);
    assert_eq!(layout.creates, 2);
    assert_eq!(text.layout_calls, 2);
    assert_eq!(layout.updates, 0);
    assert_eq!(root_ref.bounds(), Some(Rect::new(0.0, 0.0, 100.0, 50.0)));
    assert_eq!(
        tree.node(root).unwrap().bounds(),
        Rect::new(0.0, 0.0, 100.0, 50.0)
    );
    let quads = quads_of(&first.scene.layers()[0].items);
    assert_eq!(quads.len(), 1);
    assert_eq!(solid_u8(&quads[0].fill), [255, 0, 0, 255]);
    assert!(!first.a11y.is_empty());

    let second = frame(&mut tree, &mut layout, &mut text);
    assert_eq!(layout.compute_calls, 1, "unchanged frame must not lay out");
    assert_eq!(text.layout_calls, 2);
    assert_eq!(layout.creates, 2);
    assert_eq!(second.scene, first.scene);
    assert!(second.a11y.is_empty());

    background.set(cls("w-[100px] h-[50px] bg-[#0000ff]"));
    flush_requests(&mut tree);
    assert!(
        tree.node(root)
            .unwrap()
            .dirty_flags()
            .contains(DirtyFlags::STYLE)
    );
    assert!(tree.node(text_id).unwrap().dirty_flags().is_empty());
    let third = frame(&mut tree, &mut layout, &mut text);
    assert_eq!(
        layout.compute_calls, 1,
        "a pure color change must not recompute layout"
    );
    assert_eq!(layout.updates, 0);
    assert_eq!(text.layout_calls, 2);
    assert!(third.a11y.is_empty());
    let quads = quads_of(&third.scene.layers()[0].items);
    assert_eq!(solid_u8(&quads[0].fill), [0, 0, 255, 255]);
    assert!(tree.node(root).unwrap().dirty_flags().is_empty());

    text_color.set(cls("text-[#0000ff]"));
    flush_requests(&mut tree);
    assert!(tree.node(root).unwrap().dirty_flags().is_empty());
    assert!(
        tree.node(text_id)
            .unwrap()
            .dirty_flags()
            .contains(DirtyFlags::STYLE)
    );
    let fourth = frame(&mut tree, &mut layout, &mut text);
    assert_eq!(
        layout.compute_calls, 1,
        "a text color change must not recompute layout"
    );
    assert_eq!(text.layout_calls, 2);
    let glyphs = glyphs_of(&fourth.scene.layers()[0].items);
    assert_eq!(glyphs.len(), 1);
    assert_eq!(glyphs[0].color.to_u8(), [0, 0, 255, 255]);

    background.set(cls("w-[140px] h-[50px] bg-[#0000ff]"));
    flush_requests(&mut tree);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(layout.compute_calls, 2);
    assert_eq!(layout.updates, 1);
    assert_eq!(root_ref.bounds(), Some(Rect::new(0.0, 0.0, 140.0, 50.0)));
}

#[test]
fn layout_removal_sets_children_before_remove_node() {
    let child_a = NodeRef::new();
    let child_b = NodeRef::new();
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px]"))
            .child(
                div()
                    .node_ref(child_a.clone())
                    .class(cls("w-[50px] h-[20px]")),
            )
            .child(
                div()
                    .node_ref(child_b.clone())
                    .class(cls("w-[50px] h-[20px]")),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let a_id = child_a.id().unwrap();
    let b_id = child_b.id().unwrap();
    let root_layout = LayoutId(1);
    let a_layout = LayoutId(2);
    let b_layout = LayoutId(3);
    assert!(layout.nodes.contains_key(&root_layout));
    assert!(layout.nodes.contains_key(&a_layout));
    assert!(layout.nodes.contains_key(&b_layout));
    layout.ops.clear();

    tree.remove_subtree(b_id);
    frame(&mut tree, &mut layout, &mut text);
    let set_position = layout
        .ops
        .iter()
        .position(|op| op == &format!("set_children {root_layout:?} [{a_layout:?}]"));
    let remove_position = layout
        .ops
        .iter()
        .position(|op| op == &format!("remove {b_layout:?}"));
    assert!(
        set_position.is_some(),
        "expected set_children before removal: {:?}",
        layout.ops
    );
    assert!(
        remove_position.is_some(),
        "expected remove_node: {:?}",
        layout.ops
    );
    assert!(
        set_position.unwrap() < remove_position.unwrap(),
        "set_children must run before remove_node: {:?}",
        layout.ops
    );
    assert!(!layout.nodes.contains_key(&b_layout));
    assert!(layout.nodes.contains_key(&a_layout));
    assert!(tree.node(root).is_some());
    assert!(tree.node(a_id).is_some());
    assert!(tree.node(b_id).is_none());
}

#[test]
fn scene_nested_layers_for_transform_clip_and_opacity() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls(
                "w-[100px] h-[50px] translate-x-[10px] overflow-hidden opacity-50 bg-[#ff0000]",
            ))
            .child(abs_box(80.0, 10.0, 40.0, 40.0, "bg-[#0000ff]")),
    );
    let child_id = tree.node(root).unwrap().children()[0];
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let output = frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 200.0));
    assert_eq!(
        tree.node(root).unwrap().bounds(),
        Rect::new(0.0, 0.0, 100.0, 50.0)
    );
    assert_eq!(
        tree.node(child_id).unwrap().bounds(),
        Rect::new(80.0, 10.0, 40.0, 40.0)
    );

    let scene = &output.scene;
    assert_eq!(scene.layers().len(), 1);
    let root_layer = &scene.layers()[0];
    assert_eq!(root_layer.id, LayerId::ROOT);
    assert_eq!(root_layer.items.len(), 1);
    let SceneItem::Layer(outer) = &root_layer.items[0] else {
        panic!("expected outer transform layer, got {:?}", root_layer.items);
    };
    assert_eq!(outer.id, LayerId(root.0 * 2));
    assert_eq!(outer.transform, Affine::translate(10.0, 0.0));
    assert_eq!(outer.opacity, 0.5);
    assert!(outer.clips.is_empty());
    assert_eq!(outer.items.len(), 2);
    let SceneItem::Quad(background) = &outer.items[0] else {
        panic!("expected background outside the clip");
    };
    assert_eq!(background.rect, Rect::new(0.0, 0.0, 100.0, 50.0));
    assert_eq!(solid_u8(&background.fill), [255, 0, 0, 255]);
    let SceneItem::Layer(inner) = &outer.items[1] else {
        panic!("expected inner clip layer");
    };
    assert_eq!(inner.id, LayerId(root.0 * 2 + 1));
    assert_eq!(inner.transform, Affine::IDENTITY);
    assert_eq!(inner.opacity, 1.0);
    assert_eq!(
        inner.clips,
        vec![Clip::rect(Rect::new(0.0, 0.0, 100.0, 50.0))]
    );
    let quads = quads_of(&inner.items);
    assert_eq!(quads.len(), 1);
    assert_eq!(quads[0].rect, Rect::new(80.0, 10.0, 40.0, 40.0));
    assert_eq!(solid_u8(&quads[0].fill), [0, 0, 255, 255]);

    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[50px] h-[30px] overflow-hidden"))
            .child(abs_box(10.0, 5.0, 20.0, 10.0, "bg-[#00ff00]")),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let output = frame_size(&mut tree, &mut layout, &mut text, Size::new(100.0, 100.0));
    let root_layer = &output.scene.layers()[0];
    let SceneItem::Layer(outer) = &root_layer.items[0] else {
        panic!("expected outer layer for clipped element");
    };
    assert!(outer.clips.is_empty());
    let SceneItem::Layer(clipped) = &outer.items[0] else {
        panic!("expected clip layer");
    };
    assert_eq!(
        clipped.clips,
        vec![Clip::rect(Rect::new(0.0, 0.0, 50.0, 30.0))]
    );
    assert_eq!(clipped.transform, Affine::IDENTITY);
    assert_eq!(clipped.opacity, 1.0);
    let quads = quads_of(&clipped.items);
    assert_eq!(quads.len(), 1);
    assert_eq!(solid_u8(&quads[0].fill), [0, 255, 0, 255]);
    assert!(tree.node(root).is_some());
}

#[test]
fn element_patch_applies_props_and_mounts_as_child() {
    let clicks = Rc::new(Cell::new(0_u32));
    let capture_clicks = Rc::new(Cell::new(0_u32));
    let mut tree = UiTree::new();
    let root = tree.mount_view(div().class(cls("w-[100px] h-[50px]")).child(div()));
    let click_counter = clicks.clone();
    let capture_counter = capture_clicks.clone();
    let patch = ElementPatch::new()
        .class(cls("bg-[#ff0000]"))
        .attr("data-patched", "yes")
        .role(AccessRole::Button)
        .label("Patched")
        .test_id("patched")
        .on(Event::Click, move |_cx| {
            click_counter.set(click_counter.get() + 1);
        })
        .on_capture(Event::Click, move |_cx| {
            capture_counter.set(capture_counter.get() + 1);
        });
    let patched = {
        let mut cx = BuildCx::new(&mut tree);
        cx.apply_patch(root, patch)
    };
    assert_eq!(patched, Some(root));
    let node = tree.node(root).unwrap();
    assert_eq!(
        attr_value(&tree, root, "data-patched").as_deref(),
        Some("yes")
    );
    assert_eq!(node.role(), Some(AccessRole::Button));
    assert_eq!(node.label().as_deref(), Some("Patched"));
    assert_eq!(node.test_id(), Some("patched"));
    assert_eq!(node.classes().len(), 2);
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let output = frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 100.0));
    assert_eq!(
        tree.node(root)
            .unwrap()
            .computed_style()
            .background_color
            .to_u8(),
        [255, 0, 0, 255]
    );
    let access_root = output
        .a11y
        .nodes
        .iter()
        .find(|node| node.id == root)
        .expect("patched access node");
    assert_eq!(access_root.role, AccessRole::Button);
    assert_eq!(access_root.label.as_deref(), Some("Patched"));
    assert_eq!(access_root.test_id.as_deref(), Some("patched"));
    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Up, 10.0, 10.0));
    assert_eq!(clicks.get(), 1);
    assert_eq!(capture_clicks.get(), 1);

    let child_ref = NodeRef::new();
    let mounted = {
        let mut cx = BuildCx::new(&mut tree);
        cx.mount_as_child(
            AnyView::new(Children::new().child(div().child(rui_core::view::text("inner")))),
            ElementPatch::new()
                .attr("data-child", "1")
                .node_ref(child_ref.clone()),
        )
    };
    let patched_child = child_ref.id().expect("patched element");
    assert_eq!(tree.node(mounted).unwrap().children(), &[patched_child]);
    assert!(tree.node(patched_child).unwrap().is_element());
    assert_eq!(
        attr_value(&tree, patched_child, "data-child").as_deref(),
        Some("1")
    );
}

#[test]
fn hit_test_honors_rotation() {
    // A 100x40 box rotated 90 degrees around its center paints as a 40x100
    // box centered on the same point; hit-testing inverse-transforms the
    // pointer point, so the painted position hits and the untransformed
    // corners miss.
    let mut tree = UiTree::new();
    let rotated_ref = NodeRef::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[400px] h-[300px]"))
            .child(abs_box(100.0, 100.0, 100.0, 40.0, "rotate-90").node_ref(rotated_ref.clone())),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(400.0, 300.0));
    let rotated = rotated_ref.id().unwrap();
    // Layout box: x 100..200, y 100..140, center (150, 120). Rotated 90
    // degrees around the center it paints as x 130..170, y 70..170.
    assert_eq!(tree.hit_test(Point::new(150.0, 120.0)), Some(rotated));
    assert_eq!(tree.hit_test(Point::new(150.0, 80.0)), Some(rotated));
    assert_eq!(tree.hit_test(Point::new(150.0, 160.0)), Some(rotated));
    assert_eq!(tree.hit_test(Point::new(110.0, 120.0)), Some(root));
    assert_eq!(tree.hit_test(Point::new(190.0, 120.0)), Some(root));
    assert_eq!(tree.hit_test(Point::new(150.0, 60.0)), Some(root));
}

#[test]
fn hit_test_honors_transform_clip_z_index_and_pointer_events() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[100px] h-[50px] translate-x-[10px] overflow-hidden"))
            .child(abs_box(80.0, 10.0, 40.0, 40.0, "")),
    );
    let child = tree.node(root).unwrap().children()[0];
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 200.0));
    assert_eq!(tree.hit_test(Point::new(5.0, 20.0)), None);
    assert_eq!(tree.hit_test(Point::new(85.0, 20.0)), Some(root));
    assert_eq!(tree.hit_test(Point::new(105.0, 20.0)), Some(child));
    assert_eq!(tree.hit_test(Point::new(115.0, 20.0)), None);

    let mut tree = UiTree::new();
    let scaled_root = tree.mount_view(div().class(cls("w-[100px] h-[50px] scale-50")));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 200.0));
    assert_eq!(tree.hit_test(Point::new(50.0, 25.0)), Some(scaled_root));
    assert_eq!(tree.hit_test(Point::new(40.0, 15.0)), Some(scaled_root));
    assert_eq!(tree.hit_test(Point::new(10.0, 5.0)), None);
    assert_eq!(tree.hit_test(Point::new(80.0, 10.0)), None);

    let mut tree = UiTree::new();
    let behind_ref = NodeRef::new();
    let overlay_ref = NodeRef::new();
    let front_ref = NodeRef::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[200px]"))
            .child(abs_box(0.0, 0.0, 100.0, 100.0, "bg-[#ff0000]").node_ref(behind_ref.clone()))
            .child(
                abs_box(0.0, 0.0, 100.0, 100.0, "pointer-events-none")
                    .node_ref(overlay_ref.clone())
                    .child(
                        abs_box(10.0, 10.0, 20.0, 20.0, "bg-[#00ff00]").node_ref(front_ref.clone()),
                    ),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 200.0));
    let behind = behind_ref.id().unwrap();
    let overlay = overlay_ref.id().unwrap();
    let front = front_ref.id().unwrap();
    assert_eq!(tree.hit_test(Point::new(50.0, 50.0)), Some(behind));
    assert_eq!(tree.hit_test(Point::new(15.0, 15.0)), Some(front));
    assert_eq!(tree.hit_test(Point::new(190.0, 190.0)), Some(root));
    assert_ne!(tree.hit_test(Point::new(50.0, 50.0)), Some(overlay));

    let mut tree = UiTree::new();
    let high_ref = NodeRef::new();
    let low_ref = NodeRef::new();
    let hidden_ref = NodeRef::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[200px]"))
            .child(abs_box(0.0, 0.0, 100.0, 100.0, "z-10 bg-[#ff0000]").node_ref(high_ref.clone()))
            .child(abs_box(0.0, 0.0, 100.0, 100.0, "bg-[#0000ff]").node_ref(low_ref.clone()))
            .child(
                abs_box(0.0, 0.0, 100.0, 100.0, "z-20 hidden bg-[#00ff00]")
                    .node_ref(hidden_ref.clone()),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let output = frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 200.0));
    let high = high_ref.id().unwrap();
    let low = low_ref.id().unwrap();
    let hidden = hidden_ref.id().unwrap();
    assert_eq!(tree.hit_test(Point::new(50.0, 50.0)), Some(high));
    assert_ne!(tree.hit_test(Point::new(50.0, 50.0)), Some(low));
    let quads = quads_of(&output.scene.layers()[0].items);
    assert_eq!(quads.len(), 2);
    assert_eq!(solid_u8(&quads[0].fill), [0, 0, 255, 255]);
    assert_eq!(solid_u8(&quads[1].fill), [255, 0, 0, 255]);
    assert!(tree.node(hidden).is_some());
    assert_eq!(tree.hit_test(Point::new(150.0, 150.0)), Some(root));
}

#[test]
fn style_states_group_hover_data_breakpoints_and_dark_mode() {
    let data_state = signal("open");
    let mut tree = UiTree::new();
    let hover_ref = NodeRef::new();
    let data_ref = NodeRef::new();
    let responsive_ref = NodeRef::new();
    let dark_ref = NodeRef::new();
    let focus_ref = NodeRef::new();
    let active_ref = NodeRef::new();
    let disabled_ref = NodeRef::new();
    let group_child_ref = NodeRef::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[400px] h-[300px] relative"))
            .child(
                abs_box(0.0, 0.0, 100.0, 40.0, "bg-[#000000] hover:bg-[#00ff00]")
                    .node_ref(hover_ref.clone()),
            )
            .child(
                abs_box(0.0, 50.0, 100.0, 40.0, "data-[state=open]:opacity-50")
                    .attr("data-state", data_state)
                    .node_ref(data_ref.clone()),
            )
            .child(abs_box(0.0, 100.0, 100.0, 40.0, "md:flex").node_ref(responsive_ref.clone()))
            .child(abs_box(0.0, 150.0, 100.0, 40.0, "dark:bg-[#0000ff]").node_ref(dark_ref.clone()))
            .child(
                abs_box(0.0, 200.0, 100.0, 80.0, "group").child(
                    abs_box(0.0, 0.0, 50.0, 40.0, "group-hover:opacity-50")
                        .node_ref(group_child_ref.clone()),
                ),
            )
            .child(
                abs_box(
                    120.0,
                    0.0,
                    100.0,
                    40.0,
                    "focus:opacity-50 focus-visible:ring-2",
                )
                .attr("tabindex", "0")
                .node_ref(focus_ref.clone()),
            )
            .child(
                abs_box(120.0, 50.0, 100.0, 40.0, "bg-[#000000] active:bg-[#00ff00]")
                    .node_ref(active_ref.clone()),
            )
            .child(
                abs_box(120.0, 100.0, 100.0, 40.0, "disabled:opacity-25")
                    .attr("disabled", true)
                    .node_ref(disabled_ref.clone()),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);

    let hover = hover_ref.id().unwrap();
    let data = data_ref.id().unwrap();
    let responsive = responsive_ref.id().unwrap();
    let dark = dark_ref.id().unwrap();
    let focus = focus_ref.id().unwrap();
    let active = active_ref.id().unwrap();
    let disabled = disabled_ref.id().unwrap();
    let group_child = group_child_ref.id().unwrap();
    let style = |tree: &UiTree, id: NodeId| tree.node(id).unwrap().computed_style().clone();

    assert_eq!(style(&tree, hover).background_color.to_u8(), [0, 0, 0, 255]);
    assert!((style(&tree, data).opacity - 0.5).abs() < 1.0e-4);
    assert_eq!(style(&tree, responsive).display, rui_style::Display::Flex);
    assert_eq!(style(&tree, dark).background_color, Rgba::TRANSPARENT);
    assert_eq!(style(&tree, group_child).opacity, 1.0);
    assert_eq!(style(&tree, focus).ring_width, 0.0);
    assert_eq!(style(&tree, focus).opacity, 1.0);
    assert_eq!(
        style(&tree, active).background_color.to_u8(),
        [0, 0, 0, 255]
    );
    assert!((style(&tree, disabled).opacity - 0.25).abs() < 1.0e-4);

    tree.handle_event(pointer(PointerPhase::Move, 50.0, 20.0));
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(
        style(&tree, hover).background_color.to_u8(),
        [0, 255, 0, 255]
    );
    tree.handle_event(pointer(PointerPhase::Move, 500.0, 500.0));
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(style(&tree, hover).background_color.to_u8(), [0, 0, 0, 255]);

    tree.handle_event(pointer(PointerPhase::Move, 25.0, 220.0));
    frame(&mut tree, &mut layout, &mut text);
    assert!((style(&tree, group_child).opacity - 0.5).abs() < 1.0e-4);
    tree.handle_event(pointer(PointerPhase::Move, 300.0, 250.0));
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(style(&tree, group_child).opacity, 1.0);

    data_state.set("closed");
    flush_requests(&mut tree);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(style(&tree, data).opacity, 1.0);

    tree.handle_event(InputEvent::Window(WindowEvent::ThemeChanged(true)));
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(
        style(&tree, dark).background_color.to_u8(),
        [0, 0, 255, 255]
    );
    tree.handle_event(InputEvent::Window(WindowEvent::ThemeChanged(false)));

    tree.focus_mut().focus(focus, true);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(style(&tree, focus).ring_width, 2.0);
    assert!((style(&tree, focus).opacity - 0.5).abs() < 1.0e-4);
    tree.focus_mut().focus(focus, false);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(style(&tree, focus).ring_width, 0.0);
    assert!((style(&tree, focus).opacity - 0.5).abs() < 1.0e-4);

    tree.handle_event(pointer(PointerPhase::Down, 170.0, 70.0));
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(
        style(&tree, active).background_color.to_u8(),
        [0, 255, 0, 255]
    );
    tree.handle_event(pointer(PointerPhase::Up, 170.0, 70.0));
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(
        style(&tree, active).background_color.to_u8(),
        [0, 0, 0, 255]
    );
    assert_eq!(tree.hit_test(Point::new(170.0, 70.0)), Some(active));

    frame_size(&mut tree, &mut layout, &mut text, Size::new(500.0, 600.0));
    assert_eq!(style(&tree, responsive).display, rui_style::Display::Block);
    frame_size(&mut tree, &mut layout, &mut text, Size::new(800.0, 600.0));
    assert_eq!(style(&tree, responsive).display, rui_style::Display::Flex);
    assert!(tree.node(root).is_some());
}

#[test]
fn style_current_color_and_inheritance_resolve_in_rui_style() {
    let mut tree = UiTree::new();
    let parent_ref = NodeRef::new();
    let child_ref = NodeRef::new();
    let override_ref = NodeRef::new();
    let colored_ref = NodeRef::new();
    let root = tree.mount_view(
        div()
            .node_ref(parent_ref.clone())
            .class(cls(
                "w-[200px] h-[100px] text-[#ff0000] text-lg font-bold p-4 bg-[#00ff00] border-2 ring-2 outline-2",
            ))
            .child(
                div()
                    .node_ref(child_ref.clone())
                    .class(cls("w-[80px] h-[30px]")),
            )
            .child(
                div()
                    .node_ref(override_ref.clone())
                    .class(cls("w-[80px] h-[30px] text-[#0000ff]")),
            )
            .child(
                div()
                    .node_ref(colored_ref.clone())
                    .class(cls(
                        "w-[50px] h-[20px] text-[#ff0000] border-2 border-[#00ff00] ring-2 outline-2",
                    )),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);

    let parent = tree
        .node(parent_ref.id().unwrap())
        .unwrap()
        .computed_style()
        .clone();
    assert_eq!(parent.foreground.to_u8(), [255, 0, 0, 255]);
    assert_eq!(parent.border_color, parent.foreground);
    assert_eq!(parent.ring_color, parent.foreground);
    assert_eq!(parent.outline_color, parent.foreground);
    assert_eq!(parent.font_size, 18.0);
    assert_eq!(parent.font_weight, 700);

    let child = tree
        .node(child_ref.id().unwrap())
        .unwrap()
        .computed_style()
        .clone();
    assert_eq!(child.foreground, parent.foreground);
    assert_eq!(child.font_size, parent.font_size);
    assert_eq!(child.font_weight, parent.font_weight);
    assert_eq!(child.background_color, Rgba::TRANSPARENT);
    assert_eq!(child.padding_top, rui_style::Length::Px(0.0));
    assert_eq!(child.border_top_width, 0.0);

    let override_style = tree
        .node(override_ref.id().unwrap())
        .unwrap()
        .computed_style()
        .clone();
    assert_eq!(override_style.foreground.to_u8(), [0, 0, 255, 255]);
    assert_eq!(override_style.font_size, parent.font_size);

    let colored = tree
        .node(colored_ref.id().unwrap())
        .unwrap()
        .computed_style()
        .clone();
    assert_eq!(colored.border_color.to_u8(), [0, 255, 0, 255]);
    assert_eq!(colored.ring_color.to_u8(), [255, 0, 0, 255]);
    assert_eq!(colored.outline_color.to_u8(), [255, 0, 0, 255]);
    assert!(tree.node(root).is_some());
}

#[test]
fn events_run_in_batch_and_effects_run_after_handle_event() {
    let a = signal(0_u32);
    let b = signal(0_u32);
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let effect_log = log.clone();
    let _effect = effect(move || {
        let (av, bv) = (a.get(), b.get());
        effect_log.borrow_mut().push(format!("effect {av} {bv}"));
    });
    log.borrow_mut().clear();

    let mut tree = UiTree::new();
    let handler_log = log.clone();
    let root = tree.mount_view(div().class(cls("w-[100px] h-[50px]")).on(
        Event::KeyDown,
        move |_cx| {
            handler_log.borrow_mut().push(String::from("handler start"));
            a.set(a.get() + 1);
            b.set(b.get() + 1);
            assert_eq!(
                handler_log
                    .borrow()
                    .iter()
                    .filter(|entry| entry.starts_with("effect"))
                    .count(),
                0,
                "effects must not run inside the event batch"
            );
            handler_log.borrow_mut().push(String::from("handler end"));
        },
    ));
    tree.focus_mut().focus(root, false);
    let handled = tree.handle_event(key_event(
        Key::Named(NamedKey::Space),
        KeyState::Pressed,
        Modifiers::NONE,
    ));
    assert!(handled);
    assert_eq!(
        &*log.borrow(),
        &[
            String::from("handler start"),
            String::from("handler end"),
            String::from("effect 1 1"),
        ]
    );
}

#[test]
fn handler_can_shift_focus_close_window_and_remove_nodes_safely() {
    let mut tree = UiTree::new();
    let handler_target = NodeRef::new();
    let focus_flag = Rc::new(Cell::new(false));
    let flag = focus_flag.clone();
    let target_for_handler = handler_target.clone();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px]"))
            .child(abs_box(0.0, 0.0, 100.0, 40.0, "").attr("tabindex", "0").on(
                Event::Press,
                move |cx| {
                    if let Some(target) = target_for_handler.id() {
                        cx.focus(target);
                    }
                },
            ))
            .child(
                abs_box(0.0, 50.0, 100.0, 40.0, "")
                    .attr("tabindex", "0")
                    .node_ref(handler_target.clone())
                    .on(Event::Focus, move |_cx| flag.set(true)),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 100.0));
    let target = handler_target.id().unwrap();
    assert_eq!(tree.node(root).unwrap().children()[1], target);
    assert!(tree.handle_event(pointer(PointerPhase::Down, 50.0, 20.0)));
    assert_eq!(tree.focus().focused(), Some(target));
    assert!(focus_flag.get());

    let commands = Rc::new(Cell::new(0_u32));
    let command_counter = commands.clone();
    let close_ref = NodeRef::new();
    let mut tree = UiTree::new();
    let close_root = tree.mount_view(
        div()
            .class(cls("w-[100px] h-[50px]"))
            .attr("tabindex", "0")
            .node_ref(close_ref.clone())
            .on(Event::KeyDown, move |cx| {
                command_counter.set(command_counter.get() + 1);
                cx.window_command(WindowCommand::Close);
            }),
    );
    tree.focus_mut().focus(close_root, false);
    assert!(tree.handle_event(key_event(
        Key::Named(NamedKey::Escape),
        KeyState::Pressed,
        Modifiers::NONE,
    )));
    assert_eq!(commands.get(), 1);
    assert!(matches!(
        tree.take_window_commands().as_slice(),
        [WindowCommand::Close]
    ));
    assert!(!tree.handle_event(InputEvent::Window(WindowEvent::CloseRequested)));
    tree.remove_subtree(close_root);
    assert!(tree.roots().is_empty());

    let items = signal(vec![1_u32, 2_u32, 3_u32]);
    let item_signal = items;
    let cleaned = Rc::new(Cell::new(0_u32));
    let cleaned_for = cleaned.clone();
    let mut tree = UiTree::new();
    let list_root = tree.mount_view(For::new(
        item_signal,
        |item| *item,
        move |item| {
            let _ = item;
            let cleaned = cleaned_for.clone();
            component("Row", SourceLocation::new("rows.rs", 1, 1), move || {
                let cleaned = cleaned.clone();
                on_cleanup(move || cleaned.set(cleaned.get() + 1));
                div()
                    .class(cls("w-[80px] h-[24px]"))
                    .attr("tabindex", "0")
                    .on(Event::Click, move |_cx| {
                        item_signal.set(Vec::new());
                    })
            })
        },
    ));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(400.0, 400.0));
    assert_eq!(tree.node(list_root).unwrap().children().len(), 3);
    assert!(tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0)));
    tree.handle_event(pointer(PointerPhase::Up, 10.0, 10.0));
    assert!(tree.node(list_root).unwrap().children().is_empty());
    assert_eq!(cleaned.get(), 3);
    assert_eq!(tree.focus().focused(), None);
    frame_size(&mut tree, &mut layout, &mut text, Size::new(400.0, 400.0));
    assert!(!tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0)));
    assert!(!tree.handle_event(pointer(PointerPhase::Up, 10.0, 10.0)));
}

#[test]
fn capture_and_bubble_order_with_stop_propagation() {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let mut tree = UiTree::new();
    let parent_ref = NodeRef::new();
    let child_ref = NodeRef::new();
    let add = |log: &Rc<RefCell<Vec<String>>>, label: &'static str| {
        let log = log.clone();
        move |cx: &mut rui_core::events::EventCtx<'_>| {
            log.borrow_mut().push(format!("{label}:{:?}", cx.phase()));
        }
    };
    let root = tree.mount_view(
        div()
            .node_ref(parent_ref.clone())
            .class(cls("w-[200px] h-[100px]"))
            .on_capture(Event::Click, add(&log, "parent"))
            .on(Event::Click, add(&log, "parent"))
            .child(
                abs_box(0.0, 0.0, 100.0, 50.0, "")
                    .node_ref(child_ref.clone())
                    .on_capture(Event::Click, add(&log, "child"))
                    .on(Event::Click, add(&log, "child")),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 100.0));
    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    let handled = tree.handle_event(pointer(PointerPhase::Up, 10.0, 10.0));
    assert!(handled);
    assert_eq!(
        &*log.borrow(),
        &[
            String::from("parent:Capture"),
            String::from("child:Capture"),
            String::from("child:Bubble"),
            String::from("parent:Bubble"),
        ]
    );
    assert!(tree.node(root).is_some());

    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let mut tree = UiTree::new();
    let logger = log.clone();
    let stop_capture_logger = log.clone();
    let stop_bubble_logger = log.clone();
    let root = tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px]"))
            .on_capture(Event::Click, move |cx| {
                logger.borrow_mut().push(format!("parent:{:?}", cx.phase()));
            })
            .child(
                abs_box(0.0, 0.0, 100.0, 50.0, "")
                    .on_capture(Event::Click, move |cx| {
                        stop_capture_logger
                            .borrow_mut()
                            .push(format!("child:{:?}", cx.phase()));
                        cx.stop_propagation();
                    })
                    .on(Event::Click, move |cx| {
                        stop_bubble_logger
                            .borrow_mut()
                            .push(format!("child-bubble:{:?}", cx.phase()));
                    }),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 100.0));
    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Up, 10.0, 10.0));
    assert_eq!(
        &*log.borrow(),
        &[
            String::from("parent:Capture"),
            String::from("child:Capture"),
        ]
    );
    assert!(tree.node(root).is_some());
}

#[test]
fn pointer_capture_routes_moves_and_release() {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let mut tree = UiTree::new();
    let a_ref = NodeRef::new();
    let move_log = log.clone();
    let release_log = log.clone();
    let root = tree.mount_view(
        div().class(cls("w-[200px] h-[100px]")).child(
            abs_box(0.0, 0.0, 50.0, 50.0, "")
                .node_ref(a_ref.clone())
                .on(Event::Press, |cx| cx.capture_pointer())
                .on(Event::Move, move |cx| {
                    move_log.borrow_mut().push(format!(
                        "move {:?} {:?}",
                        cx.target(),
                        cx.pointer_position()
                    ));
                })
                .on(Event::Release, move |cx| {
                    release_log
                        .borrow_mut()
                        .push(format!("release {:?}", cx.target()));
                    cx.release_pointer();
                }),
        ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 100.0));
    let a = a_ref.id().unwrap();
    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    assert_eq!(tree.pointer_capture(), Some(a));
    tree.handle_event(pointer(PointerPhase::Move, 150.0, 80.0));
    assert_eq!(
        &*log.borrow(),
        &[format!("move {a:?} Some(Point {{ x: 150.0, y: 80.0 }})")]
    );
    assert_eq!(tree.pointer_capture(), Some(a));
    tree.handle_event(pointer(PointerPhase::Up, 150.0, 80.0));
    assert_eq!(tree.pointer_capture(), None);
    assert_eq!(
        &*log.borrow(),
        &[
            format!("move {a:?} Some(Point {{ x: 150.0, y: 80.0 }})"),
            format!("release {a:?}"),
        ]
    );
    tree.handle_event(pointer(PointerPhase::Move, 150.0, 80.0));
    assert_eq!(log.borrow().len(), 2);
    assert!(tree.node(root).is_some());
}

#[test]
fn click_double_triple_hover_and_drag_events() {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let mut tree = UiTree::new();
    let push = |log: &Rc<RefCell<Vec<String>>>, name: &'static str| {
        let log = log.clone();
        move |_cx: &mut rui_core::events::EventCtx<'_>| {
            log.borrow_mut().push(String::from(name));
        }
    };
    let root = tree.mount_view(
        div()
            .class(cls("w-[100px] h-[100px]"))
            .on(Event::PointerEnter, push(&log, "enter"))
            .on(Event::PointerLeave, push(&log, "leave"))
            .on(Event::Press, push(&log, "press"))
            .on(Event::Release, push(&log, "release"))
            .on(Event::Click, push(&log, "click"))
            .on(Event::DoubleClick, push(&log, "double"))
            .on(Event::TripleClick, push(&log, "triple"))
            .on(Event::DragStart, push(&log, "drag-start"))
            .on(Event::Drag, push(&log, "drag"))
            .on(Event::DragEnd, push(&log, "drag-end")),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 200.0));

    tree.handle_event(pointer(PointerPhase::Move, 10.0, 10.0));
    for _ in 0..3 {
        tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
        tree.handle_event(pointer(PointerPhase::Up, 10.0, 10.0));
    }
    tree.handle_event(pointer(PointerPhase::Move, 150.0, 150.0));
    assert_eq!(
        &*log.borrow(),
        &[
            String::from("enter"),
            String::from("press"),
            String::from("release"),
            String::from("click"),
            String::from("press"),
            String::from("release"),
            String::from("click"),
            String::from("double"),
            String::from("press"),
            String::from("release"),
            String::from("click"),
            String::from("triple"),
            String::from("leave"),
        ]
    );
    log.borrow_mut().clear();
    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Move, 50.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Move, 60.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Up, 60.0, 10.0));
    assert_eq!(
        &*log.borrow(),
        &[
            String::from("enter"),
            String::from("press"),
            String::from("drag-start"),
            String::from("drag"),
            String::from("drag"),
            String::from("drag-end"),
            String::from("release"),
        ]
    );
    assert!(tree.node(root).is_some());
}

#[test]
fn removing_the_hovered_node_keeps_the_hover_on_the_surviving_ancestor() {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let push = |log: &Rc<RefCell<Vec<String>>>, name: &'static str| {
        let log = log.clone();
        move |_cx: &mut rui_core::events::EventCtx<'_>| {
            log.borrow_mut().push(String::from(name));
        }
    };
    let inner_ref = NodeRef::new();
    let mut tree = UiTree::new();
    tree.mount_view(
        div().class(cls("w-[200px] h-[200px]")).child(
            div()
                .class(cls("w-[200px] h-[200px]"))
                .on(Event::PointerEnter, push(&log, "enter:outer"))
                .on(Event::PointerLeave, push(&log, "leave:outer"))
                .child(
                    abs_box(0.0, 0.0, 100.0, 100.0, "")
                        .node_ref(inner_ref.clone())
                        .on(Event::PointerEnter, push(&log, "enter:inner"))
                        .on(Event::PointerLeave, push(&log, "leave:inner")),
                ),
        ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(300.0, 300.0));
    let inner = inner_ref.id().unwrap();
    let hover = |x: f32, y: f32| {
        InputEvent::Pointer(PointerEvent::new(PointerPhase::Move, Point::new(x, y)))
    };

    tree.handle_event(hover(50.0, 50.0));
    assert_eq!(
        *log.borrow(),
        vec![String::from("enter:outer"), String::from("enter:inner")]
    );
    log.borrow_mut().clear();

    // Removing the hovered node falls back to the nearest surviving
    // ancestor instead of clearing the hover.
    tree.remove_subtree(inner);
    tree.handle_event(hover(150.0, 150.0));
    assert_eq!(
        *log.borrow(),
        Vec::<String>::new(),
        "the surviving ancestor must not receive a second PointerEnter"
    );

    tree.handle_event(hover(250.0, 250.0));
    assert_eq!(
        *log.borrow(),
        vec![String::from("leave:outer")],
        "the surviving ancestor still receives its PointerLeave"
    );
}

#[test]
fn replacing_the_hovered_node_keeps_its_cursor_in_the_same_frame() {
    let version = signal(0_u32);
    let child_ref = NodeRef::new();
    let child = child_ref.clone();
    let mut tree = UiTree::new();
    tree.mount_view(div().class(cls("size-full")).child(move || {
        let _ = version.get();
        div()
            .class(cls("size-full cursor-pointer"))
            .node_ref(child.clone())
    }));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let size = Size::new(200.0, 200.0);
    frame_size(&mut tree, &mut layout, &mut text, size);
    let first = child_ref.id().expect("first child");

    tree.handle_event(pointer(PointerPhase::Move, 50.0, 50.0));
    assert_eq!(
        frame_size(&mut tree, &mut layout, &mut text, size).cursor,
        Cursor::Pointer
    );

    version.set(1);
    let output = frame_size(&mut tree, &mut layout, &mut text, size);
    let second = child_ref.id().expect("replacement child");
    assert_ne!(first, second);
    assert_eq!(output.cursor, Cursor::Pointer);
    assert_eq!(
        frame_size(&mut tree, &mut layout, &mut text, size).cursor,
        Cursor::Pointer
    );
}

#[test]
fn replacing_the_hovered_node_with_a_default_cursor_updates_in_the_same_frame() {
    let version = signal(0_u32);
    let child_ref = NodeRef::new();
    let child = child_ref.clone();
    let mut tree = UiTree::new();
    tree.mount_view(div().class(cls("size-full")).child(move || {
        let class = if version.get() == 0 {
            "size-full cursor-pointer"
        } else {
            "size-full"
        };
        div().class(cls(class)).node_ref(child.clone())
    }));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let size = Size::new(200.0, 200.0);
    frame_size(&mut tree, &mut layout, &mut text, size);
    let first = child_ref.id().expect("first child");

    tree.handle_event(pointer(PointerPhase::Move, 50.0, 50.0));
    assert_eq!(
        frame_size(&mut tree, &mut layout, &mut text, size).cursor,
        Cursor::Pointer
    );

    version.set(1);
    let output = frame_size(&mut tree, &mut layout, &mut text, size);
    let second = child_ref.id().expect("replacement child");
    assert_ne!(first, second);
    assert_eq!(output.cursor, Cursor::Default);
    assert_eq!(
        frame_size(&mut tree, &mut layout, &mut text, size).cursor,
        Cursor::Default
    );
}

#[test]
fn replacing_the_hovered_node_through_frame_root_respects_the_framed_root() {
    let first_version = signal(0_u32);
    let second_version = signal(0_u32);
    let first_ref = NodeRef::new();
    let second_ref = NodeRef::new();
    let first_child = first_ref.clone();
    let second_child = second_ref.clone();
    let mut tree = UiTree::new();
    let first = tree.mount_root(div().class(cls("w-[200px] h-[200px]")).child(move || {
        let _ = first_version.get();
        div()
            .class(cls("size-full cursor-pointer"))
            .node_ref(first_child.clone())
    }));
    let second = tree.mount_root(div().class(cls("w-[40px] h-[40px]")).child(move || {
        let _ = second_version.get();
        div()
            .class(cls("size-full cursor-pointer"))
            .node_ref(second_child.clone())
    }));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let size = Size::new(200.0, 200.0);
    frame_root_size(&mut tree, first, &mut layout, &mut text, size);
    frame_root_size(&mut tree, second, &mut layout, &mut text, size);

    tree.handle_event(pointer(PointerPhase::Move, 100.0, 100.0));
    assert_eq!(
        frame_root_size(&mut tree, first, &mut layout, &mut text, size).cursor,
        Cursor::Pointer
    );
    let first_initial = first_ref.id().expect("first root child");
    first_version.set(1);
    let output = frame_root_size(&mut tree, first, &mut layout, &mut text, size);
    assert_ne!(first_ref.id(), Some(first_initial));
    assert_eq!(output.cursor, Cursor::Pointer);

    tree.handle_event(pointer(PointerPhase::Move, 20.0, 20.0));
    assert_eq!(
        frame_root_size(&mut tree, second, &mut layout, &mut text, size).cursor,
        Cursor::Pointer
    );
    let second_initial = second_ref.id().expect("second root child");
    second_version.set(1);
    let output = frame_root_size(&mut tree, first, &mut layout, &mut text, size);
    assert_ne!(second_ref.id(), Some(second_initial));
    assert_eq!(
        output.cursor,
        Cursor::Default,
        "framing the first root must not report the second root's cursor"
    );
    assert_eq!(
        frame_root_size(&mut tree, second, &mut layout, &mut text, size).cursor,
        Cursor::Pointer
    );
}

#[test]
fn replacing_the_hovered_node_in_a_portal_keeps_its_cursor_in_the_same_frame() {
    let version = signal(0_u32);
    let child_ref = NodeRef::new();
    let child = child_ref.clone();
    let mut tree = UiTree::new();
    tree.mount_view(div().class(cls("size-full")).child(Portal::new().child(
        div().class(cls("size-full")).child(move || {
            let _ = version.get();
            div()
                .class(cls("size-full cursor-pointer"))
                .node_ref(child.clone())
        }),
    )));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let size = Size::new(200.0, 200.0);
    frame_size(&mut tree, &mut layout, &mut text, size);
    let first = child_ref.id().expect("first portal child");
    assert_eq!(tree.hit_test(Point::new(50.0, 50.0)), Some(first));

    tree.handle_event(pointer(PointerPhase::Move, 50.0, 50.0));
    assert_eq!(
        frame_size(&mut tree, &mut layout, &mut text, size).cursor,
        Cursor::Pointer
    );

    version.set(1);
    let output = frame_size(&mut tree, &mut layout, &mut text, size);
    let second = child_ref.id().expect("replacement portal child");
    assert_ne!(first, second);
    assert_eq!(output.cursor, Cursor::Pointer);
    assert_eq!(
        frame_size(&mut tree, &mut layout, &mut text, size).cursor,
        Cursor::Pointer
    );
}

/// The only animated node lies in an overlay layer or in a second mounted
/// root; hit testing must follow its animated transform there as well.
#[test]
fn hit_test_follows_animations_in_overlays_and_further_roots() {
    for in_overlay in [true, false] {
        let shifted = signal(false);
        let target = NodeRef::new();
        let animated = div()
            .node_ref(target.clone())
            .class(cls(
                "w-[40px] h-[40px] transition-transform duration-100 ease-linear translate-x-0",
            ))
            .class_if(shifted, cls("translate-x-[100px]"));
        let mut tree = UiTree::new();
        if in_overlay {
            tree.mount_view(div().child(Portal::new().child(animated)));
        } else {
            tree.mount_view(div());
            tree.mount_view(animated);
        }
        let mut layout = StubLayout::new();
        let mut text = FakeText::default();
        let start = Instant::now();
        let mut frame_after = |tree: &mut UiTree, millis: u64| {
            let mut services = FrameServices::new(&mut layout, &mut text);
            let now = start + Duration::from_millis(millis);
            tree.frame(&mut services, Size::new(200.0, 200.0), 1.0, now);
        };
        frame_after(&mut tree, 0);
        let target = target.id().expect("mounted");
        let origin = tree.visual_bounds(target).expect("laid out").origin;
        let resting = Point::new(origin.x + 5.0, origin.y + 5.0);
        let halfway = Point::new(origin.x + 55.0, origin.y + 5.0);
        assert_eq!(tree.hit_test(resting), Some(target), "{in_overlay}");
        assert_ne!(tree.hit_test(halfway), Some(target), "{in_overlay}");

        // Halfway through the transition the box covers 50 to 90 px, which
        // neither its start nor its end style does.
        shifted.set(true);
        frame_after(&mut tree, 16);
        frame_after(&mut tree, 66);
        assert_eq!(tree.hit_test(halfway), Some(target), "{in_overlay}");
        assert_ne!(tree.hit_test(resting), Some(target), "{in_overlay}");
    }
}

#[test]
fn releasing_another_button_during_a_left_drag_keeps_the_primary_sequence() {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let push = |log: &Rc<RefCell<Vec<String>>>, name: &'static str| {
        let log = log.clone();
        move |_cx: &mut rui_core::events::EventCtx<'_>| {
            log.borrow_mut().push(String::from(name));
        }
    };
    let node_ref = NodeRef::new();
    let press_log = log.clone();
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[200px]"))
            .node_ref(node_ref.clone())
            .on(Event::Press, move |cx| {
                press_log.borrow_mut().push(String::from("press"));
                cx.capture_pointer();
            })
            .on(Event::Release, push(&log, "release"))
            .on(Event::DragStart, push(&log, "drag-start"))
            .on(Event::Drag, push(&log, "drag"))
            .on(Event::DragEnd, push(&log, "drag-end"))
            .on(Event::Click, push(&log, "click")),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(300.0, 300.0));
    let node = node_ref.id().unwrap();
    let event = |phase: PointerPhase, x: f32, y: f32, button: Option<MouseButton>, left: bool| {
        let mut event = PointerEvent::new(phase, Point::new(x, y));
        event.button = button;
        event.buttons.left = left;
        InputEvent::Pointer(event)
    };

    tree.handle_event(event(
        PointerPhase::Down,
        50.0,
        50.0,
        Some(MouseButton::Left),
        true,
    ));
    tree.handle_event(event(PointerPhase::Move, 80.0, 50.0, None, true));
    assert_eq!(tree.pointer_capture(), Some(node));
    log.borrow_mut().clear();

    // The right button is released while the left drag is still running.
    tree.handle_event(event(
        PointerPhase::Up,
        80.0,
        50.0,
        Some(MouseButton::Right),
        true,
    ));
    assert_eq!(
        *log.borrow(),
        vec![String::from("release")],
        "the other button still delivers its Release, but no DragEnd"
    );
    assert_eq!(
        tree.pointer_capture(),
        Some(node),
        "the capture of the left press survives the right release"
    );

    // The left drag continues unaffected.
    tree.handle_event(event(PointerPhase::Move, 100.0, 50.0, None, true));
    assert_eq!(
        *log.borrow(),
        vec![String::from("release"), String::from("drag")]
    );

    tree.handle_event(event(
        PointerPhase::Up,
        100.0,
        50.0,
        Some(MouseButton::Left),
        false,
    ));
    assert_eq!(
        *log.borrow(),
        vec![
            String::from("release"),
            String::from("drag"),
            String::from("drag-end"),
            String::from("release"),
        ]
    );
    assert_eq!(tree.pointer_capture(), None);
}

#[test]
fn releasing_the_button_that_started_a_capture_releases_it() {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let push = |log: &Rc<RefCell<Vec<String>>>, name: &'static str| {
        let log = log.clone();
        move |_cx: &mut rui_core::events::EventCtx<'_>| {
            log.borrow_mut().push(String::from(name));
        }
    };
    let node_ref = NodeRef::new();
    let press_log = log.clone();
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[200px]"))
            .node_ref(node_ref.clone())
            .on(Event::Press, move |cx| {
                press_log.borrow_mut().push(String::from("press"));
                cx.capture_pointer();
            })
            .on(Event::Release, push(&log, "release")),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(300.0, 300.0));
    let node = node_ref.id().unwrap();
    let event = |phase: PointerPhase, x: f32, y: f32, button: Option<MouseButton>, right: bool| {
        let mut event = PointerEvent::new(phase, Point::new(x, y));
        event.button = button;
        event.buttons.right = right;
        InputEvent::Pointer(event)
    };

    // A right press starts its own sequence through the capture.
    tree.handle_event(event(
        PointerPhase::Down,
        50.0,
        50.0,
        Some(MouseButton::Right),
        true,
    ));
    assert_eq!(tree.pointer_capture(), Some(node));
    assert_eq!(*log.borrow(), vec![String::from("press")]);

    // Its release delivers Release and clears the capture again, so no
    // stale capture is left behind.
    tree.handle_event(event(
        PointerPhase::Up,
        50.0,
        50.0,
        Some(MouseButton::Right),
        false,
    ));
    assert_eq!(
        *log.borrow(),
        vec![String::from("press"), String::from("release")]
    );
    assert_eq!(tree.pointer_capture(), None);
}

#[test]
fn file_drop_events_route_and_dispatch() {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let mut tree = UiTree::new();
    let push = |log: &Rc<RefCell<Vec<String>>>, name: &'static str| {
        let log = log.clone();
        move |_cx: &mut rui_core::events::EventCtx<'_>| {
            log.borrow_mut().push(String::from(name));
        }
    };
    let drop_log = log.clone();
    let root = tree.mount_view(
        div()
            .class(cls("w-[100px] h-[100px]"))
            .on(Event::DragStart, push(&log, "drag-start"))
            .on(Event::Drag, push(&log, "drag"))
            .on(Event::DragEnd, push(&log, "drag-end"))
            .on(Event::Drop, move |cx| {
                let label = match cx.input() {
                    InputEvent::FileDrop(FileDropEvent::Dropped { paths, .. }) => paths
                        .iter()
                        .map(|path| path.to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join(","),
                    _ => String::from("?"),
                };
                drop_log.borrow_mut().push(format!("drop:{label}"));
            }),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(100.0, 100.0));
    let paths = vec![PathBuf::from("/tmp/a.txt")];
    tree.handle_event(InputEvent::FileDrop(FileDropEvent::Hovered {
        paths: paths.clone(),
        position: Point::new(10.0, 10.0),
    }));
    tree.handle_event(InputEvent::FileDrop(FileDropEvent::Hovered {
        paths: paths.clone(),
        position: Point::new(10.0, 10.0),
    }));
    tree.handle_event(InputEvent::FileDrop(FileDropEvent::Dropped {
        paths: paths.clone(),
        position: Point::new(10.0, 10.0),
    }));
    assert_eq!(
        &*log.borrow(),
        &[
            String::from("drag-start"),
            String::from("drag"),
            String::from("drop:/tmp/a.txt"),
            String::from("drag-end"),
        ]
    );
    tree.handle_event(InputEvent::FileDrop(FileDropEvent::Hovered {
        paths: paths.clone(),
        position: Point::new(10.0, 10.0),
    }));
    tree.handle_event(InputEvent::FileDrop(FileDropEvent::Left));
    assert_eq!(log.borrow().last().map(String::as_str), Some("drag-end"));
    assert!(tree.node(root).is_some());
}

#[test]
fn tab_order_focus_visible_and_scope_restore() {
    let mut tree = UiTree::new();
    let zero_ref = NodeRef::new();
    let positive2_ref = NodeRef::new();
    let positive1_ref = NodeRef::new();
    let negative_ref = NodeRef::new();
    let disabled_ref = NodeRef::new();
    let hidden_ref = NodeRef::new();
    let panel_ref = NodeRef::new();
    let panel1_ref = NodeRef::new();
    let panel2_ref = NodeRef::new();
    let outside_ref = NodeRef::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[300px] h-[300px] relative"))
            .child(
                abs_box(0.0, 0.0, 100.0, 20.0, "focus-visible:opacity-50")
                    .attr("tabindex", "0")
                    .node_ref(zero_ref.clone()),
            )
            .child(
                abs_box(0.0, 20.0, 100.0, 20.0, "")
                    .attr("tabindex", "2")
                    .node_ref(positive2_ref.clone()),
            )
            .child(
                abs_box(0.0, 40.0, 100.0, 20.0, "focus-visible:opacity-50")
                    .attr("tabindex", "1")
                    .node_ref(positive1_ref.clone()),
            )
            .child(
                abs_box(0.0, 60.0, 100.0, 20.0, "")
                    .attr("tabindex", "-1")
                    .node_ref(negative_ref.clone()),
            )
            .child(
                abs_box(0.0, 80.0, 100.0, 20.0, "")
                    .attr("tabindex", "0")
                    .attr("disabled", true)
                    .node_ref(disabled_ref.clone()),
            )
            .child(
                abs_box(0.0, 100.0, 100.0, 20.0, "hidden")
                    .attr("tabindex", "0")
                    .node_ref(hidden_ref.clone()),
            )
            .child(
                abs_box(120.0, 0.0, 100.0, 100.0, "")
                    .node_ref(panel_ref.clone())
                    .child(
                        abs_box(0.0, 0.0, 100.0, 20.0, "")
                            .attr("tabindex", "0")
                            .node_ref(panel1_ref.clone()),
                    )
                    .child(
                        abs_box(0.0, 20.0, 100.0, 20.0, "")
                            .attr("tabindex", "0")
                            .node_ref(panel2_ref.clone()),
                    ),
            )
            .child(
                abs_box(120.0, 120.0, 100.0, 20.0, "")
                    .attr("tabindex", "0")
                    .node_ref(outside_ref.clone()),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(400.0, 400.0));

    let zero = zero_ref.id().unwrap();
    let positive1 = positive1_ref.id().unwrap();
    let positive2 = positive2_ref.id().unwrap();
    let panel = panel_ref.id().unwrap();
    let panel1 = panel1_ref.id().unwrap();
    let panel2 = panel2_ref.id().unwrap();
    let outside = outside_ref.id().unwrap();
    let negative = negative_ref.id().unwrap();
    let disabled = disabled_ref.id().unwrap();
    let hidden = hidden_ref.id().unwrap();

    tree.handle_event(tab_event(false));
    assert_eq!(tree.focus().focused(), Some(positive1));
    assert!(tree.focus().focus_visible());
    frame_size(&mut tree, &mut layout, &mut text, Size::new(400.0, 400.0));
    assert!((tree.node(positive1).unwrap().computed_style().opacity - 0.5).abs() < 1.0e-4);

    tree.handle_event(tab_event(false));
    assert_eq!(tree.focus().focused(), Some(positive2));
    tree.handle_event(tab_event(false));
    assert_eq!(tree.focus().focused(), Some(zero));
    tree.handle_event(tab_event(false));
    assert_eq!(tree.focus().focused(), Some(panel1));
    tree.handle_event(tab_event(false));
    assert_eq!(tree.focus().focused(), Some(panel2));
    tree.handle_event(tab_event(false));
    assert_eq!(tree.focus().focused(), Some(outside));
    tree.handle_event(tab_event(false));
    assert_eq!(tree.focus().focused(), Some(positive1));
    tree.handle_event(tab_event(true));
    assert_eq!(tree.focus().focused(), Some(outside));

    tree.handle_event(pointer(PointerPhase::Down, 50.0, 10.0));
    assert_eq!(tree.focus().focused(), Some(zero));
    assert!(!tree.focus().focus_visible());
    frame_size(&mut tree, &mut layout, &mut text, Size::new(400.0, 400.0));
    assert_eq!(tree.node(zero).unwrap().computed_style().opacity, 1.0);

    tree.focus_mut().focus(outside, false);
    tree.focus_mut()
        .push_scope_for(FocusScope::new(7).trapping().restoring(), panel);
    assert!(tree.focus().is_trapped());
    assert_eq!(tree.focus().top_scope_root(), Some(panel));
    tree.handle_event(tab_event(false));
    assert_eq!(tree.focus().focused(), Some(panel1));
    tree.handle_event(tab_event(false));
    assert_eq!(tree.focus().focused(), Some(panel2));
    tree.handle_event(tab_event(false));
    assert_eq!(tree.focus().focused(), Some(panel1));
    tree.handle_event(tab_event(true));
    assert_eq!(tree.focus().focused(), Some(panel2));
    let popped = tree.focus_mut().pop_scope();
    assert_eq!(popped.map(|scope| scope.id), Some(7));
    assert_eq!(tree.focus().focused(), Some(outside));
    assert!(!tree.focus().focus_visible());
    assert!(tree.node(root).is_some());
    let _ = (negative, disabled, hidden);

    let mut tree = UiTree::new();
    let first_ref = NodeRef::new();
    let second_ref = NodeRef::new();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px]"))
            .on(Event::KeyDown, |cx| cx.prevent_default())
            .child(
                abs_box(0.0, 0.0, 100.0, 20.0, "")
                    .attr("tabindex", "0")
                    .node_ref(first_ref.clone()),
            )
            .child(
                abs_box(0.0, 20.0, 100.0, 20.0, "")
                    .attr("tabindex", "0")
                    .node_ref(second_ref.clone()),
            ),
    );
    frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 100.0));
    let first = first_ref.id().unwrap();
    tree.focus_mut().focus(first, true);
    tree.handle_event(tab_event(false));
    assert_eq!(tree.focus().focused(), Some(first));
}

#[test]
fn tab_from_a_non_candidate_continues_from_its_document_position() {
    let first_ref = NodeRef::new();
    let middle_ref = NodeRef::new();
    let last_ref = NodeRef::new();
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px]"))
            .child(
                abs_box(0.0, 0.0, 100.0, 20.0, "")
                    .attr("tabindex", "0")
                    .node_ref(first_ref.clone()),
            )
            .child(
                abs_box(0.0, 20.0, 100.0, 20.0, "")
                    .attr("tabindex", "-1")
                    .node_ref(middle_ref.clone()),
            )
            .child(
                abs_box(0.0, 40.0, 100.0, 20.0, "")
                    .attr("tabindex", "0")
                    .node_ref(last_ref.clone()),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 100.0));
    let first = first_ref.id().unwrap();
    let middle = middle_ref.id().unwrap();
    let last = last_ref.id().unwrap();

    // Tab from the tabindex=-1 node continues forward from its document
    // position instead of jumping to the first candidate.
    tree.focus_mut().focus(middle, false);
    tree.handle_event(tab_event(false));
    assert_eq!(tree.focus().focused(), Some(last));
    tree.handle_event(tab_event(false));
    assert_eq!(tree.focus().focused(), Some(first));

    // Shift+Tab continues backward from its document position.
    tree.focus_mut().focus(middle, false);
    tree.handle_event(tab_event(true));
    assert_eq!(tree.focus().focused(), Some(first));
    tree.handle_event(tab_event(true));
    assert_eq!(tree.focus().focused(), Some(last));
}

#[test]
fn tab_from_a_non_candidate_continues_inside_a_focus_trap() {
    let panel_ref = NodeRef::new();
    let first_ref = NodeRef::new();
    let middle_ref = NodeRef::new();
    let last_ref = NodeRef::new();
    let outside_ref = NodeRef::new();
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[400px] h-[400px] relative"))
            .child(
                abs_box(0.0, 0.0, 200.0, 200.0, "")
                    .node_ref(panel_ref.clone())
                    .child(
                        abs_box(0.0, 0.0, 100.0, 20.0, "")
                            .attr("tabindex", "0")
                            .node_ref(first_ref.clone()),
                    )
                    .child(
                        abs_box(0.0, 20.0, 100.0, 20.0, "")
                            .attr("tabindex", "-1")
                            .node_ref(middle_ref.clone()),
                    )
                    .child(
                        abs_box(0.0, 40.0, 100.0, 20.0, "")
                            .attr("tabindex", "0")
                            .node_ref(last_ref.clone()),
                    ),
            )
            .child(
                abs_box(250.0, 0.0, 100.0, 20.0, "")
                    .attr("tabindex", "0")
                    .node_ref(outside_ref.clone()),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(400.0, 400.0));
    let panel = panel_ref.id().unwrap();
    let first = first_ref.id().unwrap();
    let middle = middle_ref.id().unwrap();
    let last = last_ref.id().unwrap();
    let outside = outside_ref.id().unwrap();

    tree.focus_mut().focus(outside, false);
    tree.focus_mut()
        .push_scope_for(FocusScope::new(7).trapping().restoring(), panel);
    assert!(tree.focus().is_trapped());

    // Within the trap, Tab from the tabindex=-1 node continues from its
    // document position and wraps inside the trap.
    tree.focus_mut().focus(middle, false);
    tree.handle_event(tab_event(false));
    assert_eq!(tree.focus().focused(), Some(last));
    tree.handle_event(tab_event(false));
    assert_eq!(tree.focus().focused(), Some(first));

    tree.focus_mut().focus(middle, false);
    tree.handle_event(tab_event(true));
    assert_eq!(tree.focus().focused(), Some(first));
}

#[test]
fn access_update_is_incremental_and_actions_translate_to_events() {
    let label = signal(String::from("Save"));
    let mut tree = UiTree::new();
    let button_ref = NodeRef::new();
    let checkbox_ref = NodeRef::new();
    let slider_ref = NodeRef::new();
    let input_ref = NodeRef::new();
    let expanded_ref = NodeRef::new();
    let clicks = Rc::new(Cell::new(0_u32));
    let toggles = Rc::new(Cell::new(0_u32));
    let expand_clicks = Rc::new(Cell::new(0_u32));
    let increments = Rc::new(Cell::new(0_u32));
    let typed = Rc::new(RefCell::new(Vec::<String>::new()));
    let root = tree.mount_view(
        div()
            .class(cls("w-[300px] h-[200px] relative"))
            .child(
                abs_box(0.0, 0.0, 80.0, 30.0, "")
                    .role(AccessRole::Button)
                    .label(label)
                    .test_id("save")
                    .node_ref(button_ref.clone())
                    .on(Event::Click, {
                        let clicks = clicks.clone();
                        move |_cx| clicks.set(clicks.get() + 1)
                    }),
            )
            .child(
                abs_box(0.0, 40.0, 40.0, 20.0, "")
                    .role(AccessRole::Checkbox)
                    .attr("aria-checked", "true")
                    .node_ref(checkbox_ref.clone())
                    .on(Event::Click, {
                        let toggles = toggles.clone();
                        move |_cx| toggles.set(toggles.get() + 1)
                    }),
            )
            .child(
                abs_box(0.0, 70.0, 100.0, 20.0, "")
                    .role(AccessRole::Slider)
                    .attr("aria-valuenow", "5")
                    .node_ref(slider_ref.clone())
                    .on(Event::KeyDown, {
                        let increments = increments.clone();
                        move |cx| {
                            if matches!(
                                cx.input(),
                                InputEvent::Key(KeyEvent {
                                    key: Key::Named(NamedKey::ArrowUp),
                                    ..
                                })
                            ) {
                                increments.set(increments.get() + 1);
                            }
                        }
                    }),
            )
            .child(
                abs_box(0.0, 100.0, 100.0, 20.0, "")
                    .role(AccessRole::TextInput)
                    .attr("value", "abc")
                    .node_ref(input_ref.clone())
                    .on(Event::TextInput, {
                        let typed = typed.clone();
                        move |cx| match cx.input() {
                            InputEvent::Ime(ImeEvent::Commit(text)) => {
                                typed.borrow_mut().push(text.clone());
                            }
                            InputEvent::Access(AccessEvent {
                                action: AccessAction::SetValue(text),
                                ..
                            }) => {
                                typed.borrow_mut().push(text.clone());
                            }
                            _ => {}
                        }
                    }),
            )
            .child(
                abs_box(0.0, 130.0, 100.0, 20.0, "")
                    .role(AccessRole::Button)
                    .attr("aria-expanded", "false")
                    .node_ref(expanded_ref.clone())
                    .on(Event::Click, {
                        let expand_clicks = expand_clicks.clone();
                        move |_cx| expand_clicks.set(expand_clicks.get() + 1)
                    }),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let first = frame_size(&mut tree, &mut layout, &mut text, Size::new(400.0, 300.0));
    let button = button_ref.id().unwrap();
    let checkbox = checkbox_ref.id().unwrap();
    let slider = slider_ref.id().unwrap();
    let input = input_ref.id().unwrap();
    let expanded = expanded_ref.id().unwrap();
    let node_of = |update: &rui_core::access::AccessUpdate, id: NodeId| {
        update
            .nodes
            .iter()
            .find(|node| node.id == id)
            .cloned()
            .unwrap_or_else(|| panic!("missing access node {id:?}"))
    };
    let button_node = node_of(&first.a11y, button);
    assert_eq!(button_node.role, AccessRole::Button);
    assert_eq!(button_node.label.as_deref(), Some("Save"));
    assert_eq!(button_node.test_id.as_deref(), Some("save"));
    assert_eq!(button_node.bounds, Rect::new(0.0, 0.0, 80.0, 30.0));
    assert!(button_node.focusable);
    assert!(!button_node.focused);
    assert!(button_node.actions.contains(&AccessAction::Click));
    assert_eq!(
        node_of(&first.a11y, checkbox).checked,
        Some(AccessChecked::True)
    );
    assert_eq!(node_of(&first.a11y, slider).value.as_deref(), Some("5"));
    assert_eq!(node_of(&first.a11y, input).value.as_deref(), Some("abc"));
    assert_eq!(node_of(&first.a11y, expanded).expanded, Some(false));
    assert!(tree.access_actions(button).contains(&AccessAction::Click));
    assert!(tree.access_actions(button).contains(&AccessAction::Focus));
    assert!(
        tree.access_actions(checkbox)
            .contains(&AccessAction::Toggle)
    );
    assert!(
        tree.access_actions(slider)
            .contains(&AccessAction::Increment)
    );
    assert!(
        tree.access_actions(slider)
            .contains(&AccessAction::Decrement)
    );
    assert!(
        tree.access_actions(input)
            .contains(&AccessAction::SetValue(String::from("abc")))
    );
    assert!(
        tree.access_actions(expanded)
            .contains(&AccessAction::Expand)
    );

    assert!(tree.access_action(button, AccessAction::Click));
    assert_eq!(clicks.get(), 1);
    assert!(tree.access_action(checkbox, AccessAction::Toggle));
    assert_eq!(toggles.get(), 1);
    assert!(tree.access_action(expanded, AccessAction::Expand));
    assert_eq!(expand_clicks.get(), 1);
    assert!(tree.access_action(slider, AccessAction::Increment));
    assert_eq!(increments.get(), 1);
    assert!(tree.access_action(input, AccessAction::SetValue(String::from("hello"))));
    assert_eq!(&*typed.borrow(), &[String::from("hello")]);

    let unchanged = frame_size(&mut tree, &mut layout, &mut text, Size::new(400.0, 300.0));
    assert!(unchanged.a11y.is_empty());

    label.set(String::from("Save all"));
    flush_requests(&mut tree);
    let renamed = frame_size(&mut tree, &mut layout, &mut text, Size::new(400.0, 300.0));
    assert_eq!(renamed.a11y.nodes.len(), 1);
    assert_eq!(renamed.a11y.nodes[0].id, button);
    assert_eq!(renamed.a11y.nodes[0].label.as_deref(), Some("Save all"));
    assert_eq!(renamed.a11y.focus, None);
    assert!(!renamed.a11y.focus_cleared);

    assert!(tree.access_action(button, AccessAction::Focus));
    assert_eq!(tree.focus().focused(), Some(button));
    assert!(tree.access_actions(button).contains(&AccessAction::Blur));
    let focused = frame_size(&mut tree, &mut layout, &mut text, Size::new(400.0, 300.0));
    assert_eq!(focused.a11y.focus, Some(button));
    assert!(
        focused
            .a11y
            .nodes
            .iter()
            .find(|node| node.id == button)
            .is_some_and(|node| node.focused)
    );
    let after_focus = frame_size(&mut tree, &mut layout, &mut text, Size::new(400.0, 300.0));
    assert!(after_focus.a11y.is_empty());

    tree.remove_subtree(button);
    let removed = frame_size(&mut tree, &mut layout, &mut text, Size::new(400.0, 300.0));
    assert!(removed.a11y.removed.contains(&button));
    assert!(removed.a11y.focus_cleared);
    assert_eq!(removed.a11y.focus, None);
    assert_eq!(tree.focus().focused(), None);
    assert!(tree.node(root).is_some());
}

#[test]
fn static_text_carries_its_content_in_value_not_label() {
    let mut tree = UiTree::new();
    let mut layout = StubLayout::new();
    let mut text_system = FakeText::default();
    tree.mount_view(
        div().child(text("Hello").test_id("plain")).child(
            div()
                .role(AccessRole::StaticText)
                .attr("aria-label", "Greeting")
                .test_id("named")
                .child(text("World")),
        ),
    );
    let output = frame(&mut tree, &mut layout, &mut text_system);
    let node_of = |id: &str| {
        output
            .a11y
            .nodes
            .iter()
            .find(|node| node.test_id.as_deref() == Some(id))
            .unwrap_or_else(|| panic!("missing access node {id}"))
    };
    // AccessKit reads the text of a Role::Label node from `value`, so the
    // pipeline puts static text content there instead of into `label`.
    let plain = node_of("plain");
    assert_eq!(plain.role, AccessRole::StaticText);
    assert_eq!(plain.value.as_deref(), Some("Hello"));
    assert_eq!(plain.label, None);
    // An explicit aria-label remains the accessible name next to the value.
    let named = node_of("named");
    assert_eq!(named.role, AccessRole::StaticText);
    assert_eq!(named.label.as_deref(), Some("Greeting"));
    assert_eq!(named.value.as_deref(), Some("World"));
}

#[test]
fn aria_range_live_and_modal_attributes_parse_into_access_fields() {
    let mut tree = UiTree::new();
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    tree.mount_view(
        div()
            .role(AccessRole::Slider)
            .attr("aria-valuenow", "30")
            .attr("aria-valuemin", "0")
            .attr("aria-valuemax", "100")
            .attr("data-a11y-step", "5")
            .attr("data-a11y-big-step", "25")
            .attr("aria-orientation", "vertical")
            .test_id("slider")
            .child(
                div()
                    .role(AccessRole::Status)
                    .attr("aria-live", "assertive")
                    .test_id("status"),
            )
            .child(
                div()
                    .role(AccessRole::Dialog)
                    .attr("aria-modal", "true")
                    .test_id("dialog"),
            ),
    );
    let output = frame(&mut tree, &mut layout, &mut text);
    let node_of = |id: &str| {
        output
            .a11y
            .nodes
            .iter()
            .find(|node| node.test_id.as_deref() == Some(id))
            .unwrap_or_else(|| panic!("missing access node {id}"))
    };
    let slider = node_of("slider");
    assert_eq!(slider.value.as_deref(), Some("30"));
    assert_eq!(slider.numeric_value, Some(30.0));
    assert_eq!(slider.min_numeric_value, Some(0.0));
    assert_eq!(slider.max_numeric_value, Some(100.0));
    assert_eq!(slider.numeric_value_step, Some(5.0));
    assert_eq!(slider.numeric_value_jump, Some(25.0));
    assert_eq!(slider.orientation, Some(AccessOrientation::Vertical));
    assert_eq!(slider.live, None);
    assert!(!slider.modal);
    let status = node_of("status");
    assert_eq!(status.live, Some(AccessLive::Assertive));
    let dialog = node_of("dialog");
    assert!(dialog.modal);
}

#[test]
fn aria_invalid_parses_into_access_invalid() {
    let mut tree = UiTree::new();
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    tree.mount_view(
        div()
            .child(
                div()
                    .role(AccessRole::TextInput)
                    .attr("aria-invalid", "true")
                    .test_id("invalid"),
            )
            .child(
                div()
                    .role(AccessRole::TextInput)
                    .attr("aria-invalid", "grammar")
                    .test_id("grammar"),
            )
            .child(
                div()
                    .role(AccessRole::TextInput)
                    .attr("aria-invalid", "spelling")
                    .test_id("spelling"),
            )
            .child(
                div()
                    .role(AccessRole::TextInput)
                    .attr("aria-invalid", "false")
                    .test_id("valid"),
            ),
    );
    let output = frame(&mut tree, &mut layout, &mut text);
    let invalid_of = |id: &str| {
        output
            .a11y
            .nodes
            .iter()
            .find(|node| node.test_id.as_deref() == Some(id))
            .unwrap_or_else(|| panic!("missing access node {id}"))
            .invalid
    };
    assert_eq!(invalid_of("invalid"), Some(AccessInvalid::True));
    assert_eq!(invalid_of("grammar"), Some(AccessInvalid::Grammar));
    assert_eq!(invalid_of("spelling"), Some(AccessInvalid::Spelling));
    assert_eq!(invalid_of("valid"), None);
}

#[test]
fn reactive_aria_invalid_emits_incremental_access_update() {
    let mut tree = UiTree::new();
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let invalid = signal(false);
    tree.mount_view(
        div()
            .role(AccessRole::TextInput)
            .attr(
                "aria-invalid",
                move || {
                    if invalid.get() { "true" } else { "false" }
                },
            )
            .test_id("field"),
    );

    let first = frame(&mut tree, &mut layout, &mut text);
    let node = first
        .a11y
        .nodes
        .iter()
        .find(|n| n.test_id.as_deref() == Some("field"))
        .expect("initial field");
    assert_eq!(node.invalid, None);

    invalid.set(true);
    let second = frame(&mut tree, &mut layout, &mut text);
    let node = second
        .a11y
        .nodes
        .iter()
        .find(|n| n.test_id.as_deref() == Some("field"))
        .expect("updated field after invalid=true");
    assert_eq!(node.invalid, Some(AccessInvalid::True));

    invalid.set(false);
    let third = frame(&mut tree, &mut layout, &mut text);
    let node = third
        .a11y
        .nodes
        .iter()
        .find(|n| n.test_id.as_deref() == Some("field"))
        .expect("updated field after invalid=false");
    assert_eq!(node.invalid, None);
}

#[test]
fn set_numeric_value_dispatches_an_access_event_on_change() {
    let mut tree = UiTree::new();
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let target = Rc::clone(&seen);
    let node_ref = NodeRef::new();
    tree.mount_view(
        div()
            .role(AccessRole::Slider)
            .node_ref(node_ref.clone())
            .on(Event::Change, move |cx| {
                if let InputEvent::Access(access) = cx.input() {
                    target.borrow_mut().push(access.action.clone());
                }
            }),
    );
    let _ = frame(&mut tree, &mut layout, &mut text);
    let id = node_ref.id().expect("slider node");
    assert!(tree.access_action(id, AccessAction::SetNumericValue(42.0)));
    assert_eq!(
        seen.borrow().as_slice(),
        &[AccessAction::SetNumericValue(42.0)]
    );
}

#[test]
fn access_input_events_keep_the_requested_target() {
    let mut tree = UiTree::new();
    let first_ref = NodeRef::new();
    let second_ref = NodeRef::new();
    let first_clicks = Rc::new(Cell::new(0));
    let second_clicks = Rc::new(Cell::new(0));
    tree.mount_view(
        div()
            .child(
                div()
                    .role(AccessRole::Button)
                    .attr("tabindex", "0")
                    .node_ref(first_ref.clone())
                    .on(Event::Click, {
                        let clicks = Rc::clone(&first_clicks);
                        move |_cx| clicks.set(clicks.get() + 1)
                    }),
            )
            .child(
                div()
                    .role(AccessRole::Button)
                    .node_ref(second_ref.clone())
                    .on(Event::Click, {
                        let clicks = Rc::clone(&second_clicks);
                        move |_cx| clicks.set(clicks.get() + 1)
                    }),
            ),
    );
    let first = first_ref.id().unwrap();
    let second = second_ref.id().unwrap();
    tree.focus_mut().focus(first, true);

    tree.handle_event(InputEvent::Access(AccessEvent::new(
        second,
        AccessAction::Click,
    )));

    assert_eq!(first_clicks.get(), 0);
    assert_eq!(second_clicks.get(), 1);
    assert_eq!(tree.focus().focused(), Some(first));
}

#[test]
fn text_selection_actions_return_through_the_input_pipeline() {
    let mut tree = UiTree::new();
    let actions = Rc::new(RefCell::new(Vec::new()));
    let root = tree.mount_view(div().role(AccessRole::TextInput).on(Event::TextInput, {
        let actions = Rc::clone(&actions);
        move |cx| {
            if let InputEvent::Access(event) = cx.input() {
                actions.borrow_mut().push(event.action.clone());
            }
        }
    }));
    let caret = rui_core::access::AccessTextPosition::new(root, 1);
    let selection = rui_core::access::AccessTextSelection::new(caret, caret);

    tree.handle_event(InputEvent::Access(AccessEvent::new(
        root,
        AccessAction::ReplaceSelectedText(String::from("new")),
    )));
    tree.handle_event(InputEvent::Access(AccessEvent::new(
        root,
        AccessAction::SetTextSelection(selection),
    )));

    assert_eq!(
        *actions.borrow(),
        vec![
            AccessAction::ReplaceSelectedText(String::from("new")),
            AccessAction::SetTextSelection(selection),
        ]
    );
}

#[test]
fn system_settings_drive_rem_lengths_and_reduced_motion() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(div().class(cls("w-[2rem] motion-reduce:opacity-50")));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let style = tree.node(root).unwrap().computed_style();
    assert_eq!(style.width, rui_style::Length::Px(32.0));
    assert_eq!(style.opacity, 1.0);

    tree.handle_event(InputEvent::Window(WindowEvent::SettingsChanged(
        SystemSettings {
            dark_mode: false,
            reduced_motion: true,
            font_scale: 2.0,
        },
    )));
    frame(&mut tree, &mut layout, &mut text);
    let style = tree.node(root).unwrap().computed_style();
    assert_eq!(style.width, rui_style::Length::Px(64.0));
    assert_eq!(style.opacity, 0.5);

    tree.handle_event(InputEvent::Window(WindowEvent::SettingsChanged(
        SystemSettings {
            dark_mode: false,
            reduced_motion: false,
            font_scale: f32::NAN,
        },
    )));
    frame(&mut tree, &mut layout, &mut text);
    let style = tree.node(root).unwrap().computed_style();
    assert_eq!(style.width, rui_style::Length::Px(32.0));
    assert_eq!(style.opacity, 1.0);
}

#[test]
fn multiple_roots_frame_independently() {
    let mut tree = UiTree::new();
    let first_ref = NodeRef::new();
    let second_ref = NodeRef::new();
    let first = tree.mount_root(
        div()
            .node_ref(first_ref.clone())
            .class(cls("w-[200px] h-[200px] bg-[#ff0000]")),
    );
    let second = tree.mount_root(
        div()
            .node_ref(second_ref.clone())
            .class(cls("w-[50px] h-[50px] bg-[#0000ff]")),
    );
    assert_eq!(tree.roots(), &[first, second]);
    assert_eq!(tree.root(), Some(first));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let out_first = frame_root_size(
        &mut tree,
        first,
        &mut layout,
        &mut text,
        Size::new(300.0, 300.0),
    );
    assert_eq!(first_ref.bounds(), Some(Rect::new(0.0, 0.0, 200.0, 200.0)));
    assert_eq!(layout.compute_calls, 1);
    let out_second = frame_root_size(
        &mut tree,
        second,
        &mut layout,
        &mut text,
        Size::new(100.0, 100.0),
    );
    assert_eq!(second_ref.bounds(), Some(Rect::new(0.0, 0.0, 50.0, 50.0)));
    assert_eq!(layout.compute_calls, 2);
    assert_ne!(out_first.scene, out_second.scene);
    assert_eq!(tree.hit_test(Point::new(10.0, 10.0)), Some(second));
    assert_eq!(tree.hit_test(Point::new(100.0, 100.0)), Some(first));

    let out_first_again = frame_root_size(
        &mut tree,
        first,
        &mut layout,
        &mut text,
        Size::new(300.0, 300.0),
    );
    assert_eq!(layout.compute_calls, 2);
    assert!(out_first_again.a11y.is_empty());

    tree.remove_subtree(second);
    assert_eq!(tree.roots(), &[first]);
    assert_eq!(tree.hit_test(Point::new(10.0, 10.0)), Some(first));
    let after_remove = frame_root_size(
        &mut tree,
        first,
        &mut layout,
        &mut text,
        Size::new(300.0, 300.0),
    );
    assert_eq!(first_ref.bounds(), Some(Rect::new(0.0, 0.0, 200.0, 200.0)));
    assert!(after_remove.a11y.removed.contains(&second));
    assert!(layout.removes >= 1);
}

#[test]
fn paint_builds_border_ring_outline_shadow_and_gradient() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div().class(cls(
            "w-[100px] h-[40px] bg-[#112233] border-2 border-[#ff0000] rounded-lg ring-2 ring-[#00ff00] ring-offset-2 outline-2 outline-[#0000ff] outline-offset-1 shadow-lg",
        )),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let output = frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 200.0));
    let items = &output.scene.layers()[0].items;
    let shadows: Vec<_> = items
        .iter()
        .filter_map(|item| match item {
            SceneItem::Shadow(shadow) => Some(shadow),
            _ => None,
        })
        .collect();
    assert!(!shadows.is_empty());
    assert!(shadows.iter().all(|shadow| !shadow.inset));
    let quads = quads_of(items);
    assert_eq!(quads.len(), 3);
    let ring = &quads[0];
    assert_eq!(ring.rect, Rect::new(-4.0, -4.0, 108.0, 48.0));
    assert_eq!(ring.radii, Corners::all(12.0));
    let ring_border = ring.border.expect("ring border");
    assert_eq!(ring_border.widths, Insets::all(2.0));
    assert_eq!(ring_border.color.to_u8(), [0, 255, 0, 255]);
    assert_eq!(ring.fill, Brush::Solid(Rgba::TRANSPARENT));

    let base = &quads[1];
    assert_eq!(base.rect, Rect::new(0.0, 0.0, 100.0, 40.0));
    assert_eq!(solid_u8(&base.fill), [0x11, 0x22, 0x33, 255]);
    assert_eq!(base.radii, Corners::all(8.0));
    let border = base.border.expect("border");
    assert_eq!(border.widths, Insets::all(2.0));
    assert_eq!(border.color.to_u8(), [255, 0, 0, 255]);

    let outline = &quads[2];
    assert_eq!(outline.rect, Rect::new(-3.0, -3.0, 106.0, 46.0));
    assert_eq!(outline.radii, Corners::all(11.0));
    let outline_border = outline.border.expect("outline border");
    assert_eq!(outline_border.widths, Insets::all(2.0));
    assert_eq!(outline_border.color.to_u8(), [0, 0, 255, 255]);
    assert!(tree.node(root).is_some());

    let mut tree = UiTree::new();
    let root = tree.mount_view(div().class(cls(
        "w-[100px] h-[40px] bg-linear-to-r from-[#ff0000] to-[#0000ff]",
    )));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let output = frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 200.0));
    let quads = quads_of(&output.scene.layers()[0].items);
    assert_eq!(quads.len(), 1);
    let Brush::LinearGradient(gradient) = &quads[0].fill else {
        panic!("expected linear gradient, got {:?}", quads[0].fill);
    };
    assert!((gradient.start.x - 0.0).abs() < 1.0e-4);
    assert!((gradient.start.y - 20.0).abs() < 1.0e-4);
    assert!((gradient.end.x - 100.0).abs() < 1.0e-4);
    assert!((gradient.end.y - 20.0).abs() < 1.0e-4);
    assert_eq!(gradient.stops.len(), 2);
    assert!((gradient.stops[0].offset - 0.0).abs() < 1.0e-4);
    assert_eq!(gradient.stops[0].color.to_u8(), [255, 0, 0, 255]);
    assert!((gradient.stops[1].offset - 1.0).abs() < 1.0e-4);
    assert_eq!(gradient.stops[1].color.to_u8(), [0, 0, 255, 255]);
    assert!(tree.node(root).is_some());
}

#[test]
fn text_decorations_paint_after_glyphs_at_content_origin() {
    let mut tree = UiTree::new();
    tree.mount_view(text("Hi").class(cls("p-[6px] text-[#ff0000]")));
    let mut layout = StubLayout::new();
    let mut text = FakeText {
        decorations: vec![
            TextDecorationLine {
                rect: Rect::new(0.0, 13.0, 16.0, 1.0),
                color: Rgba::WHITE,
            },
            TextDecorationLine {
                rect: Rect::new(0.0, 7.0, 16.0, 2.0),
                color: Rgba::new(0.0, 0.0, 1.0, 1.0),
            },
        ],
        ..FakeText::default()
    };
    let output = frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 200.0));
    let items = &output.scene.layers()[0].items;
    let glyph_index = items
        .iter()
        .position(|item| matches!(item, SceneItem::GlyphRun(_)))
        .expect("glyph run");
    let glyphs = glyphs_of(items);
    assert_eq!(glyphs.len(), 1);
    assert_eq!(glyphs[0].glyphs.first().unwrap().x, 6.0);
    assert_eq!(glyphs[0].glyphs.first().unwrap().y, 22.0);
    assert_eq!(glyphs[0].color.to_u8(), [255, 0, 0, 255]);

    let quads = quads_of(items);
    assert_eq!(quads.len(), 2);
    assert_eq!(quads[0].rect, Rect::new(6.0, 19.0, 16.0, 1.0));
    assert_eq!(solid_u8(&quads[0].fill), [255, 0, 0, 255]);
    assert_eq!(quads[0].radii, Corners::ZERO);
    assert!(quads[0].border.is_none());
    assert_eq!(quads[1].rect, Rect::new(6.0, 13.0, 16.0, 2.0));
    assert_eq!(solid_u8(&quads[1].fill), [255, 0, 0, 255]);

    let first_quad_index = items
        .iter()
        .position(|item| matches!(item, SceneItem::Quad(_)))
        .expect("decoration quad");
    assert!(
        first_quad_index > glyph_index,
        "decorations must be painted after glyph runs"
    );
}

#[test]
fn text_decorations_paint_inside_transformed_and_clipped_layer() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls(
                "w-[100px] h-[40px] p-[4px] translate-x-[10px] overflow-hidden opacity-50",
            ))
            .child(text("Hi").class(cls("p-[2px] text-[#ff0000]"))),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText {
        decorations: vec![TextDecorationLine {
            rect: Rect::new(0.0, 13.0, 16.0, 1.0),
            color: Rgba::WHITE,
        }],
        ..FakeText::default()
    };
    let output = frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 200.0));

    let root_layer = &output.scene.layers()[0];
    let SceneItem::Layer(outer) = &root_layer.items[0] else {
        panic!("expected outer transform layer, got {:?}", root_layer.items);
    };
    assert_eq!(outer.id, LayerId(root.0 * 2));
    assert_eq!(outer.transform, Affine::translate(10.0, 0.0));
    assert_eq!(outer.opacity, 0.5);
    assert!(outer.clips.is_empty());
    let SceneItem::Layer(inner) = &outer.items[0] else {
        panic!("expected inner clip layer");
    };
    assert_eq!(inner.id, LayerId(root.0 * 2 + 1));
    assert_eq!(inner.opacity, 1.0);
    assert_eq!(
        inner.clips,
        vec![Clip::rect(Rect::new(0.0, 0.0, 100.0, 40.0))]
    );
    let glyph_index = inner
        .items
        .iter()
        .position(|item| matches!(item, SceneItem::GlyphRun(_)))
        .expect("glyph run in clipped layer");
    let quad_index = inner
        .items
        .iter()
        .position(|item| matches!(item, SceneItem::Quad(_)))
        .expect("decoration quad in clipped layer");
    assert!(quad_index > glyph_index);

    let glyphs = glyphs_of(&inner.items);
    assert_eq!(glyphs.len(), 1);
    assert_eq!(glyphs[0].glyphs.first().unwrap().x, 6.0);
    assert_eq!(glyphs[0].glyphs.first().unwrap().y, 22.0);
    let quads = quads_of(&inner.items);
    assert_eq!(quads.len(), 1);
    assert_eq!(quads[0].rect, Rect::new(6.0, 19.0, 16.0, 1.0));
    assert_eq!(solid_u8(&quads[0].fill), [255, 0, 0, 255]);
}

#[test]
fn text_without_decorations_emits_no_extra_quads() {
    let mut tree = UiTree::new();
    tree.mount_view(text("Hi"));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let output = frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 200.0));
    let items = &output.scene.layers()[0].items;
    assert_eq!(glyphs_of(items).len(), 1);
    assert!(quads_of(items).is_empty());
}

#[test]
fn for_view_clears_pending_update_when_keys_return_to_current() {
    let items = signal(vec![1_u32, 2_u32]);
    let mut tree = UiTree::new();
    let root = tree.mount_view(For::new(
        items,
        |item| *item,
        |item| text(format!("#{item}")),
    ));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let ids = tree.node(root).unwrap().children().to_vec();
    assert_eq!(ordered_text_contents(&tree, root), vec!["#1", "#2"]);

    items.set(vec![2_u32, 1_u32]);
    items.set(vec![1_u32, 2_u32]);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(
        tree.node(root).unwrap().children(),
        ids.as_slice(),
        "pending key change must be discarded when keys match current entries"
    );
    assert_eq!(ordered_text_contents(&tree, root), vec!["#1", "#2"]);
}

#[test]
fn show_view_only_rebuilds_when_bool_changes() {
    let count = signal(1_u32);
    let other = signal(0_u32);
    let child_calls = Rc::new(Cell::new(0_u32));
    let fallback_calls = Rc::new(Cell::new(0_u32));
    let child_counter = child_calls.clone();
    let fallback_counter = fallback_calls.clone();
    let mut tree = UiTree::new();
    let root = tree.mount_view(Show::new(
        move || count.get() > 0,
        move || {
            let _ = other.get();
            child_counter.set(child_counter.get() + 1);
            div().class(cls("w-[40px] h-[20px]")).child(text("open"))
        },
        move || {
            fallback_counter.set(fallback_counter.get() + 1);
            div().class(cls("w-[40px] h-[20px]")).child(text("closed"))
        },
    ));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let first = tree.node(root).unwrap().children()[0];
    assert_eq!(child_calls.get(), 1);
    assert_eq!(fallback_calls.get(), 0);

    count.set(2);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(
        tree.node(root).unwrap().children()[0],
        first,
        "unchanged bool must keep the mounted branch"
    );
    assert_eq!(child_calls.get(), 1);
    assert_eq!(fallback_calls.get(), 0);

    other.set(5);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(
        child_calls.get(),
        1,
        "branch closures must evaluate untracked"
    );
    assert_eq!(tree.node(root).unwrap().children()[0], first);

    count.set(0);
    count.set(1);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(
        tree.node(root).unwrap().children()[0],
        first,
        "true -> false -> true before the frame keeps the existing subtree"
    );
    assert_eq!(ordered_text_contents(&tree, root), vec!["open"]);

    count.set(0);
    frame(&mut tree, &mut layout, &mut text);
    let second = tree.node(root).unwrap().children()[0];
    assert_ne!(second, first);
    assert!(tree.node(first).is_none());
    assert_eq!(ordered_text_contents(&tree, root), vec!["closed"]);
}

#[test]
fn dynamic_closure_old_subtree_does_not_read_disposed_inner_signal() {
    let outer = signal(0_u32);
    let mut tree = UiTree::new();
    let root = tree.mount_view(move || {
        let value = outer.get();
        let inner = signal(7_u32);
        div()
            .class(cls("w-[80px] h-[20px]"))
            .attr("data-outer", value.to_string())
            .child(text(move || format!("{}-{}", outer.get(), inner.get())))
    });
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(text_contents(&tree), vec!["0-7"]);
    let first = tree.node(root).unwrap().children()[0];

    outer.set(1);
    frame(&mut tree, &mut layout, &mut text);
    let second = tree.node(root).unwrap().children()[0];
    assert_ne!(first, second);
    assert!(tree.node(first).is_none());
    assert_eq!(text_contents(&tree), vec!["1-7"]);

    outer.set(2);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(text_contents(&tree), vec!["2-7"]);
}

#[test]
fn node_ids_are_generational_and_stale_ids_do_not_resolve() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(div().class(cls("w-[100px] h-[50px]")));
    assert_eq!(root, NodeId(1), "first id stays NodeId(1)");
    let first_child = tree.mount_child(root, div());
    tree.remove_subtree(first_child);
    assert!(tree.node(first_child).is_none());
    let mut previous = first_child;
    for _ in 0..10_000 {
        let child = tree.mount_child(root, div());
        assert_ne!(child, previous);
        assert_ne!(child, first_child);
        tree.remove_subtree(child);
        assert!(tree.node(child).is_none());
        assert!(tree.node(first_child).is_none());
        assert!(tree.node(root).is_some());
        previous = child;
    }
    assert_eq!(tree.nodes().count(), 1);
    assert!(tree.node(first_child).is_none());
    let live = tree.mount_child(root, div());
    assert!(tree.node(live).is_some());
    assert_ne!(live, first_child);
    assert_eq!(tree.nodes().count(), 2);
}

#[test]
fn reset_tree_removes_previous_layout_and_access_nodes() {
    let mut tree = UiTree::new();
    let old_ref = NodeRef::new();
    let old_root = tree.mount_view(
        div()
            .node_ref(old_ref.clone())
            .class(cls("w-[80px] h-[30px]"))
            .child(div().class(cls("w-[20px] h-[10px]"))),
    );
    let old_child = tree.node(old_root).unwrap().children()[0];
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let first = frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 100.0));
    assert!(first.a11y.nodes.iter().any(|node| node.id == old_root));
    let old_layouts: Vec<LayoutId> = layout.nodes.keys().copied().collect();
    assert!(!old_layouts.is_empty());
    layout.ops.clear();

    let new_root = tree.mount_view(div().class(cls("w-[100px] h-[40px]")));
    assert_ne!(new_root, old_root);
    let second = frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 100.0));
    for old in &old_layouts {
        assert!(
            !layout.nodes.contains_key(old),
            "old layout node {old:?} must be removed after reset_tree"
        );
        assert!(
            layout.ops.iter().any(|op| op == &format!("remove {old:?}")),
            "expected remove_node for {old:?}: {:?}",
            layout.ops
        );
    }
    assert!(second.a11y.removed.contains(&old_root));
    assert!(second.a11y.removed.contains(&old_child));
    assert!(second.a11y.nodes.iter().any(|node| node.id == new_root));
    assert!(tree.node(old_root).is_none());
}

#[test]
fn needs_frame_tracks_pending_work_and_callback_fires_once() {
    let mut tree = UiTree::new();
    assert!(!tree.needs_frame());
    let root = tree.mount_view(div().class(cls("w-[100px] h-[50px]")));
    assert!(
        tree.needs_frame(),
        "freshly mounted dirty nodes need a frame"
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let callback_count = Rc::new(Cell::new(0_u32));
    let count = callback_count.clone();
    let callback_handle = tree.handle();
    tree.set_frame_request_callback(Rc::new(move || {
        let _ = callback_handle.bounds(root);
        count.set(count.get() + 1);
    }));
    frame(&mut tree, &mut layout, &mut text);
    assert!(!tree.needs_frame(), "clean frame leaves no pending work");
    assert_eq!(callback_count.get(), 0);

    let handle = tree.handle();
    handle.request_frame();
    assert!(tree.needs_frame());
    assert_eq!(callback_count.get(), 1, "idle to requested fires once");
    handle.request_frame();
    handle.invalidate(root, DirtyFlags::PAINT);
    assert_eq!(
        callback_count.get(),
        1,
        "requests while already requested do not fire again"
    );
    frame(&mut tree, &mut layout, &mut text);
    assert!(!tree.needs_frame());
    assert_eq!(callback_count.get(), 1);

    handle.invalidate(root, DirtyFlags::PAINT);
    assert!(tree.needs_frame());
    assert_eq!(callback_count.get(), 2);
    frame(&mut tree, &mut layout, &mut text);
    assert!(!tree.needs_frame());

    handle.request_focus(root, true);
    assert!(tree.needs_frame());
    assert_eq!(callback_count.get(), 3);
    frame(&mut tree, &mut layout, &mut text);
    // The focus change dispatches inside apply_requests and requests another
    // frame; a request made during a frame survives it.
    assert!(tree.needs_frame());
    assert_eq!(callback_count.get(), 4);
    assert_eq!(tree.focus().focused(), Some(root));
    frame(&mut tree, &mut layout, &mut text);
    assert!(!tree.needs_frame());

    tree.handle_event(InputEvent::Window(WindowEvent::Resized(Size::new(
        300.0, 200.0,
    ))));
    assert!(tree.needs_frame());
    frame(&mut tree, &mut layout, &mut text);
    assert!(!tree.needs_frame());
}

struct FinalWidthLayout {
    next: u64,
    children: HashMap<LayoutId, Vec<LayoutId>>,
    compute_calls: usize,
}

impl FinalWidthLayout {
    fn new() -> Self {
        Self {
            next: 0,
            children: HashMap::new(),
            compute_calls: 0,
        }
    }
}

impl LayoutEngine for FinalWidthLayout {
    fn create_node(&mut self, _style: &ComputedStyle) -> LayoutId {
        self.next += 1;
        LayoutId(self.next)
    }

    fn update_node(&mut self, _id: LayoutId, _style: &ComputedStyle) {}

    fn remove_node(&mut self, _id: LayoutId) {}

    fn set_children(&mut self, parent: LayoutId, children: &[LayoutId]) {
        self.children.insert(parent, children.to_vec());
    }

    fn mark_dirty(&mut self, _id: LayoutId) {}

    fn mark_measured(&mut self, _id: LayoutId, _measured: bool) {}

    fn compute(
        &mut self,
        root: LayoutId,
        available: Size,
        _scale: f32,
        measure: &mut dyn FnMut(MeasureInput) -> Size,
    ) -> LayoutOutput {
        self.compute_calls += 1;
        let child = self
            .children
            .get(&root)
            .and_then(|children| children.first())
            .copied();
        if let Some(text) = child {
            for width in [
                AvailableSpace::Definite(150.0),
                AvailableSpace::MinContent,
                AvailableSpace::MaxContent,
            ] {
                let _ = measure(MeasureInput {
                    node: text,
                    available_width: width,
                    available_height: AvailableSpace::MaxContent,
                });
            }
        }
        let mut output = LayoutOutput::new(available);
        output.insert(
            root,
            NodeLayout::with_parts(
                Rect::new(0.0, 0.0, 200.0, 40.0),
                Size::new(200.0, 40.0),
                Insets::ZERO,
                Insets::ZERO,
            ),
        );
        if let Some(text) = child {
            output.insert(
                text,
                NodeLayout::with_parts(
                    Rect::new(10.0, 5.0, 100.0, 20.0),
                    Size::new(80.0, 0.0),
                    Insets::all(8.0),
                    Insets::all(2.0),
                ),
            );
        }
        output
    }
}

#[test]
fn text_final_layout_uses_final_content_width_and_node_layout_parts() {
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[40px]"))
            .child(text("Hello").class(cls("p-[1px] border-[1px] text-right text-[#ff0000]"))),
    );
    let mut layout = FinalWidthLayout::new();
    let mut text = FakeText {
        align_to_width: true,
        ..FakeText::default()
    };
    let output = {
        let mut services = FrameServices::new(&mut layout, &mut text);
        tree.frame(&mut services, Size::new(300.0, 100.0), 1.0, Instant::now())
    };
    assert_eq!(
        text.layout_widths,
        vec![Some(150.0), Some(0.0), None, Some(80.0)],
        "min/max measurement must be followed by one final layout at content width 80"
    );
    let glyphs = glyphs_of(&output.scene.layers()[0].items);
    assert_eq!(glyphs.len(), 1);
    assert_eq!(
        glyphs[0].glyphs.first().unwrap().x,
        60.0,
        "right-aligned glyph uses final width 80 minus text width 40 plus NodeLayout padding/border 10 plus layout origin 10"
    );
    assert_eq!(glyphs[0].glyphs.first().unwrap().y, 16.0 + 10.0 + 5.0);

    let mut layout_again = FinalWidthLayout::new();
    let output_again = {
        let mut services = FrameServices::new(&mut layout_again, &mut text);
        tree.frame(&mut services, Size::new(300.0, 100.0), 1.0, Instant::now())
    };
    assert_eq!(layout_again.compute_calls, 0);
    assert_eq!(text.layout_calls, 4, "clean frame must not reshape text");
    assert_eq!(output_again.scene, output.scene);
}

#[test]
fn paint_clip_applies_only_to_content_and_uses_padding_box() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls(
                "w-[100px] h-[40px] p-[6px] border-2 border-[#ff0000] rounded-lg bg-[#112233] overflow-hidden shadow-lg ring-2 ring-[#00ff00] ring-offset-2 outline-2 outline-[#0000ff] outline-offset-1",
            ))
            .child(abs_box(0.0, 0.0, 100.0, 40.0, "bg-[#0000ff]")),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let output = frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 200.0));
    let root_layer = &output.scene.layers()[0];
    let SceneItem::Layer(outer) = &root_layer.items[0] else {
        panic!(
            "expected outer layer for clipped element, got {:?}",
            root_layer.items
        );
    };
    assert!(
        outer.clips.is_empty(),
        "background and border must stay outside the clip"
    );
    let inner = outer
        .items
        .iter()
        .find_map(|item| match item {
            SceneItem::Layer(layer) => Some(layer),
            _ => None,
        })
        .expect("inner clip layer");
    assert_eq!(
        inner.clips,
        vec![Clip {
            rect: Rect::new(2.0, 2.0, 96.0, 36.0),
            radii: Corners::all(6.0),
        }]
    );
    assert!(
        !inner
            .items
            .iter()
            .any(|item| matches!(item, SceneItem::Shadow(_)))
    );
    let inner_quads = quads_of(&inner.items);
    assert_eq!(inner_quads.len(), 1);
    assert_eq!(solid_u8(&inner_quads[0].fill), [0, 0, 255, 255]);

    let outer_quads: Vec<Quad> = outer
        .items
        .iter()
        .filter_map(|item| match item {
            SceneItem::Quad(quad) => Some(quad.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(outer_quads.len(), 3, "ring, background, outline");
    assert_eq!(
        outer_quads[0].rect,
        Rect::new(-4.0, -4.0, 108.0, 48.0),
        "ring rect grows by offset + width"
    );
    assert_eq!(outer_quads[0].radii, Corners::all(12.0));
    assert_eq!(outer_quads[1].rect, Rect::new(0.0, 0.0, 100.0, 40.0));
    assert_eq!(solid_u8(&outer_quads[1].fill), [0x11, 0x22, 0x33, 255]);
    assert_eq!(
        outer_quads[2].rect,
        Rect::new(-3.0, -3.0, 106.0, 46.0),
        "outline rect grows by offset + width"
    );
    assert_eq!(outer_quads[2].radii, Corners::all(11.0));
    let outer_shadows: Vec<_> = outer
        .items
        .iter()
        .filter_map(|item| match item {
            SceneItem::Shadow(shadow) => Some(shadow),
            _ => None,
        })
        .collect();
    assert!(!outer_shadows.is_empty());
    assert!(outer_shadows.iter().all(|shadow| !shadow.inset));
    let ring_index = outer
        .items
        .iter()
        .position(|item| matches!(item, SceneItem::Quad(q) if solid_u8(&q.fill) == [0, 0, 0, 0]))
        .expect("ring");
    let background_index = outer
        .items
        .iter()
        .position(|item| matches!(item, SceneItem::Quad(q) if solid_u8(&q.fill) == [0x11, 0x22, 0x33, 255]))
        .expect("background");
    let inner_index = outer
        .items
        .iter()
        .position(|item| matches!(item, SceneItem::Layer(_)))
        .expect("inner layer");
    let outline_index = outer
        .items
        .iter()
        .rposition(|item| matches!(item, SceneItem::Quad(_)))
        .expect("outline");
    assert!(
        ring_index < background_index,
        "ring paints before background"
    );
    assert!(
        background_index < inner_index,
        "content paints after background"
    );
    assert!(inner_index < outline_index, "outline paints last");
    assert!(tree.node(root).is_some());
}

#[test]
fn hit_test_keeps_border_hittable_and_clips_children_to_padding_box() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls(
                "w-[100px] h-[40px] border-2 border-[#ff0000] overflow-hidden",
            ))
            .child(abs_box(0.0, 0.0, 100.0, 40.0, "bg-[#0000ff]")),
    );
    let child = tree.node(root).unwrap().children()[0];
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 200.0));
    assert_eq!(tree.hit_test(Point::new(1.0, 20.0)), Some(root));
    assert_eq!(tree.hit_test(Point::new(20.0, 20.0)), Some(child));
    assert_eq!(tree.hit_test(Point::new(99.0, 20.0)), Some(root));
}

#[test]
fn ring_and_outline_keep_square_corners_square() {
    let mut tree = UiTree::new();
    tree.mount_view(div().class(cls(
        "w-[100px] h-[40px] bg-[#112233] ring-2 ring-[#00ff00] ring-offset-2 outline-2 outline-[#0000ff]",
    )));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let output = frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 200.0));
    let quads = quads_of(&output.scene.layers()[0].items);
    assert_eq!(quads.len(), 3);
    assert_eq!(quads[0].radii, Corners::ZERO);
    assert_eq!(quads[0].rect, Rect::new(-4.0, -4.0, 108.0, 48.0));
    assert_eq!(quads[2].radii, Corners::ZERO);
    assert_eq!(quads[2].rect, Rect::new(-2.0, -2.0, 104.0, 44.0));
}

#[test]
fn text_decorations_use_current_foreground_color() {
    let mut tree = UiTree::new();
    tree.mount_view(text("Hi").class(cls("p-[6px] text-[#ff0000] hover:text-[#00ff00] underline")));
    let mut layout = StubLayout::new();
    let mut text = FakeText {
        decorations: vec![TextDecorationLine {
            rect: Rect::new(0.0, 13.0, 16.0, 1.0),
            color: Rgba::WHITE,
        }],
        ..FakeText::default()
    };
    let first = frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 200.0));
    let quads = quads_of(&first.scene.layers()[0].items);
    assert_eq!(solid_u8(&quads[0].fill), [255, 0, 0, 255]);
    let layout_calls = text.layout_calls;
    tree.handle_event(pointer(PointerPhase::Move, 10.0, 10.0));
    let second = frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 200.0));
    let quads = quads_of(&second.scene.layers()[0].items);
    assert_eq!(solid_u8(&quads[0].fill), [0, 255, 0, 255]);
    assert_eq!(
        text.layout_calls, layout_calls,
        "hover colour change must not relayout text"
    );
}

fn push_event(
    log: &Rc<RefCell<Vec<String>>>,
    label: &'static str,
) -> impl Fn(&mut rui_core::events::EventCtx<'_>) + use<> {
    let log = log.clone();
    move |_cx: &mut rui_core::events::EventCtx<'_>| {
        log.borrow_mut().push(String::from(label));
    }
}

#[test]
fn click_targets_nearest_common_ancestor_of_press_and_release() {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let label_ref = NodeRef::new();
    let button_ref = NodeRef::new();
    let mut tree = UiTree::new();
    tree.mount_view(
        div().class(cls("w-[200px] h-[100px] relative")).child(
            abs_box(0.0, 0.0, 100.0, 40.0, "")
                .node_ref(button_ref.clone())
                .on(Event::Click, push_event(&log, "button"))
                .child(
                    abs_box(10.0, 10.0, 20.0, 20.0, "")
                        .node_ref(label_ref.clone())
                        .on(Event::Click, push_event(&log, "label")),
                ),
        ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let label = label_ref.id().unwrap();
    let button = button_ref.id().unwrap();
    assert_eq!(tree.hit_test(Point::new(20.0, 20.0)), Some(label));
    assert_eq!(tree.hit_test(Point::new(80.0, 30.0)), Some(button));

    tree.handle_event(pointer(PointerPhase::Down, 20.0, 20.0));
    assert!(tree.handle_event(pointer(PointerPhase::Up, 80.0, 30.0)));
    assert_eq!(&*log.borrow(), &[String::from("button")]);
    log.borrow_mut().clear();

    tree.handle_event(pointer(PointerPhase::Down, 80.0, 30.0));
    assert!(tree.handle_event(pointer(PointerPhase::Up, 20.0, 20.0)));
    assert_eq!(&*log.borrow(), &[String::from("button")]);
}

#[test]
fn removing_pressed_leaf_falls_back_to_surviving_ancestor_for_click_and_active() {
    let show = signal(true);
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let leaf_ref = NodeRef::new();
    let parent_ref = NodeRef::new();
    let leaf = leaf_ref.clone();
    let leaf_log = log.clone();
    let mut tree = UiTree::new();
    tree.mount_view(
        div().class(cls("w-[200px] h-[100px] relative")).child(
            abs_box(0.0, 0.0, 100.0, 40.0, "active:opacity-50")
                .node_ref(parent_ref.clone())
                .on(Event::Click, push_event(&log, "parent"))
                .child(Show::new(
                    show,
                    move || {
                        abs_box(10.0, 10.0, 20.0, 20.0, "")
                            .node_ref(leaf.clone())
                            .on(Event::Click, push_event(&leaf_log, "leaf"))
                    },
                    || div().class(cls("w-[0px] h-[0px]")),
                )),
        ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let parent = parent_ref.id().unwrap();
    let leaf = leaf_ref.id().unwrap();
    assert_eq!(tree.hit_test(Point::new(20.0, 20.0)), Some(leaf));

    tree.handle_event(pointer(PointerPhase::Down, 20.0, 20.0));
    show.set(false);
    frame(&mut tree, &mut layout, &mut text);
    assert!(tree.node(leaf).is_none());
    assert!(
        (tree.node(parent).unwrap().computed_style().opacity - 0.5).abs() < 1.0e-4,
        "surviving ancestor must keep the active state after the pressed leaf is removed"
    );
    assert!(tree.handle_event(pointer(PointerPhase::Up, 80.0, 30.0)));
    assert_eq!(&*log.borrow(), &[String::from("parent")]);
}

#[test]
fn removing_dragged_leaf_falls_back_to_surviving_ancestor_for_drag() {
    let show = signal(true);
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let leaf_ref = NodeRef::new();
    let parent_ref = NodeRef::new();
    let leaf = leaf_ref.clone();
    let parent_log = log.clone();
    let mut tree = UiTree::new();
    tree.mount_view(
        div().class(cls("w-[200px] h-[100px] relative")).child(
            abs_box(0.0, 0.0, 100.0, 40.0, "")
                .node_ref(parent_ref.clone())
                .on(Event::DragStart, push_event(&log, "start"))
                .on(Event::Drag, move |cx| {
                    parent_log
                        .borrow_mut()
                        .push(format!("drag:{:?}", cx.target()));
                })
                .on(Event::DragEnd, push_event(&log, "end"))
                .child(Show::new(
                    show,
                    move || abs_box(10.0, 10.0, 20.0, 20.0, "").node_ref(leaf.clone()),
                    || div().class(cls("w-[0px] h-[0px]")),
                )),
        ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let parent = parent_ref.id().unwrap();
    let leaf = leaf_ref.id().unwrap();

    tree.handle_event(pointer(PointerPhase::Down, 20.0, 20.0));
    tree.handle_event(pointer(PointerPhase::Move, 30.0, 20.0));
    show.set(false);
    frame(&mut tree, &mut layout, &mut text);
    assert!(tree.node(leaf).is_none());
    log.borrow_mut().clear();
    tree.handle_event(pointer(PointerPhase::Move, 50.0, 20.0));
    tree.handle_event(pointer(PointerPhase::Up, 50.0, 20.0));
    assert_eq!(
        &*log.borrow(),
        &[format!("drag:{parent:?}"), String::from("end")]
    );
}

#[test]
fn click_suppressed_only_when_drag_start_runs() {
    let clicks = Rc::new(Cell::new(0_u32));
    let click_counter = clicks.clone();
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[100px] h-[100px]"))
            .on(Event::Click, move |_cx| {
                click_counter.set(click_counter.get() + 1);
            }),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Move, 20.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Up, 20.0, 10.0));
    assert_eq!(
        clicks.get(),
        1,
        "movement without a DragStart handler must not suppress Click"
    );

    let drag_clicks = Rc::new(Cell::new(0_u32));
    let drag_starts = Rc::new(Cell::new(0_u32));
    let drag_counter = drag_clicks.clone();
    let start_counter = drag_starts.clone();
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[100px] h-[100px]"))
            .on(Event::DragStart, move |_cx| {
                start_counter.set(start_counter.get() + 1);
            })
            .on(Event::Click, move |_cx| {
                drag_counter.set(drag_counter.get() + 1);
            }),
    );
    frame(&mut tree, &mut layout, &mut text);
    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Move, 20.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Up, 20.0, 10.0));
    assert_eq!(drag_starts.get(), 1);
    assert_eq!(drag_clicks.get(), 0, "a handled DragStart suppresses Click");
}

#[test]
fn capture_on_the_pressed_node_does_not_suppress_click() {
    let same_clicks = Rc::new(Cell::new(0_u32));
    let same_counter = same_clicks.clone();
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[100px] h-[100px]"))
            .on(Event::Press, |cx| cx.capture_pointer())
            .on(Event::Click, move |_cx| {
                same_counter.set(same_counter.get() + 1);
            }),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Move, 15.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Up, 15.0, 10.0));
    assert_eq!(
        same_clicks.get(),
        1,
        "capture on the pressed node does not suppress Click"
    );
}

#[test]
fn unrelated_capture_suppresses_click() {
    let clicks = Rc::new(Cell::new(0_u32));
    let click_counter = clicks.clone();
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] relative"))
            .child(
                abs_box(0.0, 0.0, 50.0, 50.0, "").on(Event::Click, move |_cx| {
                    click_counter.set(click_counter.get() + 1);
                }),
            )
            .child(abs_box(100.0, 0.0, 50.0, 50.0, "").on(Event::Move, |cx| cx.capture_pointer())),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Move, 110.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Up, 110.0, 10.0));
    assert_eq!(
        clicks.get(),
        0,
        "capture on an unrelated node suppresses Click"
    );
}

/// Builds a tree where the middle box captures the pointer on press and the
/// inner box counts clicks, and returns it after a frame.
fn ancestor_capture_tree(clicks: &Rc<Cell<u32>>) -> UiTree {
    let click_counter = clicks.clone();
    let mut tree = UiTree::new();
    tree.mount_view(
        div().class(cls("w-[100px] h-[100px] relative")).child(
            abs_box(0.0, 0.0, 100.0, 100.0, "")
                .on(Event::Press, |cx| cx.capture_pointer())
                .child(
                    abs_box(10.0, 10.0, 20.0, 20.0, "").on(Event::Click, move |_cx| {
                        click_counter.set(click_counter.get() + 1);
                    }),
                ),
        ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    tree
}

#[test]
fn ancestor_capture_clicks_the_pressed_child() {
    let clicks = Rc::new(Cell::new(0_u32));
    let mut tree = ancestor_capture_tree(&clicks);
    tree.handle_event(pointer(PointerPhase::Down, 15.0, 15.0));
    tree.handle_event(pointer(PointerPhase::Up, 15.0, 15.0));
    assert_eq!(
        clicks.get(),
        1,
        "a press and release on the same child still clicks when an ancestor captures the pointer"
    );
}

#[test]
fn ancestor_capture_drag_beyond_the_slop_suppresses_click() {
    let clicks = Rc::new(Cell::new(0_u32));
    let mut tree = ancestor_capture_tree(&clicks);
    tree.handle_event(pointer(PointerPhase::Down, 15.0, 15.0));
    tree.handle_event(pointer(PointerPhase::Move, 25.0, 15.0));
    tree.handle_event(pointer(PointerPhase::Up, 25.0, 15.0));
    assert_eq!(
        clicks.get(),
        0,
        "dragging beyond the 3 px slop suppresses Click even under ancestor capture"
    );
}

#[test]
fn ancestor_capture_drag_out_and_back_suppresses_click() {
    let clicks = Rc::new(Cell::new(0_u32));
    let mut tree = ancestor_capture_tree(&clicks);
    tree.handle_event(pointer(PointerPhase::Down, 15.0, 15.0));
    tree.handle_event(pointer(PointerPhase::Move, 60.0, 15.0));
    tree.handle_event(pointer(PointerPhase::Move, 15.0, 15.0));
    tree.handle_event(pointer(PointerPhase::Up, 15.0, 15.0));
    assert_eq!(
        clicks.get(),
        0,
        "dragging away and back is not a click, even when the release lands on the child"
    );
}

#[test]
fn ancestor_capture_touch_jitter_below_the_slop_clicks() {
    let clicks = Rc::new(Cell::new(0_u32));
    let mut tree = ancestor_capture_tree(&clicks);
    let touch = |phase, x, y| {
        let mut event = PointerEvent::new(phase, Point::new(x, y));
        event.kind = PointerKind::Touch;
        InputEvent::Pointer(event)
    };
    tree.handle_event(touch(PointerPhase::Down, 15.0, 15.0));
    tree.handle_event(touch(PointerPhase::Move, 20.0, 15.0));
    tree.handle_event(touch(PointerPhase::Up, 20.0, 15.0));
    assert_eq!(
        clicks.get(),
        1,
        "touch jitter below the 8 px slop still clicks under ancestor capture"
    );
}

#[test]
fn up_and_cancel_release_pointer_capture_and_leave_keeps_active_drag() {
    let capture_ref = NodeRef::new();
    let mut tree = UiTree::new();
    tree.mount_view(
        div().class(cls("w-[200px] h-[100px]")).child(
            abs_box(0.0, 0.0, 50.0, 50.0, "")
                .node_ref(capture_ref.clone())
                .on(Event::Press, |cx| cx.capture_pointer()),
        ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let captured = capture_ref.id().unwrap();
    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    assert_eq!(tree.pointer_capture(), Some(captured));
    tree.handle_event(pointer(PointerPhase::Up, 10.0, 10.0));
    assert_eq!(
        tree.pointer_capture(),
        None,
        "Up must release pointer capture implicitly"
    );
    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    assert_eq!(tree.pointer_capture(), Some(captured));
    tree.handle_event(pointer(PointerPhase::Cancel, 10.0, 10.0));
    assert_eq!(
        tree.pointer_capture(),
        None,
        "Cancel must release pointer capture implicitly"
    );

    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[100px] h-[100px]"))
            .on(Event::DragStart, push_event(&log, "start"))
            .on(Event::Drag, push_event(&log, "drag"))
            .on(Event::DragEnd, push_event(&log, "end")),
    );
    frame(&mut tree, &mut layout, &mut text);
    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Move, 20.0, 10.0));
    log.borrow_mut().clear();
    tree.handle_event(pointer(PointerPhase::Leave, 20.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Move, 200.0, 150.0));
    tree.handle_event(pointer(PointerPhase::Up, 200.0, 150.0));
    assert_eq!(
        &*log.borrow(),
        &[String::from("drag"), String::from("end")],
        "Leave must not end an active drag"
    );
}

#[test]
fn cancel_dispatches_release_to_the_capture_or_press_target() {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let press_log = log.clone();
    let mut tree = UiTree::new();
    tree.mount_view(
        div().class(cls("w-[100px] h-[100px]")).child(
            abs_box(0.0, 0.0, 50.0, 50.0, "")
                .on(Event::Press, move |cx| {
                    press_log.borrow_mut().push(String::from("press"));
                    cx.capture_pointer();
                })
                .on(Event::Release, push_event(&log, "release"))
                .on(Event::Click, push_event(&log, "click")),
        ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Cancel, 10.0, 10.0));
    assert_eq!(
        &*log.borrow(),
        &[String::from("press"), String::from("release")],
        "Cancel dispatches Release to the capture target and no Click"
    );

    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let mut tree = UiTree::new();
    tree.mount_view(
        abs_box(0.0, 0.0, 50.0, 50.0, "")
            .on(Event::Press, push_event(&log, "press"))
            .on(Event::Release, push_event(&log, "release"))
            .on(Event::Click, push_event(&log, "click")),
    );
    frame(&mut tree, &mut layout, &mut text);
    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Cancel, 10.0, 10.0));
    assert_eq!(
        &*log.borrow(),
        &[String::from("press"), String::from("release")],
        "Cancel dispatches Release to the pressed target and no Click"
    );
}

#[test]
fn buttonless_move_after_focus_loss_ends_capture_without_click_or_active_style() {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let press_log = log.clone();
    let capture_ref = NodeRef::new();
    let mut tree = UiTree::new();
    tree.mount_view(
        div().class(cls("w-[200px] h-[100px]")).child(
            abs_box(0.0, 0.0, 50.0, 50.0, "active:opacity-50")
                .node_ref(capture_ref.clone())
                .on(Event::Press, move |cx| {
                    press_log.borrow_mut().push(String::from("press"));
                    cx.capture_pointer();
                })
                .on(Event::Release, push_event(&log, "release"))
                .on(Event::Click, push_event(&log, "click")),
        ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let captured = capture_ref.id().unwrap();
    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    frame(&mut tree, &mut layout, &mut text);
    assert!(
        (tree.node(captured).unwrap().computed_style().opacity - 0.5).abs() < 1.0e-4,
        "the press applies the active style"
    );

    tree.handle_event(InputEvent::Window(WindowEvent::Focused(false)));
    tree.handle_event(InputEvent::Window(WindowEvent::Focused(true)));
    assert_eq!(
        tree.pointer_capture(),
        Some(captured),
        "focus loss keeps the capture while the button may still be held"
    );

    let mut stale = PointerEvent::new(PointerPhase::Move, Point::new(150.0, 80.0));
    stale.button = Some(MouseButton::Left);
    tree.handle_event(InputEvent::Pointer(stale));
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(tree.pointer_capture(), None);
    assert_eq!(
        &*log.borrow(),
        &[String::from("press"), String::from("release")],
        "the buttonless move ends the press with Release and no Click"
    );
    assert_eq!(
        tree.node(captured).unwrap().computed_style().opacity,
        1.0,
        "the buttonless move clears the active style"
    );
    tree.handle_event(pointer(PointerPhase::Up, 150.0, 80.0));
    assert_eq!(
        &*log.borrow(),
        &[String::from("press"), String::from("release")],
        "the following Up does not synthesize a Click"
    );
}

#[test]
fn drag_outside_window_bounds_survives_focus_loss_while_buttons_are_held() {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let capture_ref = NodeRef::new();
    let mut tree = UiTree::new();
    tree.mount_view(
        div().class(cls("w-[200px] h-[100px]")).child(
            abs_box(0.0, 0.0, 50.0, 50.0, "")
                .node_ref(capture_ref.clone())
                .on(Event::Press, |cx| cx.capture_pointer())
                .on(Event::DragStart, push_event(&log, "start"))
                .on(Event::Drag, push_event(&log, "drag"))
                .on(Event::DragEnd, push_event(&log, "end"))
                .on(Event::Click, push_event(&log, "click")),
        ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(800.0, 600.0));
    let captured = capture_ref.id().unwrap();
    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    tree.handle_event(InputEvent::Window(WindowEvent::Focused(false)));
    tree.handle_event(InputEvent::Window(WindowEvent::Focused(true)));
    tree.handle_event(pointer(PointerPhase::Move, 900.0, 700.0));
    assert_eq!(tree.pointer_capture(), Some(captured));
    tree.handle_event(pointer(PointerPhase::Up, 900.0, 700.0));
    assert_eq!(tree.pointer_capture(), None);
    assert_eq!(
        &*log.borrow(),
        &[
            String::from("start"),
            String::from("drag"),
            String::from("end")
        ],
        "a held-button drag outside the window keeps its capture and ends on Up"
    );
}

#[test]
fn touch_move_without_mouse_buttons_keeps_capture_and_drag() {
    let moves = Rc::new(RefCell::new(Vec::<Point>::new()));
    let seen = moves.clone();
    let capture_ref = NodeRef::new();
    let mut tree = UiTree::new();
    tree.mount_view(
        div().class(cls("w-[200px] h-[100px]")).child(
            abs_box(0.0, 0.0, 50.0, 50.0, "")
                .node_ref(capture_ref.clone())
                .on(Event::Press, |cx| cx.capture_pointer())
                .on(Event::Move, move |cx| {
                    if let Some(position) = cx.pointer_position() {
                        seen.borrow_mut().push(position);
                    }
                }),
        ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let captured = capture_ref.id().unwrap();
    let touch = |phase, x, y| {
        let mut event = PointerEvent::new(phase, Point::new(x, y));
        event.kind = PointerKind::Touch;
        InputEvent::Pointer(event)
    };
    tree.handle_event(touch(PointerPhase::Down, 10.0, 10.0));
    assert_eq!(tree.pointer_capture(), Some(captured));
    tree.handle_event(touch(PointerPhase::Move, 150.0, 80.0));
    assert_eq!(
        tree.pointer_capture(),
        Some(captured),
        "touch moves carry no mouse buttons and must not cancel the capture"
    );
    assert_eq!(moves.borrow().last(), Some(&Point::new(150.0, 80.0)));
    tree.handle_event(touch(PointerPhase::Up, 150.0, 80.0));
    assert_eq!(tree.pointer_capture(), None);
}

#[test]
fn event_ctx_now_matches_the_dispatch_timestamp() {
    let seen = Rc::new(RefCell::new(None));
    let seen_handler = seen.clone();
    let node_ref = NodeRef::new();
    let mut tree = UiTree::new();
    tree.mount_view(
        abs_box(0.0, 0.0, 100.0, 30.0, "")
            .attr("tabindex", "0")
            .node_ref(node_ref.clone())
            .on(Event::KeyDown, move |cx| {
                *seen_handler.borrow_mut() = Some(cx.now());
            }),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let id = node_ref.id().unwrap();
    tree.focus_mut().focus(id, true);
    let now = Instant::now() + Duration::from_secs(60);
    tree.handle_event_at(
        key_event(
            Key::Named(NamedKey::Enter),
            KeyState::Pressed,
            Modifiers::NONE,
        ),
        now,
    );
    assert_eq!(
        *seen.borrow(),
        Some(now),
        "handlers see the timestamp passed to handle_event_at"
    );
}

#[test]
fn window_focus_loss_suspends_and_restores_focused_node_and_resets_modifiers() {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let seen_modifiers = Rc::new(RefCell::new(Vec::<Modifiers>::new()));
    let node_ref = NodeRef::new();
    let focus_log = log.clone();
    let blur_log = log.clone();
    let modifier_log = seen_modifiers.clone();
    let mut tree = UiTree::new();
    tree.mount_view(
        abs_box(0.0, 0.0, 100.0, 30.0, "")
            .attr("tabindex", "0")
            .node_ref(node_ref.clone())
            .on(Event::Focus, move |cx| {
                focus_log.borrow_mut().push(String::from("focus"));
                modifier_log.borrow_mut().push(cx.modifiers());
            })
            .on(Event::Blur, move |_cx| {
                blur_log.borrow_mut().push(String::from("blur"));
            }),
    );
    let id = node_ref.id().unwrap();
    tree.focus_mut().focus(id, true);
    assert!(tree.focus().focus_visible());
    tree.handle_event(InputEvent::ModifiersChanged(Modifiers::new(
        true, true, false, false,
    )));

    assert!(tree.handle_event(InputEvent::Window(WindowEvent::Focused(false))));
    assert_eq!(tree.focus().focused(), None);
    assert_eq!(&*log.borrow(), &[String::from("blur")]);
    log.borrow_mut().clear();

    assert!(tree.handle_event(InputEvent::Window(WindowEvent::Focused(true))));
    assert_eq!(tree.focus().focused(), Some(id));
    assert!(tree.focus().focus_visible());
    assert_eq!(&*log.borrow(), &[String::from("focus")]);
    assert_eq!(
        seen_modifiers.borrow().last().copied(),
        Some(Modifiers::NONE),
        "modifiers reset on focus loss"
    );

    tree.handle_event(InputEvent::Window(WindowEvent::Focused(false)));
    tree.remove_subtree(id);
    assert!(!tree.handle_event(InputEvent::Window(WindowEvent::Focused(true))));
    assert_eq!(tree.focus().focused(), None);
}

#[test]
fn requested_focus_and_blur_dispatch_focus_events() {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let first_ref = NodeRef::new();
    let second_ref = NodeRef::new();
    let first_focus = log.clone();
    let first_blur = log.clone();
    let second_focus = log.clone();
    let second_blur = log.clone();
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] relative"))
            .child(
                abs_box(0.0, 0.0, 100.0, 20.0, "")
                    .attr("tabindex", "0")
                    .node_ref(first_ref.clone())
                    .on(Event::Focus, move |_cx| {
                        first_focus.borrow_mut().push(String::from("focus:first"));
                    })
                    .on(Event::Blur, move |_cx| {
                        first_blur.borrow_mut().push(String::from("blur:first"));
                    }),
            )
            .child(
                abs_box(0.0, 20.0, 100.0, 20.0, "")
                    .attr("tabindex", "0")
                    .node_ref(second_ref.clone())
                    .on(Event::Focus, move |_cx| {
                        second_focus.borrow_mut().push(String::from("focus:second"));
                    })
                    .on(Event::Blur, move |_cx| {
                        second_blur.borrow_mut().push(String::from("blur:second"));
                    }),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let first = first_ref.id().unwrap();
    let second = second_ref.id().unwrap();

    tree.handle().request_focus(first, false);
    flush_requests(&mut tree);
    assert_eq!(tree.focus().focused(), Some(first));
    assert_eq!(&*log.borrow(), &[String::from("focus:first")]);
    log.borrow_mut().clear();

    second_ref.focus();
    flush_requests(&mut tree);
    assert_eq!(tree.focus().focused(), Some(second));
    assert_eq!(
        &*log.borrow(),
        &[String::from("blur:first"), String::from("focus:second")]
    );
    log.borrow_mut().clear();

    tree.handle().blur();
    flush_requests(&mut tree);
    assert_eq!(tree.focus().focused(), None);
    assert_eq!(&*log.borrow(), &[String::from("blur:second")]);
}

#[test]
fn blur_handler_moving_focus_suppresses_the_old_targets_focus_event() {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let first_ref = NodeRef::new();
    let second_ref = NodeRef::new();
    let third_ref = NodeRef::new();
    let first_blur = log.clone();
    let blur_third = third_ref.clone();
    let second_focus = log.clone();
    let second_blur = log.clone();
    let third_focus = log.clone();
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] relative"))
            .child(
                abs_box(0.0, 0.0, 100.0, 20.0, "")
                    .attr("tabindex", "0")
                    .node_ref(first_ref.clone())
                    .on(Event::Blur, move |cx| {
                        first_blur.borrow_mut().push(String::from("blur:first"));
                        if let Some(third) = blur_third.id() {
                            cx.focus(third);
                        }
                    }),
            )
            .child(
                abs_box(0.0, 20.0, 100.0, 20.0, "")
                    .attr("tabindex", "0")
                    .node_ref(second_ref.clone())
                    .on(Event::Focus, move |_cx| {
                        second_focus.borrow_mut().push(String::from("focus:second"));
                    })
                    .on(Event::Blur, move |_cx| {
                        second_blur.borrow_mut().push(String::from("blur:second"));
                    }),
            )
            .child(
                abs_box(0.0, 40.0, 100.0, 20.0, "")
                    .attr("tabindex", "0")
                    .node_ref(third_ref.clone())
                    .on(Event::Focus, move |_cx| {
                        third_focus.borrow_mut().push(String::from("focus:third"));
                    }),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let first = first_ref.id().unwrap();
    let second = second_ref.id().unwrap();
    let third = third_ref.id().unwrap();

    tree.handle().request_focus(first, false);
    flush_requests(&mut tree);
    assert_eq!(tree.focus().focused(), Some(first));
    log.borrow_mut().clear();

    // Focusing the second node blurs the first; the Blur handler moves the
    // focus to the third node, so the second node must not receive Focus.
    tree.handle().request_focus(second, false);
    flush_requests(&mut tree);
    assert_eq!(tree.focus().focused(), Some(third));
    assert_eq!(
        *log.borrow(),
        vec![
            String::from("blur:first"),
            String::from("blur:second"),
            String::from("focus:third"),
        ]
    );
}

#[test]
fn focused_node_blurs_when_it_becomes_hidden_or_disabled() {
    let hidden = signal(false);
    let disabled = signal(false);
    let hidden_ref = NodeRef::new();
    let disabled_ref = NodeRef::new();
    let blur_count = Rc::new(Cell::new(0_u32));
    let hidden_blur = blur_count.clone();
    let disabled_blur = blur_count.clone();
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px] relative"))
            .child(
                abs_box(0.0, 0.0, 100.0, 20.0, "")
                    .class_if(hidden, cls("hidden"))
                    .attr("tabindex", "0")
                    .node_ref(hidden_ref.clone())
                    .on(Event::Blur, move |_cx| {
                        hidden_blur.set(hidden_blur.get() + 1);
                    }),
            )
            .child(
                abs_box(0.0, 20.0, 100.0, 20.0, "")
                    .attr("tabindex", "0")
                    .attr("disabled", disabled)
                    .node_ref(disabled_ref.clone())
                    .on(Event::Blur, move |_cx| {
                        disabled_blur.set(disabled_blur.get() + 1);
                    }),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let hidden_id = hidden_ref.id().unwrap();
    let disabled_id = disabled_ref.id().unwrap();

    tree.focus_mut().focus(hidden_id, false);
    hidden.set(true);
    flush_requests(&mut tree);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(tree.focus().focused(), None);
    assert_eq!(blur_count.get(), 1);

    tree.focus_mut().focus(disabled_id, false);
    disabled.set(true);
    flush_requests(&mut tree);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(tree.focus().focused(), None);
    assert_eq!(blur_count.get(), 2);
}

#[test]
fn accessibility_omits_hidden_subtrees_and_emits_removals() {
    let display_none = signal(false);
    let aria_hidden = signal(false);
    let display_ref = NodeRef::new();
    let nested_ref = NodeRef::new();
    let aria_ref = NodeRef::new();
    let aria_nested_ref = NodeRef::new();
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("w-[300px] h-[200px] relative"))
            .child(
                abs_box(0.0, 0.0, 100.0, 20.0, "")
                    .class_if(display_none, cls("hidden"))
                    .node_ref(display_ref.clone())
                    .child(abs_box(0.0, 0.0, 50.0, 10.0, "").node_ref(nested_ref.clone())),
            )
            .child(
                abs_box(0.0, 40.0, 100.0, 20.0, "")
                    .attr("aria-hidden", aria_hidden)
                    .node_ref(aria_ref.clone())
                    .child(abs_box(0.0, 0.0, 50.0, 10.0, "").node_ref(aria_nested_ref.clone())),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let first = frame_size(&mut tree, &mut layout, &mut text, Size::new(320.0, 240.0));
    let display = display_ref.id().unwrap();
    let nested = nested_ref.id().unwrap();
    let aria = aria_ref.id().unwrap();
    let aria_nested = aria_nested_ref.id().unwrap();
    for id in [display, nested, aria, aria_nested] {
        assert!(
            first.a11y.nodes.iter().any(|node| node.id == id),
            "initial access update should include {id:?}"
        );
    }
    let root_node = first
        .a11y
        .nodes
        .iter()
        .find(|node| node.id == root)
        .expect("root access node");
    assert!(root_node.children.contains(&display));
    assert!(root_node.children.contains(&aria));

    display_none.set(true);
    flush_requests(&mut tree);
    let second = frame_size(&mut tree, &mut layout, &mut text, Size::new(320.0, 240.0));
    for id in [display, nested] {
        assert!(!second.a11y.nodes.iter().any(|node| node.id == id));
        assert!(
            second.a11y.removed.contains(&id),
            "display:none subtree node {id:?} must be removed"
        );
    }
    let root_node = second
        .a11y
        .nodes
        .iter()
        .find(|node| node.id == root)
        .expect("root access node updated with filtered children");
    assert!(!root_node.children.contains(&display));
    assert!(root_node.children.contains(&aria));
    assert!(!second.a11y.removed.contains(&aria));

    aria_hidden.set(true);
    flush_requests(&mut tree);
    let third = frame_size(&mut tree, &mut layout, &mut text, Size::new(320.0, 240.0));
    for id in [aria, aria_nested] {
        assert!(!third.a11y.nodes.iter().any(|node| node.id == id));
        assert!(
            third.a11y.removed.contains(&id),
            "aria-hidden subtree node {id:?} must be removed"
        );
    }
    let root_node = third
        .a11y
        .nodes
        .iter()
        .find(|node| node.id == root)
        .expect("root access node updated with filtered children");
    assert!(!root_node.children.contains(&aria));

    display_none.set(false);
    flush_requests(&mut tree);
    let fourth = frame_size(&mut tree, &mut layout, &mut text, Size::new(320.0, 240.0));
    for id in [display, nested] {
        assert!(fourth.a11y.nodes.iter().any(|node| node.id == id));
    }
}

#[test]
fn click_counts_reset_after_500ms_and_after_triple_click() {
    let clicks = Rc::new(Cell::new(0_u32));
    let doubles = Rc::new(Cell::new(0_u32));
    let triples = Rc::new(Cell::new(0_u32));
    let click_counter = clicks.clone();
    let double_counter = doubles.clone();
    let triple_counter = triples.clone();
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("w-[100px] h-[100px]"))
            .on(Event::Click, move |_cx| {
                click_counter.set(click_counter.get() + 1);
            })
            .on(Event::DoubleClick, move |_cx| {
                double_counter.set(double_counter.get() + 1);
            })
            .on(Event::TripleClick, move |_cx| {
                triple_counter.set(triple_counter.get() + 1);
            }),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let base = Instant::now();
    let mut click_at = |tree: &mut UiTree, at: Instant| {
        tree.handle_event_at(pointer(PointerPhase::Down, 10.0, 10.0), at);
        tree.handle_event_at(pointer(PointerPhase::Up, 10.0, 10.0), at);
    };
    click_at(&mut tree, base);
    assert_eq!((clicks.get(), doubles.get(), triples.get()), (1, 0, 0));
    click_at(&mut tree, base + Duration::from_millis(600));
    assert_eq!(
        (clicks.get(), doubles.get(), triples.get()),
        (2, 0, 0),
        "click after more than 500 ms starts a new sequence"
    );
    click_at(&mut tree, base + Duration::from_millis(700));
    assert_eq!((clicks.get(), doubles.get(), triples.get()), (3, 1, 0));
    click_at(&mut tree, base + Duration::from_millis(800));
    assert_eq!((clicks.get(), doubles.get(), triples.get()), (4, 1, 1));
    click_at(&mut tree, base + Duration::from_millis(900));
    assert_eq!(
        (clicks.get(), doubles.get(), triples.get()),
        (5, 1, 1),
        "click after a triple click starts a new sequence"
    );
    let _ = &mut click_at;
}

#[test]
fn frame_request_during_frame_survives_and_notifies() {
    let mut tree = UiTree::new();
    let notifications = Rc::new(Cell::new(0_u32));
    let flag = notifications.clone();
    tree.set_frame_request_callback(Rc::new(move || flag.set(flag.get() + 1)));
    let handle = tree.handle();
    let blur_requests = Rc::new(Cell::new(0_u32));
    let count = blur_requests.clone();
    let blur_handle = handle.clone();
    let root = tree.mount_view(div().attr("tabindex", "0").on(Event::Blur, move |_cx| {
        count.set(count.get() + 1);
        blur_handle.request_frame();
    }));
    tree.focus_mut().focus(root, false);
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    assert!(!tree.needs_frame());
    let notified_before = notifications.get();

    // The blur request is processed by apply_requests inside the next frame;
    // the Blur handler runs during that frame and requests another frame.
    handle.blur();
    assert!(tree.needs_frame());
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(
        blur_requests.get(),
        1,
        "blur handler must run during the frame"
    );
    assert!(
        tree.needs_frame(),
        "a frame request made during a frame must survive it"
    );
    assert!(
        notifications.get() > notified_before,
        "the during-frame request must notify the frame callback"
    );

    // The next frame consumes the surviving request; the tree becomes idle.
    frame(&mut tree, &mut layout, &mut text);
    assert!(
        !tree.needs_frame(),
        "a finished frame without new requests must report false"
    );
}

#[test]
fn main_root_focus_clear_survives_idle_overlay() {
    let mut tree = UiTree::new();
    let main_ref = NodeRef::new();
    tree.mount_view(
        div()
            .class(cls("relative w-[200px] h-[100px]"))
            .child(
                abs_box(0.0, 0.0, 100.0, 20.0, "")
                    .attr("tabindex", "0")
                    .node_ref(main_ref.clone()),
            )
            .child(Portal::new().child(div())),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let main = main_ref.id().unwrap();

    tree.handle().request_focus(main, false);
    flush_requests(&mut tree);
    let focused = frame(&mut tree, &mut layout, &mut text);
    assert_eq!(focused.a11y.focus, Some(main));

    tree.handle().blur();
    flush_requests(&mut tree);
    let cleared = frame(&mut tree, &mut layout, &mut text);
    assert_eq!(cleared.a11y.focus, None);
    assert!(
        cleared.a11y.focus_cleared,
        "an idle overlay must not erase the main root's focus clear"
    );
}

#[test]
fn framing_one_root_keeps_other_roots_frame_requests() {
    let mut tree = UiTree::new();
    let first = tree.mount_root(div());
    let second = tree.mount_root(div());
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_root_size(
        &mut tree,
        first,
        &mut layout,
        &mut text,
        Size::new(300.0, 300.0),
    );
    frame_root_size(
        &mut tree,
        second,
        &mut layout,
        &mut text,
        Size::new(100.0, 100.0),
    );
    assert!(!tree.needs_frame());

    tree.handle().request_frame();
    assert!(tree.needs_frame());
    frame_root_size(
        &mut tree,
        first,
        &mut layout,
        &mut text,
        Size::new(300.0, 300.0),
    );
    assert!(
        tree.needs_frame(),
        "framing one root must not swallow a request meant for another root"
    );
    frame_root_size(
        &mut tree,
        second,
        &mut layout,
        &mut text,
        Size::new(100.0, 100.0),
    );
    assert!(
        !tree.needs_frame(),
        "once every root framed since the request, the tree is idle"
    );
}

#[test]
fn timers_run_on_the_tree_clock_and_report_wakeups() {
    fn frame_at(
        tree: &mut UiTree,
        layout: &mut StubLayout,
        text: &mut FakeText,
        now: Instant,
    ) -> FrameOutput {
        let mut services = FrameServices::new(layout, text);
        tree.frame(&mut services, Size::new(200.0, 100.0), 1.0, now)
    }

    let mut tree = UiTree::new();
    tree.mount_view(div().class(cls("w-[40px] h-[20px]")));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let start = Instant::now();
    let initial = frame_at(&mut tree, &mut layout, &mut text, start);
    assert_eq!(initial.next_wakeup, None);

    let fired = Rc::new(Cell::new(0_u32));
    let flag = fired.clone();
    let deadline = start + Duration::from_millis(50);
    tree.handle()
        .schedule_at(deadline, move || flag.set(flag.get() + 1));
    let early = frame_at(
        &mut tree,
        &mut layout,
        &mut text,
        start + Duration::from_millis(10),
    );
    assert_eq!(early.next_wakeup, Some(deadline));
    assert_eq!(fired.get(), 0, "timer waits for its deadline");
    assert!(
        !tree.needs_frame(),
        "a pending timer does not keep the tree rendering"
    );
    let due = frame_at(&mut tree, &mut layout, &mut text, deadline);
    assert_eq!(fired.get(), 1, "timer fires at its deadline");
    assert_eq!(due.next_wakeup, None);
    frame_at(&mut tree, &mut layout, &mut text, deadline);
    assert_eq!(fired.get(), 1, "timer fires exactly once");

    let cancelled = fired.clone();
    let id = tree
        .handle()
        .schedule_at(deadline, move || cancelled.set(cancelled.get() + 1));
    tree.handle().cancel_timer(id);
    let after = frame_at(&mut tree, &mut layout, &mut text, deadline);
    assert_eq!(after.next_wakeup, None);
    assert_eq!(fired.get(), 1, "cancelled timer never fires");
}

#[test]
fn frame_changed_tracks_timer_tree_work() {
    fn frame_at(
        tree: &mut UiTree,
        layout: &mut StubLayout,
        text: &mut FakeText,
        now: Instant,
    ) -> FrameOutput {
        let mut services = FrameServices::new(layout, text);
        tree.frame(&mut services, Size::new(200.0, 100.0), 1.0, now)
    }

    let mut tree = UiTree::new();
    let count = signal(0_u32);
    let label = count;
    tree.mount_view(div().child(text(move || label.get().to_string())));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let start = Instant::now();
    assert!(frame_at(&mut tree, &mut layout, &mut text, start).changed);

    let fired = Rc::new(Cell::new(0_u32));
    let flag = fired.clone();
    tree.handle()
        .schedule_at(start + Duration::from_millis(50), move || {
            flag.set(flag.get() + 1);
        });
    let noop = frame_at(
        &mut tree,
        &mut layout,
        &mut text,
        start + Duration::from_millis(50),
    );
    assert_eq!(fired.get(), 1);
    assert!(!noop.changed, "an external Cell is not tree work");
    assert!(!tree.needs_frame());

    let handle = tree.handle();
    tree.handle()
        .schedule_at(start + Duration::from_millis(60), move || {
            handle.request_frame();
        });
    let bare = frame_at(
        &mut tree,
        &mut layout,
        &mut text,
        start + Duration::from_millis(60),
    );
    assert!(!bare.changed, "a bare redraw request is not tree work");

    tree.handle()
        .schedule_at(start + Duration::from_millis(70), move || {
            count.set(1);
        });
    let changed = frame_at(
        &mut tree,
        &mut layout,
        &mut text,
        start + Duration::from_millis(70),
    );
    assert!(changed.changed, "a reactive tree update is real work");
    assert!(
        tree.needs_frame(),
        "the reactive update needs its follow-up"
    );
    let settled = frame_at(
        &mut tree,
        &mut layout,
        &mut text,
        start + Duration::from_millis(80),
    );
    assert!(!settled.changed);
    assert!(!tree.needs_frame());
}

#[test]
fn due_timers_run_one_at_a_time_in_deadline_order() {
    fn frame_at(
        tree: &mut UiTree,
        layout: &mut StubLayout,
        text: &mut FakeText,
        now: Instant,
    ) -> FrameOutput {
        let mut services = FrameServices::new(layout, text);
        tree.frame(&mut services, Size::new(200.0, 100.0), 1.0, now)
    }

    fn schedule_tick(handle: TreeHandle, ticks: Rc<Cell<u32>>) {
        let now = handle.now();
        handle.clone().schedule_at(now, move || {
            ticks.set(ticks.get() + 1);
            schedule_tick(handle, ticks);
        });
    }

    let mut tree = UiTree::new();
    tree.mount_view(div().class(cls("w-[40px] h-[20px]")));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let start = Instant::now();
    frame_at(&mut tree, &mut layout, &mut text, start);
    let deadline = start + Duration::from_millis(50);

    // A due callback cancels another due timer that would run right after
    // it; taking all due callbacks up front would make this ineffective.
    let runs = Rc::new(RefCell::new(Vec::new()));
    let victim_id = Rc::new(Cell::new(None));
    let canceller = tree.handle();
    let slot = victim_id.clone();
    let canceller_runs = runs.clone();
    tree.handle().schedule_at(deadline, move || {
        canceller_runs.borrow_mut().push("canceller");
        if let Some(id) = slot.get() {
            canceller.cancel_timer(id);
        }
    });
    let victim_runs = runs.clone();
    let victim = tree.handle().schedule_at(deadline, move || {
        victim_runs.borrow_mut().push("victim");
    });
    victim_id.set(Some(victim));
    frame_at(&mut tree, &mut layout, &mut text, deadline);
    assert_eq!(
        *runs.borrow(),
        vec!["canceller"],
        "a due timer cancelled by an earlier due callback must not run"
    );

    // Order: earlier deadline first, then TimerId order within a deadline.
    let order = Rc::new(RefCell::new(Vec::new()));
    let first = order.clone();
    tree.handle().schedule_at(deadline, move || {
        first.borrow_mut().push("first");
    });
    let second = order.clone();
    tree.handle().schedule_at(deadline, move || {
        second.borrow_mut().push("second");
    });
    let late = order.clone();
    tree.handle()
        .schedule_at(deadline + Duration::from_millis(10), move || {
            late.borrow_mut().push("late");
        });
    let later = deadline + Duration::from_millis(10);
    frame_at(&mut tree, &mut layout, &mut text, later);
    assert_eq!(*order.borrow(), vec!["first", "second", "late"]);

    // A callback that reschedules itself with an already due deadline runs
    // exactly once per frame instead of looping within one frame.
    let ticks = Rc::new(Cell::new(0_u32));
    schedule_tick(tree.handle(), ticks.clone());
    frame_at(&mut tree, &mut layout, &mut text, later);
    assert_eq!(ticks.get(), 1, "one self-rescheduling run per frame");
    frame_at(&mut tree, &mut layout, &mut text, later);
    assert_eq!(ticks.get(), 2);
    frame_at(&mut tree, &mut layout, &mut text, later);
    assert_eq!(ticks.get(), 3);
}

#[test]
fn hidden_portal_layers_do_not_block_escape_dismissal() {
    let mut tree = UiTree::new();
    let focus_ref = NodeRef::new();
    let top_dismissed = Rc::new(Cell::new(false));
    let bottom_dismissed = Rc::new(Cell::new(false));
    let top_flag = top_dismissed.clone();
    let bottom_flag = bottom_dismissed.clone();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px]"))
            .child(
                rui_core::overlay::Portal::new()
                    .test_id("bottom")
                    .on_dismiss(move |_| bottom_flag.set(true))
                    .child(
                        div()
                            .class(cls("w-[100px] h-[40px]"))
                            .attr("tabindex", "0")
                            .node_ref(focus_ref.clone()),
                    ),
            )
            .child(
                rui_core::overlay::Portal::new()
                    .test_id("hidden")
                    .class(cls("hidden"))
                    .on_dismiss(move |_| top_flag.set(true))
                    .child(div().class(cls("w-[100px] h-[40px]"))),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(400.0, 300.0));
    let focus = focus_ref.id().expect("focus node");
    tree.focus_mut().focus(focus, false);
    assert!(tree.handle_event(key_event(
        Key::Named(NamedKey::Escape),
        KeyState::Pressed,
        Modifiers::NONE,
    )));
    assert!(
        bottom_dismissed.get(),
        "the visible lower layer receives Escape"
    );
    assert!(
        !top_dismissed.get(),
        "a display-none portal must not sit in the dismissal stack"
    );
}

#[test]
fn access_node_reports_active_descendant_from_dom_id() {
    let mut tree = UiTree::new();
    let combo_ref = NodeRef::new();
    let option_ref = NodeRef::new();
    tree.mount_view(
        div()
            .class(cls("w-[200px] h-[100px]"))
            .child(
                div()
                    .node_ref(combo_ref.clone())
                    .role(AccessRole::ComboBox)
                    .attr("aria-activedescendant", "option-1"),
            )
            .child(
                div()
                    .node_ref(option_ref.clone())
                    .role(AccessRole::Option)
                    .attr("id", "option-1"),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let output = frame_size(&mut tree, &mut layout, &mut text, Size::new(400.0, 300.0));
    let combo = combo_ref.id().expect("combo node");
    let option = option_ref.id().expect("option node");
    let entry = output
        .a11y
        .nodes
        .iter()
        .find(|node| node.id == combo)
        .expect("combo access node");
    assert_eq!(entry.active_descendant, Some(option));
}
#[test]
fn portal_content_attributes_are_reactive() {
    let mut tree = UiTree::new();
    let state = signal(String::from("open"));
    tree.mount_view(
        div().child(
            Portal::new()
                .test_id("layer")
                .attr("data-state", state)
                .child(div()),
        ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let layer = tree
        .nodes()
        .find(|node| node.test_id() == Some("layer"))
        .expect("portal content")
        .id();
    let attr = |tree: &UiTree, name: &str| {
        tree.node(layer)
            .expect("content node")
            .attributes()
            .into_iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };
    assert_eq!(attr(&tree, "data-state").as_deref(), Some("open"));

    state.set(String::from("closed"));
    flush_requests(&mut tree);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(attr(&tree, "data-state").as_deref(), Some("closed"));
}

#[test]
fn aria_labelledby_and_describedby_resolve_referenced_text() {
    let mut tree = UiTree::new();
    tree.mount_view(
        div().child(
            div()
                .role(AccessRole::Dialog)
                .attr("aria-labelledby", "dialog-title")
                .attr("aria-describedby", "dialog-description")
                .test_id("dialog")
                .child(
                    div()
                        .attr("id", "dialog-title")
                        .child(text("Delete project")),
                )
                .child(
                    div()
                        .attr("id", "dialog-description")
                        .child(text("This cannot be undone.")),
                ),
        ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let output = frame(&mut tree, &mut layout, &mut text);
    let dialog = output
        .a11y
        .nodes
        .iter()
        .find(|node| node.test_id.as_deref() == Some("dialog"))
        .expect("dialog access node");
    assert_eq!(dialog.label.as_deref(), Some("Delete project"));
    assert_eq!(
        dialog.description.as_deref(),
        Some("This cannot be undone.")
    );
}

#[test]
fn group_hover_follows_the_pointer_between_groups() {
    let mut tree = UiTree::new();
    let nested: [NodeRef; 2] = [NodeRef::new(), NodeRef::new()];
    let outside = NodeRef::new();
    tree.mount_view(
        div()
            .class(cls("w-[400px] h-[300px] relative"))
            .children((0..2u8).map(|index| {
                abs_box(0.0, f32::from(index) * 50.0, 100.0, 40.0, "group").child(
                    div().child(
                        abs_box(0.0, 0.0, 50.0, 40.0, "group-hover:opacity-50")
                            .node_ref(nested[usize::from(index)].clone()),
                    ),
                )
            }))
            .child(
                abs_box(
                    200.0,
                    0.0,
                    50.0,
                    40.0,
                    "group-hover:opacity-50 hover:opacity-25",
                )
                .node_ref(outside.clone()),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let opacities = |tree: &UiTree| {
        [&nested[0], &nested[1], &outside].map(|node| {
            let id = node.id().unwrap();
            tree.node(id).unwrap().computed_style().opacity
        })
    };
    assert_eq!(opacities(&tree), [1.0, 1.0, 1.0]);

    for (x, y, expected) in [
        (80.0, 10.0, [0.5, 1.0, 1.0]),
        (10.0, 10.0, [0.5, 1.0, 1.0]),
        (80.0, 60.0, [1.0, 0.5, 1.0]),
        (210.0, 10.0, [1.0, 1.0, 0.25]),
        (350.0, 250.0, [1.0, 1.0, 1.0]),
    ] {
        tree.handle_event(pointer(PointerPhase::Move, x, y));
        frame(&mut tree, &mut layout, &mut text);
        assert_eq!(opacities(&tree), expected, "pointer at ({x}, {y})");
    }
}

#[test]
fn focus_styles_move_with_the_focus() {
    let mut tree = UiTree::new();
    let fields: [NodeRef; 2] = [NodeRef::new(), NodeRef::new()];
    tree.mount_view(
        div()
            .class(cls("w-[400px] h-[300px] relative"))
            .children((0..2u8).map(|index| {
                abs_box(
                    0.0,
                    f32::from(index) * 50.0,
                    100.0,
                    40.0,
                    "focus:opacity-50 focus-visible:ring-2",
                )
                .attr("tabindex", "0")
                .node_ref(fields[usize::from(index)].clone())
            })),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let styles = |tree: &UiTree| {
        [&fields[0], &fields[1]].map(|node| {
            let style = tree.node(node.id().unwrap()).unwrap().computed_style();
            (style.opacity, style.ring_width)
        })
    };

    tree.handle_event(tab_event(false));
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(styles(&tree), [(0.5, 2.0), (1.0, 0.0)]);

    tree.handle_event(tab_event(false));
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(styles(&tree), [(1.0, 0.0), (0.5, 2.0)]);

    // A pointer press keeps the focus but drops `focus-visible`.
    tree.handle_event(pointer(PointerPhase::Down, 10.0, 60.0));
    tree.handle_event(pointer(PointerPhase::Up, 10.0, 60.0));
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(styles(&tree), [(1.0, 0.0), (0.5, 0.0)]);
}

/// Programmatic focus follows the last input, like `element.focus()` in a
/// browser, whether it comes from a node reference or an event handler.
#[test]
fn programmatic_focus_is_visible_unless_the_pointer_was_used_last() {
    let by_ref = NodeRef::new();
    let by_handler = NodeRef::new();
    let mut tree = UiTree::new();
    let (ref_target, handler_target) = (by_ref.clone(), by_handler.clone());
    tree.mount_view(
        div()
            .class(cls("w-[400px] h-[300px] relative"))
            .child(
                abs_box(0.0, 0.0, 100.0, 40.0, "")
                    .attr("tabindex", "0")
                    .on(Event::Click, move |_cx| ref_target.focus())
                    .on(Event::KeyDown, move |cx| {
                        if let Some(target) = handler_target.id() {
                            cx.focus(target);
                        }
                    }),
            )
            .child(
                abs_box(0.0, 50.0, 100.0, 40.0, "")
                    .attr("tabindex", "0")
                    .node_ref(by_ref.clone()),
            )
            .child(
                abs_box(0.0, 100.0, 100.0, 40.0, "")
                    .attr("tabindex", "0")
                    .node_ref(by_handler.clone()),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    by_ref.focus();
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(tree.focus().focused(), by_ref.id());
    assert!(tree.focus().focus_visible(), "no input yet");

    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Up, 10.0, 10.0));
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(tree.focus().focused(), by_ref.id());
    assert!(!tree.focus().focus_visible(), "focus after a click");

    // A modifier on its own is not keyboard use.
    tree.handle_event(key_event(
        Key::Named(NamedKey::Shift),
        KeyState::Pressed,
        Modifiers::NONE,
    ));
    by_handler.focus();
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(tree.focus().focused(), by_handler.id());
    assert!(!tree.focus().focus_visible(), "focus after Shift");

    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    tree.handle_event(key_event(
        Key::Named(NamedKey::ArrowDown),
        KeyState::Pressed,
        Modifiers::NONE,
    ));
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(tree.focus().focused(), by_handler.id());
    assert!(tree.focus().focus_visible(), "focus after an arrow key");

    // The explicit request stays explicit.
    tree.handle().request_focus(by_ref.id().unwrap(), false);
    frame(&mut tree, &mut layout, &mut text);
    assert!(!tree.focus().focus_visible());
}

/// Text fields show their focus after a click too; a select-only combobox is a
/// button and does not.
#[test]
fn a_clicked_text_field_shows_its_focus() {
    let mut tree = UiTree::new();
    let field = NodeRef::new();
    let select = NodeRef::new();
    let combobox = NodeRef::new();
    tree.mount_view(
        div()
            .class(cls("w-[400px] h-[300px] relative"))
            .child(
                abs_box(0.0, 0.0, 100.0, 40.0, "")
                    .role(AccessRole::TextInput)
                    .attr("tabindex", "0")
                    .node_ref(field.clone()),
            )
            .child(
                abs_box(0.0, 50.0, 100.0, 40.0, "")
                    .role(AccessRole::ComboBox)
                    .attr("tabindex", "0")
                    .node_ref(select.clone()),
            )
            .child(
                abs_box(0.0, 100.0, 100.0, 40.0, "")
                    .role(AccessRole::ComboBox)
                    .attr("aria-autocomplete", "list")
                    .attr("tabindex", "0")
                    .node_ref(combobox.clone()),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);

    tree.handle_event(pointer(PointerPhase::Down, 10.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Up, 10.0, 10.0));
    assert_eq!(tree.focus().focused(), field.id());
    assert!(tree.focus().focus_visible());

    tree.handle_event(pointer(PointerPhase::Down, 10.0, 60.0));
    tree.handle_event(pointer(PointerPhase::Up, 10.0, 60.0));
    assert_eq!(tree.focus().focused(), select.id());
    assert!(!tree.focus().focus_visible());

    tree.handle_event(pointer(PointerPhase::Down, 10.0, 110.0));
    tree.handle_event(pointer(PointerPhase::Up, 10.0, 110.0));
    assert_eq!(tree.focus().focused(), combobox.id());
    assert!(tree.focus().focus_visible());
}

#[test]
fn accessibility_updates_reach_nodes_that_depend_on_changed_text() {
    let name = signal(String::from("Save"));
    let title = signal(String::from("Old title"));
    let hidden = signal(String::from("false"));
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .child(
                div()
                    .role(AccessRole::Button)
                    .test_id("button")
                    .child(div().child(text(move || name.get()))),
            )
            .child(
                div()
                    .role(AccessRole::Dialog)
                    .attr("aria-labelledby", "title")
                    .test_id("dialog"),
            )
            .child(div().attr("id", "title").child(text(move || title.get())))
            .child(
                div()
                    .attr("aria-hidden", hidden)
                    .child(div().role(AccessRole::Button).test_id("inner")),
            ),
    );
    let mut layout = StubLayout::new();
    let mut fake = FakeText::default();
    let mut known = HashMap::new();
    let mut update = |tree: &mut UiTree| {
        let output = frame(tree, &mut layout, &mut fake);
        for id in &output.a11y.removed {
            known.remove(id);
        }
        let changed = output.a11y.nodes.len();
        for node in output.a11y.nodes {
            known.insert(node.id, node);
        }
        let label = |test_id: &str| {
            known
                .values()
                .find(|node| node.test_id.as_deref() == Some(test_id))
                .map(|node| node.label.clone().unwrap_or_default())
        };
        (label("button"), label("dialog"), label("inner"), changed)
    };
    let some = |value: &str| Some(String::from(value));

    let (button, dialog, inner, _) = update(&mut tree);
    assert_eq!(
        (button, dialog, inner),
        (some("Save"), some("Old title"), some(""))
    );

    name.set(String::from("Send"));
    assert_eq!(update(&mut tree).0, some("Send"));

    title.set(String::from("New title"));
    assert_eq!(update(&mut tree).1, some("New title"));

    hidden.set(String::from("true"));
    assert_eq!(update(&mut tree).2, None);

    hidden.set(String::from("false"));
    assert_eq!(update(&mut tree).2, some(""));

    assert_eq!(update(&mut tree).3, 0, "an idle frame updates nothing");
}

#[test]
fn cloned_scenes_stay_independent() {
    let mut scene = rui_core::scene::Scene::new();
    scene.push_layer(rui_core::scene::Layer::new(LayerId::ROOT));
    let snapshot = scene.clone();
    scene.layers_mut()[0].opacity = 0.5;
    scene.push_layer(rui_core::scene::Layer::new(LayerId(1)));
    assert_eq!(snapshot.layers().len(), 1);
    assert_eq!(snapshot.layers()[0].opacity, 1.0);
    assert_eq!(scene.layers().len(), 2);
}

#[test]
fn rich_text_uses_line_fragments_for_bounds_and_hit_testing() {
    let mut tree = UiTree::new();
    let link_ref = NodeRef::new();
    let link = div()
        .role(AccessRole::Link)
        .node_ref(link_ref.clone())
        .child(text("wrapped link words"));
    let root = tree.mount_view(rich_text().child(text("Read ")).child(link));
    let mut layout = StubLayout::new();
    let mut text = FakeText {
        line_breaks: vec![14],
        ..FakeText::default()
    };
    let output = frame(&mut tree, &mut layout, &mut text);
    assert!(!text.texts.is_empty());
    assert!(text.texts.iter().all(|t| t == "Read wrapped link words"));
    let rich_id = root;
    let link_id = link_ref.id().expect("link bound");
    let link_bounds = tree.node(link_id).unwrap().bounds();
    assert_eq!(tree.node(link_id).unwrap().parent(), Some(rich_id));
    assert_eq!(link_bounds.origin, Point::new(0.0, 0.0));
    // Span "wrapped link words" starts at byte 5: line 1 fragment 5..14 has
    // width 72 at x 40, line 2 fragment 14..23 has width 72 at x 0.
    assert_eq!(link_bounds.size, Size::new(112.0, 32.0));

    let chain = |hit: Option<NodeId>| {
        let mut current = hit;
        let mut found = false;
        while let Some(id) = current {
            if id == link_id {
                found = true;
                break;
            }
            current = tree.node(id).and_then(|node| node.parent());
        }
        found
    };
    assert!(chain(tree.hit_test(Point::new(50.0, 8.0))), "first line");
    assert!(chain(tree.hit_test(Point::new(10.0, 24.0))), "second line");
    assert!(
        !chain(tree.hit_test(Point::new(10.0, 8.0))),
        "the union rect gap on the first line must not hit the link"
    );
    assert!(
        !chain(tree.hit_test(Point::new(100.0, 24.0))),
        "the union rect gap on the second line must not hit the link"
    );

    // Accessibility exposes one link node with combined text and no duplicate
    // text child.
    let mut nodes = HashMap::new();
    for node in &output.a11y.nodes {
        nodes.insert(node.id, node.clone());
    }
    let link_access = nodes.get(&link_id).expect("link access node");
    assert_eq!(link_access.role, AccessRole::Link);
    assert_eq!(link_access.label.as_deref(), Some("wrapped link words"));
    assert_eq!(link_access.bounds, link_bounds);
    let link_text = tree.node(link_id).unwrap().children()[0];
    assert!(!nodes.contains_key(&link_text));
}

#[test]
fn rich_text_inline_nodes_keep_tab_order_and_padding_fragments() {
    let first_ref = NodeRef::new();
    let second_ref = NodeRef::new();
    let skipped_ref = NodeRef::new();
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        rich_text()
            .child(
                div()
                    .role(AccessRole::Link)
                    .node_ref(first_ref.clone())
                    .child(text("first")),
            )
            .child(
                div()
                    .role(AccessRole::Link)
                    .attr("tabindex", "-1")
                    .node_ref(skipped_ref.clone())
                    .child(text(" skipped ")),
            )
            .child(
                div()
                    .role(AccessRole::Link)
                    .attr("tabindex", "2")
                    .node_ref(second_ref.clone())
                    .child(text("second")),
            ),
    );
    let mut layout = StubLayout::new();
    let mut fake_text = FakeText::default();
    frame(&mut tree, &mut layout, &mut fake_text);
    assert_eq!(tree.node(root).unwrap().children().len(), 3);
    let rich_id = root;
    let first = first_ref.id().unwrap();
    let second = second_ref.id().unwrap();
    let skipped = skipped_ref.id().unwrap();
    assert_eq!(tree.node(first).unwrap().parent(), Some(rich_id));

    tree.handle_event(key_event(
        Key::Named(NamedKey::Tab),
        KeyState::Pressed,
        Modifiers::NONE,
    ));
    assert_eq!(
        tree.focus().focused(),
        Some(second),
        "positive tabindex sorts before 0"
    );
    tree.handle_event(key_event(
        Key::Named(NamedKey::Tab),
        KeyState::Pressed,
        Modifiers::NONE,
    ));
    assert_eq!(tree.focus().focused(), Some(first));
    tree.handle_event(key_event(
        Key::Named(NamedKey::Tab),
        KeyState::Pressed,
        Modifiers::NONE,
    ));
    assert_eq!(tree.focus().focused(), Some(second));
    assert_ne!(tree.focus().focused(), Some(skipped));

    // Inline padding extends the element fragment so the padding area is
    // hittable without making the text child cover it.
    let padded_ref = NodeRef::new();
    let mut tree = UiTree::new();
    tree.mount_view(
        rich_text().child(text("Hi ")).child(
            div()
                .role(AccessRole::Link)
                .class(cls("px-2"))
                .node_ref(padded_ref.clone())
                .child(text("pad")),
        ),
    );
    let mut fake_text = FakeText::default();
    frame(&mut tree, &mut layout, &mut fake_text);
    let padded = padded_ref.id().unwrap();
    let bounds = tree.node(padded).unwrap().bounds();
    assert_eq!(bounds.size.width, 3.0 * 8.0 + 16.0);
    assert_eq!(tree.hit_test(Point::new(18.0, 8.0)), Some(padded));
    assert_eq!(
        tree.hit_test(Point::new(38.0, 8.0)),
        Some(tree.node(padded).unwrap().children()[0])
    );
}

#[test]
fn rich_text_color_change_keeps_layout_and_only_repaints() {
    let color = signal(cls("text-[#ff0000]"));
    let mut tree = UiTree::new();
    tree.mount_view(rich_text().child(text("hello").class(color)));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let first = frame(&mut tree, &mut layout, &mut text);
    let layout_calls = text.layout_calls;
    let compute_calls = layout.compute_calls;
    let glyphs = glyphs_of(&first.scene.layers()[0].items);
    assert_eq!(glyphs[0].color.to_u8(), [255, 0, 0, 255]);

    color.set(cls("text-[#0000ff]"));
    let second = frame(&mut tree, &mut layout, &mut text);
    assert_eq!(
        text.layout_calls, layout_calls,
        "color change must not reshape"
    );
    assert_eq!(
        layout.compute_calls, compute_calls,
        "color change must not run layout"
    );
    let glyphs = glyphs_of(&second.scene.layers()[0].items);
    assert_eq!(glyphs[0].color.to_u8(), [0, 0, 255, 255]);
}

#[test]
fn rich_text_with_reactive_fragments_reflows_on_change() {
    let items = signal(vec![String::from("alpha")]);
    let mut tree = UiTree::new();
    tree.mount_view(rich_text().child(text("start ")).child(For::new(
        items,
        |item| item.clone(),
        |item| text(item.clone()).class(cls("font-bold")),
    )));
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(text.texts.last().map(String::as_str), Some("start alpha"));
    items.set(vec![String::from("alpha beta")]);
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(
        text.texts.last().map(String::as_str),
        Some("start alpha beta")
    );
}

/// Clicks the center of a 100 x 20 row and returns the focused test id.
fn click_row(tree: &mut UiTree, row: u8) -> Option<String> {
    let y = f32::from(row) * 20.0 + 10.0;
    tree.handle_event(pointer(PointerPhase::Down, 10.0, y));
    tree.handle_event(pointer(PointerPhase::Up, 10.0, y));
    let focused = tree.focus().focused()?;
    tree.node(focused)?.test_id().map(String::from)
}

#[test]
fn a_label_with_for_activates_its_control() {
    let clicks = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let record = |name: &'static str| {
        let clicks = clicks.clone();
        move |_cx: &mut rui_core::events::EventCtx<'_>| clicks.borrow_mut().push(name)
    };
    let row = |index: u8| abs_box(0.0, f32::from(index) * 20.0, 100.0, 20.0, "");
    let disabled = signal(false);
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(cls("relative w-[200px] h-[200px]"))
            // The click bubbles out of the checkbox into its own label.
            .child(
                row(0).attr("for", "box").child(
                    abs_box(50.0, 0.0, 50.0, 20.0, "")
                        .role(AccessRole::Checkbox)
                        .attr("id", "box")
                        .attr("disabled", move || disabled.get())
                        .test_id("box")
                        .on(Event::Click, record("box")),
                ),
            )
            .child(row(1).attr("for", "field"))
            .child(
                row(2)
                    .role(AccessRole::TextInput)
                    .attr("id", "field")
                    .test_id("field")
                    .on(Event::Click, record("field")),
            )
            .child(row(3).attr("for", "group"))
            .child(
                row(4)
                    .role(AccessRole::RadioGroup)
                    .attr("id", "group")
                    .child(
                        div()
                            .role(AccessRole::Radio)
                            .attr("tabindex", "-1")
                            .test_id("first"),
                    )
                    .child(
                        div()
                            .role(AccessRole::Radio)
                            .attr("tabindex", "0")
                            .test_id("second")
                            .on(Event::Click, record("second")),
                    ),
            )
            .child(row(5).attr("for", "missing"))
            .child(
                row(6)
                    .attr("for", "field")
                    .on_capture(Event::Release, record("release"))
                    .child(
                        div()
                            .class(cls("w-[100px] h-[20px]"))
                            .role(AccessRole::Button)
                            .test_id("button")
                            .on(Event::Click, record("button")),
                    ),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 200.0));
    let taken = || std::mem::take(&mut *clicks.borrow_mut());

    // A checkbox gets the focus and one click, from the label or directly.
    assert_eq!(click_row(&mut tree, 0).as_deref(), Some("box"));
    assert_eq!(taken(), ["box"]);
    tree.handle_event(pointer(PointerPhase::Down, 60.0, 10.0));
    tree.handle_event(pointer(PointerPhase::Up, 60.0, 10.0));
    assert_eq!(taken(), ["box"]);

    // A text field only gets the focus.
    assert_eq!(click_row(&mut tree, 1).as_deref(), Some("field"));
    assert!(taken().is_empty());

    // A radio group passes the focus to its tab stop and selects nothing.
    assert_eq!(click_row(&mut tree, 3).as_deref(), Some("second"));
    assert!(taken().is_empty());

    // Other focusable content of a label keeps its own click.
    assert_eq!(click_row(&mut tree, 6).as_deref(), Some("button"));
    assert_eq!(taken(), ["release", "button"]);

    // Unknown and disabled controls stay untouched.
    assert_eq!(click_row(&mut tree, 5), None);
    disabled.set(true);
    frame_size(&mut tree, &mut layout, &mut text, Size::new(200.0, 200.0));
    assert_eq!(click_row(&mut tree, 0), None);
    assert!(taken().is_empty());
}

#[test]
fn a_toggle_button_publishes_its_pressed_state() {
    let pressed = signal(false);
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .role(AccessRole::Button)
            .attr("aria-pressed", move || pressed.get().to_string()),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    for (state, checked) in [(false, AccessChecked::False), (true, AccessChecked::True)] {
        pressed.set(state);
        let output = frame(&mut tree, &mut layout, &mut text);
        let node = output.a11y.nodes.iter().find(|node| node.id == root);
        let node = node.expect("button access node");
        assert_eq!(node.role, AccessRole::Button);
        assert_eq!(node.checked, Some(checked));
        assert!(node.actions.contains(&AccessAction::Toggle));
    }
}

#[test]
fn an_empty_label_does_not_hide_the_referenced_one() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .child(
                div()
                    .role(AccessRole::TextInput)
                    .label("")
                    .attr("aria-labelledby", "name"),
            )
            .child(div().attr("id", "name").child(text("Email"))),
    );
    let field = tree.node(root).expect("root").children()[0];
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let output = frame(&mut tree, &mut layout, &mut text);
    let node = output.a11y.nodes.iter().find(|node| node.id == field);
    assert_eq!(node.expect("field").label.as_deref(), Some("Email"));
}

#[test]
fn a_detached_subtree_does_not_keep_frames_pending() {
    struct MountsDetached;
    impl View for MountsDetached {
        fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
            let _detached = div().child(text("never attached")).mount(cx);
            div().child(text("visible")).mount(cx)
        }
    }

    let mut tree = UiTree::new();
    tree.mount_view(MountsDetached);
    assert!(tree.needs_frame(), "the mounted root needs its first frame");
    let (mut layout, mut fake) = (StubLayout::new(), FakeText::default());
    for _ in 0..3 {
        frame(&mut tree, &mut layout, &mut fake);
    }
    assert!(
        !tree.needs_frame(),
        "no frame reaches the detached nodes, so they must not request one"
    );
}

#[test]
fn capture_handlers_add_no_tab_stop() {
    let (mut layout, mut fake) = (StubLayout::new(), FakeText::default());
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .on_capture(Event::KeyDown, |_cx| {})
            .on_capture(Event::Click, |_cx| {})
            .child(div().on(Event::Click, |_cx| {})),
    );
    frame(&mut tree, &mut layout, &mut fake);
    let child = tree.node(root).unwrap().children()[0];
    tree.handle_event(InputEvent::Key(KeyEvent::new(
        Key::Named(NamedKey::Tab),
        KeyState::Pressed,
    )));
    assert_eq!(tree.focus().focused(), Some(child));
}

#[test]
fn color_scheme_override_reaches_the_window_frame() {
    let mut tree = UiTree::new();
    tree.set_color_scheme(Some(ColorScheme::Light));
    tree.set_color_scheme(Some(ColorScheme::Light));
    tree.set_color_scheme(None);
    assert_eq!(
        tree.take_window_commands(),
        [
            WindowCommand::SetColorScheme(Some(ColorScheme::Light)),
            WindowCommand::SetColorScheme(None),
        ]
    );
}

/// Signals the tree itself holds, such as those behind `size_signal`.
fn tree_signals(tree: &UiTree) -> usize {
    tree.owner().signals().len()
}

#[test]
fn signals_of_removed_nodes_are_released() {
    let mut tree = UiTree::new();
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let root = tree.mount_view(div());
    let start = tree_signals(&tree);
    for _ in 0..10 {
        let child = tree.mount_child(root, div());
        let size = tree.handle().size_signal(child);
        let metrics = tree.handle().scroll_metrics(child);
        assert_eq!(tree_signals(&tree), start + 2);
        tree.remove_subtree(child);
        frame(&mut tree, &mut layout, &mut text);
        assert_eq!(size.try_get_untracked(), None);
        assert_eq!(metrics.try_get_untracked(), None);
    }
    assert_eq!(tree_signals(&tree), start);
}

#[test]
fn an_observed_signal_outlives_its_node_until_the_observer_is_gone() {
    let mut tree = UiTree::new();
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let root = tree.mount_view(div());
    let start = tree_signals(&tree);
    let child = tree.mount_child(root, div());
    let size = tree.handle().size_signal(child);
    let trigger = signal(0);
    let runs = Rc::new(Cell::new(0));
    let seen = Rc::clone(&runs);
    let observer = effect(move || {
        let _ = trigger.get();
        let _ = size.get();
        seen.set(seen.get() + 1);
    });
    tree.remove_subtree(child);
    frame(&mut tree, &mut layout, &mut text);
    // Reading the signal again must not hit a released handle.
    trigger.set(1);
    assert_eq!(runs.get(), 2);
    observer.dispose();
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(size.try_get_untracked(), None);
    assert_eq!(tree_signals(&tree), start);
}

#[test]
fn closed_overlays_release_their_position_signal() {
    let mut tree = UiTree::new();
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let root = tree.mount_view(div());
    let mut counts = Vec::new();
    for _ in 0..5 {
        let portal = tree.mount_child(root, Portal::new().child(div()));
        frame(&mut tree, &mut layout, &mut text);
        tree.remove_subtree(portal);
        frame(&mut tree, &mut layout, &mut text);
        counts.push(tree_signals(&tree));
    }
    assert_eq!(counts, vec![counts[0]; 5]);
}

#[test]
fn the_corner_outside_a_rounded_box_does_not_hover_it() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(div().class(cls("relative w-[200px] h-[200px]")).child(
        div().class(cls(
            "absolute left-[0px] top-[0px] w-[100px] h-[100px] rounded-full hover:opacity-50",
        )),
    ));
    let target = tree.node(root).unwrap().children()[0];
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    // The hover style shows whether the circle is under the pointer.
    let mut hovered_at = |tree: &mut UiTree, x: f32, y: f32| {
        tree.handle_event(InputEvent::Pointer(PointerEvent::new(
            PointerPhase::Move,
            Point::new(x, y),
        )));
        frame(tree, &mut layout, &mut text);
        tree.node(target).unwrap().computed_style().opacity < 1.0
    };
    // Inside the box, but outside the circle.
    assert!(!hovered_at(&mut tree, 98.0, 2.0));
    assert!(!hovered_at(&mut tree, 4.0, 96.0));
    // Inside the circle: in a corner's square and at the center.
    assert!(hovered_at(&mut tree, 80.0, 20.0));
    assert!(hovered_at(&mut tree, 50.0, 50.0));
    assert!(!hovered_at(&mut tree, 150.0, 50.0));
}

#[test]
fn repeated_hit_tests_skip_what_the_point_cannot_reach() {
    let left = signal("left-[0px]");
    let mut root_view = div().class(cls("relative w-[800px] h-[600px]"));
    // Twenty groups of twenty boxes along the top edge.
    for group in 0..20 {
        let mut view = abs_box(group as f32 * 40.0, 0.0, 30.0, 30.0, "");
        for _ in 0..20 {
            view = view.child(abs_box(0.0, 0.0, 30.0, 30.0, ""));
        }
        root_view = root_view.child(view);
    }
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        root_view
            // A child that lies outside of its parent's box.
            .child(abs_box(0.0, 100.0, 30.0, 30.0, "").child(abs_box(300.0, 0.0, 30.0, 30.0, "")))
            // The same, but the parent clips.
            .child(
                abs_box(0.0, 200.0, 30.0, 30.0, "overflow-hidden")
                    .child(abs_box(300.0, 0.0, 30.0, 30.0, "")),
            )
            // A box that is painted away from its layout position.
            .child(abs_box(0.0, 300.0, 30.0, 30.0, "translate-x-[100px]"))
            .child(
                div()
                    .class(cls("absolute top-[400px] w-[30px] h-[30px]"))
                    .class(move || cls(left.get())),
            ),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    frame(&mut tree, &mut layout, &mut text);
    let children = tree.node(root).unwrap().children().to_vec();
    let (outside, clipped, moved, shifting) =
        (children[20], children[21], children[22], children[23]);
    let visits = |tree: &UiTree, point: Point| {
        let before = tree.hit_test_visits();
        (tree.hit_test(point), tree.hit_test_visits() - before)
    };

    // The first test of a state walks everything in front of its target.
    let in_first_group = tree.node(children[0]).unwrap().children()[19];
    let (target, first) = visits(&tree, Point::new(15.0, 15.0));
    assert_eq!(target, Some(in_first_group));
    assert!(first > 300, "{first}");
    // The same point again is answered without a walk.
    assert_eq!(
        visits(&tree, Point::new(15.0, 15.0)),
        (Some(in_first_group), 0)
    );
    // A second point is walked in full as well: a tree that changes with
    // every frame is not tested more often than that.
    let in_second_group = tree.node(children[1]).unwrap().children()[19];
    let (target, second) = visits(&tree, Point::new(55.0, 15.0));
    assert_eq!(target, Some(in_second_group));
    assert!(second > 300, "{second}");
    // From then on a point skips the groups it does not lie in.
    let (target, pruned) = visits(&tree, Point::new(15.0, 15.0));
    assert_eq!(target, Some(in_first_group));
    assert!(pruned < 10, "{pruned}");
    let (target, pruned) = visits(&tree, Point::new(55.0, 15.0));
    assert_eq!(target, Some(in_second_group));
    assert!(pruned < 10, "{pruned}");

    let outside_child = tree.node(outside).unwrap().children()[0];
    assert_eq!(tree.hit_test(Point::new(315.0, 115.0)), Some(outside_child));
    assert_eq!(tree.hit_test(Point::new(15.0, 115.0)), Some(outside));
    assert_eq!(tree.hit_test(Point::new(315.0, 215.0)), Some(root));
    assert_eq!(tree.hit_test(Point::new(15.0, 215.0)), Some(clipped));
    assert_eq!(tree.hit_test(Point::new(115.0, 315.0)), Some(moved));
    assert_eq!(tree.hit_test(Point::new(15.0, 315.0)), Some(root));

    // A moved box is found at its new place, at a point tested before.
    assert_eq!(tree.hit_test(Point::new(515.0, 415.0)), Some(root));
    assert_eq!(tree.hit_test(Point::new(15.0, 415.0)), Some(shifting));
    left.set("left-[500px]");
    frame(&mut tree, &mut layout, &mut text);
    assert_eq!(tree.hit_test(Point::new(15.0, 415.0)), Some(root));
    assert_eq!(tree.hit_test(Point::new(515.0, 415.0)), Some(shifting));
}

/// Every input of a hit test invalidates the remembered targets and extents.
/// Each case tests points first until both exist, changes one input, and
/// expects the new target at a point that was tested before.
#[test]
fn every_hit_test_input_invalidates_the_remembered_result() {
    // Class before and after, the tested point, and whether the target is hit
    // before and after. The target covers 100 to 200 px on both axes.
    let cases = [
        ("opacity-100", "hidden", (150.0, 150.0), true, false),
        ("hidden", "opacity-100", (150.0, 150.0), false, true),
        (
            "opacity-100",
            "pointer-events-none",
            (150.0, 150.0),
            true,
            false,
        ),
        ("opacity-100", "-z-10", (150.0, 150.0), true, false),
        ("opacity-100", "rounded-full", (102.0, 102.0), true, false),
        (
            "opacity-100",
            "translate-x-[200px]",
            (350.0, 150.0),
            false,
            true,
        ),
        (
            "translate-x-[200px]",
            "opacity-100",
            (350.0, 150.0),
            true,
            false,
        ),
        ("opacity-100", "left-[300px]", (350.0, 150.0), false, true),
        ("opacity-100", "w-[300px]", (350.0, 150.0), false, true),
    ];
    let mut stale = Vec::new();
    for (before, after, (x, y), hit_before, hit_after) in cases {
        let changed = signal(false);
        let target = NodeRef::new();
        let mut tree = UiTree::new();
        tree.mount_view(
            div()
                .class(cls("relative w-[800px] h-[600px]"))
                .child(abs_box(0.0, 0.0, 800.0, 600.0, "z-0"))
                .child(
                    abs_box(100.0, 100.0, 100.0, 100.0, "z-0")
                        .node_ref(target.clone())
                        .class(move || cls(if changed.get() { after } else { before })),
                ),
        );
        let mut layout = StubLayout::new();
        let mut text = FakeText::default();
        frame(&mut tree, &mut layout, &mut text);
        let target = target.id().expect("mounted");
        let point = Point::new(x, y);
        for other in [10.0, 20.0, 30.0] {
            tree.hit_test(Point::new(other, other));
        }
        assert_eq!(
            tree.hit_test(point) == Some(target),
            hit_before,
            "{before:?}"
        );
        changed.set(true);
        frame(&mut tree, &mut layout, &mut text);
        if (tree.hit_test(point) == Some(target)) != hit_after {
            stale.push((before, after));
        }
    }
    assert!(stale.is_empty(), "stale after: {stale:?}");
}

/// The same for the inputs that are no style of the target: clips and scroll
/// offsets of its parent, removed and exiting nodes, further roots, and
/// overlays.
#[test]
fn scrolling_mounting_and_exits_invalidate_the_remembered_hit() {
    let clipped = signal(false);
    let open = signal(true);
    let listed = signal(true);
    let overlay = signal(false);
    let [scroller, row, leaving, removed, layer] = std::array::from_fn(|_| NodeRef::new());
    let [row_ref, leaving_ref, removed_ref, layer_ref] =
        [&row, &leaving, &removed, &layer].map(NodeRef::clone);
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .class(cls("relative w-[800px] h-[600px]"))
            .child(
                abs_box(0.0, 0.0, 100.0, 100.0, "")
                    .node_ref(scroller.clone())
                    .class(move || {
                        cls(if clipped.get() {
                            "overflow-y-scroll"
                        } else {
                            "opacity-100"
                        })
                    })
                    .child(abs_box(0.0, 150.0, 100.0, 200.0, "").node_ref(row_ref)),
            )
            .child(rui_core::view::Presence::new(open, move || {
                abs_box(200.0, 0.0, 100.0, 100.0, "").node_ref(leaving_ref.clone())
            }))
            .child(Show::new(
                listed,
                move || abs_box(400.0, 0.0, 100.0, 100.0, "").node_ref(removed_ref.clone()),
                || div().class(cls("hidden")),
            ))
            .child(Show::new(
                overlay,
                move || {
                    Portal::new().child(
                        div()
                            .class(cls("w-[50px] h-[50px]"))
                            .node_ref(layer_ref.clone()),
                    )
                },
                || div().class(cls("hidden")),
            )),
    );
    let mut layout = StubLayout::new();
    let mut text = FakeText::default();
    let mut settle = |tree: &mut UiTree| {
        for _ in 0..3 {
            frame(tree, &mut layout, &mut text);
        }
        // Afterwards a result and the extents are remembered.
        for other in [500.0, 510.0, 520.0] {
            tree.hit_test(Point::new(other, other));
        }
    };
    settle(&mut tree);
    let scroller = scroller.id().expect("scroller");
    let row = row.id();
    let below = Point::new(50.0, 160.0);
    assert_eq!(tree.hit_test(below), row, "the row overflows its parent");

    clipped.set(true);
    settle(&mut tree);
    assert_eq!(tree.hit_test(below), Some(root), "the row is clipped");
    let inside = Point::new(50.0, 60.0);
    assert_eq!(tree.hit_test(inside), Some(scroller));
    tree.handle_event(InputEvent::Scroll(rui_core::events::ScrollEvent::new(
        inside,
        Point::new(0.0, 100.0),
    )));
    assert_eq!(tree.hit_test(inside), row, "the row was scrolled in");

    settle(&mut tree);
    let in_leaving = Point::new(250.0, 50.0);
    assert_eq!(tree.hit_test(in_leaving), leaving.id());
    open.set(false);
    settle(&mut tree);
    assert_eq!(tree.hit_test(in_leaving), Some(root));

    let in_removed = Point::new(450.0, 50.0);
    let removed = removed.id();
    assert_eq!(tree.hit_test(in_removed), removed);
    listed.set(false);
    settle(&mut tree);
    assert_eq!(tree.hit_test(in_removed), Some(root));

    overlay.set(true);
    settle(&mut tree);
    let layer = layer.id().expect("overlay content");
    let origin = tree.visual_bounds(layer).expect("laid out").origin;
    let in_layer = Point::new(origin.x + 25.0, origin.y + 25.0);
    assert_eq!(tree.hit_test(in_layer), Some(layer));
    overlay.set(false);
    settle(&mut tree);
    assert_ne!(tree.hit_test(in_layer), Some(layer));
}
