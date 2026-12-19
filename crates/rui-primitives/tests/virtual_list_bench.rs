//! Release benchmark for the real reactive [`VirtualList`].
//!
//! Run with:
//!
//! ```text
//! cargo test --release -p rui-primitives --test virtual_list_bench -- --ignored --nocapture
//! ```
//!
//! The list is mounted inside a `Show` that flips after app creation, so the
//! first-frame number excludes renderer setup and only measures mounting the
//! list and rendering one frame (layout, text, scene). The settle line reports
//! any further frames until the list is idle. Scroll step and jump are measured
//! from the request through settlement. Fixed and measured modes use 100,000
//! rows. No wall-clock limit is asserted; only count-based bounds and idle
//! states are checked.
//!
//! The streaming case follows the end of a measured list while its last row
//! grows chunk by chunk and while rows are appended, with 1,000 and 100,000
//! rows. The update line is the reactive work of changing the items; the frame
//! line adds layout, text, and scene. Its rows are plain `Copy` items, so
//! cloning the items, which grows with the row count, is at its cheapest.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rui_core::geom::{Point, Size};
use rui_core::reactive::{Signal, signal};
use rui_core::tree::NodeId;
use rui_core::view::{Show, View, div, text};
use rui_primitives::virtual_list::{RowHeightMode, RowState, VirtualList};
use rui_style::{InlineStyle, Length, Prop as StyleProp};
use rui_test::HeadlessApp;

const ROW_COUNT: usize = 100_000;
const VIEWPORT_SIZE: Size = Size::new(400.0, 300.0);
const BENCHMARK_OVERSCAN: usize = 3;

fn style_class(f: impl FnOnce(InlineStyle) -> InlineStyle) -> rui_style::Class {
    f(InlineStyle::new()).into_class()
}

fn list_view(
    mode: RowHeightMode,
    items: Signal<Vec<usize>>,
    builder_calls: Option<Rc<Cell<usize>>>,
) -> impl View {
    let container_class = style_class(|s| {
        s.prop(StyleProp::Width(Length::Px(VIEWPORT_SIZE.width)))
            .prop(StyleProp::Height(Length::Px(VIEWPORT_SIZE.height)))
    });
    VirtualList::new(
        items,
        |item| *item,
        move |item, _index| {
            if let Some(calls) = &builder_calls {
                calls.set(calls.get() + 1);
            }
            let height = match mode {
                RowHeightMode::Fixed(row_height) => row_height,
                RowHeightMode::Measured { .. } => 24.0 + (*item % 5) as f32 * 8.0,
            };
            div()
                .class(style_class(|s| {
                    s.prop(StyleProp::Height(Length::Px(height)))
                }))
                .child(text(format!("Row {item}")))
        },
    )
    .row_height_mode(mode)
    .overscan(BENCHMARK_OVERSCAN)
    .class(container_class)
}

fn find_all_by_attr(app: &HeadlessApp, name: &str) -> Vec<NodeId> {
    app.tree()
        .nodes()
        .filter(|node| node.attributes().iter().any(|(n, _)| n == name))
        .map(|node| node.id())
        .collect()
}

fn container_node(app: &HeadlessApp) -> NodeId {
    find_all_by_attr(app, "data-virtual-list")
        .into_iter()
        .next()
        .expect("virtual list container")
}

fn row_nodes(app: &HeadlessApp) -> Vec<NodeId> {
    find_all_by_attr(app, "data-virtual-list-row")
}

fn settle(app: &mut HeadlessApp) -> u32 {
    let start_frames = app.frames();
    for _ in 0..80 {
        if !app.needs_frame() {
            return (app.frames() - start_frames) as u32;
        }
        app.advance_time(Duration::from_millis(16))
            .expect("pump frame");
    }
    panic!("virtual list did not settle");
}

struct Trial {
    first_frame: Duration,
    first_settle: Duration,
    first_frames: u32,
    scroll_step: Duration,
    scroll_frames: u32,
    jump_to_end: Duration,
    jump_frames: u32,
    rows_after_mount: usize,
    rows_at_end: usize,
    builder_calls: usize,
}

impl Trial {
    fn run(mode: RowHeightMode) -> Self {
        let items: Signal<Vec<usize>> = signal((0..ROW_COUNT).collect());
        let show = signal(false);
        let builder_calls = Rc::new(Cell::new(0_usize));
        let calls_for_view = Rc::clone(&builder_calls);
        let view = Show::new(
            show,
            move || list_view(mode, items, Some(Rc::clone(&calls_for_view))),
            div,
        );
        let mut app = HeadlessApp::new(VIEWPORT_SIZE, 1.0, view)
            .expect("release benchmark requires a wgpu adapter");
        settle(&mut app);
        assert!(!app.needs_frame(), "empty shell must be idle");

        let started = Instant::now();
        show.set(true);
        let first_pump_frames = app
            .advance_time(Duration::from_millis(16))
            .expect("first frame");
        let first_frame = started.elapsed();
        let settle_frames = settle(&mut app);
        let first_settle = started.elapsed();
        let first_frames = first_pump_frames + settle_frames;
        assert!(first_pump_frames >= 1, "first frame must mount the list");
        let rows_after_mount = row_nodes(&app).len();
        assert!(
            rows_after_mount <= 40,
            "mounted rows must stay bounded, got {rows_after_mount}"
        );
        assert!(!app.needs_frame());

        let container = container_node(&app);
        let started = Instant::now();
        app.tree()
            .handle()
            .scroll_to(container, Point::new(0.0, 120.0));
        let scroll_frames = settle(&mut app);
        let scroll_step = started.elapsed();
        assert!(!app.needs_frame());
        assert!(row_nodes(&app).len() <= 40);

        let started = Instant::now();
        app.tree()
            .handle()
            .scroll_to(container, Point::new(0.0, 10_000_000.0));
        let jump_frames = settle(&mut app);
        let jump_to_end = started.elapsed();
        assert!(!app.needs_frame());
        let rows_at_end = row_nodes(&app).len();
        assert!(rows_at_end <= 40, "end window must stay bounded");

        Self {
            first_frame,
            first_settle,
            first_frames,
            scroll_step,
            scroll_frames,
            jump_to_end,
            jump_frames,
            rows_after_mount,
            rows_at_end,
            builder_calls: builder_calls.get(),
        }
    }
}

