//! Native entry point of the editor shell.
//!
//! Start with `cargo run -p editor-shell`. The window shares its wgpu device
//! with the app: `on_frame` renders the scene into the viewport texture as
//! needed. Via `on_menu` the app additionally installs the platform's native
//! menu (macOS and Windows; on Linux the platform reports the absence of a
//! native menu bar and the app starts with the UI menu bar).

use std::rc::Rc;

use editor_shell::{EditorState, editor_view};
use rui::app::App;
use rui::render::GpuContext;
use rui::{MenuEntry, MenuSpec, Size};

/// Builds the platform's native menu to match the UI menu bar.
fn native_menu() -> MenuSpec {
    let item = |id: &str, label: &str, shortcut: Option<&str>| MenuEntry::Item {
        id: id.to_string(),
        label: label.to_string(),
        enabled: true,
        checked: false,
        shortcut: shortcut.map(str::to_string),
    };
    MenuSpec {
        items: vec![
            MenuEntry::Submenu {
                label: "File".to_string(),
                items: vec![
                    item("new", "New", Some("CmdOrCtrl+N")),
                    item("save", "Save", Some("CmdOrCtrl+S")),
                    MenuEntry::Separator,
                    item("quit", "Quit", Some("CmdOrCtrl+Q")),
                ],
            },
            MenuEntry::Submenu {
                label: "Edit".to_string(),
                items: vec![
                    item("duplicate", "Duplicate", Some("CmdOrCtrl+D")),
                    item("delete", "Delete", None),
                ],
            },
        ],
    }
}

fn main() -> Result<(), rui::PlatformError> {
    let context = GpuContext::new()
        .map_err(|error| rui::PlatformError::Other(format!("gpu context: {error}")))?;
    let state = Rc::new(EditorState::new());
    let frame_state = Rc::clone(&state);
    let menu_state = Rc::clone(&state);
    App::window("rust-ui - Editor-Shell", Size::new(1280.0, 800.0))
        .with_gpu_context(context)
        .on_menu(native_menu(), move |id| {
            match id {
                "quit" => return true,
                "new" => {
                    menu_state.add_object("New");
                    menu_state.toast("Object created");
                }
                "save" => menu_state.toast("Scene saved (demo)"),
                "duplicate" => {
                    menu_state.duplicate_selected();
                }
                "delete" => {
                    menu_state.delete_selected();
                }
                other => menu_state.log(&format!("Native menu action: {other}")),
            }
            false
        })
        .on_frame(move |renderer, handle, _elapsed| {
            if frame_state.take_dirty() {
                frame_state.render_frame(renderer);
                // Another frame shows the freshly rendered texture.
                handle.request_frame();
            }
        })
        .run(move || editor_view(Rc::clone(&state)))
}
