//! Integration tests for the taffy-backed layout engine.

use std::collections::HashMap;

use rui_core::geom::{Insets, Rect, Size};
use rui_core::traits::{AvailableSpace, LayoutEngine, LayoutId, LayoutOutput, MeasureInput};
use rui_layout::TaffyLayoutEngine;
use rui_style::{
    AlignItems, ComputedStyle, Display, FlexDirection, GridTemplate, GridTrack, Length, Overflow,
    Position, Rgba,
};

fn approx(actual: f32, expected: f32) -> bool {
    (actual - expected).abs() < 1.0e-4
}

fn assert_rect(output: &LayoutOutput, id: LayoutId, expected: Rect) {
    let actual = output
        .get(id)
        .unwrap_or_else(|| panic!("missing layout for {id:?}"))
        .rect;
    assert!(
        approx(actual.origin.x, expected.origin.x)
            && approx(actual.origin.y, expected.origin.y)
            && approx(actual.size.width, expected.size.width)
            && approx(actual.size.height, expected.size.height),
        "rect mismatch: actual {actual:?}, expected {expected:?}"
    );
}

fn assert_size(actual: Size, expected: Size) {
    assert!(
        approx(actual.width, expected.width) && approx(actual.height, expected.height),
        "size mismatch: actual {actual:?}, expected {expected:?}"
    );
}

fn empty_compute(engine: &mut TaffyLayoutEngine, root: LayoutId, available: Size) -> LayoutOutput {
    engine.compute(root, available, 1.0, &mut |_| Size::ZERO)
}

fn node(engine: &mut TaffyLayoutEngine, style: ComputedStyle) -> LayoutId {
    engine.create_node(&style)
}

fn px(value: f32) -> Length {
    Length::Px(value)
}

#[test]
fn block_layout_positions_children_and_reports_box_parts() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Block,
        width: px(400.0),
        height: px(300.0),
        padding_top: px(10.0),
        padding_right: px(10.0),
        padding_bottom: px(10.0),
        padding_left: px(10.0),
        border_top_width: 2.0,
        border_right_width: 2.0,
        border_bottom_width: 2.0,
        border_left_width: 2.0,
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let child1_style = ComputedStyle {
        height: px(50.0),
        ..ComputedStyle::default()
    };
    let child1 = node(&mut engine, child1_style);
    let child2_style = ComputedStyle {
        height: px(30.0),
        ..ComputedStyle::default()
    };
    let child2 = node(&mut engine, child2_style);

    engine.set_children(root, &[child1, child2]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    assert_rect(&output, root, Rect::new(0.0, 0.0, 400.0, 300.0));
    assert_rect(&output, child1, Rect::new(12.0, 12.0, 376.0, 50.0));
    assert_rect(&output, child2, Rect::new(12.0, 62.0, 376.0, 30.0));
    assert_size(output.root_size, Size::new(400.0, 300.0));

    let root_layout = output.get(root).expect("root layout");
    assert_eq!(root_layout.padding, Insets::all(10.0));
    assert_eq!(root_layout.border, Insets::all(2.0));
    assert_size(root_layout.content_size, Size::new(376.0, 276.0));
    let child_layout = output.get(child1).expect("child layout");
    assert_eq!(child_layout.padding, Insets::ZERO);
    assert_eq!(child_layout.border, Insets::ZERO);
    assert_size(child_layout.content_size, Size::new(376.0, 50.0));
}

