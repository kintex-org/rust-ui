//! Center of the editor shell: viewport with wgpu 3D scene, camera interaction,
//! and context menu.
//!
//! The `Viewport` from `rui::viewport` shows the texture that [`EditorState`]
//! renders via the shared wgpu device. Dragging orbits the camera,
//! scrolling zooms, a click without movement selects an object via
//! `Scene::pick`. The context menu offers duplicate, delete, and camera reset.

use std::cell::Cell;
use std::rc::Rc;

use rui::NodeRef;
use rui::events::{InputEvent, KeyState, MouseButton};
use rui::prelude::*;
use rui::primitives::popper::Side;
use rui::primitives::{context_menu, menu, tooltip};
use rui::viewport::{Viewport, ViewportProps};

use crate::panels;
use crate::state::{EDITOR_SURFACE, EditorState};
use crate::ui::run_action;

/// Movement in pixels up to which a press still counts as a click (selection).
const CLICK_SLOP: f32 = 4.0;

/// Middle area: header, viewport, and the hideable dock at the bottom.
pub(crate) fn center_area(state: Rc<EditorState>) -> impl View {
    let header_state = Rc::clone(&state);
    let viewport_state = Rc::clone(&state);
    let bottom_state = Rc::clone(&state);
    view! {
        <div class="flex min-w-0 flex-1 flex-col" test_id="center-area">
            {viewport_header(header_state)}
            <div class="relative flex min-h-0 flex-1 flex-col">
                {viewport_stack(viewport_state)}
            </div>
            {panels::bottom_area(bottom_state)}
        </div>
    }
}

/// Header above the viewport: selected object and usage hint.
fn viewport_header(state: Rc<EditorState>) -> impl View {
    let title = {
        let state = Rc::clone(&state);
        memo(move || {
            state
                .scene
                .get()
                .selected()
                .map(|object| object.name.clone())
                .unwrap_or_else(|| "No selection".to_string())
        })
    };
    let on_help = {
        let state = Rc::clone(&state);
        move |_cx: &mut EventCtx<'_>| run_action(&state, "shortcuts")
    };
    view! {
        <div
            class="flex h-9 shrink-0 items-center justify-between gap-4 border-b border-zinc-200 bg-white px-4 text-xs text-zinc-500 dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-400"
            test_id="viewport-header"
        >
            <span
                class="truncate font-medium text-zinc-700 dark:text-zinc-300"
                label={title}
                test_id="viewport-selection"
            >
                {title}
            </span>
            <div class="flex shrink-0 items-center gap-3">
                <span>"Drag: camera · Scroll: zoom · Right-click: menu"</span>
                <tooltip::Root>
                    <tooltip::Trigger as_child label="Keyboard shortcuts">
                        <button
                            class="flex h-5 w-5 cursor-pointer items-center justify-center rounded-full border border-zinc-300 text-xs outline-none hover:bg-zinc-100 focus:bg-zinc-100 dark:border-zinc-700 dark:hover:bg-zinc-800 dark:focus:bg-zinc-800"
                            test_id="help-button"
                            on:click={on_help}
                        >
                            "?"
                        </button>
                    </tooltip::Trigger>
                    <tooltip::Content
                        side={Side::Bottom}
                        class="z-50"
                        content={move || {
                            view! {
                                <span class="rounded-lg bg-zinc-900 px-2.5 py-1.5 text-xs text-zinc-50 shadow-lg dark:bg-zinc-100 dark:text-zinc-900">
                                    "Ctrl+N new · Ctrl+S save · Ctrl+D duplicate · Del delete · F2 rename"
                                </span>
                            }
                        }}
                    />
                </tooltip::Root>
            </div>
        </div>
    }
}

