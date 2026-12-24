//! Harness tests for the TextInput and TextArea primitives with the real
//! parley-backed editor, covering typing, navigation, selection, undo,
//! clipboard, IME sequences (Japanese, Chinese, dead keys, emoji), platform
//! conventions, accessibility, and caret blinking.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use rui::core::events::{
    ImeEvent, InputEvent, Key, KeyEvent, KeyState, Modifiers, MouseButton, NamedKey, PointerEvent,
    PointerPhase,
};
use rui::core::geom::{Point, Rect, Size};
use rui::core::reactive::signal;
use rui::core::tree::NodeId;
use rui::core::view::div;
use rui::primitives::text_area::{TextArea, TextAreaProps};
use rui::primitives::text_input::{TextInput, TextInputProps, TextPlatform};
use rui::test::{HeadlessApp, Query};
use rui::{AccessRole, parse_class, view};

fn app(view: impl rui::core::view::View) -> Option<HeadlessApp> {
    app_at(1.0, view)
}

fn app_at(scale: f32, view: impl rui::core::view::View) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(240.0, 160.0), scale, view) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless test: {error}");
            None
        }
    }
}

fn field() -> impl rui::core::view::View {
    view! {
        <TextInput test_id="field" platform={TextPlatform::Linux} />
    }
}

fn wrapped(view: impl rui::core::view::View) -> impl rui::core::view::View {
    div().child(view)
}

fn ctrl() -> Modifiers {
    Modifiers::new(false, true, false, false)
}

fn cmd() -> Modifiers {
    Modifiers::new(false, false, false, true)
}

fn alt() -> Modifiers {
    Modifiers::new(false, false, true, false)
}

fn shift() -> Modifiers {
    Modifiers::new(true, false, false, false)
}

fn value(app: &mut HeadlessApp) -> String {
    app.query_one(&Query::by_test_id("field"))
        .expect("field exists")
        .value
        .unwrap_or_default()
}

fn element(app: &mut HeadlessApp) -> rui::test::Element {
    app.query_one(&Query::by_test_id("field"))
        .expect("field exists")
}

fn ime(app: &mut HeadlessApp, event: ImeEvent) {
    app.input(InputEvent::Ime(event)).expect("ime dispatch");
}

fn preedit(text: &str, cursor: Option<std::ops::Range<usize>>) -> ImeEvent {
    ImeEvent::Preedit {
        text: text.to_string(),
        cursor,
    }
}

fn key_event(key: Key, mods: Modifiers, composing: bool) -> InputEvent {
    InputEvent::Key(KeyEvent {
        key: key.clone(),
        physical_key: key,
        key_without_modifiers: Key::Unidentified,
        state: KeyState::Pressed,
        modifiers: mods,
        text: None,
        repeat: false,
        is_composing: composing,
    })
}

fn middle_click(app: &mut HeadlessApp, point: Point) {
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        let event = PointerEvent {
            pointer_id: rui::core::events::PointerId(0),
            phase,
            position: point,
            delta: Point::ZERO,
            button: Some(MouseButton::Middle),
            buttons: rui::core::events::MouseButtons::default(),
            modifiers: Modifiers::NONE,
            kind: rui::core::events::PointerKind::Mouse,
        };
        app.input(InputEvent::Pointer(event)).expect("pointer");
    }
}

#[test]
fn typing_updates_value_and_fires_on_change() {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&changes);
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            on_change={move |text: String| log.borrow_mut().push(text)}
        />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.key("home").unwrap();
    app.type_text("hello").unwrap();
    assert_eq!(value(&mut app), "hello");
    assert_eq!(changes.borrow().last().map(String::as_str), Some("hello"));
    assert_eq!(
        changes.borrow().len(),
        5,
        "one change notification per character"
    );
    let element = element(&mut app);
    assert_eq!(element.role, AccessRole::TextInput);
    assert!(element.focused);
}

#[test]
fn keyboard_navigation_moves_the_caret() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello world").unwrap();
    // Home moves to the line start; typing there inserts at offset 0.
    app.key("home").unwrap();
    app.type_text("X").unwrap();
    assert_eq!(value(&mut app), "Xhello world");
    // End moves back to the line end.
    app.key("end").unwrap();
    app.type_text("Y").unwrap();
    assert_eq!(value(&mut app), "Xhello worldY");
    // Control+Left moves word-wise on Linux/Windows.
    app.key_with("arrowleft", ctrl()).unwrap();
    app.type_text("Z").unwrap();
    assert_eq!(value(&mut app), "Xhello ZworldY");
}

#[test]
fn mac_platform_uses_option_and_command_conventions() {
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            platform={TextPlatform::MacOs}
        />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello world").unwrap();
    // Option+Left moves word-wise on macOS.
    app.key_with("arrowleft", alt()).unwrap();
    app.type_text("X").unwrap();
    assert_eq!(value(&mut app), "hello Xworld");
    // Command+Left moves to the line start.
    app.key_with("arrowleft", cmd()).unwrap();
    app.type_text("Y").unwrap();
    assert_eq!(value(&mut app), "Yhello Xworld");
    // Control+Left does NOT move word-wise on macOS (it is a character move).
    app.key_with("arrowleft", ctrl()).unwrap();
    app.type_text("Z").unwrap();
    assert_eq!(value(&mut app), "ZYhello Xworld");
}

#[test]
fn shift_extends_the_selection() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello world").unwrap();
    app.key("home").unwrap();
    app.key_with("arrowright", shift()).unwrap();
    app.key_with("arrowright", shift()).unwrap();
    let selection = element(&mut app).text_selection.expect("selection");
    assert_eq!(selection, (0, 2));
    app.type_text("X").unwrap();
    assert_eq!(value(&mut app), "Xllo world");
}

#[test]
fn double_click_selects_a_word() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello world").unwrap();
    let bounds = element(&mut app).bounds;
    let point = Point::new(bounds.origin.x + 40.0, bounds.origin.y + 5.0);
    app.click(point).unwrap();
    app.click(point).unwrap();
    let selection = element(&mut app).text_selection.expect("word selected");
    assert!(selection.1 > selection.0, "double click selects a range");
    app.type_text("X").unwrap();
    let value = value(&mut app);
    assert!(value.contains('X'), "typed text replaces the word: {value}");
    assert_ne!(value, "hello world");
}

#[test]
fn triple_click_selects_the_line() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello world").unwrap();
    let bounds = element(&mut app).bounds;
    let point = Point::new(bounds.origin.x + 40.0, bounds.origin.y + 5.0);
    app.click(point).unwrap();
    app.click(point).unwrap();
    app.click(point).unwrap();
    let selection = element(&mut app).text_selection.expect("line selected");
    assert_eq!(selection, (0, "hello world".len()));
}

#[test]
fn dragging_selects_a_range() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello world").unwrap();
    let bounds = element(&mut app).bounds;
    let from = Point::new(bounds.origin.x + 2.0, bounds.origin.y + 5.0);
    let to = Point::new(bounds.origin.x + 60.0, bounds.origin.y + 5.0);
    app.drag(from, to).unwrap();
    let selection = element(&mut app).text_selection.expect("drag selection");
    assert!(
        selection.1 > selection.0,
        "drag selects a range: {selection:?}"
    );
}

#[test]
fn buttonless_move_after_focus_loss_ends_field_selection_drag() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello world").unwrap();
    let bounds = element(&mut app).bounds;
    let from = Point::new(bounds.origin.x + 2.0, bounds.origin.y + 5.0);
    let to = Point::new(bounds.origin.x + 60.0, bounds.origin.y + 5.0);
    pointer(&mut app, PointerPhase::Down, from);
    pointer(&mut app, PointerPhase::Move, to);
    let selection = element(&mut app).text_selection.expect("drag selection");
    assert!(selection.1 > selection.0);
    assert_eq!(
        app.tree().pointer_capture(),
        Some(element(&mut app).node_id())
    );

    app.input(InputEvent::Window(rui::core::events::WindowEvent::Focused(
        false,
    )))
    .unwrap();
    app.input(InputEvent::Window(rui::core::events::WindowEvent::Focused(
        true,
    )))
    .unwrap();
    let further = Point::new(bounds.origin.x + 200.0, bounds.origin.y + 5.0);
    let stale = PointerEvent {
        pointer_id: rui::core::events::PointerId(0),
        phase: PointerPhase::Move,
        position: further,
        delta: Point::ZERO,
        button: Some(MouseButton::Left),
        buttons: rui::core::events::MouseButtons::default(),
        modifiers: Modifiers::NONE,
        kind: rui::core::events::PointerKind::Mouse,
    };
    app.input(InputEvent::Pointer(stale)).unwrap();
    assert_eq!(
        app.tree().pointer_capture(),
        None,
        "the buttonless move releases pointer capture"
    );
    assert_eq!(
        element(&mut app).text_selection,
        Some(selection),
        "the buttonless move must not extend the field selection"
    );
    pointer(&mut app, PointerPhase::Up, further);
    assert_eq!(element(&mut app).text_selection, Some(selection));
}

#[test]
fn undo_redo_groups_typing() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello").unwrap();
    app.key_with("z", ctrl()).unwrap();
    assert_eq!(value(&mut app), "", "one undo removes the typing group");
    app.key_with("z", Modifiers::new(true, true, false, false))
        .unwrap();
    assert_eq!(value(&mut app), "hello");
}

#[test]
fn cut_copy_paste_through_the_clipboard() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello").unwrap();
    app.key_with("a", ctrl()).unwrap();
    app.key_with("x", ctrl()).unwrap();
    assert_eq!(value(&mut app), "", "cut removes the selection");
    app.key_with("v", ctrl()).unwrap();
    assert_eq!(
        value(&mut app),
        "hello",
        "paste restores the clipboard text"
    );
}

#[test]
fn primary_selection_pastes_on_middle_click() {
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            platform={TextPlatform::Linux}
        />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello").unwrap();
    app.key_with("a", ctrl()).unwrap();
    // Selection was published to the primary selection; deselect, then paste.
    app.key("home").unwrap();
    let bounds = element(&mut app).bounds;
    middle_click(
        &mut app,
        Point::new(bounds.origin.x + 2.0, bounds.origin.y + 5.0),
    );
    assert_eq!(value(&mut app), "hellohello");
}

#[test]
fn ime_japanese_sequence_commits_without_preedit_undo() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.key("home").unwrap();
    ime(&mut app, preedit("に", Some(3..3)));
    assert_eq!(value(&mut app), "", "preedit is not committed text");
    ime(&mut app, preedit("にほん", Some(9..9)));
    assert_eq!(value(&mut app), "");
    ime(&mut app, ImeEvent::Commit(String::from("日本")));
    assert_eq!(value(&mut app), "日本");
    // The commit is a single undo group; the preedit left no entries.
    app.key_with("z", ctrl()).unwrap();
    assert_eq!(value(&mut app), "");
}

#[test]
fn ime_chinese_pinyin_sequence() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    ime(&mut app, preedit("n", Some(1..1)));
    ime(&mut app, preedit("ni", Some(2..2)));
    ime(&mut app, preedit("nihao", Some(5..5)));
    ime(&mut app, ImeEvent::Commit(String::from("你好")));
    assert_eq!(value(&mut app), "你好");
}

#[test]
fn ime_cancel_clears_the_composition() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("ab").unwrap();
    ime(&mut app, preedit("に", Some(3..3)));
    ime(&mut app, preedit("", None));
    assert_eq!(value(&mut app), "ab");
    app.type_text("c").unwrap();
    assert_eq!(value(&mut app), "abc");
}

#[test]
fn dead_key_sequence_produces_a_composed_character() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    // Simulated dead key: the accent shows as preedit, the commit produces
    // "e" + combining acute accent (one grapheme cluster).
    ime(&mut app, preedit("^", Some(1..1)));
    assert_eq!(value(&mut app), "");
    ime(&mut app, ImeEvent::Commit(String::from("e\u{301}")));
    assert_eq!(value(&mut app), "e\u{301}");
    // Backspace removes the whole grapheme cluster.
    app.key("backspace").unwrap();
    assert_eq!(value(&mut app), "");
}

#[test]
fn emoji_commit_and_cluster_deletion() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    ime(&mut app, ImeEvent::Commit(String::from("👍🏽")));
    assert_eq!(value(&mut app), "👍🏽");
    app.key("backspace").unwrap();
    assert_eq!(
        value(&mut app),
        "",
        "backspace removes the whole emoji cluster"
    );
}

#[test]
fn shortcuts_do_not_fire_during_composition() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("ab").unwrap();
    ime(&mut app, preedit("に", Some(3..3)));
    // Ctrl+Z flagged as composing must not undo.
    app.input(key_event(Key::Character(String::from("z")), ctrl(), true))
        .unwrap();
    assert_eq!(value(&mut app), "ab");
    ime(&mut app, ImeEvent::Commit(String::from("日本")));
    assert_eq!(value(&mut app), "ab日本");
    // After the composition ended, undo works again and removes the commit.
    app.key_with("z", ctrl()).unwrap();
    assert_eq!(value(&mut app), "ab");
}

#[test]
fn delete_surrounding_during_preedit_creates_no_undo_entry() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("ab").unwrap();
    // Caret at the preedit start: DeleteSurrounding removes the committed "b".
    ime(&mut app, preedit("に", Some(0..0)));
    ime(
        &mut app,
        ImeEvent::DeleteSurrounding {
            before: 1,
            after: 0,
        },
    );
    ime(&mut app, preedit("", None));
    assert_eq!(value(&mut app), "a", "surrounding text was deleted");
    app.key_with("z", ctrl()).unwrap();
    assert_eq!(value(&mut app), "", "only the typing group is undone");
}

#[test]
fn max_length_limits_the_text() {
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            max_length={5}
            platform={TextPlatform::Linux}
        />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("abcdef").unwrap();
    assert_eq!(value(&mut app), "abcde");
}

#[test]
fn readonly_blocks_edits_but_allows_selection() {
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            readonly={true}
            default_value="fix"
            platform={TextPlatform::Linux}
        />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("x").unwrap();
    assert_eq!(value(&mut app), "fix");
    app.key_with("a", ctrl()).unwrap();
    let selection = element(&mut app).text_selection.expect("selection allowed");
    assert_eq!(selection, (0, 3));
    app.key_with("z", ctrl()).unwrap();
    assert_eq!(value(&mut app), "fix");
}