#[test]
fn flex_row_with_gap_grow_and_margin() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Flex,
        flex_direction: FlexDirection::Row,
        width: px(300.0),
        height: px(100.0),
        column_gap: px(10.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let left_style = ComputedStyle {
        width: px(100.0),
        ..ComputedStyle::default()
    };
    let left = node(&mut engine, left_style);

    let right_style = ComputedStyle {
        flex_grow: 1.0,
        margin_left: px(5.0),
        ..ComputedStyle::default()
    };
    let right = node(&mut engine, right_style);

    engine.set_children(root, &[left, right]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    assert_rect(&output, root, Rect::new(0.0, 0.0, 300.0, 100.0));
    assert_rect(&output, left, Rect::new(0.0, 0.0, 100.0, 100.0));
    assert_rect(&output, right, Rect::new(115.0, 0.0, 185.0, 100.0));
}

#[test]
fn flex_column_centers_children_with_row_gap() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Flex,
        flex_direction: FlexDirection::Column,
        width: px(200.0),
        height: px(200.0),
        align_items: AlignItems::Center,
        justify_content: rui_style::JustifyContent::Center,
        row_gap: px(10.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let first_style = ComputedStyle {
        width: px(50.0),
        height: px(40.0),
        ..ComputedStyle::default()
    };
    let first = node(&mut engine, first_style);
    let second_style = ComputedStyle {
        width: px(80.0),
        height: px(60.0),
        ..ComputedStyle::default()
    };
    let second = node(&mut engine, second_style);

    engine.set_children(root, &[first, second]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    assert_rect(&output, root, Rect::new(0.0, 0.0, 200.0, 200.0));
    assert_rect(&output, first, Rect::new(75.0, 45.0, 50.0, 40.0));
    assert_rect(&output, second, Rect::new(60.0, 95.0, 80.0, 60.0));
}

#[test]
fn inline_flex_lays_out_like_flex() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::InlineFlex,
        width: px(200.0),
        height: px(50.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let child_style = ComputedStyle {
        width: px(50.0),
        height: px(50.0),
        ..ComputedStyle::default()
    };
    let first = node(&mut engine, child_style.clone());
    let second = node(&mut engine, child_style);

    engine.set_children(root, &[first, second]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    assert_rect(&output, first, Rect::new(0.0, 0.0, 50.0, 50.0));
    assert_rect(&output, second, Rect::new(50.0, 0.0, 50.0, 50.0));
}

#[test]
fn grid_equal_columns_with_gap() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Grid,
        width: px(200.0),
        height: px(100.0),
        grid_columns: GridTemplate::EqualColumns(2),
        column_gap: px(10.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let child_style = ComputedStyle {
        height: px(50.0),
        ..ComputedStyle::default()
    };
    let first = node(&mut engine, child_style.clone());
    let second = node(&mut engine, child_style);

    engine.set_children(root, &[first, second]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    assert_rect(&output, first, Rect::new(0.0, 0.0, 95.0, 50.0));
    assert_rect(&output, second, Rect::new(105.0, 0.0, 95.0, 50.0));
}

#[test]
fn grid_explicit_tracks_and_gaps() {
    const COLUMNS: &[GridTrack] = &[GridTrack::px(100.0), GridTrack::fr(1.0)];
    const ROWS: &[GridTrack] = &[GridTrack::px(40.0), GridTrack::fr(1.0)];

    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Grid,
        width: px(300.0),
        height: px(140.0),
        grid_columns: GridTemplate::Tracks(COLUMNS),
        grid_rows: GridTemplate::Tracks(ROWS),
        column_gap: px(10.0),
        row_gap: px(20.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let first = node(&mut engine, ComputedStyle::default());
    let second = node(&mut engine, ComputedStyle::default());
    let third = node(&mut engine, ComputedStyle::default());

    engine.set_children(root, &[first, second, third]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    assert_rect(&output, first, Rect::new(0.0, 0.0, 100.0, 40.0));
    assert_rect(&output, second, Rect::new(110.0, 0.0, 190.0, 40.0));
    assert_rect(&output, third, Rect::new(0.0, 60.0, 100.0, 80.0));
}

#[test]
fn grid_span_places_item_across_columns() {
    const COLUMNS: &[GridTrack] = &[GridTrack::fr(1.0), GridTrack::fr(1.0)];
    const ROWS: &[GridTrack] = &[GridTrack::px(25.0), GridTrack::px(25.0)];

    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Grid,
        width: px(200.0),
        height: px(100.0),
        grid_columns: GridTemplate::Tracks(COLUMNS),
        grid_rows: GridTemplate::Tracks(ROWS),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let spanning_style = ComputedStyle {
        grid_column_span: 2,
        ..ComputedStyle::default()
    };
    let spanning = node(&mut engine, spanning_style);
    let next = node(&mut engine, ComputedStyle::default());

    engine.set_children(root, &[spanning, next]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    assert_rect(&output, spanning, Rect::new(0.0, 0.0, 200.0, 25.0));
    assert_rect(&output, next, Rect::new(0.0, 25.0, 100.0, 25.0));
}

#[test]
fn absolute_in_relative_positions_against_ancestor() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        position: Position::Relative,
        width: px(400.0),
        height: px(300.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let flow_style = ComputedStyle {
        height: px(40.0),
        ..ComputedStyle::default()
    };
    let flow = node(&mut engine, flow_style);

    let absolute_style = ComputedStyle {
        position: Position::Absolute,
        inset_left: px(10.0),
        inset_top: px(20.0),
        width: px(50.0),
        height: px(30.0),
        ..ComputedStyle::default()
    };
    let absolute = node(&mut engine, absolute_style);

    let corner_style = ComputedStyle {
        position: Position::Absolute,
        inset_right: px(10.0),
        inset_bottom: px(10.0),
        width: px(60.0),
        height: px(20.0),
        ..ComputedStyle::default()
    };
    let corner = node(&mut engine, corner_style);

    engine.set_children(root, &[flow, absolute, corner]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    assert_rect(&output, flow, Rect::new(0.0, 0.0, 400.0, 40.0));
    assert_rect(&output, absolute, Rect::new(10.0, 20.0, 50.0, 30.0));
    assert_rect(&output, corner, Rect::new(330.0, 270.0, 60.0, 20.0));
}

#[test]
fn absolute_uses_nearest_positioned_ancestor_and_local_parent_coordinates() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        position: Position::Relative,
        width: px(400.0),
        height: px(300.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let wrapper_style = ComputedStyle {
        width: px(200.0),
        height: px(100.0),
        position: Position::Relative,
        margin_left: px(30.0),
        margin_top: px(20.0),
        ..ComputedStyle::default()
    };
    let wrapper = node(&mut engine, wrapper_style);

    let absolute_style = ComputedStyle {
        position: Position::Absolute,
        inset_left: px(10.0),
        inset_top: px(15.0),
        width: px(40.0),
        height: px(20.0),
        ..ComputedStyle::default()
    };
    let absolute = node(&mut engine, absolute_style);

    engine.set_children(wrapper, &[absolute]);
    engine.set_children(root, &[wrapper]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    assert_rect(&output, wrapper, Rect::new(30.0, 20.0, 200.0, 100.0));
    assert_rect(&output, absolute, Rect::new(10.0, 15.0, 40.0, 20.0));
}

#[test]
fn absolute_in_static_wrapper_is_reported_relative_to_tree_parent() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        position: Position::Relative,
        width: px(400.0),
        height: px(300.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let wrapper_style = ComputedStyle {
        width: px(200.0),
        height: px(100.0),
        margin_left: px(50.0),
        margin_top: px(25.0),
        ..ComputedStyle::default()
    };
    let wrapper = node(&mut engine, wrapper_style);

    let absolute_style = ComputedStyle {
        position: Position::Absolute,
        inset_left: px(10.0),
        inset_top: px(15.0),
        width: px(40.0),
        height: px(20.0),
        ..ComputedStyle::default()
    };
    let absolute = node(&mut engine, absolute_style);

    engine.set_children(wrapper, &[absolute]);
    engine.set_children(root, &[wrapper]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    assert_rect(&output, wrapper, Rect::new(50.0, 25.0, 200.0, 100.0));
    assert_rect(&output, absolute, Rect::new(-40.0, -10.0, 40.0, 20.0));
    let wrapper_rect = output.get(wrapper).expect("wrapper").rect;
    let absolute_rect = output.get(absolute).expect("absolute").rect;
    assert!(approx(wrapper_rect.origin.x + absolute_rect.origin.x, 10.0));
    assert!(approx(wrapper_rect.origin.y + absolute_rect.origin.y, 15.0));
}

#[test]
fn fixed_is_positioned_relative_to_the_window() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        position: Position::Relative,
        width: px(400.0),
        height: px(300.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let wrapper_style = ComputedStyle {
        position: Position::Relative,
        width: px(200.0),
        height: px(100.0),
        margin_left: px(40.0),
        margin_top: px(20.0),
        ..ComputedStyle::default()
    };
    let wrapper = node(&mut engine, wrapper_style);

    let fixed_style = ComputedStyle {
        position: Position::Fixed,
        inset_left: px(10.0),
        inset_top: px(10.0),
        width: px(50.0),
        height: px(20.0),
        ..ComputedStyle::default()
    };
    let fixed = node(&mut engine, fixed_style);

    engine.set_children(wrapper, &[fixed]);
    engine.set_children(root, &[wrapper]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    assert_rect(&output, wrapper, Rect::new(40.0, 20.0, 200.0, 100.0));
    // Reported relative to its tree parent; window position is parent + local.
    assert_rect(&output, fixed, Rect::new(-30.0, -10.0, 50.0, 20.0));
    let wrapper_rect = output.get(wrapper).expect("wrapper").rect;
    let fixed_rect = output.get(fixed).expect("fixed").rect;
    assert!(approx(wrapper_rect.origin.x + fixed_rect.origin.x, 10.0));
    assert!(approx(wrapper_rect.origin.y + fixed_rect.origin.y, 10.0));
}

#[test]
fn hidden_nodes_are_removed_from_layout() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        width: px(200.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let hidden_style = ComputedStyle {
        display: Display::None,
        height: px(50.0),
        ..ComputedStyle::default()
    };
    let hidden = node(&mut engine, hidden_style);
    let hidden_child_style = ComputedStyle {
        height: px(30.0),
        ..ComputedStyle::default()
    };
    let hidden_child = node(&mut engine, hidden_child_style);

    let visible_style = ComputedStyle {
        height: px(20.0),
        ..ComputedStyle::default()
    };
    let visible = node(&mut engine, visible_style);

    engine.set_children(hidden, &[hidden_child]);
    engine.set_children(root, &[hidden, visible]);
    let output = empty_compute(&mut engine, root, Size::new(400.0, 300.0));

    assert_rect(&output, root, Rect::new(0.0, 0.0, 200.0, 20.0));
    assert_rect(&output, hidden, Rect::ZERO);
    assert_rect(&output, hidden_child, Rect::ZERO);
    assert_rect(&output, visible, Rect::new(0.0, 0.0, 200.0, 20.0));
}

#[test]
fn aspect_ratio_and_min_max_sizes() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        width: px(400.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let aspect_style = ComputedStyle {
        width: px(200.0),
        aspect_ratio: Some(2.0),
        ..ComputedStyle::default()
    };
    let aspect = node(&mut engine, aspect_style);

    let min_style = ComputedStyle {
        width: px(20.0),
        min_width: px(80.0),
        height: px(10.0),
        ..ComputedStyle::default()
    };
    let min = node(&mut engine, min_style);

    let max_style = ComputedStyle {
        width: px(200.0),
        max_width: px(120.0),
        height: px(10.0),
        ..ComputedStyle::default()
    };
    let max = node(&mut engine, max_style);

    let clamped_auto_style = ComputedStyle {
        max_width: px(100.0),
        height: px(10.0),
        ..ComputedStyle::default()
    };
    let clamped_auto = node(&mut engine, clamped_auto_style);

    let ratio_from_height_style = ComputedStyle {
        height: px(40.0),
        aspect_ratio: Some(0.5),
        ..ComputedStyle::default()
    };
    let ratio_from_height = node(&mut engine, ratio_from_height_style);

    let min_height_style = ComputedStyle {
        height: px(5.0),
        min_height: px(25.0),
        ..ComputedStyle::default()
    };
    let min_height = node(&mut engine, min_height_style);

    let max_height_style = ComputedStyle {
        height: px(100.0),
        max_height: px(60.0),
        ..ComputedStyle::default()
    };
    let max_height = node(&mut engine, max_height_style);

    engine.set_children(
        root,
        &[
            aspect,
            min,
            max,
            clamped_auto,
            ratio_from_height,
            min_height,
            max_height,
        ],
    );
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    assert_rect(&output, aspect, Rect::new(0.0, 0.0, 200.0, 100.0));
    assert_rect(&output, min, Rect::new(0.0, 100.0, 80.0, 10.0));
    assert_rect(&output, max, Rect::new(0.0, 110.0, 120.0, 10.0));
    assert_rect(&output, clamped_auto, Rect::new(0.0, 120.0, 100.0, 10.0));
    assert_rect(
        &output,
        ratio_from_height,
        Rect::new(0.0, 130.0, 20.0, 40.0),
    );
    assert_rect(&output, min_height, Rect::new(0.0, 170.0, 400.0, 25.0));
    assert_rect(&output, max_height, Rect::new(0.0, 195.0, 400.0, 60.0));
    assert_size(output.root_size, Size::new(400.0, 255.0));
}

#[test]
fn nested_percentages_and_rem_lengths() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        width: px(400.0),
        height: px(300.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let half_style = ComputedStyle {
        width: Length::percent(50.0),
        height: Length::percent(50.0),
        ..ComputedStyle::default()
    };
    let half = node(&mut engine, half_style);

    let quarter_style = ComputedStyle {
        width: Length::percent(50.0),
        height: Length::percent(50.0),
        ..ComputedStyle::default()
    };
    let quarter = node(&mut engine, quarter_style);

    let rem_style = ComputedStyle {
        width: Length::rem(10.0),
        height: Length::rem(2.0),
        ..ComputedStyle::default()
    };
    let rem_node = node(&mut engine, rem_style);

    let rem_child_style = ComputedStyle {
        width: Length::percent(25.0),
        height: Length::rem(1.0),
        ..ComputedStyle::default()
    };
    let rem_child = node(&mut engine, rem_child_style);

    engine.set_children(half, &[quarter]);
    engine.set_children(rem_node, &[rem_child]);
    engine.set_children(root, &[half, rem_node]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    assert_rect(&output, half, Rect::new(0.0, 0.0, 200.0, 150.0));
    assert_rect(&output, quarter, Rect::new(0.0, 0.0, 100.0, 75.0));
    assert_rect(&output, rem_node, Rect::new(0.0, 150.0, 160.0, 32.0));
    assert_rect(&output, rem_child, Rect::new(0.0, 0.0, 40.0, 16.0));
}

#[test]
fn overflow_reports_scrollable_content_size() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        width: px(100.0),
        height: px(50.0),
        overflow_x: Overflow::Hidden,
        overflow_y: Overflow::Scroll,
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let child_style = ComputedStyle {
        height: px(200.0),
        ..ComputedStyle::default()
    };
    let child = node(&mut engine, child_style);

    engine.set_children(root, &[child]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    assert_rect(&output, root, Rect::new(0.0, 0.0, 100.0, 50.0));
    assert_rect(&output, child, Rect::new(0.0, 0.0, 100.0, 200.0));
    let root_layout = output.get(root).expect("root layout");
    assert_size(root_layout.content_size, Size::new(100.0, 200.0));
}

#[test]
fn overflow_scroll_container_shrinks_below_content() {
    let mut engine = TaffyLayoutEngine::new();

    let make_item =
        |engine: &mut TaffyLayoutEngine, overflow: bool| -> (LayoutId, LayoutId, LayoutId) {
            let root_style = ComputedStyle {
                display: Display::Flex,
                width: px(100.0),
                height: px(50.0),
                ..ComputedStyle::default()
            };
            let root = engine.create_node(&root_style);

            let (overflow_x, overflow_y) = if overflow {
                (Overflow::Auto, Overflow::Hidden)
            } else {
                (Overflow::Visible, Overflow::Visible)
            };
            let item_style = ComputedStyle {
                height: px(20.0),
                overflow_x,
                overflow_y,
                ..ComputedStyle::default()
            };
            let item = engine.create_node(&item_style);

            let content_style = ComputedStyle {
                width: px(200.0),
                height: px(20.0),
                ..ComputedStyle::default()
            };
            let content = engine.create_node(&content_style);

            engine.set_children(item, &[content]);
            engine.set_children(root, &[item]);
            (root, item, content)
        };

    let (visible_root, visible_item, _) = make_item(&mut engine, false);
    let (hidden_root, hidden_item, _) = make_item(&mut engine, true);

    let visible_output = empty_compute(&mut engine, visible_root, Size::new(800.0, 600.0));
    let hidden_output = empty_compute(&mut engine, hidden_root, Size::new(800.0, 600.0));

    let visible_rect = visible_output.get(visible_item).expect("visible item").rect;
    let hidden_rect = hidden_output.get(hidden_item).expect("hidden item").rect;
    assert!(approx(visible_rect.size.width, 200.0));
    assert!(approx(hidden_rect.size.width, 100.0));
}

#[test]
fn measure_callback_sizes_text_and_image_leaves() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Flex,
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::FlexStart,
        width: px(200.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let leaf = node(&mut engine, ComputedStyle::default());
    engine.mark_measured(leaf, true);
    engine.set_children(root, &[leaf]);

    let mut seen_node = None;
    let output = engine.compute(root, Size::new(800.0, 600.0), 1.0, &mut |input| {
        seen_node = Some(input.node);
        Size::new(120.0, 30.0)
    });

    assert_eq!(seen_node, Some(leaf));
    assert_rect(&output, leaf, Rect::new(0.0, 0.0, 120.0, 30.0));
    assert_size(output.root_size, Size::new(200.0, 30.0));
}

#[test]
fn measure_receives_content_box_space_and_can_be_disabled() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        width: px(200.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let leaf_style = ComputedStyle {
        width: px(100.0),
        padding_top: px(5.0),
        padding_right: px(5.0),
        padding_bottom: px(5.0),
        padding_left: px(5.0),
        ..ComputedStyle::default()
    };
    let leaf = node(&mut engine, leaf_style);
    engine.mark_measured(leaf, true);
    engine.set_children(root, &[leaf]);

    let mut inputs: Vec<MeasureInput> = Vec::new();
    let output = engine.compute(root, Size::new(800.0, 600.0), 1.0, &mut |input| {
        inputs.push(input);
        Size::new(50.0, 30.0)
    });

    assert_rect(&output, leaf, Rect::new(0.0, 0.0, 100.0, 40.0));
    assert!(!inputs.is_empty());
    assert!(inputs.iter().all(|input| input.node == leaf));
    assert!(inputs.iter().any(|input| {
        input.available_width == AvailableSpace::Definite(90.0)
            && input.available_height == AvailableSpace::MaxContent
    }));

    engine.mark_measured(leaf, false);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));
    assert_rect(&output, leaf, Rect::new(0.0, 0.0, 100.0, 10.0));
}

#[test]
fn cache_only_remeasures_dirty_subtree() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        width: px(400.0),
        height: px(200.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let container_style = ComputedStyle {
        width: px(100.0),
        ..ComputedStyle::default()
    };
    let container_a = node(&mut engine, container_style.clone());
    let container_b = node(&mut engine, container_style);

    let leaf_a = node(&mut engine, ComputedStyle::default());
    let leaf_b = node(&mut engine, ComputedStyle::default());
    engine.mark_measured(leaf_a, true);
    engine.mark_measured(leaf_b, true);
    engine.set_children(container_a, &[leaf_a]);
    engine.set_children(container_b, &[leaf_b]);
    engine.set_children(root, &[container_a, container_b]);

    let mut counts: HashMap<LayoutId, usize> = HashMap::new();
    let mut size_a = Size::new(50.0, 20.0);
    let run =
        |engine: &mut TaffyLayoutEngine, counts: &mut HashMap<LayoutId, usize>, size_a: Size| {
            engine.compute(root, Size::new(800.0, 600.0), 1.0, &mut |input| {
                *counts.entry(input.node).or_default() += 1;
                if input.node == leaf_a {
                    size_a
                } else {
                    Size::new(50.0, 20.0)
                }
            })
        };

    let output = run(&mut engine, &mut counts, size_a);
    assert!(*counts.get(&leaf_a).unwrap_or(&0) > 0);
    assert!(*counts.get(&leaf_b).unwrap_or(&0) > 0);
    assert_rect(&output, container_a, Rect::new(0.0, 0.0, 100.0, 20.0));
    assert_rect(&output, container_b, Rect::new(0.0, 20.0, 100.0, 20.0));

    counts.clear();
    size_a = Size::new(50.0, 30.0);
    engine.mark_dirty(leaf_a);
    let output = run(&mut engine, &mut counts, size_a);

    assert!(*counts.get(&leaf_a).unwrap_or(&0) > 0);
    assert_eq!(counts.get(&leaf_b).copied().unwrap_or(0), 0);
    assert_rect(&output, container_a, Rect::new(0.0, 0.0, 100.0, 30.0));
    assert_rect(&output, container_b, Rect::new(0.0, 30.0, 100.0, 20.0));
}

#[test]
fn rounding_is_stable_for_nested_nodes_and_scale() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        width: px(100.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let child_style = ComputedStyle {
        height: px(10.25),
        ..ComputedStyle::default()
    };
    let first = node(&mut engine, child_style.clone());
    let second = node(&mut engine, child_style.clone());
    let third = node(&mut engine, child_style);

    engine.set_children(root, &[first, second, third]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    // Layout is computed with scale 1 here: edges snap to whole logical pixels.
    assert_rect(&output, root, Rect::new(0.0, 0.0, 100.0, 31.0));
    assert_rect(&output, first, Rect::new(0.0, 0.0, 100.0, 10.0));
    assert_rect(&output, second, Rect::new(0.0, 10.0, 100.0, 11.0));
    assert_rect(&output, third, Rect::new(0.0, 21.0, 100.0, 10.0));

    let output = engine.compute(root, Size::new(800.0, 600.0), 2.0, &mut |_| Size::ZERO);
    assert_rect(&output, root, Rect::new(0.0, 0.0, 100.0, 31.0));
    assert_rect(&output, first, Rect::new(0.0, 0.0, 100.0, 10.5));
    assert_rect(&output, second, Rect::new(0.0, 10.5, 100.0, 10.0));
    assert_rect(&output, third, Rect::new(0.0, 20.5, 100.0, 10.5));

    let first_rect = output.get(first).expect("first").rect;
    let second_rect = output.get(second).expect("second").rect;
    let third_rect = output.get(third).expect("third").rect;
    for value in [
        first_rect.origin.y,
        second_rect.origin.y,
        third_rect.origin.y,
        third_rect.origin.y + third_rect.size.height,
    ] {
        let scaled = value * 2.0;
        assert!(
            approx(scaled, scaled.round()),
            "edge {value} is off the 2x pixel grid"
        );
    }
    assert!(approx(
        second_rect.origin.y,
        first_rect.origin.y + first_rect.size.height
    ));
    assert!(approx(
        third_rect.origin.y,
        second_rect.origin.y + second_rect.size.height
    ));
    assert!(approx(
        third_rect.origin.y + third_rect.size.height,
        output.root_size.height
    ));
}

#[test]
fn nested_fractional_offsets_do_not_drift() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        width: px(100.0),
        height: px(50.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let parent_style = ComputedStyle {
        width: px(10.0),
        height: px(20.0),
        margin_left: px(0.25),
        margin_top: px(0.25),
        ..ComputedStyle::default()
    };
    let parent = node(&mut engine, parent_style);

    let child_style = ComputedStyle {
        width: px(5.0),
        height: px(5.0),
        margin_left: px(0.25),
        margin_top: px(0.25),
        ..ComputedStyle::default()
    };
    let child = node(&mut engine, child_style);

    engine.set_children(parent, &[child]);
    engine.set_children(root, &[parent]);

    let output = engine.compute(root, Size::new(800.0, 600.0), 2.0, &mut |_| Size::ZERO);
    let parent_rect = output.get(parent).expect("parent").rect;
    let child_rect = output.get(child).expect("child").rect;
    // 0.25 snaps to 0.5 at 2x; the child's 0.25 offset lands on the same edge.
    assert!(approx(parent_rect.origin.x, 0.5));
    assert!(approx(parent_rect.origin.y, 0.5));
    assert!(approx(child_rect.origin.x, 0.0));
    assert!(approx(child_rect.origin.y, 0.0));
    assert_rect(&output, child, Rect::new(0.0, 0.0, 5.0, 5.0));
}

#[test]
fn empty_children_and_node_lifecycle() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        width: px(200.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);
    let child_style = ComputedStyle {
        height: px(30.0),
        ..ComputedStyle::default()
    };
    let child = node(&mut engine, child_style);
    assert_eq!(engine.node_count(), 2);

    engine.set_children(root, &[]);
    let output = empty_compute(&mut engine, root, Size::new(400.0, 300.0));
    assert_rect(&output, root, Rect::new(0.0, 0.0, 200.0, 0.0));
    assert!(output.get(child).is_none());

    engine.set_children(root, &[child]);
    let output = empty_compute(&mut engine, root, Size::new(400.0, 300.0));
    assert_rect(&output, root, Rect::new(0.0, 0.0, 200.0, 30.0));
    assert_rect(&output, child, Rect::new(0.0, 0.0, 200.0, 30.0));

    let updated_style = ComputedStyle {
        height: px(40.0),
        ..ComputedStyle::default()
    };
    engine.update_node(child, &updated_style);
    let output = empty_compute(&mut engine, root, Size::new(400.0, 300.0));
    assert_rect(&output, root, Rect::new(0.0, 0.0, 200.0, 40.0));
    assert_rect(&output, child, Rect::new(0.0, 0.0, 200.0, 40.0));

    engine.remove_node(child);
    assert_eq!(engine.node_count(), 1);
    let output = empty_compute(&mut engine, root, Size::new(400.0, 300.0));
    assert_rect(&output, root, Rect::new(0.0, 0.0, 200.0, 0.0));
    assert!(output.get(child).is_none());

    engine.remove_node(child);
    assert_eq!(engine.node_count(), 1);
}

#[test]
fn block_space_adds_margins_and_collapses_vertically() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Block,
        width: px(200.0),
        space_x: px(6.0),
        space_y: px(8.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let first_style = ComputedStyle {
        width: px(30.0),
        height: px(10.0),
        margin_bottom: px(10.0),
        ..ComputedStyle::default()
    };
    let first = node(&mut engine, first_style);
    let second_style = ComputedStyle {
        width: px(30.0),
        height: px(10.0),
        margin_top: px(4.0),
        margin_left: px(4.0),
        ..ComputedStyle::default()
    };
    let second = node(&mut engine, second_style);

    engine.set_children(root, &[first, second]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    // The second child gets margin-top 4 + space-y 8 = 12; it collapses with the
    // first child's margin-bottom 10 to 12 (not 10 + 12).
    assert_rect(&output, first, Rect::new(0.0, 0.0, 30.0, 10.0));
    assert_rect(&output, second, Rect::new(10.0, 22.0, 30.0, 10.0));
    assert_rect(&output, root, Rect::new(0.0, 0.0, 200.0, 32.0));
}

#[test]
fn flex_row_space_x_adds_to_gap_and_own_margin() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Flex,
        flex_direction: FlexDirection::Row,
        width: px(300.0),
        height: px(50.0),
        column_gap: px(10.0),
        space_x: px(5.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let item_style = ComputedStyle {
        width: px(20.0),
        height: px(20.0),
        ..ComputedStyle::default()
    };
    let first = node(&mut engine, item_style.clone());
    let second_style = ComputedStyle {
        margin_left: px(3.0),
        ..item_style.clone()
    };
    let second = node(&mut engine, second_style);
    let third = node(&mut engine, item_style);

    engine.set_children(root, &[first, second, third]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    assert_rect(&output, first, Rect::new(0.0, 0.0, 20.0, 20.0));
    // gap 10 + own margin 3 + space-x 5
    assert_rect(&output, second, Rect::new(38.0, 0.0, 20.0, 20.0));
    // second ends at 58, gap 10, space-x 5
    assert_rect(&output, third, Rect::new(73.0, 0.0, 20.0, 20.0));
}

#[test]
fn flex_column_space_y_adds_to_gap() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Flex,
        flex_direction: FlexDirection::Column,
        width: px(100.0),
        height: px(100.0),
        row_gap: px(6.0),
        space_y: px(4.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let item_style = ComputedStyle {
        width: px(20.0),
        height: px(10.0),
        ..ComputedStyle::default()
    };
    let first = node(&mut engine, item_style.clone());
    let second = node(&mut engine, item_style.clone());
    let third = node(&mut engine, item_style);

    engine.set_children(root, &[first, second, third]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    assert_rect(&output, first, Rect::new(0.0, 0.0, 20.0, 10.0));
    // 10 + gap 6 + space-y 4
    assert_rect(&output, second, Rect::new(0.0, 20.0, 20.0, 10.0));
    // 20 + 10 + gap 6 + space-y 4
    assert_rect(&output, third, Rect::new(0.0, 40.0, 20.0, 10.0));
}

#[test]
fn grid_space_x_adds_to_gap() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Grid,
        width: px(200.0),
        height: px(100.0),
        grid_columns: GridTemplate::EqualColumns(2),
        column_gap: px(10.0),
        space_x: px(8.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let item_style = ComputedStyle {
        width: px(30.0),
        height: px(20.0),
        ..ComputedStyle::default()
    };
    let first = node(&mut engine, item_style.clone());
    let second = node(&mut engine, item_style);

    engine.set_children(root, &[first, second]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    assert_rect(&output, first, Rect::new(0.0, 0.0, 30.0, 20.0));
    // Second column starts at 95 + gap 10 = 105; space-x adds 8.
    assert_rect(&output, second, Rect::new(113.0, 0.0, 30.0, 20.0));
}

#[test]
fn space_skips_hidden_and_out_of_flow_children() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Block,
        position: Position::Relative,
        width: px(200.0),
        space_y: px(8.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);

    let hidden_style = ComputedStyle {
        display: Display::None,
        height: px(30.0),
        ..ComputedStyle::default()
    };
    let hidden = node(&mut engine, hidden_style.clone());
    let absolute_style = ComputedStyle {
        position: Position::Absolute,
        inset_left: px(0.0),
        inset_top: px(0.0),
        width: px(10.0),
        height: px(10.0),
        ..ComputedStyle::default()
    };
    let absolute = node(&mut engine, absolute_style);
    let fixed_style = ComputedStyle {
        position: Position::Fixed,
        inset_left: px(0.0),
        inset_top: px(0.0),
        width: px(10.0),
        height: px(10.0),
        ..ComputedStyle::default()
    };
    let fixed = node(&mut engine, fixed_style);
    let flow_style = ComputedStyle {
        height: px(10.0),
        ..ComputedStyle::default()
    };
    let first_visible = node(&mut engine, flow_style.clone());
    let second_visible = node(&mut engine, flow_style.clone());
    let hidden_middle = node(&mut engine, hidden_style);
    let third_visible = node(&mut engine, flow_style);

    engine.set_children(
        root,
        &[
            hidden,
            absolute,
            fixed,
            first_visible,
            second_visible,
            hidden_middle,
            third_visible,
        ],
    );
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));

    assert_rect(&output, hidden, Rect::ZERO);
    assert_rect(&output, hidden_middle, Rect::ZERO);
    assert_rect(&output, absolute, Rect::new(0.0, 0.0, 10.0, 10.0));
    assert_rect(&output, fixed, Rect::new(0.0, 0.0, 10.0, 10.0));
    assert_rect(&output, first_visible, Rect::new(0.0, 0.0, 200.0, 10.0));
    assert_rect(&output, second_visible, Rect::new(0.0, 18.0, 200.0, 10.0));
    assert_rect(&output, third_visible, Rect::new(0.0, 36.0, 200.0, 10.0));
    assert_rect(&output, root, Rect::new(0.0, 0.0, 200.0, 46.0));
}

#[test]
fn space_recomputes_when_children_are_reordered() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Block,
        width: px(100.0),
        space_y: px(5.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);
    let short_style = ComputedStyle {
        height: px(10.0),
        ..ComputedStyle::default()
    };
    let tall_style = ComputedStyle {
        height: px(20.0),
        ..ComputedStyle::default()
    };
    let short = node(&mut engine, short_style);
    let tall = node(&mut engine, tall_style);

    engine.set_children(root, &[short, tall]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));
    assert_rect(&output, short, Rect::new(0.0, 0.0, 100.0, 10.0));
    assert_rect(&output, tall, Rect::new(0.0, 15.0, 100.0, 20.0));
    assert_rect(&output, root, Rect::new(0.0, 0.0, 100.0, 35.0));

    engine.set_children(root, &[tall, short]);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));
    assert_rect(&output, tall, Rect::new(0.0, 0.0, 100.0, 20.0));
    assert_rect(&output, short, Rect::new(0.0, 25.0, 100.0, 10.0));
    assert_rect(&output, root, Rect::new(0.0, 0.0, 100.0, 35.0));
}

#[test]
fn space_recomputes_when_parent_style_changes() {
    let mut engine = TaffyLayoutEngine::new();
    let plain_style = ComputedStyle {
        display: Display::Block,
        width: px(100.0),
        ..ComputedStyle::default()
    };
    let spaced_style = ComputedStyle {
        space_y: px(6.0),
        ..plain_style.clone()
    };
    let root = node(&mut engine, plain_style.clone());

    let child_style = ComputedStyle {
        height: px(10.0),
        ..ComputedStyle::default()
    };
    let first = node(&mut engine, child_style.clone());
    let second = node(&mut engine, child_style);
    engine.set_children(root, &[first, second]);

    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));
    assert_rect(&output, second, Rect::new(0.0, 10.0, 100.0, 10.0));

    engine.update_node(root, &spaced_style);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));
    assert_rect(&output, second, Rect::new(0.0, 16.0, 100.0, 10.0));
    assert_rect(&output, root, Rect::new(0.0, 0.0, 100.0, 26.0));

    engine.update_node(root, &plain_style);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));
    assert_rect(&output, second, Rect::new(0.0, 10.0, 100.0, 10.0));
    assert_rect(&output, root, Rect::new(0.0, 0.0, 100.0, 20.0));
}

#[test]
fn space_recomputes_when_child_display_or_position_changes() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Block,
        position: Position::Relative,
        width: px(100.0),
        space_y: px(6.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);
    let visible_style = ComputedStyle {
        height: px(10.0),
        ..ComputedStyle::default()
    };
    let hidden_style = ComputedStyle {
        display: Display::None,
        ..visible_style.clone()
    };
    let a = node(&mut engine, visible_style.clone());
    let b = node(&mut engine, visible_style.clone());
    let c = node(&mut engine, visible_style.clone());
    engine.set_children(root, &[a, b, c]);

    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));
    assert_rect(&output, a, Rect::new(0.0, 0.0, 100.0, 10.0));
    assert_rect(&output, b, Rect::new(0.0, 16.0, 100.0, 10.0));
    assert_rect(&output, c, Rect::new(0.0, 32.0, 100.0, 10.0));

    engine.update_node(a, &hidden_style);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));
    assert_rect(&output, b, Rect::new(0.0, 0.0, 100.0, 10.0));
    assert_rect(&output, c, Rect::new(0.0, 16.0, 100.0, 10.0));
    assert_rect(&output, root, Rect::new(0.0, 0.0, 100.0, 26.0));

    engine.update_node(a, &visible_style);
    let relative_b_style = ComputedStyle {
        position: Position::Absolute,
        inset_left: px(0.0),
        inset_top: px(0.0),
        width: px(10.0),
        height: px(10.0),
        ..ComputedStyle::default()
    };
    engine.update_node(b, &relative_b_style);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));
    assert_rect(&output, a, Rect::new(0.0, 0.0, 100.0, 10.0));
    assert_rect(&output, b, Rect::new(0.0, 0.0, 10.0, 10.0));
    assert_rect(&output, c, Rect::new(0.0, 16.0, 100.0, 10.0));
    assert_rect(&output, root, Rect::new(0.0, 0.0, 100.0, 26.0));
}

