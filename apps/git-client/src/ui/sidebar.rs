//! Repository switcher, views and branches.

use std::collections::HashSet;
use std::path::Path;

use rui::events::{InputEvent, Key, KeyState, NamedKey};
use rui::icons;
use rui::prelude::*;

use super::button::{Button, ButtonProps, Variant};
use super::items::context_menu::{
    ContextMenu, ContextMenuContent, ContextMenuContentProps, ContextMenuItem,
    ContextMenuItemProps, ContextMenuProps, ContextMenuSeparator, ContextMenuSeparatorProps,
    ContextMenuTrigger, ContextMenuTriggerProps,
};
use super::items::dropdown_menu::{
    DropdownMenu, DropdownMenuContent, DropdownMenuContentProps, DropdownMenuItem,
    DropdownMenuItemProps, DropdownMenuProps, DropdownMenuSeparator, DropdownMenuSeparatorProps,
    DropdownMenuTrigger, DropdownMenuTriggerProps,
};
use super::items::sidebar::{
    Sidebar, SidebarContent, SidebarContentProps, SidebarGroup, SidebarGroupAction,
    SidebarGroupActionProps, SidebarGroupContent, SidebarGroupContentProps, SidebarGroupLabel,
    SidebarGroupLabelProps, SidebarGroupProps, SidebarHeader, SidebarHeaderProps, SidebarMenu,
    SidebarMenuBadge, SidebarMenuBadgeProps, SidebarMenuButton, SidebarMenuButtonProps,
    SidebarMenuItem, SidebarMenuItemProps, SidebarMenuProps, SidebarProps,
};
use crate::AppState;
use crate::git::Branch;
use crate::state::MainView;

pub(crate) fn folder_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

pub(crate) fn sidebar(state: AppState) -> impl View {
    let view = state.ui.view;
    let snapshot = state.ui.snapshot;
    let locals = memo(move || {
        snapshot
            .get()
            .branches
            .iter()
            .filter(|branch| !branch.remote)
            .cloned()
            .collect::<Vec<_>>()
    });
    let remotes = memo(move || {
        snapshot
            .get()
            .branches
            .iter()
            .filter(|branch| branch.remote)
            .cloned()
            .collect::<Vec<_>>()
    });
    // A file with staged and unstaged changes is still one file.
    let changed = memo(move || {
        let snapshot = snapshot.get();
        let status = &snapshot.status;
        let files = status.staged.iter().chain(&status.unstaged);
        files.map(|file| &file.path).collect::<HashSet<_>>().len()
    });
    let changes = state.clone();
    let history = state.clone();
    let new_branch = state.clone();
    let local_rows = state.clone();
    let remote_rows = state.clone();
    view! {
        <Sidebar>
            <SidebarHeader class="border-b border-sidebar-border">
                {repository_menu(state.clone())}
            </SidebarHeader>
            <SidebarContent>
                <SidebarGroup>
                    <SidebarGroupContent>
                        <SidebarMenu>
                            <SidebarMenuItem>
                                <SidebarMenuButton
                                    icon={Some(icons::FILE_DIFF)}
                                    active={move || view.get() == MainView::Changes}
                                    on_press={move |()| changes.command("changes")}
                                >
                                    "Changes"
                                </SidebarMenuButton>
                                <SidebarMenuBadge>
                                    <span
                                        test_id="changes-count"
                                        label={move || format!("{} changed files", changed.get())}
                                    >
                                        {move || {
                                            let count = changed.get();
                                            if count == 0 { String::new() } else { count.to_string() }
                                        }}
                                    </span>
                                </SidebarMenuBadge>
                            </SidebarMenuItem>
                            <SidebarMenuItem>
                                <SidebarMenuButton
                                    icon={Some(icons::HISTORY)}
                                    active={move || view.get() == MainView::History}
                                    on_press={move |()| history.command("history")}
                                >
                                    "History"
                                </SidebarMenuButton>
                            </SidebarMenuItem>
                        </SidebarMenu>
                    </SidebarGroupContent>
                </SidebarGroup>
                <SidebarGroup>
                    <SidebarGroupLabel>"Branches"</SidebarGroupLabel>
                    <SidebarGroupAction
                        label="New branch"
                        on_press={move |()| new_branch.command("new-branch")}
                    >
                        <svg src={icons::PLUS.svg()} class="size-4"/>
                    </SidebarGroupAction>
                    <SidebarGroupContent>
                        <SidebarMenu>
                            <For each={locals} key={|branch: &Branch| (branch.name.clone(), branch.current)}>
                                {branch_row(local_rows.clone(), item.clone())}
                            </For>
                        </SidebarMenu>
                    </SidebarGroupContent>
                </SidebarGroup>
                <SidebarGroup class={move || if remotes.get().is_empty() { tw!("hidden") } else { Class::EMPTY }}>
                    <SidebarGroupLabel>"Remote branches"</SidebarGroupLabel>
                    <SidebarGroupContent>
                        <SidebarMenu>
                            <For each={remotes} key={|branch: &Branch| branch.name.clone()}>
                                {remote_row(remote_rows.clone(), item.clone())}
                            </For>
                        </SidebarMenu>
                    </SidebarGroupContent>
                </SidebarGroup>
            </SidebarContent>
        </Sidebar>
    }
}

