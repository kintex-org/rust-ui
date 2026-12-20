//! End-to-end tests for sticky positioning through the real headless
//! pipeline: Taffy layout, Parley text, wgpu screenshots, hit testing and
//! accessibility bounds. Skipped when no wgpu adapter is available unless
//! `CI` or `RUI_REQUIRE_GPU` is set.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use rui::events::Event;
use rui::geom::{Point, Rect, Size};
use rui::reactive::signal;
use rui::style::{Class, Theme, parse_class};
use rui::test::HeadlessApp;
use rui::tree::NodeId;
use rui::view::{View, div};

fn app(size: Size, root: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(size, 1.0, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless sticky test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless sticky test: {error}");
            None
        }
    }
}

fn cls(source: &str) -> Class {
    parse_class(source, &Theme::default())
        .unwrap_or_else(|diagnostics| panic!("parse failed for `{source}`: {diagnostics:?}"))
}

fn pump(app: &mut HeadlessApp) {
    for _ in 0..8 {
        let rendered = app.advance_time(Duration::ZERO).expect("advance zero");
        if rendered == 0 && !app.needs_frame() {
            break;
        }
    }
}

fn find(app: &HeadlessApp, test_id: &str) -> NodeId {
    app.tree()
        .nodes()
        .find(|node| node.test_id() == Some(test_id))
        .unwrap_or_else(|| panic!("missing node `{test_id}`"))
        .id()
}

fn published(app: &HeadlessApp, id: NodeId) -> Rect {
    app.tree().handle().bounds(id).expect("published bounds")
}

fn raw_layout_bounds(app: &HeadlessApp, id: NodeId) -> Rect {
    app.tree().node(id).expect("live node").bounds()
}

fn set_scroll(app: &mut HeadlessApp, id: NodeId, offset: Point) {
    app.tree_mut().set_scroll_offset(id, offset);
    pump(app);
}

fn scroll_y(app: &HeadlessApp, id: NodeId) -> f32 {
    app.tree().scroll_offset(id).y
}

fn pixel(image: &rui::scene::Image, x: u32, y: u32) -> [u8; 4] {
    let offset = ((y * image.width + x) * 4) as usize;
    image.data[offset..offset + 4]
        .try_into()
        .expect("pixel inside image")
}

/// Vertical scroll container (200x100) with a 220px wrapper containing a
/// 40px spacer, the sticky header, a 160px body, and a 200px next section.
/// Header flow top is 40, wrapper bottom is 220.
fn vertical_view(header_extra: &str) -> impl View {
    let header_class = format!(
        "sticky top-0 {} h-[20px] w-[200px] bg-red-500",
        header_extra
    );
    div()
        .class(cls("w-[200px] h-[100px] overflow-y-auto"))
        .test_id("scroll")
        .child(
            div()
                .class(cls("w-[200px] h-[220px]"))
                .test_id("wrapper")
                .child(div().class(cls("h-[40px] w-[200px] bg-green-500")))
                .child(div().class(cls(&header_class)).test_id("header"))
                .child(
                    div()
                        .class(cls("h-[160px] w-[200px] bg-blue-500"))
                        .test_id("body"),
                ),
        )
        .child(
            div()
                .class(cls("h-[200px] w-[200px] bg-green-500"))
                .test_id("next"),
        )
}

#[test]
fn header_holds_at_top_zero_and_returns_to_flow_position() {
    let Some(mut app) = app(Size::new(200.0, 160.0), vertical_view("")) else {
        return;
    };
    let scroll = find(&app, "scroll");
    let header = find(&app, "header");
    assert_eq!(published(&app, header).origin.y, 40.0);

    set_scroll(&mut app, scroll, Point::new(0.0, 60.0));
    assert_eq!(scroll_y(&app, scroll), 60.0);
    assert_eq!(
        published(&app, header).origin.y,
        0.0,
        "header holds at top-0"
    );
    assert_eq!(published(&app, header).size.height, 20.0);

    set_scroll(&mut app, scroll, Point::new(0.0, 150.0));
    assert_eq!(published(&app, header).origin.y, 0.0);

    set_scroll(&mut app, scroll, Point::new(0.0, 0.0));
    assert_eq!(
        published(&app, header).origin.y,
        40.0,
        "header returns to its flow position at scroll zero"
    );
}

