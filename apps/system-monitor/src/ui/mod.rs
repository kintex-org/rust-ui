//! The window: toolbar, charts, process table, details and dialogs.

use std::cell::RefCell;
use std::rc::Rc;

use rui::AnyView;
use rui::prelude::*;
use rui::primitives::virtual_list::{ScrollAlign, VirtualListHandle};
use rui::reactive::on_cleanup;
use rui::tree::TreeHandle;
use rui::view::NodeRef;

use crate::state::{AppState, Move};

mod chart;
mod details;
mod dialogs;
mod items;
mod overview;
mod shortcuts;
mod table;
mod toolbar;

use items::resizable::{
    Orientation, ResizableHandle, ResizableHandleProps, ResizablePanel, ResizablePanelGroup,
    ResizablePanelGroupProps, ResizablePanelProps,
};
use items::toast::ToastViewportProps;
use items::toast::{Queue, ToastData, ToastProvider, ToastProviderProps, ToastViewport};

/// What the parts of the window share, beyond [`AppState`].
#[derive(Clone)]
pub(crate) struct Ui {
    pub state: AppState,
    /// Scrolls the process table.
    pub list: Rc<RefCell<Option<VirtualListHandle>>>,
    /// The focusable grid around the table rows.
    pub table: NodeRef,
    /// The search field.
    pub search: NodeRef,
}

impl Ui {
    fn new(state: AppState) -> Self {
        Self {
            state,
            list: Rc::default(),
            table: NodeRef::new(),
            search: NodeRef::new(),
        }
    }

    /// Scrolls the table so the row is visible.
    pub(crate) fn reveal(&self, index: Option<usize>) {
        if let (Some(index), Some(list)) = (index, self.list.borrow().as_ref()) {
            list.scroll_to_index(index, ScrollAlign::Nearest);
        }
    }

    /// Moves the selection and keeps it on screen.
    pub(crate) fn step(&self, step: Move) {
        let index = self.state.move_selection(step);
        self.reveal(index);
    }

    /// Focuses the table, for example after the search field.
    pub(crate) fn focus_table(&self, cx: &mut EventCtx<'_>) {
        if let Some(node) = self.table.id() {
            cx.focus(node);
        }
    }
}

/// The whole window.
///
/// # Example
///
/// ```rust,no_run
/// use system_monitor::{AppState, app_view};
///
/// let state = AppState::new(|command| println!("{command:?}"));
/// rui::app::App::window("System Monitor", rui::Size::new(1180.0, 760.0))
///     .run(move || app_view(state))
///     .expect("window");
/// ```
pub fn app_view(state: AppState) -> impl View {
    view! { <Window state={state} /> }
}

#[component]
fn Window(state: AppState) -> impl View {
    let ui = Ui::new(state.clone());
    let queue = Queue::new();

    // Updates of the sampling thread, then the messages they caused.
    {
        let state = state.clone();
        effect(move || state.drain());
    }
    {
        let notices = state.notices;
        let queue = queue.clone();
        effect(move || {
            if notices.with(Vec::is_empty) {
                return;
            }
            let mut taken = Vec::new();
            notices.update(|pending| taken = std::mem::take(pending));
            for notice in taken {
                let toast = if notice.failed {
                    ToastData::error(notice.title)
                } else {
                    ToastData::success(notice.title)
                };
                queue.push(toast.description(notice.detail));
            }
        });
    }
    // A different order or filter starts at the top again.
    {
        let (query, sort, tree) = (state.query, state.sort, state.tree);
        let list = Rc::clone(&ui.list);
        effect(move || {
            query.with(|_| ());
            sort.get();
            tree.get();
            if let Some(list) = list.borrow().as_ref() {
                list.scroll_to_index(0, ScrollAlign::Start);
            }
        });
    }

    shortcuts::register(&ui);
    let focus_search = focus_search(&ui);

    view! {
        <ToastProvider queue={queue}>
            <div class="flex h-screen w-screen flex-col overflow-hidden bg-background text-foreground">
                {toolbar::toolbar(ui.clone())}
                {banner(state.clone())}
                {toolbar::WithTree({
                    let state = state.clone();
                    move |tree: TreeHandle| overview::overview(state, tree)
                })}
                {body(ui.clone())}
                {status_bar(state.clone())}
            </div>
            {focus_search}
            {dialogs::confirm(ui.clone())}
            {dialogs::shortcuts_sheet(ui.clone())}
            {dialogs::history_sheet(ui.clone())}
            <ToastViewport />
        </ToastProvider>
    }
}

