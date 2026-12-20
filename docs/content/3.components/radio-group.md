---
title: "Radio Group"
description: "Radio group with circular shadcn indicators and roving arrow-key navigation"
name: "radio-group"
module: "src/ui/radio_group.rs"
group: "Form Controls"
order: 4
categories: ["form"]
stories: ["default"]
---

::component-preview{name="radio-group" story="default"}
```rust
// Radio group — reference registry component.
//
// Copied into projects by `cargo rui add radio-group`; from then on the code
// belongs to the project. Built on the `radio_group` primitive (`Root` and
// `Item`), so arrow-key selection, roving focus, Home/End, Space, and the
// `radiogroup`/`radio` roles come from the primitive. Classes follow
// shadcn/ui: circular buttons with a centered inner indicator dot. `class` is
// reactive on every part.

use rui::prelude::*;
use rui::primitives::radio_group::{Item, ItemProps, Root, RootProps};

const GROUP_CLASS: Class = tw!("grid grid-cols-1 gap-3");
const ITEM_CLASS: Class = tw!("inline-flex size-4 shrink-0 items-center justify-center rounded-full border border-input text-primary shadow-xs transition-[color,box-shadow] outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50 dark:bg-input/30 data-[invalid=true]:border-destructive data-[invalid=true]:ring-destructive/20 dark:data-[invalid=true]:ring-destructive/40 motion-reduce:transition-none");
const DOT_CLASS: Class = tw!("size-2 rounded-full bg-primary");

/// The active value shared from [`RadioGroup`] to its items.
#[derive(Clone)]
struct RadioGroupValue {
    value: Prop<String>,
}

/// The root container for a set of exclusive radio items.
///
/// A reactive `value` controls the selection; a plain string (or
/// `default_value`) sets the initial selection of an uncontrolled group.
/// `on_change` fires with the selected value, `label` names the group, and
/// `class` is reactive.
#[component]
pub fn RadioGroup(
    #[prop(default)] default_value: String,
    #[prop(default)] value: Prop<String>,
    #[prop(default)] disabled: Prop<bool>,
    #[prop(default)] label: String,
    class: Prop<Class>,
    on_change: rui::Callback<String>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || GROUP_CLASS.merge(user.get())
    };
    let mut builder = RootProps::builder()
        .disabled(disabled)
        .class(merged)
        .children(children);
    if !label.is_empty() {
        builder = builder.label(label);
    }
    let display: Prop<String> = match &value {
        Prop::Value(initial) => {
            let start = if initial.is_empty() {
                default_value.clone()
            } else {
                initial.clone()
            };
            let mirror = signal(start.clone());
            let write = mirror;
            let forward = on_change.clone();
            if !start.is_empty() {
                builder = builder.default_value(start);
            }
            builder = builder.on_change(move |next: String| {
                write.set(next.clone());
                forward.call(next);
            });
            write.into_prop()
        }
        _ => {
            let forward = on_change.clone();
            if !default_value.is_empty() {
                builder = builder.default_value(default_value);
            }
            builder = builder
                .value(value.clone())
                .on_change(move |next: String| forward.call(next));
            value.clone()
        }
    };
    provide_context(RadioGroupValue { value: display });
    Root(builder.build())
}

/// One circular radio button inside a [`RadioGroup`].
///
/// `value` identifies this option; `label` names it for assistive technology.
/// `disabled` skips this option during keyboard navigation, and `class` is
/// reactive.
#[component]
pub fn RadioGroupItem(
    value: String,
    #[prop(default)] label: String,
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
) -> impl View {
    let group =
        use_context::<RadioGroupValue>().expect("RadioGroupItem must be placed inside RadioGroup");
    let merged = {
        let user = class;
        move || ITEM_CLASS.merge(user.get())
    };
    let selected = {
        let group = group.clone();
        let value = value.clone();
        Prop::closure(move || group.value.get() == value)
    };
    let mut builder = ItemProps::builder()
        .value(value)
        .disabled(disabled)
        .class(merged)
        .children(rui::Children::new().child(view! {
            <Show when={selected}>
                <span class={DOT_CLASS} />
            </Show>
        }));
    if !label.is_empty() {
        builder = builder.label(label);
    }
    Item(builder.build())
}

/// A radio group story with three density options.
#[story]
pub fn default() -> impl View {
    use rui::primitives::field;

    let density = signal(String::from("comfortable"));
    // The field links the text with its radio button, so the text is part of
    // the click area.
    let option = |value: &'static str, label: &'static str| {
        field::Root(
            field::RootProps::builder()
                .class(tw!("flex items-center gap-3"))
                .children(
                    rui::Children::new()
                        .child(view! { <RadioGroupItem value={value} label={label} /> })
                        .child(field::Label(
                            field::PartProps::builder()
                                .class(tw!("select-none text-sm font-medium"))
                                .children(rui::Children::new().child(text(label)))
                                .build(),
                        )),
                )
                .build(),
        )
    };
    view! {
        <RadioGroup
            label="Layout density"
            value={density}
            on:change={move |next: String| density.set(next)}
        >
            {option("default", "Default")}
            {option("comfortable", "Comfortable")}
            {option("compact", "Compact")}
        </RadioGroup>
    }
}
```
::

## Installation

:cli-command{command="add radio-group"}

## Ownership

Copies the component source to `src/ui/radio_group.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot radio-group --story default`
