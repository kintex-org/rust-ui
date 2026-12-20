---
title: "Dropdown Menu"
description: "Dropdown menu with trigger, content, items, checkbox and radio items, label, separator, and submenu"
name: "dropdown-menu"
module: "src/ui/dropdown_menu.rs"
group: "Overlays"
order: 4
categories: ["overlay","navigation"]
stories: ["default"]
---

::component-preview{name="dropdown-menu" story="default"}
```rust
// Dropdown menu — reference registry component.
//
// Copied into projects by `cargo rui add dropdown-menu`; from then on the
// code belongs to the project. Built on the `menu` primitive (`Root`,
// `Trigger`, `Content`, `Item`, `CheckboxItem`, `RadioGroup`, `RadioItem`,
// `Label`, `Separator`, `Sub`, `SubTrigger`, `SubContent`), so arrow-key
// navigation, type-ahead, submenus, and focus return come from the primitive.
// Classes follow the shadcn/ui dropdown menu and use the `popover`, `popover-foreground`, `accent`,
// `accent-foreground`, and `muted-foreground` tokens. Checkbox items render
// a checkmark SVG, radio items render a circular dot SVG, and submenu
// triggers render a trailing chevron. `class` is reactive on every part.

use rui::prelude::*;
use rui::primitives::menu::{
    CheckboxItem, CheckboxItemProps, Content, ContentProps, Item, ItemProps, Label, LabelProps,
    RadioGroup, RadioGroupProps, RadioItem, RadioItemProps, Root, RootProps, Separator,
    SeparatorProps, Sub, SubContent, SubContentProps, SubProps, SubTrigger, SubTriggerProps,
    Trigger, TriggerProps,
};
pub use rui::primitives::popper::{Align, Side};

/// Checkmark icon; the stroke follows the text color.
const CHECK_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M20 6 9 17l-5-5\"/></svg>";

/// Dot of the selected radio item; it has the text color.
const DOT_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"currentColor\"><circle cx=\"12\" cy=\"12\" r=\"11\"/></svg>";

/// Trailing chevron of submenu triggers.
const CHEVRON_RIGHT_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"m9 18 6-6-6-6\"/></svg>";

const CONTENT_CLASS: Class = tw!("z-50 min-w-[8rem] overflow-x-hidden overflow-y-auto rounded-md border border-border bg-popover p-1 text-popover-foreground shadow-md data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=closed]:zoom-out-95 data-[side=bottom]:slide-in-from-top-2 data-[side=left]:slide-in-from-right-2 data-[side=right]:slide-in-from-left-2 data-[side=top]:slide-in-from-bottom-2 motion-reduce:animate-none");
variants! {
    ItemStyle {
        base: "flex cursor-default select-none items-center gap-2 rounded-sm px-2 py-1.5 text-sm outline-none data-[highlighted=true]:bg-accent data-[highlighted=true]:text-accent-foreground data-[disabled=true]:pointer-events-none data-[disabled=true]:opacity-50",
        variant: {
            default: "relative",
            destructive: "relative text-destructive data-[highlighted=true]:bg-destructive/10 data-[highlighted=true]:text-destructive dark:data-[highlighted=true]:bg-destructive/20",
        },
    }
}
const CHECK_ITEM_CLASS: Class = tw!("relative flex cursor-default select-none items-center gap-2 rounded-sm py-1.5 pl-8 pr-2 text-sm outline-none data-[highlighted=true]:bg-accent data-[highlighted=true]:text-accent-foreground data-[disabled=true]:pointer-events-none data-[disabled=true]:opacity-50");
const INDICATOR_CLASS: Class = tw!("pointer-events-none absolute left-2 flex size-3.5 items-center justify-center");
const SHORTCUT_CLASS: Class = tw!("ml-auto text-xs tracking-widest text-muted-foreground");
const LABEL_CLASS: Class = tw!("px-2 py-1.5 text-sm font-medium");
const SEPARATOR_CLASS: Class = tw!("-mx-1 my-1 h-px bg-border");
const TRIGGER_CLASS: Class = tw!("inline-flex h-9 shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md px-4 py-2 text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none border border-border bg-background text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground dark:border-input dark:bg-input/30 dark:hover:bg-input/50");
const SUB_CONTENT_CLASS: Class = tw!("shadow-lg");
const SUB_TRIGGER_CLASS: Class = tw!("relative flex cursor-default select-none items-center gap-2 rounded-sm px-2 py-1.5 text-sm outline-none data-[highlighted=true]:bg-accent data-[highlighted=true]:text-accent-foreground data-[disabled=true]:pointer-events-none data-[disabled=true]:opacity-50 data-[state=open]:bg-accent data-[state=open]:text-accent-foreground");

/// The value a radio group shares with its items for the indicator dot.
#[derive(Clone)]
struct RadioValue {
    value: Prop<String>,
}

/// Composes a checkable item body: the indicator icon plus the user children
/// or, when they are empty, the label text.
fn indicator_item_body(
    display: Prop<bool>,
    icon: &'static str,
    icon_class: Class,
    text: String,
    children: rui::Children,
) -> rui::Children {
    let indicator = view! {
        <span class={INDICATOR_CLASS}>
            <Show when={display}>
                <svg src={icon} class={icon_class.clone()} />
            </Show>
        </span>
    };
    let mut body = rui::Children::new().child(indicator);
    if children.is_empty() {
        body = body.child(rui::text(text));
    } else {
        body = body.child(children);
    }
    body
}

/// The dropdown menu root holding the open state.
///
/// A reactive `open` (a signal, memo, prop, or closure) controls the menu; a
/// plain boolean sets the initial state of an uncontrolled menu.
/// `on_open_change` fires with the requested state, and `class` is reactive.
#[component]
pub fn DropdownMenu(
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

/// The button that opens the menu.
///
/// `label` names the trigger for assistive technology when it is not empty,
/// `disabled` blocks opening, and `as_child` lets the trigger adopt its
/// first child element instead of rendering its own outline button. `class`
/// is reactive.
#[component]
pub fn DropdownMenuTrigger(
    #[prop(default)] label: String,
    #[prop(default)] disabled: Prop<bool>,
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
        .disabled(disabled)
        .as_child(as_child)
        .class(merged)
        .children(children);
    if !label.is_empty() {
        builder = builder.label(label);
    }
    Trigger(builder.build())
}

/// The floating menu panel with role `menu`.
///
/// `side` and `align` override the primitive placement defaults (bottom,
/// start). The panel stays mounted while closed and is hidden through the
/// primitive, so items keep their registration. `class` is reactive and
/// merges over the panel style.
#[component]
pub fn DropdownMenuContent(
    side: Option<Side>,
    align: Option<Align>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || CONTENT_CLASS.merge(user.get())
    };
    let mut builder = ContentProps::builder()
        .offset(4.0)
        .class(merged)
        .children(children);
    if let Some(side) = side {
        builder = builder.side(side);
    }
    if let Some(align) = align {
        builder = builder.align(align);
    }
    Content(builder.build())
}

/// One menu entry with role `menuitem`.
///
/// `variant` is [`Variant::Default`] or [`Variant::Destructive`].
/// `value` identifies the entry in `on_select` and defaults to the label;
/// `label` names the entry for assistive technology and type-ahead. When
/// `children` are empty the label text is rendered. `disabled` skips the
/// entry in every navigation, and `class` is reactive.
#[component]
pub fn DropdownMenuItem(
    #[prop(default)] variant: Variant,
    #[prop(default)] value: String,
    #[prop(default)] label: String,
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
    on_select: rui::Callback<String>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || ItemStyle::new(variant).merge(user.get())
    };
    let text = if label.is_empty() {
        value.clone()
    } else {
        label.clone()
    };
    let mut builder = ItemProps::builder()
        .disabled(disabled)
        .class(merged)
        .on_select(move |next: String| on_select.call(next));
    if !value.is_empty() {
        builder = builder.value(value.clone());
    }
    if !label.is_empty() {
        builder = builder.label(label.clone());
    }
    let body = if children.is_empty() {
        rui::Children::new().child(rui::text(text))
    } else {
        children
    };
    Item(builder.children(body).build())
}

/// A menu entry with a checkmark and role `menuitemcheckbox`.
///
/// A reactive `checked` (a signal, memo, prop, or closure) controls the
/// entry; a plain boolean sets the initial state of an uncontrolled entry,
/// whose changes reach the checkmark through a mirrored signal.
/// `on_checked_change` fires with the next state. `value` and `label` follow
/// [`DropdownMenuItem`], and `class` is reactive.
#[component]
pub fn DropdownMenuCheckboxItem(
    #[prop(default)] value: String,
    #[prop(default)] label: String,
    #[prop(default)] checked: Prop<bool>,
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
    on_checked_change: rui::Callback<bool>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || CHECK_ITEM_CLASS.merge(user.get())
    };
    let text = if label.is_empty() {
        value.clone()
    } else {
        label.clone()
    };
    let mut builder = CheckboxItemProps::builder()
        .disabled(disabled)
        .class(merged);
    if !value.is_empty() {
        builder = builder.value(value.clone());
    }
    if !label.is_empty() {
        builder = builder.label(label.clone());
    }
    let display: Prop<bool> = match &checked {
        Prop::Value(initial) => {
            let mirror = signal(*initial);
            let write = mirror;
            let forward = on_checked_change.clone();
            builder = builder
                .default_checked(*initial)
                .on_checked_change(move |next: bool| {
                    write.set(next);
                    forward.call(next);
                });
            write.into_prop()
        }
        _ => {
            let forward = on_checked_change.clone();
            builder = builder
                .checked(checked.clone())
                .on_checked_change(move |next: bool| forward.call(next));
            checked.clone()
        }
    };
    let body = indicator_item_body(display, CHECK_SVG, tw!("size-4"), text, children);
    CheckboxItem(builder.children(body).build())
}

/// A group of exclusive radio entries with role `group`.
///
/// A reactive `value` controls the selection; a plain string sets the initial
/// value of an uncontrolled group, whose changes reach the item indicators
/// through a mirrored signal. `on_value_change` fires with the newly selected
/// value, `label` names the group, and `class` is reactive.
#[component]
pub fn DropdownMenuRadioGroup(
    #[prop(default)] value: Prop<String>,
    #[prop(default)] label: String,
    class: Prop<Class>,
    on_value_change: rui::Callback<String>,
    children: rui::Children,
) -> impl View {
    let mut builder = RadioGroupProps::builder().class(class).children(children);
    if !label.is_empty() {
        builder = builder.label(label);
    }
    let display: Prop<String> = match &value {
        Prop::Value(initial) => {
            let mirror = signal(initial.clone());
            let write = mirror;
            let forward = on_value_change.clone();
            builder =
                builder
                    .default_value(initial.clone())
                    .on_value_change(move |next: String| {
                        write.set(next.clone());
                        forward.call(next);
                    });
            write.into_prop()
        }
        _ => {
            let forward = on_value_change.clone();
            builder = builder
                .value(value.clone())
                .on_value_change(move |next: String| forward.call(next));
            value.clone()
        }
    };
    provide_context(RadioValue { value: display });
    RadioGroup(builder.build())
}

/// One exclusive entry with role `menuitemradio`.
///
/// `value` is required and selects this entry in its
/// [`DropdownMenuRadioGroup`]; `label` names the entry and is rendered when
/// `children` are empty. The indicator dot follows the group value, and
/// `class` is reactive.
#[component]
pub fn DropdownMenuRadioItem(
    value: String,
    #[prop(default)] label: String,
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let radio = use_context::<RadioValue>()
        .expect("DropdownMenuRadioItem must be placed inside DropdownMenuRadioGroup");
    let merged = {
        let user = class;
        move || CHECK_ITEM_CLASS.merge(user.get())
    };
    let text = if label.is_empty() {
        value.clone()
    } else {
        label.clone()
    };
    let display = {
        let radio = radio.clone();
        let value = value.clone();
        Prop::closure(move || radio.value.get() == value)
    };
    let mut builder = RadioItemProps::builder()
        .value(value.clone())
        .disabled(disabled)
        .class(merged);
    if !label.is_empty() {
        builder = builder.label(label.clone());
    }
    let body = indicator_item_body(display, DOT_SVG, tw!("size-2"), text, children);
    RadioItem(builder.children(body).build())
}

/// A keyboard shortcut at the trailing edge of an item.
///
/// With a `shortcut`, it shows the platform-aware label and exposes the spoken
/// label to assistive technology; without one it shows `children`. It
/// registers no shortcut; the application handles the keys. `class` is
/// reactive.
#[component]
pub fn DropdownMenuShortcut(
    #[prop(default)] shortcut: Option<Shortcut>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || SHORTCUT_CLASS.merge(user.get())
    };
    let mut body = children;
    let mut spoken = None;
    if body.is_empty()
        && let Some(shortcut) = shortcut
    {
        spoken = Some(shortcut.spoken_label());
        body = body.child(rui::text(shortcut.label()));
    }
    let mut element = view! { <span class={merged}>{body}</span> };
    if let Some(spoken) = spoken {
        element = element.label(spoken);
    }
    element
}

/// A non-interactive section label inside the menu.
///
/// `class` is reactive and merges over the label style.
#[component]
pub fn DropdownMenuLabel(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || LABEL_CLASS.merge(user.get())
    };
    Label(
        LabelProps::builder()
            .class(merged)
            .children(children)
            .build(),
    )
}

/// A horizontal rule between menu entries.
///
/// `class` is reactive and merges over the separator style.
#[component]
pub fn DropdownMenuSeparator(class: Prop<Class>) -> impl View {
    let merged = {
        let user = class;
        move || SEPARATOR_CLASS.merge(user.get())
    };
    Separator(SeparatorProps::builder().class(merged).build())
}

/// A submenu root; place a [`DropdownMenuSubTrigger`] and a
/// [`DropdownMenuSubContent`] inside.
///
/// The submenu is uncontrolled and opens on hover, right arrow, or Enter.
/// `class` is reactive.
#[component]
pub fn DropdownMenuSub(class: Prop<Class>, children: rui::Children) -> impl View {
    Sub(SubProps::builder().class(class).children(children).build())
}

/// The entry that opens a submenu, with a trailing chevron icon.
///
/// `label` names the entry for assistive technology and type-ahead when it is
/// not empty, `disabled` blocks the submenu, and `class` is reactive.
#[component]
pub fn DropdownMenuSubTrigger(
    #[prop(default)] label: String,
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || SUB_TRIGGER_CLASS.merge(user.get())
    };
    let mut body = rui::Children::new();
    if children.is_empty() {
        body = body.child(rui::text(label.clone()));
    } else {
        body = body.child(children);
    }
    body = body.child(view! {
        <svg src={CHEVRON_RIGHT_SVG} class="ml-auto size-4 shrink-0 text-muted-foreground" />
    });
    let mut builder = SubTriggerProps::builder()
        .disabled(disabled)
        .class(merged)
        .children(body);
    if !label.is_empty() {
        builder = builder.label(label);
    }
    SubTrigger(builder.build())
}

/// The floating panel of a submenu with role `menu`.
///
/// `class` is reactive and merges over the panel style.
#[component]
pub fn DropdownMenuSubContent(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || CONTENT_CLASS.merge(SUB_CONTENT_CLASS).merge(user.get())
    };
    SubContent(
        SubContentProps::builder()
            .class(merged)
            .children(children)
            .build(),
    )
}

/// A menu story with items, a checkbox entry, a radio group, and a submenu.
#[story]
pub fn default() -> impl View {
    let wrap = signal(true);
    let theme = signal(String::from("system"));
    let profile = Shortcut::parse("CmdOrCtrl+Shift+P").expect("valid shortcut");
    view! {
        <DropdownMenu>
            <DropdownMenuTrigger label="Open menu">"Open menu"</DropdownMenuTrigger>
            <DropdownMenuContent align={Align::Start}>
                <DropdownMenuLabel>"My Account"</DropdownMenuLabel>
                <DropdownMenuSeparator />
                <DropdownMenuItem value="profile" label="Profile">
                    "Profile"
                    <DropdownMenuShortcut shortcut={profile} />
                </DropdownMenuItem>
                <DropdownMenuCheckboxItem
                    value="wrap"
                    label="Word wrap"
                    checked={wrap}
                    on_checked_change={move |next: bool| wrap.set(next)}
                />
                <DropdownMenuSeparator />
                <DropdownMenuRadioGroup
                    label="Theme"
                    value={theme}
                    on_value_change={move |next: String| theme.set(next)}
                >
                    <DropdownMenuRadioItem value="light" label="Light" />
                    <DropdownMenuRadioItem value="dark" label="Dark" />
                    <DropdownMenuRadioItem value="system" label="System" />
                </DropdownMenuRadioGroup>
                <DropdownMenuSeparator />
                <DropdownMenuSub>
                    <DropdownMenuSubTrigger label="More">"More"</DropdownMenuSubTrigger>
                    <DropdownMenuSubContent>
                        <DropdownMenuItem value="about" label="About">
                            "About"
                        </DropdownMenuItem>
                    </DropdownMenuSubContent>
                </DropdownMenuSub>
                <DropdownMenuSeparator />
                <DropdownMenuItem value="delete" label="Delete" variant={Variant::Destructive} />
            </DropdownMenuContent>
        </DropdownMenu>
    }
}
```
::

## Installation

:cli-command{command="add dropdown-menu"}

## Ownership

Copies the component source to `src/ui/dropdown_menu.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot dropdown-menu --story default`
