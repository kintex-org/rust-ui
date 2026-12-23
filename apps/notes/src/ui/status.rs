//! The line under the note: where it is, what links to it and whether it is
//! saved.

use rui::icons::LINK;
use rui::prelude::*;
use rui::view::For;

use super::common::{glyph, secondary_press, when};
use super::items::popover::{
    Align, Popover, PopoverContent, PopoverContentProps, PopoverProps, PopoverTrigger,
    PopoverTriggerProps, Side,
};
use crate::state::AppState;
use crate::state::document::SaveState;
use crate::vault::document::ReadOnly;
use crate::vault::index::Backlink;

pub(super) fn status(state: AppState) -> impl View {
    let active = state.active();
    let lookup = state.clone();
    // The active note's signals; rebuilt when the tab changes.
    For::new(
        move || vec![active.get()],
        |id| *id,
        move |id| match id.and_then(|id| lookup.document(id)) {
            Some(document) => AnyView::new(bar(state.clone(), &document)),
            None => AnyView::new(()),
        },
    )
}

fn bar(state: AppState, document: &crate::state::document::Document) -> impl View {
    let path = document.path;
    let save = document.state;
    let read_only = document.read_only;
    let settled = document.settled;
    let location = move || path.with(|path| path.as_str().to_string());
    let words = memo(move || settled.with(|text| text.split_whitespace().count()));
    let count = move || match words.get() {
        1 => String::from("1 word"),
        count => format!("{count} words"),
    };
    let label = memo(move || {
        String::from(match (read_only.get(), save.get()) {
            (Some(ReadOnly::TooLarge | ReadOnly::NotText), SaveState::Saved) => "Read-only",
            (_, SaveState::Saved) => "Saved",
            (_, SaveState::Unsaved) => "Unsaved",
            (_, SaveState::Saving) => "Saving…",
            (_, SaveState::Failed(_)) => "Save failed",
            (_, SaveState::Conflict) => "Conflict",
            (_, SaveState::Deleted) => "Deleted on disk",
        })
    });
    let troubled = move || {
        matches!(
            save.get(),
            SaveState::Failed(_) | SaveState::Conflict | SaveState::Deleted
        )
    };
    view! {
        <footer
            class="flex h-7 shrink-0 items-center gap-4 border-t border-border px-3 text-[12px] text-muted-foreground"
            label="Note status"
        >
            <span class="min-w-0 flex-1 truncate" test_id="note-path">{location}</span>
            {backlinks(state, path)}
            <span class="shrink-0" test_id="word-count">{count}</span>
            <span
                class={when(troubled, tw!("shrink-0 font-medium text-destructive-text"), tw!("shrink-0"))}
                role="status"
                label={move || label.get()}
                test_id="save-state"
            >
                {label}
            </span>
        </footer>
    }
}

fn backlinks(state: AppState, path: rui::reactive::Signal<crate::vault::NotePath>) -> impl View {
    let index = state.index();
    let links = memo(move || path.with(|path| index.with(|index| index.backlinks(path))));
    let open = signal(false);
    let summary = move || match links.with(Vec::len) {
        0 => String::from("No backlinks"),
        1 => String::from("1 backlink"),
        count => format!("{count} backlinks"),
    };
    view! {
        <Popover open={open} on_open_change={move |next: bool| open.set(next)}>
            <PopoverTrigger
                class={tw!("flex h-5 shrink-0 cursor-pointer items-center gap-1 rounded border-0 bg-transparent px-1 text-[12px] font-normal text-muted-foreground shadow-none outline-none hover:bg-accent hover:text-accent-foreground focus-visible:ring-2 focus-visible:ring-ring dark:bg-transparent dark:hover:bg-accent")}
            >
                {glyph(LINK, tw!("size-3"))}
                <span test_id="backlink-count">{summary}</span>
            </PopoverTrigger>
            {PopoverContent(
                PopoverContentProps::builder()
                    .side(Side::Top)
                    .align(Align::End)
                    .class(tw!("w-80 p-1"))
                    .content(move || linking(state.clone(), links.get_untracked(), open))
                    .build(),
            )}
        </Popover>
    }
}

fn linking(state: AppState, links: Vec<Backlink>, open: rui::reactive::Signal<bool>) -> impl View {
    let empty = links.is_empty().then(|| {
        view! {
            <p class="px-2 py-1.5 text-[12px] text-muted-foreground">
                "No note links here yet. Write [[" "Name" "]] in another note."
            </p>
        }
    });
    let mut list = div().class(tw!("flex max-h-72 flex-col overflow-y-auto"));
    for link in links {
        let state = state.clone();
        let target = link.path.clone();
        let name = link.path.stem().to_string();
        let line = link.line;
        list = list.child(view! {
            <button
                class="flex w-full flex-col items-start gap-0.5 rounded px-2 py-1.5 text-left outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring"
                test_id="backlink"
                on:press={move |cx: &mut EventCtx<'_>| {
                    if !secondary_press(cx) {
                        open.set(false);
                        state.open_note(&target);
                    }
                }}
            >
                <span class="w-full truncate text-[13px] font-medium text-foreground">{name}</span>
                <span class="w-full truncate text-[12px] text-muted-foreground">{line}</span>
            </button>
        });
    }
    view! {
        <>
            {empty}
            {list}
        </>
    }
}
