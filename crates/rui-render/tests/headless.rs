//! Headless pixel tests for the wgpu renderer.
//!
//! Every test skips with a clear message when no wgpu adapter is available,
//! unless `RUI_REQUIRE_GPU` is set or `CI` is present, in which case a missing
//! adapter fails the test.

mod common;

use std::io::Cursor;
use std::sync::Arc;

use common::{
    DummyText, RasterCall, assert_pixel, async_renderer, background_layer, border, expect_ok,
    horizontal_gradient, pixel, quad, renderer, rounded_quad, scene,
};
use rui_core::geom::{Affine, Corners, Insets, Point, Rect, Size};
use rui_core::scene::{
    Blur, Border, Brush, Clip, EncodedImage, GlyphRun, Gradient, GradientStop, Image,
    ImagePrimitive, ImageSource, Layer, LayerId, PathCommand, PathPrimitive, PositionedGlyph, Quad,
    Scene, SceneItem, Shadow, Surface, SurfaceId,
};
use rui_core::traits::{FontId, GlyphBitmap, GlyphFormat, RenderError, Renderer};
use rui_render::WgpuRenderer;
use rui_style::{ObjectFit, Rgba};

const RED: Rgba = Rgba::new(1.0, 0.0, 0.0, 1.0);
const GREEN: Rgba = Rgba::new(0.0, 1.0, 0.0, 1.0);
const BLUE: Rgba = Rgba::new(0.0, 0.0, 1.0, 1.0);
const WHITE: Rgba = Rgba::new(1.0, 1.0, 1.0, 1.0);
const BLACK: Rgba = Rgba::new(0.0, 0.0, 0.0, 1.0);
const TRANSPARENT: [u8; 4] = [0, 0, 0, 0];
const OPAQUE_RED: [u8; 4] = [255, 0, 0, 255];
const OPAQUE_GREEN: [u8; 4] = [0, 255, 0, 255];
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

/// Creates a unique temp file path for a test.
fn unique_temp_path(prefix: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir();
    let unique = format!(
        "rui_test_{}_{}_{}",
        prefix,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    dir.join(unique)
}

fn full_background(width: f32, height: f32) -> Scene {
    let mut scene = Scene::new();
    scene.push_layer(background_layer(0, width, height, WHITE));
    scene
}

#[test]
fn empty_capture_is_transparent() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let image = capture(&mut renderer, &mut text, &Scene::new(), 8.0, 8.0);
    assert_eq!((image.width, image.height), (8, 8));
    for y in 0..8 {
        for x in 0..8 {
            assert_eq!(pixel(&image, x, y), TRANSPARENT);
        }
    }
}

#[test]
fn solid_quad_covers_expected_pixels() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let scene = scene(vec![SceneItem::Quad(quad(2.0, 2.0, 4.0, 4.0, RED))]);
    let image = capture(&mut renderer, &mut text, &scene, 8.0, 8.0);
    assert_pixel(pixel(&image, 3, 3), OPAQUE_RED, 0, "inside quad");
    assert_pixel(pixel(&image, 5, 5), OPAQUE_RED, 0, "inside quad far edge");
    assert_pixel(pixel(&image, 1, 3), TRANSPARENT, 0, "left of quad");
    assert_pixel(pixel(&image, 3, 1), TRANSPARENT, 0, "above quad");
    assert_pixel(pixel(&image, 6, 3), TRANSPARENT, 0, "right of quad");
}

#[test]
fn translucent_quad_reads_back_straight_alpha() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    // Coverage with alpha: the quad is fully covered but only half opaque.
    // draw a fully covered opaque frame around it to keep the edge binary-free.
    let translucent = scene(vec![SceneItem::Quad(quad(
        0.0,
        0.0,
        8.0,
        8.0,
        Rgba::new(1.0, 0.0, 0.0, 0.5),
    ))]);
    let image = capture(&mut renderer, &mut text, &translucent, 8.0, 8.0);
    let got = pixel(&image, 4, 4);
    assert_pixel(got, [255, 0, 0, 128], 3, "translucent red straight alpha");

    let opaque_backdrop = scene(vec![
        SceneItem::Quad(quad(0.0, 0.0, 8.0, 8.0, WHITE)),
        SceneItem::Quad(quad(0.0, 0.0, 8.0, 8.0, Rgba::new(1.0, 0.0, 0.0, 0.5))),
    ]);
    let image = capture(&mut renderer, &mut text, &opaque_backdrop, 8.0, 8.0);
    // 50 percent red over white blends in sRGB space like a browser.
    assert_pixel(
        pixel(&image, 4, 4),
        [255, 128, 128, 255],
        3,
        "half red over white",
    );
}

#[test]
fn rounded_corners_are_per_corner() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    // Only the bottom-right corner is rounded.
    let mut scene = full_background(32.0, 32.0);
    let mut layer = Layer::new(LayerId(1));
    layer.items.push(SceneItem::Quad(rounded_quad(
        4.0,
        4.0,
        20.0,
        20.0,
        Corners::new(0.0, 0.0, 10.0, 0.0),
        RED,
    )));
    scene.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &scene, 32.0, 32.0);
    assert_pixel(pixel(&image, 5, 5), OPAQUE_RED, 0, "square top-left corner");
    assert_pixel(
        pixel(&image, 22, 5),
        OPAQUE_RED,
        0,
        "square top-right corner",
    );
    assert_pixel(
        pixel(&image, 5, 22),
        OPAQUE_RED,
        0,
        "square bottom-left corner",
    );
    // Pixel center (23.5, 23.5) lies outside the 10px bottom-right radius.
    assert_pixel(
        pixel(&image, 23, 23),
        OPAQUE_WHITE,
        2,
        "rounded bottom-right corner",
    );
    assert_pixel(pixel(&image, 12, 12), OPAQUE_RED, 0, "center");
}

#[test]
fn fully_rounded_quad_is_a_circle() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut scene = full_background(32.0, 32.0);
    let mut layer = Layer::new(LayerId(1));
    layer.items.push(SceneItem::Quad(rounded_quad(
        4.0,
        4.0,
        20.0,
        20.0,
        Corners::all(10.0),
        RED,
    )));
    scene.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &scene, 32.0, 32.0);
    // Center of the circle is (14, 14) with radius 10; (5.5, 5.5) is 12px away.
    assert_pixel(
        pixel(&image, 5, 5),
        OPAQUE_WHITE,
        2,
        "outside circle corner",
    );
    assert_pixel(pixel(&image, 14, 14), OPAQUE_RED, 0, "circle center");
    assert_pixel(
        pixel(&image, 14, 5),
        OPAQUE_RED,
        0,
        "circle near top edge fully inside",
    );
}

