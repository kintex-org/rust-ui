//! A Git client for real repositories, built on rust-ui.
//!
//! # Example
//!
//! ```rust,no_run
//! use git_client::git::{Backend, CliGit};
//!
//! assert!(CliGit::new().open(std::path::Path::new(".")).is_ok());
//! ```

pub mod config;
pub mod git;
mod state;
mod ui;
pub mod worker;

pub use state::AppState;
pub use ui::app_view;
