//! Shared helpers for the headless chat tests.

use chat::{AppState, app_view};
use rui::Size;
use rui::test::HeadlessApp;

/// The logical width of the test window.
pub const WIDTH: f32 = 960.0;
/// The logical height of the test window.
pub const HEIGHT: f32 = 640.0;

/// Creates a headless app around a fresh state, or returns `None` when no
/// wgpu adapter is available (unless `CI` or `RUI_REQUIRE_GPU` force one).
pub fn app(state: &AppState) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(WIDTH, HEIGHT), 1.0, app_view(state.clone())) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless chat test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless test: {error}");
            None
        }
    }
}
