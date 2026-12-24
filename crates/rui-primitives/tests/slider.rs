//! Harness tests for the Slider primitive.

mod support;

use std::cell::RefCell;
use std::rc::Rc;

use rui_core::access::AccessRole;
use rui_core::events::{
    InputEvent, MouseButton, MouseButtons, PointerEvent, PointerKind, PointerPhase, WindowEvent,
};
use rui_core::geom::Point;
use rui_core::reactive::signal;
use rui_core::view::{Children, div};
use rui_primitives::roving::{Direction, Orientation};
use rui_primitives::slider::{
    Range, RangeProps, Root, RootProps, RootPropsBuilder, SliderValue, Thumb, ThumbProps, Track,
    TrackProps,
};
use rui_test::Query;
use support::{app_with, attr, class};

fn thumb(index: usize, test_id: &str) -> ThumbProps {
    ThumbProps::builder()
        .index(index)
        .label(format!("Thumb {index}"))
        .test_id(test_id)
        .class(class("w-[20px] h-[20px]"))
        .build()
}

fn slider(props: RootPropsBuilder, thumbs: Vec<ThumbProps>) -> impl rui_core::view::View {
    slider_with_track(props, class("w-[200px] h-[20px]"), thumbs)
}

fn slider_with_track(
    props: RootPropsBuilder,
    track_class: rui_style::Class,
    thumbs: Vec<ThumbProps>,
) -> impl rui_core::view::View {
    let track_children = thumbs.into_iter().fold(Children::new(), |children, thumb| {
        children.child(Thumb(thumb))
    });
    let track = Track(
        TrackProps::builder()
            .class(track_class)
            .test_id("track")
            .children(track_children)
            .build(),
    );
    div().child(Root(props.children(Children::new().child(track)).build()))
}

fn pointer(phase: PointerPhase, point: Point, pressed: bool) -> InputEvent {
    let mut event = PointerEvent::new(phase, point);
    event.kind = PointerKind::Mouse;
    event.button = Some(MouseButton::Left);
    event.buttons = MouseButtons {
        left: pressed,
        ..MouseButtons::default()
    };
    InputEvent::Pointer(event)
}

#[test]
fn role_name_and_value_are_exposed() {
    let Some(mut app) = app_with(slider(
        RootProps::builder().default_value(SliderValue::Single(30.0)),
        vec![thumb(0, "thumb")],
    )) else {
        return;
    };
    let thumb = app
        .query_one(&Query::by_role(AccessRole::Slider).name("Thumb 0"))
        .expect("thumb by role and name");
    assert_eq!(thumb.test_id.as_deref(), Some("thumb"));
    assert_eq!(thumb.value.as_deref(), Some("30"));
    let id = thumb.node_id();
    assert_eq!(attr(&app, id, "aria-valuemin").as_deref(), Some("0"));
    assert_eq!(attr(&app, id, "aria-valuemax").as_deref(), Some("100"));
    assert_eq!(
        attr(&app, id, "aria-orientation").as_deref(),
        Some("horizontal")
    );
}

#[test]
fn keyboard_steps_and_edges() {
    let Some(mut app) = app_with(slider(
        RootProps::builder()
            .default_value(SliderValue::Single(30.0))
            .step(5.0)
            .big_step(25.0),
        vec![thumb(0, "thumb")],
    )) else {
        return;
    };
    let id = app
        .query_one(&Query::by_test_id("thumb"))
        .expect("thumb")
        .node_id();
    let value = |app: &rui_test::HeadlessApp| attr(app, id, "aria-valuenow");

    app.click(Query::by_test_id("thumb"))
        .expect("click focuses thumb");
    app.key("ArrowRight").expect("arrow right");
    assert_eq!(value(&app).as_deref(), Some("35"), "ArrowRight adds step");
    app.key("ArrowLeft").expect("arrow left");
    assert_eq!(
        value(&app).as_deref(),
        Some("30"),
        "ArrowLeft subtracts step"
    );
    app.key("PageUp").expect("page up");
    assert_eq!(value(&app).as_deref(), Some("55"), "PageUp adds big step");
    app.key("PageDown").expect("page down");
    assert_eq!(
        value(&app).as_deref(),
        Some("30"),
        "PageDown subtracts big step"
    );
    app.key("End").expect("end");
    assert_eq!(value(&app).as_deref(), Some("100"), "End jumps to max");
    app.key("Home").expect("home");
    assert_eq!(value(&app).as_deref(), Some("0"), "Home jumps to min");
}