#[test]
fn remove_node_recomputes_space_for_remaining_children() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Block,
        width: px(100.0),
        space_y: px(5.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);
    let child_style = ComputedStyle {
        height: px(10.0),
        ..ComputedStyle::default()
    };
    let a = node(&mut engine, child_style.clone());
    let b = node(&mut engine, child_style.clone());
    let c = node(&mut engine, child_style);
    engine.set_children(root, &[a, b, c]);

    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));
    assert_rect(&output, a, Rect::new(0.0, 0.0, 100.0, 10.0));
    assert_rect(&output, b, Rect::new(0.0, 15.0, 100.0, 10.0));
    assert_rect(&output, c, Rect::new(0.0, 30.0, 100.0, 10.0));

    engine.remove_node(a);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));
    assert!(output.get(a).is_none());
    assert_rect(&output, b, Rect::new(0.0, 0.0, 100.0, 10.0));
    assert_rect(&output, c, Rect::new(0.0, 15.0, 100.0, 10.0));
    assert_rect(&output, root, Rect::new(0.0, 0.0, 100.0, 25.0));

    engine.remove_node(b);
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));
    assert!(output.get(b).is_none());
    assert_rect(&output, c, Rect::new(0.0, 0.0, 100.0, 10.0));
    assert_rect(&output, root, Rect::new(0.0, 0.0, 100.0, 10.0));
}

