//! Headless integration tests for text fields inside scroll containers:
//! click/drag hit-testing after scrolling, IME area tracking, keyboard focus
//! routing, and minimal caret scrolling across scrollable ancestors.

use std::time::Duration;

use rui::core::geom::{Point, Rect, Size};
use rui::core::tree::NodeId;
use rui::core::view::{View, div};
use rui::primitives::scroll_area::{
    Root as ScrollRoot, RootProps as ScrollRootProps, Scrollbar, ScrollbarOrientation,
    ScrollbarProps, Thumb, ThumbProps, Viewport, ViewportProps,
};
use rui::primitives::text_area::{TextArea, TextAreaProps};
use rui::primitives::text_input::{TextInput, TextInputProps, TextPlatform};
use rui::test::{Element, HeadlessApp, Query};
use rui::{parse_class, view};

fn class(source: &str) -> rui::style::Class {
    parse_class(source, &rui::style::Theme::default()).expect("valid test class")
}

fn app(view: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(240.0, 160.0), 1.0, view) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless test: {error}");
            None
        }
    }
}

fn scroll_area(content: impl View, viewport_height: f32) -> impl View {
    let root_class = class("relative w-[200px] h-[100px]");
    let viewport_class = class(&format!("w-[180px] h-[{viewport_height}px]"));
    let track_class = class("absolute top-0 right-0 w-[20px] h-[100px]");
    ScrollRoot(
        ScrollRootProps::builder()
            .class(root_class)
            .child(Viewport(
                ViewportProps::builder()
                    .class(viewport_class)
                    .child(content)
                    .build(),
            ))
            .child(Scrollbar(
                ScrollbarProps::builder()
                    .orientation(ScrollbarOrientation::Vertical)
                    .class(track_class)
                    .child(Thumb(ThumbProps::builder().build()))
                    .build(),
            ))
            .build(),
    )
}

fn field_view() -> impl View {
    TextInput(
        TextInputProps::builder()
            .class(class("w-[170px] h-[24px]"))
            .test_id("field")
            .default_value("abcdefghij")
            .platform(TextPlatform::Linux)
            .build(),
    )
}

fn field_app(spacer: f32) -> Option<HeadlessApp> {
    let content = div()
        .class(class("w-[180px] h-[600px]"))
        .child(div().class(class(&format!("w-[180px] h-[{spacer}px]"))))
        .child(field_view());
    app(scroll_area(content, 100.0))
}

fn element(app: &mut HeadlessApp) -> Element {
    app.query_one(&Query::by_test_id("field"))
        .expect("field exists")
}

fn value(app: &mut HeadlessApp) -> String {
    element(app).value.unwrap_or_default()
}

fn viewport_nodes(app: &HeadlessApp) -> Vec<(NodeId, Rect)> {
    app.tree()
        .nodes()
        .filter(|node| {
            node.attributes()
                .iter()
                .any(|(name, _)| name == "data-scroll-area-viewport")
        })
        .map(|node| {
            let id = node.id();
            let bounds = app
                .tree()
                .handle()
                .bounds(id)
                .expect("published viewport bounds");
            (id, bounds)
        })
        .collect()
}

fn viewport_node(app: &HeadlessApp) -> NodeId {
    viewport_nodes(app)
        .into_iter()
        .next()
        .map(|(id, _)| id)
        .expect("viewport node")
}

fn scroll_offset(app: &HeadlessApp, node: NodeId) -> Point {
    app.tree().scroll_offset(node)
}

/// Builds a text-area fixture with a fixed-height content box, a top spacer,
/// and a field of the given height or auto height.
fn area_app(top: f32, field_class: &str) -> Option<HeadlessApp> {
    let content = div()
        .class(class("w-[180px] h-[600px]"))
        .child(div().class(class(&format!("w-[180px] h-[{top}px]"))))
        .child(TextArea(
            TextAreaProps::builder()
                .class(class(field_class))
                .test_id("field")
                .platform(TextPlatform::Linux)
                .build(),
        ));
    app(scroll_area(content, 100.0))
}

