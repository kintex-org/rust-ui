//! Table tests for pure overlay positioning.

use rui_core::geom::{Point, Rect, Size};
use rui_core::overlay::{
    Align, Anchor, Placement, PositionOptions, Side, compute_position, position_overlay,
};

fn anchor() -> Rect {
    Rect::new(100.0, 100.0, 80.0, 32.0)
}

fn placement(side: Side, align: Align, offset: f32) -> Placement {
    Placement {
        side,
        align,
        offset,
    }
}

fn viewport() -> Size {
    Size::new(800.0, 600.0)
}

#[test]
fn sides_and_aligns_place_relative_to_anchor() {
    let a = anchor();
    let size = Size::new(120.0, 40.0);
    let cases = [
        (Side::Bottom, Align::Start, Point::new(100.0, 136.0)),
        (Side::Bottom, Align::Center, Point::new(80.0, 136.0)),
        (Side::Bottom, Align::End, Point::new(60.0, 136.0)),
        (Side::Top, Align::Start, Point::new(100.0, 56.0)),
        (Side::Top, Align::Center, Point::new(80.0, 56.0)),
        (Side::Top, Align::End, Point::new(60.0, 56.0)),
        (Side::Right, Align::Start, Point::new(184.0, 100.0)),
        (Side::Right, Align::Center, Point::new(184.0, 96.0)),
        (Side::Right, Align::End, Point::new(184.0, 92.0)),
    ];
    for (side, align, expected) in cases {
        let options = PositionOptions::new(placement(side, align, 4.0));
        let result = compute_position(Anchor::Rect(a), size, &options, viewport());
        assert_eq!(result.rect.origin, expected, "{side:?} {align:?}");
        assert_eq!(result.rect.size, size, "{side:?} {align:?}");
        assert_eq!(result.side, side, "{side:?} {align:?}");
        assert_eq!(result.align, align, "{side:?} {align:?}");
        assert!(!result.flipped, "{side:?} {align:?}");
        assert!(!result.shifted, "{side:?} {align:?}");
    }

    // Left needs room on the left: move the anchor right.
    let left_anchor = Rect::new(300.0, 100.0, 80.0, 32.0);
    for (align, expected) in [
        (Align::Start, Point::new(176.0, 100.0)),
        (Align::Center, Point::new(176.0, 96.0)),
        (Align::End, Point::new(176.0, 92.0)),
    ] {
        let options = PositionOptions::new(placement(Side::Left, align, 4.0));
        let result = compute_position(Anchor::Rect(left_anchor), size, &options, viewport());
        assert_eq!(result.rect.origin, expected, "{align:?}");
        assert_eq!(result.side, Side::Left, "{align:?}");
        assert!(!result.flipped, "{align:?}");
    }
}

#[test]
fn flip_uses_opposite_side_when_preferred_overflows() {
    let size = Size::new(120.0, 40.0);
    let cases = [
        (
            Rect::new(100.0, 540.0, 80.0, 32.0),
            Side::Bottom,
            Side::Top,
            Point::new(100.0, 496.0),
        ),
        (
            Rect::new(100.0, 10.0, 80.0, 32.0),
            Side::Top,
            Side::Bottom,
            Point::new(100.0, 46.0),
        ),
        (
            Rect::new(10.0, 100.0, 80.0, 32.0),
            Side::Left,
            Side::Right,
            Point::new(94.0, 100.0),
        ),
        (
            Rect::new(700.0, 100.0, 80.0, 32.0),
            Side::Right,
            Side::Left,
            Point::new(576.0, 100.0),
        ),
    ];
    for (rect, preferred, expected_side, expected_origin) in cases {
        let options = PositionOptions::new(placement(preferred, Align::Start, 4.0));
        let result = compute_position(Anchor::Rect(rect), size, &options, viewport());
        assert_eq!(result.side, expected_side, "{preferred:?}");
        assert!(result.flipped, "{preferred:?}");
        assert_eq!(result.rect.origin, expected_origin, "{preferred:?}");
    }
}

