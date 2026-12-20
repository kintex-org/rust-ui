//! Harness tests for the Field primitive with every supported control.

mod support;

use rui_core::access::{AccessChecked, AccessInvalid, AccessNode, AccessRole};
use rui_core::reactive::signal;
use rui_core::view::{AnyView, Children, Show, View, div, text};
use rui_primitives::field::{
    Description, Error, Label, Legend, PartProps, Root, RootProps, RootPropsBuilder, Set, SetProps,
    Title,
};
use rui_primitives::{checkbox, combobox, radio_group, select, switch, text_area, text_input};
use rui_test::{HeadlessApp, Query};
use support::{app_with, attr, class, find_by_test_id};

fn part(id: &str, content: &'static str) -> PartProps {
    PartProps::builder()
        .test_id(id)
        .class(class("h-[20px]"))
        .children(Children::new().child(text(content)))
        .build()
}

fn node(app: &mut HeadlessApp, test_id: &str) -> AccessNode {
    app.advance_time(std::time::Duration::ZERO).unwrap();
    let id = app
        .query_one(&Query::by_test_id(test_id))
        .expect(test_id)
        .node_id();
    app.access_map()[&id].clone()
}

/// A control with the test id `control`, without a label of its own.
fn control(kind: &str) -> AnyView {
    let size = class("w-[100px] h-[20px]");
    match kind {
        "input" => AnyView::new(text_input::TextInput(
            text_input::TextInputProps::builder()
                .label("")
                .test_id("control")
                .class(size)
                .build(),
        )),
        "textarea" => AnyView::new(text_area::TextArea(
            text_area::TextAreaProps::builder()
                .test_id("control")
                .class(size)
                .build(),
        )),
        "checkbox" => AnyView::new(checkbox::Root(
            checkbox::RootProps::builder()
                .label("")
                .test_id("control")
                .class(size)
                .build(),
        )),
        "switch" => AnyView::new(switch::Root(
            switch::RootProps::builder()
                .label("")
                .test_id("control")
                .class(size)
                .build(),
        )),
        "select" => AnyView::new(select::Root(
            select::RootProps::builder()
                .children(
                    Children::new().child(select::Trigger(
                        select::TriggerProps::builder()
                            .test_id("control")
                            .class(size)
                            .build(),
                    )),
                )
                .build(),
        )),
        "combobox" | "combobox-editor" => AnyView::new(combobox::Root(
            combobox::RootProps::builder()
                .child(combobox::Input(
                    combobox::InputProps::builder()
                        .editor(kind == "combobox-editor")
                        .test_id("control")
                        .class(size)
                        .build(),
                ))
                .build(),
        )),
        "radio-group" => {
            let item = |value: &'static str| {
                radio_group::Item(
                    radio_group::ItemProps::builder()
                        .value(value)
                        .label(value)
                        .test_id(value)
                        .class(size.clone())
                        .build(),
                )
            };
            AnyView::new(radio_group::Root(
                radio_group::RootProps::builder()
                    .test_id("control")
                    .children(Children::new().child(item("first")).child(item("second")))
                    .build(),
            ))
        }
        other => panic!("{other}"),
    }
}

fn field(
    props: RootPropsBuilder,
    kind: &str,
    error: rui_core::reactive::Signal<bool>,
) -> impl View {
    div().class(class("w-[300px]")).child(Root(
        props
            .test_id("field")
            .children(
                Children::new()
                    .child(Label(part("label", "Name")))
                    .child(control(kind))
                    .child(Description(part("description", "Shown to others.")))
                    .child(Show::new(
                        error,
                        || Error(part("error", "Required.")),
                        || (),
                    )),
            )
            .build(),
    ))
}

#[test]
fn every_control_gets_name_description_error_and_state() {
    for (kind, role) in [
        ("input", AccessRole::TextInput),
        ("textarea", AccessRole::MultilineTextInput),
        ("checkbox", AccessRole::Checkbox),
        ("switch", AccessRole::Switch),
        ("select", AccessRole::ComboBox),
        ("combobox", AccessRole::ComboBox),
        ("combobox-editor", AccessRole::ComboBox),
        ("radio-group", AccessRole::RadioGroup),
    ] {
        let invalid = signal(false);
        let disabled = signal(false);
        let Some(mut app) = app_with(field(
            RootProps::builder().invalid(invalid).disabled(disabled),
            kind,
            invalid,
        )) else {
            return;
        };
        let access = node(&mut app, "control");
        assert_eq!(access.role, role, "{kind}");
        assert_eq!(access.label.as_deref(), Some("Name"), "{kind}");
        assert_eq!(access.description.as_deref(), Some("Shown to others."));
        assert_eq!(access.invalid, None, "{kind}");

        invalid.set(true);
        let access = node(&mut app, "control");
        assert_eq!(access.invalid, Some(AccessInvalid::True), "{kind}");
        assert_eq!(
            access.description.as_deref(),
            Some("Shown to others. Required."),
            "{kind}"
        );
        assert_eq!(node(&mut app, "error").role, AccessRole::Alert);
        invalid.set(false);
        let access = node(&mut app, "control");
        assert_eq!(access.description.as_deref(), Some("Shown to others."));

        disabled.set(true);
        app.advance_time(std::time::Duration::ZERO).unwrap();
        let target = if kind == "radio-group" {
            "first"
        } else {
            "control"
        };
        assert!(node(&mut app, target).disabled, "{kind}");
        let label = find_by_test_id(&app, "label").unwrap();
        assert_eq!(attr(&app, label, "data-disabled").as_deref(), Some("true"));
        app.click(Query::by_test_id("label")).unwrap();
        assert_eq!(app.tree().focus().focused(), None, "{kind}");
    }
}

