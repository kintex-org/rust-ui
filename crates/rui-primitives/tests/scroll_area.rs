//! Headless tests for the ScrollArea primitive with real layout.
//!
//! These tests drive a real [`HeadlessApp`] with Taffy layout, Parley text,
//! and the Wgpu renderer. They are skipped when no GPU adapter is available
//! unless `CI` or `RUI_REQUIRE_GPU` is set.

mod support;

use rui_core::events::{Event, MouseButton, PointerKind, PointerPhase};
use rui_core::geom::{Point, Rect, Size};
use rui_core::reactive::signal;
use rui_core::tree::NodeId;
use rui_core::view::{Show, View, div};
use rui_primitives::scroll_area::{
    Root, RootProps, Scrollbar, ScrollbarOrientation, ScrollbarProps, Thumb, ThumbProps, Viewport,
    ViewportProps,
};
use rui_style::{InlineStyle, Length, Position, Prop as StyleProp};
use rui_test::HeadlessApp;

/// Builds a class from inline style declarations.
fn style_class(f: impl FnOnce(InlineStyle) -> InlineStyle) -> rui_style::Class {
    f(InlineStyle::new()).into_class()
}

/// Finds the first node carrying the given data attribute.
fn find_by_attr(app: &HeadlessApp, name: &str) -> Option<NodeId> {
    app.tree()
        .nodes()
        .find(|node| node.attributes().iter().any(|(n, _)| n == name))
        .map(|node| node.id())
}

/// Returns the bounds of a node from the last frame.
fn bounds_of(app: &HeadlessApp, node: NodeId) -> Rect {
    app.tree().handle().bounds(node).unwrap_or(Rect::ZERO)
}

/// Returns the thumb node id.
fn thumb_node(app: &HeadlessApp) -> NodeId {
    find_by_attr(app, "data-scroll-area-thumb").expect("thumb node")
}

/// Returns the scrollbar track node id.
fn scrollbar_node(app: &HeadlessApp) -> NodeId {
    find_by_attr(app, "data-scroll-area-scrollbar").expect("scrollbar node")
}

/// Returns the viewport node id.
fn viewport_node(app: &HeadlessApp) -> NodeId {
    find_by_attr(app, "data-scroll-area-viewport").expect("viewport node")
}

/// Returns the current scroll offset of the viewport.
fn scroll_offset(app: &HeadlessApp) -> Point {
    app.tree().scroll_offset(viewport_node(app))
}

/// Returns the `data-state` attribute of a node.
fn data_state(app: &HeadlessApp, node: NodeId) -> String {
    app.tree()
        .node(node)
        .and_then(|n| {
            n.attributes()
                .into_iter()
                .find(|(name, _)| name == "data-state")
                .map(|(_, value)| value.into_owned())
        })
        .unwrap_or_default()
}

/// Creates a headless app or returns `None` when no GPU adapter is available.
fn make_app(view: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(200.0, 100.0), 1.0, view) {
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

/// Pumps a single frame. The layout loop in `frame_root_inner` settles
/// reactive updates (size signals, scroll metrics) within one frame, so a
/// single pump is sufficient — no follow-up frames needed.
fn pump(app: &mut HeadlessApp) {
    let _ = app.advance_time(std::time::Duration::ZERO);
}

/// Builds a vertical ScrollArea with a 200x100 root, a 180x100 viewport, a
/// 20x100 scrollbar track on the right edge, and content of the given height.
fn vertical_scroll_area(content_height: f32) -> impl View {
    let root_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(200.0)))
            .prop(StyleProp::Height(Length::Px(100.0)))
            .prop(StyleProp::Position(Position::Relative))
    });
    let viewport_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(180.0)))
            .prop(StyleProp::Height(Length::Px(100.0)))
    });
    let scrollbar_class = style_class(|s| {
        s.prop(StyleProp::Position(Position::Absolute))
            .prop(StyleProp::InsetTop(Length::Px(0.0)))
            .prop(StyleProp::InsetRight(Length::Px(0.0)))
            .prop(StyleProp::Width(Length::Px(20.0)))
            .prop(StyleProp::Height(Length::Px(100.0)))
    });
    let content_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(180.0)))
            .prop(StyleProp::Height(Length::Px(content_height)))
    });
    Root(
        RootProps::builder()
            .class(root_class)
            .child(Viewport(
                ViewportProps::builder()
                    .class(viewport_class)
                    .child(div().class(content_class))
                    .build(),
            ))
            .child(Scrollbar(
                ScrollbarProps::builder()
                    .orientation(ScrollbarOrientation::Vertical)
                    .class(scrollbar_class)
                    .child(Thumb(ThumbProps::builder().build()))
                    .build(),
            ))
            .build(),
    )
}

