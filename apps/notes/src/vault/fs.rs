//! The file system behind a notes folder, as a trait so that tests run on
//! fixed data.

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::path::NotePath;

/// What a path points at.
///
/// # Example
///
/// ```rust
/// use notes::EntryKind;
///
/// assert_ne!(EntryKind::File, EntryKind::Folder);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// A regular file.
    File,
    /// A folder.
    Folder,
}

/// Cheap marks of a file's version, used to skip unchanged files on rescans.
///
/// # Example
///
/// ```rust
/// use notes::Stamp;
///
/// assert_eq!(Stamp::default(), Stamp { modified: None, len: 0 });
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stamp {
    /// Last modification, when the file system reports one.
    pub modified: Option<SystemTime>,
    /// Size in bytes.
    pub len: u64,
}

/// One child of a folder.
///
/// # Example
///
/// ```rust
/// use notes::{DirEntry, EntryKind, Stamp};
///
/// let entry = DirEntry {
///     name: "a.md".into(),
///     kind: EntryKind::File,
///     stamp: Stamp::default(),
/// };
/// assert_eq!(entry.name, "a.md");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    /// File or folder name without its parents.
    pub name: String,
    /// File or folder.
    pub kind: EntryKind,
    /// Version marks; only meaningful for files.
    pub stamp: Stamp,
}

/// A failed file operation.
///
/// # Example
///
/// ```rust
/// use notes::{FileSystem, FsError, MemoryFs, NotePath};
///
/// let fs = MemoryFs::new("Notes");
/// let missing = NotePath::parse("missing.md").expect("valid");
/// assert_eq!(fs.read(&missing), Err(FsError::NotFound));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FsError {
    /// Nothing is at that path.
    NotFound,
    /// Something is already at that path.
    Exists,
    /// The path leads out of the notes folder, for example through a link.
    Outside,
    /// Any other error, with the system's message.
    Io(String),
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("The file no longer exists."),
            Self::Exists => f.write_str("Something with that name already exists."),
            Self::Outside => f.write_str("That path leads out of the notes folder."),
            Self::Io(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for FsError {}

impl From<std::io::Error> for FsError {
    fn from(error: std::io::Error) -> Self {
        match error.kind() {
            std::io::ErrorKind::NotFound => Self::NotFound,
            std::io::ErrorKind::AlreadyExists => Self::Exists,
            std::io::ErrorKind::PermissionDenied => Self::Io(String::from("Permission denied.")),
            _ => Self::Io(error.to_string()),
        }
    }
}

/// Why a note could not be saved.
///
/// # Example
///
/// ```rust
/// use notes::{FileSystem, MemoryFs, NotePath, SaveError};
///
/// let fs = MemoryFs::new("Notes").with_file("a.md", "theirs");
/// let path = NotePath::parse("a.md").expect("valid");
/// let error = fs.replace(&path, b"what was read", b"mine");
/// assert_eq!(error, Err(SaveError::Changed(Some(b"theirs".to_vec()))));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveError {
    /// The file no longer holds what was read: its current content, or `None`
    /// when it was deleted. Nothing was written.
    Changed(Option<Vec<u8>>),
    /// Writing failed; the file keeps its old content.
    Failed(FsError),
}

impl From<FsError> for SaveError {
    fn from(error: FsError) -> Self {
        Self::Failed(error)
    }
}

impl From<std::io::Error> for SaveError {
    fn from(error: std::io::Error) -> Self {
        Self::Failed(error.into())
    }
}

/// The files of one notes folder. All paths are relative to it and no
/// operation reaches outside of it.
///
/// # Example
///
/// ```rust
/// use notes::{FileSystem, MemoryFs, NotePath};
///
/// let fs = MemoryFs::new("Notes").with_file("work/plan.md", "# Plan");
/// let folder = fs.list(&NotePath::root()).expect("listed");
/// assert_eq!(folder[0].name, "work");
/// assert_eq!(fs.name(), "Notes");
/// ```
pub trait FileSystem: Send + Sync + 'static {
    /// Name of the folder, shown in the window.
    fn name(&self) -> String;

    /// The children of a folder, including hidden ones. Links leading outside
    /// the notes folder are left out.
    fn list(&self, folder: &NotePath) -> Result<Vec<DirEntry>, FsError>;

    /// What is at a path, if anything.
    fn kind(&self, path: &NotePath) -> Option<EntryKind>;

    /// The content of a file.
    fn read(&self, path: &NotePath) -> Result<Vec<u8>, FsError>;

    /// Writes a new file and fails when something is already there.
    fn create_new(&self, path: &NotePath, data: &[u8]) -> Result<(), FsError>;

    /// Replaces a file's content, but only while it still holds `expected`.
    /// The new content is written to a temporary file first and moved over the
    /// old one, so a crash never leaves half a note.
    fn replace(&self, path: &NotePath, expected: &[u8], data: &[u8]) -> Result<(), SaveError>;

    /// Creates a folder and fails when something is already there.
    fn create_folder(&self, path: &NotePath) -> Result<(), FsError>;

    /// Renames or moves a file or folder. An existing target is never replaced.
    fn rename(&self, from: &NotePath, to: &NotePath) -> Result<(), FsError>;

    /// Reads a file from anywhere on the machine, for importing it.
    fn read_external(&self, path: &Path) -> Result<Vec<u8>, FsError>;

    /// The location of a file on disk, for loading images; `None` when the
    /// files are not on disk.
    fn host_path(&self, path: &NotePath) -> Option<PathBuf>;
}
