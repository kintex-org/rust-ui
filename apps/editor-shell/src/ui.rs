//! Root view of the editor shell: menu bar, dock area, and overlays.
//!
//! The view uses exclusively the `rui` facade: primitives from
//! `rui::primitives`, the `Viewport` from `rui::viewport`, and theme classes.

use std::rc::Rc;
use std::time::Duration;

use rui::WindowCommand;
use rui::events::{InputEvent, KeyState};
use rui::prelude::*;
use rui::primitives::{menu, toast, tooltip};

use crate::icons::{self, icon};
use crate::panels;
use crate::stage;
use crate::state::{Dock, EditorState};

/// Styling of the toast entries.
const TOAST_ITEM_CLASS: Class = tw!(
    "rounded-lg border border-zinc-200 bg-white px-4 py-2 text-sm shadow-lg text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
);

/// Styling of the toast close button.
const TOAST_CLOSE_CLASS: Class =
    tw!("ml-4 text-zinc-500 hover:text-zinc-900 dark:hover:text-zinc-100");

/// Builds the complete editor view around the shared state.
///
/// The root is a `toast::Provider` with `tooltip::Provider` beneath it;
/// inside lie the menu bar, the three dock areas with the viewport in the
/// middle, and the toast display. Global shortcuts (Ctrl/Cmd+N, S, D, Q)
/// hang off the root element.
///
/// # Example
///
/// ```rust
/// use std::rc::Rc;
/// use editor_shell::{EditorState, editor_view};
/// use rui::prelude::*;
///
/// let state = Rc::new(EditorState::new());
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(editor_view(Rc::clone(&state)));
/// assert!(tree.node(root).is_some());
/// ```
pub fn editor_view(state: Rc<EditorState>) -> impl View {
    let on_key = {
        let state = Rc::clone(&state);
        move |cx: &mut EventCtx<'_>| {
            let InputEvent::Key(key) = cx.input() else {
                return;
            };
            if key.state != KeyState::Pressed || key.repeat {
                return;
            }
            let mods = cx.modifiers();
            if !mods.control && !mods.meta {
                return;
            }
            let handled = match &key.key {
                Key::Character(character) => match character.to_ascii_lowercase().as_str() {
                    "n" => {
                        new_object(&state);
                        true
                    }
                    "s" => {
                        state.toast("Scene saved (demo)");
                        true
                    }
                    "d" => {
                        state.duplicate_selected();
                        true
                    }
                    "q" => {
                        cx.window_command(WindowCommand::Close);
                        true
                    }
                    _ => false,
                },
                _ => false,
            };
            if handled {
                cx.prevent_default();
            }
        }
    };
    view! {
        <toast::Provider queue={state.toasts.clone()} duration={Duration::from_secs(4)}>
            <tooltip::Provider delay={Duration::from_millis(500)}>
                <div
                    class="flex h-screen w-screen flex-col overflow-hidden bg-zinc-100 text-zinc-900 dark:bg-zinc-950 dark:text-zinc-100"
                    test_id="editor-root"
                    on:key-down={on_key}
                >
                    {menu_bar(Rc::clone(&state))}
                    <div class="flex min-h-0 flex-1 flex-row">
                        {panels::left_area(Rc::clone(&state))}
                        {stage::center_area(Rc::clone(&state))}
                        {panels::right_area(Rc::clone(&state))}
                    </div>
                    <toast::Viewport
                        class="pointer-events-none absolute bottom-4 right-4 flex flex-col items-end gap-2"
                        item_class={TOAST_ITEM_CLASS}
                        close_class={TOAST_CLOSE_CLASS}
                        test_id="toast-viewport"
                    />
                </div>
            </tooltip::Provider>
        </toast::Provider>
    }
}

/// Creates a new object, selects it, and toasts the action.
pub(crate) fn new_object(state: &Rc<EditorState>) {
    let id = state.add_object("New");
    let name = state
        .scene
        .get()
        .object(id)
        .map(|object| object.name.clone())
        .unwrap_or_default();
    state.toast(&format!("Object “{name}” created"));
}

