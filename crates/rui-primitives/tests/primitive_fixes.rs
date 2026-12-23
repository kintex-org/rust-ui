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
use rui_core::reactive::{Signal, signal};
use rui_core::view::{Children, Show, View, div};
use rui_primitives::{combobox, popover, select};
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

/// Returns whether the entry with the test id carries the highlight.
fn highlighted(harness: &TreeHarness, test_id: &str) -> bool {
    harness
        .find(test_id)
        .and_then(|id| harness.attr(id, "data-highlighted"))
        .is_some_and(|value| value == "true")
}

/// Returns whether a DOM id names a mounted node.
fn dom_id_mounted(harness: &TreeHarness, dom_id: &str) -> bool {
    harness.tree.nodes().any(|node| {
        node.attributes()
            .iter()
            .any(|(name, value)| name == "id" && value == dom_id)
    })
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

/// A combobox whose options an asynchronous result set replaces behind a
/// `Show`: apple and banana first, cherry after the swap.
fn swapping_combobox(log: &Rc<RefCell<Vec<String>>>, first: Signal<bool>) -> impl View {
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
            .on_select({
                let log = Rc::clone(log);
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
                    .child(Show::new(
                        first,
                        move || {
                            Children::new()
                                .child(entry("apple", "Apple", "opt-apple"))
                                .child(entry("banana", "Banana", "opt-banana"))
                        },
                        move || Children::new().child(entry("cherry", "Cherry", "opt-cherry")),
                    ))
                    .build(),
            ))
            .build(),
    )
}

#[test]
fn m5_replaced_options_move_the_highlight_and_block_stale_commits() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let first = signal(true);
    let mut harness = TreeHarness::new(swapping_combobox(&log, first));
    let input = harness.find("combo-input").expect("input");
    harness.click(input);
    harness.key(NamedKey::ArrowDown);
    assert!(highlighted(&harness, "opt-apple"));

    // The asynchronous result set replaces the options.
    first.set(false);
    harness.frame();
    harness.frame();
    assert!(
        harness.find("opt-apple").is_none(),
        "the old options unmount"
    );
    let cherry = harness.find("opt-cherry").expect("cherry");

    let active = harness
        .attr(input, "aria-activedescendant")
        .expect("active descendant");
    assert!(
        dom_id_mounted(&harness, &active),
        "aria-activedescendant names a mounted option"
    );
    assert_eq!(
        harness.attr(cherry, "id").as_deref(),
        Some(active.as_str()),
        "the highlight moves to the arrived option"
    );
    assert!(highlighted(&harness, "opt-cherry"));

    harness.key(NamedKey::Enter);
    assert_eq!(
        log.borrow().as_slice(),
        ["cherry"],
        "Enter commits the arrived option, not the removed one"
    );
}

/// A select with a controlled value; the medium entry takes its disabled
/// state from a signal. `on_value_change` only logs.
fn size_select(
    log: &Rc<RefCell<Vec<String>>>,
    value: Signal<String>,
    disabled: Signal<bool>,
) -> impl View {
    let entry = |value: &str, label: &str, test_id: &str| {
        select::Item(
            select::ItemProps::builder()
                .value(value)
                .label(label.to_string())
                .test_id(test_id)
                .class(class("w-[160px] h-[28px]"))
                .build(),
        )
    };
    select::Root(
        select::RootProps::builder()
            .value(value)
            .on_value_change({
                let log = Rc::clone(log);
                move |value: String| log.borrow_mut().push(value)
            })
            .child(select::Trigger(
                select::TriggerProps::builder()
                    .label("Size")
                    .test_id("select-trigger")
                    .class(class("w-[160px] h-[32px]"))
                    .build(),
            ))
            .child(select::Content(
                select::ContentProps::builder()
                    .test_id("select-list")
                    .class(class("w-[160px] h-[120px]"))
                    .children(
                        Children::new()
                            .child(entry("small", "Small", "opt-small"))
                            .child(select::Item(
                                select::ItemProps::builder()
                                    .value("medium")
                                    .label("Medium")
                                    .test_id("opt-medium")
                                    .disabled(disabled)
                                    .class(class("w-[160px] h-[28px]"))
                                    .build(),
                            ))
                            .child(entry("large", "Large", "opt-large")),
                    )
                    .build(),
            ))
            .build(),
    )
}

