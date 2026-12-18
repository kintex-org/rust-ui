//! Harness tests for the Switch primitive.

mod support;

use std::cell::Cell;
use std::rc::Rc;

use rui_core::access::AccessRole;
use rui_core::reactive::signal;
use rui_core::view::{Children, div};
use rui_primitives::switch::{Root, RootProps, RootPropsBuilder, Thumb, ThumbProps};
use rui_test::Query;
use support::{app_with, attr, class};

fn sized(props: RootPropsBuilder) -> RootProps {
    props.class(class("w-[80px] h-[40px]")).build()
}

#[test]
fn role_name_and_initial_state() {
    let Some(mut app) = app_with(div().child(Root(sized(
        RootProps::builder().label("Wi-Fi").test_id("wifi"),
    )))) else {
        return;
    };
    let switch = app
        .query_one(&Query::by_role(AccessRole::Switch).name("Wi-Fi"))
        .expect("switch by role and name");
    assert_eq!(switch.test_id.as_deref(), Some("wifi"));
    let id = switch.node_id();
    assert_eq!(attr(&app, id, "aria-checked").as_deref(), Some("false"));
    assert_eq!(attr(&app, id, "data-state").as_deref(), Some("unchecked"));
}

#[test]
fn uncontrolled_click_and_space_toggle() {
    let seen = Rc::new(Cell::new(false));
    let target = seen.clone();
    let Some(mut app) = app_with(
        div().child(Root(sized(
            RootProps::builder()
                .label("Wi-Fi")
                .test_id("wifi")
                .on_change(move |checked: bool| target.set(checked)),
        ))),
    ) else {
        return;
    };
    let id = app
        .query_one(&Query::by_test_id("wifi"))
        .expect("switch")
        .node_id();

    app.click(Query::by_test_id("wifi")).expect("click");
    assert!(seen.get());
    assert_eq!(attr(&app, id, "aria-checked").as_deref(), Some("true"));
    assert_eq!(attr(&app, id, "data-state").as_deref(), Some("checked"));

    app.key("Space").expect("space");
    assert!(!seen.get(), "Space toggles on key up");
    assert_eq!(attr(&app, id, "aria-checked").as_deref(), Some("false"));
}

#[test]
fn controlled_state_follows_the_signal() {
    let checked = signal(false);
    let seen = Rc::new(Cell::new(false));
    let target = seen.clone();
    let Some(mut app) = app_with(
        div().child(Root(sized(
            RootProps::builder()
                .label("Wi-Fi")
                .test_id("wifi")
                .checked(checked)
                .on_change(move |value: bool| target.set(value)),
        ))),
    ) else {
        return;
    };
    let id = app
        .query_one(&Query::by_test_id("wifi"))
        .expect("switch")
        .node_id();

    app.click(Query::by_test_id("wifi")).expect("click");
    assert!(seen.get(), "on_change reports the next state");
    assert_eq!(
        attr(&app, id, "aria-checked").as_deref(),
        Some("false"),
        "controlled state does not change without the owner"
    );

    checked.set(true);
    assert_eq!(attr(&app, id, "aria-checked").as_deref(), Some("true"));
    assert_eq!(attr(&app, id, "data-state").as_deref(), Some("checked"));
}

#[test]
fn disabled_blocks_activation() {
    let Some(mut app) = app_with(
        div().child(Root(sized(
            RootProps::builder()
                .label("Wi-Fi")
                .test_id("wifi")
                .disabled(true),
        ))),
    ) else {
        return;
    };
    let switch = app.query_one(&Query::by_test_id("wifi")).expect("switch");
    assert!(switch.disabled);
    let id = switch.node_id();

    app.click(Query::by_test_id("wifi")).expect("click");
    app.key("Space").expect("space");
    assert_eq!(attr(&app, id, "aria-checked").as_deref(), Some("false"));
}

#[test]
fn thumb_mirrors_the_root_state() {
    let Some(mut app) = app_with(
        div().child(Root(
            RootProps::builder()
                .class(class("w-[80px] h-[40px]"))
                .label("Wi-Fi")
                .test_id("wifi")
                .children(
                    Children::new().child(Thumb(ThumbProps::builder().test_id("knob").build())),
                )
                .build(),
        )),
    ) else {
        return;
    };
    let knob_id = support::find_by_test_id(&app, "knob").expect("thumb in tree");
    assert_eq!(
        attr(&app, knob_id, "data-state").as_deref(),
        Some("unchecked")
    );

    app.click(Query::by_test_id("wifi")).expect("click");
    assert_eq!(
        attr(&app, knob_id, "data-state").as_deref(),
        Some("checked"),
        "thumb follows the root state"
    );
}
