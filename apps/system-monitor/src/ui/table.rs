//! The process table: sortable headers, virtual rows, keyboard and context
//! menu.

use std::rc::Rc;

use rui::events::{InputEvent, KeyState};
use rui::prelude::*;
use rui::primitives::pressable::{Pressable, PressableProps};
use rui::primitives::virtual_list::{RowState, VirtualList};
use rui::reactive::{Memo, Signal};
use rui::style::InlineStyle;
use rui::{AnyView, Length};

use super::items::context_menu::{
    ContextMenu, ContextMenuContent, ContextMenuContentProps, ContextMenuItem,
    ContextMenuItemProps, ContextMenuProps, ContextMenuSeparator, ContextMenuSeparatorProps,
    ContextMenuShortcut, ContextMenuShortcutProps, ContextMenuTrigger, ContextMenuTriggerProps,
    Variant as ItemVariant,
};
use super::items::empty::{
    Empty, EmptyContent, EmptyContentProps, EmptyDescription, EmptyDescriptionProps, EmptyHeader,
    EmptyHeaderProps, EmptyMedia, EmptyMediaProps, EmptyProps, EmptyTitle, EmptyTitleProps,
    Variant as MediaVariant,
};
use super::items::spinner::{Spinner, SpinnerProps};
use super::{Ui, clipped};
use crate::Action;
use crate::format;
use crate::rows::{Column, Row};
use crate::sample::{ProcessState, Termination};
use crate::state::Move;

/// Height of one row in logical pixels.
const ROW_HEIGHT: f32 = 28.0;

/// Indentation of one tree level.
const INDENT: f32 = 14.0;

/// The columns after the name, with their width.
const COLUMNS: [(Column, Class); 5] = [
    (Column::Cpu, tw!("w-20 shrink-0 justify-end")),
    (Column::Memory, tw!("w-24 shrink-0 justify-end")),
    (Column::Time, tw!("w-24 shrink-0 justify-end")),
    (Column::Pid, tw!("w-18 shrink-0 justify-end")),
    (Column::User, tw!("w-32 shrink-0 pl-4")),
];

const CELL: Class = tw!("flex h-full items-center px-2");

/// The DOM-style identifier of a row, for the active descendant.
fn row_id(row: &Row) -> String {
    let key = row.key();
    format!("process-{}-{}", key.pid, key.start)
}

pub(crate) fn table(ui: Ui) -> impl View {
    view! {
        <div class="flex min-h-0 min-w-0 flex-1 flex-col">
            {header(ui.clone())}
            {body(ui)}
        </div>
    }
}

fn header(ui: Ui) -> impl View {
    let cells: Vec<AnyView> = std::iter::once((Column::Name, tw!("min-w-0 flex-1 pl-3")))
        .chain(COLUMNS)
        .map(|(column, width)| AnyView::new(header_cell(ui.clone(), column, width)))
        .collect();
    view! {
        <div class="flex h-8 shrink-0 items-stretch border-b border-border pr-2 text-xs font-medium text-muted-foreground">
            {cells}
        </div>
    }
}

fn header_cell(ui: Ui, column: Column, width: Class) -> impl View {
    let state = ui.state;
    let sort = state.sort;
    let active = move || sort.get().column == column;
    let label = move || {
        let sort = sort.get();
        if sort.column == column {
            let order = if sort.descending {
                "descending"
            } else {
                "ascending"
            };
            format!("Sort by {}, sorted {order}", column.spoken())
        } else {
            format!("Sort by {}", column.spoken())
        }
    };
    let arrow = move || -> Option<AnyView> {
        let sort = sort.get();
        (sort.column == column).then(|| {
            let icon = if sort.descending {
                rui::icons::ARROW_DOWN.svg()
            } else {
                rui::icons::ARROW_UP.svg()
            };
            AnyView::new(view! { <svg src={icon.to_string()} class="size-3 shrink-0" /> })
        })
    };
    let class = move || {
        let base = CELL.merge(tw!(
            "gap-1 select-none rounded-sm hover:text-foreground outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50"
        ));
        let base = base.merge(width.clone());
        if active() {
            base.merge(tw!("text-foreground"))
        } else {
            base
        }
    };
    let test_id = format!("sort-{}", column.spoken().to_lowercase().replace(' ', "-"));
    view! {
        <Pressable class={class} label={label} test_id={test_id} on:press={move || state.sort_by(column)}>
            <span class="whitespace-nowrap">{column.title()}</span>
            {arrow}
        </Pressable>
    }
}

/// What the area under the header shows.
#[derive(Clone, Copy, PartialEq)]
enum Content {
    Loading,
    Failed,
    NoMatch,
    Rows,
}