#[test]
fn click_and_drag_selection_in_scrolled_scroll_area_hit_the_right_character() {
    let Some(mut reference) = field_app(0.0) else {
        return;
    };
    let Some(mut scrolled) = field_app(150.0) else {
        return;
    };
    let reference_bounds = element(&mut reference).bounds;
    let viewport = viewport_node(&scrolled);
    scrolled
        .scroll(Point::new(50.0, 85.0), 0.0, 120.0)
        .expect("wheel");
    assert_eq!(scroll_offset(&scrolled, viewport).y, 120.0);
    let scrolled_bounds = element(&mut scrolled).bounds;
    assert!(
        (scrolled_bounds.origin.y - (reference_bounds.origin.y + 150.0 - 120.0)).abs() <= 0.5,
        "the field is visibly shifted by the scroll offset: {scrolled_bounds:?} vs {reference_bounds:?}"
    );

    // Clicking the same local spot selects the same character in both.
    let local = Point::new(30.0, 8.0);
    reference
        .click(Point::new(
            reference_bounds.origin.x + local.x,
            reference_bounds.origin.y + local.y,
        ))
        .expect("click reference field");
    let reference_click = element(&mut reference).text_selection;
    scrolled
        .click(Point::new(
            scrolled_bounds.origin.x + local.x,
            scrolled_bounds.origin.y + local.y,
        ))
        .expect("click scrolled field");
    let scrolled_click = element(&mut scrolled).text_selection;
    let (anchor, focus) = reference_click.expect("click positions the caret");
    assert!(
        focus > 0 && focus < 10 && anchor == focus,
        "the click lands on a middle character, got {reference_click:?}"
    );
    assert_eq!(
        scrolled_click, reference_click,
        "clicking the scrolled field selects the same character"
    );

    // Dragging selects the same byte range in both coordinate systems.
    let drag_start = Point::new(6.0, 8.0);
    let drag_end = Point::new(55.0, 8.0);
    reference
        .drag(
            Point::new(
                reference_bounds.origin.x + drag_start.x,
                reference_bounds.origin.y + drag_start.y,
            ),
            Point::new(
                reference_bounds.origin.x + drag_end.x,
                reference_bounds.origin.y + drag_end.y,
            ),
        )
        .expect("drag reference field");
    let reference_drag = element(&mut reference).text_selection;
    scrolled
        .drag(
            Point::new(
                scrolled_bounds.origin.x + drag_start.x,
                scrolled_bounds.origin.y + drag_start.y,
            ),
            Point::new(
                scrolled_bounds.origin.x + drag_end.x,
                scrolled_bounds.origin.y + drag_end.y,
            ),
        )
        .expect("drag scrolled field");
    let scrolled_drag = element(&mut scrolled).text_selection;
    let drag = reference_drag.expect("drag selects text");
    let (start, end) = (drag.0.min(drag.1), drag.0.max(drag.1));
    assert!(
        end > start,
        "the drag selects a non-empty range, got {reference_drag:?}"
    );
    assert_eq!(
        scrolled_drag, reference_drag,
        "dragging in the scrolled field selects the same characters"
    );
}

