//! Harness tests for the RadioGroup primitive.

mod support;

use std::cell::RefCell;
use std::rc::Rc;

use rui_core::access::AccessRole;
use rui_core::reactive::signal;
use rui_core::view::{Children, div};
use rui_primitives::radio_group::{Item, ItemProps, Root, RootProps, RootPropsBuilder};
use rui_test::Query;
use support::{app_with, attr, class};

fn item(value: &str) -> ItemProps {
    ItemProps::builder()
        .value(value)
        .label(value.to_uppercase())
        .test_id(format!("item-{value}"))
        .class(class("w-[120px] h-[32px]"))
        .build()
}

fn group(props: RootPropsBuilder, items: Vec<ItemProps>) -> impl rui_core::view::View {
    let children = items
        .into_iter()
        .fold(Children::new(), |children, item| children.child(Item(item)));
    div().child(Root(props.children(children).build()))
}

fn three_items() -> Vec<ItemProps> {
    vec![item("a"), item("b"), item("c")]
}

#[test]
fn roles_and_names_are_exposed() {
    let Some(mut app) = app_with(group(
        RootProps::builder()
            .label("Size")
            .default_value("a")
            .class(class("w-[200px] h-[120px]")),
        three_items(),
    )) else {
        return;
    };
    app.query_one(&Query::by_role(AccessRole::RadioGroup).name("Size"))
        .expect("radiogroup by role and name");
    for value in ["a", "b", "c"] {
        app.query_one(&Query::by_role(AccessRole::Radio).name(value.to_uppercase()))
            .unwrap_or_else(|_| panic!("radio item {value} by role and name"));
    }
}

#[test]
fn uncontrolled_click_selects_and_notifies() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let target = seen.clone();
    let Some(mut app) = app_with(group(
        RootProps::builder()
            .default_value("a")
            .on_change(move |value: String| target.borrow_mut().push(value))
            .class(class("w-[200px] h-[120px]")),
        three_items(),
    )) else {
        return;
    };
    let b = app.query_one(&Query::by_test_id("item-b")).expect("item b");
    let b_id = b.node_id();
    let a_id = app
        .query_one(&Query::by_test_id("item-a"))
        .expect("item a")
        .node_id();
    assert_eq!(attr(&app, a_id, "aria-checked").as_deref(), Some("true"));
    assert_eq!(attr(&app, b_id, "aria-checked").as_deref(), Some("false"));

    app.click(Query::by_test_id("item-b")).expect("click");
    assert_eq!(seen.borrow().as_slice(), ["b".to_string()]);
    assert_eq!(attr(&app, b_id, "aria-checked").as_deref(), Some("true"));
    assert_eq!(attr(&app, b_id, "data-state").as_deref(), Some("checked"));
    assert_eq!(attr(&app, a_id, "aria-checked").as_deref(), Some("false"));
}

#[test]
fn controlled_value_follows_the_signal() {
    let value = signal(String::from("a"));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let target = seen.clone();
    let Some(mut app) = app_with(group(
        RootProps::builder()
            .value(value)
            .on_change(move |next: String| target.borrow_mut().push(next))
            .class(class("w-[200px] h-[120px]")),
        three_items(),
    )) else {
        return;
    };
    let b_id = app
        .query_one(&Query::by_test_id("item-b"))
        .expect("item b")
        .node_id();

    app.click(Query::by_test_id("item-b")).expect("click");
    assert_eq!(seen.borrow().as_slice(), ["b".to_string()]);
    assert_eq!(
        attr(&app, b_id, "aria-checked").as_deref(),
        Some("false"),
        "controlled value does not change without the owner"
    );

    value.set(String::from("b"));
    assert_eq!(attr(&app, b_id, "aria-checked").as_deref(), Some("true"));
}

