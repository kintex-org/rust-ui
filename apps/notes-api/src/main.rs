//! Native entry point for the notes-api example app.
//!
//! Run with `cargo run -p notes-api`. By default the app starts a local
//! [`MockServer`] and talks to it through the real [`HttpApi`], so the full
//! network path (worker thread → HTTP → TCP loopback) is exercised. Set
//! `NOTES_API_URL` to point the app at an external server instead; only
//! `http://` URLs are supported, TLS is out of scope for this example. Set
//! `NOTES_API_PORT` to a fixed port for the local mock server (unset or empty
//! keeps a random free port); `NOTES_API_URL` wins when both are set. Set
//! `RUI_SMOKE_FRAMES=5` to close the window automatically after five drawn
//! frames (smoke run).

use std::sync::Arc;
use std::time::Duration;

use notes_api::api::{Api, HttpApi, MockOptions, MockServer};
use notes_api::{AppState, app_view};
use rui::app::App;
use rui::{Size, WindowOptions};

/// Parses the `NOTES_API_PORT` value: unset or empty keeps the random free
/// port (`Ok(None)`), a number selects that port, anything else is an error
/// naming the variable and the value.
fn notes_api_port(value: Option<&str>) -> Result<Option<u16>, String> {
    match value {
        None | Some("") => Ok(None),
        Some(text) => text
            .parse::<u16>()
            .map(Some)
            .map_err(|_| format!("NOTES_API_PORT={text:?} is not a valid port (0-65535)")),
    }
}

/// Builds the API the app talks to: the external server from `NOTES_API_URL`
/// when set, otherwise a fresh local mock server on the port from
/// `NOTES_API_PORT` (random when unset or empty). The returned server must
/// be kept alive for as long as the app runs.
fn build_api() -> Result<(Arc<dyn Api>, Option<MockServer>), String> {
    match std::env::var("NOTES_API_URL") {
        Ok(url) => {
            let api = HttpApi::new(&url, Duration::from_secs(10))
                .expect("NOTES_API_URL must be an http:// URL");
            Ok((Arc::new(api), None))
        }
        Err(_) => {
            let port = notes_api_port(std::env::var("NOTES_API_PORT").ok().as_deref())?;
            let server = MockServer::with_options(MockOptions {
                port: port.unwrap_or(0),
                ..MockOptions::default()
            })
            .map_err(|error| match port {
                Some(port) => format!("cannot bind NOTES_API_PORT={port}: {error}"),
                None => format!("the local mock server does not start: {error}"),
            })?;
            let api = HttpApi::new(server.url(), Duration::from_secs(10))
                .expect("the mock server URL is valid");
            Ok((Arc::new(api), Some(server)))
        }
    }
}

fn main() -> Result<(), rui::PlatformError> {
    let (api, _server) = match build_api() {
        Ok(api) => api,
        Err(message) => {
            eprintln!("notes-api: {message}");
            std::process::exit(1);
        }
    };
    let mut options = WindowOptions::new("Notes – API example", Size::new(1024.0, 700.0));
    options.min_size = Some(Size::new(720.0, 480.0));
    App::new(options).run(move || {
        let state = AppState::new(api);
        // The initial load starts right away; a fast answer waits in the
        // signal queue until the event loop registers its waker.
        state.refresh();
        app_view(state)
    })
}

#[cfg(test)]
mod tests {
    use super::notes_api_port;

    #[test]
    fn unset_or_empty_keeps_the_random_port() {
        assert_eq!(notes_api_port(None), Ok(None));
        assert_eq!(notes_api_port(Some("")), Ok(None));
    }

    #[test]
    fn valid_ports_are_accepted() {
        assert_eq!(notes_api_port(Some("0")), Ok(Some(0)));
        assert_eq!(notes_api_port(Some("8080")), Ok(Some(8080)));
        assert_eq!(notes_api_port(Some("65535")), Ok(Some(65535)));
    }

    #[test]
    fn invalid_values_name_the_variable_and_the_value() {
        for value in ["abc", "80 80", "-1", "65536", "1_000"] {
            let error = notes_api_port(Some(value)).expect_err("invalid port is rejected");
            assert!(
                error.contains("NOTES_API_PORT"),
                "names the variable: {error}"
            );
            assert!(error.contains(value), "names the value: {error}");
        }
    }
}