#[test]
fn uncontrolled_value_updates_and_notifies() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let target = seen.clone();
    let Some(mut app) = app_with(slider(
        RootProps::builder()
            .default_value(SliderValue::Single(30.0))
            .on_change(move |value: SliderValue| target.borrow_mut().push(value)),
        vec![thumb(0, "thumb")],
    )) else {
        return;
    };
    let id = app
        .query_one(&Query::by_test_id("thumb"))
        .expect("thumb")
        .node_id();
    app.click(Query::by_test_id("thumb"))
        .expect("click focuses thumb");
    app.key("ArrowRight").expect("arrow right");
    assert_eq!(attr(&app, id, "aria-valuenow").as_deref(), Some("31"));
    assert_eq!(
        seen.borrow().as_slice(),
        [SliderValue::Single(31.0)],
        "on_change reports the next value"
    );
}

#[test]
fn controlled_value_follows_the_signal() {
    let value = signal(SliderValue::Single(30.0));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let target = seen.clone();
    let Some(mut app) = app_with(slider(
        RootProps::builder()
            .value(value)
            .on_change(move |next: SliderValue| target.borrow_mut().push(next)),
        vec![thumb(0, "thumb")],
    )) else {
        return;
    };
    let id = app
        .query_one(&Query::by_test_id("thumb"))
        .expect("thumb")
        .node_id();

    app.click(Query::by_test_id("thumb"))
        .expect("click focuses thumb");
    app.key("ArrowRight").expect("arrow right");
    assert_eq!(seen.borrow().as_slice(), [SliderValue::Single(31.0)]);
    assert_eq!(
        attr(&app, id, "aria-valuenow").as_deref(),
        Some("30"),
        "controlled value does not change without the owner"
    );

    value.set(SliderValue::Single(31.0));
    assert_eq!(attr(&app, id, "aria-valuenow").as_deref(), Some("31"));
}

#[test]
fn range_thumbs_clamp_against_each_other() {
    let Some(mut app) = app_with(slider(
        RootProps::builder().default_value(SliderValue::Range(20.0, 80.0)),
        vec![thumb(0, "thumb-start"), thumb(1, "thumb-end")],
    )) else {
        return;
    };
    let start_id = app
        .query_one(&Query::by_test_id("thumb-start"))
        .expect("start thumb")
        .node_id();
    let end_id = app
        .query_one(&Query::by_test_id("thumb-end"))
        .expect("end thumb")
        .node_id();
    assert_eq!(attr(&app, start_id, "aria-valuenow").as_deref(), Some("20"));
    assert_eq!(attr(&app, end_id, "aria-valuenow").as_deref(), Some("80"));

    app.click(Query::by_test_id("thumb-start"))
        .expect("click start");
    app.key("End").expect("end");
    assert_eq!(
        attr(&app, start_id, "aria-valuenow").as_deref(),
        Some("80"),
        "the start thumb cannot cross the end thumb"
    );

    app.click(Query::by_test_id("thumb-end"))
        .expect("click end");
    app.key("Home").expect("home");
    assert_eq!(
        attr(&app, end_id, "aria-valuenow").as_deref(),
        Some("80"),
        "the end thumb cannot cross the start thumb"
    );
}

#[test]
fn horizontal_drag_updates_the_value_from_track_bounds() {
    let Some(mut app) = app_with(slider(
        RootProps::builder().default_value(SliderValue::Single(0.0)),
        vec![thumb(0, "thumb")],
    )) else {
        return;
    };
    let track = app.query_one(&Query::by_test_id("track")).expect("track");
    let track_bounds = track.bounds;
    let thumb_center = app
        .query_one(&Query::by_test_id("thumb"))
        .expect("thumb")
        .center();
    let id = app
        .query_one(&Query::by_test_id("thumb"))
        .expect("thumb")
        .node_id();

    let target = Point::new(
        track_bounds.origin.x + track_bounds.size.width * 0.75,
        track_bounds.origin.y + track_bounds.size.height / 2.0,
    );
    app.tree_mut()
        .handle_event(pointer(PointerPhase::Down, thumb_center, true));
    app.tree_mut()
        .handle_event(pointer(PointerPhase::Move, target, true));
    app.tree_mut()
        .handle_event(pointer(PointerPhase::Up, target, false));

    assert_eq!(
        attr(&app, id, "aria-valuenow").as_deref(),
        Some("75"),
        "dragging to 75% of the track sets the value to 75"
    );
}

