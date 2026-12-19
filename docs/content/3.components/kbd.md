---
title: "Kbd"
description: "Keyboard key label with a group for key combinations"
name: "kbd"
module: "src/ui/kbd.rs"
group: "Components"
order: 7
categories: ["display"]
stories: ["default"]
---

::component-preview{name="kbd" story="default"}
```rust
// Kbd — reference registry component.
//
// Copied into projects by `cargo rui add kbd`; from then on the code
// belongs to the project. Classes follow the shadcn/ui kbd. `class` is
// reactive and merges over the base style. Differences from shadcn/ui:
// - Icons inside a key carry their own size (`size-3`), because selectors on
//   children do not exist.
// - Inside a tooltip, pass
//   `class="bg-background/20 text-background dark:bg-background/10 dark:text-background"`;
//   the label cannot detect the surrounding tooltip.
// - In the light theme the label is `text-foreground/60` instead of
//   `text-muted-foreground`, which falls below 4.5:1 on `muted`.

use rui::prelude::*;

const KBD_CLASS: Class = tw!("pointer-events-none inline-flex h-5 w-fit min-w-5 select-none items-center justify-center gap-1 rounded-sm bg-muted px-1 font-sans text-xs font-medium text-foreground/60 dark:text-muted-foreground");
const KBD_GROUP_CLASS: Class = tw!("inline-flex items-center gap-1");

/// A label showing one keyboard key or shortcut.
///
/// The component only displays its children; it registers no shortcut.
#[component]
pub fn Kbd(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || KBD_CLASS.merge(user.get())
    };
    view! {
        <span class={merged}>{children}</span>
    }
}

/// A row of keys that belong to one shortcut.
#[component]
pub fn KbdGroup(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || KBD_GROUP_CLASS.merge(user.get())
    };
    view! {
        <span class={merged}>{children}</span>
    }
}

/// A kbd story with single keys and a key combination.
#[story]
pub fn default() -> impl View {
    view! {
        <div class="flex flex-col items-center gap-4">
            <KbdGroup>
                <Kbd>"⌘"</Kbd>
                <Kbd>"⇧"</Kbd>
                <Kbd>"⌥"</Kbd>
                <Kbd>"⌃"</Kbd>
            </KbdGroup>
            <KbdGroup>
                <Kbd>"Ctrl"</Kbd>
                <span class="text-sm">"+"</span>
                <Kbd>"B"</Kbd>
            </KbdGroup>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add kbd"}

## Ownership

Copies the component source to `src/ui/kbd.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot kbd --story default`
