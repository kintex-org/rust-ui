//! Tests for the window target path: rendering into an external target
//! texture through [`WgpuRenderer::render_to_texture`], including the
//! intermediate-texture fallback when the target cannot be copied for
//! backdrop blurs (format mismatch or missing `COPY_SRC`).

mod common;

use std::sync::mpsc;

use common::{DummyText, expect_ok, pixel, quad, renderer, scene};
use rui_core::geom::{Corners, Rect, Size};
use rui_core::scene::{Blur, Image, Scene, SceneItem};
use rui_core::traits::Renderer;
use rui_render::wgpu::{
    BufferUsages, CommandEncoderDescriptor, Extent3d, MapMode, Origin3d, PollType,
    TexelCopyBufferInfo, TexelCopyBufferLayout, TexelCopyTextureInfo, TextureAspect,
    TextureDimension, TextureFormat, TextureUsages, TextureViewDescriptor,
};
use rui_render::{ExternalTarget, OFFSCREEN_FORMAT, WgpuRenderer};
use rui_style::Rgba;

const RED: Rgba = Rgba::new(1.0, 0.0, 0.0, 1.0);
const BLUE: Rgba = Rgba::new(0.0, 0.0, 1.0, 1.0);
const WHITE: Rgba = Rgba::new(1.0, 1.0, 1.0, 1.0);

const WIDTH: u32 = 16;
const HEIGHT: u32 = 16;

/// Renders `scene` into a fresh target texture of `format` and `width` x
/// `height` through the window path, without reading it back.
///
/// The texture always carries `COPY_SRC` for the readback; `copy_src` controls
/// what the window path believes about the target, which is what selects the
/// intermediate-texture fallback.
fn render_no_readback(
    renderer: &mut WgpuRenderer,
    scene: &Scene,
    format: TextureFormat,
    copy_src: bool,
    width: u32,
    height: u32,
    text: &mut DummyText,
) {
    let device = renderer.device().clone();
    let texture = device.create_texture(&rui_render::wgpu::TextureDescriptor {
        label: Some("rui-render test target"),
        size: Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = texture.create_view(&TextureViewDescriptor::default());
    let target = ExternalTarget {
        texture: &texture,
        view: &view,
        format,
        copy_src,
    };
    expect_ok(renderer.render_to_texture(
        scene,
        &target,
        Size::new(width as f32, height as f32),
        1.0,
        text,
    ));
}

/// Renders `scene` into a fresh target texture of `format` through the window
/// path and reads it back as RGBA8 (swizzling BGRA formats).
fn render_via(
    renderer: &mut WgpuRenderer,
    scene: &Scene,
    format: TextureFormat,
    copy_src: bool,
    text: &mut DummyText,
) -> Image {
    render_via_sized(renderer, scene, format, copy_src, WIDTH, HEIGHT, text)
}

/// Like [`render_via`], with an explicit target size.
fn render_via_sized(
    renderer: &mut WgpuRenderer,
    scene: &Scene,
    format: TextureFormat,
    copy_src: bool,
    width: u32,
    height: u32,
    text: &mut DummyText,
) -> Image {
    let device = renderer.device().clone();
    let queue = renderer.context().queue().clone();
    let texture = device.create_texture(&rui_render::wgpu::TextureDescriptor {
        label: Some("rui-render test target"),
        size: Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = texture.create_view(&TextureViewDescriptor::default());
    let target = ExternalTarget {
        texture: &texture,
        view: &view,
        format,
        copy_src,
    };
    expect_ok(renderer.render_to_texture(
        scene,
        &target,
        Size::new(width as f32, height as f32),
        1.0,
        text,
    ));

    let bytes_per_row = (width * 4).div_ceil(256) * 256;
    let readback = device.create_buffer(&rui_render::wgpu::BufferDescriptor {
        label: Some("rui-render test readback"),
        size: u64::from(bytes_per_row) * u64::from(height),
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("rui-render test readback encoder"),
    });
    encoder.copy_texture_to_buffer(
        TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: Origin3d::ZERO,
            aspect: TextureAspect::All,
        },
        TexelCopyBufferInfo {
            buffer: &readback,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(height),
            },
        },
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);

    let (sender, receiver) = mpsc::channel();
    readback.map_async(MapMode::Read, .., move |result| {
        let _ = sender.send(result);
    });
    device
        .poll(PollType::wait_indefinitely())
        .expect("readback poll");
    receiver
        .recv()
        .expect("readback callback dropped")
        .expect("readback mapping failed");

    let bgra = matches!(
        format,
        TextureFormat::Bgra8Unorm | TextureFormat::Bgra8UnormSrgb
    );
    let mapped = readback
        .slice(..)
        .get_mapped_range()
        .expect("mapped readback range");
    let mut data = vec![0u8; (width * height * 4) as usize];
    for y in 0..height as usize {
        for x in 0..width as usize {
            let src = y * bytes_per_row as usize + x * 4;
            let dst = (y * width as usize + x) * 4;
            if bgra {
                data[dst] = mapped[src + 2];
                data[dst + 1] = mapped[src + 1];
                data[dst + 2] = mapped[src];
                data[dst + 3] = mapped[src + 3];
            } else {
                data[dst..dst + 4].copy_from_slice(&mapped[src..src + 4]);
            }
        }
    }
    drop(mapped);
    readback.unmap();
    Image {
        width,
        height,
        data,
    }
}

/// Largest absolute channel difference between two pixels.
fn max_delta(a: [u8; 4], b: [u8; 4]) -> i32 {
    (0..4)
        .map(|index| (i32::from(a[index]) - i32::from(b[index])).abs())
        .max()
        .unwrap_or(0)
}

/// A backdrop blur over a hard edge plus a translucent strip below the bars,
/// so both color mixing and alpha over a transparent background are compared
/// between the paths.
fn blur_scene() -> Scene {
    scene(vec![
        SceneItem::Quad(quad(0.0, 0.0, 8.0, 14.0, RED)),
        SceneItem::Quad(quad(8.0, 0.0, 8.0, 14.0, BLUE)),
        SceneItem::Quad(quad(0.0, 14.0, 16.0, 2.0, Rgba::new(0.0, 1.0, 0.0, 0.5))),
        SceneItem::Blur(Blur {
            rect: Rect::new(2.0, 2.0, 12.0, 12.0),
            radii: Corners::all(3.0),
            radius: 2.0,
            backdrop: true,
        }),
    ])
}

#[test]
fn intermediate_target_matches_the_direct_path() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let scene = blur_scene();

    // Direct path: OFFSCREEN_FORMAT target with COPY_SRC.
    let direct = render_via(&mut renderer, &scene, OFFSCREEN_FORMAT, true, &mut text);
    // Intermediate path via format mismatch: a BGRA target (like macOS
    // windows) forces the intermediate texture even with COPY_SRC.
    let bgra = render_via(
        &mut renderer,
        &scene,
        TextureFormat::Bgra8Unorm,
        true,
        &mut text,
    );
    // Intermediate path via missing COPY_SRC on an otherwise copyable format.
    let nocopy = render_via(&mut renderer, &scene, OFFSCREEN_FORMAT, false, &mut text);

    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let expected = pixel(&direct, x, y);
            for (label, image) in [("bgra", &bgra), ("nocopy", &nocopy)] {
                let actual = pixel(image, x, y);
                assert!(
                    max_delta(actual, expected) <= 1,
                    "{label} pixel ({x}, {y}): {actual:?} differs from direct {expected:?}"
                );
            }
        }
    }

    // The scene actually blurred: the edge inside the blur element mixes.
    let center = pixel(&direct, 8, 8);
    assert!(
        center[0] > 40 && center[2] > 40,
        "edge inside the blur element should mix, got {center:?}"
    );
    // The translucent strip over the transparent background kept its alpha
    // through the transfer (premultiplied over a cleared target).
    let strip = pixel(&direct, 4, 15);
    assert!(
        strip[1] > 100 && strip[1] < 156 && strip[3] > 100 && strip[3] < 156 && strip[0] < 30,
        "translucent strip should keep its alpha, got {strip:?}"
    );
}