#[test]
fn border_uses_per_side_widths() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut scene = full_background(32.0, 32.0);
    let mut layer = Layer::new(LayerId(1));
    layer.items.push(SceneItem::Quad(Quad {
        rect: Rect::new(2.0, 2.0, 20.0, 20.0),
        radii: Corners::ZERO,
        fill: Brush::Solid(RED),
        border: Some(border(Insets::new(4.0, 2.0, 4.0, 2.0), BLACK)),
    }));
    scene.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &scene, 32.0, 32.0);
    // Rect spans x 2..22, y 2..22. Left border x 2..4, top y 2..6,
    // right x 20..22, bottom y 18..22.
    assert_pixel(pixel(&image, 3, 12), [0, 0, 0, 255], 0, "left border");
    assert_pixel(pixel(&image, 12, 3), [0, 0, 0, 255], 0, "top border");
    assert_pixel(pixel(&image, 21, 12), [0, 0, 0, 255], 0, "right border");
    assert_pixel(pixel(&image, 12, 21), [0, 0, 0, 255], 0, "bottom border");
    assert_pixel(pixel(&image, 12, 12), OPAQUE_RED, 0, "inner fill");
    assert_pixel(pixel(&image, 1, 12), OPAQUE_WHITE, 0, "outside left");
    assert_pixel(pixel(&image, 12, 1), OPAQUE_WHITE, 0, "outside top");
}

#[test]
fn rounded_border_keeps_inner_radii_consistent() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut scene = full_background(40.0, 40.0);
    let mut layer = Layer::new(LayerId(1));
    layer.items.push(SceneItem::Quad(Quad {
        rect: Rect::new(4.0, 4.0, 32.0, 32.0),
        radii: Corners::all(16.0),
        fill: Brush::Solid(RED),
        border: Some(Border {
            widths: Insets::all(4.0),
            color: BLACK,
        }),
    }));
    scene.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &scene, 40.0, 40.0);
    assert_pixel(
        pixel(&image, 5, 20),
        [0, 0, 0, 255],
        2,
        "left border inside circle edge",
    );
    assert_pixel(pixel(&image, 20, 20), OPAQUE_RED, 0, "inner fill center");
    // Outer corner pixel of the bounding box is outside the rounded shape.
    assert_pixel(pixel(&image, 4, 4), OPAQUE_WHITE, 2, "rounded outer corner");
}

fn gradient_expected(t: f32, from: Rgba, to: Rgba) -> [u8; 4] {
    let alpha = from.a + (to.a - from.a) * t;
    if alpha <= 1.0e-5 {
        return [0, 0, 0, 0];
    }
    let channel = |a: f32, b: f32| {
        let premul = a * from.a + (b * to.a - a * from.a) * t;
        ((premul / alpha).clamp(0.0, 1.0) * 255.0).round() as u8
    };
    [
        channel(from.r, to.r),
        channel(from.g, to.g),
        channel(from.b, to.b),
        (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

#[test]
fn linear_gradient_interpolates_in_srgb() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let scene = scene(vec![SceneItem::Quad(horizontal_gradient(
        0.0, 0.0, 100.0, 8.0, RED, BLUE,
    ))]);
    let image = capture(&mut renderer, &mut text, &scene, 100.0, 8.0);
    for x in [0u32, 25, 50, 75, 99] {
        let t = (x as f32 + 0.5) / 100.0;
        let expected = gradient_expected(t, RED, BLUE);
        assert_pixel(pixel(&image, x, 4), expected, 3, "gradient stop");
    }
}

#[test]
fn gradient_with_three_stops_and_resampling() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let gradient = Gradient {
        start: Point::new(0.0, 0.0),
        end: Point::new(100.0, 0.0),
        stops: vec![
            GradientStop {
                offset: 0.0,
                color: RED,
            },
            GradientStop {
                offset: 0.5,
                color: GREEN,
            },
            GradientStop {
                offset: 1.0,
                color: BLUE,
            },
        ],
    };
    let quad_three = Quad {
        rect: Rect::new(0.0, 0.0, 100.0, 4.0),
        radii: Corners::ZERO,
        fill: Brush::LinearGradient(gradient),
        border: None,
    };
    let image = capture(
        &mut renderer,
        &mut text,
        &scene(vec![SceneItem::Quad(quad_three)]),
        100.0,
        4.0,
    );
    // Quarter point: halfway between red and green.
    let expected = gradient_expected(0.5, RED, GREEN);
    assert_pixel(
        pixel(&image, 24, 2),
        expected,
        4,
        "gradient three-stop quarter",
    );

    // More than eight stops are resampled to eight evenly spaced stops.
    let many: Vec<GradientStop> = (0..20)
        .map(|index| GradientStop {
            offset: index as f32 / 19.0,
            color: if index % 2 == 0 { RED } else { BLUE },
        })
        .collect();
    let quad_many = Quad {
        rect: Rect::new(0.0, 0.0, 100.0, 4.0),
        radii: Corners::ZERO,
        fill: Brush::LinearGradient(Gradient {
            start: Point::new(0.0, 0.0),
            end: Point::new(100.0, 0.0),
            stops: many,
        }),
        border: None,
    };
    let image = capture(
        &mut renderer,
        &mut text,
        &scene(vec![SceneItem::Quad(quad_many)]),
        100.0,
        4.0,
    );
    // The resampled stops keep the red start and blue end dominant; the
    // midpoint stays between red and blue.
    let start = pixel(&image, 0, 2);
    assert!(
        start[0] > 230 && start[2] < 40,
        "resampled start is red: {start:?}"
    );
    let end = pixel(&image, 99, 2);
    assert!(
        end[2] > 230 && end[0] < 40,
        "resampled end is blue: {end:?}"
    );
    let mid = pixel(&image, 50, 2);
    assert!(
        mid[0] > 40 && mid[2] > 40,
        "resampled midpoint is a blend: {mid:?}"
    );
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

fn box_sdf(point: (f32, f32), rect: (f32, f32, f32, f32)) -> f32 {
    let (px, py) = point;
    let (x, y, w, h) = rect;
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let qx = (px - cx).abs() - w * 0.5;
    let qy = (py - cy).abs() - h * 0.5;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0)
}

fn outer_shadow_pixel(x: u32, y: u32, rect: (f32, f32, f32, f32), blur: f32) -> [u8; 4] {
    let p = (x as f32 + 0.5, y as f32 + 0.5);
    let d = box_sdf(p, rect);
    let sigma = blur * 0.5;
    let factor = if sigma <= 0.0001 {
        (0.5 - d).clamp(0.0, 1.0)
    } else {
        0.5 * (1.0 - erf_approx(d / (sigma * std::f32::consts::SQRT_2)))
    };
    // Black shadow over white background, composited in sRGB space like a browser.
    let value = ((1.0 - factor).clamp(0.0, 1.0) * 255.0).round() as u8;
    [value, value, value, 255]
}

#[test]
fn outer_shadow_matches_gaussian_reference() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut scene = full_background(64.0, 64.0);
    let mut layer = Layer::new(LayerId(1));
    layer.items.push(SceneItem::Shadow(Shadow {
        rect: Rect::new(20.0, 20.0, 24.0, 24.0),
        radii: Corners::ZERO,
        offset: Point::new(0.0, 0.0),
        blur: 8.0,
        spread: 0.0,
        color: BLACK,
        inset: false,
    }));
    scene.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &scene, 64.0, 64.0);
    let rect = (20.0, 20.0, 24.0, 24.0);
    for (x, y, label) in [
        (19u32, 32u32, "just outside left edge"),
        (10, 32, "falloff left"),
        (32, 19, "just above top edge"),
        (5, 5, "far corner"),
    ] {
        let expected = outer_shadow_pixel(x, y, rect, 8.0);
        assert_pixel(pixel(&image, x, y), expected, 4, label);
    }
    for (x, y, label) in [
        (32u32, 32u32, "shadow clipped at center"),
        (20, 32, "shadow clipped near left edge"),
        (32, 20, "shadow clipped near top edge"),
    ] {
        assert_pixel(pixel(&image, x, y), OPAQUE_WHITE, 0, label);
    }
    // Monotonic falloff from the edge outwards.
    let edge = pixel(&image, 19, 32)[0];
    let mid = pixel(&image, 15, 32)[0];
    let far = pixel(&image, 8, 32)[0];
    assert!(
        edge < mid && mid < far,
        "falloff should brighten: {edge} {mid} {far}"
    );
}

