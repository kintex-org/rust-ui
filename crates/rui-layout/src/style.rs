//! Mapping from rui-style computed styles to taffy styles.

use rui_style::{
    AlignContent as StyleAlignContent, AlignItems as StyleAlignItems, AlignSelf as StyleAlignSelf,
    ComputedStyle, Display as StyleDisplay, FlexDirection as StyleFlexDirection,
    FlexWrap as StyleFlexWrap, GridAutoFlow as StyleGridAutoFlow, GridTemplate, GridTrack,
    GridTrackSize, JustifyContent as StyleJustifyContent, JustifyItems as StyleJustifyItems,
    JustifySelf as StyleJustifySelf, Length, Overflow as StyleOverflow, Position as StylePosition,
};
use taffy::{
    AlignContent, AlignItems, AlignSelf, Dimension, Display, FlexDirection, FlexWrap, GridAutoFlow,
    GridPlacement, GridTemplateComponent, LengthPercentage, LengthPercentageAuto,
    MaxTrackSizingFunction, MinMax, MinTrackSizingFunction, Overflow, Position, Style,
    TrackSizingFunction,
};

/// Root font size used to resolve any `Length::Rem` that survived style resolution.
const REM_PX: f32 = 16.0;

/// Maps a computed style to taffy's style representation.
///
/// `extra_left` and `extra_top` are spacing margins added by the parent's
/// `space-x`/`space-y` handling. They are combined with the node's own margins
/// by [`add_margin`].
pub(crate) fn map_style(style: &ComputedStyle, extra_left: Length, extra_top: Length) -> Style {
    let display = match style.display {
        StyleDisplay::Block | StyleDisplay::Inline | StyleDisplay::InlineBlock => Display::Block,
        StyleDisplay::Flex | StyleDisplay::InlineFlex => Display::Flex,
        StyleDisplay::Grid | StyleDisplay::InlineGrid => Display::Grid,
        StyleDisplay::None => Display::None,
    };
    let position = match style.position {
        StylePosition::Static => Position::Static,
        StylePosition::Relative => Position::Relative,
        StylePosition::Absolute => Position::Absolute,
        StylePosition::Fixed => Position::Fixed,
        StylePosition::Sticky => Position::Sticky,
    };
    let (grid_column_start, grid_column_end) = grid_placement(
        style.grid_column_start,
        style.grid_column_end,
        style.grid_column_span,
    );
    let (grid_row_start, grid_row_end) = grid_placement(
        style.grid_row_start,
        style.grid_row_end,
        style.grid_row_span,
    );

    Style {
        display,
        position,
        inset: taffy::Rect {
            left: length_percentage_auto(style.inset_left),
            right: length_percentage_auto(style.inset_right),
            top: length_percentage_auto(style.inset_top),
            bottom: length_percentage_auto(style.inset_bottom),
        },
        size: taffy::Size {
            width: dimension(style.width),
            height: dimension(style.height),
        },
        min_size: taffy::Size {
            width: length_percentage_auto(style.min_width),
            height: length_percentage_auto(style.min_height),
        },
        max_size: taffy::Size {
            width: length_percentage_auto(style.max_width),
            height: length_percentage_auto(style.max_height),
        },
        aspect_ratio: style
            .aspect_ratio
            .filter(|ratio| ratio.is_finite() && *ratio > 0.0),
        margin: taffy::Rect {
            left: length_percentage_auto(add_margin(style.margin_left, extra_left)),
            right: length_percentage_auto(style.margin_right),
            top: length_percentage_auto(add_margin(style.margin_top, extra_top)),
            bottom: length_percentage_auto(style.margin_bottom),
        },
        padding: taffy::Rect {
            left: length_percentage(style.padding_left),
            right: length_percentage(style.padding_right),
            top: length_percentage(style.padding_top),
            bottom: length_percentage(style.padding_bottom),
        },
        border: taffy::Rect {
            left: LengthPercentage::length(style.border_left_width.max(0.0)),
            right: LengthPercentage::length(style.border_right_width.max(0.0)),
            top: LengthPercentage::length(style.border_top_width.max(0.0)),
            bottom: LengthPercentage::length(style.border_bottom_width.max(0.0)),
        },
        align_items: align_items(style.align_items),
        align_self: align_self(style.align_self),
        justify_items: justify_items(style.justify_items),
        justify_self: justify_self(style.justify_self),
        align_content: align_content(style.align_content),
        justify_content: justify_content(style.justify_content),
        gap: taffy::Size {
            width: length_percentage(style.column_gap),
            height: length_percentage(style.row_gap),
        },
        overflow: taffy::Point {
            x: overflow(style.overflow_x),
            y: overflow(style.overflow_y),
        },
        flex_direction: flex_direction(style.flex_direction),
        flex_wrap: flex_wrap(style.flex_wrap),
        flex_grow: style.flex_grow.max(0.0),
        flex_shrink: style.flex_shrink.max(0.0),
        flex_basis: dimension(style.flex_basis),
        grid_template_columns: grid_template(style.grid_columns),
        grid_template_rows: grid_template(style.grid_rows),
        grid_auto_flow: grid_auto_flow(style.grid_auto_flow),
        grid_column: taffy::Line {
            start: grid_column_start,
            end: grid_column_end,
        },
        grid_row: taffy::Line {
            start: grid_row_start,
            end: grid_row_end,
        },
        ..Style::default()
    }
}

