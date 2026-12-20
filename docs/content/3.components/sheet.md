---
title: "Sheet"
description: "Side sheet sliding from any of four edges with overlay, header, scrolling body, footer, and close button"
name: "sheet"
module: "src/ui/sheet.rs"
group: "Overlays"
order: 8
categories: ["overlay"]
stories: ["default","sides"]
---

::component-preview{name="sheet" story="default"}
```rust
// Sheet — reference registry component.
//
// Copied into projects by `cargo rui add sheet`; from then on the code
// belongs to the project. Built on the `dialog` primitive (`Root`, `Trigger`,
// `Overlay`, `Content`, `Title`, `Description`, `Close`), so the modal
// behavior — focus trap, Escape, outside press, focus return, scroll lock —
// comes from the primitive. Classes follow the shadcn/ui sheet for the four
// sides, with the `overlay` token for its `black/50`. The panel slides in and
// out through `data-[state=…]:animate-in/out` and side slides and stays still
// under `motion-reduce:`. `SheetContent` takes its body through a `content`
// factory because the primitive rebuilds the layer on every open. `SheetBody`
// scrolls between header and footer like `DialogBody`. Differences from
// shadcn/ui:
// - The panel caps at `max-h-full` and hides overflow so `SheetBody` scrolls
//   in top and bottom sheets too instead of growing past the window.
// - `SheetOverlay` is a separate part placed before `SheetContent`, matching
//   the registry dialog; shadcn's `SheetContent` mounts its overlay inside.
// - The overlay uses the `overlay` token instead of `bg-black/50`, like Dialog.
// - The panel sets `text-foreground` itself, because the engine has no
//   document-level text color, and side borders use `border-border` because
//   there is no default border color.
// - The close button omits `ring-offset-background` (ring-offset colors do not
//   exist), uses `focus-visible:` instead of `focus:`, keeps `outline-hidden`,
//   and carries `motion-reduce:transition-none`; the panel and overlay carry
//   `motion-reduce:animate-none` and the panel `motion-reduce:transition-none`.
// - `SheetBody` has no shadcn counterpart; it follows the scrollable-content
//   pattern like `DialogBody`. `SheetTrigger` and `SheetClose` render the
//   ready-made outline button of `DialogTrigger` and `DialogClose` because
//   shadcn leaves them unstyled and the registry overlay components share that
//   convention.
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

const OVERLAY_CLASS: Class = tw!(
    "fixed inset-0 z-50 bg-overlay data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=open]:animate-in data-[state=open]:fade-in-0 motion-reduce:animate-none"
);
const CONTENT_BASE_CLASS: Class = tw!(
    "fixed z-50 flex flex-col gap-4 bg-background shadow-lg transition ease-in-out data-[state=closed]:animate-out data-[state=closed]:duration-300 data-[state=open]:animate-in data-[state=open]:duration-500 max-h-full overflow-hidden text-foreground motion-reduce:animate-none motion-reduce:transition-none"
);
const RIGHT_CLASS: Class = tw!(
    "inset-y-0 right-0 h-full w-3/4 border-l border-border data-[state=closed]:slide-out-to-right data-[state=open]:slide-in-from-right sm:max-w-sm"
);
const LEFT_CLASS: Class = tw!(
    "inset-y-0 left-0 h-full w-3/4 border-r border-border data-[state=closed]:slide-out-to-left data-[state=open]:slide-in-from-left sm:max-w-sm"
);
const TOP_CLASS: Class = tw!(
    "inset-x-0 top-0 h-auto border-b border-border data-[state=closed]:slide-out-to-top data-[state=open]:slide-in-from-top"
);
const BOTTOM_CLASS: Class = tw!(
    "inset-x-0 bottom-0 h-auto border-t border-border data-[state=closed]:slide-out-to-bottom data-[state=open]:slide-in-from-bottom"
);
const HEADER_CLASS: Class = tw!("flex flex-col gap-1.5 p-4");
const FOOTER_CLASS: Class = tw!("mt-auto flex flex-col gap-2 p-4");
const TITLE_CLASS: Class = tw!("font-semibold text-foreground");
const DESCRIPTION_CLASS: Class = tw!("text-sm text-muted-foreground");
const TRIGGER_CLASS: Class = tw!(
    "inline-flex h-9 shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md px-4 py-2 text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none border border-border bg-background text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground dark:border-input dark:bg-input/30 dark:hover:bg-input/50"
);
const CLOSE_CLASS: Class = tw!(
    "inline-flex h-9 shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md px-4 py-2 text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none border border-border bg-background text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground dark:border-input dark:bg-input/30 dark:hover:bg-input/50"
);
const CORNER_CLOSE_CLASS: Class = tw!(
    "absolute top-4 right-4 rounded-xs opacity-70 transition-opacity hover:opacity-100 focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:outline-hidden disabled:pointer-events-none data-[state=open]:bg-secondary motion-reduce:transition-none"
);
const BODY_CLASS: Class = tw!("relative flex min-h-16 flex-1");
const BODY_VIEWPORT_CLASS: Class = tw!(
    "flex min-w-0 flex-1 flex-col rounded-sm px-4 outline-none transition-shadow focus-visible:ring-[3px] focus-visible:ring-ring/50 motion-reduce:transition-none"
);
const BODY_SCROLLBAR_CLASS: Class = tw!(
    "absolute inset-y-0 right-0 flex w-2.5 select-none border-l border-transparent p-px transition-colors data-[state=hidden]:hidden motion-reduce:transition-none"
);
const BODY_THUMB_CLASS: Class = tw!("rounded-full bg-border");

/// Side of the window a sheet slides in from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Side {
    /// From the top edge.
    Top,
    /// From the right edge (default).
    #[default]
    Right,
    /// From the bottom edge.
    Bottom,
    /// From the left edge.
    Left,
}

impl Side {
    fn class(self) -> Class {
        match self {
            Self::Top => TOP_CLASS,
            Self::Right => RIGHT_CLASS,
            Self::Bottom => BOTTOM_CLASS,
            Self::Left => LEFT_CLASS,
        }
    }
}

/// The sheet root holding the open state.
///
/// A reactive `open` (a signal, memo, prop, or closure) controls the sheet;
/// a plain boolean sets the initial state of an uncontrolled one.
/// `on_open_change` fires with the requested state, and `class` is reactive.
#[component]
pub fn Sheet(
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

/// The button that opens the sheet.
///
/// `label` names the trigger for assistive technology when it is not empty,
/// and `as_child` lets the trigger adopt its first child element instead of
/// rendering its own styled outline button. `class` is reactive.
#[component]
pub fn SheetTrigger(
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

/// The backdrop behind the sheet panel.
///
/// The backdrop fades in and out and respects `motion-reduce:`. `class` is
/// reactive and merges over the backdrop style.
#[component]
pub fn SheetOverlay(class: Prop<Class>) -> impl View {
    let merged = {
        let user = class;
        move || OVERLAY_CLASS.merge(user.get())
    };
    Overlay(OverlayProps::builder().class(merged).build())
}

/// Props for [`SheetContent`].
pub struct SheetContentProps {
    class: Prop<Class>,
    side: Side,
    show_close_button: bool,
    content: std::rc::Rc<dyn Fn() -> AnyView>,
}

/// Builder for [`SheetContentProps`].
#[derive(Default)]
pub struct SheetContentPropsBuilder {
    class: Option<Prop<Class>>,
    side: Option<Side>,
    show_close_button: Option<bool>,
    content: Option<std::rc::Rc<dyn Fn() -> AnyView>>,
}

impl SheetContentProps {
    /// Creates a builder with all props unset.
    pub fn builder() -> SheetContentPropsBuilder {
        SheetContentPropsBuilder::default()
    }
}

impl SheetContentPropsBuilder {
    /// Sets the class binding merged over the panel style.
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the side the sheet slides in from (default [`Side::Right`]).
    pub fn side(mut self, side: Side) -> Self {
        self.side = Some(side);
        self
    }

    /// Sets whether the panel has a close button in its corner (default
    /// `true`).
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

    /// Builds the props; an unset `content` yields an empty panel.
    pub fn build(self) -> SheetContentProps {
        SheetContentProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            side: self.side.unwrap_or_default(),
            show_close_button: self.show_close_button.unwrap_or(true),
            content: self
                .content
                .unwrap_or_else(|| std::rc::Rc::new(|| AnyView::new(()))),
        }
    }
}

/// The sheet panel sliding in from the chosen side.
///
/// The body comes from the `content` factory, which runs on every open. The
/// close button in the corner can be hidden with `show_close_button`, and
/// `class` is reactive and merges over the panel style.
#[allow(non_snake_case)]
pub fn SheetContent(props: SheetContentProps) -> impl View {
    let SheetContentProps {
        class: user,
        side,
        show_close_button,
        content,
    } = props;
    let merged = {
        let user = user;
        move || CONTENT_BASE_CLASS.merge(side.class()).merge(user.get())
    };
    Content(
        ContentProps::builder()
            .class(merged)
            .content(move || {
                let close =
                    show_close_button.then(|| {
                        Close(
                            CloseProps::builder()
                                .label("Close")
                                .class(CORNER_CLOSE_CLASS)
                                .children(rui::Children::new().child(
                                    view! { <svg src={rui::icons::X.svg()} class="size-4" /> },
                                ))
                                .build(),
                        )
                    });
                let mut children = rui::Children::new().child(content());
                if let Some(close) = close {
                    children = children.child(close);
                }
                children
            })
            .build(),
    )
}

/// Header container grouping the sheet title and description.
///
/// `class` is reactive and merges over the header style.
#[component]
pub fn SheetHeader(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || HEADER_CLASS.merge(user.get())
    };
    view! { <div class={merged}>{children}</div> }
}

/// The part of the sheet that scrolls when the content is taller than the
/// panel, while header and footer stay in place.
///
/// Place it between [`SheetHeader`] and [`SheetFooter`]. While it overflows it
/// is a tab stop, so the arrow keys, Page Up/Down, Home, and End scroll content
/// without focusable elements; `label` names that stop for assistive
/// technology. `class` is reactive and merges over the body style.
#[component]
pub fn SheetBody(
    #[prop(default = String::from("Sheet content"))] label: String,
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
            .class(tw!("flex min-h-0 min-w-0 flex-1"))
            .child(viewport)
            .child(scrollbar)
            .build(),
    );
    view! { <div class={merged}>{area}</div> }
}

/// Footer container aligning sheet actions on the trailing edge.
///
/// `class` is reactive and merges over the footer style.
#[component]
pub fn SheetFooter(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || FOOTER_CLASS.merge(user.get())
    };
    view! { <div class={merged}>{children}</div> }
}

/// The accessible title of the sheet, linked through `aria-labelledby`.
///
/// `class` is reactive and merges over the title style.
#[component]
pub fn SheetTitle(class: Prop<Class>, children: rui::Children) -> impl View {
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

/// The accessible description of the sheet, linked through
/// `aria-describedby`.
///
/// `class` is reactive and merges over the description style.
#[component]
pub fn SheetDescription(class: Prop<Class>, children: rui::Children) -> impl View {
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

/// A button that closes the sheet.
///
/// `label` names the button for assistive technology when it is not empty,
/// `as_child` lets the close button adopt its first child element, and
/// `class` is reactive.
#[component]
pub fn SheetClose(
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

/// A sheet story with trigger, header, description, scrolling body, and
/// footer actions.
#[story]
pub fn default() -> impl View {
    let open = signal(false);
    view! {
        <Sheet open={open} on_open_change={move |next: bool| open.set(next)}>
            <SheetTrigger label="Open sheet">"Open sheet"</SheetTrigger>
            <SheetOverlay />
            <SheetContent content={move || view! {
                <>
                    <SheetHeader>
                        <SheetTitle>"Edit profile"</SheetTitle>
                        <SheetDescription>
                            "Make changes to your profile here. Click save when you are done."
                        </SheetDescription>
                    </SheetHeader>
                    <SheetBody label="Profile">
                        <div class="flex flex-col gap-4 py-2">
                            <span class="text-sm">"Name: Ada Lovelace"</span>
                            <span class="text-sm">"Username: @ada"</span>
                            <span class="text-sm">"Email: ada@example.com"</span>
                            <For each={(1..=8).collect::<Vec<u32>>()} key={|item: &u32| *item}>
                                <p class="text-sm leading-normal">
                                    {format!("Note {item}: Changes are saved when you press Save changes.")}
                                </p>
                            </For>
                        </div>
                    </SheetBody>
                    <SheetFooter>
                        <SheetClose label="Cancel">"Cancel"</SheetClose>
                        <SheetClose
                            label="Save"
                            class="border-transparent bg-primary text-primary-foreground shadow-none hover:bg-primary/90 hover:text-primary-foreground dark:border-transparent dark:bg-primary dark:hover:bg-primary/90"
                        >
                            "Save changes"
                        </SheetClose>
                    </SheetFooter>
                </>
            }} />
        </Sheet>
    }
}

/// A sheet story sliding in from the left with a compact body.
#[story]
pub fn sides() -> impl View {
    let open = signal(false);
    view! {
        <Sheet open={open} on_open_change={move |next: bool| open.set(next)}>
            <SheetTrigger label="Open left sheet">"Open left sheet"</SheetTrigger>
            <SheetOverlay />
            <SheetContent
                side={Side::Left}
                content={move || view! {
                    <>
                        <SheetHeader>
                            <SheetTitle>"Filters"</SheetTitle>
                            <SheetDescription>"Narrow the list by status."</SheetDescription>
                        </SheetHeader>
                        <SheetBody label="Filters">
                            <div class="flex flex-col gap-2 py-2 text-sm">
                                <span>"All"</span>
                                <span>"Active"</span>
                                <span>"Archived"</span>
                            </div>
                        </SheetBody>
                        <SheetFooter>
                            <SheetClose label="Done">"Done"</SheetClose>
                        </SheetFooter>
                    </>
                }}
            />
        </Sheet>
    }
}
```
::

## Installation

:cli-command{command="add sheet"}

## Ownership

Copies the component source to `src/ui/sheet.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot sheet --story default`
- `sides` — `cargo rui screenshot sheet --story sides`