#[test]
fn header_holds_at_top_four_and_returns_to_flow_position() {
    let Some(mut app) = app(Size::new(200.0, 160.0), vertical_view("top-4")) else {
        return;
    };
    let scroll = find(&app, "scroll");
    let header = find(&app, "header");
    // Flow top 40 is already below the 16px inset: no shift yet.
    assert_eq!(published(&app, header).origin.y, 40.0);

    set_scroll(&mut app, scroll, Point::new(0.0, 20.0));
    assert_eq!(published(&app, header).origin.y, 20.0);
    set_scroll(&mut app, scroll, Point::new(0.0, 50.0));
    assert_eq!(
        published(&app, header).origin.y,
        16.0,
        "header holds at top-4"
    );
    set_scroll(&mut app, scroll, Point::new(0.0, 150.0));
    assert_eq!(published(&app, header).origin.y, 16.0);
    set_scroll(&mut app, scroll, Point::new(0.0, 0.0));
    assert_eq!(published(&app, header).origin.y, 40.0);
}

#[test]
fn next_section_pushes_sticky_header_around_handover() {
    let Some(mut app) = app(Size::new(200.0, 160.0), vertical_view("")) else {
        return;
    };
    let scroll = find(&app, "scroll");
    let header = find(&app, "header");
    // Wrapper content box ends at 220. Header height 20, flow top 40:
    // it holds at 0 until scroll 200, then moves up by one pixel per pixel.
    for (offset, expected_top) in [
        (190.0, 0.0),
        (200.0, 0.0),
        (201.0, -1.0),
        (210.0, -10.0),
        (220.0, -20.0),
    ] {
        set_scroll(&mut app, scroll, Point::new(0.0, offset));
        assert_eq!(
            published(&app, header).origin.y,
            expected_top,
            "header top after scrolling {offset}"
        );
    }
}

#[test]
fn next_section_pushes_top_four_header_around_handover() {
    let Some(mut app) = app(Size::new(200.0, 160.0), vertical_view("top-4")) else {
        return;
    };
    let scroll = find(&app, "scroll");
    let header = find(&app, "header");
    // top-4 holds at 16 until wrapper bottom (220 - scroll) equals header
    // bottom (16 + 20 = 36): scroll = 184.
    for (offset, expected_top) in [(180.0, 16.0), (184.0, 16.0), (185.0, 15.0), (190.0, 10.0)] {
        set_scroll(&mut app, scroll, Point::new(0.0, offset));
        assert_eq!(
            published(&app, header).origin.y,
            expected_top,
            "header top after scrolling {offset}"
        );
    }
}

#[test]
fn sticky_bottom_zero_pins_footer_and_releases() {
    let view = div()
        .class(cls("w-[200px] h-[100px] overflow-y-auto"))
        .test_id("scroll")
        .child(
            div()
                .class(cls("w-[200px] h-[300px]"))
                .child(div().class(cls("h-[200px] w-[200px] bg-green-500")))
                .child(
                    div()
                        .class(cls("sticky bottom-0 h-[20px] w-[200px] bg-red-500"))
                        .test_id("footer"),
                )
                .child(div().class(cls("h-[80px] w-[200px] bg-blue-500"))),
        );
    let Some(mut app) = app(Size::new(200.0, 160.0), view) else {
        return;
    };
    let scroll = find(&app, "scroll");
    let footer = find(&app, "footer");
    // Footer flow box is 200..220; the 100px viewport puts its bottom edge at
    // 100, so it shifts up to 80..100.
    assert_eq!(published(&app, footer).origin.y, 80.0);
    set_scroll(&mut app, scroll, Point::new(0.0, 50.0));
    assert_eq!(published(&app, footer).origin.y, 80.0);
    set_scroll(&mut app, scroll, Point::new(0.0, 150.0));
    assert_eq!(
        published(&app, footer).origin.y,
        50.0,
        "footer releases once its flow position fits the bottom edge"
    );
    set_scroll(&mut app, scroll, Point::new(0.0, 0.0));
    assert_eq!(published(&app, footer).origin.y, 80.0);
}