/// Viewport with focus frame, camera keyboard, and context menu.
fn viewport_stack(state: Rc<EditorState>) -> impl View {
    let viewport_ref = NodeRef::new();
    // Press start for click detection (selection vs. orbit).
    let press = Rc::new(Cell::new(None::<Point>));
    let moved = Rc::new(Cell::new(0.0_f32));
    let dragging = Rc::new(Cell::new(false));

    let on_resize = {
        let state = Rc::clone(&state);
        move |cx: &mut EventCtx<'_>| {
            if let Some(event) = cx.resize() {
                state.record_resize(event.size, event.scale);
                cx.request_frame();
            }
        }
    };
    let on_press = {
        let press = Rc::clone(&press);
        let moved = Rc::clone(&moved);
        let dragging = Rc::clone(&dragging);
        move |cx: &mut EventCtx<'_>| {
            let InputEvent::Pointer(pointer) = cx.input() else {
                return;
            };
            // Synthetic test drags carry no button; they count as primary.
            if !matches!(pointer.button, None | Some(MouseButton::Left)) {
                return;
            }
            press.set(Some(pointer.position));
            moved.set(0.0);
            dragging.set(true);
            cx.capture_pointer();
        }
    };
    let on_move = {
        let state = Rc::clone(&state);
        let moved = Rc::clone(&moved);
        let dragging = Rc::clone(&dragging);
        move |cx: &mut EventCtx<'_>| {
            if !dragging.get() {
                return;
            }
            let InputEvent::Pointer(pointer) = cx.input() else {
                return;
            };
            moved.set(moved.get() + pointer.delta.x.abs() + pointer.delta.y.abs());
            if moved.get() > CLICK_SLOP {
                state.orbit(pointer.delta.x, pointer.delta.y);
                cx.request_frame();
            }
        }
    };
    let on_release = {
        let state = Rc::clone(&state);
        let press = Rc::clone(&press);
        let moved = Rc::clone(&moved);
        let dragging = Rc::clone(&dragging);
        let viewport_ref = viewport_ref.clone();
        move |cx: &mut EventCtx<'_>| {
            if !dragging.get() {
                return;
            }
            dragging.set(false);
            cx.release_pointer();
            // A press without significant movement counts as a click and selects.
            if moved.get() <= CLICK_SLOP
                && let (Some(bounds), Some(position)) =
                    (viewport_ref.bounds(), cx.pointer_position())
            {
                let local = Point::new(position.x - bounds.origin.x, position.y - bounds.origin.y);
                let hit = state.scene.get().pick(bounds.size, local);
                state.select(hit);
                cx.request_frame();
            }
            press.set(None);
        }
    };
    let on_scroll = {
        let state = Rc::clone(&state);
        move |cx: &mut EventCtx<'_>| {
            let InputEvent::Scroll(scroll) = cx.input() else {
                return;
            };
            state.zoom(scroll.delta.y);
            cx.request_frame();
            cx.prevent_default();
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
            let handled = match &key.key {
                Key::Named(NamedKey::ArrowLeft) => {
                    state.orbit(-16.0, 0.0);
                    true
                }
                Key::Named(NamedKey::ArrowRight) => {
                    state.orbit(16.0, 0.0);
                    true
                }
                Key::Named(NamedKey::ArrowUp) => {
                    state.orbit(0.0, -16.0);
                    true
                }
                Key::Named(NamedKey::ArrowDown) => {
                    state.orbit(0.0, 16.0);
                    true
                }
                Key::Character(character) if character == "+" => {
                    state.zoom(-40.0);
                    true
                }
                Key::Character(character) if character == "-" => {
                    state.zoom(40.0);
                    true
                }
                _ => false,
            };
            if handled {
                cx.prevent_default();
                cx.request_frame();
            }
        }
    };
    let on_duplicate = {
        let state = Rc::clone(&state);
        move |_value: String| {
            state.duplicate_selected();
        }
    };
    let on_delete = {
        let state = Rc::clone(&state);
        move |_value: String| {
            state.delete_selected();
        }
    };
    let on_reset = {
        let state = Rc::clone(&state);
        move |_value: String| {
            state.reset_camera();
        }
    };
    view! {
        <div
            class="flex min-h-0 flex-1 flex-col outline-none"
            tabindex="0"
            role="application"
            label="3D-Viewport"
            test_id="viewport-focus"
            node_ref={viewport_ref}
            on:key-down={on_key}
        >
            <context_menu::Root class="flex h-full min-h-0 flex-col">
                <context_menu::Trigger class="flex h-full min-h-0 flex-col" label="Viewport" test_id="viewport-trigger">
                    <Viewport
                        surface={EDITOR_SURFACE}
                        class="h-full w-full"
                        test_id="viewport"
                        label="3D scene"
                        on:resize={on_resize}
                        on:press={on_press}
                        on:move={on_move}
                        on:release={on_release}
                        on:scroll={on_scroll}
                    />
                </context_menu::Trigger>
                <context_menu::Content
                    class="min-w-52 rounded-xl border border-zinc-200 bg-white p-1 shadow-lg text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                    test_id="viewport-menu"
                >
                    <menu::Item
                        value="duplicate"
                        label="Duplicate selection"
                        test_id="viewport-duplicate"
                        on_select={on_duplicate}
                        class="flex w-full cursor-pointer items-center rounded-lg px-2.5 py-1.5 text-sm outline-none data-[highlighted=true]:bg-indigo-50 data-[highlighted=true]:text-indigo-900 dark:data-[highlighted=true]:bg-indigo-500/15 dark:data-[highlighted=true]:text-indigo-100"
                    >
                        "Duplicate selection"
                    </menu::Item>
                    <menu::Item
                        value="delete"
                        label="Delete selection"
                        test_id="viewport-delete"
                        on_select={on_delete}
                        class="flex w-full cursor-pointer items-center rounded-lg px-2.5 py-1.5 text-sm outline-none data-[highlighted=true]:bg-indigo-50 data-[highlighted=true]:text-indigo-900 dark:data-[highlighted=true]:bg-indigo-500/15 dark:data-[highlighted=true]:text-indigo-100"
                    >
                        "Delete selection"
                    </menu::Item>
                    <menu::Separator class="my-1 h-px bg-zinc-200 dark:bg-zinc-700" />
                    <menu::Item
                        value="reset-camera"
                        label="Reset camera"
                        test_id="viewport-reset-camera"
                        on_select={on_reset}
                        class="flex w-full cursor-pointer items-center rounded-lg px-2.5 py-1.5 text-sm outline-none data-[highlighted=true]:bg-indigo-50 data-[highlighted=true]:text-indigo-900 dark:data-[highlighted=true]:bg-indigo-500/15 dark:data-[highlighted=true]:text-indigo-100"
                    >
                        "Reset camera"
                    </menu::Item>
                </context_menu::Content>
            </context_menu::Root>
        </div>
    }
}