#[test]
fn arrow_keys_move_focus_and_selection() {
    let Some(mut app) = app_with(group(
        RootProps::builder()
            .default_value("a")
            .class(class("w-[200px] h-[120px]")),
        three_items(),
    )) else {
        return;
    };
    app.click(Query::by_test_id("item-a"))
        .expect("click focuses a");

    app.key("ArrowDown").expect("arrow down");
    let b = app.query_one(&Query::by_test_id("item-b")).expect("item b");
    assert!(b.focused, "arrow moves focus to the next item");
    let b_id = b.node_id();
    assert_eq!(
        attr(&app, b_id, "aria-checked").as_deref(),
        Some("true"),
        "radio groups select on arrow navigation"
    );

    app.key("ArrowRight").expect("arrow right");
    let c = app.query_one(&Query::by_test_id("item-c")).expect("item c");
    assert!(c.focused, "all four arrows navigate per APG");
    let c_id = c.node_id();
    assert_eq!(attr(&app, c_id, "aria-checked").as_deref(), Some("true"));

    app.key("ArrowDown").expect("arrow down wraps");
    let a = app.query_one(&Query::by_test_id("item-a")).expect("item a");
    assert!(a.focused, "navigation wraps around at the end");
}

#[test]
fn roving_tabindex_marks_the_selected_item() {
    let Some(mut app) = app_with(group(
        RootProps::builder()
            .default_value("b")
            .class(class("w-[200px] h-[120px]")),
        three_items(),
    )) else {
        return;
    };
    for (value, expected) in [("a", "-1"), ("b", "0"), ("c", "-1")] {
        let id = app
            .query_one(&Query::by_test_id(format!("item-{value}")))
            .expect("item")
            .node_id();
        assert_eq!(
            attr(&app, id, "tabindex").as_deref(),
            Some(expected),
            "tabindex of item {value}"
        );
    }
}

#[test]
fn first_enabled_item_is_tabbable_without_selection() {
    let Some(mut app) = app_with(group(
        RootProps::builder().class(class("w-[200px] h-[120px]")),
        three_items(),
    )) else {
        return;
    };
    let a_id = app
        .query_one(&Query::by_test_id("item-a"))
        .expect("item a")
        .node_id();
    let b_id = app
        .query_one(&Query::by_test_id("item-b"))
        .expect("item b")
        .node_id();
    assert_eq!(attr(&app, a_id, "tabindex").as_deref(), Some("0"));
    assert_eq!(attr(&app, b_id, "tabindex").as_deref(), Some("-1"));
}

#[test]
fn disabled_items_are_skipped_during_navigation() {
    let items = vec![
        item("a"),
        ItemProps::builder()
            .value("b")
            .label("B")
            .test_id("item-b")
            .class(class("w-[120px] h-[32px]"))
            .disabled(true)
            .build(),
        item("c"),
    ];
    let Some(mut app) = app_with(group(
        RootProps::builder()
            .default_value("a")
            .class(class("w-[200px] h-[120px]")),
        items,
    )) else {
        return;
    };
    app.click(Query::by_test_id("item-a"))
        .expect("click focuses a");
    app.key("ArrowDown").expect("arrow down");
    let c = app.query_one(&Query::by_test_id("item-c")).expect("item c");
    assert!(c.focused, "the disabled item is skipped");
    let c_id = c.node_id();
    assert_eq!(attr(&app, c_id, "aria-checked").as_deref(), Some("true"));
}

#[test]
fn space_on_the_selected_item_does_not_notify_again() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let target = seen.clone();
    let Some(mut app) = app_with(group(
        RootProps::builder()
            .default_value("a")
            .on_change(move |value: String| target.borrow_mut().push(value))
            .class(class("w-[200px] h-[120px]")),
        three_items(),
    )) else {
        return;
    };
    app.click(Query::by_test_id("item-b"))
        .expect("click selects b");
    assert_eq!(seen.borrow().as_slice(), ["b".to_string()]);

    app.key("Space").expect("space on the selected item");
    assert_eq!(
        seen.borrow().as_slice(),
        ["b".to_string()],
        "no change notification when the value is unchanged"
    );
}
