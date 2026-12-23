//! Review proofs for the prim-controls additions.
//!
//! Every test runs without a window or GPU on the stub-backed `TreeHarness`
//! (`tests/support/tree.rs`). Test names carry the review point they prove.

mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use rui_core::access::{AccessAction, AccessChecked, AccessOrientation, AccessRole};
use rui_core::events::{
    Event, InputEvent, Key, KeyEvent, KeyState, Modifiers, MouseButton, NamedKey, PointerPhase,
};
use rui_core::geom::Point;
use rui_core::reactive::signal;
use rui_core::view::{Children, For, NodeRef, View, div};
use rui_primitives::checkbox::{CheckState, Root as Checkbox, RootProps as CheckboxProps};
use rui_primitives::pressable::{Pressable, PressableProps};
use rui_primitives::radio_group::{
    Item, ItemProps, Root as RadioGroup, RootProps as RadioGroupProps,
};
use rui_primitives::roving::{Direction, Orientation, RovingGroup, RovingItem};
use rui_primitives::slider::{
    Root as Slider, RootProps as SliderProps, RootPropsBuilder as SliderPropsBuilder, SliderValue,
    Thumb, ThumbProps, Track, TrackProps,
};
use rui_primitives::switch::{Root as Switch, RootProps as SwitchProps};
use rui_primitives::tabs::{
    List, ListProps, Panel, PanelProps, Root as Tabs, RootProps as TabsProps,
    RootPropsBuilder as TabsPropsBuilder, Tab, TabProps,
};
use support::class;
use support::tree::TreeHarness;

fn pressable(test_id: &str, presses: &Rc<Cell<u32>>) -> PressableProps {
    let seen = presses.clone();
    PressableProps::builder()
        .class(class("w-[200px] h-[40px]"))
        .label("Save")
        .test_id(test_id)
        .on_press(move || seen.set(seen.get() + 1))
        .build()
}

fn radio_item(value: &str) -> ItemProps {
    ItemProps::builder()
        .value(value)
        .label(value.to_uppercase())
        .test_id(format!("item-{value}"))
        .class(class("w-[120px] h-[32px]"))
        .build()
}

fn radio_items(values: &[&str]) -> Children {
    values.iter().fold(Children::new(), |children, value| {
        children.child(Item(radio_item(value)))
    })
}

fn slider_thumb(index: usize, test_id: &str) -> ThumbProps {
    ThumbProps::builder()
        .index(index)
        .label(format!("Thumb {index}"))
        .test_id(test_id)
        .class(class("w-[20px] h-[20px]"))
        .build()
}

fn slider_view(props: SliderPropsBuilder, thumbs: Vec<ThumbProps>) -> impl View {
    let track_children = thumbs.into_iter().fold(Children::new(), |children, thumb| {
        children.child(Thumb(thumb))
    });
    div().child(Slider(
        props
            .children(
                Children::new().child(Track(
                    TrackProps::builder()
                        .class(class("w-[200px] h-[20px]"))
                        .test_id("track")
                        .children(track_children)
                        .build(),
                )),
            )
            .build(),
    ))
}

fn tabs_view(props: TabsPropsBuilder) -> impl View {
    tabs_view_with(props, |value| {
        PanelProps::builder()
            .value(value)
            .test_id(format!("panel-{value}"))
            .class(class("w-[400px] h-[100px]"))
            .children(
                Children::new().child(
                    div()
                        .class(class("w-[400px] h-[100px]"))
                        .test_id(format!("content-{value}")),
                ),
            )
            .build()
    })
}

fn tabs_view_factory(props: TabsPropsBuilder, force_mount: bool) -> impl View {
    tabs_view_with(props, move |value| {
        PanelProps::builder()
            .value(value)
            .test_id(format!("panel-{value}"))
            .class(class("w-[400px] h-[100px]"))
            .force_mount(force_mount)
            .content(move || {
                div()
                    .class(class("w-[400px] h-[100px]"))
                    .test_id(format!("content-{value}"))
            })
            .build()
    })
}

fn tabs_view_with(
    props: TabsPropsBuilder,
    panel: impl Fn(&'static str) -> PanelProps + 'static,
) -> impl View {
    let tab = |value: &str| {
        Tab(TabProps::builder()
            .value(value)
            .label(value.to_uppercase())
            .test_id(format!("tab-{value}"))
            .class(class("w-[100px] h-[32px]"))
            .build())
    };
    div().child(Tabs(
        props
            .class(class("w-[400px] h-[300px]"))
            .children(
                Children::new()
                    .child(List(
                        ListProps::builder()
                            .label("Views")
                            .class(class("w-[400px] h-[64px]"))
                            .children(Children::new().child(tab("one")).child(tab("two")))
                            .build(),
                    ))
                    .child(Panel(panel("one")))
                    .child(Panel(panel("two"))),
            )
            .build(),
    ))
}

#[test]
fn p1_enter_activates_on_key_down_once_per_press() {
    let presses = Rc::new(Cell::new(0_u32));
    let mut harness = TreeHarness::new(div().child(Pressable(pressable("save", &presses))));
    let id = harness.find("save").expect("button");
    harness.click(id);
    assert_eq!(presses.get(), 1, "pointer click activates once");

    harness.key_event(Key::Named(NamedKey::Enter), KeyState::Pressed, false);
    assert_eq!(presses.get(), 2, "Enter activates on key down");
    harness.key_event(Key::Named(NamedKey::Enter), KeyState::Pressed, true);
    harness.key_event(Key::Named(NamedKey::Enter), KeyState::Pressed, true);
    assert_eq!(presses.get(), 2, "held Enter does not repeat");
    harness.key_event(Key::Named(NamedKey::Enter), KeyState::Released, false);
    assert_eq!(harness.attr(id, "data-pressed"), None);
}

#[test]
fn p1_space_activates_on_key_up_and_ignores_repeat() {
    let presses = Rc::new(Cell::new(0_u32));
    let mut harness = TreeHarness::new(div().child(Pressable(pressable("save", &presses))));
    let id = harness.find("save").expect("button");
    harness.click(id);
    assert_eq!(presses.get(), 1);

    harness.key_event(Key::Named(NamedKey::Space), KeyState::Pressed, false);
    assert_eq!(presses.get(), 1, "Space does not activate on key down");
    assert_eq!(harness.attr(id, "data-pressed").as_deref(), Some("true"));
    harness.key_event(Key::Named(NamedKey::Space), KeyState::Pressed, true);
    harness.key_event(Key::Named(NamedKey::Space), KeyState::Released, false);
    assert_eq!(presses.get(), 2, "exactly one activation per Space press");
    assert_eq!(harness.attr(id, "data-pressed"), None);
}

#[test]
fn p1_space_is_cancelled_when_focus_leaves_in_between() {
    let presses_a = Rc::new(Cell::new(0_u32));
    let presses_b = Rc::new(Cell::new(0_u32));
    let mut harness = TreeHarness::new(
        div()
            .child(Pressable(pressable("a", &presses_a)))
            .child(Pressable(pressable("b", &presses_b))),
    );
    let a = harness.find("a").expect("button a");
    harness.click(a);
    assert_eq!(presses_a.get(), 1);

    harness.key_event(Key::Named(NamedKey::Space), KeyState::Pressed, false);
    assert_eq!(harness.attr(a, "data-pressed").as_deref(), Some("true"));
    harness.key(NamedKey::Tab);
    assert_eq!(harness.focused(), harness.find("b"), "Tab moves focus to b");
    harness.key_with(NamedKey::Tab, Modifiers::new(true, false, false, false));
    assert_eq!(harness.focused(), Some(a), "Shift+Tab returns focus to a");
    harness.key_event(Key::Named(NamedKey::Space), KeyState::Released, false);
    assert_eq!(
        presses_a.get(),
        1,
        "focus loss between down and up cancels the Space activation"
    );
    assert_eq!(presses_b.get(), 0);
    assert_eq!(harness.attr(a, "data-pressed"), None);
}

#[test]
fn p1_accessibility_click_action_activates() {
    let presses = Rc::new(Cell::new(0_u32));
    let mut harness = TreeHarness::new(div().child(Pressable(pressable("save", &presses))));
    let id = harness.find("save").expect("button");
    assert!(
        harness
            .tree
            .access_actions(id)
            .contains(&AccessAction::Click),
        "button offers the Click action"
    );
    assert!(harness.access_action(id, AccessAction::Click));
    assert_eq!(presses.get(), 1, "accessibility click activates");
}

#[test]
fn p2_disabled_takes_no_activation_and_no_focus() {
    let checked = Rc::new(Cell::new(CheckState::Unchecked));
    let seen = checked.clone();
    let mut harness = TreeHarness::new(
        div()
            .child(Checkbox(
                CheckboxProps::builder()
                    .class(class("w-[40px] h-[40px]"))
                    .label("Terms")
                    .test_id("terms")
                    .disabled(true)
                    .on_change(move |state: CheckState| seen.set(state))
                    .build(),
            ))
            .child(Pressable(pressable("other", &Rc::new(Cell::new(0_u32))))),
    );
    let id = harness.find("terms").expect("checkbox");
    let node = harness.a11y("terms").expect("access node");
    assert!(node.disabled);
    assert!(!node.focusable, "disabled control is not focusable");

    harness.click(id);
    assert_eq!(
        harness.focused(),
        None,
        "click does not focus a disabled control"
    );
    harness.key(NamedKey::Space);
    harness.access_action(id, AccessAction::Click);
    harness.access_action(id, AccessAction::Toggle);
    assert_eq!(
        checked.get(),
        CheckState::Unchecked,
        "no activation path works"
    );
    assert_eq!(harness.attr(id, "aria-checked").as_deref(), Some("false"));

    harness.key(NamedKey::Tab);
    assert_eq!(
        harness.focused(),
        harness.find("other"),
        "Tab skips the disabled control"
    );
}

#[test]
fn p2_becoming_disabled_while_pressed_cancels() {
    let presses = Rc::new(Cell::new(0_u32));
    let disabled = signal(false);
    let seen = presses.clone();
    let mut harness = TreeHarness::new(
        div().child(Pressable(
            PressableProps::builder()
                .class(class("w-[200px] h-[40px]"))
                .label("Save")
                .test_id("save")
                .disabled(disabled)
                .on_press(move || seen.set(seen.get() + 1))
                .build(),
        )),
    );
    let id = harness.find("save").expect("button");
    let center = harness.tree.node(id).expect("node").bounds().center();

    harness.pointer(PointerPhase::Down, center, true);
    assert_eq!(harness.focused(), Some(id));
    assert_eq!(harness.attr(id, "data-pressed").as_deref(), Some("true"));

    disabled.set(true);
    harness.frame();
    assert_eq!(
        harness.focused(),
        None,
        "becoming disabled blurs the control"
    );
    assert_eq!(
        harness.attr(id, "data-pressed"),
        None,
        "blur clears the pressed state"
    );
    assert_eq!(harness.attr(id, "data-disabled").as_deref(), Some("true"));

    harness.pointer(PointerPhase::Up, center, false);
    harness.key_event(Key::Named(NamedKey::Enter), KeyState::Pressed, false);
    harness.access_action(id, AccessAction::Click);
    assert_eq!(presses.get(), 0, "no activation after becoming disabled");
}

#[test]
fn p3_controlled_shows_only_the_given_value() {
    let checked = signal(false);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let target = seen.clone();
    let mut harness = TreeHarness::new(
        div().child(Switch(
            SwitchProps::builder()
                .class(class("w-[80px] h-[40px]"))
                .label("Wi-Fi")
                .test_id("wifi")
                .checked(checked)
                .on_change(move |value: bool| target.borrow_mut().push(value))
                .build(),
        )),
    );
    let id = harness.find("wifi").expect("switch");

    harness.click(id);
    assert_eq!(seen.borrow().as_slice(), [true]);
    assert_eq!(
        harness.attr(id, "aria-checked").as_deref(),
        Some("false"),
        "controlled switch shows only the given value"
    );
    checked.set(true);
    harness.frame();
    assert_eq!(harness.attr(id, "aria-checked").as_deref(), Some("true"));
}

#[test]
fn p3_uncontrolled_keeps_its_own_state() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let target = seen.clone();
    let mut harness = TreeHarness::new(
        div().child(Switch(
            SwitchProps::builder()
                .class(class("w-[80px] h-[40px]"))
                .label("Wi-Fi")
                .test_id("wifi")
                .on_change(move |value: bool| target.borrow_mut().push(value))
                .build(),
        )),
    );
    let id = harness.find("wifi").expect("switch");

    harness.click(id);
    assert_eq!(harness.attr(id, "aria-checked").as_deref(), Some("true"));
    harness.click(id);
    assert_eq!(harness.attr(id, "aria-checked").as_deref(), Some("false"));
    assert_eq!(seen.borrow().as_slice(), [true, false]);
}

