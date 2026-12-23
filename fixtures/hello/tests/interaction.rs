//! Interaction tests for the hello card (query, click, keys, hover, idle).
mod support;

use std::time::Duration;

use rui::prelude::*;
use rui::test::{Command, CommandResult, Query};

#[test]
fn query_finds_card_by_role_name_text_and_test_id() {
    let Some(mut app) = support::app() else {
        return;
    };
    let button = app
        .query_one(&Query::by_test_id("increment"))
        .expect("increment button");
    assert_eq!(button.role, AccessRole::Button);
    assert_eq!(button.name.as_deref(), Some("Increment"));
    assert!(button.bounds.size.width > 0.0);
    assert!(button.bounds.size.height > 0.0);

    let by_role_name = app
        .query(&Query::by_role(AccessRole::Button).name("Increment"))
        .expect("query by role and name");
    assert_eq!(by_role_name.len(), 1);

    let texts = app
        .query(&Query::by_text("Hello, rust-ui"))
        .expect("query by text");
    assert_eq!(texts.len(), 1);
    assert_eq!(texts[0].role, AccessRole::StaticText);

    let card = app.query_one(&Query::by_test_id("card")).expect("card");
    assert_eq!(card.role, AccessRole::Generic);
}

#[test]
fn click_and_key_increment_the_counter() {
    let Some(mut app) = support::app() else {
        return;
    };
    assert_eq!(app.query(&Query::by_text("Count: 0")).unwrap().len(), 1);

    app.click(Query::by_test_id("increment")).unwrap();
    assert_eq!(app.query(&Query::by_text("Count: 1")).unwrap().len(), 1);
    let button = app.query_one(&Query::by_test_id("increment")).unwrap();
    assert!(button.focused, "pointer press focuses the button");

    app.key("Enter").unwrap();
    assert_eq!(app.query(&Query::by_text("Count: 2")).unwrap().len(), 1);

    app.key("Space").unwrap();
    assert_eq!(app.query(&Query::by_text("Count: 3")).unwrap().len(), 1);

    let result = app
        .execute(Command::Query {
            query: Query::by_text("Count: 3"),
        })
        .unwrap();
    assert!(matches!(result, CommandResult::Query { elements } if elements.len() == 1));
}

#[test]
fn hover_changes_button_style_and_pointer_leave_restores_it() {
    let Some(mut app) = support::app() else {
        return;
    };
    let button_id = app
        .query_one(&Query::by_test_id("increment"))
        .unwrap()
        .node_id();
    let normal = app
        .tree()
        .node(button_id)
        .unwrap()
        .computed_style()
        .background_color;

    app.click(Query::by_test_id("increment")).unwrap();
    let hovered = app
        .tree()
        .node(button_id)
        .unwrap()
        .computed_style()
        .background_color;
    assert_ne!(
        normal, hovered,
        "hover:bg-zinc-700 must change the background"
    );

    app.click(Point::new(4.0, 4.0)).unwrap();
    let restored = app
        .tree()
        .node(button_id)
        .unwrap()
        .computed_style()
        .background_color;
    assert_eq!(normal, restored);
}

#[test]
fn dark_mode_changes_card_background() {
    let Some(mut app) = support::app() else {
        return;
    };
    let card_id = app.query_one(&Query::by_test_id("card")).unwrap().node_id();
    let light = app
        .tree()
        .node(card_id)
        .unwrap()
        .computed_style()
        .background_color;
    app.set_dark_mode(true).unwrap();
    let dark = app
        .tree()
        .node(card_id)
        .unwrap()
        .computed_style()
        .background_color;
    assert_ne!(light, dark, "dark:bg-zinc-900 must change the background");
}

#[test]
fn wait_for_finds_updated_counter() {
    let Some(mut app) = support::app() else {
        return;
    };
    let button = Query::by_test_id("increment");
    app.click(button).unwrap();
    let counter = app
        .wait_for(&Query::by_text("Count: 1"), Duration::from_millis(100))
        .unwrap();
    assert_eq!(counter.text.as_deref(), Some("Count: 1"));
}

#[test]
fn idle_produces_no_new_frames() {
    let Some(mut app) = support::app() else {
        return;
    };
    let frames = app.frames();
    assert!(!app.needs_frame());
    let rendered = app.advance_time(Duration::from_secs(5)).unwrap();
    assert_eq!(rendered, 0);
    assert_eq!(app.frames(), frames);
    let _ = app.screenshot().unwrap();
    assert_eq!(app.frames(), frames);
}