/// Runs a menu action.
pub(crate) fn run_action(state: &Rc<EditorState>, action: &str) {
    match action {
        "new" => new_object(state),
        "save" => state.toast("Scene saved (demo)"),
        "quit" => state.toast("To quit: press Ctrl+Q or close the window"),
        "duplicate" => {
            state.duplicate_selected();
        }
        "delete" => {
            state.delete_selected();
        }
        "rename" => {
            if let Some(id) = state.selected_id() {
                state.start_rename(id);
            }
        }
        "deselect" => state.select(None),
        "reset-camera" => state.reset_camera(),
        "show-all" => {
            for dock in Dock::ALL {
                state.set_dock_visible(dock, true);
            }
            state.toast("All panels shown");
        }
        "shortcuts" => {
            state.toast("Ctrl+N new · Ctrl+S save · Ctrl+D duplicate · Del delete · F2 rename")
        }
        "about" => state.toast("Editor-Shell 0.1 — rust-ui reference app"),
        other => state.log(&format!("Unknown action: {other}")),
    }
}

/// The menu bar with File, Edit, View, and Help.
fn menu_bar(state: Rc<EditorState>) -> impl View {
    view! {
        <div class="flex h-12 shrink-0 flex-row items-center gap-3 border-b border-zinc-200 bg-white px-3 dark:border-zinc-800 dark:bg-zinc-900">
            <div class="flex items-center gap-2 pl-1 pr-2">
                <div class="flex h-7 w-7 items-center justify-center rounded-lg bg-linear-to-br from-indigo-500 to-violet-600 text-white shadow-sm">
                    {icon(icons::CUBE, tw!("h-4 w-4"))}
                </div>
                <span class="text-sm font-semibold">"Editor-Shell"</span>
            </div>
            <div
                class="flex flex-row items-center gap-0.5"
                role="menubar"
                label="Main menu"
                test_id="menu-bar"
            >
                {file_menu(Rc::clone(&state))}
                {edit_menu(Rc::clone(&state))}
                {view_menu(Rc::clone(&state))}
                {help_menu(Rc::clone(&state))}
            </div>
        </div>
    }
}

/// A menu item with label and optional shortcut display.
fn action_item(
    state: Rc<EditorState>,
    action: &'static str,
    label: &'static str,
    shortcut: &'static str,
    test_id: &'static str,
) -> impl View {
    let on_select = move |_value: String| run_action(&state, action);
    view! {
        <menu::Item
            value={action}
            label={label}
            test_id={test_id}
            on_select={on_select}
            class={MENU_ITEM_CLASS}
        >
            <span>{label}</span>
            <span class="text-xs text-zinc-400 dark:text-zinc-500">{shortcut}</span>
        </menu::Item>
    }
}

/// Styling class for expanding menu levels.
const MENU_CONTENT_CLASS: Class = tw!(
    "min-w-56 rounded-xl border border-zinc-200 bg-white p-1 shadow-lg text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
);

/// Styling class for menu triggers in the bar.
const MENU_TRIGGER_CLASS: Class = tw!(
    "cursor-pointer rounded-lg px-3 py-1.5 text-sm outline-none transition-colors hover:bg-zinc-100 data-[state=open]:bg-zinc-100 dark:hover:bg-zinc-800 dark:data-[state=open]:bg-zinc-800"
);

/// Styling class for menu items.
const MENU_ITEM_CLASS: Class = tw!(
    "flex w-full cursor-pointer items-center justify-between gap-6 rounded-lg px-2.5 py-1.5 text-sm outline-none data-[highlighted=true]:bg-indigo-50 data-[highlighted=true]:text-indigo-900 dark:data-[highlighted=true]:bg-indigo-500/15 dark:data-[highlighted=true]:text-indigo-100"
);

fn file_menu(state: Rc<EditorState>) -> impl View {
    view! {
        <menu::Root>
            <menu::Trigger label="File" test_id="menu-file" class={MENU_TRIGGER_CLASS}>
                "File"
            </menu::Trigger>
            <menu::Content class={MENU_CONTENT_CLASS} test_id="menu-file-content">
                {action_item(Rc::clone(&state), "new", "New", "Ctrl+N", "action-new")}
                {action_item(Rc::clone(&state), "save", "Save", "Ctrl+S", "action-save")}
                <menu::Separator class="my-1 h-px bg-zinc-200 dark:bg-zinc-700" />
                {action_item(state, "quit", "Quit", "Ctrl+Q", "action-quit")}
            </menu::Content>
        </menu::Root>
    }
}

