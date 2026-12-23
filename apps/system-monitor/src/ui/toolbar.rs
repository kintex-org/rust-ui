//! Title, search, view switches, interval, pause and theme.

use std::time::Duration;

use rui::prelude::*;
use rui::primitives::pressable::{Pressable, PressableProps};
use rui::primitives::text_input::{TextInput, TextInputProps};
use rui::tree::{BuildCx, NodeId, TreeHandle};

use super::Ui;
use super::items::input_group::{
    Align, InputGroup, InputGroupAddon, InputGroupAddonProps, InputGroupButton,
    InputGroupButtonProps, InputGroupProps, Size as GroupButtonSize,
};
use super::items::kbd::{Kbd, KbdProps};
use super::items::select::{
    Select, SelectContent, SelectContentProps, SelectItem, SelectItemProps, SelectProps,
    SelectTrigger, SelectTriggerProps, SelectValue, SelectValueProps, Size as SelectSize,
};
use super::items::toggle::{Size as ToggleSize, Toggle, ToggleProps, Variant as ToggleVariant};
use crate::Action;
use crate::state::{INTERVALS, Move};
use rui::events::{InputEvent, KeyState};

/// Square button with an icon and a spoken name.
pub(crate) const ICON_BUTTON: Class = tw!(
    "inline-flex size-8 shrink-0 select-none items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-accent-foreground outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-40"
);

/// Gives the content the tree handle, for the few things only the tree knows.
pub(crate) struct WithTree<F>(pub F);

impl<F: FnOnce(TreeHandle) -> V + 'static, V: View> View for WithTree<F> {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let handle = cx.handle();
        (self.0)(handle).mount(cx)
    }
}

pub(crate) fn toolbar(ui: Ui) -> impl View {
    let state = ui.state.clone();
    let tree = state.tree;
    let details_open = state.details_open;
    let tree_state = state.clone();
    let details_state = state.clone();
    let shortcuts_open = state.shortcuts_open;
    let tree_hint = format!("Show as a tree ({})", Action::Tree.shortcut().label());
    let details_hint = move || {
        let verb = if details_open.get() { "Hide" } else { "Show" };
        format!("{verb} details ({})", Action::Details.shortcut().label())
    };
    let shortcuts_hint = format!("Keyboard shortcuts ({})", Action::Help.shortcut().label());
    view! {
        <div class="flex h-12 shrink-0 items-center gap-2 border-b border-border bg-chrome px-3">
            <span class="shrink-0 pr-2 pl-1 text-sm font-semibold" role="heading">
                "System Monitor"
            </span>
            {search(ui.clone())}
            <Toggle
                variant={ToggleVariant::Outline}
                size={ToggleSize::Sm}
                pressed={tree}
                on_change={move |_: bool| tree_state.toggle_tree()}
                label={tree_hint}
                class="gap-1.5 px-2.5"
            >
                <svg src={rui::icons::LIST_TREE.svg()} class="size-4 shrink-0" />
                "Tree"
            </Toggle>
            <div class="flex-1"></div>
            {interval(ui.clone())}
            {pause(ui.clone())}
            <Pressable
                class={ICON_BUTTON}
                label={details_hint}
                test_id="toggle-details"
                on:press={move || details_state.toggle_details()}
            >
                <svg src={rui::icons::PANEL_RIGHT.svg()} class="size-4" />
            </Pressable>
            {WithTree(theme_button)}
            <Pressable
                class={ICON_BUTTON}
                label={shortcuts_hint}
                test_id="show-shortcuts"
                on:press={move || shortcuts_open.set(true)}
            >
                <svg src={rui::icons::KEYBOARD.svg()} class="size-4" />
            </Pressable>
        </div>
    }
}