#[test]
fn p3_plain_value_props_are_static() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let target = seen.clone();
    let mut harness = TreeHarness::new(
        div().child(Switch(
            SwitchProps::builder()
                .class(class("w-[80px] h-[40px]"))
                .label("Wi-Fi")
                .test_id("wifi")
                .checked(true)
                .on_change(move |value: bool| target.borrow_mut().push(value))
                .build(),
        )),
    );
    let id = harness.find("wifi").expect("switch");

    harness.click(id);
    assert_eq!(seen.borrow().as_slice(), [false], "on_change still fires");
    assert_eq!(
        harness.attr(id, "aria-checked").as_deref(),
        Some("true"),
        "a plain value is static by contract and never changes"
    );
}

#[test]
fn p3_reactive_prop_forms_update() {
    let checked = signal(CheckState::Unchecked);
    let read = checked;
    let mut harness = TreeHarness::new(
        div().child(Checkbox(
            CheckboxProps::builder()
                .class(class("w-[40px] h-[40px]"))
                .label("Terms")
                .test_id("terms")
                .checked(move || read.get())
                .build(),
        )),
    );
    let id = harness.find("terms").expect("checkbox");
    assert_eq!(harness.attr(id, "aria-checked").as_deref(), Some("false"));

    checked.set(CheckState::Checked);
    harness.frame();
    assert_eq!(
        harness.attr(id, "aria-checked").as_deref(),
        Some("true"),
        "closure props react to their signals"
    );
}

#[test]
fn p4_checkbox_access_node_reflects_state() {
    let mut harness = TreeHarness::new(
        div().child(Checkbox(
            CheckboxProps::builder()
                .class(class("w-[40px] h-[40px]"))
                .label("Terms")
                .test_id("terms")
                .build(),
        )),
    );
    let id = harness.find("terms").expect("checkbox");

    let node = harness.a11y("terms").expect("access node");
    assert_eq!(node.role, AccessRole::Checkbox);
    assert_eq!(node.label.as_deref(), Some("Terms"));
    assert_eq!(node.checked, Some(AccessChecked::False));
    assert!(node.focusable);
    assert!(!node.disabled);

    harness.click(id);
    assert_eq!(
        harness.a11y("terms").expect("access node").checked,
        Some(AccessChecked::True)
    );
}

#[test]
fn p4_indeterminate_and_disabled_access_nodes() {
    let harness = TreeHarness::new(
        div()
            .child(Checkbox(
                CheckboxProps::builder()
                    .class(class("w-[40px] h-[40px]"))
                    .label("All")
                    .test_id("all")
                    .default_checked(CheckState::Indeterminate)
                    .build(),
            ))
            .child(Checkbox(
                CheckboxProps::builder()
                    .class(class("w-[40px] h-[40px]"))
                    .label("Locked")
                    .test_id("locked")
                    .disabled(true)
                    .build(),
            )),
    );
    let all = harness.a11y("all").expect("access node");
    assert_eq!(all.checked, Some(AccessChecked::Mixed));
    assert_eq!(
        harness
            .attr(harness.find("all").expect("checkbox"), "data-state")
            .as_deref(),
        Some("indeterminate")
    );
    let locked = harness.a11y("locked").expect("access node");
    assert!(locked.disabled);
    assert!(!locked.focusable);
}

#[test]
fn p4_radio_and_group_access_nodes() {
    let harness = TreeHarness::new(
        div().child(RadioGroup(
            RadioGroupProps::builder()
                .label("Size")
                .default_value("a")
                .class(class("w-[200px] h-[120px]"))
                .children(radio_items(&["a", "b"]))
                .build(),
        )),
    );
    let a = harness.a11y("item-a").expect("item access node");
    assert_eq!(a.role, AccessRole::Radio);
    assert_eq!(a.checked, Some(AccessChecked::True));
    let b = harness.a11y("item-b").expect("item access node");
    assert_eq!(b.checked, Some(AccessChecked::False));

    let group_node = harness
        .tree
        .nodes()
        .find(|node| node.role() == Some(AccessRole::RadioGroup));
    assert!(group_node.is_some(), "radiogroup role is exposed");
}

#[test]
fn p4_slider_access_node_carries_value() {
    let track_children = Children::new().child(Thumb(
        ThumbProps::builder()
            .index(0)
            .label("Volume")
            .test_id("thumb")
            .class(class("w-[20px] h-[20px]"))
            .build(),
    ));
    let harness = TreeHarness::new(
        div().child(Slider(
            SliderProps::builder()
                .default_value(SliderValue::Single(30.0))
                .children(
                    Children::new().child(Track(
                        TrackProps::builder()
                            .class(class("w-[200px] h-[20px]"))
                            .test_id("track")
                            .children(track_children)
                            .build(),
                    )),
                )
                .build(),
        )),
    );
    let node = harness.a11y("thumb").expect("access node");
    assert_eq!(node.role, AccessRole::Slider);
    assert_eq!(node.label.as_deref(), Some("Volume"));
    assert_eq!(node.value.as_deref(), Some("30"));
    assert!(node.focusable);
    let id = harness.find("thumb").expect("thumb");
    assert_eq!(harness.attr(id, "aria-valuemin").as_deref(), Some("0"));
    assert_eq!(harness.attr(id, "aria-valuemax").as_deref(), Some("100"));
}

