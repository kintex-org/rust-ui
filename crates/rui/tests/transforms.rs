//! End-to-end tests for transform-aware pointer hit-testing through the real
//! headless pipeline: real Taffy layout, real Parley text shaping, and the
//! virtual clock of [`HeadlessApp`]. The tests skip when no wgpu adapter is
//! available, unless `CI` or `RUI_REQUIRE_GPU` is set, in which case a missing
//! adapter fails the test.
//!
//! Hit-testing inverse-transforms the pointer point, so transformed elements
//! receive pointer events at their painted position. Published bounds
//! (`NodeRef::bounds`, `TreeHandle::bounds`, accessibility bounds) deliberately
//! stay layout-based (plus scroll offsets): primitives such as the slider
//! position thumbs with paint-time transforms while their logic reads layout
//! bounds, and tests assert layout geometry through queries. Pointer targets
//! derived from published bounds therefore land at the untransformed position
//! for transformed elements; dispatch pointer events at explicit points to
//! hit the painted position.

use std::cell::Cell;
use std::rc::Rc;

use rui::access::AccessRole;
use rui::events::Event;
use rui::geom::{Point, Size};
use rui::style::{Class, Theme, parse_class};
use rui::test::HeadlessApp;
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