/// Builds a ScrollArea with both horizontal and vertical scrollbars.
fn dual_axis_scroll_area(content_width: f32, content_height: f32) -> impl View {
    let root_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(200.0)))
            .prop(StyleProp::Height(Length::Px(100.0)))
            .prop(StyleProp::Position(Position::Relative))
    });
    let viewport_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(180.0)))
            .prop(StyleProp::Height(Length::Px(80.0)))
    });
    let v_scrollbar_class = style_class(|s| {
        s.prop(StyleProp::Position(Position::Absolute))
            .prop(StyleProp::InsetTop(Length::Px(0.0)))
            .prop(StyleProp::InsetRight(Length::Px(0.0)))
            .prop(StyleProp::Width(Length::Px(20.0)))
            .prop(StyleProp::Height(Length::Px(80.0)))
    });
    let h_scrollbar_class = style_class(|s| {
        s.prop(StyleProp::Position(Position::Absolute))
            .prop(StyleProp::InsetLeft(Length::Px(0.0)))
            .prop(StyleProp::InsetBottom(Length::Px(0.0)))
            .prop(StyleProp::Width(Length::Px(180.0)))
            .prop(StyleProp::Height(Length::Px(20.0)))
    });
    let content_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(content_width)))
            .prop(StyleProp::Height(Length::Px(content_height)))
    });
    Root(
        RootProps::builder()
            .class(root_class)
            .child(Viewport(
                ViewportProps::builder()
                    .class(viewport_class)
                    .child(div().class(content_class))
                    .build(),
            ))
            .child(Scrollbar(
                ScrollbarProps::builder()
                    .orientation(ScrollbarOrientation::Vertical)
                    .class(v_scrollbar_class)
                    .child(Thumb(ThumbProps::builder().build()))
                    .build(),
            ))
            .child(Scrollbar(
                ScrollbarProps::builder()
                    .orientation(ScrollbarOrientation::Horizontal)
                    .class(h_scrollbar_class)
                    .child(Thumb(ThumbProps::builder().build()))
                    .build(),
            ))
            .build(),
    )
}

#[test]
fn thumb_bounds_at_start_middle_and_end() {
    let Some(mut app) = make_app(vertical_scroll_area(500.0)) else {
        return;
    };
    pump(&mut app);
    let thumb = thumb_node(&app);
    let track = scrollbar_node(&app);
    let track_bounds = bounds_of(&app, track);
    let track_height = track_bounds.size.height;

    // Content 500, viewport 100 -> thumb size = 100 * 100/500 = 20 (min clamp).
    // At offset 0 the thumb sits at the top of the track.
    let thumb_bounds = bounds_of(&app, thumb);
    assert!(
        (thumb_bounds.origin.y - track_bounds.origin.y).abs() < 1.0,
        "thumb at start: {thumb_bounds:?} vs track {track_bounds:?}"
    );
    let thumb_height = thumb_bounds.size.height;
    assert!(thumb_height >= 20.0, "thumb height {thumb_height}");
    assert!(thumb_height <= track_height, "thumb exceeds track");

    // Scroll to the middle: offset = (500 - 100) / 2 = 200.
    let viewport = viewport_node(&app);
    app.tree()
        .handle()
        .scroll_to(viewport, Point::new(0.0, 200.0));
    pump(&mut app);
    let thumb_bounds = bounds_of(&app, thumb);
    let scrollable_track = track_height - thumb_height;
    let expected_y = track_bounds.origin.y + scrollable_track * 200.0 / 400.0;
    assert!(
        (thumb_bounds.origin.y - expected_y).abs() < 2.0,
        "thumb in middle: y={} expected={expected_y}",
        thumb_bounds.origin.y
    );

    // Scroll to the end: offset = 400.
    app.tree()
        .handle()
        .scroll_to(viewport, Point::new(0.0, 400.0));
    pump(&mut app);
    let thumb_bounds = bounds_of(&app, thumb);
    let expected_y = track_bounds.origin.y + scrollable_track;
    assert!(
        (thumb_bounds.origin.y - expected_y).abs() < 2.0,
        "thumb at end: y={} expected={expected_y}",
        thumb_bounds.origin.y
    );
}