#[test]
fn disabled_field_is_not_focusable() {
    let Some(mut app) = app(wrapped(
        view! { <TextInput test_id="field" disabled={true} /> },
    )) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    let element = element(&mut app);
    assert!(!element.focused, "disabled fields do not take focus");
    assert!(element.disabled);
    app.type_text("x").unwrap();
    assert_eq!(value(&mut app), "");
}

#[test]
fn controlled_value_follows_the_signal() {
    let bound = signal(String::from("first"));
    let on_change_target = bound;
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            value={bound}
            on_change={move |text: String| on_change_target.set(text)}
        />
    })) else {
        return;
    };
    assert_eq!(value(&mut app), "first");
    bound.set(String::from("second"));
    app.advance_time(Duration::ZERO).unwrap();
    assert_eq!(value(&mut app), "second");
    app.click(Query::by_test_id("field")).unwrap();
    app.key("end").unwrap();
    app.type_text("!").unwrap();
    assert_eq!(bound.get(), "second!", "user edits reach the bound signal");
    assert_eq!(value(&mut app), "second!");
}

#[test]
fn enter_submits_a_single_line_field() {
    let submissions = Rc::new(RefCell::new(0_u32));
    let count = Rc::clone(&submissions);
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            on_submit={move || *count.borrow_mut() += 1}
        />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello").unwrap();
    app.key("enter").unwrap();
    assert_eq!(*submissions.borrow(), 1);
    assert_eq!(value(&mut app), "hello", "enter does not insert a newline");
}

#[test]
fn text_area_inserts_newlines_and_grows() {
    let Some(mut app) = app(wrapped(view! { <TextArea test_id="field" /> })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    let height_before = element(&mut app).bounds.size.height;
    app.type_text("one").unwrap();
    app.key("enter").unwrap();
    app.type_text("two").unwrap();
    app.key("enter").unwrap();
    app.type_text("three").unwrap();
    assert_eq!(value(&mut app), "one\ntwo\nthree");
    let element = element(&mut app);
    assert_eq!(element.role, AccessRole::MultilineTextInput);
    assert!(
        element.bounds.size.height > height_before,
        "auto height grows with content: {} vs {height_before}",
        element.bounds.size.height
    );
    // Up/Down move between visual lines, keeping the horizontal goal.
    app.key("up").unwrap();
    app.key("up").unwrap();
    app.type_text("X").unwrap();
    assert_eq!(value(&mut app), "oneX\ntwo\nthree");
}

#[test]
fn single_line_field_strips_newlines_from_paste() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    ime(&mut app, ImeEvent::Commit(String::from("a\nb")));
    assert_eq!(value(&mut app), "ab");
}

#[test]
fn caret_blinks_only_while_focused() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.key("home").unwrap();
    let base = app.frames();
    app.advance_time(Duration::from_millis(500)).unwrap();
    assert_eq!(app.frames() - base, 1, "one blink frame while focused");
    let base = app.frames();
    app.advance_time(Duration::from_millis(500)).unwrap();
    assert_eq!(app.frames() - base, 1, "blink continues while focused");
    // Blur by clicking outside the field, then no frames are requested.
    app.click(Point::new(230.0, 150.0)).unwrap();
    let base = app.frames();
    app.advance_time(Duration::from_millis(1000)).unwrap();
    assert_eq!(app.frames() - base, 0, "no caret frames without focus");
}

#[test]
fn long_text_scrolls_to_keep_the_caret_visible() {
    let class = parse_class("w-[100px]", &rui::style::Theme::default()).expect("class");
    let Some(mut app) = app(wrapped(
        view! { <TextInput test_id="field" class={class} /> },
    )) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.key("home").unwrap();
    app.type_text("a very long line of text that cannot fit")
        .unwrap();
    let element = element(&mut app);
    let origin = app
        .tree()
        .handle()
        .editor_layout_origin(NodeId(element.id))
        .expect("layout origin published");
    assert!(
        origin.x < element.bounds.origin.x,
        "layout origin {} scrolled left of bounds {}",
        origin.x,
        element.bounds.origin.x
    );
}

#[test]
fn accessibility_exposes_role_value_and_selection() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello").unwrap();
    app.key_with("a", ctrl()).unwrap();
    let element = app
        .query_one(&Query::by_role(AccessRole::TextInput))
        .expect("role query");
    assert_eq!(element.value.as_deref(), Some("hello"));
    assert_eq!(element.text_selection, Some((0, 5)));
    assert!(element.focused);
}

#[test]
fn password_obscures_text_but_keeps_real_value_changes() {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&changes);
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            password={true}
            on_change={move |text: String| log.borrow_mut().push(text)}
        />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("secret").unwrap();
    let element = element(&mut app);
    assert_eq!(element.value, None, "obscured text is not exposed to a11y");
    assert_eq!(element.text_selection, None);
    assert_eq!(
        changes.borrow().last().map(String::as_str),
        Some("secret"),
        "on_change receives the real text"
    );
}

#[test]
fn ime_area_follows_the_caret() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello").unwrap();
    app.key("end").unwrap();
    let bounds = element(&mut app).bounds;
    let end_area = app.ime_area().expect("ime area while focused");
    assert!(
        end_area.size.width <= 2.0,
        "the ime area is a thin caret rect, not the node bounds: {end_area:?}"
    );
    assert!(
        end_area.origin.x >= bounds.origin.x - 1.0 && end_area.origin.y >= bounds.origin.y - 1.0,
        "the caret rect includes the node position: {end_area:?} vs {bounds:?}"
    );
    app.key("home").unwrap();
    let home_area = app.ime_area().expect("ime area after home");
    assert!(
        home_area.origin.x < end_area.origin.x,
        "the ime area follows the caret: home {home_area:?} vs end {end_area:?}"
    );
    // Blur removes the ime area entirely.
    app.click(Point::new(230.0, 150.0)).unwrap();
    assert_eq!(app.ime_area(), None, "no ime area without a focused input");
}

#[test]
fn ime_area_includes_ancestor_transforms() {
    let class = parse_class("translate-x-10", &rui::style::Theme::default()).expect("class");
    let Some(mut app) = app(div().class(class).child(view! {
        <TextInput
            test_id="field"
            platform={TextPlatform::Linux}
        />
    })) else {
        return;
    };
    let bounds = element(&mut app).bounds;
    // The node is translated 40px (spacing base 4px * 10); query bounds are
    // painted, so they already include the translate.
    assert_eq!(
        bounds.origin.x, 40.0,
        "query bounds include the ancestor translate: {bounds:?}"
    );
    // Click its visual position.
    let point = Point::new(bounds.origin.x + 45.0, bounds.origin.y + 5.0);
    app.click(point).unwrap();
    assert!(
        element(&mut app).focused,
        "click hits the transformed field"
    );
    app.type_text("hi").unwrap();
    app.key("end").unwrap();
    let area = app.ime_area().expect("ime area");
    assert!(
        area.origin.x >= 39.0,
        "the ime area includes the 40px ancestor translate: {area:?} vs {bounds:?}"
    );
}

#[test]
fn composing_key_with_text_does_not_edit() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("ab").unwrap();
    let mut event = key_event(Key::Character(String::from("x")), Modifiers::NONE, true);
    if let InputEvent::Key(key) = &mut event {
        key.text = Some(String::from("x"));
    }
    app.input(event).unwrap();
    assert_eq!(value(&mut app), "ab", "composing keys never edit the text");
}

#[test]
fn blur_clears_the_preedit() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("ab").unwrap();
    ime(&mut app, preedit("に", Some(3..3)));
    app.click(Point::new(230.0, 150.0)).unwrap();
    // Refocus and type: if the preedit had survived the blur, the composing
    // guard would swallow the key text.
    app.click(Query::by_test_id("field")).unwrap();
    app.key("end").unwrap();
    app.type_text("x").unwrap();
    assert_eq!(
        value(&mut app),
        "abx",
        "the preedit did not survive the blur"
    );
}

#[test]
fn ime_focus_change_discards_the_old_composition() {
    let root = div()
        .child(view! { <TextInput test_id="a" platform={TextPlatform::Linux} /> })
        .child(view! { <TextInput test_id="b" platform={TextPlatform::Linux} /> });
    let Some(mut app) = app(root) else {
        return;
    };
    let text = |app: &mut HeadlessApp, id: &str| {
        app.query_one(&Query::by_test_id(id))
            .expect("field exists")
            .value
            .unwrap_or_default()
    };

    app.click(Query::by_test_id("a")).unwrap();
    app.type_text("x").unwrap();
    ime(&mut app, preedit("に", Some(3..3)));
    app.click(Query::by_test_id("b")).unwrap();

    // Late events from A's native composition must not reach B.
    ime(&mut app, preedit("ALT", Some(3..3)));
    ime(&mut app, ImeEvent::Commit(String::from("ALT")));
    assert_eq!(text(&mut app, "a"), "x");
    assert_eq!(text(&mut app, "b"), "");

    // The native disable/enable boundary starts a fresh composition in B.
    ime(&mut app, ImeEvent::Disabled);
    ime(&mut app, preedit("n", Some(1..1)));
    ime(&mut app, ImeEvent::Commit(String::from("n")));
    assert_eq!(text(&mut app, "b"), "n");

    app.click(Query::by_test_id("a")).unwrap();
    app.key("end").unwrap();
    app.type_text("y").unwrap();
    assert_eq!(
        text(&mut app, "a"),
        "xy",
        "A retained its old preedit after the focus change"
    );
}

#[test]
fn controlled_value_clamps_selection_without_feedback_loop() {
    let bound = signal(String::from("hello"));
    let changes = Rc::new(RefCell::new(0_u32));
    let count = Rc::clone(&changes);
    let on_change_target = bound;
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            platform={TextPlatform::Linux}
            value={bound}
            on_change={move |text: String| {
            *count.borrow_mut() += 1;
            on_change_target.set(text);
        }}
        />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.key_with("a", ctrl()).unwrap();
    assert_eq!(element(&mut app).text_selection, Some((0, 5)));
    // External change: editor updates, selection clamps, no on_change loop.
    bound.set(String::from("hi"));
    app.advance_time(Duration::ZERO).unwrap();
    assert_eq!(value(&mut app), "hi");
    assert_eq!(
        element(&mut app).text_selection,
        Some((0, 2)),
        "the selection clamps into the new text"
    );
    assert_eq!(
        *changes.borrow(),
        0,
        "an external value change does not fire on_change"
    );
    // User edits still fire exactly once per edit and reach the signal.
    app.key("end").unwrap();
    app.type_text("!").unwrap();
    assert_eq!(*changes.borrow(), 1, "one on_change per edit");
    assert_eq!(bound.get(), "hi!");
}

#[test]
fn undo_separates_typing_after_a_pause() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("ab").unwrap();
    app.advance_time(Duration::from_millis(1000)).unwrap();
    app.type_text("cd").unwrap();
    assert_eq!(value(&mut app), "abcd");
    app.key_with("z", ctrl()).unwrap();
    assert_eq!(
        value(&mut app),
        "ab",
        "typing after a pause is its own undo group"
    );
    app.key_with("z", ctrl()).unwrap();
    assert_eq!(value(&mut app), "");
}

#[test]
fn paste_starts_a_new_undo_group() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("ab").unwrap();
    app.key_with("a", ctrl()).unwrap();
    app.key_with("x", ctrl()).unwrap();
    assert_eq!(value(&mut app), "");
    app.key_with("v", ctrl()).unwrap();
    assert_eq!(value(&mut app), "ab");
    app.key_with("z", ctrl()).unwrap();
    assert_eq!(value(&mut app), "", "the first undo removes only the paste");
    app.key_with("z", ctrl()).unwrap();
    assert_eq!(
        value(&mut app),
        "ab",
        "the second undo restores the cut text"
    );
}

#[test]
fn drag_outside_the_box_extends_the_selection() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello world").unwrap();
    app.key("home").unwrap();
    let bounds = element(&mut app).bounds;
    let from = Point::new(bounds.origin.x + 2.0, bounds.origin.y + 5.0);
    // Far outside the box and the window: pointer capture keeps the drag.
    let to = Point::new(bounds.origin.x + 500.0, bounds.origin.y + 5.0);
    app.drag(from, to).unwrap();
    let selection = element(&mut app).text_selection.expect("drag selection");
    assert_eq!(
        selection,
        (0, "hello world".len()),
        "dragging outside extends the selection to the text end: {selection:?}"
    );
}

#[test]
fn click_count_restarts_after_a_triple_click() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello world").unwrap();
    let bounds = element(&mut app).bounds;
    let point = Point::new(bounds.origin.x + 40.0, bounds.origin.y + 5.0);
    for _ in 0..3 {
        app.click(point).unwrap();
    }
    assert_eq!(
        element(&mut app).text_selection,
        Some((0, "hello world".len())),
        "triple click selects the line"
    );
    app.click(point).unwrap();
    let selection = element(&mut app).text_selection.expect("selection");
    assert_eq!(
        selection.0, selection.1,
        "the click after a triple restart at count 1 and collapses the selection"
    );
}

#[test]
fn slow_clicks_do_not_count_as_multi_clicks() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello world").unwrap();
    let bounds = element(&mut app).bounds;
    let point = Point::new(bounds.origin.x + 40.0, bounds.origin.y + 5.0);
    app.click(point).unwrap();
    app.advance_time(Duration::from_millis(600)).unwrap();
    app.click(point).unwrap();
    let selection = element(&mut app).text_selection.expect("selection");
    assert_eq!(
        selection.0, selection.1,
        "clicks slower than 500ms apart do not select a word"
    );
}