#[test]
fn sticky_left_zero_holds_while_scrolling_horizontally() {
    let view = div()
        .class(cls("w-[100px] h-[50px] overflow-x-auto overflow-y-hidden"))
        .test_id("scroll")
        .child(
            div()
                .class(cls("flex w-[220px] h-[50px]"))
                .child(div().class(cls("w-[40px] h-[50px] shrink-0 bg-green-500")))
                .child(
                    div()
                        .class(cls("sticky left-0 w-[20px] h-[50px] shrink-0 bg-red-500"))
                        .test_id("header"),
                )
                .child(div().class(cls("w-[160px] h-[50px] shrink-0 bg-blue-500"))),
        );
    let Some(mut app) = app(Size::new(200.0, 160.0), view) else {
        return;
    };
    let scroll = find(&app, "scroll");
    let header = find(&app, "header");
    assert_eq!(published(&app, header).origin.x, 40.0);
    set_scroll(&mut app, scroll, Point::new(50.0, 0.0));
    assert_eq!(
        published(&app, header).origin.x,
        0.0,
        "header holds at left-0"
    );
    set_scroll(&mut app, scroll, Point::new(100.0, 0.0));
    assert_eq!(published(&app, header).origin.x, 0.0);
    set_scroll(&mut app, scroll, Point::new(0.0, 0.0));
    assert_eq!(published(&app, header).origin.x, 40.0);
}

#[test]
fn top_wins_when_top_and_bottom_conflict() {
    let view = div()
        .class(cls("w-[200px] h-[100px] overflow-y-auto"))
        .test_id("scroll")
        .child(
            div()
                .class(cls("w-[200px] h-[200px]"))
                .child(
                    div()
                        .class(cls("sticky top-8 bottom-0 h-[80px] w-[200px] bg-red-500"))
                        .test_id("header"),
                )
                .child(div().class(cls("h-[120px] w-[200px] bg-blue-500"))),
        );
    let Some(app) = app(Size::new(200.0, 160.0), view) else {
        return;
    };
    let header = find(&app, "header");
    // top-8 wants top 32; bottom-0 would want top <= 20. Top wins.
    assert_eq!(published(&app, header).origin.y, 32.0);
}

#[test]
fn nested_scroll_containers_follow_inner_and_outer_scroll() {
    let view = div()
        .class(cls("w-[200px] h-[100px] overflow-y-auto"))
        .test_id("outer")
        .child(
            div()
                .class(cls("w-[200px] h-[300px]"))
                .child(
                    div()
                        .class(cls("w-[200px] h-[100px] overflow-y-auto"))
                        .test_id("inner")
                        .child(
                            div()
                                .class(cls("w-[200px] h-[300px]"))
                                .child(
                                    div()
                                        .class(cls("sticky top-0 h-[20px] w-[200px] bg-red-500"))
                                        .test_id("header"),
                                )
                                .child(div().class(cls("h-[280px] w-[200px] bg-blue-500"))),
                        ),
                )
                .child(div().class(cls("h-[200px] w-[200px] bg-green-500"))),
        );
    let Some(mut app) = app(Size::new(200.0, 160.0), view) else {
        return;
    };
    let outer = find(&app, "outer");
    let inner = find(&app, "inner");
    let header = find(&app, "header");

    set_scroll(&mut app, inner, Point::new(0.0, 60.0));
    assert_eq!(published(&app, inner).origin.y, 0.0);
    assert_eq!(
        published(&app, header).origin.y,
        0.0,
        "inner sticky holds relative to the inner container"
    );

    set_scroll(&mut app, outer, Point::new(0.0, 40.0));
    assert_eq!(published(&app, inner).origin.y, -40.0);
    assert_eq!(
        published(&app, header).origin.y,
        -40.0,
        "outer scroll moves the inner container and its sticky header together"
    );
    assert_eq!(
        scroll_y(&app, inner),
        60.0,
        "inner offset is unaffected by outer"
    );
    // Relative to the inner container the header still held at zero.
    assert_eq!(
        published(&app, header).origin.y - published(&app, inner).origin.y,
        0.0
    );
}

