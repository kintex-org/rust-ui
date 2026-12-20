//! Real-pipeline tests for selecting and copying static text.
//!
//! They drive the tree with Taffy and Parley and need neither a window nor a
//! GPU adapter.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rui::core::FrameOutput;
use rui::core::access::AccessRole;
use rui::core::events::{
    Event, InputEvent, Key, KeyEvent, KeyState, Modifiers, MouseButton, NamedKey, PointerEvent,
    PointerPhase, ScrollEvent, WindowEvent,
};
use rui::core::geom::{Point, Rect};
use rui::core::overlay::Portal;
use rui::core::reactive::{Signal, signal};
use rui::core::scene::{Brush, Quad, SceneItem};
use rui::core::traits::{
    Affinity, Cursor, ParagraphStyle, TextLayout, TextSpan, TextStyle, TextSystem,
};
use rui::core::tree::{NodeId, NodeKind};
use rui::core::view::{For, View};
use rui::layout::TaffyLayoutEngine;
use rui::primitives::text_input::{TextInput, TextInputProps};
use rui::primitives::virtual_list::{RowHeightMode, VirtualList};
use rui::style::{Rgba, Theme, parse_class};
use rui::text_backend::ParleyTextSystem;
use rui::{FrameServices, Size, UiTree, div, rich_text, text};

const FRAME: Duration = Duration::from_millis(16);

fn class(source: &str) -> rui::style::Class {
    parse_class(source, &Theme::default())
        .unwrap_or_else(|diagnostics| panic!("parse class `{source}`: {diagnostics:?}"))
}

/// Modifier of the platform shortcuts.
fn command() -> Modifiers {
    Modifiers {
        meta: cfg!(target_os = "macos"),
        control: !cfg!(target_os = "macos"),
        ..Modifiers::NONE
    }
}

const SHIFT: Modifiers = Modifiers::new(true, false, false, false);

struct App {
    tree: UiTree,
    layout: TaffyLayoutEngine,
    text: ParleyTextSystem,
    size: Size,
    now: Instant,
    output: FrameOutput,
}

impl App {
    fn new(view: impl View) -> Self {
        Self::sized(Size::new(400.0, 400.0), view)
    }

    fn sized(size: Size, view: impl View) -> Self {
        let mut tree = UiTree::new();
        let mut text = ParleyTextSystem::without_system_fonts();
        tree.set_editor_factory(text.editor_factory());
        tree.mount_view(view);
        let mut layout = TaffyLayoutEngine::new();
        let now = Instant::now();
        let output = tree.frame(
            &mut FrameServices::new(&mut layout, &mut text),
            size,
            1.0,
            now,
        );
        let mut app = Self {
            tree,
            layout,
            text,
            size,
            now,
            output,
        };
        app.settle();
        app
    }

    /// Renders one frame `after` the previous one.
    fn frame(&mut self, after: Duration) {
        self.now += after;
        self.output = self.tree.frame(
            &mut FrameServices::new(&mut self.layout, &mut self.text),
            self.size,
            1.0,
            self.now,
        );
    }

    /// Renders until the tree is idle, without letting time pass.
    fn settle(&mut self) {
        for _ in 0..20 {
            if !self.tree.needs_frame() {
                return;
            }
            self.frame(Duration::ZERO);
        }
        panic!("tree did not settle");
    }

    fn id(&self, test_id: &str) -> NodeId {
        self.find(test_id)
            .unwrap_or_else(|| panic!("no node with test id `{test_id}`"))
    }

    fn find(&self, test_id: &str) -> Option<NodeId> {
        self.tree
            .nodes()
            .find(|node| node.test_id() == Some(test_id))
            .map(|node| node.id())
    }

    fn bounds(&self, test_id: &str) -> Rect {
        self.tree
            .visual_bounds(self.id(test_id))
            .unwrap_or_else(|| panic!("`{test_id}` has no bounds"))
    }

    fn content(&self, id: NodeId) -> String {
        let node = self.tree.node(id).expect("node");
        match node.kind() {
            NodeKind::Text { content } => content.with_untracked(String::clone),
            _ => node
                .children()
                .iter()
                .map(|child| self.content(*child))
                .collect(),
        }
    }

    /// Lays out the text of a node the way the frame did.
    fn shape(&mut self, id: NodeId) -> Rc<dyn TextLayout> {
        let node = self.tree.node(id).expect("node");
        let style = node.computed_style();
        let paragraph = ParagraphStyle {
            white_space: style.white_space,
            align: style.text_align,
            ..ParagraphStyle::default()
        };
        let span = TextStyle::new(style.font_size, Rgba::BLACK);
        let width = node.bounds().size.width;
        let content = self.content(id);
        self.text
            .layout(
                &[TextSpan::new(content, span)],
                &paragraph,
                Some(width),
                1.0,
            )
            .expect("layout")
    }

    /// Returns the window point of the caret at a byte offset of a node.
    fn at(&mut self, test_id: &str, byte: usize) -> Point {
        let id = self.id(test_id);
        let layout = self.shape(id);
        let caret = layout
            .caret_rect(byte, Affinity::Downstream)
            .expect("caret");
        let bounds = self.bounds(test_id);
        let line = layout
            .lines()
            .iter()
            .rposition(|line| line.range.start <= byte)
            .unwrap_or(0);
        let height = bounds.size.height / layout.lines().len().max(1) as f32;
        Point::new(
            bounds.left() + caret.left(),
            bounds.top() + (line as f32 + 0.5) * height,
        )
    }

    /// Returns the window points before and after a part of a node's text.
    fn around(&mut self, test_id: &str, part: &str) -> (Point, Point) {
        let content = self.content(self.id(test_id));
        let start = content
            .find(part)
            .unwrap_or_else(|| panic!("`{part}` is not in `{content}`"));
        (
            self.at(test_id, start),
            self.at(test_id, start + part.len()),
        )
    }

