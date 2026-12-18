//! Snapshot tests for the agent-desktop app in light and dark theme.

mod support;

use std::time::Duration;

use agent_desktop::AppState;
use rui::test::{Tolerance, assert_snapshot_with};

fn tolerance() -> Tolerance {
    Tolerance {
        max_channel_delta: 3,
        max_different_fraction: 0.002,
    }
}

#[test]
fn agent_desktop_light_snapshot() {
    let state = AppState::new();
    let Some(mut app) = support::app(&state) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");
    assert_snapshot_with("agent-desktop/light", &image, tolerance());
}

#[test]
fn agent_desktop_dark_snapshot() {
    let state = AppState::new();
    state.dark.set(true);
    let Some(mut app) = support::app(&state) else {
        return;
    };
    app.advance_time(Duration::ZERO).expect("frame");
    let image = app.screenshot().expect("dark screenshot");
    assert_snapshot_with("agent-desktop/dark", &image, tolerance());
}
