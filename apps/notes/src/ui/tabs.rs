//! The open notes and the switch between editor and preview.

use std::rc::Rc;

use rui::events::{InputEvent, KeyState};
use rui::icons::X;
use rui::prelude::*;
use rui::view::For;

use super::common::{glyph, secondary_press, when};
use super::items::sidebar::{SidebarTrigger, SidebarTriggerProps};
use super::items::tabs::{Tabs, TabsList, TabsListProps, TabsProps, TabsTrigger, TabsTriggerProps};
use crate::state::document::{Document, SaveState};
use crate::state::{AppState, Mode};

pub(super) fn tabs(state: AppState) -> impl View {
    let documents = state.documents();
    let tab_state = state.clone();
    let list = For::new(
        documents,
        |document: &Rc<Document>| document.id,
        move |document| tab(tab_state.clone(), Rc::clone(document)),
    );
    let mode = state.mode();
    let value = move || {
        String::from(match mode.get() {
            Mode::Editor => "editor",
            Mode::Split => "split",
            Mode::Preview => "preview",
        })
    };
    view! {
        <header class="flex h-10 shrink-0 items-stretch gap-1 border-b border-border pl-1.5 pr-2">
            <div class="flex items-center">
                <SidebarTrigger />
            </div>
            <div class="flex min-w-0 flex-1 items-stretch overflow-x-auto" role="tablist" label="Open notes">
                {list}
            </div>
            <div class="flex items-center">
                <Tabs
                    value={value}
                    on_change={move |next: String| state.set_mode(match next.as_str() {
                        "split" => Mode::Split,
                        "preview" => Mode::Preview,
                        _ => Mode::Editor,
                    })}
                >
                    <TabsList label="View">
                        <TabsTrigger value="editor" label="Editor">"Edit"</TabsTrigger>
                        <TabsTrigger value="split" label="Editor and preview">"Split"</TabsTrigger>
                        <TabsTrigger value="preview" label="Preview">"Read"</TabsTrigger>
                    </TabsList>
                </Tabs>
            </div>
        </header>
    }
}

fn tab(state: AppState, document: Rc<Document>) -> impl View {
    let id = document.id;
    let path = document.path;
    let save = document.state;
    let active = state.active();
    let is_active = memo(move || active.get() == Some(id));
    let name = memo(move || path.with(|path| path.stem().to_string()));
    let dot = move || {
        let base = tw!("size-1.5 shrink-0 rounded-full");
        match save.get() {
            SaveState::Saved => tw!("hidden"),
            SaveState::Unsaved | SaveState::Saving => base.merge(tw!("bg-muted-foreground")),
            SaveState::Failed(_) | SaveState::Conflict | SaveState::Deleted => {
                base.merge(tw!("bg-destructive"))
            }
        }
    };
    let select = state.clone();
    let select_key = state.clone();
    let close_key = state.clone();
    let close = state;
    view! {
        <div
            class={when(
                move || is_active.get(),
                tw!("flex shrink-0 items-center border-b-2 border-primary text-foreground"),
                tw!("flex shrink-0 items-center border-b-2 border-transparent text-muted-foreground hover:text-foreground"),
            )}
        >
            <div
                class="flex h-full max-w-52 cursor-pointer select-none items-center gap-1.5 rounded-sm pl-2.5 pr-1 text-[13px] outline-none focus-visible:ring-2 focus-visible:ring-ring"
                role="tab"
                tabindex="0"
                label={name}
                aria-selected={move || is_active.get().to_string()}
                test_id="tab"
                on:press={move |cx: &mut EventCtx<'_>| {
                    if !secondary_press(cx) {
                        select.activate(id);
                    }
                }}
                on:key-down={move |cx: &mut EventCtx<'_>| {
                    let InputEvent::Key(key) = cx.input() else {
                        return;
                    };
                    if key.state != KeyState::Pressed {
                        return;
                    }
                    match key.key {
                        Key::Named(NamedKey::Enter | NamedKey::Space) => select_key.activate(id),
                        Key::Named(NamedKey::Delete | NamedKey::Backspace) => close_key.close(id),
                        _ => return,
                    }
                    cx.prevent_default();
                }}
            >
                <span class="min-w-0 truncate">{name}</span>
                <span class={dot} aria-hidden="true" />
            </div>
            <button
                class="mr-1 inline-flex size-5 items-center justify-center rounded text-muted-foreground outline-none hover:bg-accent hover:text-accent-foreground focus-visible:ring-2 focus-visible:ring-ring"
                label={move || format!("Close {}", name.get())}
                test_id="tab-close"
                on:press={move |cx: &mut EventCtx<'_>| {
                    if !secondary_press(cx) {
                        close.close(id);
                    }
                }}
            >
                {glyph(X, tw!("size-3"))}
            </button>
        </div>
    }
}
