//! The settings dialog (switches, select, tabs) and the rename dialog.

use rui::prelude::*;
use rui::primitives::text_input::{TextInput, TextInputProps};
use rui::primitives::{dialog, select, switch, tabs};

use crate::icons::{self, icon};
use crate::state::{AppState, TEMPOS, Tempo};
use crate::theme;

/// Layout class of the dialog layer: a full-screen flex container that
/// centers the panel. Transforms only affect painting, not layout bounds, so
/// centering runs through flex instead of translate classes.
const DIALOG_LAYER: Class =
    tw!("pointer-events-none fixed inset-0 flex items-center justify-center p-4");
/// Layout class of the visible settings panel inside the layer.
const SETTINGS_PANEL: Class =
    tw!("pointer-events-auto w-[480px] max-w-full rounded-2xl border p-6 shadow-xl");
/// Layout class of the visible rename panel inside the layer.
const RENAME_PANEL: Class =
    tw!("pointer-events-auto w-[400px] max-w-full rounded-2xl border p-6 shadow-xl");
/// Layout class of the tab list.
const TAB_LIST: Class = tw!("inline-flex h-9 items-center rounded-lg p-1");
/// Layout class of one tab trigger.
const TAB: Class = tw!(
    "inline-flex h-7 items-center justify-center rounded-md px-3 text-sm font-medium transition-colors data-[state=active]:shadow-sm"
);
/// Layout class of a settings row.
const ROW: Class = tw!("flex items-center justify-between gap-4");
/// Layout class of the switch track.
const SWITCH_TRACK_LAYOUT: Class = tw!(
    "inline-flex h-5 w-9 shrink-0 cursor-pointer items-center rounded-full p-0.5 transition-colors"
);
/// Layout class of the switch thumb.
const SWITCH_THUMB_LAYOUT: Class = tw!(
    "block h-4 w-4 rounded-full shadow-sm transition-transform data-[state=checked]:translate-x-4"
);
/// Layout class of the select trigger.
const SELECT_TRIGGER: Class =
    tw!("flex h-9 w-40 items-center justify-between rounded-lg border px-3 text-sm");
/// Layout class of the select list.
const SELECT_LIST: Class = tw!("w-40 rounded-xl border p-1 shadow-lg");
/// Layout class of one select entry.
const SELECT_ITEM: Class = tw!("flex h-8 cursor-pointer items-center rounded-lg px-2 text-sm");
/// Layout class of the dialog buttons.
const BUTTON: Class = tw!(
    "flex h-9 items-center justify-center rounded-lg border border-transparent px-4 text-sm font-medium transition-colors"
);

/// One settings row: label and hint on the left, the control on the right.
#[component]
fn SettingsRow(
    /// The application state, used for the theme classes.
    state: AppState,
    /// The row label.
    label: String,
    /// The hint text under the label.
    hint: String,
    /// The control on the right.
    children: rui::Children,
) -> impl View {
    let dark = state.dark;
    view! {
        <div class={ROW}>
            <div class="flex flex-col gap-0.5">
                <span class="text-sm font-medium">{label}</span>
                <span class={theme::MUTED.merged(dark, tw!("text-xs"))}>{hint}</span>
            </div>
            {children}
        </div>
    }
}

/// A labeled switch bound to a bool prop of the state.
#[component]
fn SettingsSwitch(
    /// The application state.
    state: AppState,
    /// The accessible label of the switch.
    label: String,
    /// The test id of the switch.
    test_id: String,
    /// The checked prop.
    checked: Prop<bool>,
    /// Fired with the next state.
    on_change: rui::Callback<bool>,
) -> impl View {
    let dark = state.dark;
    view! {
        <switch::Root
            label={label}
            test_id={test_id}
            checked={checked}
            on:change={move |next: bool| on_change.call(next)}
            class={theme::SWITCH_TRACK.merged(dark, SWITCH_TRACK_LAYOUT)}
        >
            <switch::Thumb class={theme::SWITCH_THUMB.merged(dark, SWITCH_THUMB_LAYOUT)} />
        </switch::Root>
    }
}