fn dimension(length: Length) -> Dimension {
    match length {
        Length::Px(value) => Dimension::length(value),
        Length::Rem(value) => Dimension::length(value * REM_PX),
        Length::Percent(value) => Dimension::percent(value / 100.0),
        Length::Auto => Dimension::auto(),
        Length::MinContent => Dimension::min_content(),
        Length::MaxContent => Dimension::max_content(),
        Length::FitContent => Dimension::fit_content(),
    }
}

fn length_percentage(length: Length) -> LengthPercentage {
    match length {
        Length::Px(value) => LengthPercentage::length(value),
        Length::Rem(value) => LengthPercentage::length(value * REM_PX),
        Length::Percent(value) => LengthPercentage::percent(value / 100.0),
        Length::Auto | Length::MinContent | Length::MaxContent | Length::FitContent => {
            LengthPercentage::length(0.0)
        }
    }
}

fn length_percentage_auto(length: Length) -> LengthPercentageAuto {
    match length {
        Length::Px(value) => LengthPercentageAuto::length(value),
        Length::Rem(value) => LengthPercentageAuto::length(value * REM_PX),
        Length::Percent(value) => LengthPercentageAuto::percent(value / 100.0),
        Length::Auto | Length::MinContent | Length::MaxContent | Length::FitContent => {
            LengthPercentageAuto::auto()
        }
    }
}

/// Combines a child's own margin with the parent's `space-x`/`space-y` extra.
///
/// Only concrete lengths (`Px`/`Percent`, with `Rem` resolved to `Px`) are added.
/// An `Auto` or intrinsic own margin stays unchanged and suppresses the extra; an
/// `Auto` or intrinsic extra contributes nothing. Zero margins adopt the unit of
/// the other side. Mixed units (for example `Px` plus `Percent`) cannot be
/// represented as one `Length`; in that case the child's own margin wins.
fn add_margin(own: Length, extra: Length) -> Length {
    let extra = match extra {
        Length::Px(value) => Length::Px(value),
        Length::Rem(value) => Length::Px(value * REM_PX),
        Length::Percent(value) => Length::Percent(value),
        Length::Auto | Length::MinContent | Length::MaxContent | Length::FitContent => return own,
    };
    let own = match own {
        Length::Rem(value) => Length::Px(value * REM_PX),
        other => other,
    };
    if matches!(
        own,
        Length::Auto | Length::MinContent | Length::MaxContent | Length::FitContent
    ) {
        return own;
    }
    if is_zero(extra) {
        return own;
    }
    if is_zero(own) {
        return extra;
    }
    match (own, extra) {
        (Length::Px(base), Length::Px(extra)) => Length::Px(base + extra),
        (Length::Percent(base), Length::Percent(extra)) => Length::Percent(base + extra),
        (own, _) => own,
    }
}

