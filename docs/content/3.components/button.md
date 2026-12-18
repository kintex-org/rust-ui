---
title: "Button"
description: "Clickable button with shadcn variants (default, secondary, destructive, outline, ghost, link), sizes, and a reactive disabled state"
name: "button"
module: "src/ui/button.rs"
group: "Components"
order: 1
categories: ["form","action"]
stories: ["default","variants"]
---

::component-preview{name="button" story="variants"}
```rust
// Button — reference registry component.
//
// Copied into projects by `cargo rui add button`; from then on the code
// belongs to the project. Built on the `Pressable` primitive, so pointer,
// keyboard (Enter and Space), focus, and disabled handling follow the same
// accessible path as every other pressable element. Variants and sizes follow
// the shadcn/ui button; `md` is its `default` size. `class` is reactive and
// merges over the generated style.

use rui::prelude::*;
use rui::primitives::pressable::{Pressable, PressableProps};

variants! {
    ButtonStyle {
        base: "inline-flex shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none",
        variant: {
            default: "bg-primary text-primary-foreground hover:bg-primary/90",
            destructive: "bg-destructive text-white hover:bg-destructive/90 focus-visible:ring-destructive/20 dark:bg-destructive/60 dark:focus-visible:ring-destructive/40",
            outline: "border border-border bg-background text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground dark:border-input dark:bg-input/30 dark:hover:bg-input/50",
            secondary: "bg-secondary text-secondary-foreground hover:bg-secondary/80",
            ghost: "hover:bg-accent hover:text-accent-foreground dark:hover:bg-accent/50",
            link: "text-primary hover:underline",
        },
        size: {
            md: "h-9 px-4 py-2",
            xs: "h-6 gap-1 px-2 text-xs",
            sm: "h-8 gap-1.5 px-3",
            lg: "h-10 px-6",
            icon: "size-9",
            icon_xs: "size-6",
            icon_sm: "size-8",
            icon_lg: "size-10",
        },
    }
}

/// A clickable button with `variant`, `size`, and `disabled` axes.
///
/// `variant`, `size`, and `disabled` are props with defaults (`Variant::Default`
/// and `Size::Md`), `class` is a reactive prop merged over the generated style,
/// and `on_press` fires on pointer clicks and keyboard activation.
#[component]
pub fn Button(
    #[prop(default)] variant: Variant,
    #[prop(default)] size: Size,
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
    on_press: rui::Callback,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || ButtonStyle::new(variant, size).merge(user.get())
    };
    view! {
        <Pressable class={merged} disabled={disabled} on:press={on_press}>
            {children}
        </Pressable>
    }
}

/// A default button story.
#[story]
pub fn default() -> impl View {
    view! { <Button>"Button"</Button> }
}

/// A story showing every button variant and size.
#[story]
pub fn variants() -> impl View {
    view! {
        <div class="flex flex-col gap-3">
            <div class="flex flex-wrap items-center gap-2">
                <Button>"Default"</Button>
                <Button variant={Variant::Secondary}>"Secondary"</Button>
                <Button variant={Variant::Destructive}>"Destructive"</Button>
                <Button variant={Variant::Outline}>"Outline"</Button>
                <Button variant={Variant::Ghost}>"Ghost"</Button>
                <Button variant={Variant::Link}>"Link"</Button>
            </div>
            <div class="flex flex-wrap items-center gap-2">
                <Button size={Size::Xs} variant={Variant::Outline}>"Tiny"</Button>
                <Button size={Size::Sm} variant={Variant::Outline}>"Small"</Button>
                <Button size={Size::Md} variant={Variant::Outline}>"Default"</Button>
                <Button size={Size::Lg} variant={Variant::Outline}>"Large"</Button>
                <Button size={Size::Icon} variant={Variant::Outline}>"+"</Button>
            </div>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add button"}

## Ownership

Copies the component source to `src/ui/button.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot button --story default`
- `variants` — `cargo rui screenshot button --story variants`
