//! The history view: search, commits and the details of the selected one.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use rui::events::{InputEvent, Key, KeyState, NamedKey};
use rui::icons;
use rui::prelude::*;
use rui::primitives::text_input::{TextInput, TextInputProps};
use rui::primitives::virtual_list::{ScrollAlign, VirtualList, VirtualListHandle};
use rui::view::NodeRef;

use super::button::{Button, ButtonProps, Size, Variant};
use super::common::{FIELD, ago, kind_mark, placeholder};
use super::diff::commit_diff;
use super::items::resizable::{
    ResizableHandle, ResizableHandleProps, ResizablePanel, ResizablePanelGroup,
    ResizablePanelGroupProps, ResizablePanelProps,
};
use super::items::spinner::{Spinner, SpinnerProps};
use crate::AppState;
use crate::git::{CommitDetail, CommitSummary, FileChange, RefName};
use crate::state::{DetailState, ListState};

const COMMIT_HEIGHT: f32 = 52.0;
const FILE_HEIGHT: f32 = 26.0;
/// Rows from the end at which the next page is read.
const LOAD_MARGIN: usize = 30;

pub(crate) fn history_view(state: AppState) -> impl View {
    let left = state.clone();
    let right = state;
    view! {
        <ResizablePanelGroup class="min-h-0 flex-1" label="Commits and commit details">
            <ResizablePanel default_size={Some(40.0)} min_size={28.0} max_size={60.0}>
                {commit_list(left.clone())}
            </ResizablePanel>
            <ResizableHandle label="Resize the commit list"/>
            <ResizablePanel default_size={Some(60.0)}>
                {detail(right.clone())}
            </ResizablePanel>
        </ResizablePanelGroup>
    }
}

/// Selects the commit `step` rows away and returns its row.
fn step_commit(state: &AppState, step: isize) -> Option<usize> {
    let commits = state.ui.commits.get_untracked();
    let selected = state.ui.commit.get_untracked();
    let current = selected
        .and_then(|id| commits.iter().position(|commit| commit.id == id))
        .unwrap_or(0);
    let next = current
        .saturating_add_signed(step)
        .min(commits.len().saturating_sub(1));
    state.select_commit(commits.get(next)?.id.clone());
    Some(next)
}

