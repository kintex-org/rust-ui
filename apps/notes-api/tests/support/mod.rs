//! Shared helpers for the notes-api headless tests.
//!
//! The harness wires an [`AppState`] to a [`FakeApi`] through a capturing
//! [`BlockingRunner`]: no job runs until the test runs it, so every test
//! controls exactly when a response reaches the UI. No threads, no network,
//! no wall-clock sleeps.
//!
//! Each test target compiles this module on its own and uses a different
//! subset of the helpers.
#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use notes_api::worker::BlockingRunner;
use notes_api::{AppState, FakeApi, app_view};
use rui::Size;
use rui::events::Modifiers;
use rui::test::HeadlessApp;

/// The logical width of the test window.
pub const WIDTH: f32 = 1024.0;
/// The logical height of the test window.
pub const HEIGHT: f32 = 700.0;

/// The captured jobs of a test runner.
pub type JobQueue = Rc<RefCell<Vec<Box<dyn FnOnce() + Send>>>>;

/// The app state, the fake API, and the captured jobs of one test.
pub struct Harness {
    /// The application state under test.
    pub state: AppState,
    /// The scripted fake API.
    pub fake: FakeApi,
    jobs: JobQueue,
}

impl Harness {
    /// Runs the oldest captured job (the first request started).
    pub fn run_oldest_job(&self) {
        let job = {
            let mut jobs = self.jobs.borrow_mut();
            if jobs.is_empty() {
                panic!("no captured job to run");
            }
            jobs.remove(0)
        };
        job();
    }

    /// Runs the newest captured job (the last request started).
    pub fn run_newest_job(&self) {
        let job = {
            let mut jobs = self.jobs.borrow_mut();
            jobs.pop().expect("no captured job to run")
        };
        job();
    }

    /// Runs every captured job in start order.
    pub fn run_all_jobs(&self) {
        loop {
            let job = {
                let mut jobs = self.jobs.borrow_mut();
                if jobs.is_empty() {
                    break;
                }
                jobs.remove(0)
            };
            job();
        }
    }

    /// How many jobs wait to be run.
    pub fn pending_jobs(&self) -> usize {
        self.jobs.borrow().len()
    }
}

/// Creates a harness whose jobs wait for the test to run them.
pub fn harness() -> Harness {
    let fake = FakeApi::new();
    let jobs: JobQueue = Rc::new(RefCell::new(Vec::new()));
    let captured = jobs.clone();
    let runner: BlockingRunner = Rc::new(move |job| captured.borrow_mut().push(job));
    let state = AppState::with_runner(Arc::new(fake.clone()), runner);
    Harness { state, fake, jobs }
}

/// Creates a headless app around the state, or returns `None` when no wgpu
/// adapter is available (unless `CI` or `RUI_REQUIRE_GPU` force one).
pub fn app(state: &AppState) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(WIDTH, HEIGHT), 1.0, app_view(state.clone())) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("notes-api headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless test: {error}");
            None
        }
    }
}

/// The modifiers that mean "command" on the test host: Cmd on macOS, Ctrl
/// elsewhere.
#[allow(dead_code)] // used by the interaction test target only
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
