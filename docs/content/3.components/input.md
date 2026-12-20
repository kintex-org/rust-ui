---
title: "Input"
description: "Text input with placeholder, bound value, password, length limit, read-only, disabled, and invalid states"
name: "input"
module: "src/ui/input.rs"
group: "Form Controls"
order: 1
categories: ["form"]
stories: ["default"]
---

::component-preview{name="input" story="default"}
```rust
// Input — reference registry component.
//
// Copied into projects by `cargo rui add input`; from then on the code
// belongs to the project. Built on the `TextInput` primitive for cursor,
// selection, undo, and clipboard behavior. Classes follow the shadcn/ui
// input; `class` is reactive and merges over the base style. The
// `invalid` prop exposes `aria-invalid`/`data-invalid` and switches the
// border and focus ring to the destructive token. `overflow-hidden` clips text
// and placeholders to the field like a native input; the focus ring is painted
// outside the clip and the caret stays inside the padding box.

use rui::prelude::*;
use rui::primitives::text_input::{TextInput, TextInputProps};

const INPUT_CLASS: Class = tw!("flex h-9 w-full py-1 min-w-0 overflow-hidden rounded-md border border-input bg-transparent px-3 text-sm text-foreground shadow-xs transition-[color,box-shadow] outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-50 data-[invalid=true]:border-destructive data-[invalid=true]:ring-destructive/20 dark:data-[invalid=true]:ring-destructive/40 dark:bg-input/30 motion-reduce:transition-none");

/// A single-line text input with placeholder, bound value, disabled and
/// invalid states, and an accessible label.
///
/// A reactive `value` (a signal, memo, prop, or closure) controls the text;
/// a plain string acts as the initial value of an uncontrolled field.
/// `on_change` fires with the edited text, `label` names the field for
/// assistive technology, and `class` is reactive. `password` obscures the text,
/// `readonly` keeps the field focusable without edits, and `max_length` limits
/// the text in characters.
#[component]
pub fn Input(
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
    let mut builder = TextInputProps::builder()
        .placeholder(placeholder)
        .disabled(disabled)
        .invalid(invalid)
        .readonly(readonly)
        .password(password)
        .label(label)
        .class(merged)
        .on_change(move |text: String| on_change.call(text));
    if let Some(max_length) = max_length {
        builder = builder.max_length(max_length);
    }
    if let Prop::Value(initial) = &value {
        builder = builder.default_value(initial.clone());
    } else {
        builder = builder.value(value.clone());
    }
    TextInput(builder.build())
}

/// An input story with a bound value and placeholder.
#[story]
pub fn default() -> impl View {
    let value = signal(String::new());
    let write = value;
    view! {
        <div class="w-72">
            <Input
                label="Email"
                placeholder="email@example.com"
                value={value}
                on:change={move |text: String| write.set(text)}
            />
        </div>
    }
}
```
::

## Installation

:cli-command{command="add input"}

## Ownership

Copies the component source to `src/ui/input.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot input --story default`