#[test]
fn flip_can_be_disabled_and_limits_size_instead() {
    let rect = Rect::new(100.0, 540.0, 80.0, 32.0);
    let size = Size::new(120.0, 40.0);
    let options = PositionOptions::new(placement(Side::Bottom, Align::Start, 4.0)).with_flip(false);
    let result = compute_position(Anchor::Rect(rect), size, &options, viewport());
    assert_eq!(result.side, Side::Bottom);
    assert!(!result.flipped);
    assert_eq!(result.max_size, Size::new(800.0, 24.0));
    assert_eq!(result.rect.origin, Point::new(100.0, 576.0));
    assert_eq!(result.rect.size, Size::new(120.0, 24.0));
}

#[test]
fn flip_prefers_roomier_side_when_neither_fits() {
    let rect = Rect::new(100.0, 290.0, 80.0, 32.0);
    let size = Size::new(120.0, 300.0);
    let options = PositionOptions::new(placement(Side::Bottom, Align::Start, 4.0));
    let result = compute_position(Anchor::Rect(rect), size, &options, viewport());
    assert_eq!(result.side, Side::Top);
    assert!(result.flipped);
    assert_eq!(result.max_size, Size::new(800.0, 286.0));
    assert_eq!(result.rect.size, Size::new(120.0, 286.0));
    assert_eq!(result.rect.origin, Point::new(100.0, 0.0));
}

#[test]
fn shift_clamps_cross_axis_to_padding() {
    let size = Size::new(300.0, 40.0);
    let options =
        PositionOptions::new(placement(Side::Bottom, Align::Center, 4.0)).with_padding(10.0);
    let result = compute_position(Anchor::Rect(anchor()), size, &options, viewport());
    assert_eq!(result.rect.origin, Point::new(10.0, 136.0));
    assert!(result.shifted);
    assert_eq!(result.max_size, Size::new(780.0, 454.0));

    let unshifted = PositionOptions::new(placement(Side::Bottom, Align::Center, 4.0))
        .with_padding(10.0)
        .with_shift(false);
    let result = compute_position(Anchor::Rect(anchor()), size, &unshifted, viewport());
    assert_eq!(result.rect.origin, Point::new(-10.0, 136.0));
    assert!(!result.shifted);
}

#[test]
fn vertical_side_flips_and_shifts_with_padding() {
    let rect = Rect::new(760.0, 20.0, 20.0, 20.0);
    let size = Size::new(60.0, 200.0);
    let options =
        PositionOptions::new(placement(Side::Right, Align::Center, 4.0)).with_padding(10.0);
    let result = compute_position(Anchor::Rect(rect), size, &options, viewport());
    assert_eq!(result.side, Side::Left);
    assert!(result.flipped);
    assert!(result.shifted);
    assert_eq!(result.rect.origin, Point::new(696.0, 10.0));
    assert_eq!(result.max_size, Size::new(746.0, 580.0));
}

#[test]
fn size_is_limited_to_available_space() {
    let wide = compute_position(
        Anchor::Rect(anchor()),
        Size::new(2000.0, 40.0),
        &PositionOptions::new(placement(Side::Bottom, Align::Start, 0.0)),
        viewport(),
    );
    assert_eq!(wide.max_size, Size::new(800.0, 468.0));
    assert_eq!(wide.rect.size, Size::new(800.0, 40.0));
    assert_eq!(wide.rect.origin, Point::new(0.0, 132.0));

    let tall = compute_position(
        Anchor::Rect(anchor()),
        Size::new(120.0, 1000.0),
        &PositionOptions::new(placement(Side::Right, Align::Start, 0.0)),
        viewport(),
    );
    assert_eq!(tall.max_size, Size::new(620.0, 600.0));
    assert_eq!(tall.rect.size, Size::new(120.0, 600.0));
    assert_eq!(tall.rect.origin, Point::new(180.0, 0.0));
}

#[test]
fn point_anchor_uses_zero_sized_bounds() {
    let point = Anchor::Point(Point::new(100.0, 100.0));
    assert_eq!(point.bounds(), Rect::new(100.0, 100.0, 0.0, 0.0));
    let result = compute_position(
        point,
        Size::new(80.0, 40.0),
        &PositionOptions::default(),
        Size::new(400.0, 300.0),
    );
    assert_eq!(result.rect.origin, Point::new(100.0, 100.0));
    assert_eq!(result.max_size, Size::new(400.0, 200.0));
}

