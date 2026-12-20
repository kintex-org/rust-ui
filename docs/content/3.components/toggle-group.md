---
title: "Toggle Group"
description: "Set of toggles with single or multiple selection, arrow keys, and joined or spaced items"
name: "toggle-group"
module: "src/ui/toggle_group.rs"
group: "Form Controls"
order: 10
categories: ["form","action"]
stories: ["default","variants"]
---

::component-preview{name="toggle-group" story="variants"}
```rust
// Toggle group — reference registry component.
//
// Copied into projects by `cargo rui add toggle-group`; from then on the code
// belongs to the project. Built on the `toggle_group` primitive (`Root` and
// `Item`), so the arrow keys, Home/End, the single focus stop, and the roles
// come from the primitive. The look of the items comes from `toggle`. Classes
// follow the shadcn/ui toggle group, and `class` is reactive on both parts.
// Differences from shadcn/ui:
// - `multiple` replaces `type`, and the value is a list in both cases.
// - Joined items of a vertical group connect at the top and bottom; the source
//   only has classes for the horizontal one.

use rui::prelude::*;
use rui::primitives::roving;
use rui::primitives::toggle_group::{Item, ItemProps, Root, RootProps};
use rui::{Length, StyleDecl};

use super::toggle::{Size, ToggleStyle, Variant};

variants! {
    GroupStyle {
        base: "flex w-fit rounded-md",
        orientation: {
            horizontal: "items-center",
            vertical: "flex-col items-stretch",
        },
    }
}

const ITEM_CLASS: Class = tw!("w-auto min-w-0 shrink-0 px-3 focus:z-10 focus-visible:z-10");

/// Classes of items without a gap: only the ends of the group are round, and
/// neighbors share one border.
fn joined_class(orientation: Orientation, variant: Variant) -> Class {
    let corners = match orientation {
        Orientation::Horizontal => {
            tw!(
                "rounded-none shadow-none data-[first=true]:rounded-l-md data-[last=true]:rounded-r-md"
            )
        }
        Orientation::Vertical => {
            tw!(
                "rounded-none shadow-none data-[first=true]:rounded-t-md data-[last=true]:rounded-b-md"
            )
        }
    };
    match (variant, orientation) {
        (Variant::Default, _) => corners,
        (Variant::Outline, Orientation::Horizontal) => {
            corners.merge(tw!("border-l-0 data-[first=true]:border-l"))
        }
        (Variant::Outline, Orientation::Vertical) => {
            corners.merge(tw!("border-t-0 data-[first=true]:border-t"))
        }
    }
}

/// A gap of `spacing` steps of 4 px.
fn gap_class(spacing: u8) -> Class {
    let length = Length::Px(f32::from(spacing) * 4.0);
    Class {
        decls: vec![
            StyleDecl::new(Condition::Always, StyleProp::RowGap(length)),
            StyleDecl::new(Condition::Always, StyleProp::ColumnGap(length)),
        ]
        .into(),
        source: "toggle-group-gap".into(),
        group: false,
    }
}

/// The look the group shares with its items.
#[derive(Clone, Copy)]
struct GroupLook {
    variant: Variant,
    size: Size,
    spacing: u8,
    orientation: Orientation,
}

/// A set of toggles that share one selection.
///
/// With `multiple` every item toggles on its own, otherwise at most one item
/// is pressed. A reactive `value` controls the pressed values; a plain list
/// sets the initial ones of an uncontrolled group. `on_change` fires with the
/// next list. `variant` and `size` apply to every item. `spacing` is the gap
/// between items in steps of 4 px, and 0 joins them. `label` names the group
/// for assistive technology, and `class` is reactive.
#[component]
pub fn ToggleGroup(
    #[prop(default)] variant: Variant,
    #[prop(default)] size: Size,
    #[prop(default)] spacing: u8,
    #[prop(default)] orientation: Orientation,
    #[prop(default)] multiple: bool,
    #[prop(default)] value: Prop<Vec<String>>,
    #[prop(default)] disabled: Prop<bool>,
    #[prop(default)] label: Prop<String>,
    class: Prop<Class>,
    on_change: rui::Callback<Vec<String>>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || {
            GroupStyle::new(orientation)
                .merge(gap_class(spacing))
                .merge(user.get())
        }
    };
    provide_context(GroupLook {
        variant,
        size,
        spacing,
        orientation,
    });
    let mut builder = RootProps::builder()
        .multiple(multiple)
        .orientation(match orientation {
            Orientation::Horizontal => roving::Orientation::Horizontal,
            Orientation::Vertical => roving::Orientation::Vertical,
        })
        .disabled(disabled)
        .label(label)
        .class(merged)
        .on_change(move |next: Vec<String>| on_change.call(next))
        .children(children);
    if let Prop::Value(initial) = &value {
        builder = builder.default_value(initial.clone());
    } else {
        builder = builder.value(value);
    }
    Root(builder.build())
}

/// One toggle of a [`ToggleGroup`].
///
/// `value` identifies it in the list of pressed values, `label` names an item
/// without text for assistive technology, and `class` is reactive.
#[component]
pub fn ToggleGroupItem(
    value: String,
    #[prop(default)] disabled: Prop<bool>,
    #[prop(default)] label: Prop<String>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let look =
        use_context::<GroupLook>().expect("ToggleGroupItem must be placed inside ToggleGroup");
    let merged = {
        let user = class;
        move || {
            let style = ToggleStyle::new(look.variant, look.size).merge(ITEM_CLASS);
            let style = if look.spacing == 0 {
                style.merge(joined_class(look.orientation, look.variant))
            } else {
                style
            };
            style.merge(user.get())
        }
    };
    Item(
        ItemProps::builder()
            .value(value)
            .disabled(disabled)
            .label(label)
            .class(merged)
            .children(children)
            .build(),
    )
}

/// A toggle group story with text formats, of which several can be active.
#[story]
pub fn default() -> impl View {
    use rui::icons::{BOLD, ITALIC, UNDERLINE};
    const ICON: Class = tw!("size-4 shrink-0");
    view! {
        <ToggleGroup
            label="Text format"
            variant={Variant::Outline}
            multiple=true
            value={vec![String::from("bold")]}
        >
            <ToggleGroupItem value="bold" label="Bold"><svg src={BOLD.svg()} class={ICON} /></ToggleGroupItem>
            <ToggleGroupItem value="italic" label="Italic"><svg src={ITALIC.svg()} class={ICON} /></ToggleGroupItem>
            <ToggleGroupItem value="underline" label="Underline"><svg src={UNDERLINE.svg()} class={ICON} /></ToggleGroupItem>
        </ToggleGroup>
    }
}

/// A story with joined, spaced, and vertical groups.
#[story]
pub fn variants() -> impl View {
    let items = || {
        view! {
            <>
                <ToggleGroupItem value="day">"Day"</ToggleGroupItem>
                <ToggleGroupItem value="week">"Week"</ToggleGroupItem>
                <ToggleGroupItem value="month">"Month"</ToggleGroupItem>
            </>
        }
    };
    let week = || vec![String::from("week")];
    view! {
        <div class="flex items-center gap-8">
            <div class="flex flex-col gap-4">
                <ToggleGroup label="Joined" value={week()}>{items()}</ToggleGroup>
                <ToggleGroup label="Joined with border" variant={Variant::Outline} value={week()}>
                    {items()}
                </ToggleGroup>
                <ToggleGroup
                    label="Spaced"
                    variant={Variant::Outline}
                    size={Size::Sm}
                    spacing=2
                    value={week()}
                >
                    {items()}
                </ToggleGroup>
            </div>
            <ToggleGroup
                label="Vertical"
                variant={Variant::Outline}
                orientation={Orientation::Vertical}
                value={week()}
            >
                {items()}
            </ToggleGroup>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add toggle-group"}

## Ownership

Copies the component source to `src/ui/toggle_group.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot toggle-group --story default`
- `variants` — `cargo rui screenshot toggle-group --story variants`