fn body(ui: Ui) -> impl View {
    let state = ui.state.clone();
    let (summary, error, rows, query) = (state.summary, state.error, state.rows, state.query);
    let content = memo(move || {
        if summary.with(Option::is_none) {
            if error.with(Option::is_some) {
                Content::Failed
            } else {
                Content::Loading
            }
        } else if rows.with(Vec::is_empty) && !query.with(String::is_empty) {
            Content::NoMatch
        } else {
            Content::Rows
        }
    });
    move || -> AnyView {
        let ui = ui.clone();
        match content.get() {
            Content::Loading => AnyView::new(loading()),
            Content::Failed => AnyView::new(failed(ui)),
            Content::NoMatch => AnyView::new(no_match(ui)),
            Content::Rows => AnyView::new(grid(ui)),
        }
    }
}

fn loading() -> impl View {
    view! {
        <div class="flex flex-1 items-center justify-center gap-2 text-sm text-muted-foreground" test_id="loading">
            <Spinner />
            "Reading processes"
        </div>
    }
}

fn failed(ui: Ui) -> impl View {
    let state = ui.state;
    let error = state.error;
    let message = move || error.get().unwrap_or_default();
    view! {
        <Empty class="flex-1">
            <EmptyHeader>
                <EmptyMedia variant={MediaVariant::Icon}>
                    <svg src={rui::icons::CIRCLE_ALERT.svg()} class="size-5 text-destructive-text" />
                </EmptyMedia>
                <EmptyTitle>"Could not read the processes"</EmptyTitle>
                <EmptyDescription>{message}</EmptyDescription>
            </EmptyHeader>
            <EmptyContent>
                <Pressable
                    class="inline-flex h-8 items-center rounded-md border border-input px-3 text-sm font-medium hover:bg-accent outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50"
                    test_id="retry"
                    on:press={move || state.refresh()}
                >
                    "Try again"
                </Pressable>
            </EmptyContent>
        </Empty>
    }
}

fn no_match(ui: Ui) -> impl View {
    let query = ui.state.query;
    let title = move || format!("No process matches \"{}\"", query.get().trim());
    view! {
        <Empty class="flex-1">
            <EmptyHeader>
                <EmptyMedia variant={MediaVariant::Icon}>
                    <svg src={rui::icons::SEARCH_X.svg()} class="size-5" />
                </EmptyMedia>
                <EmptyTitle>{title}</EmptyTitle>
                <EmptyDescription>"Search looks at names, PIDs, users and paths."</EmptyDescription>
            </EmptyHeader>
            <EmptyContent>
                <Pressable
                    class="inline-flex h-8 items-center rounded-md border border-input px-3 text-sm font-medium hover:bg-accent outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50"
                    test_id="clear-search"
                    on:press={move || query.set(String::new())}
                >
                    "Clear search"
                </Pressable>
            </EmptyContent>
        </Empty>
    }
}

/// The keys of the focused table. Accelerators with Cmd or Ctrl are
/// shortcuts of the window and pass through.
fn on_key(ui: &Ui, cx: &mut EventCtx<'_>) {
    let InputEvent::Key(key) = cx.input() else {
        return;
    };
    let modifiers = key.modifiers;
    if key.state != KeyState::Pressed || modifiers.control || modifiers.meta || modifiers.alt {
        return;
    }
    let state = &ui.state;
    let page = ui
        .table
        .bounds()
        .map_or(10, |bounds| (bounds.size.height / ROW_HEIGHT) as usize)
        .max(1);
    match &key.key {
        Key::Named(NamedKey::ArrowUp) => ui.step(Move::Up),
        Key::Named(NamedKey::ArrowDown) => ui.step(Move::Down),
        Key::Named(NamedKey::Home) => ui.step(Move::First),
        Key::Named(NamedKey::End) => ui.step(Move::Last),
        Key::Named(NamedKey::PageUp) => ui.step(Move::PageUp(page)),
        Key::Named(NamedKey::PageDown) => ui.step(Move::PageDown(page)),
        Key::Named(NamedKey::ArrowRight) if state.tree.get_untracked() => {
            ui.reveal(state.expand_or_descend());
        }
        Key::Named(NamedKey::ArrowLeft) if state.tree.get_untracked() => {
            ui.reveal(state.collapse_or_ascend());
        }
        Key::Named(NamedKey::Enter) => state.set_details_open(true),
        Key::Named(NamedKey::Escape) => {
            if state.query.with_untracked(String::is_empty) {
                state.select(None);
            } else {
                state.query.set(String::new());
            }
        }
        Key::Named(NamedKey::Delete | NamedKey::Backspace) => {
            state.request_end(if modifiers.shift {
                Termination::Force
            } else {
                Termination::Quit
            });
        }
        Key::Named(NamedKey::Space) => state.toggle_pause(),
        Key::Character(text) if text == " " => state.toggle_pause(),
        _ => return,
    }
    cx.prevent_default();
    cx.stop_propagation();
}

