---
title: "Collapsible"
description: "Section that a trigger shows and hides, with its expanded state for assistive technology"
name: "collapsible"
module: "src/ui/collapsible.rs"
group: "Components"
order: 15
categories: ["layout"]
stories: ["default","open"]
---

::component-preview{name="collapsible" story="default"}
```rust
// Collapsible — reference registry component.
//
// Copied into projects by `cargo rui add collapsible`; from then on the code
// belongs to the project. Built on the `collapsible` primitive (`Root`,
// `Trigger`, `Content`), so the click, Enter and Space handling and the
// expanded state for assistive technology come from the primitive. Like in
// shadcn/ui the parts carry no look of their own. `class` is reactive on every
// part. Differences from shadcn/ui:
// - `CollapsibleTrigger` has the focus ring of the other components, because
//   there is no outline of the browser.
// - Content opens and closes without a height animation, because the height
//   cannot be animated.
// - Closed content stays mounted and hidden, so inputs inside keep their text.
//   It takes no focus and is hidden from assistive technology.

use rui::prelude::*;
use rui::primitives::collapsible::{Content, ContentProps, Root, RootProps, Trigger, TriggerProps};

const TRIGGER_CLASS: Class = tw!(
    "rounded-md outline-none transition-shadow focus-visible:ring-[3px] focus-visible:ring-ring/50 motion-reduce:transition-none"
);

/// The root holding the open state.
///
/// A reactive `open` (a signal, memo, prop, or closure) controls the section;
/// a plain boolean sets the initial state of an uncontrolled one.
/// `on_open_change` fires with the requested state, `disabled` blocks the
/// trigger, and `class` is reactive.
#[component]
pub fn Collapsible(
    #[prop(default)] open: Prop<bool>,
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
    on_open_change: rui::Callback<bool>,
    children: rui::Children,
) -> impl View {
    let mut builder = RootProps::builder()
        .disabled(disabled)
        .class(class)
        .on_open_change(move |next: bool| on_open_change.call(next))
        .children(children);
    if let Prop::Value(initial) = &open {
        builder = builder.default_open(*initial);
    } else {
        builder = builder.open(open);
    }
    Root(builder.build())
}

/// The button that shows and hides the content.
///
/// `label` names a trigger without text for assistive technology. With
/// `as_child` its first child element, for example a `Button`, becomes the
/// trigger. `class` is reactive.
#[component]
pub fn CollapsibleTrigger(
    #[prop(default)] label: Prop<String>,
    #[prop(default)] as_child: bool,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || {
            if as_child {
                user.get()
            } else {
                TRIGGER_CLASS.merge(user.get())
            }
        }
    };
    Trigger(
        TriggerProps::builder()
            .label(label)
            .as_child(as_child)
            .class(merged)
            .children(children)
            .build(),
    )
}

/// The section that is visible while the root is open. `class` is reactive.
#[component]
pub fn CollapsibleContent(class: Prop<Class>, children: rui::Children) -> impl View {
    Content(
        ContentProps::builder()
            .class(class)
            .children(children)
            .build(),
    )
}

/// One entry of the story.
const ROW_CLASS: Class = tw!("rounded-md border border-border px-4 py-2 font-mono text-sm");

/// A list that shows its first entry and hides the others.
fn changed_files(open: bool) -> impl View {
    view! {
        <Collapsible open={open} class="flex w-80 flex-col gap-2">
            <div class="flex items-center justify-between gap-4 px-4">
                <span class="text-sm font-semibold">"3 files changed"</span>
                <CollapsibleTrigger
                    label="Show all files"
                    class="flex size-8 items-center justify-center hover:bg-accent hover:text-accent-foreground dark:hover:bg-accent/50"
                >
                    <svg src={rui::icons::CHEVRONS_UP_DOWN.svg()} class="size-4 shrink-0" />
                </CollapsibleTrigger>
            </div>
            <div class={ROW_CLASS}>"src/main.rs"</div>
            <CollapsibleContent class="flex flex-col gap-2">
                <div class={ROW_CLASS}>"src/theme.rs"</div>
                <div class={ROW_CLASS}>"README.md"</div>
            </CollapsibleContent>
        </Collapsible>
    }
}

/// A closed collapsible story.
#[story]
pub fn default() -> impl View {
    changed_files(false)
}

/// An open collapsible story.
#[story]
pub fn open() -> impl View {
    changed_files(true)
}
```
::

## Installation

:cli-command{command="add collapsible"}

## Ownership

Copies the component source to `src/ui/collapsible.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot collapsible --story default`
- `open` — `cargo rui screenshot collapsible --story open`
