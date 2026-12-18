---
title: "Separator"
description: "Horizontal or vertical hairline separator using the border theme token"
name: "separator"
module: "src/ui/separator.rs"
group: "Components"
order: 5
categories: ["layout"]
stories: ["default"]
---

::component-preview{name="separator" story="default"}
```rust
// Separator — reference registry component.
//
// Copied into projects by `cargo rui add separator`; from then on the code
// belongs to the project. Styled after shadcn/ui as a 1px hairline rule
// using the `border` theme token in horizontal or vertical orientation.
// `class` is reactive and merges over the generated style.

use rui::prelude::*;

variants! {
    SeparatorStyle {
        base: "shrink-0 bg-border",
        orientation: {
            horizontal: "h-px w-full",
            vertical: "h-full w-px",
        },
    }
}

/// A hairline separator dividing content horizontally or vertically.
///
/// `orientation` defaults to `Orientation::Horizontal` and `class` is reactive.
#[component]
pub fn Separator(#[prop(default)] orientation: Orientation, class: Prop<Class>) -> impl View {
    let merged = {
        let user = class;
        move || SeparatorStyle::new(orientation).merge(user.get())
    };
    view! {
        <div class={merged} role="separator" />
    }
}

/// A separator story with horizontal and vertical dividers.
#[story]
pub fn default() -> impl View {
    view! {
        <div class="flex w-72 flex-col gap-3">
            <div class="flex flex-col gap-1">
                <span class="text-sm font-medium leading-none">"rust-ui"</span>
                <span class="text-sm text-muted-foreground">"Native desktop components."</span>
            </div>
            <Separator />
            <div class="flex h-5 items-center gap-3 text-sm">
                <span>"Docs"</span>
                <Separator orientation={Orientation::Vertical} />
                <span>"Registry"</span>
                <Separator orientation={Orientation::Vertical} />
                <span>"Source"</span>
            </div>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add separator"}

## Ownership

Copies the component source to `src/ui/separator.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot separator --story default`
