//! Native entry point for the cube example app.
//!
//! Run with `cargo run -p cube`.

use std::rc::Rc;

use cube::{Cube, cube_view};
use rui::Size;
use rui::app::App;
use rui::render::GpuContext;

fn main() -> Result<(), rui::PlatformError> {
    let context = GpuContext::new()
        .map_err(|error| rui::PlatformError::Other(format!("gpu context: {error}")))?;
    let cube = Rc::new(Cube::new());
    let frame_cube = Rc::clone(&cube);
    App::window("rust-ui - Rotating Cube", Size::new(520.0, 560.0))
        .with_gpu_context(context)
        .on_frame(move |renderer, handle, elapsed| {
            frame_cube.render_frame(renderer, elapsed);
            handle.request_frame();
        })
        .run(move || cube_view(Rc::clone(&cube)))
}
