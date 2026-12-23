//! The changes view: staged and unstaged files, the commit box and the diff of
//! the selected file.

use std::cell::RefCell;
use std::rc::Rc;

use rui::events::{InputEvent, Key, KeyState, NamedKey};
use rui::icons;
use rui::prelude::*;
use rui::primitives::checkbox::CheckState;
use rui::primitives::text_input::{TextInput, TextInputProps};
use rui::primitives::virtual_list::{ScrollAlign, VirtualList, VirtualListHandle};
use rui::view::NodeRef;

use super::button::{Button, ButtonProps};
use super::common::{FIELD, folder, kind_mark, placeholder, row_button};
use super::diff::changes_diff;
use super::items::checkbox::{Checkbox, CheckboxProps};
use super::items::context_menu::{
    ContextMenu, ContextMenuContent, ContextMenuContentProps, ContextMenuItem,
    ContextMenuItemProps, ContextMenuProps, ContextMenuSeparator, ContextMenuSeparatorProps,
    ContextMenuTrigger, ContextMenuTriggerProps,
};
use super::items::resizable::{
    ResizableHandle, ResizableHandleProps, ResizablePanel, ResizablePanelGroup,
    ResizablePanelGroupProps, ResizablePanelProps,
};
use super::items::textarea::{Textarea, TextareaProps};
use crate::AppState;
use crate::git::{ChangeKind, FileChange, RepoPath, Snapshot};
use crate::state::{Section, Selection};

const ROW_HEIGHT: f32 = 28.0;
/// Longest subject that reads well in one line of a log.
const SUBJECT_LIMIT: usize = 72;

#[derive(Clone, Debug, PartialEq)]
enum FileRow {
    Header(Section, usize),
    File(Section, FileChange),
}

fn file_rows(snapshot: &Snapshot) -> Vec<FileRow> {
    let mut rows = Vec::new();
    for section in [Section::Staged, Section::Unstaged] {
        let files = section.files(snapshot);
        if !files.is_empty() {
            rows.push(FileRow::Header(section, files.len()));
            rows.extend(
                files
                    .iter()
                    .map(|file| FileRow::File(section, file.clone())),
            );
        }
    }
    rows
}

pub(crate) fn changes_view(state: AppState) -> impl View {
    let diff_focus = NodeRef::new();
    let files = state.clone();
    let diff = state;
    view! {
        <ResizablePanelGroup class="min-h-0 flex-1" label="Changed files and diff">
            <ResizablePanel default_size={Some(34.0)} min_size={28.0} max_size={55.0}>
                <div class="flex h-full w-full min-w-0 flex-col">
                    {file_list(files.clone(), diff_focus.clone())}
                    {commit_box(files.clone())}
                </div>
            </ResizablePanel>
            <ResizableHandle label="Resize the file list"/>
            <ResizablePanel default_size={Some(66.0)}>
                {changes_diff(diff.clone(), diff_focus.clone())}
            </ResizablePanel>
        </ResizablePanelGroup>
    }
}

/// Moves the selection by `step` files, across both sections.
fn step_selection(state: &AppState, step: isize) -> Option<usize> {
    let rows = file_rows(&state.ui.snapshot.get_untracked());
    let selection = state.ui.selection.get_untracked();
    let files: Vec<(usize, Section, &RepoPath)> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| match row {
            FileRow::File(section, file) => Some((index, *section, &file.path)),
            FileRow::Header(..) => None,
        })
        .collect();
    let current = selection.as_ref().and_then(|selection| {
        files.iter().position(|(_, section, path)| {
            *section == selection.section && **path == selection.path
        })
    });
    let next = match current {
        Some(current) => current
            .saturating_add_signed(step)
            .min(files.len().saturating_sub(1)),
        None => 0,
    };
    let (row, section, path) = files.get(next)?;
    state.select(*section, (*path).clone());
    Some(*row)
}

