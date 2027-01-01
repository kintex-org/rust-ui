//! Compares partial frames of random scenes with full redraws.
//!
//! The scenes come from a fixed seed. Every step changes a few items the way
//! an application does: colors, positions, transforms, new and removed items.

mod common;

use std::sync::Arc;

use common::{DummyText, border, expect_ok, horizontal_gradient, quad, renderer, rounded_quad};
use rui_core::geom::{Affine, Corners, Insets, Point, Rect, Size};
use rui_core::scene::{
    Blur, Clip, GlyphRun, Image, ImagePrimitive, ImageSource, Layer, LayerId, LineCap, LineJoin,
    PathCommand, PathPrimitive, PositionedGlyph, Scene, SceneItem, Shadow, Stroke,
};
use rui_core::scene::{Surface, SurfaceId};
use rui_core::traits::{FontId, GlyphBitmap, GlyphFormat, WindowId};
use rui_render::wgpu::{
    BufferDescriptor, BufferUsages, CommandEncoderDescriptor, Extent3d, MapMode, PollType,
    TexelCopyBufferInfo, TexelCopyBufferLayout, TextureDescriptor, TextureDimension, TextureFormat,
    TextureUsages, TextureViewDescriptor,
};
use rui_render::{ExternalTarget, WgpuRenderer};
use rui_style::Rgba;

const SIZE: f32 = 160.0;