#[test]
fn space_keeps_auto_margin_of_child() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Flex,
        flex_direction: FlexDirection::Row,
        width: px(100.0),
        height: px(20.0),
        space_x: px(10.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);
    let item_style = ComputedStyle {
        width: px(10.0),
        height: px(20.0),
        ..ComputedStyle::default()
    };
    let first = node(&mut engine, item_style.clone());
    let auto_margin_style = ComputedStyle {
        margin_left: Length::Auto,
        ..item_style
    };
    let second = node(&mut engine, auto_margin_style);
    engine.set_children(root, &[first, second]);

    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));
    assert_rect(&output, first, Rect::new(0.0, 0.0, 10.0, 20.0));
    // The auto margin absorbs the free space; space-x does not replace it.
    assert_rect(&output, second, Rect::new(90.0, 0.0, 10.0, 20.0));
}

#[test]
fn order_sorts_flex_children_stably_and_updates() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Flex,
        flex_direction: FlexDirection::Row,
        width: px(200.0),
        height: px(20.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);
    let item_style = ComputedStyle {
        width: px(20.0),
        height: px(20.0),
        ..ComputedStyle::default()
    };
    let a = node(
        &mut engine,
        ComputedStyle {
            order: 1,
            ..item_style.clone()
        },
    );
    let b = node(&mut engine, item_style.clone());
    let c = node(&mut engine, item_style.clone());
    engine.set_children(root, &[a, b, c]);

    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));
    assert_rect(&output, b, Rect::new(0.0, 0.0, 20.0, 20.0));
    assert_rect(&output, c, Rect::new(20.0, 0.0, 20.0, 20.0));
    assert_rect(&output, a, Rect::new(40.0, 0.0, 20.0, 20.0));

    engine.update_node(
        a,
        &ComputedStyle {
            order: -1,
            ..item_style
        },
    );
    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));
    assert_rect(&output, a, Rect::new(0.0, 0.0, 20.0, 20.0));
    assert_rect(&output, b, Rect::new(20.0, 0.0, 20.0, 20.0));
    assert_rect(&output, c, Rect::new(40.0, 0.0, 20.0, 20.0));
}

