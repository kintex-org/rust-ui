---
title: "Empty"
description: "Placeholder for views without content with media, title, description, and actions"
name: "empty"
module: "src/ui/empty.rs"
group: "Components"
order: 13
categories: ["feedback","layout"]
stories: ["default"]
---

::component-preview{name="empty" story="default"}
```rust
// Empty — reference registry component.
//
// Copied into projects by `cargo rui add empty`; from then on the code
// belongs to the project. Classes follow the shadcn/ui empty, and `class` is
// reactive and merges over each part's base style. Differences from
// shadcn/ui:
// - Dashed borders do not exist. `class="border"` draws a solid line in the
//   `border` token; without it there is no visible border, as in shadcn/ui.
// - `text-balance` does not exist, so long texts wrap without balancing.
// - Icons inside `EmptyMedia` carry their own size (`size-6` for the `icon`
//   variant), and links inside `EmptyDescription` their own underline,
//   because selectors on children do not exist.

use rui::prelude::*;

const EMPTY_CLASS: Class = tw!("flex min-w-0 flex-1 flex-col items-center justify-center gap-6 rounded-lg border-border p-6 text-center md:p-12");
const EMPTY_HEADER_CLASS: Class = tw!("flex max-w-sm flex-col items-center gap-2 text-center");
const EMPTY_TITLE_CLASS: Class = tw!("text-lg font-medium tracking-tight");
const EMPTY_DESCRIPTION_CLASS: Class = tw!("text-sm/relaxed text-muted-foreground");
const EMPTY_CONTENT_CLASS: Class =
    tw!("flex w-full min-w-0 max-w-sm flex-col items-center gap-4 text-sm");

variants! {
    EmptyMediaStyle {
        base: "mb-2 flex shrink-0 items-center justify-center",
        variant: {
            default: "bg-transparent",
            icon: "size-10 rounded-lg bg-muted text-foreground",
        },
    }
}

/// A placeholder for a view without content.
#[component]
pub fn Empty(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || EMPTY_CLASS.merge(user.get())
    };
    view! {
        <div class={merged}>{children}</div>
    }
}

/// The group of media, title, and description.
#[component]
pub fn EmptyHeader(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || EMPTY_HEADER_CLASS.merge(user.get())
    };
    view! {
        <div class={merged}>{children}</div>
    }
}

/// The picture above the title; `Variant::Icon` adds a rounded background.
#[component]
pub fn EmptyMedia(
    #[prop(default)] variant: Variant,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || EmptyMediaStyle::new(variant).merge(user.get())
    };
    view! {
        <div class={merged}>{children}</div>
    }
}

/// The title of an empty view.
#[component]
pub fn EmptyTitle(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || EMPTY_TITLE_CLASS.merge(user.get())
    };
    view! {
        <div class={merged}>{children}</div>
    }
}

/// The explanation below the title.
#[component]
pub fn EmptyDescription(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || EMPTY_DESCRIPTION_CLASS.merge(user.get())
    };
    view! {
        <div class={merged}>{children}</div>
    }
}

/// The actions below the header.
#[component]
pub fn EmptyContent(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || EMPTY_CONTENT_CLASS.merge(user.get())
    };
    view! {
        <div class={merged}>{children}</div>
    }
}

/// Folder icon for the story.
const FOLDER_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z\"/></svg>";

/// An empty story with an icon, texts, and a hint.
#[story]
pub fn default() -> impl View {
    view! {
        <Empty class="w-full max-w-lg border">
            <EmptyHeader>
                <EmptyMedia variant={Variant::Icon}>
                    <svg src={FOLDER_SVG} class="pointer-events-none size-6 shrink-0" />
                </EmptyMedia>
                <EmptyTitle>"No projects yet"</EmptyTitle>
                <EmptyDescription>
                    "You have not created any projects yet. Create your first project to get started."
                </EmptyDescription>
            </EmptyHeader>
            <EmptyContent>
                <span class="text-muted-foreground">"Existing projects can be imported from a folder."</span>
            </EmptyContent>
        </Empty>
    }
}
```
::

## Installation

:cli-command{command="add empty"}

## Ownership

Copies the component source to `src/ui/empty.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot empty --story default`
