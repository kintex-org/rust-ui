//! View-level tests for quantized supersampling: the `scale-*` class chain
//! (`view!` → style → layer transform → renderer) renders scaled content at a
//! fixed supersampling step, so edges stay sharp instead of being upscaled.
//!
//! The tests drive the real chain through [`HeadlessApp`] and are skipped
//! when no GPU adapter is available, like the other headless tests.

use rui::Image;
use rui::prelude::*;
use rui::test::HeadlessApp;

const WIDTH: f32 = 200.0;
const HEIGHT: f32 = 200.0;

fn app_with(root: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(WIDTH, HEIGHT), 1.0, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("scale headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping scale headless test: {error}");
            None
        }
    }
}

/// Returns the RGBA8 pixel at (`x`, `y`).
fn pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
    let offset = ((y * image.width + x) * 4) as usize;
    image.data[offset..offset + 4]
        .try_into()
        .expect("pixel inside image")
}

/// Maximal absolute red-channel difference between horizontally adjacent
/// pixels in row `y` over `x0..x1`.
fn max_adjacent_delta(image: &Image, y: u32, x0: u32, x1: u32) -> i32 {
    let mut max = 0;
    for x in x0..x1 {
        let a = i32::from(pixel(image, x, y)[0]);
        let b = i32::from(pixel(image, x + 1, y)[0]);
        max = max.max((a - b).abs());
    }
    max
}

#[test]
fn scale_150_class_keeps_the_edge_sharp() {
    // The scaled element is 100x100 at (0, 0) with a hard red/blue edge at
    // local x = 50. Scaling about the center keeps the edge at screen x = 50;
    // the element covers screen x -25..125.
    let Some(mut app) = app_with(view! {
        <div class="relative w-[200px] h-[200px]">
            <div class="absolute top-0 left-0 w-[100px] h-[100px] scale-150">
                <div class="absolute top-0 left-0 w-[50px] h-[100px] bg-[#ff0000]"></div>
                <div class="absolute top-0 left-[50px] w-[50px] h-[100px] bg-[#0000ff]"></div>
            </div>
        </div>
    }) else {
        return;
    };
    let image = app.screenshot().expect("screenshot");

    // The edge sits at screen x = 50: red left, blue right.
    let left = pixel(&image, 48, 60);
    assert!(
        left[0] > 240 && left[2] < 30,
        "left of the edge stays red, got {left:?}"
    );
    let right = pixel(&image, 52, 60);
    assert!(
        right[2] > 240 && right[0] < 30,
        "right of the edge stays blue, got {right:?}"
    );

    // The transition is a hard step, not an upscaled blur: supersampling
    // renders the content pass at step 1.5 and the composite maps it 1:1.
    let delta = max_adjacent_delta(&image, 60, 44, 56);
    assert!(
        delta >= 224,
        "scale-150 edge stays sharp instead of upscaling, got delta {delta}"
    );
}
