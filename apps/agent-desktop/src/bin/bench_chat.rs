//! Offscreen streaming-chat benchmark for the agent-desktop scenario.
//!
//! Drives the same `ScenarioSession`/`app_view` as the demo through the real
//! Taffy layout, Parley text, and wgpu renderer into an offscreen texture,
//! without presenting. Each streamed chunk is appended, then frames run until
//! the measured list geometry is stable; the JSON output reports every
//! chunk's frame/work timings (render includes scene submission plus the GPU
//! completion wait), mounted rows/nodes, follow state, and offset, plus
//! per-scenario early/late summaries so answer growth is visible.
//!
//! Run with `cargo run --release -p agent-desktop --bin bench_chat -- [short|long]`.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use agent_desktop::scenario::{AnswerLength, Scenario, ScenarioSession};
use rui::backend::{ParleyTextSystem, TaffyLayoutEngine, WgpuRenderer};
use rui::geom::Size;
use rui::pipeline::FrameServices;
use rui::primitives::virtual_list::VirtualListHandle;
use rui::render::{ExternalTarget, wgpu};
use rui::tree::{NodeId, UiTree};

const SIZE: Size = Size::new(1200.0, 800.0);
const SCALE: f32 = 2.0;
const FRAME: Duration = Duration::from_millis(16);
const MAX_SETTLE_FRAMES: usize = 6;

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

#[derive(Clone, Copy, PartialEq)]
struct Signature {
    nodes: usize,
    rows: usize,
    offset: u32,
    max_offset: u32,
    last_height: u32,
}

struct Bench {
    tree: UiTree,
    layout: TaffyLayoutEngine,
    text: ParleyTextSystem,
    renderer: WgpuRenderer,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    now: Instant,
    list: NodeId,
}

impl Bench {
    fn new(session: &ScenarioSession) -> Result<Self, String> {
        let renderer = WgpuRenderer::try_new().map_err(|error| error.to_string())?;
        let texture = renderer.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("chat bench target"),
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
        tree.mount_view(agent_desktop::scenario::app_view(session.clone()));
        let list = tree
            .nodes()
            .find(|node| {
                node.role() == Some(rui::AccessRole::List)
                    && node.label().as_deref() == Some("Messages")
            })
            .map(|node| node.id())
            .ok_or_else(|| String::from("message list did not mount"))?;
        let bench = Self {
            tree,
            layout: TaffyLayoutEngine::new(),
            text,
            renderer,
            texture,
            view,
            now: Instant::now(),
            list,
        };
        Ok(bench)
    }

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
        self.renderer
            .device()
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        let render = start.elapsed();
        Ok(Sample {
            event,
            tree,
            render,
        })
    }

    fn span(&self, node: NodeId) -> f32 {
        self.tree
            .handle()
            .bounds(node)
            .map_or(0.0, |bounds| bounds.size.height)
    }

    fn count_rows(&self, root: NodeId) -> usize {
        let mut rows = 0;
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            if let Some(node) = self.tree.node(id) {
                if node
                    .attributes()
                    .iter()
                    .any(|(name, _)| name.as_ref() == "data-virtual-list-row")
                {
                    rows += 1;
                }
                stack.extend(node.children().iter().copied());
            }
        }
        rows
    }

    fn signature(&self) -> Signature {
        let metrics = self.tree.handle().scroll_metrics(self.list).get_untracked();
        let last = self
            .tree
            .nodes()
            .find(|node| node.test_id() == Some("message-1000"))
            .map(|node| self.span(node.id()))
            .unwrap_or(0.0);
        Signature {
            nodes: self.tree.nodes().count(),
            rows: self.count_rows(self.list),
            offset: metrics.offset.y.to_bits(),
            max_offset: metrics.max_offset().y.to_bits(),
            last_height: last.to_bits(),
        }
    }

    fn settle(&mut self, frames: &mut usize) -> Result<Signature, String> {
        let mut previous = None;
        let mut signature = self.signature();
        for _ in 0..MAX_SETTLE_FRAMES {
            self.step(|_| {})?;
            *frames += 1;
            signature = self.signature();
            if previous == Some(signature) {
                break;
            }
            previous = Some(signature);
        }
        Ok(signature)
    }

    fn measure_action<F: FnOnce()>(&mut self, action: F) -> Result<ChunkSample, String> {
        let mut action = Some(action);
        let mut samples = Vec::new();
        let mut frames = 0usize;
        let mut previous = None;
        for _ in 0..MAX_SETTLE_FRAMES {
            let sample = self.step(|_| {
                if let Some(action) = action.take() {
                    action();
                }
            })?;
            samples.push(sample);
            frames += 1;
            let signature = self.signature();
            if previous == Some(signature) {
                break;
            }
            previous = Some(signature);
        }
        Ok(ChunkSample { samples, frames })
    }
}

