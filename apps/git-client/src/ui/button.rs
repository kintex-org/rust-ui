//! The registry button, copied as `cargo rui add button` would, with a `label`
//! for icon buttons and a `test_id` added.

#![allow(dead_code)]

use rui::prelude::*;
use rui::primitives::pressable::{Pressable, PressableProps};

variants! {
    ButtonStyle {
        base: "inline-flex shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none",
        variant: {
            default: "bg-primary text-primary-foreground hover:bg-primary/90",
            destructive: "bg-destructive text-white hover:bg-destructive/90 focus-visible:ring-destructive/20 dark:bg-destructive/60 dark:focus-visible:ring-destructive/40",
            outline: "border border-border bg-background text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground dark:border-input dark:bg-input/30 dark:hover:bg-input/50",
            secondary: "bg-secondary text-secondary-foreground hover:bg-secondary/80",
            ghost: "hover:bg-accent hover:text-accent-foreground dark:hover:bg-accent/50",
            link: "text-primary hover:underline",
        },
        size: {
            md: "h-9 px-4 py-2",
            xs: "h-6 gap-1 px-2 text-xs",
            sm: "h-8 gap-1.5 px-3",
            lg: "h-10 px-6",
            icon: "size-9",
            icon_xs: "size-6",
            icon_sm: "size-8",
            icon_lg: "size-10",
        },
    }
}

/// A clickable button with `variant`, `size`, and `disabled` axes.
///
/// `variant`, `size`, and `disabled` are props with defaults (`Variant::Default`
/// and `Size::Md`), `class` is a reactive prop merged over the generated style,
/// and `on_press` fires on pointer clicks and keyboard activation.
#[component]
pub fn Button(
    #[prop(default)] variant: Variant,
    #[prop(default)] size: Size,
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
    #[prop(default)] label: Prop<String>,
    #[prop(default)] test_id: String,
    on_press: rui::Callback,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || ButtonStyle::new(variant, size).merge(user.get())
    };
    let mut builder = PressableProps::builder()
        .class(merged)
        .disabled(disabled)
        .label(label)
        .on_press(move || on_press.invoke())
        .children(children);
    if !test_id.is_empty() {
        builder = builder.test_id(test_id);
    }
    Pressable(builder.build())
}
