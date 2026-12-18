//! The detail panel: the selected note, loaded by id through a `resource`.

use rui::prelude::*;
use rui::reactive::ResourceState;

use crate::api::{ApiError, Note};
use crate::icons::{self, icon};
use crate::state::AppState;
use crate::theme;

/// Layout class of the detail toolbar buttons.
const BUTTON: Class = tw!(
    "flex h-9 items-center justify-center gap-2 rounded-lg border px-3 text-sm font-medium transition-colors"
);
/// Layout class of the retry button in the error state.
const RETRY: Class = tw!(
    "mt-3 flex h-9 items-center justify-center gap-2 rounded-lg px-3 text-sm font-medium transition-colors"
);
/// Layout class of the status pill.
const PILL: Class = tw!("rounded-full px-2.5 py-0.5 text-xs font-medium");

/// Renders one state of the detail resource.
fn detail_content(
    state: &AppState,
    content: ResourceState<Option<Result<Note, ApiError>>>,
) -> AnyView {
    let dark = state.dark;
    match content {
        ResourceState::Pending => AnyView::new(view! {
            <div class="flex flex-col gap-3 p-8" test_id="detail-loading">
                <div class={theme::SKELETON.merged(dark, tw!("h-7 w-56 rounded-lg animate-pulse"))} />
                <div class={theme::SKELETON.merged(dark, tw!("h-4 w-full rounded-md animate-pulse"))} />
                <div class={theme::SKELETON.merged(dark, tw!("h-4 w-2/3 rounded-md animate-pulse"))} />
            </div>
        }),
        ResourceState::Ready(None) => AnyView::new(view! {
            <div
                class={theme::MUTED.merged(dark, tw!("flex flex-1 flex-col items-center justify-center gap-3"))}
                test_id="detail-empty"
            >
                {icon(icons::NOTE, tw!("h-10 w-10"))}
                <span class="text-sm">"Select a note from the list."</span>
            </div>
        }),
        ResourceState::Ready(Some(Err(error))) => {
            let message = error.to_string();
            let on_retry = {
                let state = state.clone();
                move |_cx: &mut EventCtx<'_>| state.detail_retry.update(|retry| *retry += 1)
            };
            AnyView::new(view! {
                <div class="flex flex-col items-start p-8" test_id="detail-error">
                    <span class={theme::ERROR_TEXT.merged(dark, tw!("text-sm"))}>
                        {message}
                    </span>
                    <button
                        role="button"
                        label="Reload"
                        test_id="detail-retry"
                        class={theme::PRIMARY_BUTTON.merged(dark, RETRY)}
                        on:click={on_retry}
                    >
                        {icon(icons::REFRESH, tw!("h-4 w-4"))}
                        "Reload"
                    </button>
                </div>
            })
        }
        ResourceState::Ready(Some(Ok(note))) => {
            let on_edit = {
                let state = state.clone();
                let id = note.id;
                move |_cx: &mut EventCtx<'_>| state.open_edit(id)
            };
            let on_delete = {
                let state = state.clone();
                move |_cx: &mut EventCtx<'_>| state.request_delete()
            };
            let (done_text, pill) = if note.done {
                ("done", theme::PILL_DONE)
            } else {
                ("open", theme::PILL_OPEN)
            };
            AnyView::new(view! {
                <div class="flex min-h-0 flex-1 flex-col" test_id="detail-note">
                    <div class={theme::BAR.merged(dark, tw!("flex items-center justify-between gap-4 border-b px-8 py-4"))}>
                        <div class="flex min-w-0 items-center gap-3">
                            <span class="truncate text-lg font-semibold" test_id="detail-title">
                                {note.title.clone()}
                            </span>
                            <span class={pill.merged(dark, PILL)} test_id="detail-status">
                                {done_text}
                            </span>
                        </div>
                        <div class="flex shrink-0 items-center gap-2">
                            <button
                                role="button"
                                label="Edit"
                                test_id="detail-edit"
                                class={theme::QUIET_BUTTON.merged(dark, BUTTON)}
                                on:click={on_edit}
                            >
                                {icon(icons::PENCIL, tw!("h-4 w-4"))}
                                "Edit"
                            </button>
                            <button
                                role="button"
                                label="Delete"
                                test_id="detail-delete"
                                class={theme::DANGER_SOFT_BUTTON.merged(dark, BUTTON.merge(tw!("border-transparent")))}
                                on:click={on_delete}
                            >
                                {icon(icons::TRASH, tw!("h-4 w-4"))}
                                "Delete"
                            </button>
                        </div>
                    </div>
                    <div class="min-h-0 flex-1 overflow-y-auto px-8 py-6">
                        <p class="max-w-2xl whitespace-pre-wrap text-base leading-7" test_id="detail-body">
                            {note.body.clone()}
                        </p>
                        <p class={theme::MUTED.merged(dark, tw!("mt-8 text-xs"))}>
                            {format!("Id {}", note.id)}
                        </p>
                    </div>
                </div>
            })
        }
        // The loader future cannot fail; this arm is unreachable.
        ResourceState::Failed(message) => AnyView::new(view! {
            <div class="p-8" test_id="detail-error">
                <span class={theme::ERROR_TEXT.merged(dark, tw!("text-sm"))}>{message}</span>
            </div>
        }),
    }
}

/// The detail panel for the selected note.
///
/// The note is loaded by id through [`AppState::detail_resource`]: a
/// `resource` whose loader awaits the blocking `get` on a worker thread via a
/// oneshot. Changing the selection cancels the previous load and discards
/// late results; the panel shows its own loading, empty, and error states,
/// and the error state retries by bumping `detail_retry`.
#[component]
pub fn DetailPanel(state: AppState) -> impl View {
    let dark = state.dark;
    let detail = state.detail_resource();
    let content_state = state.clone();
    let content = move || detail_content(&content_state, detail.state());
    view! {
        <div
            class={theme::PANEL.merged(dark, tw!("flex min-w-0 flex-1 flex-col"))}
            role="region"
            label="Details"
            test_id="detail-panel"
        >
            {content}
        </div>
    }
}
