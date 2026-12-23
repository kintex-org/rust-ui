//! A Git client for real repositories, built on rust-ui.
//!
//! # Example
//!
//! ```rust,no_run
//! use git_client::git::{Backend, CliGit};
//!
//! assert!(CliGit::new().open(std::path::Path::new(".")).is_ok());
//! ```

pub mod git;