    fn pointer(&mut self, phase: PointerPhase, point: Point, modifiers: Modifiers) -> bool {
        let mut event = PointerEvent::new(phase, point);
        event.modifiers = modifiers;
        if matches!(phase, PointerPhase::Down | PointerPhase::Up) {
            event.button = Some(MouseButton::Left);
        }
        event.buttons.left = matches!(phase, PointerPhase::Down | PointerPhase::Move);
        self.tree
            .handle_event_at(InputEvent::Pointer(event), self.now)
    }

    fn buttonless_move(&mut self, point: Point) -> bool {
        let mut event = PointerEvent::new(PointerPhase::Move, point);
        event.button = Some(MouseButton::Left);
        self.tree
            .handle_event_at(InputEvent::Pointer(event), self.now)
    }

    fn press(&mut self, point: Point) {
        self.pointer(PointerPhase::Down, point, Modifiers::NONE);
    }

    fn move_to(&mut self, point: Point) {
        self.pointer(PointerPhase::Move, point, Modifiers::NONE);
    }

    fn release(&mut self, point: Point) {
        self.pointer(PointerPhase::Up, point, Modifiers::NONE);
        self.settle();
    }

    fn drag(&mut self, from: Point, to: Point) {
        self.press(from);
        self.move_to(to);
        self.release(to);
    }

    fn click(&mut self, point: Point) {
        self.press(point);
        self.release(point);
    }

    /// Clicks `count` times in quick succession, after a pause.
    fn clicks(&mut self, point: Point, count: usize) {
        self.now += Duration::from_secs(2);
        for _ in 0..count {
            self.click(point);
        }
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) -> bool {
        let handled = self.tree.handle_event_at(
            InputEvent::Key(KeyEvent {
                key: key.clone(),
                physical_key: key,
                key_without_modifiers: Key::Unidentified,
                state: KeyState::Pressed,
                modifiers,
                text: None,
                repeat: false,
                is_composing: false,
            }),
            self.now,
        );
        self.settle();
        handled
    }

    fn shortcut(&mut self, character: &str) -> bool {
        self.key(Key::Character(character.into()), command())
    }

    fn escape(&mut self) -> bool {
        self.key(Key::Named(NamedKey::Escape), Modifiers::NONE)
    }

    fn selected(&self) -> String {
        self.tree.selected_text().unwrap_or_default()
    }

    fn scroll(&mut self, point: Point, dy: f32) {
        self.tree.handle_event_at(
            InputEvent::Scroll(ScrollEvent::new(point, Point::new(0.0, dy))),
            self.now,
        );
        self.settle();
    }

    /// Returns the highlight quads in paint order.
    fn highlights(&self) -> Vec<Quad> {
        let mut items = Vec::new();
        for layer in self.output.scene.layers() {
            flatten(&layer.items, &mut items);
        }
        items
            .into_iter()
            .filter_map(|item| match item {
                SceneItem::Quad(quad) if is_highlight(&quad) => Some(quad),
                _ => None,
            })
            .collect()
    }
}

fn flatten(items: &[SceneItem], out: &mut Vec<SceneItem>) {
    for item in items {
        match item {
            SceneItem::Layer(layer) => flatten(&layer.items, out),
            other => out.push(other.clone()),
        }
    }
}

fn is_highlight(quad: &Quad) -> bool {
    matches!(&quad.fill, Brush::Solid(color) if (color.a - 0.30).abs() < 0.001)
}

fn paragraph(id: &str, content: &str) -> impl View + use<> {
    div().child(text(content.to_string()).test_id(id))
}

/// Two paragraphs inside one scope.
fn two_paragraphs() -> App {
    App::new(
        div()
            .class(class("select-text flex flex-col"))
            .child(paragraph("one", "Hello brave world"))
            .child(paragraph("two", "Second line here")),
    )
}

#[test]
fn drag_selects_in_both_directions_within_one_text() {
    let mut app = two_paragraphs();
    let (start, end) = app.around("one", "brave");
    app.drag(start, end);
    assert_eq!(app.selected(), "brave");
    app.drag(end, start);
    assert_eq!(app.selected(), "brave");
}

#[test]
fn drag_selects_across_elements_in_both_directions() {
    let mut app = two_paragraphs();
    let (start, _) = app.around("one", "world");
    let (_, end) = app.around("two", "Second");
    app.drag(start, end);
    assert_eq!(app.selected(), "world\nSecond");
    app.drag(end, start);
    assert_eq!(app.selected(), "world\nSecond");
}

#[test]
fn text_without_select_text_is_not_selectable() {
    let mut app = App::new(div().child(paragraph("one", "Hello world")));
    let (start, end) = app.around("one", "Hello");
    app.drag(start, end);
    assert_eq!(app.tree.selected_text(), None);
    app.clicks(start, 2);
    assert_eq!(app.tree.selected_text(), None);
    assert!(!app.shortcut("c"));
    assert!(!app.shortcut("a"));
    app.move_to(start);
    app.frame(FRAME);
    assert_eq!(app.output.cursor, Cursor::Default);
}

#[test]
fn click_without_movement_selects_nothing() {
    let mut app = two_paragraphs();
    let (start, _) = app.around("one", "brave");
    app.press(start);
    app.move_to(Point::new(start.x + 2.0, start.y));
    app.release(Point::new(start.x + 2.0, start.y));
    assert_eq!(app.tree.selected_text(), None);
}

