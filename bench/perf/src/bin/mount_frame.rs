//! Windowless reproduction of frames that mount a large subtree.
//!
//! Run with `cargo run --release -p perf --bin mount_frame -- [scenario]`.
//! An existing tree opens a chat-like list: `VirtualList::reactive` with
//! measured rows, overscan 2, and `follow_end`. Every row holds many text
//! nodes and dynamic children (fragments). The benchmark uses the real Taffy
//! and Parley backends and no GPU. Each scenario prints one JSON line with the
//! 20th percentile of the longest frame and of all frames of one opening.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use rui::backend::{ParleyTextSystem, TaffyLayoutEngine};
use rui::geom::Size;
use rui::pipeline::FrameServices;
use rui::prelude::*;
use rui::primitives::virtual_list::{RowHeightMode, RowState, VirtualList};
use rui::tree::UiTree;

const SIZE: Size = Size::new(1000.0, 800.0);
const SCALE: f32 = 2.0;
/// Frames measured after the list was opened.
const FRAMES: usize = 6;

/// Name, number of rows, and blocks per row.
const SCENARIOS: [(&str, usize, usize); 4] = [
    ("short", 6, 4),
    ("long_rows", 12, 24),
    ("many_rows", 200, 2),
    ("very_long_rows", 12, 120),
];

/// One Markdown-like block whose parts are dynamic children.
fn block(row: usize, index: usize) -> impl View {
    let open = signal(true);
    div()
        .class(tw!("flex w-full flex-col gap-1"))
        .child(move || {
            rich_text()
                .class(tw!("min-w-0 text-sm text-zinc-900"))
                .child(text(format!(
                    "Message {row} block {index} has a paragraph with enough words to wrap across lines, "
                )))
                .child(text(format!("strong part {index}")).class(tw!("font-semibold")))
                .child(text(" and a closing sentence that follows it."))
        })
        .child(move || {
            open.get().then(|| {
                div()
                    .class(tw!("flex items-start gap-2"))
                    .child(text("•").class(tw!("w-4 shrink-0")))
                    .child(move || {
                        div()
                            .class(tw!("flex min-w-0 flex-1 flex-col"))
                            .child(move || text(format!("Item {index} of message {row}")))
                            .child(move || text(format!("Detail {index}")))
                    })
            })
        })
}

fn row_view(row: RowState<usize>, blocks: usize) -> impl View {
    let item = row.item();
    div()
        .class(tw!("flex w-full flex-col gap-2 px-4 py-2"))
        .child(move || {
            let row = item.get();
            let mut body = div().class(tw!("flex w-full flex-col gap-2"));
            for index in 0..blocks {
                body = body.child(block(row, index));
            }
            body
        })
}

fn app_view(open: Signal<bool>, rows: usize, blocks: usize) -> impl View {
    let mut sidebar = div().class(tw!("flex w-48 shrink-0 flex-col"));
    for index in 0..100 {
        sidebar = sidebar.child(div().child(move || text(format!("Thread {index}"))));
    }
    div()
        .class(tw!("flex h-screen w-screen"))
        .child(sidebar)
        .child(
            div()
                .class(tw!("flex min-w-0 flex-1 flex-col"))
                .child(move || {
                    open.get().then(|| {
                        VirtualList::reactive(
                            (0..rows).collect::<Vec<usize>>(),
                            |item| *item,
                            move |row| row_view(row, blocks),
                        )
                        .row_height_mode(RowHeightMode::Measured { estimated: 120.0 })
                        .overscan(2)
                        .follow_end(true)
                        .class(tw!("min-h-0 w-full flex-1"))
                    })
                }),
        )
}

/// Opens the list once in a settled tree; returns the longest frame, the sum
/// of all frames, and the number of mounted nodes. `open.set` mounts nothing
/// by itself: the mount runs inside the first measured frame.
fn open_once(rows: usize, blocks: usize) -> (Duration, Duration, usize) {
    let open = signal(false);
    let mut text = ParleyTextSystem::without_system_fonts();
    let mut layout = TaffyLayoutEngine::new();
    let mut tree = UiTree::new();
    tree.set_editor_factory(text.editor_factory());
    tree.mount_view(app_view(open, rows, blocks));
    let mut now = Instant::now();
    let mut frame = |tree: &mut UiTree| {
        now += Duration::from_millis(16);
        let start = Instant::now();
        let mut services = FrameServices::new(&mut layout, &mut text);
        let _ = tree.frame(&mut services, SIZE, SCALE, now);
        start.elapsed()
    };
    for _ in 0..4 {
        frame(&mut tree);
    }
    open.set(true);
    let samples: Vec<Duration> = (0..FRAMES).map(|_| frame(&mut tree)).collect();
    (
        samples.iter().copied().max().unwrap_or_default(),
        samples.iter().sum(),
        tree.nodes().count(),
    )
}

fn percentile_20(mut samples: Vec<Duration>) -> u128 {
    samples.sort_unstable();
    samples
        .get(samples.len() / 5)
        .copied()
        .unwrap_or_default()
        .as_micros()
}

fn main() -> ExitCode {
    let scenario = std::env::args()
        .nth(1)
        .unwrap_or_else(|| String::from("all"));
    let runs = std::env::var("RUI_BENCH_RUNS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(20);
    let mut known = scenario == "all";
    for (name, rows, blocks) in SCENARIOS {
        if scenario != "all" && scenario != name {
            continue;
        }
        known = true;
        let mut longest = Vec::with_capacity(runs);
        let mut total = Vec::with_capacity(runs);
        let mut nodes = 0;
        for _ in 0..runs {
            let (max, sum, count) = open_once(rows, blocks);
            longest.push(max);
            total.push(sum);
            nodes = count;
        }
        println!(
            "{{\"scenario\":\"{name}\",\"runs\":{runs},\"nodes\":{nodes},\"longest_us\":{},\"total_us\":{}}}",
            percentile_20(longest),
            percentile_20(total),
        );
    }
    if known {
        ExitCode::SUCCESS
    } else {
        eprintln!("unknown scenario {scenario}");
        ExitCode::FAILURE
    }
}
