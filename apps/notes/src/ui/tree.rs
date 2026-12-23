//! The file tree: a virtualized list that works with the keyboard and has a
//! context menu per line.

use std::cell::RefCell;
use std::rc::Rc;

use rui::events::{InputEvent, KeyState};
use rui::icons::{CHEVRON_RIGHT, FILE_TEXT, FOLDER, FOLDER_OPEN};
use rui::prelude::*;
use rui::primitives::virtual_list::{RowState, ScrollAlign, VirtualList, VirtualListHandle};
use rui::view::Show;

use super::common::{keys, secondary_press};
use super::items::button::{Button, ButtonProps};
use super::items::context_menu::{
    ContextMenu, ContextMenuContent, ContextMenuContentProps, ContextMenuItem,
    ContextMenuItemProps, ContextMenuProps, ContextMenuSeparator, ContextMenuSeparatorProps,
    ContextMenuTrigger, ContextMenuTriggerProps, Variant,
};
use crate::state::commands::Action;
use crate::state::{AppState, Row, rows};

const ROW_HEIGHT: f32 = 28.0;
const ROW: Class = tw!(
    "flex h-7 w-full min-w-0 cursor-pointer select-none items-center gap-1.5 rounded-md pr-2 text-[13px] text-sidebar-foreground hover:bg-sidebar-accent/60"
);
const ROW_SELECTED: Class =
    tw!("bg-sidebar-accent font-medium text-sidebar-accent-foreground hover:bg-sidebar-accent");

fn indent(depth: usize) -> Class {
    match depth {
        0 => tw!("pl-1.5"),
        1 => tw!("pl-5"),
        2 => tw!("pl-8"),
        3 => tw!("pl-11"),
        4 => tw!("pl-14"),
        5 => tw!("pl-[68px]"),
        _ => tw!("pl-20"),
    }
}

pub(super) fn tree(state: AppState) -> impl View {
    let index = state.index();
    let expanded = state.expanded();
    let lines = memo(move || index.with(|index| expanded.with(|expanded| rows(index, expanded))));
    let empty = memo(move || lines.with(Vec::is_empty));
    let empty_state = state.clone();
    Show::new(
        move || empty.get(),
        move || no_notes(empty_state.clone()),
        move || list(state.clone(), lines),
    )
}

fn no_notes(state: AppState) -> impl View {
    view! {
        <div class="flex flex-col items-start gap-2 px-4 py-3" test_id="no-notes">
            <p class="text-[13px] text-muted-foreground">"This folder has no notes yet."</p>
            <Button size={super::items::button::Size::Sm} on_press={move || state.ask_new_note()}>
                "New note"
            </Button>
        </div>
    }
}

fn list(state: AppState, lines: rui::reactive::Memo<Vec<Row>>) -> impl View {
    let slot: Rc<RefCell<Option<VirtualListHandle>>> = Rc::default();
    let selected = state.selected();

    // Keeps a newly selected line in view.
    let shown = RefCell::new(None);
    let scroll = Rc::clone(&slot);
    effect(move || {
        let current = selected.get();
        let position = lines.with(|lines| {
            lines
                .iter()
                .position(|line| Some(&line.path) == current.as_ref())
        });
        let Some(position) = position else {
            return;
        };
        if shown.replace(current.clone()) != current
            && let Some(handle) = scroll.borrow().as_ref()
        {
            handle.scroll_to_index(position, ScrollAlign::Nearest);
        }
    });

    let row_state = state.clone();
    let list = VirtualList::reactive(
        lines,
        |line: &Row| line.path.clone(),
        move |row| line(row_state.clone(), row),
    )
    .row_height(ROW_HEIGHT)
    .class(tw!("h-full w-full"))
    .handle(slot);

    let keys_state = state.clone();
    let active = move || {
        selected.with(|path| {
            path.as_ref()
                .map(|path| format!("tree:{}", path.as_str()))
                .unwrap_or_default()
        })
    };
    view! {
        <div
            class="group h-full min-h-0 w-full px-2 outline-none focus-visible:ring-2 focus-visible:ring-sidebar-ring"
            role="tree"
            label="Notes"
            tabindex="0"
            aria-activedescendant={active}
            test_id="tree"
            on:key-down={move |cx: &mut EventCtx<'_>| {
                let InputEvent::Key(key) = cx.input() else {
                    return;
                };
                if key.state != KeyState::Pressed || !key.modifiers.is_empty() {
                    return;
                }
                let lines = lines.get_untracked();
                if keyboard(&keys_state, &lines, &key.key) {
                    cx.prevent_default();
                    cx.stop_propagation();
                }
            }}
        >
            {list}
        </div>
    }
}