#[test]
fn order_sorts_grid_children() {
    const ROWS: &[GridTrack] = &[GridTrack::px(30.0), GridTrack::px(30.0)];

    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Grid,
        width: px(100.0),
        height: px(60.0),
        grid_columns: GridTemplate::EqualColumns(2),
        grid_rows: GridTemplate::Tracks(ROWS),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);
    let a = node(
        &mut engine,
        ComputedStyle {
            order: 2,
            ..ComputedStyle::default()
        },
    );
    let b = node(
        &mut engine,
        ComputedStyle {
            order: 1,
            ..ComputedStyle::default()
        },
    );
    let c = node(&mut engine, ComputedStyle::default());
    engine.set_children(root, &[a, b, c]);

    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));
    assert_rect(&output, c, Rect::new(0.0, 0.0, 50.0, 30.0));
    assert_rect(&output, b, Rect::new(50.0, 0.0, 50.0, 30.0));
    assert_rect(&output, a, Rect::new(0.0, 30.0, 50.0, 30.0));
}

#[test]
fn order_is_ignored_in_block_layout() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Block,
        width: px(100.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);
    let a = node(
        &mut engine,
        ComputedStyle {
            height: px(10.0),
            order: 5,
            ..ComputedStyle::default()
        },
    );
    let b = node(
        &mut engine,
        ComputedStyle {
            height: px(20.0),
            order: -5,
            ..ComputedStyle::default()
        },
    );
    engine.set_children(root, &[a, b]);

    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));
    assert_rect(&output, a, Rect::new(0.0, 0.0, 100.0, 10.0));
    assert_rect(&output, b, Rect::new(0.0, 10.0, 100.0, 20.0));
}

