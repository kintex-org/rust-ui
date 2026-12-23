//! A notes folder held in memory, for tests and demonstrations.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use super::fs::{DirEntry, EntryKind, FileSystem, FsError, SaveError, Stamp};
use super::path::NotePath;

#[derive(Default)]
struct Files {
    files: BTreeMap<NotePath, Vec<u8>>,
    folders: BTreeSet<NotePath>,
    external: BTreeMap<PathBuf, Vec<u8>>,
    /// Makes every write fail, to show error states.
    broken: bool,
}

/// A notes folder in memory with fixed content. Clones share the content, so a
/// test can change files while the app runs.
///
/// # Example
///
/// ```rust
/// use notes::{FileSystem, MemoryFs, NotePath};
///
/// let fs = MemoryFs::new("Notes").with_file("a.md", "one");
/// fs.write("a.md", "changed elsewhere");
/// let path = NotePath::parse("a.md").expect("valid");
/// assert_eq!(fs.read(&path).expect("read"), b"changed elsewhere");
/// ```
#[derive(Clone)]
pub struct MemoryFs {
    name: String,
    state: Arc<Mutex<Files>>,
}

impl MemoryFs {
    /// An empty folder with the given name.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes::{FileSystem, MemoryFs};
    ///
    /// assert_eq!(MemoryFs::new("Journal").name(), "Journal");
    /// ```
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            state: Arc::default(),
        }
    }

    /// Adds a file and its parent folders.
    ///
    /// # Panics
    ///
    /// When `path` is not a valid relative path.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes::MemoryFs;
    ///
    /// let fs = MemoryFs::new("Notes").with_file("a/b.md", "text");
    /// assert_eq!(fs.content("a/b.md"), Some(b"text".to_vec()));
    /// ```
    pub fn with_file(self, path: &str, content: impl Into<Vec<u8>>) -> Self {
        self.write(path, content);
        self
    }

    /// Adds a file outside the folder, to be imported.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::path::Path;
    /// use notes::{FileSystem, MemoryFs};
    ///
    /// let fs = MemoryFs::new("Notes").with_external("/tmp/in.md", "text");
    /// assert!(fs.read_external(Path::new("/tmp/in.md")).is_ok());
    /// ```
    pub fn with_external(self, path: impl Into<PathBuf>, content: impl Into<Vec<u8>>) -> Self {
        self.lock().external.insert(path.into(), content.into());
        self
    }

    /// Creates or overwrites a file, as another program would.
    ///
    /// # Panics
    ///
    /// When `path` is not a valid relative path.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes::MemoryFs;
    ///
    /// let fs = MemoryFs::new("Notes");
    /// fs.write("a.md", "new");
    /// assert_eq!(fs.content("a.md"), Some(b"new".to_vec()));
    /// ```
    pub fn write(&self, path: &str, content: impl Into<Vec<u8>>) {
        let path = NotePath::parse(path).expect("a relative path");
        let mut state = self.lock();
        let mut folder = path.parent();
        while !folder.is_root() {
            state.folders.insert(folder.clone());
            folder = folder.parent();
        }
        state.files.insert(path, content.into());
    }

    /// Deletes a file, as another program would.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes::MemoryFs;
    ///
    /// let fs = MemoryFs::new("Notes").with_file("a.md", "");
    /// fs.remove("a.md");
    /// assert_eq!(fs.content("a.md"), None);
    /// ```
    pub fn remove(&self, path: &str) {
        if let Some(path) = NotePath::parse(path) {
            self.lock().files.remove(&path);
        }
    }

    /// The content of a file.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes::MemoryFs;
    ///
    /// assert_eq!(MemoryFs::new("Notes").content("a.md"), None);
    /// ```
    pub fn content(&self, path: &str) -> Option<Vec<u8>> {
        let path = NotePath::parse(path)?;
        self.lock().files.get(&path).cloned()
    }

    /// Lets every write fail, as on a full or read-only disk.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes::{FileSystem, MemoryFs, NotePath};
    ///
    /// let fs = MemoryFs::new("Notes");
    /// fs.set_broken(true);
    /// let path = NotePath::parse("a.md").expect("valid");
    /// assert!(fs.create_new(&path, b"").is_err());
    /// ```
    pub fn set_broken(&self, broken: bool) {
        self.lock().broken = broken;
    }

    fn lock(&self) -> MutexGuard<'_, Files> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Files {
    fn kind(&self, path: &NotePath) -> Option<EntryKind> {
        if path.is_root() || self.folders.contains(path) {
            Some(EntryKind::Folder)
        } else {
            self.files.contains_key(path).then_some(EntryKind::File)
        }
    }

    fn writable(&self) -> Result<(), FsError> {
        if self.broken {
            Err(FsError::Io(String::from("The disk is full.")))
        } else {
            Ok(())
        }
    }

    fn parent_exists(&self, path: &NotePath) -> Result<(), FsError> {
        match self.kind(&path.parent()) {
            Some(EntryKind::Folder) => Ok(()),
            _ => Err(FsError::NotFound),
        }
    }
}