#[test]
fn b7_slider_access_node_carries_numeric_range_step_and_orientation() {
    let harness = TreeHarness::new(slider_view(
        SliderProps::builder()
            .default_value(SliderValue::Single(30.0))
            .step(5.0)
            .big_step(25.0),
        vec![slider_thumb(0, "thumb")],
    ));
    let node = harness.a11y("thumb").expect("access node");
    assert_eq!(node.role, AccessRole::Slider);
    assert_eq!(node.value.as_deref(), Some("30"));
    assert_eq!(node.numeric_value, Some(30.0));
    assert_eq!(node.min_numeric_value, Some(0.0));
    assert_eq!(node.max_numeric_value, Some(100.0));
    assert_eq!(node.numeric_value_step, Some(5.0));
    assert_eq!(node.numeric_value_jump, Some(25.0));
    assert_eq!(node.orientation, Some(AccessOrientation::Horizontal));

    // Vertical orientation is parsed from aria-orientation.
    let track_children = Children::new().child(Thumb(slider_thumb(0, "thumb")));
    let harness = TreeHarness::new(
        div().child(Slider(
            SliderProps::builder()
                .default_value(SliderValue::Single(10.0))
                .orientation(Orientation::Vertical)
                .children(
                    Children::new().child(Track(
                        TrackProps::builder()
                            .class(class("w-[20px] h-[200px]"))
                            .test_id("track")
                            .children(track_children)
                            .build(),
                    )),
                )
                .build(),
        )),
    );
    let node = harness.a11y("thumb").expect("access node");
    assert_eq!(node.orientation, Some(AccessOrientation::Vertical));
    assert_eq!(node.numeric_value, Some(10.0));

    // The reachable maximum follows the step grid (min 0, max 10, step 4 -> 8).
    let harness = TreeHarness::new(slider_view(
        SliderProps::builder()
            .default_value(SliderValue::Single(0.0))
            .min(0.0)
            .max(10.0)
            .step(4.0),
        vec![slider_thumb(0, "thumb")],
    ));
    let node = harness.a11y("thumb").expect("access node");
    assert_eq!(node.max_numeric_value, Some(8.0));
    assert_eq!(node.numeric_value_step, Some(4.0));
}

#[test]
fn b7_set_numeric_value_action_moves_the_thumb() {
    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder()
            .default_value(SliderValue::Single(0.0))
            .step(5.0),
        vec![slider_thumb(0, "thumb")],
    ));
    let id = harness.find("thumb").expect("thumb");
    assert!(
        harness
            .tree
            .access_actions(id)
            .contains(&AccessAction::SetNumericValue(0.0))
    );
    assert!(
        harness
            .a11y("thumb")
            .expect("access node")
            .actions
            .contains(&AccessAction::SetNumericValue(0.0))
    );
    assert!(harness.access_action(id, AccessAction::SetNumericValue(42.0)));
    // 42 snaps to the step grid of 5 and clamps into 0..100.
    assert_eq!(harness.attr(id, "aria-valuenow").as_deref(), Some("40"));
    let node = harness.a11y("thumb").expect("access node");
    assert_eq!(node.numeric_value, Some(40.0));
}

#[test]
fn p4_tabs_access_nodes_select_and_hide() {
    let harness = TreeHarness::new(tabs_view(TabsProps::builder().default_value("one")));
    let one = harness.a11y("tab-one").expect("tab access node");
    assert_eq!(one.role, AccessRole::Tab);
    assert_eq!(one.selected, Some(true));
    let two = harness.a11y("tab-two").expect("tab access node");
    assert_eq!(two.selected, Some(false));
    assert!(
        harness.a11y("panel-one").is_some(),
        "active panel is exposed"
    );
    assert!(
        harness.a11y("panel-two").is_none(),
        "inactive panel is hidden from accessibility"
    );
}

#[test]
fn p5_one_tab_stop_for_the_group() {
    let before = Rc::new(Cell::new(0_u32));
    let after = Rc::new(Cell::new(0_u32));
    let mut harness = TreeHarness::new(
        div()
            .child(Pressable(pressable("before", &before)))
            .child(RadioGroup(
                RadioGroupProps::builder()
                    .default_value("b")
                    .class(class("w-[200px] h-[120px]"))
                    .children(radio_items(&["a", "b", "c"]))
                    .build(),
            ))
            .child(Pressable(pressable("after", &after))),
    );
    let before_id = harness.find("before").expect("before");
    let b_id = harness.find("item-b").expect("item b");
    let after_id = harness.find("after").expect("after");

    harness.key(NamedKey::Tab);
    assert_eq!(harness.focused(), Some(before_id), "first Tab stop");
    harness.key(NamedKey::Tab);
    assert_eq!(
        harness.focused(),
        Some(b_id),
        "the group is a single Tab stop (the selected item)"
    );
    harness.key(NamedKey::Tab);
    assert_eq!(harness.focused(), Some(after_id), "Tab leaves the group");
}

#[test]
fn p5_radio_arrows_wrap_skip_disabled_and_home_end() {
    let items = ["a", "b", "c"]
        .iter()
        .fold(Children::new(), |children, value| {
            let props = if *value == "b" {
                ItemProps::builder()
                    .value(*value)
                    .label("B")
                    .test_id("item-b")
                    .class(class("w-[120px] h-[32px]"))
                    .disabled(true)
                    .build()
            } else {
                radio_item(value)
            };
            children.child(Item(props))
        });
    let mut harness = TreeHarness::new(
        div().child(RadioGroup(
            RadioGroupProps::builder()
                .default_value("a")
                .class(class("w-[200px] h-[120px]"))
                .children(items)
                .build(),
        )),
    );
    let a = harness.find("item-a").expect("item a");
    let c = harness.find("item-c").expect("item c");
    harness.click(a);

    harness.key(NamedKey::ArrowDown);
    assert_eq!(harness.focused(), Some(c), "disabled item is skipped");
    assert_eq!(
        harness.attr(c, "aria-checked").as_deref(),
        Some("true"),
        "selection follows focus"
    );
    harness.key(NamedKey::ArrowDown);
    assert_eq!(harness.focused(), Some(a), "navigation wraps around");
    harness.key(NamedKey::End);
    assert_eq!(
        harness.focused(),
        Some(c),
        "End jumps to the last enabled item"
    );
    harness.key(NamedKey::Home);
    assert_eq!(harness.focused(), Some(a), "Home jumps to the first item");
}

#[test]
fn p5_rtl_swaps_left_and_right() {
    let mut harness = TreeHarness::new(
        div().child(RadioGroup(
            RadioGroupProps::builder()
                .default_value("a")
                .direction(Direction::Rtl)
                .class(class("w-[200px] h-[120px]"))
                .children(radio_items(&["a", "b", "c"]))
                .build(),
        )),
    );
    let a = harness.find("item-a").expect("item a");
    let c = harness.find("item-c").expect("item c");
    harness.click(a);

    harness.key(NamedKey::ArrowRight);
    assert_eq!(
        harness.focused(),
        Some(c),
        "in RTL ArrowRight moves to the previous item (wrapped)"
    );
    harness.key(NamedKey::ArrowLeft);
    assert_eq!(
        harness.focused(),
        Some(a),
        "in RTL ArrowLeft moves to the next item (wrapped)"
    );
}

#[test]
fn p5_removed_item_keeps_a_tab_stop() {
    let mut harness = TreeHarness::new(
        div().child(RadioGroup(
            RadioGroupProps::builder()
                .default_value("b")
                .class(class("w-[200px] h-[120px]"))
                .children(radio_items(&["a", "b", "c"]))
                .build(),
        )),
    );
    let a = harness.find("item-a").expect("item a");
    let b = harness.find("item-b").expect("item b");
    let c = harness.find("item-c").expect("item c");
    harness.click(b);
    assert_eq!(harness.focused(), Some(b));

    harness.remove_component("item-b");
    assert_eq!(harness.focused(), None, "removing the focused item blurs");
    assert_eq!(
        harness.attr(a, "tabindex").as_deref(),
        Some("0"),
        "the first enabled item keeps the Tab stop"
    );
    assert_eq!(harness.attr(c, "tabindex").as_deref(), Some("-1"));

    harness.key(NamedKey::Tab);
    assert_eq!(
        harness.focused(),
        Some(a),
        "Tab reaches the group after the removal"
    );
}

