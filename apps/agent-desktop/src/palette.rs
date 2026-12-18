//! The command palette: a modal dialog with a filtering combobox.

use rui::prelude::*;
use rui::primitives::{combobox, dialog};

use crate::state::{AppState, COMMANDS, Command};
use crate::theme;

/// Layout class of the palette dialog layer: a full-screen flex container
/// that centers the panel. Transforms only affect painting, not layout
/// bounds, so centering runs through flex instead of translate classes.
const PALETTE_LAYER: Class =
    tw!("pointer-events-none fixed inset-0 flex items-start justify-center p-4 pt-[15%]");
/// Layout class of the visible palette panel inside the layer.
const PALETTE_PANEL: Class =
    tw!("pointer-events-auto w-[560px] max-w-full rounded-2xl border p-4 shadow-xl");
/// Layout class of the combobox input. The input holds a text node instead
/// of an editor, so it keeps a minimum height and centers its text itself.
const PALETTE_INPUT: Class =
    tw!("flex min-h-10 w-full items-center rounded-lg border px-3 text-sm");
/// Layout class of the combobox list. The popup does not inherit the width of
/// the input, so it matches the inner width of the panel explicitly.
const PALETTE_LIST: Class =
    tw!("mt-2 max-h-72 w-[528px] overflow-y-auto rounded-xl border p-1 shadow-lg");
/// Layout class of one command entry.
const PALETTE_ITEM: Class =
    tw!("flex cursor-pointer items-center justify-between gap-2 rounded-lg px-3 py-2 text-sm");

/// The body of the palette dialog: title, combobox input, and command list.
///
/// The combobox filters the entries by label while typing; Enter runs the
/// active command, which closes the palette.
fn palette_body(state: AppState) -> impl View {
    let dark = state.dark;
    let on_query = {
        let state = state.clone();
        move |text: String| state.palette_query.set(text)
    };
    let on_select = {
        let state = state.clone();
        move |id: String| {
            state.execute_command(&id);
            state.palette_open.set(false);
        }
    };
    let query = state.palette_query;
    let panel = move || PALETTE_PANEL.clone().merge(theme::SURFACE.get(dark.get()));
    // The combobox input never paints its `placeholder` attribute, so the hint
    // is a child that disappears as soon as the query has text.
    let hint = move || {
        if query.get().is_empty() {
            theme::MUTED.get(dark.get())
        } else {
            tw!("hidden")
        }
    };
    let typed = move || query.get();
    view! {
        <div class={panel}>
            <div class="flex flex-col gap-2">
                <dialog::Title class="px-1 text-sm font-semibold">
                    "Command palette"
                </dialog::Title>
                <combobox::Root
                    value={query}
                    on_value_change={on_query}
                    on_select={on_select}
                >
                    <combobox::Input
                        test_id="palette-input"
                        label="Search commands"
                        placeholder="Enter a command …"
                        class={theme::INPUT.merged(dark, PALETTE_INPUT)}
                    >
                        <span class={hint}>"Enter a command …"</span>
                        <span>{typed}</span>
                    </combobox::Input>
                    <combobox::Content
                        test_id="palette-list"
                        class={theme::SURFACE.merged(dark, PALETTE_LIST)}
                    >
                        <For each={COMMANDS.to_vec()} key={|command: &Command| command.id}>
                            <combobox::Item
                                value={item.id}
                                label={item.title}
                                test_id={format!("palette-item-{}", item.id)}
                                class={theme::MENU_ITEM.merged(dark, PALETTE_ITEM)}
                            >
                                <span>{item.title}</span>
                                <span class={theme::MUTED.merged(dark, tw!("text-xs"))}>
                                    {item.hint}
                                </span>
                            </combobox::Item>
                        </For>
                    </combobox::Content>
                </combobox::Root>
            </div>
        </div>
    }
}

/// The command palette dialog, opened with Ctrl+K (Cmd+K on macOS) or the
/// sidebar button.
///
/// The dialog is modal: Escape and a press on the backdrop close it, and the
/// focus stays trapped inside while it is open.
#[component]
pub fn CommandPalette(state: AppState) -> impl View {
    let on_open_change = {
        let state = state.clone();
        move |open: bool| {
            if !open {
                state.palette_open.set(false);
            }
        }
    };
    let body_state = state.clone();
    view! {
        <dialog::Root open={state.palette_open} on_open_change={on_open_change}>
            <dialog::Overlay
                class={theme::BACKDROP.merge(tw!("fixed inset-0"))}
                test_id="palette-overlay"
            />
            <dialog::Content
                class={PALETTE_LAYER}
                test_id="palette-content"
                content={move || palette_body(body_state.clone())}
            />
        </dialog::Root>
    }
}