#[test]
fn external_target_matches_capture_without_blur() {
    // Without blur the window path renders directly into the target, exactly
    // like the headless capture path.
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let scene = scene(vec![
        SceneItem::Quad(quad(0.0, 0.0, 8.0, 16.0, RED)),
        SceneItem::Quad(quad(8.0, 0.0, 8.0, 16.0, BLUE)),
    ]);

    let captured = expect_ok(renderer.capture(&scene, Size::new(16.0, 16.0), 1.0, &mut text));
    let direct = render_via(&mut renderer, &scene, OFFSCREEN_FORMAT, true, &mut text);
    let nocopy = render_via(&mut renderer, &scene, OFFSCREEN_FORMAT, false, &mut text);

    assert_eq!(captured.width, direct.width);
    assert_eq!(captured.height, direct.height);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let expected = pixel(&captured, x, y);
            assert_eq!(pixel(&direct, x, y), expected, "direct pixel ({x}, {y})");
            assert_eq!(pixel(&nocopy, x, y), expected, "nocopy pixel ({x}, {y})");
        }
    }
}

/// One own-layer (`backdrop: false`) 20x20 blur: the layer renders offscreen
/// and is blurred before it is composited; nothing copies from the target.
fn own_blur_scene() -> Scene {
    scene(vec![
        SceneItem::Quad(quad(0.0, 0.0, 20.0, 20.0, RED)),
        SceneItem::Blur(Blur {
            rect: Rect::new(0.0, 0.0, 20.0, 20.0),
            radii: Corners::ZERO,
            radius: 4.0,
            backdrop: false,
        }),
    ])
}

