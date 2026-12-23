//! The window of the notes app: `notes [folder]`. Without a folder argument
//! the one used last opens again.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use notes::{AppState, app_view, config_dir, last_folder, menu, thread_runner};
use rui::Size;
use rui::app::App;
use rui::traits::WindowOptions;

fn main() -> Result<(), rui::PlatformError> {
    let argument = std::env::args_os().nth(1).map(PathBuf::from);
    let mut options = WindowOptions::new("Notes", Size::new(1180.0, 760.0));
    options.min_size = Some(Size::new(760.0, 500.0));
    // The window hooks reach the state once the views exist.
    let shared: Rc<RefCell<Option<AppState>>> = Rc::default();
    let on_menu = Rc::clone(&shared);
    let on_close = Rc::clone(&shared);
    let state = move || on_menu.borrow().clone();
    App::new(options)
        .on_menu(menu(), move |id| {
            state().is_some_and(|state| state.menu(id))
        })
        .on_close_requested(move || {
            let state = on_close.borrow().clone();
            state.is_none_or(|state| state.close_requested())
        })
        .run(move || {
            let config = config_dir();
            let folder = argument.or_else(|| config.as_deref().and_then(last_folder));
            let state = AppState::new(thread_runner(), config);
            if let Some(folder) = folder {
                state.open_folder(folder);
            }
            *shared.borrow_mut() = Some(state.clone());
            app_view(state)
        })
}