#[test]
fn focus_loss_then_buttonless_move_does_not_drag() {
    let Some(mut app) = app_with(slider(
        RootProps::builder().default_value(SliderValue::Single(0.0)),
        vec![thumb(0, "thumb")],
    )) else {
        return;
    };
    let track = app.query_one(&Query::by_test_id("track")).expect("track");
    let track_bounds = track.bounds;
    let thumb_center = app
        .query_one(&Query::by_test_id("thumb"))
        .expect("thumb")
        .center();
    let id = app
        .query_one(&Query::by_test_id("thumb"))
        .expect("thumb")
        .node_id();
    let target = Point::new(
        track_bounds.origin.x + track_bounds.size.width * 0.75,
        track_bounds.origin.y + track_bounds.size.height / 2.0,
    );

    app.tree_mut()
        .handle_event(pointer(PointerPhase::Down, thumb_center, true));
    app.tree_mut()
        .handle_event(InputEvent::Window(WindowEvent::Focused(false)));
    app.tree_mut()
        .handle_event(InputEvent::Window(WindowEvent::Focused(true)));
    app.tree_mut()
        .handle_event(pointer(PointerPhase::Move, target, false));

    assert_eq!(
        attr(&app, id, "aria-valuenow").as_deref(),
        Some("0"),
        "a focus change and a buttonless move must not continue the drag"
    );
    assert_eq!(app.tree().pointer_capture(), None);
}

#[test]
fn vertical_drag_inverts_the_y_axis() {
    let Some(mut app) = app_with(slider_with_track(
        RootProps::builder()
            .default_value(SliderValue::Single(0.0))
            .orientation(Orientation::Vertical),
        class("w-[20px] h-[200px]"),
        vec![thumb(0, "thumb")],
    )) else {
        return;
    };
    let track = app.query_one(&Query::by_test_id("track")).expect("track");
    let track_bounds = track.bounds;
    let thumb_center = app
        .query_one(&Query::by_test_id("thumb"))
        .expect("thumb")
        .center();
    let id = app
        .query_one(&Query::by_test_id("thumb"))
        .expect("thumb")
        .node_id();
    assert_eq!(
        attr(&app, id, "aria-orientation").as_deref(),
        Some("vertical")
    );

    let target = Point::new(
        track_bounds.origin.x + track_bounds.size.width / 2.0,
        track_bounds.origin.y + track_bounds.size.height * 0.25,
    );
    app.tree_mut()
        .handle_event(pointer(PointerPhase::Down, thumb_center, true));
    app.tree_mut()
        .handle_event(pointer(PointerPhase::Move, target, true));
    app.tree_mut()
        .handle_event(pointer(PointerPhase::Up, target, false));

    assert_eq!(
        attr(&app, id, "aria-valuenow").as_deref(),
        Some("75"),
        "dragging to the upper quarter sets the value to 75"
    );
}

#[test]
fn disabled_blocks_keyboard_and_drag() {
    let Some(mut app) = app_with(slider(
        RootProps::builder()
            .default_value(SliderValue::Single(30.0))
            .disabled(true),
        vec![thumb(0, "thumb")],
    )) else {
        return;
    };
    let thumb = app.query_one(&Query::by_test_id("thumb")).expect("thumb");
    assert!(thumb.disabled);
    let id = thumb.node_id();
    let center = thumb.center();

    app.key("ArrowRight").expect("arrow right");
    assert_eq!(attr(&app, id, "aria-valuenow").as_deref(), Some("30"));

    app.tree_mut()
        .handle_event(pointer(PointerPhase::Down, center, true));
    app.tree_mut().handle_event(pointer(
        PointerPhase::Move,
        Point::new(center.x + 100.0, center.y),
        true,
    ));
    app.tree_mut().handle_event(pointer(
        PointerPhase::Up,
        Point::new(center.x + 100.0, center.y),
        false,
    ));
    assert_eq!(
        attr(&app, id, "aria-valuenow").as_deref(),
        Some("30"),
        "disabled slider ignores drags"
    );
}

fn slider_with_range(
    props: RootPropsBuilder,
    thumbs: Vec<ThumbProps>,
) -> impl rui_core::view::View {
    let mut track_children = Children::new().child(Range(
        RangeProps::builder()
            .test_id("range")
            .class(class("h-[4px]"))
            .build(),
    ));
    for thumb in thumbs {
        track_children = track_children.child(Thumb(thumb));
    }
    let track = Track(
        TrackProps::builder()
            .class(class("w-[200px] h-[20px]"))
            .test_id("track")
            .children(track_children)
            .build(),
    );
    div().child(Root(props.children(Children::new().child(track)).build()))
}

fn bounds_of(app: &mut rui_test::HeadlessApp, test_id: &str) -> rui_core::geom::Rect {
    app.query_one(&Query::by_test_id(test_id))
        .expect("element")
        .bounds
}

