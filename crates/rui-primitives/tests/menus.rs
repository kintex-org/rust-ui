//! GPU-free behavior tests for the menu, context menu, select, and combobox
//! primitives: roles, keyboard, type-ahead timing, submenus, pointer opening,
//! selection state, filtering, and asynchronous results.

mod support;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use rui_core::access::AccessRole;
use rui_core::events::{
    InputEvent, Key, KeyEvent, KeyState, Modifiers, MouseButton, NamedKey, PointerPhase,
};
use rui_core::reactive::{Signal, signal};
use rui_core::tree::NodeId;
use rui_core::view::{Children, Show, View};
use rui_primitives::combobox;
use rui_primitives::context_menu;
use rui_primitives::menu::{
    CheckboxItem, CheckboxItemProps, Content, ContentProps, Item, ItemProps, Label, LabelProps,
    RadioGroup, RadioGroupProps, RadioItem, RadioItemProps, Root, RootProps, Separator,
    SeparatorProps, Sub, SubContent, SubContentProps, SubProps, SubTrigger, SubTriggerProps,
    Trigger, TriggerProps,
};
use rui_primitives::select;
use rui_style::Display;
use support::class;
use support::tree::TreeHarness;

fn item(test_id: &str, value: &str, label: &str, log: &Rc<RefCell<Vec<String>>>) -> ItemProps {
    let log = Rc::clone(log);
    ItemProps::builder()
        .value(value)
        .label(label.to_string())
        .test_id(test_id)
        .class(class("w-[200px] h-[28px]"))
        .on_select(move |value: String| log.borrow_mut().push(value))
        .build()
}

/// Menu used by most tests: plain items, a disabled item, a separator, a
/// checkbox item, a radio group, and a submenu.
fn edit_menu(log: &Rc<RefCell<Vec<String>>>) -> impl View {
    Root(
        RootProps::builder()
            .test_id("root")
            .class(class("h-[400px]"))
            .child(Trigger(
                TriggerProps::builder()
                    .label("Edit")
                    .test_id("trigger")
                    .class(class("w-[120px] h-[32px]"))
                    .build(),
            ))
            .child(Content(
                ContentProps::builder()
                    .test_id("menu")
                    .class(class("w-[200px] h-[320px]"))
                    .children(
                        Children::new()
                            .child(Label(LabelProps::builder().test_id("caption").build()))
                            .child(Item(item("cut", "cut", "Cut", log)))
                            .child(Item(item("copy", "copy", "Copy", log)))
                            .child(Item(
                                ItemProps::builder()
                                    .value("delete")
                                    .label("Delete")
                                    .test_id("delete")
                                    .disabled(true)
                                    .class(class("w-[200px] h-[28px]"))
                                    .on_select({
                                        let log = Rc::clone(log);
                                        move |value: String| log.borrow_mut().push(value)
                                    })
                                    .build(),
                            ))
                            .child(Item(item("duplicate", "duplicate", "Duplicate", log)))
                            .child(Separator(SeparatorProps::builder().test_id("sep").build()))
                            .child(CheckboxItem(
                                CheckboxItemProps::builder()
                                    .value("wrap")
                                    .label("Word wrap")
                                    .test_id("wrap")
                                    .close_on_select(false)
                                    .class(class("w-[200px] h-[28px]"))
                                    .on_select({
                                        let log = Rc::clone(log);
                                        move |value: String| log.borrow_mut().push(value)
                                    })
                                    .build(),
                            ))
                            .child(RadioGroup(
                                RadioGroupProps::builder()
                                    .default_value("small")
                                    .label("Text size")
                                    .test_id("sizes")
                                    .children(
                                        Children::new()
                                            .child(RadioItem(
                                                RadioItemProps::builder()
                                                    .value("small")
                                                    .label("Small")
                                                    .test_id("small")
                                                    .close_on_select(false)
                                                    .class(class("w-[200px] h-[28px]"))
                                                    .on_select({
                                                        let log = Rc::clone(log);
                                                        move |value: String| {
                                                            log.borrow_mut().push(value)
                                                        }
                                                    })
                                                    .build(),
                                            ))
                                            .child(RadioItem(
                                                RadioItemProps::builder()
                                                    .value("large")
                                                    .label("Large")
                                                    .test_id("large")
                                                    .close_on_select(false)
                                                    .class(class("w-[200px] h-[28px]"))
                                                    .on_select({
                                                        let log = Rc::clone(log);
                                                        move |value: String| {
                                                            log.borrow_mut().push(value)
                                                        }
                                                    })
                                                    .build(),
                                            )),
                                    )
                                    .build(),
                            ))
                            .child(Sub(SubProps::builder()
                                .test_id("share")
                                .child(SubTrigger(
                                    SubTriggerProps::builder()
                                        .label("Share")
                                        .test_id("share-trigger")
                                        .class(class("w-[200px] h-[28px]"))
                                        .build(),
                                ))
                                .child(SubContent(
                                    SubContentProps::builder()
                                        .test_id("share-menu")
                                        .class(class("w-[160px] h-[80px]"))
                                        .children(
                                            Children::new()
                                                .child(Item(item("mail", "mail", "Mail", log)))
                                                .child(Item(item("link", "link", "Link", log))),
                                        )
                                        .build(),
                                ))
                                .build())),
                    )
                    .build(),
            ))
            .build(),
    )
}

fn open_menu(harness: &mut TreeHarness) -> NodeId {
    let trigger = harness.find("trigger").expect("trigger");
    harness.click(trigger);
    trigger
}

/// Opens the menu with Tab and Enter, which highlights the first item.
fn open_menu_by_keyboard(harness: &mut TreeHarness) -> NodeId {
    let trigger = harness.find("trigger").expect("trigger");
    harness.key(NamedKey::Tab);
    assert_eq!(harness.focused(), Some(trigger));
    harness.key(NamedKey::Enter);
    trigger
}

fn press_key(harness: &mut TreeHarness, key: NamedKey) {
    harness.key(key);
}