fn commit_list(state: AppState) -> impl View {
    let commits = state.ui.commits;
    let history = state.ui.history;
    let query = state.ui.query;
    let list: Rc<RefCell<Option<VirtualListHandle>>> = Rc::default();
    let search_ref = NodeRef::new();
    let list_ref = NodeRef::new();

    let focus_search = state.ui.focus_search;
    let target = search_ref.clone();
    let tree = state.handle.clone();
    let seen = std::cell::Cell::new(0);
    effect(move || {
        let request = focus_search.get();
        if request != seen.replace(request) {
            let target = target.clone();
            if let Some(tree) = tree.borrow().as_ref() {
                // The field may only just have been mounted.
                tree.schedule_at(tree.now(), move || target.focus());
            }
        }
    });

    let search = state.clone();
    let down = list_ref.clone();
    let on_search_key = move |cx: &mut EventCtx<'_>| {
        let leave = matches!(
            cx.input(),
            InputEvent::Key(event)
                if event.state == KeyState::Pressed && event.key == Key::Named(NamedKey::ArrowDown)
        );
        if leave {
            down.focus();
        }
        leave
    };
    let keys = state.clone();
    let key_list = list.clone();
    let on_key = move |cx: &mut EventCtx<'_>| {
        let InputEvent::Key(event) = cx.input() else {
            return;
        };
        if event.state != KeyState::Pressed || event.modifiers.meta || event.modifiers.control {
            return;
        }
        let step = match event.key {
            Key::Named(NamedKey::ArrowDown) => 1,
            Key::Named(NamedKey::ArrowUp) => -1,
            Key::Named(NamedKey::PageDown) => 10,
            Key::Named(NamedKey::PageUp) => -10,
            Key::Named(NamedKey::Home) => isize::MIN,
            Key::Named(NamedKey::End) => isize::MAX,
            _ => return,
        };
        if let (Some(row), Some(list)) = (step_commit(&keys, step), key_list.borrow().as_ref()) {
            list.scroll_to_index(row, ScrollAlign::Nearest);
        }
        cx.prevent_default();
    };

    let is_empty = memo(move || commits.with(|commits| commits.is_empty()));
    let rows_state = state;
    let body = move || {
        if !is_empty.get() {
            let row_state = rows_state.clone();
            let items = move || commits.get().as_ref().clone();
            return AnyView::new(
                VirtualList::new(
                    items,
                    |commit: &Arc<CommitSummary>| {
                        (
                            commit.id.clone(),
                            commit.refs.iter().map(RefName::name).collect::<String>(),
                        )
                    },
                    move |commit: &Arc<CommitSummary>, index| {
                        if index + LOAD_MARGIN >= commits.with_untracked(|commits| commits.len()) {
                            load_more_soon(&row_state);
                        }
                        commit_row(row_state.clone(), commit.clone())
                    },
                )
                .row_height(COMMIT_HEIGHT)
                .class(tw!("h-full w-full"))
                .handle(list.clone()),
            );
        }
        match history.get() {
            ListState::Loading => AnyView::new(view! {
                <div class="flex h-full w-full items-center justify-center gap-2 text-sm text-muted-foreground">
                    <Spinner/>
                    "Reading commits…"
                </div>
            }),
            ListState::Failed(error) => AnyView::new(placeholder(
                icons::TRIANGLE_ALERT,
                "Could not read the history",
                error,
                None,
            )),
            ListState::Idle if !query.get().is_empty() => AnyView::new(placeholder(
                icons::SEARCH,
                "No matching commits",
                "Try fewer words, or search with author: or path:.",
                None,
            )),
            ListState::Idle => AnyView::new(placeholder(
                icons::HISTORY,
                "No commits yet",
                "The first commit of this repository appears here.",
                None,
            )),
        }
    };
    let status = move || match history.get() {
        ListState::Loading => String::from("Reading…"),
        ListState::Failed(error) if !is_empty.get() => format!("Could not read more: {error}"),
        _ => String::new(),
    };
    view! {
        <div class="flex h-full w-full min-w-0 flex-col">
            <div class="flex shrink-0 flex-col gap-1 border-b border-border p-2">
                <TextInput
                    label="Search history"
                    placeholder="Message, author:name, path:file or hash"
                    test_id="search"
                    node_ref={search_ref}
                    value={query}
                    class={FIELD}
                    on_key={on_search_key}
                    on:change={move |text: String| search.search(text)}
                />
            </div>
            <div
                class="flex min-h-0 w-full flex-1 flex-col outline-none border border-transparent focus-visible:border-ring"
                node_ref={list_ref}
                tabindex="0"
                autofocus="true"
                role="listbox"
                label="Commits"
                test_id="commit-list"
                on:key-down={on_key}
            >
                {body}
            </div>
            <span class="shrink-0 px-3 text-xs text-muted-foreground" role="status">{status}</span>
        </div>
    }
}

/// Reads the next page after the current frame.
fn load_more_soon(state: &AppState) {
    if let Some(tree) = state.handle.borrow().as_ref() {
        let state = state.clone();
        tree.schedule_at(tree.now(), move || state.load_more());
    }
}

fn ref_badge(name: &RefName) -> impl View + use<> {
    let class = match name {
        RefName::Head | RefName::Current(_) => tw!("bg-primary text-primary-foreground"),
        RefName::Branch(_) | RefName::Tag(_) => tw!("bg-secondary text-secondary-foreground"),
        RefName::Remote(_) => tw!("border border-border text-muted-foreground"),
    };
    let glyph = matches!(name, RefName::Tag(_)).then(|| {
        view! { <svg src={icons::TAG.svg()} class="size-3 shrink-0"/> }
    });
    let label = name.name().to_string();
    view! {
        <span class={tw!("flex max-w-[140px] shrink-0 items-center gap-1 rounded-sm px-1 text-[11px] leading-4").merge(class)}>
            {glyph}
            <span class="truncate">{label}</span>
        </span>
    }
}

