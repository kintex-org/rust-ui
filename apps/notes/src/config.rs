//! The one setting the app keeps outside the notes folder: the folder that was
//! open last.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Overrides the configuration folder, for tests and trial runs.
const OVERRIDE: &str = "NOTES_CONFIG_DIR";
const APP: &str = "rust-ui-notes";
const LAST_FOLDER: &str = "last-folder";

/// The folder for the app's settings, following the platform's convention.
/// `NOTES_CONFIG_DIR` overrides it.
///
/// # Example
///
/// ```rust
/// if let Some(folder) = notes::config_dir() {
///     assert!(!folder.as_os_str().is_empty());
/// }
/// ```
pub fn config_dir() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    if let Some(folder) = var(OVERRIDE) {
        return Some(folder);
    }
    let base = if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Application Support")
    } else if cfg!(windows) {
        var("APPDATA")?
    } else {
        var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config")))?
    };
    Some(base.join(APP))
}

/// The notes folder that was open last, if it still exists.
///
/// # Example
///
/// ```rust
/// let nowhere = std::env::temp_dir().join("notes-no-such-config");
/// assert_eq!(notes::last_folder(&nowhere), None);
/// ```
pub fn last_folder(config: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(config.join(LAST_FOLDER)).ok()?;
    let folder = PathBuf::from(text.trim_end_matches(['\r', '\n']));
    folder.is_dir().then_some(folder)
}

/// Remembers the notes folder for the next start.
pub(crate) fn remember_folder(config: &Path, folder: &Path) -> io::Result<()> {
    let Some(folder) = folder.to_str() else {
        return Ok(());
    };
    fs::create_dir_all(config)?;
    let temporary = config.join(format!(".{LAST_FOLDER}-{}", std::process::id()));
    fs::write(&temporary, folder)?;
    fs::rename(&temporary, config.join(LAST_FOLDER))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::testing::TempDir;

    #[test]
    fn the_last_folder_comes_back_until_it_is_gone() {
        let config = TempDir::new("config");
        let notes = TempDir::new("Notizen für später");
        remember_folder(config.path(), notes.path()).expect("stored");
        assert_eq!(last_folder(config.path()).as_deref(), Some(notes.path()));
        let gone = notes.path().to_path_buf();
        drop(notes);
        assert!(!gone.exists());
        assert_eq!(last_folder(config.path()), None);
    }
}
