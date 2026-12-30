//! Regression tests for the renderer review findings.

mod common;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use common::{DummyText, assert_pixel, background_layer, expect_ok, pixel, quad, renderer, scene};
use rui_core::geom::{Affine, Corners, Insets, Point, Rect, Size};
use rui_core::scene::{
    Border, Brush, Clip, GlyphRun, Image, ImagePrimitive, ImageSource, Layer, LayerId, LineCap,
    LineJoin, PathCommand, PathPrimitive, PositionedGlyph, Quad, Scene, SceneItem, Shadow, Stroke,
    Surface, SurfaceId,
};
use rui_core::traits::{FontId, GlyphBitmap, GlyphFormat, RenderError, Renderer};
use rui_render::WgpuRenderer;
use rui_style::{ObjectFit, Rgba};

const RED: Rgba = Rgba::new(1.0, 0.0, 0.0, 1.0);
const BLUE: Rgba = Rgba::new(0.0, 0.0, 1.0, 1.0);
const WHITE: Rgba = Rgba::new(1.0, 1.0, 1.0, 1.0);
const TRANSPARENT: [u8; 4] = [0, 0, 0, 0];
const OPAQUE_RED: [u8; 4] = [255, 0, 0, 255];
const OPAQUE_BLUE: [u8; 4] = [0, 0, 255, 255];
const OPAQUE_WHITE: [u8; 4] = [255, 255, 255, 255];

fn capture(
    renderer: &mut WgpuRenderer,
    text: &mut DummyText,
    scene: &Scene,
    width: f32,
    height: f32,
) -> Image {
    capture_scaled(renderer, text, scene, width, height, 1.0)
}

fn capture_scaled(
    renderer: &mut WgpuRenderer,
    text: &mut DummyText,
    scene: &Scene,
    width: f32,
    height: f32,
    scale: f32,
) -> Image {
    expect_ok(Renderer::capture(
        renderer,
        scene,
        Size::new(width, height),
        scale,
        text,
    ))
}

fn full_background(width: f32, height: f32) -> Scene {
    let mut scene = Scene::new();
    scene.push_layer(background_layer(0, width, height, WHITE));
    scene
}

fn grayscale_glyph(width: u32, height: u32, coverage: u8, left: i32, top: i32) -> GlyphBitmap {
    GlyphBitmap {
        width,
        height,
        left,
        top,
        advance: width as f32,
        format: GlyphFormat::Grayscale,
        data: vec![coverage; (width * height) as usize],
    }
}

fn image_item(rect: Rect, radii: Corners, source: ImageSource, fit: ObjectFit) -> SceneItem {
    SceneItem::Image(ImagePrimitive {
        rect,
        radii,
        source,
        fit,
        tint: None,
    })
}

#[test]
fn alpha_blending_matches_browser_srgb() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut layered = full_background(8.0, 8.0);
    let mut faded = Layer::new(LayerId(1));
    faded.items.push(SceneItem::Quad(quad(
        0.0,
        0.0,
        8.0,
        8.0,
        Rgba::new(0.0, 0.0, 0.0, 0.5),
    )));
    layered.push_layer(faded);
    let image = capture(&mut renderer, &mut text, &layered, 8.0, 8.0);
    assert_pixel(
        pixel(&image, 4, 4),
        [128, 128, 128, 255],
        2,
        "black/50 over white is about 128 in sRGB",
    );

    let red_alpha = scene(vec![
        SceneItem::Quad(quad(0.0, 0.0, 8.0, 8.0, WHITE)),
        SceneItem::Quad(quad(0.0, 0.0, 8.0, 8.0, Rgba::new(1.0, 0.0, 0.0, 0.5))),
    ]);
    let image = capture(&mut renderer, &mut text, &red_alpha, 8.0, 8.0);
    assert_pixel(
        pixel(&image, 4, 4),
        [255, 128, 128, 255],
        2,
        "red/50 over white is sRGB 0.5",
    );
}

#[test]
fn image_uses_unorm_srgb_bytes_without_linearization() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let gray = scene(vec![image_item(
        Rect::new(0.0, 0.0, 4.0, 4.0),
        Corners::ZERO,
        ImageSource::Rgba(Arc::new(Image::new(1, 1, vec![128, 128, 128, 255]))),
        ObjectFit::Fill,
    )]);
    let image = capture(&mut renderer, &mut text, &gray, 4.0, 4.0);
    assert_pixel(
        pixel(&image, 2, 2),
        [128, 128, 128, 255],
        1,
        "mid-gray image pixel stays 128",
    );

    let mut with_background = full_background(4.0, 4.0);
    let mut layer = Layer::new(LayerId(1));
    layer.items.push(image_item(
        Rect::new(0.0, 0.0, 4.0, 4.0),
        Corners::ZERO,
        ImageSource::Rgba(Arc::new(Image::new(1, 1, vec![255, 0, 0, 128]))),
        ObjectFit::Fill,
    ));
    with_background.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &with_background, 4.0, 4.0);
    assert_pixel(
        pixel(&image, 2, 2),
        [255, 128, 128, 255],
        3,
        "half-transparent red image over white blends in sRGB",
    );
}

#[test]
fn semi_transparent_border_paints_over_fill() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut layered = full_background(32.0, 32.0);
    let mut layer = Layer::new(LayerId(1));
    layer.items.push(SceneItem::Quad(Quad {
        rect: Rect::new(4.0, 4.0, 20.0, 20.0),
        radii: Corners::ZERO,
        fill: Brush::Solid(RED),
        border: Some(Border {
            widths: Insets::all(4.0),
            color: Rgba::new(0.0, 0.0, 0.0, 0.5),
        }),
    }));
    layered.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &layered, 32.0, 32.0);
    assert_pixel(
        pixel(&image, 5, 12),
        [128, 0, 0, 255],
        3,
        "semi-transparent black border over red fill",
    );
    assert_pixel(pixel(&image, 12, 12), OPAQUE_RED, 0, "inner fill stays red");
    assert_pixel(
        pixel(&image, 1, 12),
        OPAQUE_WHITE,
        0,
        "outside the border box stays white",
    );
}

