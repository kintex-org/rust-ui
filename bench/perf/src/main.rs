//! Native entry point for the perf measurement app.
//!
//! Opens a window with the virtualized 10,000-row list from the library and
//! runs one measurement mode, selected by the first command-line argument or
//! the `PERF_MODE` environment variable:
//!
//! - `scroll [frames]` — scrolls programmatically one row per frame for
//!   `frames` frames (default 240, or `PERF_FRAMES`) and prints frame-time
//!   statistics (mean, p95, p99, max of the frame interval and of the work
//!   inside the frame) as one JSON line on stdout. The first frame is warmup
//!   and excluded from the statistics.
//! - `idle [seconds]` — starts, waits out a 3 s settle phase for window-open
//!   lifecycle events, then waits `seconds` seconds (default 5, or
//!   `PERF_SECONDS`) without input, and prints the rendered-frame and
//!   event-loop-wakeup counts for the idle window as one JSON line on stdout.
//!   CPU time is not measured in-process (std has no portable CPU-time API
//!   and no new dependency is allowed); measure it externally, see
//!   docs/content/5.reference/performance.md.
//! - `startup` — prints the time from process start to the first rendered
//!   frame as one JSON line on stdout and exits.
//!
//! Run with `cargo run --release -p perf -- <mode>`. A window and a GPU
//! adapter are required.

use std::cell::{Cell, RefCell};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant};

use perf::{ROW_COUNT, app_view};
use rui::app::{App, FrameStats};
use rui::geom::Size;
use rui::primitives::virtual_list::{ScrollAlign, VirtualListHandle};

fn main() -> ExitCode {
    let process_start = Instant::now();
    let mode = std::env::args()
        .nth(1)
        .or_else(|| std::env::var("PERF_MODE").ok())
        .unwrap_or_else(|| String::from("scroll"));
    match mode.as_str() {
        "scroll" => run_scroll(),
        "idle" => run_idle(),
        "startup" => run_startup(process_start),
        other => {
            eprintln!("unknown mode `{other}`; expected `scroll`, `idle`, or `startup`");
            ExitCode::FAILURE
        }
    }
}