#[test]
fn thumb_drag_scrolls_content_and_reaches_exact_end() {
    let Some(mut app) = make_app(vertical_scroll_area(500.0)) else {
        return;
    };
    pump(&mut app);
    let thumb = thumb_node(&app);
    let thumb_bounds = bounds_of(&app, thumb);
    let track_bounds = bounds_of(&app, scrollbar_node(&app));

    // Drag the thumb from its center to the bottom of the track.
    let start = Point::new(
        thumb_bounds.origin.x + thumb_bounds.size.width / 2.0,
        thumb_bounds.origin.y + thumb_bounds.size.height / 2.0,
    );
    let end = Point::new(
        start.x,
        track_bounds.origin.y + track_bounds.size.height - 1.0,
    );
    app.drag(start, end).unwrap();
    pump(&mut app);

    // The scroll offset must have moved toward the maximum (400).
    let offset = scroll_offset(&app);
    assert!(offset.y > 0.0, "drag did not scroll: {offset:?}");

    // Drag again past the very bottom; the end position must be exactly
    // reachable (clamped to max offset).
    let thumb_bounds = bounds_of(&app, thumb);
    let start = Point::new(
        thumb_bounds.origin.x + thumb_bounds.size.width / 2.0,
        thumb_bounds.origin.y + thumb_bounds.size.height / 2.0,
    );
    let end = Point::new(
        start.x,
        track_bounds.origin.y + track_bounds.size.height + 50.0,
    );
    app.drag(start, end).unwrap();
    pump(&mut app);
    let offset = scroll_offset(&app);
    assert!(
        (offset.y - 400.0).abs() < 1.0,
        "end position not exact: {offset:?}"
    );
}

#[test]
fn track_click_pages_toward_pointer() {
    let Some(mut app) = make_app(vertical_scroll_area(500.0)) else {
        return;
    };
    pump(&mut app);
    let track_bounds = bounds_of(&app, scrollbar_node(&app));

    // Click near the bottom of the track (below the thumb).
    let click_point = Point::new(
        track_bounds.origin.x + track_bounds.size.width / 2.0,
        track_bounds.origin.y + track_bounds.size.height - 5.0,
    );
    app.click(click_point).unwrap();
    pump(&mut app);

    // Page = 90% of viewport height = 90. Offset should be ~90.
    let offset = scroll_offset(&app);
    assert!(offset.y > 50.0, "track click did not page down: {offset:?}");
}

#[test]
fn scrollbar_hidden_when_content_fits_and_visible_when_overflowing() {
    let content_height = signal(50.0_f32);
    let height = content_height;
    let content_class = move || {
        style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(180.0)))
                .prop(StyleProp::Height(Length::Px(height.get())))
        })
    };
    let root_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(200.0)))
            .prop(StyleProp::Height(Length::Px(100.0)))
            .prop(StyleProp::Position(Position::Relative))
    });
    let viewport_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(180.0)))
            .prop(StyleProp::Height(Length::Px(100.0)))
    });
    let scrollbar_class = style_class(|s| {
        s.prop(StyleProp::Position(Position::Absolute))
            .prop(StyleProp::InsetTop(Length::Px(0.0)))
            .prop(StyleProp::InsetRight(Length::Px(0.0)))
            .prop(StyleProp::Width(Length::Px(20.0)))
            .prop(StyleProp::Height(Length::Px(100.0)))
    });
    let view = Root(
        RootProps::builder()
            .class(root_class)
            .child(Viewport(
                ViewportProps::builder()
                    .class(viewport_class)
                    .child(div().class(content_class))
                    .build(),
            ))
            .child(Scrollbar(
                ScrollbarProps::builder()
                    .orientation(ScrollbarOrientation::Vertical)
                    .class(scrollbar_class)
                    .child(Thumb(ThumbProps::builder().build()))
                    .build(),
            ))
            .build(),
    );

    let Some(mut app) = make_app(view) else {
        return;
    };
    pump(&mut app);
    let scrollbar = scrollbar_node(&app);

    // Content (50) fits in viewport (100): hidden.
    assert_eq!(data_state(&app, scrollbar), "hidden");

    // Grow content beyond the viewport: visible.
    content_height.set(500.0);
    pump(&mut app);
    assert_eq!(data_state(&app, scrollbar), "visible");

    // Shrink again: hidden.
    content_height.set(50.0);
    pump(&mut app);
    assert_eq!(data_state(&app, scrollbar), "hidden");
}