/// Small generator (xorshift), so that runs repeat exactly.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: u64) -> u64 {
        (self.next() >> 16) % limit
    }

    fn range(&mut self, from: f32, to: f32) -> f32 {
        from + (to - from) * (self.below(1000) as f32 / 1000.0)
    }

    fn color(&mut self) -> Rgba {
        let alpha = if self.below(2) == 0 { 1.0 } else { 0.5 };
        let mut channel = || self.range(0.0, 1.0);
        Rgba::new(channel(), channel(), channel(), alpha)
    }

    fn place(&mut self) -> (f32, f32, f32, f32) {
        (
            self.range(-10.0, SIZE - 20.0),
            self.range(-10.0, SIZE - 20.0),
            self.range(4.0, 40.0),
            self.range(4.0, 40.0),
        )
    }

    fn item(&mut self, depth: u32, image: &Arc<Image>) -> SceneItem {
        let (x, y, w, h) = self.place();
        let color = self.color();
        let radii = Corners::all(self.range(0.0, 8.0));
        match self.below(if depth == 0 { 8 } else { 14 }) {
            0 => SceneItem::Quad(quad(x, y, w, h, color)),
            1 => {
                let mut quad = rounded_quad(x, y, w, h, radii, color);
                quad.border = Some(border(Insets::all(1.5), Rgba::BLACK));
                SceneItem::Quad(quad)
            }
            2 => SceneItem::Quad(horizontal_gradient(x, y, w, h, color, Rgba::BLACK)),
            3 | 4 => SceneItem::Shadow(Shadow {
                rect: Rect::new(x, y, w, h),
                radii,
                offset: Point::new(self.range(-4.0, 4.0), self.range(-4.0, 8.0)),
                blur: self.range(0.0, 16.0),
                spread: self.range(-2.0, 4.0),
                color,
                inset: self.below(4) == 0,
            }),
            5 => SceneItem::GlyphRun(GlyphRun {
                font: FontId(0),
                font_size: 12.0,
                color,
                glyphs: (0..4)
                    .map(|index| PositionedGlyph {
                        glyph_id: 1,
                        x: x + index as f32 * 8.0,
                        y,
                        advance: 8.0,
                        cluster: index,
                    })
                    .collect(),
            }),
            6 => SceneItem::Path(PathPrimitive {
                commands: vec![
                    PathCommand::MoveTo(Point::new(x, y)),
                    PathCommand::LineTo(Point::new(x + w, y + h)),
                    PathCommand::LineTo(Point::new(x, y + h)),
                ],
                fill: None,
                stroke: Some(Stroke {
                    width: 2.0,
                    color,
                    line_cap: LineCap::Butt,
                    line_join: LineJoin::Miter,
                }),
            }),
            7 => SceneItem::Image(ImagePrimitive {
                rect: Rect::new(x, y, w, h),
                radii,
                source: ImageSource::Rgba(Arc::clone(image)),
                fit: rui_style::ObjectFit::Fill,
                tint: None,
            }),
            _ => SceneItem::Layer(self.layer(depth - 1, image)),
        }
    }

    fn layer(&mut self, depth: u32, image: &Arc<Image>) -> Layer {
        let mut layer = Layer::new(LayerId(self.next()));
        let (x, y, w, h) = self.place();
        match self.below(6) {
            0 => layer.opacity = 0.5,
            1 => {
                layer.transform = Affine::translate(-SIZE / 2.0, -SIZE / 2.0)
                    .then(Affine::rotate(self.range(0.0, 6.0)))
                    .then(Affine::translate(SIZE / 2.0, SIZE / 2.0));
            }
            2 => {
                layer.transform = Affine::translate(self.range(-9.0, 9.0), self.range(-9.0, 9.0));
            }
            3 => layer.clips.push(Clip {
                rect: Rect::new(x, y, w * 2.0, h * 2.0),
                radii: Corners::all(self.range(0.0, 12.0)),
            }),
            effect => layer.items.push(SceneItem::Blur(Blur {
                rect: Rect::new(x, y, w, h),
                radii: Corners::all(4.0),
                radius: self.range(1.0, 5.0),
                backdrop: effect == 4,
            })),
        }
        for _ in 0..1 + self.below(4) {
            layer.items.push(self.item(depth, image));
        }
        layer
    }

    /// Changes one item somewhere below `layer`.
    fn mutate(&mut self, layer: &mut Layer, depth: u32, image: &Arc<Image>) {
        let index = self.below(layer.items.len().max(1) as u64) as usize;
        match self.below(8) {
            0 => layer.items.insert(index, self.item(depth, image)),
            1 if layer.items.len() > 1 => {
                layer.items.remove(index);
            }
            2 if layer.id != LayerId::ROOT => {
                let step = Affine::translate(self.range(-3.0, 3.0), 1.5);
                layer.transform = layer.transform.then(step);
            }
            3 if layer.id != LayerId::ROOT => layer.opacity = self.range(0.0, 1.0),
            _ => match layer.items.get_mut(index) {
                Some(SceneItem::Layer(child)) => self.mutate(child, depth.max(1) - 1, image),
                Some(SceneItem::Quad(quad)) => quad.rect.origin.x += self.range(-3.0, 3.0),
                Some(item) => *item = self.item(0, image),
                None => {}
            },
        }
    }
}