#[test]
fn shadow_spread_and_offset_expand_the_shape() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut scene = full_background(64.0, 64.0);
    let mut layer = Layer::new(LayerId(1));
    layer.items.push(SceneItem::Shadow(Shadow {
        rect: Rect::new(16.0, 16.0, 16.0, 16.0),
        radii: Corners::ZERO,
        offset: Point::new(8.0, 0.0),
        blur: 0.0,
        spread: 4.0,
        color: BLACK,
        inset: false,
    }));
    scene.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &scene, 64.0, 64.0);
    // Shape: rect 16..32 expanded by 4 -> 12..36, shifted by +8 -> x 20..44.
    // The outer shadow is clipped to the element rect 16..32, so only the part
    // from x = 32 to 44 remains visible.
    assert_pixel(
        pixel(&image, 22, 24),
        OPAQUE_WHITE,
        0,
        "shadow clipped inside element",
    );
    assert_pixel(
        pixel(&image, 31, 24),
        OPAQUE_WHITE,
        0,
        "shadow clipped near element right edge",
    );
    assert_pixel(
        pixel(&image, 34, 24),
        [0, 0, 0, 255],
        0,
        "visible spread shadow right of element",
    );
    assert_pixel(
        pixel(&image, 42, 24),
        [0, 0, 0, 255],
        0,
        "near shifted right edge",
    );
    assert_pixel(
        pixel(&image, 18, 24),
        OPAQUE_WHITE,
        0,
        "left of shifted shape",
    );
    assert_pixel(
        pixel(&image, 46, 24),
        OPAQUE_WHITE,
        0,
        "right of shifted shape",
    );
}

#[test]
fn inset_shadow_is_clipped_to_the_element() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut scene = full_background(64.0, 64.0);
    let mut layer = Layer::new(LayerId(1));
    layer.items.push(SceneItem::Shadow(Shadow {
        rect: Rect::new(16.0, 16.0, 32.0, 32.0),
        radii: Corners::ZERO,
        offset: Point::new(0.0, 2.0),
        blur: 6.0,
        spread: 0.0,
        color: BLACK,
        inset: true,
    }));
    scene.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &scene, 64.0, 64.0);
    let element = (16.0, 16.0, 32.0, 32.0);
    let hole = (16.0, 18.0, 32.0, 32.0);
    let sigma = 3.0f32;
    for (x, y, label) in [
        (32u32, 16u32, "inset shadow top edge"),
        (32, 20, "inset shadow just below top"),
        (32, 34, "inset shadow hole center"),
        (17, 24, "inset shadow left edge"),
    ] {
        let p = (x as f32 + 0.5, y as f32 + 0.5);
        let d_hole = box_sdf(p, hole);
        let d_elem = box_sdf(p, element);
        let shadow = 0.5 * (1.0 + erf_approx(d_hole / (sigma * std::f32::consts::SQRT_2)));
        let clip = (0.5 - d_elem).clamp(0.0, 1.0);
        let factor = (shadow * clip).clamp(0.0, 1.0);
        let value = ((1.0 - factor).clamp(0.0, 1.0) * 255.0).round() as u8;
        assert_pixel(pixel(&image, x, y), [value, value, value, 255], 4, label);
    }
    // Above the element the inset shadow is not painted at all.
    assert_pixel(
        pixel(&image, 32, 10),
        OPAQUE_WHITE,
        0,
        "above inset element",
    );
}

#[test]
fn rectangular_clip_sets_scissor() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut scene = full_background(32.0, 32.0);
    let mut layer = Layer::new(LayerId(1));
    layer
        .clips
        .push(Clip::rect(Rect::new(10.0, 10.0, 10.0, 10.0)));
    layer
        .items
        .push(SceneItem::Quad(quad(0.0, 0.0, 32.0, 32.0, RED)));
    scene.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &scene, 32.0, 32.0);
    assert_pixel(pixel(&image, 15, 15), OPAQUE_RED, 0, "inside clip");
    assert_pixel(pixel(&image, 9, 15), OPAQUE_WHITE, 0, "left of clip");
    assert_pixel(pixel(&image, 20, 15), OPAQUE_WHITE, 0, "right of clip");
    assert_pixel(pixel(&image, 15, 9), OPAQUE_WHITE, 0, "above clip");
    assert_pixel(pixel(&image, 15, 20), OPAQUE_WHITE, 0, "below clip");
}

#[test]
fn rounded_clip_is_an_sdf_mask() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut scene = full_background(48.0, 48.0);
    let mut layer = Layer::new(LayerId(1));
    layer.clips.push(Clip {
        rect: Rect::new(4.0, 4.0, 40.0, 40.0),
        radii: Corners::all(20.0),
    });
    layer
        .items
        .push(SceneItem::Quad(quad(0.0, 0.0, 48.0, 48.0, RED)));
    scene.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &scene, 48.0, 48.0);
    // Circle center (24, 24) radius 20.
    assert_pixel(pixel(&image, 24, 24), OPAQUE_RED, 0, "inside rounded clip");
    assert_pixel(
        pixel(&image, 24, 6),
        OPAQUE_RED,
        1,
        "rounded clip top inside",
    );
    assert_pixel(
        pixel(&image, 5, 5),
        OPAQUE_WHITE,
        2,
        "rounded clip outer corner",
    );
    assert_pixel(pixel(&image, 2, 24), OPAQUE_WHITE, 0, "outside clip rect");
}