#[test]
fn glyph_baseline_rounds_to_physical_pixels() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    text.templates.insert(1, grayscale_glyph(2, 2, 255, 0, 0));
    let item = SceneItem::GlyphRun(GlyphRun {
        font: FontId(0),
        font_size: 8.0,
        color: BLUE,
        glyphs: vec![PositionedGlyph {
            glyph_id: 1,
            x: 4.0,
            y: 4.5,
            advance: 2.0,
            cluster: 0,
        }]
        .into(),
    });
    let image = capture(&mut renderer, &mut text, &scene(vec![item]), 16.0, 16.0);
    // Baseline 4.5 rounds to pixel row 5; the 2x2 mask covers rows 5 and 6 crisply.
    assert_pixel(
        pixel(&image, 4, 4),
        TRANSPARENT,
        0,
        "row above rounded baseline",
    );
    assert_pixel(pixel(&image, 4, 5), OPAQUE_BLUE, 0, "first glyph row");
    assert_pixel(pixel(&image, 4, 6), OPAQUE_BLUE, 0, "second glyph row");
    assert_pixel(pixel(&image, 4, 7), TRANSPARENT, 0, "row below glyph");
}

#[test]
fn pure_translation_draws_far_content_without_offscreen() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut layer = Layer::new(LayerId(1));
    layer.transform = Affine::translate(-4900.0, -4900.0);
    layer
        .items
        .push(SceneItem::Quad(quad(5000.0, 5000.0, 10.0, 10.0, RED)));
    let mut target = Scene::new();
    target.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &target, 128.0, 128.0);
    assert_eq!(renderer.offscreen_layer_count(), 0);
    assert_pixel(
        pixel(&image, 104, 104),
        OPAQUE_RED,
        0,
        "translated far quad",
    );
    assert_pixel(pixel(&image, 99, 104), TRANSPARENT, 0, "left of quad");
    assert_pixel(pixel(&image, 111, 104), TRANSPARENT, 0, "right of quad");
}

#[test]
fn offscreen_crops_far_translated_content_with_opacity() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut layered = full_background(128.0, 128.0);
    let mut layer = Layer::new(LayerId(1));
    layer.opacity = 0.5;
    layer.transform = Affine::translate(-4900.0, -4900.0);
    // Two items: a lone quad would be faded without an offscreen layer.
    let item = SceneItem::Quad(quad(5000.0, 5000.0, 10.0, 10.0, RED));
    layer.items.extend([item.clone(), item]);
    layered.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &layered, 128.0, 128.0);
    assert_pixel(
        pixel(&image, 104, 104),
        [255, 128, 128, 255],
        3,
        "half-opacity far translated quad",
    );
    assert_pixel(pixel(&image, 99, 104), OPAQUE_WHITE, 0, "left of quad");
}

#[test]
fn layer_clip_stays_in_parent_space() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut layered = full_background(64.0, 32.0);
    let mut layer = Layer::new(LayerId(1));
    layer.transform = Affine::translate(10.0, 0.0);
    layer
        .clips
        .push(Clip::rect(Rect::new(0.0, 0.0, 20.0, 32.0)));
    layer
        .items
        .push(SceneItem::Quad(quad(0.0, 0.0, 40.0, 32.0, RED)));
    layered.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &layered, 64.0, 32.0);
    assert_pixel(pixel(&image, 15, 10), OPAQUE_RED, 0, "inside clip");
    assert_pixel(
        pixel(&image, 25, 10),
        OPAQUE_WHITE,
        0,
        "clip did not move with the transform",
    );
    assert_pixel(pixel(&image, 5, 10), OPAQUE_WHITE, 0, "left of moved item");
}

#[test]
fn nested_layer_clip_lives_in_parent_space() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut layered = full_background(64.0, 32.0);
    let mut inner = Layer::new(LayerId(2));
    inner
        .clips
        .push(Clip::rect(Rect::new(0.0, 0.0, 10.0, 32.0)));
    inner
        .items
        .push(SceneItem::Quad(quad(0.0, 0.0, 30.0, 32.0, RED)));
    let mut outer = Layer::new(LayerId(1));
    outer.transform = Affine::translate(20.0, 0.0);
    outer.items.push(SceneItem::Layer(inner));
    layered.push_layer(outer);
    let image = capture(&mut renderer, &mut text, &layered, 64.0, 32.0);
    assert_pixel(pixel(&image, 25, 10), OPAQUE_RED, 0, "inside nested clip");
    assert_pixel(
        pixel(&image, 15, 10),
        OPAQUE_WHITE,
        0,
        "left of outer transform",
    );
    assert_pixel(
        pixel(&image, 35, 10),
        OPAQUE_WHITE,
        0,
        "outside nested clip after outer transform",
    );
}

#[test]
fn nested_layer_group_opacity_is_composed_once() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut layered = full_background(32.0, 32.0);
    let mut inner = Layer::new(LayerId(2));
    inner
        .items
        .push(SceneItem::Quad(quad(0.0, 0.0, 16.0, 16.0, RED)));
    inner
        .items
        .push(SceneItem::Quad(quad(8.0, 0.0, 16.0, 16.0, BLUE)));
    let mut outer = Layer::new(LayerId(1));
    outer.opacity = 0.5;
    outer.items.push(SceneItem::Layer(inner));
    layered.push_layer(outer);
    let image = capture(&mut renderer, &mut text, &layered, 32.0, 32.0);
    assert_pixel(
        pixel(&image, 4, 4),
        [255, 128, 128, 255],
        3,
        "red child at group opacity 0.5",
    );
    assert_pixel(
        pixel(&image, 12, 4),
        [128, 128, 255, 255],
        3,
        "overlap is faded once, not per child",
    );
    assert_pixel(
        pixel(&image, 28, 28),
        OPAQUE_WHITE,
        0,
        "background untouched",
    );
}

