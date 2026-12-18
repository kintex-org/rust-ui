//! The create/edit dialog with validation and the delete confirmation.

use rui::prelude::*;
use rui::primitives::text_area::{TextArea, TextAreaProps};
use rui::primitives::text_input::{TextInput, TextInputProps};
use rui::primitives::{alert_dialog, dialog};
use rui::reactive::on_cleanup;
use rui::view::SourceLocation;

use crate::state::AppState;
use crate::theme;

/// Layout class of the dialog layer: a full-screen flex container that
/// centers the panel.
const DIALOG_LAYER: Class =
    tw!("pointer-events-none fixed inset-0 flex items-center justify-center p-4");
/// Layout class of the visible editor panel inside the layer.
const EDITOR_PANEL: Class =
    tw!("pointer-events-auto w-[480px] max-w-full rounded-2xl border p-6 shadow-xl");
/// Layout class of the visible delete panel inside the layer.
const DELETE_PANEL: Class =
    tw!("pointer-events-auto w-[400px] max-w-full rounded-2xl border p-6 shadow-xl");
/// Layout class of the dialog text fields.
const FIELD: Class = tw!("w-full rounded-lg border px-3 py-2 text-sm");
/// Layout class of the dialog body field.
const BODY_FIELD: Class = tw!("min-h-32 w-full rounded-lg border px-3 py-2 text-sm");
/// Layout class of the dialog buttons.
const BUTTON: Class = tw!(
    "flex h-9 items-center justify-center rounded-lg border border-transparent px-4 text-sm font-medium transition-colors"
);

/// Refocuses the app root when the dialog leaves the tree.
///
/// The dialog primitives return focus to their trigger; these dialogs are
/// controlled and have none. The cleanup runs when the dialog subtree is
/// disposed, which is early enough that the modal focus trap no longer
/// rejects the focus request on the next frame.
fn refocus_on_close(state: AppState) -> impl View {
    component(
        "Dialog.RefocusRoot",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            on_cleanup(move || state.refocus_root());
        },
    )
}

/// The body of the create/edit dialog: title and body drafts, the validation
/// error, and the action buttons.
fn editor_body(state: AppState) -> impl View {
    let dark = state.dark;
    let heading = {
        let state = state.clone();
        move || {
            if state.editor.get().is_some_and(|editor| editor.id.is_some()) {
                String::from("Edit note")
            } else {
                String::from("New note")
            }
        }
    };
    let title_value = {
        let state = state.clone();
        move || {
            state
                .editor
                .get()
                .map(|editor| editor.title)
                .unwrap_or_default()
        }
    };
    let on_title = {
        let state = state.clone();
        move |text: String| state.update_draft(|editor| editor.title = text)
    };
    let body_value = {
        let state = state.clone();
        move || {
            state
                .editor
                .get()
                .map(|editor| editor.body)
                .unwrap_or_default()
        }
    };
    let on_body = {
        let state = state.clone();
        move |text: String| state.update_draft(|editor| editor.body = text)
    };
    let error_text = {
        let state = state.clone();
        move || {
            state
                .editor
                .get()
                .and_then(|editor| editor.error)
                .unwrap_or_default()
        }
    };
    let on_save = {
        let state = state.clone();
        move |_cx: &mut EventCtx<'_>| state.submit_editor()
    };
    let on_submit = {
        let state = state.clone();
        move || state.submit_editor()
    };
    let panel = move || EDITOR_PANEL.clone().merge(theme::SURFACE.get(dark.get()));
    view! {
        <div class={panel}>
            {refocus_on_close(state.clone())}
            <div class="flex flex-col gap-4">
                <dialog::Title class="text-lg font-semibold">{heading}</dialog::Title>
                <TextInput
                    test_id="editor-title"
                    label="Title"
                    value={title_value}
                    on:change={on_title}
                    on:submit={on_submit}
                    class={theme::INPUT.merged(dark, FIELD)}
                />
                <TextArea
                    test_id="editor-body"
                    label="Text"
                    value={body_value}
                    on:change={on_body}
                    class={theme::INPUT.merged(dark, BODY_FIELD)}
                />
                <p
                    class={theme::ERROR_TEXT.merged(dark, tw!("text-xs"))}
                    test_id="editor-error"
                >
                    {error_text}
                </p>
                <div class="flex justify-end gap-2 pt-2">
                    <dialog::Close
                        label="Cancel"
                        test_id="editor-cancel"
                        class={theme::QUIET_BUTTON.merged(dark, BUTTON)}
                    >
                        "Cancel"
                    </dialog::Close>
                    <button
                        role="button"
                        label="Save"
                        test_id="editor-save"
                        class={theme::PRIMARY_BUTTON.merged(dark, BUTTON)}
                        on:click={on_save}
                    >
                        "Save"
                    </button>
                </div>
            </div>
        </div>
    }
}