#[test]
fn click_in_selectable_text_and_elsewhere_clears_the_selection() {
    let mut app = App::new(
        div()
            .class(class("flex flex-col"))
            .child(
                div()
                    .class(class("select-text"))
                    .child(paragraph("one", "Hello world")),
            )
            .child(paragraph("out", "Outside")),
    );
    let (start, end) = app.around("one", "Hello");
    for target in ["one", "out"] {
        app.drag(start, end);
        assert_eq!(app.selected(), "Hello");
        let point = app.at(target, 3);
        app.now += Duration::from_secs(2);
        app.click(point);
        assert_eq!(app.tree.selected_text(), None, "{target}");
        assert!(app.highlights().is_empty());
    }
}

#[test]
fn double_click_selects_a_word_and_extends_by_word() {
    let mut app = two_paragraphs();
    let (start, end) = app.around("one", "brave");
    let middle = Point::new((start.x + end.x) / 2.0, start.y);
    app.clicks(middle, 2);
    assert_eq!(app.selected(), "brave");

    let inside_world = app.at("one", "Hello brave wo".len());
    app.now += Duration::from_secs(2);
    app.click(middle);
    app.press(middle);
    app.move_to(inside_world);
    assert_eq!(app.selected(), "brave world");
    let inside_hello = app.at("one", 2);
    app.move_to(inside_hello);
    assert_eq!(app.selected(), "Hello brave");
    app.release(inside_hello);
    assert_eq!(app.selected(), "Hello brave");
}

#[test]
fn triple_click_selects_a_paragraph_and_extends_by_paragraph() {
    let mut app = two_paragraphs();
    let point = app.at("one", 8);
    app.clicks(point, 3);
    assert_eq!(app.selected(), "Hello brave world");

    app.now += Duration::from_secs(2);
    app.click(point);
    app.click(point);
    app.press(point);
    let second = app.at("two", 3);
    app.move_to(second);
    app.release(second);
    assert_eq!(app.selected(), "Hello brave world\nSecond line here");
}

#[test]
fn triple_click_in_preserved_text_selects_one_line() {
    let mut app = App::new(
        div()
            .class(class("select-text whitespace-pre"))
            .child(text("first line\nsecond line\nthird").test_id("code")),
    );
    let point = app.at("code", "first line\nsec".len());
    app.clicks(point, 3);
    assert_eq!(app.selected(), "second line");
}

#[test]
fn shift_click_extends_from_the_anchor() {
    let mut app = two_paragraphs();
    let (start, end) = app.around("one", "brave");
    app.drag(start, end);
    let target = app.at("two", "Second".len());
    app.now += Duration::from_secs(2);
    app.pointer(PointerPhase::Down, target, SHIFT);
    app.pointer(PointerPhase::Up, target, SHIFT);
    app.settle();
    assert_eq!(app.selected(), "brave world\nSecond");
    let before = app.at("one", 0);
    app.pointer(PointerPhase::Down, before, SHIFT);
    app.pointer(PointerPhase::Up, before, SHIFT);
    assert_eq!(app.selected(), "Hello ");
}

#[test]
fn shift_click_extends_from_a_plain_click() {
    let mut app = two_paragraphs();
    let (start, end) = app.around("one", "brave");
    app.click(start);
    app.pointer(PointerPhase::Down, end, SHIFT);
    app.pointer(PointerPhase::Up, end, SHIFT);
    assert_eq!(app.selected(), "brave");
}

/// A chat message: two paragraphs and a code block with blank lines.
fn message() -> App {
    App::sized(
        Size::new(220.0, 600.0),
        div()
            .class(class("select-text flex flex-col gap-2"))
            .test_id("message")
            .child(
                rich_text()
                    .test_id("first")
                    .child(text("A first paragraph with a "))
                    .child(
                        div()
                            .role(AccessRole::Link)
                            .test_id("link")
                            .child(text("link")),
                    )
                    .child(text(" that wraps onto several lines.")),
            )
            .child(paragraph("second", "Second paragraph."))
            .child(
                div()
                    .class(class("whitespace-pre"))
                    .child(text("fn main() {\n\n    run();\n}").test_id("code")),
            ),
    )
}

#[test]
fn copy_separates_blocks_and_keeps_code_verbatim() {
    let mut app = message();
    let id = app.id("first");
    assert!(app.shape(id).lines().len() > 1, "the paragraph must wrap");
    let start = app.at("first", 0);
    let end = app.at("code", "fn main() {\n\n    run();\n}".len());
    app.drag(start, end);
    assert!(app.shortcut("c"));
    let expected = "A first paragraph with a link that wraps onto several lines.\n\
                    Second paragraph.\n\
                    fn main() {\n\n    run();\n}";
    assert_eq!(app.tree.clipboard().read().as_deref(), Some(expected));
}

#[test]
fn every_wrapped_line_is_highlighted_behind_the_glyphs() {
    let mut app = message();
    let start = app.at("first", 0);
    let length = app.content(app.id("first")).len();
    let end = app.at("first", length);
    app.drag(start, end);
    let id = app.id("first");
    let lines = app.shape(id).lines().len();
    let highlights = app.highlights();
    let mut tops: Vec<i32> = highlights
        .iter()
        .map(|quad| quad.rect.top().round() as i32)
        .collect();
    tops.dedup();
    assert_eq!(tops.len(), lines);

    let mut items = Vec::new();
    for layer in app.output.scene.layers() {
        flatten(&layer.items, &mut items);
    }
    let last_highlight = items
        .iter()
        .rposition(|item| matches!(item, SceneItem::Quad(quad) if is_highlight(quad)))
        .expect("highlight");
    let first_glyphs = items
        .iter()
        .position(|item| matches!(item, SceneItem::GlyphRun(_)))
        .expect("glyphs");
    assert!(last_highlight < first_glyphs);
}

