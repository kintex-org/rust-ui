//! Integration tests for application-wide keyboard shortcuts.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rui_core::access::AccessRole;
use rui_core::events::{Event, ImeEvent, InputEvent, Key, KeyEvent, KeyState, Modifiers, NamedKey};
use rui_core::overlay::Portal;
use rui_core::reactive::signal;
use rui_core::shortcut::{
    Shortcut, ShortcutCtx, ShortcutError, ShortcutHandle, TextPlatform, use_shortcut,
};
use rui_core::traits::{MenuEntry, WindowCommand};
use rui_core::tree::UiTree;
use rui_core::view::{For, NodeRef, Show, SourceLocation, component, div, text};

fn modifiers(platform: TextPlatform, shift: bool) -> Modifiers {
    Modifiers {
        shift,
        control: !matches!(platform, TextPlatform::MacOs),
        alt: false,
        meta: matches!(platform, TextPlatform::MacOs),
        caps_lock: false,
    }
}

fn modifiers_with(control: bool, alt: bool, shift: bool, meta: bool) -> Modifiers {
    Modifiers {
        shift,
        control,
        alt,
        meta,
        caps_lock: false,
    }
}

fn key_event(key: Key, modifiers: Modifiers) -> InputEvent {
    key_event_full(key.clone(), key, modifiers, None, false, false)
}

fn key_event_full(
    key: Key,
    physical_key: Key,
    modifiers: Modifiers,
    text: Option<&str>,
    repeat: bool,
    is_composing: bool,
) -> InputEvent {
    let mut event = KeyEvent::new(key, KeyState::Pressed).with_physical_key(physical_key);
    event.modifiers = modifiers;
    event.text = text.map(str::to_string);
    event.repeat = repeat;
    event.is_composing = is_composing;
    InputEvent::Key(event)
}

fn key_event_without_modifiers(
    key: Key,
    key_without_modifiers: Key,
    physical_key: Key,
    modifiers: Modifiers,
    text: Option<&str>,
) -> InputEvent {
    let mut event = KeyEvent::new(key, KeyState::Pressed)
        .with_physical_key(physical_key)
        .with_key_without_modifiers(key_without_modifiers);
    event.modifiers = modifiers;
    event.text = text.map(str::to_string);
    InputEvent::Key(event)
}

fn flush(tree: &mut UiTree) {
    tree.handle_event(InputEvent::ModifiersChanged(Modifiers::NONE));
}

fn mount_shortcut<F>(shortcut: Shortcut, handler: F) -> UiTree
where
    F: for<'a> FnMut(&mut ShortcutCtx<'a>) -> bool + 'static,
{
    let mut tree = UiTree::new();
    tree.mount_view(component(
        "ShortcutFixture",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            let _registration = use_shortcut(shortcut, handler);
            div()
        },
    ));
    tree
}

#[test]
fn parsing_resolves_platform_modifiers_and_errors_name_the_bad_part() {
    let mac = Shortcut::parse_for("CmdOrCtrl+K", TextPlatform::MacOs).unwrap();
    let linux = Shortcut::parse_for("CmdOrCtrl+K", TextPlatform::Linux).unwrap();
    let windows = Shortcut::parse_for("CmdOrCtrl+K", TextPlatform::Windows).unwrap();
    assert_ne!(mac, linux);
    assert_ne!(mac, windows);
    assert_eq!(linux, windows);
    assert_eq!(mac.label_for(TextPlatform::MacOs), "⌘K");
    assert_eq!(linux.label_for(TextPlatform::Linux), "Ctrl+K");

    let default = Shortcut::parse("CmdOrCtrl+K").unwrap();
    let target = TextPlatform::default();
    assert_eq!(default.label(), default.label_for(target));
    let fired = Rc::new(Cell::new(false));
    let flag = Rc::clone(&fired);
    let mut tree = mount_shortcut(default, move |_cx| {
        flag.set(true);
        true
    });
    assert!(tree.handle_event(key_event(
        Key::Character(String::from("k")),
        modifiers(target, false)
    )));
    assert!(fired.get());

    assert_eq!(Shortcut::parse("Alt+T").unwrap().menu_shortcut(), "Alt+T");
    assert_eq!(
        Shortcut::parse("Shift+F5").unwrap().menu_shortcut(),
        "Shift+F5"
    );
    assert_eq!(Shortcut::parse("Escape").unwrap().menu_shortcut(), "Escape");
    assert_eq!(Shortcut::parse("").unwrap_err(), ShortcutError::Empty);
    assert_eq!(
        Shortcut::parse("Ctrl+").unwrap_err(),
        ShortcutError::EmptyToken {
            input: String::from("Ctrl+")
        }
    );
    assert_eq!(
        Shortcut::parse("Ctrl++").unwrap_err(),
        ShortcutError::EmptyToken {
            input: String::from("Ctrl++")
        }
    );
    assert_eq!(
        Shortcut::parse("Ctrl+Nope+K").unwrap_err(),
        ShortcutError::UnknownModifier {
            token: String::from("Nope")
        }
    );
    assert_eq!(
        Shortcut::parse("NotAKey").unwrap_err(),
        ShortcutError::UnknownKey {
            token: String::from("NotAKey")
        }
    );
    assert_eq!(
        Shortcut::parse("CmdOrCtrl+Plus").unwrap_err(),
        ShortcutError::UnknownKey {
            token: String::from("Plus")
        }
    );
    assert_eq!(
        Shortcut::parse_for("CmdOrCtrl+Minus", TextPlatform::Linux)
            .unwrap()
            .menu_shortcut(),
        "Ctrl+-"
    );
    assert_eq!(
        Shortcut::parse_for("CmdOrCtrl+=", TextPlatform::Linux)
            .unwrap()
            .menu_shortcut(),
        "Ctrl+="
    );
    assert_eq!(
        Shortcut::parse("Ctrl+Shift+C+A").unwrap_err(),
        ShortcutError::UnknownModifier {
            token: String::from("C")
        }
    );
}

#[test]
fn menu_shortcut_form_matches_menu_entry_syntax() {
    let mac = Shortcut::parse_for("CmdOrCtrl+Shift+K", TextPlatform::MacOs).unwrap();
    assert_eq!(mac.menu_shortcut(), "Cmd+Shift+K");
    let linux = Shortcut::parse_for("CmdOrCtrl+Shift+K", TextPlatform::Linux).unwrap();
    assert_eq!(linux.menu_shortcut(), "Ctrl+Shift+K");
    assert_eq!(
        Shortcut::parse_for("CmdOrCtrl+Shift+/", TextPlatform::Linux)
            .unwrap()
            .menu_shortcut(),
        "Ctrl+Shift+/"
    );
    assert_eq!(
        Shortcut::parse_for("KeyX", TextPlatform::MacOs)
            .unwrap()
            .menu_shortcut(),
        "X"
    );
    let entry = MenuEntry::Item {
        id: String::from("palette"),
        label: String::from("Command palette"),
        enabled: true,
        checked: false,
        shortcut: Some(mac.menu_shortcut()),
    };
    assert!(matches!(
        entry,
        MenuEntry::Item { shortcut: Some(ref text), .. } if text == "Cmd+Shift+K"
    ));
}