fn type_char(harness: &mut TreeHarness, text: &str) {
    let mut event = KeyEvent::new(Key::Character(String::from(text)), KeyState::Pressed);
    event.text = Some(String::from(text));
    harness.dispatch(InputEvent::Key(event));
    let mut up = KeyEvent::new(Key::Character(String::from(text)), KeyState::Released);
    up.text = Some(String::from(text));
    harness.dispatch(InputEvent::Key(up));
}

/// Returns whether a node and all its ancestors are laid out, which is how a
/// closed list part reports its state: mounted but `display: none`.
fn visible(harness: &TreeHarness, test_id: &str) -> bool {
    let Some(id) = harness.find(test_id) else {
        return false;
    };
    let mut current = Some(id);
    while let Some(id) = current {
        let Some(node) = harness.tree.node(id) else {
            return false;
        };
        if node.computed_style().display == Display::None {
            return false;
        }
        current = node.parent();
    }
    true
}

fn highlighted(harness: &TreeHarness, test_id: &str) -> bool {
    harness
        .find(test_id)
        .and_then(|id| harness.attr(id, "data-highlighted"))
        .is_some_and(|value| value == "true")
}

#[test]
fn trigger_reports_menu_semantics_and_starts_closed() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let harness = TreeHarness::new(edit_menu(&log));
    let trigger = harness.find("trigger").expect("trigger");
    assert_eq!(
        harness.attr(trigger, "aria-haspopup").as_deref(),
        Some("menu")
    );
    assert_eq!(
        harness.attr(trigger, "aria-expanded").as_deref(),
        Some("false")
    );
    assert_eq!(
        harness.attr(trigger, "data-state").as_deref(),
        Some("closed")
    );
    assert!(!visible(&harness, "menu"));
    let menu = harness.find("menu").expect("menu panel");
    assert_eq!(harness.attr(menu, "data-state").as_deref(), Some("closed"));
}

#[test]
fn click_opens_the_menu_with_roles_and_focus() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(edit_menu(&log));
    let trigger = open_menu(&mut harness);
    assert_eq!(
        harness.attr(trigger, "aria-expanded").as_deref(),
        Some("true")
    );
    assert!(visible(&harness, "menu"));
    assert_eq!(
        harness.a11y("menu").map(|node| node.role),
        Some(AccessRole::Menu)
    );
    assert_eq!(
        harness.a11y("cut").map(|node| node.role),
        Some(AccessRole::MenuItem)
    );
    assert_eq!(
        harness.a11y("wrap").map(|node| node.role),
        Some(AccessRole::MenuItemCheckbox)
    );
    assert_eq!(
        harness.a11y("small").map(|node| node.role),
        Some(AccessRole::MenuItemRadio)
    );
    assert_eq!(
        harness.a11y("sep").map(|node| node.role),
        Some(AccessRole::Separator)
    );
    assert_eq!(
        harness.a11y("sizes").map(|node| node.role),
        Some(AccessRole::Group)
    );
    // A highlight away from the pointer would look like a stuck hover, so the
    // content takes the focus and the first arrow key picks an item.
    assert_eq!(harness.focused(), harness.find("menu"));
    assert!(!highlighted(&harness, "cut"));
    press_key(&mut harness, NamedKey::ArrowDown);
    assert_eq!(harness.focused(), harness.find("cut"));
    assert!(highlighted(&harness, "cut"));
    assert!(!highlighted(&harness, "copy"));
}

#[test]
fn arrow_keys_skip_disabled_items_and_wrap() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(edit_menu(&log));
    open_menu_by_keyboard(&mut harness);
    press_key(&mut harness, NamedKey::ArrowDown);
    assert_eq!(harness.focused(), harness.find("copy"));
    press_key(&mut harness, NamedKey::ArrowDown);
    assert_eq!(
        harness.focused(),
        harness.find("duplicate"),
        "the disabled item is skipped"
    );
    press_key(&mut harness, NamedKey::ArrowDown);
    assert_eq!(harness.focused(), harness.find("wrap"));
    press_key(&mut harness, NamedKey::ArrowUp);
    assert_eq!(harness.focused(), harness.find("duplicate"));
    assert!(highlighted(&harness, "duplicate"));
    assert!(!highlighted(&harness, "copy"));
}

#[test]
fn home_and_end_jump_to_the_edges() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(edit_menu(&log));
    open_menu_by_keyboard(&mut harness);
    press_key(&mut harness, NamedKey::End);
    assert_eq!(harness.focused(), harness.find("share-trigger"));
    press_key(&mut harness, NamedKey::Home);
    assert_eq!(harness.focused(), harness.find("cut"));
}

#[test]
fn enter_activates_the_item_and_closes_the_menu() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(edit_menu(&log));
    let trigger = open_menu_by_keyboard(&mut harness);
    press_key(&mut harness, NamedKey::ArrowDown);
    press_key(&mut harness, NamedKey::Enter);
    assert_eq!(log.borrow().as_slice(), ["copy"]);
    assert_eq!(
        harness.attr(trigger, "aria-expanded").as_deref(),
        Some("false")
    );
    assert!(!visible(&harness, "menu"));
    assert_eq!(harness.focused(), Some(trigger));
}

#[test]
fn space_activates_the_item_and_closes_the_menu() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(edit_menu(&log));
    let trigger = open_menu_by_keyboard(&mut harness);
    press_key(&mut harness, NamedKey::Space);
    assert_eq!(log.borrow().as_slice(), ["cut"]);
    assert_eq!(harness.focused(), Some(trigger));
}

#[test]
fn escape_closes_the_menu_and_returns_focus() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(edit_menu(&log));
    let trigger = open_menu_by_keyboard(&mut harness);
    assert_eq!(harness.focused(), harness.find("cut"));
    press_key(&mut harness, NamedKey::Escape);
    assert_eq!(
        harness.attr(trigger, "aria-expanded").as_deref(),
        Some("false")
    );
    assert!(!visible(&harness, "menu"));
    assert_eq!(harness.focused(), Some(trigger));
    assert!(log.borrow().is_empty());
}

