//! Streaming chat: the app behind the streaming-chat benchmark.
//!
//! A chat view renders multi-line Markdown messages with fenced code blocks in
//! a virtualized list that follows the end while an answer streams in, plus a
//! composer (`TextArea`) where Ctrl+Enter (Cmd+Enter on macOS) sends.
//!
//! [`scenario`] builds the deterministic 1,000-message chat that the native
//! binary, the headless contract tests, and the `bench_chat` binary share. The
//! root view [`app_view`] is the same in all three.
//!
//! # Example
//!
//! ```rust
//! use chat::{AppState, app_view};
//! use rui::prelude::*;
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(app_view(AppState::new()));
//! assert!(tree.node(root).is_some());
//! ```

mod chat;
#[allow(dead_code)]
mod code_block {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/code-block.rs"
    ));
}
mod icons;
#[allow(dead_code)]
mod markdown {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/markdown.rs"
    ));
}
#[allow(dead_code)]
mod table {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/table.rs"
    ));
}

pub mod scenario;
pub mod state;

pub use state::{AppState, Author, Block, Message, Typing, message_markdown};

use rui::prelude::*;

use crate::chat::{Chat, ChatProps};

/// Builds the root view of the app around the given state.
///
/// # Example
///
/// ```rust
/// use chat::{AppState, app_view};
/// use rui::prelude::*;
///
/// let state = AppState::new();
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(app_view(state));
/// assert!(tree.node(root).is_some());
/// ```
pub fn app_view(state: AppState) -> impl View {
    let content = view! {
        <div
            class="flex h-screen w-screen overflow-hidden text-zinc-900 dark:text-zinc-100"
            test_id="app-root"
        >
            <Chat state={state} />
        </div>
    };
    content
}