#[test]
fn thousands_of_glyphs_in_one_frame_are_all_cached_and_rendered() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    const GLYPHS: usize = 5000;
    const COLS: usize = 80;
    const CELL: f32 = 16.0;
    let mut text = DummyText::new();
    let mut glyphs = Vec::with_capacity(GLYPHS);
    for id in 0..GLYPHS {
        text.templates
            .insert(id as u32, grayscale_glyph(16, 16, 255, 0, 0));
        let col = (id % COLS) as f32;
        let row = (id / COLS) as f32;
        glyphs.push(PositionedGlyph {
            glyph_id: id as u32,
            x: col * CELL,
            y: row * CELL,
            advance: CELL,
            cluster: id,
        });
    }
    let run = SceneItem::GlyphRun(GlyphRun {
        font: FontId(0),
        font_size: 16.0,
        color: BLUE,
        glyphs: glyphs.into(),
    });
    let rows = GLYPHS.div_ceil(COLS) as f32;
    let image = capture(
        &mut renderer,
        &mut text,
        &scene(vec![run]),
        COLS as f32 * CELL,
        rows * CELL,
    );
    assert_eq!(text.requests.len(), GLYPHS);
    assert_eq!(renderer.cached_glyph_count(), GLYPHS);
    for id in 0..GLYPHS {
        let col = (id % COLS) as u32;
        let row = (id / COLS) as u32;
        let x = col * 16 + 8;
        let y = row * 16 + 8;
        assert_pixel(
            pixel(&image, x, y),
            OPAQUE_BLUE,
            0,
            &format!("glyph {id} is visible"),
        );
    }
}

#[test]
fn empty_and_missing_glyphs_are_not_requested_again() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    text.templates.insert(1, grayscale_glyph(0, 0, 0, 0, 0));
    let run = SceneItem::GlyphRun(GlyphRun {
        font: FontId(0),
        font_size: 8.0,
        color: BLUE,
        glyphs: vec![
            PositionedGlyph {
                glyph_id: 1,
                x: 0.0,
                y: 8.0,
                advance: 4.0,
                cluster: 0,
            },
            PositionedGlyph {
                glyph_id: 2,
                x: 4.0,
                y: 8.0,
                advance: 4.0,
                cluster: 1,
            },
        ]
        .into(),
    });
    let scene = scene(vec![run]);
    let _ = capture(&mut renderer, &mut text, &scene, 16.0, 16.0);
    assert_eq!(text.requests.len(), 2, "one request per distinct glyph");
    let image = capture(&mut renderer, &mut text, &scene, 16.0, 16.0);
    assert_eq!(
        text.requests.len(),
        2,
        "empty and missing glyphs must stay cached"
    );
    assert_pixel(
        pixel(&image, 2, 6),
        TRANSPARENT,
        0,
        "empty glyph draws nothing",
    );
    assert_pixel(
        pixel(&image, 6, 6),
        TRANSPARENT,
        0,
        "missing glyph draws nothing",
    );
}

#[test]
fn more_than_eight_rounded_clips_resolve_via_offscreen() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut layered = full_background(64.0, 64.0);
    let mut layer = Layer::new(LayerId(1));
    for _ in 0..9 {
        layer.clips.push(Clip {
            rect: Rect::new(0.0, 0.0, 64.0, 64.0),
            radii: Corners::all(8.0),
        });
    }
    layer
        .items
        .push(SceneItem::Quad(quad(0.0, 0.0, 64.0, 64.0, RED)));
    layered.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &layered, 64.0, 64.0);
    assert_pixel(pixel(&image, 32, 32), OPAQUE_RED, 0, "inside all clips");
    assert_pixel(
        pixel(&image, 1, 1),
        OPAQUE_WHITE,
        2,
        "rounded corner still clipped",
    );
}

#[test]
fn oversized_target_returns_error_instead_of_panicking() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let limit = renderer.device().limits().max_texture_dimension_2d;
    let mut text = DummyText::new();
    let result = Renderer::capture(
        &mut renderer,
        &Scene::new(),
        Size::new(limit as f32 + 1.0, 1.0),
        1.0,
        &mut text,
    );
    match result {
        Err(RenderError::Other(message)) => {
            assert!(
                message.contains("exceeds") || message.contains("limit"),
                "error should name the limit: {message}"
            );
        }
        other => panic!("expected a clear render error, got {other:?}"),
    }
}

#[test]
fn oversized_image_returns_error_instead_of_panicking() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let limit = renderer.device().limits().max_texture_dimension_2d;
    let mut text = DummyText::new();
    let image = scene(vec![image_item(
        Rect::new(0.0, 0.0, 8.0, 8.0),
        Corners::ZERO,
        ImageSource::Rgba(Arc::new(Image::new(limit + 1, 1, vec![255, 0, 0, 255]))),
        ObjectFit::Fill,
    )]);
    let result = Renderer::capture(&mut renderer, &image, Size::new(8.0, 8.0), 1.0, &mut text);
    match result {
        Err(RenderError::Other(message)) => {
            assert!(
                message.contains("image")
                    && (message.contains("exceeds") || message.contains("limit")),
                "error should name the image limit: {message}"
            );
        }
        other => panic!("expected a clear render error, got {other:?}"),
    }
}

#[test]
fn offscreen_textures_are_cropped_rounded_and_released() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut layered = Scene::new();
    let mut faded = Layer::new(LayerId(1));
    faded.opacity = 0.5;
    // Two items: a lone quad would be faded without an offscreen layer.
    let item = SceneItem::Quad(quad(8.0, 8.0, 4.0, 4.0, RED));
    faded.items.extend([item.clone(), item]);
    layered.push_layer(faded);
    let _ = capture(&mut renderer, &mut text, &layered, 256.0, 256.0);
    let sizes = renderer.offscreen_texture_sizes();
    assert_eq!(sizes.len(), 1);
    assert!(
        sizes[0].0 <= 64 && sizes[0].1 <= 64,
        "small layer must not allocate a full target texture: {sizes:?}"
    );
    assert_eq!(sizes[0].0 % 64, 0);
    assert_eq!(sizes[0].1 % 64, 0);

    // A larger target with the same layer content reuses the same cropped size.
    let _ = capture(&mut renderer, &mut text, &layered, 512.0, 512.0);
    assert_eq!(renderer.offscreen_texture_sizes(), sizes);

    // Unused pooled textures are released after a retention period.
    let empty = Scene::new();
    for _ in 0..40 {
        let _ = capture(&mut renderer, &mut text, &empty, 16.0, 16.0);
    }
    assert_eq!(
        renderer.offscreen_layer_count(),
        0,
        "idle offscreen textures should be released"
    );
}

const LINE_X: [f32; 5] = [1.0, 2.5, 4.0, 5.8, 7.25];

