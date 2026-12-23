//! The user interface.

mod common;
mod dialogs;
mod editor;
mod items;
mod palette;
mod preview;
mod status;
mod tabs;
mod tree;
mod welcome;
mod workspace;

use rui::events::{FileDropEvent, InputEvent};
use rui::prelude::*;
use rui::tree::{BuildCx, NodeId};
use rui::view::Show;

use crate::state::AppState;
use crate::state::commands::Action;
use items::toast::{ToastProvider, ToastProviderProps, ToastViewport, ToastViewportProps};

/// The whole app for `state`: the welcome screen, or the notes of the open
/// folder.
///
/// # Example
///
/// ```rust
/// let state = notes::AppState::new(notes::thread_runner(), None);
/// let _view = notes::app_view(state);
/// ```
pub fn app_view(state: AppState) -> impl View {
    Root(state)
}

/// Hands the window to the state before the views are built.
struct Root(AppState);

impl View for Root {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        self.0.attach(cx.handle());
        shell(self.0).mount(cx)
    }
}

/// Follows window focus and registers the keyboard shortcuts.
fn wire(state: &AppState) {
    if let Some(tree) = state.tree() {
        let focused = tree.window_focused();
        let last = std::cell::Cell::new(focused.get_untracked());
        let state = state.clone();
        effect(move || {
            let focused = focused.get();
            if last.replace(focused) != focused {
                rui::reactive::untrack(|| state.window_focus_changed(focused));
            }
        });
    }
    for action in Action::ALL {
        // The sidebar registers its own, and the menu quits.
        if matches!(action, Action::ToggleSidebar | Action::Quit) {
            continue;
        }
        let Some(shortcut) = action.shortcut() else {
            continue;
        };
        let state = state.clone();
        // These also work while the palette is open.
        let in_palette = matches!(
            action,
            Action::QuickOpen | Action::SearchNotes | Action::CommandPalette
        );
        use_shortcut(shortcut, move |_| {
            if state.dialog().get_untracked().is_some() {
                return false;
            }
            // Without a tab, closing means the window; the menu does that.
            if action == Action::CloseTab && state.active().get_untracked().is_none() {
                return false;
            }
            state.perform(action);
            true
        })
        .allow_in_modal(in_palette);
    }
}

fn shell(state: AppState) -> impl View {
    wire(&state);
    let dropping = signal(false);
    let folder = state.folder_signal();
    let has_folder = memo(move || folder.with(Option::is_some));
    let body = {
        let state = state.clone();
        let welcome = state.clone();
        Show::new(
            move || has_folder.get(),
            move || workspace::workspace(state.clone()),
            move || welcome::welcome(welcome.clone()),
        )
    };
    let dialogs = dialogs::dialogs(state.clone());
    let palette = palette::palette(state.clone());
    let queue = state.toasts();
    let hint = {
        let state = state.clone();
        move || {
            if state.folder_signal().with(Option::is_none) {
                String::from("Drop to open the folder")
            } else {
                String::from("Drop to add the files as notes")
            }
        }
    };
    let import = state.clone();
    view! {
        <ToastProvider queue={queue}>
            <div
                class="relative flex h-full w-full overflow-hidden bg-background text-foreground"
                test_id="app"
                on:drag-start={move |cx: &mut EventCtx<'_>| {
                    if matches!(cx.input(), InputEvent::FileDrop(_)) {
                        dropping.set(true);
                    }
                }}
                on:drag-end={move |cx: &mut EventCtx<'_>| {
                    if matches!(cx.input(), InputEvent::FileDrop(_)) {
                        dropping.set(false);
                    }
                }}
                on:drop={move |cx: &mut EventCtx<'_>| {
                    let InputEvent::FileDrop(FileDropEvent::Dropped { paths, .. }) = cx.input()
                    else {
                        return;
                    };
                    dropping.set(false);
                    import.import(paths.clone());
                    cx.stop_propagation();
                }}
            >
                {body}
                <div
                    class={common::when(
                        move || dropping.get(),
                        tw!("pointer-events-none absolute inset-3 z-40 flex items-center justify-center rounded-xl border-2 border-primary bg-background/80"),
                        tw!("hidden"),
                    )}
                    role="status"
                >
                    <span class="text-sm font-medium text-primary">{hint}</span>
                </div>
            </div>
            {dialogs}
            {palette}
            <ToastViewport />
        </ToastProvider>
    }
}
