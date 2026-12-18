//! Manual native dialog checks; the result is printed to stdout.
//!
//! Run one command per dialog variant:
//! `cargo run -p rui-platform --example native_dialogs -- open`
//! `cargo run -p rui-platform --example native_dialogs -- multiple`
//! `cargo run -p rui-platform --example native_dialogs -- folder`
//! `cargo run -p rui-platform --example native_dialogs -- save`

use rui_core::access::AccessAction;
use rui_core::events::{InputEvent, Key, KeyState, NamedKey, WindowEvent};
use rui_core::geom::Size;
use rui_core::traits::{
    AppHandler, FileFilter, OpenDialogOptions, Platform, PlatformError, SaveDialogOptions,
    WindowId, WindowOptions, WindowTarget,
};
use rui_core::tree::NodeId;
use rui_platform::WinitPlatform;

#[derive(Clone, Copy)]
enum Mode {
    Open,
    Multiple,
    Folder,
    Save,
}

impl Mode {
    fn parse(value: Option<String>) -> Option<Self> {
        match value.as_deref() {
            Some("open") => Some(Self::Open),
            Some("multiple") => Some(Self::Multiple),
            Some("folder") => Some(Self::Folder),
            Some("save") => Some(Self::Save),
            _ => None,
        }
    }
}

struct DialogDemo {
    mode: Mode,
    requested: bool,
}

impl DialogDemo {
    fn show_dialog(&mut self, platform: &mut dyn Platform) {
        let filters = vec![
            FileFilter {
                name: String::from("Images"),
                extensions: vec![String::from("png"), String::from("jpg")],
            },
            FileFilter {
                name: String::from("Text"),
                extensions: vec![String::from("txt")],
            },
        ];
        let directory = Some(std::env::temp_dir());
        match self.mode {
            Mode::Save => platform.save_file_dialog(
                SaveDialogOptions {
                    title: String::from("rust-ui save dialog"),
                    directory,
                    default_name: Some(String::from("rui-demo.txt")),
                    filters,
                },
                Box::new(|result| println!("save dialog result: {result:?}")),
            ),
            Mode::Open | Mode::Multiple | Mode::Folder => {
                let (title, multiple, select_directories) = match self.mode {
                    Mode::Open => ("rust-ui open dialog", false, false),
                    Mode::Multiple => ("rust-ui multiple-open dialog", true, false),
                    Mode::Folder => ("rust-ui folder dialog", false, true),
                    Mode::Save => unreachable!(),
                };
                platform.open_file_dialog(
                    OpenDialogOptions {
                        title: String::from(title),
                        directory,
                        filters,
                        multiple,
                        select_directories,
                    },
                    Box::new(|result| println!("open dialog result: {result:?}")),
                );
            }
        }
    }
}

impl AppHandler for DialogDemo {
    fn ready(&mut self, platform: &mut dyn Platform) {
        match platform.create_window(WindowOptions::new(
            "rust-ui native dialogs",
            Size::new(420.0, 240.0),
        )) {
            Ok(window) => platform.request_redraw(window),
            Err(error) => eprintln!("window creation failed: {error}"),
        }
    }

    fn event(&mut self, platform: &mut dyn Platform, window: WindowId, event: InputEvent) {
        if matches!(event, InputEvent::Window(WindowEvent::CloseRequested))
            || matches!(&event, InputEvent::Key(key) if key.state == KeyState::Pressed && key.key == Key::Named(NamedKey::Escape))
        {
            let _ = platform.close_window(window);
        }
    }

    fn redraw(&mut self, platform: &mut dyn Platform, _target: &WindowTarget) {
        if !self.requested {
            self.requested = true;
            self.show_dialog(platform);
        }
    }

    fn wakeup(&mut self, _platform: &mut dyn Platform) {}

    fn menu_event(&mut self, _platform: &mut dyn Platform, _id: &str) {}

    fn access_action(
        &mut self,
        _platform: &mut dyn Platform,
        _window: WindowId,
        _node: NodeId,
        _action: AccessAction,
    ) {
    }
}

fn main() -> Result<(), PlatformError> {
    let Some(mode) = Mode::parse(std::env::args().nth(1)) else {
        eprintln!("usage: native_dialogs open|multiple|folder|save");
        return Ok(());
    };
    let mut platform = WinitPlatform::new();
    platform.run(DialogDemo {
        mode,
        requested: false,
    })
}
