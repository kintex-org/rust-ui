//! Exercises the system clipboard and primary selection.
//!
//! Run with `cargo run -p rui-platform --example clipboard`.

use rui_core::access::AccessAction;
use rui_core::events::{InputEvent, Key, KeyState, NamedKey, WindowEvent};
use rui_core::geom::Size;
use rui_core::traits::{
    AppHandler, Platform, PlatformError, WindowId, WindowOptions, WindowTarget,
};
use rui_core::tree::NodeId;
use rui_platform::WinitPlatform;

struct Demo {
    copied: bool,
}

impl AppHandler for Demo {
    fn ready(&mut self, platform: &mut dyn Platform) {
        match platform.create_window(WindowOptions::new(
            "rust-ui clipboard demo",
            Size::new(420.0, 240.0),
        )) {
            Ok(window) => {
                platform.request_redraw(window);
            }
            Err(error) => eprintln!("window creation failed: {error}"),
        }
    }

    fn event(&mut self, platform: &mut dyn Platform, window: WindowId, event: InputEvent) {
        println!("event: {event:?}");
        if matches!(event, InputEvent::Window(WindowEvent::CloseRequested))
            || matches!(&event, InputEvent::Key(key) if key.state == KeyState::Pressed && key.key == Key::Named(NamedKey::Escape))
        {
            let _ = platform.close_window(window);
        }
    }

    fn redraw(&mut self, platform: &mut dyn Platform, target: &WindowTarget) {
        if self.copied {
            return;
        }
        self.copied = true;
        let text = format!("rust-ui clipboard at {:?}", target.window);
        println!("clipboard write: {:?}", platform.clipboard_write(&text));
        println!("clipboard read: {:?}", platform.clipboard_read());
        println!(
            "primary write: {:?}",
            platform.primary_selection_write("rust-ui primary selection")
        );
        println!("primary read: {:?}", platform.primary_selection_read());
    }

    fn wakeup(&mut self, _platform: &mut dyn Platform) {}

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
        println!("access action: {window:?} {node:?} {action:?}");
    }
}

fn main() -> Result<(), PlatformError> {
    WinitPlatform::new().run(Demo { copied: false })
}