fn register_text_line(text: &mut DummyText) {
    for id in 0..LINE_X.len() as u32 {
        text.templates.insert(id, grayscale_glyph(1, 3, 255, 0, 0));
    }
}

fn text_line_run() -> SceneItem {
    SceneItem::GlyphRun(GlyphRun {
        font: FontId(0),
        font_size: 8.0,
        color: BLUE,
        glyphs: LINE_X
            .iter()
            .enumerate()
            .map(|(index, x)| PositionedGlyph {
                glyph_id: index as u32,
                x: *x,
                y: 8.0,
                advance: 1.0,
                cluster: index,
            })
            .collect(),
    })
}

fn translated_text_scene(tx: f32, ty: f32) -> Scene {
    let mut layer = Layer::new(LayerId(1));
    layer.transform = Affine::translate(tx, ty);
    layer.items.push(text_line_run());
    let mut scene = Scene::new();
    scene.push_layer(layer);
    scene
}

fn rounded_box_sdf(px: f32, py: f32, rect: Rect, radii: Corners) -> f32 {
    let cx = rect.origin.x + rect.size.width * 0.5;
    let cy = rect.origin.y + rect.size.height * 0.5;
    let qx = px - cx;
    let qy = py - cy;
    let r = if qx >= 0.0 {
        if qy >= 0.0 {
            radii.bottom_right
        } else {
            radii.top_right
        }
    } else if qy >= 0.0 {
        radii.bottom_left
    } else {
        radii.top_left
    };
    let half_x = (rect.size.width * 0.5).max(0.0);
    let half_y = (rect.size.height * 0.5).max(0.0);
    let rr = r.max(0.0).min(half_x.min(half_y));
    let dx = qx.abs() - (half_x - rr);
    let dy = qy.abs() - (half_y - rr);
    let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    outside + dx.max(dy).min(0.0) - rr
}

#[allow(clippy::excessive_precision)]
fn erf_approx(x: f32) -> f32 {
    let sign = if x >= 0.0 { 1.0 } else { -1.0 };
    let ax = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * ax);
    let poly = (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t
        + 0.254829592)
        * t;
    sign * (1.0 - poly * (-ax * ax).exp())
}

#[test]
fn fractional_layer_translation_keeps_text_line_pixel_identical() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    register_text_line(&mut text);
    for scale in [1.0f32, 1.5] {
        let baseline = capture_scaled(
            &mut renderer,
            &mut text,
            &translated_text_scene(0.0, 0.0),
            48.0,
            20.0,
            scale,
        );
        let mut visible = 0u32;
        for y in 0..baseline.height {
            for x in 0..baseline.width {
                if pixel(&baseline, x, y)[3] != 0 {
                    visible += 1;
                }
            }
        }
        assert!(visible > 0, "scale {scale}: text line rendered something");
        for offset in [10.3f32, 10.5, 10.7] {
            let shifted = capture_scaled(
                &mut renderer,
                &mut text,
                &translated_text_scene(offset, 0.0),
                48.0,
                20.0,
                scale,
            );
            let shift_x = (offset * scale).round() as u32;
            assert!(
                shift_x < baseline.width,
                "scale {scale} offset {offset}: shift fits the target"
            );
            for y in 0..baseline.height {
                for x in 0..baseline.width - shift_x {
                    let expected = pixel(&baseline, x, y);
                    let actual = pixel(&shifted, x + shift_x, y);
                    assert_eq!(
                        actual,
                        expected,
                        "scale {scale} offset {offset}: pixel ({}, {y}) differs from baseline shifted by {shift_x}px",
                        x + shift_x
                    );
                }
            }
        }
    }
}

#[test]
fn nested_pure_translations_round_the_summed_offset_once() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    register_text_line(&mut text);
    for scale in [1.0f32, 1.5] {
        let baseline = capture_scaled(
            &mut renderer,
            &mut text,
            &translated_text_scene(0.0, 0.0),
            48.0,
            20.0,
            scale,
        );
        let mut inner = Layer::new(LayerId(2));
        inner.transform = Affine::translate(0.4, 0.0);
        inner.items.push(text_line_run());
        let mut outer = Layer::new(LayerId(1));
        outer.transform = Affine::translate(0.3, 0.0);
        outer.items.push(SceneItem::Layer(inner));
        let mut nested = Scene::new();
        nested.push_layer(outer);
        let shifted = capture_scaled(&mut renderer, &mut text, &nested, 48.0, 20.0, scale);
        let shift_x = (0.7f32 * scale).round() as u32;
        for y in 0..baseline.height {
            for x in 0..baseline.width - shift_x {
                assert_eq!(
                    pixel(&shifted, x + shift_x, y),
                    pixel(&baseline, x, y),
                    "scale {scale}: nested offset 0.3 + 0.4 must round the sum once to {shift_x}px"
                );
            }
        }
    }
}

#[test]
fn offscreen_composite_snaps_fractional_translation_to_pixels() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let make_scene = |tx: f32, ty: f32| -> Scene {
        let mut layer = Layer::new(LayerId(1));
        layer.opacity = 0.5;
        layer.transform = Affine::translate(tx, ty);
        // Two items: a lone quad would be faded without an offscreen layer.
        let item = SceneItem::Quad(quad(0.0, 0.0, 5.0, 4.0, BLUE));
        layer.items.extend([item.clone(), item]);
        let mut scene = Scene::new();
        scene.push_layer(layer);
        scene
    };
    let fractional = capture(&mut renderer, &mut text, &make_scene(10.3, 5.7), 32.0, 24.0);
    let integral = capture(&mut renderer, &mut text, &make_scene(10.0, 6.0), 32.0, 24.0);
    for y in 0..fractional.height {
        for x in 0..fractional.width {
            assert_eq!(
                pixel(&fractional, x, y),
                pixel(&integral, x, y),
                "fractional opacity layer must match its pixel-snapped position at ({x}, {y})"
            );
        }
    }
    assert_pixel(
        pixel(&fractional, 10, 6),
        [0, 0, 255, 128],
        3,
        "inside the half-transparent swatch",
    );
    assert_pixel(
        pixel(&fractional, 15, 6),
        TRANSPARENT,
        0,
        "right edge stays sharp",
    );
    assert_pixel(
        pixel(&fractional, 10, 10),
        TRANSPARENT,
        0,
        "bottom edge stays sharp",
    );

    let make_nested = |tx: f32, ty: f32| -> Scene {
        let mut inner = Layer::new(LayerId(2));
        inner.opacity = 0.5;
        inner
            .items
            .push(SceneItem::Quad(quad(0.0, 0.0, 5.0, 4.0, BLUE)));
        let mut outer = Layer::new(LayerId(1));
        outer.transform = Affine::translate(tx, ty);
        outer.items.push(SceneItem::Layer(inner));
        let mut scene = Scene::new();
        scene.push_layer(outer);
        scene
    };
    let inherited_fractional = capture(
        &mut renderer,
        &mut text,
        &make_nested(10.3, 5.7),
        32.0,
        24.0,
    );
    let inherited_integral = capture(
        &mut renderer,
        &mut text,
        &make_nested(10.0, 6.0),
        32.0,
        24.0,
    );
    for y in 0..inherited_fractional.height {
        for x in 0..inherited_fractional.width {
            assert_eq!(
                pixel(&inherited_fractional, x, y),
                pixel(&inherited_integral, x, y),
                "inherited fractional translation must snap the composite at ({x}, {y})"
            );
        }
    }
}

