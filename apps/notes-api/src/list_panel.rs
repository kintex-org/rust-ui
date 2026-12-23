//! The list panel: search field, note rows, and the loading, empty, and
//! error states.
//!
//! The scroll area content is built by one dynamic content closure that
//! depends only on a memo of the content kind (skeleton, error, empty, rows):
//! data changes such as loading a page, saving, creating, or deleting a note
//! leave the kind unchanged, so the closure does not re-run and the `For`
//! keys reconcile the rows in place. `view!` evaluates `Show` and `For`
//! bodies as `FnMut` closures, so everything they return must be constructed
//! fresh inside the body from cloned handles — the builder functions below
//! take the state by value and clone what they need.

use rui::events::{InputEvent, Key, KeyState, NamedKey};
use rui::prelude::*;
use rui::primitives::text_input::{TextInput, TextInputProps};

use crate::api::Note;
use crate::icons::{self, icon};
use crate::state::{AppState, ListState};
use crate::theme;
use crate::widgets::LoadMoreOnScrollEnd;

/// Layout class of the search field.
const SEARCH: Class = tw!("w-full rounded-lg border py-2 pl-9 pr-3 text-sm");
/// Layout class of a note row; the theme classes merge over it.
const ROW: Class =
    tw!("flex cursor-pointer items-center gap-3 rounded-lg px-3 py-2 text-sm transition-colors");
/// Layout class of a skeleton row shown while the first page loads.
const SKELETON_ROW: Class = tw!("mx-2 my-1.5 h-11 rounded-lg animate-pulse");
/// Layout class of the panel footer with the load-more button.
const FOOTER: Class = tw!("flex items-center justify-between gap-2 border-t px-4 py-2.5 text-xs");
/// Layout class of the load-more button.
const LOAD_MORE: Class = tw!(
    "flex h-8 items-center justify-center rounded-lg border px-3 text-xs font-medium transition-colors"
);
/// Layout class of the retry button in the error state.
const RETRY: Class = tw!(
    "mt-3 flex h-8 items-center justify-center gap-2 rounded-lg px-3 text-xs font-medium transition-colors"
);

/// Activates a row on Enter or Space.
fn row_key(cx: &mut EventCtx<'_>, activate: impl FnOnce()) {
    let InputEvent::Key(key) = cx.input() else {
        return;
    };
    if key.state != KeyState::Pressed {
        return;
    }
    if matches!(
        &key.key,
        Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space)
    ) {
        activate();
        cx.prevent_default();
    }
}

/// Builds one note row.
///
/// The row reads the title, preview, and done flag reactively from the notes
/// signal, so a saved note updates in place while the row keeps its node.
fn note_row(state: AppState, id: u64) -> impl View {
    let selected = state.selected;
    let dark = state.dark;
    let note = {
        let state = state.clone();
        memo(move || state.notes.get().iter().find(|note| note.id == id).cloned())
    };
    let title = memo(move || note.get().map(|note| note.title).unwrap_or_default());
    let preview = memo(move || {
        note.get()
            .map(|note| note.body.lines().next().unwrap_or_default().to_string())
            .unwrap_or_default()
    });
    let done = memo(move || note.get().is_some_and(|note| note.done));
    let class = move || {
        let is_dark = dark.get();
        let base = ROW
            .clone()
            .merge(theme::ROW.get(is_dark))
            .merge(theme::ROW_HOVER.get(is_dark));
        if selected.get() == Some(id) {
            base.merge(theme::ROW_SELECTED.get(is_dark))
        } else {
            base
        }
    };
    let on_click = {
        let state = state.clone();
        move |_cx: &mut EventCtx<'_>| state.select(id)
    };
    let on_key = {
        let state = state.clone();
        move |cx: &mut EventCtx<'_>| row_key(cx, || state.select(id))
    };
    let marker_class = move || {
        let pair = if done.get() {
            theme::ROW_ICON_DONE
        } else {
            theme::ROW_ICON_OPEN
        };
        tw!("shrink-0").merge(pair.get(dark.get()))
    };
    let marker_icon = move || {
        icon(
            if done.get() {
                icons::CIRCLE_CHECK
            } else {
                icons::CIRCLE
            },
            tw!("h-4 w-4"),
        )
    };
    view! {
        <div
            class={class}
            role="button"
            tabindex="0"
            label={title}
            test_id={format!("note-row-{id}")}
            on:click={on_click}
            on:key-down={on_key}
        >
            <span class={marker_class}>
                {marker_icon}
            </span>
            <div class="flex min-w-0 flex-col">
                <span class="truncate text-sm font-medium">{title}</span>
                <span class={theme::MUTED.merged(dark, tw!("truncate text-xs"))}>{preview}</span>
            </div>
        </div>
    }
}

/// The loading skeleton shown while the first page is in flight.
fn skeleton(dark: Signal<bool>) -> impl View {
    let rows = (0..5).map(|index| {
        view! {
            <div
                class={theme::SKELETON.merged(dark, SKELETON_ROW)}
                test_id={format!("skeleton-{index}")}
            />
        }
    });
    view! {
        <div class="flex flex-col py-1" test_id="list-skeleton">
            {rows.collect::<Vec<_>>()}
        </div>
    }
}