#[test]
fn sticky_inside_sticky_accounts_for_ancestor_shift() {
    let view = div()
        .class(cls("w-[200px] h-[100px] overflow-y-auto"))
        .test_id("scroll")
        .child(
            div()
                .class(cls("w-[200px] h-[260px]"))
                .child(
                    div()
                        .class(cls("sticky top-0 h-[60px] w-[200px] bg-red-500"))
                        .test_id("outer-sticky")
                        .child(div().class(cls("h-[20px] w-[200px]")))
                        .child(
                            div()
                                .class(cls("sticky top-0 h-[10px] w-[200px] bg-blue-500"))
                                .test_id("inner-sticky"),
                        )
                        .child(div().class(cls("h-[30px] w-[200px] bg-green-500"))),
                )
                .child(div().class(cls("h-[200px] w-[200px] bg-green-500"))),
        );
    let Some(mut app) = app(Size::new(200.0, 160.0), view) else {
        return;
    };
    let scroll = find(&app, "scroll");
    let outer = find(&app, "outer-sticky");
    let inner = find(&app, "inner-sticky");
    set_scroll(&mut app, scroll, Point::new(0.0, 80.0));
    assert_eq!(published(&app, outer).origin.y, 0.0);
    // The inner sticky's flow position is 20 below the outer sticky. It
    // already lies below the inset even after the outer sticky's +80 shift,
    // so it must stay at 20 instead of being pulled to 0.
    assert_eq!(
        published(&app, inner).origin.y,
        20.0,
        "inner sticky takes the outer sticky shift into account"
    );
}

#[test]
fn no_scroll_container_means_no_sticky_shift() {
    let view = div()
        .class(cls("w-[200px] h-[200px]"))
        .test_id("root")
        .child(div().class(cls("h-[40px] w-[200px]")))
        .child(
            div()
                .class(cls("sticky top-0 h-[20px] w-[200px] bg-red-500"))
                .test_id("header"),
        );
    let Some(app) = app(Size::new(200.0, 160.0), view) else {
        return;
    };
    let header = find(&app, "header");
    assert_eq!(published(&app, header).origin.y, 40.0);
}

#[test]
fn clicking_visible_sticky_header_hits_it_and_old_flow_position_hits_content() {
    let clicks = Rc::new(Cell::new(0_u32));
    let body_clicks = Rc::new(Cell::new(0_u32));
    let header_clicks = Rc::clone(&clicks);
    let body_counter = Rc::clone(&body_clicks);
    let view = div()
        .class(cls("w-[200px] h-[100px] overflow-y-auto"))
        .test_id("scroll")
        .child(
            div()
                .class(cls("w-[200px] h-[220px]"))
                .child(div().class(cls("h-[40px] w-[200px] bg-green-500")))
                .child(
                    div()
                        .class(cls("sticky top-0 h-[20px] w-[200px] bg-red-500"))
                        .test_id("header")
                        .on(Event::Click, move |_cx| {
                            header_clicks.set(header_clicks.get() + 1);
                        }),
                )
                .child(
                    div()
                        .class(cls("h-[160px] w-[200px] bg-blue-500"))
                        .test_id("body")
                        .on(Event::Click, move |_cx| {
                            body_counter.set(body_counter.get() + 1);
                        }),
                ),
        );
    let Some(mut app) = app(Size::new(200.0, 160.0), view) else {
        return;
    };
    let scroll = find(&app, "scroll");
    let header = find(&app, "header");
    let body = find(&app, "body");
    set_scroll(&mut app, scroll, Point::new(0.0, 50.0));
    assert_eq!(published(&app, header).origin.y, 0.0);

    let visible_point = Point::new(100.0, 10.0);
    assert_eq!(app.tree().hit_test(visible_point), Some(header));
    app.click(visible_point).expect("click visible header");
    assert_eq!(clicks.get(), 1, "visible shifted header receives the click");

    // At scroll 50 the body occupies window y 10..170; the header's old flow
    // position (y 40..60) is now covered by body content.
    let old_flow_point = Point::new(100.0, 50.0);
    assert_eq!(app.tree().hit_test(old_flow_point), Some(body));
    app.click(old_flow_point).expect("click old flow position");
    assert_eq!(body_clicks.get(), 1, "the content visible there is hit");
    assert_eq!(
        clicks.get(),
        1,
        "the sticky header is not hit at its old flow position"
    );
}

