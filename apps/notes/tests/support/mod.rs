//! Fixed notes and a headless window for the interaction tests.

#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use notes::{AppState, BlockingRunner, MemoryFs, app_view};
use rui::geom::Size;
use rui::test::{HeadlessApp, Query, TestError};

pub const WIDTH: f32 = 1180.0;
pub const HEIGHT: f32 = 760.0;

pub const WELCOME: &str = "# Welcome\n\nThese notes are plain files. Start with the [[Project plan]] or jot down an idea.\n\n## This week\n\n- [x] Pick a folder\n- [ ] Write the plan\n- [ ] Book the room for Thursday\n\n> Small steps, written down.\n\nSee [[Ideas]] for later.\n";

pub fn sample() -> MemoryFs {
    MemoryFs::new("Field notes")
        .with_file("Welcome.md", WELCOME)
        .with_file("Ideas.md", "# Ideas\n\nA reading list, a garden plan.\n")
        .with_file(
            "work/Project plan.md",
            "# Project plan\n\nBack to [[Welcome]].\n\n| Step | Owner |\n| --- | --- |\n| Draft | Zoë |\n",
        )
        .with_file("work/Meeting notes.md", "# Meeting\n\nAgreed on the Welcome text.\n")
        .with_file("journal/2026-12-01.md", "Cold morning. Über den Wolken.\n")
}

/// A headless window on the given files, with work done in place.
pub fn open(fs: MemoryFs) -> (HeadlessApp, AppState) {
    let runner: BlockingRunner = Rc::new(|job| job());
    open_with(fs, runner, false)
}

pub fn open_with(fs: MemoryFs, runner: BlockingRunner, dark: bool) -> (HeadlessApp, AppState) {
    let state = AppState::new(runner, None);
    assert!(state.open(Arc::new(fs)));
    let size = Size::new(WIDTH, HEIGHT);
    let mut app = if dark {
        HeadlessApp::new_with_dark_mode(size, 1.0, app_view(state.clone()), true)
    } else {
        HeadlessApp::new(size, 1.0, app_view(state.clone()))
    }
    .expect("headless app");
    settle(&mut app);
    (app, state)
}

type Job = Box<dyn FnOnce() + Send>;

/// Jobs a test runs when it chooses to.
#[derive(Clone, Default)]
pub struct Jobs(Rc<RefCell<Vec<Job>>>);

impl Jobs {
    pub fn runner(&self) -> BlockingRunner {
        let jobs = self.clone();
        Rc::new(move |job| jobs.0.borrow_mut().push(job))
    }

    pub fn run(&self, app: &mut HeadlessApp) {
        loop {
            let jobs: Vec<_> = self.0.borrow_mut().drain(..).collect();
            if jobs.is_empty() {
                break;
            }
            for job in jobs {
                job();
            }
            settle(app);
        }
    }

    pub fn len(&self) -> usize {
        self.0.borrow().len()
    }
}

/// Lets timers, replies and animations finish.
pub fn settle(app: &mut HeadlessApp) {
    for _ in 0..4 {
        app.advance_time(Duration::from_millis(300)).expect("time");
    }
}

pub fn tree_row(name: &str) -> Query {
    Query::by_role(rui::AccessRole::TreeItem).name(name)
}

pub fn click(app: &mut HeadlessApp, query: Query) -> Result<(), TestError> {
    app.click(query)?;
    settle(app);
    Ok(())
}

/// The visible text inside the element with `test_id`.
pub fn text_of(app: &mut HeadlessApp, test_id: &str) -> Result<String, TestError> {
    let bounds = app.query_one(&Query::by_test_id(test_id))?.bounds;
    let inside = |point: rui::geom::Point| {
        point.x >= bounds.origin.x
            && point.x <= bounds.origin.x + bounds.size.width
            && point.y >= bounds.origin.y
            && point.y <= bounds.origin.y + bounds.size.height
    };
    let all = app.query(&Query::by_role(rui::AccessRole::StaticText))?;
    Ok(all
        .into_iter()
        .filter(|element| inside(element.center()))
        .filter_map(|element| element.text)
        .collect())
}
