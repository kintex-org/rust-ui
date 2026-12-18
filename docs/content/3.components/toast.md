---
title: "Toast"
description: "Queued toast notifications with provider, viewport, info and error icons, and a close button"
name: "toast"
module: "src/ui/toast.rs"
group: "Overlays"
order: 7
categories: ["overlay","feedback"]
stories: ["default","destructive"]
---

::component-preview{name="toast" story="default"}
```rust
// Toast — reference registry component.
//
// Copied into projects by `cargo rui add toast`; from then on the code
// belongs to the project. Built on the `toast` primitive (`Provider`,
// `Viewport`, `Queue`, `ToastData`), so queueing, automatic dismissal on the
// tree clock, hover and focus pause, and the notification layer above modals
// come from the primitive. The look follows the shadcn/ui toaster: every
// kind has the `popover` surface and its own icon, and new toasts slide in
// from the bottom edge.
// `class`, `item_class`, and `close_class` are reactive.

use std::time::Duration;

use rui::prelude::*;
use rui::primitives::toast::{Provider, ProviderProps, Viewport, ViewportProps};

pub use rui::primitives::toast::{Queue, ToastData, ToastKind};

/// Circled "i" of an info toast.
const INFO_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><circle cx=\"12\" cy=\"12\" r=\"10\"/><path d=\"M12 16v-4\"/><path d=\"M12 8h.01\"/></svg>";

/// Octagon with a cross of an error toast.
const ERROR_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M8.5 2h7L22 8.5v7L15.5 22h-7L2 15.5v-7z\"/><path d=\"m15 9-6 6\"/><path d=\"m9 9 6 6\"/></svg>";

const ICON_CLASS: Class = tw!("absolute inset-y-0 left-4 flex items-center");
const VIEWPORT_CLASS: Class = tw!("pointer-events-none fixed bottom-0 right-0 z-50 flex w-full max-w-[404px] flex-col gap-3.5 p-6");
const ITEM_CLASS: Class = tw!("pointer-events-auto relative flex w-full animate-in flex-col gap-0.5 rounded-lg border border-border bg-popover py-4 pl-[38px] pr-10 text-[13px] text-popover-foreground shadow-lg duration-[400ms] fade-in-0 slide-in-from-bottom motion-reduce:animate-none");
const TITLE_CLASS: Class = tw!("font-medium leading-normal");
const DESCRIPTION_CLASS: Class = tw!("leading-[1.4]");
const CLOSE_CLASS: Class = tw!("absolute right-2 top-2 inline-flex size-6 items-center justify-center rounded-md text-sm text-muted-foreground transition-all hover:bg-accent hover:text-accent-foreground outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 motion-reduce:transition-none");

/// The toast provider holding the queue and the defaults.
///
/// `queue` is required so the application can push toasts into the same
/// queue the viewport renders. `max_visible` and `duration` override the
/// primitive defaults (3 visible toasts, 5 seconds).
#[component]
pub fn ToastProvider(
    queue: Queue,
    max_visible: Option<usize>,
    duration: Option<Duration>,
    children: rui::Children,
) -> impl View {
    let mut builder = ProviderProps::builder().queue(queue).children(children);
    if let Some(max_visible) = max_visible {
        builder = builder.max_visible(max_visible);
    }
    if let Some(duration) = duration {
        builder = builder.duration(duration);
    }
    Provider(builder.build())
}

/// The notification layer rendering the queued toasts.
///
/// Place it inside a [`ToastProvider`]. `class` merges over the viewport
/// style, `item_class` over every toast element, and `close_class` over
/// every close button; all three are reactive.
#[component]
pub fn ToastViewport(
    class: Prop<Class>,
    #[prop(default)] item_class: Prop<Class>,
    #[prop(default)] close_class: Prop<Class>,
) -> impl View {
    let merged = {
        let user = class;
        move || VIEWPORT_CLASS.merge(user.get())
    };
    let item = {
        let user = item_class;
        move || ITEM_CLASS.merge(user.get())
    };
    let close = {
        let user = close_class;
        move || CLOSE_CLASS.merge(user.get())
    };
    Viewport(
        ViewportProps::builder()
            .class(merged)
            .item_class(item)
            .title_class(TITLE_CLASS)
            .description_class(DESCRIPTION_CLASS)
            .close_class(close)
            .icon(|kind| {
                let icon = match kind {
                    ToastKind::Info => INFO_SVG,
                    ToastKind::Error => ERROR_SVG,
                };
                view! { <span class={ICON_CLASS}><svg src={icon} class="size-4" /></span> }
            })
            .build(),
    )
}

/// A toast story pushing an info toast on click.
#[story]
pub fn default() -> impl View {
    let queue = Queue::new();
    let push = queue.clone();
    view! {
        <ToastProvider queue={queue.clone()}>
            <button
                class="inline-flex h-9 shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md px-4 py-2 text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none border border-border bg-background text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground dark:border-input dark:bg-input/30 dark:hover:bg-input/50"
                on:click={move |_cx: &mut EventCtx<'_>| {
                    push.push(ToastData::info("Saved").description("All changes are on disk."));
                }}
            >
                "Notify"
            </button>
            <ToastViewport />
        </ToastProvider>
    }
}

/// A toast story pushing an error toast on click.
#[story]
pub fn destructive() -> impl View {
    let queue = Queue::new();
    let push = queue.clone();
    view! {
        <ToastProvider queue={queue.clone()}>
            <button
                class="inline-flex h-9 shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md px-4 py-2 text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none bg-destructive text-white hover:bg-destructive/90 focus-visible:ring-destructive/20 dark:bg-destructive/60 dark:focus-visible:ring-destructive/40"
                on:click={move |_cx: &mut EventCtx<'_>| {
                    push.push(
                        ToastData::error("Upload failed")
                            .description("Check your connection and try again."),
                    );
                }}
            >
                "Fail"
            </button>
            <ToastViewport />
        </ToastProvider>
    }
}
```
::

## Installation

:cli-command{command="add toast"}

## Ownership

Copies the component source to `src/ui/toast.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot toast --story default`
- `destructive` — `cargo rui screenshot toast --story destructive`