#[derive(Clone)]
struct ChunkSample {
    samples: Vec<Sample>,
    frames: usize,
}

impl ChunkSample {
    fn mean(&self, part: impl Fn(&Sample) -> Duration) -> f64 {
        let sum: Duration = self.samples.iter().map(part).sum();
        sum.as_secs_f64() * 1e6 / self.samples.len().max(1) as f64
    }

    fn event_sum(&self) -> f64 {
        self.samples
            .iter()
            .map(|sample| sample.event.as_secs_f64() * 1e6)
            .sum()
    }

    fn max_total(&self) -> f64 {
        self.samples
            .iter()
            .map(|sample| sample.total().as_secs_f64() * 1e6)
            .fold(0.0, f64::max)
    }

    fn first_total(&self) -> f64 {
        self.samples
            .first()
            .map_or(0.0, |sample| sample.total().as_secs_f64() * 1e6)
    }
}

fn percentile(mut values: Vec<f64>, p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f64::total_cmp);
    let rank = (p * values.len() as f64).ceil() as usize;
    values[rank.clamp(1, values.len()) - 1]
}

fn handle_of(session: &ScenarioSession) -> Option<VirtualListHandle> {
    session.state.list_handle.borrow().clone()
}

fn print_measurement(
    kind: &str,
    scenario_name: &str,
    scenario: &Scenario,
    session: &ScenarioSession,
    bench: &Bench,
    chunk_index: usize,
    sample: &ChunkSample,
) {
    let handle = handle_of(session);
    let following = handle
        .as_ref()
        .is_some_and(|handle| handle.following().get_untracked());
    let at_end = handle
        .as_ref()
        .is_none_or(|handle| handle.at_end().get_untracked());
    let metrics = bench
        .tree
        .handle()
        .scroll_metrics(bench.list)
        .get_untracked();
    println!(
        "{{\"type\":\"{kind}\",\"scenario\":\"{scenario_name}\",\"seed\":{},\
         \"messages\":{},\"answer_words\":{},\"chunks\":{},\"chunk_index\":{},\
         \"shown_words\":{},\"frames\":{},\
         \"mounted_rows\":{},\"nodes\":{},\
         \"event_us\":{:.1},\"tree_us\":{:.1},\"render_us\":{:.1},\
         \"frame_us\":{:.1},\"frame_first_us\":{:.1},\"frame_max_us\":{:.1},\
         \"following\":{following},\"at_end\":{at_end},\
         \"offset\":{:.2},\"max_offset\":{:.2}}}",
        scenario.seed(),
        scenario.message_count(),
        scenario.answer_words(),
        scenario.chunk_count(),
        chunk_index,
        session.shown_words(),
        sample.frames,
        bench.count_rows(bench.list),
        bench.tree.nodes().count(),
        sample.event_sum(),
        sample.mean(|item| item.tree),
        sample.mean(|item| item.render),
        sample.mean(|item| item.total()),
        sample.first_total(),
        sample.max_total(),
        metrics.offset.y,
        metrics.max_offset().y,
    );
}

