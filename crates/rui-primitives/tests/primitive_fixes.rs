//! Regression proofs for the combobox, select, and popover review fixes.
//!
//! Every test runs without a window or GPU on the stub-backed `TreeHarness`
//! (`tests/support/tree.rs`) and fails on the unfixed primitive. Test names
//! carry the review item they prove (M2, M4, M5, M7, M8).

mod support;

use std::cell::RefCell;
use std::rc::Rc;

use rui_core::access::AccessRole;
use rui_core::events::{InputEvent, Key, KeyEvent, KeyState, NamedKey};
use rui_core::reactive::signal;
use rui_core::view::{Children, View, div};
use rui_primitives::{combobox, popover};
use support::class;
use support::tree::TreeHarness;

/// Presses and releases a key that carries the given text, the way winit
/// reports Tab ('\t') and Escape ('\x1b').
///
/// Returns whether the tree handled the press.
fn key_with_text(harness: &mut TreeHarness, key: Key, text: &str) -> bool {
    let mut down = KeyEvent::new(key.clone(), KeyState::Pressed);
    down.text = Some(String::from(text));
    let handled = harness
        .tree
        .handle_event_at(InputEvent::Key(down), harness.now());
    harness.frame();
    let mut up = KeyEvent::new(key, KeyState::Released);
    up.text = Some(String::from(text));
    harness.dispatch(InputEvent::Key(up));
    handled
}

/// A combobox without `editor`; `on_value_change` and `on_select` share the log.
fn fruit_combobox(log: Rc<RefCell<Vec<String>>>) -> impl View {
    let entry = |value: &str, label: &str, test_id: &str| {
        combobox::Item(
            combobox::ItemProps::builder()
                .value(value)
                .label(label.to_string())
                .test_id(test_id)
                .class(class("w-[160px] h-[28px]"))
                .build(),
        )
    };
    combobox::Root(
        combobox::RootProps::builder()
            .on_value_change({
                let log = Rc::clone(&log);
                move |value: String| log.borrow_mut().push(value)
            })
            .on_select({
                let log = Rc::clone(&log);
                move |value: String| log.borrow_mut().push(value)
            })
            .child(combobox::Input(
                combobox::InputProps::builder()
                    .label("Fruit")
                    .test_id("combo-input")
                    .class(class("w-[160px] h-[32px]"))
                    .build(),
            ))
            .child(combobox::Content(
                combobox::ContentProps::builder()
                    .test_id("combo-list")
                    .class(class("w-[160px] h-[120px]"))
                    .children(
                        Children::new()
                            .child(entry("apple", "Apple", "opt-apple"))
                            .child(entry("banana", "Banana", "opt-banana"))
                            .child(entry("cherry", "Cherry", "opt-cherry")),
                    )
                    .build(),
            ))
            .build(),
    )
}

#[test]
fn m2_tab_moves_the_focus_on_without_inserting_text() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(
        div()
            // The stub layout stacks children by their own height; the sized
            // wrapper keeps the button below from overlapping the input.
            .child(
                div()
                    .class(class("w-[160px] h-[32px]"))
                    .child(fruit_combobox(Rc::clone(&log))),
            )
            .child(
                div()
                    .role(AccessRole::Button)
                    .test_id("after")
                    .class(class("w-[80px] h-[30px]")),
            ),
    );
    let input = harness.find("combo-input").expect("input");
    harness.click(input);
    assert_eq!(harness.focused(), Some(input));

    key_with_text(&mut harness, Key::Named(NamedKey::Tab), "\t");

    assert_eq!(
        log.borrow().as_slice(),
        Vec::<String>::new(),
        "Tab inserts no text into the value"
    );
    assert_eq!(
        harness.focused(),
        harness.find("after"),
        "Tab moves the focus to the next control"
    );
}

#[test]
fn m2_escape_closes_only_the_open_list() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(fruit_combobox(Rc::clone(&log)));
    let input = harness.find("combo-input").expect("input");
    harness.click(input);
    harness.key(NamedKey::ArrowDown);
    assert_eq!(
        harness.attr(input, "aria-expanded").as_deref(),
        Some("true")
    );

    key_with_text(&mut harness, Key::Named(NamedKey::Escape), "\x1b");

    assert_eq!(
        harness.attr(input, "aria-expanded").as_deref(),
        Some("false"),
        "Escape closes the list"
    );
    assert_eq!(
        log.borrow().as_slice(),
        Vec::<String>::new(),
        "Escape inserts no text into the value"
    );
    assert_eq!(
        harness.focused(),
        Some(input),
        "the focus stays on the input"
    );
}

#[test]
fn m2_escape_with_a_closed_list_bubbles_to_a_surrounding_popover() {
    let combo_log = Rc::new(RefCell::new(Vec::new()));
    let popover_log = Rc::new(RefCell::new(Vec::new()));
    let open = signal(false);
    let changes = Rc::clone(&popover_log);
    let target = open;
    let content_log = Rc::clone(&combo_log);
    let mut harness = TreeHarness::new(
        div().child(popover::Root(
            popover::RootProps::builder()
                .open(open)
                .on_open_change(move |value| {
                    changes.borrow_mut().push(value);
                    target.set(value);
                })
                .children(
                    Children::new()
                        .child(popover::Trigger(
                            popover::TriggerProps::builder()
                                .label("Details")
                                .test_id("pop-trigger")
                                .class(class("w-[80px] h-[30px]"))
                                .build(),
                        ))
                        .child(popover::Content(
                            popover::ContentProps::builder()
                                .test_id("pop-content")
                                .class(class("w-[200px] h-[120px]"))
                                .content(move || fruit_combobox(Rc::clone(&content_log)))
                                .build(),
                        )),
                )
                .build(),
        )),
    );
    let trigger = harness.find("pop-trigger").expect("trigger");
    harness.click(trigger);
    harness.frame();
    let input = harness.find("combo-input").expect("input");
    assert_eq!(
        harness.focused(),
        Some(input),
        "the popover focuses the combobox input"
    );
    assert_eq!(
        harness.attr(input, "aria-expanded").as_deref(),
        Some("false"),
        "the combobox list is closed"
    );

    key_with_text(&mut harness, Key::Named(NamedKey::Escape), "\x1b");
    for _ in 0..3 {
        harness.frame();
    }

    assert_eq!(
        popover_log.borrow().as_slice(),
        [true, false],
        "Escape bubbles and closes the surrounding popover"
    );
    assert_eq!(
        combo_log.borrow().as_slice(),
        Vec::<String>::new(),
        "Escape inserts no text into the combobox value"
    );
    assert_eq!(
        harness.focused(),
        Some(trigger),
        "the focus returns to the popover trigger"
    );
}