#[test]
fn labels_parts_and_spoken_text_follow_platform_conventions() {
    let mac = Shortcut::parse_for("Ctrl+Alt+Shift+Cmd+K", TextPlatform::MacOs).unwrap();
    assert_eq!(mac.label_for(TextPlatform::MacOs), "⌃⌥⇧⌘K");
    assert_eq!(
        mac.parts_for(TextPlatform::MacOs),
        vec!["⌃", "⌥", "⇧", "⌘", "K"]
    );
    assert_eq!(
        mac.spoken_label_for(TextPlatform::MacOs),
        "Control Option Shift Command K"
    );

    let other = Shortcut::parse_for("Ctrl+Alt+Shift+K", TextPlatform::Linux).unwrap();
    assert_eq!(other.label_for(TextPlatform::Linux), "Ctrl+Alt+Shift+K");
    assert_eq!(
        other.parts_for(TextPlatform::Windows),
        vec!["Ctrl", "Alt", "Shift", "K"]
    );
    assert_eq!(
        other.spoken_label_for(TextPlatform::Linux),
        "Control Alt Shift K"
    );

    let command_k = Shortcut::parse_for("CmdOrCtrl+K", TextPlatform::MacOs).unwrap();
    assert_eq!(command_k.spoken_label_for(TextPlatform::MacOs), "Command K");
    let control_k = Shortcut::parse_for("CmdOrCtrl+K", TextPlatform::Linux).unwrap();
    assert_eq!(control_k.spoken_label_for(TextPlatform::Linux), "Control K");

    let named = Shortcut::parse_for("Ctrl+Enter", TextPlatform::MacOs).unwrap();
    assert_eq!(named.parts_for(TextPlatform::MacOs), vec!["⌃", "↩"]);
    assert_eq!(
        Shortcut::parse_for("Ctrl+Escape", TextPlatform::MacOs)
            .unwrap()
            .parts_for(TextPlatform::MacOs),
        vec!["⌃", "⎋"]
    );
    assert_eq!(
        Shortcut::parse_for("Ctrl+ArrowUp", TextPlatform::Linux)
            .unwrap()
            .label_for(TextPlatform::Linux),
        "Ctrl+↑"
    );
    assert_eq!(
        Shortcut::parse_for("Ctrl+ArrowUp", TextPlatform::Linux)
            .unwrap()
            .spoken_label_for(TextPlatform::Linux),
        "Control Up Arrow"
    );
    assert_eq!(
        Shortcut::parse_for("Enter", TextPlatform::Linux)
            .unwrap()
            .label_for(TextPlatform::Linux),
        "Enter"
    );
    assert_eq!(
        Shortcut::parse_for("Escape", TextPlatform::Linux)
            .unwrap()
            .label_for(TextPlatform::Linux),
        "Esc"
    );
    assert_eq!(
        Shortcut::parse_for("Shift+K", TextPlatform::MacOs)
            .unwrap()
            .parts_for(TextPlatform::MacOs),
        vec!["⇧", "K"]
    );

    let meta = Shortcut::parse_for("Meta+K", TextPlatform::Linux).unwrap();
    assert_eq!(meta.parts_for(TextPlatform::Windows), vec!["Win", "K"]);
    assert_eq!(meta.spoken_label_for(TextPlatform::Windows), "Windows K");
    assert_eq!(meta.parts_for(TextPlatform::Linux), vec!["Super", "K"]);
    assert_eq!(meta.spoken_label_for(TextPlatform::Linux), "Super K");
    assert_eq!(meta.parts_for(TextPlatform::MacOs), vec!["⌘", "K"]);
    assert_eq!(meta.spoken_label_for(TextPlatform::MacOs), "Command K");
}

#[test]
fn shortcuts_fire_with_focus_and_without_focus() {
    for platform in [
        TextPlatform::MacOs,
        TextPlatform::Linux,
        TextPlatform::Windows,
    ] {
        let shortcut = Shortcut::parse_for("CmdOrCtrl+K", platform).unwrap();
        let count = Rc::new(Cell::new(0_u32));
        let counter = Rc::clone(&count);
        let mut tree = mount_shortcut(shortcut, move |_cx| {
            counter.set(counter.get() + 1);
            true
        });
        assert!(tree.handle_event(key_event(
            Key::Character(String::from("k")),
            modifiers(platform, false)
        )));
        assert_eq!(count.get(), 1, "fires without focus on {platform:?}");

        let root = tree.root().unwrap();
        tree.focus_mut().focus(root, false);
        assert!(tree.handle_event(key_event(
            Key::Character(String::from("k")),
            modifiers(platform, false)
        )));
        assert_eq!(count.get(), 2, "fires with focus on {platform:?}");
    }
}

#[test]
fn focused_keydown_runs_first_and_prevent_default_suppresses_shortcut() {
    let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let prevent = Rc::new(Cell::new(false));
    let key_log = Rc::clone(&log);
    let prevent_flag = Rc::clone(&prevent);
    let root_ref = NodeRef::new();
    let focus_ref = root_ref.clone();
    let shortcut = Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap();
    let shortcut_log = Rc::clone(&log);
    let mut tree = UiTree::new();
    tree.mount_view(component(
        "FocusedKey",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            use_shortcut(shortcut, move |_cx| {
                shortcut_log.borrow_mut().push("shortcut");
                true
            });
            div()
                .node_ref(root_ref)
                .attr("tabindex", "0")
                .on(Event::KeyDown, move |cx| {
                    key_log.borrow_mut().push("keydown");
                    if prevent_flag.get() {
                        cx.prevent_default();
                    }
                })
        },
    ));
    let target = focus_ref.id().unwrap();
    tree.focus_mut().focus(target, false);

    let press = || {
        key_event(
            Key::Character(String::from("k")),
            modifiers_with(true, false, false, false),
        )
    };
    assert!(tree.handle_event(press()));
    assert_eq!(*log.borrow(), vec!["keydown", "shortcut"]);

    log.borrow_mut().clear();
    prevent.set(true);
    assert!(tree.handle_event(press()));
    assert_eq!(*log.borrow(), vec!["keydown"]);
}

