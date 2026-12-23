//! Dock areas of the editor shell: panels as tabs, splitters for resizing,
//! hierarchy, search, console, assets, and camera.
//!
//! The layout lives in signals ([`EditorState`]): widths, visibility, and
//! the panel distribution per dock. Panels are moved via the
//! context menu of a tab (“Move to …”); real drag & drop between
//! docks does not exist with the available primitives.

use std::cell::Cell;
use std::rc::Rc;

use rui::events::{InputEvent, KeyState, MouseButton};
use rui::prelude::*;
use rui::primitives::popper::Side;
use rui::primitives::{context_menu, menu, tabs, text_input, tooltip};
use rui::style::{InlineStyle, ThemeColor};
use rui::{AnyView, Rgba, px};

use crate::icons::{self, icon};
use crate::inspector;
use crate::scene::{Material, ObjectId};
use crate::state::{Dock, EditorState, PanelId};

/// Minimum and maximum adjustable dock size in logical pixels.
const MIN_SIDE_WIDTH: f32 = 120.0;
const MAX_SIDE_WIDTH: f32 = 480.0;
const MIN_BOTTOM_HEIGHT: f32 = 96.0;
const MAX_BOTTOM_HEIGHT: f32 = 400.0;

/// Which splitter is being dragged.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Split {
    /// Splitter right of the left dock (wider = delta positive).
    Left,
    /// Splitter left of the right dock (wider = delta negative).
    Right,
    /// Splitter above the bottom dock (higher = delta negative).
    Bottom,
}

impl Split {
    fn test_id(self) -> &'static str {
        match self {
            Split::Left => "splitter-left",
            Split::Right => "splitter-right",
            Split::Bottom => "splitter-bottom",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Split::Left => "Resize hierarchy width",
            Split::Right => "Resize inspector width",
            Split::Bottom => "Resize console height",
        }
    }

    fn vertical(self) -> bool {
        !matches!(self, Split::Bottom)
    }
}

/// Left area: dock plus splitter, hideable via the view menu.
pub(crate) fn left_area(state: Rc<EditorState>) -> impl View {
    let dock_state = Rc::clone(&state);
    let split_state = Rc::clone(&state);
    view! {
        <Show when={state.left_visible}>
            <>
                {side_dock(Rc::clone(&dock_state), Dock::Left)}
                {splitter(Rc::clone(&split_state), Split::Left)}
            </>
        </Show>
    }
}

/// Right area: dock plus splitter.
pub(crate) fn right_area(state: Rc<EditorState>) -> impl View {
    let split_state = Rc::clone(&state);
    let dock_state = Rc::clone(&state);
    view! {
        <Show when={state.right_visible}>
            <>
                {splitter(Rc::clone(&split_state), Split::Right)}
                {side_dock(Rc::clone(&dock_state), Dock::Right)}
            </>
        </Show>
    }
}

/// Bottom area: splitter plus dock (rendered from the center out).
pub(crate) fn bottom_area(state: Rc<EditorState>) -> impl View {
    let split_state = Rc::clone(&state);
    let dock_state = Rc::clone(&state);
    view! {
        <Show when={state.bottom_visible}>
            <>
                {splitter(Rc::clone(&split_state), Split::Bottom)}
                {bottom_dock(Rc::clone(&dock_state))}
            </>
        </Show>
    }
}

/// Side dock with reactive width from the layout state.
fn side_dock(state: Rc<EditorState>, dock: Dock) -> AnyView {
    let size_class = {
        let state = Rc::clone(&state);
        move || {
            let value = match dock {
                Dock::Left => state.left_width.get(),
                _ => state.right_width.get(),
            };
            InlineStyle::new().width(px(value)).into_class()
        }
    };
    match dock {
        Dock::Left => AnyView::new(view! {
            <div class={size_class} test_id="dock-left">
                <div class="flex h-full min-h-0 flex-col overflow-hidden border-r border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-900">
                    {dock_tabs(state, dock)}
                </div>
            </div>
        }),
        _ => AnyView::new(view! {
            <div class={size_class} test_id="dock-right">
                <div class="flex h-full min-h-0 flex-col overflow-hidden border-l border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-900">
                    {dock_tabs(state, dock)}
                </div>
            </div>
        }),
    }
}