#[test]
fn typeahead_jumps_and_resets_after_the_timer() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(edit_menu(&log));
    open_menu(&mut harness);
    type_char(&mut harness, "d");
    assert_eq!(
        harness.focused(),
        harness.find("duplicate"),
        "the disabled Delete must be skipped by the type-ahead"
    );
    type_char(&mut harness, "c");
    assert_eq!(
        harness.focused(),
        harness.find("duplicate"),
        "dc matches nothing, so the highlight stays"
    );

    harness.advance(Duration::from_millis(600));
    harness.frame();
    type_char(&mut harness, "c");
    assert_eq!(
        harness.focused(),
        harness.find("cut"),
        "after the timer the buffer starts fresh with c"
    );
    type_char(&mut harness, "o");
    assert_eq!(
        harness.focused(),
        harness.find("copy"),
        "co accumulates into a two-character prefix"
    );

    harness.advance(Duration::from_millis(600));
    harness.frame();
    type_char(&mut harness, "z");
    assert_eq!(
        harness.focused(),
        harness.find("copy"),
        "an unmatched character keeps the highlight"
    );
}

#[test]
fn submenu_opens_with_the_right_arrow_and_escape_closes_only_the_submenu() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(edit_menu(&log));
    let trigger = open_menu(&mut harness);
    press_key(&mut harness, NamedKey::End);
    let share = harness.find("share-trigger").expect("sub trigger");
    assert_eq!(harness.focused(), Some(share));
    assert!(!visible(&harness, "share-menu"));
    press_key(&mut harness, NamedKey::ArrowRight);
    assert!(
        visible(&harness, "share-menu"),
        "ArrowRight opens the submenu"
    );
    assert_eq!(harness.focused(), harness.find("mail"));
    assert_eq!(
        harness.attr(share, "aria-expanded").as_deref(),
        Some("true")
    );

    press_key(&mut harness, NamedKey::Escape);
    assert!(!visible(&harness, "share-menu"));
    assert_eq!(
        harness.focused(),
        Some(share),
        "focus returns to the sub trigger"
    );
    assert!(visible(&harness, "menu"), "the parent menu stays open");

    press_key(&mut harness, NamedKey::Escape);
    assert!(!visible(&harness, "menu"));
    assert_eq!(harness.focused(), Some(trigger));
}

#[test]
fn submenu_item_activation_closes_the_whole_menu() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(edit_menu(&log));
    let trigger = open_menu(&mut harness);
    press_key(&mut harness, NamedKey::End);
    press_key(&mut harness, NamedKey::ArrowRight);
    press_key(&mut harness, NamedKey::ArrowDown);
    assert_eq!(harness.focused(), harness.find("link"));
    press_key(&mut harness, NamedKey::Enter);
    assert_eq!(log.borrow().as_slice(), ["link"]);
    assert!(!visible(&harness, "menu"));
    assert!(!visible(&harness, "share-menu"));
    assert_eq!(harness.focused(), Some(trigger));
}

#[test]
fn left_arrow_closes_the_submenu() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(edit_menu(&log));
    open_menu(&mut harness);
    press_key(&mut harness, NamedKey::End);
    press_key(&mut harness, NamedKey::ArrowRight);
    let share = harness.find("share-trigger").expect("sub trigger");
    press_key(&mut harness, NamedKey::ArrowLeft);
    assert!(!visible(&harness, "share-menu"));
    assert_eq!(harness.focused(), Some(share));
}

#[test]
fn checkbox_and_radio_items_toggle_and_keep_the_menu_open() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(edit_menu(&log));
    open_menu(&mut harness);
    let wrap = harness.find("wrap").expect("checkbox item");
    harness.click(wrap);
    assert_eq!(harness.attr(wrap, "aria-checked").as_deref(), Some("true"));
    assert_eq!(harness.attr(wrap, "data-state").as_deref(), Some("checked"));
    assert!(
        visible(&harness, "menu"),
        "close_on_select(false) keeps the menu open"
    );
    harness.click(wrap);
    assert_eq!(harness.attr(wrap, "aria-checked").as_deref(), Some("false"));

    let small = harness.find("small").expect("radio item");
    let large = harness.find("large").expect("radio item");
    assert_eq!(harness.attr(small, "aria-checked").as_deref(), Some("true"));
    harness.click(large);
    assert_eq!(harness.attr(large, "aria-checked").as_deref(), Some("true"));
    assert_eq!(
        harness.attr(small, "aria-checked").as_deref(),
        Some("false")
    );
    assert_eq!(log.borrow().as_slice(), ["wrap", "wrap", "large"]);
}

#[test]
fn pointer_click_activates_an_item_and_closes_the_menu() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(edit_menu(&log));
    let trigger = open_menu(&mut harness);
    let copy = harness.find("copy").expect("copy");
    harness.click(copy);
    assert_eq!(log.borrow().as_slice(), ["copy"]);
    harness.frame();
    assert!(!visible(&harness, "menu"));
    assert_eq!(harness.focused(), Some(trigger));
}