fn file_list(state: AppState, diff_focus: NodeRef) -> impl View {
    let snapshot = state.ui.snapshot;
    let rows = memo(move || file_rows(&snapshot.get()));
    let empty = move || rows.with(Vec::is_empty);
    let list: Rc<RefCell<Option<VirtualListHandle>>> = Rc::default();
    let focus = NodeRef::new();

    let on_key = {
        let state = state.clone();
        let list = list.clone();
        move |cx: &mut EventCtx<'_>| {
            let InputEvent::Key(event) = cx.input() else {
                return;
            };
            if event.state != KeyState::Pressed || event.modifiers.meta || event.modifiers.control {
                return;
            }
            let scroll = |row: Option<usize>| {
                if let (Some(row), Some(list)) = (row, list.borrow().as_ref()) {
                    list.scroll_to_index(row, ScrollAlign::Nearest);
                }
            };
            match &event.key {
                Key::Named(NamedKey::ArrowDown) => scroll(step_selection(&state, 1)),
                Key::Named(NamedKey::ArrowUp) => scroll(step_selection(&state, -1)),
                Key::Named(NamedKey::Home) => scroll(step_selection(&state, isize::MIN)),
                Key::Named(NamedKey::End) => scroll(step_selection(&state, isize::MAX)),
                Key::Named(NamedKey::Space) => state.toggle_selected(),
                Key::Named(NamedKey::Enter) => diff_focus.focus(),
                Key::Named(NamedKey::Delete | NamedKey::Backspace) => {
                    if let Some((Section::Unstaged, file)) = state.selected_file() {
                        state.ask_discard(vec![file]);
                    }
                }
                _ => return,
            }
            cx.prevent_default();
        }
    };

    let body = {
        let state = state.clone();
        let list = list.clone();
        let focus = focus.clone();
        move || {
            if empty() {
                AnyView::new(placeholder(
                    icons::CHECK,
                    "Working tree clean",
                    "Changes to files in this repository show up here.",
                    None,
                ))
            } else {
                let rows_state = state.clone();
                let rows_focus = focus.clone();
                AnyView::new(
                    VirtualList::new(
                        rows,
                        |row: &FileRow| row.key(),
                        move |row: &FileRow, _| match row {
                            FileRow::Header(section, count) => {
                                AnyView::new(section_header(rows_state.clone(), *section, *count))
                            }
                            FileRow::File(section, file) => AnyView::new(file_row(
                                rows_state.clone(),
                                *section,
                                file.clone(),
                                rows_focus.clone(),
                            )),
                        },
                    )
                    .row_height(ROW_HEIGHT)
                    .class(tw!("h-full w-full"))
                    .handle(list.clone()),
                )
            }
        }
    };
    // The list is built once and only swapped with the placeholder.
    let is_empty = memo(empty);
    let content = move || {
        is_empty.get();
        rui::reactive::untrack(&body)
    };

    let selected = state.ui.selection;
    let section = move || selected.get().map(|selection: Selection| selection.section);
    let toggle_label = move || match section() {
        Some(Section::Staged) => "Unstage",
        _ => "Stage",
    };
    let toggle = state.clone();
    let discard = state.clone();
    let copy = state;
    view! {
        <ContextMenu class="flex min-h-0 w-full flex-1 flex-col">
            <ContextMenuTrigger as_child>
                <div
                    class="flex min-h-0 w-full flex-1 flex-col outline-none border border-transparent focus-visible:border-ring"
                    node_ref={focus}
                    tabindex="0"
                    autofocus="true"
                    role="listbox"
                    label="Changed files"
                    test_id="file-list"
                    on:key-down={on_key}
                >
                    {content}
                </div>
            </ContextMenuTrigger>
            <ContextMenuContent>
                <ContextMenuItem
                    value="toggle"
                    label="Stage or unstage"
                    on_select={move |_: String| toggle.toggle_selected()}
                >
                    {toggle_label}
                </ContextMenuItem>
                <ContextMenuItem
                    value="copy"
                    label="Copy path"
                    on_select={move |_: String| {
                        if let Some((_, file)) = copy.selected_file() {
                            copy.copy(&file.path.display());
                        }
                    }}
                >
                    "Copy path"
                </ContextMenuItem>
                <ContextMenuSeparator/>
                <ContextMenuItem
                    variant={super::items::context_menu::Variant::Destructive}
                    value="discard"
                    label="Discard changes…"
                    disabled={move || section() != Some(Section::Unstaged)}
                    on_select={move |_: String| {
                        if let Some((Section::Unstaged, file)) = discard.selected_file() {
                            discard.ask_discard(vec![file]);
                        }
                    }}
                >
                    "Discard changes…"
                </ContextMenuItem>
            </ContextMenuContent>
        </ContextMenu>
    }
}

impl FileRow {
    fn key(&self) -> (Section, usize, Option<(RepoPath, ChangeKind)>) {
        match self {
            Self::Header(section, count) => (*section, *count, None),
            Self::File(section, file) => (*section, 0, Some((file.path.clone(), file.kind))),
        }
    }
}

fn section_header(state: AppState, section: Section, count: usize) -> impl View {
    let (title, action, command, test_id) = match section {
        Section::Staged => ("Staged", "Unstage all", "unstage-all", "unstage-all"),
        Section::Unstaged => ("Changes", "Stage all", "stage-all", "stage-all"),
    };
    let discard = (section == Section::Unstaged).then(|| {
        let state = state.clone();
        row_button(
            "Discard all changes",
            String::from("discard-all"),
            tw!("w-6 px-0 text-muted-foreground"),
            move || state.command("discard-all"),
            view! { <svg src={icons::UNDO_2.svg()} class="size-3.5"/> },
        )
    });
    let all = row_button(
        action,
        String::from(test_id),
        Class::EMPTY,
        move || state.command(command),
        text(action),
    );
    view! {
        <div class="flex h-7 w-full items-center gap-1 pl-3 pr-1" test_id={format!("header-{test_id}")}>
            <span class="whitespace-nowrap text-xs font-semibold text-muted-foreground">{format!("{title} · {count}")}</span>
            <div class="flex-1"/>
            {discard}
            {all}
        </div>
    }
}

