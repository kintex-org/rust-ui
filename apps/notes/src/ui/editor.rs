//! One editor per tab, with the notices about the note's file above it.

use std::rc::Rc;

use rui::prelude::*;
use rui::primitives::text_area::{TextArea, TextAreaProps};
use rui::primitives::virtual_list::{RowHeightMode, VirtualList};
use rui::view::{For, Show};

use super::common::when;
use super::items::button::{Button, ButtonProps, Size, Variant};
use super::items::spinner::{Spinner, SpinnerProps};
use super::workspace::notice;
use crate::state::AppState;
use crate::state::document::{Document, Load, SaveState};
use crate::vault::document::ReadOnly;

const TEXT: Class = tw!(
    "h-full w-full max-w-[820px] bg-transparent px-10 py-7 font-mono text-[14px] leading-[1.7] text-foreground outline-none"
);
/// Lines longer than this are split in the read-only view, so one huge line
/// cannot stall it.
const LONGEST_ROW: usize = 2_000;

pub(super) fn editors(state: AppState) -> impl View {
    let documents = state.documents();
    For::new(
        documents,
        |document: &Rc<Document>| document.id,
        move |document| editor(state.clone(), Rc::clone(document)),
    )
}

fn editor(state: AppState, document: Rc<Document>) -> impl View {
    let id = document.id;
    let active = state.active();
    let load = document.load;
    let phase = memo(move || match load.get() {
        Load::Loading => 0,
        Load::Ready => 1,
        Load::Failed(_) => 2,
    });
    let body_state = state.clone();
    let body_document = Rc::clone(&document);
    let body = For::new(
        move || vec![phase.get()],
        |phase| *phase,
        move |phase| match phase {
            0 => AnyView::new(view! {
                <div class="flex items-center gap-2 p-6 text-[13px] text-muted-foreground">
                    <Spinner label={String::from("Reading the note")} />
                    "Reading…"
                </div>
            }),
            1 => AnyView::new(content(body_state.clone(), Rc::clone(&body_document))),
            _ => AnyView::new(unreadable(body_state.clone(), Rc::clone(&body_document))),
        },
    );
    view! {
        <div
            class={when(
                move || active.get() == Some(id),
                tw!("flex h-full min-h-0 w-full flex-col"),
                tw!("hidden"),
            )}
            test_id="note"
        >
            {banner(state, document)}
            <div class="flex min-h-0 flex-1 justify-center">{body}</div>
        </div>
    }
}

fn unreadable(state: AppState, document: Rc<Document>) -> impl View {
    let load = document.load;
    let message = move || match load.get() {
        Load::Failed(message) => message,
        _ => String::new(),
    };
    let id = document.id;
    view! {
        <div class="flex w-full flex-col items-center justify-center gap-2 p-6" role="alert">
            <p class="text-sm font-medium">"This note cannot be read."</p>
            <p class="text-[13px] text-muted-foreground">{message}</p>
            <Button size={Size::Sm} variant={Variant::Outline} on_press={move || state.drop_document(id)}>
                "Close tab"
            </Button>
        </div>
    }
}

fn action(label: &'static str, on_press: impl Fn() + 'static) -> impl View {
    view! {
        <Button size={Size::Xs} variant={Variant::Outline} on_press={on_press}>
            {label}
        </Button>
    }
}

/// What is wrong with the file, and what can be done about it.
fn banner(state: AppState, document: Rc<Document>) -> impl View {
    let save = document.state;
    let read_only = document.read_only;
    let kind = memo(move || match (save.get(), read_only.get()) {
        (SaveState::Conflict, _) => 1,
        (SaveState::Deleted, _) => 2,
        (SaveState::Failed(_), _) => 3,
        (_, Some(ReadOnly::TooLarge)) => 4,
        (_, Some(ReadOnly::NotText)) => 5,
        _ => 0,
    });
    let id = document.id;
    For::new(
        move || vec![kind.get()],
        |kind| *kind,
        move |kind| {
            let state = state.clone();
            match kind {
                1 => {
                    let state = state.clone();
                    AnyView::new(notice(
                        "This note changed on disk while you were editing it.",
                        action("Choose a version", move || state.save_now()),
                    ))
                }
                2 => {
                    let closing = state.clone();
                    AnyView::new(notice(
                        "This note was deleted or moved by another program.",
                        view! {
                            <div class="flex gap-2">
                                {action("Save it again", move || state.restore(id))}
                                {action("Close without saving", move || closing.drop_document(id))}
                            </div>
                        },
                    ))
                }
                3 => AnyView::new(notice(
                    move || match save.get() {
                        SaveState::Failed(message) => format!("Not saved. {message}"),
                        _ => String::new(),
                    },
                    action("Try again", move || state.save_now()),
                )),
                4 => AnyView::new(notice(
                    "Read-only: notes over 64 KiB are too slow to edit here.",
                    (),
                )),
                5 => AnyView::new(notice(
                    "Read-only: this file is not UTF-8 text. It will not be changed.",
                    (),
                )),
                _ => AnyView::new(()),
            }
        },
    )
}

fn content(state: AppState, document: Rc<Document>) -> impl View {
    let read_only = document.read_only;
    let fixed = memo(move || read_only.get().is_some());
    let text = Rc::clone(&document);
    Show::new(
        move || fixed.get(),
        move || lines(&text),
        move || text_area(state.clone(), Rc::clone(&document)),
    )
}

fn text_area(state: AppState, document: Rc<Document>) -> impl View {
    let path = document.path;
    let handle = document.editor.borrow().clone();
    let value = document.text;
    TextArea(
        TextAreaProps::builder()
            .value(value)
            .handle(handle)
            .label(move || path.with(|path| format!("Text of {}", path.stem())))
            .placeholder("Start writing. [[Name]] links to another note.")
            .on_change(move |next: String| state.edit(&document, next))
            .class(TEXT)
            .test_id("editor")
            .build(),
    )
}

/// The read-only view of a note that is not edited here. Only the rows in view
/// are laid out.
fn lines(document: &Rc<Document>) -> impl View + use<> {
    let text = document.text;
    let rows = memo(move || text.with(|text| split_rows(text)));
    VirtualList::new(
        rows,
        |row: &(usize, Rc<str>)| row.0,
        |row: &(usize, Rc<str>), _| {
            let text = row.1.to_string();
            view! {
                <div class="w-full whitespace-pre-wrap px-10 font-mono text-[14px] leading-[1.7]">
                    {text}
                </div>
            }
        },
    )
    .row_height_mode(RowHeightMode::Measured { estimated: 24.0 })
    .class(tw!("h-full w-full max-w-[820px] py-4"))
    .label("Note text, read-only")
}

fn split_rows(text: &str) -> Vec<(usize, Rc<str>)> {
    let mut rows = Vec::new();
    for line in text.split('\n') {
        let mut rest = line;
        loop {
            let end = rest
                .char_indices()
                .nth(LONGEST_ROW)
                .map_or(rest.len(), |(at, _)| at);
            let (row, more) = rest.split_at(end);
            // An empty line still takes its height.
            rows.push((rows.len(), Rc::from(if row.is_empty() { " " } else { row })));
            rest = more;
            if rest.is_empty() {
                break;
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_are_split_on_character_boundaries() {
        let rows = split_rows(&format!("a\n\n{}", "ä".repeat(LONGEST_ROW + 1)));
        let lengths: Vec<usize> = rows.iter().map(|row| row.1.chars().count()).collect();
        assert_eq!(lengths, [1, 1, LONGEST_ROW, 1]);
    }
}
