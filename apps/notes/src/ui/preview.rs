//! The rendered note.

use std::rc::Rc;

use rui::prelude::*;
use rui::view::{For, Show};

use super::items::markdown::{Markdown, MarkdownProps};
use crate::state::AppState;
use crate::state::document::Document;
use crate::vault::document::ReadOnly;
use crate::vault::links::to_markdown;

const READING: Class = tw!("font-reading text-[17px] leading-[1.7] gap-4");

pub(super) fn preview(state: AppState) -> impl View {
    let active = state.active();
    let documents = state.documents();
    // At most one entry, so switching tabs rebuilds the page.
    let current = memo(move || {
        let id = active.get();
        documents.with(|documents| {
            documents
                .iter()
                .filter(|document| Some(document.id) == id)
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    For::new(
        current,
        |document: &Rc<Document>| document.id,
        move |document| page(state.clone(), Rc::clone(document)),
    )
}

fn page(state: AppState, document: Rc<Document>) -> impl View {
    let read_only = document.read_only;
    let too_large = memo(move || read_only.get() == Some(ReadOnly::TooLarge));
    Show::new(
        move || too_large.get(),
        || {
            view! {
                <div class="flex h-full w-full items-center justify-center p-6" role="status">
                    <p class="max-w-xs text-center text-[13px] text-muted-foreground">
                        "The preview is off for notes over 64 KiB. The text is in the editor."
                    </p>
                </div>
            }
        },
        move || rendered(state.clone(), Rc::clone(&document)),
    )
}

fn rendered(state: AppState, document: Rc<Document>) -> impl View {
    let index = state.index();
    let settled = document.settled;
    let path = document.path;
    let source = memo(move || {
        let from = path.get();
        index.with(|index| {
            settled.with(|text| to_markdown(text, |target| index.resolve(target, &from).is_some()))
        })
    });
    let images = {
        let state = state.clone();
        memo(move || settled.with(|text| state.images(&path.get(), text)))
    };
    let blank = memo(move || settled.with(|text| text.trim().is_empty()));
    let follow = state.clone();
    let toggle = state;
    let target = Rc::clone(&document);
    view! {
        <div class="h-full w-full overflow-y-auto" test_id="preview">
            <div class="mx-auto flex w-full max-w-[720px] flex-col px-10 py-8">
                {Show::new(
                    move || blank.get(),
                    || view! {
                        <p class="text-[13px] text-muted-foreground">"Nothing to preview yet."</p>
                    },
                    || (),
                )}
                <Markdown
                    source={source}
                    streaming={false}
                    images={images}
                    class={READING}
                    on_link={move |url: String| follow.follow_link(&path.get_untracked(), &url)}
                    on_task_toggle={move |(index, checked): (usize, bool)| {
                        toggle.toggle_task(&target, index, checked);
                    }}
                />
            </div>
        </div>
    }
}