#[test]
fn password_field_never_copies_or_cuts() {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&changes);
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            password={true}
            platform={TextPlatform::Linux}
            on_change={move |text: String| log.borrow_mut().push(text)}
        />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("secret").unwrap();
    app.key_with("a", ctrl()).unwrap();
    app.key_with("c", ctrl()).unwrap();
    let clipboard = app.tree().clipboard();
    assert_eq!(
        clipboard.read(),
        None,
        "copy writes nothing from a password field"
    );
    assert_eq!(
        clipboard.read_primary(),
        None,
        "the primary selection stays empty for password fields"
    );
    app.key_with("x", ctrl()).unwrap();
    assert_eq!(clipboard.read(), None, "cut writes nothing either");
    // The a11y value stays hidden, so observe the text through on_change:
    // typing after the cut attempt must append to the untouched text.
    app.key("end").unwrap();
    app.type_text("x").unwrap();
    assert_eq!(
        changes.borrow().last().map(String::as_str),
        Some("secretx"),
        "cut did not remove text from the password field"
    );
}

#[test]
fn text_area_scrolls_vertically_when_height_is_constrained() {
    let class = parse_class("h-[60px]", &rui::style::Theme::default()).expect("class");
    let Some(mut app) = app(wrapped(
        view! { <TextArea test_id="field" class={class} /> },
    )) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    for line in ["one", "two", "three", "four"] {
        app.type_text(line).unwrap();
        app.key("enter").unwrap();
    }
    let element = element(&mut app);
    let origin = app
        .tree()
        .handle()
        .editor_layout_origin(NodeId(element.id))
        .expect("layout origin published");
    assert!(
        origin.y < element.bounds.origin.y,
        "the content scrolled up to keep the caret visible: origin {origin:?} vs bounds {:?}",
        element.bounds
    );
}

#[test]
fn window_blur_and_focus_restore_keeps_selection_and_caret() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello").unwrap();
    app.key("home").unwrap();
    app.key_with("arrowright", shift()).unwrap();
    app.key_with("arrowright", shift()).unwrap();
    assert_eq!(element(&mut app).text_selection, Some((0, 2)));
    app.input(InputEvent::Window(rui::core::events::WindowEvent::Focused(
        false,
    )))
    .unwrap();
    assert!(!element(&mut app).focused, "window blur drops the focus");
    app.input(InputEvent::Window(rui::core::events::WindowEvent::Focused(
        true,
    )))
    .unwrap();
    let element = element(&mut app);
    assert!(element.focused, "window focus restores the field focus");
    assert_eq!(
        element.text_selection,
        Some((0, 2)),
        "the selection survives the window focus change"
    );
    app.type_text("X").unwrap();
    assert_eq!(
        value(&mut app),
        "Xllo",
        "the caret survived: typing replaces the preserved selection (0..2)"
    );
}

#[test]
fn window_blur_stops_caret_frames_and_refocus_resumes() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.key("home").unwrap();
    assert!(app.next_wakeup().is_some());
    app.input(InputEvent::Window(rui::core::events::WindowEvent::Focused(
        false,
    )))
    .unwrap();
    assert!(!element(&mut app).focused);
    assert_eq!(app.next_wakeup(), None, "inactive window reports no wakeup");
    for _ in 0..4 {
        let base = app.frames();
        app.advance_time(Duration::from_millis(500)).unwrap();
        assert_eq!(
            app.frames() - base,
            0,
            "inactive window must not render caret frames"
        );
    }
    app.input(InputEvent::Window(rui::core::events::WindowEvent::Focused(
        true,
    )))
    .unwrap();
    assert!(element(&mut app).focused, "focus restoration preserved");
    assert!(app.next_wakeup().is_some());
    let base = app.frames();
    app.advance_time(Duration::from_millis(500)).unwrap();
    assert_eq!(app.frames() - base, 1, "blink resumes while active");
}

#[test]
fn unfocused_input_reports_no_next_wakeup() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.key("home").unwrap();
    assert!(
        app.next_wakeup().is_some(),
        "a focused input schedules its caret blink"
    );
    app.click(Point::new(230.0, 150.0)).unwrap();
    assert_eq!(
        app.next_wakeup(),
        None,
        "an unfocused input causes no wakeups"
    );
    let base = app.frames();
    app.advance_time(Duration::from_millis(2000)).unwrap();
    assert_eq!(app.frames() - base, 0, "no frames without a wakeup");
}

fn shift_click(app: &mut HeadlessApp, point: Point) {
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        let event = PointerEvent {
            pointer_id: rui::core::events::PointerId(0),
            phase,
            position: point,
            delta: Point::ZERO,
            button: Some(MouseButton::Left),
            buttons: rui::core::events::MouseButtons::default(),
            modifiers: shift(),
            kind: rui::core::events::PointerKind::Mouse,
        };
        app.input(InputEvent::Pointer(event)).expect("pointer");
    }
}

#[test]
fn shift_click_keeps_the_existing_anchor() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello world").unwrap();
    app.key("home").unwrap();
    for _ in 0..3 {
        app.key_with("arrowright", shift()).unwrap();
    }
    assert_eq!(element(&mut app).text_selection, Some((0, 3)));
    // Shift+click near the text end must extend from the existing anchor (0),
    // not from the focus (3).
    let bounds = element(&mut app).bounds;
    let point = Point::new(bounds.origin.x + 200.0, bounds.origin.y + 5.0);
    shift_click(&mut app, point);
    assert_eq!(
        element(&mut app).text_selection,
        Some((0, "hello world".len())),
        "shift+click extends from the anchor"
    );
    // Dragging while the shift+press is still held continues from the same
    // anchor (press, move, release as one gesture).
    let to = Point::new(bounds.origin.x + 2.0, bounds.origin.y + 5.0);
    for (phase, position) in [
        (PointerPhase::Down, point),
        (PointerPhase::Move, to),
        (PointerPhase::Up, to),
    ] {
        let event = PointerEvent {
            pointer_id: rui::core::events::PointerId(0),
            phase,
            position,
            delta: Point::ZERO,
            button: (phase == PointerPhase::Down).then_some(MouseButton::Left),
            buttons: rui::core::events::MouseButtons {
                left: matches!(phase, PointerPhase::Down | PointerPhase::Move),
                ..rui::core::events::MouseButtons::default()
            },
            modifiers: shift(),
            kind: rui::core::events::PointerKind::Mouse,
        };
        app.input(InputEvent::Pointer(event)).expect("pointer");
    }
    let selection = element(&mut app).text_selection.expect("selection");
    assert_eq!(selection.0, 0, "drag after shift+press keeps the anchor");
    assert!(
        selection.1 < "hello world".len(),
        "the drag moved the focus: {selection:?}"
    );
}

#[test]
fn on_change_fires_only_on_real_changes() {
    let changes = Rc::new(RefCell::new(0_u32));
    let count = Rc::clone(&changes);
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            platform={TextPlatform::Linux}
            on_change={move |_| *count.borrow_mut() += 1}
        />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.key("backspace").unwrap();
    assert_eq!(
        *changes.borrow(),
        0,
        "backspace at the start changes nothing"
    );
    app.key("delete").unwrap();
    assert_eq!(*changes.borrow(), 0, "delete at the end changes nothing");
    app.type_text("a").unwrap();
    assert_eq!(*changes.borrow(), 1);
    app.key("backspace").unwrap();
    assert_eq!(*changes.borrow(), 2, "real deletion fires once");
    app.key("backspace").unwrap();
    assert_eq!(
        *changes.borrow(),
        2,
        "backspace on empty text does not fire"
    );
    app.key_with("z", ctrl()).unwrap();
    assert_eq!(*changes.borrow(), 3, "undo of the deletion fires");
    app.key_with("z", ctrl()).unwrap();
    assert_eq!(*changes.borrow(), 4, "undo of the typing fires");
    app.key_with("z", ctrl()).unwrap();
    assert_eq!(
        *changes.borrow(),
        4,
        "undo with an empty stack does not fire"
    );
    app.key_with("z", Modifiers::new(true, true, false, false))
        .unwrap();
    assert_eq!(*changes.borrow(), 5, "redo with content fires");
    app.key_with("z", Modifiers::new(true, true, false, false))
        .unwrap();
    assert_eq!(*changes.borrow(), 6, "second redo fires");
    app.key_with("z", Modifiers::new(true, true, false, false))
        .unwrap();
    assert_eq!(
        *changes.borrow(),
        6,
        "redo with an empty stack does not fire"
    );
}

#[test]
fn caret_blink_restarts_on_every_edit() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.key("home").unwrap();
    // Move into the invisible half of the blink cycle.
    app.advance_time(Duration::from_millis(600)).unwrap();
    let now = app.now();
    app.type_text("x").unwrap();
    let wakeup = app.next_wakeup().expect("wakeup after typing");
    assert_eq!(
        wakeup - now,
        Duration::from_millis(500),
        "typing restarts the blink phase so the caret is visible: {wakeup:?} vs {now:?}"
    );
}

fn key_event_with_text(key: Key, mods: Modifiers, text: &str) -> InputEvent {
    InputEvent::Key(KeyEvent {
        key: key.clone(),
        physical_key: key,
        key_without_modifiers: Key::Unidentified,
        state: KeyState::Pressed,
        modifiers: mods,
        text: Some(text.to_string()),
        repeat: false,
        is_composing: false,
    })
}

#[test]
fn ctrl_combinations_do_not_insert_their_text() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("ab").unwrap();
    // Ctrl+B carries text on some platforms; it must not insert.
    app.input(key_event_with_text(
        Key::Character(String::from("b")),
        ctrl(),
        "b",
    ))
    .unwrap();
    assert_eq!(value(&mut app), "ab", "ctrl+b must not insert its text");
    // Ctrl+A must select all, not insert "a".
    app.input(key_event_with_text(
        Key::Character(String::from("a")),
        ctrl(),
        "a",
    ))
    .unwrap();
    assert_eq!(value(&mut app), "ab", "ctrl+a must not insert its text");
    assert_eq!(
        element(&mut app).text_selection,
        Some((0, 2)),
        "ctrl+a still selects all"
    );
}

#[test]
fn altgr_writes_characters_without_triggering_shortcuts() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    // AltGr (Ctrl+Alt) produces characters like @ and must not count as Ctrl.
    let altgr = Modifiers::new(false, true, true, false);
    app.input(key_event_with_text(
        Key::Character(String::from("@")),
        altgr,
        "@",
    ))
    .unwrap();
    assert_eq!(value(&mut app), "@", "altgr characters are inserted");
    // Ctrl+Alt+A must not select all: AltGr is not the command modifier.
    app.input(key_event_with_text(
        Key::Character(String::from("a")),
        altgr,
        "",
    ))
    .unwrap();
    assert_eq!(
        element(&mut app).text_selection,
        Some((1, 1)),
        "ctrl+alt must not trigger the ctrl+a shortcut"
    );
}

#[test]
fn option_characters_on_macos_still_insert() {
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            platform={TextPlatform::MacOs}
        />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.input(key_event_with_text(
        Key::Character(String::from("¬")),
        alt(),
        "¬",
    ))
    .unwrap();
    assert_eq!(
        value(&mut app),
        "¬",
        "option characters are inserted on macOS"
    );
}

#[test]
fn control_characters_never_insert_text() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("ab").unwrap();
    app.input(key_event_with_text(
        Key::Named(NamedKey::Tab),
        Modifiers::NONE,
        "\t",
    ))
    .unwrap();
    assert_eq!(value(&mut app), "ab", "tab must not insert a tab character");
    app.click(Query::by_test_id("field")).unwrap();
    app.key("end").unwrap();
    app.input(key_event_with_text(
        Key::Named(NamedKey::Enter),
        Modifiers::NONE,
        "\r",
    ))
    .unwrap();
    assert_eq!(
        value(&mut app),
        "ab",
        "enter must not insert a carriage return"
    );
    app.input(key_event_with_text(
        Key::Named(NamedKey::Escape),
        Modifiers::NONE,
        "\u{1b}",
    ))
    .unwrap();
    assert_eq!(
        value(&mut app),
        "ab",
        "escape must not insert its character"
    );
}

#[test]
fn click_and_drag_inside_scaled_and_translated_parent() {
    // Parent scaled 2x around its center (30,10) and translated by (60,20),
    // so a field-local point p renders at window 2p + (30,10).
    let class = parse_class(
        "w-[60px] h-[20px] scale-200 translate-x-15 translate-y-5",
        &rui::style::Theme::default(),
    )
    .expect("class");
    let Some(mut app) = app(div()
        .class(class)
        .child(view! { <TextInput test_id="field" platform={TextPlatform::Linux} /> }))
    else {
        return;
    };
    // Window (70,30) is field-local (20,10): past the text "hi", so the caret
    // lands at the end. This click only hits the field through the transform.
    app.click(Point::new(70.0, 30.0)).unwrap();
    assert!(
        element(&mut app).focused,
        "click hits through the transform"
    );
    app.type_text("hi").unwrap();
    app.key("end").unwrap();
    assert_eq!(
        element(&mut app).text_selection,
        Some((2, 2)),
        "caret at the text end"
    );
    // Window (32,30) is field-local (1,10): inside the first glyph, caret at 0.
    app.click(Point::new(32.0, 30.0)).unwrap();
    assert_eq!(
        element(&mut app).text_selection,
        Some((0, 0)),
        "click maps through scale and translate to the line start"
    );
    // Drag from local (1,10) to local (20,10) selects the whole text.
    app.drag(Point::new(32.0, 30.0), Point::new(70.0, 30.0))
        .unwrap();
    assert_eq!(
        element(&mut app).text_selection,
        Some((0, 2)),
        "drag maps through the transform and selects the text"
    );
}

#[test]
fn max_length_never_splits_a_grapheme_cluster() {
    // "xe\u{301}y" is x (1 char) + e-with-acute (2 chars, one cluster) + y.
    // Char-based truncation at 2 would keep "xe" and split the cluster.
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            max_length={2}
            platform={TextPlatform::Linux}
        />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    ime(&mut app, ImeEvent::Commit(String::from("xe\u{301}y")));
    assert_eq!(
        value(&mut app),
        "x",
        "truncation stops before the cluster that would exceed the limit"
    );
}

#[test]
fn max_length_keeps_fitting_clusters_whole() {
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            max_length={3}
            platform={TextPlatform::Linux}
        />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    ime(&mut app, ImeEvent::Commit(String::from("xe\u{301}y")));
    assert_eq!(
        value(&mut app),
        "xe\u{301}",
        "a cluster that fits completely is kept whole"
    );
}