#[test]
fn highlight_covers_exactly_the_selected_part() {
    let mut app = two_paragraphs();
    let (start, end) = app.around("one", "brave");
    app.drag(start, end);
    let highlights = app.highlights();
    assert_eq!(highlights.len(), 1);
    let rect = highlights[0].rect;
    assert!((rect.left() - start.x).abs() < 0.6, "{rect:?} {start:?}");
    assert!((rect.right() - end.x).abs() < 0.6, "{rect:?} {end:?}");
    assert!(app.escape());
    assert!(app.highlights().is_empty());
}

#[test]
fn highlight_uses_the_foreground_color_like_text_fields() {
    let mut app = App::new(
        div()
            .class(class("select-text text-[#ff0000]"))
            .child(text("Hello").test_id("one")),
    );
    let (start, end) = app.around("one", "Hello");
    app.drag(start, end);
    let Brush::Solid(color) = app.highlights()[0].fill else {
        panic!("solid highlight");
    };
    assert!(color.r > 0.99 && color.g < 0.01 && (color.a - 0.3).abs() < 0.001);
}

#[test]
fn selection_works_in_transformed_text() {
    let mut app = App::new(
        div()
            .class(class("select-text w-[200px] scale-150"))
            .child(text("Hello brave world").test_id("one")),
    );
    let id = app.id("one");
    let layout = app.shape(id);
    let caret = |byte| {
        layout
            .caret_rect(byte, Affinity::Downstream)
            .expect("caret")
            .left()
    };
    // The element scales around its center.
    let center = app.bounds("one").center();
    let point = |byte| Point::new(center.x + (caret(byte) - center.x) * 1.5, center.y);
    let (start, end) = (point(6), point(11));
    app.drag(start, end);
    assert_eq!(app.selected(), "brave");
    assert_eq!(app.highlights().len(), 1);
}

#[test]
fn right_to_left_text_is_selected_by_visual_position() {
    let content = "שלום עולם";
    let mut app = App::new(
        div()
            .class(class("select-text"))
            .child(text(content).test_id("one")),
    );
    // The first word sits on the right, so a drag to the left selects forward.
    let (start, end) = app.around("one", "שלום");
    assert!(end.x < start.x, "{start:?} {end:?}");
    app.drag(start, end);
    assert_eq!(app.selected(), "שלום");
    app.drag(end, start);
    assert_eq!(app.selected(), "שלום");
}

#[test]
fn emoji_and_combining_characters_stay_whole() {
    let content = "a👩‍👩‍👧e\u{301}z";
    let mut app = App::new(
        div()
            .class(class("select-text"))
            .child(text(content).test_id("one")),
    );
    let bounds = app.bounds("one");
    let origin = Point::new(bounds.left(), bounds.top() + bounds.size.height / 2.0);
    let allowed = ["", "a", "a👩‍👩‍👧", "a👩‍👩‍👧e\u{301}", content];
    app.press(origin);
    let mut seen = Vec::new();
    let mut x = 4.0;
    while x < bounds.size.width + 8.0 {
        app.move_to(Point::new(origin.x + x, origin.y));
        let selected = app.selected();
        assert!(allowed.contains(&selected.as_str()), "{selected:?}");
        if seen.last() != Some(&selected) {
            seen.push(selected);
        }
        x += 0.5;
    }
    assert_eq!(seen.last().map(String::as_str), Some(content));
    assert!(seen.iter().any(|part| part == allowed[3]), "{seen:?}");
}

#[test]
fn select_none_and_controls_are_left_out() {
    let mut app = App::new(
        div()
            .class(class("select-text flex flex-col"))
            .child(paragraph("one", "First"))
            .child(
                div()
                    .class(class("select-none"))
                    .child(text("12:30").test_id("time")),
            )
            .child(
                div()
                    .role(AccessRole::Button)
                    .child(text("Copy").test_id("button")),
            )
            .child(
                div()
                    .role(AccessRole::Button)
                    .class(class("select-text"))
                    .child(text("Chip").test_id("chip")),
            )
            .child(paragraph("two", "Last")),
    );
    let (start, end) = (app.at("one", 0), app.at("two", 4));
    app.drag(start, end);
    assert_eq!(app.selected(), "First\nChip\nLast");
    assert_eq!(app.highlights().len(), 3);

    // Pressing them keeps the selection and starts none.
    for id in ["time", "button"] {
        let (from, to) = (app.at(id, 0), app.at(id, 4));
        app.drag(from, to);
        assert_eq!(app.selected(), "First\nChip\nLast", "{id}");
    }
}

#[test]
fn select_none_run_inside_a_paragraph_is_left_out() {
    let mut app = App::new(
        div().class(class("select-text")).child(
            rich_text()
                .test_id("one")
                .child(text("before "))
                .child(div().class(class("select-none")).child(text("[1]")))
                .child(text(" after")),
        ),
    );
    let (start, end) = (app.at("one", 0), app.at("one", 16));
    app.drag(start, end);
    assert_eq!(app.selected(), "before  after");
    assert_eq!(app.highlights().len(), 2);
}

#[test]
fn select_all_selects_the_element_on_click() {
    let mut app = App::new(
        div()
            .class(class("select-text flex flex-col"))
            .child(paragraph("one", "Your code:"))
            .child(
                div()
                    .class(class("select-all"))
                    .child(text("ABC-123").test_id("code")),
            )
            .child(paragraph("two", "Use it soon")),
    );
    let point = app.at("code", 3);
    app.click(point);
    assert_eq!(app.selected(), "ABC-123");
    // Dragging out of it extends, dragging into it takes it whole.
    let end = app.at("two", 3);
    app.drag(point, end);
    assert_eq!(app.selected(), "ABC-123\nUse");
    let start = app.at("one", 5);
    app.drag(start, point);
    assert_eq!(app.selected(), "code:\nABC-123");
}

