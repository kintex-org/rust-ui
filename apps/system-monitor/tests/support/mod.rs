//! Fixed data and a headless window for the interface tests.
//!
//! The state gets invented readings and records the commands it would send, so
//! no test samples the machine, signals a process or waits on a clock.
//!
//! Each test target compiles this module on its own and uses a different
//! subset of the helpers.
#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use rui::Size;
use rui::events::Modifiers;
use rui::test::HeadlessApp;
use system_monitor::sample::{Memory, Process, ProcessInfo, ProcessKey, ProcessState, Reading};
use system_monitor::worker::{Command, Update};
use system_monitor::{AppState, app_view};

/// The logical width of the test window.
pub const WIDTH: f32 = 1180.0;
/// The logical height of the test window.
pub const HEIGHT: f32 = 760.0;

const GIB: u64 = 1024 * 1024 * 1024;
const MIB: u64 = 1024 * 1024;
const NOW: u64 = 1_766_000_000;

/// The state of one test and what it asked the sampling thread to do.
pub struct Harness {
    pub state: AppState,
    sent: Rc<RefCell<Vec<Command>>>,
}

impl Harness {
    /// The commands since the last call.
    pub fn take_commands(&self) -> Vec<Command> {
        std::mem::take(&mut self.sent.borrow_mut())
    }
}

/// A state without any reading.
pub fn harness() -> Harness {
    let sent = Rc::new(RefCell::new(Vec::new()));
    let capture = Rc::clone(&sent);
    let state = AppState::new(move |command| capture.borrow_mut().push(command));
    Harness { state, sent }
}

/// A state that already saw the last five minutes of an invented machine.
pub fn filled() -> Harness {
    let harness = harness();
    for step in 0..=150 {
        harness.state.apply(reading(step));
    }
    harness.take_commands();
    harness
}

/// pid, parent, name, user, CPU percent, memory in MiB, CPU seconds.
type Entry = (u32, u32, &'static str, &'static str, f32, u64, u64);

const PROCESSES: [Entry; 24] = [
    (1, 0, "launchd", "root", 0.1, 21, 912),
    (88, 1, "logd", "root", 0.4, 64, 1_204),
    (131, 1, "WindowServer", "_windowserver", 14.2, 912, 18_240),
    (402, 1, "Terminal", "alex", 1.3, 148, 322),
    (417, 402, "zsh", "alex", 0.0, 6, 2),
    (512, 417, "cargo", "alex", 3.8, 188, 41),
    (530, 512, "rustc", "alex", 187.4, 1_643, 212),
    (531, 512, "rustc", "alex", 96.0, 1_102, 133),
    (532, 512, "rustc", "alex", 71.5, 874, 98),
    (640, 1, "Browser", "alex", 8.9, 1_281, 4_820),
    (
        655,
        640,
        "Browser Helper (Renderer)",
        "alex",
        22.6,
        742,
        1_930,
    ),
    (656, 640, "Browser Helper (GPU)", "alex", 5.1, 318, 2_410),
    (657, 640, "Browser Helper (Renderer)", "alex", 0.7, 402, 210),
    (701, 1, "Editor", "alex", 6.4, 958, 2_002),
    (702, 701, "rust-analyzer", "alex", 12.7, 2_215, 1_377),
    (810, 1, "Music", "alex", 2.2, 231, 640),
    (820, 1, "Mail", "alex", 0.3, 364, 188),
    (900, 1, "backupd", "root", 9.8, 112, 75),
    (901, 1, "mds_stores", "root", 4.6, 205, 3_301),
    (955, 417, "sleep", "alex", 0.0, 1, 0),
    (970, 417, "vim", "alex", 0.0, 24, 1),
    (988, 402, "old-job", "alex", 0.0, 0, 0),
    (1204, 1, "Photos", "alex", 0.0, 176, 44),
    (1302, 1, "system-monitor", "alex", 0.9, 96, 7),
];

/// The invented processes of one reading.
pub fn processes() -> Vec<Process> {
    PROCESSES
        .iter()
        .map(|&(pid, parent, name, user, cpu, memory, time)| Process {
            info: ProcessInfo {
                key: ProcessKey {
                    pid,
                    start: u64::from(pid),
                },
                parent,
                user: user.to_string(),
                name: name.to_string(),
                path: format!("/usr/local/bin/{name}"),
                state: match name {
                    "old-job" => ProcessState::Zombie,
                    "vim" => ProcessState::Stopped,
                    "rustc" => ProcessState::Running,
                    _ => ProcessState::Sleeping,
                },
                memory: memory * MIB,
                cpu_time: Duration::from_secs(time),
                threads: Some(pid % 17 + 1),
                // Children start after their parents.
                started: Some(NOW - 7_200 + u64::from(pid)),
            },
            cpu: Some(cpu),
        })
        .collect()
}

/// The reading of one two-second step, with smooth made-up curves.
pub fn reading(step: u32) -> Update {
    let t = f64::from(step);
    let burst = if (60..85).contains(&step) { 34.0 } else { 0.0 };
    let cpu = 24.0 + 11.0 * (t / 9.0).sin() + 5.0 * (t / 2.3).sin() + burst;
    let memory = 17.2 + 2.4 * (t / 41.0).sin() + if step > 100 { 1.6 } else { 0.0 };
    let load = 4.1 + 1.8 * (t / 23.0).sin() + burst / 8.0;
    Update::Reading(Box::new(Reading {
        at: Duration::from_secs(u64::from(step) * 2),
        gap: false,
        cpu: (step > 0).then_some(cpu as f32),
        memory: Memory {
            total: 32 * GIB,
            used: (memory * GIB as f64) as u64,
            swap_total: 2 * GIB,
            swap_used: 512 * MIB,
        },
        load: Some([load, load * 0.9, load * 0.8]),
        cores: 12,
        now: NOW,
        booted: Some(NOW - 3 * 86_400 - 4 * 3_600),
        processes: processes(),
    }))
}

/// Creates a headless window around the state, or returns `None` when no wgpu
/// adapter is available (unless `CI` or `RUI_REQUIRE_GPU` force one).
pub fn app(state: &AppState) -> Option<HeadlessApp> {
    app_sized(state, Size::new(WIDTH, HEIGHT), 1.0)
}

/// Like [`app`], at a chosen size and scale.
pub fn app_sized(state: &AppState, size: Size, scale: f32) -> Option<HeadlessApp> {
    match HeadlessApp::new(size, scale, app_view(state.clone())) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("system-monitor headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless test: {error}");
            None
        }
    }
}

/// The modifiers that mean "command" on the test host: Cmd on macOS, Ctrl
/// elsewhere.
pub fn command_modifiers() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers {
            meta: true,
            ..Modifiers::NONE
        }
    } else {
        Modifiers {
            control: true,
            ..Modifiers::NONE
        }
    }
}

/// Runs frames until the window is idle.
pub fn settle(app: &mut HeadlessApp) {
    app.advance_time(Duration::ZERO).expect("frame");
    app.advance_time(Duration::from_millis(600))
        .expect("frames");
}