#[test]
fn m8_enter_does_not_commit_an_entry_that_became_disabled() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let value = signal(String::from("small"));
    let disabled = signal(false);
    let mut harness = TreeHarness::new(size_select(&log, value, disabled));
    let trigger = harness.find("select-trigger").expect("trigger");
    harness.click(trigger);
    harness.key(NamedKey::ArrowDown);
    assert!(highlighted(&harness, "opt-medium"));

    // The highlighted entry becomes disabled while the list is open.
    disabled.set(true);
    harness.frame();

    harness.key(NamedKey::Enter);

    assert_eq!(
        log.borrow().as_slice(),
        Vec::<String>::new(),
        "a disabled entry is not committed"
    );
    assert_eq!(value.get(), "small", "the value is unchanged");
    assert_eq!(
        harness.attr(trigger, "aria-expanded").as_deref(),
        Some("true"),
        "the list stays open"
    );
}

#[test]
fn m8_open_does_not_highlight_a_disabled_selection() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let value = signal(String::from("medium"));
    let disabled = signal(true);
    let mut harness = TreeHarness::new(size_select(&log, value, disabled));
    let trigger = harness.find("select-trigger").expect("trigger");

    harness.click(trigger);

    assert!(
        !highlighted(&harness, "opt-medium"),
        "a disabled selection is not highlighted"
    );
    assert!(
        highlighted(&harness, "opt-small"),
        "the highlight falls back to the first enabled entry"
    );
    let active = harness
        .attr(trigger, "aria-activedescendant")
        .expect("active descendant");
    let small = harness.find("opt-small").expect("small");
    assert_eq!(harness.attr(small, "id").as_deref(), Some(active.as_str()));
}

#[test]
fn m7_reselecting_the_same_value_does_not_notify_on_change() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let value = signal(String::from("small"));
    let disabled = signal(false);
    let mut harness = TreeHarness::new(size_select(&log, value, disabled));
    let trigger = harness.find("select-trigger").expect("trigger");
    harness.click(trigger);
    assert!(
        highlighted(&harness, "opt-small"),
        "the selected entry is highlighted"
    );

    harness.key(NamedKey::Enter);

    assert_eq!(
        log.borrow().as_slice(),
        Vec::<String>::new(),
        "committing the unchanged value does not notify on_change"
    );
    assert_eq!(
        harness.attr(trigger, "aria-expanded").as_deref(),
        Some("false"),
        "the list still closes"
    );
}

/// A popover with a close button and a focusable background button before it.
fn popover_with_background(open: Signal<bool>, log: &Rc<RefCell<Vec<bool>>>) -> impl View {
    let changes = Rc::clone(log);
    let target = open;
    div()
        .class(class("w-[320px] h-[240px]"))
        .child(
            div()
                .role(AccessRole::Button)
                .test_id("background")
                .class(class("w-[80px] h-[30px]")),
        )
        .child(popover::Root(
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
                                .test_id("trigger")
                                .class(class("w-[80px] h-[30px]"))
                                .build(),
                        ))
                        .child(popover::Content(
                            popover::ContentProps::builder()
                                .test_id("content")
                                .class(class("w-[60px] h-[80px]"))
                                .content(|| {
                                    Children::new().child(popover::Close(
                                        popover::CloseProps::builder()
                                            .label("Close")
                                            .test_id("close")
                                            .class(class("w-[60px] h-[24px]"))
                                            .build(),
                                    ))
                                })
                                .build(),
                        )),
                )
                .build(),
        ))
}

#[test]
fn m4_outside_press_keeps_the_focus_on_the_clicked_control() {
    let open = signal(false);
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(popover_with_background(open, &log));
    let trigger = harness.find("trigger").expect("trigger");
    harness.click(trigger);
    harness.frame();
    let close = harness.find("close").expect("close");
    assert_eq!(
        harness.focused(),
        Some(close),
        "focus moves into the popover"
    );

    let background = harness.find("background").expect("background");
    harness.click(background);
    for _ in 0..3 {
        harness.frame();
    }

    assert!(
        harness.find("content").is_none(),
        "the outside press closes the popover"
    );
    assert_eq!(
        harness.focused(),
        Some(background),
        "the clicked control keeps the focus instead of the trigger"
    );
}

#[test]
fn m4_tab_out_keeps_the_focus_on_the_tab_target() {
    let open = signal(false);
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(popover_with_background(open, &log));
    let trigger = harness.find("trigger").expect("trigger");
    harness.click(trigger);
    harness.frame();
    assert_eq!(harness.focused(), harness.find("close"));

    harness.key(NamedKey::Tab);
    for _ in 0..3 {
        harness.frame();
    }

    assert!(
        harness.find("content").is_none(),
        "the focus-outside dismiss closes the popover"
    );
    assert_eq!(
        harness.focused(),
        harness.find("background"),
        "Tab keeps the focus on the element it moved to"
    );
}
