---
title: "Alert Dialog"
description: "Modal confirmation alert dialog with overlay, header, footer, cancel, and action buttons"
name: "alert-dialog"
module: "src/ui/alert_dialog.rs"
group: "Overlays"
order: 2
categories: ["overlay"]
stories: ["default"]
---

::component-preview{name="alert-dialog" story="default"}
```rust
// Alert dialog — reference registry component.
//
// Copied into projects by `cargo rui add alert-dialog`; from then on the code
// belongs to the project. Built on the `alert_dialog` primitive (`Root`,
// `Trigger`, `Overlay`, `Content`, `Title`, `Description`, `Cancel`,
// `Action`), so modal focus trapping, initial focus on Cancel, Escape
// dismissal, and blocked outside-click dismissal come from the primitive.
// Classes follow the shadcn/ui alert dialog. `class` is reactive.

use rui::prelude::*;
use rui::primitives::alert_dialog::{
    Action, ActionProps, Cancel, CancelProps, Content, ContentProps, Description, DescriptionProps,
    Overlay, OverlayProps, Root, RootProps, Title, TitleProps, Trigger, TriggerProps,
};

const OVERLAY_CLASS: Class = tw!("fixed inset-0 z-50 bg-overlay data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 motion-reduce:animate-none");
const CONTENT_CLASS: Class = tw!("pointer-events-none fixed inset-0 z-50 flex items-center justify-center p-4 duration-200 data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=closed]:zoom-out-95 motion-reduce:animate-none");
const BOX_CLASS: Class = tw!("pointer-events-auto relative flex max-h-full w-full flex-col gap-4 overflow-y-auto rounded-lg border border-border bg-background p-6 text-foreground shadow-lg outline-none sm:max-w-lg");
const HEADER_CLASS: Class = tw!("flex flex-col gap-1.5 text-center sm:text-left");
const FOOTER_CLASS: Class = tw!("flex flex-col-reverse gap-2 sm:flex-row sm:justify-end");
const TITLE_CLASS: Class = tw!("text-lg font-semibold");
const DESCRIPTION_CLASS: Class = tw!("text-sm text-muted-foreground");
const TRIGGER_CLASS: Class = tw!("inline-flex h-9 shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md px-4 py-2 text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none border border-border bg-background text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground dark:border-input dark:bg-input/30 dark:hover:bg-input/50");
const CANCEL_CLASS: Class = tw!("inline-flex h-9 shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md px-4 py-2 text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none border border-border bg-background text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground dark:border-input dark:bg-input/30 dark:hover:bg-input/50");
variants! {
    ActionStyle {
        base: "inline-flex h-9 shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md px-4 py-2 text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none",
        variant: {
            default: "bg-primary text-primary-foreground hover:bg-primary/90",
            destructive: "bg-destructive text-white hover:bg-destructive/90 focus-visible:ring-destructive/20 dark:bg-destructive/60 dark:focus-visible:ring-destructive/40",
        },
    }
}

/// The alert dialog root holding the open state.
#[component]
pub fn AlertDialog(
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

/// The button that opens the alert dialog.
#[component]
pub fn AlertDialogTrigger(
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

/// The modal backdrop behind the alert dialog content.
#[component]
pub fn AlertDialogOverlay(class: Prop<Class>) -> impl View {
    let merged = {
        let user = class;
        move || OVERLAY_CLASS.merge(user.get())
    };
    Overlay(OverlayProps::builder().class(merged).build())
}

/// Props for [`AlertDialogContent`].
pub struct AlertDialogContentProps {
    class: Prop<Class>,
    content: std::rc::Rc<dyn Fn() -> AnyView>,
}

/// Builder for [`AlertDialogContentProps`].
#[derive(Default)]
pub struct AlertDialogContentPropsBuilder {
    class: Option<Prop<Class>>,
    content: Option<std::rc::Rc<dyn Fn() -> AnyView>>,
}

impl AlertDialogContentProps {
    /// Creates a builder with all props unset.
    pub fn builder() -> AlertDialogContentPropsBuilder {
        AlertDialogContentPropsBuilder::default()
    }
}

impl AlertDialogContentPropsBuilder {
    /// Sets the class binding merged over the box style.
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
    pub fn build(self) -> AlertDialogContentProps {
        AlertDialogContentProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            content: self
                .content
                .unwrap_or_else(|| std::rc::Rc::new(|| AnyView::new(()))),
        }
    }
}

/// The modal alert dialog surface with role `alertdialog`.
///
/// The layer around the box centers it and fades and zooms it. `class` is
/// reactive and merges over the box style.
#[allow(non_snake_case)]
pub fn AlertDialogContent(props: AlertDialogContentProps) -> impl View {
    let AlertDialogContentProps {
        class: user,
        content,
    } = props;
    let merged = Prop::closure(move || BOX_CLASS.merge(user.get()));
    Content(
        ContentProps::builder()
            .class(CONTENT_CLASS)
            .content(move || div().class(merged.clone()).child(content()))
            .build(),
    )
}

/// Header container grouping the alert dialog title and description.
#[component]
pub fn AlertDialogHeader(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || HEADER_CLASS.merge(user.get())
    };
    view! { <div class={merged}>{children}</div> }
}

/// Footer container aligning Cancel and Action buttons on the trailing edge.
#[component]
pub fn AlertDialogFooter(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || FOOTER_CLASS.merge(user.get())
    };
    view! { <div class={merged}>{children}</div> }
}

/// The accessible title of the alert dialog.
#[component]
pub fn AlertDialogTitle(class: Prop<Class>, children: rui::Children) -> impl View {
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

/// The accessible description of the alert dialog.
#[component]
pub fn AlertDialogDescription(class: Prop<Class>, children: rui::Children) -> impl View {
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

/// The cancel button that receives initial focus and dismisses the alert dialog.
#[component]
pub fn AlertDialogCancel(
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
                CANCEL_CLASS.merge(user.get())
            }
        }
    };
    let mut builder = CancelProps::builder()
        .as_child(as_child)
        .class(merged)
        .children(children);
    if !label.is_empty() {
        builder = builder.label(label);
    }
    Cancel(builder.build())
}

/// The primary confirmation button that invokes `on_action` and closes the alert dialog.
///
/// `variant` is [`Variant::Default`] or [`Variant::Destructive`].
#[component]
pub fn AlertDialogAction(
    #[prop(default)] variant: Variant,
    #[prop(default)] label: String,
    #[prop(default)] as_child: bool,
    class: Prop<Class>,
    on_action: rui::Callback,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || {
            if as_child {
                user.get()
            } else {
                ActionStyle::new(variant).merge(user.get())
            }
        }
    };
    let mut builder = ActionProps::builder()
        .as_child(as_child)
        .class(merged)
        .on_action(move || on_action.invoke())
        .children(children);
    if !label.is_empty() {
        builder = builder.label(label);
    }
    Action(builder.build())
}

/// An alert dialog story asking to confirm a destructive action.
#[story]
pub fn default() -> impl View {
    let status = signal("Ready");
    view! {
        <div class="flex items-center gap-3">
            <AlertDialog>
                <AlertDialogTrigger label="Show Dialog">"Show Dialog"</AlertDialogTrigger>
                <AlertDialogOverlay />
                <AlertDialogContent content={move || view! {
                    <>
                        <AlertDialogHeader>
                            <AlertDialogTitle>"Are you absolutely sure?"</AlertDialogTitle>
                            <AlertDialogDescription>
                                "This action cannot be undone. This will permanently delete your account and remove your data from our servers."
                            </AlertDialogDescription>
                        </AlertDialogHeader>
                        <AlertDialogFooter>
                            <AlertDialogCancel label="Cancel">"Cancel"</AlertDialogCancel>
                            <AlertDialogAction
                                label="Continue"
                                on_action={move || status.set("Confirmed")}
                            >
                                "Continue"
                            </AlertDialogAction>
                        </AlertDialogFooter>
                    </>
                }} />
            </AlertDialog>
            <span class="text-xs text-muted-foreground">{move || status.get()}</span>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add alert-dialog"}

## Ownership

Copies the component source to `src/ui/alert_dialog.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot alert-dialog --story default`
