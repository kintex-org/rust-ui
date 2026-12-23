---
title: "Combobox"
description: "Searchable combobox with text field, chevron button, filtered list, empty message, and selection checkmark"
name: "combobox"
module: "src/ui/combobox.rs"
group: "Form Controls"
order: 8
categories: ["form","overlay"]
stories: ["default"]
---

::component-preview{name="combobox" story="default"}
```rust
// Combobox — reference registry component.
//
// Copied into projects by `cargo rui add combobox`; from then on the code
// belongs to the project. Built on the `combobox` primitive (`Root`, `Anchor`,
// `Input`, `Trigger`, `Content`, `Empty`, `Item`), so text editing,
// type-to-filter, arrow navigation, Enter to commit, and Escape to dismiss come
// from the primitive. Classes follow the shadcn/ui combobox: a text field with a
// chevron button, a list as wide as the field, and a checkmark beside the
// selected option. `class` is reactive on every part.

use rui::prelude::*;
use rui::primitives::combobox::{
    Anchor, Content, ContentProps, Empty, Input, InputProps, Item, ItemProps, PartProps, Root,
    RootProps, Trigger,
};

/// Checkmark icon; the stroke follows the text color.
const CHECK_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M20 6 9 17l-5-5\"/></svg>";

/// Chevron icon of the button that opens the list.
const CHEVRON_DOWN_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"m6 9 6 6 6-6\"/></svg>";

const FIELD_CLASS: Class = tw!(
    "relative flex h-9 w-full min-w-0 items-center rounded-md border border-input shadow-xs transition-[color,box-shadow] dark:bg-input/30 data-[focused=true]:border-ring data-[focused=true]:ring-[3px] data-[focused=true]:ring-ring/50 data-[disabled=true]:opacity-50 motion-reduce:transition-none"
);
const INPUT_CLASS: Class = tw!(
    "h-full min-w-0 flex-1 bg-transparent py-1 pl-3 pr-2 text-sm text-foreground outline-none disabled:pointer-events-none disabled:cursor-not-allowed"
);
const TRIGGER_CLASS: Class = tw!(
    "mr-[5px] inline-flex size-6 shrink-0 select-none items-center justify-center rounded-[5px] text-muted-foreground transition-all hover:bg-accent hover:text-accent-foreground dark:hover:bg-accent/50 disabled:pointer-events-none motion-reduce:transition-none"
);
const CONTENT_CLASS: Class = tw!(
    "z-50 max-h-96 overflow-x-hidden overflow-y-auto rounded-md bg-popover p-1 text-popover-foreground shadow-md ring-1 ring-foreground/10 duration-100 data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=closed]:zoom-out-95 data-[side=bottom]:slide-in-from-top-2 data-[side=left]:slide-in-from-right-2 data-[side=right]:slide-in-from-left-2 data-[side=top]:slide-in-from-bottom-2 motion-reduce:animate-none"
);
const ITEM_CLASS: Class = tw!(
    "relative flex w-full cursor-default select-none items-center gap-2 rounded-sm py-1.5 pl-2 pr-8 text-sm outline-none data-[highlighted=true]:bg-accent data-[highlighted=true]:text-accent-foreground data-[disabled=true]:pointer-events-none data-[disabled=true]:opacity-50"
);
const INDICATOR_CLASS: Class =
    tw!("pointer-events-none absolute right-2 flex size-4 items-center justify-center");
const EMPTY_CLASS: Class =
    tw!("flex w-full justify-center py-2 text-center text-sm text-muted-foreground");

/// The current text shared from [`Combobox`] to [`ComboboxItem`]. It is the
/// same value the primitive compares against each option label for
/// `aria-selected`, so the checkmark and `aria-selected` always agree.
#[derive(Clone)]
struct ComboboxState {
    value: Prop<String>,
}

/// The combobox root holding the typed query, open state, and selection.
#[component]
pub fn Combobox(
    #[prop(default)] value: Prop<String>,
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
    on_value_change: rui::Callback<String>,
    on_select: rui::Callback<String>,
    children: rui::Children,
) -> impl View {
    let mut builder = RootProps::builder()
        .disabled(disabled)
        .on_select(move |chosen: String| on_select.call(chosen))
        .class(class)
        .children(children);
    let state = match value {
        // Uncontrolled: the primitive keeps its own value and reports every
        // edit and commit through `on_value_change`; the mirror follows it.
        Prop::Value(initial) => {
            let current = signal(initial.clone());
            let mirror = current;
            builder = builder
                .default_value(initial)
                .on_value_change(move |next: String| {
                    mirror.set(next.clone());
                    on_value_change.call(next);
                });
            ComboboxState {
                value: Prop::signal(current),
            }
        }
        // Controlled: the primitive reads the prop itself, so the items read
        // the same prop.
        value => {
            builder = builder
                .value(value.clone())
                .on_value_change(move |next: String| on_value_change.call(next));
            ComboboxState { value }
        }
    };
    provide_context(state);
    Root(builder.build())
}

/// The text field with the button that opens the list.
///
/// `label` names the field for assistive technology, `placeholder` shows while
/// it is empty, and `class` is reactive and merges over the frame style.
#[component]
pub fn ComboboxInput(
    #[prop(default)] label: String,
    #[prop(default)] placeholder: String,
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
) -> impl View {
    let merged = {
        let user = class;
        move || FIELD_CLASS.merge(user.get())
    };
    let mut input = InputProps::builder()
        .editor(true)
        .disabled(disabled)
        .class(INPUT_CLASS);
    if !label.is_empty() {
        input = input.label(label);
    }
    if !placeholder.is_empty() {
        input = input.placeholder(placeholder);
    }
    let chevron = view! { <svg src={CHEVRON_DOWN_SVG} class="pointer-events-none size-4" /> };
    let trigger = PartProps::builder()
        .label("Show options")
        .class(TRIGGER_CLASS)
        .children(rui::Children::new().child(chevron));
    Anchor(
        PartProps::builder()
            .class(merged)
            .children(
                rui::Children::new()
                    .child(Input(input.build()))
                    .child(Trigger(trigger.build())),
            )
            .build(),
    )
}

/// The floating filtered listbox panel.
#[component]
pub fn ComboboxContent(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || CONTENT_CLASS.merge(user.get())
    };
    Content(
        ContentProps::builder()
            .offset(6.0)
            .class(merged)
            .children(children)
            .build(),
    )
}

/// The message shown inside the list while no option matches the typed text.
#[component]
pub fn ComboboxEmpty(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || EMPTY_CLASS.merge(user.get())
    };
    Empty(
        PartProps::builder()
            .class(merged)
            .children(children)
            .build(),
    )
}

/// One filterable option inside [`ComboboxContent`] with a selection checkmark.
#[component]
pub fn ComboboxItem(
    value: String,
    #[prop(default)] label: String,
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let state =
        use_context::<ComboboxState>().expect("ComboboxItem must be placed inside Combobox");
    let merged = {
        let user = class;
        move || ITEM_CLASS.merge(user.get())
    };
    let text = if label.is_empty() {
        value.clone()
    } else {
        label.clone()
    };
    let is_selected = {
        let value = state.value;
        let text = text.clone();
        Prop::closure(move || value.get() == text)
    };
    let indicator = view! {
        <span class={INDICATOR_CLASS}>
            <Show when={is_selected}>
                <svg src={CHECK_SVG} class="size-4" />
            </Show>
        </span>
    };
    let mut body = rui::Children::new().child(indicator);
    if children.is_empty() {
        body = body.child(rui::text(text));
    } else {
        body = body.child(children);
    }
    let mut builder = ItemProps::builder()
        .value(value)
        .disabled(disabled)
        .class(merged)
        .children(body);
    if !label.is_empty() {
        builder = builder.label(label);
    }
    Item(builder.build())
}

/// A combobox story filtering a list of cities.
#[story]
pub fn default() -> impl View {
    view! {
        <div class="w-60">
            <Combobox>
                <ComboboxInput label="City" placeholder="Select city..." />
                <ComboboxContent>
                    <ComboboxEmpty>"No city found."</ComboboxEmpty>
                    <ComboboxItem value="berlin" label="Berlin" />
                    <ComboboxItem value="bremen" label="Bremen" />
                    <ComboboxItem value="hamburg" label="Hamburg" />
                    <ComboboxItem value="leipzig" label="Leipzig" />
                    <ComboboxItem value="munich" label="Munich" />
                </ComboboxContent>
            </Combobox>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add combobox"}

## Ownership

Copies the component source to `src/ui/combobox.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot combobox --story default`