fn edit_menu(state: Rc<EditorState>) -> impl View {
    view! {
        <menu::Root>
            <menu::Trigger label="Edit" test_id="menu-edit" class={MENU_TRIGGER_CLASS}>
                "Edit"
            </menu::Trigger>
            <menu::Content class={MENU_CONTENT_CLASS} test_id="menu-edit-content">
                {action_item(Rc::clone(&state), "duplicate", "Duplicate", "Ctrl+D", "action-duplicate")}
                {action_item(Rc::clone(&state), "delete", "Delete", "Del", "action-delete")}
                {action_item(Rc::clone(&state), "rename", "Rename", "F2", "action-rename")}
                <menu::Separator class="my-1 h-px bg-zinc-200 dark:bg-zinc-700" />
                {action_item(state, "deselect", "Deselect", "Esc", "action-deselect")}
            </menu::Content>
        </menu::Root>
    }
}

fn view_menu(state: Rc<EditorState>) -> impl View {
    let left = state.left_visible;
    let right = state.right_visible;
    let bottom = state.bottom_visible;
    let on_left = {
        let state = Rc::clone(&state);
        move |next: bool| state.set_dock_visible(Dock::Left, next)
    };
    let on_right = {
        let state = Rc::clone(&state);
        move |next: bool| state.set_dock_visible(Dock::Right, next)
    };
    let on_bottom = {
        let state = Rc::clone(&state);
        move |next: bool| state.set_dock_visible(Dock::Bottom, next)
    };
    view! {
        <menu::Root>
            <menu::Trigger label="View" test_id="menu-view" class={MENU_TRIGGER_CLASS}>
                "View"
            </menu::Trigger>
            <menu::Content class={MENU_CONTENT_CLASS} test_id="menu-view-content">
                <menu::Sub>
                    <menu::SubTrigger
                        label="Panels"
                        test_id="menu-panels"
                        class={MENU_ITEM_CLASS}
                    >
                        "Panels"
                    </menu::SubTrigger>
                    <menu::SubContent class={MENU_CONTENT_CLASS} test_id="menu-panels-content">
                        <menu::CheckboxItem
                            value="panel-left"
                            label="Hierarchy"
                            test_id="toggle-panel-left"
                            checked={left}
                            on_checked_change={on_left}
                            class={MENU_ITEM_CLASS}
                        >
                            "Hierarchy (left)"
                        </menu::CheckboxItem>
                        <menu::CheckboxItem
                            value="panel-right"
                            label="Inspector"
                            test_id="toggle-panel-right"
                            checked={right}
                            on_checked_change={on_right}
                            class={MENU_ITEM_CLASS}
                        >
                            "Inspector (right)"
                        </menu::CheckboxItem>
                        <menu::CheckboxItem
                            value="panel-bottom"
                            label="Console"
                            test_id="toggle-panel-bottom"
                            checked={bottom}
                            on_checked_change={on_bottom}
                            class={MENU_ITEM_CLASS}
                        >
                            "Console and Assets (bottom)"
                        </menu::CheckboxItem>
                    </menu::SubContent>
                </menu::Sub>
                <menu::Separator class="my-1 h-px bg-zinc-200 dark:bg-zinc-700" />
                {action_item(Rc::clone(&state), "reset-camera", "Reset camera", "", "action-reset-camera")}
                {action_item(state, "show-all", "Show all panels", "", "action-show-all")}
            </menu::Content>
        </menu::Root>
    }
}

fn help_menu(state: Rc<EditorState>) -> impl View {
    view! {
        <menu::Root>
            <menu::Trigger label="Help" test_id="menu-help" class={MENU_TRIGGER_CLASS}>
                "Help"
            </menu::Trigger>
            <menu::Content class={MENU_CONTENT_CLASS} test_id="menu-help-content">
                {action_item(Rc::clone(&state), "shortcuts", "Keyboard shortcuts", "", "action-shortcuts")}
                {action_item(state, "about", "About Editor-Shell", "", "action-about")}
            </menu::Content>
        </menu::Root>
    }
}