#[test]
fn published_access_and_painted_bounds_agree_for_sticky_header() {
    let view = div()
        .class(cls("w-[200px] h-[100px] overflow-y-auto"))
        .test_id("scroll")
        .child(
            div()
                .class(cls("w-[200px] h-[220px]"))
                .child(
                    div()
                        .class(cls("sticky top-4 h-[20px] w-[200px] bg-red-500"))
                        .test_id("header"),
                )
                .child(div().class(cls("h-[200px] w-[200px] bg-blue-500"))),
        );
    let Some(mut app) = app(Size::new(200.0, 160.0), view) else {
        return;
    };
    let scroll = find(&app, "scroll");
    let header = find(&app, "header");
    // Flow top is 0; top-4 shifts the header to y 16..36 even at scroll 0.
    set_scroll(&mut app, scroll, Point::new(0.0, 20.0));
    let published_rect = published(&app, header);
    assert_eq!(published_rect, Rect::new(0.0, 16.0, 200.0, 20.0));
    assert_eq!(
        app.tree().visual_bounds(header),
        Some(published_rect),
        "visual bounds agree with published bounds"
    );
    let access_rect = app
        .access_map()
        .get(&header)
        .expect("header has access node")
        .bounds;
    assert_eq!(access_rect, published_rect, "access bounds agree");

    let image = app.screenshot().expect("screenshot");
    let header_color = pixel(&image, 100, 20);
    assert_ne!(
        pixel(&image, 100, 8),
        header_color,
        "above the shifted header"
    );
    assert_eq!(
        pixel(&image, 100, 20),
        header_color,
        "inside the header band"
    );
    assert_eq!(
        pixel(&image, 100, 34),
        header_color,
        "near the header bottom"
    );
    assert_ne!(
        pixel(&image, 100, 38),
        header_color,
        "below the shifted header the body shows"
    );
}

#[test]
fn scroll_into_view_of_and_inside_sticky_node_keeps_scroll() {
    let view = div()
        .class(cls("w-[200px] h-[100px] overflow-y-auto"))
        .test_id("scroll")
        .child(
            div()
                .class(cls("w-[200px] h-[220px]"))
                .child(div().class(cls("h-[40px] w-[200px] bg-green-500")))
                .child(
                    div()
                        .class(cls("sticky top-0 h-[20px] w-[200px] bg-red-500"))
                        .test_id("header")
                        .child(
                            div()
                                .class(cls("h-[5px] w-[20px] bg-blue-500"))
                                .test_id("header-child"),
                        ),
                )
                .child(div().class(cls("h-[160px] w-[200px] bg-blue-500"))),
        );
    let Some(mut app) = app(Size::new(200.0, 160.0), view) else {
        return;
    };
    let scroll = find(&app, "scroll");
    let header = find(&app, "header");
    let child = find(&app, "header-child");
    set_scroll(&mut app, scroll, Point::new(0.0, 80.0));
    assert_eq!(scroll_y(&app, scroll), 80.0);
    assert_eq!(published(&app, header).origin.y, 0.0);
    assert_eq!(published(&app, child).origin.y, 0.0);

    app.tree_mut().handle().scroll_into_view(header);
    pump(&mut app);
    assert_eq!(
        scroll_y(&app, scroll),
        80.0,
        "scroll_into_view of the already visible sticky node is a no-op"
    );

    app.tree_mut().handle().scroll_into_view(child);
    pump(&mut app);
    assert_eq!(
        scroll_y(&app, scroll),
        80.0,
        "scroll_into_view of a descendant inside the sticky node is a no-op"
    );
}

#[test]
fn scrolling_does_not_change_layout_bounds_or_sibling_flow_positions() {
    let Some(mut app) = app(Size::new(200.0, 160.0), vertical_view("")) else {
        return;
    };
    let scroll = find(&app, "scroll");
    let header = find(&app, "header");
    let body = find(&app, "body");
    let next = find(&app, "next");
    let header_layout = raw_layout_bounds(&app, header);
    let body_layout = raw_layout_bounds(&app, body);
    let next_layout = raw_layout_bounds(&app, next);

    set_scroll(&mut app, scroll, Point::new(0.0, 80.0));
    assert_eq!(published(&app, header).origin.y, 0.0);
    assert_eq!(raw_layout_bounds(&app, header), header_layout);
    assert_eq!(raw_layout_bounds(&app, body), body_layout);
    assert_eq!(raw_layout_bounds(&app, next), next_layout);
    assert_eq!(
        raw_layout_bounds(&app, body).origin.y,
        header_layout.bottom(),
        "the sticky shift does not reserve or move sibling flow space"
    );
}

