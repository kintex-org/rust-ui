//! Headless tests for keyboard scrolling versus focused controls inside a
//! ScrollArea with real layout.

mod support;

use std::cell::Cell;
use std::rc::Rc;

use rui_core::events::Modifiers;
use rui_core::geom::Point;
use rui_core::tree::NodeId;
use rui_core::view::{View, div};
use rui_primitives::checkbox::Root as CheckboxRoot;
use rui_primitives::pressable::{Pressable, PressableProps};
use rui_primitives::scroll_area::{
    Root, RootProps, Scrollbar, ScrollbarOrientation, ScrollbarProps, Thumb, ThumbProps, Viewport,
    ViewportProps,
};
use rui_primitives::switch::Root as SwitchRoot;
use rui_test::HeadlessApp;
use support::{app_with, attr, class};

fn shift() -> Modifiers {
    Modifiers::new(true, false, false, false)
}

fn scrollable(child: impl View) -> impl View {
    Root(
        RootProps::builder()
            .class(class("relative w-[200px] h-[100px]"))
            .child(Viewport(
                ViewportProps::builder()
                    .class(class("w-[180px] h-[100px]"))
                    .child(div().class(class("w-[180px] h-[400px]")).child(child))
                    .build(),
            ))
            .child(Scrollbar(
                ScrollbarProps::builder()
                    .orientation(ScrollbarOrientation::Vertical)
                    .class(class("absolute top-0 right-0 w-[20px] h-[100px]"))
                    .child(Thumb(ThumbProps::builder().build()))
                    .build(),
            ))
            .build(),
    )
}

fn viewport_node(app: &HeadlessApp) -> NodeId {
    app.tree()
        .nodes()
        .find(|node| {
            node.attributes()
                .iter()
                .any(|(name, _)| name == "data-scroll-area-viewport")
        })
        .map(|node| node.id())
        .expect("viewport node")
}

fn scroll_offset(app: &HeadlessApp) -> Point {
    app.tree().scroll_offset(viewport_node(app))
}

#[test]
fn focused_button_space_and_shift_space_activate_without_scrolling() {
    let presses = Rc::new(Cell::new(0_u32));
    let seen = Rc::clone(&presses);
    let Some(mut app) = app_with(scrollable(
        div().child(Pressable(
            PressableProps::builder()
                .class(class("w-[120px] h-[30px]"))
                .label("Act")
                .test_id("act")
                .on_press(move || seen.set(seen.get() + 1))
                .build(),
        )),
    )) else {
        return;
    };
    app.click(rui_test::Query::by_test_id("act"))
        .expect("click focuses");
    assert_eq!(presses.get(), 1);
    app.key("Space").expect("space");
    assert_eq!(presses.get(), 2, "Space activates the focused button");
    assert_eq!(scroll_offset(&app), Point::ZERO, "Space does not scroll");
    app.key_with("Space", shift()).expect("shift space");
    assert_eq!(presses.get(), 3, "Shift+Space activates the focused button");
    assert_eq!(
        scroll_offset(&app),
        Point::ZERO,
        "Shift+Space does not scroll"
    );
}

#[test]
fn focused_checkbox_space_and_shift_space_toggle_without_scrolling() {
    let Some(mut app) = app_with(scrollable(
        div().child(CheckboxRoot(
            rui_primitives::checkbox::RootProps::builder()
                .class(class("w-[40px] h-[40px]"))
                .label("Accept")
                .test_id("check")
                .build(),
        )),
    )) else {
        return;
    };
    let id = app
        .query_one(&rui_test::Query::by_test_id("check"))
        .expect("checkbox")
        .node_id();
    app.click(rui_test::Query::by_test_id("check"))
        .expect("click focuses");
    assert_eq!(attr(&app, id, "aria-checked").as_deref(), Some("true"));
    app.key("Space").expect("space");
    assert_eq!(
        attr(&app, id, "aria-checked").as_deref(),
        Some("false"),
        "Space toggles the focused checkbox"
    );
    assert_eq!(scroll_offset(&app), Point::ZERO, "Space does not scroll");
    app.key_with("Space", shift()).expect("shift space");
    assert_eq!(
        attr(&app, id, "aria-checked").as_deref(),
        Some("true"),
        "Shift+Space toggles the focused checkbox"
    );
    assert_eq!(
        scroll_offset(&app),
        Point::ZERO,
        "Shift+Space does not scroll"
    );
}

#[test]
fn focused_switch_space_and_shift_space_toggle_without_scrolling() {
    let Some(mut app) = app_with(scrollable(
        div().child(SwitchRoot(
            rui_primitives::switch::RootProps::builder()
                .class(class("w-[80px] h-[40px]"))
                .label("Wi-Fi")
                .test_id("wifi")
                .build(),
        )),
    )) else {
        return;
    };
    let id = app
        .query_one(&rui_test::Query::by_test_id("wifi"))
        .expect("switch")
        .node_id();
    app.click(rui_test::Query::by_test_id("wifi"))
        .expect("click focuses");
    assert_eq!(attr(&app, id, "aria-checked").as_deref(), Some("true"));
    app.key("Space").expect("space");
    assert_eq!(
        attr(&app, id, "aria-checked").as_deref(),
        Some("false"),
        "Space toggles the focused switch"
    );
    assert_eq!(scroll_offset(&app), Point::ZERO, "Space does not scroll");
    app.key_with("Space", shift()).expect("shift space");
    assert_eq!(
        attr(&app, id, "aria-checked").as_deref(),
        Some("true"),
        "Shift+Space toggles the focused switch"
    );
    assert_eq!(
        scroll_offset(&app),
        Point::ZERO,
        "Shift+Space does not scroll"
    );
}

#[test]
fn space_pages_the_scroll_container_without_focus() {
    let Some(mut app) = app_with(scrollable(div().class(class("w-[180px] h-[40px]")))) else {
        return;
    };
    assert_eq!(scroll_offset(&app), Point::ZERO);
    app.key("Space").expect("space");
    assert!(
        scroll_offset(&app).y > 0.0,
        "Space pages the scroll container when no control has focus, got {:?}",
        scroll_offset(&app)
    );
}
