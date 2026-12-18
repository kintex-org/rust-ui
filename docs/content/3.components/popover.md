---
title: "Popover"
description: "Anchored floating popover with shadcn trigger, content panel, and close button"
name: "popover"
module: "src/ui/popover.rs"
group: "Overlays"
order: 3
categories: ["overlay"]
stories: ["default"]
---

::component-preview{name="popover" story="default"}
```rust
// Popover — reference registry component.
//
// Copied into projects by `cargo rui add popover`; from then on the code
// belongs to the project. Built on the `popover` primitive (`Root`,
// `Trigger`, `Content`, `Close`), so anchored placement, flip/shift,
// outside-press dismissal, Escape, and focus return come from the primitive.
// Classes follow the shadcn/ui popover and use the `popover`,
// `popover-foreground`, and `border` tokens. `class` is reactive on every part.

use rui::prelude::*;
use rui::primitives::popover::{
    Close, CloseProps, Content, ContentProps, Root, RootProps, Trigger, TriggerProps,
};

pub use rui::primitives::popover::{Align, Side};

const TRIGGER_CLASS: Class = tw!("inline-flex h-9 shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md px-4 py-2 text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none border border-border bg-background text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground dark:border-input dark:bg-input/30 dark:hover:bg-input/50");
const CONTENT_CLASS: Class = tw!("z-50 w-72 rounded-md border border-border bg-popover p-4 text-popover-foreground shadow-md outline-none data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=closed]:zoom-out-95 data-[side=bottom]:slide-in-from-top-2 data-[side=left]:slide-in-from-right-2 data-[side=right]:slide-in-from-left-2 data-[side=top]:slide-in-from-bottom-2 motion-reduce:animate-none");
const CLOSE_CLASS: Class = tw!("inline-flex h-8 shrink-0 select-none items-center justify-center gap-1.5 whitespace-nowrap rounded-md px-3 text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none border border-border bg-background text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground dark:border-input dark:bg-input/30 dark:hover:bg-input/50");

/// The popover root holding the open state.
#[component]
pub fn Popover(
    #[prop(default)] open: Prop<bool>,
    class: Prop<Class>,
    on_open_change: rui::Callback<bool>,
    children: rui::Children,
) -> impl View {
    let mut builder = RootProps::builder()
        .class(class)
        .on_open_change(move |next: bool| on_open_change.call(next))
        .children(children);
    if let Prop::Value(initial) = &open {
        builder = builder.default_open(*initial);
    } else {
        builder = builder.open(open.clone());
    }
    Root(builder.build())
}

/// The button that toggles the popover.
#[component]
pub fn PopoverTrigger(
    #[prop(default)] label: String,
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
    let mut builder = TriggerProps::builder()
        .as_child(as_child)
        .class(merged)
        .children(children);
    if !label.is_empty() {
        builder = builder.label(label);
    }
    Trigger(builder.build())
}

/// Props for [`PopoverContent`].
pub struct PopoverContentProps {
    side: Option<Side>,
    align: Option<Align>,
    class: Prop<Class>,
    content: std::rc::Rc<dyn Fn() -> AnyView>,
}

/// Builder for [`PopoverContentProps`].
#[derive(Default)]
pub struct PopoverContentPropsBuilder {
    side: Option<Side>,
    align: Option<Align>,
    class: Option<Prop<Class>>,
    content: Option<std::rc::Rc<dyn Fn() -> AnyView>>,
}

impl PopoverContentProps {
    /// Creates a builder with all props unset.
    pub fn builder() -> PopoverContentPropsBuilder {
        PopoverContentPropsBuilder::default()
    }
}

impl PopoverContentPropsBuilder {
    /// Sets the preferred placement side.
    pub fn side(mut self, side: Side) -> Self {
        self.side = Some(side);
        self
    }

    /// Sets the alignment along the chosen side.
    pub fn align(mut self, align: Align) -> Self {
        self.align = Some(align);
        self
    }

    /// Sets the class binding merged over the panel style.
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the body factory invoked on every open.
    pub fn content<V: View>(mut self, content: impl Fn() -> V + 'static) -> Self {
        self.content = Some(std::rc::Rc::new(move || AnyView::new(content())));
        self
    }

    /// Builds the props.
    pub fn build(self) -> PopoverContentProps {
        PopoverContentProps {
            side: self.side,
            align: self.align,
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            content: self
                .content
                .unwrap_or_else(|| std::rc::Rc::new(|| AnyView::new(()))),
        }
    }
}

/// The floating popover surface anchored to its trigger.
#[allow(non_snake_case)]
pub fn PopoverContent(props: PopoverContentProps) -> impl View {
    let merged = {
        let user = props.class;
        move || CONTENT_CLASS.merge(user.get())
    };
    let content = props.content;
    let mut builder = ContentProps::builder()
        .offset(4.0)
        .class(merged)
        .content(move || content());
    if let Some(side) = props.side {
        builder = builder.side(side);
    }
    if let Some(align) = props.align {
        builder = builder.align(align);
    }
    Content(builder.build())
}

/// A button inside the popover that closes it.
#[component]
pub fn PopoverClose(
    #[prop(default)] label: String,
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
                CLOSE_CLASS.merge(user.get())
            }
        }
    };
    let mut builder = CloseProps::builder()
        .as_child(as_child)
        .class(merged)
        .children(children);
    if !label.is_empty() {
        builder = builder.label(label);
    }
    Close(builder.build())
}

/// A popover story showing a dimensions panel.
#[story]
pub fn default() -> impl View {
    view! {
        <Popover>
            <PopoverTrigger label="Open popover">"Open popover"</PopoverTrigger>
            <PopoverContent side={Side::Bottom} align={Align::Start} class="w-72" content={|| view! {
                <div class="flex flex-col gap-3">
                    <div class="flex flex-col gap-1">
                        <span class="text-sm font-medium leading-none">"Dimensions"</span>
                        <span class="text-xs text-muted-foreground">
                            "Set the dimensions for the layer."
                        </span>
                    </div>
                    <div class="flex flex-col gap-2">
                        <div class="flex items-center justify-between gap-3">
                            <span class="text-xs text-muted-foreground">"Width"</span>
                            <span class="w-36 rounded-md border border-input bg-background px-2.5 py-1 text-xs">"100%"</span>
                        </div>
                        <div class="flex items-center justify-between gap-3">
                            <span class="text-xs text-muted-foreground">"Height"</span>
                            <span class="w-36 rounded-md border border-input bg-background px-2.5 py-1 text-xs">"240px"</span>
                        </div>
                    </div>
                    <div class="flex justify-end">
                        <PopoverClose label="Done">"Done"</PopoverClose>
                    </div>
                </div>
            }} />
        </Popover>
    }
}
```
::

## Installation

:cli-command{command="add popover"}

## Ownership

Copies the component source to `src/ui/popover.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot popover --story default`