#[test]
fn screenshot_shows_content_scrolled_below_opaque_sticky_header() {
    let view = div()
        .class(cls("w-[200px] h-[100px] overflow-y-auto"))
        .test_id("scroll")
        .child(
            div()
                .class(cls("w-[200px] h-[220px]"))
                .child(div().class(cls("h-[40px] w-[200px] bg-green-500")))
                .child(
                    div()
                        .class(cls("sticky top-0 h-[20px] w-[200px] bg-red-500"))
                        .test_id("header"),
                )
                .child(div().class(cls("h-[160px] w-[200px] bg-blue-500"))),
        );
    let Some(mut app) = app(Size::new(200.0, 160.0), view) else {
        return;
    };
    let scroll = find(&app, "scroll");
    let before = app.screenshot().expect("screenshot before scroll");
    let header_before = pixel(&before, 100, 50);
    let green_before = pixel(&before, 100, 10);
    assert_ne!(header_before, green_before);

    set_scroll(&mut app, scroll, Point::new(0.0, 50.0));
    let after = app.screenshot().expect("screenshot after scroll");
    // The blue body now starts at window y 10 and scrolls behind the opaque
    // red header, which stays at y 0..20.
    assert_eq!(
        pixel(&after, 100, 15),
        header_before,
        "the opaque header hides content scrolling below it"
    );
    assert_eq!(
        pixel(&after, 100, 10),
        header_before,
        "content behind the header does not show through"
    );
    assert_ne!(
        pixel(&after, 100, 25),
        header_before,
        "the body is visible below the header"
    );
    assert_ne!(
        pixel(&after, 100, 25),
        green_before,
        "the scrolled body, not the earlier spacer, is below the header"
    );
}

#[test]
fn sticky_paints_above_non_positioned_sibling() {
    let view = div()
        .class(cls("w-[200px] h-[100px] overflow-y-auto"))
        .child(
            div()
                .class(cls("w-[200px] h-[200px]"))
                .child(
                    div()
                        .class(cls("sticky top-8 h-[20px] w-[200px] bg-red-500"))
                        .test_id("header"),
                )
                .child(div().class(cls("h-[200px] w-[200px] bg-blue-500"))),
        );
    let Some(mut app) = app(Size::new(200.0, 160.0), view) else {
        return;
    };
    let header = find(&app, "header");
    assert_eq!(published(&app, header).origin.y, 32.0);
    let image = app.screenshot().expect("screenshot");
    let header_color = pixel(&image, 100, 40);
    let body_color = pixel(&image, 100, 28);
    assert_ne!(header_color, body_color);
    // The body (blue) starts at y 20 and covers y 32..40, but the sticky
    // header is painted above it.
    assert_eq!(
        pixel(&image, 100, 34),
        header_color,
        "sticky header paints above the following sibling"
    );
    assert_eq!(
        pixel(&image, 100, 24),
        body_color,
        "non-overlapped body remains visible"
    );
    assert_eq!(
        app.tree().hit_test(Point::new(100.0, 34.0)),
        Some(header),
        "the sticky header receives the hit above the static sibling"
    );
}

#[test]
fn negative_and_fractional_scroll_offsets_are_stable() {
    let Some(mut app) = app(Size::new(200.0, 160.0), vertical_view("top-4")) else {
        return;
    };
    let scroll = find(&app, "scroll");
    let header = find(&app, "header");

    set_scroll(&mut app, scroll, Point::new(0.0, -40.0));
    assert_eq!(
        scroll_y(&app, scroll),
        0.0,
        "negative scroll clamps to zero"
    );
    assert_eq!(published(&app, header).origin.y, 40.0);

    set_scroll(&mut app, scroll, Point::new(0.0, 50.0));
    assert_eq!(published(&app, header).origin.y, 16.0);

    // At 185.5 the header has just started being pushed away: 14.5.
    set_scroll(&mut app, scroll, Point::new(0.0, 185.5));
    assert_eq!(published(&app, header).origin.y, 14.5);

    set_scroll(&mut app, scroll, Point::new(0.0, 1_000_000.0));
    assert_eq!(scroll_y(&app, scroll), 320.0, "scroll clamps to max");
    let bounds = published(&app, header);
    assert!(bounds.origin.x.is_finite() && bounds.origin.y.is_finite());

    set_scroll(&mut app, scroll, Point::new(0.0, 0.0));
    assert_eq!(published(&app, header).origin.y, 40.0);
}

