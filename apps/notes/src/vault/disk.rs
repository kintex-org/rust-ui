//! A notes folder on disk.

use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::fs::{DirEntry, EntryKind, FileSystem, FsError, SaveError, Stamp};
use super::path::NotePath;

/// Largest file that is read at all. Markdown notes are far smaller; the limit
/// keeps a stray huge file from filling the memory.
pub(crate) const MAX_READ_BYTES: u64 = 16 * 1024 * 1024;

/// Makes temporary file names unique within one process.
static TEMPORARY: AtomicU64 = AtomicU64::new(0);

/// A notes folder on disk. Paths are resolved against the real location of the
/// folder, and links that lead out of it are refused.
///
/// # Example
///
/// ```rust
/// use notes::{DiskFs, FileSystem, NotePath};
///
/// let folder = std::env::temp_dir().join(format!("notes-doc-{}", std::process::id()));
/// std::fs::create_dir_all(&folder)?;
/// let disk = DiskFs::open(&folder)?;
/// assert!(disk.list(&NotePath::root())?.is_empty());
/// std::fs::remove_dir_all(&folder)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct DiskFs {
    root: PathBuf,
}

impl DiskFs {
    /// Opens an existing folder.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes::{DiskFs, FsError};
    ///
    /// assert!(matches!(
    ///     DiskFs::open("/definitely/not/here"),
    ///     Err(FsError::NotFound)
    /// ));
    /// ```
    pub fn open(folder: impl AsRef<Path>) -> Result<Self, FsError> {
        let root = fs::canonicalize(folder.as_ref())?;
        if !fs::metadata(&root)?.is_dir() {
            return Err(FsError::Io(String::from("That is not a folder.")));
        }
        Ok(Self { root })
    }

    /// The real location of the folder.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes::DiskFs;
    ///
    /// let disk = DiskFs::open(std::env::temp_dir())?;
    /// assert!(disk.root().is_absolute());
    /// # Ok::<(), notes::FsError>(())
    /// ```
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn join(&self, path: &NotePath) -> PathBuf {
        path.parts().fold(self.root.clone(), |mut full, part| {
            full.push(part);
            full
        })
    }

    /// The real location of something that exists, refusing links out of the
    /// folder.
    fn existing(&self, path: &NotePath) -> Result<PathBuf, FsError> {
        let real = fs::canonicalize(self.join(path))?;
        if real.starts_with(&self.root) {
            Ok(real)
        } else {
            Err(FsError::Outside)
        }
    }

    /// Where an entry named by `path` lives: its parent resolved, the name
    /// itself not followed.
    fn entry(&self, path: &NotePath) -> Result<PathBuf, FsError> {
        if path.is_root() {
            return Err(FsError::Outside);
        }
        let parent = self.existing(&path.parent())?;
        Ok(parent.join(path.name()))
    }

    /// Writes `data` to a new temporary file next to `target`.
    fn temporary(&self, target: &Path, data: &[u8]) -> Result<PathBuf, FsError> {
        let folder = target.parent().ok_or(FsError::Outside)?;
        loop {
            let number = TEMPORARY.fetch_add(1, Ordering::Relaxed);
            let temporary = folder.join(format!(".notes-save-{}-{number}", std::process::id()));
            let mut file = match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
            {
                Ok(file) => file,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            };
            if let Err(error) = write_synced(&mut file, data) {
                drop(file);
                let _ = fs::remove_file(&temporary);
                return Err(error.into());
            }
            return Ok(temporary);
        }
    }
}

fn write_synced(file: &mut File, data: &[u8]) -> std::io::Result<()> {
    file.write_all(data)?;
    file.sync_all()
}

fn stamp(metadata: &fs::Metadata) -> Stamp {
    Stamp {
        modified: metadata.modified().ok(),
        len: metadata.len(),
    }
}

/// Reads a regular file of at most [`MAX_READ_BYTES`].
fn read_file(path: &Path) -> Result<Vec<u8>, FsError> {
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() {
        return Err(FsError::Io(String::from("That is not a file.")));
    }
    if metadata.len() > MAX_READ_BYTES {
        return Err(FsError::Io(String::from("The file is larger than 16 MB.")));
    }
    Ok(fs::read(path)?)
}

/// Whether both paths name the same file, as with a change of letter case on a
/// case-insensitive file system.
fn same_file(left: &Path, right: &Path) -> bool {
    let (Ok(left_meta), Ok(right_meta)) = (fs::symlink_metadata(left), fs::symlink_metadata(right))
    else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        left_meta.dev() == right_meta.dev() && left_meta.ino() == right_meta.ino()
    }
    #[cfg(not(unix))]
    {
        let _ = (left_meta, right_meta);
        matches!(
            (fs::canonicalize(left), fs::canonicalize(right)),
            (Ok(left), Ok(right)) if left == right
        )
    }
}

