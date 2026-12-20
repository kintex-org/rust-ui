//! Harness tests for the InputGroup primitive.

mod support;

use std::cell::Cell;
use std::rc::Rc;

use rui_core::access::AccessRole;
use rui_core::reactive::{Signal, signal};
use rui_core::view::{AnyView, Children, Show, View, text};
use rui_primitives::field;
use rui_primitives::input_group::{Addon, AddonProps, Align, Root, RootProps};
use rui_primitives::pressable::{Pressable, PressableProps};
use rui_primitives::text_area::{TextArea, TextAreaProps};
use rui_primitives::text_input::{TextInput, TextInputProps};
use rui_test::{HeadlessApp, Query};
use support::{app_with, attr, class, find_by_test_id};

fn addon(align: Align, children: Children) -> impl View {
    Addon(
        AddonProps::builder()
            .align(align)
            .test_id("addon")
            .class(class("flex w-[100px] h-[30px]"))
            .children(children)
            .build(),
    )
}

fn group(children: Children) -> impl View {
    Root(
        RootProps::builder()
            .test_id("group")
            .class(class("flex flex-col w-[300px]"))
            .children(children)
            .build(),
    )
}

fn input(disabled: Signal<bool>, invalid: Signal<bool>) -> impl View {
    TextInput(
        TextInputProps::builder()
            .label("Address")
            .test_id("field")
            .class(class("w-[200px] h-[30px]"))
            .disabled(disabled)
            .invalid(invalid)
            .build(),
    )
}

fn state(app: &mut HeadlessApp, part: &str, name: &str) -> bool {
    app.advance_time(std::time::Duration::ZERO).unwrap();
    let id = find_by_test_id(app, part).expect(part);
    attr(app, id, name).as_deref() == Some("true")
}

fn focused(app: &mut HeadlessApp) -> bool {
    app.query_one(&Query::by_test_id("field")).unwrap().focused
}

#[test]
fn an_addon_focuses_the_field_but_its_button_does_not() {
    let presses = Rc::new(Cell::new(0));
    let count = presses.clone();
    let button = Pressable(
        PressableProps::builder()
            .test_id("button")
            .class(class("w-[20px] h-[20px]"))
            .on_press(move || count.set(count.get() + 1))
            .build(),
    );
    let (disabled, invalid) = (signal(false), signal(false));
    let Some(mut app) = app_with(group(
        Children::new()
            .child(addon(
                Align::InlineStart,
                Children::new().child(text("https://")).child(button),
            ))
            .child(input(disabled, invalid)),
    )) else {
        return;
    };
    app.query_one(&Query::by_role(AccessRole::Group).test_id("group"))
        .expect("group role");
    assert!(!state(&mut app, "group", "data-focused"));

    app.click(Query::by_test_id("button")).unwrap();
    assert_eq!(presses.get(), 1);
    assert!(!focused(&mut app));
    app.click(Query::by_text("https://")).unwrap();
    assert!(focused(&mut app));
    assert!(state(&mut app, "group", "data-focused"));
    app.type_text("a").unwrap();
    app.key("Tab").unwrap();
    assert!(!state(&mut app, "group", "data-focused"));

    invalid.set(true);
    assert!(state(&mut app, "group", "data-invalid"));
    disabled.set(true);
    assert!(state(&mut app, "group", "data-disabled"));
    assert!(state(&mut app, "addon", "data-disabled"));
    app.click(Query::by_text("https://")).unwrap();
    assert!(!focused(&mut app));
}

#[test]
fn root_and_field_know_the_addons() {
    const SIDES: [(Align, &str); 4] = [
        (Align::InlineStart, "data-inline-start"),
        (Align::InlineEnd, "data-inline-end"),
        (Align::BlockStart, "data-block-start"),
        (Align::BlockEnd, "data-block-end"),
    ];
    for (align, name) in SIDES {
        let shown = signal(true);
        let Some(mut app) = app_with(group(
            Children::new()
                .child(input(signal(false), signal(false)))
                .child(Show::new(
                    shown,
                    move || addon(align, Children::new()),
                    || (),
                )),
        )) else {
            return;
        };
        for part in ["group", "field"] {
            for (_, other) in SIDES {
                assert_eq!(state(&mut app, part, other), other == name, "{part}");
            }
        }
        shown.set(false);
        assert!(!state(&mut app, "group", name));
        assert!(!state(&mut app, "field", name));
    }
}

#[test]
fn a_text_area_and_a_field_label_work_in_a_group() {
    let label = field::Label(
        field::PartProps::builder()
            .test_id("label")
            .class(class("h-[20px]"))
            .children(Children::new().child(text("Message")))
            .build(),
    );
    let area = TextArea(
        TextAreaProps::builder()
            .test_id("field")
            .class(class("w-[200px] h-[60px]"))
            .build(),
    );
    let Some(mut app) = app_with(field::Root(
        field::RootProps::builder()
            .invalid(true)
            .children(
                Children::new().child(label).child(group(
                    Children::new()
                        .child(area)
                        .child(addon(Align::BlockEnd, Children::new())),
                )),
            )
            .build(),
    )) else {
        return;
    };
    app.query_one(&Query::by_role(AccessRole::MultilineTextInput).name("Message"))
        .expect("named by the label");
    assert!(state(&mut app, "group", "data-multiline"));
    assert!(state(&mut app, "group", "data-invalid"));
    for part in ["label", "addon"] {
        app.click(Query::by_test_id(part)).unwrap();
        assert!(focused(&mut app), "{part}");
        app.key("Tab").unwrap();
    }
}

#[test]
fn a_replaced_field_keeps_the_group_connected() {
    let wide = signal(false);
    let build = || AnyView::new(input(signal(false), signal(false)));
    let Some(mut app) = app_with(group(
        Children::new()
            .child(addon(Align::InlineStart, Children::new()))
            .child(Show::new(wide, build, build)),
    )) else {
        return;
    };
    app.click(Query::by_test_id("addon")).unwrap();
    assert!(state(&mut app, "group", "data-focused"));
    wide.set(true);
    assert!(!state(&mut app, "group", "data-focused"));
    app.click(Query::by_test_id("addon")).unwrap();
    assert!(focused(&mut app));
}
