//! Native entry point for the agent-desktop reference app.
//!
//! Run with `cargo run -p agent-desktop`. Pass `--scenario` (or set
//! `RUI_SCENARIO=1`) to start the deterministic 1,000-message streaming chat
//! scenario: the long Markdown answer streams in on the tree clock. Set
//! `RUI_SMOKE_FRAMES=5` to close the window automatically after five drawn
//! frames (smoke run).

use std::cell::Cell;
use std::rc::Rc;

use agent_desktop::scenario::{ScenarioSession, schedule_demo};
use agent_desktop::{AppState, app_view};
use rui::app::App;
use rui::{Size, WindowOptions};

fn main() -> Result<(), rui::PlatformError> {
    let mut options = WindowOptions::new("Agent-Desktop", Size::new(1080.0, 720.0));
    options.min_size = Some(Size::new(720.0, 480.0));
    let scenario = std::env::args().any(|arg| arg == "--scenario")
        || std::env::var_os("RUI_SCENARIO").is_some();
    if scenario {
        let session = ScenarioSession::long();
        let scheduled = Rc::new(Cell::new(false));
        let scheduled_for_frame = Rc::clone(&scheduled);
        let session_for_frame = session.clone();
        let session_for_view = session.clone();
        App::new(options)
            .on_frame(move |_renderer, handle, _elapsed| {
                if !scheduled_for_frame.replace(true) {
                    schedule_demo(&session_for_frame, handle);
                    handle.request_frame();
                }
            })
            .run(move || agent_desktop::scenario::app_view(session_for_view))
    } else {
        App::new(options).run(|| app_view(AppState::new()))
    }
}
