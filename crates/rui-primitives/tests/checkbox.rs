//! Harness tests for the Checkbox primitive.

mod support;

use std::cell::Cell;
use std::rc::Rc;

use rui_core::access::AccessRole;
use rui_core::reactive::signal;
use rui_core::view::{Children, div};
use rui_primitives::checkbox::{
    CheckState, Indicator, IndicatorProps, Root, RootProps, RootPropsBuilder,
};
use rui_test::Query;
use support::{app_with, attr, class};

fn checkbox(props: RootProps) -> impl rui_core::view::View {
    div().child(Root(props))
}

fn sized(props: RootPropsBuilder) -> RootProps {
    props.class(class("w-[40px] h-[40px]")).build()
}

#[test]
fn role_name_and_initial_state() {
    let Some(mut app) = app_with(checkbox(sized(
        RootProps::builder().label("Accept terms").test_id("terms"),
    ))) else {
        return;
    };
    let box_el = app
        .query_one(&Query::by_role(AccessRole::Checkbox).name("Accept terms"))
        .expect("checkbox by role and name");
    assert_eq!(box_el.test_id.as_deref(), Some("terms"));
    let id = box_el.node_id();
    assert_eq!(attr(&app, id, "aria-checked").as_deref(), Some("false"));
    assert_eq!(attr(&app, id, "data-state").as_deref(), Some("unchecked"));
}

#[test]
fn uncontrolled_click_toggles_and_notifies() {
    let seen = Rc::new(Cell::new(CheckState::Unchecked));
    let target = seen.clone();
    let Some(mut app) = app_with(checkbox(sized(
        RootProps::builder()
            .label("Accept terms")
            .test_id("terms")
            .on_change(move |state: CheckState| target.set(state)),
    ))) else {
        return;
    };
    let id = app
        .query_one(&Query::by_test_id("terms"))
        .expect("checkbox")
        .node_id();

    app.click(Query::by_test_id("terms")).expect("click");
    assert_eq!(seen.get(), CheckState::Checked);
    assert_eq!(attr(&app, id, "aria-checked").as_deref(), Some("true"));
    assert_eq!(attr(&app, id, "data-state").as_deref(), Some("checked"));

    app.click(Query::by_test_id("terms")).expect("click");
    assert_eq!(seen.get(), CheckState::Unchecked);
    assert_eq!(attr(&app, id, "aria-checked").as_deref(), Some("false"));
}

#[test]
fn controlled_state_follows_the_signal() {
    let checked = signal(CheckState::Unchecked);
    let seen = Rc::new(Cell::new(CheckState::Unchecked));
    let target = seen.clone();
    let Some(mut app) = app_with(checkbox(sized(
        RootProps::builder()
            .label("Accept terms")
            .test_id("terms")
            .checked(checked)
            .on_change(move |state: CheckState| target.set(state)),
    ))) else {
        return;
    };
    let id = app
        .query_one(&Query::by_test_id("terms"))
        .expect("checkbox")
        .node_id();

    app.click(Query::by_test_id("terms")).expect("click");
    assert_eq!(
        seen.get(),
        CheckState::Checked,
        "on_change reports the next state"
    );
    assert_eq!(
        attr(&app, id, "aria-checked").as_deref(),
        Some("false"),
        "controlled state does not change without the owner"
    );

    checked.set(CheckState::Checked);
    assert_eq!(
        attr(&app, id, "aria-checked").as_deref(),
        Some("true"),
        "owner update is reflected"
    );
}

#[test]
fn space_toggles_the_focused_checkbox() {
    let Some(mut app) = app_with(checkbox(sized(
        RootProps::builder().label("Accept terms").test_id("terms"),
    ))) else {
        return;
    };
    let id = app
        .query_one(&Query::by_test_id("terms"))
        .expect("checkbox")
        .node_id();
    app.click(Query::by_test_id("terms"))
        .expect("click focuses");
    assert_eq!(attr(&app, id, "aria-checked").as_deref(), Some("true"));

    app.key("Space").expect("space");
    assert_eq!(
        attr(&app, id, "aria-checked").as_deref(),
        Some("false"),
        "Space toggles on key up"
    );
}

#[test]
fn indeterminate_moves_to_checked_on_activation() {
    let Some(mut app) = app_with(checkbox(sized(
        RootProps::builder()
            .label("Select all")
            .test_id("all")
            .default_checked(CheckState::Indeterminate),
    ))) else {
        return;
    };
    let id = app
        .query_one(&Query::by_test_id("all"))
        .expect("checkbox")
        .node_id();
    assert_eq!(attr(&app, id, "aria-checked").as_deref(), Some("mixed"));
    assert_eq!(
        attr(&app, id, "data-state").as_deref(),
        Some("indeterminate")
    );

    app.click(Query::by_test_id("all")).expect("click");
    assert_eq!(attr(&app, id, "aria-checked").as_deref(), Some("true"));
    assert_eq!(attr(&app, id, "data-state").as_deref(), Some("checked"));
}

#[test]
fn disabled_blocks_activation() {
    let Some(mut app) = app_with(checkbox(sized(
        RootProps::builder()
            .label("Accept terms")
            .test_id("terms")
            .disabled(true),
    ))) else {
        return;
    };
    let box_el = app
        .query_one(&Query::by_test_id("terms"))
        .expect("checkbox");
    assert!(box_el.disabled);
    let id = box_el.node_id();
    assert_eq!(attr(&app, id, "data-disabled").as_deref(), Some("true"));

    app.click(Query::by_test_id("terms")).expect("click");
    app.key("Space").expect("space");
    assert_eq!(attr(&app, id, "aria-checked").as_deref(), Some("false"));
}

#[test]
fn indicator_mirrors_the_root_state() {
    let Some(mut app) = app_with(
        div().child(Root(
            RootProps::builder()
                .class(class("w-[40px] h-[40px]"))
                .label("Accept terms")
                .test_id("terms")
                .children(
                    Children::new()
                        .child(Indicator(IndicatorProps::builder().test_id("tick").build())),
                )
                .build(),
        )),
    ) else {
        return;
    };
    let tick_id = support::find_by_test_id(&app, "tick").expect("indicator in tree");
    assert_eq!(
        attr(&app, tick_id, "data-state").as_deref(),
        Some("unchecked")
    );
    assert_eq!(attr(&app, tick_id, "aria-hidden").as_deref(), Some("true"));

    app.click(Query::by_test_id("terms")).expect("click");
    assert_eq!(
        attr(&app, tick_id, "data-state").as_deref(),
        Some("checked"),
        "indicator follows the root state"
    );
}
