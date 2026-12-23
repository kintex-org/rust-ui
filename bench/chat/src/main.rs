//! Native entry point of the streaming chat.
//!
//! Run with `cargo run -p chat`: the long Markdown answer of the deterministic
//! 1,000-message scenario streams in on the tree clock. Set
//! `RUI_SMOKE_FRAMES=5` to close the window automatically after five drawn
//! frames (smoke run).

use std::cell::Cell;
use std::rc::Rc;

use chat::scenario::{ScenarioSession, app_view, schedule_demo};
use rui::app::App;
use rui::{Size, WindowOptions};

fn main() -> Result<(), rui::PlatformError> {
    let mut options = WindowOptions::new("Streaming chat", Size::new(1080.0, 720.0));
    options.min_size = Some(Size::new(720.0, 480.0));
    let session = ScenarioSession::long();
    let scheduled = Rc::new(Cell::new(false));
    let session_for_frame = session.clone();
    App::new(options)
        .on_frame(move |_renderer, handle, _elapsed| {
            if !scheduled.replace(true) {
                schedule_demo(&session_for_frame, handle);
                handle.request_frame();
            }
        })
        .run(move || app_view(session))
}
