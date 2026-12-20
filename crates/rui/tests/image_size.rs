//! Integration tests for intrinsic image sizes: measure-pass sizing without
//! explicit classes, aspect-ratio scaling from one given side, inline SVG,
//! file sources, and layout invalidation on `src` changes.
//!
//! The tests drive the real chain (`view!` → tree → layout → pipeline →
//! wgpu renderer) through [`HeadlessApp`] and are skipped when no GPU adapter
//! is available, like the other headless tests.

use rui::Image;
use rui::prelude::*;
use rui::scene::ImageSource;
use rui::test::{HeadlessApp, Query};

const WIDTH: f32 = 200.0;
const HEIGHT: f32 = 200.0;

/// A 60x30 red rectangle as inline SVG markup.
const RED_SVG: &str = "<svg xmlns='http://www.w3.org/2000/svg' width='60' height='30'><rect width='60' height='30' fill='#ff0000'/></svg>";

/// A 30x60 blue rectangle as inline SVG markup.
const BLUE_SVG: &str = "<svg xmlns='http://www.w3.org/2000/svg' width='30' height='60'><rect width='30' height='60' fill='#0000ff'/></svg>";

/// A 100x100 red square as inline SVG markup.
const RED_SQUARE_SVG: &str = "<svg xmlns='http://www.w3.org/2000/svg' width='100' height='100'><rect width='100' height='100' fill='#ff0000'/></svg>";

fn app_with(root: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(WIDTH, HEIGHT), 1.0, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("image size headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping image size headless test: {error}");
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

/// Returns the bounds of the element with the given test id.
fn bounds(app: &mut HeadlessApp, test_id: &str) -> Rect {
    app.query_one(&Query::by_test_id(test_id))
        .expect("query element")
        .bounds
}

#[test]
fn image_uses_intrinsic_size_without_classes() {
    let Some(mut app) = app_with(view! {
        <div>
            <img src={RED_SVG} alt="red" test_id="img" />
        </div>
    }) else {
        return;
    };
    assert_eq!(
        bounds(&mut app, "img").size,
        Size::new(60.0, 30.0),
        "image measures its intrinsic size"
    );
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 30, 15),
        [255, 0, 0, 255],
        "image pixels are drawn"
    );
}

#[test]
fn image_given_width_scales_height_by_aspect_ratio() {
    let Some(mut app) = app_with(view! {
        <div>
            <img src={RED_SVG} alt="red" class="w-[100px]" test_id="img" />
        </div>
    }) else {
        return;
    };
    assert_eq!(
        bounds(&mut app, "img").size,
        Size::new(100.0, 50.0),
        "given width keeps the intrinsic aspect ratio"
    );
}

#[test]
fn image_given_height_scales_width_by_aspect_ratio() {
    let Some(mut app) = app_with(view! {
        <div>
            <img src={RED_SVG} alt="red" class="h-[40px]" test_id="img" />
        </div>
    }) else {
        return;
    };
    assert_eq!(
        bounds(&mut app, "img").size,
        Size::new(80.0, 40.0),
        "given height keeps the intrinsic aspect ratio"
    );
}

#[test]
fn inline_svg_element_uses_intrinsic_size() {
    let Some(mut app) = app_with(view! {
        <div>
            <svg src={RED_SVG} test_id="icon" />
        </div>
    }) else {
        return;
    };
    assert_eq!(
        bounds(&mut app, "icon").size,
        Size::new(60.0, 30.0),
        "inline SVG measures its intrinsic size"
    );
}

#[test]
fn image_src_change_triggers_layout() {
    let src = signal(String::from(RED_SVG));
    let image_src = src;
    let Some(mut app) = app_with(view! {
        <div>
            <img src={image_src} alt="red" test_id="img" />
        </div>
    }) else {
        return;
    };
    assert_eq!(bounds(&mut app, "img").size, Size::new(60.0, 30.0));

    src.set(String::from(BLUE_SVG));
    assert_eq!(
        bounds(&mut app, "img").size,
        Size::new(30.0, 60.0),
        "a new source re-measures with its own intrinsic size"
    );
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 15, 30),
        [0, 0, 255, 255],
        "the new source is drawn"
    );
}