#[test]
fn hidden_sticky_node_clears_shift_and_returns_when_shown() {
    let visible = signal(true);
    let header_class = move || {
        if visible.get() {
            cls("sticky top-0 h-[20px] w-[200px] bg-red-500")
        } else {
            cls("hidden h-[20px] w-[200px] bg-red-500")
        }
    };
    let view = div()
        .class(cls("w-[200px] h-[100px] overflow-y-auto"))
        .test_id("scroll")
        .child(
            div()
                .class(cls("w-[200px] h-[220px]"))
                .child(div().class(header_class).test_id("header"))
                .child(div().class(cls("h-[200px] w-[200px] bg-blue-500"))),
        );
    let Some(mut app) = app(Size::new(200.0, 160.0), view) else {
        return;
    };
    let scroll = find(&app, "scroll");
    let header = find(&app, "header");
    set_scroll(&mut app, scroll, Point::new(0.0, 80.0));
    assert_eq!(published(&app, header).origin.y, 0.0);
    assert_eq!(app.tree().hit_test(Point::new(100.0, 10.0)), Some(header));

    visible.set(false);
    pump(&mut app);
    assert!(
        app.tree().hit_test(Point::new(100.0, 10.0)) != Some(header),
        "hidden sticky node is not hittable"
    );
    assert!(!app.access_map().contains_key(&header));

    visible.set(true);
    pump(&mut app);
    assert_eq!(published(&app, header).origin.y, 0.0);
    assert_eq!(
        app.tree().hit_test(Point::new(100.0, 10.0)),
        Some(header),
        "showing the node restores its sticky position"
    );
}

#[test]
fn left_wins_when_left_and_right_conflict() {
    let view = div()
        .class(cls("w-[100px] h-[50px] overflow-x-auto overflow-y-hidden"))
        .child(
            div()
                .class(cls("flex w-[200px] h-[50px]"))
                .child(
                    div()
                        .class(cls(
                            "sticky left-8 right-0 w-[80px] h-[50px] shrink-0 bg-red-500",
                        ))
                        .test_id("header"),
                )
                .child(div().class(cls("w-[120px] h-[50px] shrink-0 bg-blue-500"))),
        );
    let Some(app) = app(Size::new(200.0, 160.0), view) else {
        return;
    };
    let header = find(&app, "header");
    // left-8 wants x 32; right-0 would want x <= 20. Left wins.
    assert_eq!(published(&app, header).origin.x, 32.0);
}

#[test]
fn percent_insets_resolve_against_scroll_container() {
    let view = div()
        .class(cls("w-[200px] h-[100px] overflow-y-auto"))
        .test_id("scroll")
        .child(
            div()
                .class(cls("w-[200px] h-[220px]"))
                .child(
                    div()
                        .class(cls("sticky top-[10%] h-[20px] w-[200px] bg-red-500"))
                        .test_id("header"),
                )
                .child(div().class(cls("h-[200px] w-[200px] bg-blue-500"))),
        );
    let Some(mut app) = app(Size::new(200.0, 160.0), view) else {
        return;
    };
    let scroll = find(&app, "scroll");
    let header = find(&app, "header");
    set_scroll(&mut app, scroll, Point::new(0.0, 30.0));
    // 10% of the container padding-box height (100) is 10.
    assert_eq!(published(&app, header).origin.y, 10.0);
}

#[test]
fn sticky_margins_limit_containing_block_travel() {
    let view = div()
        .class(cls("w-[200px] h-[100px] overflow-y-auto"))
        .test_id("scroll")
        .child(
            div()
                .class(cls("flex flex-col w-[200px] h-[250px]"))
                .child(div().class(cls("h-[40px] w-[200px] shrink-0 bg-green-500")))
                .child(
                    div()
                        .class(cls(
                            "sticky top-0 h-[20px] w-[200px] shrink-0 mt-[10px] mb-[20px] bg-red-500",
                        ))
                        .test_id("header"),
                )
                .child(div().class(cls("h-[160px] w-[200px] shrink-0 bg-blue-500"))),
        )
        .child(div().class(cls("h-[200px] w-[200px] bg-green-500")));
    let Some(mut app) = app(Size::new(200.0, 160.0), view) else {
        return;
    };
    let scroll = find(&app, "scroll");
    let header = find(&app, "header");
    // margin-top 10 puts the flow top at 40 + 10 = 50.
    assert_eq!(published(&app, header).origin.y, 50.0);
    set_scroll(&mut app, scroll, Point::new(0.0, 60.0));
    assert_eq!(published(&app, header).origin.y, 0.0);
    // The 20px bottom margin reduces the available travel: the wrapper bottom
    // is at 250 - 211 = 39, so the header's margin box stops at 39.
    set_scroll(&mut app, scroll, Point::new(0.0, 211.0));
    assert_eq!(published(&app, header).origin.y, -1.0);
    set_scroll(&mut app, scroll, Point::new(0.0, 220.0));
    assert_eq!(published(&app, header).origin.y, -10.0);
}