fn file_row(state: AppState, section: Section, file: FileChange, focus: NodeRef) -> impl View {
    let selection = state.ui.selection;
    let path = file.path.clone();
    let selected = memo(move || {
        selection
            .get()
            .is_some_and(|selection| selection.section == section && selection.path == path)
    });
    let class = move || {
        let base = tw!("group flex h-7 w-full min-w-0 items-center gap-2 pl-3 pr-1");
        if selected.get() {
            base.merge(tw!("bg-selection"))
        } else {
            base.merge(tw!("hover:bg-accent"))
        }
    };
    let name = match &file.orig {
        Some(orig) if file.kind == ChangeKind::Renamed => {
            format!("{} → {}", orig.name(), file.path.name())
        }
        _ => file.path.name(),
    };
    let label = format!("{name}, {}", file.kind.label());
    let test_id = match section {
        Section::Staged => format!("staged-{}", file.path.display()),
        Section::Unstaged => format!("unstaged-{}", file.path.display()),
    };
    let click = (state.clone(), file.path.clone());
    let press = (state.clone(), file.path.clone());
    let toggle = (state, file.clone());
    let (glyph, verb) = match section {
        Section::Staged => (icons::MINUS, "Unstage file"),
        Section::Unstaged => (icons::PLUS, "Stage file"),
    };
    let button = view! {
        <div class={move || {
            if selected.get() {
                tw!("opacity-100")
            } else {
                tw!("opacity-0 group-hover:opacity-100")
            }
        }}>
            {row_button(
                verb,
                format!("toggle-{}", toggle.1.path.display()),
                tw!("w-6 px-0"),
                move || match section {
                    Section::Staged => toggle.0.unstage(&toggle.1),
                    Section::Unstaged => toggle.0.stage(&toggle.1),
                },
                view! { <svg src={glyph.svg()} class="size-3.5"/> },
            )}
        </div>
    };
    view! {
        <div
            class={class}
            role="option"
            label={label}
            tabindex="-1"
            test_id={test_id}
            on:press={move |_: &mut EventCtx<'_>| {
                press.0.select(section, press.1.clone());
            }}
            on:click={move |_: &mut EventCtx<'_>| {
                click.0.select(section, click.1.clone());
                focus.focus();
            }}
        >
            {kind_mark(file.kind)}
            {text(name).class(tw!("min-w-0 truncate"))}
            {text(folder(&file)).class(tw!("min-w-0 flex-1 truncate text-xs text-muted-foreground"))}
            {button}
        </div>
    }
}

fn commit_box(state: AppState) -> impl View {
    let subject = state.ui.subject;
    let body = state.ui.body;
    let amend = state.ui.amend;
    let snapshot = state.ui.snapshot;
    let too_long = move || subject.with(|subject| subject.chars().count()) > SUBJECT_LIMIT;
    let label = {
        let head = memo(move || snapshot.get().status.head.clone());
        move || {
            if amend.get() {
                String::from("Amend last commit")
            } else {
                match head.get().branch {
                    Some(branch) => format!("Commit to {branch}"),
                    None => String::from("Commit"),
                }
            }
        }
    };
    let can = state.clone();
    let commit = state.clone();
    let submit = state.clone();
    let enter = state.clone();
    // The field keeps plain Enter; with the command key it commits.
    let submit_key = move |cx: &mut EventCtx<'_>| {
        let commits = matches!(
            cx.input(),
            InputEvent::Key(event)
                if event.state == KeyState::Pressed
                    && event.key == Key::Named(NamedKey::Enter)
                    && (event.modifiers.meta || event.modifiers.control)
        );
        if commits {
            enter.command("commit");
        }
        commits
    };
    let toggle = state;
    let has_commit = move || snapshot.get().status.head.oid.is_some();
    view! {
        <div class="flex shrink-0 flex-col gap-2 border-t border-border p-3" test_id="commit-box">
            <TextInput
                label="Commit subject"
                placeholder="Summary of the change"
                class={FIELD}
                value={subject}
                on_key={submit_key}
                on:change={move |text: String| subject.set(text)}
            />
            <Show when={too_long}>
                <span class="text-xs text-modified" role="status">
                    {move || format!("{} characters; {SUBJECT_LIMIT} or fewer read best.", subject.with(|s| s.chars().count()))}
                </span>
            </Show>
            <Textarea
                label="Commit description"
                placeholder="Description (optional)"
                class="h-20"
                value={body}
                on_change={move |text: String| body.set(text)}
                on_submit={move |()| submit.command("commit")}
            />
            <div class="flex items-center gap-2">
                <Checkbox
                    label="Amend last commit"
                    disabled={move || !has_commit()}
                    checked={move || {
                        if amend.get() { CheckState::Checked } else { CheckState::Unchecked }
                    }}
                    on_change={move |value: CheckState| {
                        toggle.set_amend(value == CheckState::Checked);
                    }}
                />
                <span class="text-xs text-muted-foreground">"Amend last commit"</span>
            </div>
            <Button
                class="w-full"
                test_id="commit"
                disabled={move || !can.can_commit()}
                on_press={move |()| commit.command("commit")}
            >
                <svg src={icons::GIT_COMMIT_HORIZONTAL.svg()} class="size-4"/>
                {text(label).class(tw!("min-w-0 truncate"))}
            </Button>
        </div>
    }
}
