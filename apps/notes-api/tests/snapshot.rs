//! Snapshot tests for the notes-api app in light and dark theme.

mod support;

use std::time::Duration;

use notes_api::{Note, Page};
use rui::test::{Tolerance, assert_snapshot_with};

fn tolerance() -> Tolerance {
    Tolerance {
        max_channel_delta: 3,
        max_different_fraction: 0.002,
    }
}

/// Builds the app with a deterministic data set: three notes loaded, the
/// first one selected and its detail loaded.
fn snapshot_app(dark: bool) -> Option<rui::test::HeadlessApp> {
    let harness = support::harness();
    harness.fake.push_list(Ok(Page::new(
        vec![
            Note::new(3, "Shopping 00003", "Milk\nBread\nCoffee", false),
            Note::new(2, "Meeting 00002", "Discuss the roadmap", true),
            Note::new(1, "Idea 00001", "An example for the API connection", false),
        ],
        1,
        20,
        3,
    )));
    harness.fake.push_get(Ok(Note::new(
        3,
        "Shopping 00003",
        "Milk\nBread\nCoffee",
        false,
    )));
    harness.state.refresh();
    harness.state.select(3);
    harness.state.dark.set(dark);
    let mut app = support::app(&harness.state)?;
    harness.run_all_jobs();
    app.advance_time(Duration::ZERO).expect("frame");
    Some(app)
}

#[test]
fn notes_api_light_snapshot() {
    let Some(mut app) = snapshot_app(false) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");
    assert_snapshot_with("notes-api/light", &image, tolerance());
}

#[test]
fn notes_api_dark_snapshot() {
    let Some(mut app) = snapshot_app(true) else {
        return;
    };
    let image = app.screenshot().expect("dark screenshot");
    assert_snapshot_with("notes-api/dark", &image, tolerance());
}
