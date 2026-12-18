---
title: "Card"
description: "Container card with header, title, description, content, and footer slots"
name: "card"
module: "src/ui/card.rs"
group: "Components"
order: 3
categories: ["layout"]
stories: ["default"]
---

::component-preview{name="card" story="default"}
```rust
// Card — reference registry component.
//
// Copied into projects by `cargo rui add card`; from then on the code
// belongs to the project. Classes follow the shadcn/ui card and use the
// `card` and `card-foreground` tokens added to theme.toml on first use in light and
// dark variants. Borders use the explicit `border` token so they do not
// follow the text color, and `class` is reactive and merges over each slot's
// base style.

use rui::prelude::*;

const CARD_CLASS: Class = tw!("flex flex-col gap-6 rounded-xl border border-border bg-card py-6 text-card-foreground shadow-sm");
const CARD_HEADER_CLASS: Class = tw!("flex flex-col items-start gap-2 px-6");
const CARD_TITLE_CLASS: Class = tw!("font-semibold leading-none");
const CARD_DESCRIPTION_CLASS: Class = tw!("text-sm text-muted-foreground");
const CARD_CONTENT_CLASS: Class = tw!("px-6");
const CARD_FOOTER_CLASS: Class = tw!("flex items-center px-6");

/// A container card using the `card` and `card-foreground` tokens.
#[component]
pub fn Card(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || CARD_CLASS.merge(user.get())
    };
    view! {
        <div class={merged}>
            {children}
        </div>
    }
}

/// The header slot of a card.
#[component]
pub fn CardHeader(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || CARD_HEADER_CLASS.merge(user.get())
    };
    view! {
        <div class={merged}>
            {children}
        </div>
    }
}

/// The title slot of a card.
#[component]
pub fn CardTitle(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || CARD_TITLE_CLASS.merge(user.get())
    };
    view! {
        <h3 class={merged}>
            {children}
        </h3>
    }
}

/// The description slot of a card.
#[component]
pub fn CardDescription(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || CARD_DESCRIPTION_CLASS.merge(user.get())
    };
    view! {
        <p class={merged}>
            {children}
        </p>
    }
}

/// The content slot of a card.
#[component]
pub fn CardContent(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || CARD_CONTENT_CLASS.merge(user.get())
    };
    view! {
        <div class={merged}>
            {children}
        </div>
    }
}

/// The footer slot of a card.
#[component]
pub fn CardFooter(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || CARD_FOOTER_CLASS.merge(user.get())
    };
    view! {
        <div class={merged}>
            {children}
        </div>
    }
}

/// A card story with title, description, content, and footer.
#[story]
pub fn default() -> impl View {
    view! {
        <Card class="w-80">
            <CardHeader>
                <CardTitle>"Create project"</CardTitle>
                <CardDescription>"Deploy your new project in one click."</CardDescription>
            </CardHeader>
            <CardContent class="flex flex-col gap-2">
                <span class="text-sm font-medium">"Name"</span>
                <span class="rounded-md border border-input bg-background px-3 py-2 text-sm text-muted-foreground">"Name of your project"</span>
            </CardContent>
            <CardFooter class="justify-between">
                <span class="rounded-md border border-input bg-background px-3 py-1.5 text-sm font-medium">"Cancel"</span>
                <span class="rounded-md bg-primary px-3 py-1.5 text-sm font-medium text-primary-foreground">"Deploy"</span>
            </CardFooter>
        </Card>
    }
}
```
::

## Installation

:cli-command{command="add card"}

## Ownership

Copies the component source to `src/ui/card.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot card --story default`