fn is_zero(length: Length) -> bool {
    match length {
        Length::Px(value) | Length::Percent(value) | Length::Rem(value) => value == 0.0,
        Length::Auto | Length::MinContent | Length::MaxContent | Length::FitContent => false,
    }
}

fn overflow(overflow: StyleOverflow) -> Overflow {
    match overflow {
        StyleOverflow::Visible => Overflow::Visible,
        StyleOverflow::Hidden => Overflow::Hidden,
        StyleOverflow::Scroll | StyleOverflow::Auto => Overflow::Scroll,
    }
}

fn flex_direction(direction: StyleFlexDirection) -> FlexDirection {
    match direction {
        StyleFlexDirection::Row => FlexDirection::Row,
        StyleFlexDirection::RowReverse => FlexDirection::RowReverse,
        StyleFlexDirection::Column => FlexDirection::Column,
        StyleFlexDirection::ColumnReverse => FlexDirection::ColumnReverse,
    }
}

fn flex_wrap(wrap: StyleFlexWrap) -> FlexWrap {
    match wrap {
        StyleFlexWrap::NoWrap => FlexWrap::NoWrap,
        StyleFlexWrap::Wrap => FlexWrap::Wrap,
        StyleFlexWrap::WrapReverse => FlexWrap::WrapReverse,
    }
}

fn align_items(value: StyleAlignItems) -> AlignItems {
    match value {
        StyleAlignItems::Stretch => AlignItems::STRETCH,
        StyleAlignItems::FlexStart => AlignItems::FLEX_START,
        StyleAlignItems::FlexEnd => AlignItems::FLEX_END,
        StyleAlignItems::Center => AlignItems::CENTER,
        StyleAlignItems::Baseline => AlignItems::BASELINE,
    }
}

fn align_self(value: StyleAlignSelf) -> Option<AlignSelf> {
    match value {
        StyleAlignSelf::Auto => None,
        StyleAlignSelf::Stretch => Some(AlignSelf::STRETCH),
        StyleAlignSelf::FlexStart => Some(AlignSelf::FLEX_START),
        StyleAlignSelf::FlexEnd => Some(AlignSelf::FLEX_END),
        StyleAlignSelf::Center => Some(AlignSelf::CENTER),
        StyleAlignSelf::Baseline => Some(AlignSelf::BASELINE),
    }
}

fn align_content(value: StyleAlignContent) -> AlignContent {
    match value {
        StyleAlignContent::FlexStart => AlignContent::FLEX_START,
        StyleAlignContent::FlexEnd => AlignContent::FLEX_END,
        StyleAlignContent::Center => AlignContent::CENTER,
        StyleAlignContent::Stretch => AlignContent::STRETCH,
        StyleAlignContent::SpaceBetween => AlignContent::SPACE_BETWEEN,
        StyleAlignContent::SpaceAround => AlignContent::SPACE_AROUND,
        StyleAlignContent::SpaceEvenly => AlignContent::SPACE_EVENLY,
    }
}

fn justify_content(value: StyleJustifyContent) -> AlignContent {
    match value {
        StyleJustifyContent::FlexStart => AlignContent::FLEX_START,
        StyleJustifyContent::FlexEnd => AlignContent::FLEX_END,
        StyleJustifyContent::Center => AlignContent::CENTER,
        StyleJustifyContent::SpaceBetween => AlignContent::SPACE_BETWEEN,
        StyleJustifyContent::SpaceAround => AlignContent::SPACE_AROUND,
        StyleJustifyContent::SpaceEvenly => AlignContent::SPACE_EVENLY,
    }
}

fn justify_items(value: StyleJustifyItems) -> AlignItems {
    match value {
        StyleJustifyItems::Start => AlignItems::START,
        StyleJustifyItems::End => AlignItems::END,
        StyleJustifyItems::Center => AlignItems::CENTER,
        StyleJustifyItems::Stretch => AlignItems::STRETCH,
    }
}

fn justify_self(value: StyleJustifySelf) -> Option<taffy::AlignSelf> {
    match value {
        StyleJustifySelf::Auto => None,
        StyleJustifySelf::Start => Some(taffy::AlignSelf::START),
        StyleJustifySelf::End => Some(taffy::AlignSelf::END),
        StyleJustifySelf::Center => Some(taffy::AlignSelf::CENTER),
        StyleJustifySelf::Stretch => Some(taffy::AlignSelf::STRETCH),
    }
}

