//! End-to-end overlay tests through the real headless pipeline: real Taffy
//! layout, real Parley text shaping, the real wgpu renderer, and the virtual
//! clock of [`HeadlessApp`]. The tests skip when no wgpu adapter is available,
//! unless `CI` or `RUI_REQUIRE_GPU` is set, in which case a missing adapter
//! fails the test.

use std::time::Duration;

use rui::access::AccessRole;
use rui::events::Event;
use rui::geom::{Point, Rect, Size};
use rui::overlay::{Align, Portal, Side};
use rui::primitives::popper::{Arrow, ArrowProps};
use rui::primitives::text_input::{TextInput, TextInputProps};
use rui::primitives::virtual_list::VirtualList;
use rui::reactive::signal;
use rui::scene::Image;
use rui::style::{Class, Position as CssPosition, Theme, parse_class};
use rui::test::{HeadlessApp, Query};
use rui::tree::NodeId;
use rui::view::{NodeRef, Presence, Show, View, div};

fn app(size: Size, scale: f32, root: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(size, scale, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless overlay test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless overlay test: {error}");
            None
        }
    }
}

fn cls(source: &str) -> Class {
    parse_class(source, &Theme::default())
        .unwrap_or_else(|diagnostics| panic!("parse failed for `{source}`: {diagnostics:?}"))
}

fn find(app: &HeadlessApp, test_id: &str) -> Option<NodeId> {
    app.tree()
        .nodes()
        .find(|node| node.test_id() == Some(test_id))
        .map(|node| node.id())
}

fn bounds(app: &HeadlessApp, test_id: &str) -> Rect {
    let id = find(app, test_id).unwrap_or_else(|| panic!("missing node `{test_id}`"));
    app.tree().node(id).expect("live node").bounds()
}

fn pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
    let offset = ((y * image.width + x) * 4) as usize;
    image.data[offset..offset + 4]
        .try_into()
        .expect("pixel inside image")
}

fn settle(app: &mut HeadlessApp) {
    for _ in 0..10 {
        let rendered = app
            .advance_time(Duration::from_millis(16))
            .expect("advance");
        if rendered == 0 && !app.needs_frame() {
            break;
        }
    }
    assert!(!app.needs_frame(), "app settles");
}

