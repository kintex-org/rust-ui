//! Harness tests for the Collapsible primitive.

mod support;

use std::cell::Cell;
use std::rc::Rc;

use rui_core::access::{AccessAction, AccessRole};
use rui_core::reactive::{on_cleanup, signal};
use rui_core::view::{Children, SourceLocation, View, component, div, text};
use rui_primitives::collapsible::{
    Content, ContentProps, ContentPropsBuilder, Root, RootProps, RootPropsBuilder, Trigger,
    TriggerProps,
};
use rui_primitives::pressable::{Pressable, PressableProps};
use rui_test::{HeadlessApp, Query};
use support::{app_with, attr, class, find_by_test_id};

fn section(root: RootPropsBuilder, content: ContentPropsBuilder) -> impl View {
    let trigger = TriggerProps::builder()
        .test_id("trigger")
        .class(class("w-[80px] h-[30px]"))
        .children(Children::new().child(text("Details")));
    Root(
        root.test_id("root")
            .children(
                Children::new()
                    .child(Trigger(trigger.build()))
                    .child(Content(content.test_id("content").build())),
            )
            .build(),
    )
}

fn button(name: &'static str) -> impl View {
    Pressable(
        PressableProps::builder()
            .label(name)
            .test_id(name)
            .class(class("w-[80px] h-[30px]"))
            .build(),
    )
}

fn static_content() -> ContentPropsBuilder {
    ContentProps::builder().children(Children::new().child(button("inside")))
}

fn expanded(app: &mut HeadlessApp) -> Option<bool> {
    let id = app.query_one(&Query::by_test_id("trigger")).unwrap();
    app.access_map()[&id.node_id()].expanded
}

#[test]
fn click_enter_and_space_toggle_and_report_the_state() {
    let Some(mut app) = app_with(section(RootProps::builder(), static_content())) else {
        return;
    };
    let trigger = app
        .query_one(&Query::by_role(AccessRole::Button).name("Details"))
        .expect("the text names the trigger");
    let trigger = trigger.node_id();
    let content = find_by_test_id(&app, "content").expect("static content is mounted");
    assert_eq!(
        attr(&app, trigger, "aria-controls"),
        attr(&app, content, "id")
    );
    assert!(attr(&app, content, "id").is_some());
    assert_eq!(expanded(&mut app), Some(false));
    let actions = &app.access_map()[&trigger].actions;
    assert!(actions.contains(&AccessAction::Expand));

    app.click(Query::by_test_id("trigger")).unwrap();
    assert_eq!(expanded(&mut app), Some(true));
    for id in [trigger, content, find_by_test_id(&app, "root").unwrap()] {
        assert_eq!(attr(&app, id, "data-state").as_deref(), Some("open"));
    }
    app.query_one(&Query::by_test_id("inside")).expect("shown");

    app.key("Enter").unwrap();
    assert_eq!(expanded(&mut app), Some(false));
    app.key("Space").unwrap();
    assert_eq!(expanded(&mut app), Some(true));
}

#[test]
fn closed_content_takes_no_focus() {
    let open = signal(false);
    let Some(mut app) = app_with(
        div()
            .child(section(RootProps::builder().open(open), static_content()))
            .child(button("after")),
    ) else {
        return;
    };
    let focused = |app: &mut HeadlessApp, name: &str| {
        app.query_one(&Query::by_test_id(name)).unwrap().focused
    };
    app.click(Query::by_test_id("trigger")).unwrap();
    app.key("Tab").unwrap();
    assert!(focused(&mut app, "after"), "Tab skips the closed content");
    assert!(app.query(&Query::by_test_id("inside")).unwrap().is_empty());

    open.set(true);
    app.advance_time(std::time::Duration::ZERO).unwrap();
    app.key_with(
        "Tab",
        rui_core::events::Modifiers::new(true, false, false, false),
    )
    .unwrap();
    assert!(focused(&mut app, "inside"));

    // Closing from outside takes the focus off the hidden button.
    open.set(false);
    app.advance_time(std::time::Duration::ZERO).unwrap();
    assert_eq!(app.tree().focus().focused(), None);
}

#[test]
fn controlled_state_belongs_to_the_owner() {
    let open = signal(false);
    let asked = Rc::new(Cell::new(None));
    let seen = asked.clone();
    let Some(mut app) = app_with(section(
        RootProps::builder()
            .open(open)
            .on_open_change(move |next: bool| seen.set(Some(next))),
        static_content(),
    )) else {
        return;
    };
    app.click(Query::by_test_id("trigger")).unwrap();
    assert_eq!(asked.get(), Some(true));
    assert_eq!(expanded(&mut app), Some(false));
    open.set(true);
    app.advance_time(std::time::Duration::ZERO).unwrap();
    assert_eq!(expanded(&mut app), Some(true));
}

#[test]
fn disabled_trigger_neither_toggles_nor_takes_focus() {
    let Some(mut app) = app_with(section(
        RootProps::builder().disabled(true),
        static_content(),
    )) else {
        return;
    };
    let trigger = Query::by_test_id("trigger");
    assert!(app.query_one(&trigger).unwrap().disabled);
    app.click(trigger.clone()).unwrap();
    assert_eq!(expanded(&mut app), Some(false));
    assert!(!app.query_one(&trigger).unwrap().focused);
}

#[test]
fn factory_content_unmounts_unless_it_is_forced_to_stay() {
    for (force, mounts, unmounts) in [(false, 2, 2), (true, 1, 0)] {
        let counts = Rc::new((Cell::new(0), Cell::new(0)));
        let seen = counts.clone();
        let content = move || {
            let seen = seen.clone();
            component(
                "Counted",
                SourceLocation::new(file!(), line!(), column!()),
                move || {
                    seen.0.set(seen.0.get() + 1);
                    on_cleanup(move || seen.1.set(seen.1.get() + 1));
                    text("More")
                },
            )
        };
        let Some(mut app) = app_with(section(
            RootProps::builder().default_open(true),
            ContentProps::builder().force_mount(force).content(content),
        )) else {
            return;
        };
        for _ in 0..3 {
            app.click(Query::by_test_id("trigger")).unwrap();
        }
        assert!(app.query(&Query::by_text("More")).unwrap().is_empty());
        assert_eq!((counts.0.get(), counts.1.get()), (mounts, unmounts));
    }
}
