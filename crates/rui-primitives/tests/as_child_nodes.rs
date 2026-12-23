//! Every part with `as_child` must remove all of its nodes on unmount and keep
//! the siblings of the adopted element in the tree.

mod support;

use rui_core::reactive::signal;
use rui_core::view::{AnyView, Children, div, text};
use rui_primitives::{
    alert_dialog, checkbox, collapsible, combobox, command, context_menu, dialog, field,
    input_group, menu, popover, pressable, radio_group, select, slider, switch, tabs, toggle,
    toggle_group, tooltip,
};
use support::tree::TreeHarness;

/// What an `as_child` part receives as its children.
#[derive(Clone, Copy, Debug)]
enum Shape {
    /// One element around the content.
    Element,
    /// An element followed by siblings that are not adopted.
    Siblings,
    /// No element at all, only text and fragments.
    NoElement,
}

impl Shape {
    fn wrap(self, content: Children) -> Children {
        match self {
            Self::Element => Children::new().child(div().child(content)),
            Self::Siblings => Children::new()
                .child(div().child(content))
                .child(text("sibling"))
                .child(div().test_id("sibling")),
            Self::NoElement => Children::new().child(text("plain")).child(content),
        }
    }
}

/// Builds one `as_child` part with extra setters and nested parts.
macro_rules! part {
    ($shape:expr, $module:ident :: $part:ident, $props:ident { $($setter:ident($value:expr))? }, [$($child:expr),*]) => {
        AnyView::new($module::$part(
            $module::$props::builder()
                .as_child(true)
                $(.$setter($value))?
                .children($shape.wrap(Children::new()$(.child($child))*))
                .build(),
        ))
    };
}

type Build = Box<dyn Fn() -> AnyView>;

