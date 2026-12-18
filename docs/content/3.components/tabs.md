---
title: "Tabs"
description: "Tabs with list, triggers, and content panels"
name: "tabs"
module: "src/ui/tabs.rs"
group: "Components"
order: 6
categories: ["navigation"]
stories: ["default"]
---

::component-preview{name="tabs" story="default"}
```rust
// Tabs — reference registry component.
//
// Copied into projects by `cargo rui add tabs`; from then on the code
// belongs to the project. Built on the `Tabs` primitive (`Root`, `List`,
// `Tab`, `Panel`), so arrow-key navigation, roving focus, and tab/panel
// accessibility come from the primitive. Classes follow the shadcn/ui tabs: the list
// hugs its triggers instead of stretching empty background across the row,
// the active tab is styled through `data-[state=active]:`, and transitions
// turn off under `motion-reduce:`. `class` is reactive on every part.

use rui::prelude::*;
use rui::primitives::tabs::{List, ListProps, Panel, PanelProps, Root, RootProps, Tab, TabProps};

const TABS_CLASS: Class = tw!("flex flex-col gap-2");
const LIST_CLASS: Class = tw!("inline-flex h-9 w-fit items-center justify-center self-start rounded-lg bg-muted p-[3px] text-muted-foreground");
const TRIGGER_CLASS: Class = tw!("relative inline-flex h-full flex-1 select-none items-center justify-center gap-1.5 whitespace-nowrap rounded-md border border-transparent px-2 py-1 text-sm font-medium text-foreground/60 transition-all hover:text-foreground outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 data-[state=active]:bg-background data-[state=active]:text-foreground data-[state=active]:shadow-sm dark:text-muted-foreground dark:hover:text-foreground dark:data-[state=active]:border-input dark:data-[state=active]:bg-input/30 dark:data-[state=active]:text-foreground motion-reduce:transition-none");
const CONTENT_CLASS: Class = tw!("flex-1 outline-none");

/// The root of a tabs widget with controlled or uncontrolled state.
///
/// A reactive `value` controls the selected tab; a plain string (or
/// `default_value`) sets the initial selection of an uncontrolled widget.
/// `on_change` fires with the next tab value, and `class` is reactive.
#[component]
pub fn Tabs(
    #[prop(default)] default_value: String,
    #[prop(default)] value: Prop<String>,
    class: Prop<Class>,
    on_change: rui::Callback<String>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || TABS_CLASS.merge(user.get())
    };
    let mut builder = RootProps::builder()
        .default_value(default_value)
        .class(merged)
        .on_change(move |next: String| on_change.call(next))
        .children(children);
    if let Prop::Value(initial) = &value {
        if !initial.is_empty() {
            builder = builder.default_value(initial.clone());
        }
    } else {
        builder = builder.value(value.clone());
    }
    Root(builder.build())
}

/// The tab list with role `tablist` and an optional accessible label.
#[component]
pub fn TabsList(
    #[prop(default)] label: String,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || LIST_CLASS.merge(user.get())
    };
    let mut builder = ListProps::builder().class(merged).children(children);
    if !label.is_empty() {
        builder = builder.label(label);
    }
    List(builder.build())
}

/// One tab trigger with role `tab`.
///
/// `value` links the trigger to its content panel; `label` optionally names
/// it for typeahead and assistive technology, otherwise its text content is
/// used. `class` is reactive and `disabled` disables the trigger.
#[component]
pub fn TabsTrigger(
    #[prop(default)] value: String,
    #[prop(default)] label: String,
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || TRIGGER_CLASS.merge(user.get())
    };
    let mut builder = TabProps::builder()
        .value(value)
        .disabled(disabled)
        .class(merged)
        .children(children);
    if !label.is_empty() {
        builder = builder.label(label);
    }
    Tab(builder.build())
}

/// The content panel for one tab with role `tabpanel`.
///
/// The panel mounts statically and is hidden while its tab is inactive.
/// `class` is reactive.
#[component]
pub fn TabsContent(
    #[prop(default)] value: String,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || CONTENT_CLASS.merge(user.get())
    };
    let props = PanelProps::builder()
        .value(value)
        .class(merged)
        .children(children)
        .build();
    Panel(props)
}

/// A two-tab story.
#[story]
pub fn default() -> impl View {
    view! {
        <Tabs default_value="account" class="w-96">
            <TabsList label="Account settings">
                <TabsTrigger value="account">"Account"</TabsTrigger>
                <TabsTrigger value="password">"Password"</TabsTrigger>
            </TabsList>
            <TabsContent value="account">
                <div class="flex flex-col gap-1.5 rounded-xl border border-border bg-card p-5 text-card-foreground shadow-sm">
                    <span class="text-base font-semibold">"Account"</span>
                    <span class="text-sm text-muted-foreground">"Make changes to your account here. Save when you are done."</span>
                </div>
            </TabsContent>
            <TabsContent value="password">
                <div class="flex flex-col gap-1.5 rounded-xl border border-border bg-card p-5 text-card-foreground shadow-sm">
                    <span class="text-base font-semibold">"Password"</span>
                    <span class="text-sm text-muted-foreground">"Change your password here. Saving signs out other sessions."</span>
                </div>
            </TabsContent>
        </Tabs>
    }
}
```
::

## Installation

:cli-command{command="add tabs"}

## Ownership

Copies the component source to `src/ui/tabs.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot tabs --story default`
