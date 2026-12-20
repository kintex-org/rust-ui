---
title: "Kbd"
description: "Keyboard key label with a group for key combinations"
name: "kbd"
module: "src/ui/kbd.rs"
group: "Components"
order: 7
categories: ["display"]
stories: ["default"]
---

::component-preview{name="kbd" story="default"}
```rust
// Kbd — reference registry component.
//
// Copied into projects by `cargo rui add kbd`; from then on the code
// belongs to the project. Classes follow the shadcn/ui kbd. `class` is
// reactive and merges over the base style. Differences from shadcn/ui:
// - Icons inside a key carry their own size (`size-3`), because selectors on
//   children do not exist.
// - Inside a tooltip, pass
//   `class="bg-background/20 text-background dark:bg-background/10 dark:text-background"`;
//   the label cannot detect the surrounding tooltip.
// - In the light theme the label is `text-foreground/60` instead of
//   `text-muted-foreground`, which falls below 4.5:1 on `muted`.

use rui::prelude::*;

const KBD_CLASS: Class = tw!("pointer-events-none inline-flex h-5 w-fit min-w-5 select-none items-center justify-center gap-1 rounded-sm bg-muted px-1 font-sans text-xs font-medium text-foreground/60 dark:text-muted-foreground");
const KBD_GROUP_CLASS: Class = tw!("inline-flex items-center gap-1");

/// A label showing one keyboard key or shortcut.
///
/// With a `shortcut`, it shows the platform-aware label and exposes the spoken
/// label to assistive technology; without one it shows `children`. It
/// registers no shortcut.
#[component]
pub fn Kbd(
    #[prop(default)] shortcut: Option<Shortcut>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || KBD_CLASS.merge(user.get())
    };
    let mut body = children;
    let mut spoken = None;
    if body.is_empty()
        && let Some(shortcut) = shortcut
    {
        spoken = Some(shortcut.spoken_label());
        body = body.child(rui::text(shortcut.label()));
    }
    let mut kbd = view! {
        <span class={merged}>{body}</span>
    };
    if let Some(spoken) = spoken {
        kbd = kbd.label(spoken);
    }
    kbd
}

/// A row of keys that belong to one shortcut.
///
/// With a `shortcut`, each platform-aware part gets its own [`Kbd`]; without
/// one it shows `children`. The spoken label names the group.
#[component]
pub fn KbdGroup(
    #[prop(default)] shortcut: Option<Shortcut>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || KBD_GROUP_CLASS.merge(user.get())
    };
    let mut body = children;
    let mut spoken = None;
    if body.is_empty()
        && let Some(shortcut) = shortcut
    {
        spoken = Some(shortcut.spoken_label());
        for part in shortcut.parts() {
            body = body.child(Kbd(
                KbdProps::builder()
                    .class(Prop::Value(Class::EMPTY))
                    .children(rui::Children::new().child(rui::text(part)))
                    .build(),
            ));
        }
    }
    let mut group = view! {
        <span class={merged}>{body}</span>
    };
    if let Some(spoken) = spoken {
        group = group.label(spoken);
    }
    group
}

/// A kbd story with a whole shortcut and one rendered as separate keys.
#[story]
pub fn default() -> impl View {
    let shortcut = Shortcut::parse("CmdOrCtrl+Shift+K").expect("valid shortcut");
    view! {
        <div class="flex flex-col items-center gap-4">
            <Kbd shortcut={shortcut} />
            <KbdGroup shortcut={shortcut} />
        </div>
    }
}
```
::

## Installation

:cli-command{command="add kbd"}

## Ownership

Copies the component source to `src/ui/kbd.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot kbd --story default`