#[test]
fn text_fields_keep_editing_keys_and_block_typing_shortcuts() {
    for platform in [TextPlatform::MacOs, TextPlatform::Linux] {
        let editing = Rc::new(Cell::new(0_u32));
        let shortcut_fired = Rc::new(Cell::new(0_u32));
        let editing_handler = Rc::clone(&editing);
        let fired = Rc::clone(&shortcut_fired);
        let shortcut = Shortcut::parse_for("CmdOrCtrl+A", platform).unwrap();
        let shortcut_c = Shortcut::parse_for("CmdOrCtrl+C", platform).unwrap();
        let shortcut_slash = Shortcut::parse_for("Shift+/", platform).unwrap();
        let shortcut_ctrl_slash = Shortcut::parse_for("CmdOrCtrl+/", platform).unwrap();
        let fired2 = Rc::clone(&shortcut_fired);
        let fired3 = Rc::clone(&shortcut_fired);
        let fired4 = Rc::clone(&shortcut_fired);
        let field_ref = NodeRef::new();
        let focus_ref = field_ref.clone();
        let mut tree = UiTree::new();
        tree.mount_view(component(
            "TextFieldFixture",
            SourceLocation::new("shortcuts.rs", 1, 1),
            move || {
                let field_ref = field_ref.clone();
                use_shortcut(shortcut, move |_cx| {
                    fired.set(fired.get() + 1);
                    true
                });
                use_shortcut(shortcut_c, move |_cx| {
                    fired2.set(fired2.get() + 1);
                    true
                });
                use_shortcut(shortcut_slash, move |_cx| {
                    fired3.set(fired3.get() + 1);
                    true
                });
                use_shortcut(shortcut_ctrl_slash, move |_cx| {
                    fired4.set(fired4.get() + 1);
                    true
                });
                div()
                    .node_ref(field_ref)
                    .role(AccessRole::TextInput)
                    .attr("tabindex", "0")
                    .on(Event::KeyDown, move |cx| {
                        let InputEvent::Key(key) = cx.input() else {
                            return;
                        };
                        let is_edit = matches!(
                            key.key,
                            Key::Named(
                                NamedKey::ArrowLeft
                                    | NamedKey::ArrowRight
                                    | NamedKey::ArrowUp
                                    | NamedKey::ArrowDown
                            )
                        ) || (matches!(&key.key, Key::Character(character) if matches!(character.as_str(), "a" | "c" | "x" | "v" | "z"))
                            && (key.modifiers.control || key.modifiers.meta));
                        if is_edit {
                            editing_handler.set(editing_handler.get() + 1);
                            cx.prevent_default();
                        }
                    })
            },
        ));
        let field = focus_ref.id().unwrap();
        tree.focus_mut().focus(field, false);

        let command_mod = modifiers(platform, false);
        for (index, character) in ["a", "c", "x", "v", "z"].into_iter().enumerate() {
            assert!(tree.handle_event(key_event(
                Key::Character(String::from(character)),
                command_mod
            )));
            assert_eq!(editing.get() as usize, index + 1);
            assert_eq!(
                shortcut_fired.get(),
                0,
                "Cmd/Ctrl+{character} stays with the field"
            );
        }
        for (index, arrow) in [
            NamedKey::ArrowLeft,
            NamedKey::ArrowRight,
            NamedKey::ArrowUp,
            NamedKey::ArrowDown,
        ]
        .into_iter()
        .enumerate()
        {
            assert!(tree.handle_event(key_event(Key::Named(arrow), Modifiers::NONE)));
            assert_eq!(editing.get() as usize, 5 + index + 1);
        }

        // Typing shortcuts without Command/Control/Alt do not fire in a field.
        assert!(tree.handle_event(key_event(
            Key::Character(String::from("?")),
            Modifiers::new(true, false, false, false)
        )));
        assert_eq!(shortcut_fired.get(), 0);
        assert!(tree.handle_event(key_event(Key::Character(String::from("/")), command_mod)));
        assert_eq!(shortcut_fired.get(), 1, "Ctrl/Cmd+/ still fires");

        // Alt+T keeps working on macOS even when it produces text.
        if platform == TextPlatform::MacOs {
            let alt_t = Shortcut::parse_for("Alt+T", TextPlatform::MacOs).unwrap();
            let alt_fired = Rc::new(Cell::new(false));
            let flag = Rc::clone(&alt_fired);
            let field_ref = NodeRef::new();
            let focus_ref = field_ref.clone();
            let mut alt_tree = UiTree::new();
            alt_tree.mount_view(component(
                "AltTextField",
                SourceLocation::new("shortcuts.rs", 1, 1),
                move || {
                    use_shortcut(alt_t, move |_cx| {
                        flag.set(true);
                        true
                    });
                    div()
                        .node_ref(field_ref.clone())
                        .role(AccessRole::TextInput)
                        .attr("tabindex", "0")
                },
            ));
            let field = focus_ref.id().unwrap();
            alt_tree.focus_mut().focus(field, false);
            alt_tree.handle_event(key_event_full(
                Key::Character(String::from("†")),
                Key::Character(String::from("t")),
                modifiers_with(false, true, false, false),
                Some("†"),
                false,
                false,
            ));
            assert!(alt_fired.get(), "Option+T fires on macOS despite text");
        }
    }
}

#[test]
fn altgr_and_ime_composition_rules_for_shortcuts() {
    let fired = Rc::new(Cell::new(0_u32));
    let flag = Rc::clone(&fired);
    let shortcut = Shortcut::parse_for("Ctrl+Alt+K", TextPlatform::Linux).unwrap();
    let mut tree = mount_shortcut(shortcut, move |_cx| {
        flag.set(flag.get() + 1);
        true
    });
    let altgr = modifiers_with(true, true, false, false);
    tree.handle_event(key_event_full(
        Key::Character(String::from("k")),
        Key::Character(String::from("k")),
        altgr,
        Some("@"),
        false,
        false,
    ));
    let target = TextPlatform::default();
    let mut expected = if target == TextPlatform::MacOs {
        assert_eq!(
            fired.get(),
            1,
            "macOS has no AltGr: Ctrl+Option+text still fires shortcuts"
        );
        1
    } else {
        assert_eq!(fired.get(), 0, "Ctrl+Alt with produced text is AltGr");
        0
    };
    // Control characters do not count as AltGr text on any platform.
    tree.handle_event(key_event_full(
        Key::Character(String::from("k")),
        Key::Character(String::from("k")),
        altgr,
        Some("\u{1}"),
        false,
        false,
    ));
    expected += 1;
    assert_eq!(
        fired.get(),
        expected,
        "control characters are not treated as AltGr text"
    );
    tree.handle_event(key_event_full(
        Key::Character(String::from("k")),
        Key::Character(String::from("k")),
        altgr,
        None,
        false,
        false,
    ));
    expected += 1;
    assert_eq!(
        fired.get(),
        expected,
        "Ctrl+Alt without text can still be a shortcut"
    );

    let composing = Rc::new(Cell::new(0_u32));
    let composing_flag = Rc::clone(&composing);
    let cmd_k = Shortcut::parse_for("CmdOrCtrl+K", TextPlatform::MacOs).unwrap();
    let mut tree = mount_shortcut(cmd_k, move |_cx| {
        composing_flag.set(composing_flag.get() + 1);
        true
    });
    let root = tree.root().unwrap();
    tree.focus_mut().focus(root, false);
    tree.handle_event(key_event_full(
        Key::Character(String::from("k")),
        Key::Character(String::from("k")),
        modifiers(TextPlatform::MacOs, false),
        None,
        false,
        true,
    ));
    assert_eq!(composing.get(), 0, "is_composing blocks shortcuts");

    tree.handle_event(InputEvent::Ime(ImeEvent::Preedit {
        text: String::from("に"),
        cursor: Some(3..3),
    }));
    tree.handle_event(key_event_full(
        Key::Character(String::from("k")),
        Key::Character(String::from("k")),
        modifiers(TextPlatform::MacOs, false),
        None,
        false,
        false,
    ));
    assert_eq!(
        composing.get(),
        0,
        "an active tree composition blocks shortcuts"
    );
    tree.handle_event(InputEvent::Ime(ImeEvent::Commit(String::from("日本"))));
    tree.handle_event(key_event_full(
        Key::Character(String::from("k")),
        Key::Character(String::from("k")),
        modifiers(TextPlatform::MacOs, false),
        None,
        false,
        false,
    ));
    assert_eq!(composing.get(), 1, "shortcuts resume after composition");
}

