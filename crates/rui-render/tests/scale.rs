//! Pixel and raster-request tests for quantized supersampling of scaled
//! layers. Scaled layers render offscreen at a fixed step (1, 1.5, 2, 3, 4)
//! so the composite downscales instead of upscaling; within one step the
//! rasterization scale stays constant and nothing re-rasters.
//!
//! Every test skips with a clear message when no wgpu adapter is available,
//! unless `RUI_REQUIRE_GPU` is set or `CI` is present.

mod common;

use std::sync::Arc;

use common::{DummyText, expect_ok, pixel, quad, renderer, scene};
use rui_core::geom::{Affine, Corners, Rect, Size};
use rui_core::scene::{
    GlyphRun, Image, ImagePrimitive, ImageSource, Layer, LayerId, PositionedGlyph, SceneItem,
};
use rui_core::traits::{FontId, GlyphBitmap, GlyphFormat, Renderer};
use rui_style::{ObjectFit, Rgba};

const WHITE: Rgba = Rgba::new(1.0, 1.0, 1.0, 1.0);
const BLACK: Rgba = Rgba::new(0.0, 0.0, 0.0, 1.0);
const BLUE: Rgba = Rgba::new(0.0, 0.0, 1.0, 1.0);

fn grayscale_glyph(width: u32, height: u32, coverage: u8, left: i32, top: i32) -> GlyphBitmap {
    GlyphBitmap {
        width,
        height,
        left,
        top,
        advance: width as f32 + 2.0,
        format: GlyphFormat::Grayscale,
        data: vec![coverage; (width * height) as usize],
    }
}

fn glyph_run(glyph_id: u32, x: f32, y: f32) -> SceneItem {
    SceneItem::GlyphRun(GlyphRun {
        font: FontId(0),
        font_size: 10.0,
        color: BLUE,
        glyphs: vec![PositionedGlyph {
            glyph_id,
            x,
            y,
            advance: 8.0,
            cluster: 0,
        }],
    })
}

/// Scene with one child layer scaled by `factor` holding a single glyph.
fn scaled_glyph_scene(factor: f32) -> rui_core::scene::Scene {
    let mut child = Layer::new(LayerId(2));
    child.transform = Affine::scale(factor, factor);
    child.items = vec![glyph_run(1, 4.0, 8.0)];
    scene(vec![SceneItem::Layer(child)])
}

#[test]
fn scaled_layer_rasterizes_glyphs_at_the_quantized_step() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new().with_glyph(1, grayscale_glyph(2, 2, 255, 1, 1));

    // Scale 1.5 quantizes to step 1.5: the glyph rasterizes at 10 * 1.5 px.
    let image = expect_ok(renderer.capture(
        &scaled_glyph_scene(1.5),
        Size::new(64.0, 64.0),
        1.0,
        &mut text,
    ));
    assert_eq!(text.requests.len(), 1, "one raster request");
    assert_eq!(
        text.requests[0].size_px, 15.0,
        "glyph rasterized at step 1.5"
    );
    assert!(
        (0..image.width).any(|x| (0..image.height).any(|y| {
            let p = pixel(&image, x, y);
            p[2] > 200 && p[0] < 60 && p[3] > 200
        })),
        "the glyph is visible in the scaled layer"
    );

    // Scale 1.4 stays in step 1.5: the same cache keys, no re-raster.
    let _ = expect_ok(renderer.capture(
        &scaled_glyph_scene(1.4),
        Size::new(64.0, 64.0),
        1.0,
        &mut text,
    ));
    assert_eq!(
        text.requests.len(),
        1,
        "within one step a scale change must not re-raster"
    );

    // Scale 1.6 crosses into step 2.0: the glyph rasterizes at 10 * 2 px.
    let _ = expect_ok(renderer.capture(
        &scaled_glyph_scene(1.6),
        Size::new(64.0, 64.0),
        1.0,
        &mut text,
    ));
    assert_eq!(text.requests.len(), 2, "step change re-rasters once");
    assert_eq!(
        text.requests[1].size_px, 20.0,
        "glyph rasterized at step 2.0"
    );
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
fn scaled_layer_stripes_stay_sharp_while_upscaled_images_blur() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();

    // Layer A: 1px vector stripes, rendered into a scale-2 layer. The content
    // pass runs at step 2 and the composite maps texels 1:1, so the stripes
    // keep full contrast.
    let mut sharp = Layer::new(LayerId(2));
    sharp.transform = Affine::scale(2.0, 2.0);
    sharp.items = (0..100)
        .map(|i| {
            SceneItem::Quad(quad(
                i as f32,
                0.0,
                1.0,
                50.0,
                if i % 2 == 0 { WHITE } else { BLACK },
            ))
        })
        .collect();

    // Layer B: the same stripes as a half-resolution inline image, drawn into
    // a scale-2 layer. The image pipeline bilinearly upscales the texture, so
    // the stripes blur out.
    let mut data = Vec::with_capacity(50 * 25 * 4);
    for _y in 0..25 {
        for x in 0..50 {
            let v = if x % 2 == 0 { 255 } else { 0 };
            data.extend_from_slice(&[v, v, v, 255]);
        }
    }
    let stripes = Image {
        width: 50,
        height: 25,
        data,
    };
    let mut blurry = Layer::new(LayerId(3));
    blurry.transform = Affine::new(2.0, 0.0, 0.0, 2.0, 220.0, 0.0);
    blurry.items = vec![SceneItem::Image(ImagePrimitive {
        rect: Rect::new(0.0, 0.0, 100.0, 50.0),
        radii: Corners::ZERO,
        source: ImageSource::Rgba(Arc::new(stripes)),
        fit: ObjectFit::Fill,
        tint: None,
    })];

    let image = expect_ok(renderer.capture(
        &scene(vec![SceneItem::Layer(sharp), SceneItem::Layer(blurry)]),
        Size::new(440.0, 120.0),
        1.0,
        &mut text,
    ));

    // Layer A covers screen x 0..200, layer B x 220..420; row 50 is inside
    // both. Vector stripes keep full contrast, the upscaled image does not.
    let sharp_delta = max_adjacent_delta(&image, 50, 0, 199);
    let blurry_delta = max_adjacent_delta(&image, 50, 220, 419);
    assert!(
        sharp_delta >= 224,
        "vector stripes in a scaled layer stay sharp, got delta {sharp_delta}"
    );
    assert!(
        blurry_delta <= 128,
        "the upscaled image blurs, got delta {blurry_delta}"
    );
    assert!(
        sharp_delta > blurry_delta + 64,
        "the scaled layer is measurably sharper than the upscaled image: {sharp_delta} vs {blurry_delta}"
    );
}
