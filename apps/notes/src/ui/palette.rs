//! Quick open, full-text search, commands and the target list for moving.

use std::ops::Range;

use rui::icons::{FILE_TEXT, FOLDER};
use rui::prelude::*;
use rui::view::For;

use super::common::keys;
use super::items::command::{
    CommandDialog, CommandDialogProps, CommandEmpty, CommandEmptyProps, CommandInput,
    CommandInputProps, CommandItem, CommandList, CommandListProps,
};
use crate::state::commands::Action;
use crate::state::{AppState, Choice, Palette};
use crate::vault::NotePath;
use crate::vault::search::{Hit, quick_open};
use crate::vault::text::fold;

/// Notes listed by quick open.
const LISTED: usize = 50;
/// Characters of a preview line kept before the match.
const LEAD: usize = 24;

/// One line of the palette.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    /// Unique among the entries of one list.
    id: String,
    title: String,
    detail: String,
    snippet: Option<(String, Option<Range<usize>>)>,
    choice: Choice,
}

fn folder_of(path: &NotePath) -> String {
    path.parent().as_str().to_string()
}

fn entries(state: &AppState) -> Vec<Entry> {
    let Some(palette) = state.palette().get() else {
        return Vec::new();
    };
    let query = state.query().get();
    let index = state.index().get();
    let words = fold(&query);
    let matches = |text: &str| {
        let text = fold(text);
        words.split_whitespace().all(|word| text.contains(word))
    };
    match palette {
        Palette::QuickOpen => quick_open(&index, &query, &state.recent(), LISTED)
            .into_iter()
            .map(|path| Entry {
                id: path.as_str().to_string(),
                title: path.stem().to_string(),
                detail: folder_of(&path),
                snippet: None,
                choice: Choice::Open(path),
            })
            .collect(),
        Palette::Search => {
            let results = state.results().get();
            let word = results
                .query
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_string();
            results
                .hits
                .into_iter()
                .map(
                    |Hit {
                         path,
                         line,
                         snippet,
                         highlight,
                         count,
                     }| Entry {
                        id: path.as_str().to_string(),
                        title: path.stem().to_string(),
                        detail: match count {
                            0 | 1 => folder_of(&path),
                            count => format!("{}  {count} matches", folder_of(&path))
                                .trim_start()
                                .to_string(),
                        },
                        snippet: (line > 0).then_some((snippet, highlight)),
                        choice: Choice::Match {
                            path,
                            line,
                            word: word.clone(),
                        },
                    },
                )
                .collect()
        }
        Palette::Commands => {
            let has_note = state.active().get().is_some();
            Action::ALL
                .into_iter()
                .filter(|action| !matches!(action, Action::Quit | Action::CommandPalette))
                .filter(|action| {
                    has_note
                        || !matches!(
                            action,
                            Action::Save | Action::CloseTab | Action::NextTab | Action::PreviousTab
                        )
                })
                .filter(|action| matches(action.label()))
                .map(|action| Entry {
                    id: action.id().to_string(),
                    title: action.label().to_string(),
                    detail: String::new(),
                    snippet: None,
                    choice: Choice::Run(action),
                })
                .collect()
        }
        Palette::Move { path } => std::iter::once(NotePath::root())
            .chain(index.folders.iter().cloned())
            .filter(|folder| !folder.is_within(&path) && *folder != path.parent())
            .filter(|folder| matches(folder.as_str()))
            .take(LISTED)
            .map(|folder| Entry {
                id: format!("folder:{}", folder.as_str()),
                title: if folder.is_root() {
                    String::from("Top of the notes folder")
                } else {
                    folder.as_str().to_string()
                },
                detail: String::new(),
                snippet: None,
                choice: Choice::MoveInto {
                    path: path.clone(),
                    folder,
                },
            })
            .collect(),
    }
}

/// The text before, inside and after the match.
fn split(snippet: &str, highlight: Option<Range<usize>>) -> (String, String, String) {
    let Some(range) = highlight.filter(|range| snippet.get(range.clone()).is_some()) else {
        return (snippet.to_string(), String::new(), String::new());
    };
    let before = &snippet[..range.start];
    // The match stays visible when the line is cut off at the end.
    let count = before.chars().count();
    let before = if count > LEAD {
        format!("…{}", before.chars().skip(count - LEAD).collect::<String>())
    } else {
        before.to_string()
    };
    (
        before,
        snippet[range.clone()].to_string(),
        snippet[range.end..].to_string(),
    )
}

