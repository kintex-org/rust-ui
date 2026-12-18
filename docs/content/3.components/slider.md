---
title: "Slider"
description: "Horizontal shadcn slider with track, active range, and keyboard/pointer dragging"
name: "slider"
module: "src/ui/slider.rs"
group: "Form Controls"
order: 6
categories: ["form"]
stories: ["default"]
---

::component-preview{name="slider" story="default"}
```rust
// Slider — reference registry component.
//
// Copied into projects by `cargo rui add slider`; from then on the code
// belongs to the project. Built on the `slider` primitive (`Root`, `Track`,
// `Range`, `Thumb`), so pointer dragging, track jumping, keyboard stepping
// (arrows, PageUp/PageDown, Home/End), and `slider` ARIA semantics come from
// the primitive. Classes follow the shadcn/ui slider, with the thumb nested inside the
// track so it stays vertically centered on the track. `class` is reactive.

use rui::prelude::*;
use rui::primitives::slider::{
    Range, RangeProps, Root, RootProps, Thumb, ThumbProps, Track, TrackProps,
};

pub use rui::primitives::slider::SliderValue;

const ROOT_CLASS: Class = tw!("relative flex min-h-4 w-full select-none items-center data-[disabled=true]:opacity-50");
const TRACK_CLASS: Class = tw!("relative h-1.5 w-full grow rounded-full bg-muted");
const RANGE_CLASS: Class = tw!("h-full rounded-full bg-primary");
const THUMB_CLASS: Class = tw!("block size-4 shrink-0 rounded-full border border-primary bg-white shadow-sm ring-ring/50 transition-[color,box-shadow] hover:ring-4 focus-visible:outline-none focus-visible:ring-4 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none");

/// A shadcn-styled horizontal slider supporting single values and two-thumb ranges.
///
/// A reactive `value` controls the slider; a plain [`SliderValue`] sets the
/// initial value of an uncontrolled slider. `min`, `max`, and `step` default
/// to `0.0`, `100.0`, and `1.0`. `label` names the primary thumb for
/// assistive technology, and `class` is reactive.
#[component]
pub fn Slider(
    #[prop(default = SliderValue::Single(50.0))] value: Prop<SliderValue>,
    #[prop(default = 0.0)] min: f64,
    #[prop(default = 100.0)] max: f64,
    #[prop(default = 1.0)] step: f64,
    #[prop(default)] disabled: Prop<bool>,
    #[prop(default)] label: String,
    class: Prop<Class>,
    on_change: rui::Callback<SliderValue>,
) -> impl View {
    let merged = {
        let user = class;
        move || ROOT_CLASS.merge(user.get())
    };
    let thumb_count = value.with_untracked(|v| v.thumb_count());
    let mut builder = RootProps::builder()
        .min(min)
        .max(max)
        .step(step)
        .disabled(disabled)
        .class(merged)
        .on_change(move |next: SliderValue| on_change.call(next));
    if let Prop::Value(initial) = &value {
        builder = builder.default_value(*initial);
    } else {
        builder = builder.value(value.clone());
    }

    let mut track_children =
        rui::Children::new().child(Range(RangeProps::builder().class(RANGE_CLASS).build()));
    for index in 0..thumb_count {
        let mut thumb = ThumbProps::builder().index(index).class(THUMB_CLASS);
        if !label.is_empty() {
            let name = if thumb_count == 1 {
                label.clone()
            } else if index == 0 {
                format!("{label} minimum")
            } else {
                format!("{label} maximum")
            };
            thumb = thumb.label(name);
        }
        track_children = track_children.child(Thumb(thumb.build()));
    }

    let track = Track(
        TrackProps::builder()
            .class(TRACK_CLASS)
            .children(track_children)
            .build(),
    );
    Root(builder.children(rui::Children::new().child(track)).build())
}

/// A slider story showing a live volume percentage readout.
#[story]
pub fn default() -> impl View {
    let value = signal(SliderValue::Single(40.0));
    view! {
        <div class="flex w-72 flex-col gap-2.5">
            <div class="flex items-center justify-between text-sm">
                <span class="font-medium">"Volume"</span>
                <span class="font-mono text-xs text-muted-foreground">
                    {move || format!("{} %", value.get().thumb(0))}
                </span>
            </div>
            <Slider
                label="Volume"
                value={value}
                on:change={move |next: SliderValue| value.set(next)}
            />
        </div>
    }
}
```
::

## Installation

:cli-command{command="add slider"}

## Ownership

Copies the component source to `src/ui/slider.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot slider --story default`