/// One view per primitive with every part that supports `as_child`.
fn primitives(shape: Shape) -> Vec<(&'static str, Build)> {
    vec![
        (
            "alert_dialog",
            Box::new(move || {
                part!(
                    shape,
                    alert_dialog::Root,
                    RootProps {},
                    [
                        part!(shape, alert_dialog::Trigger, TriggerProps {}, []),
                        part!(shape, alert_dialog::Title, TitleProps {}, []),
                        part!(shape, alert_dialog::Description, DescriptionProps {}, []),
                        part!(shape, alert_dialog::Cancel, CancelProps {}, []),
                        part!(shape, alert_dialog::Action, ActionProps {}, [])
                    ]
                )
            }),
        ),
        (
            "checkbox",
            Box::new(move || {
                part!(
                    shape,
                    checkbox::Root,
                    RootProps {},
                    [part!(shape, checkbox::Indicator, IndicatorProps {}, [])]
                )
            }),
        ),
        (
            "collapsible",
            Box::new(
                move || part!(shape, collapsible::Root, RootProps { default_open(true) }, [part!(shape, collapsible::Trigger, TriggerProps {  }, []), part!(shape, collapsible::Content, ContentProps {  }, [])]),
            ),
        ),
        (
            "combobox",
            Box::new(move || {
                part!(
                    shape,
                    combobox::Root,
                    RootProps {},
                    [
                        part!(shape, combobox::Input, InputProps {}, []),
                        part!(shape, combobox::Item, ItemProps { value("one") }, [])
                    ]
                )
            }),
        ),
        (
            "command",
            Box::new(move || {
                part!(
                    shape,
                    command::Root,
                    RootProps {},
                    [part!(
                        shape,
                        command::List,
                        ListProps {},
                        [
                            part!(
                                shape,
                                command::Group,
                                GroupProps {},
                                [part!(shape, command::Item, ItemProps { value("one") }, [])]
                            ),
                            part!(shape, command::Empty, PartProps {}, []),
                            part!(shape, command::Loading, PartProps {}, []),
                            part!(shape, command::Separator, PartProps {}, [])
                        ]
                    )]
                )
            }),
        ),
        (
            "context_menu",
            Box::new(move || {
                part!(
                    shape,
                    context_menu::Root,
                    RootProps {},
                    [part!(shape, context_menu::Trigger, TriggerProps {}, [])]
                )
            }),
        ),
        (
            "dialog",
            Box::new(move || {
                part!(
                    shape,
                    dialog::Root,
                    RootProps {},
                    [
                        part!(shape, dialog::Trigger, TriggerProps {}, []),
                        part!(shape, dialog::Title, TitleProps {}, []),
                        part!(shape, dialog::Description, DescriptionProps {}, []),
                        part!(shape, dialog::Close, CloseProps {}, [])
                    ]
                )
            }),
        ),
        (
            "field",
            Box::new(move || {
                part!(
                    shape,
                    field::Root,
                    RootProps {},
                    [
                        part!(shape, field::Label, PartProps {}, []),
                        part!(shape, field::Title, PartProps {}, []),
                        part!(shape, field::Description, PartProps {}, []),
                        part!(shape, field::Error, PartProps {}, []),
                        part!(
                            shape,
                            field::Set,
                            SetProps {},
                            [part!(shape, field::Legend, PartProps {}, [])]
                        )
                    ]
                )
            }),
        ),
        (
            "input_group",
            Box::new(move || {
                part!(
                    shape,
                    input_group::Root,
                    RootProps {},
                    [part!(shape, input_group::Addon, AddonProps {}, [])]
                )
            }),
        ),
        (
            "menu",
            Box::new(move || {
                part!(
                    shape,
                    menu::Root,
                    RootProps {},
                    [
                        part!(shape, menu::Trigger, TriggerProps {}, []),
                        part!(shape, menu::Item, ItemProps {}, []),
                        part!(shape, menu::CheckboxItem, CheckboxItemProps {}, []),
                        part!(
                            shape,
                            menu::RadioGroup,
                            RadioGroupProps {},
                            [part!(shape, menu::RadioItem, RadioItemProps { value("one") }, [])]
                        ),
                        part!(
                            shape,
                            menu::Group,
                            GroupProps {},
                            [part!(shape, menu::Label, LabelProps {}, [])]
                        ),
                        part!(
                            shape,
                            menu::Sub,
                            SubProps {},
                            [part!(shape, menu::SubTrigger, SubTriggerProps {}, [])]
                        )
                    ]
                )
            }),
        ),
        (
            "popover",
            Box::new(move || {
                part!(
                    shape,
                    popover::Root,
                    RootProps {},
                    [
                        part!(shape, popover::Trigger, TriggerProps {}, []),
                        part!(shape, popover::Close, CloseProps {}, [])
                    ]
                )
            }),
        ),
        (
            "pressable",
            Box::new(move || part!(shape, pressable::Pressable, PressableProps {}, [])),
        ),
        (
            "radio_group",
            Box::new(move || {
                part!(
                    shape,
                    radio_group::Root,
                    RootProps {},
                    [part!(shape, radio_group::Item, ItemProps { value("one") }, [])]
                )
            }),
        ),
        (
            "select",
            Box::new(move || {
                part!(
                    shape,
                    select::Root,
                    RootProps {},
                    [
                        part!(
                            shape,
                            select::Trigger,
                            TriggerProps {},
                            [select::Value(
                                select::ValueProps::builder().as_child(true).build()
                            )]
                        ),
                        part!(shape, select::Item, ItemProps { value("one") }, [])
                    ]
                )
            }),
        ),
        (
            "slider",
            Box::new(move || {
                part!(
                    shape,
                    slider::Root,
                    RootProps {},
                    [
                        part!(
                            shape,
                            slider::Track,
                            TrackProps {},
                            [part!(shape, slider::Range, RangeProps {}, [])]
                        ),
                        part!(shape, slider::Thumb, ThumbProps { index(0) }, [])
                    ]
                )
            }),
        ),
        (
            "switch",
            Box::new(move || {
                part!(
                    shape,
                    switch::Root,
                    RootProps {},
                    [part!(shape, switch::Thumb, ThumbProps {}, [])]
                )
            }),
        ),
        (
            "tabs",
            Box::new(
                move || part!(shape, tabs::Root, RootProps { default_value("one") }, [part!(shape, tabs::List, ListProps {  }, [part!(shape, tabs::Tab, TabProps { value("one") }, [])]), part!(shape, tabs::Panel, PanelProps { value("one") }, [])]),
            ),
        ),
        (
            "toggle",
            Box::new(move || part!(shape, toggle::Toggle, ToggleProps {}, [])),
        ),
        (
            "toggle_group",
            Box::new(move || {
                part!(
                    shape,
                    toggle_group::Root,
                    RootProps {},
                    [part!(shape, toggle_group::Item, ItemProps { value("one") }, [])]
                )
            }),
        ),
        (
            "tooltip",
            Box::new(move || {
                part!(
                    shape,
                    tooltip::Root,
                    RootProps {},
                    [part!(shape, tooltip::Trigger, TriggerProps {}, [])]
                )
            }),
        ),
    ]
}

#[test]
fn unmounting_as_child_parts_removes_every_node() {
    let mut leaks = Vec::new();
    for shape in [Shape::Element, Shape::Siblings, Shape::NoElement] {
        for (name, build) in primitives(shape) {
            let shown = signal(false);
            let mut harness = TreeHarness::new(div().child(move || shown.get().then(&build)));
            harness.frame();
            let before = harness.tree.nodes().count();
            for _ in 0..3 {
                shown.set(true);
                harness.frame();
                harness.frame();
                assert!(harness.tree.nodes().count() > before);
                shown.set(false);
                harness.frame();
                harness.frame();
            }
            let after = harness.tree.nodes().count();
            if after != before {
                leaks.push(format!("{name} {shape:?}: {before} -> {after}"));
            }
        }
    }
    assert!(
        leaks.is_empty(),
        "nodes left after unmount:\n{}",
        leaks.join("\n")
    );
}

#[test]
fn siblings_of_the_adopted_element_stay_in_the_tree() {
    let shape = Shape::Siblings;
    let harness = TreeHarness::new(div().child(part!(
        shape,
        pressable::Pressable,
        PressableProps { test_id("button") },
        []
    )));
    let button = harness.find("button").expect("adopted element");
    let sibling = harness.find("sibling").expect("sibling");
    let parent = |id| harness.tree.node(id).and_then(|node| node.parent());
    assert!(parent(button).is_some());
    assert_eq!(parent(button), parent(sibling));
}
