//! Markdown notes on a folder of `.md` files. The folder is the only source of
//! truth.

mod vault;

pub use vault::{
    DirEntry, DiskFs, EntryKind, FileSystem, FsError, MemoryFs, NameError, NotePath, SaveError,
    Stamp, check_name,
};
