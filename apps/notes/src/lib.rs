//! Markdown notes on a folder of `.md` files. The folder is the only source of
//! truth.
//!
//! # Example
//!
//! ```rust
//! use std::sync::Arc;
//!
//! let state = notes::AppState::new(notes::thread_runner(), None);
//! state.open(Arc::new(notes::MemoryFs::new("Notes")));
//! let _view = notes::app_view(state);
//! ```

mod config;
mod state;
mod ui;
mod vault;
mod worker;

pub use config::{config_dir, last_folder};
pub use state::AppState;
pub use state::commands::menu;
pub use ui::app_view;
pub use vault::{
    DirEntry, DiskFs, EntryKind, FileSystem, FsError, MemoryFs, NameError, NotePath, SaveError,
    Stamp, check_name,
};
pub use worker::{BlockingRunner, thread_runner};
