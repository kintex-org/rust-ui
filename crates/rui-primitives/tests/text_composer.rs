//! Composer features of the text fields on the real editor: key hook, Enter
//! submit, field handle, and paste hook.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use rui_core::access::AccessAction;
use rui_core::events::{ImeEvent, InputEvent, Key, KeyEvent, KeyState, Modifiers, NamedKey};
use rui_core::geom::{Rect, Size};
use rui_core::reactive::{Signal, effect, signal};
use rui_core::scene::Image;
use rui_core::traits::{Clipboard, MemoryClipboard, TextSelection};
use rui_core::view::{Show, View, div};
use rui_primitives::text_area::{
    PasteContent, TextArea, TextAreaProps, TextAreaPropsBuilder, TextFieldHandle, TextPlatform,
};
use rui_primitives::text_input::{TextInput, TextInputProps};
use rui_test::{HeadlessApp, Query};

const CMD: Modifiers = Modifiers::new(false, false, false, true);
const CTRL: Modifiers = Modifiers::new(false, true, false, false);
const SHIFT: Modifiers = Modifiers::new(true, false, false, false);
const PLATFORMS: [(TextPlatform, Modifiers); 3] = [
    (TextPlatform::MacOs, CMD),
    (TextPlatform::Linux, CTRL),
    (TextPlatform::Windows, CTRL),
];

fn app(view: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(240.0, 160.0), 1.0, view) {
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

/// Mounts a focused text area.
fn area(props: TextAreaPropsBuilder) -> Option<HeadlessApp> {
    let mut app = app(div().child(TextArea(props.test_id("field").build())))?;
    app.click(Query::by_test_id("field")).unwrap();
    Some(app)
}

fn value(app: &mut HeadlessApp) -> String {
    app.query_one(&Query::by_test_id("field"))
        .unwrap()
        .value
        .unwrap_or_default()
}

fn caret(at: usize) -> TextSelection {
    TextSelection::new(at, at)
}

fn press(key: NamedKey, is_composing: bool, repeat: bool) -> InputEvent {
    InputEvent::Key(KeyEvent {
        key: Key::Named(key),
        physical_key: Key::Named(key),
        key_without_modifiers: Key::Unidentified,
        state: KeyState::Pressed,
        modifiers: Modifiers::NONE,
        text: None,
        repeat,
        is_composing,
    })
}

fn preedit(text: &str) -> InputEvent {
    InputEvent::Ime(ImeEvent::Preedit {
        text: text.to_string(),
        cursor: Some(text.len()..text.len()),
    })
}

fn commit(text: &str) -> InputEvent {
    InputEvent::Ime(ImeEvent::Commit(text.to_string()))
}

fn counter() -> (Rc<Cell<u32>>, impl Fn() + 'static) {
    let count = Rc::new(Cell::new(0));
    let write = Rc::clone(&count);
    (count, move || write.set(write.get() + 1))
}

/// Runs the frames a window would draw for pending requests.
fn settle(app: &mut HeadlessApp) {
    for _ in 0..4 {
        app.advance_time(Duration::from_millis(1)).unwrap();
    }
}

#[test]
fn key_hook_replaces_the_field_and_the_default_action() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&seen);
    let Some(mut app) = area(
        TextAreaProps::builder()
            .default_value("ab")
            .on_key(move |cx| {
                let InputEvent::Key(key) = cx.input() else {
                    return false;
                };
                log.borrow_mut().push(key.key.clone());
                key.key == Key::Named(NamedKey::Tab) || key.key == Key::Character(String::from("x"))
            }),
    ) else {
        return;
    };
    app.key("End").unwrap();
    app.key("Tab").unwrap();
    app.type_text("xy").unwrap();
    assert_eq!(value(&mut app), "aby", "x was used by the hook");
    let field = app.query_one(&Query::by_test_id("field")).unwrap();
    assert!(field.focused, "a handled Tab keeps the focus");
    assert_eq!(seen.borrow().len(), 4);
}

