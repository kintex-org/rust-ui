//! Harness tests for the Tabs primitive.

mod support;

use std::cell::RefCell;
use std::rc::Rc;

use rui_core::access::AccessRole;
use rui_core::reactive::signal;
use rui_core::view::{Children, div};
use rui_primitives::roving::Orientation;
use rui_primitives::tabs::{
    ActivationMode, List, ListProps, Panel, PanelProps, Root, RootProps, RootPropsBuilder, Tab,
    TabProps,
};
use rui_test::Query;
use support::{app_with, attr, class};

fn tab(value: &str) -> TabProps {
    TabProps::builder()
        .value(value)
        .label(value.to_uppercase())
        .test_id(format!("tab-{value}"))
        .class(class("w-[100px] h-[32px]"))
        .build()
}

fn tabs(props: RootPropsBuilder, activation: Option<ActivationMode>) -> impl rui_core::view::View {
    let mut builder = props.class(class("w-[400px] h-[200px]"));
    if let Some(activation) = activation {
        builder = builder.activation(activation);
    }
    let list = List(
        ListProps::builder()
            .label("Views")
            .test_id("list")
            .children(
                Children::new()
                    .child(Tab(tab("one")))
                    .child(Tab(tab("two")))
                    .child(Tab(TabProps::builder()
                        .value("three")
                        .label("THREE")
                        .test_id("tab-three")
                        .class(class("w-[100px] h-[32px]"))
                        .build())),
            )
            .build(),
    );
    let panels = Children::new()
        .child(Panel(
            PanelProps::builder()
                .value("one")
                .test_id("panel-one")
                .class(class("w-[400px] h-[100px]"))
                .build(),
        ))
        .child(Panel(
            PanelProps::builder()
                .value("two")
                .test_id("panel-two")
                .class(class("w-[400px] h-[100px]"))
                .build(),
        ))
        .child(Panel(
            PanelProps::builder()
                .value("three")
                .test_id("panel-three")
                .class(class("w-[400px] h-[100px]"))
                .build(),
        ));
    div().child(Root(
        builder
            .children(Children::new().child(list).child(panels))
            .build(),
    ))
}

#[test]
fn roles_and_names_are_exposed() {
    let Some(mut app) = app_with(tabs(RootProps::builder().default_value("one"), None)) else {
        return;
    };
    app.query_one(&Query::by_role(AccessRole::TabList).name("Views"))
        .expect("tablist by role and name");
    app.query_one(&Query::by_role(AccessRole::Tab).name("ONE"))
        .expect("tab by role and name");
    app.query_one(&Query::by_role(AccessRole::TabPanel))
        .expect("active panel by role");
}

#[test]
fn click_activates_and_shows_the_matching_panel() {
    let Some(mut app) = app_with(tabs(RootProps::builder().default_value("one"), None)) else {
        return;
    };
    let one_id = app
        .query_one(&Query::by_test_id("tab-one"))
        .expect("tab one")
        .node_id();
    let two_id = app
        .query_one(&Query::by_test_id("tab-two"))
        .expect("tab two")
        .node_id();
    assert_eq!(attr(&app, one_id, "aria-selected").as_deref(), Some("true"));
    assert_eq!(
        attr(&app, two_id, "aria-selected").as_deref(),
        Some("false")
    );
    assert_eq!(
        app.query(&Query::by_test_id("panel-one"))
            .expect("query")
            .len(),
        1,
        "active panel is visible"
    );
    assert_eq!(
        app.query(&Query::by_test_id("panel-two"))
            .expect("query")
            .len(),
        0,
        "inactive panel is hidden from the accessibility tree"
    );

    app.click(Query::by_test_id("tab-two")).expect("click");
    assert_eq!(attr(&app, two_id, "aria-selected").as_deref(), Some("true"));
    assert_eq!(attr(&app, two_id, "data-state").as_deref(), Some("active"));
    assert_eq!(
        attr(&app, one_id, "aria-selected").as_deref(),
        Some("false")
    );
    assert_eq!(
        app.query(&Query::by_test_id("panel-two"))
            .expect("query")
            .len(),
        1,
        "newly active panel is visible"
    );
    assert_eq!(
        app.query(&Query::by_test_id("panel-one"))
            .expect("query")
            .len(),
        0,
        "previously active panel is hidden"
    );
}

#[test]
fn automatic_activation_follows_arrow_focus() {
    let Some(mut app) = app_with(tabs(RootProps::builder().default_value("one"), None)) else {
        return;
    };
    app.click(Query::by_test_id("tab-one"))
        .expect("click focuses one");

    app.key("ArrowRight").expect("arrow right");
    let two = app
        .query_one(&Query::by_test_id("tab-two"))
        .expect("tab two");
    assert!(two.focused, "arrow moves focus");
    let two_id = two.node_id();
    assert_eq!(
        attr(&app, two_id, "aria-selected").as_deref(),
        Some("true"),
        "automatic activation selects the focused tab"
    );

    app.key("End").expect("end");
    let three = app
        .query_one(&Query::by_test_id("tab-three"))
        .expect("tab three");
    assert!(three.focused, "End moves focus to the last tab");
    let three_id = three.node_id();
    assert_eq!(
        attr(&app, three_id, "aria-selected").as_deref(),
        Some("true")
    );

    app.key("ArrowRight").expect("arrow right wraps");
    let one = app
        .query_one(&Query::by_test_id("tab-one"))
        .expect("tab one");
    assert!(one.focused, "navigation wraps around");
}