fn median(values: [Duration; 3]) -> Duration {
    let mut values = values;
    values.sort();
    values[1]
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

#[test]
#[ignore = "release benchmark; run with cargo test --release -p rui-primitives --test virtual_list_bench -- --ignored --nocapture"]
fn benchmark_real_virtual_list_100k_rows() {
    for (name, mode) in [
        ("fixed", RowHeightMode::Fixed(32.0)),
        ("measured", RowHeightMode::Measured { estimated: 32.0 }),
    ] {
        let trials: Vec<Trial> = (0..3).map(|_| Trial::run(mode)).collect();
        let first = median([
            trials[0].first_frame,
            trials[1].first_frame,
            trials[2].first_frame,
        ]);
        let settle_time = median([
            trials[0].first_settle,
            trials[1].first_settle,
            trials[2].first_settle,
        ]);
        let scroll = median([
            trials[0].scroll_step,
            trials[1].scroll_step,
            trials[2].scroll_step,
        ]);
        let jump = median([
            trials[0].jump_to_end,
            trials[1].jump_to_end,
            trials[2].jump_to_end,
        ]);
        let last = trials.last().expect("trials");
        eprintln!("=== VirtualList real benchmark: {ROW_COUNT} rows ({name}) ===");
        eprintln!("  first frame (mount + render): {:.3} ms", ms(first));
        eprintln!(
            "  first mount settle:           {:.3} ms ({} frame{} total)",
            ms(settle_time),
            last.first_frames,
            if last.first_frames == 1 { "" } else { "s" }
        );
        eprintln!(
            "  one scroll step (+120 px):    {:.3} ms ({} frame{})",
            ms(scroll),
            last.scroll_frames,
            if last.scroll_frames == 1 { "" } else { "s" }
        );
        eprintln!(
            "  jump to end:                  {:.3} ms ({} frame{})",
            ms(jump),
            last.jump_frames,
            if last.jump_frames == 1 { "" } else { "s" }
        );
        eprintln!(
            "  mounted rows: {} after mount, {} at end; row builder calls total: {}",
            last.rows_after_mount, last.rows_at_end, last.builder_calls
        );
        assert!(
            last.builder_calls <= 200,
            "row builder calls must be bounded by the windows visited, got {}",
            last.builder_calls
        );
    }
}

const STREAM_STEPS: u32 = 200;

/// Mean time per step for the items update alone and including its frame.
fn stream(
    app: &mut HeadlessApp,
    items: Signal<Vec<(usize, f32)>>,
    step: impl Fn(&mut Vec<(usize, f32)>),
) -> (Duration, Duration) {
    let mut update = Duration::ZERO;
    let mut total = Duration::ZERO;
    for _ in 0..STREAM_STEPS {
        let started = Instant::now();
        items.update(&step);
        update += started.elapsed();
        app.advance_time(Duration::from_millis(16)).expect("frame");
        total += started.elapsed();
        let container = container_node(app);
        let max = app
            .tree()
            .handle()
            .scroll_metrics(container)
            .get_untracked()
            .max_offset();
        assert_eq!(app.tree().scroll_offset(container).y, max.y);
    }
    (update / STREAM_STEPS, total / STREAM_STEPS)
}

#[test]
#[ignore = "release benchmark; run with cargo test --release -p rui-primitives --test virtual_list_bench -- --ignored --nocapture"]
fn benchmark_streaming_chat_following_the_end() {
    for count in [1_000_usize, 100_000] {
        let items = signal((0..count).map(|id| (id, 40.0_f32)).collect::<Vec<_>>());
        let view = VirtualList::reactive(
            items,
            |item| item.0,
            |row: RowState<(usize, f32)>| {
                let item = row.item();
                div()
                    .class(move || {
                        style_class(|s| s.prop(StyleProp::Height(Length::Px(item.get().1))))
                    })
                    .child(text("Message"))
            },
        )
        .row_height_mode(RowHeightMode::Measured { estimated: 48.0 })
        .overscan(BENCHMARK_OVERSCAN)
        .follow_end(true)
        .class(style_class(|s| {
            s.prop(StyleProp::Width(Length::Px(VIEWPORT_SIZE.width)))
                .prop(StyleProp::Height(Length::Px(VIEWPORT_SIZE.height)))
        }));
        let mut app = HeadlessApp::new(VIEWPORT_SIZE, 1.0, view)
            .expect("release benchmark requires a wgpu adapter");
        settle(&mut app);

        let grow = stream(&mut app, items, |items| {
            items.last_mut().expect("rows").1 += 4.0;
        });
        let append = stream(&mut app, items, |items| items.push((items.len(), 40.0)));
        eprintln!("=== VirtualList streaming: {count} rows (measured, following) ===");
        for (name, (update, total)) in [("grow last row", grow), ("append row", append)] {
            eprintln!(
                "  {name:<14} update {:.3} ms, with frame {:.3} ms",
                ms(update),
                ms(total)
            );
        }
        assert!(row_nodes(&app).len() <= 40);
    }
}