#[test]
fn nested_clips_intersect_scissor_and_sdf() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut scene = full_background(48.0, 48.0);
    let mut layer = Layer::new(LayerId(1));
    layer.clips.push(Clip {
        rect: Rect::new(0.0, 0.0, 40.0, 40.0),
        radii: Corners::all(20.0),
    });
    layer.clips.push(Clip {
        rect: Rect::new(8.0, 8.0, 40.0, 40.0),
        radii: Corners::all(20.0),
    });
    layer
        .items
        .push(SceneItem::Quad(quad(0.0, 0.0, 48.0, 48.0, RED)));
    scene.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &scene, 48.0, 48.0);
    // Intersection of circle (20,20,r20) and circle (28,28,r20), scissored to the
    // first clip bounds (0..40) and the second (8..48) -> (8..40).
    assert_pixel(
        pixel(&image, 20, 20),
        OPAQUE_RED,
        1,
        "inside both rounded clips",
    );
    assert_pixel(
        pixel(&image, 30, 30),
        OPAQUE_RED,
        1,
        "inside both rounded clips lower right",
    );
    assert_pixel(
        pixel(&image, 10, 10),
        OPAQUE_WHITE,
        2,
        "outside second circle",
    );
    assert_pixel(
        pixel(&image, 44, 24),
        OPAQUE_WHITE,
        0,
        "outside first clip scissor",
    );
    assert_pixel(
        pixel(&image, 6, 24),
        OPAQUE_WHITE,
        0,
        "outside second clip scissor",
    );
}

#[test]
fn rectangular_clip_combines_with_rounded_clip() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut scene = full_background(48.0, 48.0);
    let mut layer = Layer::new(LayerId(1));
    layer
        .clips
        .push(Clip::rect(Rect::new(4.0, 4.0, 40.0, 40.0)));
    layer.clips.push(Clip {
        rect: Rect::new(4.0, 4.0, 40.0, 40.0),
        radii: Corners::all(20.0),
    });
    layer
        .items
        .push(SceneItem::Quad(quad(0.0, 0.0, 48.0, 48.0, RED)));
    scene.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &scene, 48.0, 48.0);
    assert_pixel(pixel(&image, 24, 24), OPAQUE_RED, 0, "inside both");
    assert_pixel(pixel(&image, 6, 6), OPAQUE_WHITE, 2, "outside circle");
    assert_pixel(
        pixel(&image, 2, 24),
        OPAQUE_WHITE,
        0,
        "outside rect scissor",
    );
}

#[test]
fn painter_order_within_and_across_layers() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let scene = scene(vec![
        SceneItem::Quad(quad(0.0, 0.0, 32.0, 32.0, RED)),
        SceneItem::Quad(quad(8.0, 8.0, 16.0, 16.0, BLUE)),
    ]);
    let image = capture(&mut renderer, &mut text, &scene, 32.0, 32.0);
    assert_pixel(pixel(&image, 12, 12), OPAQUE_BLUE, 0, "top quad wins");
    assert_pixel(pixel(&image, 2, 2), OPAQUE_RED, 0, "bottom quad visible");

    let mut layered = full_background(32.0, 32.0);
    let mut top = Layer::new(LayerId(1));
    top.items
        .push(SceneItem::Quad(quad(8.0, 8.0, 16.0, 16.0, GREEN)));
    layered.push_layer(top);
    let image = capture(&mut renderer, &mut text, &layered, 32.0, 32.0);
    assert_pixel(pixel(&image, 12, 12), OPAQUE_GREEN, 0, "later layer wins");
    assert_pixel(pixel(&image, 2, 2), OPAQUE_WHITE, 0, "root layer visible");
}

#[test]
fn adjacent_quads_and_buffer_growth_render_correctly() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    // First a small frame, then a large grid that forces persistent buffers to grow.
    let small = scene(vec![SceneItem::Quad(quad(0.0, 0.0, 4.0, 4.0, RED))]);
    let image = capture(&mut renderer, &mut text, &small, 4.0, 4.0);
    assert_pixel(pixel(&image, 1, 1), OPAQUE_RED, 0, "small frame");

    let mut items = Vec::new();
    for row in 0..10u32 {
        for col in 0..20u32 {
            let color = if (row + col) % 2 == 0 { RED } else { GREEN };
            items.push(SceneItem::Quad(quad(
                col as f32 * 8.0,
                row as f32 * 8.0,
                8.0,
                8.0,
                color,
            )));
        }
    }
    let image = capture(&mut renderer, &mut text, &scene(items), 160.0, 80.0);
    assert_eq!((image.width, image.height), (160, 80));
    assert_pixel(pixel(&image, 4, 4), OPAQUE_RED, 0, "cell (0,0)");
    assert_pixel(pixel(&image, 12, 4), OPAQUE_GREEN, 0, "cell (0,1)");
    assert_pixel(pixel(&image, 4, 12), OPAQUE_GREEN, 0, "cell (1,0)");
    assert_pixel(pixel(&image, 12, 12), OPAQUE_RED, 0, "cell (1,1)");
    assert_pixel(pixel(&image, 156, 76), OPAQUE_RED, 0, "last cell");
}

#[test]
fn single_quad_opacity_matches_the_group_without_an_offscreen_layer() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut scene_with = |extra: Option<SceneItem>, bordered: bool| {
        let mut scene = full_background(32.0, 32.0);
        let mut faded = Layer::new(LayerId(1));
        faded.opacity = 0.4;
        faded.transform = Affine::translate(0.3, -0.2);
        let mut item = rounded_quad(
            4.0,
            4.0,
            20.0,
            20.0,
            Corners::all(6.0),
            Rgba::new(1.0, 0.0, 0.0, 0.8),
        );
        if bordered {
            item.border = Some(border(Insets::all(2.0), BLUE));
        }
        faded.items.push(SceneItem::Quad(item));
        faded.items.extend(extra);
        scene.push_layer(faded);
        let image = capture(&mut renderer, &mut text, &scene, 32.0, 32.0);
        (image, renderer.offscreen_layer_count())
    };

    let (direct, layers) = scene_with(None, false);
    assert_eq!(layers, 0, "a lone quad is drawn directly");
    // An invisible second item forces the group path.
    let invisible = SceneItem::Quad(quad(30.0, 30.0, 1.0, 1.0, Rgba::TRANSPARENT));
    let (grouped, layers) = scene_with(Some(invisible), false);
    assert_eq!(layers, 1, "several items are faded as a group");
    for y in 0..32 {
        for x in 0..32 {
            assert_pixel(
                pixel(&direct, x, y),
                pixel(&grouped, x, y),
                2,
                &format!("direct and grouped fading at ({x}, {y})"),
            );
        }
    }

    // The border must hide the fill below it instead of fading over it.
    let (bordered, _) = scene_with(None, true);
    assert_pixel(
        pixel(&bordered, 14, 5),
        [153, 153, 255, 255],
        3,
        "faded border",
    );
}

