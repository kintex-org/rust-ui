//! The commands of the window, shared by the keyboard, the menu and the help.

use rui::shortcut::Shortcut;

/// Something a shortcut or a menu entry does.
///
/// # Example
///
/// ```rust
/// use system_monitor::Action;
///
/// assert_eq!(Action::from_id(Action::Pause.id()), Some(Action::Pause));
/// assert!(Action::ALL.contains(&Action::Quit));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Move to the search field.
    Search,
    /// Pause or resume sampling.
    Pause,
    /// Read the machine now.
    Refresh,
    /// Switch between tree and list.
    Tree,
    /// Show or hide the details panel.
    Details,
    /// Ask to quit the selected process.
    Quit,
    /// Ask to force quit the selected process.
    ForceQuit,
    /// Sort by CPU share.
    SortCpu,
    /// Sort by memory.
    SortMemory,
    /// Sort by name.
    SortName,
    /// Sort by process ID.
    SortPid,
    /// Show the keyboard shortcuts.
    Help,
}

impl Action {
    /// Every action, in the order of the help sheet.
    ///
    /// # Example
    ///
    /// ```rust
    /// use system_monitor::Action;
    ///
    /// assert_eq!(Action::ALL[0], Action::Search);
    /// ```
    pub const ALL: [Self; 12] = [
        Self::Search,
        Self::Pause,
        Self::Refresh,
        Self::Tree,
        Self::Details,
        Self::Quit,
        Self::ForceQuit,
        Self::SortCpu,
        Self::SortMemory,
        Self::SortName,
        Self::SortPid,
        Self::Help,
    ];

    /// The identifier of the menu entry.
    ///
    /// # Example
    ///
    /// ```rust
    /// use system_monitor::Action;
    ///
    /// assert_eq!(Action::Refresh.id(), "refresh");
    /// ```
    pub fn id(self) -> &'static str {
        match self {
            Self::Search => "search",
            Self::Pause => "pause",
            Self::Refresh => "refresh",
            Self::Tree => "tree",
            Self::Details => "details",
            Self::Quit => "quit-process",
            Self::ForceQuit => "force-quit-process",
            Self::SortCpu => "sort-cpu",
            Self::SortMemory => "sort-memory",
            Self::SortName => "sort-name",
            Self::SortPid => "sort-pid",
            Self::Help => "shortcuts",
        }
    }

    /// The action of a menu identifier.
    ///
    /// # Example
    ///
    /// ```rust
    /// use system_monitor::Action;
    ///
    /// assert_eq!(Action::from_id("about"), None);
    /// ```
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == id)
    }

    /// What it does, as the menu and the help sheet say it.
    ///
    /// # Example
    ///
    /// ```rust
    /// use system_monitor::Action;
    ///
    /// assert_eq!(Action::SortPid.title(), "Sort by PID");
    /// ```
    pub fn title(self) -> &'static str {
        match self {
            Self::Search => "Search processes",
            Self::Pause => "Pause or resume sampling",
            Self::Refresh => "Sample now",
            Self::Tree => "Tree or list",
            Self::Details => "Show or hide details",
            Self::Quit => "Quit the selected process",
            Self::ForceQuit => "Force quit the selected process",
            Self::SortCpu => "Sort by CPU",
            Self::SortMemory => "Sort by memory",
            Self::SortName => "Sort by name",
            Self::SortPid => "Sort by PID",
            Self::Help => "Keyboard shortcuts",
        }
    }

    /// The keys, as [`Shortcut::parse`] and the menu read them. `CmdOrCtrl`
    /// is Cmd on macOS and Ctrl elsewhere.
    ///
    /// # Example
    ///
    /// ```rust
    /// use system_monitor::Action;
    ///
    /// assert_eq!(Action::Search.accelerator(), "CmdOrCtrl+F");
    /// ```
    pub fn accelerator(self) -> &'static str {
        match self {
            Self::Search => "CmdOrCtrl+F",
            Self::Pause => "CmdOrCtrl+P",
            Self::Refresh => "CmdOrCtrl+R",
            Self::Tree => "CmdOrCtrl+T",
            Self::Details => "CmdOrCtrl+I",
            Self::Quit => "CmdOrCtrl+Backspace",
            Self::ForceQuit => "CmdOrCtrl+Shift+Backspace",
            Self::SortCpu => "CmdOrCtrl+1",
            Self::SortMemory => "CmdOrCtrl+2",
            Self::SortName => "CmdOrCtrl+3",
            Self::SortPid => "CmdOrCtrl+4",
            Self::Help => "CmdOrCtrl+/",
        }
    }

    /// The parsed accelerator.
    ///
    /// # Example
    ///
    /// ```rust
    /// use system_monitor::Action;
    ///
    /// assert!(!Action::Search.shortcut().label().is_empty());
    /// ```
    pub fn shortcut(self) -> Shortcut {
        Shortcut::parse(self.accelerator()).expect("the table above holds valid shortcuts")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_has_its_own_identifier_and_keys() {
        for (index, action) in Action::ALL.into_iter().enumerate() {
            assert!(
                Action::ALL[index + 1..].iter().all(|other| {
                    other.id() != action.id() && other.shortcut() != action.shortcut()
                }),
                "{action:?}"
            );
        }
    }
}