#[test]
fn items_without_value_and_label_keep_distinct_identities() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let plain_item = |test_id: &str, log: &Rc<RefCell<Vec<String>>>| {
        let log = Rc::clone(log);
        Item(
            ItemProps::builder()
                .test_id(test_id)
                .class(class("w-[200px] h-[28px]"))
                .on_select(move |value: String| log.borrow_mut().push(value))
                .build(),
        )
    };
    let mut harness = TreeHarness::new(Root(
        RootProps::builder()
            .children(
                Children::new()
                    .child(Trigger(
                        TriggerProps::builder()
                            .label("Edit")
                            .test_id("trigger")
                            .class(class("w-[120px] h-[32px]"))
                            .build(),
                    ))
                    .child(Content(
                        ContentProps::builder()
                            .test_id("menu")
                            .class(class("w-[200px] h-[320px]"))
                            .children(
                                Children::new()
                                    .child(plain_item("plain-a", &log))
                                    .child(plain_item("plain-b", &log)),
                            )
                            .build(),
                    )),
            )
            .build(),
    ));
    open_menu_by_keyboard(&mut harness);
    assert!(
        highlighted(&harness, "plain-a"),
        "the first item is highlighted"
    );
    assert!(
        !highlighted(&harness, "plain-b"),
        "the second item does not share the first item's identity"
    );
    let plain_a = harness.find("plain-a").expect("plain a");
    let plain_b = harness.find("plain-b").expect("plain b");
    assert_ne!(
        harness.attr(plain_a, "id"),
        harness.attr(plain_b, "id"),
        "the items have distinct DOM ids"
    );

    harness.key(NamedKey::ArrowDown);
    assert!(
        highlighted(&harness, "plain-b"),
        "arrow down moves the highlight to the second item"
    );
    assert!(!highlighted(&harness, "plain-a"));

    harness.click(plain_b);
    assert_eq!(
        log.borrow().as_slice(),
        [""],
        "the public callback receives the empty value, not the internal identity"
    );
}

#[test]
fn click_outside_and_focus_outside_close_the_menu() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(
        rui_core::view::div().child(edit_menu(&log)).child(
            rui_core::view::div()
                .role(AccessRole::Button)
                .test_id("outside")
                .class(class("w-[100px] h-[30px]")),
        ),
    );
    let trigger = open_menu(&mut harness);
    let outside = harness.find("outside").expect("outside button");
    harness.click(outside);
    assert!(
        !visible(&harness, "menu"),
        "an outside press dismisses the menu"
    );
    assert_eq!(
        harness.focused(),
        Some(outside),
        "the outside target keeps the focus"
    );

    harness.click(trigger);
    assert!(visible(&harness, "menu"));
    harness.key(NamedKey::ArrowDown);
    harness.key(NamedKey::Tab);
    assert!(
        !visible(&harness, "menu"),
        "tabbing out of the menu closes it"
    );
}

/// Context menu with two items on a large trigger area.
fn context_menu(log: &Rc<RefCell<Vec<String>>>) -> impl View {
    context_menu::Root(
        context_menu::RootProps::builder()
            .test_id("cm-root")
            .child(context_menu::Trigger(
                context_menu::TriggerProps::builder()
                    .label("Canvas")
                    .test_id("cm-trigger")
                    .class(class("w-[300px] h-[200px]"))
                    .build(),
            ))
            .child(context_menu::Content(
                context_menu::ContentProps::builder()
                    .test_id("cm-menu")
                    .class(class("w-[160px] h-[120px]"))
                    .children(
                        Children::new()
                            .child(context_menu::Item(
                                context_menu::ItemProps::builder()
                                    .value("paste")
                                    .label("Paste")
                                    .test_id("cm-paste")
                                    .class(class("w-[160px] h-[28px]"))
                                    .on_select({
                                        let log = Rc::clone(log);
                                        move |value: String| log.borrow_mut().push(value)
                                    })
                                    .build(),
                            ))
                            .child(context_menu::Item(
                                context_menu::ItemProps::builder()
                                    .value("copy")
                                    .label("Copy")
                                    .test_id("cm-copy")
                                    .class(class("w-[160px] h-[28px]"))
                                    .on_select({
                                        let log = Rc::clone(log);
                                        move |value: String| log.borrow_mut().push(value)
                                    })
                                    .build(),
                            )),
                    )
                    .build(),
            ))
            .build(),
    )
}

fn trigger_center(harness: &TreeHarness, test_id: &str) -> rui_core::geom::Point {
    harness
        .find(test_id)
        .and_then(|id| harness.tree.node(id).map(|node| node.bounds().center()))
        .unwrap_or(rui_core::geom::Point::ZERO)
}

#[test]
fn right_click_opens_the_context_menu_and_items_work() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(context_menu(&log));
    let trigger = harness.find("cm-trigger").expect("trigger");
    let center = trigger_center(&harness, "cm-trigger");
    harness.pointer_with_button(PointerPhase::Down, center, MouseButton::Right, true);
    harness.pointer_with_button(PointerPhase::Up, center, MouseButton::Right, false);
    assert_eq!(
        harness.attr(trigger, "aria-expanded").as_deref(),
        Some("true")
    );
    assert!(visible(&harness, "cm-menu"));
    assert_eq!(
        harness.a11y("cm-menu").map(|node| node.role),
        Some(AccessRole::Menu)
    );
    assert_eq!(
        harness.a11y("cm-paste").map(|node| node.role),
        Some(AccessRole::MenuItem)
    );

    let paste = harness.find("cm-paste").expect("paste");
    harness.click(paste);
    assert_eq!(log.borrow().as_slice(), ["paste"]);
    harness.frame();
    assert!(!visible(&harness, "cm-menu"));
}

#[test]
fn long_press_opens_the_context_menu_after_the_timer() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(context_menu(&log));
    let center = trigger_center(&harness, "cm-trigger");
    harness.pointer_with_button(PointerPhase::Down, center, MouseButton::Left, true);
    assert!(
        !visible(&harness, "cm-menu"),
        "the menu waits for the long-press timer"
    );
    harness.advance(Duration::from_millis(600));
    harness.frame();
    assert!(
        visible(&harness, "cm-menu"),
        "the timer opens the menu at the press point"
    );
    harness.pointer_with_button(PointerPhase::Up, center, MouseButton::Left, false);
}

#[test]
fn releasing_early_cancels_the_long_press() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(context_menu(&log));
    let center = trigger_center(&harness, "cm-trigger");
    harness.pointer_with_button(PointerPhase::Down, center, MouseButton::Left, true);
    harness.advance(Duration::from_millis(200));
    harness.pointer_with_button(PointerPhase::Up, center, MouseButton::Left, false);
    harness.advance(Duration::from_millis(600));
    harness.frame();
    assert!(
        !visible(&harness, "cm-menu"),
        "a released press never turns into a long press"
    );
}

