//! Harness tests for the Pressable primitive.

mod support;

use std::cell::Cell;
use std::rc::Rc;

use rui_core::access::AccessRole;
use rui_core::events::{
    Event, InputEvent, Key, KeyEvent, KeyState, MouseButton, MouseButtons, NamedKey, PointerEvent,
    PointerKind, PointerPhase,
};
use rui_core::geom::Point;
use rui_core::reactive::signal;
use rui_core::view::div;
use rui_primitives::pressable::{Pressable, PressableProps};
use rui_test::{HeadlessApp, Query};
use support::{app_with, attr, class};

fn pointer(kind: PointerKind, phase: PointerPhase, point: Point, pressed: bool) -> InputEvent {
    let mut event = PointerEvent::new(phase, point);
    event.kind = kind;
    event.button = Some(MouseButton::Left);
    event.buttons = MouseButtons {
        left: pressed,
        ..MouseButtons::default()
    };
    InputEvent::Pointer(event)
}

fn key(key: Key, state: KeyState) -> InputEvent {
    InputEvent::Key(KeyEvent::new(key, state))
}

fn center(app: &mut HeadlessApp, query: &Query) -> Point {
    app.query_one(query).expect("element").center()
}

fn save_button(
    presses: &Rc<Cell<u32>>,
    disabled: Option<rui_core::reactive::Signal<bool>>,
) -> impl rui_core::view::View {
    let seen = presses.clone();
    let mut builder = PressableProps::builder()
        .class(class("w-[200px] h-[40px]"))
        .label("Save")
        .test_id("save")
        .on_press(move || seen.set(seen.get() + 1));
    if let Some(disabled) = disabled {
        builder = builder.disabled(disabled);
    }
    div().child(Pressable(builder.build()))
}

#[test]
fn role_name_and_test_id_are_exposed() {
    let presses = Rc::new(Cell::new(0_u32));
    let Some(mut app) = app_with(save_button(&presses, None)) else {
        return;
    };
    let button = app
        .query_one(&Query::by_role(AccessRole::Button).name("Save"))
        .expect("button by role and name");
    assert_eq!(button.test_id.as_deref(), Some("save"));
    assert!(!button.disabled);
    assert!(button.bounds.size.width > 0.0);
}

#[test]
fn mouse_click_activates_and_focuses() {
    let presses = Rc::new(Cell::new(0_u32));
    let Some(mut app) = app_with(save_button(&presses, None)) else {
        return;
    };
    app.click(Query::by_test_id("save")).expect("click");
    assert_eq!(presses.get(), 1);
    let button = app.query_one(&Query::by_test_id("save")).expect("button");
    assert!(button.focused, "pointer press focuses the button");
}

#[test]
fn touch_click_activates() {
    let presses = Rc::new(Cell::new(0_u32));
    let Some(mut app) = app_with(save_button(&presses, None)) else {
        return;
    };
    let query = Query::by_test_id("save");
    let center = center(&mut app, &query);
    app.tree_mut().handle_event(pointer(
        PointerKind::Touch,
        PointerPhase::Down,
        center,
        true,
    ));
    app.tree_mut()
        .handle_event(pointer(PointerKind::Touch, PointerPhase::Up, center, false));
    assert_eq!(presses.get(), 1, "touch press and release activate");
}

#[test]
fn enter_activates_on_key_down_and_space_on_key_up() {
    let presses = Rc::new(Cell::new(0_u32));
    let Some(mut app) = app_with(save_button(&presses, None)) else {
        return;
    };
    app.click(Query::by_test_id("save")).expect("click focuses");
    assert_eq!(presses.get(), 1);

    app.key("Enter").expect("enter");
    assert_eq!(presses.get(), 2, "Enter activates on key down");

    let id = app
        .query_one(&Query::by_test_id("save"))
        .expect("button")
        .node_id();
    app.tree_mut()
        .handle_event(key(Key::Named(NamedKey::Space), KeyState::Pressed));
    assert_eq!(
        attr(&app, id, "data-pressed").as_deref(),
        Some("true"),
        "Space key down marks the button pressed"
    );
    assert_eq!(presses.get(), 2, "Space does not activate on key down");
    app.tree_mut()
        .handle_event(key(Key::Named(NamedKey::Space), KeyState::Released));
    assert_eq!(presses.get(), 3, "Space activates on key up");
    assert_eq!(attr(&app, id, "data-pressed"), None);
}

