---
title: "Switch"
description: "Toggle switch with checked state, disabled state, and label"
name: "switch"
module: "src/ui/switch.rs"
group: "Form Controls"
order: 5
categories: ["form"]
stories: ["default"]
---

::component-preview{name="switch" story="default"}
```rust
// Switch — reference registry component.
//
// Copied into projects by `cargo rui add switch`; from then on the code
// belongs to the project. Built on the `Switch` primitive (`Root` and
// `Thumb`), so click and Space toggle behavior, disabled state, and the
// accessible switch role come from the primitive. Classes follow
// the shadcn/ui switch; `md` is its `default` size. States are styled through `data-[state=…]:` and transitions respect
// `motion-reduce:`. `class` is reactive and merges over the track style.

use rui::prelude::*;
use rui::primitives::switch::{Root, RootProps, Thumb, ThumbProps};

variants! {
    SwitchStyle {
        base: "inline-flex shrink-0 items-center rounded-full border border-transparent shadow-xs transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-primary data-[state=unchecked]:bg-input dark:data-[state=unchecked]:bg-input/80 motion-reduce:transition-none",
        size: {
            md: "h-[1.15rem] w-8",
            sm: "h-3.5 w-6",
        },
    }
}

const THUMB_CLASS: Class = tw!(
    "pointer-events-none block rounded-full bg-background transition-transform data-[state=unchecked]:translate-x-0 dark:data-[state=checked]:bg-primary-foreground dark:data-[state=unchecked]:bg-foreground motion-reduce:transition-none"
);

/// Size and travel of the thumb: it stops two pixels short of its own width.
fn thumb_size_class(size: Size) -> Class {
    match size {
        Size::Md => tw!("size-4 data-[state=checked]:translate-x-3.5"),
        Size::Sm => tw!("size-3 data-[state=checked]:translate-x-2.5"),
    }
}

/// A switch with a track, thumb, accessible label, and disabled state.
///
/// A reactive `checked` (a signal, memo, prop, or closure) controls the
/// switch; a plain boolean sets the initial state of an uncontrolled switch.
/// `size` is [`Size::Md`] or [`Size::Sm`], `on_change` fires with the next state, `label` names the switch for
/// assistive technology, and `class` is reactive.
#[component]
pub fn Switch(
    #[prop(default)] size: Size,
    #[prop(default)] checked: Prop<bool>,
    #[prop(default)] disabled: Prop<bool>,
    #[prop(default)] label: Prop<String>,
    class: Prop<Class>,
    on_change: rui::Callback<bool>,
) -> impl View {
    let merged = {
        let user = class;
        move || SwitchStyle::new(size).merge(user.get())
    };
    let mut builder = RootProps::builder()
        .disabled(disabled)
        .label(label)
        .class(merged)
        .on_change(move |next: bool| on_change.call(next));
    if let Prop::Value(initial) = &checked {
        builder = builder.default_checked(*initial);
    } else {
        builder = builder.checked(checked.clone());
    }
    let thumb = Thumb(ThumbProps::builder().class(THUMB_CLASS.merge(thumb_size_class(size))).build());
    let props = builder.children(rui::Children::new().child(thumb)).build();
    Root(props)
}

/// A checked switch story.
#[story]
pub fn default() -> impl View {
    view! { <Switch label="Airplane mode" checked=true /> }
}
```
::

## Installation

:cli-command{command="add switch"}

## Ownership

Copies the component source to `src/ui/switch.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot switch --story default`