#[test]
fn arrow_sits_on_overlay_edge_opposite_the_placement_side() {
    let arrow = Size::new(10.0, 6.0);
    let size = Size::new(120.0, 40.0);
    let cases = [
        (
            Side::Bottom,
            Point::new(100.0, 100.0),
            Side::Top,
            Rect::new(135.0, 136.0, 10.0, 6.0),
            Point::new(140.0, 139.0),
        ),
        (
            Side::Top,
            Point::new(100.0, 100.0),
            Side::Bottom,
            Rect::new(135.0, 90.0, 10.0, 6.0),
            Point::new(140.0, 93.0),
        ),
        (
            Side::Right,
            Point::new(100.0, 100.0),
            Side::Left,
            Rect::new(184.0, 113.0, 10.0, 6.0),
            Point::new(189.0, 116.0),
        ),
        (
            Side::Left,
            Point::new(300.0, 100.0),
            Side::Right,
            Rect::new(286.0, 113.0, 10.0, 6.0),
            Point::new(291.0, 116.0),
        ),
    ];
    for (side, origin, expected_side, expected_rect, expected_center) in cases {
        let anchor = Anchor::Rect(Rect::new(origin.x, origin.y, 80.0, 32.0));
        let options = PositionOptions::new(placement(side, Align::Start, 4.0)).with_arrow(arrow);
        let result = compute_position(anchor, size, &options, viewport());
        let placed = result.arrow.expect("arrow placement");
        assert_eq!(placed.side, expected_side, "{side:?}");
        assert_eq!(placed.rect, expected_rect, "{side:?}");
        assert_eq!(placed.center, expected_center, "{side:?}");
    }
}

#[test]
fn arrow_center_is_clamped_inside_overlay_rect() {
    let options = PositionOptions::new(placement(Side::Bottom, Align::End, 0.0))
        .with_arrow(Size::new(10.0, 6.0));
    let point = Anchor::Point(Point::new(100.0, 40.0));
    let result = compute_position(point, Size::new(80.0, 40.0), &options, viewport());
    assert_eq!(result.rect, Rect::new(20.0, 40.0, 80.0, 40.0));
    let arrow = result.arrow.expect("arrow placement");
    assert_eq!(arrow.rect, Rect::new(90.0, 40.0, 10.0, 6.0));
    assert_eq!(arrow.center, Point::new(95.0, 43.0));
}

#[test]
fn legacy_position_overlay_flips_and_clamps() {
    let anchor = Rect::new(100.0, 100.0, 80.0, 32.0);
    let placed = position_overlay(
        anchor,
        Size::new(120.0, 40.0),
        Placement {
            side: Side::Bottom,
            align: Align::Start,
            offset: 4.0,
        },
        viewport(),
    );
    assert_eq!(placed, Rect::new(100.0, 136.0, 120.0, 40.0));

    let flipped = position_overlay(
        Rect::new(100.0, 560.0, 80.0, 32.0),
        Size::new(120.0, 40.0),
        Placement {
            side: Side::Bottom,
            align: Align::Start,
            offset: 0.0,
        },
        viewport(),
    );
    assert_eq!(flipped.origin.y, 520.0);

    let clamped = position_overlay(
        Rect::new(760.0, 100.0, 40.0, 20.0),
        Size::new(100.0, 40.0),
        Placement {
            side: Side::Bottom,
            align: Align::Start,
            offset: 0.0,
        },
        viewport(),
    );
    assert_eq!(clamped.origin.x, 700.0);
}

#[test]
fn position_options_builders_update_fields() {
    let options = PositionOptions::default()
        .with_flip(false)
        .with_shift(false)
        .with_padding(12.0)
        .with_arrow(Size::new(8.0, 4.0));
    assert!(!options.flip);
    assert!(!options.shift);
    assert_eq!(options.padding, 12.0);
    assert_eq!(options.arrow, Some(Size::new(8.0, 4.0)));
}

#[test]
fn the_result_names_the_anchor_size() {
    let options = PositionOptions::new(placement(Side::Bottom, Align::Start, 4.0))
        .with_match_anchor_width(true);
    assert!(options.match_anchor_width);
    let result = compute_position(
        Anchor::Rect(anchor()),
        Size::new(40.0, 40.0),
        &options,
        viewport(),
    );
    assert_eq!(result.anchor_size, Size::new(80.0, 32.0));
}