#[test]
fn removing_the_context_menu_with_a_pending_long_press_does_not_panic() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(context_menu(&log));
    let center = trigger_center(&harness, "cm-trigger");
    harness.pointer_with_button(PointerPhase::Down, center, MouseButton::Left, true);
    assert!(
        !visible(&harness, "cm-menu"),
        "the long-press timer is pending"
    );

    harness.remove_component("cm-root");
    harness.advance(Duration::from_millis(600));
    harness.frame();
    harness.frame();
    assert!(
        !visible(&harness, "cm-menu"),
        "the pending long press never opens the menu after the removal"
    );
    assert!(log.borrow().is_empty(), "no app callback runs");
}

#[test]
fn removing_the_context_menu_trigger_cancels_the_pending_long_press() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(context_menu(&log));
    let center = trigger_center(&harness, "cm-trigger");
    harness.pointer_with_button(PointerPhase::Down, center, MouseButton::Left, true);
    assert!(
        !visible(&harness, "cm-menu"),
        "the long-press timer is pending"
    );

    harness.remove_component("cm-trigger");
    harness.advance(Duration::from_millis(600));
    harness.frame();
    assert!(
        !visible(&harness, "cm-menu"),
        "the pending long press never opens the menu after the trigger unmounted"
    );
    assert!(log.borrow().is_empty(), "no app callback runs");
}

#[test]
fn shift_f10_and_the_menu_key_open_the_context_menu() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(context_menu(&log));
    let trigger = harness.find("cm-trigger").expect("trigger");
    harness.click(trigger);
    assert!(!visible(&harness, "cm-menu"));

    let mut shift = Modifiers::NONE;
    shift.shift = true;
    harness.key_with(NamedKey::F10, shift);
    assert!(
        visible(&harness, "cm-menu"),
        "Shift+F10 opens the menu at the trigger"
    );
    harness.key(NamedKey::Escape);
    assert!(!visible(&harness, "cm-menu"));

    harness.key(NamedKey::ContextMenu);
    assert!(
        visible(&harness, "cm-menu"),
        "the menu key opens without modifiers"
    );
}

/// A context menu whose only entry is a submenu with an item and a checkbox
/// item.
fn context_submenu(log: &Rc<RefCell<Vec<String>>>) -> impl View {
    let row = || class("w-[160px] h-[28px]");
    let checked = Rc::clone(log);
    context_menu::Root(
        context_menu::RootProps::builder()
            .child(context_menu::Trigger(
                context_menu::TriggerProps::builder()
                    .label("Tab")
                    .test_id("cm-trigger")
                    .class(class("w-[300px] h-[40px]"))
                    .build(),
            ))
            .child(context_menu::Content(
                context_menu::ContentProps::builder()
                    .test_id("cm-menu")
                    .class(class("w-[160px] h-[40px]"))
                    .child(context_menu::Sub(
                        context_menu::SubProps::builder()
                            .child(context_menu::SubTrigger(
                                context_menu::SubTriggerProps::builder()
                                    .label("Move to")
                                    .test_id("move-trigger")
                                    .class(row())
                                    .build(),
                            ))
                            .child(context_menu::SubContent(
                                context_menu::SubContentProps::builder()
                                    .test_id("move-menu")
                                    .class(class("w-[160px] h-[60px]"))
                                    .children(
                                        Children::new()
                                            .child(context_menu::Item(item(
                                                "left", "left", "Left", log,
                                            )))
                                            .child(context_menu::CheckboxItem(
                                                context_menu::CheckboxItemProps::builder()
                                                    .value("pin")
                                                    .label("Pinned")
                                                    .test_id("pin")
                                                    .class(row())
                                                    .on_checked_change(move |next: bool| {
                                                        checked
                                                            .borrow_mut()
                                                            .push(format!("pin={next}"));
                                                    })
                                                    .build(),
                                            )),
                                    )
                                    .build(),
                            ))
                            .build(),
                    ))
                    .build(),
            ))
            .build(),
    )
}

/// Opens the context menu and its submenu, leaving the first submenu entry
/// focused.
fn open_context_submenu(harness: &mut TreeHarness) {
    let center = trigger_center(harness, "cm-trigger");
    harness.pointer_with_button(PointerPhase::Down, center, MouseButton::Right, true);
    harness.pointer_with_button(PointerPhase::Up, center, MouseButton::Right, false);
    press_key(harness, NamedKey::ArrowDown);
    assert_eq!(harness.focused(), harness.find("move-trigger"));
    press_key(harness, NamedKey::ArrowRight);
    assert!(
        visible(harness, "move-menu"),
        "ArrowRight opens the submenu"
    );
    assert_eq!(harness.focused(), harness.find("left"));
}

#[test]
fn a_context_menu_submenu_is_operated_by_keyboard() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(context_submenu(&log));
    open_context_submenu(&mut harness);
    press_key(&mut harness, NamedKey::Enter);
    assert_eq!(log.borrow().as_slice(), ["left"]);
    assert!(!visible(&harness, "move-menu"));
    assert!(!visible(&harness, "cm-menu"));
}

#[test]
fn a_checkbox_item_in_a_submenu_toggles_by_keyboard() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(context_submenu(&log));
    open_context_submenu(&mut harness);
    press_key(&mut harness, NamedKey::ArrowDown);
    let pin = harness.find("pin").expect("checkbox item");
    assert_eq!(harness.focused(), Some(pin));
    press_key(&mut harness, NamedKey::Enter);
    assert_eq!(log.borrow().as_slice(), ["pin=true"]);
}

