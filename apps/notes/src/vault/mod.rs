//! Files of a notes folder and what is derived from them. No user interface.

mod disk;
pub(crate) mod document;
mod fs;
pub(crate) mod index;
pub(crate) mod links;
mod memory;
pub(crate) mod ops;
mod path;
pub(crate) mod search;
pub(crate) mod text;

pub use disk::DiskFs;
pub use fs::{DirEntry, EntryKind, FileSystem, FsError, SaveError, Stamp};
pub use memory::MemoryFs;
pub(crate) use path::is_markdown_name;
pub use path::{NameError, NotePath, check_name};

#[cfg(test)]
pub(crate) mod testing {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    /// A folder below the system temporary folder, removed when dropped.
    pub(crate) struct TempDir(PathBuf);

    impl TempDir {
        pub(crate) fn new(name: &str) -> Self {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("notes-test-{name}-{}-{number}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("temporary folder");
            Self(path)
        }

        pub(crate) fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
