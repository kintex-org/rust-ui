//! Golden snapshot covering every render effect in one frame: box shadow,
//! opacity group, backdrop blur, own-layer blur, tinted SVG, a PNG file with
//! intrinsic size, a canvas with text, and an external surface texture.
//!
//! The golden lives in `tests/snapshots/render-effects-golden.png`. Run with
//! `RUI_UPDATE_SNAPSHOTS=1` to create or update it; a normal run compares
//! against it with a tolerance so other GPUs do not break. The test drives
//! the real chain (`view!` → tree → layout → pipeline → wgpu renderer)
//! through [`HeadlessApp`] and is skipped when no GPU adapter is available.

use std::sync::Arc;

use rui::canvas::{Canvas, CanvasContext, CanvasProps};
use rui::gpu as wgpu;
use rui::prelude::*;
use rui::test::{HeadlessApp, Tolerance, assert_snapshot_with};
use rui::viewport::{Viewport, ViewportProps};
use rui::{Image, Rgba, SurfaceId, TextStyle};

const WIDTH: f32 = 480.0;
const HEIGHT: f32 = 320.0;

/// A five-point star filled with `currentColor`, tinted by the text color.
const STAR_SVG: &str = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 56 56' width='56' height='56'><path d='M28 4 L35 20 L52 22 L39 33 L42 50 L28 41 L14 50 L17 33 L4 22 L21 20 Z' fill='currentColor'/></svg>";

fn app_with(root: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(WIDTH, HEIGHT), 1.0, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("golden headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping golden headless test: {error}");
            None
        }
    }
}