#[test]
fn compose_over_a_selection_commits_as_one_undo_group() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello").unwrap();
    app.key_with("a", ctrl()).unwrap();
    assert_eq!(element(&mut app).text_selection, Some((0, 5)));
    ime(&mut app, preedit("に", Some(3..3)));
    ime(&mut app, ImeEvent::Commit(String::from("日本")));
    assert_eq!(value(&mut app), "日本");
    app.key_with("z", ctrl()).unwrap();
    assert_eq!(
        value(&mut app),
        "hello",
        "one undo restores the text replaced by the composition"
    );
    assert_eq!(
        element(&mut app).text_selection,
        Some((0, 5)),
        "one undo restores the replaced selection"
    );
}

#[test]
fn canceling_a_compose_over_a_selection_keeps_it_undoable() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello").unwrap();
    app.key("home").unwrap();
    for _ in 0..6 {
        app.key_with("arrowright", shift()).unwrap();
    }
    ime(&mut app, preedit("に", Some(3..3)));
    // Escape cancels the composition.
    app.key("escape").unwrap();
    assert_eq!(value(&mut app), "", "the replaced selection left the value");
    app.key_with("z", ctrl()).unwrap();
    assert_eq!(
        value(&mut app),
        "hello",
        "undo restores the canceled replacement"
    );
}

#[test]
fn delete_surrounding_deletes_bytes_not_clusters() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    // "aπb": a=0..1, π=1..3, b=3..4; caret after the two-byte character at byte 3.
    ime(&mut app, ImeEvent::Commit(String::from("a\u{3c0}b")));
    app.key("home").unwrap();
    app.key_with("arrowright", Modifiers::NONE).unwrap();
    app.key_with("arrowright", Modifiers::NONE).unwrap();
    assert_eq!(element(&mut app).text_selection, Some((3, 3)));
    // Two bytes before the caret are exactly one multi-byte character, not two clusters.
    ime(
        &mut app,
        ImeEvent::DeleteSurrounding {
            before: 2,
            after: 0,
        },
    );
    assert_eq!(value(&mut app), "ab");
}

#[test]
fn controlled_field_shows_the_prescribed_value_on_reject() {
    let bound = signal(String::new());
    let changes = Rc::new(RefCell::new(0_u32));
    let count = Rc::clone(&changes);
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            platform={TextPlatform::Linux}
            value={bound}
            on_change={move |_| *count.borrow_mut() += 1}
        />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    // The owner rejects every change by not writing the signal back.
    app.type_text("a").unwrap();
    assert_eq!(value(&mut app), "", "a rejected change is reverted");
    assert_eq!(
        *changes.borrow(),
        1,
        "the attempt still fired on_change once"
    );
    app.type_text("b").unwrap();
    assert_eq!(value(&mut app), "", "rejection applies to every edit");
    assert_eq!(*changes.borrow(), 2);
}

#[test]
fn controlled_field_applies_owner_transforms() {
    let bound = signal(String::new());
    let target = bound;
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            platform={TextPlatform::Linux}
            value={bound}
            on_change={move |text: String| target.set(text.to_uppercase())}
        />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("a").unwrap();
    assert_eq!(value(&mut app), "A", "the owner's transform is applied");
    app.type_text("b").unwrap();
    assert_eq!(value(&mut app), "AB");
    assert_eq!(
        element(&mut app).text_selection,
        Some((2, 2)),
        "the caret stays at the end through the transform"
    );
}

#[test]
fn controlled_field_defers_external_changes_during_composition() {
    let bound = signal(String::new());
    let target = bound;
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            platform={TextPlatform::Linux}
            value={bound}
            on_change={move |text: String| target.set(text)}
        />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("ab").unwrap();
    ime(&mut app, preedit("に", Some(3..3)));
    // An external change during the composition must not destroy it.
    bound.set(String::from("X"));
    app.advance_time(Duration::ZERO).unwrap();
    assert_eq!(
        value(&mut app),
        "ab",
        "the running composition defers the external value"
    );
    ime(&mut app, ImeEvent::Commit(String::from("日本")));
    assert_eq!(
        value(&mut app),
        "ab日本",
        "the commit still works and the owner echo wins"
    );
}

#[test]
fn removed_list_item_field_effect_does_not_run() {
    let rows = signal(vec![1u64]);
    let text = signal(String::from("a"));
    let Some(mut app) = app(rui::core::view::For::new(
        rows,
        |item| *item,
        move |_item| {
            view! { <TextInput test_id="field" value={text} /> }
        },
    )) else {
        return;
    };
    let old_id = element(&mut app).node_id();
    let old_editor = app
        .tree()
        .node(old_id)
        .and_then(|node| node.editor())
        .expect("field editor");
    assert_eq!(old_editor.borrow().text(), "a");
    rows.set(Vec::new());
    app.advance_time(Duration::from_millis(16)).unwrap();
    assert!(app.query_one(&Query::by_test_id("field")).is_err());
    let frames_before = app.frames();
    text.set(String::from("b"));
    let rendered = app.advance_time(Duration::from_millis(16)).unwrap();
    assert_eq!(rendered, 0, "a stale effect requested a frame");
    assert_eq!(app.frames(), frames_before);
    assert_eq!(
        old_editor.borrow().text(),
        "a",
        "a stale effect edited the removed field"
    );
}

#[test]
fn show_toggled_field_keeps_only_the_live_instance_effect() {
    let show = signal(true);
    let text = signal(String::from("a"));
    let Some(mut app) = app(rui::core::view::Show::new(
        show,
        move || view! { <TextInput test_id="field" value={text} /> },
        div,
    )) else {
        return;
    };
    let first_id = element(&mut app).node_id();
    let first_editor = app
        .tree()
        .node(first_id)
        .and_then(|node| node.editor())
        .expect("field editor");
    show.set(false);
    app.advance_time(Duration::from_millis(16)).unwrap();
    assert!(app.query_one(&Query::by_test_id("field")).is_err());
    show.set(true);
    app.advance_time(Duration::from_millis(16)).unwrap();
    let second_id = element(&mut app).node_id();
    assert_ne!(first_id, second_id, "the toggle remounts the field");
    text.set(String::from("b"));
    app.advance_time(Duration::from_millis(16)).unwrap();
    assert_eq!(value(&mut app), "b", "the live instance follows the signal");
    assert_eq!(
        first_editor.borrow().text(),
        "a",
        "the removed instance's effect must not run"
    );
}

#[test]
fn view_macro_builds_both_primitives_with_props() {
    let bound = signal(String::from("hi"));
    let target = bound;
    let changes = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&changes);
    let class = parse_class("w-[120px]", &rui::style::Theme::default()).expect("class");
    let Some(mut app) = app(view! {
        <div>
            <TextInput
                test_id="field"
                class={class}
                value={bound}
                placeholder="Name"
                on_change={move |text: String| {
                    log.borrow_mut().push(text.clone());
                    target.set(text);
                }}
            />
            <TextArea test_id="area" placeholder="Description" />
        </div>
    }) else {
        return;
    };
    assert_eq!(
        value(&mut app),
        "hi",
        "the controlled value shows through view!"
    );
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("!").unwrap();
    assert_eq!(value(&mut app), "hi!");
    assert_eq!(
        changes.borrow().last().map(String::as_str),
        Some("hi!"),
        "on_change fires through the view! binding"
    );
    let area = app
        .query_one(&Query::by_test_id("area"))
        .expect("area exists");
    assert_eq!(area.role, AccessRole::MultilineTextInput);
}

