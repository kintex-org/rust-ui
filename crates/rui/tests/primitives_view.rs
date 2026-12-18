//! Integration tests for the headless primitives written in `view!` syntax.
//!
//! The macro expands element bodies to `.children(Children...)`, so these
//! tests prove the primitive builders accept the macro output: parts via
//! module paths, plain value, signal and closure props, event props,
//! `as_child`, and classes with data-state variants.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rui::primitives::checkbox::CheckState;
use rui::primitives::slider::SliderValue;
use rui::primitives::{checkbox, pressable, radio_group, slider, switch, tabs};
use rui::test::{HeadlessApp, Query};
use rui::{AccessRole, Size, View, signal, view};

fn app_with(root: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(640.0, 480.0), 1.0, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless primitive test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless test: {error}");
            None
        }
    }
}

fn attr(app: &HeadlessApp, test_id: &str, name: &str) -> Option<String> {
    let id = app
        .tree()
        .nodes()
        .find(|node| node.test_id() == Some(test_id))?
        .id();
    app.tree()
        .node(id)?
        .attributes()
        .into_iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.to_string())
}

#[test]
fn pressable_view_macro() {
    let presses = Rc::new(Cell::new(0_u32));
    let seen = presses.clone();
    let Some(mut app) = app_with(view! {
        <pressable::Pressable
            class="w-[200px] h-[40px]"
            label="Save"
            test_id="save"
            on:press={move || seen.set(seen.get() + 1)}
        >
            "Save"
        </pressable::Pressable>
    }) else {
        return;
    };
    app.click(Query::by_test_id("save")).expect("click");
    assert_eq!(presses.get(), 1);
}

#[test]
fn pressable_view_macro_as_child() {
    let presses = Rc::new(Cell::new(0_u32));
    let seen = presses.clone();
    let Some(mut app) = app_with(view! {
        <pressable::Pressable as_child on:press={move || seen.set(seen.get() + 1)}>
            <button class="w-[200px] h-[40px]" test_id="custom" label="Custom">
                "Custom"
            </button>
        </pressable::Pressable>
    }) else {
        return;
    };
    app.click(Query::by_test_id("custom")).expect("click");
    assert_eq!(presses.get(), 1, "as_child adopts the child element");
    let role = app
        .query_one(&Query::by_test_id("custom"))
        .expect("element")
        .role;
    assert_eq!(role, AccessRole::Button, "the patch adds the role");
}

#[test]
fn checkbox_view_macro_with_data_state_class() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let target = seen.clone();
    let Some(mut app) = app_with(view! {
        <checkbox::Root
            class="w-[40px] h-[40px] data-[state=checked]:opacity-100"
            label="Terms"
            test_id="terms"
            on:change={move |state: CheckState| target.borrow_mut().push(state)}
        />
    }) else {
        return;
    };
    assert_eq!(
        attr(&app, "terms", "aria-checked").as_deref(),
        Some("false")
    );
    app.click(Query::by_test_id("terms")).expect("click");
    assert_eq!(attr(&app, "terms", "aria-checked").as_deref(), Some("true"));
    assert_eq!(seen.borrow().as_slice(), [CheckState::Checked]);
}

#[test]
fn switch_view_macro_with_signal_prop() {
    let checked = signal(false);
    let read = checked;
    let Some(mut app) = app_with(view! {
        <switch::Root
            class="w-[80px] h-[40px]"
            label="Wi-Fi"
            test_id="wifi"
            checked={read}
        />
    }) else {
        return;
    };
    assert_eq!(attr(&app, "wifi", "aria-checked").as_deref(), Some("false"));
    checked.set(true);
    app.advance_time(std::time::Duration::ZERO).expect("frame");
    assert_eq!(
        attr(&app, "wifi", "aria-checked").as_deref(),
        Some("true"),
        " the signal prop drives the state"
    );
}

#[test]
fn radio_group_view_macro_with_closure_prop() {
    let value = signal(String::from("a"));
    let read = value;
    let write = value;
    let Some(mut app) = app_with(view! {
        <radio_group::Root
            class="w-[200px] h-[120px]"
            label="Size"
            value={move || read.get()}
            on:change={move |next: String| write.set(next)}
        >
            <radio_group::Item
                value="a"
                label="A"
                test_id="item-a"
                class="w-[120px] h-[32px]"
            />
            <radio_group::Item
                value="b"
                label="B"
                test_id="item-b"
                class="w-[120px] h-[32px]"
            />
        </radio_group::Root>
    }) else {
        return;
    };
    assert_eq!(
        attr(&app, "item-a", "aria-checked").as_deref(),
        Some("true")
    );
    app.click(Query::by_test_id("item-b")).expect("click");
    app.advance_time(std::time::Duration::ZERO).expect("frame");
    assert_eq!(
        attr(&app, "item-b", "aria-checked").as_deref(),
        Some("true"),
        "on:change updates the signal behind the closure prop"
    );
}

#[test]
fn slider_view_macro_with_module_path_parts() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let target = seen.clone();
    let Some(mut app) = app_with(view! {
        <slider::Root
            class="w-[200px] h-[20px]"
            default_value={SliderValue::Single(30.0)}
            on:change={move |next: SliderValue| target.borrow_mut().push(next)}
        >
            <slider::Track class="w-[200px] h-[20px]" test_id="track">
                <slider::Thumb
                    index={0}
                    label="Volume"
                    test_id="thumb"
                    class="w-[20px] h-[20px]"
                />
            </slider::Track>
        </slider::Root>
    }) else {
        return;
    };
    assert_eq!(attr(&app, "thumb", "aria-valuenow").as_deref(), Some("30"));
    app.click(Query::by_test_id("thumb")).expect("click");
    app.key("ArrowRight").expect("key");
    assert_eq!(attr(&app, "thumb", "aria-valuenow").as_deref(), Some("31"));
    assert_eq!(seen.borrow().as_slice(), [SliderValue::Single(31.0)]);
}

#[test]
fn tabs_view_macro_mounts_panel_bodies() {
    let Some(mut app) = app_with(view! {
        <tabs::Root class="w-[400px] h-[300px]" default_value="one">
            <tabs::List class="w-[400px] h-[64px]" label="Views">
                <tabs::Tab
                    value="one"
                    label="One"
                    test_id="tab-one"
                    class="w-[100px] h-[32px]"
                >
                    "One"
                </tabs::Tab>
                <tabs::Tab
                    value="two"
                    label="Two"
                    test_id="tab-two"
                    class="w-[100px] h-[32px]"
                >
                    "Two"
                </tabs::Tab>
            </tabs::List>
            <tabs::Panel value="one" test_id="panel-one" class="w-[400px] h-[100px]">
                "Content one"
            </tabs::Panel>
            <tabs::Panel value="two" test_id="panel-two" class="w-[400px] h-[100px]">
                "Content two"
            </tabs::Panel>
        </tabs::Root>
    }) else {
        return;
    };
    // The macro expands the panel bodies to .children(Children...); both
    // panels mount, the inactive one hidden.
    assert_eq!(
        attr(&app, "panel-one", "data-state").as_deref(),
        Some("active")
    );
    assert_eq!(
        attr(&app, "panel-two", "data-state").as_deref(),
        Some("inactive")
    );
    app.click(Query::by_test_id("tab-two")).expect("click");
    assert_eq!(
        attr(&app, "tab-two", "aria-selected").as_deref(),
        Some("true")
    );
    assert_eq!(
        attr(&app, "panel-two", "data-state").as_deref(),
        Some("active")
    );
    assert_eq!(
        attr(&app, "panel-one", "data-state").as_deref(),
        Some("inactive")
    );
}
