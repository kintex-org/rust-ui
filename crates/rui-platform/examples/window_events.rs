//! Opens a window and logs platform events to stdout.
//!
//! Run with `cargo run -p rui-platform --example window_events`.

use rui_core::access::AccessAction;
use rui_core::events::{InputEvent, Key, KeyState, NamedKey, WindowEvent};
use rui_core::geom::Size;
use rui_core::traits::{
    AppHandler, Platform, PlatformError, WindowCommand, WindowId, WindowOptions, WindowTarget,
};
use rui_core::tree::NodeId;
use rui_platform::WinitPlatform;

struct EventLogger;

impl AppHandler for EventLogger {
    fn ready(&mut self, platform: &mut dyn Platform) {
        let options = WindowOptions::new("rust-ui platform events", Size::new(720.0, 460.0));
        match platform.create_window(options) {
            Ok(window) => {
                println!("window created: {window:?}");
                platform.request_redraw(window);
            }
            Err(error) => println!("window creation failed: {error}"),
        }
    }

    fn event(&mut self, platform: &mut dyn Platform, window: WindowId, event: InputEvent) {
        println!("event {window:?}: {event:?}");
        if let InputEvent::Key(key) = &event
            && key.state == KeyState::Pressed
            && key.key == Key::Named(NamedKey::Escape)
        {
            platform.window_command(window, WindowCommand::Close);
        }
        if matches!(event, InputEvent::Window(WindowEvent::CloseRequested)) {
            // The platform leaves the window open until the app confirms the close.
            let _ = platform.close_window(window);
        }
        if matches!(event, InputEvent::Window(WindowEvent::Focused(true))) {
            platform.request_redraw(window);
        }
    }

    fn redraw(&mut self, _platform: &mut dyn Platform, target: &WindowTarget) {
        println!(
            "redraw {:?}: {:.0}x{:.0} at scale {:.2}",
            target.window, target.size.width, target.size.height, target.scale
        );
    }

    fn wakeup(&mut self, _platform: &mut dyn Platform) {
        println!("wakeup");
    }

    fn menu_event(&mut self, _platform: &mut dyn Platform, id: &str) {
        println!("menu event: {id}");
    }

    fn access_action(
        &mut self,
        _platform: &mut dyn Platform,
        window: WindowId,
        node: NodeId,
        action: AccessAction,
    ) {
        println!("access action {window:?} {node:?}: {action:?}");
    }
}

fn main() -> Result<(), PlatformError> {
    let mut platform = WinitPlatform::new();
    platform.run(EventLogger)
}
