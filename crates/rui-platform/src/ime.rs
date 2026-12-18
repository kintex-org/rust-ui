//! Input method integration.
//!
//! winit starts with IME disabled. A permitted, focused text field with a
//! candidate area enables it and positions the candidate window in physical
//! pixels; clearing any of those conditions disables IME again.

use std::ops::Range;

use rui_core::geom::Rect;
use winit::dpi::{PhysicalPosition, PhysicalSize};

fn sanitize_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// Returns whether all conditions for native IME input are present.
pub(crate) fn ime_enabled(allowed: bool, focused: bool, area: Option<Rect>) -> bool {
    allowed && focused && area.is_some()
}

/// Converts a core candidate rectangle into sanitized physical winit values.
pub(crate) fn candidate_area(area: Rect, scale: f32) -> (PhysicalPosition<f64>, PhysicalSize<f64>) {
    let scale = f64::from(sanitize_scale(scale));
    fn coordinate(value: f32, scale: f64) -> f64 {
        if value.is_finite() {
            f64::from(value) * scale
        } else {
            0.0
        }
    }
    fn length(value: f32, scale: f64) -> f64 {
        if value.is_finite() {
            f64::from(value.max(0.0)) * scale
        } else {
            0.0
        }
    }
    (
        PhysicalPosition::new(
            coordinate(area.origin.x, scale),
            coordinate(area.origin.y, scale),
        ),
        PhysicalSize::new(
            length(area.size.width, scale),
            length(area.size.height, scale),
        ),
    )
}

/// Last effective state sent to the native window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ImeNativeState {
    enabled: bool,
    area: Option<(PhysicalPosition<f64>, PhysicalSize<f64>)>,
    session: u64,
}

/// Native calls needed to move from one effective IME state to another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ImeTransition {
    /// The effective state did not change.
    None,
    /// Enable IME and install its candidate area.
    Enable(PhysicalPosition<f64>, PhysicalSize<f64>),
    /// Move the candidate area while IME remains enabled.
    Move(PhysicalPosition<f64>, PhysicalSize<f64>),
    /// Restart IME for a different focused editor.
    Restart(PhysicalPosition<f64>, PhysicalSize<f64>),
    /// Disable IME.
    Disable,
}

impl ImeNativeState {
    /// winit starts with IME disabled and no candidate area.
    pub(crate) const DISABLED: Self = Self {
        enabled: false,
        area: None,
        session: 0,
    };

    /// Computes the effective native state from the current logical inputs.
    #[cfg(test)]
    pub(crate) fn desired(allowed: bool, focused: bool, area: Option<Rect>, scale: f32) -> Self {
        Self::desired_for_session(allowed, focused, area, scale, 0)
    }

    /// Computes the effective state for one focused editor session.
    pub(crate) fn desired_for_session(
        allowed: bool,
        focused: bool,
        area: Option<Rect>,
        scale: f32,
        session: u64,
    ) -> Self {
        if ime_enabled(allowed, focused, area)
            && let Some(area) = area
        {
            Self {
                enabled: true,
                area: Some(candidate_area(area, scale)),
                session,
            }
        } else {
            Self::DISABLED
        }
    }

    /// Returns the minimal native transition from `previous` to `self`.
    pub(crate) fn transition(self, previous: Self) -> ImeTransition {
        if self == previous {
            return ImeTransition::None;
        }
        match (previous.enabled, self.enabled, self.area) {
            (false, false, _) => ImeTransition::None,
            (false, true, Some((position, size))) => ImeTransition::Enable(position, size),
            (true, true, Some((position, size))) if self.session != previous.session => {
                ImeTransition::Restart(position, size)
            }
            (true, true, Some((position, size))) => ImeTransition::Move(position, size),
            (_, false, _) => ImeTransition::Disable,
            _ => unreachable!("an enabled IME state always has a candidate area"),
        }
    }
}