#[test]
fn repeats_are_ignored_unless_registered() {
    let fired = Rc::new(Cell::new(0_u32));
    let flag = Rc::clone(&fired);
    let shortcut = Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap();
    let mut tree = mount_shortcut(shortcut, move |_cx| {
        flag.set(flag.get() + 1);
        true
    });
    let repeat = || {
        key_event_full(
            Key::Character(String::from("k")),
            Key::Character(String::from("k")),
            modifiers(TextPlatform::Linux, false),
            Some("k"),
            true,
            false,
        )
    };
    tree.handle_event(repeat());
    assert_eq!(fired.get(), 0);

    let repeated = Rc::new(Cell::new(0_u32));
    let repeated_flag = Rc::clone(&repeated);
    let shortcut = Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap();
    let mut tree = UiTree::new();
    tree.mount_view(component(
        "RepeatShortcut",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            let _registration = use_shortcut(shortcut, move |_cx| {
                repeated_flag.set(repeated_flag.get() + 1);
                true
            })
            .repeat(true);
            div()
        },
    ));
    tree.handle_event(repeat());
    assert_eq!(repeated.get(), 1);
}

#[test]
fn fired_shortcut_counts_as_handled_and_skips_defaults() {
    let tab_fired = Rc::new(Cell::new(false));
    let flag = Rc::clone(&tab_fired);
    let mut tree = UiTree::new();
    let first_ref = NodeRef::new();
    let second_ref = NodeRef::new();
    let first_ref_for = first_ref.clone();
    let second_ref_for = second_ref.clone();
    let tab = Shortcut::parse("Tab").unwrap();
    tree.mount_view(component(
        "TabShortcut",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            use_shortcut(tab, move |_cx| {
                flag.set(true);
                true
            });
            div()
                .child(div().attr("tabindex", "0").node_ref(first_ref_for))
                .child(div().attr("tabindex", "0").node_ref(second_ref_for))
        },
    ));
    let first = first_ref.id().unwrap();
    tree.focus_mut().focus(first, false);
    assert!(tree.handle_event(key_event(Key::Named(NamedKey::Tab), Modifiers::NONE)));
    assert!(tab_fired.get());
    assert_eq!(
        tree.focus().focused(),
        Some(first),
        "Tab did not move focus"
    );

    let typed = Rc::new(Cell::new(false));
    let typed_flag = Rc::clone(&typed);
    let typed_fired = Rc::new(Cell::new(false));
    let typed_fired_flag = Rc::clone(&typed_fired);
    let slash = Shortcut::parse("/").unwrap();
    let mut tree = UiTree::new();
    let root = tree.mount_view(component(
        "TypingShortcut",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            use_shortcut(slash, move |_cx| {
                typed_fired_flag.set(true);
                true
            });
            div().on(Event::TextInput, move |_cx| {
                typed_flag.set(true);
            })
        },
    ));
    tree.focus_mut().focus(root, false);
    assert!(tree.handle_event(key_event_full(
        Key::Character(String::from("/")),
        Key::Character(String::from("/")),
        Modifiers::NONE,
        Some("/"),
        false,
        false,
    )));
    assert!(typed_fired.get());
    assert!(!typed.get(), "TextInput default did not run");

    let link_clicked = Rc::new(Cell::new(false));
    let click_flag = Rc::clone(&link_clicked);
    let enter_fired = Rc::new(Cell::new(false));
    let enter_flag = Rc::clone(&enter_fired);
    let enter = Shortcut::parse("Enter").unwrap();
    let mut tree = UiTree::new();
    let root = tree.mount_view(component(
        "EnterShortcut",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            use_shortcut(enter, move |_cx| {
                enter_flag.set(true);
                true
            });
            div()
                .attr("tabindex", "0")
                .role(AccessRole::Link)
                .on(Event::Click, move |_cx| click_flag.set(true))
        },
    ));
    tree.focus_mut().focus(root, false);
    assert!(tree.handle_event(key_event(Key::Named(NamedKey::Enter), Modifiers::NONE)));
    assert!(enter_fired.get());
    assert!(!link_clicked.get(), "link activation did not run");
}