fn mean_of(samples: &[ChunkSample], part: impl Fn(&Sample) -> Duration) -> f64 {
    let total: f64 = samples.iter().map(|sample| sample.mean(&part)).sum();
    total / samples.len().max(1) as f64
}

fn run_scenario(session: ScenarioSession, name: &str) -> Result<(), String> {
    let scenario = session.scenario().clone();
    let mut bench = Bench::new(&session)?;
    let mut initial_frames = 0usize;
    bench.settle(&mut initial_frames)?;
    let mut records: Vec<(usize, ChunkSample)> = Vec::new();
    let chunks = scenario.chunk_count();
    for _ in 0..chunks {
        let sample = bench.measure_action(|| {
            assert!(session.append().is_some());
        })?;
        let index = session.chunk_index().saturating_sub(1);
        print_measurement("chunk", name, &scenario, &session, &bench, index, &sample);
        records.push((index, sample));
    }

    // Finish completes the answer and turns streaming repair off.
    let finish = bench.measure_action(|| session.finish())?;
    print_measurement("finish", name, &scenario, &session, &bench, chunks, &finish);

    let early_count = records.len().min(4);
    let late_start = records.len().saturating_sub(4);
    let early: Vec<ChunkSample> = records[..early_count]
        .iter()
        .map(|(_, sample)| sample.clone())
        .collect();
    let late: Vec<ChunkSample> = records[late_start..]
        .iter()
        .map(|(_, sample)| sample.clone())
        .collect();
    let early_frame = mean_of(&early, |sample| sample.total());
    let late_frame = mean_of(&late, |sample| sample.total());
    let growth = if early_frame > 0.0 {
        late_frame / early_frame
    } else {
        0.0
    };
    println!(
        "{{\"type\":\"summary\",\"scenario\":\"{name}\",\"seed\":{},\
         \"messages\":{},\"answer_words\":{},\"chunks\":{},\"initial_settle_frames\":{},\
         \"early\":{{\"from_chunk\":0,\"to_chunk\":{},\"frame_us_mean\":{:.1},\
         \"tree_us_mean\":{:.1},\"render_us_mean\":{:.1},\
         \"frame_us_p95\":{:.1}}},\
         \"late\":{{\"from_chunk\":{},\"to_chunk\":{},\"frame_us_mean\":{:.1},\
         \"tree_us_mean\":{:.1},\"render_us_mean\":{:.1},\
         \"frame_us_p95\":{:.1}}},\
         \"late_over_early_frame\":{:.2}}}",
        scenario.seed(),
        scenario.message_count(),
        scenario.answer_words(),
        scenario.chunk_count(),
        initial_frames,
        early_count.saturating_sub(1),
        early_frame,
        mean_of(&early, |sample| sample.tree),
        mean_of(&early, |sample| sample.render),
        percentile(
            early
                .iter()
                .flat_map(|sample| sample.samples.iter().map(|s| s.total().as_secs_f64() * 1e6))
                .collect(),
            0.95,
        ),
        late_start,
        chunks.saturating_sub(1),
        late_frame,
        mean_of(&late, |sample| sample.tree),
        mean_of(&late, |sample| sample.render),
        percentile(
            late.iter()
                .flat_map(|sample| sample.samples.iter().map(|s| s.total().as_secs_f64() * 1e6))
                .collect(),
            0.95,
        ),
        growth,
    );
    Ok(())
}

fn main() -> ExitCode {
    let filter = std::env::args().nth(1).unwrap_or_default();
    let cases: [(&str, AnswerLength); 2] =
        [("short", AnswerLength::Short), ("long", AnswerLength::Long)];
    for (name, length) in cases {
        if !filter.is_empty() && !name.starts_with(&filter) {
            continue;
        }
        let session = ScenarioSession::new(Scenario::new(length));
        if let Err(error) = run_scenario(session, name) {
            eprintln!("{name} benchmark failed: {error}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