#[test]
fn space_follows_logical_order_with_order_sorting() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Flex,
        flex_direction: FlexDirection::Row,
        width: px(200.0),
        height: px(20.0),
        space_x: px(5.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);
    let item_style = ComputedStyle {
        width: px(10.0),
        height: px(20.0),
        ..ComputedStyle::default()
    };
    let first = node(
        &mut engine,
        ComputedStyle {
            order: 2,
            ..item_style.clone()
        },
    );
    let second = node(
        &mut engine,
        ComputedStyle {
            order: 1,
            ..item_style.clone()
        },
    );
    let third = node(
        &mut engine,
        ComputedStyle {
            order: 0,
            ..item_style
        },
    );
    engine.set_children(root, &[first, second, third]);

    let output = empty_compute(&mut engine, root, Size::new(800.0, 600.0));
    // Logical order is first, second, third: first has no extra, second and third
    // each get margin-left 5. Visual order is third, second, first.
    assert_rect(&output, third, Rect::new(5.0, 0.0, 10.0, 20.0));
    assert_rect(&output, second, Rect::new(20.0, 0.0, 10.0, 20.0));
    assert_rect(&output, first, Rect::new(30.0, 0.0, 10.0, 20.0));
}

#[test]
fn paint_only_style_update_keeps_layout_cache() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Flex,
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::FlexStart,
        width: px(100.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style);
    let leaf_style = ComputedStyle::default();
    let leaf = node(&mut engine, leaf_style.clone());
    engine.mark_measured(leaf, true);
    engine.set_children(root, &[leaf]);

    let mut calls = 0usize;
    let _ = engine.compute(root, Size::new(800.0, 600.0), 1.0, &mut |_| {
        calls += 1;
        Size::new(40.0, 20.0)
    });
    assert!(calls > 0);

    calls = 0;
    let painted = ComputedStyle {
        background_color: Rgba::new(1.0, 0.0, 0.0, 1.0),
        ..leaf_style
    };
    engine.update_node(leaf, &painted);
    let output = engine.compute(root, Size::new(800.0, 600.0), 1.0, &mut |_| {
        calls += 1;
        Size::new(40.0, 20.0)
    });
    assert_eq!(calls, 0);
    assert_rect(&output, leaf, Rect::new(0.0, 0.0, 40.0, 20.0));
}

