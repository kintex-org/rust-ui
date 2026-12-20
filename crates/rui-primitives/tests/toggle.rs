//! Harness tests for the Toggle primitive.

mod support;

use std::cell::Cell;
use std::rc::Rc;

use rui_core::access::{AccessChecked, AccessRole};
use rui_core::reactive::signal;
use rui_core::view::{Children, View, div, text};
use rui_primitives::toggle::{Toggle, ToggleProps, TogglePropsBuilder};
use rui_test::{HeadlessApp, Query};
use support::{app_with, attr, class};

fn toggle(props: TogglePropsBuilder) -> impl View {
    div().child(Toggle(props.class(class("w-[40px] h-[40px]")).build()))
}

fn bold() -> Query {
    Query::by_role(AccessRole::Button).name("Bold")
}

/// Pressed state of the access node, checked against the attributes.
fn pressed(app: &mut HeadlessApp) -> bool {
    let id = app.query_one(&bold()).expect("toggle").node_id();
    let on = app.access_map()[&id].checked == Some(AccessChecked::True);
    assert_eq!(attr(app, id, "aria-pressed"), Some(on.to_string()));
    let state = if on { "on" } else { "off" };
    assert_eq!(attr(app, id, "data-state").as_deref(), Some(state));
    on
}

#[test]
fn click_enter_and_space_toggle_once_each() {
    let changes = Rc::new(Cell::new(0));
    let count = changes.clone();
    let Some(mut app) = app_with(toggle(
        ToggleProps::builder()
            .children(Children::new().child(text("Bold")))
            .on_change(move |_: bool| count.set(count.get() + 1)),
    )) else {
        return;
    };
    assert!(!pressed(&mut app));
    app.click(bold()).unwrap();
    assert!(pressed(&mut app));
    app.key("Enter").unwrap();
    assert!(!pressed(&mut app));
    app.key("Space").unwrap();
    assert!(pressed(&mut app));
    assert_eq!(changes.get(), 3);
}

#[test]
fn controlled_state_belongs_to_the_owner() {
    let state = signal(true);
    let asked = Rc::new(Cell::new(None));
    let seen = asked.clone();
    let Some(mut app) = app_with(toggle(
        ToggleProps::builder()
            .label("Bold")
            .pressed(state)
            .on_change(move |next: bool| seen.set(Some(next))),
    )) else {
        return;
    };
    app.click(bold()).unwrap();
    assert_eq!(asked.get(), Some(false));
    assert!(pressed(&mut app));
    state.set(false);
    app.advance_time(std::time::Duration::ZERO).unwrap();
    assert!(!pressed(&mut app));
}

#[test]
fn disabled_toggle_keeps_its_state() {
    let Some(mut app) = app_with(toggle(
        ToggleProps::builder()
            .label("Bold")
            .default_pressed(true)
            .disabled(true),
    )) else {
        return;
    };
    assert!(app.query_one(&bold()).unwrap().disabled);
    app.click(bold()).unwrap();
    app.key("Space").unwrap();
    assert!(pressed(&mut app));
}