impl FileSystem for MemoryFs {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn list(&self, folder: &NotePath) -> Result<Vec<DirEntry>, FsError> {
        let state = self.lock();
        if state.kind(folder) != Some(EntryKind::Folder) {
            return Err(FsError::NotFound);
        }
        let folders = state
            .folders
            .iter()
            .filter(|path| path.parent() == *folder)
            .map(|path| DirEntry {
                name: path.name().to_string(),
                kind: EntryKind::Folder,
                stamp: Stamp::default(),
            });
        let files = state
            .files
            .iter()
            .filter(|(path, _)| path.parent() == *folder)
            .map(|(path, content)| DirEntry {
                name: path.name().to_string(),
                kind: EntryKind::File,
                // Without a clock the content itself marks the version.
                stamp: Stamp {
                    modified: Some(
                        std::time::UNIX_EPOCH + std::time::Duration::from_nanos(hash(content)),
                    ),
                    len: content.len() as u64,
                },
            });
        let mut entries: Vec<DirEntry> = folders.chain(files).collect();
        entries.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(entries)
    }

    fn kind(&self, path: &NotePath) -> Option<EntryKind> {
        self.lock().kind(path)
    }

    fn read(&self, path: &NotePath) -> Result<Vec<u8>, FsError> {
        self.lock()
            .files
            .get(path)
            .cloned()
            .ok_or(FsError::NotFound)
    }

    fn create_new(&self, path: &NotePath, data: &[u8]) -> Result<(), FsError> {
        let mut state = self.lock();
        state.writable()?;
        state.parent_exists(path)?;
        if state.kind(path).is_some() {
            return Err(FsError::Exists);
        }
        state.files.insert(path.clone(), data.to_vec());
        Ok(())
    }

    fn replace(&self, path: &NotePath, expected: &[u8], data: &[u8]) -> Result<(), SaveError> {
        let mut state = self.lock();
        state.writable()?;
        match state.files.get_mut(path) {
            None => Err(SaveError::Changed(None)),
            Some(current) if current != expected => Err(SaveError::Changed(Some(current.clone()))),
            Some(current) => {
                *current = data.to_vec();
                Ok(())
            }
        }
    }

    fn create_folder(&self, path: &NotePath) -> Result<(), FsError> {
        let mut state = self.lock();
        state.writable()?;
        state.parent_exists(path)?;
        if state.kind(path).is_some() {
            return Err(FsError::Exists);
        }
        state.folders.insert(path.clone());
        Ok(())
    }

    fn rename(&self, from: &NotePath, to: &NotePath) -> Result<(), FsError> {
        let mut state = self.lock();
        state.writable()?;
        state.parent_exists(to)?;
        if state.kind(from).is_none() {
            return Err(FsError::NotFound);
        }
        if to != from && to.is_within(from) {
            return Err(FsError::Io(String::from(
                "A folder cannot be moved into itself.",
            )));
        }
        if state.kind(to).is_some() {
            return Err(FsError::Exists);
        }
        let files = std::mem::take(&mut state.files);
        state.files = files
            .into_iter()
            .map(|(path, content)| (path.moved(from, to), content))
            .collect();
        let folders = std::mem::take(&mut state.folders);
        state.folders = folders.iter().map(|path| path.moved(from, to)).collect();
        Ok(())
    }

    fn read_external(&self, path: &Path) -> Result<Vec<u8>, FsError> {
        self.lock()
            .external
            .get(path)
            .cloned()
            .ok_or(FsError::NotFound)
    }

    fn host_path(&self, _path: &NotePath) -> Option<PathBuf> {
        None
    }
}

fn hash(content: &[u8]) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};

    let mut hasher = DefaultHasher::new();
    content.hash(&mut hasher);
    hasher.finish() % 1_000_000_000_000_000
}