fn draw(
    renderer: &mut WgpuRenderer,
    window: WindowId,
    scene: &Scene,
    scale: f32,
    copy_src: bool,
    text: &mut DummyText,
) -> Vec<u8> {
    let pixels = (SIZE * scale).round() as u32;
    let extent = Extent3d {
        width: pixels,
        height: pixels,
        depth_or_array_layers: 1,
    };
    let device = renderer.device().clone();
    let format = TextureFormat::Rgba8Unorm;
    let texture = device.create_texture(&TextureDescriptor {
        label: None,
        size: extent,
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
    let size = Size::new(SIZE, SIZE);
    expect_ok(renderer.render_window_to_texture(window, scene, &target, size, scale, text));
    let stride = (pixels * 4).next_multiple_of(256);
    let buffer = device.create_buffer(&BufferDescriptor {
        label: None,
        size: u64::from(stride) * u64::from(pixels),
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        TexelCopyBufferInfo {
            buffer: &buffer,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        extent,
    );
    renderer.queue().submit([encoder.finish()]);
    buffer.slice(..).map_async(MapMode::Read, |result| {
        result.expect("map readback");
    });
    device
        .poll(PollType::wait_indefinitely())
        .expect("poll readback");
    let mapped = buffer.slice(..).get_mapped_range().expect("mapped range");
    mapped
        .chunks(stride as usize)
        .flat_map(|row| row[..pixels as usize * 4].iter().copied())
        .collect()
}

#[test]
fn random_changes_match_full_redraws() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = DummyText::new().with_glyph(
        1,
        GlyphBitmap {
            width: 7,
            height: 9,
            left: 0,
            top: -9,
            data: (0..63).map(|value| value * 4).collect(),
            advance: 8.0,
            format: GlyphFormat::Grayscale,
        },
    );
    let image = Arc::new(Image::new(
        4,
        4,
        (0..64).map(|value| (value * 3) | 1).collect(),
    ));
    let seeds = std::env::var("RUI_PARTIAL_SEEDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(24_u64);
    let (mut frames, mut partial_frames) = (0, 0);
    for seed in 1..=seeds {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let scale = [1.0, 1.25, 1.5, 2.0][(seed % 4) as usize];
        let copy_src = seed % 3 != 0;
        let mut root = Layer::new(LayerId::ROOT);
        if seed % 5 != 0 {
            root.items
                .push(SceneItem::Quad(quad(0.0, 0.0, SIZE, SIZE, Rgba::WHITE)));
        }
        for _ in 0..14 {
            root.items.push(random.item(3, &image));
        }
        for step in 0..14 {
            if step > 3 {
                random.mutate(&mut root, 3, &image);
            }
            let mut scene = Scene::new();
            scene.push_layer(root.clone());
            let window = WindowId(seed);
            let partial = draw(&mut renderer, window, &scene, scale, copy_src, &mut text);
            let share = renderer.redrawn_share();
            let fresh = WindowId(1000 + frames);
            let full = draw(&mut renderer, fresh, &scene, scale, copy_src, &mut text);
            rui_core::traits::Renderer::window_closed(&mut renderer, fresh);
            frames += 1;
            partial_frames += u64::from(share < 1.0);
            let differs = full
                .chunks(4)
                .zip(partial.chunks(4))
                .position(|(full, partial)| full != partial);
            if let Some(index) = differs {
                let width = (SIZE * scale).round() as usize;
                panic!(
                    "seed {seed}, step {step}, scale {scale}, share {share}: pixel ({}, {}) is {:?} instead of {:?}",
                    index % width,
                    index / width,
                    &partial[index * 4..][..4],
                    &full[index * 4..][..4],
                );
            }
        }
        rui_core::traits::Renderer::window_closed(&mut renderer, WindowId(seed));
    }
    assert!(
        partial_frames * 5 > frames,
        "only {partial_frames} of {frames} frames were partial"
    );
}

/// Static text of four glyphs at `x`, `y`.
fn text_run(x: f32, y: f32) -> SceneItem {
    SceneItem::GlyphRun(GlyphRun {
        font: FontId(0),
        font_size: 12.0,
        color: Rgba::BLACK,
        glyphs: (0..4)
            .map(|index| PositionedGlyph {
                glyph_id: 1,
                x: x + index as f32 * 8.0,
                y,
                advance: 8.0,
                cluster: index,
            })
            .collect(),
    })
}

fn text_with_glyph() -> DummyText {
    DummyText::new().with_glyph(
        1,
        GlyphBitmap {
            width: 7,
            height: 9,
            left: 0,
            top: -9,
            data: (0..63).map(|value| value * 4).collect(),
            advance: 8.0,
            format: GlyphFormat::Grayscale,
        },
    )
}

/// Compares one partial frame with a full redraw of a fresh window.
fn expect_same_as_full(
    renderer: &mut WgpuRenderer,
    window: WindowId,
    scene: &Scene,
    text: &mut DummyText,
    label: &str,
) -> f32 {
    let partial = draw(renderer, window, scene, 1.0, false, text);
    let share = renderer.redrawn_share();
    let fresh = WindowId(5000 + window.0);
    let full = draw(renderer, fresh, scene, 1.0, false, text);
    rui_core::traits::Renderer::window_closed(renderer, fresh);
    let differs = full
        .chunks(4)
        .zip(partial.chunks(4))
        .position(|(full, partial)| full != partial);
    if let Some(index) = differs {
        let width = SIZE as usize;
        panic!(
            "{label}: pixel ({}, {}) is {:?} instead of {:?} (redrawn share {share})",
            index % width,
            index / width,
            &partial[index * 4..][..4],
            &full[index * 4..][..4],
        );
    }
    share
}

#[test]
fn long_partial_sequences_match_full_redraws() {
    // More frames than the forced full plan interval: static glyphs and
    // images outside the damage must survive every partial frame.
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = text_with_glyph();
    let image = Arc::new(Image::new(
        4,
        4,
        (0..64).map(|value| (value * 3) | 1).collect(),
    ));
    let window = WindowId(77);
    let mut root = Layer::new(LayerId::ROOT);
    root.items
        .push(SceneItem::Quad(quad(0.0, 0.0, SIZE, SIZE, Rgba::WHITE)));
    for index in 0..6 {
        root.items.push(text_run(8.0 + index as f32 * 24.0, 20.0));
        root.items.push(text_run(8.0 + index as f32 * 24.0, 140.0));
    }
    root.items.push(SceneItem::Image(ImagePrimitive {
        rect: Rect::new(120.0, 60.0, 16.0, 16.0),
        radii: Corners::ZERO,
        source: ImageSource::Rgba(image),
        fit: rui_style::ObjectFit::Fill,
        tint: None,
    }));
    root.items
        .push(SceneItem::Quad(quad(0.0, 60.0, 10.0, 10.0, Rgba::BLACK)));
    let moving = root.items.len() - 1;
    let mut partial_frames = 0;
    for step in 0..140 {
        let x = (step % 100) as f32;
        if let Some(SceneItem::Quad(quad)) = root.items.get_mut(moving) {
            quad.rect.origin.x = x;
        }
        let mut scene = Scene::new();
        scene.push_layer(root.clone());
        let share = expect_same_as_full(
            &mut renderer,
            window,
            &scene,
            &mut text,
            &format!("step {step}"),
        );
        partial_frames += u64::from(share < 1.0);
    }
    assert!(partial_frames > 100, "only {partial_frames} partial frames");
    rui_core::traits::Renderer::window_closed(&mut renderer, window);
}

#[test]
fn manual_surfaces_damage_their_bounds() {
    // Application textures cannot be compared by the renderer, so they
    // damage their own bounds every frame. The rest of the window still
    // redraws partially, and the result matches a full redraw.
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut text = text_with_glyph();
    let device = renderer.device().clone();
    let texture = device.create_texture(&TextureDescriptor {
        label: None,
        size: Extent3d {
            width: 8,
            height: 8,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let id = SurfaceId(4242);
    expect_ok(renderer.register_surface(id, Arc::new(texture)));
    let window = WindowId(78);
    let mut root = Layer::new(LayerId::ROOT);
    root.items
        .push(SceneItem::Quad(quad(0.0, 0.0, SIZE, SIZE, Rgba::WHITE)));
    root.items.push(SceneItem::Surface(Surface {
        id,
        rect: Rect::new(100.0, 100.0, 8.0, 8.0),
        radii: Corners::ZERO,
        opacity: 1.0,
    }));
    root.items
        .push(SceneItem::Quad(quad(0.0, 40.0, 10.0, 10.0, Rgba::BLACK)));
    let moving = root.items.len() - 1;
    let mut scene = Scene::new();
    scene.push_layer(root.clone());
    // Three warmup frames bring the window to partial redraws.
    for _ in 0..3 {
        let _ = draw(&mut renderer, window, &scene, 1.0, false, &mut text);
    }
    for step in 0..6 {
        if let Some(SceneItem::Quad(quad)) = root.items.get_mut(moving) {
            quad.rect.origin.x = step as f32;
        }
        let mut scene = Scene::new();
        scene.push_layer(root.clone());
        let share = expect_same_as_full(
            &mut renderer,
            window,
            &scene,
            &mut text,
            &format!("step {step}"),
        );
        assert!(
            share < 1.0,
            "step {step}: only the damage should be redrawn, got share {share}"
        );
    }
    assert!(renderer.remove_surface(id));
    rui_core::traits::Renderer::window_closed(&mut renderer, window);
}

#[test]
fn new_glyphs_in_partial_frames_match_a_fresh_renderer() {
    // The reference comes from a second renderer: a full redraw by the same
    // one would rasterize a glyph the partial frame missed.
    let (Some(mut renderer), Some(mut reference)) = (renderer(), renderer()) else {
        return;
    };
    let mut text = DummyText::new();
    for id in 1..=60_u32 {
        text = text.with_glyph(
            id,
            GlyphBitmap {
                width: 7,
                height: 9,
                left: 0,
                top: -9,
                data: (0..63_u8)
                    .map(|value| value.wrapping_mul(id as u8) | 64)
                    .collect(),
                advance: 8.0,
                format: GlyphFormat::Grayscale,
            },
        );
    }
    let run = |glyph_id: u32| {
        SceneItem::GlyphRun(GlyphRun {
            font: FontId(0),
            font_size: 12.0,
            color: Rgba::BLACK,
            glyphs: vec![PositionedGlyph {
                glyph_id,
                x: 4.3,
                y: 14.0,
                advance: 8.0,
                cluster: 0,
            }]
            .into(),
        })
    };
    // Every way a layer can be drawn: in place, faded, scaled, blurred, and
    // through more rounded clips than one pass supports.
    let wrap = |kind: u32, glyph_id: u32| {
        let mut inner = Layer::new(LayerId(100 + u64::from(kind)));
        inner.items.push(run(glyph_id));
        let mut outer = Layer::new(LayerId(200 + u64::from(kind)));
        outer.transform = Affine::translate(20.4 + kind as f32 * 24.0, 30.6);
        match kind {
            1 => inner.opacity = 0.5,
            2 => inner.transform = Affine::scale(1.5, 1.5),
            3 => inner.items.push(SceneItem::Blur(Blur {
                rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                radii: Corners::ZERO,
                radius: 1.0,
                backdrop: false,
            })),
            4 => {
                inner.clips = vec![
                    Clip {
                        rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                        radii: Corners::all(3.0),
                    };
                    12
                ];
            }
            _ => {}
        }
        outer.items.push(SceneItem::Layer(inner));
        SceneItem::Layer(outer)
    };
    // The scaled kind switches the whole scene to the full preparation, so it
    // gets a scene of its own.
    for kinds in [&[0, 1, 3, 4][..], &[2][..]] {
        let window = WindowId(900 + kinds.len() as u64);
        let mut partial_frames = 0;
        for step in 0..14_u32 {
            let mut root = Layer::new(LayerId::ROOT);
            root.items
                .push(SceneItem::Quad(quad(0.0, 0.0, SIZE, SIZE, Rgba::WHITE)));
            for (slot, kind) in (0_u32..).zip(kinds) {
                // One slot changes per step, to a glyph no frame drew before.
                let count = kinds.len() as u32;
                let changes = (step + count - slot) / count;
                root.items
                    .push(wrap(*kind, 1 + slot + changes * count + step / 14));
            }
            let mut scene = Scene::new();
            scene.push_layer(root);
            let partial = draw(&mut renderer, window, &scene, 1.0, false, &mut text);
            partial_frames += u32::from(renderer.redrawn_share() < 1.0);
            let fresh = WindowId(9000 + u64::from(step));
            let full = draw(&mut reference, fresh, &scene, 1.0, false, &mut text);
            rui_core::traits::Renderer::window_closed(&mut reference, fresh);
            assert!(full == partial, "kinds {kinds:?}, step {step} differs");
        }
        assert!(partial_frames > 8, "only {partial_frames} partial frames");
        rui_core::traits::Renderer::window_closed(&mut renderer, window);
    }
}