fn solid_quads(app: &HeadlessApp, predicate: impl Fn(Size) -> bool) -> Vec<Rect> {
    fn map_rect(acc: rui::geom::Affine, rect: Rect) -> Rect {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for corner in [
            rect.origin,
            Point::new(rect.origin.x + rect.size.width, rect.origin.y),
            Point::new(rect.origin.x, rect.origin.y + rect.size.height),
            Point::new(
                rect.origin.x + rect.size.width,
                rect.origin.y + rect.size.height,
            ),
        ] {
            let mapped = acc.transform_point(corner);
            min_x = min_x.min(mapped.x);
            min_y = min_y.min(mapped.y);
            max_x = max_x.max(mapped.x);
            max_y = max_y.max(mapped.y);
        }
        Rect::new(min_x, min_y, max_x - min_x, max_y - min_y)
    }
    fn walk(
        layer: &rui::scene::Layer,
        acc: rui::geom::Affine,
        predicate: &impl Fn(Size) -> bool,
        out: &mut Vec<Rect>,
    ) {
        let acc = layer.transform.then(acc);
        for item in &layer.items {
            match item {
                rui::scene::SceneItem::Quad(quad) => {
                    if matches!(quad.fill, rui::scene::Brush::Solid(_)) && predicate(quad.rect.size)
                    {
                        out.push(map_rect(acc, quad.rect));
                    }
                }
                rui::scene::SceneItem::Layer(nested) => walk(nested, acc, predicate, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for layer in app.scene().layers() {
        walk(layer, rui::geom::Affine::IDENTITY, &predicate, &mut out);
    }
    out
}

fn assert_near(got: [u8; 4], expected: [u8; 4], tolerance: u8, what: &str) {
    for (channel, (got, expected)) in got.into_iter().zip(expected).enumerate() {
        let diff = (i16::from(got) - i16::from(expected)).unsigned_abs() as u8;
        assert!(
            diff <= tolerance,
            "{what}: channel {channel} differs: got {got:?}, expected {expected:?}"
        );
    }
}

#[test]
fn popover_anchors_to_node_with_bounds_and_pixels() {
    let anchor_ref = NodeRef::new();
    let root = div()
        .class(cls("relative w-[320px] h-[240px] bg-[#ffffff]"))
        .child(
            div()
                .role(AccessRole::Button)
                .test_id("anchor")
                .class(cls(
                    "absolute left-[40px] top-[30px] w-[80px] h-[30px] bg-[#ff0000]",
                ))
                .node_ref(anchor_ref.clone()),
        )
        .child(
            Portal::new()
                .anchor(anchor_ref)
                .side(Side::Bottom)
                .align(Align::Start)
                .offset(4.0)
                .test_id("pop")
                .class(cls("w-[120px] h-[40px] bg-[#0000ff]")),
        );
    let Some(mut app) = app(Size::new(320.0, 240.0), 1.0, root) else {
        return;
    };
    let pop = bounds(&app, "pop");
    assert!(
        (pop.origin.x - 40.0).abs() < 0.01
            && (pop.origin.y - 64.0).abs() < 0.01
            && (pop.size.width - 120.0).abs() < 0.01
            && (pop.size.height - 40.0).abs() < 0.01,
        "unexpected popover bounds: {pop:?}"
    );
    let image = app.screenshot().expect("screenshot");
    assert_near(
        pixel(&image, 100, 84),
        [0, 0, 255, 255],
        2,
        "popover center",
    );
    assert_near(pixel(&image, 10, 10), [255, 255, 255, 255], 2, "background");
}

#[test]
fn popover_flips_at_window_edge() {
    let anchor_ref = NodeRef::new();
    let root = div()
        .class(cls("relative w-[320px] h-[240px] bg-[#ffffff]"))
        .child(
            div()
                .role(AccessRole::Button)
                .test_id("anchor")
                .class(cls(
                    "absolute left-[40px] top-[200px] w-[80px] h-[20px] bg-[#ff0000]",
                ))
                .node_ref(anchor_ref.clone()),
        )
        .child(
            Portal::new()
                .anchor(anchor_ref)
                .side(Side::Bottom)
                .align(Align::Start)
                .offset(4.0)
                .test_id("pop")
                .class(cls("w-[120px] h-[40px] bg-[#0000ff]")),
        );
    let Some(mut app) = app(Size::new(320.0, 240.0), 1.0, root) else {
        return;
    };
    let pop_id = find(&app, "pop").expect("popover");
    let pop = app.tree().node(pop_id).unwrap().bounds();
    assert!(
        (pop.origin.x - 40.0).abs() < 0.01 && (pop.origin.y - 156.0).abs() < 0.01,
        "flipped popover should sit above the anchor: {pop:?}"
    );
    let side = app
        .tree()
        .node(pop_id)
        .unwrap()
        .attributes()
        .into_iter()
        .find(|(key, _)| key.as_ref() == "data-side")
        .map(|(_, value)| value.to_string());
    assert_eq!(side.as_deref(), Some("top"));
    let image = app.screenshot().expect("screenshot");
    assert_near(
        pixel(&image, 100, 176),
        [0, 0, 255, 255],
        2,
        "flipped popover",
    );
}

#[test]
fn popover_follows_scrolled_anchor() {
    let anchor_ref = NodeRef::new();
    let scroll_ref = NodeRef::new();
    let root = div()
        .class(cls("relative w-[320px] h-[240px] bg-[#ffffff]"))
        .child(
            div()
                .test_id("scroll")
                .class(cls(
                    "absolute left-[40px] top-[20px] w-[120px] h-[80px] overflow-y-auto",
                ))
                .node_ref(scroll_ref.clone())
                .child(
                    div()
                        .role(AccessRole::Button)
                        .test_id("anchor")
                        .class(cls("w-[80px] h-[30px] bg-[#ff0000]"))
                        .node_ref(anchor_ref.clone()),
                )
                .child(div().class(cls("w-[80px] h-[200px]"))),
        )
        .child(
            Portal::new()
                .anchor(anchor_ref)
                .side(Side::Bottom)
                .align(Align::Start)
                .offset(0.0)
                .test_id("pop")
                .class(cls("w-[100px] h-[30px] bg-[#0000ff]")),
        );
    let Some(mut app) = app(Size::new(320.0, 240.0), 1.0, root) else {
        return;
    };
    let pop = bounds(&app, "pop");
    assert!(
        (pop.origin.x - 40.0).abs() < 0.01 && (pop.origin.y - 50.0).abs() < 0.01,
        "initial popover position: {pop:?}"
    );

    let scroll = app
        .tree()
        .node(scroll_ref.id().expect("scroll bound"))
        .unwrap()
        .id();
    app.tree_mut()
        .set_scroll_offset(scroll, Point::new(0.0, 30.0));
    app.advance_time(Duration::from_millis(16)).expect("frame");
    assert!(
        app.tree().scroll_offset(scroll).y > 0.0,
        "anchor container scrolled"
    );
    let pop = bounds(&app, "pop");
    assert!(
        (pop.origin.x - 40.0).abs() < 0.01 && (pop.origin.y - 20.0).abs() < 0.01,
        "popover follows the scrolled anchor: {pop:?}"
    );
    let image = app.screenshot().expect("screenshot");
    assert_near(
        pixel(&image, 80, 30),
        [0, 0, 255, 255],
        2,
        "scrolled popover",
    );
}

#[test]
fn arrow_resolves_fixed_insets_relative_to_window_with_pixels() {
    let anchor = Rect::new(100.0, 100.0, 80.0, 32.0);
    let root = div()
        .class(cls("relative w-[400px] h-[300px] bg-[#ffffff]"))
        .child(
            Portal::new()
                .anchor(anchor)
                .side(Side::Bottom)
                .align(Align::Start)
                .offset(4.0)
                .arrow(Size::new(10.0, 6.0))
                .test_id("pop")
                .class(cls("w-[120px] h-[40px] bg-[#0000ff]"))
                .child(Arrow(
                    ArrowProps::builder()
                        .size(Size::new(10.0, 6.0))
                        .class(cls("bg-[#00ff00]"))
                        .test_id("arrow")
                        .build(),
                )),
        );
    let Some(mut app) = app(Size::new(400.0, 300.0), 1.0, root) else {
        return;
    };
    let pop_id = find(&app, "pop").expect("popover");
    let pop_node = app.tree().node(pop_id).unwrap();
    assert_eq!(pop_node.computed_style().position, CssPosition::Fixed);
    let pop = pop_node.bounds();
    assert!(
        (pop.origin.x - 100.0).abs() < 0.01 && (pop.origin.y - 136.0).abs() < 0.01,
        "unexpected popover bounds: {pop:?}"
    );
    let arrow_id = find(&app, "arrow").expect("arrow");
    let arrow_node = app.tree().node(arrow_id).unwrap();
    assert_eq!(arrow_node.computed_style().position, CssPosition::Fixed);
    let arrow = arrow_node.bounds();
    assert!(
        (arrow.origin.x - 135.0).abs() < 0.01
            && (arrow.origin.y - 136.0).abs() < 0.01
            && (arrow.size.width - 10.0).abs() < 0.01
            && (arrow.size.height - 6.0).abs() < 0.01,
        "fixed arrow is resolved relative to the window, not the fixed parent: {arrow:?}"
    );
    let image = app.screenshot().expect("screenshot");
    assert_near(pixel(&image, 140, 139), [0, 255, 0, 255], 2, "arrow pixel");
    assert_near(
        pixel(&image, 110, 160),
        [0, 0, 255, 255],
        2,
        "content pixel",
    );
}

#[test]
fn modal_with_backdrop_centers_content_closes_and_restores_focus() {
    let open = signal(false);
    let trigger_open = open;
    let dismiss_open = open;
    let root = div()
        .class(cls("relative w-[320px] h-[240px] bg-[#ffffff]"))
        .child(
            div()
                .role(AccessRole::Button)
                .test_id("trigger")
                .class(cls(
                    "absolute left-[10px] top-[10px] w-[80px] h-[30px] bg-[#0000ff]",
                ))
                .on(Event::Press, move |_cx| trigger_open.set(true)),
        )
        .child(Show::new(
            open,
            move || {
                Portal::new()
                    .modal(true)
                    .test_id("modal")
                    .role(AccessRole::Dialog)
                    .class(cls(
                        "fixed inset-0 flex items-center justify-center bg-black/50 pointer-events-none",
                    ))
                    .on_dismiss(move |_reason| dismiss_open.set(false))
                    .child(
                        div()
                            .test_id("panel")
                            .class(cls(
                                "w-[200px] h-[100px] bg-[#ffffff] pointer-events-auto flex items-center justify-center",
                            ))
                            .child(
                                div()
                                    .role(AccessRole::Button)
                                    .test_id("modal-btn")
                                    .class(cls("w-[80px] h-[30px] bg-[#ff0000]")),
                            ),
                    )
            },
            div,
        ));
    let Some(mut app) = app(Size::new(320.0, 240.0), 1.0, root) else {
        return;
    };
    app.click(Query::by_test_id("trigger"))
        .expect("click trigger");
    app.advance_time(Duration::ZERO).expect("mount frame");
    assert!(find(&app, "modal").is_some(), "modal opened");
    let panel = bounds(&app, "panel");
    assert!(
        (panel.origin.x - 60.0).abs() < 0.01
            && (panel.origin.y - 70.0).abs() < 0.01
            && (panel.size.width - 200.0).abs() < 0.01
            && (panel.size.height - 100.0).abs() < 0.01,
        "modal panel is centered: {panel:?}"
    );
    let image = app.screenshot().expect("screenshot");
    assert_near(pixel(&image, 5, 5), [128, 128, 128, 255], 4, "backdrop");
    assert_near(pixel(&image, 65, 75), [255, 255, 255, 255], 2, "panel");
    assert_near(pixel(&image, 160, 120), [255, 0, 0, 255], 2, "modal button");

    app.click(Point::new(5.0, 5.0)).expect("click beside panel");
    app.advance_time(Duration::ZERO).expect("close frame");
    assert!(find(&app, "modal").is_none(), "outside click closes modal");
    let trigger = find(&app, "trigger").expect("trigger");
    assert_eq!(
        app.tree().focus().focused(),
        Some(trigger),
        "closing returns focus to the trigger"
    );

    app.click(Query::by_test_id("trigger")).expect("reopen");
    app.advance_time(Duration::ZERO).expect("mount frame");
    assert!(find(&app, "modal").is_some());
    app.key("Escape").expect("escape");
    app.advance_time(Duration::ZERO).expect("close frame");
    assert!(find(&app, "modal").is_none(), "Escape closes modal");
    assert_eq!(
        app.tree().focus().focused(),
        Some(trigger),
        "Escape returns focus to the trigger"
    );
}

#[test]
fn centered_alignment_settles_with_half_pixels() {
    for scale in [1.0_f32, 1.5] {
        let root = div().class(cls("w-[320px] h-[240px]")).child(
            Portal::new()
                .anchor(Rect::new(100.5, 100.5, 80.0, 32.0))
                .side(Side::Bottom)
                .align(Align::Center)
                .test_id("pop")
                .class(cls("w-[120px] h-[40px]")),
        );
        let Some(mut app) = app(Size::new(320.0, 240.0), scale, root) else {
            return;
        };
        let mut frames = 0;
        for _ in 0..12 {
            let rendered = app
                .advance_time(Duration::from_millis(16))
                .expect("advance");
            frames += rendered;
            if rendered == 0 {
                break;
            }
        }
        assert!(
            frames <= 4,
            "half-pixel centering at scale {scale} did not settle: {frames} frames"
        );
        assert!(
            !app.needs_frame(),
            "half-pixel centering at scale {scale} still requests frames"
        );
        let extra = app
            .advance_time(Duration::from_secs(1))
            .expect("idle advance");
        assert_eq!(
            extra, 0,
            "half-pixel centering at scale {scale} keeps rendering frames"
        );
        let pop = bounds(&app, "pop");
        assert!(
            (pop.origin.x - 80.5).abs() < 0.01 && (pop.origin.y - 132.5).abs() < 0.01,
            "unexpected centered bounds at scale {scale}: {pop:?}"
        );
    }
}

#[test]
fn presence_fades_overlay_in_and_out() {
    let open = signal(false);
    let root = div()
        .class(cls("w-[240px] h-[160px] bg-[#ffffff]"))
        .child(Presence::new(open, move || {
            let open = open;
            Portal::new()
                .anchor(Rect::new(80.0, 60.0, 20.0, 20.0))
                .side(Side::Bottom)
                .test_id("layer")
                .class(move || {
                    if open.get() {
                        cls("w-[80px] h-[40px] bg-[#ff0000] transition-opacity duration-100 ease-linear opacity-100")
                    } else {
                        cls("w-[80px] h-[40px] bg-[#ff0000] transition-opacity duration-100 ease-linear opacity-0")
                    }
                })
        }));
    let Some(mut app) = app(Size::new(240.0, 160.0), 1.0, root) else {
        return;
    };
    assert!(find(&app, "layer").is_none());
    let image = app.screenshot().expect("screenshot");
    assert_near(
        pixel(&image, 120, 100),
        [255, 255, 255, 255],
        2,
        "initially empty",
    );

    open.set(true);
    app.advance_time(Duration::from_millis(16))
        .expect("show frame");
    assert!(find(&app, "layer").is_some(), "layer shown");
    let image = app.screenshot().expect("screenshot");
    assert_near(pixel(&image, 120, 100), [255, 0, 0, 255], 2, "shown layer");

    open.set(false);
    app.advance_time(Duration::from_millis(16))
        .expect("exit start");
    assert!(
        find(&app, "layer").is_some(),
        "exiting layer stays mounted during the fade"
    );
    assert!(
        find(&app, "layer").is_some_and(|id| app.tree().node(id).is_some()),
        "exiting layer node stays alive"
    );
    app.advance_time(Duration::from_millis(50))
        .expect("mid fade");
    let image = app.screenshot().expect("screenshot");
    let mid = pixel(&image, 120, 100);
    assert!(
        mid[0] > 200 && mid[1] > 80 && mid[1] < 200 && mid[2] > 80 && mid[2] < 200,
        "mid-fade pixel should blend red over white, got {mid:?}"
    );
    for _ in 0..12 {
        app.advance_time(Duration::from_millis(16))
            .expect("advance");
        if find(&app, "layer").is_none() {
            break;
        }
    }
    assert!(find(&app, "layer").is_none(), "exiting layer is removed");
    let image = app.screenshot().expect("screenshot");
    assert_near(
        pixel(&image, 120, 100),
        [255, 255, 255, 255],
        2,
        "faded out",
    );
    assert!(app.animations_idle(), "exit animation finished");
    assert!(!app.needs_frame(), "tree settles after the fade");
}

#[test]
fn select_popover_virtual_list_scrolls_focuses_row_and_returns_focus() {
    let open = signal(false);
    let trigger_open = open;
    let dismiss_open = open;
    let root = div()
        .class(cls("relative w-[320px] h-[240px] bg-[#ffffff]"))
        .child(
            div()
                .role(AccessRole::Button)
                .test_id("trigger")
                .class(cls(
                    "absolute left-[20px] top-[20px] w-[100px] h-[30px] bg-[#ff0000]",
                ))
                .on(Event::Press, move |_cx| trigger_open.set(true)),
        )
        .child(Show::new(
            open,
            move || {
                let items: Vec<usize> = (0..40).collect();
                Portal::new()
                    .anchor(Rect::new(20.0, 50.0, 100.0, 30.0))
                    .side(Side::Bottom)
                    .align(Align::Start)
                    .offset(0.0)
                    .test_id("pop")
                    .class(cls("w-[160px] h-[140px] bg-[#ffffff]"))
                    .auto_focus(true)
                    .restore_focus(true)
                    .trap_focus(false)
                    .dismiss_on_outside_pointer(false)
                    .on_dismiss(move |_reason| dismiss_open.set(false))
                    .child(
                        VirtualList::new(
                            items,
                            |item| *item,
                            |item, _index| {
                                div()
                                    .role(AccessRole::Option)
                                    .test_id(format!("row-{item}"))
                                    .class(cls("w-[140px] h-[28px]"))
                                    .child(rui::view::text(format!("Row {item}")))
                            },
                        )
                        .row_height(28.0)
                        .overscan(2)
                        .role(AccessRole::ListBox)
                        .label("Options")
                        .class(cls("w-[160px] h-[140px]")),
                    )
            },
            div,
        ));
    let Some(mut app) = app(Size::new(320.0, 240.0), 1.0, root) else {
        return;
    };
    let trigger_id = find(&app, "trigger").expect("trigger");
    app.click(Query::by_test_id("trigger"))
        .expect("open popover");
    app.advance_time(Duration::ZERO).expect("mount frame");
    settle(&mut app);
    assert!(find(&app, "pop").is_some(), "popover opened");
    let list = app
        .tree()
        .nodes()
        .find(|node| {
            node.attributes()
                .iter()
                .any(|(name, _)| name.as_ref() == "data-virtual-list")
        })
        .map(|node| node.id())
        .expect("virtual list container");
    assert_eq!(app.tree().scroll_offset(list), Point::ZERO);

    let pop_center = bounds(&app, "pop").center();
    app.scroll(pop_center, 0.0, 180.0).expect("scroll list");
    settle(&mut app);
    assert!(
        app.tree().scroll_offset(list).y > 0.0,
        "virtual list scrolled: {:?}",
        app.tree().scroll_offset(list)
    );

    let focused_before = app.tree().focus().focused();
    app.click(pop_center).expect("focus visible row");
    let focused_row = app.tree().focus().focused().expect("a row receives focus");
    assert_ne!(
        Some(focused_row),
        focused_before,
        "clicking a scrolled-in row moves focus"
    );
    let row_test_id = app
        .tree()
        .node(focused_row)
        .and_then(|node| node.test_id().map(str::to_string))
        .expect("focused row has a test id");
    assert!(
        row_test_id.starts_with("row-"),
        "focused node is a virtual list row: {row_test_id}"
    );
    let row_index: usize = row_test_id
        .strip_prefix("row-")
        .and_then(|value| value.parse().ok())
        .expect("row index");
    assert!(row_index > 0, "the focused row changed after scrolling");

    app.key("Escape").expect("close popover");
    app.advance_time(Duration::ZERO).expect("close frame");
    settle(&mut app);
    assert!(find(&app, "pop").is_none(), "Escape closes the popover");
    assert_eq!(
        app.tree().focus().focused(),
        Some(trigger_id),
        "closing returns focus to the trigger"
    );
}

#[test]
fn popover_anchor_in_scroll_area_is_not_clipped_by_overflow_hidden() {
    let anchor_ref = NodeRef::new();
    let scroll_ref = NodeRef::new();
    let root = div()
        .class(cls("relative w-[320px] h-[240px] bg-[#ffffff]"))
        .child(
            div()
                .test_id("scroll")
                .class(cls(
                    "absolute left-[20px] top-[20px] w-[160px] h-[80px] overflow-y-auto overflow-x-hidden",
                ))
                .node_ref(scroll_ref)
                .child(div().class(cls("w-[160px] h-[40px]")))
                .child(
                    div()
                        .role(AccessRole::Button)
                        .test_id("anchor")
                        .class(cls("w-[80px] h-[30px] bg-[#ff0000]"))
                        .node_ref(anchor_ref.clone()),
                )
                .child(div().class(cls("w-[160px] h-[200px]"))),
        )
        .child(
            Portal::new()
                .anchor(anchor_ref)
                .side(Side::Bottom)
                .align(Align::Start)
                .offset(4.0)
                .test_id("pop")
                .class(cls("w-[120px] h-[40px] bg-[#0000ff]")),
        );
    let Some(mut app) = app(Size::new(320.0, 240.0), 1.0, root) else {
        return;
    };
    let anchor = bounds(&app, "anchor");
    let pop = bounds(&app, "pop");
    assert!(
        (anchor.origin.y - 60.0).abs() < 0.01
            && (pop.origin.y - (anchor.bottom() + 4.0)).abs() < 0.01,
        "popover sits below the anchor: {anchor:?} {pop:?}"
    );
    assert!(
        pop.bottom() > 100.0,
        "popover extends past the scroll container clip: {pop:?}"
    );
    let image = app.screenshot().expect("screenshot");
    assert_near(
        pixel(&image, 40, 75),
        [255, 0, 0, 255],
        2,
        "anchor inside scroll area",
    );
    assert_near(
        pixel(&image, 80, 114),
        [0, 0, 255, 255],
        2,
        "popover below the overflow-hidden scroll container",
    );
    assert_near(
        pixel(&image, 80, 130),
        [0, 0, 255, 255],
        2,
        "popover bottom outside the scroll container",
    );
}

#[test]
fn dialog_text_field_shows_caret_and_settles_to_blink_only() {
    let open = signal(false);
    let trigger_open = open;
    let dismiss_open = open;
    let root = div()
        .class(cls("relative w-[320px] h-[240px] bg-[#ffffff]"))
        .child(
            div()
                .role(AccessRole::Button)
                .test_id("trigger")
                .class(cls(
                    "absolute left-[20px] top-[20px] w-[100px] h-[30px] bg-[#ff0000]",
                ))
                .on(Event::Press, move |_cx| trigger_open.set(true)),
        )
        .child(Show::new(
            open,
            move || {
                Portal::new()
                    .modal(true)
                    .test_id("dialog")
                    .role(AccessRole::Dialog)
                    .class(cls(
                        "fixed inset-0 flex items-center justify-center bg-black/50",
                    ))
                    .on_dismiss(move |_reason| dismiss_open.set(false))
                    .child(
                        div()
                            .test_id("panel")
                            .class(cls(
                                "w-[240px] h-[100px] bg-[#ffffff] flex items-center justify-center",
                            ))
                            .child(TextInput(
                                TextInputProps::builder()
                                    .test_id("field")
                                    .class(cls("w-[180px] h-[32px] bg-[#ffffff]"))
                                    .build(),
                            )),
                    )
            },
            div,
        ));
    let Some(mut app) = app(Size::new(320.0, 240.0), 1.0, root) else {
        return;
    };
    app.click(Query::by_test_id("trigger"))
        .expect("open dialog");
    app.advance_time(Duration::ZERO).expect("mount frame");
    settle(&mut app);
    assert!(find(&app, "dialog").is_some(), "dialog opened");
    let field_id = find(&app, "field").expect("field");
    let field_center = app.tree().node(field_id).unwrap().bounds().center();
    app.click(field_center).expect("focus field");
    app.type_text("hello").expect("type text");
    settle(&mut app);

    let value = app
        .tree()
        .node(field_id)
        .and_then(|node| node.editor())
        .map(|editor| editor.borrow().text().to_string())
        .unwrap_or_default();
    assert_eq!(value, "hello", "typed text reached the field");
    let field_bounds = app.tree().node(field_id).unwrap().bounds();
    let carets: Vec<Rect> = solid_quads(&app, |size| size.width <= 2.0 && size.height >= 8.0);
    assert_eq!(carets.len(), 1, "a single caret is painted in the dialog");
    let caret = carets[0];
    assert!(
        caret.origin.x >= field_bounds.left() - 0.01
            && caret.origin.x <= field_bounds.right() + 0.01
            && caret.origin.y >= field_bounds.top() - 0.01
            && caret.origin.y <= field_bounds.bottom() + 0.01,
        "caret {caret:?} lies inside the field {field_bounds:?}"
    );
    assert!(
        !app.needs_frame(),
        "dialog with a focused text field settles after typing"
    );
    let wakeup = app.next_wakeup().expect("caret blink wakeup");
    assert!(
        wakeup > app.now(),
        "only the blink wakeup remains: {wakeup:?}"
    );
    let base = app.frames();
    let rendered = app
        .advance_time(Duration::from_millis(16))
        .expect("idle advance");
    assert_eq!(rendered, 0, "no extra frames before the blink wakeup");
    assert_eq!(app.frames(), base);
    assert!(!app.needs_frame());
}

#[test]
fn overlay_text_input_owns_caret_and_ime_area_until_close() {
    let open = signal(false);
    let root = div()
        .class(cls("relative w-[320px] h-[240px] bg-[#ffffff]"))
        .child(TextInput(
            TextInputProps::builder()
                .test_id("main-field")
                .class(cls(
                    "absolute left-[10px] top-[10px] w-[120px] h-[32px] bg-[#ffffff]",
                ))
                .build(),
        ))
        .child(Show::new(
            open,
            move || {
                Portal::new()
                    .anchor(Rect::new(180.0, 150.0, 120.0, 32.0))
                    .side(Side::Bottom)
                    .auto_focus(true)
                    .restore_focus(true)
                    .trap_focus(false)
                    .dismiss_on_outside_pointer(false)
                    .child(TextInput(
                        TextInputProps::builder()
                            .test_id("overlay-field")
                            .class(cls("w-[120px] h-[32px] bg-[#ffffff]"))
                            .build(),
                    ))
            },
            div,
        ));
    let Some(mut app) = app(Size::new(320.0, 240.0), 1.0, root) else {
        return;
    };
    let main_id = find(&app, "main-field").expect("main field");
    app.click(Query::by_test_id("main-field"))
        .expect("focus main field");
    app.type_text("main").expect("type in main field");
    settle(&mut app);
    let main_bounds = bounds(&app, "main-field");
    let main_area = app.ime_area().expect("main IME area");

    open.set(true);
    app.advance_time(Duration::ZERO).expect("open overlay");
    settle(&mut app);
    let overlay_id = find(&app, "overlay-field").expect("overlay field");
    assert_eq!(app.tree().focus().focused(), Some(overlay_id));
    app.click(bounds(&app, "overlay-field").center())
        .expect("focus overlay field");
    app.type_text("overlay").expect("type in overlay field");
    settle(&mut app);
    let overlay_bounds = bounds(&app, "overlay-field");
    let overlay_area = app.ime_area().expect("overlay IME area");
    let inside = |area: Rect, field: Rect| {
        area.left() >= field.left() - 0.01
            && area.right() <= field.right() + 0.01
            && area.top() >= field.top() - 0.01
            && area.bottom() <= field.bottom() + 0.01
    };
    assert!(inside(overlay_area, overlay_bounds));
    assert_ne!(overlay_area, main_area);

    let before = solid_quads(&app, |size| size.width <= 2.0 && size.height >= 8.0);
    assert_eq!(before.len(), 1, "the overlay field paints one caret");
    let wakeup = app.next_wakeup().expect("caret blink wakeup");
    let delay = wakeup.saturating_duration_since(app.now());
    let base = app.frames();
    let rendered = app
        .advance_time(delay + Duration::from_millis(1))
        .expect("advance to caret blink");
    assert!(rendered > 0, "the blink wakeup renders a frame");
    assert!(app.frames() > base);
    let after = solid_quads(&app, |size| size.width <= 2.0 && size.height >= 8.0);
    assert_ne!(before.len(), after.len(), "virtual time toggles the caret");

    open.set(false);
    app.advance_time(Duration::ZERO).expect("close overlay");
    settle(&mut app);
    assert!(find(&app, "overlay-field").is_none());
    assert_eq!(app.tree().focus().focused(), Some(main_id));
    let restored_area = app.ime_area().expect("restored main IME area");
    assert!(inside(restored_area, main_bounds));
}

#[test]
fn dialog_backdrop_blur_softens_the_main_surface() {
    let root = div()
        .class(cls("relative w-[200px] h-[200px]"))
        .child(div().class(cls(
            "absolute top-0 left-0 w-[100px] h-[200px] bg-[#ff0000]",
        )))
        .child(div().class(cls(
            "absolute top-0 left-[100px] w-[100px] h-[200px] bg-[#0000ff]",
        )))
        .child(
            Portal::new()
                .modal(true)
                .test_id("dialog")
                .role(AccessRole::Dialog)
                .class(cls(
                    "fixed left-[40px] top-[50px] w-[120px] h-[100px] backdrop-blur-md",
                )),
        );
    let Some(mut app) = app(Size::new(200.0, 200.0), 1.0, root) else {
        return;
    };
    assert!(find(&app, "dialog").is_some(), "dialog layer mounted");
    let image = app.screenshot().expect("screenshot");
    let center = pixel(&image, 100, 100);
    assert!(
        center[0] > 40 && center[2] > 40,
        "backdrop-blur softens the red/blue edge below the dialog, got {center:?}"
    );
    let left = pixel(&image, 60, 100);
    assert!(
        left[0] > 240 && left[2] < 30,
        "far left inside the blur stays red, got {left:?}"
    );
    let right = pixel(&image, 140, 100);
    assert!(
        right[2] > 240 && right[0] < 30,
        "far right inside the blur stays blue, got {right:?}"
    );
    assert_eq!(
        pixel(&image, 99, 20),
        [255, 0, 0, 255],
        "main surface above the dialog stays sharp on the left"
    );
    assert_eq!(
        pixel(&image, 101, 20),
        [0, 0, 255, 255],
        "main surface above the dialog stays sharp on the right"
    );
}

/// Regression: queries must also capture overlay content that hangs below the
/// overlay root (menus, dialogs, popovers, toasts). Before the fix,
/// `HeadlessApp::collect_visible` only traversed the document roots, so open
/// overlays were invisible to `Query`.
#[test]
fn queries_reach_overlay_content() {
    let root = div().child(
        Portal::new()
            .test_id("overlay-layer")
            .role(AccessRole::Dialog)
            .class(cls("fixed left-[10px] top-[10px] w-[80px] h-[40px]"))
            .child(
                div()
                    .test_id("overlay-child")
                    .class(cls("w-[40px] h-[20px]")),
            ),
    );
    let Some(mut app) = app(Size::new(200.0, 200.0), 1.0, root) else {
        return;
    };
    let _ = app.screenshot().expect("frame");
    let layer = app
        .query_one(&Query::by_test_id("overlay-layer"))
        .expect("overlay layer is queryable");
    assert_eq!(layer.role, AccessRole::Dialog);
    assert!(
        layer.bounds.size.width > 0.0,
        "overlay layer has bounds: {:?}",
        layer.bounds
    );
    let child = app
        .query_one(&Query::by_test_id("overlay-child"))
        .expect("overlay child is queryable");
    assert!(child.bounds.size.width > 0.0);
}

#[test]
fn presence_exit_of_out_of_flow_layers_keeps_layout_consistent() {
    // Regression: removing a Presence subtree whose layers are out of flow
    // (fixed) freed their Taffy slots while a live node's hoisted-child list
    // still referenced them, and the next frame panicked in collect_output
    // with "invalid SlotMap key used". Two transitioning portals closing
    // together reproduced it.
    let open = signal(true);
    let state = move || if open.get() { "open" } else { "closed" };
    let root = div()
        .class(cls("relative w-[320px] h-[240px]"))
        .child(Presence::new(open, move || {
            Portal::new()
                .test_id("backdrop")
                .class(cls(
                    "fixed inset-0 transition-opacity duration-200 opacity-100 data-[state=closed]:opacity-0",
                ))
                .attr("data-state", state)
        }))
        .child(Presence::new(open, move || {
            Portal::new()
                .modal(true)
                .test_id("panel-layer")
                .class(cls(
                    "fixed inset-0 flex items-center justify-center transition-opacity duration-200 opacity-100 data-[state=closed]:opacity-0",
                ))
                .attr("data-state", state)
                .child(div().test_id("panel").class(cls("h-[100px] w-[200px] bg-[#ffffff]")))
        }));
    let Some(mut app) = app(Size::new(320.0, 240.0), 1.0, root) else {
        return;
    };
    assert!(find(&app, "panel").is_some(), "panel mounted");

    // Closing runs the exit over two frames: the warmup frame, then the frame
    // that removes the subtree once the 200 ms fade has finished.
    open.set(false);
    app.advance_time(Duration::ZERO).expect("warmup frame");
    app.advance_time(Duration::from_millis(500))
        .expect("removal frame must not panic");
    assert!(
        find(&app, "panel").is_none(),
        "panel removed after the exit"
    );
    assert!(
        find(&app, "backdrop").is_none(),
        "backdrop removed after the exit"
    );
    // The surviving tree still lays out and paints.
    let image = app.screenshot().expect("screenshot after removal");
    assert_eq!((image.width, image.height), (320, 240));
}