/// Bottom dock with reactive height from the layout state.
fn bottom_dock(state: Rc<EditorState>) -> impl View {
    let size_class = {
        let state = Rc::clone(&state);
        move || {
            InlineStyle::new()
                .height(px(state.bottom_height.get()))
                .into_class()
        }
    };
    view! {
        <div class={size_class} test_id="dock-bottom">
            <div class="flex h-full min-h-0 flex-col overflow-hidden border-t border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-900">
                {dock_tabs(state, Dock::Bottom)}
            </div>
        </div>
    }
}

/// Styling of the vertical splitter (resize width); the height comes from
/// the stretch of the flex item in the main row.
const SPLITTER_VERTICAL_CLASS: Class = tw!(
    "w-1.5 shrink-0 cursor-col-resize bg-transparent transition-colors hover:bg-indigo-400 focus:bg-indigo-400 dark:hover:bg-indigo-500 dark:focus:bg-indigo-500"
);

/// Styling of the horizontal splitter (resize height); the width comes from
/// the stretch of the flex item in the center column.
const SPLITTER_HORIZONTAL_CLASS: Class = tw!(
    "h-1.5 shrink-0 cursor-row-resize bg-transparent transition-colors hover:bg-indigo-400 focus:bg-indigo-400 dark:hover:bg-indigo-500 dark:focus:bg-indigo-500"
);

/// Short identifier of a dock for test IDs.
fn dock_id(dock: Dock) -> &'static str {
    match dock {
        Dock::Left => "left",
        Dock::Right => "right",
        Dock::Bottom => "bottom",
    }
}

/// Splitter for resizing by dragging or arrow keys, with tooltip.
fn splitter(state: Rc<EditorState>, split: Split) -> impl View {
    let drag = Rc::new(Cell::new(None::<(f32, f32)>));
    let vertical = split.vertical();
    let on_press = {
        let state = Rc::clone(&state);
        let drag = Rc::clone(&drag);
        move |cx: &mut EventCtx<'_>| {
            let InputEvent::Pointer(pointer) = cx.input() else {
                return;
            };
            // Synthetic test drags carry no button; they count as primary.
            if !matches!(pointer.button, None | Some(MouseButton::Left)) {
                return;
            }
            let start_size = match split {
                Split::Left => state.left_width.get(),
                Split::Right => state.right_width.get(),
                Split::Bottom => state.bottom_height.get(),
            };
            let axis = if vertical {
                pointer.position.x
            } else {
                pointer.position.y
            };
            drag.set(Some((axis, start_size)));
            cx.capture_pointer();
        }
    };
    let on_move = {
        let state = Rc::clone(&state);
        let drag = Rc::clone(&drag);
        move |cx: &mut EventCtx<'_>| {
            let Some((start_axis, start_size)) = drag.get() else {
                return;
            };
            let InputEvent::Pointer(pointer) = cx.input() else {
                return;
            };
            let axis = if vertical {
                pointer.position.x
            } else {
                pointer.position.y
            };
            let delta = axis - start_axis;
            set_split_size(&state, split, start_size + direction(split) * delta);
        }
    };
    let on_release = {
        let drag = Rc::clone(&drag);
        move |cx: &mut EventCtx<'_>| {
            drag.set(None);
            cx.release_pointer();
        }
    };
    let on_key = {
        let state = Rc::clone(&state);
        move |cx: &mut EventCtx<'_>| {
            let InputEvent::Key(key) = cx.input() else {
                return;
            };
            if key.state != KeyState::Pressed || cx.target() != cx.current_target() {
                return;
            }
            let step = match (&key.key, vertical) {
                (Key::Named(NamedKey::ArrowLeft), true) => -16.0,
                (Key::Named(NamedKey::ArrowRight), true) => 16.0,
                (Key::Named(NamedKey::ArrowUp), false) => 16.0,
                (Key::Named(NamedKey::ArrowDown), false) => -16.0,
                _ => return,
            };
            let current = match split {
                Split::Left => state.left_width.get(),
                Split::Right => state.right_width.get(),
                Split::Bottom => state.bottom_height.get(),
            };
            set_split_size(&state, split, current + direction(split) * step);
            cx.prevent_default();
        }
    };
    let orientation = if vertical { "vertical" } else { "horizontal" };
    let bar_class = if vertical {
        SPLITTER_VERTICAL_CLASS
    } else {
        SPLITTER_HORIZONTAL_CLASS
    };
    view! {
        <div
            role="separator"
            aria-orientation={orientation}
            tabindex="0"
            label={split.label()}
            test_id={split.test_id()}
            class={bar_class}
            on:press={on_press}
            on:move={on_move}
            on:release={on_release}
            on:key-down={on_key}
        />
    }
}