#[test]
fn own_layer_blur_on_a_bgra_target_needs_no_intermediate() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    let blurred_scene = own_blur_scene();
    // Direct path on a copyable target never plans a transfer.
    let direct = render_via_sized(
        &mut renderer,
        &blurred_scene,
        OFFSCREEN_FORMAT,
        true,
        40,
        40,
        &mut text,
    );
    let (direct_passes, direct_textures) = renderer.frame_diagnostics();
    // A Bgra8 target cannot be copied, but an own-layer blur never copies
    // from the target, so it must render directly as well: same passes, same
    // pooled textures, and no window-sized exact intermediate (40 is no
    // multiple of the 64 pixel pool alignment).
    let bgra = render_via_sized(
        &mut renderer,
        &blurred_scene,
        TextureFormat::Bgra8Unorm,
        true,
        40,
        40,
        &mut text,
    );
    let (bgra_passes, bgra_textures) = renderer.frame_diagnostics();
    assert_eq!(bgra_passes, direct_passes, "render pass count");
    assert_eq!(bgra_textures, direct_textures, "pooled texture count");
    let sizes = renderer.offscreen_texture_sizes();
    assert!(
        sizes.iter().all(|&(w, h)| w != 40 || h != 40),
        "window-sized intermediate was pooled: {sizes:?}"
    );
    for y in 0..40 {
        for x in 0..40 {
            let expected = pixel(&direct, x, y);
            let actual = pixel(&bgra, x, y);
            assert!(
                max_delta(actual, expected) <= 1,
                "bgra pixel ({x}, {y}): {actual:?} differs from direct {expected:?}"
            );
        }
    }
    // The scene actually blurred: a sharp render keeps full alpha at the quad
    // edge, the blurred one fades it out.
    let sharp_scene = scene(vec![SceneItem::Quad(quad(0.0, 0.0, 20.0, 20.0, RED))]);
    let sharp = render_via_sized(
        &mut renderer,
        &sharp_scene,
        OFFSCREEN_FORMAT,
        true,
        40,
        40,
        &mut text,
    );
    assert_eq!(pixel(&sharp, 19, 10), [255, 0, 0, 255]);
    let blurred_edge = pixel(&direct, 19, 10);
    assert!(
        blurred_edge[3] < 200,
        "own-layer blur should fade the quad edge, got {blurred_edge:?}"
    );
}

#[test]
fn resize_steps_do_not_accumulate_window_sized_intermediates() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    // A backdrop blur on a Bgra8 target forces a window-sized exact
    // intermediate every frame; each step uses a new target size.
    let scene = blur_scene();
    for step in 0..40u32 {
        render_no_readback(
            &mut renderer,
            &scene,
            TextureFormat::Bgra8Unorm,
            true,
            800 - step * 8,
            600 - step * 8,
            &mut text,
        );
    }
    let sizes = renderer.offscreen_texture_sizes();
    let bytes: usize = sizes
        .iter()
        .map(|&(w, h)| w as usize * h as usize * 4)
        .sum();
    // At most a few frames of window-sized intermediates may be live. Without
    // the pool byte budget and the stale exact-size drop, the 30 frame
    // retention keeps about 29 MiB here.
    assert!(
        bytes <= 4 * 800 * 600 * 4,
        "pool holds {bytes} bytes after 40 resize steps: {sizes:?}"
    );
}

#[test]
fn pool_byte_budget_evicts_least_recently_used_textures() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new();
    // Growing blur regions on a copyable target allocate new aligned chain
    // textures every frame (each region rounds to a new 64 pixel size), so
    // the pool grows far past any reasonable budget without eviction.
    for step in 0..20u32 {
        let side = 300.0 + 64.0 * step as f32;
        let scene = scene(vec![
            SceneItem::Quad(quad(0.0, 0.0, 1600.0, 1600.0, WHITE)),
            SceneItem::Blur(Blur {
                rect: Rect::new(0.0, 0.0, side, side),
                radii: Corners::ZERO,
                radius: 4.0,
                backdrop: true,
            }),
        ]);
        render_no_readback(
            &mut renderer,
            &scene,
            OFFSCREEN_FORMAT,
            true,
            1600,
            1600,
            &mut text,
        );
    }
    let sizes = renderer.offscreen_texture_sizes();
    let bytes: usize = sizes
        .iter()
        .map(|&(w, h)| w as usize * h as usize * 4)
        .sum();
    // With the 32 MiB budget the least recently used textures are evicted and
    // only the current frame plus one frame of flagged textures stay live;
    // without a budget all 20 frames stay pooled (about 100 MiB here).
    assert!(
        bytes <= 64 << 20,
        "pool holds {bytes} bytes after 20 growing blur frames: {sizes:?}"
    );
}