#[test]
fn key_hook_works_on_single_line_fields() {
    let (submits, submit) = counter();
    let Some(mut app) = app(div().child(TextInput(
        TextInputProps::builder()
            .test_id("field")
            .on_submit(submit)
            .on_key(|cx| {
                matches!(cx.input(), InputEvent::Key(key)
                    if key.key == Key::Named(NamedKey::Enter) && key.modifiers.shift)
            })
            .build(),
    ))) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.key_with("Enter", SHIFT).unwrap();
    assert_eq!(submits.get(), 0);
    app.key("Enter").unwrap();
    assert_eq!(submits.get(), 1);
}

#[test]
fn key_hook_does_not_run_while_composing() {
    let (keys, key) = counter();
    let Some(mut app) = area(TextAreaProps::builder().on_key(move |_| {
        key();
        true
    })) else {
        return;
    };
    app.input(preedit("に")).unwrap();
    app.input(press(NamedKey::Enter, true, false)).unwrap();
    app.input(press(NamedKey::ArrowDown, false, false)).unwrap();
    assert_eq!(keys.get(), 0);
}

#[test]
fn enter_submits_and_shift_enter_breaks_the_line_on_every_platform() {
    for (platform, command) in PLATFORMS {
        let (submits, submit) = counter();
        let Some(mut app) = area(
            TextAreaProps::builder()
                .platform(platform)
                .submit_on_enter(true)
                .on_submit(submit),
        ) else {
            return;
        };
        app.type_text("a").unwrap();
        app.key_with("Enter", SHIFT).unwrap();
        app.type_text("b").unwrap();
        assert_eq!(submits.get(), 0, "{platform:?}");
        app.key("Enter").unwrap();
        assert_eq!(submits.get(), 1, "{platform:?}");
        app.key_with("Enter", command).unwrap();
        assert_eq!(submits.get(), 2, "{platform:?}");
        app.input(press(NamedKey::Enter, false, true)).unwrap();
        assert_eq!(submits.get(), 2, "a held Enter submits once");
        assert_eq!(value(&mut app), "a\nb", "{platform:?}");
    }
}

#[test]
fn enter_inserts_a_newline_by_default() {
    let (submits, submit) = counter();
    let Some(mut app) = area(TextAreaProps::builder().on_submit(submit)) else {
        return;
    };
    app.key("Enter").unwrap();
    assert_eq!(value(&mut app), "\n");
    assert_eq!(submits.get(), 0);
}

#[test]
fn enter_that_confirms_a_japanese_composition_does_not_submit() {
    let (submits, submit) = counter();
    let Some(mut app) = area(
        TextAreaProps::builder()
            .submit_on_enter(true)
            .on_submit(submit),
    ) else {
        return;
    };
    app.input(preedit("にほん")).unwrap();
    app.input(preedit("日本")).unwrap();
    // The key arrives before the commit, with or without the platform flag.
    app.input(press(NamedKey::Enter, true, false)).unwrap();
    app.input(press(NamedKey::Enter, false, false)).unwrap();
    app.input(preedit("")).unwrap();
    app.input(commit("日本")).unwrap();
    assert_eq!(submits.get(), 0);
    assert_eq!(value(&mut app), "日本");
    app.input(press(NamedKey::Enter, false, false)).unwrap();
    assert_eq!(submits.get(), 1, "the next Enter submits");
}

#[test]
fn unbound_handle_is_harmless() {
    let handle = TextFieldHandle::new();
    let check = |handle: &TextFieldHandle| {
        assert!(!handle.is_bound());
        assert_eq!(handle.text(), "");
        assert_eq!(handle.selection(), caret(0));
        assert_eq!(handle.caret_rect(), None);
        handle.set_selection(TextSelection::new(3, 9));
        handle.focus();
        assert!(!handle.insert_at_caret("x"));
        assert!(!handle.replace_range(2..9, "x"));
    };
    check(&handle);

    let shown = signal(true);
    let field = handle.clone();
    let Some(mut app) = app(div().child(Show::new(
        shown,
        move || TextArea(TextAreaProps::builder().handle(field.clone()).build()),
        div,
    ))) else {
        return;
    };
    assert!(handle.is_bound());
    assert!(handle.insert_at_caret("x"));
    shown.set(false);
    settle(&mut app);
    check(&handle);
}