/// Sign with which a pointer delta changes the dock size.
fn direction(split: Split) -> f32 {
    match split {
        Split::Left => 1.0,
        Split::Right | Split::Bottom => -1.0,
    }
}

/// Sets the size of a dock, clamped to the allowed values.
fn set_split_size(state: &Rc<EditorState>, split: Split, value: f32) {
    match split {
        Split::Left => state
            .left_width
            .set(value.clamp(MIN_SIDE_WIDTH, MAX_SIDE_WIDTH)),
        Split::Right => state
            .right_width
            .set(value.clamp(MIN_SIDE_WIDTH, MAX_SIDE_WIDTH)),
        Split::Bottom => state
            .bottom_height
            .set(value.clamp(MIN_BOTTOM_HEIGHT, MAX_BOTTOM_HEIGHT)),
    }
}

/// Tab bar and panel pages of a dock from the layout state.
fn dock_tabs(state: Rc<EditorState>, dock: Dock) -> impl View {
    let panels_a = {
        let state = Rc::clone(&state);
        move || state.docks.get().panels(dock).to_vec()
    };
    let panels_b = {
        let state = Rc::clone(&state);
        move || state.docks.get().panels(dock).to_vec()
    };
    let active = {
        let state = Rc::clone(&state);
        move || state.docks.get().active(dock).id().to_string()
    };
    let on_change = {
        let state = Rc::clone(&state);
        move |id: String| state.set_active_by_id(dock, &id)
    };
    let tabs_state = Rc::clone(&state);
    let pages_state = Rc::clone(&state);
    let list_label = format!("Panels {}", dock.label());
    view! {
        <tabs::Root
            class="flex h-full min-h-0 flex-col"
            value={active}
            on:change={on_change}
            test_id={format!("dock-tabs-{}", dock_id(dock))}
        >
            <tabs::List
                class="flex shrink-0 flex-row items-center gap-1 border-b border-zinc-200 px-2 py-1.5 dark:border-zinc-800"
                label={list_label}
                test_id={format!("tablist-{}", dock_id(dock))}
            >
                <For each={panels_a} key=|panel| *panel>
                    {tab_item(Rc::clone(&tabs_state), *item)}
                </For>
            </tabs::List>
            <div class="min-h-0 flex-1 overflow-hidden">
                <For each={panels_b} key=|panel| *panel>
                    {panel_page(Rc::clone(&pages_state), *item)}
                </For>
            </div>
        </tabs::Root>
    }
}