/// Collects the window-space baseline y of every painted glyph.
fn glyph_baselines(app: &HeadlessApp) -> Vec<f32> {
    fn walk(layer: &rui::core::scene::Layer, acc: rui::core::geom::Affine, out: &mut Vec<f32>) {
        let acc = layer.transform.then(acc);
        for item in &layer.items {
            match item {
                rui::core::scene::SceneItem::GlyphRun(run) => {
                    for glyph in &run.glyphs {
                        out.push(acc.transform_point(Point::new(glyph.x, glyph.y)).y);
                    }
                }
                rui::core::scene::SceneItem::Layer(nested) => walk(nested, acc, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for layer in app.scene().layers() {
        walk(layer, rui::core::geom::Affine::IDENTITY, &mut out);
    }
    out
}

#[test]
fn placeholder_color_reaches_contrast_target_on_white() {
    let bg = parse_class("bg-white", &rui::style::Theme::default()).expect("class");
    let fg = parse_class("text-black", &rui::style::Theme::default()).expect("class");
    let Some(app) = app(div().class(bg).class(fg).child(view! {
        <TextInput test_id="field" placeholder="Name" />
    })) else {
        return;
    };
    fn walk(layer: &rui::core::scene::Layer, out: &mut Vec<rui::style::Rgba>) {
        for item in &layer.items {
            match item {
                rui::core::scene::SceneItem::GlyphRun(run) => out.push(run.color),
                rui::core::scene::SceneItem::Layer(nested) => walk(nested, out),
                _ => {}
            }
        }
    }
    let mut colors = Vec::new();
    for layer in app.scene().layers() {
        walk(layer, &mut colors);
    }
    let color = colors.first().copied().expect("painted placeholder glyph");
    assert!(color.a < 1.0, "placeholder stays dimmed: {color:?}");
    let ratio = color.contrast_ratio(&rui::style::Rgba::WHITE);
    assert!(
        ratio >= 4.5,
        "placeholder contrast on white is {ratio:.2}:1, expected at least 4.5:1"
    );
}

#[test]
fn placeholder_and_text_share_the_same_baseline() {
    let bound = signal(String::new());
    let class = parse_class("leading-[30px]", &rui::style::Theme::default()).expect("class");
    let Some(mut app) = app(wrapped(view! {
        <TextInput test_id="field" class={class} value={bound} placeholder="Name" />
    })) else {
        return;
    };
    let placeholder = glyph_baselines(&app);
    assert!(!placeholder.is_empty(), "the placeholder is painted");
    bound.set(String::from("Name"));
    app.advance_time(Duration::ZERO).unwrap();
    let text = glyph_baselines(&app);
    assert_eq!(
        text.len(),
        placeholder.len(),
        "placeholder and text paint the same glyphs"
    );
    for (a, b) in placeholder.iter().zip(&text) {
        assert!(
            (a - b).abs() < 0.01,
            "placeholder baseline {a} and text baseline {b} must agree"
        );
    }
}

#[test]
fn single_line_content_is_centered_in_a_taller_field() {
    let theme = rui::style::Theme::default();
    let natural = parse_class("leading-[20px]", &theme).expect("class");
    let tall = parse_class("leading-[20px] h-9 border py-1", &theme).expect("class");
    let bound = signal(String::new());
    let Some(reference) = app(wrapped(view! {
        <TextInput test_id="field" class={natural} placeholder="Name" />
    })) else {
        return;
    };
    let Some(mut app) = app(wrapped(view! {
        <TextInput test_id="field" class={tall} value={bound} placeholder="Name" />
    })) else {
        return;
    };
    // A 20px line in a 36px field leaves 8px above and below.
    let expected = glyph_baselines(&reference)[0] + 8.0;
    let placeholder = glyph_baselines(&app);
    assert!(!placeholder.is_empty(), "the placeholder is painted");
    for y in &placeholder {
        assert!(
            (y - expected).abs() < 0.01,
            "placeholder at {y}, expected {expected}"
        );
    }

    app.click(Query::by_test_id("field")).unwrap();
    let bounds = element(&mut app).bounds;
    let caret = caret_rects(&app).first().copied().expect("painted caret");
    let caret_middle = (caret.top() + caret.bottom()) / 2.0;
    let field_middle = (bounds.top() + bounds.bottom()) / 2.0;
    assert!(
        (caret_middle - field_middle).abs() <= 1.0,
        "caret middle {caret_middle} must match field middle {field_middle}"
    );

    app.type_text("Name").unwrap();
    let text = glyph_baselines(&app);
    assert!(!text.is_empty(), "the typed text is painted");
    for y in &text {
        assert!(
            (y - expected).abs() < 0.01,
            "text at {y}, expected {expected}"
        );
    }
}

/// The padding of the palette field leaves less height than one line. The text
/// stays centered before, while, and after the caret is in the field.
#[test]
fn single_line_content_stays_centered_when_padding_is_larger_than_the_field() {
    let theme = rui::style::Theme::default();
    let natural = parse_class("leading-[20px]", &theme).expect("class");
    let tight = parse_class("leading-[20px] h-10 py-3", &theme).expect("class");
    let Some(reference) = app(wrapped(view! {
        <TextInput test_id="field" class={natural} placeholder="Name" />
    })) else {
        return;
    };
    let Some(mut app) = app(wrapped(view! {
        <TextInput test_id="field" class={tight} placeholder="Name" />
    })) else {
        return;
    };
    // A 20px line in a 40px field leaves 10px above and below.
    let expected = glyph_baselines(&reference)[0] + 10.0;
    let assert_centered = |app: &HeadlessApp, step: &str| {
        let baselines = glyph_baselines(app);
        assert!(!baselines.is_empty(), "{step}: nothing is painted");
        for y in baselines {
            assert!((y - expected).abs() < 0.01, "{step}: {y}, not {expected}");
        }
    };
    assert_centered(&app, "mounted");
    app.set_dark_mode(true).unwrap();
    assert_centered(&app, "after a theme change");
    app.click(Query::by_test_id("field")).unwrap();
    assert_centered(&app, "focused");
    app.type_text("Name").unwrap();
    assert_centered(&app, "typed");
}

#[test]
fn multi_line_content_stays_at_the_top_of_a_taller_field() {
    let theme = rui::style::Theme::default();
    let natural = parse_class("leading-[20px]", &theme).expect("class");
    let tall = parse_class("leading-[20px] h-20", &theme).expect("class");
    let Some(reference) = app(wrapped(view! {
        <TextArea test_id="field" class={natural} placeholder="Name" />
    })) else {
        return;
    };
    let Some(app) = app(wrapped(view! {
        <TextArea test_id="field" class={tall} placeholder="Name" />
    })) else {
        return;
    };
    assert_eq!(glyph_baselines(&reference), glyph_baselines(&app));
}

#[test]
fn text_area_height_follows_the_line_height() {
    let class = parse_class("leading-[30px]", &rui::style::Theme::default()).expect("class");
    let Some(mut app) = app(wrapped(view! {
        <TextArea test_id="field" class={class} default_value="x" />
    })) else {
        return;
    };
    let height = element(&mut app).bounds.size.height;
    assert!(
        (height - 30.0).abs() < 0.01,
        "one line at leading-[30px] measures 30px, got {height}"
    );
}

#[test]
fn editor_and_placeholder_agree_at_double_scale() {
    let bound = signal(String::new());
    let class = parse_class("leading-[30px]", &rui::style::Theme::default()).expect("class");
    let Some(mut app) = app_at(
        2.0,
        wrapped(view! {
            <TextInput test_id="field" class={class} value={bound} placeholder="Name" />
        }),
    ) else {
        return;
    };
    let placeholder = glyph_baselines(&app);
    assert!(!placeholder.is_empty(), "the placeholder is painted");
    bound.set(String::from("Name"));
    app.advance_time(Duration::ZERO).unwrap();
    let text = glyph_baselines(&app);
    assert_eq!(text.len(), placeholder.len());
    for (a, b) in placeholder.iter().zip(&text) {
        assert!(
            (a - b).abs() < 0.01,
            "placeholder baseline {a} and text baseline {b} must agree at scale 2.0"
        );
    }
}

/// Sends one raw pointer event with the left button.
fn pointer(app: &mut HeadlessApp, phase: PointerPhase, position: Point) {
    let event = PointerEvent {
        pointer_id: rui::core::events::PointerId(0),
        phase,
        position,
        delta: Point::ZERO,
        button: (phase == PointerPhase::Down).then_some(MouseButton::Left),
        buttons: rui::core::events::MouseButtons {
            left: matches!(phase, PointerPhase::Down | PointerPhase::Move),
            ..rui::core::events::MouseButtons::default()
        },
        modifiers: Modifiers::NONE,
        kind: rui::core::events::PointerKind::Mouse,
    };
    app.input(InputEvent::Pointer(event)).expect("pointer");
}

#[test]
fn linux_insert_and_shift_delete_shortcuts() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello").unwrap();
    app.key_with("a", ctrl()).unwrap();
    // Ctrl+Insert copies the selection.
    app.key_with("insert", ctrl()).unwrap();
    assert_eq!(
        app.tree().clipboard().read().as_deref(),
        Some("hello"),
        "ctrl+insert copies"
    );
    // Shift+Delete cuts.
    app.key_with("delete", shift()).unwrap();
    assert_eq!(value(&mut app), "", "shift+delete cuts the selection");
    assert_eq!(app.tree().clipboard().read().as_deref(), Some("hello"));
    // Shift+Insert pastes.
    app.key_with("insert", shift()).unwrap();
    assert_eq!(value(&mut app), "hello", "shift+insert pastes");
}

#[test]
fn insert_shortcuts_do_not_fire_on_macos() {
    let Some(mut app) = app(wrapped(view! {
        <TextInput test_id="field" platform={TextPlatform::MacOs} />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hi").unwrap();
    app.key_with("a", cmd()).unwrap();
    app.key_with("insert", shift()).unwrap();
    assert_eq!(
        value(&mut app),
        "hi",
        "shift+insert does not paste on macOS"
    );
    app.key_with("delete", shift()).unwrap();
    assert_eq!(
        app.tree().clipboard().read(),
        None,
        "shift+delete does not cut on macOS"
    );
}

#[test]
fn mac_control_bindings_and_single_line_arrows() {
    let Some(mut app) = app(wrapped(view! {
        <TextInput test_id="field" platform={TextPlatform::MacOs} />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("hello").unwrap();
    // Ctrl+A moves to the line start, Ctrl+E to the line end.
    app.key_with("a", ctrl()).unwrap();
    assert_eq!(element(&mut app).text_selection, Some((0, 0)), "ctrl+a");
    app.key_with("e", ctrl()).unwrap();
    assert_eq!(element(&mut app).text_selection, Some((5, 5)), "ctrl+e");
    // Ctrl+K kills to the line end.
    app.key_with("a", ctrl()).unwrap();
    app.key_with("k", ctrl()).unwrap();
    assert_eq!(value(&mut app), "", "ctrl+k kills to the line end");
    // Plain Up/Down jump to the document ends in a single-line field.
    app.type_text("hi").unwrap();
    app.key("down").unwrap();
    assert_eq!(
        element(&mut app).text_selection,
        Some((2, 2)),
        "arrowdown jumps to the document end"
    );
    app.key("up").unwrap();
    assert_eq!(
        element(&mut app).text_selection,
        Some((0, 0)),
        "arrowup jumps to the document start"
    );
}

#[test]
fn drag_after_double_click_extends_word_wise() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("one two three").unwrap();
    let bounds = element(&mut app).bounds;
    let point = Point::new(bounds.origin.x + 40.0, bounds.origin.y + 5.0);
    // The tree fires the double-click on the second release.
    for _ in 0..2 {
        pointer(&mut app, PointerPhase::Down, point);
        pointer(&mut app, PointerPhase::Up, point);
    }
    let picked = element(&mut app).text_selection.expect("word selected");
    assert!(picked.1 > picked.0, "double-click selects a word");
    // Pressing inside the picked word and dragging far past the text end
    // grows the selection by whole words.
    let far = Point::new(bounds.origin.x + 500.0, bounds.origin.y + 5.0);
    pointer(&mut app, PointerPhase::Down, point);
    pointer(&mut app, PointerPhase::Move, far);
    pointer(&mut app, PointerPhase::Up, far);
    assert_eq!(
        element(&mut app).text_selection,
        Some((picked.0, "one two three".len())),
        "drag extends to the last word boundary"
    );
    // A fresh double-click and a drag before the text start extends left
    // by whole words as well.
    for _ in 0..2 {
        pointer(&mut app, PointerPhase::Down, point);
        pointer(&mut app, PointerPhase::Up, point);
    }
    let picked = element(&mut app).text_selection.expect("word selected");
    let before = Point::new(bounds.origin.x - 100.0, bounds.origin.y + 5.0);
    pointer(&mut app, PointerPhase::Down, point);
    pointer(&mut app, PointerPhase::Move, before);
    pointer(&mut app, PointerPhase::Up, before);
    let selection = element(&mut app).text_selection.expect("selection");
    let normalized = (selection.0.min(selection.1), selection.0.max(selection.1));
    assert_eq!(
        normalized,
        (0, picked.1),
        "drag extends to the first word boundary"
    );
}

#[test]
fn drag_after_triple_click_extends_line_wise() {
    let Some(mut app) = app(wrapped(view! {
        <TextArea test_id="field" platform={TextPlatform::Linux} />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("one").unwrap();
    app.key("enter").unwrap();
    app.type_text("two").unwrap();
    let bounds = element(&mut app).bounds;
    let line1 = Point::new(bounds.origin.x + 10.0, bounds.origin.y + 5.0);
    for _ in 0..3 {
        pointer(&mut app, PointerPhase::Down, line1);
        pointer(&mut app, PointerPhase::Up, line1);
    }
    let picked = element(&mut app).text_selection.expect("line selected");
    assert!(picked.1 <= 4, "triple-click selects the first line");
    // Pressing inside the picked line and dragging into the second line
    // grows the selection by whole lines.
    let line2 = Point::new(bounds.origin.x + 10.0, bounds.origin.y + 30.0);
    pointer(&mut app, PointerPhase::Down, line1);
    pointer(&mut app, PointerPhase::Move, line2);
    pointer(&mut app, PointerPhase::Up, line2);
    let selection = element(&mut app).text_selection.expect("selection");
    let normalized = (selection.0.min(selection.1), selection.0.max(selection.1));
    assert_eq!(
        normalized,
        (0, "one\ntwo".len()),
        "drag extends to the second line boundary"
    );
}

#[test]
fn ime_allowed_follows_the_focused_field() {
    let Some(mut app) = app(wrapped(field())) else {
        return;
    };
    assert!(!app.tree().ime_allowed(), "no focus means no IME");
    app.click(Query::by_test_id("field")).unwrap();
    assert!(
        app.tree().ime_allowed(),
        "a focused editable field allows IME"
    );
    app.input(InputEvent::Window(rui::core::events::WindowEvent::Focused(
        false,
    )))
    .unwrap();
    assert!(!app.tree().ime_allowed(), "a window blur disallows IME");
}

#[test]
fn ime_allowed_is_false_for_a_readonly_field() {
    let Some(mut app) = app(wrapped(view! {
        <TextInput test_id="field" readonly={true} platform={TextPlatform::Linux} />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    assert!(element(&mut app).focused, "readonly fields take focus");
    assert!(
        !app.tree().ime_allowed(),
        "a readonly field does not allow IME"
    );
}

#[test]
fn ime_allowed_is_false_for_a_disabled_field() {
    let Some(mut app) = app(wrapped(view! {
        <TextInput test_id="field" disabled={true} platform={TextPlatform::Linux} />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    assert!(
        !app.tree().ime_allowed(),
        "a disabled field does not allow IME"
    );
}

#[test]
fn password_field_never_exposes_its_value_to_accessibility() {
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            password={true}
            default_value="secret"
            label="Password"
            platform={TextPlatform::Linux}
        />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    // A selection and an active preedit must not leak either.
    app.key_with("a", ctrl()).unwrap();
    ime(&mut app, preedit("geheim", Some(2..2)));
    let during = element(&mut app);
    assert_eq!(during.value, None, "no value in the access tree");
    assert_eq!(
        during.text_selection, None,
        "no selection in the access tree"
    );
    assert_eq!(during.name.as_deref(), Some("Password"), "the label stays");
    // No node in the whole access tree may contain the real text.
    for element in app.query(&Query::new()).expect("query") {
        for exposed in [&element.value, &element.name, &element.text]
            .into_iter()
            .flatten()
        {
            assert!(
                !exposed.contains("secret") && !exposed.contains("geheim"),
                "accessibility tree leaked password text: {exposed}"
            );
        }
    }
    // Committing the preedit still leaves the value hidden.
    ime(&mut app, ImeEvent::Commit(String::from("geheim")));
    let after = element(&mut app);
    assert_eq!(after.value, None, "the committed value stays hidden");
    assert_eq!(after.text_selection, None);
    assert_eq!(
        app.tree().clipboard().read(),
        None,
        "no clipboard write happened"
    );
}

/// Walks the scene and collects the window-space position of every painted
/// glyph in paint order.
fn glyph_points(app: &HeadlessApp) -> Vec<(f32, f32)> {
    fn walk(
        layer: &rui::core::scene::Layer,
        acc: rui::core::geom::Affine,
        out: &mut Vec<(f32, f32)>,
    ) {
        let acc = layer.transform.then(acc);
        for item in &layer.items {
            match item {
                rui::core::scene::SceneItem::GlyphRun(run) => {
                    for glyph in &run.glyphs {
                        let point = acc.transform_point(Point::new(glyph.x, glyph.y));
                        out.push((point.x, point.y));
                    }
                }
                rui::core::scene::SceneItem::Layer(nested) => walk(nested, acc, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for layer in app.scene().layers() {
        walk(layer, rui::core::geom::Affine::IDENTITY, &mut out);
    }
    out
}

/// Maps a rect through an affine and returns the axis-aligned bounding box of
/// its corners, so scaled ancestors stay correct.
fn map_rect(acc: rui::core::geom::Affine, rect: Rect) -> Rect {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for corner in [
        rect.origin,
        Point::new(rect.origin.x + rect.size.width, rect.origin.y),
        Point::new(rect.origin.x, rect.origin.y + rect.size.height),
        Point::new(
            rect.origin.x + rect.size.width,
            rect.origin.y + rect.size.height,
        ),
    ] {
        let mapped = acc.transform_point(corner);
        min_x = min_x.min(mapped.x);
        min_y = min_y.min(mapped.y);
        max_x = max_x.max(mapped.x);
        max_y = max_y.max(mapped.y);
    }
    Rect::new(min_x, min_y, max_x - min_x, max_y - min_y)
}

/// Collects the window-space rects of solid quads by shape predicate.
fn solid_quads(app: &HeadlessApp, predicate: impl Fn(rui::core::geom::Size) -> bool) -> Vec<Rect> {
    fn walk(
        layer: &rui::core::scene::Layer,
        acc: rui::core::geom::Affine,
        predicate: &impl Fn(rui::core::geom::Size) -> bool,
        out: &mut Vec<Rect>,
    ) {
        let acc = layer.transform.then(acc);
        for item in &layer.items {
            match item {
                rui::core::scene::SceneItem::Quad(quad) => {
                    if matches!(quad.fill, rui::core::scene::Brush::Solid(_))
                        && predicate(quad.rect.size)
                    {
                        out.push(map_rect(acc, quad.rect));
                    }
                }
                rui::core::scene::SceneItem::Layer(nested) => walk(nested, acc, predicate, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for layer in app.scene().layers() {
        walk(
            layer,
            rui::core::geom::Affine::IDENTITY,
            &predicate,
            &mut out,
        );
    }
    out
}

/// Window-space rects of quads shaped like a caret: narrow and tall.
fn caret_rects(app: &HeadlessApp) -> Vec<Rect> {
    solid_quads(app, |size| size.width <= 2.0 && size.height >= 8.0)
}

/// Window-space rects of painted carets together with the part left visible
/// after intersecting every enclosing layer clip.
fn visible_caret_rects(app: &HeadlessApp) -> Vec<(Rect, Rect)> {
    fn intersect(a: Rect, b: Rect) -> Rect {
        let left = a.left().max(b.left());
        let top = a.top().max(b.top());
        let right = a.right().min(b.right());
        let bottom = a.bottom().min(b.bottom());
        Rect::from_min_max(
            Point::new(left, top),
            Point::new(right.max(left), bottom.max(top)),
        )
    }
    fn walk(
        layer: &rui::core::scene::Layer,
        parent: rui::core::geom::Affine,
        parent_clip: Option<Rect>,
        out: &mut Vec<(Rect, Rect)>,
    ) {
        // Clips are defined in the parent layer's space.
        let mut clip = parent_clip;
        for shape in &layer.clips {
            let rect = map_rect(parent, shape.rect);
            clip = Some(match clip {
                Some(existing) => intersect(existing, rect),
                None => rect,
            });
        }
        let acc = layer.transform.then(parent);
        for item in &layer.items {
            match item {
                rui::core::scene::SceneItem::Quad(quad) => {
                    if matches!(quad.fill, rui::core::scene::Brush::Solid(_))
                        && quad.rect.size.width <= 2.0
                        && quad.rect.size.height >= 8.0
                    {
                        let rect = map_rect(acc, quad.rect);
                        let visible = clip.map_or(rect, |clip| intersect(rect, clip));
                        out.push((rect, visible));
                    }
                }
                rui::core::scene::SceneItem::Layer(nested) => {
                    walk(nested, acc, clip, out);
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for layer in app.scene().layers() {
        walk(layer, rui::core::geom::Affine::IDENTITY, None, &mut out);
    }
    out
}

/// Asserts that the single painted caret is fully inside the field and no
/// enclosing clip cuts any part of it away.
fn assert_caret_fully_visible(app: &HeadlessApp, bounds: Rect, context: &str) {
    let carets = visible_caret_rects(app);
    assert_eq!(carets.len(), 1, "{context}: one caret is painted");
    let (rect, visible) = carets[0];
    assert!(
        (visible.left() - rect.left()).abs() < 0.01
            && (visible.top() - rect.top()).abs() < 0.01
            && (visible.right() - rect.right()).abs() < 0.01
            && (visible.bottom() - rect.bottom()).abs() < 0.01,
        "{context}: caret {rect:?} is clipped to {visible:?}"
    );
    assert!(
        rect.left() >= bounds.left() - 0.01 && rect.right() <= bounds.right() + 0.01,
        "{context}: caret {rect:?} lies outside the field {bounds:?}"
    );
}

/// Window-space rects of quads shaped like a text underline: wide and flat.
fn underline_rects(app: &HeadlessApp) -> Vec<Rect> {
    solid_quads(app, |size| size.width >= 4.0 && size.height <= 3.0)
}

/// Reads one RGBA pixel from a screenshot.
fn pixel(image: &rui::core::scene::Image, x: u32, y: u32) -> [u8; 4] {
    let offset = ((y * image.width + x) * 4) as usize;
    image.data[offset..offset + 4]
        .try_into()
        .expect("pixel inside image")
}

/// Counts opaque near-black pixels in a rectangle of a screenshot.
fn count_dark(image: &rui::core::scene::Image, x: u32, y: u32, width: u32, height: u32) -> usize {
    let mut count = 0;
    for py in y..y + height {
        for px in x..x + width {
            let p = pixel(image, px, py);
            if p[3] >= 200 && p[0] <= 100 && p[1] <= 100 && p[2] <= 100 {
                count += 1;
            }
        }
    }
    count
}

#[test]
fn empty_focused_field_paints_its_caret() {
    let Some(mut app) = app(wrapped(view! { <TextInput test_id="field" /> })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    let carets = caret_rects(&app);
    assert_eq!(carets.len(), 1, "an empty focused field paints its caret");
    assert!(
        carets[0].origin.x <= 1.0,
        "the caret sits where the first character would appear: {:?}",
        carets[0]
    );
}

#[test]
fn empty_focused_field_paints_caret_next_to_placeholder() {
    let Some(mut app) = app(wrapped(view! {
        <TextInput test_id="field" placeholder="Name" />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    assert_eq!(glyph_points(&app).len(), 4, "the placeholder is painted");
    assert_eq!(
        caret_rects(&app).len(),
        1,
        "the caret is painted next to the placeholder"
    );
}

#[test]
fn empty_focused_field_caret_blinks_in_screenshots() {
    let bg = parse_class("bg-white", &rui::style::Theme::default()).expect("class");
    let Some(mut app) = app(div().class(bg).child(view! {
        <TextInput test_id="field" class="text-black" />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    let image = app.screenshot().expect("screenshot");
    assert!(
        count_dark(&image, 0, 0, 3, 20) > 0,
        "the caret is visible right after focus"
    );
    assert_eq!(caret_rects(&app).len(), 1, "the scene shows the caret");
    // Move into the invisible half of the blink cycle.
    app.advance_time(Duration::from_millis(600)).unwrap();
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        count_dark(&image, 0, 0, 3, 20),
        0,
        "the caret is hidden in the invisible half of the blink cycle"
    );
    assert_eq!(
        caret_rects(&app).len(),
        0,
        "the scene drops the hidden caret"
    );
    // A full period later the caret is visible again.
    app.advance_time(Duration::from_millis(500)).unwrap();
    let image = app.screenshot().expect("screenshot");
    assert!(
        count_dark(&image, 0, 0, 3, 20) > 0,
        "the caret blinks back after a full period"
    );
    assert_eq!(
        caret_rects(&app).len(),
        1,
        "the scene shows the caret again"
    );
}

#[test]
fn preedit_in_empty_field_paints_composition_instead_of_placeholder() {
    let Some(mut app) = app(wrapped(view! {
        <TextInput test_id="field" placeholder="Name" />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    ime(&mut app, preedit("に", Some(3..3)));
    assert_eq!(
        glyph_points(&app).len(),
        1,
        "the composition glyph is painted, not the placeholder"
    );
    assert_eq!(
        underline_rects(&app).len(),
        1,
        "the preedit underline is painted"
    );
    // Canceling the composition brings the placeholder back.
    ime(&mut app, preedit("", None));
    assert_eq!(
        glyph_points(&app).len(),
        4,
        "the placeholder is back after the cancel"
    );
    assert_eq!(
        underline_rects(&app).len(),
        0,
        "no underline remains after the cancel"
    );
}

#[test]
fn preedit_in_empty_password_field_paints_replacement_chars_only() {
    let Some(mut app) = app(wrapped(view! {
        <TextInput test_id="field" password={true} placeholder="Name" />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    ime(&mut app, preedit("abc", Some(3..3)));
    assert_eq!(
        glyph_points(&app).len(),
        3,
        "one replacement glyph per preedit character, not the placeholder"
    );
    assert_eq!(
        underline_rects(&app).len(),
        1,
        "the preedit underline is painted"
    );
    // Same-length preedits must paint identically: no real text may leak.
    let first = app.screenshot().expect("screenshot");
    ime(&mut app, preedit("xyz", Some(3..3)));
    let second = app.screenshot().expect("screenshot");
    assert_eq!(
        first.data, second.data,
        "same-length preedits paint identically in a password field"
    );
}

#[test]
fn preedit_over_whole_selection_paints_the_composition() {
    let Some(mut app) = app(wrapped(view! {
        <TextInput test_id="field" placeholder="Name" platform={TextPlatform::Linux} />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.type_text("abc").unwrap();
    app.key_with("a", ctrl()).unwrap();
    assert_eq!(element(&mut app).text_selection, Some((0, 3)));
    ime(&mut app, preedit("x", Some(1..1)));
    assert_eq!(
        glyph_points(&app).len(),
        1,
        "the composition is painted while it replaces the whole selection"
    );
    assert_eq!(
        underline_rects(&app).len(),
        1,
        "the preedit underline is painted"
    );
    ime(&mut app, ImeEvent::Commit(String::from("x")));
    assert_eq!(value(&mut app), "x", "the commit replaces the selection");
}

#[test]
fn click_during_scale_transition_lands_on_the_visible_character() {
    let zoomed = signal(false);
    let text = signal(String::from("abc"));
    let Some(mut app) = app(view! {
        <div class="bg-white">
            <div
                test_id="zoom"
                class="ml-10 w-40 transition-transform duration-200 ease-linear"
                class:scale-150={zoomed}
            >
                <TextInput test_id="field" value={text} class="text-black" />
            </div>
        </div>
    }) else {
        return;
    };
    // Start the scale transition and stop mid-way (100 ms of 200 ms linear).
    zoomed.set(true);
    app.advance_time(Duration::ZERO).unwrap();
    app.advance_time(Duration::from_millis(100)).unwrap();
    let mut points = glyph_points(&app);
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(points.len(), 3, "the three glyphs are painted");
    // Click into the left half of the first glyph at its painted position.
    let (ax, ay) = points[0];
    app.click(Point::new(ax + 1.0, ay - 2.0)).unwrap();
    let selection = element(&mut app).text_selection.expect("selection");
    assert_eq!(
        selection.1, 0,
        "the click lands on the visibly painted first character"
    );
    // The IME area agrees with the painted caret.
    let carets = caret_rects(&app);
    assert_eq!(carets.len(), 1, "the caret is painted after the click");
    let ime = app.ime_area().expect("ime area");
    let caret = carets[0];
    assert!(
        (ime.origin.x - caret.origin.x).abs() <= 2.0
            && (ime.origin.y - caret.origin.y).abs() <= 2.0,
        "the IME area matches the painted caret: {ime:?} vs {caret:?}"
    );
}

#[test]
fn removed_fields_leave_no_layout_origin_entries() {
    let show = signal(true);
    let Some(mut app) = app(rui::core::view::Show::new(
        show,
        move || view! { <TextInput test_id="field" /> },
        div,
    )) else {
        return;
    };
    for _ in 0..3 {
        let id = element(&mut app).node_id();
        assert!(
            app.tree().handle().editor_layout_map(id).is_some(),
            "the mounted field published a layout origin"
        );
        show.set(false);
        app.advance_time(Duration::from_millis(16)).unwrap();
        assert!(app.query_one(&Query::by_test_id("field")).is_err());
        assert!(
            app.tree().handle().editor_layout_map(id).is_none(),
            "the removed field {id:?} left a layout origin behind"
        );
        show.set(true);
        app.advance_time(Duration::from_millis(16)).unwrap();
    }
}

/// Returns the left and right x extent covered by every painted glyph run.
fn painted_glyph_extent(app: &HeadlessApp) -> (f32, f32) {
    fn walk(
        layer: &rui::core::scene::Layer,
        acc: rui::core::geom::Affine,
        out: &mut Option<(f32, f32)>,
    ) {
        let acc = layer.transform.then(acc);
        for item in &layer.items {
            match item {
                rui::core::scene::SceneItem::GlyphRun(run) => {
                    for glyph in &run.glyphs {
                        let left = acc.transform_point(Point::new(glyph.x, glyph.y)).x;
                        let right = acc
                            .transform_point(Point::new(glyph.x + glyph.advance, glyph.y))
                            .x;
                        *out = Some(match *out {
                            Some((min, max)) => {
                                (min.min(left).min(right), max.max(left).max(right))
                            }
                            None => (left.min(right), left.max(right)),
                        });
                    }
                }
                rui::core::scene::SceneItem::Layer(nested) => walk(nested, acc, out),
                _ => {}
            }
        }
    }
    let mut out = None;
    for layer in app.scene().layers() {
        walk(layer, rui::core::geom::Affine::IDENTITY, &mut out);
    }
    out.expect("painted text has glyphs")
}

/// Window-space rects of painted selection highlights (wide, tall solid quads).
fn selection_highlight_rects(app: &HeadlessApp) -> Vec<Rect> {
    solid_quads(app, |size| size.height >= 8.0 && size.width > 2.0)
}

#[test]
fn centered_text_places_caret_and_selection_on_the_text() {
    let class = parse_class("w-[200px] text-center", &rui::style::Theme::default()).unwrap();
    let Some(mut app) = app(wrapped(view! {
        <TextInput test_id="field" class={class} default_value="Hello" platform={TextPlatform::Linux} />
    })) else {
        return;
    };
    let bounds = element(&mut app).bounds;
    let (min, max) = painted_glyph_extent(&app);
    assert!(
        min > bounds.left() + 40.0,
        "centred text starts right of the field quarter: [{min}, {max}] vs {bounds:?}"
    );
    assert!(
        ((min + max) / 2.0 - bounds.center().x).abs() < 2.0,
        "centred text is centred in the field: [{min}, {max}] vs {bounds:?}"
    );

    let click = bounds.center();
    app.click(click).unwrap();
    let carets = caret_rects(&app);
    assert_eq!(carets.len(), 1, "the focused field paints its caret");
    assert!(
        (carets[0].left() - click.x).abs() < 15.0,
        "clicking into centred text places the caret near the click: {:?} vs {}",
        carets[0],
        click.x
    );

    let from = Point::new(click.x - 14.0, click.y);
    let to = Point::new(click.x + 14.0, click.y);
    app.drag(from, to).unwrap();
    let selection = element(&mut app).text_selection.expect("selection");
    assert!(
        selection.1 > selection.0,
        "drag selects centred text: {selection:?}"
    );
    let highlights = selection_highlight_rects(&app);
    assert!(
        !highlights.is_empty(),
        "centred selection highlight is painted"
    );
    let highlight_left = highlights
        .iter()
        .map(|rect| rect.left())
        .fold(f32::INFINITY, f32::min);
    assert!(
        highlight_left > bounds.left() + 40.0,
        "the selection highlight follows centred text: left {highlight_left} in {bounds:?}"
    );
}

#[test]
fn right_aligned_text_places_caret_and_selection_on_the_text() {
    let class = parse_class("w-[200px] text-right", &rui::style::Theme::default()).unwrap();
    let Some(mut app) = app(wrapped(view! {
        <TextInput test_id="field" class={class} default_value="Hello" platform={TextPlatform::Linux} />
    })) else {
        return;
    };
    let bounds = element(&mut app).bounds;
    let (min, max) = painted_glyph_extent(&app);
    assert!(
        (max - bounds.right()).abs() < 1.0,
        "right-aligned text ends at the field edge: [{min}, {max}] vs {bounds:?}"
    );
    assert!(
        min > bounds.left() + 120.0,
        "right-aligned text starts near the right side: [{min}, {max}]"
    );

    let click = Point::new(bounds.right() - 15.0, bounds.center().y);
    app.click(click).unwrap();
    let carets = caret_rects(&app);
    assert_eq!(carets.len(), 1, "the focused field paints its caret");
    assert!(
        (carets[0].left() - click.x).abs() < 20.0 && carets[0].left() > bounds.left() + 140.0,
        "clicking into right-aligned text places the caret near the click: {:?} vs {}",
        carets[0],
        click.x
    );

    let from = Point::new(bounds.right() - 32.0, bounds.center().y);
    let to = Point::new(bounds.right() - 4.0, bounds.center().y);
    app.drag(from, to).unwrap();
    let selection = element(&mut app).text_selection.expect("selection");
    assert!(
        selection.1 > selection.0,
        "drag selects right-aligned text: {selection:?}"
    );
    let highlights = selection_highlight_rects(&app);
    assert!(
        !highlights.is_empty(),
        "right-aligned selection highlight is painted"
    );
    let highlight_left = highlights
        .iter()
        .map(|rect| rect.left())
        .fold(f32::INFINITY, f32::min);
    assert!(
        highlight_left > bounds.left() + 120.0,
        "the selection highlight follows right-aligned text: left {highlight_left} in {bounds:?}"
    );
}

#[test]
fn placeholder_and_typed_text_share_the_aligned_position() {
    for align in ["text-center", "text-right"] {
        let class =
            parse_class(&format!("w-[200px] {align}"), &rui::style::Theme::default()).unwrap();
        let bound = signal(String::new());
        let Some(mut app) = app(wrapped(view! {
            <TextInput
                test_id="field"
                class={class}
                value={bound}
                placeholder="Name"
                platform={TextPlatform::Linux}
            />
        })) else {
            return;
        };
        let placeholder = glyph_points(&app);
        assert_eq!(placeholder.len(), 4, "{align}: the placeholder is painted");
        bound.set(String::from("Name"));
        app.advance_time(Duration::ZERO).unwrap();
        let text = glyph_points(&app);
        assert_eq!(
            text.len(),
            placeholder.len(),
            "{align}: typed text paints the same glyphs as the placeholder"
        );
        for (index, (placeholder_point, text_point)) in
            placeholder.iter().zip(text.iter()).enumerate()
        {
            assert!(
                (placeholder_point.0 - text_point.0).abs() < 0.05
                    && (placeholder_point.1 - text_point.1).abs() < 0.05,
                "{align}: glyph {index} placeholder {placeholder_point:?} and text {text_point:?} must share the aligned position"
            );
        }
    }
}

#[test]
fn empty_aligned_fields_put_the_caret_at_the_alignment_edge() {
    for (align, edge) in [("text-center", 0.5), ("text-right", 1.0)] {
        let class =
            parse_class(&format!("w-[200px] {align}"), &rui::style::Theme::default()).unwrap();
        let Some(mut app) = app(wrapped(view! {
            <TextInput test_id="field" class={class} platform={TextPlatform::Linux} />
        })) else {
            return;
        };
        let bounds = element(&mut app).bounds;
        app.click(Query::by_test_id("field")).unwrap();
        let carets = caret_rects(&app);
        assert_eq!(carets.len(), 1, "{align}: empty focused field paints caret");
        // At the right edge the caret sits just inside the box so its own
        // width stays visible.
        let expected = if edge >= 1.0 {
            bounds.right() - carets[0].size.width
        } else {
            bounds.left() + bounds.size.width * edge
        };
        assert!(
            (carets[0].left() - expected).abs() < 0.5,
            "{align}: empty caret at {} expected {expected} in {bounds:?}",
            carets[0].left()
        );
    }
}

#[test]
fn password_field_follows_alignment() {
    let class = parse_class("w-[200px] text-center", &rui::style::Theme::default()).unwrap();
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            class={class}
            password={true}
            default_value="secret"
            platform={TextPlatform::Linux}
        />
    })) else {
        return;
    };
    let bounds = element(&mut app).bounds;
    let (min, max) = painted_glyph_extent(&app);
    assert!(
        min > bounds.left() + 40.0 && ((min + max) / 2.0 - bounds.center().x).abs() < 2.0,
        "password bullets are centred: [{min}, {max}] vs {bounds:?}"
    );
    let click = bounds.center();
    app.click(click).unwrap();
    let carets = caret_rects(&app);
    assert_eq!(carets.len(), 1, "password field paints its caret");
    assert!(
        (carets[0].left() - click.x).abs() < 15.0,
        "password caret follows the aligned click: {:?} vs {}",
        carets[0],
        click.x
    );
}

#[test]
fn aligned_single_line_overflow_scrolls_and_keeps_the_left_reachable() {
    for align in ["text-center", "text-right"] {
        let class =
            parse_class(&format!("w-[100px] {align}"), &rui::style::Theme::default()).unwrap();
        let Some(mut app) = app(wrapped(view! {
            <TextInput
                test_id="field"
                class={class}
                default_value="a very long line of text that cannot fit"
                platform={TextPlatform::Linux}
            />
        })) else {
            return;
        };
        let bounds = element(&mut app).bounds;
        app.click(Query::by_test_id("field")).unwrap();
        app.key("end").unwrap();
        let element = element(&mut app);
        let node = NodeId(element.id);
        let origin = app
            .tree()
            .handle()
            .editor_layout_origin(node)
            .expect("layout origin published");
        assert!(
            origin.x < element.bounds.origin.x - 1.0,
            "{align}: the field scrolls horizontally at the text end: origin {} vs {}",
            origin.x,
            element.bounds.origin.x
        );
        let carets = caret_rects(&app);
        assert_eq!(carets.len(), 1, "{align}: caret is painted at the end");
        assert!(
            carets[0].left() >= bounds.left() - 0.5 && carets[0].left() <= bounds.right() + 0.5,
            "{align}: the caret stays visible: {:?} in {bounds:?}",
            carets[0]
        );

        app.key("home").unwrap();
        let origin = app
            .tree()
            .handle()
            .editor_layout_origin(node)
            .expect("layout origin published");
        assert!(
            (origin.x - element.bounds.origin.x).abs() < 0.5,
            "{align}: Home scrolls back to the left edge: origin {} vs {}",
            origin.x,
            element.bounds.origin.x
        );
        let (min, _max) = painted_glyph_extent(&app);
        assert!(
            (min - bounds.left()).abs() < 1.0,
            "{align}: text at the left edge stays reachable, first glyph at {min} in {bounds:?}"
        );
    }
}

#[test]
fn runtime_alignment_and_width_changes_update_the_editor_layout() {
    let class = signal(parse_class("w-[160px] text-left", &rui::style::Theme::default()).unwrap());
    let Some(mut app) = app(wrapped(view! {
        <TextInput test_id="field" class={class} default_value="Hello" platform={TextPlatform::Linux} />
    })) else {
        return;
    };
    let bounds = element(&mut app).bounds;
    let (left, _) = painted_glyph_extent(&app);
    assert!(
        left < bounds.left() + 1.0,
        "left aligned text starts at the edge"
    );

    class.set(parse_class("w-[200px] text-center", &rui::style::Theme::default()).unwrap());
    app.advance_time(Duration::ZERO).unwrap();
    let bounds = element(&mut app).bounds;
    let (min, max) = painted_glyph_extent(&app);
    assert!(
        ((min + max) / 2.0 - bounds.center().x).abs() < 2.0,
        "a runtime change to centred alignment re-centres the text: [{min}, {max}] vs {bounds:?}"
    );

    class.set(parse_class("w-[180px] text-right", &rui::style::Theme::default()).unwrap());
    app.advance_time(Duration::ZERO).unwrap();
    let bounds = element(&mut app).bounds;
    let (_min, max) = painted_glyph_extent(&app);
    assert!(
        (bounds.size.width - 180.0).abs() < 0.5,
        "the width class took effect: {bounds:?}"
    );
    assert!(
        (max - bounds.right()).abs() < 1.0,
        "a runtime change to right alignment and width moves the text to the new right edge: {max} vs {bounds:?}"
    );
}

#[test]
fn multiline_aligned_text_keeps_the_caret_column_when_moving_vertically() {
    let class = parse_class("w-[200px] text-center", &rui::style::Theme::default()).unwrap();
    let Some(mut app) = app(wrapped(view! {
        <TextArea test_id="field" class={class} default_value="abc\nlonger line" platform={TextPlatform::Linux} />
    })) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.key_with("home", ctrl()).unwrap();
    let before = caret_rects(&app);
    assert_eq!(before.len(), 1, "first line caret painted");
    assert!(
        before[0].left() > 50.0,
        "first line caret is centred, got {:?}",
        before[0]
    );
    app.key("down").unwrap();
    let after = caret_rects(&app);
    assert_eq!(after.len(), 1, "second line caret painted");
    assert!(
        after[0].top() > before[0].top() + 1.0,
        "arrow down moves to the second line: {:?} -> {:?}",
        before[0],
        after[0]
    );
    assert!(
        after[0].left() > 50.0,
        "the moved caret keeps the centred column, got {:?}",
        after[0]
    );
}

#[test]
fn aligned_ime_preedit_and_ime_area_follow_the_text() {
    let class = parse_class("w-[200px] text-center", &rui::style::Theme::default()).unwrap();
    let Some(mut app) = app(wrapped(view! {
        <TextInput test_id="field" class={class} platform={TextPlatform::Linux} />
    })) else {
        return;
    };
    let bounds = element(&mut app).bounds;
    app.click(Query::by_test_id("field")).unwrap();
    ime(&mut app, preedit("\u{306B}", Some(3..3)));
    let (min, max) = painted_glyph_extent(&app);
    assert!(
        min > bounds.left() + 40.0 && ((min + max) / 2.0 - bounds.center().x).abs() < 2.0,
        "the preedit composition is centred: [{min}, {max}] vs {bounds:?}"
    );
    assert!(
        !underline_rects(&app).is_empty(),
        "the preedit underline is painted"
    );
    let carets = caret_rects(&app);
    assert_eq!(carets.len(), 1, "the composing field paints its caret");
    let ime = app.ime_area().expect("ime area");
    assert!(
        (ime.origin.x - carets[0].origin.x).abs() <= 2.0
            && (ime.origin.y - carets[0].origin.y).abs() <= 2.0,
        "the IME area follows the aligned caret: {ime:?} vs {:?}",
        carets[0]
    );
    assert!(
        ime.origin.x > bounds.left() + 40.0,
        "the IME area is aligned with the centred composition: {ime:?}"
    );
}

#[test]
fn right_to_left_text_clicks_and_selects_in_the_aligned_region() {
    let class = parse_class("w-[200px] text-right", &rui::style::Theme::default()).unwrap();
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            class={class}
            default_value={"\u{05D0}\u{05D1}\u{05D2}"}
            platform={TextPlatform::Linux}
        />
    })) else {
        return;
    };
    let bounds = element(&mut app).bounds;
    let (min, max) = painted_glyph_extent(&app);
    assert!(
        (max - bounds.right()).abs() < 1.0 && min > bounds.left() + 120.0,
        "right-aligned RTL text sits at the right edge: [{min}, {max}] vs {bounds:?}"
    );
    let click = Point::new(bounds.right() - 12.0, bounds.center().y);
    app.click(click).unwrap();
    let carets = caret_rects(&app);
    assert_eq!(carets.len(), 1, "RTL field paints its caret");
    assert!(
        carets[0].left() > bounds.left() + 120.0,
        "clicking right-aligned RTL text places the caret in the text: {:?}",
        carets[0]
    );
    let from = Point::new(bounds.right() - 32.0, bounds.center().y);
    let to = Point::new(bounds.right() - 4.0, bounds.center().y);
    app.drag(from, to).unwrap();
    let selection = element(&mut app).text_selection.expect("selection");
    let normalized = (selection.0.min(selection.1), selection.0.max(selection.1));
    assert!(
        normalized.1 > normalized.0,
        "drag selects RTL text: {selection:?}"
    );
    let highlights = selection_highlight_rects(&app);
    assert!(!highlights.is_empty(), "RTL selection highlight is painted");
    let highlight_left = highlights
        .iter()
        .map(|rect| rect.left())
        .fold(f32::INFINITY, f32::min);
    assert!(
        highlight_left > bounds.left() + 120.0,
        "the RTL selection highlight follows the aligned text: {highlight_left}"
    );
}

#[test]
fn right_to_left_overflow_scrolls_to_both_ends() {
    let class = parse_class("w-[80px] text-right", &rui::style::Theme::default()).unwrap();
    let content = "\u{05D0}\u{05D1}\u{05D2} \u{05D3}\u{05D4}\u{05D5} \u{05D6}\u{05D7}\u{05D8} \u{05D9}\u{05DB}\u{05DC}";
    let Some(mut app) = app(wrapped(view! {
        <TextInput test_id="field" class={class} default_value={content} platform={TextPlatform::Linux} />
    })) else {
        return;
    };
    let bounds = element(&mut app).bounds;
    app.click(Query::by_test_id("field")).unwrap();
    let node = NodeId(element(&mut app).id);
    // Ctrl+End goes to the logical end (the left side of RTL text).
    app.key_with("end", ctrl()).unwrap();
    let origin = app
        .tree()
        .handle()
        .editor_layout_origin(node)
        .expect("layout origin published");
    assert!(
        origin.x > bounds.left() + 1.0,
        "RTL overflow scrolls to reveal the left end: origin {} vs {bounds:?}",
        origin.x
    );
    let carets = caret_rects(&app);
    assert_eq!(carets.len(), 1, "RTL end caret is painted");
    assert!(
        carets[0].left() >= bounds.left() - 0.5 && carets[0].left() <= bounds.right() + 0.5,
        "the RTL end caret stays visible: {:?} in {bounds:?}",
        carets[0]
    );
    // Ctrl+Home goes to the logical start (the right side of RTL text).
    app.key_with("home", ctrl()).unwrap();
    let origin = app
        .tree()
        .handle()
        .editor_layout_origin(node)
        .expect("layout origin published");
    assert!(
        (origin.x - bounds.left()).abs() < 0.5,
        "RTL Home returns to the right-aligned edge: origin {} vs {bounds:?}",
        origin.x
    );
    let (min, max) = painted_glyph_extent(&app);
    assert!(
        (max - bounds.right()).abs() < 1.0,
        "RTL start text stays aligned to the right edge: [{min}, {max}] vs {bounds:?}"
    );
}

#[test]
fn right_aligned_text_end_caret_is_fully_visible_without_moving_text() {
    let class = parse_class(
        "w-[200px] p-0 overflow-hidden text-right",
        &rui::style::Theme::default(),
    )
    .unwrap();
    let Some(mut app) = app(wrapped(view! {
        <TextInput
            test_id="field"
            class={class}
            default_value="Hello"
            platform={TextPlatform::Linux}
        />
    })) else {
        return;
    };
    let bounds = element(&mut app).bounds;
    let before = glyph_points(&app);
    assert!(!before.is_empty(), "text is painted");
    app.click(Query::by_test_id("field")).unwrap();
    app.key("end").unwrap();
    let after = glyph_points(&app);
    assert_eq!(before.len(), after.len(), "text glyphs stay painted");
    for (index, (before, after)) in before.iter().zip(&after).enumerate() {
        assert!(
            (before.0 - after.0).abs() < 0.01 && (before.1 - after.1).abs() < 0.01,
            "glyph {index} moved from {before:?} to {after:?} when the caret appeared"
        );
    }
    assert_caret_fully_visible(&app, bounds, "right-aligned text end");
}

#[test]
fn empty_right_aligned_field_keeps_its_caret_fully_visible() {
    let class = parse_class(
        "w-[200px] p-0 overflow-hidden text-right",
        &rui::style::Theme::default(),
    )
    .unwrap();
    let Some(mut app) = app(wrapped(view! {
        <TextInput test_id="field" class={class} platform={TextPlatform::Linux} />
    })) else {
        return;
    };
    let bounds = element(&mut app).bounds;
    app.click(Query::by_test_id("field")).unwrap();
    assert_caret_fully_visible(&app, bounds, "empty right-aligned field");
}

#[test]
fn overflowing_line_end_caret_is_fully_visible() {
    for align in ["text-left", "text-center", "text-right"] {
        let class = parse_class(
            &format!("w-[80px] p-0 overflow-hidden {align}"),
            &rui::style::Theme::default(),
        )
        .unwrap();
        let Some(mut app) = app(wrapped(view! {
            <TextInput
                test_id="field"
                class={class}
                default_value="a very long line of text that cannot fit"
                platform={TextPlatform::Linux}
            />
        })) else {
            return;
        };
        let bounds = element(&mut app).bounds;
        app.click(Query::by_test_id("field")).unwrap();
        app.key("end").unwrap();
        assert_caret_fully_visible(&app, bounds, align);
    }
}

#[test]
fn long_placeholder_in_narrow_aligned_field_starts_at_the_left_edge() {
    for align in ["text-center", "text-right"] {
        let class = parse_class(
            &format!("w-[60px] p-0 overflow-hidden {align}"),
            &rui::style::Theme::default(),
        )
        .unwrap();
        let Some(mut app) = app(wrapped(view! {
            <TextInput
                test_id="field"
                class={class}
                placeholder="A placeholder far too long for this narrow field"
                platform={TextPlatform::Linux}
            />
        })) else {
            return;
        };
        let bounds = element(&mut app).bounds;
        let points = glyph_points(&app);
        assert!(!points.is_empty(), "{align}: placeholder is painted");
        let min_x = points
            .iter()
            .map(|point| point.0)
            .fold(f32::INFINITY, f32::min);
        let max_x = points
            .iter()
            .map(|point| point.0)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            min_x >= bounds.left() - 0.5,
            "{align}: long placeholder is clipped on the left: leftmost glyph at {min_x}, field starts at {}",
            bounds.left()
        );
        assert!(
            (min_x - bounds.left()).abs() < 1.0,
            "{align}: long placeholder starts at the left edge: leftmost glyph at {min_x}, field starts at {}",
            bounds.left()
        );
        assert!(
            max_x > bounds.right() + 5.0,
            "{align}: placeholder should overflow to the right: rightmost glyph at {max_x}, field ends at {}",
            bounds.right()
        );
    }
}

#[test]
fn invalid_prop_drives_aria_and_data_invalid() {
    let invalid = signal(false);
    let Some(mut app) = app(wrapped(view! {
        <TextInput test_id="field" invalid={invalid} />
    })) else {
        return;
    };
    let read_attrs = |app: &HeadlessApp| -> Vec<(String, String)> {
        app.tree()
            .nodes()
            .find(|node| node.test_id() == Some("field"))
            .expect("field node")
            .attributes()
            .into_iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    };
    let attrs = read_attrs(&app);
    assert!(
        attrs
            .iter()
            .any(|(key, value)| key == "aria-invalid" && value == "false")
    );
    assert!(!attrs.iter().any(|(key, _)| key == "data-invalid"));
    invalid.set(true);
    app.advance_time(Duration::ZERO).unwrap();
    let attrs = read_attrs(&app);
    assert!(
        attrs
            .iter()
            .any(|(key, value)| key == "aria-invalid" && value == "true")
    );
    assert!(
        attrs
            .iter()
            .any(|(key, value)| key == "data-invalid" && value == "true")
    );
    invalid.set(false);
    app.advance_time(Duration::ZERO).unwrap();
    let attrs = read_attrs(&app);
    assert!(
        attrs
            .iter()
            .any(|(key, value)| key == "aria-invalid" && value == "false")
    );
    assert!(!attrs.iter().any(|(key, _)| key == "data-invalid"));
}

#[test]
fn text_area_submits_on_primary_enter_and_keeps_plain_enter_newline() {
    use std::cell::Cell;

    for (platform, submit_mods, non_submit_mods) in [
        (TextPlatform::Linux, ctrl(), cmd()),
        (TextPlatform::Windows, ctrl(), cmd()),
        (TextPlatform::MacOs, cmd(), ctrl()),
    ] {
        let submits = Rc::new(Cell::new(0_u32));
        let submits_cb = Rc::clone(&submits);
        let Some(mut app) = app(wrapped(TextArea(
            TextAreaProps::builder()
                .test_id("field")
                .platform(platform)
                .default_value("hello")
                .on_submit(move || submits_cb.set(submits_cb.get() + 1))
                .build(),
        ))) else {
            return;
        };
        app.click(Query::by_test_id("field")).unwrap();
        app.input(key_event(Key::Named(NamedKey::End), Modifiers::NONE, false))
            .unwrap();

        // Primary+Enter submits without inserting a newline.
        app.input(key_event(Key::Named(NamedKey::Enter), submit_mods, false))
            .unwrap();
        assert_eq!(submits.get(), 1, "{platform:?}: primary+Enter must submit");
        assert_eq!(
            value(&mut app),
            "hello",
            "{platform:?}: no newline on submit"
        );

        // Plain Enter inserts a newline without submitting.
        app.input(key_event(
            Key::Named(NamedKey::Enter),
            Modifiers::NONE,
            false,
        ))
        .unwrap();
        assert_eq!(
            submits.get(),
            1,
            "{platform:?}: plain Enter must not submit"
        );
        assert_eq!(value(&mut app), "hello\n");

        // The other platform's modifier does not submit a TextArea.
        app.input(key_event(
            Key::Named(NamedKey::Enter),
            non_submit_mods,
            false,
        ))
        .unwrap();
        assert_eq!(
            submits.get(),
            1,
            "{platform:?}: non-primary modifier+Enter must not submit"
        );
        assert_eq!(value(&mut app), "hello\n\n");
    }

    // Single-line TextInput behavior is unchanged: plain Enter still submits.
    let submits = Rc::new(Cell::new(0_u32));
    let submits_cb = Rc::clone(&submits);
    let Some(mut app) = app(wrapped(TextInput(
        TextInputProps::builder()
            .test_id("field")
            .platform(TextPlatform::Linux)
            .default_value("hello")
            .on_submit(move || submits_cb.set(submits_cb.get() + 1))
            .build(),
    ))) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.input(key_event(
        Key::Named(NamedKey::Enter),
        Modifiers::NONE,
        false,
    ))
    .unwrap();
    assert_eq!(submits.get(), 1);
    assert_eq!(value(&mut app), "hello");
}

/// Builds a GPU-free tree with the real layout and text backends.
fn edit_tree(
    view: impl rui::core::view::View,
) -> (
    rui::core::tree::UiTree,
    rui::layout::TaffyLayoutEngine,
    rui::text_backend::ParleyTextSystem,
) {
    let text = rui::text_backend::ParleyTextSystem::without_system_fonts();
    let mut tree = rui::core::tree::UiTree::new();
    tree.set_editor_factory(text.editor_factory());
    tree.mount_view(view);
    (tree, rui::layout::TaffyLayoutEngine::new(), text)
}

#[test]
fn access_text_run_reports_characters_words_and_selection() {
    use std::time::Instant;

    use rui::core::FrameServices;
    use rui::core::traits::TextSelection;
    use rui::core::view::NodeRef;

    let field = NodeRef::new();
    let (mut tree, mut layout, mut text) = edit_tree(wrapped(TextInput(
        TextInputProps::builder()
            .test_id("field")
            .node_ref(field.clone())
            .build(),
    )));
    let id = field.id().expect("field is bound");
    {
        let editor = tree.node(id).expect("field node").editor().expect("editor");
        let mut editor = editor.borrow_mut();
        editor.set_text("hello world");
        editor.set_selection(TextSelection::new(0, 5));
    }
    let output = {
        let mut services = FrameServices::new(&mut layout, &mut text);
        tree.frame(&mut services, Size::new(240.0, 160.0), 1.0, Instant::now())
    };
    let field = output
        .a11y
        .nodes
        .iter()
        .find(|node| node.test_id.as_deref() == Some("field"))
        .expect("field access node");
    assert_eq!(field.value.as_deref(), Some("hello world"));
    let selection = field.text_selection.expect("field publishes a selection");
    let run_id = selection.focus.node;
    assert_eq!(selection.anchor.node, run_id);
    assert!(
        field.children.contains(&run_id),
        "run is a child of the field"
    );
    let run = output
        .a11y
        .nodes
        .iter()
        .find(|node| node.id == run_id)
        .expect("text run node");
    assert_eq!(run.role, AccessRole::TextRun);
    assert_eq!(run.value.as_deref(), Some("hello world"));
    assert_eq!(run.character_lengths, vec![1; 11]);
    assert_eq!(
        run.word_starts,
        vec![0, 6],
        "words start at hello and world"
    );
    assert_eq!(
        (
            selection.anchor.character_index,
            selection.focus.character_index
        ),
        (0, 5),
        "byte offsets map to character indices"
    );
    assert_eq!(run.character_positions.len(), 11);
    assert_eq!(run.character_widths.len(), 11);
    assert!(
        run.character_widths.iter().all(|width| *width > 0.0),
        "every glyph has an advance: {:?}",
        run.character_widths
    );
    assert!(
        run.character_positions
            .windows(2)
            .all(|pair| pair[1] > pair[0]),
        "positions advance left to right: {:?}",
        run.character_positions
    );
}

#[test]
fn access_text_run_counts_multibyte_characters_and_lines() {
    use std::time::Instant;

    use rui::core::FrameServices;
    use rui::core::traits::TextSelection;

    let field = rui::core::view::NodeRef::new();
    let (mut tree, mut layout, mut text) = edit_tree(wrapped(TextArea(
        TextAreaProps::builder()
            .test_id("field")
            .node_ref(field.clone())
            .build(),
    )));
    let id = field.id().expect("area is bound");
    {
        let editor = tree.node(id).expect("area node").editor().expect("editor");
        let mut editor = editor.borrow_mut();
        editor.set_text("π\nb");
        editor.set_selection(TextSelection::new(3, 3));
    }
    let output = {
        let mut services = FrameServices::new(&mut layout, &mut text);
        tree.frame(&mut services, Size::new(240.0, 160.0), 1.0, Instant::now())
    };
    let run = output
        .a11y
        .nodes
        .iter()
        .find(|node| node.role == AccessRole::TextRun)
        .expect("text run node");
    assert_eq!(run.value.as_deref(), Some("π\nb"));
    assert_eq!(
        run.character_lengths,
        vec![2, 1, 1],
        "multi-byte character takes two bytes, newline one"
    );
    assert_eq!(run.word_starts, vec![0, 2]);
    let field = output
        .a11y
        .nodes
        .iter()
        .find(|node| node.test_id.as_deref() == Some("field"))
        .expect("area access node");
    let selection = field.text_selection.expect("area publishes a selection");
    assert_eq!(
        selection.focus.character_index, 2,
        "caret after the newline"
    );
}

#[test]
fn access_text_run_counts_grapheme_clusters_not_scalars() {
    use std::time::Instant;

    use rui::core::FrameServices;
    use rui::core::traits::TextSelection;
    use rui::core::view::NodeRef;

    let field = NodeRef::new();
    let (mut tree, mut layout, mut text) = edit_tree(wrapped(TextInput(
        TextInputProps::builder()
            .test_id("field")
            .node_ref(field.clone())
            .build(),
    )));
    let id = field.id().expect("field is bound");
    {
        let editor = tree.node(id).expect("field node").editor().expect("editor");
        let mut editor = editor.borrow_mut();
        // "e" + combining acute accent is one selectable cluster (3 bytes).
        editor.set_text("e\u{301}x");
        editor.set_selection(TextSelection::new(3, 3));
    }
    let output = {
        let mut services = FrameServices::new(&mut layout, &mut text);
        tree.frame(&mut services, Size::new(240.0, 160.0), 1.0, Instant::now())
    };
    let run = output
        .a11y
        .nodes
        .iter()
        .find(|node| node.role == AccessRole::TextRun)
        .expect("text run node");
    assert_eq!(run.value.as_deref(), Some("e\u{301}x"));
    assert_eq!(
        run.character_lengths,
        vec![3, 1],
        "the combined cluster is one character, not two scalars"
    );
    assert_eq!(run.character_positions.len(), 2);
    assert_eq!(run.character_widths.len(), 2);
    assert!(
        run.character_widths.iter().all(|width| *width > 0.0),
        "every cluster has an advance: {:?}",
        run.character_widths
    );
    let field = output
        .a11y
        .nodes
        .iter()
        .find(|node| node.test_id.as_deref() == Some("field"))
        .expect("field access node");
    let selection = field.text_selection.expect("field publishes a selection");
    assert_eq!(
        selection.focus.character_index, 1,
        "the caret after the cluster is character 1, not scalar 2"
    );
}
