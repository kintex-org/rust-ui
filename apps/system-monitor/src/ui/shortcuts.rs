//! Binds the actions to their keys.

use rui::prelude::*;

use super::Ui;
use crate::Action;

/// Registers every shortcut of the window. Dialogs keep the keys to
/// themselves while they are open.
pub(crate) fn register(ui: &Ui) {
    for action in Action::ALL {
        let state = ui.state.clone();
        use_shortcut(action.shortcut(), move |_cx| {
            state.perform(action);
            true
        });
    }
}
