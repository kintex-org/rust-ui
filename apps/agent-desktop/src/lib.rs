//! Agent-Desktop: a slim reference app in the style of a coding-agent client.
//!
//! The app exercises the lists, text, overlay, and keyboard parts of rust-ui:
//!
//! - a sidebar with a project list and a virtualized thread list (the
//!   stress test project contributes 10,000 deterministically generated
//!   threads), with a context menu on every thread,
//! - a chat view with multi-line messages, monospace code blocks, scrolling,
//!   and auto-scroll to the end,
//! - a composer (`TextArea`) where Ctrl+Enter (Cmd+Enter on macOS) sends and
//!   a simulated agent replies character by character on the tree clock,
//! - a command palette (Ctrl+K / Cmd+K) as a modal dialog with a filtering
//!   combobox,
//! - a settings dialog with switches, a select, and tabs, including the
//!   light/dark theme switch,
//! - toasts after actions and tooltips on the icon buttons.
//!
//! All state lives in [`AppState`] signals; the pure logic (seed data, the
//! generated list, the simulated replies, and the state transitions) is
//! unit-tested without a window or GPU. The root view [`app_view`] is shared
//! by the native binary and the headless tests, so both exercise exactly the
//! same UI.
//!
//! # Example
//!
//! ```rust
//! use agent_desktop::{AppState, app_view};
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

mod palette;
pub mod scenario;
mod settings;
mod sidebar;
pub mod state;
pub mod theme;
pub mod widgets;

pub use state::{
    AppState, Author, Block, COMMANDS, Command, Message, Project, RenameState, STRESS_PROJECT_ID,
    STRESS_THREAD_COUNT, TEMPOS, Tempo, Thread, Typing, agent_reply_text, default_projects,
    default_threads, message_markdown, stress_thread_title, stress_threads,
};

use rui::events::{InputEvent, Key, KeyState};
use rui::prelude::*;
use rui::primitives::{toast, tooltip};

use chat::{Chat, ChatProps};
use palette::{CommandPalette, CommandPaletteProps};
use settings::{RenameDialog, RenameDialogProps, SettingsDialog, SettingsDialogProps};
use sidebar::{Sidebar, SidebarProps};
use widgets::CaptureHandle;

/// Builds the root view of the app around the given state.
///
/// The view wraps the app in the toast and tooltip providers, mounts the
/// sidebar, chat, and the three dialogs, and captures the tree handle into
/// the state so the simulated agent can schedule its reply ticks on the tree
/// clock. A global key handler opens the command palette on Ctrl+K (Cmd+K on
/// macOS), no matter which element has focus.
///
/// # Example
///
/// ```rust
/// use agent_desktop::{AppState, app_view};
/// use rui::prelude::*;
///
/// let state = AppState::new();
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(app_view(state));
/// assert!(tree.node(root).is_some());
/// ```
pub fn app_view(state: AppState) -> impl View {
    let dark = state.dark;
    let on_key = {
        let state = state.clone();
        move |cx: &mut EventCtx<'_>| {
            let InputEvent::Key(key) = cx.input() else {
                return;
            };
            if key.state != KeyState::Pressed || key.repeat {
                return;
            }
            let command = key.modifiers.control || key.modifiers.meta;
            let typed = key.text.as_deref().or(match &key.key {
                Key::Character(text) => Some(text.as_str()),
                _ => None,
            });
            if command && typed.is_some_and(|text| text.eq_ignore_ascii_case("k")) {
                state.toggle_palette();
                cx.prevent_default();
            }
        }
    };
    let content = view! {
        <toast::Provider queue={state.queue.clone()}>
            <tooltip::Provider>
                {CaptureHandle::with_theme(state.handle.clone(), state.dark, view! {
                    <div
                        class={theme::APP.merged(dark, tw!("flex h-screen w-screen flex-col overflow-hidden"))}
                        tabindex="0"
                        test_id="app-root"
                        on:key-down={on_key}
                    >
                        <div class="flex min-h-0 flex-1">
                            <Sidebar state={state.clone()} />
                            <Chat state={state.clone()} />
                        </div>
                        <CommandPalette state={state.clone()} />
                        <SettingsDialog state={state.clone()} />
                        <RenameDialog state={state.clone()} />
                        <toast::Viewport
                            test_id="toasts"
                            class={tw!("fixed right-4 bottom-4 flex w-80 flex-col gap-2")}
                            item_class={theme::SURFACE.merged(dark, tw!("rounded-lg border p-3 text-sm shadow-lg"))}
                            close_class={tw!("ml-2 cursor-pointer text-zinc-500 hover:text-zinc-900")}
                        />
                    </div>
                })}
            </tooltip::Provider>
        </toast::Provider>
    };
    content
}
