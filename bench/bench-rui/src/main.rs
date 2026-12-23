//! Native entry point for the benchmark app.
//!
//! Opens the app shell (sidebar with the four screens list, form, dashboard
//! and detail, plus modal dialog and animation overlay) and runs one
//! measurement mode, selected by the first command-line argument or the
//! `PERF_MODE` environment variable. Every mode drives the app state
//! programmatically from the frame-stats handler and prints one JSON line on
//! stdout when done:
//!
//! - `switch [rounds]` — cycles through the four screens (default 50 rounds
//!   of all four) and measures the time from the screen change to the first
//!   frame painted with the new screen, per target screen and overall.
//! - `mount-unmount [cycles]` — opens and closes the modal dialog (default
//!   100 cycles) and measures the time until each is painted.
//! - `typing` — types 500 characters into the form's controlled input, one
//!   per frame, and measures the latency from the value update to the next
//!   painted frame.
//! - `filter [rounds]` — filters the 10,000-row list by the ten growing
//!   prefixes of `row 123456` (default 5 rounds) and measures the time from
//!   the query update to the painted result.
//! - `animation [seconds]` — runs the opacity/transform transition of the
//!   100 overlay boxes (default 2 s) and reports frame-interval statistics
//!   and dropped frames (intervals above 1.5 times the refresh interval,
//!   estimated as the p25 of the collected intervals).
//! - `memory [switches]` — prints marker lines after startup (3 s settle),
//!   after 200 screen switches and after 1000 dialog open/close cycles
//!   (default; `PERF_DIALOGS`) so the runner can attribute the externally
//!   sampled RSS to each phase, plus a final JSON line with the latency
//!   statistics of the switches and dialog cycles.
//!
//! "Painted" is measured as the first frame-stats callback after the state
//! change, which runs after the render submission of that frame. The React
//! counterpart measures via double requestAnimationFrame after the state
//! update, which includes roughly one extra display interval; see
//! docs/content/5.reference/benchmark-tauri-react.md.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::Write;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant};

use bench_rui::{
    ANIM_BOX_COUNT, BenchState, DIALOG_ROWS, FILTER_QUERY, Screen, app_view, filter_steps,
    typing_text,
};
use rui::app::{App, FrameStats};
use rui::geom::Size;
use rui::tree::TreeHandle;

