//! The window in light and dark theme with fixed data.
//!
//! Regenerate the goldens with
//! `RUI_UPDATE_SNAPSHOTS=1 cargo test -p system-monitor --test snapshot`.
//!
//! The goldens were recorded on macOS, so the tests pin the shortcut labels
//! to that platform; without the pin a host with other conventions renders
//! `Ctrl+…` where the goldens show `⌘…`.

mod support;

use rui::shortcut::TextPlatform;
use rui::test::{HeadlessApp, Query, Tolerance, assert_snapshot_with};

fn tolerance() -> Tolerance {
    Tolerance {
        max_channel_delta: 3,
        max_different_fraction: 0.002,
    }
}

fn check(app: &mut HeadlessApp, name: &str) {
    support::settle(app);
    let image = app.screenshot().expect("screenshot");
    assert_snapshot_with(name, &image, tolerance());
}

/// The window with a selected process, its details beside the table.
fn selected() -> Option<HeadlessApp> {
    let harness = support::filled();
    let mut app = support::app(&harness.state)?;
    support::settle(&mut app);
    app.click(Query::by_test_id("row-530"))
        .expect("select a row");
    harness
        .state
        .apply(system_monitor::worker::Update::CommandLine(
            system_monitor::sample::ProcessKey {
                pid: 530,
                start: 530,
            },
            Some(String::from(
                "rustc --crate-name system_monitor --edition=2024 src/lib.rs -C opt-level=3",
            )),
        ));
    // The hover color must not be part of the picture.
    app.hover(Query::by_test_id("status-count"))
        .expect("move away");
    Some(app)
}

#[test]
fn light_snapshot() {
    TextPlatform::pin(TextPlatform::MacOs);
    let Some(mut app) = selected() else {
        return;
    };
    check(&mut app, "system-monitor/light");
}

#[test]
fn dark_snapshot() {
    TextPlatform::pin(TextPlatform::MacOs);
    let Some(mut app) = selected() else {
        return;
    };
    app.set_dark_mode(true).expect("dark theme");
    check(&mut app, "system-monitor/dark");
}
