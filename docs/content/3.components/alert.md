---
title: "Alert"
description: "Alert message with default and destructive variants, icon, title, and description"
name: "alert"
module: "src/ui/alert.rs"
group: "Components"
order: 11
categories: ["feedback"]
stories: ["default"]
---

::component-preview{name="alert" story="default"}
```rust
// Alert — reference registry component.
//
// Copied into projects by `cargo rui add alert`; from then on the code
// belongs to the project. Classes follow the shadcn/ui alert. The border uses
// the explicit `border` token, and `class` is reactive and merges over each
// part's base style. Differences from shadcn/ui:
// - The icon is the `icon` prop with SVG markup instead of an `svg` child,
//   because the layout cannot depend on the children (`has-[>svg]:`).
// - `AlertDescription` reads the variant from the surrounding `Alert`.
// - Paragraphs inside the description set `leading-relaxed` themselves.

use rui::prelude::*;

variants! {
    AlertStyle {
        base: "relative grid w-full grid-cols-[0px_1fr] items-start gap-y-0.5 rounded-lg border border-border px-4 py-3 text-sm",
        variant: {
            default: "bg-card text-card-foreground",
            destructive: "bg-card text-destructive",
        },
    }
}

const WITH_ICON_CLASS: Class = tw!("grid-cols-[1rem_1fr] gap-x-3");
const ICON_CLASS: Class = tw!("col-start-1 size-4 translate-y-0.5");
const TITLE_CLASS: Class = tw!("col-start-2 line-clamp-1 min-h-4 font-medium tracking-tight");
const DESCRIPTION_CLASS: Class =
    tw!("col-start-2 grid justify-items-start gap-1 text-sm text-muted-foreground");
const DESTRUCTIVE_DESCRIPTION_CLASS: Class = tw!("text-destructive/90");

/// Variant of the surrounding alert for its parts.
#[derive(Clone, Copy)]
struct AlertContext {
    variant: Variant,
}

/// A message with role `alert`, announced when it appears.
///
/// `icon` takes SVG markup and reserves a column in front of the text; an
/// empty string removes both.
#[component]
pub fn Alert(
    #[prop(default)] variant: Variant,
    #[prop(default)] icon: Prop<String>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    provide_context(AlertContext { variant });
    let has_icon = {
        let icon = icon.clone();
        memo(move || !icon.get().is_empty())
    };
    let merged = {
        let user = class;
        move || {
            let base = AlertStyle::new(variant);
            let base = if has_icon.get() {
                base.merge(WITH_ICON_CLASS)
            } else {
                base
            };
            base.merge(user.get())
        }
    };
    view! {
        <div class={merged} role="alert">
            <Show when={has_icon}>
                <svg src={icon.clone()} class={ICON_CLASS} />
            </Show>
            {children}
        </div>
    }
}

/// The title of an alert, limited to one line.
#[component]
pub fn AlertTitle(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || TITLE_CLASS.merge(user.get())
    };
    view! {
        <div class={merged}>{children}</div>
    }
}

/// The description of an alert, colored by the variant of the alert.
#[component]
pub fn AlertDescription(class: Prop<Class>, children: rui::Children) -> impl View {
    let destructive = use_context::<AlertContext>()
        .is_some_and(|context| matches!(context.variant, Variant::Destructive));
    let merged = {
        let user = class;
        move || {
            let base = if destructive {
                DESCRIPTION_CLASS.merge(DESTRUCTIVE_DESCRIPTION_CLASS)
            } else {
                DESCRIPTION_CLASS
            };
            base.merge(user.get())
        }
    };
    view! {
        <div class={merged}>{children}</div>
    }
}

/// Check mark in a circle for the story.
const SUCCESS_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><circle cx=\"12\" cy=\"12\" r=\"10\"/><path d=\"m9 12 2 2 4-4\"/></svg>";

/// Exclamation mark in a circle for the story.
const ERROR_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><circle cx=\"12\" cy=\"12\" r=\"10\"/><path d=\"M12 8v4\"/><path d=\"M12 16h.01\"/></svg>";

/// An alert story with both variants, with and without an icon.
#[story]
pub fn default() -> impl View {
    view! {
        <div class="flex w-full max-w-lg flex-col gap-4">
            <Alert icon={SUCCESS_SVG}>
                <AlertTitle>"Your changes have been saved"</AlertTitle>
                <AlertDescription>"The new settings apply to every open window."</AlertDescription>
            </Alert>
            <Alert>
                <AlertTitle>"A new version is available"</AlertTitle>
                <AlertDescription>"Restart the app to install it."</AlertDescription>
            </Alert>
            <Alert variant={Variant::Destructive} icon={ERROR_SVG}>
                <AlertTitle>"Unable to process your payment"</AlertTitle>
                <AlertDescription>"Check your card details and try again."</AlertDescription>
            </Alert>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add alert"}

## Ownership

Copies the component source to `src/ui/alert.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot alert --story default`
