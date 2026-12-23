//! Headless tests for the cube app: two timepoints render into the viewport
//! texture, pixels inside the viewport are set and differ between timepoints,
//! pixels outside stay equal, and a pointer drag changes the rendering.
//!
//! The tests drive the real chain (view → tree → layout → pipeline → wgpu
//! renderer) through [`HeadlessApp`] and are skipped when no GPU adapter is
//! available, like the other headless tests.

use std::rc::Rc;
use std::time::Duration;

use cube::{Cube, cube_view};
use rui::Image;
use rui::prelude::*;
use rui::test::{HeadlessApp, Query};

const WIDTH: f32 = 520.0;
const HEIGHT: f32 = 560.0;

/// The cube texture clear color as exact unorm bytes.
const CLEAR_PIXEL: [u8; 4] = [13, 74, 110, 255];

fn app_with(root: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(WIDTH, HEIGHT), 1.0, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("cube headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping cube headless test: {error}");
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

/// Returns the viewport bounds in window pixels.
fn viewport_bounds(app: &mut HeadlessApp) -> Rect {
    app.query_one(&Query::by_test_id("cube-viewport"))
        .expect("query viewport")
        .bounds
}

/// Counts pixels inside `bounds` matching `pattern` in `image`.
fn count_inside(image: &Image, bounds: Rect, pattern: [u8; 4]) -> u32 {
    let mut count = 0;
    for y in 0..image.height {
        for x in 0..image.width {
            let inside = x as f32 >= bounds.origin.x
                && (x as f32) < bounds.origin.x + bounds.size.width
                && y as f32 >= bounds.origin.y
                && (y as f32) < bounds.origin.y + bounds.size.height;
            if inside && pixel(image, x, y) == pattern {
                count += 1;
            }
        }
    }
    count
}

/// Counts pixels where `first` and `second` differ, split by viewport bounds.
fn count_differences(first: &Image, second: &Image, bounds: Rect) -> (u32, u32) {
    let mut inside = 0;
    let mut outside = 0;
    for y in 0..first.height {
        for x in 0..first.width {
            if pixel(first, x, y) == pixel(second, x, y) {
                continue;
            }
            let in_bounds = x as f32 >= bounds.origin.x
                && (x as f32) < bounds.origin.x + bounds.size.width
                && y as f32 >= bounds.origin.y
                && (y as f32) < bounds.origin.y + bounds.size.height;
            if in_bounds {
                inside += 1;
            } else {
                outside += 1;
            }
        }
    }
    (inside, outside)
}

#[test]
fn cube_renders_two_distinct_timepoints() {
    let cube = Rc::new(Cube::new());
    let Some(mut app) = app_with(cube_view(Rc::clone(&cube))) else {
        return;
    };
    // The first frame runs layout; the resize handler records the viewport's
    // physical size for the renderer.
    let _ = app.screenshot().expect("screenshot");

    cube.render_frame(app.renderer(), Duration::ZERO);
    let first = app.screenshot().expect("screenshot");
    cube.render_frame(app.renderer(), Duration::from_millis(500));
    let second = app.screenshot().expect("screenshot");

    let bounds = viewport_bounds(&mut app);
    let clear_pixels = count_inside(&first, bounds, CLEAR_PIXEL);
    assert!(
        clear_pixels > 100,
        "pixels inside the viewport show the cube texture, got {clear_pixels}"
    );
    let (diff_inside, diff_outside) = count_differences(&first, &second, bounds);
    assert!(
        diff_inside > 0,
        "the two timepoints differ inside the viewport"
    );
    assert_eq!(diff_outside, 0, "pixels outside the viewport stay equal");
}

#[test]
fn cube_drag_changes_the_rendering() {
    let cube = Rc::new(Cube::new());
    let Some(mut app) = app_with(cube_view(Rc::clone(&cube))) else {
        return;
    };
    let _ = app.screenshot().expect("screenshot");
    cube.render_frame(app.renderer(), Duration::ZERO);
    let before = app.screenshot().expect("screenshot");

    let bounds = viewport_bounds(&mut app);
    let center = Point::new(
        bounds.origin.x + bounds.size.width / 2.0,
        bounds.origin.y + bounds.size.height / 2.0,
    );
    app.drag(center, Point::new(center.x + 80.0, center.y + 40.0))
        .expect("drag");
    cube.render_frame(app.renderer(), Duration::ZERO);
    let after = app.screenshot().expect("screenshot");

    let (diff_inside, _) = count_differences(&before, &after, bounds);
    assert!(diff_inside > 0, "dragging the pointer rotates the cube");
}
