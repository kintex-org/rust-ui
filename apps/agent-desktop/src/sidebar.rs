//! The sidebar: project list and virtualized thread list with context menus.

use rui::events::{InputEvent, Key, KeyState, NamedKey};
use rui::prelude::*;
use rui::primitives::context_menu;
use rui::primitives::virtual_list::VirtualList;

use crate::icons::{self, icon};
use crate::state::{AppState, Project, Thread};
use crate::theme;
use crate::widgets::{IconButton, IconButtonProps};

/// Layout class of a project row; the theme classes merge over it.
const PROJECT_ROW: Class = tw!(
    "flex h-8 cursor-pointer items-center gap-2.5 rounded-lg px-2.5 text-sm font-medium transition-colors"
);
/// Layout class of a thread row; the theme classes merge over it.
const THREAD_ROW: Class =
    tw!("flex h-9 cursor-pointer items-center gap-2.5 rounded-lg px-2.5 text-sm transition-colors");
/// Layout class of the context menu surface.
const MENU_CONTENT: Class = tw!("w-48 rounded-xl border p-1 shadow-lg");
/// Layout class of one context menu entry.
const MENU_ENTRY: Class = tw!("flex h-8 cursor-pointer items-center gap-2 rounded-lg px-2 text-sm");
/// Layout class of the section captions.
const SECTION: Class = tw!("px-4 pt-4 pb-1.5 text-xs font-semibold tracking-wide");

/// Activates a row on Enter or Space.
fn row_key(cx: &mut EventCtx<'_>, activate: impl FnOnce()) {
    let InputEvent::Key(key) = cx.input() else {
        return;
    };
    if key.state != KeyState::Pressed {
        return;
    }
    let activate_key = matches!(
        &key.key,
        Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space)
    );
    if activate_key {
        activate();
        cx.prevent_default();
    }
}

/// Merges the row layout with the theme classes for the given selection.
fn row_class(layout: Class, dark: Signal<bool>, selected: bool) -> impl Fn() -> Class {
    move || {
        let is_dark = dark.get();
        let base = layout
            .clone()
            .merge(theme::ROW.get(is_dark))
            .merge(theme::ROW_HOVER.get(is_dark));
        if selected {
            base.merge(theme::ROW_SELECTED.get(is_dark))
        } else {
            base
        }
    }
}

/// The class of the icon in front of a row.
fn row_icon_class(dark: Signal<bool>, selected: bool) -> Class {
    let is_dark = dark.get();
    let base = tw!("shrink-0");
    if selected {
        base.merge(theme::ROW_ICON_SELECTED.get(is_dark))
    } else {
        base.merge(theme::ROW_ICON.get(is_dark))
    }
}

/// Builds one project row.
fn project_row(state: AppState, id: u64, name: String) -> impl View {
    let selected = state.selected_project;
    let dark = state.dark;
    let class = move || row_class(PROJECT_ROW, dark, selected.get() == id)();
    let icon_class = move || row_icon_class(dark, selected.get() == id);
    let on_click = {
        let state = state.clone();
        move |_cx: &mut EventCtx<'_>| state.select_project(id)
    };
    let on_key = {
        let state = state.clone();
        move |cx: &mut EventCtx<'_>| row_key(cx, || state.select_project(id))
    };
    view! {
        <div
            class={class}
            role="button"
            tabindex="0"
            label={name.clone()}
            test_id={format!("project-row-{id}")}
            on:click={on_click}
            on:key-down={on_key}
        >
            <span class={icon_class}>{icon(icons::FOLDER, tw!("h-4 w-4"))}</span>
            <span class="truncate">{name}</span>
        </div>
    }
}