/// Writes a 64x40 orange/cream checkerboard PNG to a temp file and returns
/// its path as a string.
fn write_checker_png() -> (std::path::PathBuf, String) {
    let mut data = Vec::with_capacity(64 * 40 * 4);
    for y in 0..40u32 {
        for x in 0..64u32 {
            let on = (x / 8 + y / 8) % 2 == 0;
            let pixel: [u8; 4] = if on {
                [251, 146, 60, 255]
            } else {
                [255, 247, 237, 255]
            };
            data.extend_from_slice(&pixel);
        }
    }
    let image = Image {
        width: 64,
        height: 40,
        data,
    };
    let png = rui::render::image_to_png(&image).expect("encode checker png");
    let path = std::env::temp_dir().join(format!(
        "rui_test_golden_checker_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::write(&path, &png).expect("write checker png");
    let src = path.to_string_lossy().into_owned();
    (path, src)
}

/// Registers a 120x80 green-yellow-red gradient texture under `id`.
fn register_gradient(app: &mut HeadlessApp, id: SurfaceId) {
    let width = 120u32;
    let height = 80u32;
    let renderer = app.renderer();
    let texture = renderer.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("golden surface gradient"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let green = [0x22u8, 0xc5, 0x5e];
    let yellow = [0xea, 0xb3, 0x08];
    let red = [0xef, 0x44, 0x44];
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for _y in 0..height {
        for x in 0..width {
            let t = x as f32 / (width - 1) as f32;
            let (from, to, local) = if t < 0.5 {
                (green, yellow, t * 2.0)
            } else {
                (yellow, red, (t - 0.5) * 2.0)
            };
            for channel in 0..3 {
                let value =
                    from[channel] as f32 + (to[channel] as f32 - from[channel] as f32) * local;
                data.push(value.round() as u8);
            }
            data.push(255);
        }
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
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    renderer
        .register_surface(id, Arc::new(texture))
        .expect("register surface");
}

#[test]
fn render_effects_golden() {
    let (png_path, png_src) = write_checker_png();
    let Some(mut app) = app_with(view! {
        <div class="relative w-[480px] h-[320px] bg-[#0f172a]">
            // Box shadow on a light card.
            <div class="absolute left-[16px] top-[16px] w-[130px] h-[84px] rounded-[12px] bg-[#f1f5f9] shadow-lg" />

            // Opacity group: two overlapping blocks composited at 50%.
            <div class="absolute left-[162px] top-[16px] w-[130px] h-[84px] opacity-50">
                <div class="absolute left-0 top-0 w-[80px] h-[84px] bg-[#ef4444]" />
                <div class="absolute left-[50px] top-0 w-[80px] h-[84px] bg-[#3b82f6]" />
            </div>

            // Tinted SVG icon: currentColor follows the text color.
            <div class="absolute left-[308px] top-[16px] w-[56px] h-[56px] text-[#fbbf24]">
                <svg src={STAR_SVG} class="w-[56px] h-[56px]" />
            </div>

            // PNG file drawn at its intrinsic size (64x40, no size classes).
            <img src={png_src} alt="checker" class="absolute left-[380px] top-[16px]" />

            // Backdrop blur: frosted panel over colored bars.
            <div class="absolute top-[116px] left-[16px] w-[30px] h-[92px] bg-[#ef4444]" />
            <div class="absolute top-[116px] left-[46px] w-[30px] h-[92px] bg-[#f97316]" />
            <div class="absolute top-[116px] left-[76px] w-[30px] h-[92px] bg-[#eab308]" />
            <div class="absolute top-[116px] left-[106px] w-[30px] h-[92px] bg-[#22c55e]" />
            <div class="absolute top-[116px] left-[136px] w-[30px] h-[92px] bg-[#06b6d4]" />
            <div class="absolute top-[116px] left-[166px] w-[30px] h-[92px] bg-[#3b82f6]" />
            <div class="absolute top-[116px] left-[196px] w-[30px] h-[92px] bg-[#a855f7]" />
            <div class="absolute left-[36px] top-[126px] w-[170px] h-[72px] rounded-[14px] bg-[#ffffff]/15 backdrop-blur-md" />

            // Own-layer blur: sharp blocks blurred and bleeding past bounds.
            <div class="absolute left-[242px] top-[116px] w-[120px] h-[92px] blur-[3px]">
                <div class="absolute left-[10px] top-[16px] w-[60px] h-[60px] rounded-[24px] bg-[#f43f5e]" />
                <div class="absolute left-[50px] top-[16px] w-[60px] h-[60px] rounded-[24px] bg-[#22d3ee]" />
            </div>

            // Canvas with vector shapes and text.
            <Canvas
                class="absolute left-[16px] top-[224px] w-[210px] h-[80px]"
                draw={|ctx: &mut CanvasContext, _size: Size| {
                    ctx.begin_path();
                    ctx.move_to(Point::new(8.0, 8.0));
                    ctx.line_to(Point::new(202.0, 8.0));
                    ctx.line_to(Point::new(202.0, 72.0));
                    ctx.line_to(Point::new(8.0, 72.0));
                    ctx.close_path();
                    ctx.set_fill(Rgba::new(0.20, 0.29, 0.45, 1.0));
                    ctx.fill();
                    ctx.set_stroke(Rgba::new(0.98, 0.75, 0.14, 1.0), 2.0);
                    ctx.stroke();
                    ctx.fill_text(
                        "Golden",
                        Point::new(20.0, 54.0),
                        TextStyle::new(26.0, Rgba::new(1.0, 1.0, 1.0, 1.0)),
                    );
                }}
            />

            // External surface texture in a viewport.
            <Viewport
                surface={SurfaceId(7)}
                class="absolute left-[242px] top-[224px] w-[120px] h-[80px] rounded-[10px]"
            />
        </div>
    }) else {
        std::fs::remove_file(&png_path).ok();
        return;
    };
    register_gradient(&mut app, SurfaceId(7));

    let image = app.screenshot().expect("screenshot");
    std::fs::remove_file(&png_path).ok();

    // Tolerance absorbs GPU-dependent blur and text rasterization differences.
    assert_snapshot_with(
        "render-effects-golden",
        &image,
        Tolerance {
            max_channel_delta: 24,
            max_different_fraction: 0.02,
        },
    );
}