/// The focusable area around the rows, with its context menu.
fn grid(ui: Ui) -> impl View {
    let state = ui.state.clone();
    let selected = state.selected;
    let active = move || {
        selected.with(|selected| {
            selected.as_ref().map(|selected| {
                let key = selected.process.info.key;
                format!("process-{}-{}", key.pid, key.start)
            })
        })
    };
    let keys = ui.clone();
    let node = ui.table.clone();
    let list = list(ui.clone());
    let area = view! {
        <div
            class="flex min-h-0 flex-1 flex-col outline-none focus-visible:ring-[2px] focus-visible:ring-ring/60"
            role="group"
            label="Processes, arrow keys select"
            test_id="table"
            node_ref={node}
            aria-activedescendant={active}
        >
            {list}
        </div>
    };
    let area = area.on_capture(Event::KeyDown, move |cx| on_key(&keys, cx));
    let has_selection = memo(move || selected.with(Option::is_some));
    let disabled = move || !has_selection.get();
    let (quit, force, details) = (state.clone(), state.clone(), state);
    view! {
        <ContextMenu class="flex min-h-0 flex-1 flex-col">
            <ContextMenuTrigger as_child=true>{area}</ContextMenuTrigger>
            <ContextMenuContent class="w-56">
                <ContextMenuItem
                    value="details"
                    disabled={disabled}
                    on_select={move |_: String| details.set_details_open(true)}
                >
                    "Show details"
                </ContextMenuItem>
                <ContextMenuSeparator />
                <ContextMenuItem
                    value="quit"
                    disabled={disabled}
                    on_select={move |_: String| quit.request_end(Termination::Quit)}
                >
                    "Quit…"
                    <ContextMenuShortcut shortcut={Some(Action::Quit.shortcut())} />
                </ContextMenuItem>
                <ContextMenuItem
                    value="force-quit"
                    variant={ItemVariant::Destructive}
                    disabled={disabled}
                    on_select={move |_: String| force.request_end(Termination::Force)}
                >
                    "Force quit…"
                    <ContextMenuShortcut shortcut={Some(Action::ForceQuit.shortcut())} />
                </ContextMenuItem>
            </ContextMenuContent>
        </ContextMenu>
    }
}

fn list(ui: Ui) -> impl View {
    let state = ui.state.clone();
    let selected = state.selected;
    let selected_key = memo(move || {
        selected.with(|selected| selected.as_ref().map(|selected| selected.process.info.key))
    });
    let (processes, tree, rows) = (state.processes, state.tree, state.rows);
    let largest = memo(move || {
        processes.with(|processes| {
            processes
                .iter()
                .map(|process| process.info.memory)
                .max()
                .unwrap_or(0)
        })
    });
    let row_ui = ui.clone();
    VirtualList::reactive(
        rows,
        |row: &Row| row.key(),
        move |row: RowState<Row>| row_view(row_ui.clone(), row.item(), selected_key, largest, tree),
    )
    .row_height(ROW_HEIGHT)
    .overscan(4)
    .keep_offset(true)
    .role(AccessRole::ListBox)
    .label("Processes")
    .class(tw!("min-h-0 flex-1"))
    .handle(Rc::clone(&ui.list))
}

/// The bar behind a value that shows its share of the whole.
fn wash(share: f32, color: Class) -> Class {
    tw!("absolute inset-y-1 right-0 rounded-l-sm")
        .merge(color)
        .merge(
            InlineStyle::new()
                .prop(StyleProp::Width(Length::Percent(
                    share.clamp(0.0, 1.0) * 100.0,
                )))
                .into_class(),
        )
}