fn commit_row(state: AppState, commit: Arc<CommitSummary>) -> impl View {
    let selected = state.ui.commit;
    let id = commit.id.clone();
    let class = move || {
        let base = tw!(
            "flex h-[52px] w-full min-w-0 flex-col justify-center gap-0.5 border-b border-border px-3"
        );
        if selected.with(|selected| selected.as_ref() == Some(&id)) {
            base.merge(tw!("bg-selection"))
        } else {
            base.merge(tw!("hover:bg-accent"))
        }
    };
    let badges: Vec<_> = commit.refs.iter().take(3).map(ref_badge).collect();
    let when = format!("{} · {}", commit.author, ago(state.now(), commit.time));
    let click = (state, commit.id.clone());
    view! {
        <div
            class={class}
            role="option"
            label={format!("{}, {when}", commit.subject)}
            tabindex="-1"
            test_id={format!("commit-{}", commit.short)}
            on:press={move |_: &mut EventCtx<'_>| click.0.select_commit(click.1.clone())}
        >
            <div class="flex w-full min-w-0 items-center gap-1.5">
                <span class="min-w-0 flex-1 truncate">{commit.subject.clone()}</span>
                {badges}
            </div>
            <div class="flex w-full min-w-0 items-center gap-2 text-xs text-muted-foreground">
                <span class="min-w-0 flex-1 truncate">{when}</span>
                <span class="shrink-0 font-mono">{commit.short.clone()}</span>
            </div>
        </div>
    }
}

fn detail(state: AppState) -> impl View {
    let detail = state.ui.detail;
    move || match detail.get() {
        DetailState::Empty => AnyView::new(placeholder(
            icons::GIT_COMMIT_HORIZONTAL,
            "No commit selected",
            "Choose a commit to read its message and changes.",
            None,
        )),
        DetailState::Loading => AnyView::new(view! {
            <div class="flex h-full w-full items-center justify-center gap-2 text-sm text-muted-foreground">
                <Spinner/>
                "Reading the commit…"
            </div>
        }),
        DetailState::Failed(error) => AnyView::new(placeholder(
            icons::TRIANGLE_ALERT,
            "Could not read the commit",
            error,
            None,
        )),
        DetailState::Ready(commit) => AnyView::new(commit_detail(state.clone(), &commit)),
    }
}

fn commit_detail(state: AppState, commit: &CommitDetail) -> impl View + use<> {
    let summary = &commit.summary;
    let body = commit.body.trim_end().to_string();
    let body = (!body.is_empty()).then(|| {
        view! {
            <div class="max-h-[120px] w-full shrink-0 overflow-y-auto" tabindex="0" label="Commit description">
                <span class="whitespace-pre-wrap text-sm">{body}</span>
            </div>
        }
    });
    let author = format!("{} <{}>", summary.author, summary.email);
    let date = summary.date.clone();
    let parents = match summary.parents.len() {
        0 => String::from("First commit"),
        _ => {
            let short: Vec<&str> = summary
                .parents
                .iter()
                .map(|parent| parent.get(..7).unwrap_or(parent))
                .collect();
            let word = if short.len() == 1 {
                "Parent"
            } else {
                "Merge of"
            };
            format!("{word} {}", short.join(" and "))
        }
    };
    let id = summary.id.clone();
    let short = summary.short.clone();
    let copy = state.clone();
    let count = commit.files.len();
    let count_label = match count {
        1 => String::from("1 file changed"),
        _ => format!("{count} files changed"),
    };
    view! {
        <div class="flex h-full w-full min-w-0 flex-col" test_id="commit-detail">
            <div class="flex w-full shrink-0 flex-col gap-2 border-b border-border p-3">
                <span class="text-base font-semibold" test_id="detail-subject">{summary.subject.clone()}</span>
                {body}
                <div class="flex w-full min-w-0 items-center gap-3 text-xs text-muted-foreground">
                    <span class="min-w-0 truncate">{author}</span>
                    <span class="shrink-0">{date}</span>
                    <span class="shrink-0 font-mono">{parents}</span>
                    <div class="flex-1"/>
                    <Button
                        variant={Variant::Ghost}
                        size={Size::Xs}
                        class="font-mono"
                        label="Copy commit hash"
                        test_id="copy-hash"
                        on_press={move |()| copy.copy(&id)}
                    >
                        <svg src={icons::COPY.svg()} class="size-3"/>
                        {short}
                    </Button>
                </div>
            </div>
            <span class="shrink-0 px-3 pt-2 text-xs font-semibold text-muted-foreground">{count_label}</span>
            {commit_files(state.clone(), commit.files.clone())}
            <div class="flex min-h-0 w-full flex-1 flex-col border-t border-border">
                {commit_diff(state)}
            </div>
        </div>
    }
}

fn commit_files(state: AppState, files: Vec<FileChange>) -> impl View {
    let height = (files.len() as f32 * FILE_HEIGHT).min(FILE_HEIGHT * 6.0) + 8.0;
    let list: Rc<RefCell<Option<VirtualListHandle>>> = Rc::default();
    let keys = state.clone();
    let all = files.clone();
    let key_list = list.clone();
    let on_key = move |cx: &mut EventCtx<'_>| {
        let InputEvent::Key(event) = cx.input() else {
            return;
        };
        if event.state != KeyState::Pressed {
            return;
        }
        let step = match event.key {
            Key::Named(NamedKey::ArrowDown) => 1,
            Key::Named(NamedKey::ArrowUp) => -1,
            _ => return,
        };
        let selected = keys.ui.commit_file.get_untracked();
        let current = selected
            .and_then(|path| all.iter().position(|file| file.path == path))
            .unwrap_or(0);
        let next = current
            .saturating_add_signed(step)
            .min(all.len().saturating_sub(1));
        if let Some(file) = all.get(next) {
            keys.select_commit_file(file.clone());
        }
        if let Some(list) = key_list.borrow().as_ref() {
            list.scroll_to_index(next, ScrollAlign::Nearest);
        }
        cx.prevent_default();
    };
    let virtual_list = VirtualList::new(
        files,
        |file: &FileChange| file.path.clone(),
        move |file: &FileChange, _| file_row(state.clone(), file.clone()),
    )
    .row_height(FILE_HEIGHT)
    .class(tw!("h-full w-full"))
    .handle(list);
    view! {
        <div
            class="flex w-full shrink-0 flex-col py-1 outline-none border border-transparent focus-visible:border-ring"
            style={move |style: rui::InlineStyle| style.height(rui::px(height))}
            tabindex="0"
            role="listbox"
            label="Files of the commit"
            test_id="commit-files"
            on:key-down={on_key}
        >
            {virtual_list}
        </div>
    }
}

fn file_row(state: AppState, file: FileChange) -> impl View {
    let selected = state.ui.commit_file;
    let path = file.path.clone();
    let class = move || {
        let base = tw!("flex h-[26px] w-full min-w-0 items-center gap-2 px-3");
        if selected.with(|selected| selected.as_ref() == Some(&path)) {
            base.merge(tw!("bg-selection"))
        } else {
            base.merge(tw!("hover:bg-accent"))
        }
    };
    let name = match &file.orig {
        Some(orig) => format!("{} → {}", orig.display(), file.path.display()),
        None => file.path.display(),
    };
    let click = (state, file.clone());
    view! {
        <div
            class={class}
            role="option"
            label={format!("{name}, {}", file.kind.label())}
            tabindex="-1"
            test_id={format!("commit-file-{}", file.path.display())}
            on:press={move |_: &mut EventCtx<'_>| click.0.select_commit_file(click.1.clone())}
        >
            {kind_mark(file.kind)}
            <span class="min-w-0 truncate font-mono text-xs">{name}</span>
        </div>
    }
}
