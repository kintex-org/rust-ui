---
title: "Badge"
description: "Compact status badge with default, secondary, destructive, outline, ghost, and link variants"
name: "badge"
module: "src/ui/badge.rs"
group: "Components"
order: 2
categories: ["feedback","display"]
stories: ["default"]
---

::component-preview{name="badge" story="default"}
```rust
// Badge — reference registry component.
//
// Copied into projects by `cargo rui add badge`; from then on the code
// belongs to the project. The variants follow the shadcn/ui badge:
// `default`, `secondary`, `destructive`, `outline`, `ghost`, and `link`. `class` is reactive and merges over the generated style.

use rui::prelude::*;

variants! {
    BadgeStyle {
        base: "inline-flex w-fit shrink-0 items-center justify-center gap-1 overflow-hidden whitespace-nowrap rounded-full border border-transparent px-2 py-0.5 text-xs font-medium transition-[color,box-shadow] motion-reduce:transition-none",
        variant: {
            default: "bg-primary text-primary-foreground",
            secondary: "bg-secondary text-secondary-foreground",
            destructive: "bg-destructive text-white dark:bg-destructive/60",
            outline: "border-border text-foreground",
            ghost: "bg-transparent",
            link: "text-primary",
        },
    }
}

/// A compact status badge with shadcn/ui variants.
///
/// `variant` defaults to `Variant::Default` and `class` is reactive and merges
/// over the generated style.
#[component]
pub fn Badge(
    #[prop(default)] variant: Variant,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || BadgeStyle::new(variant).merge(user.get())
    };
    view! {
        <span class={merged}>{children}</span>
    }
}

/// A badge story showing the variants.
#[story]
pub fn default() -> impl View {
    view! {
        <div class="flex flex-wrap items-center gap-2">
            <Badge>"Badge"</Badge>
            <Badge variant={Variant::Secondary}>"Secondary"</Badge>
            <Badge variant={Variant::Destructive}>"Destructive"</Badge>
            <Badge variant={Variant::Outline}>"Outline"</Badge>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add badge"}

## Ownership

Copies the component source to `src/ui/badge.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot badge --story default`
