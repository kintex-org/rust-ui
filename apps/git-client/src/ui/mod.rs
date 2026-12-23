//! The views of the app.

mod button;
mod changes;
mod common;
mod diff;
pub(crate) mod diff_model;
mod history;
mod items;
mod overlays;
mod sidebar;
mod toolbar;
mod welcome;

use std::cell::Cell;
use std::path::PathBuf;

use rui::events::{FileDropEvent, InputEvent};
use rui::prelude::*;
use rui::tree::BuildCx;
use rui::tree::{ColorScheme, NodeId, TreeHandle};

use self::items::sidebar::{
    SidebarInset, SidebarInsetProps, SidebarProvider, SidebarProviderProps,
};
use self::items::toast::{ToastProvider, ToastProviderProps, ToastViewport, ToastViewportProps};
use self::items::tooltip::{TooltipProvider, TooltipProviderProps};
use crate::AppState;
use crate::state::MainView;

/// The whole window.
///
/// # Example
///
/// ```rust,no_run
/// use git_client::config::ConfigStore;
/// use git_client::git::CliGit;
/// use git_client::worker::thread_runner;
/// use git_client::{AppState, app_view};
/// use std::sync::Arc;
///
/// let state = AppState::new(Arc::new(CliGit::new()), thread_runner(), ConfigStore::os());
/// rui::app::App::window("Git Client", rui::Size::new(1200.0, 800.0))
///     .run(move || app_view(state.clone()))
///     .unwrap();
/// ```
pub fn app_view(state: AppState) -> impl View {
    Root { state }
}

struct Root {
    state: AppState,
}

impl View for Root {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let state = self.state;
        let tree = cx.handle();
        state.handle.borrow_mut().replace(tree.clone());
        follow_theme(&state, tree.clone());
        refresh_on_focus(&state, &tree);
        shortcuts(&state);
        window(state).mount(cx)
    }
}

fn follow_theme(state: &AppState, tree: TreeHandle) {
    let dark = state.dark;
    effect(move || {
        // Without a choice the window follows the system.
        if let Some(dark) = dark.get() {
            tree.set_color_scheme(Some(if dark {
                ColorScheme::Dark
            } else {
                ColorScheme::Light
            }));
        }
    });
}

/// The tree loses its focus while the window is in the background, so getting it
/// back means files may have changed elsewhere.
fn refresh_on_focus(state: &AppState, tree: &TreeHandle) {
    let focused = tree.focused_node();
    let had_focus = Cell::new(true);
    let state = state.clone();
    effect(move || {
        let has_focus = focused.get().is_some();
        if has_focus && !had_focus.replace(has_focus) {
            rui::reactive::untrack(|| state.refresh_on_focus());
        } else {
            had_focus.set(has_focus);
        }
    });
}

fn shortcuts(state: &AppState) {
    let commands = [
        ("CmdOrCtrl+O", "open"),
        ("CmdOrCtrl+R", "refresh"),
        ("CmdOrCtrl+1", "changes"),
        ("CmdOrCtrl+2", "history"),
        ("CmdOrCtrl+F", "search"),
        ("CmdOrCtrl+Enter", "commit"),
        ("CmdOrCtrl+Shift+A", "stage-all"),
        ("CmdOrCtrl+Shift+U", "unstage-all"),
        ("CmdOrCtrl+Shift+N", "new-branch"),
        ("CmdOrCtrl+Shift+F", "fetch"),
        ("CmdOrCtrl+Shift+L", "pull"),
        ("CmdOrCtrl+Shift+P", "push"),
        ("CmdOrCtrl+Shift+D", "theme"),
    ];
    for (keys, command) in commands {
        if let Ok(keys) = Shortcut::parse(keys) {
            let state = state.clone();
            use_shortcut(keys, move |cx: &mut ShortcutCtx<'_>| {
                state.clipboard.borrow_mut().replace(cx.clipboard());
                state.command(command);
                true
            });
        }
    }
    if let Ok(keys) = Shortcut::parse("CmdOrCtrl+K") {
        let state = state.clone();
        use_shortcut(keys, move |_: &mut ShortcutCtx<'_>| {
            state.command("palette");
            true
        })
        .allow_in_modal(true);
    }
}

fn window(state: AppState) -> impl View {
    let root = state.ui.root;
    let open = memo(move || root.get().is_some());
    let drop = state.clone();
    let queue = state.toasts.clone();
    let overlay = state.clone();
    let keys = state.clipboard.clone();
    let pointer = state.clipboard.clone();
    let content = state;
    view! {
        <ToastProvider queue={queue}>
            <TooltipProvider>
                <div
                    class="flex h-full w-full flex-col overflow-hidden bg-background text-sm text-foreground"
                    label="Git Client"
                    test_id="window"
                    tabindex="-1"
                    // Copying happens in places without an event, so the
                    // clipboard is taken from the first one that passes.
                    on:pointer-enter={move |cx: &mut EventCtx<'_>| {
                        pointer.borrow_mut().replace(cx.clipboard());
                    }}
                    on:key-down={move |cx: &mut EventCtx<'_>| {
                        keys.borrow_mut().replace(cx.clipboard());
                    }}
                    on:drop={move |cx: &mut EventCtx<'_>| {
                        if let InputEvent::FileDrop(FileDropEvent::Dropped { paths, .. }) = cx.input()
                            && let Some(path) = paths.first()
                        {
                            drop.open(PathBuf::from(path));
                            cx.prevent_default();
                        }
                    }}
                >
                    {move || {
                        if open.get() {
                            AnyView::new(repository(content.clone()))
                        } else {
                            AnyView::new(welcome::welcome(content.clone()))
                        }
                    }}
                </div>
                {overlays::overlays(overlay.clone())}
                <ToastViewport/>
            </TooltipProvider>
        </ToastProvider>
    }
}

fn repository(state: AppState) -> impl View {
    let sidebar_open = state.ui.sidebar;
    let view = state.ui.view;
    let main = state.clone();
    view! {
        <SidebarProvider
            class="h-full min-h-0 w-full"
            width={220.0}
            open={sidebar_open}
            on_open_change={move |open: bool| sidebar_open.set(open)}
        >
            {sidebar::sidebar(state.clone())}
            <SidebarInset class="min-h-0 min-w-0 flex-1">
                {toolbar::toolbar(main.clone())}
                {move || match view.get() {
                    MainView::Changes => AnyView::new(changes::changes_view(main.clone())),
                    MainView::History => AnyView::new(history::history_view(main.clone())),
                }}
            </SidebarInset>
        </SidebarProvider>
    }
}
