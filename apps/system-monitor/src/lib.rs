//! A system monitor: CPU, memory, load and the processes of this machine.

mod action;
mod format;
mod history;
mod rows;
pub mod sample;
mod state;
mod ui;
pub mod worker;

pub use action::Action;
pub use state::{AppState, DEFAULT_INTERVAL};
pub use ui::app_view;