#[test]
fn later_absolute_sibling_paints_above_sticky_and_receives_click() {
    let sticky_clicks = Rc::new(Cell::new(0_u32));
    let absolute_clicks = Rc::new(Cell::new(0_u32));
    let sticky_counter = Rc::clone(&sticky_clicks);
    let absolute_counter = Rc::clone(&absolute_clicks);
    let view = div()
        .class(cls("w-[200px] h-[100px] overflow-y-auto"))
        .child(
            div()
                .class(cls("relative w-[200px] h-[200px]"))
                .child(
                    div()
                        .class(cls("sticky top-0 h-[20px] w-[200px] bg-red-500"))
                        .test_id("sticky")
                        .on(Event::Click, move |_cx| {
                            sticky_counter.set(sticky_counter.get() + 1);
                        }),
                )
                .child(
                    div()
                        .class(cls("absolute top-0 left-0 h-[20px] w-[200px] bg-blue-500"))
                        .test_id("absolute")
                        .on(Event::Click, move |_cx| {
                            absolute_counter.set(absolute_counter.get() + 1);
                        }),
                ),
        );
    let Some(mut app) = app(Size::new(200.0, 160.0), view) else {
        return;
    };
    let sticky = find(&app, "sticky");
    let absolute = find(&app, "absolute");
    let sticky_color = app
        .tree()
        .node(sticky)
        .unwrap()
        .computed_style()
        .background_color
        .to_u8();
    let absolute_color = app
        .tree()
        .node(absolute)
        .unwrap()
        .computed_style()
        .background_color
        .to_u8();
    assert_ne!(sticky_color, absolute_color);
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 100, 10),
        absolute_color,
        "the later absolute sibling paints above the sticky node"
    );
    let point = Point::new(100.0, 10.0);
    assert_eq!(app.tree().hit_test(point), Some(absolute));
    app.click(point).expect("click overlapping point");
    assert_eq!(absolute_clicks.get(), 1);
    assert_eq!(sticky_clicks.get(), 0);
}

#[test]
fn earlier_absolute_sibling_paints_below_sticky() {
    let view = div()
        .class(cls("w-[200px] h-[100px] overflow-y-auto"))
        .child(
            div()
                .class(cls("relative w-[200px] h-[200px]"))
                .child(
                    div()
                        .class(cls("absolute top-0 left-0 h-[20px] w-[200px] bg-blue-500"))
                        .test_id("absolute"),
                )
                .child(
                    div()
                        .class(cls("sticky top-0 h-[20px] w-[200px] bg-red-500"))
                        .test_id("sticky"),
                ),
        );
    let Some(mut app) = app(Size::new(200.0, 160.0), view) else {
        return;
    };
    let sticky = find(&app, "sticky");
    let absolute = find(&app, "absolute");
    let sticky_color = app
        .tree()
        .node(sticky)
        .unwrap()
        .computed_style()
        .background_color
        .to_u8();
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 100, 10),
        sticky_color,
        "the later sticky node paints above the earlier absolute sibling"
    );
    let point = Point::new(100.0, 10.0);
    assert_eq!(app.tree().hit_test(point), Some(sticky));
    assert_ne!(app.tree().hit_test(point), Some(absolute));
}

#[test]
fn paint_order_without_sticky_siblings_is_unchanged() {
    let view = div()
        .class(cls("w-[200px] h-[100px] overflow-y-auto"))
        .child(
            div()
                .class(cls("relative w-[200px] h-[200px]"))
                .child(
                    div()
                        .class(cls("absolute top-0 left-0 h-[20px] w-[200px] bg-blue-500"))
                        .test_id("absolute"),
                )
                .child(
                    div()
                        .class(cls("h-[20px] w-[200px] bg-red-500"))
                        .test_id("static"),
                ),
        );
    let Some(mut app) = app(Size::new(200.0, 160.0), view) else {
        return;
    };
    let absolute = find(&app, "absolute");
    let static_node = find(&app, "static");
    let static_color = app
        .tree()
        .node(static_node)
        .unwrap()
        .computed_style()
        .background_color
        .to_u8();
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 100, 10),
        static_color,
        "without sticky siblings the later static node stays above the absolute node"
    );
    let point = Point::new(100.0, 10.0);
    assert_eq!(app.tree().hit_test(point), Some(static_node));
    assert_ne!(app.tree().hit_test(point), Some(absolute));
}