#[test]
fn overlay_escape_wins_over_an_app_wide_escape_shortcut() {
    let dismissed = Rc::new(Cell::new(false));
    let dismissed_flag = Rc::clone(&dismissed);
    let fired = Rc::new(Cell::new(false));
    let fired_flag = Rc::clone(&fired);
    let escape = Shortcut::parse("Escape").unwrap();
    let mut tree = UiTree::new();
    tree.mount_view(component(
        "OverlayEscape",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            use_shortcut(escape, move |_cx| {
                fired_flag.set(true);
                true
            });
            div().child(
                Portal::new()
                    .test_id("layer")
                    .on_dismiss(move |_reason| dismissed_flag.set(true))
                    .child(div()),
            )
        },
    ));
    assert!(tree.handle_event(key_event(Key::Named(NamedKey::Escape), Modifiers::NONE)));
    assert!(dismissed.get(), "the open overlay handles Escape first");
    assert!(!fired.get(), "the app-wide Escape shortcut did not fire");

    let blocked = Rc::new(Cell::new(false));
    let blocked_flag = Rc::clone(&blocked);
    let fired = Rc::new(Cell::new(false));
    let fired_flag = Rc::clone(&fired);
    let escape = Shortcut::parse("Escape").unwrap();
    let mut tree = UiTree::new();
    tree.mount_view(component(
        "NonDismissableOverlayEscape",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            use_shortcut(escape, move |_cx| {
                fired_flag.set(true);
                true
            });
            div().child(
                Portal::new()
                    .dismiss_on_escape(false)
                    .on_dismiss(move |_reason| blocked_flag.set(true))
                    .child(div()),
            )
        },
    ));
    assert!(tree.handle_event(key_event(Key::Named(NamedKey::Escape), Modifiers::NONE)));
    assert!(!blocked.get(), "the overlay did not dismiss");
    assert!(
        fired.get(),
        "a non-modal overlay without Escape dismissal lets the shortcut fire"
    );

    let blocked = Rc::new(Cell::new(false));
    let blocked_flag = Rc::clone(&blocked);
    let fired = Rc::new(Cell::new(false));
    let fired_flag = Rc::clone(&fired);
    let escape = Shortcut::parse("Escape").unwrap();
    let mut tree = UiTree::new();
    tree.mount_view(component(
        "ModalWithoutEscapeDismissal",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            use_shortcut(escape, move |_cx| {
                fired_flag.set(true);
                true
            });
            div().child(
                Portal::new()
                    .modal(true)
                    .dismiss_on_escape(false)
                    .on_dismiss(move |_reason| blocked_flag.set(true))
                    .child(div().attr("tabindex", "0")),
            )
        },
    ));
    tree.handle_event(key_event(Key::Named(NamedKey::Escape), Modifiers::NONE));
    assert!(!blocked.get());
    assert!(
        !fired.get(),
        "a modal dialog without Escape dismissal still blocks outside shortcuts"
    );

    let fired = Rc::new(Cell::new(false));
    let fired_flag = Rc::clone(&fired);
    let escape = Shortcut::parse("Escape").unwrap();
    let mut tree = mount_shortcut(escape, move |_cx| {
        fired_flag.set(true);
        true
    });
    assert!(tree.handle_event(key_event(Key::Named(NamedKey::Escape), Modifiers::NONE)));
    assert!(fired.get(), "without an overlay the shortcut fires");
}

#[test]
fn newest_enabled_registration_wins_and_can_decline() {
    let order = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let decline = Rc::new(Cell::new(false));
    let enabled = signal(true);
    let order_a = Rc::clone(&order);
    let order_b = Rc::clone(&order);
    let decline_b = Rc::clone(&decline);
    let shortcut = Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap();
    let mut tree = UiTree::new();
    tree.mount_view(component(
        "ShortcutPriority",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            use_shortcut(shortcut, move |_cx| {
                order_a.borrow_mut().push("old");
                true
            });
            let _newer = use_shortcut(shortcut, move |_cx| {
                order_b.borrow_mut().push("new");
                !decline_b.get()
            })
            .enabled(enabled);
            div()
        },
    ));
    let press = || {
        key_event(
            Key::Character(String::from("k")),
            modifiers(TextPlatform::Linux, false),
        )
    };

    tree.handle_event(press());
    assert_eq!(*order.borrow(), vec!["new"]);

    order.borrow_mut().clear();
    decline.set(true);
    tree.handle_event(press());
    assert_eq!(*order.borrow(), vec!["new", "old"]);

    order.borrow_mut().clear();
    decline.set(false);
    enabled.set(false);
    tree.handle_event(press());
    assert_eq!(*order.borrow(), vec!["old"]);

    order.borrow_mut().clear();
    enabled.set(true);
    tree.handle_event(press());
    assert_eq!(*order.borrow(), vec!["new"]);
}

#[test]
fn modal_dialog_blocks_outside_shortcuts_with_opt_in() {
    let open = signal(true);
    let outside = Rc::new(Cell::new(0_u32));
    let allowed = Rc::new(Cell::new(0_u32));
    let inside = Rc::new(Cell::new(0_u32));
    let outside_flag = Rc::clone(&outside);
    let allowed_flag = Rc::clone(&allowed);
    let inside_flag = Rc::clone(&inside);
    let outside_shortcut = Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap();
    let allowed_shortcut = Shortcut::parse_for("Ctrl+B", TextPlatform::Linux).unwrap();
    let inside_shortcut = Shortcut::parse_for("Ctrl+J", TextPlatform::Linux).unwrap();
    let mut tree = UiTree::new();
    tree.mount_view(component(
        "ModalShortcuts",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            use_shortcut(outside_shortcut, move |_cx| {
                outside_flag.set(outside_flag.get() + 1);
                true
            });
            use_shortcut(allowed_shortcut, move |_cx| {
                allowed_flag.set(allowed_flag.get() + 1);
                true
            })
            .allow_in_modal(true);
            let open = open;
            div().child(Show::new(
                open,
                move || {
                    let inside_shortcut = inside_shortcut;
                    let inside_flag = Rc::clone(&inside_flag);
                    Portal::new().modal(true).test_id("modal").child(component(
                        "InsideModal",
                        SourceLocation::new("shortcuts.rs", 2, 1),
                        move || {
                            use_shortcut(inside_shortcut, move |_cx| {
                                inside_flag.set(inside_flag.get() + 1);
                                true
                            });
                            div().attr("tabindex", "0").child(text("inside"))
                        },
                    ))
                },
                || (),
            ))
        },
    ));
    let control = modifiers(TextPlatform::Linux, false);
    let press = |tree: &mut UiTree, character: &str| {
        tree.handle_event(key_event(Key::Character(String::from(character)), control))
    };

    press(&mut tree, "k");
    assert_eq!(outside.get(), 0, "outside shortcut blocked by modal");
    press(&mut tree, "b");
    assert_eq!(allowed.get(), 1, "opt-in shortcut fires in modal");
    press(&mut tree, "j");
    assert_eq!(inside.get(), 1, "shortcut inside modal fires");

    open.set(false);
    flush(&mut tree);
    press(&mut tree, "k");
    assert_eq!(
        outside.get(),
        1,
        "outside shortcut returns after modal closes"
    );
    press(&mut tree, "j");
    assert_eq!(
        inside.get(),
        1,
        "modal shortcut was removed with its component"
    );
}