/// The create/edit dialog.
///
/// The dialog is controlled by `state.editor`; submitting validates the title
/// ([`crate::validate_title`]) and keeps the dialog open with the error
/// message when the draft is invalid. Creating runs optimistically (see
/// [`AppState::submit_editor`]).
#[component]
pub fn EditorDialog(state: AppState) -> impl View {
    let open = {
        let state = state.clone();
        move || state.editor.get().is_some()
    };
    let on_open_change = {
        let state = state.clone();
        move |open: bool| {
            if !open {
                state.close_editor();
            }
        }
    };
    let body_state = state.clone();
    view! {
        <dialog::Root open={open} on_open_change={on_open_change}>
            <dialog::Overlay
                class={theme::BACKDROP.merge(tw!("fixed inset-0"))}
                test_id="editor-overlay"
            />
            <dialog::Content
                class={DIALOG_LAYER}
                test_id="editor-content"
                content={move || editor_body(body_state.clone())}
            />
        </dialog::Root>
    }
}

/// The body of the delete confirmation.
fn delete_body(state: AppState) -> impl View {
    let dark = state.dark;
    let on_confirm = {
        let state = state.clone();
        move || state.confirm_delete()
    };
    let panel = move || DELETE_PANEL.clone().merge(theme::SURFACE.get(dark.get()));
    view! {
        <div class={panel}>
            {refocus_on_close(state.clone())}
            <div class="flex flex-col gap-4">
                <alert_dialog::Title label="Delete note?">
                    "Delete note?"
                </alert_dialog::Title>
                <alert_dialog::Description class={theme::MUTED.merged(dark, tw!("text-sm"))}>
                    "The note will be permanently deleted from the server."
                </alert_dialog::Description>
                <div class="flex justify-end gap-2 pt-2">
                    <alert_dialog::Cancel
                        label="Cancel"
                        test_id="delete-cancel"
                        class={theme::QUIET_BUTTON.merged(dark, BUTTON)}
                    >
                        "Cancel"
                    </alert_dialog::Cancel>
                    <alert_dialog::Action
                        label="Delete"
                        test_id="delete-confirm"
                        on_action={on_confirm}
                        class={theme::DANGER_BUTTON.merged(dark, BUTTON)}
                    >
                        "Delete"
                    </alert_dialog::Action>
                </div>
            </div>
        </div>
    }
}

/// The delete confirmation as an `AlertDialog`.
///
/// A click next to the content does not close it; the user must choose
/// Cancel or the destructive Action, which runs [`AppState::confirm_delete`].
#[component]
pub fn DeleteDialog(state: AppState) -> impl View {
    let open = {
        let state = state.clone();
        move || state.confirm_delete.get().is_some()
    };
    let on_open_change = {
        let state = state.clone();
        move |open: bool| {
            if !open {
                state.cancel_delete();
            }
        }
    };
    let body_state = state.clone();
    view! {
        <alert_dialog::Root open={open} on_open_change={on_open_change}>
            <alert_dialog::Overlay
                class={theme::BACKDROP.merge(tw!("fixed inset-0"))}
                test_id="delete-overlay"
            />
            <alert_dialog::Content
                class={DIALOG_LAYER}
                test_id="delete-content"
                content={move || delete_body(body_state.clone())}
            />
        </alert_dialog::Root>
    }
}