#[test]
fn scopes_are_separate_and_only_one_selection_exists() {
    let mut app = App::new(
        div()
            .class(class("flex flex-col"))
            .child(
                div()
                    .class(class("select-text"))
                    .child(paragraph("one", "First scope")),
            )
            .child(
                div()
                    .class(class("select-text"))
                    .child(paragraph("two", "Second scope")),
            ),
    );
    let (start, end) = (app.at("one", 6), app.at("two", 6));
    app.drag(start, end);
    // The other scope lies below, so the nearest text decides by position.
    let selected = app.selected();
    assert!(!selected.is_empty() && "scope".starts_with(&selected));
    let last = app.at("two", 12);
    app.drag(end, last);
    assert_eq!(app.selected(), " scope");
    assert_eq!(app.highlights().len(), 1);
}

#[test]
fn shortcuts_copy_select_all_and_clear() {
    let mut app = two_paragraphs();
    assert!(!app.shortcut("a"), "nothing points at a scope yet");
    assert!(!app.escape());
    let (start, end) = app.around("one", "brave");
    app.drag(start, end);
    assert!(app.shortcut("c"));
    assert_eq!(app.tree.clipboard().read().as_deref(), Some("brave"));
    assert!(app.shortcut("a"));
    assert_eq!(app.selected(), "Hello brave world\nSecond line here");
    assert!(app.escape());
    assert_eq!(app.tree.selected_text(), None);
    assert!(!app.escape(), "Escape is free again");
}

#[test]
fn select_all_uses_the_scope_of_the_focused_element() {
    let mut app = App::new(
        div()
            .class(class("flex flex-col"))
            .child(
                div()
                    .class(class("select-text"))
                    .child(paragraph("one", "Other scope")),
            )
            .child(
                div()
                    .class(class("select-text flex flex-col"))
                    .child(paragraph("two", "Focused scope"))
                    .child(
                        div()
                            .role(AccessRole::Button)
                            .attr("tabindex", "0")
                            .test_id("button")
                            .child(text("Go")),
                    ),
            ),
    );
    let point = app.bounds("button").center();
    app.click(point);
    assert_eq!(app.tree.focus().focused(), Some(app.id("button")));
    assert!(app.shortcut("a"));
    assert_eq!(app.selected(), "Focused scope");
}

fn link_message(clicks: Rc<Cell<usize>>) -> App {
    App::new(
        div().class(class("select-text")).child(
            rich_text()
                .test_id("one")
                .child(text("See the "))
                .child(
                    div()
                        .role(AccessRole::Link)
                        .on(Event::Click, move |_| clicks.set(clicks.get() + 1))
                        .child(text("documentation")),
                )
                .child(text(" first")),
        ),
    )
}

#[test]
fn link_activates_on_click_but_not_after_a_drag() {
    let clicks = Rc::new(Cell::new(0));
    let mut app = link_message(Rc::clone(&clicks));
    let (start, end) = app.around("one", "documentation");
    let inside = Point::new(start.x + 10.0, start.y);
    app.click(inside);
    assert_eq!(clicks.get(), 1);
    // A jitter below the threshold is still a click.
    app.now += Duration::from_secs(2);
    app.press(inside);
    app.move_to(Point::new(inside.x + 2.0, inside.y));
    app.release(Point::new(inside.x + 2.0, inside.y));
    assert_eq!(clicks.get(), 2);
    assert_eq!(app.tree.selected_text(), None);

    app.drag(start, Point::new(end.x - 1.0, end.y));
    assert_eq!(clicks.get(), 2, "a drag must not activate the link");
    assert_eq!(app.selected(), "documentation");
}

#[test]
fn pointer_capture_and_prevented_presses_win() {
    for capture in [true, false] {
        let mut app = App::new(
            div().class(class("select-text")).child(
                div()
                    .on(Event::Press, move |cx| {
                        if capture {
                            cx.capture_pointer();
                        } else {
                            cx.prevent_default();
                        }
                    })
                    .child(text("Hello brave world").test_id("one")),
            ),
        );
        let (start, end) = app.around("one", "brave");
        app.drag(start, end);
        assert_eq!(app.tree.selected_text(), None, "capture: {capture}");
    }
}

#[test]
fn buttonless_move_after_focus_loss_ends_selection_drag() {
    let mut app = App::new(
        div()
            .class(class("select-text"))
            .child(text("Hello brave world").test_id("one")),
    );
    let (start, end) = app.around("one", "brave");
    app.press(start);
    app.move_to(end);
    assert_eq!(app.selected(), "brave");
    app.tree
        .handle_event_at(InputEvent::Window(WindowEvent::Focused(false)), app.now);
    app.tree
        .handle_event_at(InputEvent::Window(WindowEvent::Focused(true)), app.now);
    let further = app.at("one", "Hello brave world".len());
    app.buttonless_move(further);
    assert_eq!(
        app.selected(),
        "brave",
        "a buttonless mouse move ends the selection drag before extending it"
    );
    app.release(further);
    assert_eq!(app.selected(), "brave");
}

#[test]
fn selection_survives_text_appended_to_the_same_node() {
    let content = signal(String::from("Streaming answer"));
    let mut app = App::new(
        div()
            .class(class("select-text"))
            .child(div().child(text(content).test_id("one"))),
    );
    let (start, end) = app.around("one", "answer");
    app.press(start);
    app.move_to(end);
    assert_eq!(app.selected(), "answer");
    content.update(|text| text.push_str(" grows while selecting"));
    app.settle();
    assert_eq!(app.selected(), "answer");
    let further = app.at("one", "Streaming answer grows".len());
    app.move_to(further);
    app.release(further);
    assert_eq!(app.selected(), "answer grows");
    content.update(|text| text.push('!'));
    app.settle();
    assert_eq!(app.selected(), "answer grows");
    assert_eq!(app.highlights().len(), 1);
}

