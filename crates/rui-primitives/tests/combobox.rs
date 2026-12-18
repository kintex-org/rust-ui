//! Behavior tests for the combobox with a real text field.

mod support;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use rui_core::access::AccessRole;
use rui_core::view::{Children, View, text};
use rui_primitives::combobox;
use rui_test::{HeadlessApp, Query};
use support::{app_with, attr, class};

/// A combobox with a framed text field, a button, and an empty message.
fn framed_combobox(log: &Rc<RefCell<Vec<String>>>) -> impl View {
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
    let input = combobox::InputProps::builder()
        .editor(true)
        .label("Fruit")
        .test_id("combo-input")
        .class(class("w-[160px] h-[32px]"));
    let part = || combobox::PartProps::builder();
    combobox::Root(
        combobox::RootProps::builder()
            .class(class("p-4"))
            .on_select({
                let log = Rc::clone(log);
                move |value: String| log.borrow_mut().push(value)
            })
            .child(combobox::Anchor(
                part()
                    .test_id("frame")
                    .class(class("flex w-[200px] h-[32px]"))
                    .children(
                        Children::new().child(combobox::Input(input.build())).child(
                            combobox::Trigger(
                                part()
                                    .label("Show options")
                                    .test_id("toggle")
                                    .class(class("w-[40px] h-[32px]"))
                                    .build(),
                            ),
                        ),
                    )
                    .build(),
            ))
            .child(combobox::Content(
                combobox::ContentProps::builder()
                    .test_id("combo-list")
                    .class(class("h-[120px]"))
                    .children(
                        Children::new()
                            .child(combobox::Empty(
                                part()
                                    .children(Children::new().child(text("No fruit found.")))
                                    .build(),
                            ))
                            .child(entry("apple", "Apple", "opt-apple"))
                            .child(entry("banana", "Banana", "opt-banana"))
                            .child(entry("cherry", "Cherry", "opt-cherry")),
                    )
                    .build(),
            ))
            .build(),
    )
}

fn options(app: &mut HeadlessApp) -> Vec<String> {
    app.advance_time(Duration::from_millis(50)).expect("frame");
    app.query(&Query::by_role(AccessRole::Option))
        .expect("options")
        .into_iter()
        .filter_map(|option| option.name)
        .collect()
}

#[test]
fn every_option_shows_when_the_list_opens_after_a_choice() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let Some(mut app) = app_with(framed_combobox(&log)) else {
        return;
    };
    let input = Query::by_role(AccessRole::ComboBox);
    app.click(input.clone()).expect("open by click");
    assert_eq!(options(&mut app), ["Apple", "Banana", "Cherry"]);
    let frame = app.query_one(&Query::by_test_id("frame")).expect("frame");
    assert_eq!(
        attr(&app, frame.node_id(), "data-focused").as_deref(),
        Some("true")
    );
    app.type_text("b").expect("filter");
    assert_eq!(options(&mut app), ["Banana"]);
    app.key("Enter").expect("commit");
    assert_eq!(options(&mut app), [""; 0]);
    assert_eq!(log.borrow().as_slice(), ["banana"]);

    let toggle = Query::by_test_id("toggle");
    app.click(toggle.clone()).expect("open by button");
    assert_eq!(options(&mut app), ["Apple", "Banana", "Cherry"]);
    let field = app.query_one(&input).expect("field");
    assert!(field.focused, "the field keeps the focus");
    assert_eq!(field.value.as_deref(), Some("Banana"));
    let banana = app
        .query_one(&Query::by_test_id("opt-banana"))
        .expect("banana");
    assert_eq!(
        attr(&app, banana.node_id(), "data-highlighted").as_deref(),
        Some("true"),
        "the list opens at the last choice"
    );
    app.click(toggle).expect("close by button");
    assert_eq!(options(&mut app), [""; 0]);
}

#[test]
fn the_field_edits_in_the_middle_of_the_text() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let Some(mut app) = app_with(framed_combobox(&log)) else {
        return;
    };
    let input = Query::by_role(AccessRole::ComboBox);
    app.click(input.clone()).expect("focus");
    app.type_text("bn").expect("type");
    app.key("ArrowLeft").expect("move the caret");
    app.type_text("a").expect("insert");
    let value = app.query_one(&input).expect("field").value;
    assert_eq!(value.as_deref(), Some("ban"));
    assert_eq!(options(&mut app), ["Banana"]);
}

#[test]
fn the_caret_stands_behind_the_text_after_a_choice() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let Some(mut app) = app_with(framed_combobox(&log)) else {
        return;
    };
    let input = Query::by_role(AccessRole::ComboBox);
    app.click(input.clone()).expect("focus");
    app.type_text("b").expect("filter");
    app.key("Enter").expect("commit");
    app.type_text("s").expect("append");
    let value = app.query_one(&input).expect("field").value;
    assert_eq!(value.as_deref(), Some("Bananas"));
}

#[test]
fn the_empty_message_shows_without_a_match() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let Some(mut app) = app_with(framed_combobox(&log)) else {
        return;
    };
    let message = Query::by_text("No fruit found.");
    app.click(Query::by_role(AccessRole::ComboBox))
        .expect("open");
    assert!(app.query(&message).expect("query").is_empty());
    app.type_text("x").expect("type");
    assert_eq!(options(&mut app), [""; 0]);
    app.query_one(&message).expect("message");
}

#[test]
fn the_list_is_as_wide_as_the_frame() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let Some(mut app) = app_with(framed_combobox(&log)) else {
        return;
    };
    app.click(Query::by_role(AccessRole::ComboBox))
        .expect("open");
    options(&mut app);
    let frame = app.query_one(&Query::by_test_id("frame")).expect("frame");
    let list = app
        .query_one(&Query::by_role(AccessRole::ListBox))
        .expect("list");
    assert_eq!(list.bounds.size.width, frame.bounds.size.width);
    assert_eq!(list.bounds.left(), frame.bounds.left());
}
