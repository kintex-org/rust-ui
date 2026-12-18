//! Snapshot tests for the hello card in light and dark mode.
mod support;

use rui::test::{Tolerance, assert_snapshot_with};

fn tolerance() -> Tolerance {
    Tolerance {
        max_channel_delta: 3,
        max_different_fraction: 0.002,
    }
}

#[test]
fn hello_card_light_snapshot() {
    let Some(mut app) = support::app() else {
        return;
    };
    let image = app.screenshot().expect("screenshot");
    assert_snapshot_with("hello/card-light", &image, tolerance());
}

#[test]
fn hello_card_dark_snapshot() {
    let Some(mut app) = support::app() else {
        return;
    };
    app.set_dark_mode(true).expect("dark mode");
    let image = app.screenshot().expect("dark screenshot");
    assert_snapshot_with("hello/card-dark", &image, tolerance());
}