#[test]
fn both_axes_work_simultaneously() {
    let Some(mut app) = make_app(dual_axis_scroll_area(500.0, 500.0)) else {
        return;
    };
    pump(&mut app);

    let scrollbars: Vec<NodeId> = app
        .tree()
        .nodes()
        .filter(|node| {
            node.attributes()
                .iter()
                .any(|(n, _)| n == "data-scroll-area-scrollbar")
        })
        .map(|node| node.id())
        .collect();
    assert_eq!(scrollbars.len(), 2, "expected two scrollbars");

    let thumbs: Vec<NodeId> = app
        .tree()
        .nodes()
        .filter(|node| {
            node.attributes()
                .iter()
                .any(|(n, _)| n == "data-scroll-area-thumb")
        })
        .map(|node| node.id())
        .collect();
    assert_eq!(thumbs.len(), 2, "expected two thumbs");

    // Both scrollbars must be visible (content overflows on both axes).
    for bar in &scrollbars {
        assert_eq!(data_state(&app, *bar), "visible");
    }

    // Each thumb must report the orientation of its enclosing scrollbar.
    let orientations: Vec<String> = thumbs
        .iter()
        .map(|thumb| {
            app.tree()
                .node(*thumb)
                .and_then(|n| {
                    n.attributes()
                        .into_iter()
                        .find(|(name, _)| name == "data-orientation")
                        .map(|(_, value)| value.into_owned())
                })
                .unwrap_or_default()
        })
        .collect();
    assert!(orientations.contains(&String::from("horizontal")));
    assert!(orientations.contains(&String::from("vertical")));
}

#[test]
fn cancel_ends_thumb_drag() {
    let Some(mut app) = make_app(vertical_scroll_area(500.0)) else {
        return;
    };
    pump(&mut app);
    let thumb = thumb_node(&app);
    let thumb_bounds = bounds_of(&app, thumb);
    let start = Point::new(
        thumb_bounds.origin.x + thumb_bounds.size.width / 2.0,
        thumb_bounds.origin.y + thumb_bounds.size.height / 2.0,
    );

    // Press and move to start a drag.
    app.pointer_event(
        PointerPhase::Down,
        start,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    let moved = Point::new(start.x, start.y + 30.0);
    app.pointer_event(
        PointerPhase::Move,
        moved,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    pump(&mut app);
    assert_eq!(data_state(&app, thumb), "dragging");

    // Cancel the pointer sequence; the drag must end.
    app.pointer_event(PointerPhase::Cancel, moved, None, PointerKind::Mouse)
        .unwrap();
    pump(&mut app);
    assert_eq!(data_state(&app, thumb), "idle");
}

#[test]
fn right_click_does_not_start_thumb_drag() {
    let Some(mut app) = make_app(vertical_scroll_area(500.0)) else {
        return;
    };
    pump(&mut app);
    let thumb = thumb_node(&app);
    let thumb_bounds = bounds_of(&app, thumb);
    let start = Point::new(
        thumb_bounds.origin.x + thumb_bounds.size.width / 2.0,
        thumb_bounds.origin.y + thumb_bounds.size.height / 2.0,
    );

    app.pointer_event(
        PointerPhase::Down,
        start,
        Some(MouseButton::Right),
        PointerKind::Mouse,
    )
    .unwrap();
    let moved = Point::new(start.x, start.y + 30.0);
    app.pointer_event(
        PointerPhase::Move,
        moved,
        Some(MouseButton::Right),
        PointerKind::Mouse,
    )
    .unwrap();
    pump(&mut app);

    assert_eq!(data_state(&app, thumb), "idle");
    assert_eq!(scroll_offset(&app), Point::ZERO);
}

#[test]
fn wheel_scroll_updates_thumb_in_same_frame() {
    let Some(mut app) = make_app(vertical_scroll_area(500.0)) else {
        return;
    };
    pump(&mut app);
    let thumb = thumb_node(&app);
    let before = bounds_of(&app, thumb);

    // Scroll down with the wheel over the viewport.
    let viewport_bounds = bounds_of(&app, viewport_node(&app));
    let center = Point::new(
        viewport_bounds.origin.x + viewport_bounds.size.width / 2.0,
        viewport_bounds.origin.y + viewport_bounds.size.height / 2.0,
    );
    app.scroll(center, 0.0, 100.0).unwrap();
    pump(&mut app);

    // The thumb must have moved after the scroll frame.
    let after = bounds_of(&app, thumb);
    assert!(
        after.origin.y > before.origin.y,
        "thumb did not move: before={before:?} after={after:?}"
    );
    assert!(scroll_offset(&app).y > 0.0);
}

#[test]
fn scrollbar_mounted_before_viewport_still_works() {
    // Build the tree with the scrollbar BEFORE the viewport to verify the
    // context resolves metrics regardless of mount order.
    let root_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(200.0)))
            .prop(StyleProp::Height(Length::Px(100.0)))
            .prop(StyleProp::Position(Position::Relative))
    });
    let viewport_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(180.0)))
            .prop(StyleProp::Height(Length::Px(100.0)))
    });
    let scrollbar_class = style_class(|s| {
        s.prop(StyleProp::Position(Position::Absolute))
            .prop(StyleProp::InsetTop(Length::Px(0.0)))
            .prop(StyleProp::InsetRight(Length::Px(0.0)))
            .prop(StyleProp::Width(Length::Px(20.0)))
            .prop(StyleProp::Height(Length::Px(100.0)))
    });
    let content_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(180.0)))
            .prop(StyleProp::Height(Length::Px(500.0)))
    });
    let view = Root(
        RootProps::builder()
            .class(root_class)
            .child(Scrollbar(
                ScrollbarProps::builder()
                    .orientation(ScrollbarOrientation::Vertical)
                    .class(scrollbar_class)
                    .child(Thumb(ThumbProps::builder().build()))
                    .build(),
            ))
            .child(Viewport(
                ViewportProps::builder()
                    .class(viewport_class)
                    .child(div().class(content_class))
                    .build(),
            ))
            .build(),
    );

    let Some(mut app) = make_app(view) else {
        return;
    };
    pump(&mut app);
    let scrollbar = scrollbar_node(&app);
    assert_eq!(data_state(&app, scrollbar), "visible");
}
/// Builds a vertical ScrollArea whose scrollbar track has vertical padding so
/// its content box is shorter than its border box.
fn padded_vertical_scroll_area(content_height: f32, padding: f32) -> impl View {
    let root_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(200.0)))
            .prop(StyleProp::Height(Length::Px(100.0)))
            .prop(StyleProp::Position(Position::Relative))
    });
    let viewport_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(180.0)))
            .prop(StyleProp::Height(Length::Px(100.0)))
    });
    let scrollbar_class = style_class(|s| {
        s.prop(StyleProp::Position(Position::Absolute))
            .prop(StyleProp::InsetTop(Length::Px(0.0)))
            .prop(StyleProp::InsetRight(Length::Px(0.0)))
            .prop(StyleProp::Width(Length::Px(20.0)))
            .prop(StyleProp::Height(Length::Px(100.0)))
            .prop(StyleProp::BorderTopWidth(Length::Px(2.0)))
            .prop(StyleProp::BorderRightWidth(Length::Px(2.0)))
            .prop(StyleProp::BorderBottomWidth(Length::Px(2.0)))
            .prop(StyleProp::BorderLeftWidth(Length::Px(2.0)))
            .prop(StyleProp::PaddingTop(Length::Px(padding)))
            .prop(StyleProp::PaddingBottom(Length::Px(padding)))
    });
    let content_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(180.0)))
            .prop(StyleProp::Height(Length::Px(content_height)))
    });
    Root(
        RootProps::builder()
            .class(root_class)
            .child(Viewport(
                ViewportProps::builder()
                    .class(viewport_class)
                    .child(div().class(content_class))
                    .build(),
            ))
            .child(Scrollbar(
                ScrollbarProps::builder()
                    .orientation(ScrollbarOrientation::Vertical)
                    .class(scrollbar_class)
                    .child(Thumb(ThumbProps::builder().build()))
                    .build(),
            ))
            .build(),
    )
}