#[test]
fn p6_drag_ends_on_cancel() {
    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder().default_value(SliderValue::Single(0.0)),
        vec![slider_thumb(0, "thumb")],
    ));
    let id = harness.find("thumb").expect("thumb");
    let center = harness.tree.node(id).expect("node").bounds().center();

    harness.pointer(PointerPhase::Down, center, true);
    harness.pointer(PointerPhase::Move, Point::new(150.0, 10.0), true);
    assert_eq!(harness.attr(id, "aria-valuenow").as_deref(), Some("75"));

    harness.pointer(PointerPhase::Cancel, Point::new(150.0, 10.0), false);
    harness.pointer(PointerPhase::Move, center, false);
    assert_eq!(
        harness.attr(id, "aria-valuenow").as_deref(),
        Some("75"),
        "after Cancel a hover move does not drag anymore"
    );
}

#[test]
fn p6_leave_does_not_end_the_drag() {
    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder().default_value(SliderValue::Single(0.0)),
        vec![slider_thumb(0, "thumb")],
    ));
    let id = harness.find("thumb").expect("thumb");
    let center = harness.tree.node(id).expect("node").bounds().center();

    harness.pointer(PointerPhase::Down, center, true);
    harness.pointer(PointerPhase::Move, Point::new(250.0, 10.0), true);
    assert_eq!(
        harness.attr(id, "aria-valuenow").as_deref(),
        Some("100"),
        "dragging outside the track clamps to max"
    );
    harness.pointer(PointerPhase::Move, Point::new(150.0, 10.0), true);
    assert_eq!(
        harness.attr(id, "aria-valuenow").as_deref(),
        Some("75"),
        "the drag continues after leaving the track"
    );
    harness.pointer(PointerPhase::Up, Point::new(150.0, 10.0), false);
    harness.pointer(PointerPhase::Move, center, false);
    assert_eq!(
        harness.attr(id, "aria-valuenow").as_deref(),
        Some("75"),
        "after Up a hover move does not drag"
    );
}

#[test]
fn p6_steps_do_not_drift() {
    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder()
            .default_value(SliderValue::Single(0.0))
            .step(0.1),
        vec![slider_thumb(0, "thumb")],
    ));
    let id = harness.find("thumb").expect("thumb");
    harness.click(id);

    for _ in 0..3 {
        harness.key(NamedKey::ArrowRight);
    }
    assert_eq!(
        harness.attr(id, "aria-valuenow").as_deref(),
        Some("0.3"),
        "three steps of 0.1 stay 0.3"
    );
    for _ in 0..7 {
        harness.key(NamedKey::ArrowRight);
    }
    assert_eq!(
        harness.attr(id, "aria-valuenow").as_deref(),
        Some("1"),
        "ten steps of 0.1 stay 1"
    );
}

#[test]
fn p6_min_equals_max_is_valid() {
    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder()
            .default_value(SliderValue::Single(50.0))
            .min(50.0)
            .max(50.0),
        vec![slider_thumb(0, "thumb")],
    ));
    let id = harness.find("thumb").expect("thumb");
    let center = harness.tree.node(id).expect("node").bounds().center();
    harness.click(id);

    harness.key(NamedKey::ArrowRight);
    harness.key(NamedKey::End);
    harness.key(NamedKey::Home);
    assert_eq!(harness.attr(id, "aria-valuenow").as_deref(), Some("50"));

    harness.pointer(PointerPhase::Down, center, true);
    harness.pointer(PointerPhase::Move, Point::new(150.0, 10.0), true);
    harness.pointer(PointerPhase::Up, Point::new(150.0, 10.0), false);
    assert_eq!(
        harness.attr(id, "aria-valuenow").as_deref(),
        Some("50"),
        "min == max never divides by zero and never moves"
    );
}

#[test]
fn p6_keyboard_steps_big_steps_and_edges() {
    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder()
            .default_value(SliderValue::Single(30.0))
            .step(5.0)
            .big_step(25.0),
        vec![slider_thumb(0, "thumb")],
    ));
    let id = harness.find("thumb").expect("thumb");
    harness.click(id);

    harness.key(NamedKey::ArrowRight);
    assert_eq!(harness.attr(id, "aria-valuenow").as_deref(), Some("35"));
    harness.key(NamedKey::PageUp);
    assert_eq!(harness.attr(id, "aria-valuenow").as_deref(), Some("60"));
    harness.key(NamedKey::PageDown);
    assert_eq!(harness.attr(id, "aria-valuenow").as_deref(), Some("35"));
    harness.key(NamedKey::End);
    assert_eq!(harness.attr(id, "aria-valuenow").as_deref(), Some("100"));
    harness.key(NamedKey::Home);
    assert_eq!(harness.attr(id, "aria-valuenow").as_deref(), Some("0"));
}

#[test]
fn p6_vertical_drag_inverts_the_y_axis() {
    let track_children = Children::new().child(Thumb(slider_thumb(0, "thumb")));
    let mut harness = TreeHarness::new(
        div().child(Slider(
            SliderProps::builder()
                .default_value(SliderValue::Single(0.0))
                .orientation(Orientation::Vertical)
                .children(
                    Children::new().child(Track(
                        TrackProps::builder()
                            .class(class("w-[20px] h-[200px]"))
                            .test_id("track")
                            .children(track_children)
                            .build(),
                    )),
                )
                .build(),
        )),
    );
    let id = harness.find("thumb").expect("thumb");
    let center = harness.tree.node(id).expect("node").bounds().center();

    harness.pointer(PointerPhase::Down, center, true);
    harness.pointer(PointerPhase::Move, Point::new(10.0, 50.0), true);
    harness.pointer(PointerPhase::Up, Point::new(10.0, 50.0), false);
    assert_eq!(
        harness.attr(id, "aria-valuenow").as_deref(),
        Some("75"),
        "the upper quarter of a vertical track is 75"
    );
}

#[test]
fn p7_as_child_merges_handlers_and_attributes() {
    let app_clicks = Rc::new(Cell::new(0_u32));
    let presses = Rc::new(Cell::new(0_u32));
    let app_seen = app_clicks.clone();
    let press_seen = presses.clone();
    let mut harness = TreeHarness::new(Pressable(
        PressableProps::builder()
            .as_child(true)
            .on_press(move || press_seen.set(press_seen.get() + 1))
            .children(
                Children::new().child(
                    div()
                        .class(class("w-[200px] h-[40px]"))
                        .test_id("custom")
                        .attr("data-own", "x")
                        .on(Event::Click, move |_cx| {
                            app_seen.set(app_seen.get() + 1);
                        }),
                ),
            )
            .build(),
    ));
    let id = harness.find("custom").expect("adopted child");

    harness.click(id);
    assert_eq!(
        app_clicks.get(),
        1,
        "the child's own Click handler still runs"
    );
    assert_eq!(presses.get(), 1, "on_press fires exactly once per click");
    assert_eq!(harness.attr(id, "data-own").as_deref(), Some("x"));
    let node = harness.a11y("custom").expect("access node");
    assert_eq!(node.role, AccessRole::Button, "the patch adds the role");

    harness.key_event(Key::Named(NamedKey::Enter), KeyState::Pressed, false);
    assert_eq!(presses.get(), 2, "keyboard activates on_press");
    assert_eq!(
        app_clicks.get(),
        1,
        "keyboard activation does not synthesize a Click event"
    );
    harness.key_event(Key::Named(NamedKey::Enter), KeyState::Released, false);
    harness.access_action(id, AccessAction::Click);
    assert_eq!(presses.get(), 3);
    assert_eq!(
        app_clicks.get(),
        2,
        "one accessibility click, one app handler run"
    );
}

#[test]
fn p7_primitives_render_unstyled() {
    let harness = TreeHarness::new(
        div().child(Pressable(
            PressableProps::builder()
                .label("Save")
                .test_id("save")
                .build(),
        )),
    );
    let id = harness.find("save").expect("button");
    let node = harness.tree.node(id).expect("node");
    assert!(
        node.classes().iter().all(|class| class.decls().is_empty()),
        "the primitive adds no style declarations of its own"
    );
}

#[test]
fn p8_static_panels_stay_mounted_and_hide_inactive() {
    let mut harness = TreeHarness::new(tabs_view(TabsProps::builder().default_value("one")));
    assert!(
        harness.find("content-one").is_some(),
        "active content mounted"
    );
    assert!(
        harness.find("content-two").is_some(),
        "static content stays mounted while inactive"
    );
    let panel_two = harness.find("panel-two").expect("panel two");
    assert_eq!(
        harness.attr(panel_two, "data-state").as_deref(),
        Some("inactive")
    );
    assert!(
        harness.a11y("panel-two").is_none(),
        "inactive panel is hidden from accessibility"
    );

    let two = harness.find("tab-two").expect("tab two");
    harness.click(two);
    let panel_one = harness.find("panel-one").expect("panel one");
    assert_eq!(
        harness.attr(panel_one, "data-state").as_deref(),
        Some("inactive"),
        "the previously active panel hides"
    );
    assert!(harness.a11y("panel-one").is_none());
    assert!(
        harness.a11y("panel-two").is_some(),
        "the new active panel is exposed"
    );
}