#[test]
fn space_change_only_dirties_affected_children() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Flex,
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::FlexStart,
        width: px(100.0),
        height: px(100.0),
        space_y: px(6.0),
        ..ComputedStyle::default()
    };
    let root = node(&mut engine, root_style.clone());
    let first = node(&mut engine, ComputedStyle::default());
    let second = node(&mut engine, ComputedStyle::default());
    engine.mark_measured(first, true);
    engine.mark_measured(second, true);
    engine.set_children(root, &[first, second]);

    let mut counts: HashMap<LayoutId, usize> = HashMap::new();
    let _ = engine.compute(root, Size::new(800.0, 600.0), 1.0, &mut |input| {
        *counts.entry(input.node).or_default() += 1;
        Size::new(50.0, 20.0)
    });
    assert!(*counts.get(&first).unwrap_or(&0) > 0);
    assert!(*counts.get(&second).unwrap_or(&0) > 0);

    counts.clear();
    let spaced = ComputedStyle {
        space_y: px(8.0),
        ..root_style
    };
    engine.update_node(root, &spaced);
    let output = engine.compute(root, Size::new(800.0, 600.0), 1.0, &mut |input| {
        *counts.entry(input.node).or_default() += 1;
        Size::new(50.0, 20.0)
    });

    assert_eq!(counts.get(&first).copied().unwrap_or(0), 0);
    assert!(*counts.get(&second).unwrap_or(&0) > 0);
    assert_rect(&output, first, Rect::new(0.0, 0.0, 50.0, 20.0));
    assert_rect(&output, second, Rect::new(0.0, 28.0, 50.0, 20.0));
}

