---
title: "Context Menu"
description: "Right-click context menu with shadcn trigger region, items, labels, and separators"
name: "context-menu"
module: "src/ui/context_menu.rs"
group: "Overlays"
order: 5
categories: ["overlay","navigation"]
stories: ["default"]
---

::component-preview{name="context-menu" story="default"}
```rust
// Context menu — reference registry component.
//
// Copied into projects by `cargo rui add context-menu`; from then on the code
// belongs to the project. Built on the `context_menu` primitive (`Root`,
// `Trigger`, `Content`, `Item`, `Label`, `Separator`), so right-click
// positioning, Shift+F10, arrow-key navigation, type-ahead, and focus return
// come from the primitive. Classes follow the shadcn/ui context menu and use the `popover`,
// `popover-foreground`, `accent`, and `border` tokens. `class` is reactive.

use rui::prelude::*;
use rui::primitives::context_menu::{
    Content, ContentProps, Item, ItemProps, Label, LabelProps, Root, RootProps, Separator,
    SeparatorProps, Trigger, TriggerProps,
};

const TRIGGER_CLASS: Class = tw!("flex h-[150px] w-[300px] select-none items-center justify-center rounded-md border border-border text-sm");
const CONTENT_CLASS: Class = tw!("z-50 min-w-[8rem] overflow-x-hidden overflow-y-auto rounded-md border border-border bg-popover p-1 text-popover-foreground shadow-md data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=closed]:zoom-out-95 data-[side=bottom]:slide-in-from-top-2 data-[side=left]:slide-in-from-right-2 data-[side=right]:slide-in-from-left-2 data-[side=top]:slide-in-from-bottom-2 motion-reduce:animate-none");
variants! {
    ItemStyle {
        base: "flex cursor-default select-none items-center gap-2 rounded-sm px-2 py-1.5 text-sm outline-none data-[highlighted=true]:bg-accent data-[highlighted=true]:text-accent-foreground data-[disabled=true]:pointer-events-none data-[disabled=true]:opacity-50",
        variant: {
            default: "relative",
            destructive: "relative text-destructive data-[highlighted=true]:bg-destructive/10 data-[highlighted=true]:text-destructive dark:data-[highlighted=true]:bg-destructive/20",
        },
    }
}
const SHORTCUT_CLASS: Class = tw!("ml-auto text-xs tracking-widest text-muted-foreground");
const LABEL_CLASS: Class = tw!("px-2 py-1.5 text-sm font-medium text-foreground");
const SEPARATOR_CLASS: Class = tw!("-mx-1 my-1 h-px bg-border");

/// The context menu root holding the open state.
#[component]
pub fn ContextMenu(
    #[prop(default)] open: Prop<bool>,
    class: Prop<Class>,
    on_open_change: rui::Callback<bool>,
    children: rui::Children,
) -> impl View {
    let mut builder = RootProps::builder()
        .class(class)
        .on_open_change(move |next: bool| on_open_change.call(next))
        .children(children);
    if let Prop::Value(initial) = &open {
        builder = builder.default_open(*initial);
    } else {
        builder = builder.open(open.clone());
    }
    Root(builder.build())
}

/// The target region whose right-click opens the context menu.
#[component]
pub fn ContextMenuTrigger(
    #[prop(default)] label: String,
    #[prop(default)] as_child: bool,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || {
            if as_child {
                user.get()
            } else {
                TRIGGER_CLASS.merge(user.get())
            }
        }
    };
    let mut builder = TriggerProps::builder()
        .as_child(as_child)
        .class(merged)
        .children(children);
    if !label.is_empty() {
        builder = builder.label(label);
    }
    Trigger(builder.build())
}

/// The floating menu panel opened at the pointer position.
#[component]
pub fn ContextMenuContent(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || CONTENT_CLASS.merge(user.get())
    };
    Content(
        ContentProps::builder()
            .class(merged)
            .children(children)
            .build(),
    )
}

/// One selectable entry inside the context menu.
///
/// `variant` is [`Variant::Default`] or [`Variant::Destructive`].
#[component]
pub fn ContextMenuItem(
    #[prop(default)] variant: Variant,
    #[prop(default)] value: String,
    #[prop(default)] label: String,
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
    on_select: rui::Callback<String>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || ItemStyle::new(variant).merge(user.get())
    };
    let text = if label.is_empty() {
        value.clone()
    } else {
        label.clone()
    };
    let mut builder = ItemProps::builder()
        .disabled(disabled)
        .class(merged)
        .on_select(move |next: String| on_select.call(next));
    if !value.is_empty() {
        builder = builder.value(value.clone());
    }
    if !label.is_empty() {
        builder = builder.label(label.clone());
    }
    let body = if children.is_empty() {
        rui::Children::new().child(rui::text(text))
    } else {
        children
    };
    Item(builder.children(body).build())
}

/// A keyboard shortcut at the trailing edge of an item.
///
/// With a `shortcut`, it shows the platform-aware label and exposes the spoken
/// label to assistive technology; without one it shows `children`. It
/// registers no shortcut; the application handles the keys. `class` is
/// reactive.
#[component]
pub fn ContextMenuShortcut(
    #[prop(default)] shortcut: Option<Shortcut>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || SHORTCUT_CLASS.merge(user.get())
    };
    let mut body = children;
    let mut spoken = None;
    if body.is_empty()
        && let Some(shortcut) = shortcut
    {
        spoken = Some(shortcut.spoken_label());
        body = body.child(rui::text(shortcut.label()));
    }
    let mut element = view! { <span class={merged}>{body}</span> };
    if let Some(spoken) = spoken {
        element = element.label(spoken);
    }
    element
}

/// A non-interactive section heading inside the context menu.
#[component]
pub fn ContextMenuLabel(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || LABEL_CLASS.merge(user.get())
    };
    Label(
        LabelProps::builder()
            .class(merged)
            .children(children)
            .build(),
    )
}

/// A horizontal hairline separator between context menu entries.
#[component]
pub fn ContextMenuSeparator(class: Prop<Class>) -> impl View {
    let merged = {
        let user = class;
        move || SEPARATOR_CLASS.merge(user.get())
    };
    Separator(SeparatorProps::builder().class(merged).build())
}

/// A context menu story with a right-click target area.
#[story]
pub fn default() -> impl View {
    let last = signal(String::from("Right-click here"));
    let reload = Shortcut::parse("CmdOrCtrl+R").expect("valid shortcut");
    view! {
        <ContextMenu>
            <ContextMenuTrigger label="Context canvas">
                <span>{move || last.get()}</span>
            </ContextMenuTrigger>
            <ContextMenuContent>
                <ContextMenuLabel>"Actions"</ContextMenuLabel>
                <ContextMenuSeparator />
                <ContextMenuItem
                    value="back"
                    label="Back"
                    on_select={move |_: String| last.set(String::from("Selected: Back"))}
                />
                <ContextMenuItem
                    value="reload"
                    label="Reload"
                    on_select={move |_: String| last.set(String::from("Selected: Reload"))}
                >
                    "Reload"
                    <ContextMenuShortcut shortcut={reload} />
                </ContextMenuItem>
                <ContextMenuSeparator />
                <ContextMenuItem
                    value="inspect"
                    label="Inspect"
                    on_select={move |_: String| last.set(String::from("Selected: Inspect"))}
                />
            </ContextMenuContent>
        </ContextMenu>
    }
}
```
::

## Installation

:cli-command{command="add context-menu"}

## Ownership

Copies the component source to `src/ui/context_menu.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot context-menu --story default`