#[test]
fn p8_content_factory_unmounts_inactive_panels() {
    let mut harness = TreeHarness::new(tabs_view_factory(
        TabsProps::builder().default_value("one"),
        false,
    ));
    assert!(
        harness.find("content-one").is_some(),
        "active content mounted"
    );
    assert!(
        harness.find("content-two").is_none(),
        "factory content unmounts while inactive"
    );
    assert!(harness.find("panel-two").is_none());

    let two = harness.find("tab-two").expect("tab two");
    harness.click(two);
    assert!(
        harness.find("content-two").is_some(),
        "new active content mounts fresh"
    );
    assert!(
        harness.find("content-one").is_none(),
        "previous content unmounts"
    );
}

#[test]
fn p8_force_mount_keeps_factory_panel_mounted() {
    let harness = TreeHarness::new(tabs_view_factory(
        TabsProps::builder().default_value("one"),
        true,
    ));
    assert!(harness.find("content-one").is_some());
    assert!(
        harness.find("content-two").is_some(),
        "force_mount keeps the factory panel mounted"
    );
    let panel_two = harness.find("panel-two").expect("panel two");
    assert_eq!(
        harness.attr(panel_two, "data-state").as_deref(),
        Some("inactive")
    );
    assert!(
        harness.a11y("panel-two").is_none(),
        "force-mounted inactive panel is hidden from accessibility"
    );
}

#[test]
fn p8_tab_and_panel_are_linked_for_accessibility() {
    let harness = TreeHarness::new(tabs_view(TabsProps::builder().default_value("one")));
    let tab = harness.find("tab-one").expect("tab one");
    let panel = harness.find("panel-one").expect("panel one");
    let tab_id = harness.attr(tab, "id").expect("tab id");
    let panel_id = harness.attr(panel, "id").expect("panel id");
    assert_eq!(
        harness.attr(tab, "aria-controls").as_deref(),
        Some(panel_id.as_str()),
        "tab points at its panel"
    );
    assert_eq!(
        harness.attr(panel, "aria-labelledby").as_deref(),
        Some(tab_id.as_str()),
        "panel points back at its tab"
    );

    let other = TreeHarness::new(tabs_view(TabsProps::builder().default_value("one")));
    let other_tab = other.find("tab-one").expect("tab one");
    assert_ne!(
        harness.attr(tab, "id"),
        other.attr(other_tab, "id"),
        "each tabs root gets unique ids"
    );
}

#[test]
fn p3_track_click_jumps_to_the_thumb_and_continues_as_drag() {
    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder().default_value(SliderValue::Single(0.0)),
        vec![slider_thumb(0, "thumb")],
    ));
    let thumb = harness.find("thumb").expect("thumb");
    // The stub track spans x 0..200 at y 0..20; press at 75% of the track.
    harness.pointer(PointerPhase::Down, Point::new(150.0, 10.0), true);
    assert_eq!(harness.attr(thumb, "aria-valuenow").as_deref(), Some("75"));
    assert_eq!(harness.focused(), Some(thumb), "the thumb takes focus");
    harness.pointer(PointerPhase::Move, Point::new(50.0, 10.0), true);
    assert_eq!(
        harness.attr(thumb, "aria-valuenow").as_deref(),
        Some("25"),
        "the same press continues as a drag"
    );
    harness.pointer(PointerPhase::Up, Point::new(50.0, 10.0), false);
    harness.pointer(PointerPhase::Move, Point::new(150.0, 10.0), false);
    assert_eq!(
        harness.attr(thumb, "aria-valuenow").as_deref(),
        Some("25"),
        "after Up a hover move does not drag"
    );
}

#[test]
fn p3_press_on_a_thumb_does_not_jump_through_the_track_handler() {
    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder().default_value(SliderValue::Single(0.0)),
        vec![slider_thumb(0, "thumb")],
    ));
    let thumb = harness.find("thumb").expect("thumb");
    let center = harness.tree.node(thumb).expect("node").bounds().center();
    harness.pointer(PointerPhase::Down, center, true);
    assert_eq!(
        harness.attr(thumb, "aria-valuenow").as_deref(),
        Some("0"),
        "grabbing a thumb must not jump it to the pointer position"
    );
    harness.pointer(PointerPhase::Up, center, false);
}

#[test]
fn p4_equal_thumbs_move_with_the_drag_direction_at_both_edges() {
    // Both thumbs at max: dragging towards smaller values moves the start thumb.
    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder().default_value(SliderValue::Range(100.0, 100.0)),
        vec![slider_thumb(0, "start"), slider_thumb(1, "end")],
    ));
    let start = harness.find("start").expect("start thumb");
    let end = harness.find("end").expect("end thumb");
    let end_center = harness.tree.node(end).expect("node").bounds().center();
    harness.pointer(PointerPhase::Down, end_center, true);
    harness.pointer(PointerPhase::Move, Point::new(150.0, end_center.y), true);
    harness.pointer(PointerPhase::Up, Point::new(150.0, end_center.y), false);
    assert_eq!(harness.attr(start, "aria-valuenow").as_deref(), Some("75"));
    assert_eq!(
        harness.attr(end, "aria-valuenow").as_deref(),
        Some("100"),
        "the end thumb stays at max"
    );

    // Both thumbs at min: dragging towards larger values moves the end thumb.
    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder().default_value(SliderValue::Range(0.0, 0.0)),
        vec![slider_thumb(0, "start"), slider_thumb(1, "end")],
    ));
    let start = harness.find("start").expect("start thumb");
    let end = harness.find("end").expect("end thumb");
    let end_center = harness.tree.node(end).expect("node").bounds().center();
    harness.pointer(PointerPhase::Down, end_center, true);
    harness.pointer(PointerPhase::Move, Point::new(50.0, end_center.y), true);
    harness.pointer(PointerPhase::Up, Point::new(50.0, end_center.y), false);
    assert_eq!(
        harness.attr(start, "aria-valuenow").as_deref(),
        Some("0"),
        "the start thumb stays at min"
    );
    assert_eq!(harness.attr(end, "aria-valuenow").as_deref(), Some("25"));
}

#[test]
fn p5_off_grid_max_snaps_to_the_largest_grid_value() {
    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder()
            .default_value(SliderValue::Single(0.0))
            .min(0.0)
            .max(10.0)
            .step(4.0),
        vec![slider_thumb(0, "thumb")],
    ));
    let thumb = harness.find("thumb").expect("thumb");
    assert_eq!(
        harness.attr(thumb, "aria-valuemax").as_deref(),
        Some("8"),
        "the reachable maximum is the largest grid value <= max"
    );
    harness.click(thumb);
    harness.key(NamedKey::End);
    assert_eq!(harness.attr(thumb, "aria-valuenow").as_deref(), Some("8"));
    harness.key(NamedKey::ArrowRight);
    assert_eq!(
        harness.attr(thumb, "aria-valuenow").as_deref(),
        Some("8"),
        "the value never leaves the grid"
    );
    harness.key(NamedKey::Home);
    assert_eq!(harness.attr(thumb, "aria-valuenow").as_deref(), Some("0"));
    let center = harness.tree.node(thumb).expect("node").bounds().center();
    harness.pointer(PointerPhase::Down, center, true);
    harness.pointer(PointerPhase::Move, Point::new(200.0, 10.0), true);
    harness.pointer(PointerPhase::Up, Point::new(200.0, 10.0), false);
    assert_eq!(
        harness.attr(thumb, "aria-valuenow").as_deref(),
        Some("8"),
        "dragging to the far right clamps to the grid maximum"
    );
}

#[test]
fn p5_rtl_slider_mirrors_arrows_and_pointer() {
    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder()
            .default_value(SliderValue::Single(50.0))
            .direction(Direction::Rtl),
        vec![slider_thumb(0, "thumb")],
    ));
    let thumb = harness.find("thumb").expect("thumb");
    harness.click(thumb);
    harness.key(NamedKey::ArrowRight);
    assert_eq!(
        harness.attr(thumb, "aria-valuenow").as_deref(),
        Some("49"),
        "in RTL ArrowRight decreases"
    );
    harness.key(NamedKey::ArrowLeft);
    assert_eq!(
        harness.attr(thumb, "aria-valuenow").as_deref(),
        Some("50"),
        "in RTL ArrowLeft increases"
    );
    let center = harness.tree.node(thumb).expect("node").bounds().center();
    harness.pointer(PointerPhase::Down, center, true);
    harness.pointer(PointerPhase::Move, Point::new(50.0, 10.0), true);
    harness.pointer(PointerPhase::Up, Point::new(50.0, 10.0), false);
    assert_eq!(
        harness.attr(thumb, "aria-valuenow").as_deref(),
        Some("75"),
        "25% from the left is 75% in RTL"
    );
}