#[test]
fn ime_area_follows_wheel_scroll_and_accessibility_bounds_update() {
    let Some(mut app) = field_app(150.0) else {
        return;
    };
    let viewport = viewport_node(&app);
    app.scroll(Point::new(50.0, 85.0), 0.0, 120.0)
        .expect("wheel");
    let bounds = element(&mut app).bounds;
    app.click(Point::new(
        bounds.origin.x + bounds.size.width / 2.0,
        bounds.origin.y + bounds.size.height / 2.0,
    ))
    .expect("click field");
    app.type_text("hello").expect("type");
    app.key("end").expect("end");
    let field_before = element(&mut app);
    let field_node = NodeId(field_before.id);
    let ime_before = app.ime_area().expect("ime area while focused");
    assert!(
        ime_before.size.width <= 2.0,
        "the ime area is a thin caret rect: {ime_before:?}"
    );
    let handle_before = app
        .tree()
        .handle()
        .bounds(field_node)
        .expect("published field bounds");
    assert!(
        (field_before.bounds.origin.y - handle_before.origin.y).abs() <= 0.5,
        "accessibility bounds agree with the published bounds"
    );

    // Wheel scroll further down over a point outside the field.
    app.scroll(Point::new(50.0, 85.0), 0.0, 20.0)
        .expect("wheel");
    assert_eq!(scroll_offset(&app, viewport).y, 140.0);
    let field_after = element(&mut app);
    let handle_after = app
        .tree()
        .handle()
        .bounds(field_node)
        .expect("published field bounds");
    let ime_after = app.ime_area().expect("ime area after scroll");
    assert!(
        ((field_before.bounds.origin.y - field_after.bounds.origin.y) - 20.0).abs() <= 0.5,
        "the field moved up by the wheel delta: {:?} vs {:?}",
        field_before.bounds,
        field_after.bounds
    );
    assert!(
        (field_after.bounds.origin.y - handle_after.origin.y).abs() <= 0.5,
        "accessibility bounds follow the wheel scroll: {:?} vs {:?}",
        field_after.bounds,
        handle_after
    );
    assert!(
        ((ime_before.origin.y - ime_after.origin.y) - 20.0).abs() <= 1.0
            && (ime_before.origin.x - ime_after.origin.x).abs() <= 0.5,
        "the IME area follows the wheel scroll: {ime_before:?} vs {ime_after:?}"
    );
}

#[test]
fn arrows_and_space_in_focused_text_input_do_not_scroll() {
    let Some(mut app) = field_app(150.0) else {
        return;
    };
    let viewport = viewport_node(&app);
    app.scroll(Point::new(50.0, 85.0), 0.0, 120.0)
        .expect("wheel");
    let bounds = element(&mut app).bounds;
    app.click(Point::new(bounds.origin.x + 5.0, bounds.origin.y + 8.0))
        .expect("click field");
    app.type_text("hello").expect("type");
    let before = value(&mut app);
    assert!(before.contains("hello"), "typed text is in the field");
    let offset_before = scroll_offset(&app, viewport);
    assert_eq!(offset_before, Point::new(0.0, 120.0));
    for key in ["arrowleft", "arrowright", "arrowup", "arrowdown"] {
        app.key(key).expect("arrow");
        assert_eq!(value(&mut app), before, "{key} moves only the caret");
        assert_eq!(
            scroll_offset(&app, viewport),
            offset_before,
            "{key} in the focused field must not scroll"
        );
    }
    app.key("Space").expect("space");
    let with_space = value(&mut app);
    assert_eq!(
        with_space.len(),
        before.len() + 1,
        "Space inserts one character into the field"
    );
    assert_eq!(
        with_space.replace(' ', ""),
        before,
        "Space goes to the field at the caret"
    );
    assert_eq!(
        scroll_offset(&app, viewport),
        offset_before,
        "Space in the focused field must not scroll"
    );
}

#[test]
fn arrows_and_space_in_focused_text_area_do_not_scroll() {
    let Some(mut app) = area_app(150.0, "w-[170px] h-[80px]") else {
        return;
    };
    let viewport = viewport_node(&app);
    app.scroll(Point::new(50.0, 85.0), 0.0, 120.0)
        .expect("wheel");
    let bounds = element(&mut app).bounds;
    app.click(Point::new(bounds.origin.x + 5.0, bounds.origin.y + 8.0))
        .expect("click area");
    app.type_text("hello").expect("type");
    let offset_before = scroll_offset(&app, viewport);
    for key in ["arrowleft", "arrowright", "arrowup", "arrowdown"] {
        app.key(key).expect("arrow");
        assert_eq!(value(&mut app), "hello", "arrow key moves only the caret");
        assert_eq!(
            scroll_offset(&app, viewport),
            offset_before,
            "{key} in the focused text area must not scroll"
        );
    }
    app.key("Space").expect("space");
    assert_eq!(value(&mut app), "hello ", "Space goes to the text area");
    assert_eq!(
        scroll_offset(&app, viewport),
        offset_before,
        "Space in the focused text area must not scroll"
    );
}

