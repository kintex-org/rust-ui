//! Native entry point: `git-client [folder]`.

use std::path::PathBuf;
use std::sync::Arc;

use git_client::config::ConfigStore;
use git_client::git::CliGit;
use git_client::worker::thread_runner;
use git_client::{AppState, app_view};
use rui::app::App;
use rui::{MenuEntry, MenuSpec, Size, WindowOptions};

fn item(id: &str, label: &str, shortcut: Option<&str>) -> MenuEntry {
    MenuEntry::Item {
        id: id.to_string(),
        label: label.to_string(),
        enabled: true,
        checked: false,
        shortcut: shortcut.map(str::to_string),
    }
}

fn menu(label: &str, items: Vec<MenuEntry>) -> MenuEntry {
    MenuEntry::Submenu {
        label: label.to_string(),
        items,
    }
}

/// The ids are those of [`AppState::command`], plus `quit` and `close`.
fn native_menu() -> MenuSpec {
    MenuSpec {
        items: vec![
            menu(
                "Git Client",
                vec![item("quit", "Quit Git Client", Some("CmdOrCtrl+Q"))],
            ),
            menu(
                "File",
                vec![
                    item("open", "Open Repository…", Some("CmdOrCtrl+O")),
                    MenuEntry::Separator,
                    item("close", "Close Window", Some("CmdOrCtrl+W")),
                ],
            ),
            menu(
                "Repository",
                vec![
                    item("refresh", "Refresh", Some("CmdOrCtrl+R")),
                    MenuEntry::Separator,
                    item("fetch", "Fetch", Some("CmdOrCtrl+Shift+F")),
                    item("pull", "Pull", Some("CmdOrCtrl+Shift+L")),
                    item("push", "Push", Some("CmdOrCtrl+Shift+P")),
                    MenuEntry::Separator,
                    item("new-branch", "New Branch…", Some("CmdOrCtrl+Shift+N")),
                    item("stage-all", "Stage All", Some("CmdOrCtrl+Shift+A")),
                    item("unstage-all", "Unstage All", Some("CmdOrCtrl+Shift+U")),
                ],
            ),
            menu(
                "View",
                vec![
                    item("changes", "Changes", Some("CmdOrCtrl+1")),
                    item("history", "History", Some("CmdOrCtrl+2")),
                    MenuEntry::Separator,
                    item("palette", "Command Palette", Some("CmdOrCtrl+K")),
                    item("sidebar", "Toggle Sidebar", None),
                    item("theme", "Switch Theme", Some("CmdOrCtrl+Shift+D")),
                ],
            ),
        ],
    }
}

fn main() -> Result<(), rui::PlatformError> {
    let state = AppState::new(Arc::new(CliGit::new()), thread_runner(), ConfigStore::os());
    let folder = std::env::args_os().nth(1).map(PathBuf::from);
    let mut options = WindowOptions::new("Git Client", Size::new(1240.0, 800.0));
    options.min_size = Some(Size::new(900.0, 560.0));
    let menu_state = state.clone();
    App::new(options)
        .on_menu(native_menu(), move |id| {
            if id == "quit" || id == "close" {
                return true;
            }
            menu_state.command(id);
            false
        })
        .run(move || {
            if let Some(folder) = folder {
                state.open(folder);
            }
            app_view(state)
        })
}