/// A tab with context menu for moving the panel to another dock.
fn tab_item(state: Rc<EditorState>, panel: PanelId) -> impl View {
    let move_state = Rc::clone(&state);
    view! {
        <context_menu::Root>
            <context_menu::Trigger class="flex" label={format!("Panel {}", panel.label())}>
                <tabs::Tab
                    value={panel.id()}
                    label={panel.label()}
                    test_id={format!("tab-{}", panel.id())}
                    class="cursor-pointer rounded-lg px-3 py-1 text-sm font-medium text-zinc-500 outline-none transition-colors hover:bg-zinc-100 hover:text-zinc-900 data-[state=active]:bg-indigo-50 data-[state=active]:text-indigo-700 dark:text-zinc-400 dark:hover:bg-zinc-800 dark:hover:text-zinc-100 dark:data-[state=active]:bg-indigo-500/15 dark:data-[state=active]:text-indigo-200"
                >
                    {panel.label()}
                </tabs::Tab>
            </context_menu::Trigger>
            <context_menu::Content
                class="min-w-48 rounded-xl border border-zinc-200 bg-white p-1 shadow-lg text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                test_id={format!("tab-menu-{}", panel.id())}
            >
                <menu::Label class="px-2 py-1 text-xs font-medium text-zinc-500">
                    {format!("Panel “{}”", panel.label())}
                </menu::Label>
                <menu::Sub>
                    <menu::SubTrigger
                        label="Move to"
                        test_id={format!("tab-move-{}", panel.id())}
                        class="flex w-full cursor-pointer items-center rounded-lg px-2.5 py-1.5 text-sm outline-none data-[highlighted=true]:bg-indigo-50 data-[highlighted=true]:text-indigo-900 dark:data-[highlighted=true]:bg-indigo-500/15 dark:data-[highlighted=true]:text-indigo-100"
                    >
                        "Move to …"
                    </menu::SubTrigger>
                    <menu::SubContent
                        class="min-w-40 rounded-xl border border-zinc-200 bg-white p-1 shadow-lg text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                        test_id={format!("tab-move-content-{}", panel.id())}
                    >
                        {move_item(Rc::clone(&move_state), panel, Dock::Left)}
                        {move_item(Rc::clone(&move_state), panel, Dock::Right)}
                        {move_item(move_state, panel, Dock::Bottom)}
                    </menu::SubContent>
                </menu::Sub>
            </context_menu::Content>
        </context_menu::Root>
    }
}

/// Menu item “Move to <dock>”.
fn move_item(state: Rc<EditorState>, panel: PanelId, target: Dock) -> impl View {
    let on_select = move |_value: String| {
        state.move_panel(panel, target);
    };
    view! {
        <menu::Item
            value={target.label()}
            label={target.label()}
            test_id={format!("move-{}-{}", panel.id(), target.label())}
            on_select={on_select}
            class="flex w-full cursor-pointer items-center rounded-lg px-2.5 py-1.5 text-sm outline-none data-[highlighted=true]:bg-indigo-50 data-[highlighted=true]:text-indigo-900 dark:data-[highlighted=true]:bg-indigo-500/15 dark:data-[highlighted=true]:text-indigo-100"
        >
            {target.label()}
        </menu::Item>
    }
}

/// The panel page of a tab.
fn panel_page(state: Rc<EditorState>, panel: PanelId) -> impl View {
    let content: AnyView = match panel {
        PanelId::Hierarchy => AnyView::new(hierarchy_panel(Rc::clone(&state))),
        PanelId::Search => AnyView::new(search_panel(Rc::clone(&state))),
        PanelId::Inspector => AnyView::new(inspector::inspector_panel(Rc::clone(&state))),
        PanelId::Camera => AnyView::new(camera_panel(Rc::clone(&state))),
        PanelId::Console => AnyView::new(console_panel(Rc::clone(&state))),
        PanelId::Assets => AnyView::new(assets_panel(state)),
    };
    view! {
        <tabs::Panel
            value={panel.id()}
            test_id={format!("panel-{}", panel.id())}
            class="h-full"
        >
            {content}
        </tabs::Panel>
    }
}