/// Reads a numeric parameter from the second argument or the environment
/// variable `env`, falling back to `default`.
fn param(env: &str, default: u64) -> u64 {
    std::env::args()
        .nth(2)
        .or_else(|| std::env::var(env).ok())
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

struct Summary {
    mean: f64,
    p95: f64,
    p99: f64,
    max: f64,
}

/// Summarizes samples; percentiles use the nearest-rank method.
fn summarize(values: &[f64]) -> Summary {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mean = if sorted.is_empty() {
        0.0
    } else {
        sorted.iter().sum::<f64>() / sorted.len() as f64
    };
    Summary {
        mean,
        p95: percentile(&sorted, 0.95),
        p99: percentile(&sorted, 0.99),
        max: sorted.last().copied().unwrap_or(0.0),
    }
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = (p * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

fn run_scroll() -> ExitCode {
    let target_frames = param("PERF_FRAMES", 240);
    if target_frames < 2 {
        eprintln!("scroll mode needs at least 2 frames (the first is warmup)");
        return ExitCode::FAILURE;
    }
    let handle_slot = Rc::new(RefCell::new(None::<VirtualListHandle>));
    let row = Rc::new(Cell::new(0_usize));
    let samples = Rc::new(RefCell::new(Vec::<FrameStats>::new()));

    let slot_for_frame = Rc::clone(&handle_slot);
    let row_for_frame = Rc::clone(&row);
    let samples_for_stats = Rc::clone(&samples);
    let result = App::window("rust-ui perf - scroll", Size::new(800.0, 600.0))
        .on_frame(move |_renderer, _handle, _elapsed| {
            // Scroll one row per frame through the list handle. The scroll
            // marks the tree dirty, so the runner requests the next redraw.
            let next = row_for_frame.get() + 1;
            row_for_frame.set(next);
            if let Some(list) = slot_for_frame.borrow().as_ref() {
                list.scroll_to_index(next, ScrollAlign::Start);
            }
        })
        .on_frame_stats(move |stats, _handle| {
            if stats.index <= target_frames {
                samples_for_stats.borrow_mut().push(stats);
            }
            stats.index < target_frames
        })
        .run({
            let handle_slot = Rc::clone(&handle_slot);
            move || app_view(handle_slot)
        });
    if let Err(error) = result {
        eprintln!("perf scroll failed: {error}");
        return ExitCode::FAILURE;
    }
    let samples = samples.borrow();
    // The first frame mounts the initial window; it is warmup, not scroll work.
    let measured: Vec<FrameStats> = samples.iter().skip(1).copied().collect();
    let intervals: Vec<f64> = measured.iter().map(|stats| ms(stats.interval)).collect();
    let works: Vec<f64> = measured.iter().map(|stats| ms(stats.work)).collect();
    let interval = summarize(&intervals);
    let work = summarize(&works);
    let wakeups = measured.last().map_or(0, |stats| stats.wakeups);
    println!(
        "{{\"mode\":\"scroll\",\"rows\":{ROW_COUNT},\"frames\":{},\"warmup_frames\":1,\
         \"interval_ms\":{{\"mean\":{:.3},\"p95\":{:.3},\"p99\":{:.3},\"max\":{:.3}}},\
         \"work_ms\":{{\"mean\":{:.3},\"p95\":{:.3},\"p99\":{:.3},\"max\":{:.3}}},\
         \"wakeups\":{wakeups}}}",
        measured.len(),
        interval.mean,
        interval.p95,
        interval.p99,
        interval.max,
        work.mean,
        work.p95,
        work.p99,
        work.max,
    );
    ExitCode::SUCCESS
}

fn run_idle() -> ExitCode {
    let seconds = param("PERF_SECONDS", 5).max(1);
    // The window server delivers lifecycle events (open animation, expose,
    // focus) during the first seconds after a window opens; each marks the
    // tree dirty and renders one frame. The measurement window starts only
    // after this settle phase so the count is reproducible.
    let settle = Duration::from_secs(3);
    let handle_slot = Rc::new(RefCell::new(None::<VirtualListHandle>));
    let done = Rc::new(Cell::new(false));
    let armed = Rc::new(Cell::new(false));
    let window_start = Rc::new(Cell::new(None::<Instant>));
    let frames_during_idle = Rc::new(Cell::new(0_u64));
    let report = Rc::new(RefCell::new(None::<(u64, u64, u64)>));

    let done_for_stats = Rc::clone(&done);
    let armed_for_stats = Rc::clone(&armed);
    let start_for_stats = Rc::clone(&window_start);
    let count_for_stats = Rc::clone(&frames_during_idle);
    let report_for_stats = Rc::clone(&report);
    let result = App::window("rust-ui perf - idle", Size::new(800.0, 600.0))
        .on_frame_stats(move |stats, handle| {
            if !armed_for_stats.get() {
                // First frame: schedule the end timer and request one more
                // frame so the tree publishes the timer as next_wakeup and
                // the platform arms its wakeup. Pending timers do not mark
                // the tree dirty on their own.
                armed_for_stats.set(true);
                start_for_stats.set(Some(Instant::now() + settle));
                let done = Rc::clone(&done_for_stats);
                let deadline = handle.now() + settle + Duration::from_secs(seconds);
                handle.schedule_at(deadline, move || done.set(true));
                handle.request_frame();
                return true;
            }
            if done_for_stats.get() {
                *report_for_stats.borrow_mut() =
                    Some((stats.index, count_for_stats.get(), stats.wakeups));
                return false;
            }
            if start_for_stats
                .get()
                .is_some_and(|start| Instant::now() >= start)
            {
                count_for_stats.set(count_for_stats.get() + 1);
            }
            true
        })
        .run({
            let handle_slot = Rc::clone(&handle_slot);
            move || app_view(handle_slot)
        });
    if let Err(error) = result {
        eprintln!("perf idle failed: {error}");
        return ExitCode::FAILURE;
    }
    let Some((frames_total, during_idle, wakeups)) = *report.borrow() else {
        eprintln!("perf idle ended without the end timer firing");
        return ExitCode::FAILURE;
    };
    println!(
        "{{\"mode\":\"idle\",\"seconds\":{seconds},\"settle_seconds\":{},\"frames_total\":{frames_total},\"frames_during_idle\":{during_idle},\"wakeups_total\":{wakeups}}}",
        settle.as_secs()
    );
    ExitCode::SUCCESS
}

fn run_startup(process_start: Instant) -> ExitCode {
    let handle_slot = Rc::new(RefCell::new(None::<VirtualListHandle>));
    let result = App::window("rust-ui perf - startup", Size::new(800.0, 600.0))
        .on_frame_stats(move |stats, _handle| {
            if stats.index == 1 {
                println!(
                    "{{\"mode\":\"startup\",\"rows\":{ROW_COUNT},\"startup_ms\":{:.3},\"first_frame_work_ms\":{:.3}}}",
                    ms(process_start.elapsed()),
                    ms(stats.work),
                );
            }
            false
        })
        .run({
            let handle_slot = Rc::clone(&handle_slot);
            move || app_view(handle_slot)
        });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("perf startup failed: {error}");
            ExitCode::FAILURE
        }
    }
}