#[test]
fn p6_secondary_buttons_neither_press_nor_drag() {
    let presses = Rc::new(Cell::new(0_u32));
    let mut harness = TreeHarness::new(div().child(Pressable(pressable("save", &presses))));
    let id = harness.find("save").expect("button");
    let center = harness.tree.node(id).expect("node").bounds().center();
    harness.pointer_with_button(PointerPhase::Down, center, MouseButton::Right, true);
    assert_eq!(
        harness.attr(id, "data-pressed"),
        None,
        "a right press does not set data-pressed"
    );
    harness.pointer_with_button(PointerPhase::Up, center, MouseButton::Right, false);
    assert_eq!(presses.get(), 0, "a right click does not activate");

    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder().default_value(SliderValue::Single(0.0)),
        vec![slider_thumb(0, "thumb")],
    ));
    let thumb = harness.find("thumb").expect("thumb");
    let center = harness.tree.node(thumb).expect("node").bounds().center();
    harness.pointer_with_button(PointerPhase::Down, center, MouseButton::Right, true);
    harness.pointer_with_button(
        PointerPhase::Move,
        Point::new(150.0, 10.0),
        MouseButton::Right,
        true,
    );
    harness.pointer_with_button(
        PointerPhase::Up,
        Point::new(150.0, 10.0),
        MouseButton::Right,
        false,
    );
    assert_eq!(
        harness.attr(thumb, "aria-valuenow").as_deref(),
        Some("0"),
        "a right-button drag does not move the thumb"
    );
}

#[test]
fn p7_descendant_keyboard_does_not_trigger_the_parent_part() {
    let outer_presses = Rc::new(Cell::new(0_u32));
    let inner_presses = Rc::new(Cell::new(0_u32));
    let outer_seen = outer_presses.clone();
    let mut harness = TreeHarness::new(Pressable(
        PressableProps::builder()
            .as_child(true)
            .on_press(move || outer_seen.set(outer_seen.get() + 1))
            .children(
                Children::new().child(
                    div()
                        .class(class("w-[200px] h-[80px]"))
                        .test_id("outer")
                        .child(Pressable(pressable("inner", &inner_presses))),
                ),
            )
            .build(),
    ));
    let outer = harness.find("outer").expect("outer button");
    let inner = harness.find("inner").expect("inner button");
    harness.key(NamedKey::Tab);
    assert_eq!(harness.focused(), Some(outer));
    harness.key(NamedKey::Tab);
    assert_eq!(harness.focused(), Some(inner));

    harness.key_event(Key::Named(NamedKey::Enter), KeyState::Pressed, false);
    harness.key_event(Key::Named(NamedKey::Enter), KeyState::Released, false);
    assert_eq!(inner_presses.get(), 1, "the inner button activates");
    assert_eq!(
        outer_presses.get(),
        0,
        "the descendant Enter does not trigger the parent part"
    );
    harness.key(NamedKey::Space);
    assert_eq!(inner_presses.get(), 2);
    assert_eq!(
        outer_presses.get(),
        0,
        "the descendant Space does not trigger the parent part"
    );
}

#[test]
fn p7_a_consumed_click_does_not_activate_the_parent_tab() {
    let tab = |value: &str, with_close: bool| {
        let props = TabProps::builder()
            .value(value)
            .label(value.to_uppercase())
            .test_id(format!("tab-{value}"))
            .class(class("w-[100px] h-[32px]"));
        let props = if with_close {
            props.children(
                Children::new().child(
                    div()
                        .class(class("w-[20px] h-[20px]"))
                        .test_id("close")
                        .on(Event::Click, |cx| cx.prevent_default()),
                ),
            )
        } else {
            props
        };
        Tab(props.build())
    };
    let mut harness = TreeHarness::new(
        div().child(Tabs(
            TabsProps::builder()
                .default_value("one")
                .class(class("w-[400px] h-[300px]"))
                .children(
                    Children::new()
                        .child(List(
                            ListProps::builder()
                                .class(class("w-[400px] h-[64px]"))
                                .children(
                                    Children::new()
                                        .child(tab("one", false))
                                        .child(tab("two", true)),
                                )
                                .build(),
                        ))
                        .child(Panel(
                            PanelProps::builder()
                                .value("one")
                                .test_id("panel-one")
                                .build(),
                        ))
                        .child(Panel(
                            PanelProps::builder()
                                .value("two")
                                .test_id("panel-two")
                                .build(),
                        )),
                )
                .build(),
        )),
    );
    let tab_two = harness.find("tab-two").expect("tab two");
    let close = harness.find("close").expect("close button");
    harness.click(close);
    assert_eq!(
        harness.attr(tab_two, "aria-selected").as_deref(),
        Some("false"),
        "a click consumed by the close button does not activate the tab"
    );

    // Clicking the tab outside the close button still activates it.
    let bounds = harness.tree.node(tab_two).expect("node").bounds();
    let point = Point::new(bounds.left() + 50.0, bounds.top() + 16.0);
    harness.pointer(PointerPhase::Down, point, true);
    harness.pointer(PointerPhase::Up, point, false);
    assert_eq!(
        harness.attr(tab_two, "aria-selected").as_deref(),
        Some("true"),
        "an unconsumed click on the tab activates it"
    );
}

#[test]
fn p8_space_key_up_without_key_down_on_the_element_does_not_toggle() {
    let mut harness = TreeHarness::new(
        div()
            .child(Checkbox(
                CheckboxProps::builder()
                    .class(class("w-[40px] h-[40px]"))
                    .label("A")
                    .test_id("a")
                    .build(),
            ))
            .child(Checkbox(
                CheckboxProps::builder()
                    .class(class("w-[40px] h-[40px]"))
                    .label("B")
                    .test_id("b")
                    .build(),
            )),
    );
    let a = harness.find("a").expect("checkbox a");
    let b = harness.find("b").expect("checkbox b");
    harness.key(NamedKey::Tab);
    assert_eq!(harness.focused(), Some(a));
    harness.key_event(Key::Named(NamedKey::Space), KeyState::Pressed, false);
    harness.key(NamedKey::Tab);
    assert_eq!(harness.focused(), Some(b));
    harness.key_event(Key::Named(NamedKey::Space), KeyState::Released, false);
    assert_eq!(harness.attr(a, "aria-checked").as_deref(), Some("false"));
    assert_eq!(
        harness.attr(b, "aria-checked").as_deref(),
        Some("false"),
        "a key up without a key down on the same element does not toggle"
    );

    harness.key_event(Key::Named(NamedKey::Space), KeyState::Pressed, true);
    harness.key_event(Key::Named(NamedKey::Space), KeyState::Released, false);
    assert_eq!(
        harness.attr(b, "aria-checked").as_deref(),
        Some("false"),
        "a repeat key down alone does not arm the press"
    );

    harness.key(NamedKey::Space);
    assert_eq!(
        harness.attr(b, "aria-checked").as_deref(),
        Some("true"),
        "a regular Space press still toggles"
    );
}

#[test]
fn p10_navigation_follows_document_order_after_reorder() {
    let items = signal(vec![
        String::from("a"),
        String::from("b"),
        String::from("c"),
    ]);
    let read = items;
    let mut harness = TreeHarness::new(
        div().child(RadioGroup(
            RadioGroupProps::builder()
                .default_value("a")
                .class(class("w-[200px] h-[120px]"))
                .children(Children::new().child(For::new(
                    read,
                    |item| item.clone(),
                    |item| Item(radio_item(item)),
                )))
                .build(),
        )),
    );
    let a = harness.find("item-a").expect("item a");
    let b = harness.find("item-b").expect("item b");
    let c = harness.find("item-c").expect("item c");
    harness.click(a);
    assert_eq!(harness.focused(), Some(a));

    // Reorder to b, a, c with stable keys: nodes move without remounting.
    items.set(vec![
        String::from("b"),
        String::from("a"),
        String::from("c"),
    ]);
    harness.frame();
    harness.key(NamedKey::ArrowDown);
    assert_eq!(
        harness.focused(),
        Some(c),
        "navigation follows the new document order, not the registration order"
    );
    harness.key(NamedKey::ArrowUp);
    assert_eq!(harness.focused(), Some(a));
    harness.key(NamedKey::ArrowUp);
    assert_eq!(
        harness.focused(),
        Some(b),
        "moving back follows document order too"
    );
}