fn search(ui: Ui) -> impl View {
    let state = ui.state.clone();
    let query = state.query;
    let node = ui.search.clone();
    let field = TextInput(
        TextInputProps::builder()
            .value(query)
            .placeholder("Search name, PID or user")
            .label("Search processes")
            .test_id("search")
            .node_ref(node)
            .class(tw!(
                "flex h-8 min-w-0 flex-1 overflow-hidden bg-transparent px-2 py-1 text-sm text-foreground outline-none"
            ))
            .on_change(move |text: String| query.set(text))
            .build(),
    );
    let keys = ui.clone();
    let on_key = move |cx: &mut EventCtx<'_>| {
        let InputEvent::Key(key) = cx.input() else {
            return;
        };
        if key.state != KeyState::Pressed {
            return;
        }
        match key.key {
            Key::Named(NamedKey::Escape) => {
                if query.with_untracked(String::is_empty) {
                    keys.focus_table(cx);
                } else {
                    query.set(String::new());
                }
            }
            Key::Named(NamedKey::ArrowDown | NamedKey::Enter) => {
                if keys.state.selected_index().is_none() {
                    keys.step(Move::First);
                }
                keys.focus_table(cx);
            }
            _ => return,
        }
        cx.prevent_default();
        cx.stop_propagation();
    };
    let clear = move || -> Option<rui::AnyView> {
        (!query.with(String::is_empty)).then(|| {
            rui::AnyView::new(view! {
                <InputGroupButton
                    size={GroupButtonSize::IconXs}
                    label="Clear search"
                    on_press={move || query.set(String::new())}
                >
                    <svg src={rui::icons::X.svg()} class="size-3.5 shrink-0" />
                </InputGroupButton>
            })
        })
    };
    let hint = Action::Search.shortcut();
    view! {
        <div class="flex w-72 shrink" on:key-down={on_key}>
            <InputGroup class="h-8">
                {field}
                <InputGroupAddon>
                    <svg src={rui::icons::SEARCH.svg()} class="size-4 shrink-0" />
                </InputGroupAddon>
                <InputGroupAddon align={Align::InlineEnd}>
                    {clear}
                    <Kbd shortcut={Some(hint)} />
                </InputGroupAddon>
            </InputGroup>
        </div>
    }
}

fn interval(ui: Ui) -> impl View {
    let state = ui.state;
    let interval = state.interval;
    let value = move || interval.get().as_secs().to_string();
    view! {
        <Select
            value={rui::reactive::Prop::closure(value)}
            on_change={move |next: String| {
                if let Ok(seconds) = next.parse() {
                    state.set_interval(Duration::from_secs(seconds));
                }
            }}
        >
            <SelectTrigger label="Sampling interval" size={SelectSize::Sm} class="w-32">
                <SelectValue />
            </SelectTrigger>
            <SelectContent>
                {INTERVALS
                    .iter()
                    .map(|seconds| view! {
                        <SelectItem value={seconds.to_string()} label={format!("Every {seconds} s")} />
                    })
                    .collect::<Vec<_>>()}
            </SelectContent>
        </Select>
    }
}

fn pause(ui: Ui) -> impl View {
    let state = ui.state;
    let paused = state.paused;
    let label = move || {
        let verb = if paused.get() { "Resume" } else { "Pause" };
        format!("{verb} sampling ({})", Action::Pause.shortcut().label())
    };
    let icon = move || {
        if paused.get() {
            rui::icons::PLAY.svg()
        } else {
            rui::icons::PAUSE.svg()
        }
        .to_string()
    };
    view! {
        <Pressable
            class={ICON_BUTTON}
            label={label}
            test_id="pause"
            on:press={move || state.toggle_pause()}
        >
            <svg src={icon} class="size-4" />
        </Pressable>
    }
}

fn theme_button(tree: TreeHandle) -> impl View {
    let scheme = tree.color_scheme();
    let dark = move || scheme.get() == ColorScheme::Dark;
    let label = move || {
        let to = if dark() { "light" } else { "dark" };
        format!("Switch to the {to} theme")
    };
    let icon = move || {
        if dark() {
            rui::icons::SUN.svg()
        } else {
            rui::icons::MOON.svg()
        }
        .to_string()
    };
    view! {
        <Pressable
            class={ICON_BUTTON}
            label={label}
            test_id="toggle-theme"
            on:press={move || {
                let next = if scheme.get_untracked() == ColorScheme::Dark {
                    ColorScheme::Light
                } else {
                    ColorScheme::Dark
                };
                tree.set_color_scheme(Some(next));
            }}
        >
            <svg src={icon} class="size-4" />
        </Pressable>
    }
}
