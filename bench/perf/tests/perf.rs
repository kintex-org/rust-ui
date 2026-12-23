//! Headless performance contract tests for the perf measurement app.
//!
//! The tests drive the real pipeline (Taffy layout, Parley text, wgpu
//! renderer) through `HeadlessApp` without a window, using the same view
//! construction as the native binary. They skip when no GPU adapter is
//! available, unless `CI` or `RUI_REQUIRE_GPU` is set, in which case a
//! missing adapter fails the test.
//!
//! Covered contracts:
//!
//! - Idle: after the first frame an unchanged tree reports no `next_wakeup`
//!   and renders no new frames; a pending timer arms exactly one wakeup and
//!   the pipeline returns to idle afterwards.
//! - Virtualization: scrolling a 10,000-row list mounts only the visible
//!   rows plus overscan, and the per-frame work (mounted nodes, repainted
//!   nodes) does not depend on the list length.
//! - A rough wall-clock check that only runs when explicitly requested with
//!   `--ignored`, so normal test runs never depend on timing.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use perf::{ROW_HEIGHT, app_view, app_view_with_rows, spinner_view};
use rui::backend::{ParleyTextSystem, TaffyLayoutEngine};
use rui::geom::{Point, Size};
use rui::pipeline::FrameServices;
use rui::test::HeadlessApp;
use rui::tree::{NodeId, UiTree};
use rui::view::{View, div, text};

/// Creates a headless app, or returns `None` to skip when no GPU adapter is
/// available.
fn make_app(size: Size, root: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(size, 1.0, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless test: {error}");
            None
        }
    }
}

/// Finds all nodes carrying the given data attribute.
fn find_all_by_attr(app: &HeadlessApp, name: &str) -> Vec<NodeId> {
    app.tree()
        .nodes()
        .filter(|node| node.attributes().iter().any(|(n, _)| n == name))
        .map(|node| node.id())
        .collect()
}

/// Returns the virtual list container node.
fn container_node(app: &HeadlessApp) -> NodeId {
    find_all_by_attr(app, "data-virtual-list")
        .into_iter()
        .next()
        .expect("virtual list container")
}

/// Returns all mounted row nodes.
fn row_nodes(app: &HeadlessApp) -> Vec<NodeId> {
    find_all_by_attr(app, "data-virtual-list-row")
}

/// Returns the data-index attribute of a row node.
fn row_index(app: &HeadlessApp, node: NodeId) -> usize {
    app.tree()
        .node(node)
        .and_then(|node| {
            node.attributes()
                .into_iter()
                .find(|(name, _)| name == "data-index")
                .and_then(|(_, value)| value.parse::<usize>().ok())
        })
        .expect("row must have data-index")
}

/// Returns the smallest data-index among the mounted rows.
fn first_row_index(app: &HeadlessApp) -> usize {
    row_nodes(app)
        .iter()
        .map(|node| row_index(app, *node))
        .min()
        .expect("at least one mounted row")
}

/// Pumps frames until the tree is idle; returns the number of frames pumped.
fn settle(app: &mut HeadlessApp) -> u32 {
    let start = app.frames();
    for _ in 0..80 {
        if !app.needs_frame() {
            return (app.frames() - start) as u32;
        }
        app.advance_time(Duration::from_millis(16))
            .expect("pump frame");
    }
    panic!("tree did not settle");
}

#[test]
fn idle_tree_renders_no_frames_and_reports_no_wakeup() {
    let slot = Rc::new(RefCell::new(None));
    let Some(mut app) = make_app(Size::new(800.0, 600.0), app_view(slot)) else {
        return;
    };
    settle(&mut app);
    assert!(!app.needs_frame());
    assert_eq!(app.next_wakeup(), None);

    let frames = app.frames();
    let pumped = app
        .advance_time(Duration::from_secs(10))
        .expect("advance time");
    assert_eq!(pumped, 0, "an idle tree must not render new frames");
    assert_eq!(app.frames(), frames);
    assert_eq!(app.next_wakeup(), None);
}

#[test]
fn pending_timer_arms_a_wakeup_and_returns_to_idle() {
    let Some(mut app) = make_app(Size::new(400.0, 300.0), div().child(text("timer"))) else {
        return;
    };
    let fired = Rc::new(Cell::new(false));
    let fired_for_timer = Rc::clone(&fired);
    let handle = app.tree().handle();
    let deadline = app.now() + Duration::from_millis(500);
    handle.schedule_at(deadline, move || fired_for_timer.set(true));
    // Pending timers do not mark the tree dirty; one requested frame
    // publishes the timer as next_wakeup.
    handle.request_frame();
    let pumped = app.advance_time(Duration::ZERO).expect("arming frame");
    assert_eq!(pumped, 1);
    assert_eq!(app.next_wakeup(), Some(deadline));
    assert!(!fired.get());

    // Advancing past the deadline fires the timer exactly once.
    let pumped = app
        .advance_time(Duration::from_millis(600))
        .expect("timer frame");
    assert_eq!(pumped, 1);
    assert!(fired.get());
    assert_eq!(app.next_wakeup(), None);

    // After the timer the pipeline is idle again.
    let pumped = app
        .advance_time(Duration::from_secs(10))
        .expect("idle again");
    assert_eq!(pumped, 0);
    assert!(!app.needs_frame());
    assert_eq!(app.next_wakeup(), None);
}

