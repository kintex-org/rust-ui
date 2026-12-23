//! Benchmark counterpart to `bench/perf` (legacy modes) and `bench/bench-rui`
//! (shell modes), built with Tauri 2 + React.
//!
//! The mode and its numeric parameters are parsed here in `main` from the
//! first command-line argument or the `PERF_MODE` environment variable (with
//! `PERF_FRAMES`, `PERF_SECONDS`, `PERF_ROUNDS`, `PERF_CYCLES`,
//! `PERF_SWITCHES` and `PERF_DIALOGS` or the second argument for the primary
//! numeric parameter) and injected into the page with an initialization
//! script, so the frontend knows the mode synchronously before the first
//! render. The window is created here in `setup` (800x600, title per mode)
//! instead of via `tauri.conf.json` for that reason.
//!
//! The frontend drives the measurement and hands the finished JSON line back
//! over a command, which prints it on stdout and exits — the same output
//! contract as the rust-ui side. Memory mode additionally prints marker lines
//! over `print_marker` (without exiting) so the runner can attribute the
//! externally sampled RSS to each phase.

use std::io::Write;
use std::sync::OnceLock;
use std::time::Instant;

use tauri::{WebviewUrl, WebviewWindowBuilder};

static PROCESS_START: OnceLock<Instant> = OnceLock::new();

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct LaunchConfig {
    mode: String,
    frames: u64,
    seconds: u64,
    rounds: u64,
    cycles: u64,
    switches: u64,
    dialogs: u64,
}

/// Reads a numeric parameter from the second argument or the environment
/// variable `env`, falling back to `default` — same contract as the rust-ui
/// side.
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

#[tauri::command]
fn report_startup(app: tauri::AppHandle, first_frame_work_ms: f64) {
    let startup_ms = PROCESS_START
        .get()
        .map(|start| start.elapsed().as_secs_f64() * 1000.0)
        .unwrap_or(0.0);
    println!(
        "{{\"mode\":\"startup\",\"rows\":10000,\"startup_ms\":{:.3},\"first_frame_work_ms\":{:.3}}}",
        startup_ms, first_frame_work_ms
    );
    let _ = std::io::stdout().flush();
    app.exit(0);
}

#[tauri::command]
fn print_result(app: tauri::AppHandle, line: String) {
    println!("{line}");
    let _ = std::io::stdout().flush();
    app.exit(0);
}

#[tauri::command]
fn print_marker(line: String) {
    println!("{line}");
    let _ = std::io::stdout().flush();
}

fn main() {
    let _ = PROCESS_START.set(Instant::now());
    let mode = std::env::args()
        .nth(1)
        .or_else(|| std::env::var("PERF_MODE").ok())
        .unwrap_or_else(|| String::from("scroll"));
    let config = LaunchConfig {
        frames: param("PERF_FRAMES", 240),
        // Animation defaults to 2 s, the legacy idle mode to 5 s.
        seconds: param("PERF_SECONDS", if mode == "animation" { 2 } else { 5 }),
        // Filter defaults to 5 rounds, screen switching to 50.
        rounds: param("PERF_ROUNDS", if mode == "filter" { 5 } else { 50 }),
        cycles: param("PERF_CYCLES", 100),
        switches: param("PERF_SWITCHES", 200),
        dialogs: env_param("PERF_DIALOGS", 1000),
        mode: mode.clone(),
    };
    let script = format!(
        "window.__BENCH_CONFIG__ = {};",
        serde_json::to_string(&config).expect("launch config json")
    );
    let title = format!("tauri-react perf - {mode}");

    tauri::Builder::default()
        .setup(move |app| {
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title(&title)
                .inner_size(800.0, 600.0)
                .initialization_script(&script)
                .build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![report_startup, print_result, print_marker])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
