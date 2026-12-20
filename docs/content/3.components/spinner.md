---
title: "Spinner"
description: "Rotating loading indicator with an accessible status label"
name: "spinner"
module: "src/ui/spinner.rs"
group: "Components"
order: 8
categories: ["feedback"]
stories: ["default"]
---

::component-preview{name="spinner" story="default"}
```rust
// Spinner — reference registry component.
//
// Copied into projects by `cargo rui add spinner`; from then on the code
// belongs to the project. Classes and the loader icon follow the shadcn/ui
// spinner. `class` is reactive and merges over the base style, so
// `class="size-6 text-primary"` changes size and color.
//
// With reduced motion the rotation stops. The open ring stays visible, and
// the `status` role with its label still announces the loading state.

use rui::prelude::*;

const SPINNER_CLASS: Class = tw!("size-4 shrink-0 animate-spin motion-reduce:animate-none");

/// Open ring of the loading state.
const LOADER_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M21 12a9 9 0 1 1-6.219-8.56\"/></svg>";

/// A rotating loading indicator with role `status`.
///
/// `label` is the name announced by assistive technology and defaults to
/// `"Loading"`.
#[component]
pub fn Spinner(
    #[prop(default = String::from("Loading"))] label: Prop<String>,
    class: Prop<Class>,
) -> impl View {
    let merged = {
        let user = class;
        move || SPINNER_CLASS.merge(user.get())
    };
    view! {
        <svg src={LOADER_SVG} class={merged} role="status" label={label} />
    }
}

/// A spinner story with several sizes and a labeled row.
#[story]
pub fn default() -> impl View {
    view! {
        <div class="flex flex-col items-center gap-6">
            <div class="flex items-center gap-6">
                <Spinner label="Loading, small" class="size-3" />
                <Spinner label="Loading, default" />
                <Spinner label="Loading, large" class="size-6" />
                <Spinner label="Loading, extra large" class="size-8" />
            </div>
            <div class="flex items-center gap-3 rounded-md border border-border px-4 py-3 text-sm">
                <Spinner label="Processing payment" />
                <span class="font-medium">"Processing payment..."</span>
            </div>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add spinner"}

## Ownership

Copies the component source to `src/ui/spinner.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot spinner --story default`