#[test]
fn geometry_follows_the_value_reactively() {
    let value = signal(SliderValue::Single(0.0));
    let read = value;
    let Some(mut app) = app_with(slider_with_range(
        RootProps::builder().value(read),
        vec![thumb(0, "thumb")],
    )) else {
        return;
    };
    let track = bounds_of(&mut app, "track");

    // Query bounds are painted: the thumb's paint-time translate of -50%
    // centers its box on the value point, half the thumb size off its layout
    // box. Value 0: the painted box starts half the thumb width before the
    // track start and sits on the track's cross-axis center; the range spans
    // from the minimum, so it has zero width.
    let thumb0 = bounds_of(&mut app, "thumb");
    assert_eq!(
        thumb0.origin.x,
        track.origin.x - thumb0.size.width / 2.0,
        "the painted thumb is centered on the track start: {thumb0:?}"
    );
    assert_eq!(
        thumb0.origin.y,
        track.origin.y + track.size.height / 2.0 - thumb0.size.height / 2.0,
        "the painted thumb is centered on the track cross axis: {thumb0:?}"
    );
    let range0 = bounds_of(&mut app, "range");
    assert_eq!(range0.origin.x, track.origin.x);
    assert_eq!(range0.size.width, 0.0);

    value.set(SliderValue::Single(25.0));
    app.advance_time(std::time::Duration::ZERO).expect("frame");
    let thumb25 = bounds_of(&mut app, "thumb");
    assert!(
        (thumb25.origin.x - (track.origin.x + 50.0 - thumb25.size.width / 2.0)).abs() < 0.01,
        "25% of the 200px track is 50px, centered: {thumb25:?}"
    );
    let range25 = bounds_of(&mut app, "range");
    assert!(
        (range25.size.width - 50.0).abs() < 0.01,
        "the range reaches from min to 25%: {range25:?}"
    );

    value.set(SliderValue::Single(100.0));
    app.advance_time(std::time::Duration::ZERO).expect("frame");
    let thumb100 = bounds_of(&mut app, "thumb");
    assert!(
        (thumb100.origin.x - (track.origin.x + 200.0 - thumb100.size.width / 2.0)).abs() < 0.01,
        "100% sits at the track end, centered: {thumb100:?}"
    );
    let range100 = bounds_of(&mut app, "range");
    assert!((range100.size.width - 200.0).abs() < 0.01);

    // Centering: the painted box is shifted half the thumb size off the
    // layout box, which stays available through the tree handle; hit testing
    // respects the transform.
    value.set(SliderValue::Single(50.0));
    app.advance_time(std::time::Duration::ZERO).expect("frame");
    let thumb_id = app
        .query_one(&Query::by_test_id("thumb"))
        .expect("thumb")
        .node_id();
    let painted = bounds_of(&mut app, "thumb");
    let layout = app.tree().handle().bounds(thumb_id).expect("layout bounds");
    assert!(
        (painted.origin.x - (layout.origin.x - layout.size.width / 2.0)).abs() < 0.01,
        "the painted box is centered on the value point: {painted:?} vs {layout:?}"
    );
    let hit = app
        .tree()
        .hit_test(Point::new(painted.origin.x + 1.0, painted.origin.y + 1.0));
    assert_eq!(
        hit,
        Some(thumb_id),
        "the painted thumb box is hit outside its layout box"
    );
}

#[test]
fn geometry_handles_min_equals_max_rtl_and_vertical() {
    // min == max: no division by zero, the thumb sits at fraction 0.
    let Some(mut app) = app_with(slider_with_range(
        RootProps::builder()
            .default_value(SliderValue::Single(50.0))
            .min(50.0)
            .max(50.0),
        vec![thumb(0, "thumb")],
    )) else {
        return;
    };
    let track = bounds_of(&mut app, "track");
    let thumb_bounds = bounds_of(&mut app, "thumb");
    assert!(thumb_bounds.origin.x.is_finite());
    assert_eq!(
        thumb_bounds.origin.x,
        track.origin.x - thumb_bounds.size.width / 2.0,
        "min == max places the painted thumb centered on fraction 0"
    );
    assert_eq!(bounds_of(&mut app, "range").size.width, 0.0);

    // RTL mirrors the horizontal geometry.
    let Some(mut app) = app_with(slider_with_range(
        RootProps::builder()
            .default_value(SliderValue::Single(25.0))
            .direction(Direction::Rtl),
        vec![thumb(0, "thumb")],
    )) else {
        return;
    };
    let track = bounds_of(&mut app, "track");
    let thumb_bounds = bounds_of(&mut app, "thumb");
    assert!(
        (thumb_bounds.origin.x - (track.origin.x + 150.0 - thumb_bounds.size.width / 2.0)).abs()
            < 0.01,
        "RTL mirrors 25% to 75% of the track, centered: {thumb_bounds:?}"
    );

    // Vertical orientation maps the value to the inverted y axis.
    let Some(mut app) = app_with(slider_with_track(
        RootProps::builder()
            .default_value(SliderValue::Single(25.0))
            .orientation(Orientation::Vertical),
        class("w-[20px] h-[200px]"),
        vec![thumb(0, "thumb")],
    )) else {
        return;
    };
    let track = bounds_of(&mut app, "track");
    let thumb_bounds = bounds_of(&mut app, "thumb");
    assert!(
        (thumb_bounds.origin.y - (track.origin.y + 150.0 - thumb_bounds.size.height / 2.0)).abs()
            < 0.01,
        "vertical 25% sits at 75% from the top, centered: {thumb_bounds:?}"
    );
    assert!(
        (thumb_bounds.origin.x - (track.origin.x + 10.0 - thumb_bounds.size.width / 2.0)).abs()
            < 0.01,
        "the painted thumb is centered on the 20px track cross axis: {thumb_bounds:?}"
    );
}

