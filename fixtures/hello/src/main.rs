//! Native entry point for the hello gate app.
//!
//! Run with `cargo run -p hello`.

use hello::hello_view;
use rui::Size;
use rui::app::App;

fn main() -> Result<(), rui::PlatformError> {
    App::window("rust-ui - Hello", Size::new(720.0, 520.0)).run(hello_view)
}
