---
title: "Toggle"
description: "Button with a pressed state in two variants and three sizes"
name: "toggle"
module: "src/ui/toggle.rs"
group: "Form Controls"
order: 9
categories: ["form","action"]
stories: ["default","variants"]
---

::component-preview{name="toggle" story="variants"}
```rust
// Toggle — reference registry component.
//
// Copied into projects by `cargo rui add toggle`; from then on the code
// belongs to the project. Built on the `toggle` primitive, so click, Enter and
// Space handling and the pressed state for assistive technology come from the
// primitive. Classes follow the shadcn/ui toggle; `md` is its `default` size.
// `class` is reactive and merges over the generated style. Differences from
// shadcn/ui:
// - Icons carry their own size (`size-4 shrink-0`), because selectors on
//   children do not exist.
// - There is no invalid state, because a toggle is not a form control here.

use rui::prelude::*;
use rui::primitives::toggle::{self, ToggleProps as RootProps};

variants! {
    ToggleStyle {
        base: "inline-flex select-none items-center justify-center gap-2 whitespace-nowrap rounded-md text-sm font-medium transition-[color,box-shadow] outline-none hover:bg-muted hover:text-muted-foreground focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 data-[state=on]:bg-accent data-[state=on]:text-accent-foreground motion-reduce:transition-none",
        variant: {
            default: "bg-transparent",
            outline: "border border-input bg-transparent shadow-xs hover:bg-accent hover:text-accent-foreground",
        },
        size: {
            md: "h-9 min-w-9 px-2",
            sm: "h-8 min-w-8 px-1.5",
            lg: "h-10 min-w-10 px-2.5",
        },
    }
}

/// A button that stays pressed until it is pressed again.
///
/// A reactive `pressed` (a signal, memo, prop, or closure) controls the
/// toggle; a plain boolean sets the initial state of an uncontrolled one.
/// `on_change` fires with the next state, `label` names a toggle without text
/// for assistive technology, and `class` is reactive.
#[component]
pub fn Toggle(
    #[prop(default)] variant: Variant,
    #[prop(default)] size: Size,
    #[prop(default)] pressed: Prop<bool>,
    #[prop(default)] disabled: Prop<bool>,
    #[prop(default)] label: Prop<String>,
    class: Prop<Class>,
    on_change: rui::Callback<bool>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || ToggleStyle::new(variant, size).merge(user.get())
    };
    let mut builder = RootProps::builder()
        .disabled(disabled)
        .label(label)
        .class(merged)
        .on_change(move |next: bool| on_change.call(next))
        .children(children);
    if let Prop::Value(initial) = &pressed {
        builder = builder.default_pressed(*initial);
    } else {
        builder = builder.pressed(pressed);
    }
    toggle::Toggle(builder.build())
}

/// A toggle story with an icon.
#[story]
pub fn default() -> impl View {
    view! {
        <Toggle label="Bold">
            <svg src={rui::icons::BOLD.svg()} class="size-4 shrink-0" />
        </Toggle>
    }
}

/// A story with both variants, all sizes, and the pressed and disabled states.
#[story]
pub fn variants() -> impl View {
    use rui::icons::{BOLD, BOOKMARK, ITALIC, UNDERLINE};
    const ICON: Class = tw!("size-4 shrink-0");
    view! {
        <div class="flex flex-col items-center gap-4">
            <div class="flex items-center gap-2">
                <Toggle label="Bold"><svg src={BOLD.svg()} class={ICON} /></Toggle>
                <Toggle label="Italic" pressed=true><svg src={ITALIC.svg()} class={ICON} /></Toggle>
                <Toggle label="Underline" disabled=true><svg src={UNDERLINE.svg()} class={ICON} /></Toggle>
            </div>
            <div class="flex items-center gap-2">
                <Toggle variant={Variant::Outline} size={Size::Sm}>
                    <svg src={BOOKMARK.svg()} class={ICON} />
                    "Small"
                </Toggle>
                <Toggle variant={Variant::Outline} pressed=true>
                    <svg src={BOOKMARK.svg()} class={ICON} />
                    "Default"
                </Toggle>
                <Toggle variant={Variant::Outline} size={Size::Lg}>
                    <svg src={BOOKMARK.svg()} class={ICON} />
                    "Large"
                </Toggle>
            </div>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add toggle"}

## Ownership

Copies the component source to `src/ui/toggle.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot toggle --story default`
- `variants` — `cargo rui screenshot toggle --story variants`