#[test]
fn padded_track_thumb_reaches_both_ends_exactly() {
    let Some(mut app) = make_app(padded_vertical_scroll_area(500.0, 10.0)) else {
        return;
    };
    pump(&mut app);
    let track = scrollbar_node(&app);
    let thumb = thumb_node(&app);
    let track_bounds = bounds_of(&app, track);
    let content = app
        .tree()
        .handle()
        .content_box(track)
        .expect("track content box");
    assert!(
        content.size.height < track_bounds.size.height,
        "padding must shrink the track content box: content={content:?} track={track_bounds:?}"
    );
    let thumb_bounds = bounds_of(&app, thumb);
    assert!(
        (thumb_bounds.origin.y - content.origin.y).abs() < 1.0,
        "thumb top at start: thumb={thumb_bounds:?} content={content:?}"
    );

    let viewport = viewport_node(&app);
    app.tree()
        .handle()
        .scroll_to(viewport, Point::new(0.0, 400.0));
    pump(&mut app);
    let thumb_bounds = bounds_of(&app, thumb);
    assert!(
        (thumb_bounds.bottom() - content.bottom()).abs() < 1.0,
        "thumb bottom at end: thumb={thumb_bounds:?} content={content:?}"
    );
}

#[test]
fn padded_track_drag_by_free_length_scrolls_full_range() {
    let Some(mut app) = make_app(padded_vertical_scroll_area(500.0, 10.0)) else {
        return;
    };
    pump(&mut app);
    let track = scrollbar_node(&app);
    let thumb = thumb_node(&app);
    let content = app
        .tree()
        .handle()
        .content_box(track)
        .expect("track content box");
    let thumb_bounds = bounds_of(&app, thumb);
    let free = content.size.height - thumb_bounds.size.height;
    assert!(free > 0.0);

    let start = Point::new(
        thumb_bounds.origin.x + thumb_bounds.size.width / 2.0,
        thumb_bounds.origin.y + thumb_bounds.size.height / 2.0,
    );
    app.pointer_event(
        PointerPhase::Down,
        start,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    let end = Point::new(start.x, start.y + free);
    app.pointer_event(
        PointerPhase::Move,
        end,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    pump(&mut app);
    let offset = scroll_offset(&app);
    assert!(
        (offset.y - 400.0).abs() < 1.0,
        "full free-length drag must scroll the full range: offset={offset:?} free={free}"
    );
    app.pointer_event(
        PointerPhase::Up,
        end,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
}

#[test]
fn scroll_lock_blocks_wheel_thumb_drag_and_track_click() {
    let Some(mut app) = make_app(vertical_scroll_area(500.0)) else {
        return;
    };
    pump(&mut app);
    let viewport = viewport_node(&app);
    let thumb = thumb_node(&app);
    let track = scrollbar_node(&app);
    let viewport_bounds = bounds_of(&app, viewport);
    let center = Point::new(
        viewport_bounds.origin.x + viewport_bounds.size.width / 2.0,
        viewport_bounds.origin.y + viewport_bounds.size.height / 2.0,
    );
    app.tree_mut().lock_scroll();

    app.scroll(center, 0.0, 100.0).unwrap();
    pump(&mut app);
    assert_eq!(scroll_offset(&app), Point::ZERO, "wheel must not scroll");

    let track_bounds = bounds_of(&app, track);
    let click = Point::new(
        track_bounds.origin.x + track_bounds.size.width / 2.0,
        track_bounds.origin.y + track_bounds.size.height - 5.0,
    );
    app.click(click).unwrap();
    pump(&mut app);
    assert_eq!(
        scroll_offset(&app),
        Point::ZERO,
        "track click must not scroll"
    );

    let thumb_bounds = bounds_of(&app, thumb);
    let start = Point::new(
        thumb_bounds.origin.x + thumb_bounds.size.width / 2.0,
        thumb_bounds.origin.y + thumb_bounds.size.height / 2.0,
    );
    let end = Point::new(start.x, start.y + 60.0);
    app.pointer_event(
        PointerPhase::Down,
        start,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    app.pointer_event(
        PointerPhase::Move,
        end,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    pump(&mut app);
    assert_eq!(
        scroll_offset(&app),
        Point::ZERO,
        "thumb drag must not scroll"
    );
    assert_eq!(data_state(&app, thumb), "idle");
    app.pointer_event(
        PointerPhase::Up,
        end,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();

    app.tree_mut().unlock_scroll();
    app.scroll(center, 0.0, 100.0).unwrap();
    pump(&mut app);
    assert!(
        scroll_offset(&app).y > 0.0,
        "unlock restores wheel scrolling"
    );
}

#[test]
fn locked_press_on_thumb_never_enters_dragging() {
    let Some(mut app) = make_app(vertical_scroll_area(500.0)) else {
        return;
    };
    pump(&mut app);
    let thumb = thumb_node(&app);
    let thumb_bounds = bounds_of(&app, thumb);
    let start = Point::new(
        thumb_bounds.origin.x + thumb_bounds.size.width / 2.0,
        thumb_bounds.origin.y + thumb_bounds.size.height / 2.0,
    );
    app.tree_mut().lock_scroll();
    app.pointer_event(
        PointerPhase::Down,
        start,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    pump(&mut app);
    assert_eq!(data_state(&app, thumb), "idle");
    let moved = Point::new(start.x, start.y + 40.0);
    app.pointer_event(
        PointerPhase::Move,
        moved,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    pump(&mut app);
    assert_eq!(data_state(&app, thumb), "idle");
    assert_eq!(scroll_offset(&app), Point::ZERO);
    app.pointer_event(PointerPhase::Cancel, moved, None, PointerKind::Mouse)
        .unwrap();
}

/// Builds a ScrollArea whose viewport and thumb are independently removable.
fn removable_scroll_area(
    show_viewport: rui_core::reactive::Signal<bool>,
    show_thumb: rui_core::reactive::Signal<bool>,
) -> impl View {
    let root_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(200.0)))
            .prop(StyleProp::Height(Length::Px(100.0)))
            .prop(StyleProp::Position(Position::Relative))
    });
    let viewport_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(180.0)))
            .prop(StyleProp::Height(Length::Px(100.0)))
    });
    let scrollbar_class = style_class(|s| {
        s.prop(StyleProp::Position(Position::Absolute))
            .prop(StyleProp::InsetTop(Length::Px(0.0)))
            .prop(StyleProp::InsetRight(Length::Px(0.0)))
            .prop(StyleProp::Width(Length::Px(20.0)))
            .prop(StyleProp::Height(Length::Px(100.0)))
    });
    let content_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(180.0)))
            .prop(StyleProp::Height(Length::Px(500.0)))
    });
    let viewport_class_closure = viewport_class.clone();
    let content_class_closure = content_class.clone();
    let scrollbar_class_closure = scrollbar_class;
    Root(
        RootProps::builder()
            .class(root_class)
            .child(Show::new(
                show_viewport,
                move || {
                    Viewport(
                        ViewportProps::builder()
                            .class(viewport_class_closure.clone())
                            .child(div().class(content_class_closure.clone()))
                            .build(),
                    )
                },
                div,
            ))
            .child(Scrollbar(
                ScrollbarProps::builder()
                    .orientation(ScrollbarOrientation::Vertical)
                    .class(scrollbar_class_closure)
                    .child(Show::new(
                        show_thumb,
                        || Thumb(ThumbProps::builder().build()),
                        div,
                    ))
                    .build(),
            ))
            .build(),
    )
}