#[test]
fn measure_receives_non_negative_definite_space() {
    let mut engine = TaffyLayoutEngine::new();
    let root = node(
        &mut engine,
        ComputedStyle {
            width: px(100.0),
            ..ComputedStyle::default()
        },
    );
    // Padding wider than the box makes taffy pass a negative definite content
    // width to the measure callback.
    let leaf = node(
        &mut engine,
        ComputedStyle {
            width: px(100.0),
            padding_left: px(60.0),
            padding_right: px(60.0),
            ..ComputedStyle::default()
        },
    );
    engine.mark_measured(leaf, true);
    engine.set_children(root, &[leaf]);

    let mut seen: Vec<AvailableSpace> = Vec::new();
    let _ = engine.compute(root, Size::new(800.0, 600.0), 1.0, &mut |input| {
        seen.push(input.available_width);
        Size::new(10.0, 10.0)
    });

    assert!(!seen.is_empty());
    assert!(
        seen.iter().all(|space| match space {
            AvailableSpace::Definite(value) => *value >= 0.0,
            _ => true,
        }),
        "definite measure space must never be negative: {seen:?}"
    );
    assert!(
        seen.contains(&AvailableSpace::Definite(0.0)),
        "the negative content width must clamp to zero: {seen:?}"
    );
}