/// Hierarchy panel: object list with selection, context menu, and inline renaming.
fn hierarchy_panel(state: Rc<EditorState>) -> impl View {
    let objects = {
        let state = Rc::clone(&state);
        move || state.scene.get().objects().to_vec()
    };
    let rows_state = Rc::clone(&state);
    view! {
        <div
            class="flex h-full flex-col gap-0.5 overflow-y-auto p-2"
            role="list"
            label="Scene hierarchy"
            test_id="hierarchy-list"
        >
            <For each={objects} key=|object| object.id>
                {hierarchy_row(Rc::clone(&rows_state), item.id)}
            </For>
        </div>
    }
}

/// A hierarchy row with selection, keyboard operation, and context menu.
fn hierarchy_row(state: Rc<EditorState>, id: ObjectId) -> impl View {
    let name = {
        let state = Rc::clone(&state);
        memo(move || {
            state
                .scene
                .get()
                .object(id)
                .map(|object| object.name.clone())
                .unwrap_or_default()
        })
    };
    let selected = {
        let state = Rc::clone(&state);
        memo(move || state.scene.get().selected_id() == Some(id))
    };
    let renaming = {
        let state = Rc::clone(&state);
        memo(move || state.renaming.get() == Some(id))
    };
    let row_class = move || {
        if selected.get() {
            tw!(
                "flex cursor-pointer items-center gap-2.5 rounded-lg bg-indigo-50 px-2.5 py-1.5 text-sm font-medium text-indigo-900 outline-none dark:bg-indigo-500/15 dark:text-indigo-100"
            )
        } else {
            tw!(
                "flex cursor-pointer items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-sm outline-none hover:bg-zinc-100 focus:bg-zinc-100 dark:hover:bg-zinc-800 dark:focus:bg-zinc-800"
            )
        }
    };
    let on_click = {
        let state = Rc::clone(&state);
        move |_cx: &mut EventCtx<'_>| state.select(Some(id))
    };
    let on_key = {
        let state = Rc::clone(&state);
        move |cx: &mut EventCtx<'_>| {
            let InputEvent::Key(key) = cx.input() else {
                return;
            };
            if key.state != KeyState::Pressed || cx.target() != cx.current_target() {
                return;
            }
            match &key.key {
                Key::Named(NamedKey::Enter) => {
                    state.select(Some(id));
                    cx.prevent_default();
                }
                Key::Named(NamedKey::Delete) => {
                    state.select(Some(id));
                    state.delete_selected();
                    cx.prevent_default();
                }
                Key::Named(NamedKey::F2) => {
                    state.select(Some(id));
                    state.start_rename(id);
                    cx.prevent_default();
                }
                _ => {}
            }
        }
    };
    let on_duplicate = {
        let state = Rc::clone(&state);
        move |_value: String| {
            state.select(Some(id));
            state.duplicate_selected();
        }
    };
    let on_rename = {
        let state = Rc::clone(&state);
        move |_value: String| {
            state.select(Some(id));
            state.start_rename(id);
        }
    };
    let on_delete = {
        let state = Rc::clone(&state);
        move |_value: String| {
            state.select(Some(id));
            state.delete_selected();
        }
    };
    let rename_state = Rc::clone(&state);
    let initial_name = name.get_untracked();
    view! {
        <context_menu::Root>
            <context_menu::Trigger class="block" label={name}>
                <div
                    role="listitem"
                    tabindex="0"
                    label={name}
                    test_id={format!("object-{id}")}
                    class={row_class}
                    on:click={on_click}
                    on:key-down={on_key}
                >
                    {icon(icons::CUBE, tw!("h-4 w-4 shrink-0 text-zinc-400 dark:text-zinc-500"))}
                    <Show when={renaming} fallback={text(name)}>
                        {rename_input(Rc::clone(&rename_state), id, initial_name.clone())}
                    </Show>
                </div>
            </context_menu::Trigger>
            <context_menu::Content
                class="min-w-44 rounded-xl border border-zinc-200 bg-white p-1 shadow-lg text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                test_id={format!("object-menu-{id}")}
            >
                <menu::Item
                    value="duplicate"
                    label="Duplicate"
                    test_id={format!("object-duplicate-{id}")}
                    on_select={on_duplicate}
                    class="flex w-full cursor-pointer items-center rounded-lg px-2.5 py-1.5 text-sm outline-none data-[highlighted=true]:bg-indigo-50 data-[highlighted=true]:text-indigo-900 dark:data-[highlighted=true]:bg-indigo-500/15 dark:data-[highlighted=true]:text-indigo-100"
                >
                    "Duplicate"
                </menu::Item>
                <menu::Item
                    value="rename"
                    label="Rename"
                    test_id={format!("object-rename-{id}")}
                    on_select={on_rename}
                    class="flex w-full cursor-pointer items-center rounded-lg px-2.5 py-1.5 text-sm outline-none data-[highlighted=true]:bg-indigo-50 data-[highlighted=true]:text-indigo-900 dark:data-[highlighted=true]:bg-indigo-500/15 dark:data-[highlighted=true]:text-indigo-100"
                >
                    "Rename"
                </menu::Item>
                <menu::Item
                    value="delete"
                    label="Delete"
                    test_id={format!("object-delete-{id}")}
                    on_select={on_delete}
                    class="flex w-full cursor-pointer items-center rounded-lg px-2.5 py-1.5 text-sm outline-none data-[highlighted=true]:bg-indigo-50 data-[highlighted=true]:text-indigo-900 dark:data-[highlighted=true]:bg-indigo-500/15 dark:data-[highlighted=true]:text-indigo-100"
                >
                    "Delete"
                </menu::Item>
            </context_menu::Content>
        </context_menu::Root>
    }
}