#[test]
fn atlas_evicts_stale_glyphs_and_keeps_cache_bounded() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    for id in 0..150u32 {
        text.templates
            .insert(id, grayscale_glyph(96, 96, 255, 0, 0));
    }
    let scene_for = |size: f32, ids: &[u32]| -> Scene {
        let glyphs = ids
            .iter()
            .enumerate()
            .map(|(index, id)| PositionedGlyph {
                glyph_id: *id,
                x: (index % 10) as f32,
                y: (index / 10) as f32,
                advance: 0.0,
                cluster: index,
            })
            .collect();
        let item = SceneItem::GlyphRun(GlyphRun {
            font: FontId(0),
            font_size: size,
            color: BLUE,
            glyphs,
        });
        let mut layer = Layer::new(LayerId::ROOT);
        layer.items.push(item);
        let mut scene = Scene::new();
        scene.push_layer(layer);
        scene
    };
    let initial_ids: Vec<u32> = (0..150).collect();
    let _ = capture(
        &mut renderer,
        &mut text,
        &scene_for(96.0, &initial_ids),
        16.0,
        16.0,
    );
    assert_eq!(renderer.cached_glyph_count(), 150);
    for frame in 0..125u32 {
        let size = 32.0 + frame as f32 * 0.5;
        let _ = capture(&mut renderer, &mut text, &scene_for(size, &[0]), 16.0, 16.0);
    }
    assert_eq!(renderer.cached_glyph_count(), 275);
    assert_eq!(renderer.glyph_evictions(), 0);
    let _ = capture(
        &mut renderer,
        &mut text,
        &scene_for(200.0, &initial_ids),
        16.0,
        16.0,
    );
    let evictions = renderer.glyph_evictions();
    let cached = renderer.cached_glyph_count();
    assert!(
        evictions >= 150,
        "stale glyphs must be evicted before growing beyond 2048px: {evictions}"
    );
    assert!(
        cached <= 400,
        "cache stays bounded by a single 2048px page: {cached}"
    );
}

#[test]
fn missing_glyph_cache_stays_bounded() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let glyphs = (0..9000u32)
        .map(|id| PositionedGlyph {
            glyph_id: id,
            x: 0.0,
            y: 0.0,
            advance: 0.0,
            cluster: id as usize,
        })
        .collect();
    let item = SceneItem::GlyphRun(GlyphRun {
        font: FontId(0),
        font_size: 8.0,
        color: BLUE,
        glyphs,
    });
    let scene = scene(vec![item]);
    let _ = capture(&mut renderer, &mut text, &scene, 8.0, 8.0);
    let first = text.requests.len();
    assert_eq!(first, 9000);
    let _ = capture(&mut renderer, &mut text, &scene, 8.0, 8.0);
    let second = text.requests.len() - first;
    assert!(
        second > 0,
        "missing glyph cache must be bounded and re-request evicted glyphs"
    );
}

#[test]
fn outer_shadow_is_clipped_to_transparent_element_shape() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut layered = full_background(64.0, 64.0);
    let mut layer = Layer::new(LayerId(1));
    layer.items.push(SceneItem::Shadow(Shadow {
        rect: Rect::new(16.0, 16.0, 32.0, 32.0),
        radii: Corners::all(12.0),
        offset: Point::new(0.0, 0.0),
        blur: 8.0,
        spread: 0.0,
        color: Rgba::new(0.0, 0.0, 0.0, 1.0),
        inset: false,
    }));
    layered.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &layered, 64.0, 64.0);
    for (x, y, label) in [
        (32u32, 32u32, "center inside transparent shape"),
        (20, 32, "inside near left edge"),
        (32, 20, "inside near top edge"),
        (21, 21, "inside rounded corner"),
    ] {
        assert_pixel(
            pixel(&image, x, y),
            OPAQUE_WHITE,
            0,
            &format!("outer shadow must not show inside: {label}"),
        );
    }
    let outside = pixel(&image, 15, 32);
    assert!(
        outside[0] < 200,
        "outer shadow stays visible outside the shape: {outside:?}"
    );
}

#[test]
fn opaque_fill_has_no_bright_seam_with_outer_shadow() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut layered = full_background(64.0, 64.0);
    let rect = Rect::new(16.0, 16.0, 32.0, 32.0);
    let radii = Corners::all(12.0);
    let mut layer = Layer::new(LayerId(1));
    layer.items.push(SceneItem::Shadow(Shadow {
        rect,
        radii,
        offset: Point::new(0.0, 0.0),
        blur: 4.0,
        spread: 0.0,
        color: Rgba::new(0.0, 0.0, 0.0, 1.0),
        inset: false,
    }));
    layer.items.push(SceneItem::Quad(Quad {
        rect,
        radii,
        fill: Brush::Solid(Rgba::new(0.0, 0.0, 0.0, 1.0)),
        border: None,
    }));
    layered.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &layered, 64.0, 64.0);
    let sigma = 2.0f32;
    for y in 0..64u32 {
        for x in 0..64u32 {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let d = rounded_box_sdf(px, py, rect, radii);
            let cov = (0.5 - d).clamp(0.0, 1.0);
            let factor = 0.5 * (1.0 - erf_approx(d / (sigma * std::f32::consts::SQRT_2)));
            let expected = (((1.0 - cov) * (1.0 - factor)).clamp(0.0, 1.0) * 255.0).round() as u8;
            assert_pixel(
                pixel(&image, x, y),
                [expected, expected, expected, 255],
                4,
                &format!("opaque fill over shadow at ({x}, {y})"),
            );
        }
    }
}

