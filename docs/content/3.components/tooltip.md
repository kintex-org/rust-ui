---
title: "Tooltip"
description: "Tooltip with provider, trigger, and content that opens on hover and keyboard focus"
name: "tooltip"
module: "src/ui/tooltip.rs"
group: "Overlays"
order: 6
categories: ["overlay"]
stories: ["default"]
---

::component-preview{name="tooltip" story="default"}
```rust
// Tooltip — reference registry component.
//
// Copied into projects by `cargo rui add tooltip`; from then on the code
// belongs to the project. Built on the `tooltip` primitive (`Provider`,
// `Root`, `Trigger`, `Content`), so the shared open delay, the skip window,
// instant open on keyboard focus, and Escape come from the primitive. Classes
// follow the shadcn/ui tooltip; triggers render as an outline button unless `as_child` adopts a custom child.
// `class` is reactive on every part.

use rui::prelude::*;
use rui::primitives::popper::ArrowProps;
use rui::primitives::tooltip::{
    Content, ContentProps, Provider, ProviderProps, Root, RootProps, Trigger, TriggerProps,
};

const CONTENT_CLASS: Class = tw!("z-50 w-fit animate-in rounded-md bg-foreground px-3 py-1.5 text-xs text-background fade-in-0 zoom-in-95 data-[side=bottom]:slide-in-from-top-2 data-[side=left]:slide-in-from-right-2 data-[side=right]:slide-in-from-left-2 data-[side=top]:slide-in-from-bottom-2 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=closed]:zoom-out-95 motion-reduce:animate-none");
// The arrow is a square turned by 45 degrees; its center sits two pixels inside
// the edge of the content.
const ARROW_CLASS: Class = tw!(
    "rotate-45 rounded-[2px] bg-foreground data-[side=bottom]:translate-y-[3px] data-[side=left]:-translate-x-[3px] data-[side=right]:translate-x-[3px] data-[side=top]:-translate-y-[3px]"
);
/// Edge length of the arrow square, which is also the gap to the trigger.
const ARROW_SIZE: f32 = 10.0;
const TRIGGER_CLASS: Class = tw!("inline-flex h-9 shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md px-4 py-2 text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none border border-border bg-background text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground dark:border-input dark:bg-input/30 dark:hover:bg-input/50");

/// The tooltip provider sharing the open delay across a group of tooltips.
///
/// Place it above every tooltip that should share the delay and the skip
/// window. `delay` is the hover time before a tooltip opens and defaults to
/// zero.
#[component]
pub fn TooltipProvider(
    #[prop(default)] delay: std::time::Duration,
    children: rui::Children,
) -> impl View {
    Provider(
        ProviderProps::builder()
            .delay(delay)
            .children(children)
            .build(),
    )
}

/// The tooltip root holding the open state.
///
/// A reactive `open` (a signal, memo, prop, or closure) controls the tooltip;
/// a plain boolean sets the initial state of an uncontrolled tooltip.
/// `on_open_change` fires with the requested state, and `class` is reactive.
#[component]
pub fn Tooltip(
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

/// The element that shows the tooltip on hover and keyboard focus.
///
/// `label` names the trigger for assistive technology when it is not empty.
/// With `as_child` the trigger adopts its first child element instead of
/// rendering its own outline button, so an icon button keeps a single focus
/// stop. `class` is reactive.
#[component]
pub fn TooltipTrigger(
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

/// Props for [`TooltipContent`].
pub struct TooltipContentProps {
    class: Prop<Class>,
    content: std::rc::Rc<dyn Fn() -> AnyView>,
}

/// Builder for [`TooltipContentProps`].
#[derive(Default)]
pub struct TooltipContentPropsBuilder {
    class: Option<Prop<Class>>,
    content: Option<std::rc::Rc<dyn Fn() -> AnyView>>,
}

impl TooltipContentProps {
    /// Creates a builder with all props unset.
    pub fn builder() -> TooltipContentPropsBuilder {
        TooltipContentPropsBuilder::default()
    }
}

impl TooltipContentPropsBuilder {
    /// Sets the class binding merged over the content style.
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the body factory. It runs on every open, because the primitive
    /// unmounts the layer on close and static children cannot be mounted
    /// twice.
    pub fn content<V: View>(mut self, content: impl Fn() -> V + 'static) -> Self {
        self.content = Some(std::rc::Rc::new(move || AnyView::new(content())));
        self
    }

    /// Builds the props; an unset `content` yields an empty body.
    pub fn build(self) -> TooltipContentProps {
        TooltipContentProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            content: self
                .content
                .unwrap_or_else(|| std::rc::Rc::new(|| AnyView::new(()))),
        }
    }
}

/// The floating tooltip body with role `tooltip`.
///
/// The body comes from the `content` factory, which runs on every open. The
/// content has an arrow to the trigger, animates in and out, and respects
/// `motion-reduce:`. `class` is
/// reactive and merges over the content style.
#[allow(non_snake_case)]
pub fn TooltipContent(props: TooltipContentProps) -> impl View {
    let merged = {
        let user = props.class;
        move || CONTENT_CLASS.merge(user.get())
    };
    let content = props.content;
    Content(
        ContentProps::builder()
            .class(merged)
            .offset(ARROW_SIZE)
            .arrow(
                ArrowProps::builder()
                    .size(rui::Size::new(ARROW_SIZE, ARROW_SIZE))
                    .class(ARROW_CLASS)
                    .build(),
            )
            .content(move || content())
            .build(),
    )
}

/// A tooltip story on a styled outline trigger.
#[story]
pub fn default() -> impl View {
    view! {
        <TooltipProvider>
            <Tooltip>
                <TooltipTrigger label="Help">"Hover me"</TooltipTrigger>
                <TooltipContent content={move || view! {
                    <span>"Add to library"</span>
                }} />
            </Tooltip>
        </TooltipProvider>
    }
}
```
::

## Installation

:cli-command{command="add tooltip"}

## Ownership

Copies the component source to `src/ui/tooltip.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot tooltip --story default`
