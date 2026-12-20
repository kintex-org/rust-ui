---
title: "Icon"
description: "Lucide icon in the current text color with size, stroke width, and optional label"
name: "icon"
module: "src/ui/icon.rs"
group: "Components"
order: 14
categories: ["display"]
stories: ["default"]
---

::component-preview{name="icon" story="default"}
```rust
// Icon — reference registry component.
//
// Copied into projects by `cargo rui add icon`; from then on the code belongs
// to the project. Needs the facade feature `icons`, which provides the Lucide
// icons as constants in `rui::icons`. The props follow the Lucide components
// that shadcn/ui uses: 24 px and a stroke width of 2 by default. `class` is
// reactive and merges over the base style, so `class="size-4 text-primary"`
// changes size and color.

use rui::prelude::*;
use rui::{Length, StyleDecl};

const ICON_CLASS: Class = tw!("shrink-0");

/// Sets width and height to `size` logical pixels.
fn size_class(size: f32) -> Class {
    let length = Length::Px(size);
    Class {
        decls: vec![
            StyleDecl::new(Condition::Always, StyleProp::Width(length)),
            StyleDecl::new(Condition::Always, StyleProp::Height(length)),
        ]
        .into(),
        source: "icon-size".into(),
        group: false,
    }
}

/// An icon in the current text color.
///
/// `icon` is a constant of `rui::icons` or an own `rui::icons::Icon`. `size`
/// is the edge length in logical pixels, and a size in `class` wins over it.
/// `stroke_width` counts in units of the 24 × 24 view box, so lines grow with
/// the icon.
///
/// Without `label` the icon is decoration and hidden from assistive
/// technology. With `label` it has the role `image` and that name.
#[component]
pub fn Icon(
    icon: Prop<rui::icons::Icon>,
    #[prop(default = 24.0)] size: Prop<f32>,
    #[prop(default = 2.0)] stroke_width: Prop<f32>,
    #[prop(default)] label: Prop<String>,
    class: Prop<Class>,
) -> impl View {
    let markup = move || {
        icon.get()
            .svg_with_stroke_width(stroke_width.get())
            .into_owned()
    };
    let merged = {
        let user = class;
        move || ICON_CLASS.merge(size_class(size.get())).merge(user.get())
    };
    let hidden = {
        let label = label.clone();
        move || label.get().is_empty()
    };
    view! {
        <svg src={markup} class={merged} role="image" label={label} aria-hidden={hidden} />
    }
}

/// An icon story with sizes, stroke widths, and colors.
#[story]
pub fn default() -> impl View {
    use rui::icons::{BELL, CIRCLE_CHECK, HEART, SEARCH, SETTINGS, TRIANGLE_ALERT};
    view! {
        <div class="flex flex-col items-center gap-6">
            <div class="flex items-center gap-6">
                <Icon icon={SEARCH} size={16.0} />
                <Icon icon={SEARCH} />
                <Icon icon={SEARCH} size={32.0} />
                <Icon icon={SEARCH} class="size-10" />
            </div>
            <div class="flex items-center gap-6">
                <Icon icon={SETTINGS} size={32.0} stroke_width={1.0} />
                <Icon icon={SETTINGS} size={32.0} stroke_width={1.5} />
                <Icon icon={SETTINGS} size={32.0} />
                <Icon icon={SETTINGS} size={32.0} stroke_width={3.0} />
            </div>
            <div class="flex items-center gap-6">
                <Icon icon={BELL} class="text-muted-foreground" />
                <Icon icon={HEART} class="text-primary" />
                <Icon icon={TRIANGLE_ALERT} class="text-destructive" label="Warning" />
                <div class="flex items-center gap-2 text-sm">
                    <Icon icon={CIRCLE_CHECK} size={16.0} />
                    <span>"Saved"</span>
                </div>
            </div>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add icon"}

## Ownership

Copies the component source to `src/ui/icon.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot icon --story default`