#[test]
fn image_file_uses_intrinsic_size() {
    let path = std::env::temp_dir().join(format!(
        "rui_test_image_size_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::write(&path, RED_SVG).expect("write test file");
    let src = path.to_string_lossy().into_owned();
    let Some(mut app) = app_with(view! {
        <div>
            <img src={src} alt="red" test_id="img" />
        </div>
    }) else {
        std::fs::remove_file(&path).ok();
        return;
    };
    assert_eq!(
        bounds(&mut app, "img").size,
        Size::new(60.0, 30.0),
        "file image measures its intrinsic size"
    );
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 30, 15),
        [255, 0, 0, 255],
        "file image pixels are drawn"
    );
    std::fs::remove_file(&path).ok();
}

#[test]
fn image_inside_scrolled_container_paints_clips_and_hit_tests() {
    let Some(mut app) = app_with(view! {
        <div class="w-[200px] h-[200px]">
            <div test_id="scroll" class="w-[200px] h-[100px] overflow-y-auto">
                <div class="w-[200px] h-[300px]">
                    <div class="h-[50px]"></div>
                    <img src={RED_SQUARE_SVG} alt="red" test_id="img" />
                </div>
            </div>
        </div>
    }) else {
        return;
    };

    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 50, 75),
        [255, 0, 0, 255],
        "image paints at its layout position"
    );
    assert_eq!(pixel(&image, 50, 25)[3], 0, "above the image stays empty");
    assert_eq!(
        pixel(&image, 50, 105)[3],
        0,
        "scroll container clips the image at its bottom edge"
    );

    let scroll_id = app
        .query_one(&Query::by_test_id("scroll"))
        .expect("scroll container")
        .node_id();
    let image_id = app
        .query_one(&Query::by_test_id("img"))
        .expect("image")
        .node_id();
    assert_eq!(
        app.tree().hit_test(Point::new(50.0, 75.0)),
        Some(image_id),
        "hit test finds the image at its layout position"
    );

    // Scroll down 60: the image moves to visible y = -10..90.
    app.tree_mut()
        .set_scroll_offset(scroll_id, Point::new(0.0, 60.0));
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 50, 25),
        [255, 0, 0, 255],
        "image paints at the scrolled position"
    );
    assert_eq!(
        pixel(&image, 50, 95)[3],
        0,
        "image no longer covers the scrolled viewport bottom"
    );
    assert_eq!(
        app.tree().hit_test(Point::new(50.0, 25.0)),
        Some(image_id),
        "hit test finds the image at the scrolled position"
    );

    // Scroll back: the paint-cached image returns to its original position.
    app.tree_mut()
        .set_scroll_offset(scroll_id, Point::new(0.0, 0.0));
    let image = app.screenshot().expect("screenshot");
    assert_eq!(
        pixel(&image, 50, 25)[3],
        0,
        "restored position above the image is empty again"
    );
    assert_eq!(
        pixel(&image, 50, 75),
        [255, 0, 0, 255],
        "paint-cached image is correct after scrolling back"
    );
    assert_eq!(
        app.tree().hit_test(Point::new(50.0, 75.0)),
        Some(image_id),
        "hit test finds the image again after scrolling back"
    );
}

#[test]
fn image_accepts_in_memory_rgba_and_encoded_bytes() {
    let rgba = std::sync::Arc::new(Image::new(2, 2, [0, 255, 0, 255].repeat(4)));
    let pasted = Image::new(2, 2, [255, 255, 0, 255].repeat(4));
    let encoded_image = Image::new(2, 2, [0, 0, 255, 255].repeat(4));
    let bytes: std::sync::Arc<[u8]> = rui::render::image_to_png(&encoded_image)
        .expect("encode PNG")
        .into();
    let Some(mut app) = app_with(view! {
        <div class="flex items-start">
            <img src={rgba.clone()} alt="rgba" test_id="rgba" />
            <img src={pasted} alt="pasted" test_id="pasted" />
            <img src={bytes.clone()} alt="bytes" test_id="bytes" />
        </div>
    }) else {
        return;
    };
    assert_eq!(bounds(&mut app, "rgba").size, Size::new(2.0, 2.0));
    assert_eq!(bounds(&mut app, "pasted").size, Size::new(2.0, 2.0));
    assert_eq!(bounds(&mut app, "bytes").size, Size::new(2.0, 2.0));
    let image = app.screenshot().expect("screenshot");
    assert_eq!(pixel(&image, 1, 1), [0, 255, 0, 255], "RGBA source draws");
    assert_eq!(pixel(&image, 3, 1), [255, 255, 0, 255], "Image value draws");
    assert_eq!(pixel(&image, 5, 1), [0, 0, 255, 255], "encoded bytes draw");
}