#[test]
fn layer_opacity_uses_one_offscreen_layer() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();

    // Fully opaque layer needs no offscreen texture.
    let direct = full_background(32.0, 32.0);
    let _ = capture(&mut renderer, &mut text, &direct, 32.0, 32.0);
    assert_eq!(renderer.offscreen_layer_count(), 0);

    let mut scene = full_background(32.0, 32.0);
    let mut faded = Layer::new(LayerId(1));
    faded.opacity = 0.5;
    faded
        .items
        .push(SceneItem::Quad(quad(0.0, 0.0, 16.0, 16.0, RED)));
    faded
        .items
        .push(SceneItem::Quad(quad(8.0, 0.0, 16.0, 16.0, BLUE)));
    scene.push_layer(faded);
    let image = capture(&mut renderer, &mut text, &scene, 32.0, 32.0);
    assert_eq!(renderer.offscreen_layer_count(), 1);

    // Overlap is one opaque blue child faded once, not red fading through.
    let overlap_expected = [128, 128, 255, 255];
    assert_pixel(
        pixel(&image, 12, 4),
        overlap_expected,
        3,
        "overlap is blue only",
    );
    let red_expected = [255, 128, 128, 255];
    assert_pixel(
        pixel(&image, 4, 4),
        red_expected,
        3,
        "red child at 50 percent",
    );
    assert_pixel(
        pixel(&image, 28, 28),
        OPAQUE_WHITE,
        0,
        "background untouched",
    );

    // Rendering the same kind of layer again reuses the pooled texture.
    let _ = capture(&mut renderer, &mut text, &scene, 32.0, 32.0);
    assert_eq!(renderer.offscreen_layer_count(), 1);
}

#[test]
fn zero_opacity_layer_is_skipped() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let mut scene = full_background(16.0, 16.0);
    let mut hidden = Layer::new(LayerId(1));
    hidden.opacity = 0.0;
    hidden
        .items
        .push(SceneItem::Quad(quad(0.0, 0.0, 16.0, 16.0, RED)));
    scene.push_layer(hidden);
    let image = capture(&mut renderer, &mut text, &scene, 16.0, 16.0);
    assert_pixel(
        pixel(&image, 8, 8),
        OPAQUE_WHITE,
        0,
        "hidden layer draws nothing",
    );
    assert_eq!(renderer.offscreen_layer_count(), 0);
}

#[test]
fn layer_transform_translates_and_scales() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();

    let mut translated = full_background(32.0, 32.0);
    let mut layer = Layer::new(LayerId(1));
    layer.transform = Affine::translate(8.0, 4.0);
    layer
        .items
        .push(SceneItem::Quad(quad(0.0, 0.0, 8.0, 8.0, RED)));
    translated.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &translated, 32.0, 32.0);
    assert_eq!(
        renderer.offscreen_layer_count(),
        0,
        "pure translation draws directly without an offscreen texture"
    );
    assert_pixel(pixel(&image, 10, 6), OPAQUE_RED, 1, "translated quad");
    assert_pixel(pixel(&image, 2, 2), OPAQUE_WHITE, 0, "origin is now empty");
    assert_pixel(
        pixel(&image, 18, 6),
        OPAQUE_WHITE,
        0,
        "right of translated quad",
    );

    let mut scaled = full_background(32.0, 32.0);
    let mut layer = Layer::new(LayerId(1));
    layer.transform = Affine::scale(2.0, 2.0);
    layer
        .items
        .push(SceneItem::Quad(quad(2.0, 2.0, 4.0, 4.0, RED)));
    scaled.push_layer(layer);
    let image = capture(&mut renderer, &mut text, &scaled, 32.0, 32.0);
    assert_pixel(pixel(&image, 6, 6), OPAQUE_RED, 1, "scaled quad interior");
    assert_pixel(pixel(&image, 2, 2), OPAQUE_WHITE, 0, "outside scaled quad");
    assert_pixel(
        pixel(&image, 13, 13),
        OPAQUE_WHITE,
        0,
        "right of scaled quad",
    );
    // The scaled layer allocates one cropped offscreen texture; the translated
    // layer before it needed none.
    assert_eq!(renderer.offscreen_layer_count(), 1);
}

fn quadrant_image() -> Arc<Image> {
    let mut data = Vec::with_capacity(4 * 4 * 4);
    for y in 0..4 {
        for x in 0..4 {
            let color = match (x < 2, y < 2) {
                (true, true) => [255, 0, 0, 255],
                (false, true) => [0, 255, 0, 255],
                (true, false) => [0, 0, 255, 255],
                _ => [255, 255, 255, 255],
            };
            data.extend_from_slice(&color);
        }
    }
    Arc::new(Image::new(4, 4, data))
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
fn image_fill_maps_texels_to_the_box() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let source = ImageSource::Rgba(quadrant_image());
    let scene = scene(vec![image_item(
        Rect::new(0.0, 0.0, 8.0, 8.0),
        Corners::ZERO,
        source,
        ObjectFit::Fill,
    )]);
    let image = capture(&mut renderer, &mut text, &scene, 8.0, 8.0);
    assert_pixel(pixel(&image, 0, 0), OPAQUE_RED, 2, "top-left texel");
    assert_pixel(pixel(&image, 7, 0), OPAQUE_GREEN, 2, "top-right texel");
    assert_pixel(pixel(&image, 0, 7), OPAQUE_BLUE, 2, "bottom-left texel");
    assert_pixel(pixel(&image, 7, 7), OPAQUE_WHITE, 2, "bottom-right texel");

    // The same cached texture is reused on a second frame.
    let again = capture(&mut renderer, &mut text, &scene, 8.0, 8.0);
    assert_pixel(pixel(&again, 0, 0), OPAQUE_RED, 2, "cached image texture");
}

#[test]
fn image_contain_letterboxes_and_radius_masks() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let source = ImageSource::Rgba(quadrant_image());
    // Square image in a 16x8 box with contain: drawn area is 8x8 at x 4..12.
    let contain = scene(vec![image_item(
        Rect::new(0.0, 0.0, 16.0, 8.0),
        Corners::ZERO,
        source.clone(),
        ObjectFit::Contain,
    )]);
    let image = capture(&mut renderer, &mut text, &contain, 16.0, 8.0);
    assert_pixel(pixel(&image, 0, 0), TRANSPARENT, 0, "left letterbox");
    assert_pixel(
        pixel(&image, 3, 3),
        TRANSPARENT,
        0,
        "just left of drawn image",
    );
    assert_pixel(pixel(&image, 4, 0), OPAQUE_RED, 2, "first drawn column");
    assert_pixel(pixel(&image, 15, 3), TRANSPARENT, 0, "right letterbox");

    // Rounded mask: a radius of 8 turns the 16x16 box into a circle.
    let masked = scene(vec![image_item(
        Rect::new(0.0, 0.0, 16.0, 16.0),
        Corners::all(8.0),
        source,
        ObjectFit::Fill,
    )]);
    let image = capture(&mut renderer, &mut text, &masked, 16.0, 16.0);
    assert_eq!(pixel(&image, 0, 0)[3], 0, "corner outside radius mask");
    assert_eq!(pixel(&image, 8, 8)[3], 255, "center inside radius mask");
}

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

