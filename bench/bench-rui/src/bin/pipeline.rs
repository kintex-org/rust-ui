//! Windowless benchmark of the frame pipeline.
//!
//! The window modes of `perf` and `bench-rui` are bound to the display clock,
//! so any frame cheaper than one refresh interval looks the same. This binary
//! drives the same views through the real layout, text and wgpu backends into
//! an offscreen texture without presenting, and reports the CPU time of each
//! frame split into three parts:
//!
//! - `event`: input dispatch or the signal write that triggers the frame,
//! - `tree`: `UiTree::frame` (style, layout, paint, accessibility),
//! - `render`: scene planning, uploads, encoding and submission.
//!
//! Run with `cargo run --release -p bench-rui --bin pipeline -- [frames]
//! [scenario-prefix]`. One JSON line per scenario goes to stdout. The GPU is
//! drained after every frame outside the timed sections, so neither queue
//! backpressure nor GPU time is part of the numbers.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use bench_rui::{BenchState, Screen, app_view, filter_steps, typing_text};
use rui::backend::{ParleyTextSystem, TaffyLayoutEngine, WgpuRenderer};
use rui::events::{InputEvent, PointerEvent, PointerPhase, ScrollEvent};
use rui::geom::{Point, Size};
use rui::pipeline::FrameServices;
use rui::render::{ExternalTarget, wgpu};
use rui::tree::UiTree;

const SIZE: Size = Size::new(1200.0, 800.0);
const SCALE: f32 = 2.0;
const FRAME: Duration = Duration::from_micros(8_333);

/// Time spent in the parts of one frame.
#[derive(Clone, Copy)]
struct Sample {
    event: Duration,
    tree: Duration,
    render: Duration,
}

impl Sample {
    fn total(self) -> Duration {
        self.event + self.tree + self.render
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
    state: BenchState,
}

impl Bench {
    fn new(screen: Screen) -> Result<Self, String> {
        let renderer = WgpuRenderer::try_new().map_err(|error| error.to_string())?;
        let texture = renderer.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("pipeline bench target"),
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
        let state = BenchState::new(screen);
        let mut tree = UiTree::new();
        tree.set_editor_factory(text.editor_factory());
        tree.mount_view(app_view(state.clone()));
        let mut bench = Self {
            tree,
            layout: TaffyLayoutEngine::new(),
            text,
            renderer,
            texture,
            view,
            now: Instant::now(),
            state,
        };
        bench.settle()?;
        Ok(bench)
    }

    /// Runs `action`, then renders one frame, timing the parts separately.
    fn step(&mut self, action: impl FnOnce(&mut Self)) -> Result<Sample, String> {
        self.now += FRAME;
        let start = Instant::now();
        action(self);
        let event = start.elapsed();

        let start = Instant::now();
        let output = {
            let mut services = FrameServices::new(&mut self.layout, &mut self.text);
            self.tree.frame(&mut services, SIZE, SCALE, self.now)
        };
        let tree = start.elapsed();

        let start = Instant::now();
        let target = ExternalTarget {
            texture: &self.texture,
            view: &self.view,
            format: wgpu::TextureFormat::Bgra8Unorm,
            copy_src: false,
        };
        self.renderer
            .render_to_texture(&output.scene, &target, SIZE, SCALE, &mut self.text)
            .map_err(|error| error.to_string())?;
        let render = start.elapsed();
        self.renderer
            .device()
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        Ok(Sample {
            event,
            tree,
            render,
        })
    }

    /// Renders until the tree is idle.
    fn settle(&mut self) -> Result<(), String> {
        for _ in 0..1_000 {
            self.step(|_| {})?;
            if !self.tree.needs_frame() {
                return Ok(());
            }
        }
        Err(String::from("tree did not settle"))
    }

    fn input(&mut self, event: InputEvent) {
        let now = self.now;
        self.tree.handle_event_at(event, now);
    }

    fn pointer_move(&mut self, position: Point) {
        self.input(InputEvent::Pointer(PointerEvent::new(
            PointerPhase::Move,
            position,
        )));
    }

