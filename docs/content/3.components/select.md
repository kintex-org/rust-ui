---
title: "Select"
description: "Select with trigger, chevron icon, value and placeholder, listbox content, and items with a checkmark"
name: "select"
module: "src/ui/select.rs"
group: "Form Controls"
order: 7
categories: ["form","overlay"]
stories: ["default","placeholder"]
---

::component-preview{name="select" story="default"}
```rust
// Select — reference registry component.
//
// Copied into projects by `cargo rui add select`; from then on the code
// belongs to the project. Built on the `select` primitive (`Root`, `Trigger`,
// `Value`, `Content`, `Item`), so the listbox keyboard model — arrows,
// Home/End, type-ahead, Enter to commit — and the focus staying on the
// trigger come from the primitive. Classes follow the shadcn/ui select: the trigger shows
// a trailing chevron icon, the list uses `popover` and `popover-foreground`,
// placeholders use `muted-foreground`, and items show a checkmark SVG when
// selected. `class` is reactive on every part.

use rui::prelude::*;
use rui::primitives::select::{
    Content, ContentProps, Item, ItemProps, Root, RootProps, Trigger, TriggerProps, Value,
    ValueProps,
};

/// Checkmark icon; the stroke follows the text color.
const CHECK_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M20 6 9 17l-5-5\"/></svg>";

/// Chevron icon; the stroke follows the text color.
const CHEVRON_DOWN_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"m6 9 6 6 6-6\"/></svg>";

variants! {
    TriggerStyle {
        base: "flex w-fit select-none items-center justify-between gap-2 whitespace-nowrap rounded-md border border-input bg-transparent px-3 py-2 text-sm text-foreground shadow-xs transition-[color,box-shadow] outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50 dark:bg-input/30 data-[invalid=true]:border-destructive data-[invalid=true]:ring-destructive/20 dark:data-[invalid=true]:ring-destructive/40 dark:hover:bg-input/50 motion-reduce:transition-none",
        size: {
            md: "h-9",
            sm: "h-8",
        },
    }
}

const VALUE_CLASS: Class = tw!("truncate data-[placeholder=true]:text-muted-foreground");
const CONTENT_CLASS: Class = tw!("z-50 min-w-[8rem] overflow-x-hidden overflow-y-auto rounded-md border border-border bg-popover p-1 text-popover-foreground shadow-md data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=closed]:zoom-out-95 data-[side=bottom]:slide-in-from-top-2 data-[side=left]:slide-in-from-right-2 data-[side=right]:slide-in-from-left-2 data-[side=top]:slide-in-from-bottom-2 motion-reduce:animate-none");
const ITEM_CLASS: Class = tw!("relative flex cursor-default select-none items-center gap-2 rounded-sm w-full py-1.5 pl-2 pr-8 text-sm outline-none data-[highlighted=true]:bg-accent data-[highlighted=true]:text-accent-foreground data-[disabled=true]:pointer-events-none data-[disabled=true]:opacity-50");
const INDICATOR_CLASS: Class = tw!("pointer-events-none absolute right-2 flex size-3.5 items-center justify-center");

/// The selected value the select root shares with its items.
#[derive(Clone)]
struct SelectValueContext {
    value: Prop<String>,
}

/// Composes an item body: the check indicator plus the user children or,
/// when they are empty, the label text.
fn item_body(display: Prop<bool>, text: String, children: rui::Children) -> rui::Children {
    let indicator = view! {
        <span class={INDICATOR_CLASS}>
            <Show when={display}>
                <svg src={CHECK_SVG} class="size-4" />
            </Show>
        </span>
    };
    let mut body = rui::Children::new().child(indicator);
    if children.is_empty() {
        body = body.child(rui::text(text));
    } else {
        body = body.child(children);
    }
    body
}

/// The select root holding the value state.
///
/// A reactive `value` (a signal, memo, prop, or closure) controls the
/// selection; a plain string sets the initial value of an uncontrolled
/// select, whose changes reach the item checkmarks through a mirrored
/// signal. `on_change` fires with the newly selected value, `placeholder`
/// is shown while no entry is selected, `disabled` blocks the trigger, and
/// `class` is reactive.
#[component]
pub fn Select(
    #[prop(default)] value: Prop<String>,
    #[prop(default)] placeholder: Prop<String>,
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
    on_change: rui::Callback<String>,
    children: rui::Children,
) -> impl View {
    let mut builder = RootProps::builder()
        .placeholder(placeholder)
        .disabled(disabled)
        .class(class)
        .children(children);
    let display: Prop<String> = match &value {
        Prop::Value(initial) => {
            let mirror = signal(initial.clone());
            let write = mirror;
            let forward = on_change.clone();
            if !initial.is_empty() {
                builder = builder.default_value(initial.clone());
            }
            builder = builder.on_value_change(move |next: String| {
                write.set(next.clone());
                forward.call(next);
            });
            write.into_prop()
        }
        _ => {
            let forward = on_change.clone();
            builder = builder
                .value(value.clone())
                .on_value_change(move |next: String| forward.call(next));
            value.clone()
        }
    };
    provide_context(SelectValueContext { value: display });
    Root(builder.build())
}

/// The combobox trigger that opens the list, with a trailing chevron icon.
///
/// `label` names the trigger for assistive technology when it is not empty,
/// `size` is [`Size::Md`] or [`Size::Sm`], `disabled` blocks opening, and
/// `as_child` lets the trigger adopt its first child element instead of
/// rendering its own element. The trigger is as wide as its value; a width
/// class such as `w-full` changes that. `class` is reactive and merges over the trigger style. Place a [`SelectValue`]
/// inside to show the selection.
#[component]
pub fn SelectTrigger(
    #[prop(default)] size: Size,
    #[prop(default)] label: String,
    #[prop(default)] disabled: Prop<bool>,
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
                TriggerStyle::new(size).merge(user.get())
            }
        }
    };
    let body = if as_child {
        children
    } else {
        let chevron = view! {
            <svg src={CHEVRON_DOWN_SVG} class="size-4 shrink-0 opacity-50" />
        };
        rui::Children::new().child(children).child(chevron)
    };
    let mut builder = TriggerProps::builder()
        .disabled(disabled)
        .as_child(as_child)
        .class(merged)
        .children(body);
    if !label.is_empty() {
        builder = builder.label(label);
    }
    Trigger(builder.build())
}

/// The selected label or the placeholder inside the trigger.
///
/// `placeholder` overrides the root placeholder when it is not empty, and
/// `class` is reactive and merges over the value style.
#[component]
pub fn SelectValue(#[prop(default)] placeholder: String, class: Prop<Class>) -> impl View {
    let merged = {
        let user = class;
        move || VALUE_CLASS.merge(user.get())
    };
    let mut builder = ValueProps::builder().class(merged);
    if !placeholder.is_empty() {
        builder = builder.placeholder(placeholder);
    }
    Value(builder.build())
}

/// The floating list with role `listbox`.
///
/// The list stays mounted while closed and is hidden through the primitive,
/// so items keep their registration. `class` is reactive and merges over the
/// list style.
#[component]
pub fn SelectContent(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || CONTENT_CLASS.merge(user.get())
    };
    Content(
        ContentProps::builder()
            .offset(4.0)
            .class(merged)
            .children(children)
            .build(),
    )
}

/// One option with role `option` and a checkmark when selected.
///
/// `value` is required and selects this entry; `label` names the entry for
/// assistive technology and type-ahead and is rendered when `children` are
/// empty. `disabled` skips the entry in every navigation, and `class` is
/// reactive.
#[component]
pub fn SelectItem(
    value: String,
    #[prop(default)] label: String,
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let context =
        use_context::<SelectValueContext>().expect("SelectItem must be placed inside Select");
    let merged = {
        let user = class;
        move || ITEM_CLASS.merge(user.get())
    };
    let text = if label.is_empty() {
        value.clone()
    } else {
        label.clone()
    };
    let display = {
        let context = context.clone();
        let value = value.clone();
        Prop::closure(move || context.value.get() == value)
    };
    let mut builder = ItemProps::builder()
        .value(value.clone())
        .disabled(disabled)
        .class(merged);
    if !label.is_empty() {
        builder = builder.label(label.clone());
    }
    let body = item_body(display, text, children);
    Item(builder.children(body).build())
}

/// A select story with a bound value and a placeholder.
#[story]
pub fn default() -> impl View {
    let workspace = signal(String::from("personal"));
    view! {
        <div class="flex">
            <Select
                placeholder="Pick a workspace"
                value={workspace}
                on_change={move |next: String| workspace.set(next)}
            >
                <SelectTrigger label="Workspace" class="w-48">
                    <SelectValue />
                </SelectTrigger>
                <SelectContent>
                    <SelectItem value="personal" label="Personal" />
                    <SelectItem value="team" label="Team" />
                    <SelectItem value="enterprise" label="Enterprise" />
                </SelectContent>
            </Select>
        </div>
    }
}

/// A select story without a selection, showing the placeholder.
#[story]
pub fn placeholder() -> impl View {
    view! {
        <div class="flex">
            <Select placeholder="Pick a workspace">
                <SelectTrigger label="Workspace" class="w-48">
                    <SelectValue />
                </SelectTrigger>
                <SelectContent>
                    <SelectItem value="personal" label="Personal" />
                    <SelectItem value="team" label="Team" />
                    <SelectItem value="enterprise" label="Enterprise" />
                </SelectContent>
            </Select>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add select"}

## Ownership

Copies the component source to `src/ui/select.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot select --story default`
- `placeholder` — `cargo rui screenshot select --story placeholder`