#[test]
fn a_click_on_the_label_focuses_or_toggles() {
    for (kind, focused, checked) in [
        ("input", "control", None),
        ("textarea", "control", None),
        ("select", "control", None),
        ("combobox", "control", None),
        ("combobox-editor", "control", None),
        ("checkbox", "control", Some(AccessChecked::True)),
        ("switch", "control", Some(AccessChecked::True)),
        // The group passes the focus on but selects nothing.
        ("radio-group", "first", Some(AccessChecked::False)),
    ] {
        let Some(mut app) = app_with(field(RootProps::builder(), kind, signal(false))) else {
            return;
        };
        let label = node(&mut app, "label");
        assert!(!label.focusable, "{kind}");
        app.click(Query::by_test_id("label")).unwrap();
        let target = node(&mut app, focused);
        assert!(target.focused, "{kind}");
        assert_eq!(target.checked, checked, "{kind}");
        if kind == "select" {
            assert_eq!(target.expanded, Some(false));
        }
    }
}

#[test]
fn an_own_label_and_a_second_control_stay_untouched() {
    let input = |id: &str, label: &'static str| {
        text_input::TextInput(
            text_input::TextInputProps::builder()
                .label(label)
                .test_id(id)
                .build(),
        )
    };
    let Some(mut app) = app_with(Root(
        RootProps::builder()
            .children(
                Children::new()
                    .child(Label(part("label", "Period")))
                    .child(input("from", "From"))
                    .child(input("to", "")),
            )
            .build(),
    )) else {
        return;
    };
    assert_eq!(node(&mut app, "from").label.as_deref(), Some("From"));
    assert_eq!(node(&mut app, "to").label, None);
}

#[test]
fn a_replaced_control_takes_over_the_label() {
    let multiline = signal(false);
    let Some(mut app) = app_with(Root(
        RootProps::builder()
            .children(
                Children::new()
                    .child(Label(part("label", "Note")))
                    .child(Show::new(
                        multiline,
                        || control("textarea"),
                        || control("input"),
                    )),
            )
            .build(),
    )) else {
        return;
    };
    for (state, role) in [
        (false, AccessRole::TextInput),
        (true, AccessRole::MultilineTextInput),
        (false, AccessRole::TextInput),
    ] {
        multiline.set(state);
        let access = node(&mut app, "control");
        assert_eq!((access.role, access.label.as_deref()), (role, Some("Note")));
        app.click(Query::by_test_id("label")).unwrap();
        assert!(node(&mut app, "control").focused);
    }
}

#[test]
fn a_label_around_the_field_is_its_click_area() {
    let inner = Root(
        RootProps::builder()
            .test_id("field")
            .children(
                Children::new()
                    .child(Title(part("title", "Two-factor login")))
                    .child(Description(part("description", "Asks for a code.")))
                    .child(control("switch")),
            )
            .build(),
    );
    let card = Label(
        PartProps::builder()
            .test_id("card")
            .children(Children::new().child(inner))
            .build(),
    );
    let Some(mut app) = app_with(div().child(card)) else {
        return;
    };
    let access = node(&mut app, "control");
    assert_eq!(access.label.as_deref(), Some("Two-factor login"));
    assert_eq!(access.description.as_deref(), Some("Asks for a code."));

    let card = find_by_test_id(&app, "card").unwrap();
    let frame = find_by_test_id(&app, "field").unwrap();
    assert_eq!(attr(&app, card, "data-field").as_deref(), Some("true"));
    assert_eq!(attr(&app, frame, "data-in-label").as_deref(), Some("true"));
    // The click on the control itself also passes through the label.
    for (target, state) in [("description", "checked"), ("control", "unchecked")] {
        app.click(Query::by_test_id(target)).unwrap();
        assert_eq!(attr(&app, card, "data-state").as_deref(), Some(state));
    }
}

#[test]
fn a_set_is_named_by_its_legend_and_disables_its_fields() {
    let disabled = signal(false);
    let radio = |value: &'static str, name: &'static str| {
        Root(
            RootProps::builder()
                .children(
                    Children::new()
                        .child(radio_group::Item(
                            radio_group::ItemProps::builder()
                                .value(value)
                                .test_id(value)
                                .class(class("w-[20px] h-[20px]"))
                                .build(),
                        ))
                        .child(Label(part(name, name))),
                )
                .build(),
        )
    };
    let Some(mut app) = app_with(Set(SetProps::builder()
        .test_id("set")
        .disabled(disabled)
        .children(
            Children::new()
                .child(Legend(part("legend", "Plan")))
                .child(Description(part("description", "Billed yearly.")))
                .child(radio_group::Root(
                    radio_group::RootProps::builder()
                        .children(
                            Children::new()
                                .child(radio("free", "Free"))
                                .child(radio("pro", "Pro")),
                        )
                        .build(),
                ))
                .child(Root(
                    RootProps::builder()
                        .children(Children::new().child(control("input")))
                        .build(),
                )),
        )
        .build()))
    else {
        return;
    };
    let set = node(&mut app, "set");
    assert_eq!(set.role, AccessRole::Group);
    assert_eq!(set.label.as_deref(), Some("Plan"));
    assert_eq!(set.description.as_deref(), Some("Billed yearly."));
    // Each radio button has a field of its own inside the group.
    assert_eq!(node(&mut app, "pro").label.as_deref(), Some("Pro"));
    app.click(Query::by_test_id("Pro")).unwrap();
    assert_eq!(node(&mut app, "pro").checked, Some(AccessChecked::True));
    assert_eq!(node(&mut app, "free").checked, Some(AccessChecked::False));

    disabled.set(true);
    for id in ["free", "pro", "control"] {
        assert!(node(&mut app, id).disabled, "{id}");
    }
}
