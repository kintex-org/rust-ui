//! Windowless benchmark of a small animation inside a large app.
//!
//! The window modes of `perf` are bound to the display clock, so any frame
//! cheaper than one refresh interval looks the same. This binary drives
//! [`perf::busy_app_view`] through the real layout, text and wgpu backends
//! into an offscreen texture the way a window is drawn
//! ([`WgpuRenderer::render_window_to_texture`], so partial redraws are active)
//! and reports the CPU time of each frame split into four parts:
//!
//! - `event`: the signal write or input that triggers the frame,
//! - `tree`: `UiTree::frame` (style, layout, paint, accessibility),
//! - `hidden`: `UiTree::needs_hidden_frame`, the full-tree work check,
//! - `render`: scene planning, uploads, encoding and submission.
//!
//! Run with `cargo run --release -p perf --bin spinner_frame -- [frames]
//! [scenario-prefix]`. One JSON line per scenario goes to stdout, including
//! the node count of each root. The GPU is drained after every frame outside
//! the timed sections, so neither queue backpressure nor GPU time is part of
//! the numbers.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use perf::{BUSY_CARDS, BUSY_MENUS, BusyOptions, busy_app_view};
use rui::backend::{ParleyTextSystem, TaffyLayoutEngine, WgpuRenderer};
use rui::core::traits::WindowId;
use rui::geom::Size;
use rui::pipeline::FrameServices;
use rui::render::{ExternalTarget, wgpu};
use rui::tree::UiTree;

const SIZE: Size = Size::new(1200.0, 800.0);
const SCALE: f32 = 2.0;
const FRAME: Duration = Duration::from_micros(8_333);
const WINDOW: WindowId = WindowId(1);

/// Time spent in the parts of one frame.
#[derive(Clone, Copy)]
struct Sample {
    event: Duration,
    tree: Duration,
    hidden: Duration,
    render: Duration,
    /// Share of the window the renderer redrew, as reported by the renderer.
    redrawn_share: f32,
}

impl Sample {
    fn total(self) -> Duration {
        self.event + self.tree + self.hidden + self.render
    }
}

/// The app tree with its backends, rendering into an offscreen texture.
struct Bench {
    tree: UiTree,
    layout: TaffyLayoutEngine,
    text: ParleyTextSystem,
    renderer: WgpuRenderer,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    now: Instant,
    /// Requests a repaint of the benchmark surface before every frame.
    repaint_surface: bool,
}

