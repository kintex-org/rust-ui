//! The system monitor window.

use std::cell::OnceCell;
use std::rc::Rc;
use std::sync::mpsc;

use rui::app::App;
use rui::{MenuEntry, MenuSpec, Size, WindowOptions};
use system_monitor::sample::platform_sampler;
use system_monitor::worker::{Command, Worker};
use system_monitor::{Action, AppState, DEFAULT_INTERVAL, app_view};

/// The window menu. Its accelerators are the ones the window binds itself,
/// so a key does the same whether the system routes it to the menu or not.
fn menu() -> MenuSpec {
    let item = |action: Action| MenuEntry::Item {
        id: action.id().to_string(),
        label: action.title().to_string(),
        enabled: true,
        checked: false,
        shortcut: Some(action.accelerator().to_string()),
    };
    let submenu = |label: &str, actions: &[Action]| MenuEntry::Submenu {
        label: label.to_string(),
        items: actions.iter().map(|&action| item(action)).collect(),
    };
    MenuSpec {
        items: vec![
            MenuEntry::Submenu {
                label: String::from("System Monitor"),
                items: vec![MenuEntry::Item {
                    id: String::from("exit"),
                    label: String::from("Quit System Monitor"),
                    enabled: true,
                    checked: false,
                    shortcut: Some(String::from("CmdOrCtrl+Q")),
                }],
            },
            submenu(
                "Process",
                &[Action::Search, Action::Quit, Action::ForceQuit],
            ),
            submenu(
                "View",
                &[
                    Action::Pause,
                    Action::Refresh,
                    Action::Tree,
                    Action::Details,
                    Action::SortCpu,
                    Action::SortMemory,
                    Action::SortName,
                    Action::SortPid,
                ],
            ),
            submenu("Help", &[Action::Help]),
        ],
    }
}

fn main() -> Result<(), rui::PlatformError> {
    // The state exists before the thread that takes its commands.
    let sender = Rc::new(OnceCell::new());
    let slot = Rc::clone(&sender);
    let state = AppState::new(move |command| {
        if let Some(sender) = slot.get() {
            let sender: &mpsc::Sender<Command> = sender;
            // The thread only ends with the window.
            let _ = sender.send(command);
        }
    });
    let worker = Worker::spawn(platform_sampler(), DEFAULT_INTERVAL, state.sink());
    let _ = sender.set(worker.sender());

    let mut options = WindowOptions::new("System Monitor", Size::new(1180.0, 760.0));
    options.min_size = Some(Size::new(880.0, 560.0));
    let actions = state.clone();
    let result = App::new(options)
        .on_menu(menu(), move |id| {
            if let Some(action) = Action::from_id(id) {
                actions.perform(action);
            }
            id == "exit"
        })
        .run(move || app_view(state));
    drop(worker);
    result
}