impl FileSystem for DiskFs {
    fn name(&self) -> String {
        self.root.file_name().map_or_else(
            || self.root.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    }

    fn list(&self, folder: &NotePath) -> Result<Vec<DirEntry>, FsError> {
        let real = self.existing(folder)?;
        let mut entries = Vec::new();
        for entry in fs::read_dir(real)? {
            let Ok(entry) = entry else { continue };
            // Names that are not UTF-8 cannot be shown or addressed.
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let metadata = if kind.is_symlink() {
                let Ok(target) = fs::canonicalize(entry.path()) else {
                    continue;
                };
                // A link out of the folder, or back to one of its parents.
                let own = fs::canonicalize(self.join(folder)).unwrap_or_default();
                if !target.starts_with(&self.root) || own.starts_with(&target) {
                    continue;
                }
                fs::metadata(&target)
            } else {
                entry.metadata()
            };
            let Ok(metadata) = metadata else { continue };
            let kind = if metadata.is_dir() {
                EntryKind::Folder
            } else if metadata.is_file() {
                EntryKind::File
            } else {
                continue;
            };
            entries.push(DirEntry {
                name,
                kind,
                stamp: stamp(&metadata),
            });
        }
        entries.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(entries)
    }

    fn kind(&self, path: &NotePath) -> Option<EntryKind> {
        let metadata = fs::metadata(self.existing(path).ok()?).ok()?;
        Some(if metadata.is_dir() {
            EntryKind::Folder
        } else {
            EntryKind::File
        })
    }

    fn read(&self, path: &NotePath) -> Result<Vec<u8>, FsError> {
        read_file(&self.existing(path)?)
    }

    fn create_new(&self, path: &NotePath, data: &[u8]) -> Result<(), FsError> {
        let target = self.entry(path)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
        if let Err(error) = write_synced(&mut file, data) {
            drop(file);
            let _ = fs::remove_file(&target);
            return Err(error.into());
        }
        Ok(())
    }

    fn replace(&self, path: &NotePath, expected: &[u8], data: &[u8]) -> Result<(), SaveError> {
        // Following the link keeps a linked note a link.
        let target = match self.existing(path) {
            Ok(target) => target,
            Err(FsError::NotFound) => return Err(SaveError::Changed(None)),
            Err(error) => return Err(error.into()),
        };
        let current = read_file(&target)?;
        if current != expected {
            return Err(SaveError::Changed(Some(current)));
        }
        let permissions = fs::metadata(&target)?.permissions();
        if permissions.readonly() {
            return Err(FsError::Io(String::from("The file is read-only.")).into());
        }
        let temporary = self.temporary(&target, data)?;
        let result = (|| {
            fs::set_permissions(&temporary, permissions)?;
            // Writing took a moment; look once more before replacing.
            let current = match read_file(&target) {
                Ok(current) => current,
                Err(FsError::NotFound) => return Err(SaveError::Changed(None)),
                Err(error) => return Err(error.into()),
            };
            if current != expected {
                return Err(SaveError::Changed(Some(current)));
            }
            fs::rename(&temporary, &target)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    fn create_folder(&self, path: &NotePath) -> Result<(), FsError> {
        Ok(fs::create_dir(self.entry(path)?)?)
    }

    fn rename(&self, from: &NotePath, to: &NotePath) -> Result<(), FsError> {
        if to.is_within(from) && to != from {
            return Err(FsError::Io(String::from(
                "A folder cannot be moved into itself.",
            )));
        }
        let source = self.entry(from)?;
        let target = self.entry(to)?;
        let metadata = fs::symlink_metadata(&source)?;
        if fs::symlink_metadata(&target).is_ok() {
            if !same_file(&source, &target) {
                return Err(FsError::Exists);
            }
        } else if metadata.is_file() {
            // Linking fails when the target appeared in the meantime, which a
            // plain rename would silently overwrite.
            match fs::hard_link(&source, &target) {
                Ok(()) => return Ok(fs::remove_file(&source)?),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    return Err(FsError::Exists);
                }
                // Some file systems have no hard links.
                Err(_) => {}
            }
        }
        Ok(fs::rename(&source, &target)?)
    }

    fn read_external(&self, path: &Path) -> Result<Vec<u8>, FsError> {
        read_file(path)
    }

    fn host_path(&self, path: &NotePath) -> Option<PathBuf> {
        self.existing(path).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::testing::TempDir;

    fn path(text: &str) -> NotePath {
        NotePath::parse(text).expect("valid path")
    }

    #[test]
    fn replace_writes_only_over_the_content_that_was_read() {
        let temp = TempDir::new("replace");
        let disk = DiskFs::open(temp.path()).unwrap();
        disk.create_new(&path("a.md"), b"one").unwrap();
        disk.replace(&path("a.md"), b"one", b"two").unwrap();
        assert_eq!(disk.read(&path("a.md")).unwrap(), b"two");

        fs::write(temp.path().join("a.md"), "changed outside").unwrap();
        assert_eq!(
            disk.replace(&path("a.md"), b"two", b"three"),
            Err(SaveError::Changed(Some(b"changed outside".to_vec())))
        );
        assert_eq!(disk.read(&path("a.md")).unwrap(), b"changed outside");

        fs::remove_file(temp.path().join("a.md")).unwrap();
        assert_eq!(
            disk.replace(&path("a.md"), b"two", b"three"),
            Err(SaveError::Changed(None))
        );
        assert!(!temp.path().join("a.md").exists());
        let leftovers: Vec<_> = fs::read_dir(temp.path()).unwrap().collect();
        assert!(leftovers.is_empty(), "no temporary files stay behind");
    }

    #[test]
    fn rename_and_create_never_replace() {
        let temp = TempDir::new("collide");
        let disk = DiskFs::open(temp.path()).unwrap();
        disk.create_new(&path("a.md"), b"a").unwrap();
        disk.create_new(&path("b.md"), b"b").unwrap();
        assert_eq!(disk.create_new(&path("a.md"), b"x"), Err(FsError::Exists));
        assert_eq!(
            disk.rename(&path("a.md"), &path("b.md")),
            Err(FsError::Exists)
        );
        assert_eq!(disk.read(&path("b.md")).unwrap(), b"b");
        disk.create_folder(&path("f")).unwrap();
        disk.create_folder(&path("g")).unwrap();
        assert_eq!(disk.rename(&path("f"), &path("g")), Err(FsError::Exists));
        assert!(disk.rename(&path("f"), &path("f/inner")).is_err());
    }

    #[test]
    fn a_change_of_letter_case_renames() {
        let temp = TempDir::new("case");
        let disk = DiskFs::open(temp.path()).unwrap();
        disk.create_new(&path("note.md"), b"a").unwrap();
        disk.rename(&path("note.md"), &path("Note.md")).unwrap();
        let names: Vec<String> = disk
            .list(&NotePath::root())
            .unwrap()
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        assert_eq!(names, ["Note.md"]);
    }

    #[cfg(unix)]
    #[test]
    fn links_out_of_the_folder_are_not_followed() {
        use std::os::unix::fs::symlink;

        let outside = TempDir::new("outside");
        fs::write(outside.path().join("secret.md"), "secret").unwrap();
        let temp = TempDir::new("inside");
        symlink(outside.path(), temp.path().join("folder")).unwrap();
        symlink(
            outside.path().join("secret.md"),
            temp.path().join("file.md"),
        )
        .unwrap();
        // A link back to the folder itself would loop forever.
        symlink(temp.path(), temp.path().join("loop")).unwrap();
        let disk = DiskFs::open(temp.path()).unwrap();

        assert!(disk.list(&NotePath::root()).unwrap().is_empty());
        assert_eq!(disk.read(&path("file.md")), Err(FsError::Outside));
        assert_eq!(disk.read(&path("folder/secret.md")), Err(FsError::Outside));
        assert_eq!(
            disk.replace(&path("file.md"), b"secret", b"owned"),
            Err(SaveError::Failed(FsError::Outside))
        );
        assert_eq!(
            disk.create_new(&path("folder/new.md"), b"x"),
            Err(FsError::Outside)
        );
        assert_eq!(
            disk.rename(&path("folder/secret.md"), &path("stolen.md")),
            Err(FsError::Outside)
        );
        assert_eq!(
            fs::read(outside.path().join("secret.md")).unwrap(),
            b"secret"
        );
        assert!(!outside.path().join("new.md").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_inside_the_folder_stays_a_link() {
        use std::os::unix::fs::symlink;

        let temp = TempDir::new("link");
        let disk = DiskFs::open(temp.path()).unwrap();
        disk.create_new(&path("real.md"), b"one").unwrap();
        symlink(temp.path().join("real.md"), temp.path().join("alias.md")).unwrap();
        disk.replace(&path("alias.md"), b"one", b"two").unwrap();
        assert_eq!(disk.read(&path("real.md")).unwrap(), b"two");
        assert!(
            fs::symlink_metadata(temp.path().join("alias.md"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }
}