fn color_glyph(width: u32, height: u32, straight_rgba: [u8; 4]) -> GlyphBitmap {
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..width * height {
        data.extend_from_slice(&straight_rgba);
    }
    GlyphBitmap {
        width,
        height,
        left: 1,
        top: 1,
        advance: width as f32 + 2.0,
        format: GlyphFormat::Color,
        data,
    }
}

fn glyph_run(glyph_id: u32, x: f32, y: f32, color: Rgba) -> SceneItem {
    SceneItem::GlyphRun(GlyphRun {
        font: FontId(0),
        font_size: 10.0,
        color,
        glyphs: vec![PositionedGlyph {
            glyph_id,
            x,
            y,
            advance: 8.0,
            cluster: 0,
        }]
        .into(),
    })
}

#[test]
fn grayscale_glyph_is_placed_tinted_and_cached() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new().with_glyph(1, grayscale_glyph(2, 2, 255, 1, 1));
    let scene = scene(vec![glyph_run(1, 4.0, 8.0, BLUE)]);
    let image = capture(&mut renderer, &mut text, &scene, 16.0, 16.0);
    // Physical rect: floor(4) + left(1) = 5, baseline 8 + top(1) = 9, 2x2 pixels.
    assert_pixel(pixel(&image, 5, 9), OPAQUE_BLUE, 0, "glyph top-left");
    assert_pixel(pixel(&image, 6, 10), OPAQUE_BLUE, 0, "glyph bottom-right");
    assert_pixel(pixel(&image, 4, 9), TRANSPARENT, 0, "left of glyph");
    assert_pixel(pixel(&image, 7, 9), TRANSPARENT, 0, "right of glyph");
    assert_eq!(
        text.requests,
        vec![RasterCall {
            font: FontId(0),
            size_px: 10.0,
            glyph_id: 1,
            subpixel_x: 0.0,
        }]
    );
    assert_eq!(renderer.cached_glyph_count(), 1);

    // The second frame reuses the atlas entry and does not rasterize again.
    let again = capture(&mut renderer, &mut text, &scene, 16.0, 16.0);
    assert_pixel(pixel(&again, 5, 9), OPAQUE_BLUE, 0, "cached glyph");
    assert_eq!(text.requests.len(), 1);
}

#[test]
fn glyph_subpixel_bins_and_scale_factor() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new().with_glyph(1, grayscale_glyph(2, 2, 255, 1, 1));
    let scene = scene(vec![glyph_run(1, 4.3, 8.0, BLUE)]);
    let image = capture(&mut renderer, &mut text, &scene, 16.0, 16.0);
    // floor(4.3) + left(1) = 5; the subpixel digit selects quarter bin 1.
    assert_pixel(pixel(&image, 5, 9), OPAQUE_BLUE, 0, "subpixel glyph");
    assert_eq!(text.requests.len(), 1);
    assert_eq!(text.requests[0].subpixel_x, 0.25);
    assert_eq!(text.requests[0].glyph_id, 1);

    // At scale 2 the same logical run requests size 20px and lands at physical
    // (floor(4*2)+1, 8*2+1) = (9, 17). The physical pen is 8.6px, whose fraction
    // 0.6 selects quarter bin 2.
    let scaled = capture_scaled(&mut renderer, &mut text, &scene, 16.0, 16.0, 2.0);
    assert_eq!((scaled.width, scaled.height), (32, 32));
    assert_eq!(text.requests.len(), 2);
    assert_eq!(text.requests[1].size_px, 20.0);
    assert_eq!(text.requests[1].subpixel_x, 0.5);
    assert_pixel(
        pixel(&scaled, 9, 17),
        OPAQUE_BLUE,
        0,
        "scaled glyph top-left",
    );
    assert_pixel(
        pixel(&scaled, 10, 18),
        OPAQUE_BLUE,
        0,
        "scaled glyph bottom-right",
    );
    assert_pixel(
        pixel(&scaled, 8, 17),
        TRANSPARENT,
        0,
        "left of scaled glyph",
    );
}

#[test]
fn color_glyph_ignores_run_color_and_keeps_straight_alpha() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new()
        .with_glyph(2, color_glyph(2, 2, [255, 0, 0, 255]))
        .with_glyph(3, color_glyph(2, 2, [0, 255, 0, 128]));
    let opaque = capture(
        &mut renderer,
        &mut text,
        &scene(vec![glyph_run(2, 4.0, 4.0, WHITE)]),
        16.0,
        16.0,
    );
    assert_pixel(pixel(&opaque, 5, 5), OPAQUE_RED, 2, "color glyph pixel");
    assert_pixel(pixel(&opaque, 4, 5), TRANSPARENT, 0, "left of color glyph");

    let translucent = capture(
        &mut renderer,
        &mut text,
        &scene(vec![glyph_run(3, 4.0, 4.0, WHITE)]),
        16.0,
        16.0,
    );
    // The color bitmap is straight RGBA; readback is straight again.
    assert_pixel(
        pixel(&translucent, 5, 5),
        [0, 255, 0, 128],
        4,
        "translucent color glyph stays green with half alpha",
    );
}

#[test]
fn unfitted_glyphs_are_skipped_without_panicking() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let image = capture(
        &mut renderer,
        &mut text,
        &scene(vec![glyph_run(99, 2.0, 2.0, RED)]),
        8.0,
        8.0,
    );
    assert_eq!(pixel(&image, 2, 2), TRANSPARENT);
    assert_eq!(renderer.cached_glyph_count(), 0);
}

#[test]
fn scale_factor_maps_logical_to_physical_pixels() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let scene = scene(vec![SceneItem::Quad(quad(2.0, 2.0, 4.0, 4.0, RED))]);
    let image = capture_scaled(&mut renderer, &mut text, &scene, 8.0, 8.0, 2.0);
    assert_eq!((image.width, image.height), (16, 16));
    // Logical rect 2..6 becomes physical 4..12.
    assert_pixel(pixel(&image, 4, 4), OPAQUE_RED, 0, "physical first pixel");
    assert_pixel(pixel(&image, 11, 11), OPAQUE_RED, 0, "physical last pixel");
    assert_pixel(pixel(&image, 3, 4), TRANSPARENT, 0, "left of physical rect");
    assert_pixel(
        pixel(&image, 12, 4),
        TRANSPARENT,
        0,
        "right of physical rect",
    );
    assert_pixel(pixel(&image, 4, 12), TRANSPARENT, 0, "below physical rect");
}

