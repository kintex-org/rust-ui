//! Native entry point for the window foundations story app.
//!
//! Run with `cargo run -p window-story`.

use rui::app::App;
use window_story::{FONT_DATA, FONT_FAMILY, WindowChrome, story_view, window_options};

const USAGE: &str = "usage: window-story [--traffic-light-y <px>]";

fn parse_traffic_light_y(args: &mut impl Iterator<Item = String>) -> Result<f32, String> {
    let mut y = 10.0;
    while let Some(argument) = args.next() {
        if argument == "--traffic-light-y" {
            let value = args
                .next()
                .ok_or_else(|| String::from("--traffic-light-y needs a value"))?;
            y = value
                .parse::<f32>()
                .map_err(|_| format!("invalid traffic light offset `{value}`"))?;
            if !y.is_finite() || y < 0.0 {
                return Err(format!(
                    "traffic light offset must be non-negative: `{value}`"
                ));
            }
        } else {
            return Err(format!("unknown argument `{argument}`"));
        }
    }
    Ok(y)
}

fn platform_chrome() -> WindowChrome {
    if cfg!(target_os = "macos") {
        WindowChrome::MacOs
    } else {
        WindowChrome::Frameless
    }
}

fn main() -> Result<(), rui::PlatformError> {
    let mut args = std::env::args().skip(1);
    let traffic_light_y = match parse_traffic_light_y(&mut args) {
        Ok(y) => y,
        Err(message) => {
            eprintln!("{message}\n{USAGE}");
            return Ok(());
        }
    };
    let chrome = platform_chrome();
    App::new(window_options(chrome, traffic_light_y))
        .with_font(FONT_FAMILY, FONT_DATA)
        .run(move || story_view(chrome))
}