fn repository_menu(state: AppState) -> impl View {
    let root = state.ui.root;
    let name = move || root.get().as_deref().map(folder_name).unwrap_or_default();
    let recent = state.recent;
    let entries = state.clone();
    let open = state;
    view! {
        <DropdownMenu>
            <DropdownMenuTrigger as_child>
                <Button variant={Variant::Ghost} class="w-full justify-start gap-2 px-2" test_id="repository-menu">
                    <svg src={icons::FOLDER_GIT_2.svg()} class="size-4 shrink-0 text-muted-foreground"/>
                    {text(name).class(tw!("min-w-0 flex-1 truncate text-left font-semibold"))}
                    <svg src={icons::CHEVRON_DOWN.svg()} class="size-4 shrink-0 text-muted-foreground"/>
                </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent class="w-64">
                {move || {
                    let current = root.get();
                    let rows: Vec<_> = recent
                        .get()
                        .into_iter()
                        .filter(|path| Some(path) != current.as_ref())
                        .map(|path| {
                            let state = entries.clone();
                            let full = path.display().to_string();
                            view! {
                                <DropdownMenuItem
                                    value={full.clone()}
                                    label={folder_name(&path)}
                                    on_select={move |_: String| state.open(path.clone())}
                                >
                                    <svg src={icons::FOLDER.svg()} class="size-4 shrink-0"/>
                                    <span class="shrink-0">{folder_name(Path::new(&full))}</span>
                                </DropdownMenuItem>
                            }
                        })
                        .collect();
                    let separator = (!rows.is_empty()).then(|| view! { <DropdownMenuSeparator/> });
                    view! { <div class="flex flex-col">{rows}{separator}</div> }
                }}
                <DropdownMenuItem
                    value="open"
                    label="Open repository…"
                    on_select={move |_: String| open.command("open")}
                >
                    <svg src={icons::FOLDER_OPEN.svg()} class="size-4 shrink-0"/>
                    "Open repository…"
                </DropdownMenuItem>
            </DropdownMenuContent>
        </DropdownMenu>
    }
}

fn branch_row(state: AppState, branch: Branch) -> impl View {
    let name = branch.name;
    let current = branch.current;
    let glyph = if current {
        icons::CHECK
    } else {
        icons::GIT_BRANCH
    };
    let press = (state.clone(), name.clone());
    let key = (state.clone(), name.clone());
    let switch = (state.clone(), name.clone());
    let remove = (state, name.clone());
    let label = if current {
        format!("{name}, current branch")
    } else {
        name.clone()
    };
    let on_key = move |cx: &mut EventCtx<'_>| {
        if let InputEvent::Key(event) = cx.input()
            && event.state == KeyState::Pressed
            && matches!(
                event.key,
                Key::Named(NamedKey::Delete | NamedKey::Backspace)
            )
        {
            key.0.ask_delete_branch(&key.1);
            cx.prevent_default();
        }
    };
    view! {
        <SidebarMenuItem>
            <div class="w-full" tabindex="-1" on:key-down={on_key}>
            <ContextMenu>
                <ContextMenuTrigger as_child>
                    <SidebarMenuButton
                        icon={Some(glyph)}
                        active={current}
                        label={label}
                        on_press={move |()| press.0.switch_to(&press.1)}
                    >
                        {text(name.clone()).class(tw!("min-w-0 truncate"))}
                    </SidebarMenuButton>
                </ContextMenuTrigger>
                <ContextMenuContent>
                    <ContextMenuItem
                        value="switch"
                        label="Switch to branch"
                        disabled={current}
                        on_select={move |_: String| switch.0.switch_to(&switch.1)}
                    >
                        "Switch to branch"
                    </ContextMenuItem>
                    <ContextMenuSeparator/>
                    <ContextMenuItem
                        variant={super::items::context_menu::Variant::Destructive}
                        value="delete"
                        label="Delete branch…"
                        disabled={current}
                        on_select={move |_: String| remove.0.ask_delete_branch(&remove.1)}
                    >
                        "Delete branch…"
                    </ContextMenuItem>
                </ContextMenuContent>
            </ContextMenu>
            </div>
        </SidebarMenuItem>
    }
}

fn remote_row(state: AppState, branch: Branch) -> impl View {
    let name = branch.name;
    let target = name.clone();
    view! {
        <SidebarMenuItem>
            <SidebarMenuButton
                icon={Some(icons::CLOUD_UPLOAD)}
                label={format!("Check out {name}")}
                on_press={move |()| state.switch_to(&target)}
            >
                {text(name.clone()).class(tw!("min-w-0 truncate"))}
            </SidebarMenuButton>
        </SidebarMenuItem>
    }
}
