//! Benchmark of streaming image uploads through the window render path.
//!
//! Draws a hand-built [`Scene`] with one full-size image through
//! [`WgpuRenderer::render_window_to_texture`], so partial redraws are active
//! and the image upload in `ensure_image` is on the timed path. The
//! scenarios are:
//!
//! - `opaque`: a new image the creator promises is opaque,
//! - `prepared`: like `opaque`, but another thread calls
//!   [`ImageUploader::prepare`] first, outside the timed section,
//! - `alpha`: a new image with a translucent alpha channel,
//! - `same`: the same image every frame (control, no upload after warmup).
//!
//! Pixel buffers and scenes are built outside the timed section, and the GPU
//! is drained after every frame outside it too, so the numbers cover the CPU
//! cost of planning, uploading, and submitting one frame.
//!
//! Run with `cargo run --release -p perf --bin image_stream -- [frames]
//! [width] [height]`. One JSON line per scenario goes to stdout.

use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rui::backend::{ParleyTextSystem, WgpuRenderer};
use rui::core::traits::WindowId;
use rui::geom::{Corners, Rect, Size};
use rui::render::{ExternalTarget, ImageUploader, wgpu};
use rui::scene::{Image, ImagePrimitive, ImageSource, Layer, LayerId, Scene, SceneItem};
use rui::style::ObjectFit;

const WINDOW: WindowId = WindowId(1);
const SCALE: f32 = 1.0;
const WARMUP_FRAMES: usize = 4;

/// How the image source changes from frame to frame.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    /// A new image every frame, created as opaque.
    Opaque,
    /// Like `Opaque`, with the upload prepared on another thread.
    Prepared,
    /// A new image with alpha every frame.
    Alpha,
    /// The same image every frame.
    Same,
}

impl Scenario {
    fn name(self) -> &'static str {
        match self {
            Self::Opaque => "opaque",
            Self::Prepared => "prepared",
            Self::Alpha => "alpha",
            Self::Same => "same",
        }
    }
}

/// Fills a pixel buffer with a gradient that changes every frame.
///
/// When `alpha` is set, every pixel is half transparent so the premultiply
/// pass has real work to do.
fn make_pixels(width: u32, height: u32, frame: u64, alpha: bool) -> Vec<u8> {
    let mut data = vec![0u8; (width as usize) * (height as usize) * 4];
    let shift = (frame % 256) as u8;
    for (index, pixel) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = (index % width as usize) as u8;
        let y = (index / width as usize) as u8;
        pixel[0] = x.wrapping_add(shift);
        pixel[1] = y.wrapping_add(shift);
        pixel[2] = x.wrapping_add(y).wrapping_add(shift);
        pixel[3] = if alpha { 128 } else { 255 };
    }
    data
}

/// Creates the image for one frame. `opaque` marks the promise that every
/// pixel has alpha 255; the baseline build ignores it and always uses
/// [`Image::new`].
fn make_image(width: u32, height: u32, frame: u64, scenario: Scenario) -> Arc<Image> {
    let alpha = scenario == Scenario::Alpha;
    let data = make_pixels(width, height, frame, alpha);
    let opaque = matches!(scenario, Scenario::Opaque | Scenario::Prepared);
    Arc::new(new_image(width, height, data, opaque))
}

/// Creates an image, honoring the opaque promise when the API provides it.
fn new_image(width: u32, height: u32, data: Vec<u8>, opaque: bool) -> Image {
    if opaque {
        Image::new_opaque(width, height, data)
    } else {
        Image::new(width, height, data)
    }
}

/// Builds a scene drawing `image` over the whole target.
fn build_scene(image: &Arc<Image>, width: f32, height: f32) -> Scene {
    let mut layer = Layer::new(LayerId::ROOT);
    layer.items.push(SceneItem::Image(ImagePrimitive {
        rect: Rect::new(0.0, 0.0, width, height),
        radii: Corners::ZERO,
        source: ImageSource::Rgba(Arc::clone(image)),
        fit: ObjectFit::Fill,
        tint: None,
    }));
    let mut scene = Scene::new();
    scene.push_layer(layer);
    scene
}

/// The renderer with its offscreen target.
struct Bench {
    renderer: WgpuRenderer,
    text: ParleyTextSystem,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: Size,
}

