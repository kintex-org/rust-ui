//! End-to-end tests for transform-aware pointer hit-testing and painted bounds
//! through the real headless pipeline: real Taffy layout, real Parley text
//! shaping, and the virtual clock of [`HeadlessApp`]. The tests skip when no
//! wgpu adapter is available, unless `CI` or `RUI_REQUIRE_GPU` is set, in which
//! case a missing adapter fails the test.
//!
//! Hit-testing inverse-transforms the pointer point, so transformed elements
//! receive pointer events at their painted position. Query bounds, the
//! accessibility tree and `UiTree::visual_bounds` publish the painted box
//! (scroll and sticky offsets plus transforms, as an axis-aligned bounding box
//! for rotations), so query clicks land on the painted position.
//! `NodeRef::bounds` and `TreeHandle::bounds` deliberately stay layout-based
//! (plus scroll offsets): primitives such as the slider position thumbs with
//! paint-time transforms while their logic reads layout bounds.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use rui::access::AccessRole;
use rui::events::Event;
use rui::geom::{Point, Size};
use rui::reactive::signal;
use rui::style::{Class, Theme, parse_class};
use rui::test::{HeadlessApp, Query};
use rui::view::{View, div};

fn app(size: Size, root: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(size, 1.0, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless transform test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless transform test: {error}");
            None
        }
    }
}

fn cls(source: &str) -> Class {
    parse_class(source, &Theme::default())
        .unwrap_or_else(|diagnostics| panic!("parse failed for `{source}`: {diagnostics:?}"))
}

fn button(test_id: &str, class: &str, clicks: &Rc<Cell<u32>>) -> impl View {
    let counter = clicks.clone();
    div()
        .class(cls(class))
        .test_id(test_id)
        .role(AccessRole::Button)
        .on(Event::Click, move |_cx| counter.set(counter.get() + 1))
}

#[test]
fn translated_button_receives_clicks_at_its_painted_position() {
    let clicks = Rc::new(Cell::new(0_u32));
    let Some(mut app) = app(
        Size::new(400.0, 300.0),
        div().class(cls("w-[400px] h-[300px]")).child(button(
            "btn",
            "w-[100px] h-[40px] translate-x-[150px]",
            &clicks,
        )),
    ) else {
        return;
    };
    // The layout box spans x 0..100; the translate paints it at x 150..250.
    app.click(Point::new(200.0, 20.0)).unwrap();
    assert_eq!(clicks.get(), 1, "click at the painted position must hit");
    app.click(Point::new(50.0, 20.0)).unwrap();
    assert_eq!(
        clicks.get(),
        1,
        "click at the untransformed position must miss"
    );
}

#[test]
fn scaled_button_receives_clicks_at_its_painted_position() {
    let clicks = Rc::new(Cell::new(0_u32));
    let Some(mut app) = app(
        Size::new(400.0, 300.0),
        div().class(cls("w-[400px] h-[300px]")).child(button(
            "btn",
            "w-[100px] h-[40px] scale-50",
            &clicks,
        )),
    ) else {
        return;
    };
    // scale-50 shrinks around the center: the painted box spans x 25..75,
    // y 10..30.
    app.click(Point::new(50.0, 20.0)).unwrap();
    assert_eq!(clicks.get(), 1, "click at the painted center must hit");
    // The unscaled corner lies outside the painted box and must miss.
    app.click(Point::new(5.0, 5.0)).unwrap();
    assert_eq!(clicks.get(), 1, "click outside the scaled box must miss");
}

#[test]
fn rotated_button_receives_clicks_at_its_painted_position() {
    let clicks = Rc::new(Cell::new(0_u32));
    let Some(mut app) = app(
        Size::new(400.0, 300.0),
        div().class(cls("w-[400px] h-[300px]")).child(button(
            "btn",
            "absolute left-[100px] top-[100px] w-[100px] h-[40px] rotate-90",
            &clicks,
        )),
    ) else {
        return;
    };
    // Layout box x 100..200, y 100..140, center (150, 120). Rotated 90
    // degrees around the center it paints as x 130..170, y 70..170.
    app.click(Point::new(150.0, 80.0)).unwrap();
    assert_eq!(clicks.get(), 1, "click inside the rotated box must hit");
    app.click(Point::new(110.0, 120.0)).unwrap();
    assert_eq!(
        clicks.get(),
        1,
        "click at the untransformed corner must miss"
    );
}