#[test]
fn handle_edits_notify_and_undo_as_one_step() {
    let handle = TextFieldHandle::new();
    let changes = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&changes);
    let Some(mut app) = area(
        TextAreaProps::builder()
            .platform(TextPlatform::Linux)
            .handle(handle.clone())
            .on_change(move |text: String| log.borrow_mut().push(text)),
    ) else {
        return;
    };
    app.type_text("hi /da").unwrap();
    changes.borrow_mut().clear();
    assert!(handle.replace_range(3..6, "today "));
    assert_eq!(handle.text(), "hi today ");
    assert_eq!(handle.selection(), caret(9));
    assert_eq!(*changes.borrow(), ["hi today "]);
    app.type_text("ok").unwrap();
    app.key_with("z", CTRL).unwrap();
    assert_eq!(value(&mut app), "hi today ", "typing is its own step");
    app.key_with("z", CTRL).unwrap();
    assert_eq!(value(&mut app), "hi /da");

    changes.borrow_mut().clear();
    assert!(!handle.replace_range(0..2, "hi"), "same text is no edit");
    assert_eq!(handle.selection(), caret(2));
    assert!(changes.borrow().is_empty());
    assert!(handle.replace_range(0..3, ""), "an empty text deletes");
    assert_eq!(handle.text(), "/da");
}

#[test]
fn handle_accepts_any_offset() {
    let handle = TextFieldHandle::new();
    let Some(_app) = area(
        TextAreaProps::builder()
            .default_value("aü日")
            .handle(handle.clone()),
    ) else {
        return;
    };
    handle.set_selection(TextSelection::new(2, usize::MAX));
    assert_eq!(handle.selection(), TextSelection::new(1, 6));
    handle.set_selection(caret(5));
    assert_eq!(handle.selection(), caret(3));
    #[allow(clippy::reversed_empty_ranges)]
    let reversed = 4..2;
    assert!(handle.replace_range(reversed, "-"));
    assert_eq!(handle.text(), "a-日");
    assert!(handle.replace_range(100..usize::MAX, "!"));
    assert_eq!(handle.text(), "a-日!");
}

#[test]
fn handle_respects_limits_and_states() {
    let handle = TextFieldHandle::new();
    let readonly = signal(false);
    let disabled = signal(false);
    let Some(mut app) = area(
        TextAreaProps::builder()
            .default_value("abc")
            .max_length(4)
            .readonly(readonly)
            .disabled(disabled)
            .handle(handle.clone()),
    ) else {
        return;
    };
    handle.set_selection(caret(3));
    assert!(handle.insert_at_caret("def"));
    assert_eq!(handle.text(), "abcd");
    handle.set_selection(caret(1));
    assert!(!handle.replace_range(2..2, "x"));
    assert_eq!(handle.selection(), caret(1), "a refused edit moves nothing");

    readonly.set(true);
    assert!(!handle.replace_range(0..4, ""));
    readonly.set(false);
    disabled.set(true);
    assert!(!handle.replace_range(0..4, ""));
    disabled.set(false);

    app.input(preedit("に")).unwrap();
    assert_eq!(handle.text(), "abcd");
    assert_eq!(handle.selection(), caret(1));
    handle.set_selection(caret(4));
    assert!(!handle.insert_at_caret("x"), "a composition keeps running");
    app.input(preedit("")).unwrap();
    assert_eq!(handle.selection(), caret(1));
}

#[test]
fn handle_offsets_of_a_password_refer_to_the_real_text() {
    let handle = TextFieldHandle::new();
    let Some(mut app) = app(div().child(TextInput(
        TextInputProps::builder()
            .test_id("field")
            .default_value("aü日")
            .password(true)
            .handle(handle.clone())
            .build(),
    ))) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    app.key("End").unwrap();
    assert_eq!(handle.selection(), caret(6));
    assert!(handle.replace_range(1..3, "\nx"));
    assert_eq!(handle.text(), "ax日", "single-line fields drop line breaks");
    assert_eq!(handle.selection(), caret(2));
}

#[test]
fn controlled_field_can_reject_or_rewrite_a_handle_edit() {
    let handle = TextFieldHandle::new();
    let text = signal(String::from("fix"));
    let Some(_app) = area(
        TextAreaProps::builder()
            .value(text)
            .handle(handle.clone())
            .on_change(move |next: String| {
                if next.ends_with('?') {
                    text.set(next.to_uppercase());
                }
            }),
    ) else {
        return;
    };
    handle.set_selection(caret(3));
    handle.insert_at_caret("!");
    assert_eq!(handle.text(), "fix", "the owner kept its value");
    handle.insert_at_caret("?");
    assert_eq!(handle.text(), "FIX?");
}

