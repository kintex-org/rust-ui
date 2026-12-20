//! Harness tests for the ToggleGroup primitive.

mod support;

use std::cell::RefCell;
use std::rc::Rc;

use rui_core::access::{AccessChecked, AccessRole};
use rui_core::events::Modifiers;
use rui_core::reactive::signal;
use rui_core::view::{Children, View, div};
use rui_primitives::pressable::{Pressable, PressableProps};
use rui_primitives::roving::{Direction, Orientation};
use rui_primitives::toggle_group::{Item, ItemProps, Root, RootProps, RootPropsBuilder};
use rui_test::{HeadlessApp, Query};
use support::{app_with, attr, class, find_by_test_id};

/// Items a to d, where c is disabled, between two buttons.
fn group(root: RootPropsBuilder) -> impl View {
    let mut items = Children::new();
    for value in ["a", "b", "c", "d"] {
        items = items.child(Item(
            ItemProps::builder()
                .value(value)
                .label(value)
                .test_id(value)
                .disabled(value == "c")
                .class(class("w-[40px] h-[40px]"))
                .build(),
        ));
    }
    let button = |name: &'static str| {
        Pressable(
            PressableProps::builder()
                .test_id(name)
                .class(class("w-[40px] h-[40px]"))
                .build(),
        )
    };
    div()
        .child(button("before"))
        .child(Root(root.test_id("group").children(items).build()))
        .child(button("after"))
}

fn pressed(app: &mut HeadlessApp) -> String {
    let ids = ["a", "b", "c", "d"].map(|value| {
        let item = app.query_one(&Query::by_test_id(value)).expect(value);
        (value, item.node_id())
    });
    ids.iter()
        .filter(|(_, id)| app.access_map()[id].checked == Some(AccessChecked::True))
        .map(|(value, _)| *value)
        .collect()
}

fn focused(app: &HeadlessApp) -> Option<String> {
    let node = app.tree().node(app.tree().focus().focused()?)?;
    node.test_id().map(String::from)
}

fn press(app: &mut HeadlessApp, keys: &[(&str, &str)]) {
    for (key, expected) in keys {
        app.key(key).unwrap();
        assert_eq!(focused(app).as_deref(), Some(*expected), "{key}");
    }
}

#[test]
fn single_selection_replaces_and_clears() {
    let Some(mut app) = app_with(group(RootProps::builder().default_value(["a"]))) else {
        return;
    };
    app.query_one(&Query::by_role(AccessRole::Group)).unwrap();
    app.query_one(&Query::by_role(AccessRole::Radio).name("a"))
        .expect("one of several");
    for (item, expected) in [("b", "b"), ("b", ""), ("c", ""), ("d", "d")] {
        app.click(Query::by_test_id(item)).unwrap();
        assert_eq!(pressed(&mut app), expected, "{item}");
    }
}

#[test]
fn multiple_selection_toggles_each_item() {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let seen = changes.clone();
    let Some(mut app) = app_with(group(
        RootProps::builder()
            .multiple(true)
            .default_value(["b"])
            .on_change(move |next: Vec<String>| seen.borrow_mut().push(next.join(""))),
    )) else {
        return;
    };
    app.query_one(&Query::by_role(AccessRole::Button).name("a"))
        .expect("toggle button");
    for (item, expected) in [("a", "ab"), ("b", "a"), ("d", "ad")] {
        app.click(Query::by_test_id(item)).unwrap();
        assert_eq!(pressed(&mut app), expected, "{item}");
    }
    assert_eq!(*changes.borrow(), ["ba", "a", "ad"]);
}

#[test]
fn arrows_home_and_end_move_the_focus_without_pressing() {
    let Some(mut app) = app_with(group(RootProps::builder())) else {
        return;
    };
    app.click(Query::by_test_id("before")).unwrap();
    press(
        &mut app,
        &[
            ("Tab", "a"),
            ("ArrowDown", "a"),
            ("ArrowRight", "b"),
            ("ArrowRight", "d"),
            ("ArrowRight", "a"),
            ("ArrowLeft", "d"),
            ("Home", "a"),
            ("End", "d"),
        ],
    );
    assert_eq!(pressed(&mut app), "");
    app.key("Space").unwrap();
    assert_eq!(pressed(&mut app), "d");
    app.key("Home").unwrap();
    app.key("Enter").unwrap();
    assert_eq!(pressed(&mut app), "a");
}

#[test]
fn orientation_direction_and_edges_follow_the_props() {
    let vertical = RootProps::builder()
        .orientation(Orientation::Vertical)
        .loops(false);
    let Some(mut app) = app_with(group(vertical)) else {
        return;
    };
    app.click(Query::by_test_id("a")).unwrap();
    press(
        &mut app,
        &[
            ("ArrowUp", "a"),
            ("ArrowRight", "a"),
            ("ArrowDown", "b"),
            ("ArrowDown", "d"),
            ("ArrowDown", "d"),
        ],
    );

    let Some(mut app) = app_with(group(RootProps::builder().direction(Direction::Rtl))) else {
        return;
    };
    app.click(Query::by_test_id("a")).unwrap();
    press(&mut app, &[("ArrowLeft", "b"), ("ArrowRight", "a")]);
}

#[test]
fn the_group_is_one_tab_stop() {
    let Some(mut app) = app_with(group(
        RootProps::builder()
            .multiple(true)
            .default_value(["b", "d"]),
    )) else {
        return;
    };
    app.click(Query::by_test_id("before")).unwrap();
    // Tab enters at the first pressed item and leaves from any item, even when
    // a pressed one follows.
    press(
        &mut app,
        &[("Tab", "b"), ("ArrowLeft", "a"), ("Tab", "after")],
    );
    app.key_with("Tab", Modifiers::new(true, false, false, false))
        .unwrap();
    assert_eq!(focused(&app).as_deref(), Some("b"));
}

#[test]
fn controlled_value_and_disabled_group() {
    let value = signal(vec![String::from("a")]);
    let disabled = signal(false);
    let Some(mut app) = app_with(group(RootProps::builder().value(value).disabled(disabled)))
    else {
        return;
    };
    app.click(Query::by_test_id("b")).unwrap();
    assert_eq!(pressed(&mut app), "a");
    value.set(vec![String::from("b")]);
    app.advance_time(std::time::Duration::ZERO).unwrap();
    assert_eq!(pressed(&mut app), "b");
    disabled.set(true);
    app.advance_time(std::time::Duration::ZERO).unwrap();
    for item in ["a", "b", "d"] {
        assert!(app.query_one(&Query::by_test_id(item)).unwrap().disabled);
    }
}

#[test]
fn only_the_items_at_the_ends_are_marked() {
    let Some(app) = app_with(group(RootProps::builder())) else {
        return;
    };
    for (item, ends) in [
        ("a", [true, false]),
        ("b", [false; 2]),
        ("d", [false, true]),
    ] {
        let node = find_by_test_id(&app, item).expect(item);
        let marked = ["data-first", "data-last"]
            .map(|name| attr(&app, node, name).as_deref() == Some("true"));
        assert_eq!(marked, ends, "{item}");
    }
}
