//! Names for new things, confirmations and the questions about conflicting
//! changes.

use rui::prelude::*;
use rui::primitives::text_input::{TextInput, TextInputProps};

use super::items::alert_dialog::{
    AlertDialog, AlertDialogContent, AlertDialogContentProps, AlertDialogDescription,
    AlertDialogDescriptionProps, AlertDialogFooter, AlertDialogFooterProps, AlertDialogHeader,
    AlertDialogHeaderProps, AlertDialogOverlay, AlertDialogOverlayProps, AlertDialogProps,
    AlertDialogTitle, AlertDialogTitleProps,
};
use super::items::button::{Button, ButtonProps, Variant};
use super::items::dialog::{
    Dialog as DialogRoot, DialogContent, DialogContentProps, DialogDescription,
    DialogDescriptionProps, DialogFooter, DialogFooterProps, DialogHeader, DialogHeaderProps,
    DialogOverlay, DialogOverlayProps, DialogProps as DialogRootProps, DialogTitle,
    DialogTitleProps,
};
use crate::state::{AppState, Dialog};
use crate::vault::NotePath;

const NAME_INPUT: Class = tw!(
    "flex h-9 w-full min-w-0 overflow-hidden rounded-md border border-input bg-transparent px-3 py-1 text-sm text-foreground outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50"
);

pub(super) fn dialogs(state: AppState) -> impl View {
    view! {
        <>
            {naming(state.clone())}
            {question(state)}
        </>
    }
}

fn place(folder: &NotePath) -> String {
    if folder.is_root() {
        String::from("At the top of the notes folder.")
    } else {
        format!("In {}.", folder.as_str())
    }
}

/// The dialog that asks for a name.
fn naming(state: AppState) -> impl View {
    let dialog = state.dialog();
    let open = memo(move || {
        dialog.with(|dialog| {
            matches!(
                dialog,
                Some(Dialog::NewNote { .. } | Dialog::NewFolder { .. } | Dialog::Rename { .. })
            )
        })
    });
    let closing = state.clone();
    view! {
        <DialogRoot
            open={open}
            on_open_change={move |next: bool| {
                if !next {
                    closing.close_dialog();
                }
            }}
        >
            <DialogOverlay />
            {DialogContent(
                DialogContentProps::builder()
                    .class(tw!("sm:max-w-sm"))
                    .show_close_button(false)
                    .content(move || name_form(state.clone()))
                    .build(),
            )}
        </DialogRoot>
    }
}

fn name_form(state: AppState) -> impl View {
    let (title, description, confirm) = match state.dialog().get_untracked() {
        Some(Dialog::NewFolder { folder }) => ("New folder", place(&folder), "Create folder"),
        Some(Dialog::Rename { path }) => {
            ("Rename", format!("Currently {}.", path.as_str()), "Rename")
        }
        Some(Dialog::NewNote { folder }) => ("New note", place(&folder), "Create note"),
        _ => ("", String::new(), ""),
    };
    let input = state.input();
    let error = state.input_error();
    let enter = state.clone();
    let submit = state.clone();
    let cancel = state;
    view! {
        <>
            <DialogHeader>
                <DialogTitle>{title}</DialogTitle>
                <DialogDescription>{description}</DialogDescription>
            </DialogHeader>
            <div class="flex flex-col gap-1.5">
                {TextInput(
                    TextInputProps::builder()
                        .value(input)
                        .label("Name")
                        .placeholder("Name")
                        .class(NAME_INPUT)
                        .on_change(move |next: String| {
                            input.set(next);
                            error.set(None);
                        })
                        .on_submit(move || enter.submit_dialog())
                        .build(),
                )}
                <p
                    class={super::common::when(
                        move || error.with(Option::is_some),
                        tw!("text-[13px] text-destructive-text"),
                        tw!("hidden"),
                    )}
                    role="alert"
                    test_id="name-error"
                >
                    {move || error.get().unwrap_or_default()}
                </p>
            </div>
            <DialogFooter>
                <Button variant={Variant::Outline} on_press={move || cancel.close_dialog()}>
                    "Cancel"
                </Button>
                <Button on_press={move || submit.submit_dialog()}>{confirm}</Button>
            </DialogFooter>
        </>
    }
}