#[test]
fn on_change_may_edit_through_the_handle() {
    let handle = TextFieldHandle::new();
    let editor = handle.clone();
    let Some(mut app) = area(TextAreaProps::builder().handle(handle.clone()).on_change(
        move |text: String| {
            if let Some(at) = text.find("(c)") {
                editor.replace_range(at..at + 3, "©");
            }
        },
    )) else {
        return;
    };
    app.type_text("(c)!").unwrap();
    assert_eq!(value(&mut app), "©!");
}

#[test]
fn handle_focuses_the_field() {
    let handle = TextFieldHandle::new();
    let Some(mut app) = app(div().child(TextArea(
        TextAreaProps::builder()
            .test_id("field")
            .handle(handle.clone())
            .build(),
    ))) else {
        return;
    };
    handle.focus();
    settle(&mut app);
    assert!(app.query_one(&Query::by_test_id("field")).unwrap().focused);
}

#[test]
fn readers_follow_text_selection_and_caret() {
    let handle = TextFieldHandle::new();
    let Some(mut app) = area(TextAreaProps::builder().handle(handle.clone())) else {
        return;
    };
    let seen: Signal<(String, usize, Option<Rect>)> = signal((String::new(), 0, None));
    let reader = handle.clone();
    effect(move || {
        seen.set((reader.text(), reader.selection().focus, reader.caret_rect()));
    });
    app.type_text("ab").unwrap();
    settle(&mut app);
    let (text, focus, rect) = seen.get();
    assert_eq!((text.as_str(), focus), ("ab", 2));
    let end = rect.expect("caret after the first frame");
    let ime = app.ime_area().expect("the pipeline publishes the caret");
    assert!((end.origin.x - ime.origin.x).abs() < 0.5, "{end:?} {ime:?}");
    assert!((end.origin.y - ime.origin.y).abs() < 0.5, "{end:?} {ime:?}");

    app.key("ArrowLeft").unwrap();
    settle(&mut app);
    let (_, focus, rect) = seen.get();
    assert_eq!(focus, 1);
    assert!(rect.unwrap().origin.x < end.origin.x);
}

#[test]
fn caret_readers_see_the_settled_position_of_a_growing_field() {
    let handle = TextFieldHandle::new();
    let field = TextAreaProps::builder()
        .test_id("field")
        .handle(handle.clone())
        .build();
    // Bottom-aligned like a composer, so a new line moves the field up.
    let Some(mut app) = app(div()
        .class(
            rui_style::parse_class(
                "flex h-[160px] flex-col justify-end",
                &rui_style::Theme::default(),
            )
            .unwrap(),
        )
        .child(TextArea(field)))
    else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    let seen = signal(None);
    let reader = handle.clone();
    effect(move || seen.set(reader.caret_rect()));
    for _ in 0..3 {
        app.key("Enter").unwrap();
    }
    settle(&mut app);
    let rect = seen.get().unwrap();
    let ime = app.ime_area().unwrap();
    assert!(
        (rect.origin.y - ime.origin.y).abs() < 0.5,
        "{rect:?} {ime:?}"
    );
    let frames = app.frames();
    settle(&mut app);
    let quiet = app.frames();
    settle(&mut app);
    assert_eq!(
        app.frames() - quiet,
        quiet - frames,
        "a resting caret schedules nothing"
    );
    assert!(!app.needs_frame());
}

/// App with a pasting field, the contents its hook saw, and its clipboard.
type PasteApp = (
    HeadlessApp,
    Rc<RefCell<Vec<PasteContent>>>,
    Rc<MemoryClipboard>,
);

/// Mounts an area whose paste hook logs the content and returns `handled`.
fn paste_area(platform: TextPlatform, handled: bool) -> Option<PasteApp> {
    let log = Rc::new(RefCell::new(Vec::new()));
    let write = Rc::clone(&log);
    let mut app = area(TextAreaProps::builder().platform(platform).on_paste(
        move |content: &PasteContent| {
            write.borrow_mut().push(content.clone());
            handled
        },
    ))?;
    let clipboard = Rc::new(MemoryClipboard::new());
    app.tree_mut().set_clipboard(clipboard.clone());
    Some((app, log, clipboard))
}

