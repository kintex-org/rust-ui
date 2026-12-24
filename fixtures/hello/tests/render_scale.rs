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

    let image = app.screenshot().expect("screenshot");
    assert_eq!((image.width, image.height), (2880, 1800));

    // The rectangle covers 1200x600 logical, so 2400x1200 physical pixels.
    // Rounding the scale up to a raster step adds up to 25% per axis here, and
    // 96 px cover padding and alignment. The bound stays below the window area
    // (2880x1800), so rasterizing the layer at window size fails.
    let max_axis = |visible: u64| visible * 5 / 4 + 96;
    let max_area = max_axis(2400) * max_axis(1200);
    let sizes = app.renderer().offscreen_texture_sizes();
    let offscreen_area: u64 = sizes
        .iter()
        .map(|&(width, height)| u64::from(width) * u64::from(height))
        .sum();
    assert!(
        offscreen_area <= max_area,
        "a down-scaled layer should rasterize at its reduced scale, at most {max_area} pixels: {sizes:?}"
    );

    let is_red = |x: u32, y: u32| {
        let index = (y as usize * image.width as usize + x as usize) * 4;
        let [r, g, b, a] = image.data[index..index + 4] else {
            panic!("pixel ({x}, {y}) is outside the image");
        };
        r > 200 && g < 100 && b < 100 && a == 255
    };
    for (x, y) in [(4, 4), (2395, 4), (4, 1195), (2395, 1195), (1200, 600)] {
        assert!(is_red(x, y), "pixel ({x}, {y}) should be red");
    }
    for (x, y) in [(2404, 600), (1200, 1204), (2404, 1204), (2876, 1796)] {
        assert!(!is_red(x, y), "pixel ({x}, {y}) should be background");
    }
}