/// Builds one thread row wrapped in its context menu.
fn thread_row(state: AppState, id: u64, title: String) -> impl View {
    let selected = state.selected_thread;
    let dark = state.dark;
    let class = move || row_class(THREAD_ROW, dark, selected.get() == Some(id))();
    let icon_class = move || row_icon_class(dark, selected.get() == Some(id));
    let on_click = {
        let state = state.clone();
        move |_cx: &mut EventCtx<'_>| state.select_thread(id)
    };
    let on_key = {
        let state = state.clone();
        move |cx: &mut EventCtx<'_>| row_key(cx, || state.select_thread(id))
    };
    let on_rename = {
        let state = state.clone();
        move |_value: String| state.open_rename(id)
    };
    let on_delete = {
        let state = state.clone();
        move |_value: String| state.delete_thread(id)
    };
    view! {
        <context_menu::Root>
            <context_menu::Trigger as_child>
                <div
                    class={class}
                    role="button"
                    tabindex="0"
                    label={title.clone()}
                    test_id={format!("thread-row-{id}")}
                    on:click={on_click}
                    on:key-down={on_key}
                >
                    <span class={icon_class}>{icon(icons::MESSAGE, tw!("h-4 w-4"))}</span>
                    <span class="truncate">{title}</span>
                </div>
            </context_menu::Trigger>
            <context_menu::Content
                class={theme::SURFACE.merged(dark, MENU_CONTENT)}
                test_id={format!("thread-menu-{id}")}
            >
                <context_menu::Item
                    value="rename"
                    label="Rename"
                    test_id={format!("menu-rename-{id}")}
                    class={theme::MENU_ITEM.merged(dark, MENU_ENTRY)}
                    on_select={on_rename}
                >
                    {icon(icons::PENCIL, tw!("h-4 w-4"))}
                    "Rename"
                </context_menu::Item>
                <context_menu::Item
                    value="delete"
                    label="Delete"
                    test_id={format!("menu-delete-{id}")}
                    class={theme::MENU_DESTRUCTIVE.merged(dark, MENU_ENTRY)}
                    on_select={on_delete}
                >
                    {icon(icons::TRASH, tw!("h-4 w-4"))}
                    "Delete"
                </context_menu::Item>
            </context_menu::Content>
        </context_menu::Root>
    }
}

/// The sidebar with the project list and the virtualized thread list of the
/// selected project.
///
/// Both lists are `VirtualList`s; the stress test project contributes 10,000
/// deterministically generated threads for the performance test. Thread rows
/// carry a context menu (rename, delete) and are operable by keyboard.
#[component]
pub fn Sidebar(state: AppState) -> impl View {
    let dark = state.dark;
    let projects_state = state.clone();
    let threads_state = state.clone();
    let on_palette = {
        let state = state.clone();
        move || state.toggle_palette()
    };
    let on_settings = {
        let state = state.clone();
        move || state.settings_open.set(true)
    };
    let project_row = move |project: &Project, _index: usize| {
        project_row(projects_state.clone(), project.id, project.name.clone())
    };
    let thread_row = move |thread: &Thread, _index: usize| {
        thread_row(threads_state.clone(), thread.id, thread.title.clone())
    };
    view! {
        <div
            class={theme::SIDEBAR.merged(dark, tw!("flex h-full w-72 shrink-0 flex-col border-r"))}
            role="region"
            label="Sidebar"
            test_id="sidebar"
        >
            <div class="flex items-center justify-between gap-2 px-4 py-3">
                <div class="flex items-center gap-2.5">
                    <div class={theme::BRAND_TILE.merge(tw!("flex h-8 w-8 items-center justify-center rounded-lg"))}>
                        {icon(icons::SPARK, tw!("h-4 w-4"))}
                    </div>
                    <span class="text-sm font-semibold">"Agent-Desktop"</span>
                </div>
                <div class="flex items-center gap-1">
                    <IconButton
                        state={state.clone()}
                        label="Command palette (Ctrl+K)"
                        test_id="open-palette"
                        class={tw!("h-8 w-8 rounded-lg")}
                        on_press={on_palette}
                    >
                        {icon(icons::SEARCH, tw!("h-4 w-4"))}
                    </IconButton>
                    <IconButton
                        state={state.clone()}
                        label="Settings"
                        test_id="open-settings"
                        class={tw!("h-8 w-8 rounded-lg")}
                        on_press={on_settings}
                    >
                        {icon(icons::SLIDERS, tw!("h-4 w-4"))}
                    </IconButton>
                </div>
            </div>
            <div class={theme::MUTED.merged(dark, SECTION)}>"Projects"</div>
            <div class="px-2">
                {VirtualList::new(state.projects, |project: &Project| project.id, project_row)
                    .row_height(32.0)
                    .overscan(2)
                    .label("Projects")
                    .class(tw!("h-32 w-full"))}
            </div>
            <div class={theme::MUTED.merged(dark, SECTION)}>"Threads"</div>
            <div class="flex min-h-0 flex-1 flex-col px-2 pb-2">
                {VirtualList::new(
                    state.current_threads,
                    |thread: &Thread| thread.id,
                    thread_row,
                )
                .row_height(36.0)
                .overscan(4)
                .label("Threads")
                .class(tw!("h-full w-full"))}
            </div>
        </div>
    }
}