/// The inline rename field of a hierarchy row.
///
/// Own function so that the closure captures are created fresh per mount
/// (the `Show` branches are `FnMut` and must not move anything).
fn rename_input(state: Rc<EditorState>, id: ObjectId, initial_name: String) -> impl View {
    let draft = signal(String::new());
    let on_escape = {
        let state = Rc::clone(&state);
        move |cx: &mut EventCtx<'_>| {
            let InputEvent::Key(key) = cx.input() else {
                return;
            };
            if key.state == KeyState::Pressed && matches!(&key.key, Key::Named(NamedKey::Escape)) {
                state.cancel_rename();
                cx.prevent_default();
            }
        }
    };
    let on_draft = move |text: String| draft.set(text);
    let on_submit = move || {
        let text = draft.get();
        state.finish_rename(id, &text);
    };
    view! {
        <div class="min-w-0 flex-1" on:key-down={on_escape}>
            <text_input::TextInput
                default_value={initial_name}
                placeholder="Name"
                label="Object name"
                test_id={format!("rename-{id}")}
                class="w-full rounded-lg border border-zinc-200 bg-white px-2.5 py-1.5 text-sm shadow-sm outline-none focus:border-indigo-500 focus:ring-2 focus:ring-indigo-500/25 dark:border-zinc-700 dark:bg-zinc-800 dark:focus:border-indigo-400 dark:focus:ring-indigo-400/30"
                on:change={on_draft}
                on:submit={on_submit}
            />
        </div>
    }
}

/// Search panel: filter field and result list.
fn search_panel(state: Rc<EditorState>) -> impl View {
    let query = state.search;
    let results = {
        let state = Rc::clone(&state);
        memo(move || {
            let needle = query.get().to_lowercase();
            state
                .scene
                .get()
                .objects()
                .iter()
                .filter(|object| object.name.to_lowercase().contains(&needle))
                .map(|object| object.id)
                .collect::<Vec<ObjectId>>()
        })
    };
    let on_query = move |text: String| query.set(text);
    let rows_state = Rc::clone(&state);
    view! {
        <div class="flex h-full flex-col gap-2 p-2" test_id="search-panel">
            <text_input::TextInput
                value={query}
                placeholder="Search objects …"
                label="Search"
                test_id="search-input"
                class="w-full rounded-lg border border-zinc-200 bg-white px-2.5 py-1.5 text-sm shadow-sm outline-none focus:border-indigo-500 focus:ring-2 focus:ring-indigo-500/25 dark:border-zinc-700 dark:bg-zinc-800 dark:focus:border-indigo-400 dark:focus:ring-indigo-400/30"
                on:change={on_query}
            />
            <div
                class="flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto"
                role="list"
                label="Search results"
                test_id="search-results"
            >
                <For each={results} key=|id| *id>
                    {search_row(Rc::clone(&rows_state), *item)}
                </For>
            </div>
        </div>
    }
}