#[test]
fn p11_tab_ids_stay_unique_for_similar_values() {
    let values = ["a b", "a-b", "π", "ñ"];
    let tabs = values.iter().fold(Children::new(), |children, value| {
        children.child(Tab(TabProps::builder()
            .value(*value)
            .label(*value)
            .test_id(format!("tab-{value}"))
            .class(class("w-[100px] h-[32px]"))
            .build()))
    });
    let panels = values.iter().fold(Children::new(), |children, value| {
        children.child(Panel(
            PanelProps::builder()
                .value(*value)
                .test_id(format!("panel-{value}"))
                .build(),
        ))
    });
    let harness = TreeHarness::new(
        div().child(Tabs(
            TabsProps::builder()
                .default_value("a b")
                .class(class("w-[400px] h-[300px]"))
                .children(
                    Children::new()
                        .child(List(
                            ListProps::builder()
                                .class(class("w-[400px] h-[128px]"))
                                .children(tabs)
                                .build(),
                        ))
                        .child(panels),
                )
                .build(),
        )),
    );
    let mut ids = Vec::new();
    for value in values {
        let tab = harness.find(&format!("tab-{value}")).expect("tab");
        let panel = harness.find(&format!("panel-{value}")).expect("panel");
        let tab_id = harness.attr(tab, "id").expect("tab id");
        let panel_id = harness.attr(panel, "id").expect("panel id");
        assert_eq!(
            harness.attr(tab, "aria-controls").as_deref(),
            Some(panel_id.as_str()),
            "tab {value} links to its panel"
        );
        assert_eq!(
            harness.attr(panel, "aria-labelledby").as_deref(),
            Some(tab_id.as_str()),
            "panel {value} links back to its tab"
        );
        ids.push(tab_id);
    }
    let unique: std::collections::HashSet<_> = ids.iter().collect();
    assert_eq!(unique.len(), ids.len(), "all tab ids are distinct: {ids:?}");
}

/// Point inside the visual box of a stacked stub thumb. The paint-time
/// translate of -50% shifts each 20x20 layout box up-left by 10px, so the
/// first thumb's visual box is (-10..10, -10..10) and the second's is
/// (-10..10, 10..30); the layout centers overlap at the corners.
fn thumb_press_point(index: usize) -> Point {
    Point::new(5.0, 5.0 + 20.0 * index as f32)
}

fn slider_thumb_disabled(index: usize, test_id: &str) -> ThumbProps {
    ThumbProps::builder()
        .index(index)
        .label(format!("Thumb {index}"))
        .test_id(test_id)
        .class(class("w-[20px] h-[20px]"))
        .disabled(true)
        .build()
}

#[test]
fn p1_drag_decides_the_equal_thumb_once_and_then_stops_at_the_sibling() {
    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder().default_value(SliderValue::Range(50.0, 50.0)),
        vec![slider_thumb(0, "start"), slider_thumb(1, "end")],
    ));
    let start = harness.find("start").expect("start thumb");
    let end = harness.find("end").expect("end thumb");
    // Stub layout stacks the thumbs at (0,0) and (0,20); the track spans
    // x 0..200 for values 0..100.
    let press = thumb_press_point(0);
    harness.pointer(PointerPhase::Down, press, true);
    assert_eq!(
        harness.focused(),
        Some(start),
        "the pressed thumb has focus"
    );

    // Drag right: the first value change decides for the end thumb, once.
    for (x, expected) in [(120.0, "60"), (122.0, "61"), (124.0, "62")] {
        harness.pointer(PointerPhase::Move, Point::new(x, press.y), true);
        assert_eq!(
            harness.attr(start, "aria-valuenow").as_deref(),
            Some("50"),
            "the start thumb stays put at x={x}"
        );
        assert_eq!(
            harness.attr(end, "aria-valuenow").as_deref(),
            Some(expected),
            "the end thumb follows at x={x}"
        );
    }
    assert_eq!(
        harness.focused(),
        Some(end),
        "focus follows the thumb that moves"
    );

    // Back over the shared value: the decided thumb stops at its sibling
    // instead of pushing it along.
    for x in [100.0, 80.0] {
        harness.pointer(PointerPhase::Move, Point::new(x, press.y), true);
        assert_eq!(harness.attr(start, "aria-valuenow").as_deref(), Some("50"));
        assert_eq!(
            harness.attr(end, "aria-valuenow").as_deref(),
            Some("50"),
            "the end thumb stops at the start thumb at x={x}"
        );
    }
    harness.pointer(PointerPhase::Move, Point::new(140.0, press.y), true);
    assert_eq!(harness.attr(start, "aria-valuenow").as_deref(), Some("50"));
    assert_eq!(harness.attr(end, "aria-valuenow").as_deref(), Some("70"));
    harness.pointer(PointerPhase::Up, Point::new(140.0, press.y), false);
}

#[test]
fn p1_drag_from_distinct_values_never_pushes_the_sibling() {
    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder().default_value(SliderValue::Range(20.0, 50.0)),
        vec![slider_thumb(0, "start"), slider_thumb(1, "end")],
    ));
    let start = harness.find("start").expect("start thumb");
    let end = harness.find("end").expect("end thumb");
    let press = thumb_press_point(0);
    harness.pointer(PointerPhase::Down, press, true);

    // Drag the start thumb onto and past the end thumb: it stops there.
    for (x, expected) in [
        (60.0, "30"),
        (100.0, "50"),
        (120.0, "50"),
        (140.0, "50"),
        (60.0, "30"),
        (40.0, "20"),
    ] {
        harness.pointer(PointerPhase::Move, Point::new(x, press.y), true);
        assert_eq!(
            harness.attr(start, "aria-valuenow").as_deref(),
            Some(expected),
            "start value at x={x}"
        );
        assert_eq!(
            harness.attr(end, "aria-valuenow").as_deref(),
            Some("50"),
            "the end thumb never moves at x={x}"
        );
    }
    harness.pointer(PointerPhase::Up, Point::new(40.0, press.y), false);
}

#[test]
fn p1_drag_left_from_equal_values_moves_only_the_start_thumb() {
    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder().default_value(SliderValue::Range(50.0, 50.0)),
        vec![slider_thumb(0, "start"), slider_thumb(1, "end")],
    ));
    let start = harness.find("start").expect("start thumb");
    let end = harness.find("end").expect("end thumb");
    let press = thumb_press_point(1);
    harness.pointer(PointerPhase::Down, press, true);
    assert_eq!(harness.focused(), Some(end));

    // Drag left: the first change decides for the start thumb, once.
    for (x, expected) in [(80.0, "40"), (60.0, "30")] {
        harness.pointer(PointerPhase::Move, Point::new(x, press.y), true);
        assert_eq!(
            harness.attr(start, "aria-valuenow").as_deref(),
            Some(expected),
            "the start thumb follows at x={x}"
        );
        assert_eq!(
            harness.attr(end, "aria-valuenow").as_deref(),
            Some("50"),
            "the end thumb stays put at x={x}"
        );
    }
    assert_eq!(
        harness.focused(),
        Some(start),
        "focus follows the thumb that moves"
    );

    // Back to the right: the start thumb stops at the end thumb.
    for x in [120.0, 140.0] {
        harness.pointer(PointerPhase::Move, Point::new(x, press.y), true);
        assert_eq!(harness.attr(start, "aria-valuenow").as_deref(), Some("50"));
        assert_eq!(
            harness.attr(end, "aria-valuenow").as_deref(),
            Some("50"),
            "the end thumb never moves at x={x}"
        );
    }
    harness.pointer(PointerPhase::Up, Point::new(140.0, press.y), false);
}

#[test]
fn p3_track_click_skips_disabled_thumbs() {
    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder().default_value(SliderValue::Range(20.0, 50.0)),
        vec![slider_thumb(0, "start"), slider_thumb_disabled(1, "end")],
    ));
    let start = harness.find("start").expect("start thumb");
    let end = harness.find("end").expect("end thumb");

    // Click near the disabled end thumb: the choice skips it and moves the
    // start thumb, clamped at the sibling.
    harness.pointer(PointerPhase::Down, Point::new(160.0, 10.0), true);
    assert_eq!(harness.attr(start, "aria-valuenow").as_deref(), Some("50"));
    assert_eq!(
        harness.attr(end, "aria-valuenow").as_deref(),
        Some("50"),
        "the disabled end thumb does not move"
    );
    harness.pointer(PointerPhase::Move, Point::new(180.0, 10.0), true);
    assert_eq!(
        harness.attr(end, "aria-valuenow").as_deref(),
        Some("50"),
        "the drag never reaches the disabled thumb"
    );
    harness.pointer(PointerPhase::Up, Point::new(180.0, 10.0), false);

    // Click near the enabled start thumb: it jumps there.
    harness.pointer(PointerPhase::Down, Point::new(20.0, 10.0), true);
    assert_eq!(harness.attr(start, "aria-valuenow").as_deref(), Some("10"));
    assert_eq!(harness.attr(end, "aria-valuenow").as_deref(), Some("50"));
    harness.pointer(PointerPhase::Up, Point::new(20.0, 10.0), false);
}