impl Bench {
    fn new(options: BusyOptions, repaint_surface: bool) -> Result<Self, String> {
        let renderer = WgpuRenderer::try_new().map_err(|error| error.to_string())?;
        let texture = renderer.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("spinner frame bench target"),
            size: wgpu::Extent3d {
                width: (SIZE.width * SCALE) as u32,
                height: (SIZE.height * SCALE) as u32,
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
        let mut tree = UiTree::new();
        tree.set_editor_factory(text.editor_factory());
        tree.mount_view(busy_app_view(options));
        let mut bench = Self {
            tree,
            layout: TaffyLayoutEngine::new(),
            text,
            renderer,
            texture,
            view,
            now: Instant::now(),
            repaint_surface,
        };
        // The ring turns forever, so the tree never becomes idle; warm up a
        // fixed number of frames instead of waiting for `needs_frame` to
        // clear. This gets past mounting and lets the retained picture settle
        // into the partial-redraw path.
        for _ in 0..40 {
            bench.step()?;
        }
        Ok(bench)
    }

    /// Renders one frame, timing the parts separately.
    fn step(&mut self) -> Result<Sample, String> {
        self.now += FRAME;
        if self.repaint_surface {
            rui::render::surface_paint::request_surface_repaint(perf::BUSY_SURFACE_ID);
        }
        let start = Instant::now();
        let output = {
            let mut services = FrameServices::new(&mut self.layout, &mut self.text);
            self.tree.frame(&mut services, SIZE, SCALE, self.now)
        };
        let tree = start.elapsed();

        let start = Instant::now();
        let _ = self.tree.needs_hidden_frame();
        let hidden = start.elapsed();

        let start = Instant::now();
        let target = ExternalTarget {
            texture: &self.texture,
            view: &self.view,
            format: wgpu::TextureFormat::Bgra8Unorm,
            copy_src: false,
        };
        self.renderer
            .render_window_to_texture(WINDOW, &output.scene, &target, SIZE, SCALE, &mut self.text)
            .map_err(|error| error.to_string())?;
        let render = start.elapsed();
        let redrawn_share = self.renderer.redrawn_share();
        self.renderer
            .device()
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        Ok(Sample {
            event: Duration::ZERO,
            tree,
            hidden,
            render,
            redrawn_share,
        })
    }
}

/// Counts the nodes of the tree, split into main and overlay root.
fn count_nodes(tree: &UiTree) -> (usize, usize, usize) {
    let overlay = tree.overlay_root();
    let mut total = 0;
    let mut overlay_nodes = 0;
    for node in tree.nodes() {
        total += 1;
        let mut root = node.id();
        let mut current = Some(root);
        while let Some(id) = current {
            root = id;
            current = tree.node(id).and_then(|node| node.parent());
        }
        if Some(root) == overlay {
            overlay_nodes += 1;
        }
    }
    (total, total - overlay_nodes, overlay_nodes)
}

fn mean_us(samples: &[Sample], part: impl Fn(&Sample) -> Duration) -> f64 {
    let sum: Duration = samples.iter().map(part).sum();
    sum.as_secs_f64() * 1e6 / samples.len().max(1) as f64
}

/// Nearest-rank percentile of one part of the frame time in microseconds.
fn percentile_us(samples: &[Sample], p: f64, part: impl Fn(&Sample) -> Duration) -> f64 {
    let mut values: Vec<Duration> = samples.iter().map(part).collect();
    values.sort_unstable();
    let rank = (p * values.len() as f64).ceil() as usize;
    values
        .get(rank.clamp(1, values.len().max(1)) - 1)
        .map_or(0.0, |value| value.as_secs_f64() * 1e6)
}

fn report(name: &str, nodes: (usize, usize, usize), samples: &[Sample]) {
    println!(
        "{{\"scenario\":\"{name}\",\"frames\":{},\"nodes\":{},\"main_nodes\":{},\"overlay_nodes\":{},\
         \"tree_us\":{:.0},\"tree_p50_us\":{:.0},\"tree_p95_us\":{:.0},\
         \"hidden_us\":{:.0},\
         \"render_us\":{:.0},\"render_p50_us\":{:.0},\"render_p95_us\":{:.0},\
         \"total_us\":{:.0},\"p50_us\":{:.0},\"p95_us\":{:.0},\"max_us\":{:.0}}}",
        samples.len(),
        nodes.0,
        nodes.1,
        nodes.2,
        mean_us(samples, |sample| sample.tree),
        percentile_us(samples, 0.50, |sample| sample.tree),
        percentile_us(samples, 0.95, |sample| sample.tree),
        mean_us(samples, |sample| sample.hidden),
        mean_us(samples, |sample| sample.render),
        percentile_us(samples, 0.50, |sample| sample.render),
        percentile_us(samples, 0.95, |sample| sample.render),
        mean_us(samples, |sample| sample.total()),
        percentile_us(samples, 0.50, |sample| sample.total()),
        percentile_us(samples, 0.95, |sample| sample.total()),
        percentile_us(samples, 1.0, |sample| sample.total()),
    );
}

/// Runs one scenario: `frames` animation frames after the warmup in [`Bench::new`].
///
/// With `SPINNER_FRAME_TRACE` set, every frame goes to stderr as one CSV line
/// of `index,tree_us,hidden_us,render_us`.
fn run(
    name: &str,
    options: BusyOptions,
    frames: usize,
    repaint_surface: bool,
) -> Result<(), String> {
    let trace = std::env::var_os("SPINNER_FRAME_TRACE").is_some();
    let mut bench = Bench::new(options, repaint_surface)?;
    let mut samples = Vec::with_capacity(frames);
    for index in 0..frames {
        let sample = bench.step()?;
        if trace {
            eprintln!(
                "{index},{:.0},{:.0},{:.0},{:.4}",
                sample.tree.as_secs_f64() * 1e6,
                sample.hidden.as_secs_f64() * 1e6,
                sample.render.as_secs_f64() * 1e6,
                sample.redrawn_share,
            );
        }
        samples.push(sample);
    }
    report(name, count_nodes(&bench.tree), &samples);
    Ok(())
}

fn main() -> ExitCode {
    let frames = std::env::args()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(300_usize);
    let prefix = std::env::args().nth(2).unwrap_or_default();
    let base = BusyOptions {
        cards: BUSY_CARDS,
        menus: BUSY_MENUS,
        open_first_menu: false,
        spinner_in_menu: false,
        surface: false,
    };
    let scenarios: [(&str, BusyOptions, bool); 6] = [
        ("busy-plain", BusyOptions { menus: 0, ..base }, false),
        ("busy-menus", base, false),
        (
            "busy-menu-open",
            BusyOptions {
                open_first_menu: true,
                ..base
            },
            false,
        ),
        (
            "busy-overlay-spin",
            BusyOptions {
                open_first_menu: true,
                spinner_in_menu: true,
                ..base
            },
            false,
        ),
        (
            "busy-surface",
            BusyOptions {
                surface: true,
                ..base
            },
            false,
        ),
        (
            "busy-surface-repaint",
            BusyOptions {
                surface: true,
                ..base
            },
            true,
        ),
    ];
    rui::render::surface_paint::register_surface_paint(perf::BUSY_SURFACE_ID, |_cx| Ok(()), || {});
    for (name, options, repaint_surface) in scenarios {
        if !name.starts_with(&prefix) {
            continue;
        }
        if let Err(error) = run(name, options, frames, repaint_surface) {
            eprintln!("{name} failed: {error}");
            return ExitCode::FAILURE;
        }
    }
    rui::render::surface_paint::unregister_surface_paint(perf::BUSY_SURFACE_ID);
    ExitCode::SUCCESS
}