#[test]
fn matching_handles_shift_caps_lock_and_layouts() {
    let caseless = Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap();
    let caseless_fired = Rc::new(Cell::new(0_u32));
    let flag = Rc::clone(&caseless_fired);
    let mut tree = mount_shortcut(caseless, move |_cx| {
        flag.set(flag.get() + 1);
        true
    });
    let mut caps = modifiers(TextPlatform::Linux, false);
    caps.caps_lock = true;
    tree.handle_event(key_event(Key::Character(String::from("K")), caps));
    assert_eq!(caseless_fired.get(), 1, "Caps Lock does not matter");

    let shifted = Shortcut::parse_for("Shift+K", TextPlatform::Linux).unwrap();
    let shifted_fired = Rc::new(Cell::new(0_u32));
    let flag = Rc::clone(&shifted_fired);
    let mut tree = mount_shortcut(shifted, move |_cx| {
        flag.set(flag.get() + 1);
        true
    });
    tree.handle_event(key_event(
        Key::Character(String::from("K")),
        modifiers_with(false, false, true, false),
    ));
    assert_eq!(shifted_fired.get(), 1, "Shift+K arrives as K");
    tree.handle_event(key_event(
        Key::Character(String::from("k")),
        modifiers_with(false, false, false, false),
    ));
    assert_eq!(shifted_fired.get(), 1, "unshifted K does not match Shift+K");

    let slash = Shortcut::parse_for("CmdOrCtrl+Shift+/", TextPlatform::Linux).unwrap();
    let slash_fired = Rc::new(Cell::new(0_u32));
    let flag = Rc::clone(&slash_fired);
    let mut tree = mount_shortcut(slash, move |_cx| {
        flag.set(flag.get() + 1);
        true
    });
    tree.handle_event(key_event(
        Key::Character(String::from("?")),
        modifiers_with(true, false, true, false),
    ));
    assert_eq!(slash_fired.get(), 1, "CmdOrCtrl+Shift+/ arrives as ?");
    tree.handle_event(key_event(
        Key::Character(String::from("?")),
        modifiers_with(true, false, false, false),
    ));
    assert_eq!(slash_fired.get(), 1, "without Shift it does not match");

    for platform in [TextPlatform::MacOs, TextPlatform::Linux] {
        let cmd_k = Shortcut::parse_for("CmdOrCtrl+K", platform).unwrap();
        let count = Rc::new(Cell::new(0_u32));
        let flag = Rc::clone(&count);
        let mut tree = mount_shortcut(cmd_k, move |_cx| {
            flag.set(flag.get() + 1);
            true
        });
        tree.handle_event(key_event_full(
            Key::Character(String::from("л")),
            Key::Character(String::from("k")),
            modifiers(platform, false),
            None,
            false,
            false,
        ));
        assert_eq!(count.get(), 1, "Cyrillic layout uses physical key");
    }

    let ctrl_z = Shortcut::parse_for("Ctrl+Z", TextPlatform::Linux).unwrap();
    let count = Rc::new(Cell::new(0_u32));
    let flag = Rc::clone(&count);
    let mut tree = mount_shortcut(ctrl_z, move |_cx| {
        flag.set(flag.get() + 1);
        true
    });
    let control = modifiers_with(true, false, false, false);
    tree.handle_event(key_event_full(
        Key::Character(String::from("z")),
        Key::Character(String::from("y")),
        control,
        None,
        false,
        false,
    ));
    assert_eq!(count.get(), 1, "QWERTZ logical Z wins over physical Y");
    tree.handle_event(key_event_full(
        Key::Character(String::from("y")),
        Key::Character(String::from("z")),
        control,
        None,
        false,
        false,
    ));
    assert_eq!(count.get(), 1, "Latin layouts do not fall back to physical");
}

#[test]
fn registration_is_removed_with_the_component_scope() {
    let shown = signal(true);
    let fired = Rc::new(Cell::new(0_u32));
    let flag = Rc::clone(&fired);
    let shortcut = Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap();
    let mut tree = UiTree::new();
    tree.mount_view(component(
        "ScopedShortcut",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            let shown = shown;
            div().child(Show::new(
                shown,
                move || {
                    let flag = Rc::clone(&flag);
                    component(
                        "Scope",
                        SourceLocation::new("shortcuts.rs", 2, 1),
                        move || {
                            use_shortcut(shortcut, move |_cx| {
                                flag.set(flag.get() + 1);
                                true
                            });
                            div()
                        },
                    )
                },
                || (),
            ))
        },
    ));
    let press = || {
        key_event(
            Key::Character(String::from("k")),
            modifiers(TextPlatform::Linux, false),
        )
    };
    tree.handle_event(press());
    assert_eq!(fired.get(), 1);
    shown.set(false);
    flush(&mut tree);
    tree.handle_event(press());
    assert_eq!(
        fired.get(),
        1,
        "removed component took its shortcut with it"
    );
}

#[test]
fn handler_context_can_focus_and_queue_window_commands() {
    let target_ref = NodeRef::new();
    let target_for = target_ref.clone();
    let target_node_ref = target_ref.clone();
    let outer_ref = NodeRef::new();
    let outer_for = outer_ref.clone();
    let fired = signal(false);
    let fired_flag = fired;
    let shortcut = Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap();
    let mut tree = UiTree::new();
    tree.mount_view(component(
        "ContextShortcut",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            let target_for = target_for.clone();
            use_shortcut(shortcut, move |cx| {
                if let Some(target) = target_for.id() {
                    cx.focus(target);
                }
                cx.window_command(WindowCommand::Minimize);
                cx.request_frame();
                fired_flag.set(true);
                true
            });
            div()
                .node_ref(outer_for.clone())
                .attr("data-fired", move || fired.get().to_string())
                .child(
                    div()
                        .attr("tabindex", "0")
                        .node_ref(target_node_ref.clone()),
                )
        },
    ));
    let target = target_ref.id().unwrap();
    let outer = outer_ref.id().unwrap();
    assert_ne!(target, outer);
    assert!(tree.handle_event(key_event(
        Key::Character(String::from("k")),
        modifiers(TextPlatform::Linux, false),
    )));
    assert_eq!(tree.focus().focused(), Some(target));
    assert_eq!(tree.take_window_commands(), vec![WindowCommand::Minimize]);
    assert!(tree.needs_frame());
    let attr = tree
        .node(outer)
        .unwrap()
        .attributes()
        .into_iter()
        .find(|(name, _)| name.as_ref() == "data-fired")
        .map(|(_, value)| value.into_owned());
    assert_eq!(attr.as_deref(), Some("true"));
}