#[test]
fn oversized_offscreen_layer_is_clamped_instead_of_failing() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let limit = renderer.device().limits().max_texture_dimension_2d;
    let mut text = DummyText::new();

    // A layer with opacity < 1 forces an offscreen pass. A minifying transform
    // (scale 0.001) makes the visible area in local space huge: the scissor of
    // a 64x64 target maps to 64000x64000 local pixels, far beyond the texture
    // limit. The frame must still complete.
    let mut scene = Scene::new();
    let mut layer = Layer::new(LayerId(1));
    layer.opacity = 0.5;
    layer.transform = Affine::new(0.001, 0.0, 0.0, 0.001, 0.0, 0.0);
    layer.items.push(SceneItem::Quad(Quad {
        rect: Rect::new(0.0, 0.0, (limit * 1000) as f32, (limit * 1000) as f32),
        radii: Corners::ZERO,
        fill: Brush::Solid(Rgba::new(1.0, 0.0, 0.0, 1.0)),
        border: None,
    }));
    scene.push_layer(layer);

    let result = Renderer::capture(&mut renderer, &scene, Size::new(64.0, 64.0), 1.0, &mut text);
    assert!(
        result.is_ok(),
        "oversized offscreen layer must not fail the frame: {result:?}"
    );
}

/// Stroked path item helper.
fn stroked_path(
    commands: Vec<PathCommand>,
    width: f32,
    color: Rgba,
    cap: LineCap,
    join: LineJoin,
) -> SceneItem {
    SceneItem::Path(PathPrimitive {
        commands,
        fill: None,
        stroke: Some(Stroke {
            width,
            color,
            line_cap: cap,
            line_join: join,
        }),
    })
}

#[test]
fn stroked_horizontal_line_survives_group_opacity() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    // A lone horizontal line has zero command height; the layer bounds must
    // pad for the stroke before checking for empty, or the offscreen pass
    // that group opacity requires drops the line.
    let mut scene = full_background(64.0, 64.0);
    let mut layer = Layer::new(LayerId(1));
    layer.opacity = 0.5;
    layer.items.push(stroked_path(
        vec![
            PathCommand::MoveTo(Point::new(8.0, 32.0)),
            PathCommand::LineTo(Point::new(56.0, 32.0)),
        ],
        4.0,
        RED,
        LineCap::Round,
        LineJoin::Round,
    ));
    scene.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &scene, 64.0, 64.0);
    assert_pixel(
        pixel(&image, 32, 32),
        [255, 128, 128, 255],
        3,
        "half-opacity stroked horizontal line",
    );
    assert_pixel(pixel(&image, 32, 20), OPAQUE_WHITE, 0, "above the line");
}

#[test]
fn path_wider_than_the_max_dimension_is_cropped_to_the_target() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    // A 5220 px wide line exceeds the 4096 px bitmap limit; the visible part
    // in the 200x100 target must still be drawn instead of skipped.
    let mut items = vec![SceneItem::Quad(quad(0.0, 0.0, 200.0, 100.0, WHITE))];
    items.push(stroked_path(
        vec![
            PathCommand::MoveTo(Point::new(-100.0, 50.0)),
            PathCommand::LineTo(Point::new(5120.0, 50.0)),
        ],
        4.0,
        RED,
        LineCap::Round,
        LineJoin::Round,
    ));
    let image = capture(&mut renderer, &mut text, &scene(items), 200.0, 100.0);
    assert_pixel(
        pixel(&image, 100, 50),
        OPAQUE_RED,
        3,
        "visible part of huge line",
    );
    assert_pixel(
        pixel(&image, 100, 20),
        OPAQUE_WHITE,
        0,
        "above the huge line",
    );
}

#[test]
fn miter_join_tip_is_not_clipped() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    // The sharp corner's miter tip reaches ~8.9 px above the vertex with a
    // width-8 stroke, beyond the old half-width plus one pixel pad of 5 px.
    let mut items = vec![SceneItem::Quad(quad(0.0, 0.0, 64.0, 64.0, WHITE))];
    items.push(stroked_path(
        vec![
            PathCommand::MoveTo(Point::new(-18.0, 110.0)),
            PathCommand::LineTo(Point::new(32.0, 10.0)),
            PathCommand::LineTo(Point::new(82.0, 110.0)),
        ],
        8.0,
        Rgba::BLACK,
        LineCap::Butt,
        LineJoin::Miter,
    ));
    let image = capture(&mut renderer, &mut text, &scene(items), 64.0, 64.0);
    assert_pixel(
        pixel(&image, 32, 3),
        [0, 0, 0, 255],
        10,
        "miter tip above vertex",
    );
    assert_pixel(pixel(&image, 32, 30), OPAQUE_WHITE, 0, "inside the open V");
}

fn surface_texture(
    renderer: &WgpuRenderer,
    label: &str,
    format: wgpu::TextureFormat,
    view_formats: &[wgpu::TextureFormat],
    sample_count: u32,
    array_layers: u32,
) -> wgpu::Texture {
    renderer.device().create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: 4,
            height: 4,
            depth_or_array_layers: array_layers,
        },
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats,
        texture_binding_view_dimension: None,
    })
}

fn register_solid_surface(renderer: &mut WgpuRenderer, id: SurfaceId, rgba: [u8; 4]) {
    let texture = surface_texture(
        renderer,
        "regression surface",
        wgpu::TextureFormat::Rgba8Unorm,
        &[],
        1,
        1,
    );
    let mut data = Vec::with_capacity(4 * 4 * 4);
    for _ in 0..4 * 4 {
        data.extend_from_slice(&rgba);
    }
    renderer.queue().write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * 4),
            rows_per_image: Some(4),
        },
        wgpu::Extent3d {
            width: 4,
            height: 4,
            depth_or_array_layers: 1,
        },
    );
    renderer
        .register_surface(id, Arc::new(texture))
        .expect("register surface");
}

