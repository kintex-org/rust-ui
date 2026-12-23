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
//! - `spinner [frames]` — turns one small ring beside `PERF_CARDS` static
//!   cards (default 64, 0 for the ring alone) for `frames` frames (default
//!   600, or `PERF_FRAMES`) after 60 warmup frames, and prints the frame
//!   rate, the time per frame for tree update, planning, upload, waiting for
//!   the drawable, and submission, plus the CPU and GPU time of the process.
//!   CPU time comes from `ps`, GPU time from `ioreg` (macOS only; `null`
//!   elsewhere).
//! - `watch [seconds]` — turns the spinner beside the static cards for
//!   `seconds` seconds (default 20, or `PERF_SECONDS`) and prints once per
//!   second how many frames ran, how often a 100 ms timer fired, and the CPU
//!   and GPU time. Hide, minimize, or cover the window meanwhile to see what
//!   it costs then.
//!
//! Run with `cargo run --release -p perf -- <mode>`. A window and a GPU
//! adapter are required.

use std::cell::{Cell, RefCell};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant};

use perf::{CARD_COUNT, ROW_COUNT, app_view, spinner_view};
use rui::app::{App, FrameStats};
use rui::geom::Size;
use rui::primitives::virtual_list::{ScrollAlign, VirtualListHandle};
use rui::tree::TreeHandle;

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
        "spinner" => run_spinner(),
        "watch" => run_watch(),
        other => {
            eprintln!(
                "unknown mode `{other}`; expected `scroll`, `idle`, `startup`, `spinner`, or `watch`"
            );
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

/// Phase times of one spinner frame in milliseconds.
#[derive(Clone, Copy, Default)]
struct SpinnerSample {
    interval: f64,
    tree: f64,
    plan: f64,
    upload: f64,
    acquire: f64,
    submit: f64,
}

/// CPU time of this process in milliseconds, read through `ps`.
fn cpu_time_ms() -> Option<f64> {
    let output = std::process::Command::new("ps")
        .args(["-o", "cputime=", "-p", &std::process::id().to_string()])
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let seconds = text.trim().split(':').try_fold(0.0, |total, part| {
        part.parse::<f64>().ok().map(|part| total * 60.0 + part)
    })?;
    Some(seconds * 1000.0)
}

/// GPU time in milliseconds the driver accounts to clients whose creator
/// line contains `needle`, read from the macOS I/O registry.
fn gpu_time_ms(needle: &str) -> Option<f64> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let output = std::process::Command::new("ioreg")
        .args(["-r", "-c", "AGXDeviceUserClient", "-d", "1"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let mut total = 0_u64;
    for client in text.split("+-o ") {
        if !client.contains(needle) {
            continue;
        }
        for value in client.split("\"accumulatedGPUTime\"=").skip(1) {
            let digits: String = value.chars().take_while(char::is_ascii_digit).collect();
            total += digits.parse::<u64>().unwrap_or(0);
        }
    }
    Some(total as f64 / 1_000_000.0)
}

/// Reads CPU time, own GPU time, and window server GPU time.
fn usage() -> [Option<f64>; 3] {
    [
        cpu_time_ms(),
        gpu_time_ms(&format!("\"pid {},", std::process::id())),
        gpu_time_ms("WindowServer\""),
    ]
}

fn run_spinner() -> ExitCode {
    const WARMUP: u64 = 60;
    let frames = param("PERF_FRAMES", 600).max(2);
    let cards = std::env::var("PERF_CARDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(CARD_COUNT);
    let last_stats = Rc::new(Cell::new(None::<FrameStats>));
    let samples = Rc::new(RefCell::new(Vec::<SpinnerSample>::new()));
    let start = Rc::new(Cell::new(None::<(Instant, [Option<f64>; 3])>));
    let end = Rc::new(Cell::new(None::<(Instant, [Option<f64>; 3])>));

    let stats_slot = Rc::clone(&last_stats);
    let stats_end = Rc::clone(&end);
    let (samples_slot, start_slot, end_slot) =
        (Rc::clone(&samples), Rc::clone(&start), Rc::clone(&end));
    let result = App::window("rust-ui perf - spinner", Size::new(1200.0, 800.0))
        .on_frame_stats(move |stats, _handle| {
            stats_slot.set(Some(stats));
            stats_end.get().is_none()
        })
        .on_frame(move |renderer, _handle, _elapsed| {
            let Some(stats) = last_stats.get() else {
                return;
            };
            if stats.index == WARMUP {
                start_slot.set(Some((Instant::now(), usage())));
            }
            // The frame after the usage snapshot carries its delay.
            if stats.index <= WARMUP + 1 || end_slot.get().is_some() {
                return;
            }
            let timings = renderer.frame_timings();
            let render = timings.plan + timings.upload + timings.acquire + timings.submit;
            samples_slot.borrow_mut().push(SpinnerSample {
                interval: ms(stats.interval),
                tree: ms(stats.work.saturating_sub(render)),
                plan: ms(timings.plan),
                upload: ms(timings.upload),
                acquire: ms(timings.acquire),
                submit: ms(timings.submit),
            });
            if samples_slot.borrow().len() as u64 >= frames {
                end_slot.set(Some((Instant::now(), usage())));
            }
        })
        .run(move || spinner_view(cards));
    if let Err(error) = result {
        eprintln!("perf spinner failed: {error}");
        return ExitCode::FAILURE;
    }
    let (Some((from, before)), Some((to, after))) = (start.get(), end.get()) else {
        eprintln!("perf spinner ended before all frames were measured");
        return ExitCode::FAILURE;
    };
    let samples = samples.borrow();
    let phase = |pick: fn(&SpinnerSample) -> f64| {
        let summary = summarize(&samples.iter().map(pick).collect::<Vec<_>>());
        format!(
            "{{\"mean\":{:.3},\"p95\":{:.3}}}",
            summary.mean, summary.p95
        )
    };
    let elapsed = ms(to - from);
    let used = |index: usize| match (before[index], after[index]) {
        (Some(before), Some(after)) => format!("{:.2}", (after - before) / elapsed * 100.0),
        _ => String::from("null"),
    };
    println!(
        "{{\"mode\":\"spinner\",\"cards\":{cards},\"frames\":{},\"fps\":{:.1},\
         \"interval_ms\":{},\"tree_ms\":{},\"plan_ms\":{},\"upload_ms\":{},\
         \"acquire_ms\":{},\"submit_ms\":{},\
         \"cpu_percent\":{},\"gpu_percent\":{},\"window_server_gpu_percent\":{}}}",
        samples.len(),
        1000.0
            / summarize(
                &samples
                    .iter()
                    .map(|sample| sample.interval)
                    .collect::<Vec<_>>()
            )
            .mean,
        phase(|sample| sample.interval),
        phase(|sample| sample.tree),
        phase(|sample| sample.plan),
        phase(|sample| sample.upload),
        phase(|sample| sample.acquire),
        phase(|sample| sample.submit),
        used(0),
        used(1),
        used(2),
    );
    ExitCode::SUCCESS
}

/// Counts of the current second, shared by the timer and frame handler.
#[derive(Default)]
struct Watch {
    frames: Cell<u64>,
    ticks: Cell<u64>,
    seconds: Cell<u64>,
}

/// Fires every 100 ms and prints the counts of every full second.
fn watch_tick(handle: TreeHandle, watch: Rc<Watch>, mut before: [Option<f64>; 3], limit: u64) {
    watch.ticks.set(watch.ticks.get() + 1);
    if watch.ticks.get() == 10 {
        let after = usage();
        let used = |index: usize| match (before[index], after[index]) {
            (Some(before), Some(after)) => format!("{:.1}", after - before),
            _ => String::from("null"),
        };
        watch.seconds.set(watch.seconds.get() + 1);
        println!(
            "{{\"mode\":\"watch\",\"second\":{},\"frames\":{},\"cpu_ms\":{},\"gpu_ms\":{}}}",
            watch.seconds.get(),
            watch.frames.replace(0),
            used(0),
            used(1),
        );
        watch.ticks.set(0);
        before = after;
    }
    if watch.seconds.get() >= limit {
        // The frame handler ends the run in the next frame.
        handle.request_frame();
        return;
    }
    let next = handle.clone();
    handle.schedule_at(handle.now() + Duration::from_millis(100), move || {
        watch_tick(next, watch, before, limit);
    });
}

fn run_watch() -> ExitCode {
    let limit = param("PERF_SECONDS", 20).max(1);
    let watch = Rc::new(Watch::default());
    let result = App::window("rust-ui perf - watch", Size::new(1200.0, 800.0))
        .on_frame_stats(move |stats, handle| {
            watch.frames.set(watch.frames.get() + 1);
            if stats.index == 1 {
                watch_tick(handle.clone(), Rc::clone(&watch), usage(), limit);
            }
            watch.seconds.get() < limit
        })
        .run(|| spinner_view(CARD_COUNT));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("perf watch failed: {error}");
            ExitCode::FAILURE
        }
    }
}
