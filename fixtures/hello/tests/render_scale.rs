//! Regression tests for rasterization of scaled layers.

use rui::prelude::*;
use rui::test::HeadlessApp;

#[test]
fn down_scaled_layer_does_not_allocate_at_full_window_scale() {
    let root = view! {
        <div class="size-full overflow-hidden">
            <div class="absolute top-0 left-0 size-0 scale-[0.1]">
                <div class="absolute top-0 left-0 w-[12000px] h-[6000px] bg-red-500"></div>
            </div>
        </div>
    };
    let mut app = match HeadlessApp::new(Size::new(1440.0, 900.0), 2.0, root) {
        Ok(app) => app,
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless test: {error}");
            return;
        }
    };

    app.screenshot().expect("screenshot");
    let sizes = app.renderer().offscreen_texture_sizes();
    assert_eq!(
        sizes,
        vec![(3008, 1536)],
        "a down-scaled layer should rasterize at its reduced scale: {sizes:?}"
    );
}