/// A search result that selects the object on click.
///
/// The row reads the name reactively from the scene, so a renamed object
/// shows its new name in place while the row keeps its node.
fn search_row(state: Rc<EditorState>, id: ObjectId) -> impl View {
    let name = {
        let state = Rc::clone(&state);
        memo(move || {
            state
                .scene
                .get()
                .object(id)
                .map(|object| object.name.clone())
                .unwrap_or_default()
        })
    };
    let on_click = move |_cx: &mut EventCtx<'_>| state.select(Some(id));
    view! {
        <button
            role="listitem"
            label={name}
            test_id={format!("search-result-{id}")}
            class="cursor-pointer rounded-lg px-2.5 py-1.5 text-left text-sm outline-none hover:bg-zinc-100 focus:bg-zinc-100 dark:hover:bg-zinc-800 dark:focus:bg-zinc-800"
            on:click={on_click}
        >
            {name}
        </button>
    }
}

/// Console panel: logged actions.
///
/// The lines are keyed by their running number, not by their index: the log
/// keeps only the last 200 lines, so index keys would repeat and the list
/// would stop showing new lines once the limit is reached.
fn console_panel(state: Rc<EditorState>) -> impl View {
    let lines = state.console;
    view! {
        <div
            class="flex h-full flex-col gap-0.5 overflow-y-auto p-2 font-mono text-xs"
            role="list"
            label="Console"
            test_id="console-list"
        >
            <For each={lines} key=|line| line.number>
                {console_line(item.number, item.text.clone())}
            </For>
        </div>
    }
}

/// A console line.
fn console_line(number: u64, line: String) -> impl View {
    view! {
        <div
            class="whitespace-pre-wrap text-zinc-700 dark:text-zinc-300"
            test_id={format!("console-line-{number}")}
        >
            {line}
        </div>
    }
}

/// Assets panel: materials that are assigned per click.
fn assets_panel(state: Rc<EditorState>) -> impl View {
    let rows_state = Rc::clone(&state);
    view! {
        <div
            class="flex h-full flex-col gap-1 overflow-y-auto p-2"
            role="list"
            label="Materials"
            test_id="assets-list"
        >
            <p class="px-2 pb-1 text-xs text-zinc-500">
                "Click assigns the material to the selected object."
            </p>
            <For each={Material::ALL.to_vec()} key=|material| *material>
                {material_row(Rc::clone(&rows_state), *item)}
            </For>
        </div>
    }
}

/// A material row with color swatch.
fn material_row(state: Rc<EditorState>, material: Material) -> impl View {
    let swatch = move || {
        let [r, g, b] = material.color();
        InlineStyle::new()
            .width(px(20.0))
            .height(px(20.0))
            .radius(px(4.0))
            .background(ThemeColor::same(Rgba::new(r, g, b, 1.0)))
            .into_class()
    };
    let on_click = move |_cx: &mut EventCtx<'_>| {
        if let Some(id) = state.selected_id() {
            state.with_scene_mut(|scene| scene.set_material(id, material));
            state.toast(&format!("Material “{}” assigned", material.label()));
        }
    };
    view! {
        <button
            role="listitem"
            label={material.label()}
            test_id={format!("material-{}", material.id())}
            class="flex cursor-pointer items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-sm outline-none hover:bg-zinc-100 focus:bg-zinc-100 dark:hover:bg-zinc-800 dark:focus:bg-zinc-800"
            on:click={on_click}
        >
            <span class={swatch}></span>
            <span>{material.label()}</span>
        </button>
    }
}