#[test]
fn scrolling_mounts_only_the_visible_window() {
    let slot = Rc::new(RefCell::new(None));
    let Some(mut app) = make_app(Size::new(800.0, 600.0), app_view(slot)) else {
        return;
    };
    settle(&mut app);

    let rows = row_nodes(&app).len();
    assert!(rows > 0, "the first window must mount rows");
    assert!(
        rows <= 40,
        "mounted rows must stay bounded by viewport plus overscan, got {rows}"
    );
    let nodes = app.tree().nodes().count();
    assert!(
        nodes < 1000,
        "a 10,000-row list must not mount one node per row, got {nodes} nodes"
    );

    let container = container_node(&app);
    let first_before = first_row_index(&app);

    // Scroll to the middle of the list.
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, ROW_HEIGHT * 5_000.0));
    settle(&mut app);
    let rows_middle = row_nodes(&app).len();
    assert!(
        rows_middle <= 40,
        "the middle window must stay bounded, got {rows_middle}"
    );
    let first_middle = first_row_index(&app);
    assert!(
        first_middle > first_before + 4_000,
        "scrolling must move the mounted window, first row moved from {first_before} to {first_middle}"
    );

    // Scroll past the end; the window clamps to the last rows.
    app.tree()
        .handle()
        .scroll_to(container, Point::new(0.0, ROW_HEIGHT * 20_000.0));
    settle(&mut app);
    let rows_end = row_nodes(&app).len();
    assert!(
        rows_end <= 40,
        "the end window must stay bounded, got {rows_end}"
    );
    let first_end = first_row_index(&app);
    assert!(
        first_end > 9_000,
        "the end window must show the last rows, got first row {first_end}"
    );
}

struct ScrollWork {
    rows: usize,
    nodes: usize,
    painted_delta: u64,
    frames: u32,
}

/// Mounts a list of `count` rows, scrolls one step to the middle, and
/// returns the mounted window size and the repainted-node count of the
/// scroll frame.
fn scroll_work(count: usize) -> Option<ScrollWork> {
    let slot = Rc::new(RefCell::new(None));
    let mut app = make_app(Size::new(800.0, 600.0), app_view_with_rows(count, slot))?;
    settle(&mut app);
    let rows = row_nodes(&app).len();
    let nodes = app.tree().nodes().count();
    let container = container_node(&app);
    let handle = app.tree().handle();
    let painted_before = handle.painted_node_count();
    handle.scroll_to(container, Point::new(0.0, ROW_HEIGHT * (count / 2) as f32));
    let frames = settle(&mut app);
    let painted_delta = app.tree().handle().painted_node_count() - painted_before;
    Some(ScrollWork {
        rows,
        nodes,
        painted_delta,
        frames,
    })
}

#[test]
fn scroll_frame_work_is_independent_of_list_length() {
    let Some(short) = scroll_work(100) else {
        return;
    };
    let Some(long) = scroll_work(10_000) else {
        return;
    };
    assert_eq!(
        short.rows, long.rows,
        "the mounted window must not depend on the list length"
    );
    assert_eq!(
        short.nodes, long.nodes,
        "the mounted node count must not depend on the list length"
    );
    assert_eq!(
        short.frames, long.frames,
        "one scroll step must settle in the same number of frames"
    );
    assert!(
        long.frames <= 2,
        "one scroll step must settle in at most two frames, got {}",
        long.frames
    );
    assert_eq!(
        short.painted_delta, long.painted_delta,
        "frame work must stay constant: the 100-row list repainted {} nodes, \
         the 10,000-row list repainted {} nodes",
        short.painted_delta, long.painted_delta
    );
}

#[test]
#[ignore = "wall-clock measurement; run with `cargo test --release -p perf --test perf -- --ignored --nocapture`"]
fn scroll_frame_time_rough_check() {
    let slot = Rc::new(RefCell::new(None));
    let Some(mut app) = make_app(Size::new(800.0, 600.0), app_view(slot)) else {
        return;
    };
    settle(&mut app);
    let container = container_node(&app);

    let mut times = Vec::new();
    for step in 1..=120_u32 {
        let start = Instant::now();
        app.tree()
            .handle()
            .scroll_to(container, Point::new(0.0, ROW_HEIGHT * step as f32));
        settle(&mut app);
        times.push(start.elapsed());
    }
    let mut sorted = times.clone();
    sorted.sort();
    let mean = times.iter().sum::<Duration>() / times.len() as u32;
    let rank = (0.95 * sorted.len() as f64).ceil() as usize;
    let p95 = sorted[rank - 1];
    let max = *sorted.last().expect("times");
    eprintln!(
        "scroll frame wall time over {} steps: mean {mean:?}, p95 {p95:?}, max {max:?}",
        times.len()
    );
    assert!(
        mean < Duration::from_millis(100),
        "rough budget: mean scroll frame under 100 ms, got {mean:?}"
    );
}

/// Time of `UiTree::frame` while one small ring turns beside static cards.
#[test]
#[ignore = "wall-clock measurement; run with `cargo test --release -p perf --test perf -- --ignored --nocapture`"]
fn animation_frame_time_rough_check() {
    for cards in [64, 256, 1024] {
        let mut text = ParleyTextSystem::without_system_fonts();
        let mut layout = TaffyLayoutEngine::new();
        let mut tree = UiTree::new();
        tree.mount_view(spinner_view(cards));
        let mut now = Instant::now();
        let mut times = Vec::new();
        for _ in 0..600 {
            now += Duration::from_micros(8_333);
            let start = Instant::now();
            let mut services = FrameServices::new(&mut layout, &mut text);
            let output = tree.frame(&mut services, Size::new(1200.0, 800.0), 2.0, now);
            times.push(start.elapsed());
            drop(output);
        }
        times.sort();
        let median = times[times.len() / 2];
        eprintln!("animation frame beside {cards} cards: median {median:?}");
        assert!(
            median < Duration::from_millis(100),
            "rough budget: median animation frame under 100 ms, got {median:?}"
        );
    }
}
