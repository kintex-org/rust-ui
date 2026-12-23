//! The actions of the app, in one table for the menu bar, the shortcuts and
//! the command palette.

use rui::shortcut::Shortcut;
use rui::traits::{MenuEntry, MenuSpec};

/// Something the user can ask the app to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    NewNote,
    NewFolder,
    OpenFolder,
    Save,
    Rename,
    Move,
    Trash,
    CloseTab,
    QuickOpen,
    SearchNotes,
    CommandPalette,
    NextTab,
    PreviousTab,
    ShowEditor,
    ShowSplit,
    ShowPreview,
    ToggleSidebar,
    Quit,
}

impl Action {
    pub(crate) const ALL: [Self; 18] = [
        Self::NewNote,
        Self::NewFolder,
        Self::OpenFolder,
        Self::Save,
        Self::Rename,
        Self::Move,
        Self::Trash,
        Self::CloseTab,
        Self::QuickOpen,
        Self::SearchNotes,
        Self::CommandPalette,
        Self::NextTab,
        Self::PreviousTab,
        Self::ShowEditor,
        Self::ShowSplit,
        Self::ShowPreview,
        Self::ToggleSidebar,
        Self::Quit,
    ];

    /// Stable identifier, used as menu item id.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::NewNote => "new-note",
            Self::NewFolder => "new-folder",
            Self::OpenFolder => "open-folder",
            Self::Save => "save",
            Self::Rename => "rename",
            Self::Move => "move",
            Self::Trash => "trash",
            Self::CloseTab => "close-tab",
            Self::QuickOpen => "quick-open",
            Self::SearchNotes => "search",
            Self::CommandPalette => "commands",
            Self::NextTab => "next-tab",
            Self::PreviousTab => "previous-tab",
            Self::ShowEditor => "show-editor",
            Self::ShowSplit => "show-split",
            Self::ShowPreview => "show-preview",
            Self::ToggleSidebar => "toggle-sidebar",
            Self::Quit => "quit",
        }
    }

    pub(crate) fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == id)
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::NewNote => "New note",
            Self::NewFolder => "New folder",
            Self::OpenFolder => "Open folder…",
            Self::Save => "Save",
            Self::Rename => "Rename…",
            Self::Move => "Move to folder…",
            Self::Trash => "Move to trash",
            Self::CloseTab => "Close tab",
            Self::QuickOpen => "Quick open",
            Self::SearchNotes => "Search all notes",
            Self::CommandPalette => "All commands",
            Self::NextTab => "Next tab",
            Self::PreviousTab => "Previous tab",
            Self::ShowEditor => "Show editor",
            Self::ShowSplit => "Show editor and preview",
            Self::ShowPreview => "Show preview",
            Self::ToggleSidebar => "Toggle sidebar",
            Self::Quit => "Quit",
        }
    }

    pub(crate) fn keys(self) -> Option<&'static str> {
        Some(match self {
            Self::NewNote => "CmdOrCtrl+N",
            Self::NewFolder => "CmdOrCtrl+Shift+N",
            Self::OpenFolder => "CmdOrCtrl+O",
            Self::Save => "CmdOrCtrl+S",
            Self::Rename => "F2",
            Self::CloseTab => "CmdOrCtrl+W",
            Self::QuickOpen => "CmdOrCtrl+P",
            Self::SearchNotes => "CmdOrCtrl+Shift+F",
            Self::CommandPalette => "CmdOrCtrl+K",
            Self::NextTab => "CmdOrCtrl+Shift+]",
            Self::PreviousTab => "CmdOrCtrl+Shift+[",
            Self::ShowEditor => "CmdOrCtrl+1",
            Self::ShowSplit => "CmdOrCtrl+2",
            Self::ShowPreview => "CmdOrCtrl+3",
            Self::ToggleSidebar => "CmdOrCtrl+B",
            Self::Quit => "CmdOrCtrl+Q",
            Self::Move | Self::Trash => return None,
        })
    }

    pub(crate) fn shortcut(self) -> Option<Shortcut> {
        self.keys()
            .map(|keys| Shortcut::parse(keys).expect("the shortcut table is valid"))
    }
}

fn item(action: Action) -> MenuEntry {
    MenuEntry::Item {
        id: action.id().to_string(),
        label: action.label().to_string(),
        enabled: true,
        checked: false,
        // The sidebar registers this shortcut itself.
        shortcut: match action {
            Action::ToggleSidebar => None,
            other => other.keys().map(str::to_string),
        },
    }
}

fn submenu(label: &str, actions: &[Option<Action>]) -> MenuEntry {
    MenuEntry::Submenu {
        label: label.to_string(),
        items: actions
            .iter()
            .map(|action| action.map_or(MenuEntry::Separator, item))
            .collect(),
    }
}

/// The menu bar of the app. Pass the chosen ids to
/// [`AppState::menu`](crate::AppState::menu).
///
/// # Example
///
/// ```rust
/// let menu = notes::menu();
/// assert_eq!(menu.items.len(), 4);
/// ```
pub fn menu() -> MenuSpec {
    use Action as A;
    MenuSpec {
        items: vec![
            // Its own Quit item, so quitting saves pending edits first.
            submenu("Notes", &[Some(A::Quit)]),
            submenu(
                "File",
                &[
                    Some(A::NewNote),
                    Some(A::NewFolder),
                    Some(A::OpenFolder),
                    None,
                    Some(A::Save),
                    Some(A::Rename),
                    Some(A::Move),
                    Some(A::Trash),
                    None,
                    Some(A::CloseTab),
                ],
            ),
            submenu(
                "Go",
                &[
                    Some(A::QuickOpen),
                    Some(A::SearchNotes),
                    Some(A::CommandPalette),
                    None,
                    Some(A::NextTab),
                    Some(A::PreviousTab),
                ],
            ),
            submenu(
                "View",
                &[
                    Some(A::ShowEditor),
                    Some(A::ShowSplit),
                    Some(A::ShowPreview),
                    None,
                    Some(A::ToggleSidebar),
                ],
            ),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_has_a_unique_id_and_a_valid_shortcut() {
        for (index, action) in Action::ALL.into_iter().enumerate() {
            assert_eq!(Action::from_id(action.id()), Some(action));
            let _ = action.shortcut();
            assert!(
                !Action::ALL[index + 1..]
                    .iter()
                    .any(|other| other.keys().is_some() && other.keys() == action.keys()),
                "{action:?} shares its shortcut"
            );
        }
    }
}