#[test]
fn handlers_may_register_remove_and_unmount_while_running() {
    let b_fired = Rc::new(Cell::new(0_u32));
    let b_slot: Rc<RefCell<Option<ShortcutHandle>>> = Rc::new(RefCell::new(None));
    let b_slot_for_a = Rc::clone(&b_slot);
    let b_flag = Rc::clone(&b_fired);
    let new_fired = Rc::new(Cell::new(0_u32));
    let new_flag = Rc::clone(&new_fired);
    let a = Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap();
    let b = Shortcut::parse_for("Ctrl+B", TextPlatform::Linux).unwrap();
    let c = Shortcut::parse_for("Ctrl+L", TextPlatform::Linux).unwrap();
    let mut tree = UiTree::new();
    tree.mount_view(component(
        "DynamicRegister",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            let new_flag = Rc::clone(&new_flag);
            let new_c_slot = Rc::new(RefCell::new(Some(new_flag)));
            use_shortcut(a, move |_cx| {
                if let Some(handle) = b_slot_for_a.borrow_mut().take() {
                    handle.remove();
                }
                if let Some(flag) = new_c_slot.borrow_mut().take() {
                    use_shortcut(c, move |_cx| {
                        flag.set(flag.get() + 1);
                        true
                    });
                }
                true
            });
            let handle = use_shortcut(b, move |_cx| {
                b_flag.set(b_flag.get() + 1);
                true
            });
            *b_slot.borrow_mut() = Some(handle);
            div()
        },
    ));
    let press = |tree: &mut UiTree, character: &str| {
        tree.handle_event(key_event(
            Key::Character(String::from(character)),
            modifiers(TextPlatform::Linux, false),
        ))
    };
    press(&mut tree, "k");
    press(&mut tree, "b");
    assert_eq!(b_fired.get(), 0, "handler removed the other shortcut");
    press(&mut tree, "l");
    assert_eq!(new_fired.get(), 1, "handler registered a new shortcut");

    // A handler can remove its own registration while it runs.
    let self_slot: Rc<RefCell<Option<ShortcutHandle>>> = Rc::new(RefCell::new(None));
    let self_for_handler = Rc::clone(&self_slot);
    let self_fired = Rc::new(Cell::new(0_u32));
    let self_flag = Rc::clone(&self_fired);
    let self_shortcut = Shortcut::parse_for("Ctrl+M", TextPlatform::Linux).unwrap();
    let mut tree = UiTree::new();
    tree.mount_view(component(
        "SelfRemove",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            let handle = use_shortcut(self_shortcut, move |_cx| {
                self_flag.set(self_flag.get() + 1);
                if let Some(handle) = self_for_handler.borrow_mut().take() {
                    handle.remove();
                }
                true
            });
            *self_slot.borrow_mut() = Some(handle);
            div()
        },
    ));
    press(&mut tree, "m");
    press(&mut tree, "m");
    assert_eq!(self_fired.get(), 1, "self-removal during handler is safe");

    // A handler can remove its own component through a signal.
    let visible = signal(true);
    let fired = Rc::new(Cell::new(0_u32));
    let flag = Rc::clone(&fired);
    let unmount_shortcut = Shortcut::parse_for("Ctrl+U", TextPlatform::Linux).unwrap();
    let mut tree = UiTree::new();
    tree.mount_view(component(
        "UnmountHandler",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            let visible = visible;
            div().child(Show::new(
                visible,
                move || {
                    let flag = Rc::clone(&flag);
                    component(
                        "Removable",
                        SourceLocation::new("shortcuts.rs", 2, 1),
                        move || {
                            use_shortcut(unmount_shortcut, move |_cx| {
                                flag.set(flag.get() + 1);
                                visible.set(false);
                                true
                            });
                            div().test_id("removable")
                        },
                    )
                },
                || (),
            ))
        },
    ));
    press(&mut tree, "u");
    assert_eq!(fired.get(), 1);
    assert!(
        tree.nodes().all(|node| node.test_id() != Some("removable")),
        "component was removed during the handler"
    );
    press(&mut tree, "u");
    assert_eq!(fired.get(), 1, "removed component's shortcut is gone");
}

#[test]
fn many_registrations_do_not_break_dispatch() {
    let fired = Rc::new(Cell::new(0_u32));
    let flag = Rc::clone(&fired);
    let mut tree = UiTree::new();
    tree.mount_view(component(
        "ManyShortcuts",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            for offset in 0..200_u8 {
                let key = char::from(b'a' + (offset % 26));
                let shortcut =
                    Shortcut::parse_for(&format!("Alt+Shift+{key}"), TextPlatform::Linux).unwrap();
                let _ = use_shortcut(shortcut, |_cx| false);
            }
            let target = Shortcut::parse_for("Alt+T", TextPlatform::Linux).unwrap();
            let flag = Rc::clone(&flag);
            use_shortcut(target, move |_cx| {
                flag.set(flag.get() + 1);
                true
            });
            div()
        },
    ));
    let mut alt_shift_t = modifiers_with(false, true, true, false);
    assert!(!tree.handle_event(key_event(Key::Character(String::from("t")), alt_shift_t)));
    alt_shift_t.shift = false;
    alt_shift_t.alt = true;
    assert!(tree.handle_event(key_event(Key::Character(String::from("t")), alt_shift_t)));
    assert_eq!(fired.get(), 1);
}

#[test]
fn shortcut_is_a_copy_value() {
    let shortcut = Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap();
    let copy = shortcut;
    assert_eq!(copy, shortcut);
}

#[test]
fn text_fields_allow_function_keys_and_escape() {
    let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let entries: &[(&str, &'static str)] = &[
        ("F5", "F5"),
        ("Shift+F5", "Shift+F5"),
        ("F1", "F1"),
        ("Escape", "Escape"),
        ("Space", "Space"),
        ("Enter", "Enter"),
        ("Tab", "Tab"),
        ("Backspace", "Backspace"),
        ("Delete", "Delete"),
        ("ArrowLeft", "ArrowLeft"),
        ("Home", "Home"),
        ("PageUp", "PageUp"),
        ("a", "a"),
    ];
    let field_ref = NodeRef::new();
    let focus_ref = field_ref.clone();
    let mut tree = UiTree::new();
    let log_for_component = Rc::clone(&log);
    tree.mount_view(component(
        "TextFieldShortcutKeys",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            for (text, name) in entries {
                let shortcut = Shortcut::parse_for(text, TextPlatform::Linux).unwrap();
                let log = Rc::clone(&log_for_component);
                let name = *name;
                use_shortcut(shortcut, move |_cx| {
                    log.borrow_mut().push(name);
                    true
                });
            }
            div()
                .node_ref(field_ref.clone())
                .role(AccessRole::TextInput)
                .attr("tabindex", "0")
        },
    ));
    let field = focus_ref.id().unwrap();
    tree.focus_mut().focus(field, false);

    let press = |tree: &mut UiTree, key: Key, mods: Modifiers| {
        tree.handle_event(key_event(key, mods));
    };
    press(&mut tree, Key::Named(NamedKey::F5), Modifiers::NONE);
    press(
        &mut tree,
        Key::Named(NamedKey::F5),
        Modifiers::new(true, false, false, false),
    );
    press(&mut tree, Key::Named(NamedKey::F1), Modifiers::NONE);
    press(&mut tree, Key::Named(NamedKey::Escape), Modifiers::NONE);
    assert_eq!(*log.borrow(), vec!["F5", "Shift+F5", "F1", "Escape"]);

    log.borrow_mut().clear();
    for key in [
        Key::Named(NamedKey::Space),
        Key::Named(NamedKey::Enter),
        Key::Named(NamedKey::Tab),
        Key::Named(NamedKey::Backspace),
        Key::Named(NamedKey::Delete),
        Key::Named(NamedKey::ArrowLeft),
        Key::Named(NamedKey::Home),
        Key::Named(NamedKey::PageUp),
        Key::Character(String::from("a")),
    ] {
        press(&mut tree, key, Modifiers::NONE);
    }
    assert!(
        log.borrow().is_empty(),
        "field typing and editing keys stay in the field: {:?}",
        log.borrow()
    );

    // The same keys still fire outside a text field.
    let root = tree.root().unwrap();
    tree.focus_mut().focus(root, false);
    press(
        &mut tree,
        Key::Character(String::from("a")),
        Modifiers::NONE,
    );
    assert_eq!(*log.borrow(), vec!["a"]);
}