/// The error state with the message and a retry button.
fn error_state(state: AppState, message: String) -> impl View {
    let dark = state.dark;
    let on_retry = {
        let state = state.clone();
        move |_cx: &mut EventCtx<'_>| state.refresh()
    };
    view! {
        <div class="flex flex-col items-start p-4" test_id="list-error">
            <span class={theme::ERROR_TEXT.merged(dark, tw!("text-sm"))}>
                {message}
            </span>
            <button
                role="button"
                label="Try again"
                test_id="list-retry"
                class={theme::PRIMARY_BUTTON.merged(dark, RETRY)}
                on:click={on_retry}
            >
                {icon(icons::REFRESH, tw!("h-3.5 w-3.5"))}
                "Try again"
            </button>
        </div>
    }
}

/// The empty state shown when no note matches the query.
fn empty_state(state: AppState) -> impl View {
    let dark = state.dark;
    view! {
        <div
            class={theme::MUTED.merged(dark, tw!("flex flex-col items-center gap-2 px-4 py-10 text-center"))}
            test_id="list-empty"
        >
            {icon(icons::SEARCH, tw!("h-6 w-6"))}
            <span class="text-sm">"No notes found."</span>
        </div>
    }
}

/// The loaded rows.
fn rows_state(state: AppState) -> impl View {
    let notes = state.notes;
    view! {
        <div class="flex flex-col gap-0.5 p-2">
            <For each={notes} key={|note: &Note| note.id}>
                {note_row(state.clone(), item.id)}
            </For>
        </div>
    }
}

/// Which content the list shows.
///
/// The dynamic content closure depends only on a memo of this enum, and the
/// memo notifies only when the kind changes. Loading a page, saving,
/// creating, or deleting a note changes the notes signal but not the kind,
/// so the rows keep their nodes and the `For` keys reconcile them.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ListContent {
    /// The skeleton while the first page loads.
    Skeleton,
    /// The error state with its message.
    Error(String),
    /// The empty state when no note matches the query.
    Empty,
    /// The loaded note rows.
    Rows,
}

/// The footer with the loaded count and the load-more button.
fn footer(state: AppState) -> impl View {
    let dark = state.dark;
    let notes = state.notes;
    let total = state.total;
    let has_more = state.has_more;
    let count_text = move || format!("{} of {}", notes.get().len(), total.get());
    view! {
        <div class={theme::FOOTER.merged(dark, FOOTER)}>
            <span class={theme::MUTED.merged(dark, tw!("text-xs"))} test_id="list-count">
                {count_text}
            </span>
            <Show when={has_more}>
                {load_more_button(state.clone())}
            </Show>
        </div>
    }
}

/// The load-more button; built inside the `Show` body so the handler and the
/// label are constructed fresh on every evaluation.
fn load_more_button(state: AppState) -> impl View {
    let dark = state.dark;
    let list_state = state.list_state;
    let on_load_more = {
        let state = state.clone();
        move |_cx: &mut EventCtx<'_>| state.load_more()
    };
    let label = move || {
        if matches!(list_state.get(), ListState::Loading) {
            String::from("Loading …")
        } else {
            String::from("Load more")
        }
    };
    view! {
        <button
            role="button"
            label="Load more"
            test_id="load-more"
            class={theme::QUIET_BUTTON.merged(dark, LOAD_MORE)}
            on:click={on_load_more}
        >
            {label}
        </button>
    }
}

/// The list panel with the search field and the note list.
///
/// The search field debounces its input on the tree clock (see
/// [`AppState::on_search_input`]); the list shows a skeleton while the first
/// page loads, an empty state when nothing matches, and an error state with a
/// retry button when the last request failed. Scrolling near the list end
/// loads the next page automatically (see [`LoadMoreOnScrollEnd`]); the
/// footer button remains as a manual alternative.
#[component]
pub fn ListPanel(state: AppState) -> impl View {
    let dark = state.dark;
    let on_search = {
        let state = state.clone();
        move |text: String| state.on_search_input(text)
    };
    let search_value = {
        let state = state.clone();
        move || state.search_text.get()
    };
    let content_kind = {
        let state = state.clone();
        memo(move || {
            let empty = state.notes.get().is_empty();
            match state.list_state.get() {
                ListState::Loading if empty => ListContent::Skeleton,
                ListState::Error(message) => ListContent::Error(message),
                ListState::Ready if empty => ListContent::Empty,
                _ => ListContent::Rows,
            }
        })
    };
    let content_state = state.clone();
    let content = move || match content_kind.get() {
        ListContent::Skeleton => AnyView::new(skeleton(dark)),
        ListContent::Error(message) => AnyView::new(error_state(content_state.clone(), message)),
        ListContent::Empty => AnyView::new(empty_state(content_state.clone())),
        ListContent::Rows => AnyView::new(rows_state(content_state.clone())),
    };
    let footer_state = state.clone();
    view! {
        <div
            class={theme::SIDEBAR.merged(dark, tw!("flex h-full w-80 shrink-0 flex-col border-r"))}
            role="region"
            label="Notes"
            test_id="list-panel"
        >
            <div class="relative p-3">
                <TextInput
                    test_id="search"
                    label="Search"
                    placeholder="Search …"
                    value={search_value}
                    on:change={on_search}
                    node_ref={state.search_ref.clone()}
                    class={theme::INPUT.merged(dark, SEARCH)}
                />
                <span class={theme::MUTED.merged(dark, tw!("pointer-events-none absolute left-6 top-6"))}>
                    {icon(icons::SEARCH, tw!("h-4 w-4"))}
                </span>
            </div>
            {LoadMoreOnScrollEnd::new(state.clone(), view! {
                <div class="min-h-0 flex-1 overflow-y-auto" test_id="note-list">
                    {content}
                </div>
            })}
            {footer(footer_state)}
        </div>
    }
}