#[test]
fn backdrop_blur_softens_a_hard_edge() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();

    let blurred = scene(vec![
        SceneItem::Quad(quad(0.0, 0.0, 4.0, 8.0, RED)),
        SceneItem::Quad(quad(4.0, 0.0, 4.0, 8.0, BLUE)),
        SceneItem::Blur(Blur {
            rect: Rect::new(0.0, 0.0, 8.0, 8.0),
            radii: Corners::ZERO,
            radius: 4.0,
            backdrop: true,
        }),
    ]);
    let image = capture(&mut renderer, &mut text, &blurred, 8.0, 8.0);
    // The edge at x = 4 is softened: the center mixes red and blue.
    let center = pixel(&image, 4, 4);
    assert!(
        center[0] > 40 && center[2] > 40,
        "blurred edge should mix red and blue, got {center:?}"
    );

    // Without the blur item the same scene keeps a hard edge.
    let sharp = scene(vec![
        SceneItem::Quad(quad(0.0, 0.0, 4.0, 8.0, RED)),
        SceneItem::Quad(quad(4.0, 0.0, 4.0, 8.0, BLUE)),
    ]);
    let image = capture(&mut renderer, &mut text, &sharp, 8.0, 8.0);
    assert_pixel(pixel(&image, 3, 4), OPAQUE_RED, 0, "sharp left of edge");
    assert_pixel(pixel(&image, 4, 4), OPAQUE_BLUE, 0, "sharp right of edge");
}

#[test]
fn backdrop_blur_at_the_window_edge_stays_white() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    // 100 is no multiple of the 64 pixel pool alignment, so the copied region
    // ends inside a larger pooled texture and every sampling pass must clamp
    // to the logical region instead of the texture edge.
    let blurred = scene(vec![
        SceneItem::Quad(quad(0.0, 0.0, 100.0, 100.0, WHITE)),
        SceneItem::Blur(Blur {
            rect: Rect::new(80.0, 0.0, 20.0, 100.0),
            radii: Corners::ZERO,
            radius: 4.0,
            backdrop: true,
        }),
    ]);
    let image = capture(&mut renderer, &mut text, &blurred, 100.0, 100.0);
    for y in 0..100 {
        for x in 0..100 {
            assert_pixel(
                pixel(&image, x, y),
                OPAQUE_WHITE,
                2,
                &format!("pixel ({x}, {y})"),
            );
        }
    }
}

#[test]
fn backdrop_blur_reuse_shows_no_previous_frame_pixels() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    // The red frame blurs a region that rounds to the same pooled texture
    // size as the white frame's smaller region, so the copy target is reused
    // and still holds red pixels past the new logical region.
    let red = scene(vec![
        SceneItem::Quad(quad(0.0, 0.0, 100.0, 100.0, RED)),
        SceneItem::Blur(Blur {
            rect: Rect::new(0.0, 0.0, 100.0, 100.0),
            radii: Corners::ZERO,
            radius: 1.0,
            backdrop: true,
        }),
    ]);
    capture(&mut renderer, &mut text, &red, 100.0, 100.0);
    let white = scene(vec![
        SceneItem::Quad(quad(0.0, 0.0, 100.0, 100.0, WHITE)),
        SceneItem::Blur(Blur {
            rect: Rect::new(17.0, 0.0, 83.0, 100.0),
            radii: Corners::ZERO,
            radius: 1.0,
            backdrop: true,
        }),
    ]);
    let image = capture(&mut renderer, &mut text, &white, 100.0, 100.0);
    for y in 0..100 {
        for x in 0..100 {
            assert_pixel(
                pixel(&image, x, y),
                OPAQUE_WHITE,
                6,
                &format!("pixel ({x}, {y})"),
            );
        }
    }
}

#[test]
fn path_renders_filled_triangle() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();

    let path = scene(vec![SceneItem::Path(PathPrimitive {
        commands: vec![
            PathCommand::MoveTo(Point::new(1.0, 1.0)),
            PathCommand::LineTo(Point::new(7.0, 1.0)),
            PathCommand::LineTo(Point::new(4.0, 7.0)),
            PathCommand::Close,
        ],
        fill: Some(Brush::Solid(RED)),
        stroke: None,
    })]);
    let image = capture(&mut renderer, &mut text, &path, 8.0, 8.0);
    // Center of the triangle should be red.
    assert_pixel(pixel(&image, 4, 3), OPAQUE_RED, 10, "inside triangle");
    // Corner should be transparent.
    assert_pixel(pixel(&image, 0, 0), TRANSPARENT, 0, "outside triangle");
}

#[test]
fn svg_renders_at_target_size() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();

    let svg = scene(vec![image_item(
        Rect::new(0.0, 0.0, 8.0, 8.0),
        Corners::ZERO,
        ImageSource::Svg(Arc::from(
            "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 8 8'><rect width='8' height='8' fill='blue'/></svg>",
        )),
        ObjectFit::Fill,
    )]);
    let image = capture(&mut renderer, &mut text, &svg, 8.0, 8.0);
    assert_pixel(pixel(&image, 4, 4), OPAQUE_BLUE, 10, "SVG center");
}

#[test]
fn unregistered_surface_is_skipped() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();

    let surface = scene(vec![SceneItem::Surface(Surface {
        id: SurfaceId(999),
        rect: Rect::new(0.0, 0.0, 8.0, 8.0),
        radii: Corners::ZERO,
        opacity: 1.0,
    })]);
    // Unregistered surface should not error; it is skipped.
    let image = capture(&mut renderer, &mut text, &surface, 8.0, 8.0);
    assert_pixel(
        pixel(&image, 4, 4),
        TRANSPARENT,
        0,
        "unregistered surface skipped",
    );
}

#[test]
fn capture_png_encodes_a_png_signature() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let scene = scene(vec![SceneItem::Quad(quad(0.0, 0.0, 4.0, 4.0, RED))]);
    let png = expect_ok(renderer.capture_png(&scene, Size::new(4.0, 4.0), 1.0, &mut text));
    assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    assert!(png.len() > 16);
}

#[test]
fn invalid_scale_is_reported_as_error() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let result = Renderer::capture(
        &mut renderer,
        &Scene::new(),
        Size::new(8.0, 8.0),
        0.0,
        &mut text,
    );
    assert!(matches!(result, Err(RenderError::Other(_))));
    let result = Renderer::capture(
        &mut renderer,
        &Scene::new(),
        Size::new(8.0, 8.0),
        f32::NAN,
        &mut text,
    );
    assert!(matches!(result, Err(RenderError::Other(_))));
}

#[test]
fn file_image_missing_draws_nothing_without_error() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let scene = scene(vec![image_item(
        Rect::new(0.0, 0.0, 8.0, 8.0),
        Corners::ZERO,
        ImageSource::File(Arc::from("/nonexistent/image.png")),
        ObjectFit::Fill,
    )]);
    // Missing file must not error; it draws nothing.
    let image = capture(&mut renderer, &mut text, &scene, 8.0, 8.0);
    assert_pixel(
        pixel(&image, 4, 4),
        TRANSPARENT,
        0,
        "missing file draws nothing",
    );
    // Second capture must also succeed (failure is cached, not retried).
    let image2 = capture(&mut renderer, &mut text, &scene, 8.0, 8.0);
    assert_pixel(
        pixel(&image2, 4, 4),
        TRANSPARENT,
        0,
        "cached failure draws nothing",
    );
}