#[test]
fn typing_scrolls_caret_into_view_minimally_and_wheel_is_not_undone() {
    let Some(mut app) = area_app(20.0, "w-[160px]") else {
        return;
    };
    let viewport = viewport_node(&app);
    let bounds = element(&mut app).bounds;
    app.click(Point::new(bounds.origin.x + 5.0, bounds.origin.y + 8.0))
        .expect("click area");
    assert_eq!(scroll_offset(&app, viewport).y, 0.0);

    let mut last_offset_y = 0.0_f32;
    let mut last_ime_y: Option<f32> = None;
    let mut line_advance: Option<f32> = None;
    for line in 0..9 {
        if line > 0 {
            app.key("enter").expect("newline");
        }
        app.type_text(format!("line {line}")).expect("type");
        let offset_y = scroll_offset(&app, viewport).y;
        let ime = app.ime_area().expect("ime area while typing");
        let viewport_bounds = viewport_nodes(&app)[0].1;
        if line == 1
            && let Some(previous) = last_ime_y
        {
            let advance = ime.origin.y - previous;
            assert!(advance > 0.0, "the caret moved to the next line: {advance}");
            line_advance = Some(advance);
        }
        if line <= 1 {
            assert_eq!(
                offset_y, 0.0,
                "no scrolling while the caret is already visible"
            );
        }
        if offset_y > last_offset_y {
            if let Some(advance) = line_advance {
                let delta = offset_y - last_offset_y;
                assert!(
                    delta <= advance + 2.0,
                    "scrolls minimally by one line: delta {delta} vs line advance {advance}"
                );
            }
        } else {
            assert_eq!(
                offset_y, last_offset_y,
                "the offset only changes when the caret leaves the viewport"
            );
        }
        assert!(
            ime.origin.y >= viewport_bounds.origin.y - 1.0
                && ime.origin.y + ime.size.height
                    <= viewport_bounds.origin.y + viewport_bounds.size.height + 1.0,
            "the caret stays inside the scroll viewport: {ime:?} vs {viewport_bounds:?}"
        );
        last_offset_y = offset_y;
        last_ime_y = Some(ime.origin.y);
    }
    assert!(
        last_offset_y > 0.0,
        "typing beyond the viewport scrolled the container"
    );

    // A later wheel scroll must not be undone by frames without caret movement.
    app.scroll(Point::new(50.0, 85.0), 0.0, 200.0)
        .expect("wheel");
    let after_wheel = scroll_offset(&app, viewport).y;
    assert!(
        after_wheel > last_offset_y,
        "the wheel scrolls further: {after_wheel} vs {last_offset_y}"
    );
    app.advance_time(Duration::from_millis(50)).unwrap();
    assert_eq!(
        scroll_offset(&app, viewport).y,
        after_wheel,
        "a frame without caret movement keeps the wheel offset"
    );
    app.advance_time(Duration::from_millis(600)).unwrap();
    assert_eq!(
        scroll_offset(&app, viewport).y,
        after_wheel,
        "caret blinking does not undo the wheel scroll"
    );

    // The next caret movement brings the caret back into view.
    app.key("arrowup").expect("move caret");
    let after_move = scroll_offset(&app, viewport).y;
    assert!(
        after_move < after_wheel,
        "caret movement scrolls the wheel offset back: {after_move} vs {after_wheel}"
    );
    let ime = app.ime_area().expect("ime area after caret move");
    let viewport_bounds = viewport_nodes(&app)[0].1;
    assert!(
        ime.origin.y >= viewport_bounds.origin.y - 1.0
            && ime.origin.y + ime.size.height
                <= viewport_bounds.origin.y + viewport_bounds.size.height + 1.0,
        "the moved caret is visible again: {ime:?} vs {viewport_bounds:?}"
    );
}