#[test]
fn selection_survives_blocks_appended_to_the_container() {
    let items = signal(vec![1, 2]);
    let mut app = App::new(
        div()
            .class(class("select-text flex flex-col"))
            .child(For::new(
                items,
                |item| *item,
                |item| paragraph(&format!("p{item}"), &format!("Paragraph {item}")),
            )),
    );
    let (start, end) = (app.at("p1", 10), app.at("p2", 9));
    app.drag(start, end);
    items.update(|items| items.push(3));
    app.settle();
    assert_eq!(app.selected(), "1\nParagraph");
    items.update(|items| items.insert(0, 0));
    app.settle();
    assert_eq!(app.selected(), "1\nParagraph");
    assert_eq!(app.highlights().len(), 2);
}

#[test]
fn selection_is_clamped_or_cleared_when_its_text_shrinks_or_disappears() {
    let content = signal(String::from("Hello brave world"));
    let items = signal(vec![1, 2, 3]);
    let mut app = App::new(
        div()
            .class(class("select-text flex flex-col"))
            .child(div().child(text(content).test_id("one")))
            .child(For::new(
                items,
                |item| *item,
                |item| paragraph(&format!("p{item}"), &format!("Paragraph {item}")),
            )),
    );
    let (start, end) = app.around("one", "brave world");
    app.drag(start, end);
    content.set(String::from("Hello bra"));
    app.settle();
    assert_eq!(app.selected(), "bra");
    content.set(String::from("é"));
    app.settle();
    assert_eq!(app.tree.selected_text(), None);

    let (start, end) = (app.at("p1", 0), app.at("p3", 9));
    app.drag(start, end);
    items.set(vec![1, 3]);
    app.settle();
    assert_eq!(app.selected(), "Paragraph 1\nParagraph");

    app.press(start);
    app.move_to(end);
    items.set(vec![1]);
    app.settle();
    app.move_to(start);
    app.release(start);
    assert_eq!(app.tree.selected_text(), None);
    assert!(app.highlights().is_empty());
}

#[test]
fn text_field_and_static_text_share_one_selection() {
    let mut app = App::new(
        div()
            .class(class("flex flex-col"))
            .child(
                div()
                    .class(class("select-text"))
                    .child(paragraph("one", "Hello brave world")),
            )
            .child(TextInput(
                TextInputProps::builder()
                    .default_value("field value")
                    .label("Field")
                    .test_id("field")
                    .build(),
            )),
    );
    let (start, end) = app.around("one", "brave");
    app.drag(start, end);
    let field = app.bounds("field").center();
    app.click(field);
    assert_eq!(app.selected(), "brave", "focusing alone keeps it");
    assert!(app.shortcut("c"));
    assert_eq!(app.tree.clipboard().read().as_deref(), Some("brave"));

    app.shortcut("a");
    assert_eq!(
        app.tree.selected_text(),
        None,
        "the field owns the selection"
    );
    app.shortcut("c");
    assert_eq!(app.tree.clipboard().read().as_deref(), Some("field value"));

    app.drag(start, end);
    assert_eq!(app.selected(), "brave");
    assert_eq!(app.highlights().len(), 1, "the field selection collapsed");
}

#[test]
fn cursor_shows_text_over_selectable_text_only() {
    let mut app = App::new(
        div()
            .class(class("select-text flex flex-col"))
            .child(paragraph("one", "Plain"))
            .child(
                div()
                    .class(class("cursor-pointer"))
                    .child(text("Pointer").test_id("pointer")),
            )
            .child(
                div()
                    .role(AccessRole::Button)
                    .child(text("Button").test_id("button")),
            )
            .child(
                div()
                    .class(class("select-none"))
                    .child(text("None").test_id("none")),
            ),
    );
    for (id, cursor) in [
        ("one", Cursor::Text),
        ("pointer", Cursor::Pointer),
        ("button", Cursor::Default),
        ("none", Cursor::Default),
    ] {
        let point = app.at(id, 2);
        app.move_to(point);
        app.frame(FRAME);
        assert_eq!(app.output.cursor, cursor, "{id}");
    }
}

#[test]
fn handle_publishes_the_text_and_clears_it() {
    let mut app = two_paragraphs();
    let handle = app.tree.handle();
    let published = handle.selected_text();
    app.settle();
    assert_eq!(published.get(), None);
    let (start, end) = app.around("one", "brave");
    app.drag(start, end);
    assert_eq!(published.get().as_deref(), Some("brave"));
    handle.clear_text_selection();
    app.settle();
    assert_eq!(published.get(), None);
    assert_eq!(app.tree.selected_text(), None);
    assert!(app.highlights().is_empty());
}

#[test]
fn idle_tree_paints_nothing_extra_and_a_selection_only_what_changed() {
    let mut app = two_paragraphs();
    assert!(!app.tree.needs_frame());
    let point = app.at("one", 3);
    app.move_to(point);
    app.settle();
    let before = app.tree.handle().painted_node_count();
    app.frame(FRAME);
    assert_eq!(app.tree.handle().painted_node_count(), before);
    assert_eq!(app.output.next_wakeup, None);

    let (start, end) = app.around("one", "brave");
    app.drag(start, end);
    let before = app.tree.handle().painted_node_count();
    app.frame(FRAME);
    assert_eq!(
        app.tree.handle().painted_node_count(),
        before,
        "a resting selection repaints nothing"
    );
}

/// Twenty paragraphs inside a scroll container of 100 px.
fn scroller() -> App {
    App::new(
        div()
            .class(class("select-text h-[100px] w-[300px] overflow-y-scroll"))
            .test_id("scroller")
            .children((0..20).map(|row| paragraph(&format!("row{row}"), &format!("Row {row}")))),
    )
}