/// Camera panel: values, zoom, and reset.
fn camera_panel(state: Rc<EditorState>) -> impl View {
    let yaw = {
        let state = Rc::clone(&state);
        memo(move || format!("{:.2}", state.scene.get().camera().yaw))
    };
    let pitch = {
        let state = Rc::clone(&state);
        memo(move || format!("{:.2}", state.scene.get().camera().pitch))
    };
    let distance = {
        let state = Rc::clone(&state);
        memo(move || format!("{:.2}", state.scene.get().camera().distance))
    };
    let on_zoom_in = {
        let state = Rc::clone(&state);
        move |_cx: &mut EventCtx<'_>| state.zoom(-40.0)
    };
    let on_zoom_out = {
        let state = Rc::clone(&state);
        move |_cx: &mut EventCtx<'_>| state.zoom(40.0)
    };
    let on_reset = {
        let state = Rc::clone(&state);
        move |_cx: &mut EventCtx<'_>| state.reset_camera()
    };
    view! {
        <div class="flex h-full flex-col gap-3 overflow-y-auto p-3" test_id="camera-panel">
            <div class="flex flex-col gap-1.5 text-sm">
                <span class="pb-1 text-xs font-medium tracking-wide text-zinc-500">
                    "Camera (Orbit)"
                </span>
                <div class="flex items-center justify-between gap-3" test_id="camera-yaw">
                    <span class="text-zinc-500 dark:text-zinc-400">"Yaw"</span>
                    <span class="font-mono text-xs">{yaw}</span>
                </div>
                <div class="flex items-center justify-between gap-3" test_id="camera-pitch">
                    <span class="text-zinc-500 dark:text-zinc-400">"Pitch"</span>
                    <span class="font-mono text-xs">{pitch}</span>
                </div>
                <div class="flex items-center justify-between gap-3" test_id="camera-distance">
                    <span class="text-zinc-500 dark:text-zinc-400">"Distance"</span>
                    <span class="font-mono text-xs">{distance}</span>
                </div>
            </div>
            <div class="flex flex-wrap gap-2">
                <button
                    class="flex cursor-pointer items-center justify-center rounded-lg bg-indigo-600 px-3 py-1.5 text-sm font-medium text-white shadow-sm outline-none hover:bg-indigo-500 dark:bg-indigo-500 dark:hover:bg-indigo-400"
                    test_id="camera-zoom-in"
                    on:click={on_zoom_in}
                >
                    "Zoom +"
                </button>
                <button
                    class="flex cursor-pointer items-center justify-center rounded-lg bg-indigo-600 px-3 py-1.5 text-sm font-medium text-white shadow-sm outline-none hover:bg-indigo-500 dark:bg-indigo-500 dark:hover:bg-indigo-400"
                    test_id="camera-zoom-out"
                    on:click={on_zoom_out}
                >
                    "Zoom −"
                </button>
                <tooltip::Root>
                    <tooltip::Trigger as_child label="Reset camera">
                        <button
                            class="flex cursor-pointer items-center justify-center rounded-lg bg-indigo-600 px-3 py-1.5 text-sm font-medium text-white shadow-sm outline-none hover:bg-indigo-500 dark:bg-indigo-500 dark:hover:bg-indigo-400"
                            test_id="camera-reset"
                            on:click={on_reset}
                        >
                            "Reset"
                        </button>
                    </tooltip::Trigger>
                    <tooltip::Content
                        side={Side::Top}
                        class="z-50"
                        content={move || {
                            view! {
                                <span class="rounded-lg bg-zinc-900 px-2.5 py-1.5 text-xs text-zinc-50 shadow-lg dark:bg-zinc-100 dark:text-zinc-900">
                                    "Resets angle and distance to the default"
                                </span>
                            }
                        }}
                    />
                </tooltip::Root>
            </div>
            <p class="text-xs text-zinc-500">
                "Drag in the viewport to orbit, scroll to zoom, right-click for the menu."
            </p>
        </div>
    }
}