#[test]
fn late_file_load_marks_image_layout_dirty() {
    let path = std::env::temp_dir().join(format!(
        "rui_test_late_layout_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let src = path.to_string_lossy().into_owned();
    let Some(mut app) = app_with(view! {
        <div>
            <img src={src} alt="late" test_id="img" />
        </div>
    }) else {
        std::fs::remove_file(&path).ok();
        return;
    };
    assert_eq!(bounds(&mut app, "img").size, Size::ZERO);
    let png = rui::render::image_to_png(&Image::new(4, 4, [255, 0, 0, 255].repeat(16)))
        .expect("encode PNG");
    std::fs::write(&path, png).expect("write late file");
    app.tree_mut().handle().request_frame();
    app.advance_time(std::time::Duration::ZERO)
        .expect("pump frame");
    assert_eq!(
        bounds(&mut app, "img").size,
        Size::new(4.0, 4.0),
        "late file appears and layout re-measures"
    );
    std::fs::remove_file(&path).ok();
}

#[test]
fn view_image_load_state_matches_file_content_identity() {
    let existing = std::env::temp_dir().join(format!(
        "rui_test_state_existing_{}_{}.png",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let png = rui::render::image_to_png(&Image::new(2, 2, [255, 0, 0, 255].repeat(4)))
        .expect("encode PNG");
    std::fs::write(&existing, png).expect("write PNG");
    let missing = std::env::temp_dir().join(format!(
        "rui_test_state_missing_{}_{}.png",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    for (path, expected) in [
        (existing.to_string_lossy().into_owned(), "Loaded"),
        (missing.to_string_lossy().into_owned(), "Failed"),
    ] {
        let img_src = path.clone();
        let state_source = path.clone();
        let state_text = move || {
            let source = ImageSource::File(std::sync::Arc::from(state_source.clone()));
            format!("{:?}", rui::scene::image_load_state(&source))
        };
        let Some(mut app) = app_with(view! {
            <div>
                <img src={img_src} alt="content" test_id="img" />
                <span>{rui::text(state_text)}</span>
            </div>
        }) else {
            std::fs::remove_file(&existing).ok();
            return;
        };
        let found = app
            .query(&Query::by_text(expected))
            .map(|matches| !matches.is_empty())
            .unwrap_or(false);
        assert!(found, "expected image state {expected} for {path}");
    }
    std::fs::remove_file(&existing).ok();
}

#[test]
fn view_image_load_state_matches_equal_encoded_bytes() {
    let png = rui::render::image_to_png(&Image::new(2, 2, [0, 0, 255, 255].repeat(4)))
        .expect("encode PNG");
    let bytes: std::sync::Arc<[u8]> = png.into();
    let img_bytes = std::sync::Arc::clone(&bytes);
    let state_bytes = std::sync::Arc::clone(&bytes);
    let state_text = move || {
        let source = ImageSource::Encoded(rui::scene::EncodedImage::new(std::sync::Arc::clone(
            &state_bytes,
        )));
        format!("{:?}", rui::scene::image_load_state(&source))
    };
    let img_source = rui::scene::EncodedImage::new(img_bytes);
    let Some(mut app) = app_with(view! {
        <div>
            <img src={img_source} alt="encoded" test_id="img" />
            <span>{rui::text(state_text)}</span>
        </div>
    }) else {
        return;
    };
    let found = app
        .query(&Query::by_text("Loaded"))
        .map(|matches| !matches.is_empty())
        .unwrap_or(false);
    assert!(found, "equal encoded bytes share the load state entry");
}
