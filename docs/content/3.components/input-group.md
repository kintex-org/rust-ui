---
title: "Input Group"
description: "Input or textarea with text, icons, and buttons inside one frame that shows the focus ring"
name: "input-group"
module: "src/ui/input_group.rs"
group: "Form Controls"
order: 12
categories: ["form"]
stories: ["default","variants"]
---

::component-preview{name="input-group" story="variants"}
```rust
// Input group — reference registry component.
//
// Copied into projects by `cargo rui add input-group`; from then on the code
// belongs to the project. Built on the `input_group` primitive, which tells the
// group about the focus and the state of its field and lets a click on an addon
// focus the field. Classes follow the shadcn/ui input group, and `class` is
// reactive on every part. Differences from shadcn/ui:
// - A click on an addon also focuses a text area, not only an input.
// - Icons in addons and buttons carry their own size (`size-4`, in small
//   buttons `size-3.5`), because selectors on children do not exist.
// - A `Kbd` at the edge needs `class="rounded-[5px]"`, and its addon a margin
//   of `-ml-1.5` or `-mr-1.5`, for the same reason.

use rui::prelude::*;
use rui::primitives::input_group::{Addon, AddonProps, Root, RootProps};
use rui::primitives::pressable::{Pressable, PressableProps};
use rui::reactive::on_cleanup;

use super::button::{self, ButtonStyle, Variant};
use super::input::{Input, InputProps};
use super::textarea::{Textarea, TextareaProps};

pub use rui::primitives::input_group::Align;

const GROUP_CLASS: Class = tw!(
    "relative flex h-9 w-full min-w-0 items-center rounded-md border border-input shadow-xs transition-[color,box-shadow] outline-none dark:bg-input/30 data-[multiline=true]:h-auto data-[block-start=true]:h-auto data-[block-start=true]:flex-col data-[block-end=true]:h-auto data-[block-end=true]:flex-col data-[focused=true]:border-ring data-[focused=true]:ring-[3px] data-[focused=true]:ring-ring/50 data-[invalid=true]:border-destructive data-[invalid=true]:ring-destructive/20 dark:data-[invalid=true]:ring-destructive/40 motion-reduce:transition-none"
);
const ADDON_CLASS: Class = tw!(
    "flex h-auto cursor-text select-none items-center justify-center gap-2 py-1.5 text-sm font-medium text-muted-foreground data-[disabled=true]:opacity-50"
);
const TEXT_CLASS: Class = tw!("flex items-center gap-2 text-sm text-muted-foreground");
const INPUT_CLASS: Class = tw!(
    "flex-1 rounded-none border-0 bg-transparent shadow-none focus-visible:ring-0 dark:bg-transparent data-[inline-start=true]:pl-2 data-[inline-end=true]:pr-2 data-[block-start=true]:pb-3 data-[block-end=true]:pt-3"
);
const TEXTAREA_CLASS: Class = tw!(
    "flex-1 rounded-none border-0 bg-transparent py-3 shadow-none focus-visible:ring-0 dark:bg-transparent"
);

/// Position and padding of an addon.
fn align_class(align: Align) -> Class {
    match align {
        Align::InlineStart => tw!("order-first pl-3"),
        Align::InlineEnd => tw!("order-last pr-3"),
        Align::BlockStart => {
            tw!("order-first w-full justify-start px-3 pt-2.5 data-[multiline=true]:pt-3")
        }
        Align::BlockEnd => {
            tw!("order-last w-full justify-start px-3 pb-2.5 data-[multiline=true]:pb-3")
        }
    }
}

/// Pulls an addon with a button closer to the edge.
fn button_margin_class(align: Align) -> Class {
    match align {
        Align::InlineStart => tw!("ml-[-0.45rem]"),
        Align::InlineEnd => tw!("mr-[-0.45rem]"),
        Align::BlockStart | Align::BlockEnd => Class::EMPTY,
    }
}

/// Number of buttons in the surrounding addon.
#[derive(Clone, Copy)]
struct AddonButtons(Signal<usize>);

variants! {
    GroupButtonStyle {
        base: "flex items-center gap-2 text-sm shadow-none",
        size: {
            xs: "h-6 gap-1 rounded-[5px] px-2",
            sm: "h-8 gap-1.5 rounded-md px-2.5",
            icon_xs: "size-6 rounded-[5px] p-0",
            icon_sm: "size-8 p-0",
        },
    }
}

/// A frame around one text field and its addons.
///
/// It shows the focus ring and the invalid state of the [`InputGroupInput`] or
/// [`InputGroupTextarea`] inside. `label` names the group for assistive
/// technology; the field needs a name of its own, for example from a
/// `FieldLabel`. `class` is reactive.
#[component]
pub fn InputGroup(
    #[prop(default)] label: Prop<String>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || GROUP_CLASS.merge(user.get())
    };
    Root(
        RootProps::builder()
            .label(label)
            .class(merged)
            .children(children)
            .build(),
    )
}

/// Text, icons, or buttons next to the field, or above and below it with the
/// block values of [`Align`].
///
/// A click focuses the field, except on a button. `class` is reactive.
#[component]
pub fn InputGroupAddon(
    #[prop(default)] align: Align,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let buttons = signal(0);
    provide_context(AddonButtons(buttons));
    let merged = {
        let user = class;
        move || {
            let margin = if buttons.get() > 0 {
                button_margin_class(align)
            } else {
                Class::EMPTY
            };
            ADDON_CLASS
                .merge(align_class(align))
                .merge(margin)
                .merge(user.get())
        }
    };
    Addon(
        AddonProps::builder()
            .align(align)
            .class(merged)
            .children(children)
            .build(),
    )
}

/// A small button inside an [`InputGroupAddon`].
///
/// `variant` is one of the button item, `label` names a button without text
/// for assistive technology, and `class` is reactive.
#[component]
pub fn InputGroupButton(
    #[prop(default = Variant::Ghost)] variant: Variant,
    #[prop(default)] size: Size,
    #[prop(default)] disabled: Prop<bool>,
    #[prop(default)] label: Prop<String>,
    class: Prop<Class>,
    on_press: rui::Callback,
    children: rui::Children,
) -> impl View {
    if let Some(AddonButtons(buttons)) = use_context::<AddonButtons>() {
        buttons.update(|count| *count += 1);
        on_cleanup(move || buttons.update(|count| *count -= 1));
    }
    let merged = {
        let user = class;
        move || {
            ButtonStyle::new(variant, button::Size::Md)
                .merge(GroupButtonStyle::new(size))
                .merge(user.get())
        }
    };
    view! {
        <Pressable class={merged} label={label} disabled={disabled} on:press={on_press}>
            {children}
        </Pressable>
    }
}

/// Text inside an [`InputGroupAddon`]. `class` is reactive.
#[component]
pub fn InputGroupText(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || TEXT_CLASS.merge(user.get())
    };
    view! {
        <span class={merged}>{children}</span>
    }
}

/// The single-line field of the group, with the props of `Input`.
#[component]
pub fn InputGroupInput(
    #[prop(default)] value: Prop<String>,
    #[prop(default)] placeholder: Prop<String>,
    #[prop(default)] disabled: Prop<bool>,
    #[prop(default)] invalid: Prop<bool>,
    #[prop(default)] readonly: Prop<bool>,
    #[prop(default)] password: bool,
    max_length: Option<usize>,
    #[prop(default)] label: Prop<String>,
    class: Prop<Class>,
    on_change: rui::Callback<String>,
) -> impl View {
    let merged = {
        let user = class;
        move || INPUT_CLASS.merge(user.get())
    };
    let mut builder = InputProps::builder()
        .value(value)
        .placeholder(placeholder)
        .disabled(disabled)
        .invalid(invalid)
        .readonly(readonly)
        .password(password)
        .label(label)
        .class(merged)
        .on_change(on_change);
    if let Some(max_length) = max_length {
        builder = builder.max_length(max_length);
    }
    Input(builder.build())
}

/// The multi-line field of the group, with the props of `Textarea`.
#[component]
pub fn InputGroupTextarea(
    #[prop(default)] value: Prop<String>,
    #[prop(default)] placeholder: Prop<String>,
    #[prop(default)] disabled: Prop<bool>,
    #[prop(default)] invalid: Prop<bool>,
    #[prop(default)] readonly: Prop<bool>,
    #[prop(default)] submit_on_enter: bool,
    max_length: Option<usize>,
    #[prop(default)] label: Prop<String>,
    class: Prop<Class>,
    on_change: rui::Callback<String>,
    on_submit: rui::Callback,
) -> impl View {
    let merged = {
        let user = class;
        move || TEXTAREA_CLASS.merge(user.get())
    };
    let mut builder = TextareaProps::builder()
        .value(value)
        .placeholder(placeholder)
        .disabled(disabled)
        .invalid(invalid)
        .readonly(readonly)
        .submit_on_enter(submit_on_enter)
        .label(label)
        .class(merged)
        .on_change(on_change)
        .on_submit(on_submit);
    if let Some(max_length) = max_length {
        builder = builder.max_length(max_length);
    }
    Textarea(builder.build())
}

/// An input group story with an icon and a result count.
#[story]
pub fn default() -> impl View {
    view! {
        <div class="w-80">
            <InputGroup>
                <InputGroupInput label="Search" placeholder="Search..." />
                <InputGroupAddon>
                    <svg src={rui::icons::SEARCH.svg()} class="size-4 shrink-0" />
                </InputGroupAddon>
                <InputGroupAddon align={Align::InlineEnd}>"12 results"</InputGroupAddon>
            </InputGroup>
        </div>
    }
}

/// A story with text, button, and block addons, a text area, and the invalid
/// and disabled states.
#[story]
pub fn variants() -> impl View {
    use rui::icons::{ARROW_UP, COPY, PLUS};
    view! {
        <div class="flex w-80 flex-col gap-4">
            <InputGroup>
                <InputGroupInput label="Address" placeholder="example.com" />
                <InputGroupAddon>
                    <InputGroupText>"https://"</InputGroupText>
                </InputGroupAddon>
                <InputGroupAddon align={Align::InlineEnd}>
                    <InputGroupButton size={Size::IconXs} label="Copy">
                        <svg src={COPY.svg()} class="size-3.5 shrink-0" />
                    </InputGroupButton>
                </InputGroupAddon>
            </InputGroup>
            <InputGroup>
                <InputGroupInput label="Invite" value="ada@example" invalid=true />
                <InputGroupAddon align={Align::InlineEnd}>
                    <InputGroupButton variant={Variant::Secondary}>"Invite"</InputGroupButton>
                </InputGroupAddon>
            </InputGroup>
            <InputGroup>
                <InputGroupInput label="Amount" value="49.00" disabled=true />
                <InputGroupAddon>"$"</InputGroupAddon>
                <InputGroupAddon align={Align::InlineEnd}>"USD"</InputGroupAddon>
            </InputGroup>
            <InputGroup>
                <InputGroupInput label="Full name" placeholder="Ada Lovelace" />
                <InputGroupAddon align={Align::BlockStart}>"Full name"</InputGroupAddon>
            </InputGroup>
            <InputGroup>
                <InputGroupTextarea label="Message" placeholder="Ask anything..." />
                <InputGroupAddon align={Align::BlockEnd}>
                    <InputGroupButton variant={Variant::Outline} size={Size::IconXs} label="Attach">
                        <svg src={PLUS.svg()} class="size-3.5 shrink-0" />
                    </InputGroupButton>
                    <InputGroupText class="ml-auto">"52% used"</InputGroupText>
                    <InputGroupButton variant={Variant::Default} size={Size::IconXs} label="Send">
                        <svg src={ARROW_UP.svg()} class="size-3.5 shrink-0" />
                    </InputGroupButton>
                </InputGroupAddon>
            </InputGroup>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add input-group"}

## Ownership

Copies the component source to `src/ui/input_group.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot input-group --story default`
- `variants` — `cargo rui screenshot input-group --story variants`