    fn wheel(&mut self, delta: f32) {
        self.input(InputEvent::Scroll(ScrollEvent::new(
            Point::new(700.0, 400.0),
            Point::new(0.0, delta),
        )));
    }
}

fn mean_us(samples: &[Sample], part: impl Fn(&Sample) -> Duration) -> f64 {
    let sum: Duration = samples.iter().map(part).sum();
    sum.as_secs_f64() * 1e6 / samples.len().max(1) as f64
}

/// Nearest-rank percentile of the total frame time in microseconds.
fn percentile_us(samples: &[Sample], p: f64) -> f64 {
    let mut totals: Vec<Duration> = samples.iter().map(|sample| sample.total()).collect();
    totals.sort_unstable();
    let rank = (p * totals.len() as f64).ceil() as usize;
    totals
        .get(rank.clamp(1, totals.len().max(1)) - 1)
        .map_or(0.0, |total| total.as_secs_f64() * 1e6)
}

fn report(name: &str, nodes: usize, samples: &[Sample]) {
    println!(
        "{{\"scenario\":\"{name}\",\"frames\":{},\"nodes\":{nodes},\
         \"event_us\":{:.0},\"tree_us\":{:.0},\"render_us\":{:.0},\
         \"total_us\":{:.0},\"p50_us\":{:.0},\"p95_us\":{:.0},\"max_us\":{:.0}}}",
        samples.len(),
        mean_us(samples, |sample| sample.event),
        mean_us(samples, |sample| sample.tree),
        mean_us(samples, |sample| sample.render),
        mean_us(samples, |sample| sample.total()),
        percentile_us(samples, 0.50),
        percentile_us(samples, 0.95),
        percentile_us(samples, 1.0),
    );
}

type Scenario = fn(usize) -> Result<(usize, Vec<Sample>), String>;

/// Wheel-scrolls a screen, reversing the direction every 200 frames.
fn scroll(screen: Screen, frames: usize) -> Result<(usize, Vec<Sample>), String> {
    let mut bench = Bench::new(screen)?;
    let mut samples = Vec::with_capacity(frames);
    for index in 0..frames {
        let delta = if (index / 200).is_multiple_of(2) {
            24.0
        } else {
            -24.0
        };
        samples.push(bench.step(|bench| bench.wheel(delta))?);
    }
    Ok((bench.tree.nodes().count(), samples))
}

/// Moves the pointer across a screen; almost every move changes the target.
fn hover(screen: Screen, frames: usize) -> Result<(usize, Vec<Sample>), String> {
    let mut bench = Bench::new(screen)?;
    let mut samples = Vec::with_capacity(frames);
    for index in 0..frames {
        let position = Point::new(
            220.0 + (index * 37 % 940) as f32,
            80.0 + (index * 53 % 700) as f32,
        );
        samples.push(bench.step(|bench| bench.pointer_move(position))?);
    }
    Ok((bench.tree.nodes().count(), samples))
}

fn typing(frames: usize) -> Result<(usize, Vec<Sample>), String> {
    let mut bench = Bench::new(Screen::Form)?;
    let text: Vec<char> = typing_text().chars().collect();
    let mut value = String::new();
    let mut samples = Vec::with_capacity(frames);
    for index in 0..frames {
        if index.is_multiple_of(text.len()) {
            value.clear();
        }
        value.push(text[index % text.len()]);
        let next = value.clone();
        samples.push(bench.step(|bench| bench.state.type_value.set(next))?);
    }
    Ok((bench.tree.nodes().count(), samples))
}

fn filter(frames: usize) -> Result<(usize, Vec<Sample>), String> {
    let mut bench = Bench::new(Screen::List)?;
    let steps = filter_steps();
    let mut samples = Vec::with_capacity(frames);
    for index in 0..frames {
        let query = steps[index % steps.len()].clone();
        samples.push(bench.step(|bench| bench.state.query.set(query))?);
        bench.settle()?;
    }
    Ok((bench.tree.nodes().count(), samples))
}

/// Switches from the list to `screen` and measures the first frame after it.
fn switch(screen: Screen, frames: usize) -> Result<(usize, Vec<Sample>), String> {
    let mut bench = Bench::new(Screen::List)?;
    let mut nodes = 0;
    let mut samples = Vec::new();
    for _ in 0..(frames / 20).max(5) {
        samples.push(bench.step(|bench| bench.state.screen.set(screen))?);
        bench.settle()?;
        nodes = bench.tree.nodes().count();
        bench.state.screen.set(Screen::List);
        bench.settle()?;
    }
    Ok((nodes, samples))
}

/// Opens and closes the modal above the dashboard; only opening is measured.
fn dialog(frames: usize) -> Result<(usize, Vec<Sample>), String> {
    let mut bench = Bench::new(Screen::Dashboard)?;
    let mut nodes = 0;
    let mut samples = Vec::new();
    for _ in 0..(frames / 20).max(5) {
        samples.push(bench.step(|bench| bench.state.dialog_open.set(true))?);
        bench.settle()?;
        nodes = bench.tree.nodes().count();
        bench.state.dialog_open.set(false);
        bench.settle()?;
    }
    Ok((nodes, samples))
}

/// Runs the opacity and transform transition of 100 boxes over the dashboard.
fn animation(frames: usize) -> Result<(usize, Vec<Sample>), String> {
    let mut bench = Bench::new(Screen::Dashboard)?;
    bench.state.anim_overlay.set(true);
    bench.settle()?;
    let mut samples = Vec::with_capacity(frames);
    for index in 0..frames {
        // The transition takes 2 s, about 240 frames; restart before it ends.
        if index.is_multiple_of(200) {
            let on = (index / 200).is_multiple_of(2);
            bench.state.anim_on.set(on);
        }
        samples.push(bench.step(|_| {})?);
    }
    Ok((bench.tree.nodes().count(), samples))
}

const SCENARIOS: [(&str, Scenario); 13] = [
    ("scroll-list", |n| scroll(Screen::List, n)),
    ("scroll-dashboard", |n| scroll(Screen::Dashboard, n)),
    ("scroll-detail", |n| scroll(Screen::Detail, n)),
    ("hover-list", |n| hover(Screen::List, n)),
    ("hover-dashboard", |n| hover(Screen::Dashboard, n)),
    ("hover-detail", |n| hover(Screen::Detail, n)),
    ("typing", typing),
    ("filter", filter),
    ("switch-form", |n| switch(Screen::Form, n)),
    ("switch-dashboard", |n| switch(Screen::Dashboard, n)),
    ("switch-detail", |n| switch(Screen::Detail, n)),
    ("dialog-open", dialog),
    ("animation", animation),
];

fn main() -> ExitCode {
    let frames = std::env::args()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(400_usize);
    let prefix = std::env::args().nth(2).unwrap_or_default();
    for (name, run) in SCENARIOS {
        if !name.starts_with(&prefix) {
            continue;
        }
        match run(frames) {
            Ok((nodes, samples)) => report(name, nodes, &samples),
            Err(error) => {
                eprintln!("{name} failed: {error}");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}