#[test]
fn surface_rejects_multisampled_texture_with_error() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let texture = surface_texture(
        &renderer,
        "multisampled surface",
        wgpu::TextureFormat::Rgba8Unorm,
        &[],
        4,
        1,
    );
    match renderer.register_surface(SurfaceId(9001), Arc::new(texture)) {
        Err(RenderError::Other(message)) => assert!(
            message.contains("sample"),
            "error should name the sample count: {message}"
        ),
        other => panic!("expected a clear error, got {other:?}"),
    }
    assert!(!renderer.has_surface(SurfaceId(9001)));
}

#[test]
fn surface_rejects_array_texture_with_error() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let texture = surface_texture(
        &renderer,
        "array surface",
        wgpu::TextureFormat::Rgba8Unorm,
        &[],
        1,
        2,
    );
    match renderer.register_surface(SurfaceId(9002), Arc::new(texture)) {
        Err(RenderError::Other(message)) => assert!(
            message.contains("array"),
            "error should name the array layers: {message}"
        ),
        other => panic!("expected a clear error, got {other:?}"),
    }
    assert!(!renderer.has_surface(SurfaceId(9002)));
}

#[test]
fn surface_rejects_srgb_texture_without_matching_view_format() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    // An sRGB texture whose descriptor does not list the non-sRGB view format:
    // the renderer needs that view for sRGB-space blending, and wgpu would
    // panic on the reinterpreted view without an error scope.
    let texture = surface_texture(
        &renderer,
        "srgb surface without view formats",
        wgpu::TextureFormat::Rgba8UnormSrgb,
        &[],
        1,
        1,
    );
    match renderer.register_surface(SurfaceId(9003), Arc::new(texture)) {
        Err(RenderError::Other(message)) => assert!(
            message.contains("sampled"),
            "error should explain the view failure: {message}"
        ),
        other => panic!("expected a clear error, got {other:?}"),
    }
    assert!(!renderer.has_surface(SurfaceId(9003)));
}

#[test]
fn surface_accepts_srgb_texture_with_matching_view_format() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let texture = surface_texture(
        &renderer,
        "srgb surface with view format",
        wgpu::TextureFormat::Rgba8UnormSrgb,
        &[wgpu::TextureFormat::Rgba8Unorm],
        1,
        1,
    );
    renderer
        .register_surface(SurfaceId(9004), Arc::new(texture))
        .expect("srgb texture with the non-sRGB view format listed registers");
    assert!(renderer.has_surface(SurfaceId(9004)));
}

#[test]
fn paint_target_is_clamped_to_the_device_limit() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let limit = renderer.device().limits().max_texture_dimension_2d;
    let mut text = DummyText::new();
    let id = SurfaceId(9010);
    let seen = Rc::new(Cell::new((0u32, 0u32)));
    let seen_in_paint = Rc::clone(&seen);
    rui_render::surface_paint::register_surface_paint(
        id,
        move |cx| {
            seen_in_paint.set((cx.width, cx.height));
            let _pass = cx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("paint clamp test"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: cx.target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 1.0,
                            g: 0.0,
                            b: 0.0,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            Ok(())
        },
        || {},
    );
    // A surface rect twice the device texture limit wide: the paint target
    // must be clamped instead of panicking in texture creation, and the drawn
    // rectangle must stay the logical rect.
    let mut scene = Scene::new();
    let mut layer = Layer::new(LayerId::ROOT);
    layer.items.push(SceneItem::Surface(Surface {
        id,
        rect: Rect::new(0.0, 0.0, (limit * 2) as f32, 8.0),
        radii: Corners::ZERO,
        opacity: 1.0,
    }));
    scene.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &scene, 16.0, 16.0);
    let (width, height) = seen.get();
    assert!(
        (1..=limit).contains(&width),
        "paint width {width} must be clamped to the limit {limit}"
    );
    assert!(
        (1..=8).contains(&height),
        "paint height {height} must stay within the requested 8"
    );
    assert_pixel(
        pixel(&image, 4, 4),
        OPAQUE_RED,
        2,
        "painted surface covers its rect",
    );
    assert_pixel(
        pixel(&image, 4, 12),
        TRANSPARENT,
        0,
        "outside the drawn rect stays empty",
    );
    assert!(rui_render::surface_paint::unregister_surface_paint(id));
}

#[test]
fn scaled_image_edge_over_white_stays_white() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    // 2x1 image: half-transparent white next to fully transparent, drawn
    // scaled up so bilinear filtering blends across the texel boundary.
    let source = ImageSource::Rgba(Arc::new(Image::new(
        2,
        1,
        vec![255u8, 255, 255, 128, 0, 0, 0, 0],
    )));
    let mut scene = full_background(8.0, 4.0);
    let mut layer = Layer::new(LayerId(1));
    layer.items.push(image_item(
        Rect::new(0.0, 0.0, 8.0, 4.0),
        Corners::ZERO,
        source,
        ObjectFit::Fill,
    ));
    scene.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &scene, 8.0, 4.0);
    // Premultiplied upload keeps the filtered edge at 255 over white;
    // straight-alpha filtering would darken it to about 225.
    for x in [3u32, 4] {
        for y in [0u32, 3] {
            assert_pixel(
                pixel(&image, x, y),
                OPAQUE_WHITE,
                6,
                &format!("filtered edge pixel ({x}, {y})"),
            );
        }
    }
}