#[test]
fn drag_past_the_edge_scrolls_by_time_and_extends() {
    let mut app = scroller();
    let scroller = app.id("scroller");
    let start = app.at("row0", 0);
    app.press(start);
    let below = Point::new(start.x + 200.0, 130.0);
    app.move_to(below);
    app.frame(FRAME);
    assert_eq!(app.tree.scroll_offset(scroller).y, 0.0);
    assert_eq!(app.output.next_wakeup, Some(app.now + FRAME));

    // 120 px/s at the edge plus 12 px/s for each of the 30 px past it.
    app.frame(Duration::from_millis(50));
    let first = app.tree.scroll_offset(scroller).y;
    assert!((first - 24.0).abs() < 0.1, "{first}");
    app.frame(Duration::from_millis(100));
    let second = app.tree.scroll_offset(scroller).y;
    assert!((second - 72.0).abs() < 0.1, "{second}");
    // A stall counts as at most 100 ms.
    app.frame(Duration::from_secs(5));
    assert!((app.tree.scroll_offset(scroller).y - 120.0).abs() < 0.1);

    for _ in 0..200 {
        app.frame(Duration::from_millis(100));
    }
    assert_eq!(app.output.next_wakeup, None, "stops at the end");
    app.release(below);
    let all: Vec<String> = (0..20).map(|row| format!("Row {row}")).collect();
    assert_eq!(app.selected(), all.join("\n"));

    let offset = app.tree.scroll_offset(scroller).y;
    app.frame(Duration::from_millis(100));
    assert_eq!(app.tree.scroll_offset(scroller).y, offset);
}

#[test]
fn drag_past_the_top_scrolls_back() {
    let mut app = App::new(
        div().class(class("pt-[50px]")).child(
            div()
                .class(class("select-text h-[100px] overflow-y-scroll"))
                .test_id("scroller")
                .children(
                    (0..20).map(|row| paragraph(&format!("row{row}"), &format!("Row {row}"))),
                ),
        ),
    );
    let scroller = app.id("scroller");
    app.scroll(Point::new(20.0, 100.0), 10_000.0);
    let bottom = app.tree.scroll_offset(scroller).y;
    assert!(bottom > 0.0);
    let from = app.at("row19", 6);
    app.press(from);
    app.move_to(Point::new(0.0, 10.0));
    for _ in 0..200 {
        app.frame(Duration::from_millis(100));
    }
    assert_eq!(app.tree.scroll_offset(scroller).y, 0.0);
    app.release(Point::new(0.0, 10.0));
    assert!(app.selected().starts_with("Row 0\nRow 1\n"));
    assert!(app.selected().ends_with("Row 19"));
}

#[test]
fn highlight_scrolls_with_the_text_and_hidden_text_is_not_hit() {
    let mut app = scroller();
    let (start, end) = (app.at("row1", 0), app.at("row1", 5));
    app.drag(start, end);
    assert_eq!(app.selected(), "Row 1");
    let before = app.bounds("row1").top();
    app.scroll(start, 10.0);
    assert!((app.bounds("row1").top() - before + 10.0).abs() < 0.6);
    assert_eq!(app.selected(), "Row 1");
    assert_eq!(app.highlights().len(), 1);

    // Below the container only the visible rows count.
    app.press(start);
    app.move_to(Point::new(300.0, 300.0));
    let selected = app.selected();
    assert!(!selected.contains("Row 8"), "{selected}");
}

#[test]
fn empty_lines_of_preserved_text_are_kept() {
    let mut app = App::new(
        div()
            .class(class("select-text flex flex-col whitespace-pre"))
            .test_id("code")
            .children(
                ["let a = 1;", "", "let b = 2;"]
                    .into_iter()
                    .enumerate()
                    .map(|(line, content)| paragraph(&format!("l{line}"), content)),
            ),
    );
    let point = app.at("l0", 0);
    app.click(point);
    assert!(app.shortcut("a"));
    assert_eq!(app.selected(), "let a = 1;\n\nlet b = 2;");
}

/// Keeps the list state that tests change.
struct List {
    app: App,
    items: Signal<Vec<(usize, String)>>,
    asked: Rc<RefCell<Vec<usize>>>,
}

fn items(range: Range<usize>) -> Vec<(usize, String)> {
    range.map(|id| (id, format!("Message {id}"))).collect()
}

/// A list of 100 rows with 20 px each in a 100 px viewport.
fn list(copy_text: bool) -> List {
    let items = signal(items(0..100));
    let asked = Rc::new(RefCell::new(Vec::new()));
    let mut list = VirtualList::new(
        items,
        |item: &(usize, String)| item.0,
        |item: &(usize, String), _index| paragraph(&format!("m{}", item.0), &item.1),
    )
    .row_height_mode(RowHeightMode::Fixed(24.0))
    .overscan(1)
    .class(class("select-text h-[120px] w-[300px]"));
    if copy_text {
        let asked = Rc::clone(&asked);
        list = list.copy_text(move |item| {
            asked.borrow_mut().push(item.0);
            item.1.clone()
        });
    }
    List {
        app: App::new(div().child(list)),
        items,
        asked,
    }
}

fn messages(range: Range<usize>) -> String {
    let lines: Vec<String> = range.map(|id| format!("Message {id}")).collect();
    lines.join("\n")
}

#[test]
fn virtual_list_selection_survives_recycled_rows() {
    let mut list = list(true);
    let app = &mut list.app;
    let (start, end) = (app.at("m1", 4), app.at("m2", 7));
    app.drag(start, end);
    assert_eq!(app.selected(), "age 1\nMessage");
    app.scroll(start, 1200.0);
    assert!(app.find("m1").is_none(), "the rows are recycled");
    assert_eq!(app.selected(), "age 1\nMessage");
    assert!(app.highlights().is_empty());
    assert!(app.shortcut("c"));
    assert_eq!(
        app.tree.clipboard().read().as_deref(),
        Some("age 1\nMessage")
    );
    app.scroll(start, -1200.0);
    assert_eq!(app.selected(), "age 1\nMessage");
    assert_eq!(app.highlights().len(), 2);
}

