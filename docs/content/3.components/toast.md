---
title: "Toast"
description: "Queued toast notifications with info, success, warning, error, and loading kinds, action buttons, and replacing by id"
name: "toast"
module: "src/ui/toast.rs"
group: "Overlays"
order: 7
categories: ["overlay","feedback"]
stories: ["default","destructive","kinds","actions","progress"]
---

::component-preview{name="toast" story="default"}
```rust
// Toast — reference registry component.
//
// Copied into projects by `cargo rui add toast`; from then on the code
// belongs to the project. Built on the `toast` primitive (`Provider`,
// `Viewport`, `Queue`, `ToastData`), so queueing, replacing by id, automatic
// dismissal on the tree clock, hover and focus pause, and the notification
// layer above modals come from the primitive. The look follows the shadcn/ui
// Sonner toaster: every kind has the `popover` surface and its own icon, a
// loading toast spins, and new toasts slide in from the bottom edge.
// `class`, `item_class`, `close_class`, `action_class`, and `cancel_class`
// are reactive. Alt+T focuses the notification region even while a modal is
// open.

use std::time::Duration;

use rui::overlay::OverlayPriority;
use rui::prelude::*;
use rui::primitives::toast::{Provider, ProviderProps, Viewport, ViewportProps};
use rui::view::NodeRef;

pub use rui::primitives::toast::{Queue, ToastData, ToastKind};

/// Circled "i" of an info toast.
const INFO_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><circle cx=\"12\" cy=\"12\" r=\"10\"/><path d=\"M12 16v-4\"/><path d=\"M12 8h.01\"/></svg>";

/// Octagon with a cross of an error toast.
const ERROR_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"m15 9-6 6\"/><path d=\"M2.586 16.726A2 2 0 0 1 2 15.312V8.688a2 2 0 0 1 .586-1.414l4.688-4.688A2 2 0 0 1 8.688 2h6.624a2 2 0 0 1 1.414.586l4.688 4.688A2 2 0 0 1 22 8.688v6.624a2 2 0 0 1-.586 1.414l-4.688 4.688a2 2 0 0 1-1.414.586H8.688a2 2 0 0 1-1.414-.586z\"/><path d=\"m9 9 6 6\"/></svg>";

/// Circled check mark of a success toast.
const SUCCESS_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><circle cx=\"12\" cy=\"12\" r=\"10\"/><path d=\"m16 9-5.5 5.5L8 12\"/></svg>";

/// Triangle with an exclamation mark of a warning toast.
const WARNING_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3\"/><path d=\"M12 9v4\"/><path d=\"M12 17h.01\"/></svg>";

/// Open circle of a loading toast.
const LOADING_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M21 12a9 9 0 1 1-6.219-8.56\"/></svg>";

const ICON_CLASS: Class = tw!("-ml-[3px] mr-1 flex size-4 shrink-0 items-center justify-start");
const VIEWPORT_CLASS: Class = tw!("pointer-events-none fixed bottom-0 right-0 z-50 flex w-full max-w-[404px] flex-col gap-3.5 p-6");
const ITEM_CLASS: Class = tw!("pointer-events-auto relative flex w-full animate-in items-center gap-1.5 rounded-lg border border-border bg-popover p-4 pr-10 text-[13px] text-popover-foreground shadow-lg duration-[400ms] fade-in-0 slide-in-from-bottom motion-reduce:animate-none");
const CONTENT_CLASS: Class = tw!("flex min-w-0 flex-1 flex-col gap-0.5");
const TITLE_CLASS: Class = tw!("font-medium leading-normal");
const DESCRIPTION_CLASS: Class = tw!("leading-[1.4]");
const ACTION_CLASS: Class = tw!("flex h-6 shrink-0 cursor-pointer select-none items-center whitespace-nowrap rounded-[4px] bg-popover-foreground px-2 text-xs font-medium text-popover outline-none transition-shadow duration-200 focus-visible:ring-[3px] focus-visible:ring-ring/50 motion-reduce:transition-none");
const CANCEL_CLASS: Class = tw!("flex h-6 shrink-0 cursor-pointer select-none items-center whitespace-nowrap rounded-[4px] bg-black/8 px-2 text-xs font-medium text-popover-foreground outline-none transition-shadow duration-200 focus-visible:ring-[3px] focus-visible:ring-ring/50 motion-reduce:transition-none dark:bg-white/30");
const CLOSE_CLASS: Class = tw!("absolute right-2 top-2 inline-flex size-6 items-center justify-center rounded-md text-sm text-muted-foreground transition-all hover:bg-accent hover:text-accent-foreground outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 motion-reduce:transition-none");
const REGION_CLASS: Class = tw!("pointer-events-none absolute h-px w-px overflow-hidden opacity-0");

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
/// Place it inside a [`ToastProvider`]. Alt+T focuses the notification region,
/// even while a modal dialog is open. `class` merges over the viewport style,
/// `item_class` over every toast element, and `close_class`, `action_class`,
/// and `cancel_class` over the buttons of every toast; all of them are
/// reactive.
#[component]
pub fn ToastViewport(
    class: Prop<Class>,
    #[prop(default)] item_class: Prop<Class>,
    #[prop(default)] close_class: Prop<Class>,
    #[prop(default)] action_class: Prop<Class>,
    #[prop(default)] cancel_class: Prop<Class>,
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
    let action = {
        let user = action_class;
        move || ACTION_CLASS.merge(user.get())
    };
    let cancel = {
        let user = cancel_class;
        move || CANCEL_CLASS.merge(user.get())
    };
    let region = NodeRef::new();
    let shortcut_region = region.clone();
    use_shortcut(
        Shortcut::parse("Alt+T").expect("valid shortcut"),
        move |cx| {
            if let Some(node) = shortcut_region.id() {
                cx.focus(node);
            }
            true
        },
    )
    .allow_in_modal(true);
    let region = rui::Portal::new()
        .priority(OverlayPriority::Notification)
        .modal(false)
        .dismiss_on_escape(false)
        .dismiss_on_outside_pointer(false)
        .dismiss_on_focus_outside(false)
        .child(
            div()
                .node_ref(region)
                .class(REGION_CLASS)
                .role(AccessRole::Region)
                .label("Notifications")
                .attr("tabindex", "-1"),
        );
    let viewport = Viewport(
        ViewportProps::builder()
            .class(merged)
            .item_class(item)
            .content_class(CONTENT_CLASS)
            .title_class(TITLE_CLASS)
            .description_class(DESCRIPTION_CLASS)
            .close_class(close)
            .action_class(action)
            .cancel_class(cancel)
            .icon(|kind| {
                let (icon, class) = match kind {
                    ToastKind::Info => (INFO_SVG, tw!("-ml-px size-4 shrink-0")),
                    ToastKind::Success => (SUCCESS_SVG, tw!("-ml-px size-4 shrink-0")),
                    ToastKind::Warning => (WARNING_SVG, tw!("-ml-px size-4 shrink-0")),
                    ToastKind::Error => (ERROR_SVG, tw!("-ml-px size-4 shrink-0")),
                    ToastKind::Loading => (
                        LOADING_SVG,
                        tw!("-ml-px size-4 shrink-0 animate-spin motion-reduce:animate-none"),
                    ),
                };
                view! { <span class={ICON_CLASS}><svg src={icon} class={class} /></span> }
            })
            .build(),
    );
    view! { <>{region}{viewport}</> }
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

/// A toast story showing every kind at once.
#[story]
pub fn kinds() -> impl View {
    let queue = Queue::new();
    queue.push(ToastData::info("Version 2.1 is available"));
    queue.push(ToastData::success("Changes saved"));
    queue.push(ToastData::warning("Storage almost full").description("1.2 GB of 50 GB left."));
    queue.push(ToastData::error("Upload failed").description("Check your connection."));
    queue.push(ToastData::loading("Uploading 3 files"));
    view! {
        <ToastProvider queue={queue} max_visible={5}>
            <ToastViewport />
        </ToastProvider>
    }
}

/// A toast story with an action and a cancel button.
#[story]
pub fn actions() -> impl View {
    let queue = Queue::new();
    queue.push(ToastData::success("Thread archived").action("Undo", |_| {}));
    queue.push(
        ToastData::warning("Unsaved changes")
            .description("They are lost when you leave.")
            .cancel("Discard", |_| {})
            .action("Save", |_| {}),
    );
    view! {
        <ToastProvider queue={queue}>
            <ToastViewport />
        </ToastProvider>
    }
}

/// A toast story whose loading toast turns into a success toast.
#[story]
pub fn progress() -> impl View {
    let queue = Queue::new();
    let upload = ToastData::loading("Uploading 3 files");
    let id = upload.id;
    queue.push(upload);
    let finish = queue.clone();
    view! {
        <ToastProvider queue={queue}>
            <button
                class="inline-flex h-9 shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md px-4 py-2 text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none border border-border bg-background text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground dark:border-input dark:bg-input/30 dark:hover:bg-input/50"
                on:click={move |_cx: &mut EventCtx<'_>| {
                    finish.update(id, ToastData::success("3 files uploaded"));
                }}
            >
                "Finish upload"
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
- `kinds` — `cargo rui screenshot toast --story kinds`
- `actions` — `cargo rui screenshot toast --story actions`
- `progress` — `cargo rui screenshot toast --story progress`