#[test]
fn query_bounds_match_the_painted_box_for_translate() {
    let clicks = Rc::new(Cell::new(0_u32));
    let Some(mut app) = app(
        Size::new(400.0, 300.0),
        div().class(cls("w-[400px] h-[300px]")).child(button(
            "btn",
            "w-[100px] h-[40px] translate-x-[150px]",
            &clicks,
        )),
    ) else {
        return;
    };
    let element = app.query_one(&Query::by_test_id("btn")).expect("button");
    // Layout box x 0..100; the translate paints it at x 150..250.
    assert_eq!(
        element.bounds.origin.x, 150.0,
        "query bounds must include the translate: {:?}",
        element.bounds
    );
    assert_eq!(element.bounds.origin.y, 0.0);
    assert_eq!(element.bounds.size, Size::new(100.0, 40.0));
}

#[test]
fn query_bounds_match_the_painted_box_for_scale() {
    let clicks = Rc::new(Cell::new(0_u32));
    let Some(mut app) = app(
        Size::new(400.0, 300.0),
        div().class(cls("w-[400px] h-[300px]")).child(button(
            "btn",
            "w-[100px] h-[40px] scale-50",
            &clicks,
        )),
    ) else {
        return;
    };
    let element = app.query_one(&Query::by_test_id("btn")).expect("button");
    // scale-50 shrinks around the center: the painted box spans x 25..75,
    // y 10..30.
    assert_eq!(
        element.bounds.origin.x, 25.0,
        "query bounds must include the scale: {:?}",
        element.bounds
    );
    assert_eq!(element.bounds.origin.y, 10.0);
    assert_eq!(element.bounds.size, Size::new(50.0, 20.0));
}

#[test]
fn query_bounds_are_the_aabb_for_rotate() {
    let clicks = Rc::new(Cell::new(0_u32));
    let Some(mut app) = app(
        Size::new(400.0, 300.0),
        div().class(cls("w-[400px] h-[300px]")).child(button(
            "btn",
            "absolute left-[100px] top-[100px] w-[100px] h-[40px] rotate-90",
            &clicks,
        )),
    ) else {
        return;
    };
    let element = app.query_one(&Query::by_test_id("btn")).expect("button");
    // Rotated 90 degrees around the center (150, 120) the box paints as
    // x 130..170, y 70..170.
    assert_eq!(
        element.bounds.origin.x, 130.0,
        "query bounds must be the rotated AABB: {:?}",
        element.bounds
    );
    assert_eq!(element.bounds.origin.y, 70.0);
    assert_eq!(element.bounds.size, Size::new(40.0, 100.0));
}

#[test]
fn query_bounds_include_transformed_ancestors() {
    let clicks = Rc::new(Cell::new(0_u32));
    let Some(mut app) = app(
        Size::new(400.0, 300.0),
        div()
            .class(cls("w-[400px] h-[300px] translate-x-[150px]"))
            .child(button("btn", "w-[100px] h-[40px]", &clicks)),
    ) else {
        return;
    };
    let element = app.query_one(&Query::by_test_id("btn")).expect("button");
    assert_eq!(
        element.bounds.origin.x, 150.0,
        "the ancestor translate must shift the child's query bounds: {:?}",
        element.bounds
    );
}

#[test]
fn click_by_query_hits_a_translated_button() {
    let clicks = Rc::new(Cell::new(0_u32));
    let Some(mut app) = app(
        Size::new(400.0, 300.0),
        div().class(cls("w-[400px] h-[300px]")).child(button(
            "btn",
            "w-[100px] h-[40px] translate-x-[150px]",
            &clicks,
        )),
    ) else {
        return;
    };
    app.click(Query::by_test_id("btn")).expect("click by query");
    assert_eq!(
        clicks.get(),
        1,
        "a query click must land on the painted position"
    );
}