/// Validates a winit preedit cursor as a UTF-8 byte range in `text`.
pub(crate) fn preedit_cursor(text: &str, cursor: Option<(usize, usize)>) -> Option<Range<usize>> {
    let (start, end) = cursor?;
    (start <= end
        && end <= text.len()
        && text.is_char_boundary(start)
        && text.is_char_boundary(end))
    .then_some(start..end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_area_scales_position_and_sanitizes_size() {
        let (position, size) = candidate_area(Rect::new(10.0, 20.0, 30.0, 40.0), 2.0);
        assert_eq!(position, PhysicalPosition::new(20.0, 40.0));
        assert_eq!(size, PhysicalSize::new(60.0, 80.0));

        let (position, size) = candidate_area(Rect::new(-4.0, 8.0, -2.0, 18.0), 2.0);
        assert_eq!(position, PhysicalPosition::new(-8.0, 16.0));
        assert_eq!(size, PhysicalSize::new(0.0, 36.0));

        let (position, size) = candidate_area(
            Rect::new(f32::NAN, f32::INFINITY, f32::NAN, f32::NEG_INFINITY),
            f32::NAN,
        );
        assert_eq!(position, PhysicalPosition::new(0.0, 0.0));
        assert_eq!(size, PhysicalSize::new(0.0, 0.0));
    }

    #[test]
    fn ime_requires_permission_focus_and_an_area() {
        let area = Some(Rect::new(0.0, 0.0, 10.0, 20.0));
        assert!(ime_enabled(true, true, area));
        assert!(!ime_enabled(false, true, area));
        assert!(!ime_enabled(true, false, area));
        assert!(!ime_enabled(true, true, None));
    }

    #[test]
    fn ime_transitions_call_native_setters_only_for_effective_changes() {
        let area = Rect::new(10.0, 20.0, 30.0, 40.0);
        let disabled = ImeNativeState::desired(false, false, None, 1.0);
        assert_eq!(disabled, ImeNativeState::DISABLED);
        assert_eq!(
            disabled.transition(ImeNativeState::DISABLED),
            ImeTransition::None
        );

        let enabled = ImeNativeState::desired(true, true, Some(area), 1.0);
        let (position, size) = candidate_area(area, 1.0);
        assert_eq!(
            enabled.transition(ImeNativeState::DISABLED),
            ImeTransition::Enable(position, size)
        );
        assert_eq!(enabled.transition(enabled), ImeTransition::None);

        let moved_area = Rect::new(15.0, 25.0, 30.0, 40.0);
        let moved = ImeNativeState::desired(true, true, Some(moved_area), 1.0);
        let (position, size) = candidate_area(moved_area, 1.0);
        assert_eq!(
            moved.transition(enabled),
            ImeTransition::Move(position, size)
        );
        assert_eq!(
            ImeNativeState::DISABLED.transition(enabled),
            ImeTransition::Disable
        );
    }

    #[test]
    fn ime_transitions_reapply_focus_and_scale_changes() {
        let area = Rect::new(10.0, 20.0, 30.0, 40.0);
        let enabled = ImeNativeState::desired(true, true, Some(area), 1.0);
        let unfocused = ImeNativeState::desired(true, false, Some(area), 1.0);
        assert_eq!(unfocused.transition(enabled), ImeTransition::Disable);
        let (position, size) = candidate_area(area, 1.0);
        assert_eq!(
            enabled.transition(unfocused),
            ImeTransition::Enable(position, size)
        );

        let scaled = ImeNativeState::desired(true, true, Some(area), 2.0);
        let (position, size) = candidate_area(area, 2.0);
        assert_eq!(
            scaled.transition(enabled),
            ImeTransition::Move(position, size)
        );
    }

    #[test]
    fn ime_allowed_changes_disable_and_reenable() {
        let area = Rect::new(10.0, 20.0, 30.0, 40.0);
        let enabled = ImeNativeState::desired(true, true, Some(area), 1.0);
        let disallowed = ImeNativeState::desired(false, true, Some(area), 1.0);
        assert_eq!(disallowed, ImeNativeState::DISABLED);
        assert_eq!(disallowed.transition(enabled), ImeTransition::Disable);
        let (position, size) = candidate_area(area, 1.0);
        assert_eq!(
            enabled.transition(disallowed),
            ImeTransition::Enable(position, size)
        );
    }

    #[test]
    fn ime_state_comparison_uses_sanitized_finite_values() {
        let first = ImeNativeState::desired(
            true,
            true,
            Some(Rect::new(
                f32::NAN,
                f32::INFINITY,
                f32::NAN,
                f32::NEG_INFINITY,
            )),
            f32::NAN,
        );
        let second = ImeNativeState::desired(
            true,
            true,
            Some(Rect::new(
                f32::NAN,
                f32::NEG_INFINITY,
                f32::NAN,
                f32::INFINITY,
            )),
            f32::INFINITY,
        );
        assert_eq!(first, second);
        assert_eq!(first.transition(second), ImeTransition::None);
    }

    #[test]
    fn ime_editor_change_restarts_but_caret_movement_only_moves() {
        let area = Rect::new(10.0, 20.0, 30.0, 40.0);
        let first = ImeNativeState::desired_for_session(true, true, Some(area), 1.0, 1);
        let second = ImeNativeState::desired_for_session(true, true, Some(area), 1.0, 2);
        let (position, size) = candidate_area(area, 1.0);
        assert_eq!(
            second.transition(first),
            ImeTransition::Restart(position, size)
        );

        let moved_area = Rect::new(15.0, 25.0, 30.0, 40.0);
        let moved = ImeNativeState::desired_for_session(true, true, Some(moved_area), 1.0, 2);
        let (moved_position, moved_size) = candidate_area(moved_area, 1.0);
        assert_eq!(
            moved.transition(second),
            ImeTransition::Move(moved_position, moved_size)
        );
    }

    #[test]
    fn field_to_button_disables_ime() {
        let area = Rect::new(10.0, 20.0, 30.0, 40.0);
        let field = ImeNativeState::desired_for_session(true, true, Some(area), 1.0, 1);
        let button = ImeNativeState::desired_for_session(false, true, None, 1.0, 0);
        assert_eq!(button.transition(field), ImeTransition::Disable);
    }

    #[test]
    fn field_to_field_restarts_ime() {
        let area = Rect::new(10.0, 20.0, 30.0, 40.0);
        let first = ImeNativeState::desired_for_session(true, true, Some(area), 1.0, 1);
        let second = ImeNativeState::desired_for_session(true, true, Some(area), 1.0, 2);
        let (position, size) = candidate_area(area, 1.0);
        assert_eq!(
            second.transition(first),
            ImeTransition::Restart(position, size)
        );
    }

    #[test]
    fn preedit_cursor_preserves_utf8_byte_offsets() {
        let text = "aにb";
        assert_eq!(preedit_cursor(text, Some((1, 4))), Some(1..4));
        assert_eq!(preedit_cursor(text, Some((4, 4))), Some(4..4));
        assert_eq!(preedit_cursor(text, None), None);
        assert_eq!(preedit_cursor(text, Some((4, 1))), None);
        assert_eq!(preedit_cursor(text, Some((0, 6))), None);
        assert_eq!(preedit_cursor(text, Some((2, 2))), None);
    }
}