#[test]
fn disabled_blocks_mouse_and_keyboard() {
    let presses = Rc::new(Cell::new(0_u32));
    let disabled = signal(true);
    let Some(mut app) = app_with(save_button(&presses, Some(disabled))) else {
        return;
    };
    let button = app.query_one(&Query::by_test_id("save")).expect("button");
    assert!(button.disabled);
    let id = button.node_id();
    assert_eq!(attr(&app, id, "data-disabled").as_deref(), Some("true"));

    app.click(Query::by_test_id("save")).expect("click");
    app.key("Enter").expect("enter");
    app.key("Space").expect("space");
    assert_eq!(presses.get(), 0, "disabled button never activates");

    disabled.set(false);
    app.click(Query::by_test_id("save")).expect("click");
    assert_eq!(presses.get(), 1, "re-enabled button activates again");
}

#[test]
fn dragging_away_cancels_the_press() {
    let presses = Rc::new(Cell::new(0_u32));
    let Some(mut app) = app_with(save_button(&presses, None)) else {
        return;
    };
    let query = Query::by_test_id("save");
    let center = center(&mut app, &query);
    let id = app.query_one(&query).expect("button").node_id();
    let outside = Point::new(400.0, 300.0);

    app.tree_mut().handle_event(pointer(
        PointerKind::Mouse,
        PointerPhase::Down,
        center,
        true,
    ));
    assert_eq!(attr(&app, id, "data-pressed").as_deref(), Some("true"));
    app.tree_mut().handle_event(pointer(
        PointerKind::Mouse,
        PointerPhase::Move,
        outside,
        true,
    ));
    assert_eq!(
        attr(&app, id, "data-pressed"),
        None,
        "leaving the element clears the pressed state"
    );
    app.tree_mut().handle_event(pointer(
        PointerKind::Mouse,
        PointerPhase::Up,
        outside,
        false,
    ));
    assert_eq!(presses.get(), 0, "release outside never activates");
}

#[test]
fn as_child_adopts_the_child_element() {
    let presses = Rc::new(Cell::new(0_u32));
    let seen = presses.clone();
    let Some(mut app) = app_with(Pressable(
        PressableProps::builder()
            .as_child(true)
            .on_press(move || seen.set(seen.get() + 1))
            .children(
                rui_core::view::Children::new().child(
                    div()
                        .class(class("w-[200px] h-[40px]"))
                        .test_id("custom")
                        .label("Custom"),
                ),
            )
            .build(),
    )) else {
        return;
    };
    let button = app
        .query_one(&Query::by_role(AccessRole::Button).name("Custom"))
        .expect("adopted child carries the button role");
    assert_eq!(button.test_id.as_deref(), Some("custom"));
    app.click(Query::by_test_id("custom")).expect("click");
    assert_eq!(presses.get(), 1);
}

#[test]
fn press_inside_capturing_ancestor_activates_once_and_clears_pressed() {
    let presses = Rc::new(Cell::new(0_u32));
    let seen = presses.clone();
    let Some(mut app) = app_with(
        div()
            .class(class("w-[300px] h-[200px]"))
            .on(Event::Press, |cx| cx.capture_pointer())
            .child(Pressable(
                PressableProps::builder()
                    .class(class("w-[200px] h-[40px]"))
                    .label("Save")
                    .test_id("save")
                    .on_press(move || seen.set(seen.get() + 1))
                    .build(),
            )),
    ) else {
        return;
    };
    let query = Query::by_test_id("save");
    let center = center(&mut app, &query);
    let id = app.query_one(&query).expect("button").node_id();
    app.tree_mut().handle_event(pointer(
        PointerKind::Mouse,
        PointerPhase::Down,
        center,
        true,
    ));
    assert_eq!(attr(&app, id, "data-pressed").as_deref(), Some("true"));
    app.tree_mut()
        .handle_event(pointer(PointerKind::Mouse, PointerPhase::Up, center, false));
    assert_eq!(
        presses.get(),
        1,
        "the child still activates when an ancestor captured the pointer"
    );
    assert_eq!(
        attr(&app, id, "data-pressed"),
        None,
        "the pressed state clears even though the child never saw Release"
    );
}