/// Confirmations that need an answer before anything else.
fn question(state: AppState) -> impl View {
    let dialog = state.dialog();
    let open = memo(move || {
        dialog.with(|dialog| {
            matches!(
                dialog,
                Some(
                    Dialog::ConfirmTrash { .. }
                        | Dialog::Conflict { .. }
                        | Dialog::Deleted { .. }
                        | Dialog::Unsaved { .. }
                )
            )
        })
    });
    let closing = state.clone();
    view! {
        <AlertDialog
            open={open}
            on_open_change={move |next: bool| {
                if !next {
                    closing.close_dialog();
                }
            }}
        >
            <AlertDialogOverlay />
            {AlertDialogContent(
                AlertDialogContentProps::builder()
                    .content(move || answer(state.clone()))
                    .build(),
            )}
        </AlertDialog>
    }
}

fn button(
    label: &'static str,
    variant: Variant,
    test_id: &'static str,
    on_press: impl Fn() + 'static,
) -> impl View {
    view! {
        <div class="flex" test_id={test_id}>
            <Button variant={variant} class={tw!("w-full")} on_press={on_press}>
                {label}
            </Button>
        </div>
    }
}

fn answer(state: AppState) -> AnyView {
    let name = |id: u64| {
        state
            .document(id)
            .map(|document| document.path.get_untracked().stem().to_string())
            .unwrap_or_default()
    };
    let cancel = {
        let state = state.clone();
        move || state.close_dialog()
    };
    let (title, description, actions) = match state.dialog().get_untracked() {
        Some(Dialog::ConfirmTrash { path }) => {
            let state = state.clone();
            let shown = if path.name().ends_with(".md") {
                path.stem()
            } else {
                path.name()
            };
            (
                format!("Move “{shown}” to the trash?"),
                String::from("It goes to the .trash folder inside your notes folder."),
                AnyView::new(view! {
                    <>
                        {button("Cancel", Variant::Outline, "cancel", cancel)}
                        {button("Move to trash", Variant::Destructive, "confirm-trash", move || {
                            state.submit_dialog();
                        })}
                    </>
                }),
            )
        }
        Some(Dialog::Conflict { doc }) => {
            let theirs = state.clone();
            let copy = state.clone();
            let mine = state.clone();
            (
                format!("“{}” changed on disk", name(doc)),
                String::from(
                    "Another program changed this file while you had unsaved edits. Which version should the note keep?",
                ),
                AnyView::new(view! {
                    <>
                        {button("Load theirs", Variant::Outline, "load-theirs", move || theirs.load_theirs(doc))}
                        {button("Save a copy", Variant::Outline, "save-copy", move || copy.save_copy(doc))}
                        {button("Keep mine", Variant::Default, "keep-mine", move || mine.keep_mine(doc))}
                    </>
                }),
            )
        }
        Some(Dialog::Deleted { doc }) => {
            let discard = state.clone();
            let restore = state.clone();
            (
                format!("“{}” no longer exists", name(doc)),
                String::from("It was deleted or moved, and you have edits that are only here."),
                AnyView::new(view! {
                    <>
                        {button("Cancel", Variant::Outline, "cancel", cancel)}
                        {button("Discard edits", Variant::Destructive, "discard", move || {
                            discard.close_dialog();
                            discard.drop_document(doc);
                        })}
                        {button("Save it again", Variant::Default, "restore", move || restore.restore(doc))}
                    </>
                }),
            )
        }
        Some(Dialog::Unsaved { message }) => {
            let quit = state.clone();
            (
                String::from("Some changes are not saved"),
                message,
                AnyView::new(view! {
                    <>
                        <button
                            class="inline-flex h-9 cursor-pointer items-center justify-center rounded-md border border-border px-4 text-sm font-medium text-destructive-text outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring"
                            test_id="quit-anyway"
                            on:click={move |cx: &mut EventCtx<'_>| {
                                cx.window_command(quit.quit_without_saving());
                            }}
                        >
                            "Quit without saving"
                        </button>
                        {button("Keep editing", Variant::Default, "cancel", cancel)}
                    </>
                }),
            )
        }
        _ => (String::new(), String::new(), AnyView::new(())),
    };
    AnyView::new(view! {
        <>
            <AlertDialogHeader>
                <AlertDialogTitle>{title}</AlertDialogTitle>
                <AlertDialogDescription>{description}</AlertDialogDescription>
            </AlertDialogHeader>
            <AlertDialogFooter>{actions}</AlertDialogFooter>
        </>
    })
}