fn main() -> ExitCode {
    let mode = std::env::args()
        .nth(1)
        .or_else(|| std::env::var("PERF_MODE").ok())
        .unwrap_or_else(|| String::from("switch"));
    match mode.as_str() {
        "switch" => run_switch(),
        "mount-unmount" => run_mount_unmount(),
        "typing" => run_typing(),
        "filter" => run_filter(),
        "animation" => run_animation(),
        "memory" => run_memory(),
        other => {
            eprintln!(
                "unknown mode `{other}`; expected switch, mount-unmount, typing, filter, animation, or memory"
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

/// Reads a numeric parameter from the environment variable `env` only.
fn env_param(env: &str, default: u64) -> u64 {
    std::env::var(env)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// Summary of samples: mean plus nearest-rank percentiles.
struct Summary {
    mean: f64,
    p50: f64,
    p95: f64,
    p99: f64,
    max: f64,
}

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
        p50: percentile(&sorted, 0.50),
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

/// The JSON object of a summary, matching the React counterpart.
fn stats_json(summary: &Summary) -> String {
    format!(
        "{{\"mean\":{:.3},\"p50\":{:.3},\"p95\":{:.3},\"p99\":{:.3},\"max\":{:.3}}}",
        summary.mean, summary.p50, summary.p95, summary.p99, summary.max
    )
}

/// Prints one JSON line and flushes stdout so the runner sees it immediately.
fn print_line(line: String) {
    println!("{line}");
    let _ = std::io::stdout().flush();
}

/// Prints a memory-mode phase marker for the runner's RSS attribution.
fn print_mark(mark: &str) {
    print_line(format!("{{\"mode\":\"memory\",\"mark\":\"{mark}\"}}"));
}

/// Runs the app window with the given title, state and frame-stats driver.
fn run_with(
    title: &str,
    state: BenchState,
    driver: impl FnMut(FrameStats, &TreeHandle) -> bool + 'static,
) -> ExitCode {
    let result = App::window(title, Size::new(800.0, 600.0))
        .on_frame_stats(driver)
        .run(move || app_view(state));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("bench-rui failed: {error}");
            ExitCode::FAILURE
        }
    }
}

struct SwitchDriver {
    state: BenchState,
    frame: u64,
    next_index: usize,
    pending: Option<(Instant, Screen)>,
    switches_done: u64,
    overall: Vec<f64>,
    per_screen: HashMap<&'static str, Vec<f64>>,
    printed: bool,
}

fn run_switch() -> ExitCode {
    let rounds = param("PERF_ROUNDS", 50).max(1);
    let state = BenchState::new(Screen::List);
    let driver = Rc::new(RefCell::new(SwitchDriver {
        state: state.clone(),
        frame: 0,
        next_index: 1,
        pending: None,
        switches_done: 0,
        overall: Vec::new(),
        per_screen: HashMap::new(),
        printed: false,
    }));
    let total = rounds * Screen::ALL.len() as u64;
    run_with(
        "rust-ui bench - switch",
        state,
        move |_stats: FrameStats, handle: &TreeHandle| {
            let mut d = driver.borrow_mut();
            d.frame += 1;
            // The first two frames mount the initial window; they are warmup.
            if d.frame <= 2 {
                // Keep the loop alive through the warmup frames; an idle
                // tree would not render further frames on its own.
                handle.request_frame();
                return true;
            }
            if let Some((start, target)) = d.pending.take() {
                let latency = ms(Instant::now() - start);
                d.overall.push(latency);
                d.per_screen.entry(target.key()).or_default().push(latency);
                d.switches_done += 1;
            }
            if d.switches_done >= total {
                if !d.printed {
                    d.printed = true;
                    let mut per_screen = String::new();
                    for (index, screen) in Screen::ALL.iter().enumerate() {
                        if index > 0 {
                            per_screen.push(',');
                        }
                        let samples = d
                            .per_screen
                            .get(screen.key())
                            .map(Vec::as_slice)
                            .unwrap_or(&[]);
                        per_screen.push_str(&format!(
                            "\"{}\":{}",
                            screen.key(),
                            stats_json(&summarize(samples))
                        ));
                    }
                    print_line(format!(
                        "{{\"mode\":\"switch\",\"rounds\":{rounds},\"switches\":{total},\"overall_ms\":{},\"per_screen_ms\":{{{per_screen}}}}}",
                        stats_json(&summarize(&d.overall))
                    ));
                }
                return false;
            }
            let target = Screen::ALL[d.next_index % Screen::ALL.len()];
            d.next_index += 1;
            d.state.screen.set(target);
            handle.request_frame();
            d.pending = Some((Instant::now(), target));
            true
        },
    )
}

struct MountDriver {
    state: BenchState,
    cycles: u64,
    frame: u64,
    open: bool,
    pending: Option<(Instant, &'static str)>,
    cycles_done: u64,
    open_samples: Vec<f64>,
    close_samples: Vec<f64>,
    printed: bool,
}

fn run_mount_unmount() -> ExitCode {
    let cycles = param("PERF_CYCLES", 100).max(1);
    let state = BenchState::new(Screen::List);
    let driver = Rc::new(RefCell::new(MountDriver {
        state: state.clone(),
        cycles,
        frame: 0,
        open: false,
        pending: None,
        cycles_done: 0,
        open_samples: Vec::new(),
        close_samples: Vec::new(),
        printed: false,
    }));
    run_with(
        "rust-ui bench - mount-unmount",
        state,
        move |_stats: FrameStats, handle: &TreeHandle| {
            let mut d = driver.borrow_mut();
            d.frame += 1;
            if d.frame <= 2 {
                // Keep the loop alive through the warmup frames; an idle
                // tree would not render further frames on its own.
                handle.request_frame();
                return true;
            }
            if let Some((start, kind)) = d.pending.take() {
                let latency = ms(Instant::now() - start);
                if kind == "open" {
                    d.open_samples.push(latency);
                } else {
                    d.close_samples.push(latency);
                    d.cycles_done += 1;
                }
            }
            if d.cycles_done >= d.cycles {
                if !d.printed {
                    d.printed = true;
                    print_line(format!(
                        "{{\"mode\":\"mount-unmount\",\"cycles\":{},\"elements\":{},\"open_ms\":{},\"close_ms\":{}}}",
                        d.cycles,
                        2 + DIALOG_ROWS * 3 + 4,
                        stats_json(&summarize(&d.open_samples)),
                        stats_json(&summarize(&d.close_samples))
                    ));
                }
                return false;
            }
            if d.open {
                d.state.dialog_open.set(false);
                d.open = false;
                handle.request_frame();
                d.pending = Some((Instant::now(), "close"));
            } else {
                d.state.dialog_open.set(true);
                d.open = true;
                handle.request_frame();
                d.pending = Some((Instant::now(), "open"));
            }
            true
        },
    )
}

struct TypingDriver {
    state: BenchState,
    chars: Vec<char>,
    index: usize,
    frame: u64,
    pending: Option<Instant>,
    samples: Vec<f64>,
    printed: bool,
}

fn run_typing() -> ExitCode {
    let state = BenchState::new(Screen::Form);
    let chars: Vec<char> = typing_text().chars().collect();
    let total = chars.len();
    let driver = Rc::new(RefCell::new(TypingDriver {
        state: state.clone(),
        chars,
        index: 0,
        frame: 0,
        pending: None,
        samples: Vec::new(),
        printed: false,
    }));
    run_with(
        "rust-ui bench - typing",
        state,
        move |_stats: FrameStats, handle: &TreeHandle| {
            let mut d = driver.borrow_mut();
            d.frame += 1;
            if d.frame <= 2 {
                // Keep the loop alive through the warmup frames; an idle
                // tree would not render further frames on its own.
                handle.request_frame();
                return true;
            }
            if let Some(start) = d.pending.take() {
                d.samples.push(ms(Instant::now() - start));
                d.index += 1;
            }
            if d.index >= d.chars.len() {
                if !d.printed {
                    d.printed = true;
                    print_line(format!(
                        "{{\"mode\":\"typing\",\"chars\":{total},\"latency_ms\":{}}}",
                        stats_json(&summarize(&d.samples))
                    ));
                }
                return false;
            }
            let ch = d.chars[d.index];
            d.state.type_value.update(|value| value.push(ch));
            handle.request_frame();
            d.pending = Some(Instant::now());
            true
        },
    )
}

struct FilterDriver {
    state: BenchState,
    steps: Vec<String>,
    rounds: u64,
    frame: u64,
    round: u64,
    step: usize,
    pending: Option<(Instant, usize)>,
    overall: Vec<f64>,
    per_step: Vec<Vec<f64>>,
    printed: bool,
}

fn run_filter() -> ExitCode {
    let rounds = param("PERF_ROUNDS", 5).max(1);
    let steps = filter_steps();
    let step_count = steps.len();
    let state = BenchState::new(Screen::List);
    let driver = Rc::new(RefCell::new(FilterDriver {
        state: state.clone(),
        steps,
        rounds,
        frame: 0,
        round: 0,
        step: 0,
        pending: None,
        overall: Vec::new(),
        per_step: vec![Vec::new(); step_count],
        printed: false,
    }));
    run_with(
        "rust-ui bench - filter",
        state,
        move |_stats: FrameStats, handle: &TreeHandle| {
            let mut d = driver.borrow_mut();
            d.frame += 1;
            if d.frame <= 2 {
                // Keep the loop alive through the warmup frames; an idle
                // tree would not render further frames on its own.
                handle.request_frame();
                return true;
            }
            if let Some((start, step)) = d.pending.take() {
                let latency = ms(Instant::now() - start);
                d.overall.push(latency);
                d.per_step[step].push(latency);
                d.step += 1;
            }
            if d.step >= d.steps.len() {
                d.round += 1;
                if d.round >= d.rounds {
                    if !d.printed {
                        d.printed = true;
                        let mut per_step = String::new();
                        for (index, samples) in d.per_step.iter().enumerate() {
                            if index > 0 {
                                per_step.push(',');
                            }
                            per_step.push_str(&format!(
                                "\"{}\":{}",
                                index + 1,
                                stats_json(&summarize(samples))
                            ));
                        }
                        print_line(format!(
                            "{{\"mode\":\"filter\",\"rounds\":{},\"steps\":{},\"query\":\"{FILTER_QUERY}\",\"overall_ms\":{},\"per_step_ms\":{{{per_step}}}}}",
                            d.rounds,
                            d.steps.len(),
                            stats_json(&summarize(&d.overall))
                        ));
                    }
                    return false;
                }
                // Reset to the unfiltered list; the next frame paints it and
                // the following frame applies the first step again.
                d.state.query.set(String::new());
                d.step = 0;
                handle.request_frame();
                return true;
            }
            let step = d.step;
            let query = d.steps[step].clone();
            d.state.query.set(query);
            handle.request_frame();
            d.pending = Some((Instant::now(), step));
            true
        },
    )
}

struct AnimationDriver {
    state: BenchState,
    seconds: u64,
    frame: u64,
    phase: u8,
    done: Rc<Cell<bool>>,
    flip_start: Option<Instant>,
    intervals: Vec<f64>,
    printed: bool,
}

fn run_animation() -> ExitCode {
    let seconds = param("PERF_SECONDS", 2).max(1);
    let state = BenchState::new(Screen::Dashboard);
    let done = Rc::new(Cell::new(false));
    let driver = Rc::new(RefCell::new(AnimationDriver {
        state: state.clone(),
        seconds,
        frame: 0,
        phase: 0,
        done: Rc::clone(&done),
        flip_start: None,
        intervals: Vec::new(),
        printed: false,
    }));
    run_with(
        "rust-ui bench - animation",
        state,
        move |stats: FrameStats, handle: &TreeHandle| {
            let mut d = driver.borrow_mut();
            d.frame += 1;
            if d.frame <= 2 {
                // Keep the loop alive through the warmup frames; an idle
                // tree would not render further frames on its own.
                handle.request_frame();
                return true;
            }
            match d.phase {
                // Mount the overlay; the next frame paints it.
                0 => {
                    d.state.anim_overlay.set(true);
                    handle.request_frame();
                    d.phase = 1;
                    true
                }
                // The overlay is painted; flip the transition target and arm
                // the end timer.
                1 => {
                    d.state.anim_on.set(true);
                    d.flip_start = Some(Instant::now());
                    let done = Rc::clone(&d.done);
                    let handle_clone = handle.clone();
                    let deadline = handle.now() + Duration::from_secs(d.seconds);
                    handle.schedule_at(deadline, move || {
                        done.set(true);
                        handle_clone.request_frame();
                    });
                    handle.request_frame();
                    d.phase = 2;
                    true
                }
                // Collect frame intervals until the end timer fires.
                _ => {
                    if d.done.get() {
                        if !d.printed {
                            d.printed = true;
                            let mut sorted = d.intervals.clone();
                            sorted.sort_by(f64::total_cmp);
                            let refresh = if sorted.is_empty() {
                                0.0
                            } else {
                                sorted[(sorted.len() / 4).min(sorted.len() - 1)]
                            };
                            let dropped = d
                                .intervals
                                .iter()
                                .filter(|interval| **interval > 1.5 * refresh)
                                .count();
                            let duration =
                                d.flip_start.map(|start| ms(start.elapsed())).unwrap_or(0.0);
                            print_line(format!(
                                "{{\"mode\":\"animation\",\"elements\":{ANIM_BOX_COUNT},\"seconds\":{},\"duration_ms\":{duration:.3},\"refresh_ms\":{refresh:.3},\"frames\":{},\"dropped_frames\":{dropped},\"interval_ms\":{}}}",
                                d.seconds,
                                d.intervals.len(),
                                stats_json(&summarize(&d.intervals))
                            ));
                        }
                        return false;
                    }
                    d.intervals.push(ms(stats.interval));
                    true
                }
            }
        },
    )
}

#[derive(Clone, Copy)]
enum MemAction {
    Switch,
    DialogOpen,
    DialogClose,
}

struct MemoryDriver {
    state: BenchState,
    frame: u64,
    phase: u8,
    settle_done: Rc<Cell<bool>>,
    switches_total: u64,
    switches_done: u64,
    next_index: usize,
    dialogs_total: u64,
    dialogs_done: u64,
    dialog_open: bool,
    pending: Option<(Instant, MemAction)>,
    switch_samples: Vec<f64>,
    open_samples: Vec<f64>,
    close_samples: Vec<f64>,
}

fn run_memory() -> ExitCode {
    let switches = param("PERF_SWITCHES", 200).max(1);
    let dialogs = env_param("PERF_DIALOGS", 1000).max(1);
    let state = BenchState::new(Screen::List);
    let settle_done = Rc::new(Cell::new(false));
    let driver = Rc::new(RefCell::new(MemoryDriver {
        state: state.clone(),
        frame: 0,
        phase: 0,
        settle_done: Rc::clone(&settle_done),
        switches_total: switches,
        switches_done: 0,
        next_index: 1,
        dialogs_total: dialogs,
        dialogs_done: 0,
        dialog_open: false,
        pending: None,
        switch_samples: Vec::new(),
        open_samples: Vec::new(),
        close_samples: Vec::new(),
    }));
    run_with(
        "rust-ui bench - memory",
        state,
        move |_stats: FrameStats, handle: &TreeHandle| {
            let mut d = driver.borrow_mut();
            d.frame += 1;
            if d.frame == 1 {
                // Arm the 3 s settle timer after the first frame; the timer
                // callback requests the frame that ends the settle phase.
                let done = Rc::clone(&d.settle_done);
                let handle_clone = handle.clone();
                let deadline = handle.now() + Duration::from_secs(3);
                handle.schedule_at(deadline, move || {
                    done.set(true);
                    handle_clone.request_frame();
                });
                handle.request_frame();
                return true;
            }
            if let Some((start, action)) = d.pending.take() {
                let latency = ms(Instant::now() - start);
                match action {
                    MemAction::Switch => {
                        d.switch_samples.push(latency);
                        d.switches_done += 1;
                    }
                    MemAction::DialogOpen => d.open_samples.push(latency),
                    MemAction::DialogClose => {
                        d.close_samples.push(latency);
                        d.dialogs_done += 1;
                    }
                }
            }
            match d.phase {
                0 => {
                    if !d.settle_done.get() {
                        return true;
                    }
                    print_mark("after_startup");
                    d.phase = 1;
                }
                1 => {
                    if d.switches_done >= d.switches_total {
                        print_mark("after_switches");
                        d.phase = 2;
                    }
                }
                _ => {
                    if d.dialogs_done >= d.dialogs_total {
                        print_mark("after_dialogs");
                        print_line(format!(
                            "{{\"mode\":\"memory\",\"switches\":{},\"dialog_cycles\":{},\"switch_ms\":{},\"dialog_open_ms\":{},\"dialog_close_ms\":{}}}",
                            d.switches_total,
                            d.dialogs_total,
                            stats_json(&summarize(&d.switch_samples)),
                            stats_json(&summarize(&d.open_samples)),
                            stats_json(&summarize(&d.close_samples))
                        ));
                        return false;
                    }
                }
            }
            match d.phase {
                1 => {
                    let target = Screen::ALL[d.next_index % Screen::ALL.len()];
                    d.next_index += 1;
                    d.state.screen.set(target);
                    handle.request_frame();
                    d.pending = Some((Instant::now(), MemAction::Switch));
                }
                2 => {
                    if d.dialog_open {
                        d.state.dialog_open.set(false);
                        d.dialog_open = false;
                        handle.request_frame();
                        d.pending = Some((Instant::now(), MemAction::DialogClose));
                    } else {
                        d.state.dialog_open.set(true);
                        d.dialog_open = true;
                        handle.request_frame();
                        d.pending = Some((Instant::now(), MemAction::DialogOpen));
                    }
                }
                _ => return true,
            }
            true
        },
    )
}
