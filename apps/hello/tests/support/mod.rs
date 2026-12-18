use hello::hello_view;
use rui::Size;
use rui::test::HeadlessApp;
use rui::view::View;

pub const WIDTH: f32 = 720.0;
pub const HEIGHT: f32 = 520.0;

#[allow(dead_code)] // used by the snapshot and interaction test targets
pub fn app() -> Option<HeadlessApp> {
    app_with(hello_view())
}

pub fn app_with(root: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(WIDTH, HEIGHT), 1.0, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("hello headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless test: {error}");
            None
        }
    }
}
