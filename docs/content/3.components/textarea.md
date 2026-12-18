---
title: "Textarea"
description: "Multi-line text area with shadcn styling, placeholder, disabled, and invalid states"
name: "textarea"
module: "src/ui/textarea.rs"
group: "Form Controls"
order: 2
categories: ["form"]
stories: ["default"]
---

::component-preview{name="textarea" story="default"}
```rust
// Textarea — reference registry component.
//
// Copied into projects by `cargo rui add textarea`; from then on the code
// belongs to the project. Built on the `TextArea` primitive for multi-line
// editing, cursor movement, selection, undo, and clipboard handling. Classes
// follow the shadcn/ui textarea; `class` is reactive and
// merges over the base style.

use rui::prelude::*;
use rui::primitives::text_area::{TextArea, TextAreaProps};

const TEXTAREA_CLASS: Class = tw!("flex min-h-16 w-full py-2 min-w-0 rounded-md border border-input bg-transparent px-3 text-sm text-foreground shadow-xs transition-[color,box-shadow] outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50 data-[invalid=true]:border-destructive data-[invalid=true]:ring-destructive/20 dark:data-[invalid=true]:ring-destructive/40 dark:bg-input/30 motion-reduce:transition-none");

/// A multi-line text area with placeholder, bound value, disabled and invalid
/// states, and an accessible label.
///
/// A reactive `value` controls the text; a plain string acts as the initial
/// value of an uncontrolled field. `on_change` fires on edits, `on_submit`
/// fires on Ctrl+Enter / Cmd+Enter, and `class` is reactive.
#[component]
pub fn Textarea(
    #[prop(default)] value: Prop<String>,
    #[prop(default)] placeholder: Prop<String>,
    #[prop(default)] disabled: Prop<bool>,
    #[prop(default)] invalid: Prop<bool>,
    #[prop(default)] label: Prop<String>,
    class: Prop<Class>,
    on_change: rui::Callback<String>,
    on_submit: rui::Callback,
) -> impl View {
    let merged = {
        let user = class;
        move || TEXTAREA_CLASS.merge(user.get())
    };
    let mut builder = TextAreaProps::builder()
        .placeholder(placeholder)
        .disabled(disabled)
        .invalid(invalid)
        .label(label)
        .class(merged)
        .on_change(move |text: String| on_change.call(text))
        .on_submit(move || on_submit.invoke());
    if let Prop::Value(initial) = &value {
        builder = builder.default_value(initial.clone());
    } else {
        builder = builder.value(value.clone());
    }
    TextArea(builder.build())
}

/// A textarea story with label and helper text.
#[story]
pub fn default() -> impl View {
    let message = signal(String::new());
    view! {
        <div class="flex w-80 flex-col gap-1.5">
            <span class="text-sm font-medium leading-none">"Your message"</span>
            <Textarea
                label="Your message"
                placeholder="Type your message here."
                value={message}
                class="h-24"
                on:change={move |text: String| message.set(text)}
            />
            <span class="text-xs text-muted-foreground">
                "Press Enter for a new line."
            </span>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add textarea"}

## Ownership

Copies the component source to `src/ui/textarea.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot textarea --story default`