#[test]
fn file_image_png_loads_and_draws() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();

    // Write a minimal valid PNG (2x2 red) to a unique temp file.
    let path = unique_temp_path("png");
    let png_image = Image::new(
        2,
        2,
        vec![
            255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255,
        ],
    );
    let png_bytes = rui_render::image_to_png(&png_image).expect("encode PNG");
    std::fs::write(&path, &png_bytes).expect("write test PNG");

    let scene = scene(vec![image_item(
        Rect::new(0.0, 0.0, 8.0, 8.0),
        Corners::ZERO,
        ImageSource::File(Arc::from(path.to_str().unwrap())),
        ObjectFit::Fill,
    )]);
    let image = capture(&mut renderer, &mut text, &scene, 8.0, 8.0);
    assert_pixel(pixel(&image, 4, 4), OPAQUE_RED, 10, "PNG file draws red");

    std::fs::remove_file(&path).ok();
}

#[test]
fn file_image_svg_loads_and_draws() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();

    let path = unique_temp_path("svg");
    std::fs::write(
        &path,
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 8 8'><rect width='8' height='8' fill='blue'/></svg>",
    )
    .expect("write test SVG");

    let scene = scene(vec![image_item(
        Rect::new(0.0, 0.0, 8.0, 8.0),
        Corners::ZERO,
        ImageSource::File(Arc::from(path.to_str().unwrap())),
        ObjectFit::Fill,
    )]);
    let image = capture(&mut renderer, &mut text, &scene, 8.0, 8.0);
    assert_pixel(pixel(&image, 4, 4), OPAQUE_BLUE, 10, "SVG file draws blue");

    std::fs::remove_file(&path).ok();
}

fn encode_test_jpeg(width: u32, height: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
    let mut data = Vec::with_capacity(pixels.len() * 3);
    for pixel in pixels {
        data.extend_from_slice(&pixel[..3]);
    }
    let image = image::RgbImage::from_raw(width, height, data).expect("valid image");
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
        .expect("encode JPEG");
    bytes
}

fn encode_test_webp(width: u32, height: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
    let mut data = Vec::with_capacity(pixels.len() * 4);
    for pixel in pixels {
        data.extend_from_slice(pixel);
    }
    let image = image::RgbaImage::from_raw(width, height, data).expect("valid image");
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::WebP)
        .expect("encode WebP");
    bytes
}

fn jpeg_with_orientation(mut jpeg: Vec<u8>, orientation: u16) -> Vec<u8> {
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"II");
    tiff.extend_from_slice(&42_u16.to_le_bytes());
    tiff.extend_from_slice(&8_u32.to_le_bytes());
    tiff.extend_from_slice(&1_u16.to_le_bytes());
    tiff.extend_from_slice(&0x0112_u16.to_le_bytes());
    tiff.extend_from_slice(&3_u16.to_le_bytes());
    tiff.extend_from_slice(&1_u32.to_le_bytes());
    tiff.extend_from_slice(&orientation.to_le_bytes());
    tiff.extend_from_slice(&[0, 0]);
    tiff.extend_from_slice(&0_u32.to_le_bytes());
    let mut payload = b"Exif\0\0".to_vec();
    payload.extend_from_slice(&tiff);
    let length = u16::try_from(payload.len() + 2).expect("small exif");
    let mut segment = vec![0xFF, 0xE1];
    segment.extend_from_slice(&length.to_be_bytes());
    segment.extend_from_slice(&payload);
    jpeg.splice(2..2, segment);
    jpeg
}

#[test]
fn encoded_alpha_webp_loads_and_draws_translucent_pixels() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let webp = encode_test_webp(1, 1, &[[255, 0, 0, 128]]);
    let scene = scene(vec![image_item(
        Rect::new(0.0, 0.0, 4.0, 4.0),
        Corners::ZERO,
        ImageSource::Encoded(EncodedImage::new(webp)),
        ObjectFit::Fill,
    )]);
    let image = capture(&mut renderer, &mut text, &scene, 4.0, 4.0);
    let center = pixel(&image, 2, 2);
    assert!(center[0] > 240 && center[1] < 15, "red WebP: {center:?}");
    assert!(center[3] > 110 && center[3] < 145, "alpha kept: {center:?}");
}

#[test]
fn jpeg_file_with_exif_orientation_draws_rotated() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let jpeg = jpeg_with_orientation(
        encode_test_jpeg(2, 1, &[[255, 0, 0, 255], [0, 255, 0, 255]]),
        6,
    );
    let path = unique_temp_path("rotated_jpg");
    std::fs::write(&path, jpeg).expect("write JPEG");
    let scene = scene(vec![image_item(
        Rect::new(0.0, 0.0, 4.0, 8.0),
        Corners::ZERO,
        ImageSource::File(Arc::from(path.to_str().unwrap())),
        ObjectFit::Fill,
    )]);
    let image = capture(&mut renderer, &mut text, &scene, 4.0, 8.0);
    let top = pixel(&image, 2, 2);
    let bottom = pixel(&image, 2, 6);
    assert!(top[0] > 180 && top[1] < 80, "rotated top is red: {top:?}");
    assert!(
        bottom[0] < 80 && bottom[1] > 180,
        "rotated bottom is green: {bottom:?}"
    );
    std::fs::remove_file(&path).ok();
}

#[test]
fn async_file_image_is_pending_first_then_draws_on_worker_completion() {
    let Some(mut renderer) = async_renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let webp = encode_test_webp(1, 1, &[[0, 0, 255, 255]]);
    let path = unique_temp_path("async_webp");
    std::fs::write(&path, webp).expect("write WebP");
    let scene = scene(vec![image_item(
        Rect::new(0.0, 0.0, 4.0, 4.0),
        Corners::ZERO,
        ImageSource::File(Arc::from(path.to_str().unwrap())),
        ObjectFit::Fill,
    )]);
    let first = capture(&mut renderer, &mut text, &scene, 4.0, 4.0);
    assert_eq!(
        pixel(&first, 2, 2),
        TRANSPARENT,
        "pending image is not painted while loading"
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let result = loop {
        let next = capture(&mut renderer, &mut text, &scene, 4.0, 4.0);
        if pixel(&next, 2, 2) != TRANSPARENT {
            break next;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "async image timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    assert_pixel(pixel(&result, 2, 2), OPAQUE_BLUE, 10, "async WebP draws");
    std::fs::remove_file(&path).ok();
}

#[test]
fn encoded_svg_uses_the_shared_svg_path_and_tint() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let svg = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 8 8'><rect width='8' height='8' fill='currentColor'/></svg>";
    let scene = scene(vec![SceneItem::Image(ImagePrimitive {
        rect: Rect::new(0.0, 0.0, 8.0, 8.0),
        radii: Corners::ZERO,
        source: ImageSource::Encoded(EncodedImage::new(svg.as_bytes().to_vec())),
        fit: ObjectFit::Fill,
        tint: Some(rui_style::Rgba::new(0.0, 0.0, 1.0, 1.0)),
    })]);
    let image = capture(&mut renderer, &mut text, &scene, 8.0, 8.0);
    assert_pixel(pixel(&image, 4, 4), OPAQUE_BLUE, 10, "encoded SVG tint");
}