#[test]
fn geometry_updates_after_a_drag() {
    let Some(mut app) = app_with(slider(
        RootProps::builder().default_value(SliderValue::Single(0.0)),
        vec![thumb(0, "thumb")],
    )) else {
        return;
    };
    let track = bounds_of(&mut app, "track");
    let thumb_center = app
        .query_one(&Query::by_test_id("thumb"))
        .expect("thumb")
        .center();
    let target = Point::new(
        track.origin.x + track.size.width * 0.75,
        track.origin.y + track.size.height / 2.0,
    );
    app.tree_mut()
        .handle_event(pointer(PointerPhase::Down, thumb_center, true));
    app.tree_mut()
        .handle_event(pointer(PointerPhase::Move, target, true));
    app.tree_mut()
        .handle_event(pointer(PointerPhase::Up, target, false));
    app.advance_time(std::time::Duration::ZERO).expect("frame");
    let thumb_bounds = bounds_of(&mut app, "thumb");
    assert!(
        (thumb_bounds.origin.x - (track.origin.x + 150.0 - thumb_bounds.size.width / 2.0)).abs()
            < 0.01,
        "after the drag the painted thumb is centered on 75%: {thumb_bounds:?}"
    );
}

#[test]
fn track_press_on_the_range_jumps_and_continues_as_drag() {
    let Some(mut app) = app_with(slider_with_range(
        RootProps::builder().default_value(SliderValue::Range(20.0, 80.0)),
        vec![thumb(0, "thumb-start"), thumb(1, "thumb-end")],
    )) else {
        return;
    };
    let track = bounds_of(&mut app, "track");
    let range_id = app
        .query_one(&Query::by_test_id("range"))
        .expect("range")
        .node_id();
    let start_id = app
        .query_one(&Query::by_test_id("thumb-start"))
        .expect("start thumb")
        .node_id();
    let end_id = app
        .query_one(&Query::by_test_id("thumb-end"))
        .expect("end thumb")
        .node_id();

    // The filled range spans 20%..80% of the track, vertically centered;
    // 60% is inside the range but clear of both thumbs.
    let point = Point::new(
        track.origin.x + track.size.width * 0.6,
        track.origin.y + track.size.height / 2.0,
    );
    assert_eq!(
        app.tree().hit_test(point),
        Some(range_id),
        "the press lands on the range"
    );

    app.tree_mut()
        .handle_event(pointer(PointerPhase::Down, point, true));
    assert_eq!(attr(&app, start_id, "aria-valuenow").as_deref(), Some("20"));
    assert_eq!(
        attr(&app, end_id, "aria-valuenow").as_deref(),
        Some("60"),
        "a press on the range jumps the nearest thumb"
    );

    let target = Point::new(track.origin.x + track.size.width * 0.7, point.y);
    app.tree_mut()
        .handle_event(pointer(PointerPhase::Move, target, true));
    assert_eq!(
        attr(&app, end_id, "aria-valuenow").as_deref(),
        Some("70"),
        "the same press continues as a drag"
    );
    app.tree_mut()
        .handle_event(pointer(PointerPhase::Up, target, false));
    app.tree_mut().handle_event(pointer(
        PointerPhase::Move,
        Point::new(track.origin.x + track.size.width * 0.9, point.y),
        false,
    ));
    assert_eq!(
        attr(&app, end_id, "aria-valuenow").as_deref(),
        Some("70"),
        "after Up a hover move does not drag"
    );
}
