//! Opens a window and installs an application menu and a tray icon.
//!
//! Run with `cargo run -p rui-platform --example native_menus`.
//!
//! Menu activations are printed to stdout through [`AppHandler::menu_event`].
//! The first redraw checks clipboard I/O, `Open` shows an async file dialog,
//! and `Quit` requests closing through `CloseRequested`.

use rui_core::access::AccessAction;
use rui_core::events::{InputEvent, WindowEvent};
use rui_core::geom::Size;
use rui_core::traits::{
    AppHandler, MenuEntry, MenuSpec, OpenDialogOptions, Platform, PlatformError, TraySpec,
    WindowCommand, WindowId, WindowOptions, WindowTarget,
};
use rui_core::tree::NodeId;
use rui_platform::WinitPlatform;

fn menu_spec() -> MenuSpec {
    MenuSpec {
        items: vec![
            MenuEntry::Submenu {
                label: String::from("File"),
                items: vec![
                    MenuEntry::Item {
                        id: String::from("open"),
                        label: String::from("Open"),
                        enabled: true,
                        checked: false,
                        shortcut: Some(String::from("CmdOrCtrl+O")),
                    },
                    MenuEntry::Separator,
                    MenuEntry::Item {
                        id: String::from("quit"),
                        label: String::from("Quit"),
                        enabled: true,
                        checked: false,
                        shortcut: Some(String::from("CmdOrCtrl+Q")),
                    },
                ],
            },
            MenuEntry::Submenu {
                label: String::from("View"),
                items: vec![MenuEntry::Item {
                    id: String::from("fullscreen"),
                    label: String::from("Fullscreen"),
                    enabled: true,
                    checked: true,
                    shortcut: Some(String::from("F12")),
                }],
            },
        ],
    }
}

fn tray_spec() -> TraySpec {
    // A 16x16 indigo square with a white diagonal.
    let (width, height) = (16u32, 16u32);
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let index = ((y * width + x) * 4) as usize;
            let pixel: [u8; 4] = if x == y {
                [255, 255, 255, 255]
            } else {
                [79, 70, 229, 255]
            };
            rgba[index..index + 4].copy_from_slice(&pixel);
        }
    }
    let mut tray = TraySpec::new("rust-ui demo", width, height, rgba);
    tray.menu = MenuSpec {
        items: vec![MenuEntry::Item {
            id: String::from("quit"),
            label: String::from("Quit"),
            enabled: true,
            checked: false,
            shortcut: None,
        }],
    };
    tray
}

struct MenuDemo {
    window: Option<WindowId>,
    clipboard_checked: bool,
}

impl AppHandler for MenuDemo {
    fn ready(&mut self, platform: &mut dyn Platform) {
        let options = WindowOptions::new("rust-ui native menus", Size::new(640.0, 480.0));
        match platform.create_window(options) {
            Ok(window) => {
                self.window = Some(window);
                platform.request_redraw(window);
            }
            Err(error) => println!("window creation failed: {error}"),
        }
        if let Err(error) = platform.set_menu(Some(menu_spec())) {
            println!("set_menu failed: {error}");
        }
        if let Err(error) = platform.set_tray(Some(tray_spec())) {
            println!("set_tray failed: {error}");
        }
    }

    fn event(&mut self, platform: &mut dyn Platform, window: WindowId, event: InputEvent) {
        if matches!(event, InputEvent::Window(WindowEvent::CloseRequested)) {
            // The platform leaves the window open until the app confirms the close.
            let _ = platform.close_window(window);
            self.window = None;
        }
    }

    fn redraw(&mut self, platform: &mut dyn Platform, target: &WindowTarget) {
        if self.clipboard_checked {
            return;
        }
        self.clipboard_checked = true;
        let text = format!("rust-ui menu clipboard at {:?}", target.window);
        println!("clipboard write: {:?}", platform.clipboard_write(&text));
        println!("clipboard read: {:?}", platform.clipboard_read());
    }

    fn wakeup(&mut self, _platform: &mut dyn Platform) {}

    fn menu_event(&mut self, platform: &mut dyn Platform, id: &str) {
        println!("menu event: {id}");
        if id == "open" {
            platform.open_file_dialog(
                OpenDialogOptions {
                    title: String::from("rust-ui menu open dialog"),
                    ..OpenDialogOptions::default()
                },
                Box::new(|result| println!("open dialog result: {result:?}")),
            );
        }
        if id == "quit"
            && let Some(window) = self.window
        {
            platform.window_command(window, WindowCommand::Close);
        }
    }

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
    let mut platform = WinitPlatform::new();
    platform.run(MenuDemo {
        window: None,
        clipboard_checked: false,
    })
}
