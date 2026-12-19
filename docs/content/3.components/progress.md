---
title: "Progress"
description: "Progress bar with a reactive value and an indeterminate state"
name: "progress"
module: "src/ui/progress.rs"
group: "Components"
order: 10
categories: ["feedback"]
stories: ["default","indeterminate"]
---

::component-preview{name="progress" story="default"}
```rust
// Progress — reference registry component.
//
// Copied into projects by `cargo rui add progress`; from then on the code
// belongs to the project. Classes follow the shadcn/ui progress: the
// indicator fills the track and moves in from the left. `class` is reactive
// and merges over the track style. Differences from shadcn/ui:
// - `indeterminate` shows a segment that travels along the track. shadcn/ui
//   has no such state and draws a missing value as 0. With reduced motion the
//   segment rests in the middle, so it does not read as a value.
// - A value that is not a finite number also counts as indeterminate, finite
//   values are limited to `0..=max`, and an invalid `max` falls back to 100.

use rui::prelude::*;
use rui::style::{ThemeKeyframeStop, ThemeKeyframeTransform, ThemeKeyframes};
use rui::{Animation, Easing, Length, StyleDecl};

const TRACK_CLASS: Class = tw!("relative h-2 w-full overflow-hidden rounded-full bg-primary/20");
const INDICATOR_CLASS: Class =
    tw!("h-full w-full flex-1 bg-primary transition-all motion-reduce:transition-none");
const SEGMENT_CLASS: Class =
    tw!("h-full w-2/5 rounded-full bg-primary translate-x-[75%] motion-reduce:animate-none");

/// Travel of the indeterminate segment, in percent of its own width.
const TRAVEL: ThemeKeyframes = ThemeKeyframes::new(&[
    ThemeKeyframeStop {
        transform: Some(ThemeKeyframeTransform {
            translate_x: Length::Percent(-100.0),
            ..ThemeKeyframeTransform::IDENTITY
        }),
        ..ThemeKeyframeStop::new(0.0)
    },
    ThemeKeyframeStop {
        transform: Some(ThemeKeyframeTransform {
            translate_x: Length::Percent(250.0),
            ..ThemeKeyframeTransform::IDENTITY
        }),
        ..ThemeKeyframeStop::new(1.0)
    },
]);

/// Animation that moves the indeterminate segment along the track.
const TRAVEL_DECLS: &[StyleDecl] = &[StyleDecl::new(
    Condition::Always,
    StyleProp::AnimationWithKeyframes(
        Animation {
            name: "progress-travel",
            duration_ms: 1500.0,
            delay_ms: 0.0,
            easing: Easing::EaseInOut,
            iterations: f32::INFINITY,
        },
        TRAVEL,
    ),
)];

/// Returns `max` if it is a usable upper bound and 100 otherwise.
fn valid_max(max: f64) -> f64 {
    if max.is_finite() && max > 0.0 {
        max
    } else {
        100.0
    }
}

/// Limits `value` to `0..=max`, or returns `None` if it is not a finite number.
fn valid_value(value: f64, max: f64) -> Option<f64> {
    value.is_finite().then(|| value.clamp(0.0, max))
}

/// Shifts the full-width indicator so that `percent` of the track is filled.
fn indicator_class(percent: f64) -> Class {
    Class {
        decls: vec![StyleDecl::new(
            Condition::Always,
            StyleProp::TranslateX(Length::Percent((percent - 100.0) as f32)),
        )]
        .into(),
        source: "progress-value".into(),
        group: false,
    }
}

/// A horizontal progress bar with role `progressbar`.
///
/// `value` runs from 0 to `max` (default 100). `indeterminate` shows activity
/// without a value. All three are reactive. `label` names the bar for
/// assistive technology.
#[component]
pub fn Progress(
    #[prop(default = 0.0)] value: Prop<f64>,
    #[prop(default = 100.0)] max: Prop<f64>,
    #[prop(default)] indeterminate: Prop<bool>,
    #[prop(default)] label: Prop<String>,
    class: Prop<Class>,
) -> impl View {
    let max = memo(move || valid_max(max.get()));
    let current = memo(move || {
        if indeterminate.get() {
            None
        } else {
            valid_value(value.get(), max.get())
        }
    });
    let merged = {
        let user = class;
        move || TRACK_CLASS.merge(user.get())
    };
    let indicator = move || match current.get() {
        Some(value) => INDICATOR_CLASS.merge(indicator_class(value / max.get() * 100.0)),
        None => Class::from_static("progress-travel", TRAVEL_DECLS).merge(SEGMENT_CLASS),
    };
    let state = move || match current.get() {
        None => "indeterminate",
        Some(value) if value >= max.get() => "complete",
        Some(_) => "loading",
    };
    view! {
        <div
            class={merged}
            role="progressbar"
            label={label}
            aria-valuemin="0"
            aria-valuemax={move || max.get().to_string()}
            aria-valuenow={move || current.get().map(|value| value.to_string())}
            data-state={state}
        >
            <div class={indicator} />
        </div>
    }
}

/// A progress story with a labeled value.
#[story]
pub fn default() -> impl View {
    view! {
        <div class="flex w-80 flex-col gap-2">
            <div class="flex items-center justify-between text-sm">
                <span class="font-medium">"Uploading files"</span>
                <span class="text-muted-foreground">"66 %"</span>
            </div>
            <Progress label="Uploading files" value=66.0 />
        </div>
    }
}

/// A progress story without a known value.
#[story]
pub fn indeterminate() -> impl View {
    view! {
        <div class="flex w-80 flex-col gap-2">
            <span class="text-sm font-medium">"Connecting"</span>
            <Progress label="Connecting" indeterminate=true />
        </div>
    }
}
```
::

## Installation

:cli-command{command="add progress"}

## Ownership

Copies the component source to `src/ui/progress.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot progress --story default`
- `indeterminate` — `cargo rui screenshot progress --story indeterminate`