/// Moves through the tree with the keyboard. Returns whether the key was used.
fn keyboard(state: &AppState, lines: &[Row], key: &Key) -> bool {
    let Key::Named(key) = key else {
        return false;
    };
    let current = state.selected().get_untracked();
    let position = lines
        .iter()
        .position(|line| Some(&line.path) == current.as_ref());
    let select = |index: usize| {
        if let Some(line) = lines.get(index) {
            state.select(&line.path);
        }
    };
    let line = position.and_then(|position| lines.get(position));
    match key {
        NamedKey::ArrowDown => select(position.map_or(0, |at| (at + 1).min(lines.len() - 1))),
        NamedKey::ArrowUp => select(position.map_or(0, |at| at.saturating_sub(1))),
        NamedKey::Home => select(0),
        NamedKey::End => select(lines.len().saturating_sub(1)),
        NamedKey::ArrowRight => match line {
            Some(line) if line.folder && !line.open => state.set_expanded(&line.path, true),
            Some(line) if line.folder => select(position.unwrap_or_default() + 1),
            _ => return false,
        },
        NamedKey::ArrowLeft => match line {
            Some(line) if line.open => state.set_expanded(&line.path, false),
            Some(line) if !line.path.parent().is_root() => state.select(&line.path.parent()),
            _ => return false,
        },
        NamedKey::Enter | NamedKey::Space => match line {
            Some(line) => activate(state, line),
            None => return false,
        },
        NamedKey::Delete | NamedKey::Backspace => match line {
            Some(line) => state.ask_trash(Some(line.path.clone())),
            None => return false,
        },
        _ => return false,
    }
    true
}

fn activate(state: &AppState, line: &Row) {
    state.select(&line.path);
    if line.folder {
        state.set_expanded(&line.path, !line.open);
    } else {
        state.open_note(&line.path);
    }
}

fn line(state: AppState, row: RowState<Row>) -> impl View {
    let item = row.item();
    let selected = state.selected();
    let path = move || item.with_untracked(|line| line.path.clone());
    let folder = memo(move || item.with(|line| line.folder));
    let open = memo(move || item.with(|line| line.open));
    let name = memo(move || {
        item.with(|line| {
            if line.folder {
                line.path.name().to_string()
            } else {
                line.path.stem().to_string()
            }
        })
    });
    let is_selected =
        memo(move || selected.with(|path| item.with(|line| path.as_ref() == Some(&line.path))));
    let class = move || {
        let base = ROW.merge(indent(item.with(|line| line.depth)));
        if is_selected.get() {
            base.merge(ROW_SELECTED)
        } else {
            base
        }
    };
    let icon = move || {
        match (folder.get(), open.get()) {
            (true, true) => FOLDER_OPEN,
            (true, false) => FOLDER,
            (false, _) => FILE_TEXT,
        }
        .svg()
        .to_string()
    };
    let chevron = move || {
        let base = tw!("size-3.5 shrink-0 text-muted-foreground");
        match (folder.get(), open.get()) {
            (true, true) => base.merge(tw!("rotate-90")),
            (true, false) => base,
            (false, _) => base.merge(tw!("opacity-0")),
        }
    };
    let press = state.clone();
    let menu_state = state.clone();
    let row = view! {
        <div
            id={move || item.with(|line| format!("tree:{}", line.path.as_str()))}
            class={class}
            role="treeitem"
            label={name}
            aria-selected={move || is_selected.get().to_string()}
            aria-level={move || item.with(|line| (line.depth + 1).to_string())}
            data-path={move || item.with(|line| line.path.as_str().to_string())}
            test_id="tree-row"
            on:press={move |cx: &mut EventCtx<'_>| {
                // The context menu takes the other buttons.
                if !secondary_press(cx) {
                    activate(&press, &item.get_untracked());
                }
            }}
        >
            <svg src={CHEVRON_RIGHT.svg()} class={chevron} aria-hidden="true" />
            <svg src={icon} class="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
            <span class="min-w-0 truncate">{name}</span>
        </div>
    };
    view! {
        <ContextMenu
            on_open_change={move |open: bool| {
                if open {
                    menu_state.select(&path());
                }
            }}
        >
            <ContextMenuTrigger as_child={true}>{row}</ContextMenuTrigger>
            <ContextMenuContent>{menu(state, item)}</ContextMenuContent>
        </ContextMenu>
    }
}

fn menu(state: AppState, item: rui::reactive::Signal<Row>) -> impl View {
    let target = move || item.with_untracked(|line| line.path.clone());
    let new_note = state.clone();
    let new_folder = state.clone();
    let rename = state.clone();
    let moving = state.clone();
    let trash = state;
    view! {
        <>
            <ContextMenuItem
                value="new-note"
                label="New note here"
                on_select={move |_: String| new_note.ask_new_note()}
            >
                {Action::NewNote.label()}
                <span class="ml-auto">{keys(Action::NewNote)}</span>
            </ContextMenuItem>
            <ContextMenuItem
                value="new-folder"
                label="New folder here"
                on_select={move |_: String| new_folder.ask_new_folder()}
            >
                {Action::NewFolder.label()}
            </ContextMenuItem>
            <ContextMenuSeparator />
            <ContextMenuItem
                value="rename"
                label="Rename"
                on_select={move |_: String| rename.ask_rename(Some(target()))}
            >
                {Action::Rename.label()}
                <span class="ml-auto">{keys(Action::Rename)}</span>
            </ContextMenuItem>
            <ContextMenuItem
                value="move"
                label="Move to folder"
                on_select={move |_: String| moving.ask_move(Some(target()))}
            >
                {Action::Move.label()}
            </ContextMenuItem>
            <ContextMenuSeparator />
            <ContextMenuItem
                variant={Variant::Destructive}
                value="trash"
                label="Move to trash"
                on_select={move |_: String| trash.ask_trash(Some(target()))}
            >
                {Action::Trash.label()}
            </ContextMenuItem>
        </>
    }
}