#[test]
fn paste_hook_receives_an_image_on_every_platform() {
    for (platform, command) in PLATFORMS {
        let Some((mut app, log, clipboard)) = paste_area(platform, true) else {
            return;
        };
        let image = Image::new(2, 1, vec![9; 8]);
        clipboard.write_image(&image);
        app.key_with("v", command).unwrap();
        let expected = PasteContent {
            image: Some(image),
            ..PasteContent::default()
        };
        assert_eq!(*log.borrow(), [expected], "{platform:?}");
        assert_eq!(value(&mut app), "");
    }
}

#[test]
fn paste_hook_decides_about_the_text() {
    for (handled, expected) in [(true, ""), (false, "notes.txt")] {
        let Some((mut app, log, clipboard)) = paste_area(TextPlatform::Linux, handled) else {
            return;
        };
        let files = vec![PathBuf::from("/tmp/notes.txt")];
        let icon = Image::new(1, 1, vec![0; 4]);
        clipboard.set_content(Some(String::from("notes.txt")), Some(icon), files.clone());
        app.key_with("v", CTRL).unwrap();
        assert_eq!(value(&mut app), expected);
        let content = log.borrow()[0].clone();
        assert_eq!(content.text.as_deref(), Some("notes.txt"));
        assert_eq!(content.files, files);
        assert_eq!(content.image, None, "the icon of a file is no image paste");
    }
}

#[test]
fn readonly_field_skips_the_paste_hook() {
    let (pastes, paste) = counter();
    let Some(mut app) = area(
        TextAreaProps::builder()
            .platform(TextPlatform::Linux)
            .readonly(true)
            .on_paste(move |_: &PasteContent| {
                paste();
                true
            }),
    ) else {
        return;
    };
    app.tree().clipboard().write("text");
    app.key_with("v", CTRL).unwrap();
    assert_eq!(pastes.get(), 0);
}

fn field_node(app: &mut HeadlessApp) -> rui_core::tree::NodeId {
    app.query_one(&Query::by_test_id("field"))
        .unwrap()
        .node_id()
}

#[test]
fn access_set_value_replaces_the_whole_value() {
    let Some(mut app) = app(div().child(TextInput(
        TextInputProps::builder()
            .test_id("field")
            .default_value("abc")
            .build(),
    ))) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    // Caret at the start: an insert would produce "xyzabc".
    app.key("Home").unwrap();
    let id = field_node(&mut app);
    assert!(
        app.tree_mut()
            .access_action(id, AccessAction::SetValue(String::from("xyz")))
    );
    settle(&mut app);
    assert_eq!(value(&mut app), "xyz");
    let field = app.query_one(&Query::by_test_id("field")).unwrap();
    assert_eq!(
        field.text_selection,
        Some((3, 3)),
        "the caret rests at the end of the new value"
    );
}

#[test]
fn access_set_value_is_one_undo_step() {
    let Some(mut app) = app(div().child(TextInput(
        TextInputProps::builder()
            .test_id("field")
            .platform(TextPlatform::Linux)
            .default_value("abc")
            .build(),
    ))) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    let id = field_node(&mut app);
    app.tree_mut()
        .access_action(id, AccessAction::SetValue(String::from("xyz")));
    settle(&mut app);
    assert_eq!(value(&mut app), "xyz");
    app.key_with("z", CTRL).unwrap();
    assert_eq!(value(&mut app), "abc", "one undo restores the old value");
}

#[test]
fn access_set_value_respects_max_length() {
    let Some(mut app) = app(div().child(TextInput(
        TextInputProps::builder()
            .test_id("field")
            .default_value("abc")
            .max_length(5)
            .build(),
    ))) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    let id = field_node(&mut app);
    app.tree_mut()
        .access_action(id, AccessAction::SetValue(String::from("xyzuvw")));
    settle(&mut app);
    assert_eq!(value(&mut app), "xyzuv");
}