/// The body of the settings dialog: tabs with switches and the tempo select.
fn settings_body(state: AppState, tab: Signal<String>) -> impl View {
    let dark = state.dark;
    let on_tab = move |next: String| tab.set(next);
    let tempo_value = {
        let state = state.clone();
        move || state.tempo.get().value().to_string()
    };
    let on_tempo = {
        let state = state.clone();
        move |value: String| state.tempo.set(Tempo::from_value(&value))
    };
    let on_dark = {
        let state = state.clone();
        move |next: bool| state.dark.set(next)
    };
    let on_auto_scroll = {
        let state = state.clone();
        move |next: bool| state.auto_scroll.set(next)
    };
    let on_toasts = {
        let state = state.clone();
        move |next: bool| state.toasts_enabled.set(next)
    };
    let panel = move || SETTINGS_PANEL.clone().merge(theme::SURFACE.get(dark.get()));
    view! {
        <div class={panel}>
            <div class="flex flex-col gap-4">
                <dialog::Title class="text-lg font-semibold">"Settings"</dialog::Title>
                <tabs::Root
                    value={tab}
                    on:change={on_tab}
                    class="flex flex-col gap-3"
                >
                    <tabs::List
                        label="Settings sections"
                        class={theme::TAB_LIST_BG.merged(dark, TAB_LIST)}
                    >
                        <tabs::Tab
                            value="general"
                            test_id="settings-tab-general"
                            class={theme::TAB_ACTIVE.merged(dark, TAB)}
                        >
                            "General"
                        </tabs::Tab>
                        <tabs::Tab
                            value="agent"
                            test_id="settings-tab-agent"
                            class={theme::TAB_ACTIVE.merged(dark, TAB)}
                        >
                            "Agent"
                        </tabs::Tab>
                        <tabs::Tab
                            value="about"
                            test_id="settings-tab-about"
                            class={theme::TAB_ACTIVE.merged(dark, TAB)}
                        >
                            "About"
                        </tabs::Tab>
                    </tabs::List>
                    <tabs::Panel value="general" test_id="settings-panel-general" class="flex flex-col gap-3">
                        <SettingsRow
                            state={state.clone()}
                            label="Dark theme"
                            hint="Switches the app between light and dark."
                        >
                            <SettingsSwitch
                                state={state.clone()}
                                label="Dark theme"
                                test_id="theme-switch"
                                checked={state.dark}
                                on_change={on_dark}
                            />
                        </SettingsRow>
                        <SettingsRow
                            state={state.clone()}
                            label="Scroll to the end automatically"
                            hint="New messages scroll the chat down."
                        >
                            <SettingsSwitch
                                state={state.clone()}
                                label="Scroll to the end automatically"
                                test_id="auto-scroll-switch"
                                checked={state.auto_scroll}
                                on_change={on_auto_scroll}
                            />
                        </SettingsRow>
                        <SettingsRow
                            state={state.clone()}
                            label="Show toasts"
                            hint="Actions show a notification."
                        >
                            <SettingsSwitch
                                state={state.clone()}
                                label="Show toasts"
                                test_id="toasts-switch"
                                checked={state.toasts_enabled}
                                on_change={on_toasts}
                            />
                        </SettingsRow>
                    </tabs::Panel>
                    <tabs::Panel value="agent" test_id="settings-panel-agent" class="flex flex-col gap-3">
                        <SettingsRow
                            state={state.clone()}
                            label="Reply speed"
                            hint="How fast the simulated agent writes."
                        >
                            <select::Root
                                value={tempo_value}
                                on_value_change={on_tempo}
                                placeholder="Tempo"
                            >
                                <select::Trigger
                                    test_id="tempo-trigger"
                                    label="Reply speed"
                                    class={theme::INPUT.merged(dark, SELECT_TRIGGER)}
                                >
                                    <select::Value placeholder="Tempo" />
                                    {icon(icons::CHEVRON_DOWN, tw!("h-4 w-4 text-zinc-400"))}
                                </select::Trigger>
                                <select::Content
                                    test_id="tempo-list"
                                    class={theme::SURFACE.merged(dark, SELECT_LIST)}
                                >
                                    <For each={TEMPOS.to_vec()} key={|tempo: &Tempo| tempo.value()}>
                                        <select::Item
                                            value={item.value()}
                                            label={item.label()}
                                            test_id={format!("tempo-item-{}", item.value())}
                                            class={theme::MENU_ITEM.merged(dark, SELECT_ITEM)}
                                        />
                                    </For>
                                </select::Content>
                            </select::Root>
                        </SettingsRow>
                    </tabs::Panel>
                    <tabs::Panel value="about" test_id="settings-panel-about" class="flex flex-col gap-2">
                        <p class="text-sm">"Agent-Desktop – reference app for rust-ui."</p>
                        <p class={theme::MUTED.merged(dark, tw!("text-xs"))}>
                            "All replies are simulated: no network, no LLM, just the tree clock."
                        </p>
                    </tabs::Panel>
                </tabs::Root>
                <div class="flex justify-end">
                    <dialog::Close
                        label="Close"
                        test_id="settings-close"
                        class={theme::PRIMARY_BUTTON.merged(dark, BUTTON)}
                    >
                        "Close"
                    </dialog::Close>
                </div>
            </div>
        </div>
    }
}