/// Select with three sizes and a value log.
fn size_select(log: &Rc<RefCell<Vec<String>>>) -> impl View {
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
            .test_id("select-root")
            .placeholder("Pick a size")
            .on_value_change({
                let log = Rc::clone(log);
                move |value: String| log.borrow_mut().push(value)
            })
            .child(select::Trigger(
                select::TriggerProps::builder()
                    .label("Size")
                    .test_id("select-trigger")
                    .class(class("w-[160px] h-[32px]"))
                    .child(select::Value(
                        select::ValueProps::builder()
                            .test_id("select-value")
                            .build(),
                    ))
                    .build(),
            ))
            .child(select::Content(
                select::ContentProps::builder()
                    .test_id("select-list")
                    .class(class("w-[160px] h-[120px]"))
                    .children(
                        Children::new()
                            .child(entry("small", "Small", "opt-small"))
                            .child(entry("medium", "Medium", "opt-medium"))
                            .child(entry("large", "Large", "opt-large")),
                    )
                    .build(),
            ))
            .build(),
    )
}

#[test]
fn select_opens_with_roles_and_commits_the_highlighted_entry() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(size_select(&log));
    let trigger = harness.find("select-trigger").expect("trigger");
    assert_eq!(
        harness.a11y("select-trigger").map(|node| node.role),
        Some(AccessRole::ComboBox)
    );
    assert_eq!(
        harness.attr(trigger, "aria-expanded").as_deref(),
        Some("false")
    );
    assert_eq!(
        harness.attr(trigger, "data-placeholder").as_deref(),
        Some("true")
    );

    harness.click(trigger);
    assert_eq!(
        harness.attr(trigger, "aria-expanded").as_deref(),
        Some("true")
    );
    assert!(visible(&harness, "select-list"));
    assert_eq!(
        harness.a11y("select-list").map(|node| node.role),
        Some(AccessRole::ListBox)
    );
    assert_eq!(
        harness.a11y("opt-small").map(|node| node.role),
        Some(AccessRole::Option)
    );
    assert_eq!(
        harness.focused(),
        Some(trigger),
        "the focus stays on the trigger"
    );
    let active = harness
        .attr(trigger, "aria-activedescendant")
        .expect("active descendant");
    let small = harness.find("opt-small").expect("small");
    assert_eq!(harness.attr(small, "id").as_deref(), Some(active.as_str()));
    assert!(highlighted(&harness, "opt-small"));

    harness.key(NamedKey::ArrowDown);
    assert!(highlighted(&harness, "opt-medium"));
    assert!(!highlighted(&harness, "opt-small"));

    harness.key(NamedKey::Enter);
    assert_eq!(log.borrow().as_slice(), ["medium"]);
    assert_eq!(
        harness.attr(trigger, "aria-expanded").as_deref(),
        Some("false")
    );
    assert!(!visible(&harness, "select-list"));
    let medium = harness.find("opt-medium").expect("medium");
    assert_eq!(
        harness.attr(medium, "aria-selected").as_deref(),
        Some("true")
    );
    assert_eq!(harness.focused(), Some(trigger));
}

#[test]
fn select_arrows_and_typeahead_change_the_value_while_closed() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(size_select(&log));
    let trigger = harness.find("select-trigger").expect("trigger");
    harness.click(trigger);
    harness.key(NamedKey::Escape);
    assert!(!visible(&harness, "select-list"));
    assert_eq!(harness.focused(), Some(trigger));

    harness.key(NamedKey::ArrowDown);
    assert_eq!(log.borrow().as_slice(), ["small"]);
    harness.key(NamedKey::ArrowDown);
    assert_eq!(log.borrow().as_slice(), ["small", "medium"]);
    harness.key(NamedKey::ArrowUp);
    assert_eq!(log.borrow().as_slice(), ["small", "medium", "small"]);

    type_char(&mut harness, "l");
    assert_eq!(
        log.borrow().as_slice(),
        ["small", "medium", "small", "large"],
        "type-ahead selects the matching entry while closed"
    );
    assert_eq!(
        harness.attr(trigger, "data-placeholder").as_deref(),
        None,
        "a false bool attribute is absent, not \"false\""
    );
}

/// Combobox with three fruits; `on_select` and `on_value_change` share the log.
fn fruit_combobox(log: &Rc<RefCell<Vec<String>>>) -> impl View {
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
            .test_id("combo-root")
            .on_value_change({
                let log = Rc::clone(log);
                move |value: String| log.borrow_mut().push(value)
            })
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
fn typing_filters_the_options_and_points_at_the_active_one() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(fruit_combobox(&log));
    let input = harness.find("combo-input").expect("input");
    assert_eq!(
        harness.a11y("combo-input").map(|node| node.role),
        Some(AccessRole::ComboBox)
    );
    assert_eq!(
        harness.attr(input, "aria-expanded").as_deref(),
        Some("false")
    );
    harness.click(input);
    assert_eq!(harness.focused(), Some(input));

    type_char(&mut harness, "a");
    assert_eq!(
        harness.attr(input, "aria-expanded").as_deref(),
        Some("true")
    );
    assert!(visible(&harness, "combo-list"));
    assert_eq!(
        harness.a11y("combo-list").map(|node| node.role),
        Some(AccessRole::ListBox)
    );
    assert!(visible(&harness, "opt-apple"));
    assert!(visible(&harness, "opt-banana"));
    assert!(
        !visible(&harness, "opt-cherry"),
        "Cherry does not contain the typed text"
    );
    assert!(highlighted(&harness, "opt-apple"));
    let active = harness
        .attr(input, "aria-activedescendant")
        .expect("active descendant");
    let apple = harness.find("opt-apple").expect("apple");
    assert_eq!(harness.attr(apple, "id").as_deref(), Some(active.as_str()));

    type_char(&mut harness, "n");
    assert!(
        !visible(&harness, "opt-apple"),
        "Apple no longer matches the text an"
    );
    assert!(visible(&harness, "opt-banana"));
    assert!(highlighted(&harness, "opt-banana"));
}