#[test]
fn p3_track_click_with_all_thumbs_disabled_does_nothing() {
    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder().default_value(SliderValue::Range(20.0, 50.0)),
        vec![
            slider_thumb_disabled(0, "start"),
            slider_thumb_disabled(1, "end"),
        ],
    ));
    let start = harness.find("start").expect("start thumb");
    let end = harness.find("end").expect("end thumb");

    harness.pointer(PointerPhase::Down, Point::new(160.0, 10.0), true);
    assert_eq!(harness.attr(start, "aria-valuenow").as_deref(), Some("20"));
    assert_eq!(
        harness.attr(end, "aria-valuenow").as_deref(),
        Some("50"),
        "no thumb moves when all are disabled"
    );
    harness.pointer(PointerPhase::Move, Point::new(100.0, 10.0), true);
    assert_eq!(harness.attr(start, "aria-valuenow").as_deref(), Some("20"));
    assert_eq!(
        harness.attr(end, "aria-valuenow").as_deref(),
        Some("50"),
        "no drag starts"
    );
    harness.pointer(PointerPhase::Up, Point::new(100.0, 10.0), false);
}

#[test]
fn p3_equal_drag_does_not_switch_to_a_disabled_thumb() {
    let mut harness = TreeHarness::new(slider_view(
        SliderProps::builder().default_value(SliderValue::Range(50.0, 50.0)),
        vec![slider_thumb(0, "start"), slider_thumb_disabled(1, "end")],
    ));
    let start = harness.find("start").expect("start thumb");
    let end = harness.find("end").expect("end thumb");
    let press = thumb_press_point(0);
    harness.pointer(PointerPhase::Down, press, true);

    // Drag right: the direction points at the disabled end thumb, so the
    // switch must not land on it; the start thumb cannot cross and stays.
    harness.pointer(PointerPhase::Move, Point::new(120.0, press.y), true);
    assert_eq!(harness.attr(start, "aria-valuenow").as_deref(), Some("50"));
    assert_eq!(
        harness.attr(end, "aria-valuenow").as_deref(),
        Some("50"),
        "the disabled end thumb does not move"
    );
    assert_eq!(
        harness.focused(),
        Some(start),
        "focus stays on the start thumb"
    );

    // Drag left: the start thumb moves.
    harness.pointer(PointerPhase::Move, Point::new(80.0, press.y), true);
    assert_eq!(harness.attr(start, "aria-valuenow").as_deref(), Some("40"));
    assert_eq!(harness.attr(end, "aria-valuenow").as_deref(), Some("50"));

    // Right again: the fixed index stops at the sibling.
    harness.pointer(PointerPhase::Move, Point::new(120.0, press.y), true);
    assert_eq!(harness.attr(start, "aria-valuenow").as_deref(), Some("50"));
    assert_eq!(harness.attr(end, "aria-valuenow").as_deref(), Some("50"));
    harness.pointer(PointerPhase::Up, Point::new(120.0, press.y), false);
}

#[test]
fn p4_late_items_keep_the_order_sort_total() {
    // 25 nodes get published positions, the list is then reordered with
    // stable keys so the positions contradict the registration order, and
    // five more nodes mount after the last frame, so they have no position
    // yet.
    let positioned: Vec<NodeRef> = (0..25).map(|_| NodeRef::new()).collect();
    let late: Vec<NodeRef> = (0..5).map(|_| NodeRef::new()).collect();
    let order = signal(
        positioned
            .iter()
            .enumerate()
            .map(|(index, node)| (index as u32, node.clone()))
            .collect::<Vec<_>>(),
    );
    let late_order = signal(Vec::<(u32, NodeRef)>::new());
    let read_order = order;
    let read_late = late_order;
    let row = |(_, node): &(u32, NodeRef)| {
        div()
            .node_ref(node.clone())
            .class(class("w-[100px] h-[20px]"))
    };
    let mut harness = TreeHarness::new(
        div()
            .child(For::new(read_order, |(key, _)| *key, row))
            .child(For::new(read_late, |(key, _)| *key, row)),
    );

    // Scramble the document order without remounting.
    let mut scrambled: Vec<(u32, NodeRef)> = order.get();
    let mut state = 0x9E37_79B9u64;
    for i in (1..scrambled.len()).rev() {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let j = ((state >> 33) % (i as u64 + 1)) as usize;
        scrambled.swap(i, j);
    }
    order.set(scrambled.clone());
    harness.frame();

    // Mount the late nodes without an intervening frame.
    late_order.set(
        late.iter()
            .enumerate()
            .map(|(index, node)| (100 + index as u32, node.clone()))
            .collect(),
    );
    harness.tree.handle_event_at(
        InputEvent::ModifiersChanged(Modifiers::NONE),
        Instant::now(),
    );

    // Register interleaved, so unpositioned items sit between positioned ones
    // in the registration order.
    let group = RovingGroup::new(Orientation::Vertical, true);
    for (index, node) in positioned.iter().enumerate() {
        group.register(RovingItem::new(
            format!("p{index}"),
            format!("Item {index}"),
            node.clone(),
        ));
        if index < late.len() {
            group.register(RovingItem::new(
                format!("l{index}"),
                format!("Late {index}"),
                late[index].clone(),
            ));
        }
    }

    // In the mixed window the sort must not panic; without complete positions
    // the registration order decides, so the next item after p0 is l0.
    let down = KeyEvent::new(Key::Named(NamedKey::ArrowDown), KeyState::Pressed);
    assert_eq!(
        group.navigate("p0", &down).as_deref(),
        Some("l0"),
        "without complete positions the registration order decides"
    );

    // After a frame every position is published and navigation follows the
    // document order.
    harness.frame();
    let first_value = format!("p{}", scrambled[0].0);
    let second_value = format!("p{}", scrambled[1].0);
    assert_eq!(
        group.navigate(&first_value, &down).as_deref(),
        Some(second_value.as_str()),
        "navigation follows the document order once all positions are published"
    );
}

#[test]
fn p6_tab_stop_follows_the_document_order_after_a_reorder() {
    // No item matches the group value, so the tab stop is the first enabled
    // item in document order.
    let items = signal(vec![
        String::from("a"),
        String::from("b"),
        String::from("c"),
    ]);
    let read = items;
    let mut harness = TreeHarness::new(
        div().child(RadioGroup(
            RadioGroupProps::builder()
                .default_value("missing")
                .class(class("w-[200px] h-[120px]"))
                .children(Children::new().child(For::new(
                    read,
                    |item| item.clone(),
                    |item| Item(radio_item(item)),
                )))
                .build(),
        )),
    );
    let a = harness.find("item-a").expect("item a");
    let b = harness.find("item-b").expect("item b");
    assert_eq!(harness.attr(a, "tabindex").as_deref(), Some("0"));
    assert_eq!(harness.attr(b, "tabindex").as_deref(), Some("-1"));

    // Reorder with stable keys: nodes move without remounting and no signal
    // the group reads changes.
    items.set(vec![
        String::from("b"),
        String::from("a"),
        String::from("c"),
    ]);
    harness.frame();

    assert_eq!(
        harness.attr(b, "tabindex").as_deref(),
        Some("0"),
        "the new first item is the tab stop"
    );
    assert_eq!(harness.attr(a, "tabindex").as_deref(), Some("-1"));
    harness.key(NamedKey::Tab);
    assert_eq!(
        harness.focused(),
        Some(b),
        "Tab enters the group at the new first item"
    );
}

#[test]
fn p5_added_item_takes_the_tab_stop_when_nothing_is_selected() {
    // No item matches the group value, so the tab stop is the first enabled
    // item; adding an item at the front moves it.
    let items = signal(vec![String::from("b"), String::from("c")]);
    let read = items;
    let mut harness = TreeHarness::new(
        div().child(RadioGroup(
            RadioGroupProps::builder()
                .default_value("missing")
                .class(class("w-[200px] h-[120px]"))
                .children(Children::new().child(For::new(
                    read,
                    |item| item.clone(),
                    |item| Item(radio_item(item)),
                )))
                .build(),
        )),
    );
    let b = harness.find("item-b").expect("item b");
    assert_eq!(harness.attr(b, "tabindex").as_deref(), Some("0"));

    items.set(vec![
        String::from("a"),
        String::from("b"),
        String::from("c"),
    ]);
    harness.frame();

    let a = harness.find("item-a").expect("item a");
    assert_eq!(
        harness.attr(a, "tabindex").as_deref(),
        Some("0"),
        "the added first item takes the tab stop"
    );
    assert_eq!(harness.attr(b, "tabindex").as_deref(), Some("-1"));
}