#[test]
fn manual_activation_waits_for_enter_or_space() {
    let Some(mut app) = app_with(tabs(
        RootProps::builder().default_value("one"),
        Some(ActivationMode::Manual),
    )) else {
        return;
    };
    app.click(Query::by_test_id("tab-one"))
        .expect("click focuses one");

    app.key("ArrowRight").expect("arrow right");
    let two = app
        .query_one(&Query::by_test_id("tab-two"))
        .expect("tab two");
    assert!(two.focused, "arrow moves focus");
    let two_id = two.node_id();
    let one_id = app
        .query_one(&Query::by_test_id("tab-one"))
        .expect("tab one")
        .node_id();
    assert_eq!(
        attr(&app, one_id, "aria-selected").as_deref(),
        Some("true"),
        "manual activation keeps the previous selection"
    );
    assert_eq!(
        attr(&app, two_id, "aria-selected").as_deref(),
        Some("false")
    );

    app.key("Enter").expect("enter");
    assert_eq!(
        attr(&app, two_id, "aria-selected").as_deref(),
        Some("true"),
        "Enter activates the focused tab"
    );

    app.key("ArrowRight").expect("arrow right");
    app.key("Space").expect("space");
    let three_id = app
        .query_one(&Query::by_test_id("tab-three"))
        .expect("tab three")
        .node_id();
    assert_eq!(
        attr(&app, three_id, "aria-selected").as_deref(),
        Some("true"),
        "Space activates the focused tab"
    );
}

#[test]
fn controlled_value_follows_the_signal() {
    let value = signal(String::from("one"));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let target = seen.clone();
    let Some(mut app) = app_with(tabs(
        RootProps::builder()
            .value(value)
            .on_change(move |next: String| target.borrow_mut().push(next)),
        None,
    )) else {
        return;
    };
    let two_id = app
        .query_one(&Query::by_test_id("tab-two"))
        .expect("tab two")
        .node_id();

    app.click(Query::by_test_id("tab-two")).expect("click");
    assert_eq!(seen.borrow().as_slice(), ["two".to_string()]);
    assert_eq!(
        attr(&app, two_id, "aria-selected").as_deref(),
        Some("false"),
        "controlled value does not change without the owner"
    );

    value.set(String::from("two"));
    assert_eq!(attr(&app, two_id, "aria-selected").as_deref(), Some("true"));
}

#[test]
fn disabled_tabs_are_skipped_during_navigation() {
    let list = List(
        ListProps::builder()
            .children(
                Children::new()
                    .child(Tab(tab("one")))
                    .child(Tab(TabProps::builder()
                        .value("two")
                        .label("TWO")
                        .test_id("tab-two")
                        .class(class("w-[100px] h-[32px]"))
                        .disabled(true)
                        .build()))
                    .child(Tab(tab("three"))),
            )
            .build(),
    );
    let Some(mut app) = app_with(
        div().child(Root(
            RootProps::builder()
                .default_value("one")
                .class(class("w-[400px] h-[200px]"))
                .children(Children::new().child(list))
                .build(),
        )),
    ) else {
        return;
    };
    app.click(Query::by_test_id("tab-one"))
        .expect("click focuses one");
    app.key("ArrowRight").expect("arrow right");
    let three = app
        .query_one(&Query::by_test_id("tab-three"))
        .expect("tab three");
    assert!(three.focused, "the disabled tab is skipped");
}

#[test]
fn vertical_orientation_uses_up_and_down_arrows() {
    let Some(mut app) = app_with(tabs(
        RootProps::builder()
            .default_value("one")
            .orientation(Orientation::Vertical),
        None,
    )) else {
        return;
    };
    let list_id = app
        .query_one(&Query::by_test_id("list"))
        .expect("list")
        .node_id();
    assert_eq!(
        attr(&app, list_id, "aria-orientation").as_deref(),
        Some("vertical")
    );

    app.click(Query::by_test_id("tab-one"))
        .expect("click focuses one");
    app.key("ArrowDown").expect("arrow down");
    let two = app
        .query_one(&Query::by_test_id("tab-two"))
        .expect("tab two");
    assert!(two.focused, "ArrowDown navigates in vertical orientation");
    let two_id = two.node_id();
    assert_eq!(attr(&app, two_id, "aria-selected").as_deref(), Some("true"));

    app.key("ArrowRight").expect("arrow right");
    let two = app
        .query_one(&Query::by_test_id("tab-two"))
        .expect("tab two");
    assert!(
        two.focused,
        "ArrowRight does not navigate in vertical orientation"
    );
}

#[test]
fn roving_tabindex_marks_the_active_tab() {
    let Some(mut app) = app_with(tabs(RootProps::builder().default_value("two"), None)) else {
        return;
    };
    for (value, expected) in [("one", "-1"), ("two", "0"), ("three", "-1")] {
        let id = app
            .query_one(&Query::by_test_id(format!("tab-{value}")))
            .expect("tab")
            .node_id();
        assert_eq!(
            attr(&app, id, "tabindex").as_deref(),
            Some(expected),
            "tabindex of tab {value}"
        );
    }
}