#[test]
fn arrows_move_the_active_option_and_enter_commits() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(fruit_combobox(&log));
    let input = harness.find("combo-input").expect("input");
    harness.click(input);
    type_char(&mut harness, "a");
    assert!(highlighted(&harness, "opt-apple"));

    harness.key(NamedKey::ArrowDown);
    assert!(highlighted(&harness, "opt-banana"));
    assert!(!highlighted(&harness, "opt-apple"));
    harness.key(NamedKey::ArrowUp);
    assert!(highlighted(&harness, "opt-apple"));
    harness.key(NamedKey::ArrowDown);

    harness.key(NamedKey::Enter);
    assert_eq!(
        log.borrow().as_slice(),
        ["a", "Banana", "banana"],
        "typing updates the text, Enter commits the label and the option value"
    );
    assert_eq!(
        harness.attr(input, "aria-expanded").as_deref(),
        Some("false")
    );
    assert!(!visible(&harness, "combo-list"));
    let banana = harness.find("opt-banana").expect("banana");
    assert_eq!(
        harness.attr(banana, "aria-selected").as_deref(),
        Some("true"),
        "the committed label selects the option"
    );
    assert_eq!(harness.focused(), Some(input));
}

#[test]
fn backspace_edits_the_text_and_refilters() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(fruit_combobox(&log));
    let input = harness.find("combo-input").expect("input");
    harness.click(input);
    type_char(&mut harness, "a");
    type_char(&mut harness, "n");
    assert!(!visible(&harness, "opt-apple"));

    harness.key(NamedKey::Backspace);
    assert_eq!(log.borrow().as_slice(), ["a", "an", "a"]);
    assert!(
        visible(&harness, "opt-apple"),
        "deleting a character widens the filter again"
    );
    assert!(
        highlighted(&harness, "opt-banana"),
        "the highlight stays while the option still matches"
    );
}

/// Combobox whose options arrive asynchronously behind a `Show`.
fn async_combobox(
    log: &Rc<RefCell<Vec<String>>>,
    loading: Signal<bool>,
    has_results: Signal<bool>,
) -> impl View {
    combobox::Root(
        combobox::RootProps::builder()
            .test_id("combo-root")
            .loading(loading)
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
                        has_results,
                        || {
                            combobox::Item(
                                combobox::ItemProps::builder()
                                    .value("apple")
                                    .label("Apple")
                                    .test_id("opt-apple")
                                    .class(class("w-[160px] h-[28px]"))
                                    .build(),
                            )
                        },
                        rui_core::view::div,
                    ))
                    .build(),
            ))
            .build(),
    )
}

#[test]
fn async_results_report_busy_and_empty_states() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let loading = signal(true);
    let has_results = signal(false);
    let mut harness = TreeHarness::new(async_combobox(&log, loading, has_results));
    let input = harness.find("combo-input").expect("input");
    harness.click(input);
    type_char(&mut harness, "a");

    let list = harness.find("combo-list").expect("list");
    assert_eq!(harness.attr(list, "aria-busy").as_deref(), Some("true"));
    assert_eq!(
        harness.attr(list, "data-empty").as_deref(),
        Some("true"),
        "no option has arrived yet"
    );

    loading.set(false);
    has_results.set(true);
    harness.frame();
    harness.frame();
    assert_eq!(harness.attr(list, "aria-busy").as_deref(), Some("false"));
    assert_eq!(
        harness.attr(list, "data-empty").as_deref(),
        None,
        "a false bool attribute is absent, not \"false\""
    );
    assert!(visible(&harness, "opt-apple"));

    type_char(&mut harness, "p");
    assert!(
        highlighted(&harness, "opt-apple"),
        "the next keystroke highlights the arrived option"
    );
    harness.key(NamedKey::Enter);
    assert_eq!(log.borrow().as_slice(), ["apple"]);
}

#[test]
fn hovering_a_submenu_trigger_opens_it_after_the_delay() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(edit_menu(&log));
    open_menu(&mut harness);
    let center = trigger_center(&harness, "share-trigger");
    harness.pointer(PointerPhase::Move, center, false);
    assert!(
        !visible(&harness, "share-menu"),
        "the submenu waits for the hover delay"
    );
    harness.advance(Duration::from_millis(150));
    harness.frame();
    assert!(
        visible(&harness, "share-menu"),
        "the hover timer opens the submenu"
    );

    harness.pointer(
        PointerPhase::Move,
        rui_core::geom::Point::new(600.0, 450.0),
        false,
    );
    harness.advance(Duration::from_millis(400));
    harness.frame();
    harness.frame();
    assert!(
        !visible(&harness, "share-menu"),
        "leaving the trigger closes the submenu after the close delay"
    );
}

/// Moves the pointer onto the center of a node.
fn hover(harness: &mut TreeHarness, test_id: &str) {
    let center = trigger_center(harness, test_id);
    harness.pointer(PointerPhase::Move, center, false);
}

#[test]
fn removing_the_menu_with_a_pending_submenu_hover_timer_does_not_panic() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(edit_menu(&log));
    open_menu(&mut harness);
    hover(&mut harness, "share-trigger");
    assert!(
        !visible(&harness, "share-menu"),
        "the hover-open timer is pending"
    );

    harness.remove_component("root");
    harness.advance(Duration::from_millis(400));
    harness.frame();
    harness.frame();
    assert!(log.borrow().is_empty(), "no app callback runs");
}

#[test]
fn removing_a_submenu_trigger_cancels_its_pending_hover_open() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(edit_menu(&log));
    open_menu(&mut harness);
    hover(&mut harness, "share-trigger");
    assert!(
        !visible(&harness, "share-menu"),
        "the hover-open timer is pending"
    );

    harness.remove_component("share-trigger");
    harness.advance(Duration::from_millis(400));
    harness.frame();
    assert!(
        !visible(&harness, "share-menu"),
        "the pending hover open never fires after the trigger unmounted"
    );
    assert!(log.borrow().is_empty(), "no app callback runs");
}

