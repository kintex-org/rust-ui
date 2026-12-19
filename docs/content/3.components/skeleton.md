---
title: "Skeleton"
description: "Pulsing placeholder for loading content"
name: "skeleton"
module: "src/ui/skeleton.rs"
group: "Components"
order: 9
categories: ["feedback"]
stories: ["default"]
---

::component-preview{name="skeleton" story="default"}
```rust
// Skeleton — reference registry component.
//
// Copied into projects by `cargo rui add skeleton`; from then on the code
// belongs to the project. Classes follow the shadcn/ui skeleton. `class` is
// reactive and merges over the base style; it sets the size and shape.
//
// The placeholder is hidden from assistive technology. Announce the loading
// state with text or a spinner next to it. With reduced motion the pulse
// stops and the placeholder stays visible.

use rui::prelude::*;

const SKELETON_CLASS: Class = tw!("animate-pulse rounded-md bg-accent motion-reduce:animate-none");

/// A pulsing placeholder for content that is still loading.
#[component]
pub fn Skeleton(class: Prop<Class>) -> impl View {
    let merged = {
        let user = class;
        move || SKELETON_CLASS.merge(user.get())
    };
    view! {
        <div class={merged} aria-hidden="true" />
    }
}

/// A skeleton story in the shape of a profile row.
#[story]
pub fn default() -> impl View {
    view! {
        <div class="flex items-center gap-4">
            <Skeleton class="size-12 rounded-full" />
            <div class="flex flex-col gap-2">
                <Skeleton class="h-4 w-64" />
                <Skeleton class="h-4 w-48" />
            </div>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add skeleton"}

## Ownership

Copies the component source to `src/ui/skeleton.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot skeleton --story default`
