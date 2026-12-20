---
title: "Checkbox"
description: "Tri-state checkbox with shadcn styling, checkmark indicator, and keyboard support"
name: "checkbox"
module: "src/ui/checkbox.rs"
group: "Form Controls"
order: 3
categories: ["form"]
stories: ["default"]
---

::component-preview{name="checkbox" story="default"}
```rust
// Checkbox — reference registry component.
//
// Copied into projects by `cargo rui add checkbox`; from then on the code
// belongs to the project. Built on the `checkbox` primitive (`Root` and
// `Indicator`), so click and Space toggling, tri-state (`checked`,
// `unchecked`, `indeterminate`), disabled handling, and the accessible
// `checkbox` role come from the primitive. Classes follow the shadcn/ui
// checkbox. `class` is reactive.

use rui::prelude::*;
use rui::primitives::checkbox::{Indicator, IndicatorProps, Root, RootProps};

pub use rui::primitives::checkbox::CheckState;

/// Checkmark icon; the stroke follows the text color.
const CHECK_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M20 6 9 17l-5-5\"/></svg>";

/// Dash icon of the indeterminate state.
const MINUS_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M5 12h14\"/></svg>";

const CHECKBOX_CLASS: Class = tw!("inline-flex size-4 shrink-0 items-center justify-center rounded-[4px] border border-input shadow-xs transition-shadow outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50 dark:bg-input/30 data-[invalid=true]:border-destructive data-[invalid=true]:ring-destructive/20 dark:data-[invalid=true]:ring-destructive/40 data-[state=checked]:border-primary data-[state=checked]:bg-primary data-[state=checked]:text-primary-foreground dark:data-[state=checked]:bg-primary data-[state=indeterminate]:border-primary data-[state=indeterminate]:bg-primary data-[state=indeterminate]:text-primary-foreground dark:data-[state=indeterminate]:bg-primary motion-reduce:transition-none");
const INDICATOR_CLASS: Class = tw!("flex items-center justify-center");

/// A shadcn-styled checkbox supporting checked, unchecked, and indeterminate states.
///
/// A reactive `checked` prop controls the state; a plain [`CheckState`] sets
/// the initial state of an uncontrolled checkbox. `on_change` fires with the
/// next state, `label` names the checkbox for assistive technology, and
/// `class` is reactive.
#[component]
pub fn Checkbox(
    #[prop(default)] checked: Prop<CheckState>,
    #[prop(default)] disabled: Prop<bool>,
    #[prop(default)] label: Prop<String>,
    class: Prop<Class>,
    on_change: rui::Callback<CheckState>,
) -> impl View {
    let merged = {
        let user = class;
        move || CHECKBOX_CLASS.merge(user.get())
    };
    let mut builder = RootProps::builder()
        .disabled(disabled)
        .label(label)
        .class(merged);
    let display: Prop<CheckState> = match &checked {
        Prop::Value(initial) => {
            let mirror = signal(*initial);
            let write = mirror;
            let forward = on_change.clone();
            builder = builder
                .default_checked(*initial)
                .on_change(move |next: CheckState| {
                    write.set(next);
                    forward.call(next);
                });
            write.into_prop()
        }
        _ => {
            let forward = on_change.clone();
            builder = builder
                .checked(checked.clone())
                .on_change(move |next: CheckState| forward.call(next));
            checked.clone()
        }
    };
    let is_checked = {
        let display = display.clone();
        Prop::closure(move || display.get() == CheckState::Checked)
    };
    let is_indeterminate = {
        let display = display.clone();
        Prop::closure(move || display.get() == CheckState::Indeterminate)
    };
    let indicator = Indicator(
        IndicatorProps::builder()
            .class(INDICATOR_CLASS)
            .children(rui::Children::new().child(view! {
                <>
                    <Show when={is_checked}>
                        <svg src={CHECK_SVG} class="size-3.5" />
                    </Show>
                    <Show when={is_indeterminate}>
                        <svg src={MINUS_SVG} class="size-3.5" />
                    </Show>
                </>
            }))
            .build(),
    );
    Root(
        builder
            .children(rui::Children::new().child(indicator))
            .build(),
    )
}

/// A checkbox story with an accessible label and description.
#[story]
pub fn default() -> impl View {
    let accepted = signal(CheckState::Checked);
    view! {
        <div class="flex items-start gap-3">
            <Checkbox
                label="Accept terms and conditions"
                checked={accepted}
                on:change={move |next: CheckState| accepted.set(next)}
            />
            <div class="flex flex-col gap-1">
                <span class="text-sm font-medium leading-none">"Accept terms and conditions"</span>
                <span class="text-xs text-muted-foreground">
                    "You agree to our terms of service and privacy policy."
                </span>
            </div>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add checkbox"}

## Ownership

Copies the component source to `src/ui/checkbox.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot checkbox --story default`
