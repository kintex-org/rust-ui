---
title: "Dialog"
description: "Modal dialog with overlay, content, title, description, scrolling body, and close button"
name: "dialog"
module: "src/ui/dialog.rs"
group: "Overlays"
order: 1
categories: ["overlay"]
stories: ["default","scrollable"]
---

::component-preview{name="dialog" story="default"}
```rust
// Dialog — reference registry component.
//
// Copied into projects by `cargo rui add dialog`; from then on the code
// belongs to the project. Built on the `dialog` primitive (`Root`,
// `Trigger`, `Overlay`, `Content`, `Title`, `Description`, `Close`), so the
// modal behavior — focus trap, Escape, outside press, focus return, scroll
// lock — comes from the primitive. Classes follow the shadcn/ui
// dialog; the `overlay` token holds its `black/50`. Overlay and box animate in
// and out through `data-[state=…]:` and stay still under `motion-reduce:`. `Content` takes its
// body through a `content` factory because the primitive rebuilds the layer
// on every open. The box never grows past the window: `DialogBody` scrolls
// between a fixed header and footer, and without it the whole box scrolls.
// `class` is reactive on every part.

use rui::prelude::*;
use rui::primitives::dialog::{
    Close, CloseProps, Content, ContentProps, Description, DescriptionProps, Overlay, OverlayProps,
    Root, RootProps, Title, TitleProps, Trigger, TriggerProps,
};
use rui::primitives::scroll_area::{
    self, Scrollbar, ScrollbarOrientation, ScrollbarProps, Thumb, ThumbProps, Viewport,
    ViewportProps,
};

const OVERLAY_CLASS: Class = tw!("fixed inset-0 z-50 bg-overlay data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 motion-reduce:animate-none");
const CONTENT_CLASS: Class = tw!("pointer-events-none fixed inset-0 z-50 flex items-center justify-center p-4 duration-200 data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=closed]:zoom-out-95 motion-reduce:animate-none");
const BOX_CLASS: Class = tw!("pointer-events-auto relative flex max-h-full w-full flex-col gap-4 overflow-y-auto rounded-lg border border-border bg-background p-6 text-foreground shadow-lg outline-none sm:max-w-lg");
const BODY_CLASS: Class = tw!("relative -mx-4 flex min-h-16");
const BODY_VIEWPORT_CLASS: Class = tw!("flex min-w-0 flex-1 flex-col rounded-sm px-4 outline-none transition-shadow focus-visible:ring-[3px] focus-visible:ring-ring/50 motion-reduce:transition-none");
const BODY_SCROLLBAR_CLASS: Class = tw!("absolute inset-y-0 right-0 flex w-2.5 select-none border-l border-transparent p-px transition-colors data-[state=hidden]:hidden motion-reduce:transition-none");
// Position and size of the thumb come from the primitive.
const BODY_THUMB_CLASS: Class = tw!("rounded-full bg-border");
const HEADER_CLASS: Class = tw!("flex flex-col gap-2 text-center sm:text-left");
const FOOTER_CLASS: Class = tw!("flex flex-col-reverse gap-2 sm:flex-row sm:justify-end");
const TITLE_CLASS: Class = tw!("text-lg font-semibold leading-none");
const DESCRIPTION_CLASS: Class = tw!("text-sm text-muted-foreground");
const TRIGGER_CLASS: Class = tw!("inline-flex h-9 shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md px-4 py-2 text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none border border-border bg-background text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground dark:border-input dark:bg-input/30 dark:hover:bg-input/50");
const CLOSE_CLASS: Class = tw!("inline-flex h-9 shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md px-4 py-2 text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none border border-border bg-background text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground dark:border-input dark:bg-input/30 dark:hover:bg-input/50");

/// Cross icon of the close button in the corner.
const CLOSE_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M18 6 6 18\"/><path d=\"m6 6 12 12\"/></svg>";

const CORNER_CLOSE_CLASS: Class = tw!(
    "absolute right-4 top-4 rounded-xs opacity-70 transition-opacity hover:opacity-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 disabled:pointer-events-none motion-reduce:transition-none"
);

/// The dialog root holding the open state.
///
/// A reactive `open` (a signal, memo, prop, or closure) controls the dialog;
/// a plain boolean sets the initial state of an uncontrolled dialog.
/// `on_open_change` fires with the requested state, and `class` is reactive.
#[component]
pub fn Dialog(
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

/// The button that opens the dialog.
///
/// `label` names the trigger for assistive technology when it is not empty,
/// and `as_child` lets the trigger adopt its first child element instead of
/// rendering its own styled outline button. `class` is reactive.
#[component]
pub fn DialogTrigger(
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

/// The modal backdrop behind the dialog content.
///
/// The backdrop fades in and out and respects `motion-reduce:`. `class` is reactive and merges over the backdrop style.
#[component]
pub fn DialogOverlay(class: Prop<Class>) -> impl View {
    let merged = {
        let user = class;
        move || OVERLAY_CLASS.merge(user.get())
    };
    Overlay(OverlayProps::builder().class(merged).build())
}

/// Props for [`DialogContent`].
pub struct DialogContentProps {
    class: Prop<Class>,
    show_close_button: bool,
    content: std::rc::Rc<dyn Fn() -> AnyView>,
}

/// Builder for [`DialogContentProps`].
#[derive(Default)]
pub struct DialogContentPropsBuilder {
    class: Option<Prop<Class>>,
    show_close_button: Option<bool>,
    content: Option<std::rc::Rc<dyn Fn() -> AnyView>>,
}

impl DialogContentProps {
    /// Creates a builder with all props unset.
    pub fn builder() -> DialogContentPropsBuilder {
        DialogContentPropsBuilder::default()
    }
}

impl DialogContentPropsBuilder {
    /// Sets the class binding merged over the box style.
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets whether the box has a close button in its corner (default `true`).
    pub fn show_close_button(mut self, show: bool) -> Self {
        self.show_close_button = Some(show);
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
    pub fn build(self) -> DialogContentProps {
        DialogContentProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            show_close_button: self.show_close_button.unwrap_or(true),
            content: self
                .content
                .unwrap_or_else(|| std::rc::Rc::new(|| AnyView::new(()))),
        }
    }
}

/// The dialog box with the factory content and a close button in the corner.
///
/// The layer around the box centers it, lets pointer presses pass through
/// outside the box so the primitive can close on an outside press, and fades
/// and zooms the box. The body comes from the `content` factory, which runs on
/// every open. `class` is reactive and merges over the box style.
#[allow(non_snake_case)]
pub fn DialogContent(props: DialogContentProps) -> impl View {
    let DialogContentProps {
        class: user,
        show_close_button,
        content,
    } = props;
    let merged = Prop::closure(move || BOX_CLASS.merge(user.get()));
    Content(
        ContentProps::builder()
            .class(CONTENT_CLASS)
            .content(move || {
                let close = show_close_button.then(|| {
                    Close(
                        CloseProps::builder()
                            .label("Close")
                            .class(CORNER_CLOSE_CLASS)
                            .children(
                                rui::Children::new()
                                    .child(view! { <svg src={CLOSE_SVG} class="size-4" /> }),
                            )
                            .build(),
                    )
                });
                div().class(merged.clone()).child(content()).child(close)
            })
            .build(),
    )
}

/// Header container grouping the dialog title and description.
#[component]
pub fn DialogHeader(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || HEADER_CLASS.merge(user.get())
    };
    view! { <div class={merged}>{children}</div> }
}

/// The part of the dialog that scrolls when the content is taller than the
/// window, while header and footer stay in place.
///
/// Place it between [`DialogHeader`] and [`DialogFooter`]. It takes the height
/// of its content and shrinks down to 4rem; in an even lower window the whole
/// box scrolls. While it overflows it is a tab stop, so the arrow keys, Page
/// Up/Down, Home, and End scroll content without focusable elements; `label`
/// names that stop for assistive technology. A field focused with the keyboard
/// scrolls into view. `class` is reactive and merges over the body style.
#[component]
pub fn DialogBody(
    #[prop(default = String::from("Dialog content"))] label: String,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || BODY_CLASS.merge(user.get())
    };
    let viewport = Viewport(
        ViewportProps::builder()
            .tab_stop(label)
            .class(BODY_VIEWPORT_CLASS)
            .children(children)
            .build(),
    );
    let scrollbar = Scrollbar(
        ScrollbarProps::builder()
            .orientation(ScrollbarOrientation::Vertical)
            .class(BODY_SCROLLBAR_CLASS)
            .child(Thumb(ThumbProps::builder().class(BODY_THUMB_CLASS).build()))
            .build(),
    );
    let area = scroll_area::Root(
        scroll_area::RootProps::builder()
            .class(tw!("flex min-w-0 flex-1"))
            .child(viewport)
            .child(scrollbar)
            .build(),
    );
    view! { <div class={merged}>{area}</div> }
}

/// Footer container aligning dialog actions on the trailing edge.
#[component]
pub fn DialogFooter(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || FOOTER_CLASS.merge(user.get())
    };
    view! { <div class={merged}>{children}</div> }
}

/// The accessible title of the dialog, linked through `aria-labelledby`.
///
/// `class` is reactive and merges over the title style.
#[component]
pub fn DialogTitle(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || TITLE_CLASS.merge(user.get())
    };
    Title(
        TitleProps::builder()
            .class(merged)
            .children(children)
            .build(),
    )
}

/// The accessible description of the dialog, linked through
/// `aria-describedby`.
///
/// `class` is reactive and merges over the description style.
#[component]
pub fn DialogDescription(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || DESCRIPTION_CLASS.merge(user.get())
    };
    Description(
        DescriptionProps::builder()
            .class(merged)
            .children(children)
            .build(),
    )
}

/// A button that closes the dialog.
///
/// `label` names the button for assistive technology when it is not empty,
/// `as_child` lets the close button adopt its first child element, and
/// `class` is reactive.
#[component]
pub fn DialogClose(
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

/// A dialog story with trigger, header, description, and footer actions.
#[story]
pub fn default() -> impl View {
    let open = signal(false);
    view! {
        <Dialog open={open} on_open_change={move |next: bool| open.set(next)}>
            <DialogTrigger label="Open dialog">"Open dialog"</DialogTrigger>
            <DialogOverlay />
            <DialogContent content={move || view! {
                <>
                    <DialogHeader>
                        <DialogTitle>"Delete project"</DialogTitle>
                        <DialogDescription>
                            "This permanently deletes the project and removes its local workspace state. This action cannot be undone."
                        </DialogDescription>
                    </DialogHeader>
                    <DialogFooter>
                        <DialogClose label="Cancel">"Cancel"</DialogClose>
                        <DialogClose
                            label="Delete"
                            class="border-transparent bg-primary text-primary-foreground shadow-none hover:bg-primary/90 hover:text-primary-foreground dark:border-transparent dark:bg-primary dark:hover:bg-primary/90"
                        >
                            "Continue"
                        </DialogClose>
                    </DialogFooter>
                </>
            }} />
        </Dialog>
    }
}

/// A dialog story whose body scrolls between a fixed header and footer.
#[story]
pub fn scrollable() -> impl View {
    let open = signal(false);
    view! {
        <Dialog open={open} on_open_change={move |next: bool| open.set(next)}>
            <DialogTrigger label="Read terms">"Read terms"</DialogTrigger>
            <DialogOverlay />
            <DialogContent content={move || view! {
                <>
                    <DialogHeader>
                        <DialogTitle>"Terms of service"</DialogTitle>
                        <DialogDescription>
                            "Read the terms before you accept them."
                        </DialogDescription>
                    </DialogHeader>
                    <DialogBody label="Terms of service">
                        <For each={(1..=12).collect::<Vec<u32>>()} key={|section: &u32| *section}>
                            <p class="mb-4 text-sm leading-normal">
                                {format!("{item}. You keep the rights to your files. We store them to run the service, make backups, and delete them 30 days after you close your account.")}
                            </p>
                        </For>
                    </DialogBody>
                    <DialogFooter>
                        <DialogClose label="Decline">"Decline"</DialogClose>
                        <DialogClose
                            label="Accept"
                            class="border-transparent bg-primary text-primary-foreground shadow-none hover:bg-primary/90 hover:text-primary-foreground dark:border-transparent dark:bg-primary dark:hover:bg-primary/90"
                        >
                            "Accept"
                        </DialogClose>
                    </DialogFooter>
                </>
            }} />
        </Dialog>
    }
}
```
::

## Installation

:cli-command{command="add dialog"}

## Ownership

Copies the component source to `src/ui/dialog.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot dialog --story default`
- `scrollable` — `cargo rui screenshot dialog --story scrollable`