#[test]
fn symbols_and_digits_match_layouts_that_need_shift() {
    fn fires(
        shortcut_text: &str,
        platform: TextPlatform,
        character: &str,
        mods: Modifiers,
    ) -> bool {
        let fired = Rc::new(Cell::new(false));
        let flag = Rc::clone(&fired);
        let shortcut = Shortcut::parse_for(shortcut_text, platform).unwrap();
        let mut tree = mount_shortcut(shortcut, move |_cx| {
            flag.set(true);
            true
        });
        tree.handle_event(key_event(Key::Character(String::from(character)), mods));
        fired.get()
    }

    for platform in [TextPlatform::MacOs, TextPlatform::Linux] {
        let command = modifiers(platform, false);
        let shift_command = modifiers(platform, true);

        assert!(
            fires("CmdOrCtrl+/", platform, "/", shift_command),
            "German Shift+7 is / on {platform:?}"
        );
        assert!(fires("CmdOrCtrl+/", platform, "/", command));
        assert!(!fires("CmdOrCtrl+/", platform, "?", shift_command));
        assert!(
            fires("CmdOrCtrl+Shift+/", platform, "/", shift_command),
            "explicit Shift matches /"
        );
        assert!(fires("CmdOrCtrl+Shift+/", platform, "?", shift_command));
        assert!(!fires("CmdOrCtrl+Shift+/", platform, "/", command));
        assert!(
            fires("CmdOrCtrl+=", platform, "=", shift_command),
            "German Shift+0 is ="
        );
        assert!(fires("CmdOrCtrl+;", platform, ";", shift_command));
        assert!(
            fires("CmdOrCtrl+1", platform, "1", shift_command),
            "AZERTY Shift+1 is 1"
        );
        assert!(fires("CmdOrCtrl+?", platform, "?", shift_command));
        assert!(
            !fires("CmdOrCtrl+?", platform, "/", shift_command),
            "Ctrl+? does not match the base slash character"
        );
        assert!(
            !fires("CmdOrCtrl+K", platform, "K", shift_command),
            "letters keep the strict Shift rule"
        );
        assert!(fires("CmdOrCtrl+Shift+K", platform, "K", shift_command));
    }
}

#[test]
fn option_uses_key_without_modifiers_on_mac() {
    let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let entries: &[(&str, &'static str)] = &[
        ("Alt+L", "L"),
        ("Alt+5", "5"),
        ("Alt+7", "7"),
        ("Alt+N", "N"),
        ("Alt+Z", "Z"),
    ];
    let log_for_component = Rc::clone(&log);
    let mut tree = UiTree::new();
    tree.mount_view(component(
        "MacOptionShortcuts",
        SourceLocation::new("shortcuts.rs", 1, 1),
        move || {
            for (text, name) in entries {
                let shortcut = Shortcut::parse_for(text, TextPlatform::MacOs).unwrap();
                let log = Rc::clone(&log_for_component);
                let name = *name;
                use_shortcut(shortcut, move |_cx| {
                    log.borrow_mut().push(name);
                    true
                });
            }
            div()
        },
    ));
    let option = modifiers_with(false, true, false, false);
    tree.handle_event(key_event_without_modifiers(
        Key::Character(String::from("@")),
        Key::Character(String::from("l")),
        Key::Character(String::from("l")),
        option,
        Some("@"),
    ));
    assert_eq!(*log.borrow(), vec!["L"], "German Mac Option+L is @");
    log.borrow_mut().clear();

    tree.handle_event(key_event_without_modifiers(
        Key::Character(String::from("[")),
        Key::Character(String::from("5")),
        Key::Character(String::from("5")),
        option,
        Some("["),
    ));
    assert_eq!(*log.borrow(), vec!["5"]);
    log.borrow_mut().clear();

    tree.handle_event(key_event_without_modifiers(
        Key::Character(String::from("|")),
        Key::Character(String::from("7")),
        Key::Character(String::from("7")),
        option,
        Some("|"),
    ));
    assert_eq!(*log.borrow(), vec!["7"]);
    log.borrow_mut().clear();

    tree.handle_event(key_event_without_modifiers(
        Key::Unidentified,
        Key::Character(String::from("n")),
        Key::Character(String::from("n")),
        option,
        None,
    ));
    assert_eq!(*log.borrow(), vec!["N"], "dead key Option+N matches N");
    log.borrow_mut().clear();

    tree.handle_event(key_event_without_modifiers(
        Key::Character(String::from("Ω")),
        Key::Character(String::from("z")),
        Key::Character(String::from("y")),
        option,
        None,
    ));
    assert_eq!(
        *log.borrow(),
        vec!["Z"],
        "QWERTZ Option+Z matches without modifiers, not physical Y"
    );
}

#[test]
fn for_row_shortcut_stops_firing_after_row_removal() {
    let items = signal(vec![1_u32, 2]);
    let fired = Rc::new(RefCell::new(Vec::<u32>::new()));
    let fired_for_row = fired.clone();
    let mut tree = UiTree::new();
    tree.mount_view(For::new(
        items,
        |item| *item,
        move |item| {
            let key = *item;
            let fired = fired_for_row.clone();
            let _registration = use_shortcut(
                Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap(),
                move |_cx| {
                    fired.borrow_mut().push(key);
                    true
                },
            );
            text(format!("#{key}"))
        },
    ));
    let event = key_event(
        Key::Character(String::from("k")),
        modifiers(TextPlatform::Linux, false),
    );
    // Both rows registered Ctrl+K; the later registration (row 2) wins.
    assert!(tree.handle_event(event.clone()));
    assert_eq!(fired.borrow().as_slice(), &[2]);

    // Remove row 2: its registration is gone, row 1's fires now.
    items.set(vec![1]);
    flush(&mut tree);
    fired.borrow_mut().clear();
    assert!(tree.handle_event(event));
    assert_eq!(fired.borrow().as_slice(), &[1]);
}