#[test]
fn hovering_menu_items_moves_the_highlight_and_the_focus() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(edit_menu(&log));
    open_menu(&mut harness);
    for id in ["copy", "duplicate", "wrap", "large", "share-trigger", "cut"] {
        hover(&mut harness, id);
        assert!(highlighted(&harness, id), "{id} follows the pointer");
        assert_eq!(harness.focused(), harness.find(id), "{id} has the focus");
        for other in ["cut", "copy", "duplicate", "wrap", "large", "share-trigger"] {
            assert!(
                other == id || !highlighted(&harness, other),
                "{other} must not stay highlighted while {id} is hovered"
            );
        }
    }

    hover(&mut harness, "copy");
    press_key(&mut harness, NamedKey::ArrowDown);
    assert!(
        highlighted(&harness, "duplicate"),
        "the keyboard continues from the hovered item"
    );
}

#[test]
fn leaving_the_items_clears_the_highlight_and_keeps_the_keyboard_working() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(edit_menu(&log));
    open_menu(&mut harness);
    hover(&mut harness, "copy");
    hover(&mut harness, "delete");
    assert!(!highlighted(&harness, "copy"));
    assert!(
        !highlighted(&harness, "delete"),
        "a disabled item takes no highlight"
    );
    assert_eq!(harness.focused(), harness.find("menu"));

    press_key(&mut harness, NamedKey::Enter);
    assert!(log.borrow().is_empty(), "no item is active");
    assert!(visible(&harness, "menu"));
    press_key(&mut harness, NamedKey::ArrowDown);
    assert!(highlighted(&harness, "cut"));

    hover(&mut harness, "copy");
    harness.pointer(
        PointerPhase::Move,
        rui_core::geom::Point::new(600.0, 450.0),
        false,
    );
    assert!(!highlighted(&harness, "copy"));
    press_key(&mut harness, NamedKey::ArrowUp);
    assert!(highlighted(&harness, "share-trigger"));
    press_key(&mut harness, NamedKey::Escape);
    assert!(!visible(&harness, "menu"));
}

#[test]
fn hovering_context_menu_items_moves_the_highlight() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(context_menu(&log));
    let center = trigger_center(&harness, "cm-trigger");
    harness.pointer_with_button(PointerPhase::Down, center, MouseButton::Right, true);
    harness.pointer_with_button(PointerPhase::Up, center, MouseButton::Right, false);
    assert!(
        !highlighted(&harness, "cm-paste"),
        "opening by pointer highlights nothing"
    );
    for (id, other) in [("cm-copy", "cm-paste"), ("cm-paste", "cm-copy")] {
        hover(&mut harness, id);
        assert!(highlighted(&harness, id));
        assert!(!highlighted(&harness, other));
    }
}

#[test]
fn pressing_a_submenu_trigger_keeps_the_hover_opened_submenu_open() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(edit_menu(&log));
    open_menu(&mut harness);
    hover(&mut harness, "share-trigger");
    harness.advance(Duration::from_millis(150));
    harness.frame();
    assert!(visible(&harness, "share-menu"));
    let trigger = harness.find("share-trigger").expect("sub trigger");
    harness.click(trigger);
    assert!(visible(&harness, "share-menu"));
}

#[test]
fn a_held_arrow_key_runs_through_an_open_list() {
    let down = || Key::Named(NamedKey::ArrowDown);
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut harness = TreeHarness::new(fruit_combobox(&log));
    let input = harness.find("combo-input").expect("input");
    harness.click(input);
    harness.key_event(down(), KeyState::Pressed, true);
    assert!(!visible(&harness, "combo-list"), "a repeat opens nothing");
    harness.key_event(down(), KeyState::Pressed, false);
    assert!(highlighted(&harness, "opt-apple"));
    harness.key_event(down(), KeyState::Pressed, true);
    assert!(highlighted(&harness, "opt-banana"));
    harness.key_event(down(), KeyState::Pressed, true);
    assert!(highlighted(&harness, "opt-cherry"));
}

/// A menu whose panel animates in and out.
fn animated_menu() -> impl View {
    Root(
        RootProps::builder()
            .class(class("h-[400px]"))
            .child(Trigger(
                TriggerProps::builder()
                    .label("Edit")
                    .test_id("trigger")
                    .class(class("w-[120px] h-[32px]"))
                    .build(),
            ))
            .child(Content(
                ContentProps::builder()
                    .test_id("menu")
                    .class(class(
                        "w-[200px] h-[80px] data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=closed]:animate-out data-[state=closed]:fade-out-0",
                    ))
                    .child(Item(item("cut", "cut", "Cut", &Rc::default())))
                    .build(),
            ))
            .build(),
    )
}

#[test]
fn a_closed_menu_stays_visible_until_its_exit_animation_ends() {
    let mut harness = TreeHarness::new(animated_menu());
    open_menu(&mut harness);
    harness.advance(Duration::from_millis(200));
    harness.frame();
    let menu = harness.find("menu").expect("menu");
    assert_eq!(harness.attr(menu, "data-side").as_deref(), Some("bottom"));

    harness.key(NamedKey::Escape);
    harness.frame();
    harness.advance(Duration::from_millis(75));
    harness.frame();
    assert!(visible(&harness, "menu"), "fading out");
    assert_eq!(harness.attr(menu, "data-state").as_deref(), Some("closed"));
    harness.advance(Duration::from_millis(100));
    harness.frame();
    harness.frame();
    assert!(!visible(&harness, "menu"), "hidden after the animation");
    assert!(harness.find("cut").is_some(), "items stay mounted");
}

#[test]
fn a_menu_that_opens_during_its_exit_animation_stays_open() {
    let mut harness = TreeHarness::new(animated_menu());
    let trigger = open_menu(&mut harness);
    harness.advance(Duration::from_millis(200));
    harness.frame();
    harness.key(NamedKey::Escape);
    harness.frame();
    harness.advance(Duration::from_millis(50));
    harness.frame();
    harness.click(trigger);
    for _ in 0..4 {
        harness.advance(Duration::from_millis(100));
        harness.frame();
    }
    assert!(visible(&harness, "menu"));
}