#[test]
fn click_by_query_works_inside_a_translated_scroller() {
    let clicks = Rc::new(Cell::new(0_u32));
    let Some(mut app) = app(
        Size::new(500.0, 300.0),
        div().class(cls("w-[500px] h-[300px]")).child(
            div()
                .class(cls(
                    "w-[300px] h-[100px] overflow-y-auto translate-x-[150px]",
                ))
                .child(button("btn", "w-[100px] h-[40px]", &clicks)),
        ),
    ) else {
        return;
    };
    app.click(Query::by_test_id("btn")).expect("click by query");
    assert_eq!(
        clicks.get(),
        1,
        "the clip check must map the point into the transformed scroller"
    );
}

#[test]
fn query_bounds_combine_transform_with_scroll() {
    let clicks = Rc::new(Cell::new(0_u32));
    let Some(mut app) = app(
        Size::new(400.0, 300.0),
        div().class(cls("w-[400px] h-[300px]")).child(
            div()
                .class(cls("w-[200px] h-[100px] overflow-y-auto"))
                .test_id("scroller")
                .child(div().class(cls("h-[300px]")).child(button(
                    "btn",
                    "w-[100px] h-[40px] translate-x-[50px]",
                    &clicks,
                ))),
        ),
    ) else {
        return;
    };
    app.scroll(Query::by_test_id("scroller"), 0.0, 30.0)
        .expect("scroll");
    let element = app.query_one(&Query::by_test_id("btn")).expect("button");
    // Layout y 0..40 inside the content, scrolled up by 30 and translated
    // right by 50: painted x 50..150, y -30..10.
    assert_eq!(
        element.bounds.origin.x, 50.0,
        "translate must compose with scroll: {:?}",
        element.bounds
    );
    assert_eq!(element.bounds.origin.y, -30.0);
}

#[test]
fn a11y_bounds_settle_at_the_final_position_after_a_transform_transition() {
    let moved = signal(false);
    let clicks = Rc::new(Cell::new(0_u32));
    let Some(mut app) = app(
        Size::new(400.0, 300.0),
        div().class(cls("w-[400px] h-[300px]")).child(
            div()
                .class(cls(
                    "w-[100px] h-[40px] transition-transform duration-200 ease-linear",
                ))
                .class_if(moved, cls("translate-x-[150px]"))
                .test_id("box")
                .role(AccessRole::Button)
                .on(Event::Click, {
                    let clicks = clicks.clone();
                    move |_cx| clicks.set(clicks.get() + 1)
                }),
        ),
    ) else {
        return;
    };
    let query = Query::by_test_id("box");
    let before = app.query_one(&query).expect("box").bounds;
    assert_eq!(before.origin.x, 0.0);

    moved.set(true);
    // The first frame resolves the new style and starts the transition.
    app.advance_time(Duration::ZERO).expect("start transition");
    // Mid-transition the query bounds follow the animated transform.
    app.advance_time(Duration::from_millis(100)).expect("frame");
    let mid = app.query_one(&query).expect("box").bounds;
    assert!(
        mid.origin.x > 0.0 && mid.origin.x < 150.0,
        "mid-transition bounds must follow the animation: {mid:?}"
    );

    // After the transition settles, the bounds end on the final position.
    app.advance_time(Duration::from_millis(200)).expect("frame");
    let after = app.query_one(&query).expect("box").bounds;
    assert_eq!(
        after.origin.x, 150.0,
        "settled bounds must reach the final position: {after:?}"
    );
    app.advance_time(Duration::from_millis(50)).expect("frame");
    let settled = app.query_one(&query).expect("box").bounds;
    assert_eq!(
        settled.origin.x, 150.0,
        "the settled position must persist: {settled:?}"
    );
}