#[test]
fn solid_images_keep_exact_colors_with_premultiplied_upload() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    // Opaque pixels are unchanged by premultiplication.
    let opaque = scene(vec![image_item(
        Rect::new(0.0, 0.0, 2.0, 2.0),
        Corners::ZERO,
        ImageSource::Rgba(Arc::new(Image::new(
            2,
            2,
            [12u8, 34, 56, 255].repeat(4).to_vec(),
        ))),
        ObjectFit::Fill,
    )]);
    let image = capture(&mut renderer, &mut text, &opaque, 2.0, 2.0);
    assert_pixel(
        pixel(&image, 1, 1),
        [12, 34, 56, 255],
        1,
        "opaque image pixel stays exact",
    );

    // A half-transparent solid over a transparent target round-trips through
    // the premultiplied upload and the unpremultiplying readback.
    let half = scene(vec![image_item(
        Rect::new(0.0, 0.0, 2.0, 2.0),
        Corners::ZERO,
        ImageSource::Rgba(Arc::new(Image::new(
            2,
            2,
            [200u8, 100, 50, 128].repeat(4).to_vec(),
        ))),
        ObjectFit::Fill,
    )]);
    let image = capture(&mut renderer, &mut text, &half, 2.0, 2.0);
    assert_pixel(
        pixel(&image, 1, 1),
        [200, 100, 50, 128],
        2,
        "half-transparent image pixel keeps its color",
    );
}

#[test]
fn surface_opacity_scales_the_drawn_texture() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    register_solid_surface(&mut renderer, SurfaceId(9020), [255, 0, 0, 255]);
    let surface_scene = |opacity: f32| {
        let mut scene = full_background(8.0, 8.0);
        let mut layer = Layer::new(LayerId(1));
        layer.items.push(SceneItem::Surface(Surface {
            id: SurfaceId(9020),
            rect: Rect::new(0.0, 0.0, 8.0, 8.0),
            radii: Corners::ZERO,
            opacity,
        }));
        scene.push_layer(layer);
        scene
    };
    // 0.25 * opaque red over white: r = 0.25 + 0.75 = 1.0, g/b = 0.75 * 255.
    let faded = capture(&mut renderer, &mut text, &surface_scene(0.25), 8.0, 8.0);
    assert_pixel(
        pixel(&faded, 4, 4),
        [255, 191, 191, 255],
        2,
        "surface drawn at 0.25 opacity",
    );
    let solid = capture(&mut renderer, &mut text, &surface_scene(1.0), 8.0, 8.0);
    assert_pixel(
        pixel(&solid, 4, 4),
        OPAQUE_RED,
        2,
        "surface drawn at full opacity",
    );
}

#[test]
fn a_group_keeps_the_shadow_of_an_offset_child() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let shadow = SceneItem::Shadow(rui_core::scene::Shadow {
        rect: Rect::new(40.0, 40.0, 10.0, 10.0),
        radii: Corners::ZERO,
        offset: Point::new(0.0, 0.0),
        blur: 0.0,
        spread: 8.0,
        color: Rgba::BLACK,
        inset: false,
    });
    let mut group = Layer::new(LayerId(7));
    group.opacity = 0.5;
    group.items = vec![
        shadow,
        SceneItem::Quad(quad(40.0, 40.0, 10.0, 10.0, Rgba::WHITE)),
    ]
    .into();
    let image = expect_ok(renderer.capture(
        &scene(vec![SceneItem::Layer(group)]),
        Size::new(64.0, 64.0),
        1.0,
        &mut DummyText::new(),
    ));
    // The spread reaches eight pixels past the box on every side.
    for (x, y) in [(35, 45), (54, 45), (45, 35), (45, 54)] {
        assert!(pixel(&image, x, y)[3] > 100, "no shadow at ({x}, {y})");
    }
}

/// Builds a 4x4 gradient where each pixel has a distinct color, all opaque.
fn opaque_gradient() -> Vec<u8> {
    let mut data = Vec::with_capacity(4 * 4 * 4);
    for y in 0..4u8 {
        for x in 0..4u8 {
            data.extend_from_slice(&[x * 60 + 10, y * 60 + 20, (x + y) * 30 + 40, 255]);
        }
    }
    data
}

#[test]
fn opaque_promise_renders_identical_pixels_to_the_alpha_path() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let gradient = opaque_gradient();

    // The same pixels through `Image::new` (copy + premultiply) and
    // `Image::new_opaque` (direct upload) must render byte-identically.
    for scale in [1.0, 2.0] {
        let size = 4.0 * scale;
        let target = |image: Image| {
            scene(vec![image_item(
                Rect::new(0.0, 0.0, size, size),
                Corners::ZERO,
                ImageSource::Rgba(Arc::new(image)),
                ObjectFit::Fill,
            )])
        };
        let via_new = capture_scaled(
            &mut renderer,
            &mut text,
            &target(Image::new(4, 4, gradient.clone())),
            size,
            size,
            scale,
        );
        let via_opaque = capture_scaled(
            &mut renderer,
            &mut text,
            &target(Image::new_opaque(4, 4, gradient.clone())),
            size,
            size,
            scale,
        );
        assert_eq!(
            via_new.data, via_opaque.data,
            "opaque and alpha path render identically at scale {scale}"
        );
    }

    // Pin the expected pixels so today's output is covered: an opaque pixel
    // keeps its exact color through both paths.
    let pinned = scene(vec![image_item(
        Rect::new(0.0, 0.0, 4.0, 4.0),
        Corners::ZERO,
        ImageSource::Rgba(Arc::new(Image::new_opaque(4, 4, gradient.clone()))),
        ObjectFit::Fill,
    )]);
    let image = capture(&mut renderer, &mut text, &pinned, 4.0, 4.0);
    // Pixel (1, 0): x=1, y=0 → [70, 20, 70, 255].
    assert_pixel(
        pixel(&image, 1, 0),
        [70, 20, 70, 255],
        1,
        "opaque gradient pixel",
    );
    // Pixel (0, 1): x=0, y=1 → [10, 80, 70, 255].
    assert_pixel(
        pixel(&image, 0, 1),
        [10, 80, 70, 255],
        1,
        "opaque gradient pixel",
    );

    // A translucent image through `Image::new` keeps its premultiplied
    // round-trip: [200, 100, 50, 128] over a transparent target.
    let translucent = scene(vec![image_item(
        Rect::new(0.0, 0.0, 2.0, 2.0),
        Corners::ZERO,
        ImageSource::Rgba(Arc::new(Image::new(
            2,
            2,
            [200u8, 100, 50, 128].repeat(4).to_vec(),
        ))),
        ObjectFit::Fill,
    )]);
    let image = capture(&mut renderer, &mut text, &translucent, 2.0, 2.0);
    assert_pixel(
        pixel(&image, 1, 1),
        [200, 100, 50, 128],
        2,
        "translucent pixel keeps its color through the alpha path",
    );
}