#[test]
fn losing_pointer_capture_during_drag_ends_drag_cleanly() {
    let view = div()
        .class(style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(200.0)))
                .prop(StyleProp::Height(Length::Px(100.0)))
        }))
        .on(Event::Move, |cx| cx.release_pointer())
        .child(vertical_scroll_area(500.0));
    let Some(mut app) = make_app(view) else {
        return;
    };
    pump(&mut app);
    let thumb = thumb_node(&app);
    let thumb_bounds = bounds_of(&app, thumb);
    let start = Point::new(
        thumb_bounds.origin.x + thumb_bounds.size.width / 2.0,
        thumb_bounds.origin.y + thumb_bounds.size.height / 2.0,
    );
    app.pointer_event(
        PointerPhase::Down,
        start,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    pump(&mut app);
    assert_eq!(data_state(&app, thumb), "dragging");

    // Moving the captured pointer releases capture from an ancestor handler.
    let moved = Point::new(start.x, start.y + 30.0);
    app.pointer_event(
        PointerPhase::Move,
        moved,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    pump(&mut app);
    assert_eq!(
        app.tree().pointer_capture(),
        None,
        "the ancestor released the capture"
    );
    assert_eq!(
        data_state(&app, thumb),
        "idle",
        "losing pointer capture ends the drag"
    );

    // Further pointer input must not panick or keep dragging.
    app.pointer_event(
        PointerPhase::Move,
        Point::new(moved.x, moved.y + 10.0),
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    app.pointer_event(
        PointerPhase::Up,
        moved,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    pump(&mut app);
    assert_eq!(data_state(&app, thumb), "idle");
}

#[test]
fn removing_viewport_during_drag_ends_drag_cleanly() {
    let show_viewport = signal(true);
    let show_thumb = signal(true);
    let Some(mut app) = make_app(removable_scroll_area(show_viewport, show_thumb)) else {
        return;
    };
    pump(&mut app);
    let thumb = thumb_node(&app);
    let thumb_bounds = bounds_of(&app, thumb);
    let start = Point::new(
        thumb_bounds.origin.x + thumb_bounds.size.width / 2.0,
        thumb_bounds.origin.y + thumb_bounds.size.height / 2.0,
    );
    app.pointer_event(
        PointerPhase::Down,
        start,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    let moved = Point::new(start.x, start.y + 30.0);
    app.pointer_event(
        PointerPhase::Move,
        moved,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    pump(&mut app);
    assert_eq!(data_state(&app, thumb), "dragging");

    show_viewport.set(false);
    pump(&mut app);
    assert!(
        find_by_attr(&app, "data-scroll-area-viewport").is_none(),
        "viewport is removed"
    );
    assert_eq!(
        data_state(&app, thumb),
        "idle",
        "drag ends when the viewport disappears"
    );
    app.pointer_event(
        PointerPhase::Move,
        Point::new(moved.x, moved.y + 10.0),
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    app.pointer_event(
        PointerPhase::Up,
        moved,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    pump(&mut app);
    assert_eq!(data_state(&app, thumb), "idle");
}

#[test]
fn removing_thumb_during_drag_clears_capture_without_panic() {
    let show_viewport = signal(true);
    let show_thumb = signal(true);
    let Some(mut app) = make_app(removable_scroll_area(show_viewport, show_thumb)) else {
        return;
    };
    pump(&mut app);
    let thumb = thumb_node(&app);
    let thumb_bounds = bounds_of(&app, thumb);
    let start = Point::new(
        thumb_bounds.origin.x + thumb_bounds.size.width / 2.0,
        thumb_bounds.origin.y + thumb_bounds.size.height / 2.0,
    );
    app.pointer_event(
        PointerPhase::Down,
        start,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    let moved = Point::new(start.x, start.y + 30.0);
    app.pointer_event(
        PointerPhase::Move,
        moved,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    pump(&mut app);
    assert_eq!(data_state(&app, thumb), "dragging");

    show_thumb.set(false);
    pump(&mut app);
    assert!(
        find_by_attr(&app, "data-scroll-area-thumb").is_none(),
        "thumb is removed"
    );
    assert_eq!(
        app.tree().pointer_capture(),
        None,
        "removing the captured thumb clears pointer capture"
    );
    app.pointer_event(
        PointerPhase::Move,
        Point::new(moved.x, moved.y + 10.0),
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    app.pointer_event(
        PointerPhase::Up,
        moved,
        Some(MouseButton::Left),
        PointerKind::Mouse,
    )
    .unwrap();
    pump(&mut app);

    show_thumb.set(true);
    pump(&mut app);
    let new_thumb = thumb_node(&app);
    assert_eq!(
        data_state(&app, new_thumb),
        "idle",
        "re-mounted thumb starts idle"
    );
}

#[test]
fn thumb_gets_its_size_when_the_track_was_hidden_at_first() {
    // The track is `display: none` until the first layout reports an overflow.
    let view = Root(
        RootProps::builder()
            .class(support::class("relative flex w-[200px] h-[100px]"))
            .child(Viewport(
                ViewportProps::builder()
                    .class(support::class("flex-1"))
                    .child(div().class(support::class("h-[400px]")))
                    .build(),
            ))
            .child(Scrollbar(
                ScrollbarProps::builder()
                    .class(support::class(
                        "absolute inset-y-0 right-0 w-[10px] data-[state=hidden]:hidden",
                    ))
                    .child(Thumb(ThumbProps::builder().build()))
                    .build(),
            ))
            .build(),
    );
    let Some(mut app) = make_app(view) else {
        return;
    };
    pump(&mut app);
    assert_eq!(bounds_of(&app, scrollbar_node(&app)).size.height, 100.0);
    assert_eq!(
        bounds_of(&app, thumb_node(&app)).size,
        Size::new(10.0, 25.0)
    );
}

#[test]
fn named_viewport_is_a_tab_stop_only_while_it_overflows() {
    let content_height = signal(400.0_f32);
    let view = Root(
        RootProps::builder()
            .class(style_class(|s| {
                s.prop(StyleProp::Width(Length::Px(200.0)))
                    .prop(StyleProp::Height(Length::Px(100.0)))
            }))
            .child(Viewport(
                ViewportProps::builder()
                    .tab_stop("License text")
                    .class(style_class(|s| {
                        s.prop(StyleProp::Width(Length::Px(200.0)))
                            .prop(StyleProp::Height(Length::Px(100.0)))
                    }))
                    .child(move || {
                        let height = content_height.get();
                        div().style(|s| {
                            s.prop(StyleProp::Width(Length::Px(100.0)))
                                .prop(StyleProp::Height(Length::Px(height)))
                        })
                    })
                    .build(),
            ))
            .build(),
    );
    let Some(mut app) = make_app(view) else {
        return;
    };
    app.advance_time(std::time::Duration::from_millis(16))
        .unwrap();
    app.key("Tab").unwrap();
    let viewport = viewport_node(&app);
    assert_eq!(app.tree().focus().focused(), Some(viewport));
    app.key("PageDown").unwrap();
    assert_eq!(scroll_offset(&app).y, 90.0);

    content_height.set(50.0);
    for _ in 0..3 {
        app.advance_time(std::time::Duration::from_millis(16))
            .unwrap();
    }
    let node = app.tree().node(viewport).expect("viewport");
    assert!(node.attributes().iter().all(|(name, _)| name != "tabindex"));
}
