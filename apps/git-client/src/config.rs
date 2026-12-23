//! What the app remembers between runs, in the OS config directory.
//!
//! # Example
//!
//! ```rust
//! use git_client::config::ConfigStore;
//!
//! assert!(ConfigStore::in_memory().load().recent.is_empty());
//! ```

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::git::RepoPath;

/// How many repositories the recent list keeps.
///
/// # Example
///
/// ```rust
/// assert_eq!(git_client::config::RECENT_LIMIT, 8);
/// ```
pub const RECENT_LIMIT: usize = 8;

/// The remembered settings.
///
/// # Example
///
/// ```rust
/// use git_client::config::Config;
///
/// let mut config = Config::default();
/// config.remember("/tmp/a".as_ref());
/// config.remember("/tmp/b".as_ref());
/// config.remember("/tmp/a".as_ref());
/// assert_eq!(config.recent, ["/tmp/a", "/tmp/b"].map(std::path::PathBuf::from));
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    /// Opened repositories, newest first.
    pub recent: Vec<PathBuf>,
    /// The chosen theme; `None` follows the system.
    pub dark: Option<bool>,
}

impl Config {
    /// Puts a repository at the front of the recent list.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::config::Config;
    ///
    /// let mut config = Config::default();
    /// config.remember("/tmp/a".as_ref());
    /// assert_eq!(config.recent.len(), 1);
    /// ```
    pub fn remember(&mut self, path: &Path) {
        self.recent.retain(|other| other != path);
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(RECENT_LIMIT);
    }

    /// Records are NUL-separated, because a path may hold any other byte.
    fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut record = |key: &str, value: &[u8]| {
            bytes.extend_from_slice(key.as_bytes());
            bytes.push(b'=');
            bytes.extend_from_slice(value);
            bytes.push(0);
        };
        if let Some(dark) = self.dark {
            record("theme", if dark { b"dark" } else { b"light" });
        }
        for path in &self.recent {
            record("recent", path.as_os_str().as_encoded_bytes());
        }
        bytes
    }

    fn decode(bytes: &[u8]) -> Self {
        let mut config = Self::default();
        for record in bytes.split(|byte| *byte == 0) {
            if let Some(theme) = record.strip_prefix(b"theme=") {
                config.dark = Some(theme == b"dark");
            } else if let Some(path) = record.strip_prefix(b"recent=")
                && !path.is_empty()
                && config.recent.len() < RECENT_LIMIT
            {
                let path: OsString = RepoPath::new(path).to_os();
                config.recent.push(path.into());
            }
        }
        config
    }
}

/// Where the settings are kept.
///
/// # Example
///
/// ```rust
/// use git_client::config::{Config, ConfigStore};
///
/// let store = ConfigStore::in_memory();
/// store.save(&Config::default()).unwrap();
/// assert_eq!(store.load(), Config::default());
/// ```
#[derive(Clone, Debug)]
pub struct ConfigStore(Option<PathBuf>);

impl ConfigStore {
    /// Uses `git-client/settings` in the config directory of the OS.
    ///
    /// # Example
    ///
    /// ```rust
    /// let _ = git_client::config::ConfigStore::os();
    /// ```
    pub fn os() -> Self {
        Self(config_dir().map(|dir| dir.join("git-client").join("settings")))
    }

    /// Uses the given file.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::config::{Config, ConfigStore};
    ///
    /// let file = std::env::temp_dir().join("git-client-doc-settings");
    /// let store = ConfigStore::at(&file);
    /// let config = Config { dark: Some(true), ..Config::default() };
    /// store.save(&config).unwrap();
    /// assert_eq!(store.load(), config);
    /// std::fs::remove_file(file).unwrap();
    /// ```
    pub fn at(file: impl Into<PathBuf>) -> Self {
        Self(Some(file.into()))
    }

    /// Keeps nothing, for tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::config::ConfigStore;
    ///
    /// assert!(ConfigStore::in_memory().load().recent.is_empty());
    /// ```
    pub fn in_memory() -> Self {
        Self(None)
    }

    /// Reads the settings; a missing or unreadable file gives the defaults.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::config::ConfigStore;
    ///
    /// let store = ConfigStore::at("/no/such/file");
    /// assert!(store.load().recent.is_empty());
    /// ```
    pub fn load(&self) -> Config {
        self.0
            .as_ref()
            .and_then(|file| std::fs::read(file).ok())
            .map(|bytes| Config::decode(&bytes))
            .unwrap_or_default()
    }

    /// Writes the settings.
    ///
    /// # Example
    ///
    /// ```rust
    /// use git_client::config::{Config, ConfigStore};
    ///
    /// assert!(ConfigStore::in_memory().save(&Config::default()).is_ok());
    /// ```
    pub fn save(&self, config: &Config) -> std::io::Result<()> {
        let Some(file) = &self.0 else {
            return Ok(());
        };
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Written beside the file and renamed, so a crash keeps the old one.
        let next = file.with_extension("new");
        std::fs::write(&next, config.encode())?;
        std::fs::rename(next, file)
    }
}

fn config_dir() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(target_os = "macos") {
        Some(var("HOME")?.join("Library/Application Support"))
    } else if cfg!(windows) {
        var("APPDATA")
    } else {
        var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_keeps_order_spaces_and_the_theme() {
        let mut config = Config {
            dark: Some(false),
            ..Config::default()
        };
        for n in 0..12 {
            config.remember(Path::new(&format!("/tmp/repo mit Ümlaut\n{n}")));
        }
        assert_eq!(config.recent.len(), RECENT_LIMIT);
        assert_eq!(Config::decode(&config.encode()), config);
    }
}
