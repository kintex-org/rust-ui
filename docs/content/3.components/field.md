---
title: "Field"
description: "Form field that connects a control with its label, description, and error, with sets, groups, and three layouts"
name: "field"
module: "src/ui/field.rs"
group: "Form Controls"
order: 11
categories: ["form"]
stories: ["default"]
---

::component-preview{name="field" story="default"}
```rust
// Field — reference registry component.
//
// Copied into projects by `cargo rui add field`; from then on the code
// belongs to the project. Built on the `field` primitive, which connects the
// parts: a click on the label focuses or toggles the control, and label,
// description, and error reach the control for assistive technology. This works
// with Input, Textarea, Select, Combobox, Checkbox, Switch, and RadioGroup
// without ids. A field validates nothing; it only shows the state it is given.
// Classes follow the shadcn/ui field, and `class` is reactive on every part.
// Differences from shadcn/ui, where the source selects children or siblings:
// - `compact` sets the smaller gap around checkbox and radio groups.
// - Controls keep their own width. `SelectTrigger` needs `class="w-full"` in a
//   vertical field, and text fields need a width in a horizontal one.
// - Descriptions have no `text-balance` and no smaller distance as the
//   next-to-last child, and links inside carry their own underline.

use rui::prelude::*;
use rui::primitives::field;
use rui::reactive::{Memo, on_cleanup};

use super::label::{Label, LabelProps};
use super::separator::{Separator, SeparatorProps};

const SET_CLASS: Class = tw!("flex flex-col gap-6");
const GROUP_CLASS: Class = tw!("flex w-full flex-col gap-7");
const FIELD_CLASS: Class =
    tw!("flex w-full gap-3 data-[invalid=true]:text-destructive data-[in-label=true]:p-4");
const CONTENT_CLASS: Class = tw!("flex flex-1 flex-col gap-1.5 leading-snug");
// A label around a whole field is a card that shows the checked state.
const LABEL_CLASS: Class = tw!(
    "w-fit gap-2 leading-snug data-[field=true]:w-full data-[field=true]:flex-col data-[field=true]:rounded-md data-[field=true]:border data-[field=true]:border-border data-[field=true]:opacity-100 data-[state=checked]:border-primary data-[state=checked]:bg-primary/5 dark:data-[state=checked]:bg-primary/10"
);
const TITLE_CLASS: Class = tw!(
    "flex w-fit items-center gap-2 text-sm font-medium leading-snug data-[disabled=true]:opacity-50"
);
const DESCRIPTION_CLASS: Class = tw!("text-sm font-normal leading-normal text-muted-foreground");
const ERROR_CLASS: Class = tw!("text-sm font-normal text-destructive");
const SEPARATOR_CLASS: Class = tw!("relative -my-2 h-5 text-sm");
const SEPARATOR_TEXT_CLASS: Class =
    tw!("relative mx-auto block w-fit bg-background px-2 text-muted-foreground");

/// Width of a [`FieldGroup`] from which responsive fields are rows.
const ROW_WIDTH: f32 = 448.0;

variants! {
    LegendStyle {
        base: "font-medium",
        variant: {
            legend: "text-base",
            label: "text-sm",
        },
    }
}

/// How a [`Field`] arranges its label and control.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Orientation {
    /// Label above the control.
    #[default]
    Vertical,
    /// Label and control in one row.
    Horizontal,
    /// One row in a wide [`FieldGroup`], otherwise like `Vertical`.
    Responsive,
}

/// The part directly around another one, in place of selectors on children.
#[derive(Clone)]
enum Parent {
    Set {
        compact: bool,
        legend: Signal<Option<Variant>>,
    },
    Group,
    Field {
        row: Prop<bool>,
        contents: Signal<usize>,
    },
    Other,
}

fn parent() -> Parent {
    use_context::<Parent>().unwrap_or(Parent::Other)
}

/// Whether the surrounding [`FieldGroup`] is wide enough for rows.
#[derive(Clone, Copy)]
struct GroupIsWide(Signal<bool>);

/// A set of related fields with a legend.
///
/// The legend names the group for assistive technology and a description
/// describes it. `disabled` applies to every field inside, `compact` is the
/// smaller gap for a checkbox or radio group, and `class` is reactive.
#[component]
pub fn FieldSet(
    #[prop(default)] disabled: Prop<bool>,
    #[prop(default)] compact: bool,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        let gap = if compact { tw!("gap-3") } else { Class::EMPTY };
        move || SET_CLASS.merge(gap.clone()).merge(user.get())
    };
    provide_context(Parent::Set {
        compact,
        legend: signal(None),
    });
    field::Set(
        field::SetProps::builder()
            .disabled(disabled)
            .class(merged)
            .children(children)
            .build(),
    )
}

/// The title of a [`FieldSet`]; `Variant::Label` has the size of a label.
#[component]
pub fn FieldLegend(
    #[prop(default)] variant: Variant,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    // Together with the gap of the set this leaves 12 px below the legend.
    let margin = match parent() {
        Parent::Set { compact, legend } => {
            legend.set(Some(variant));
            on_cleanup(move || legend.set(None));
            if compact { Class::EMPTY } else { tw!("-mb-3") }
        }
        _ => tw!("mb-3"),
    };
    let merged = {
        let user = class;
        move || {
            LegendStyle::new(variant)
                .merge(margin.clone())
                .merge(user.get())
        }
    };
    field::Legend(part(merged, children))
}

/// A column of fields.
///
/// Its width decides about fields with [`Orientation::Responsive`]. `compact`
/// is the smaller gap for a list of checkboxes, and `class` is reactive.
#[component]
pub fn FieldGroup(
    #[prop(default)] compact: bool,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let gap = if compact {
        tw!("gap-3")
    } else if matches!(parent(), Parent::Group) {
        tw!("gap-4")
    } else {
        Class::EMPTY
    };
    let merged = {
        let user = class;
        move || GROUP_CLASS.merge(gap.clone()).merge(user.get())
    };
    let wide = signal(false);
    provide_context(GroupIsWide(wide));
    provide_context(Parent::Group);
    let measure = move |cx: &mut rui::EventCtx<'_>| {
        if let Some(event) = cx.resize() {
            let next = event.size.width >= ROW_WIDTH;
            if wide.get_untracked() != next {
                wide.set(next);
            }
        }
    };
    view! {
        <div class={merged} on:resize={measure}>{children}</div>
    }
}

/// A control with its label, description, and error.
///
/// `invalid` and `disabled` apply to the control and the texts. `class` is
/// reactive.
#[component]
pub fn Field(
    #[prop(default)] orientation: Orientation,
    #[prop(default)] disabled: Prop<bool>,
    #[prop(default)] invalid: Prop<bool>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let wide = use_context::<GroupIsWide>();
    let row = Prop::closure(move || match orientation {
        Orientation::Vertical => false,
        Orientation::Horizontal => true,
        Orientation::Responsive => wide.is_some_and(|wide| wide.0.get()),
    });
    let contents = signal(0);
    provide_context(Parent::Field {
        row: row.clone(),
        contents,
    });
    let merged = {
        let user = class;
        move || {
            let layout = match (row.get(), contents.get()) {
                (false, _) => tw!("flex-col"),
                (true, 0) => tw!("flex-row items-center"),
                (true, _) => tw!("flex-row items-start"),
            };
            FIELD_CLASS.merge(layout).merge(user.get())
        }
    };
    field::Root(
        field::RootProps::builder()
            .disabled(disabled)
            .invalid(invalid)
            .class(merged)
            .children(children)
            .build(),
    )
}

/// The texts of a horizontal field as one column. `class` is reactive.
#[component]
pub fn FieldContent(class: Prop<Class>, children: rui::Children) -> impl View {
    if let Parent::Field { contents, .. } = parent() {
        contents.update(|count| *count += 1);
        on_cleanup(move || contents.update(|count| *count -= 1));
    }
    provide_context(Parent::Other);
    let merged = {
        let user = class;
        move || CONTENT_CLASS.merge(user.get())
    };
    view! {
        <div class={merged}>{children}</div>
    }
}

/// Width of a label or title that sits directly in a field.
fn label_width() -> impl Fn() -> Class + Clone {
    let parent = parent();
    move || match &parent {
        Parent::Field { row, .. } if row.get() => tw!("flex-auto"),
        Parent::Field { .. } => tw!("w-full"),
        _ => Class::EMPTY,
    }
}

fn part<M>(
    class: impl rui::reactive::IntoProp<Class, M>,
    children: rui::Children,
) -> field::PartProps {
    field::PartProps::builder()
        .class(class)
        .children(children)
        .build()
}

/// The label of a field; a click focuses or toggles the control.
///
/// Around a whole [`Field`] it draws a card that is the click area of the
/// control and highlights while that is checked. `class` is reactive.
#[component]
pub fn FieldLabel(class: Prop<Class>, children: rui::Children) -> impl View {
    let width = label_width();
    let merged = {
        let user = class;
        move || LABEL_CLASS.merge(width()).merge(user.get())
    };
    provide_context(Parent::Other);
    let label = view! { <Label class={merged}>{children}</Label> };
    field::Label(
        field::PartProps::builder()
            .as_child(true)
            .children(rui::Children::new().child(label))
            .build(),
    )
}

/// A title inside a [`FieldLabel`] card or next to a control. It names the
/// control like a label but does not react to clicks. `class` is reactive.
#[component]
pub fn FieldTitle(class: Prop<Class>, children: rui::Children) -> impl View {
    let width = label_width();
    let merged = {
        let user = class;
        move || TITLE_CLASS.merge(width()).merge(user.get())
    };
    field::Title(part(merged, children))
}

/// The help text of a field or a set. `class` is reactive.
#[component]
pub fn FieldDescription(class: Prop<Class>, children: rui::Children) -> impl View {
    let legend = match parent() {
        Parent::Set { legend, .. } => Some(legend),
        _ => None,
    };
    let merged = {
        let user = class;
        move || {
            let margin = match legend.and_then(|legend| legend.get()) {
                Some(Variant::Legend) => tw!("-mt-1.5"),
                _ => Class::EMPTY,
            };
            DESCRIPTION_CLASS.merge(margin).merge(user.get())
        }
    };
    field::Description(part(merged, children))
}

/// The error of a field, with the role `alert`.
///
/// Takes its text as children or as the list `errors`. A list without entries
/// shows nothing, one entry is a text, and several are a list in which each
/// text appears once. `class` is reactive.
#[component]
pub fn FieldError(
    #[prop(default)] errors: Prop<Vec<String>>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        Prop::closure(move || ERROR_CLASS.merge(user.get()))
    };
    if !children.is_empty() {
        return rui::AnyView::new(field::Error(part(merged, children)));
    }
    let unique = memo(move || {
        let mut unique: Vec<String> = Vec::new();
        for error in errors.get() {
            if !error.is_empty() && !unique.contains(&error) {
                unique.push(error);
            }
        }
        unique
    });
    rui::AnyView::new(view! {
        <Show when={move || unique.with(|errors| !errors.is_empty())}>
            {field::Error(part(merged.clone(), rui::Children::new().child(error_texts(unique))))}
        </Show>
    })
}

/// One error as text, several as a list with dots.
fn error_texts(errors: Memo<Vec<String>>) -> impl View {
    let is_list = move || errors.with(|errors| errors.len() > 1);
    view! {
        <>
        <Show when={is_list}>
            <div class="ml-4 flex flex-col gap-1">
                <For each={move || errors.get()} key={|error: &String| error.clone()}>
                    <div class="relative">
                        <span class="absolute -left-3 top-2 size-1 rounded-full bg-destructive" />
                        {item.clone()}
                    </div>
                </For>
            </div>
        </Show>
        <Show when={move || !is_list()}>
            <span>{move || errors.with(|errors| errors.first().cloned().unwrap_or_default())}</span>
        </Show>
        </>
    }
}

/// A line between two fields of a [`FieldGroup`], with an optional text in the
/// middle. `class` is reactive.
#[component]
pub fn FieldSeparator(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || SEPARATOR_CLASS.merge(user.get())
    };
    let text = (!children.is_empty())
        .then(|| view! { <span class={SEPARATOR_TEXT_CLASS}>{children}</span> });
    view! {
        <div class={merged}>
            <Separator class="absolute inset-0 top-1/2" />
            {text}
        </div>
    }
}

/// A field story with a description and an error.
#[story]
pub fn default() -> impl View {
    use super::input::{Input, InputProps};
    view! {
        <FieldSet class="w-80">
            <FieldLegend>"Profile"</FieldLegend>
            <FieldDescription>"Other members see these details."</FieldDescription>
            <FieldGroup>
                <Field>
                    <FieldLabel>"Full name"</FieldLabel>
                    <Input placeholder="Ada Lovelace" />
                    <FieldDescription>"The name on invoices and emails."</FieldDescription>
                </Field>
                <Field invalid=true>
                    <FieldLabel>"Username"</FieldLabel>
                    <Input value="ada" />
                    <FieldError>"Choose another username."</FieldError>
                </Field>
            </FieldGroup>
        </FieldSet>
    }
}
```
::

## Installation

:cli-command{command="add field"}

## Ownership

Copies the component source to `src/ui/field.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot field --story default`