#[test]
fn access_set_value_respects_readonly_and_disabled() {
    let Some(mut readonly_app) = app(div().child(TextInput(
        TextInputProps::builder()
            .test_id("field")
            .default_value("abc")
            .readonly(true)
            .build(),
    ))) else {
        return;
    };
    let id = field_node(&mut readonly_app);
    readonly_app
        .tree_mut()
        .access_action(id, AccessAction::SetValue(String::from("xyz")));
    settle(&mut readonly_app);
    assert_eq!(
        value(&mut readonly_app),
        "abc",
        "a read-only field rejects the value"
    );

    let Some(mut disabled_app) = app(div().child(TextInput(
        TextInputProps::builder()
            .test_id("field")
            .default_value("abc")
            .disabled(true)
            .build(),
    ))) else {
        return;
    };
    let id = field_node(&mut disabled_app);
    disabled_app
        .tree_mut()
        .access_action(id, AccessAction::SetValue(String::from("xyz")));
    settle(&mut disabled_app);
    assert_eq!(
        value(&mut disabled_app),
        "abc",
        "a disabled field rejects the value"
    );
}

#[test]
fn access_set_value_notifies_and_follows_the_controlled_value() {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&changes);
    let Some(mut rejecting_app) = app(div().child(TextInput(
        TextInputProps::builder()
            .test_id("field")
            .value(signal(String::from("abc")))
            .on_change(move |text: String| log.borrow_mut().push(text))
            .build(),
    ))) else {
        return;
    };
    rejecting_app.click(Query::by_test_id("field")).unwrap();
    let id = field_node(&mut rejecting_app);
    rejecting_app
        .tree_mut()
        .access_action(id, AccessAction::SetValue(String::from("xyz")));
    settle(&mut rejecting_app);
    assert_eq!(
        *changes.borrow(),
        [String::from("xyz")],
        "on_change reports the new value"
    );
    assert_eq!(
        value(&mut rejecting_app),
        "abc",
        "an owner that rejects the change keeps its value"
    );

    let prescribed = signal(String::from("abc"));
    let target = prescribed;
    let Some(mut accepting_app) = app(div().child(TextInput(
        TextInputProps::builder()
            .test_id("field")
            .value(prescribed)
            .on_change(move |text: String| target.set(text))
            .build(),
    ))) else {
        return;
    };
    accepting_app.click(Query::by_test_id("field")).unwrap();
    let id = field_node(&mut accepting_app);
    accepting_app
        .tree_mut()
        .access_action(id, AccessAction::SetValue(String::from("xyz")));
    settle(&mut accepting_app);
    assert_eq!(
        value(&mut accepting_app),
        "xyz",
        "an owner that accepts the change sees it"
    );
}

#[test]
fn reactive_placeholder_repaints_the_field() {
    let placeholder = signal(String::from("Type a long placeholder text"));
    let target = placeholder;
    let Some(mut app) = app(div().child(TextInput(
        TextInputProps::builder()
            .test_id("field")
            .placeholder(target)
            .build(),
    ))) else {
        return;
    };
    settle(&mut app);
    let before = app.screenshot().unwrap();

    // A shorter placeholder changes the painted pixels.
    placeholder.set(String::from("X"));
    settle(&mut app);
    let after = app.screenshot().unwrap();

    assert_eq!(before.width, after.width);
    assert_eq!(before.height, after.height);
    assert_ne!(
        before.data, after.data,
        "a reactive placeholder change must repaint the field"
    );
}

#[test]
fn access_set_value_replaces_value_and_clears_preedit() {
    let Some(mut app) = app(div().child(TextInput(
        TextInputProps::builder()
            .test_id("field")
            .default_value("abc")
            .build(),
    ))) else {
        return;
    };
    app.click(Query::by_test_id("field")).unwrap();
    // An IME composition is active when the assistive technology sets the value.
    app.input(preedit("xy")).unwrap();
    let id = field_node(&mut app);
    app.tree_mut()
        .access_action(id, AccessAction::SetValue(String::from("xyz")));
    settle(&mut app);
    assert_eq!(
        value(&mut app),
        "xyz",
        "SetValue replaces the whole value, preedit included"
    );
    // No composition is left over: a following commit inserts at the caret.
    app.input(commit("!")).unwrap();
    assert_eq!(value(&mut app), "xyz!");
}