#[test]
fn virtual_list_copies_unmounted_rows_between_the_ends() {
    let mut list = list(true);
    let app = &mut list.app;
    let start = app.at("m0", 4);
    app.click(start);
    app.scroll(start, 1200.0);
    let last = app.at("m51", 7);
    app.pointer(PointerPhase::Down, last, SHIFT);
    app.pointer(PointerPhase::Up, last, SHIFT);
    app.settle();
    assert_eq!(
        app.selected(),
        format!("age 0\n{}\nMessage", messages(1..51))
    );
    assert!(
        !list.asked.borrow().contains(&51),
        "mounted rows use the tree"
    );
}

#[test]
fn virtual_list_without_copy_text_skips_unmounted_rows() {
    let mut list = list(false);
    let app = &mut list.app;
    let start = app.at("m0", 0);
    app.click(start);
    assert!(app.shortcut("a"));
    let selected = app.selected();
    assert!(selected.starts_with("Message 0\nMessage 1\n"), "{selected}");
    assert!(!selected.contains("Message 50"));
    // A scrolled-away part does not bring down the rest.
    app.scroll(start, 1200.0);
    let selected = app.selected();
    assert!(selected.contains("Message 50"), "{selected}");
    assert!(!selected.contains("Message 1\n"));
}

#[test]
fn virtual_list_selects_all_rows() {
    let mut list = list(true);
    let start = list.app.at("m0", 0);
    list.app.click(start);
    assert!(list.app.shortcut("a"));
    assert_eq!(list.app.selected(), messages(0..100));
    list.app.scroll(start, 100_000.0);
    assert_eq!(list.app.selected(), messages(0..100));
    list.items
        .update(|items| items.push((100, String::from("New"))));
    list.app.settle();
    assert_eq!(list.app.selected(), messages(0..100), "new rows stay out");
}

#[test]
fn virtual_list_selection_follows_rows_by_key() {
    let mut list = list(true);
    let app = &mut list.app;
    let (start, end) = (app.at("m1", 0), app.at("m2", 9));
    app.drag(start, end);
    list.items.update(|items| {
        items.insert(0, (1000, String::from("Earlier")));
    });
    app.settle();
    assert_eq!(app.selected(), "Message 1\nMessage 2");
    app.scroll(start, 1200.0);
    list.items.update(|items| items.retain(|item| item.0 != 2));
    app.settle();
    assert_eq!(app.tree.selected_text(), None, "an end row was removed");
}

#[test]
fn virtual_list_scrolls_while_dragging() {
    let mut list = list(true);
    let app = &mut list.app;
    let start = app.at("m0", 0);
    app.press(start);
    let below = Point::new(200.0, 300.0);
    app.move_to(below);
    for _ in 0..30 {
        app.frame(Duration::from_millis(100));
        app.settle();
    }
    app.release(below);
    let selected = app.selected();
    let rows = selected.lines().count();
    assert!(rows > 60, "{rows}");
    assert_eq!(selected, messages(0..rows));
}

#[test]
fn text_in_an_overlay_is_its_own_scope() {
    let mut app = App::new(
        div()
            .class(class("select-text"))
            .child(paragraph("one", "Page text"))
            .child(
                Portal::new().child(
                    div()
                        .class(class("absolute top-[200px] left-0 w-[300px]"))
                        .child(
                            div()
                                .class(class("select-text"))
                                .child(paragraph("two", "Overlay text")),
                        ),
                ),
            ),
    );
    let (start, end) = app.around("two", "Overlay");
    app.drag(start, end);
    assert_eq!(app.selected(), "Overlay");
    assert_eq!(app.highlights().len(), 1);
    assert!(app.shortcut("a"));
    assert_eq!(app.selected(), "Overlay text");

    let (start, end) = app.around("one", "Page");
    app.drag(start, end);
    assert_eq!(app.selected(), "Page");
    assert_eq!(app.highlights().len(), 1);
}

fn label_with_checkbox(clicks: Rc<Cell<usize>>) -> App {
    App::new(
        div()
            .class(class("flex flex-col"))
            .child(
                div()
                    .class(class("select-text"))
                    .attr("for", "box")
                    .child(text("Toggle me").test_id("label-text")),
            )
            .child(
                div()
                    .role(AccessRole::Checkbox)
                    .attr("id", "box")
                    .test_id("box")
                    .on(Event::Click, move |_| clicks.set(clicks.get() + 1)),
            ),
    )
}

#[test]
fn plain_click_on_selectable_label_activates_its_control() {
    let clicks = Rc::new(Cell::new(0));
    let mut app = label_with_checkbox(Rc::clone(&clicks));
    let (start, _) = app.around("label-text", "Toggle");
    app.click(start);
    assert_eq!(clicks.get(), 1);
    assert_eq!(app.tree.focus().focused(), Some(app.id("box")));
}

#[test]
fn dragging_to_select_text_in_label_does_not_activate_its_control() {
    let clicks = Rc::new(Cell::new(0));
    let mut app = label_with_checkbox(Rc::clone(&clicks));
    let (start, end) = app.around("label-text", "Toggle");
    app.click(start);
    assert_eq!(clicks.get(), 1);
    assert_eq!(app.tree.focus().focused(), Some(app.id("box")));

    app.now += Duration::from_secs(2);
    app.drag(start, end);
    assert_eq!(app.selected(), "Toggle");
    assert_eq!(clicks.get(), 1, "a drag must not activate the control");
    assert_eq!(app.tree.focus().focused(), None);
}