/// The settings dialog with switches, a select, and tabs.
#[component]
pub fn SettingsDialog(state: AppState) -> impl View {
    let tab = signal(String::from("general"));
    let on_open_change = {
        let state = state.clone();
        move |open: bool| {
            if !open {
                state.settings_open.set(false);
            }
        }
    };
    let body_state = state.clone();
    view! {
        <dialog::Root open={state.settings_open} on_open_change={on_open_change}>
            <dialog::Overlay
                class={theme::BACKDROP.merge(tw!("fixed inset-0"))}
                test_id="settings-overlay"
            />
            <dialog::Content
                class={DIALOG_LAYER}
                test_id="settings-content"
                content={move || settings_body(body_state.clone(), tab)}
            />
        </dialog::Root>
    }
}

/// The body of the rename dialog: title input and the action buttons.
fn rename_body(state: AppState) -> impl View {
    let dark = state.dark;
    let draft = {
        let state = state.clone();
        move || {
            state
                .rename
                .get()
                .map(|rename| rename.draft)
                .unwrap_or_default()
        }
    };
    let on_change = {
        let state = state.clone();
        move |text: String| {
            state.rename.update(|rename| {
                if let Some(rename) = rename.as_mut() {
                    rename.draft = text.clone();
                }
            });
        }
    };
    let on_submit = {
        let state = state.clone();
        move || state.confirm_rename()
    };
    let on_click = {
        let state = state.clone();
        move |_cx: &mut EventCtx<'_>| state.confirm_rename()
    };
    let panel = move || RENAME_PANEL.clone().merge(theme::SURFACE.get(dark.get()));
    view! {
        <div class={panel}>
            <div class="flex flex-col gap-4">
                <dialog::Title class="text-lg font-semibold">"Rename thread"</dialog::Title>
                <TextInput
                    test_id="rename-input"
                    label="Title"
                    value={draft}
                    on:change={on_change}
                    on:submit={on_submit}
                    class={theme::INPUT.merged(dark, tw!("w-full rounded-lg border px-3 py-2 text-sm"))}
                />
                <div class="flex justify-end gap-2 pt-2">
                    <dialog::Close
                        label="Cancel"
                        test_id="rename-cancel"
                        class={theme::QUIET_BUTTON.merged(dark, BUTTON)}
                    >
                        "Cancel"
                    </dialog::Close>
                    <button
                        role="button"
                        label="Rename"
                        test_id="rename-confirm"
                        class={theme::PRIMARY_BUTTON.merged(dark, BUTTON)}
                        on:click={on_click}
                    >
                        "Rename"
                    </button>
                </div>
            </div>
        </div>
    }
}

/// The rename dialog for a thread, opened from the thread context menu or
/// the command palette.
#[component]
pub fn RenameDialog(state: AppState) -> impl View {
    let open = {
        let state = state.clone();
        move || state.rename.get().is_some()
    };
    let on_open_change = {
        let state = state.clone();
        move |open: bool| {
            if !open {
                state.rename.set(None);
            }
        }
    };
    let body_state = state.clone();
    view! {
        <dialog::Root open={open} on_open_change={on_open_change}>
            <dialog::Overlay
                class={theme::BACKDROP.merge(tw!("fixed inset-0"))}
                test_id="rename-overlay"
            />
            <dialog::Content
                class={DIALOG_LAYER}
                test_id="rename-content"
                content={move || rename_body(body_state.clone())}
            />
        </dialog::Root>
    }
}