fn row_view(
    ui: Ui,
    row: Signal<Row>,
    selected: Memo<Option<crate::sample::ProcessKey>>,
    largest: Memo<u64>,
    tree: Signal<bool>,
) -> impl View {
    let state = ui.state.clone();
    let key = row.with_untracked(Row::key);
    let is_selected = memo(move || selected.get() == Some(key));
    let flag = move || if is_selected.get() { "true" } else { "false" };

    let label = move || {
        row.with(|row| {
            let info = &row.process.info;
            let mut label = format!(
                "{}, CPU {} percent, memory {}, CPU time {}, PID {}",
                info.name,
                format::share(row.process.cpu),
                format::bytes(info.memory),
                format::cpu_time(info.cpu_time),
                info.key.pid,
            );
            if !info.user.is_empty() {
                label.push_str(&format!(", user {}", info.user));
            }
            if tree.get() {
                label.push_str(&format!(", level {}", row.depth + 1));
                if row.children {
                    label.push_str(if row.expanded {
                        ", expanded"
                    } else {
                        ", collapsed"
                    });
                }
            }
            label
        })
    };

    let twisty = {
        let state = state.clone();
        move || -> Option<AnyView> {
            if !tree.get() {
                return None;
            }
            let (children, expanded) = row.with(|row| (row.children, row.expanded));
            if !children {
                return Some(AnyView::new(
                    view! { <span class="size-4 shrink-0"></span> },
                ));
            }
            let icon = if expanded {
                rui::icons::CHEVRON_DOWN.svg()
            } else {
                rui::icons::CHEVRON_RIGHT.svg()
            };
            let state = state.clone();
            let name = if expanded { "Collapse" } else { "Expand" };
            Some(AnyView::new(view! {
                <div
                    class="flex size-4 shrink-0 items-center justify-center rounded-sm text-muted-foreground hover:bg-muted hover:text-foreground"
                    role="button"
                    label={name}
                    test_id={format!("twisty-{}", key.pid)}
                    on:press={|cx: &mut EventCtx<'_>| cx.stop_propagation()}
                    on:click={move |cx: &mut EventCtx<'_>| {
                        cx.stop_propagation();
                        state.toggle_expanded(key);
                    }}
                >
                    <svg src={icon.to_string()} class="size-3.5" />
                </div>
            }))
        }
    };
    let indent = move || {
        let depth = row.with(|row| row.depth);
        tw!("flex h-full min-w-0 flex-1 items-center gap-1 pr-2").merge(
            InlineStyle::new()
                .prop(StyleProp::PaddingLeft(Length::Px(
                    12.0 + INDENT * f32::from(depth.min(12)),
                )))
                .into_class(),
        )
    };
    let name = move || row.with(|row| row.process.info.name.clone());
    let note = move || {
        row.with(|row| match row.process.info.state {
            state @ (ProcessState::Zombie | ProcessState::Stopped) => state.label().to_lowercase(),
            _ => String::new(),
        })
    };

    let cpu_wash = move || {
        let share = row.with(|row| row.process.cpu.unwrap_or(0.0)) / 100.0;
        wash(share, tw!("bg-cpu/18"))
    };
    let memory_wash = move || {
        let used = row.with(|row| row.process.info.memory);
        let share = used as f32 / largest.get().max(1) as f32;
        wash(share, tw!("bg-memory/18"))
    };
    let cpu = move || row.with(|row| format::share(row.process.cpu));
    let memory = move || row.with(|row| format::bytes(row.process.info.memory));
    let time = move || row.with(|row| format::cpu_time(row.process.info.cpu_time));
    let pid = key.pid.to_string();
    let user = move || row.with(|row| row.process.info.user.clone());

    let [cpu_cell, memory_cell, time_cell, pid_cell, user_cell] =
        COLUMNS.map(|(_, width)| CELL.merge(width));
    let press = {
        let ui = ui.clone();
        move |cx: &mut EventCtx<'_>| {
            ui.state.select(Some(key));
            ui.focus_table(cx);
        }
    };
    let open = {
        let state = state.clone();
        move |_: &mut EventCtx<'_>| state.set_details_open(true)
    };
    let id = row.with_untracked(row_id);
    view! {
        <div
            class="flex h-7 w-full cursor-default items-center pr-2 text-[13px] hover:bg-accent data-[selected=true]:bg-selection"
            id={id}
            label={label}
            aria-selected={flag}
            data-selected={flag}
            test_id={format!("row-{}", key.pid)}
            on:press={press}
            on:double-click={open}
        >
            <div class={indent}>
                {twisty}
                {clipped(name)}
                <span class="shrink-0 pl-1 text-xs text-muted-foreground">{note}</span>
            </div>
            <div class={cpu_cell.merge(tw!("relative"))}>
                <div class={cpu_wash}></div>
                <span class="relative font-mono text-xs">{cpu}</span>
            </div>
            <div class={memory_cell.merge(tw!("relative"))}>
                <div class={memory_wash}></div>
                <span class="relative font-mono text-xs">{memory}</span>
            </div>
            <div class={time_cell}>
                <span class="font-mono text-xs text-muted-foreground">{time}</span>
            </div>
            <div class={pid_cell}>
                <span class="font-mono text-xs text-muted-foreground">{pid}</span>
            </div>
            <div class={user_cell.merge(tw!("text-muted-foreground"))}>
                {clipped(user)}
            </div>
        </div>
    }
}