#[test]
fn typing_scrolls_caret_into_view_in_all_scrollable_ancestors() {
    let inner_content = div().class(class("w-[160px] h-[500px]")).child(TextArea(
        TextAreaProps::builder()
            .class(class("w-[150px] h-[220px]"))
            .test_id("field")
            .platform(TextPlatform::Linux)
            .build(),
    ));
    let inner = ScrollRoot(
        ScrollRootProps::builder()
            .class(class("relative w-[180px] h-[150px]"))
            .child(Viewport(
                ViewportProps::builder()
                    .class(class("w-[165px] h-[150px]"))
                    .child(inner_content)
                    .build(),
            ))
            .build(),
    );
    let outer_content = div()
        .class(class("w-[180px] h-[600px]"))
        .child(inner)
        .child(div().class(class("w-[180px] h-[200px]")));
    let Some(mut app) = app(scroll_area(outer_content, 100.0)) else {
        return;
    };
    let bounds = element(&mut app).bounds;
    app.click(Point::new(bounds.origin.x + 5.0, bounds.origin.y + 8.0))
        .expect("click area");
    for line in 0..14 {
        if line > 0 {
            app.key("enter").expect("newline");
        }
        app.type_text(format!("line {line}")).expect("type");
        let viewports = viewport_nodes(&app);
        let outer = viewports
            .iter()
            .find(|(_, rect)| (rect.size.height - 100.0).abs() < 1.0)
            .copied()
            .expect("outer viewport");
        let inner = viewports
            .iter()
            .find(|(_, rect)| (rect.size.height - 150.0).abs() < 1.0)
            .copied()
            .expect("inner viewport");
        if scroll_offset(&app, inner.0).y > 0.0 && scroll_offset(&app, outer.0).y > 0.0 {
            break;
        }
    }
    let viewports = viewport_nodes(&app);
    let outer = viewports
        .iter()
        .find(|(_, rect)| (rect.size.height - 100.0).abs() < 1.0)
        .copied()
        .expect("outer viewport");
    let inner = viewports
        .iter()
        .find(|(_, rect)| (rect.size.height - 150.0).abs() < 1.0)
        .copied()
        .expect("inner viewport");
    assert!(
        scroll_offset(&app, inner.0).y > 0.0,
        "the inner scroll container scrolled to the caret"
    );
    assert!(
        scroll_offset(&app, outer.0).y > 0.0,
        "the outer scroll container scrolled to the caret"
    );
    let ime = app.ime_area().expect("ime area");
    assert!(
        ime.origin.y >= outer.1.origin.y - 1.0
            && ime.origin.y + ime.size.height <= outer.1.origin.y + outer.1.size.height + 1.0,
        "the caret is visible in the outer viewport: {ime:?} vs {:?}",
        outer.1
    );
    assert!(
        ime.origin.y >= inner.1.origin.y - 1.0
            && ime.origin.y + ime.size.height <= inner.1.origin.y + inner.1.size.height + 1.0,
        "the caret is visible in the inner viewport: {ime:?} vs {:?}",
        inner.1
    );
}

#[test]
fn view_macro_field_inside_scroll_area_keeps_space_in_the_field() {
    let Some(mut app) = app(scroll_area(
        div()
            .class(class("w-[180px] h-[600px]"))
            .child(view! { <TextInput test_id="field" platform={TextPlatform::Linux} /> }),
        100.0,
    )) else {
        return;
    };
    let viewport = viewport_node(&app);
    app.click(Query::by_test_id("field")).expect("focus field");
    app.type_text("a").expect("type");
    app.key("Space").expect("space");
    assert_eq!(value(&mut app), "a ");
    assert_eq!(
        scroll_offset(&app, viewport),
        Point::ZERO,
        "Space in a view!-built field does not scroll the ScrollArea"
    );
}