impl Bench {
    fn new(width: u32, height: u32) -> Result<Self, String> {
        let renderer = WgpuRenderer::try_new().map_err(|error| error.to_string())?;
        let texture = renderer.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("image stream bench target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let text = ParleyTextSystem::without_system_fonts();
        Ok(Self {
            renderer,
            text,
            texture,
            view,
            size: Size::new(width as f32, height as f32),
        })
    }

    /// Renders one frame and returns the CPU time of the render call.
    ///
    /// The GPU drain happens after the timed section.
    fn step(&mut self, scene: &Scene) -> Result<Duration, String> {
        let target = ExternalTarget {
            texture: &self.texture,
            view: &self.view,
            format: wgpu::TextureFormat::Bgra8Unorm,
            copy_src: false,
        };
        let start = Instant::now();
        self.renderer
            .render_window_to_texture(WINDOW, scene, &target, self.size, SCALE, &mut self.text)
            .map_err(|error| error.to_string())?;
        let elapsed = start.elapsed();
        self.renderer
            .device()
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        Ok(elapsed)
    }
}

fn mean_us(samples: &[Duration]) -> f64 {
    let sum: Duration = samples.iter().sum();
    sum.as_secs_f64() * 1e6 / samples.len().max(1) as f64
}

fn percentile_us(samples: &[Duration], p: f64) -> f64 {
    let mut values: Vec<Duration> = samples.to_vec();
    values.sort_unstable();
    let rank = (p * values.len() as f64).ceil() as usize;
    values
        .get(rank.clamp(1, values.len().max(1)) - 1)
        .map_or(0.0, |value| value.as_secs_f64() * 1e6)
}

/// Prepares the upload on another thread, like a decoder thread would.
fn prepare(uploader: ImageUploader, image: &Arc<Image>) -> Result<(), String> {
    let image = Arc::clone(image);
    match std::thread::spawn(move || uploader.prepare(&image)).join() {
        Ok(true) => Ok(()),
        Ok(false) => Err("the image was not prepared".to_owned()),
        Err(_) => Err("the prepare thread panicked".to_owned()),
    }
}

/// Runs one scenario and prints one JSON line with the frame times.
fn run(scenario: Scenario, frames: usize, width: u32, height: u32) -> Result<(), String> {
    let mut bench = Bench::new(width, height)?;
    let total = WARMUP_FRAMES + frames;
    let mut samples = Vec::with_capacity(frames);
    let mut retained: Option<Arc<Image>> = None;
    for index in 0..total {
        // Pixel buffer, image, and scene are built outside the timed section.
        let image = match scenario {
            Scenario::Same => retained
                .get_or_insert_with(|| make_image(width, height, 0, scenario))
                .clone(),
            _ => make_image(width, height, index as u64, scenario),
        };
        if scenario == Scenario::Prepared {
            prepare(bench.renderer.image_uploader(), &image)?;
        }
        let scene = build_scene(&image, width as f32, height as f32);
        let elapsed = bench.step(&scene)?;
        if index >= WARMUP_FRAMES {
            samples.push(elapsed);
        }
    }
    println!(
        "{{\"scenario\":\"{}\",\"frames\":{},\"width\":{},\"height\":{},\
         \"mean_us\":{:.0},\"p50_us\":{:.0},\"p95_us\":{:.0}}}",
        scenario.name(),
        samples.len(),
        width,
        height,
        mean_us(&samples),
        percentile_us(&samples, 0.50),
        percentile_us(&samples, 0.95),
    );
    Ok(())
}

fn main() -> ExitCode {
    let frames = std::env::args()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(60_usize);
    let width = std::env::args()
        .nth(2)
        .and_then(|value| value.parse().ok())
        .unwrap_or(3200_u32);
    let height = std::env::args()
        .nth(3)
        .and_then(|value| value.parse().ok())
        .unwrap_or(2000_u32);
    for scenario in [
        Scenario::Opaque,
        Scenario::Prepared,
        Scenario::Alpha,
        Scenario::Same,
    ] {
        if let Err(error) = run(scenario, frames, width, height) {
            eprintln!("{} failed: {error}", scenario.name());
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