/// Text that ends in an ellipsis when it does not fit. The classes have to sit
/// on the text node itself; a parent's `truncate` only clips.
pub(crate) fn clipped<M>(value: impl IntoProp<String, M>) -> impl View {
    text(value).class(tw!("min-w-0 truncate"))
}

/// Puts the focus back on the table when the layer around it goes away. A
/// dialog opened without a trigger button would leave the focus nowhere.
#[component]
pub(crate) fn ReturnFocus(table: NodeRef) -> impl View {
    on_cleanup(move || table.focus());
}

/// Moves to the search field when a shortcut or the menu asks for it.
fn focus_search(ui: &Ui) -> impl View + use<> {
    let requests = ui.state.search_requests;
    let search = ui.search.clone();
    toolbar::WithTree(move |tree: TreeHandle| {
        effect(move || {
            if requests.get() > 0
                && let Some(node) = search.id()
            {
                tree.request_focus(node, true);
            }
        });
    })
}

/// The table, with the details panel beside it when open.
fn body(ui: Ui) -> impl View {
    let open = ui.state.details_open;
    let sizes = signal(vec![72.0, 28.0]);
    move || -> AnyView {
        if !open.get() {
            return AnyView::new(view! {
                <div class="flex min-h-0 flex-1">{table::table(ui.clone())}</div>
            });
        }
        let ui = ui.clone();
        AnyView::new(view! {
            <div class="flex min-h-0 flex-1">
                <ResizablePanelGroup
                    orientation={Orientation::Horizontal}
                    sizes={sizes}
                    on_sizes_change={move |next: Vec<f64>| sizes.set(next)}
                    label="Process table and details"
                >
                    <ResizablePanel min_size=45.0 class="flex min-h-0 min-w-0">
                        {table::table(ui.clone())}
                    </ResizablePanel>
                    <ResizableHandle label="Resize the details panel" />
                    <ResizablePanel min_size=18.0 max_size=45.0 class="flex min-h-0 min-w-0">
                        {details::details(ui.clone())}
                    </ResizablePanel>
                </ResizablePanelGroup>
            </div>
        })
    }
}

/// A sampling failure above the last good reading.
fn banner(state: AppState) -> impl View {
    let (error, summary) = (state.error, state.summary);
    let message = memo(move || summary.with(Option::is_some).then(|| error.get()).flatten());
    move || -> Option<AnyView> {
        let message = message.get()?;
        let state = state.clone();
        Some(AnyView::new(view! {
            <div
                class="flex shrink-0 items-center gap-2 border-b border-border bg-muted px-4 py-1.5 text-sm"
                role="alert"
                test_id="error-banner"
            >
                <svg src={rui::icons::CIRCLE_ALERT.svg()} class="size-4 shrink-0 text-destructive-text" />
                <div class="flex min-w-0 flex-1">
                    {clipped(format!("Sampling failed: {message}. Showing the last reading."))}
                </div>
                <button
                    class="rounded-md px-2 py-0.5 font-medium hover:bg-accent outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50"
                    on:click={move |_: &mut EventCtx<'_>| state.refresh()}
                >
                    "Try again"
                </button>
            </div>
        }))
    }
}

/// Totals and how often the values are read.
fn status_bar(state: AppState) -> impl View {
    let (summary, interval, paused, rows) =
        (state.summary, state.interval, state.paused, state.rows);
    let count = memo(move || {
        let total = summary.get()?.count;
        Some((rows.with(Vec::len), total))
    });
    let processes = move || match count.get() {
        None => String::new(),
        Some((shown, total)) if shown == total => format!("{total} processes"),
        Some((shown, total)) => format!("{shown} of {total} processes"),
    };
    let uptime = memo(move || {
        let summary = summary.get()?;
        // Whole minutes, so the line does not change with every sample.
        let seconds = summary.now.checked_sub(summary.booted?)?;
        Some(seconds - seconds % 60)
    });
    let uptime = move || {
        uptime.get().map_or_else(String::new, |seconds| {
            format!("Up {}", crate::format::span(seconds))
        })
    };
    let sampling = move || {
        if paused.get() {
            String::from("Paused")
        } else {
            format!("Sampling every {} s", interval.get().as_secs())
        }
    };
    view! {
        <div class="flex h-7 shrink-0 items-center gap-4 border-t border-border bg-chrome px-4 text-xs text-muted-foreground">
            <span test_id="status-count">{processes}</span>
            <span class="flex-1">{uptime}</span>
            <span class="flex items-center gap-1.5" role="status" test_id="status-sampling">
                {sampling}
            </span>
        </div>
    }
}