fn grid_auto_flow(flow: StyleGridAutoFlow) -> GridAutoFlow {
    match flow {
        StyleGridAutoFlow::Row => GridAutoFlow::Row,
        StyleGridAutoFlow::Column => GridAutoFlow::Column,
        StyleGridAutoFlow::RowDense => GridAutoFlow::RowDense,
        StyleGridAutoFlow::ColumnDense => GridAutoFlow::ColumnDense,
    }
}

fn grid_template<S: taffy::CheapCloneStr>(template: GridTemplate) -> Vec<GridTemplateComponent<S>> {
    match template {
        GridTemplate::None => Vec::new(),
        GridTemplate::EqualColumns(count) => taffy::style_helpers::evenly_sized_tracks(count),
        GridTemplate::Tracks(tracks) => tracks
            .iter()
            .map(|track| GridTemplateComponent::Single(track_sizing(*track)))
            .collect(),
    }
}

fn track_sizing(track: GridTrack) -> TrackSizingFunction {
    match track {
        GridTrack::Size(size) => MinMax {
            min: min_track(size),
            max: max_track(size),
        },
        GridTrack::MinMax { min, max } => MinMax {
            min: min_track(min),
            max: max_track(max),
        },
    }
}

fn min_track(size: GridTrackSize) -> MinTrackSizingFunction {
    match size {
        GridTrackSize::Length(length) => match length {
            Length::Px(value) => MinTrackSizingFunction::length(value),
            Length::Rem(value) => MinTrackSizingFunction::length(value * REM_PX),
            Length::Percent(value) => MinTrackSizingFunction::percent(value / 100.0),
            Length::Auto => MinTrackSizingFunction::auto(),
            Length::MinContent => MinTrackSizingFunction::min_content(),
            Length::MaxContent => MinTrackSizingFunction::max_content(),
            Length::FitContent => MinTrackSizingFunction::auto(),
        },
        GridTrackSize::Fr(_) => MinTrackSizingFunction::length(0.0),
        GridTrackSize::Auto => MinTrackSizingFunction::auto(),
        GridTrackSize::MinContent => MinTrackSizingFunction::min_content(),
        GridTrackSize::MaxContent => MinTrackSizingFunction::max_content(),
    }
}

fn max_track(size: GridTrackSize) -> MaxTrackSizingFunction {
    match size {
        GridTrackSize::Length(length) => match length {
            Length::Px(value) => MaxTrackSizingFunction::length(value),
            Length::Rem(value) => MaxTrackSizingFunction::length(value * REM_PX),
            Length::Percent(value) => MaxTrackSizingFunction::percent(value / 100.0),
            Length::Auto => MaxTrackSizingFunction::auto(),
            Length::MinContent => MaxTrackSizingFunction::min_content(),
            Length::MaxContent => MaxTrackSizingFunction::max_content(),
            Length::FitContent => MaxTrackSizingFunction::max_content(),
        },
        GridTrackSize::Fr(value) => MaxTrackSizingFunction::fr(value),
        GridTrackSize::Auto => MaxTrackSizingFunction::auto(),
        GridTrackSize::MinContent => MaxTrackSizingFunction::min_content(),
        GridTrackSize::MaxContent => MaxTrackSizingFunction::max_content(),
    }
}

fn grid_placement(
    start: Option<i16>,
    end: Option<i16>,
    span: u16,
) -> (GridPlacement, GridPlacement) {
    let span = span.max(1);
    let explicit_start = start.filter(|line| *line != 0);
    let start_placement = match explicit_start {
        Some(line) => GridPlacement::Line(line.into()),
        None if span > 1 => GridPlacement::Span(span),
        None => GridPlacement::Auto,
    };
    let end_placement = match end.filter(|line| *line != 0) {
        Some(line) => GridPlacement::Line(line.into()),
        None if explicit_start.is_some() && span > 1 => GridPlacement::Span(span),
        None => GridPlacement::Auto,
    };
    (start_placement, end_placement)
}
