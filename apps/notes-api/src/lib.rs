//! Notes-API: an example app that talks to a JSON REST API.
//!
//! The app is a small notes client against the REST API described in
//! [`api`]. It demonstrates the async pattern of rust-ui:
//!
//! - Blocking HTTP calls run on worker threads; the UI thread never blocks.
//! - Results return through [`rui::reactive::SignalSender`] into a signal
//!   (list, create, update, delete) or through a oneshot awaited by a
//!   [`rui::reactive::resource`] (the detail view).
//! - A generation counter drops stale list responses, the search input is
//!   debounced on the tree clock, creates run optimistically with rollback,
//!   and every state (loading, empty, error) has its own view.
//!
//! By default the binary starts a local [`api::MockServer`] and talks to it
//! through the real [`api::HttpApi`], so the full network path is exercised;
//! `NOTES_API_PORT` fixes the local port (unset or empty keeps a random free
//! one) and `NOTES_API_URL` points the app at an external server instead. The
//! headless tests use [`api::FakeApi`] with a capturing runner, so they need
//! no network and no timing.
//!
//! # Example
//!
//! ```rust
//! use notes_api::{AppState, FakeApi, app_view};
//! use rui::prelude::*;
//! use std::sync::Arc;
//!
//! let state = AppState::new(Arc::new(FakeApi::new()));
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(app_view(state));
//! assert!(tree.node(root).is_some());
//! ```

pub mod api;
mod detail_panel;
mod dialogs;
mod icons;
mod list_panel;
mod state;
mod status_bar;
pub mod theme;
mod widgets;
pub mod worker;

pub use api::{
    Api, ApiError, FakeApi, HttpApi, MockOptions, MockServer, NewNote, Note, PER_PAGE, Page,
    RecordedRequest,
};
pub use state::{AppState, DEBOUNCE, EditorState, ListState, validate_title};

use rui::events::{InputEvent, Key, KeyState, NamedKey};
use rui::prelude::*;
use rui::primitives::toast;

use detail_panel::{DetailPanel, DetailPanelProps};
use dialogs::{DeleteDialog, DeleteDialogProps, EditorDialog, EditorDialogProps};
use icons::icon;
use list_panel::{ListPanel, ListPanelProps};
use status_bar::{StatusBar, StatusBarProps};
use widgets::CaptureHandle;

/// The layout class of the header's primary button.
const HEADER_BUTTON: Class = tw!(
    "flex h-9 items-center justify-center gap-2 rounded-lg px-3.5 text-sm font-medium transition-colors"
);
/// The layout class of the header's square icon button.
const HEADER_ICON_BUTTON: Class =
    tw!("flex h-9 w-9 items-center justify-center rounded-lg transition-colors");
/// The layout class of the brand tile in the header.
const BRAND: Class = tw!("flex h-8 w-8 items-center justify-center rounded-lg");

/// Builds the root view of the app around the given state.
///
/// The view wraps the app in the toast provider, mounts the list panel, the
/// detail panel, the status bar, and the two dialogs, and captures the tree
/// handle into the state so the search debounce can schedule its timer on
/// the tree clock. A global key handler on the root implements Cmd/Ctrl+N
/// (new note), Cmd/Ctrl+F (focus search), and Delete (delete the selected
/// note after confirmation); keys a focused text field already consumed are
/// ignored.
///
/// # Example
///
/// ```rust
/// use notes_api::{AppState, FakeApi, app_view};
/// use rui::prelude::*;
/// use std::sync::Arc;
///
/// let state = AppState::new(Arc::new(FakeApi::new()));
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
            // Keys a focused text field already consumed (for example Delete
            // while typing) must not trigger the global shortcuts.
            if cx.is_default_prevented() {
                return;
            }
            let command = key.modifiers.control || key.modifiers.meta;
            let typed = key.text.as_deref().or(match &key.key {
                Key::Character(text) => Some(text.as_str()),
                _ => None,
            });
            if command && typed.is_some_and(|text| text.eq_ignore_ascii_case("n")) {
                if state.editor.get_untracked().is_none()
                    && state.confirm_delete.get_untracked().is_none()
                {
                    state.open_create();
                }
                cx.prevent_default();
            } else if command && typed.is_some_and(|text| text.eq_ignore_ascii_case("f")) {
                state.search_ref.focus();
                cx.prevent_default();
            } else if matches!(&key.key, Key::Named(NamedKey::Delete))
                && state.editor.get_untracked().is_none()
                && state.confirm_delete.get_untracked().is_none()
            {
                state.request_delete();
                cx.prevent_default();
            }
        }
    };
    let on_new = {
        let state = state.clone();
        move |_cx: &mut EventCtx<'_>| state.open_create()
    };
    let on_toggle_theme = {
        let state = state.clone();
        move |_cx: &mut EventCtx<'_>| state.toggle_dark()
    };
    // The theme button shows the theme it switches to.
    let theme_icon = move || String::from(if dark.get() { icons::SUN } else { icons::MOON });
    view! {
        <toast::Provider queue={state.toasts.clone()}>
            {CaptureHandle::new(state.handle.clone(), state.root_node.clone(), view! {
                <div
                    class={theme::APP.merged(dark, tw!("flex h-screen w-screen flex-col overflow-hidden"))}
                    tabindex="0"
                    test_id="app-root"
                    on:key-down={on_key}
                >
                    <div class={theme::BAR.merged(dark, tw!("flex h-14 shrink-0 items-center justify-between border-b px-5"))}>
                        <div class="flex items-center gap-3">
                            <div class={theme::BRAND_TILE.merged(dark, BRAND)}>
                                {icon(icons::NOTE, tw!("h-4 w-4"))}
                            </div>
                            <div class="flex flex-col">
                                <span class="text-sm font-semibold leading-4">"Notes"</span>
                                <span class={theme::MUTED.merged(dark, tw!("text-xs leading-4"))}>
                                    "API example"
                                </span>
                            </div>
                        </div>
                        <div class="flex items-center gap-2">
                            <button
                                role="button"
                                label="Toggle theme"
                                test_id="toggle-theme"
                                class={theme::GHOST_BUTTON.merged(dark, HEADER_ICON_BUTTON)}
                                on:click={on_toggle_theme}
                            >
                                <svg src={theme_icon} class="h-4 w-4" />
                            </button>
                            <button
                                role="button"
                                label="New note (Ctrl+N)"
                                test_id="new-note"
                                class={theme::PRIMARY_BUTTON.merged(dark, HEADER_BUTTON)}
                                on:click={on_new}
                            >
                                {icon(icons::PLUS, tw!("h-4 w-4"))}
                                "New note"
                            </button>
                        </div>
                    </div>
                    <div class="flex min-h-0 flex-1">
                        <ListPanel state={state.clone()} />
                        <DetailPanel state={state.clone()} />
                    </div>
                    <StatusBar state={state.clone()} />
                    <EditorDialog state={state.clone()} />
                    <DeleteDialog state={state.clone()} />
                    <toast::Viewport
                        test_id="toasts"
                        class={tw!("fixed right-4 bottom-4 flex w-80 flex-col gap-2")}
                        item_class={theme::SURFACE.merged(dark, tw!("rounded-lg border p-3 text-sm shadow-lg"))}
                        close_class={tw!("ml-2 cursor-pointer text-zinc-500 hover:text-zinc-900")}
                    />
                </div>
            })}
        </toast::Provider>
    }
}
