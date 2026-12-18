---
title: "Label"
description: "Accessible form label with consistent shadcn typography"
name: "label"
module: "src/ui/label.rs"
group: "Components"
order: 4
categories: ["form"]
stories: ["default"]
---

::component-preview{name="label" story="default"}
```rust
// Label — reference registry component.
//
// Copied into projects by `cargo rui add label`; from then on the code
// belongs to the project. Classes follow the shadcn/ui label for form field headings and
// control captions. `class` is reactive and merges over the base style.

use rui::prelude::*;

const LABEL_CLASS: Class = tw!("flex select-none items-center gap-2 text-sm font-medium leading-none data-[disabled=true]:pointer-events-none data-[disabled=true]:opacity-50");

/// A form label with consistent typography and disabled styling.
#[component]
pub fn Label(
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || LABEL_CLASS.merge(user.get())
    };
    view! {
        <span class={merged} data-disabled={move || disabled.get()}>{children}</span>
    }
}

/// A label story.
#[story]
pub fn default() -> impl View {
    view! {
        <div class="flex flex-col gap-1.5">
            <Label>"Email address"</Label>
            <span class="text-xs text-muted-foreground">"Used for account notifications."</span>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add label"}

## Ownership

Copies the component source to `src/ui/label.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot label --story default`
