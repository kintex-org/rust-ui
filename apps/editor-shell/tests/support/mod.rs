//! Shared basis of the headless tests: app with state and GPU skip logic.

use std::rc::Rc;

use editor_shell::{EditorState, editor_view};
use rui::Size;
use rui::test::HeadlessApp;

/// Logical window width of the tests.
pub const WIDTH: f32 = 1280.0;
/// Logical window height of the tests.
pub const HEIGHT: f32 = 800.0;

/// Headless app together with the shared editor state.
pub struct Fixture {
    /// The windowless app with real layout, text, and render pipeline.
    pub app: HeadlessApp,
    /// The state that the view binds.
    pub state: Rc<EditorState>,
}

/// Builds the app; without a wgpu adapter the test is skipped unless `CI` or
/// `RUI_REQUIRE_GPU` force it.
pub fn app() -> Option<Fixture> {
    let state = Rc::new(EditorState::new());
    let root = editor_view(Rc::clone(&state));
    match HeadlessApp::new(Size::new(WIDTH, HEIGHT), 1.0, root) {
        Ok(app) => Some(Fixture { app, state }),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("editor-shell headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping editor-shell headless test: {error}");
            None
        }
    }
}
