//! Native entry point for the agent-desktop reference app.
//!
//! Run with `cargo run -p agent-desktop`. Set `RUI_SMOKE_FRAMES=5` to close
//! the window automatically after five drawn frames (smoke run).

use agent_desktop::{AppState, app_view};
use rui::app::App;
use rui::{Size, WindowOptions};

fn main() -> Result<(), rui::PlatformError> {
    let mut options = WindowOptions::new("Agent-Desktop", Size::new(1080.0, 720.0));
    options.min_size = Some(Size::new(720.0, 480.0));
    App::new(options).run(|| app_view(AppState::new()))
}