fn entry(state: AppState, entry: &Entry) -> impl View + use<> {
    let icon = match &entry.choice {
        Choice::Run(_) => None,
        Choice::MoveInto { .. } => Some(FOLDER),
        Choice::Open(_) | Choice::Match { .. } => Some(FILE_TEXT),
    };
    let shortcut = match entry.choice {
        Choice::Run(action) => keys(action),
        _ => AnyView::new(()),
    };
    let snippet = entry.snippet.clone().map(|(line, highlight)| {
        let (before, found, after) = split(&line, highlight);
        view! {
            <span class="flex w-full min-w-0 overflow-hidden whitespace-pre text-[12px] text-muted-foreground">
                <span class="shrink-0 whitespace-pre">{before}</span>
                <span class="shrink-0 whitespace-pre rounded-sm bg-mark text-foreground">{found}</span>
                <span class="min-w-0 truncate whitespace-pre">{after}</span>
            </span>
        }
    });
    let choice = entry.choice.clone();
    let title = entry.title.clone();
    let detail = entry.detail.clone();
    CommandItem(
        super::items::command::CommandItemProps::builder()
            .value(entry.id.clone())
            .on_select(move |_: String| state.choose(choice.clone()))
            .children(rui::view::Children::new().child(view! {
                <div class="flex w-full min-w-0 items-center gap-2.5">
                    {icon.map(|icon| view! {
                        <svg src={icon.svg()} class="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                    })}
                    <div class="flex min-w-0 flex-1 flex-col gap-0.5">
                        <div class="flex min-w-0 items-baseline gap-2">
                            <span class="min-w-0 truncate">{title}</span>
                            <span class="min-w-0 truncate text-[12px] text-muted-foreground">{detail}</span>
                        </div>
                        {snippet}
                    </div>
                    {shortcut}
                </div>
            }))
            .build(),
    )
}

pub(super) fn palette(state: AppState) -> impl View {
    let kind = state.palette();
    let open = memo(move || kind.with(Option::is_some));
    let query = state.query();
    let typing = state.clone();
    let closing = state.clone();
    let title = move || {
        String::from(match kind.get() {
            Some(Palette::Search) => "Search all notes",
            Some(Palette::Commands) => "Commands",
            Some(Palette::Move { .. }) => "Move to folder",
            _ => "Quick open",
        })
    };
    CommandDialog(
        CommandDialogProps::builder()
            .open(open)
            .title(title)
            .description("Type to filter, arrows to move, Enter to choose.")
            .show_close_button(false)
            .class(tw!("max-w-[640px]"))
            .value(query)
            .on_value_change(move |next: String| typing.set_query(next))
            .on_open_change(move |next: bool| {
                if !next {
                    closing.close_palette();
                }
            })
            .filtering(false)
            .content(move || body(state.clone()))
            .build(),
    )
}

fn body(state: AppState) -> impl View {
    let kind = state.palette();
    let query = state.query();
    let results = state.results();
    let placeholder = move || {
        String::from(match kind.get() {
            Some(Palette::Search) => "Search the text of all notes…",
            Some(Palette::Commands) => "Type a command…",
            Some(Palette::Move { .. }) => "Move to…",
            _ => "Open a note by name…",
        })
    };
    let empty = move || {
        String::from(match kind.get() {
            Some(Palette::Search) if query.with(|query| query.trim().is_empty()) => {
                "Type to search every note."
            }
            Some(Palette::Search) if results.with(|results| results.query != query.get()) => {
                "Searching…"
            }
            Some(Palette::Move { .. }) => "No other folder.",
            _ => "Nothing found.",
        })
    };
    let summary = move || {
        results.with(|results| match (results.total, results.hits.len()) {
            _ if kind.get() != Some(Palette::Search) => String::new(),
            (0, _) => String::new(),
            (total, listed) if total > listed => format!("{listed} of {total} notes shown"),
            (1, _) => String::from("1 note"),
            (total, _) => format!("{total} notes"),
        })
    };
    let list_state = state.clone();
    let items = memo(move || entries(&list_state));
    let rows = For::new(
        items,
        // A changed line is a new item, so it never shows stale text.
        |item: &Entry| (item.id.clone(), item.detail.clone(), item.snippet.clone()),
        move |item| entry(state.clone(), item),
    );
    view! {
        <>
            <CommandInput label="Search" placeholder={placeholder} />
            <CommandList label="Results" class={tw!("max-h-[380px] p-1")}>
                <CommandEmpty>{empty}</CommandEmpty>
                {rows}
            </CommandList>
            <div
                class={super::common::when(
                    move || summary().is_empty(),
                    tw!("hidden"),
                    tw!("border-t border-border px-3 py-1.5 text-[12px] text-muted-foreground"),
                )}
                role="status"
                test_id="search-summary"
            >
                {summary}
            </div>
        </>
    }
}
