---
title: "Command"
description: "Command palette with search field, filtered groups, empty and loading messages, shortcuts, and a dialog variant"
name: "command"
module: "src/ui/command.rs"
group: "Overlays"
order: 9
categories: ["navigation","overlay"]
stories: ["default","empty","async_loading","dialog"]
---

::component-preview{name="command" story="default"}
```rust
// Command — reference registry component.
//
// Copied into projects by `cargo rui add command`; from then on the code
// belongs to the project. Built on the `command` primitive (`Root`, `Input`,
// `List`, `Empty`, `Loading`, `Group`, `Item`, `Separator`), so filtering,
// document-order navigation, selection, live regions, and the combobox and
// listbox roles come from the primitive. `CommandDialog` composes the registry
// dialog item. Classes follow the shadcn/ui command. Differences from
// shadcn/ui:
// - Child selectors (`[&_[cmdk-group-heading]]:…`, `[&_svg]:…`) do not exist.
//   The heading receives its classes through `heading_class`, and the optional
//   `icon` of an item carries its size and muted color itself; icons placed in
//   the children are not styled.
// - `sr-only` does not exist; the dialog header uses an absolute, 1 px,
//   transparent box that stays in the accessibility tree and is mounted inside
//   the content, so it exists only while the dialog is open.
// - `CommandDialog` rebuilds its body through a `content` factory like the
//   registry dialog item, because the primitive unmounts the layer on close.
//   The dialog-specific sizes that shadcn/ui expresses with child selectors
//   are applied by the parts through a context; the group spacing between
//   sibling groups (`… ~ [cmdk-group]:pt-0`) has no counterpart. It forwards
//   the command settings (`value`, callbacks, highlight, `filter`,
//   `filtering`, `loops`); an uncontrolled search starts again from its
//   initial value after close and reopen, while a controlled value stays with
//   the app.
// - `placeholder:text-muted-foreground` and `scroll-py-1` are missing from the
//   style engine and are omitted, and `border-b` gets the explicit
//   `border-border` color. `CommandLoading` has no shadcn/ui counterpart and
//   follows `CommandEmpty` (`py-6 text-center text-sm`).
// - `CommandShortcut` shows an optional `Shortcut` or its children; it
//   registers no shortcut.
// `class` is reactive on every part.

use rui::prelude::*;
use rui::IntoCallback;
use rui::primitives::command::{
    Empty as CommandEmptyPrimitive, Group as CommandGroupPrimitive,
    Input as CommandInputPrimitive, Item as CommandItemPrimitive, List as CommandListPrimitive,
    Loading as CommandLoadingPrimitive, PartProps, Root as CommandRootPrimitive, RootProps,
    Separator as CommandSeparatorPrimitive,
};
use rui::primitives::focus_scope::{FocusScope, FocusScopeProps};

use super::dialog::{
    Dialog, DialogContent, DialogContentProps, DialogDescription, DialogDescriptionProps,
    DialogHeader, DialogHeaderProps, DialogOverlay, DialogOverlayProps, DialogProps, DialogTitle,
    DialogTitleProps,
};

pub use rui::primitives::command::FilterFn;

const COMMAND_CLASS: Class = tw!(
    "flex h-full w-full flex-col overflow-hidden rounded-md bg-popover text-popover-foreground"
);
const DIALOG_CONTENT_CLASS: Class = tw!("overflow-hidden p-0");
const SR_ONLY_CLASS: Class = tw!(
    "absolute h-px w-px overflow-hidden opacity-0 pointer-events-none"
);
const INPUT_WRAPPER_CLASS: Class =
    tw!("flex h-9 items-center gap-2 border-b border-border px-3");
const INPUT_WRAPPER_DIALOG_CLASS: Class = tw!("h-12");
const SEARCH_ICON_CLASS: Class = tw!("size-4 shrink-0 opacity-50");
const SEARCH_ICON_DIALOG_CLASS: Class = tw!("size-5");
const INPUT_CLASS: Class = tw!(
    "flex h-10 w-full overflow-hidden rounded-md bg-transparent py-3 text-sm outline-hidden disabled:cursor-not-allowed disabled:opacity-50"
);
const INPUT_DIALOG_CLASS: Class = tw!("h-12");
const LIST_CLASS: Class = tw!("max-h-[300px] overflow-x-hidden overflow-y-auto");
const EMPTY_CLASS: Class = tw!("py-6 text-center text-sm");
const LOADING_CLASS: Class = tw!("py-6 text-center text-sm");
const GROUP_CLASS: Class = tw!("overflow-hidden p-1 text-foreground");
const GROUP_DIALOG_CLASS: Class = tw!("px-2");
const GROUP_HEADING_CLASS: Class = tw!("px-2 py-1.5 text-xs font-medium text-muted-foreground");
const SEPARATOR_CLASS: Class = tw!("-mx-1 h-px bg-border");
const ITEM_CLASS: Class = tw!(
    "relative flex cursor-default items-center gap-2 rounded-sm px-2 py-1.5 text-sm outline-hidden select-none data-[disabled=true]:pointer-events-none data-[disabled=true]:opacity-50 data-[selected=true]:bg-accent data-[selected=true]:text-accent-foreground"
);
const ITEM_DIALOG_CLASS: Class = tw!("py-3");
const ITEM_ICON_CLASS: Class =
    tw!("pointer-events-none size-4 shrink-0 text-muted-foreground");
const ITEM_ICON_DIALOG_CLASS: Class = tw!("size-5");
const SHORTCUT_CLASS: Class = tw!("ml-auto text-xs tracking-widest text-muted-foreground");
const TRIGGER_CLASS: Class = tw!(
    "inline-flex h-9 shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md border border-border bg-background px-4 py-2 text-sm font-medium text-foreground shadow-xs transition-all outline-none hover:bg-accent hover:text-accent-foreground motion-reduce:transition-none"
);

/// Context marking command parts that live inside [`CommandDialog`].
#[derive(Clone, Copy)]
struct InCommandDialog;

/// The command root providing search, filtering, and highlight state.
///
/// A reactive `value` (a signal, memo, prop, or closure) controls the search
/// text; a plain string sets the initial text of an uncontrolled command.
/// `on_value_change` fires with the edited text. `highlighted_value` and
/// `on_highlighted_value_change` do the same for the highlighted item value.
/// `filter` replaces `rui::primitives::command::default_filter`, `filtering(false)` keeps every item
/// visible for asynchronous results, and `loops` makes arrow navigation wrap.
/// `class` is reactive and merges over the root style.
#[component]
pub fn Command(
    #[prop(default)] value: Prop<String>,
    on_value_change: rui::Callback<String>,
    #[prop(default)] highlighted_value: Prop<Option<String>>,
    on_highlighted_value_change: rui::Callback<Option<String>>,
    filter: Option<FilterFn>,
    #[prop(default = true)] filtering: Prop<bool>,
    #[prop(default)] loops: bool,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || COMMAND_CLASS.merge(user.get())
    };
    let mut builder = RootProps::builder()
        .class(merged)
        .filtering(filtering)
        .loops(loops)
        .on_value_change(move |next: String| on_value_change.call(next))
        .on_highlighted_value_change(move |next: Option<String>| {
            on_highlighted_value_change.call(next)
        })
        .children(children);
    if let Prop::Value(initial) = &value {
        builder = builder.default_value(initial.clone());
    } else {
        builder = builder.value(value.clone());
    }
    if let Prop::Value(initial) = &highlighted_value {
        if let Some(initial) = initial {
            builder = builder.default_highlighted_value(initial.clone());
        }
    } else {
        builder = builder.highlighted_value(highlighted_value.clone());
    }
    if let Some(filter) = filter {
        let filter = filter.clone();
        builder = builder.filter(move |value: &str, search: &str, keywords: &[String]| {
            filter(value, search, keywords)
        });
    }
    CommandRootPrimitive(builder.build())
}

/// Props for [`CommandDialog`].
pub struct CommandDialogProps {
    open: Prop<bool>,
    title: Prop<String>,
    description: Prop<String>,
    show_close_button: bool,
    class: Prop<Class>,
    on_open_change: rui::Callback<bool>,
    value: Prop<String>,
    on_value_change: rui::Callback<String>,
    highlighted_value: Prop<Option<String>>,
    on_highlighted_value_change: rui::Callback<Option<String>>,
    filter: Option<FilterFn>,
    filtering: Prop<bool>,
    loops: bool,
    content: std::rc::Rc<dyn Fn() -> AnyView>,
}

/// Builder for [`CommandDialogProps`].
#[derive(Default)]
pub struct CommandDialogPropsBuilder {
    open: Option<Prop<bool>>,
    title: Option<Prop<String>>,
    description: Option<Prop<String>>,
    show_close_button: Option<bool>,
    class: Option<Prop<Class>>,
    on_open_change: Option<rui::Callback<bool>>,
    value: Option<Prop<String>>,
    on_value_change: Option<rui::Callback<String>>,
    highlighted_value: Option<Prop<Option<String>>>,
    on_highlighted_value_change: Option<rui::Callback<Option<String>>>,
    filter: Option<FilterFn>,
    filtering: Option<Prop<bool>>,
    loops: Option<bool>,
    content: Option<std::rc::Rc<dyn Fn() -> AnyView>>,
}

impl CommandDialogProps {
    /// Creates a builder with all props unset.
    pub fn builder() -> CommandDialogPropsBuilder {
        CommandDialogPropsBuilder::default()
    }
}

impl CommandDialogPropsBuilder {
    /// Sets the controlled open state, or the initial state of an uncontrolled
    /// dialog for a plain boolean.
    pub fn open<M>(mut self, open: impl IntoProp<bool, M>) -> Self {
        self.open = Some(open.into_prop());
        self
    }

    /// Sets the accessible dialog title (default `"Command Palette"`).
    pub fn title<M>(mut self, title: impl IntoProp<String, M>) -> Self {
        self.title = Some(title.into_prop());
        self
    }

    /// Sets the accessible dialog description.
    pub fn description<M>(mut self, description: impl IntoProp<String, M>) -> Self {
        self.description = Some(description.into_prop());
        self
    }

    /// Sets whether the dialog has a close button in its corner (default
    /// `true`).
    pub fn show_close_button(mut self, show: bool) -> Self {
        self.show_close_button = Some(show);
        self
    }

    /// Sets the class binding merged over the dialog content style.
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the callback fired with the requested open state.
    pub fn on_open_change<M>(mut self, callback: impl IntoCallback<bool, M>) -> Self {
        self.on_open_change = Some(callback.into_callback());
        self
    }

    /// Sets the controlled search text, or the initial text of an uncontrolled
    /// palette for a plain string. An uncontrolled palette starts again from
    /// this value each time the dialog opens; a controlled value stays with
    /// the app.
    pub fn value<M>(mut self, value: impl IntoProp<String, M>) -> Self {
        self.value = Some(value.into_prop());
        self
    }

    /// Sets the callback fired with the changed search text.
    pub fn on_value_change<M>(mut self, callback: impl IntoCallback<String, M>) -> Self {
        self.on_value_change = Some(callback.into_callback());
        self
    }

    /// Sets the controlled highlighted item value, or its initial value for an
    /// uncontrolled palette for a plain option.
    pub fn highlighted_value<M>(
        mut self,
        highlighted_value: impl IntoProp<Option<String>, M>,
    ) -> Self {
        self.highlighted_value = Some(highlighted_value.into_prop());
        self
    }

    /// Sets the callback fired with the requested highlighted value.
    pub fn on_highlighted_value_change<M>(
        mut self,
        callback: impl IntoCallback<Option<String>, M>,
    ) -> Self {
        self.on_highlighted_value_change = Some(callback.into_callback());
        self
    }

    /// Sets a custom filter replacing `rui::primitives::command::default_filter`.
    pub fn filter(mut self, filter: impl Into<Option<FilterFn>>) -> Self {
        self.filter = filter.into();
        self
    }

    /// Sets whether items are filtered by the search text (default `true`);
    /// disable it when results arrive asynchronously.
    pub fn filtering<M>(mut self, filtering: impl IntoProp<bool, M>) -> Self {
        self.filtering = Some(filtering.into_prop());
        self
    }

    /// Sets whether arrow navigation wraps past the first and last entry.
    pub fn loops(mut self, loops: bool) -> Self {
        self.loops = Some(loops);
        self
    }

    /// Sets the command body factory. It runs on every open, because the
    /// dialog primitive unmounts the layer on close and static children cannot
    /// be mounted twice.
    pub fn content<V: View>(mut self, content: impl Fn() -> V + 'static) -> Self {
        self.content = Some(std::rc::Rc::new(move || AnyView::new(content())));
        self
    }

    /// Builds the props; an unset `content` yields an empty palette.
    pub fn build(self) -> CommandDialogProps {
        CommandDialogProps {
            open: self.open.unwrap_or(Prop::Value(false)),
            title: self
                .title
                .unwrap_or_else(|| Prop::Value(String::from("Command Palette"))),
            description: self.description.unwrap_or_else(|| {
                Prop::Value(String::from("Search for a command to run..."))
            }),
            show_close_button: self.show_close_button.unwrap_or(true),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            on_open_change: self
                .on_open_change
                .unwrap_or_else(|| rui::Callback::new(|_| {})),
            value: self.value.unwrap_or(Prop::Value(String::new())),
            on_value_change: self
                .on_value_change
                .unwrap_or_else(|| rui::Callback::new(|_: String| {})),
            highlighted_value: self.highlighted_value.unwrap_or(Prop::Value(None)),
            on_highlighted_value_change: self
                .on_highlighted_value_change
                .unwrap_or_else(|| rui::Callback::new(|_: Option<String>| {})),
            filter: self.filter,
            filtering: self.filtering.unwrap_or(Prop::Value(true)),
            loops: self.loops.unwrap_or(false),
            content: self
                .content
                .unwrap_or_else(|| std::rc::Rc::new(|| AnyView::new(()))),
        }
    }
}

/// A command palette inside a modal dialog.
///
/// The dialog title and description are mounted inside the content while the
/// dialog is open, hidden visually for assistive technology, so they name and
/// describe the modal without staying in the accessibility tree while it is
/// closed. The first focusable part, the [`CommandInput`], receives focus on
/// open; focus returns to the element that was focused before opening when the
/// dialog closes on Escape, on the close button, or through a controlled
/// `open`. Choosing an item closes the dialog when its `on_select` clears the
/// controlled `open` signal.
///
/// The command settings `value`, `on_value_change`, `highlighted_value`,
/// `on_highlighted_value_change`, `filter`, `filtering`, and `loops` have the
/// same meaning as on [`Command`]. The command body mounts with the dialog
/// layer: an uncontrolled search and highlight start again from their initial
/// values after close and reopen, while a controlled value keeps the state the
/// app holds. `class` is reactive and merges over the dialog content style.
#[allow(non_snake_case)]
pub fn CommandDialog(props: CommandDialogProps) -> impl View {
    let CommandDialogProps {
        open,
        title,
        description,
        show_close_button,
        class: user,
        on_open_change,
        value,
        on_value_change,
        highlighted_value,
        on_highlighted_value_change,
        filter,
        filtering,
        loops,
        content,
    } = props;
    let content_class = {
        let user = user;
        move || DIALOG_CONTENT_CLASS.merge(user.get())
    };
    let title_for_content = title;
    let description_for_content = description;
    let content_for_palette = std::rc::Rc::clone(&content);
    let value_for_palette = value;
    let on_value_change_for_palette = on_value_change;
    let highlighted_for_palette = highlighted_value;
    let on_highlighted_change_for_palette = on_highlighted_value_change;
    let filter_for_palette = filter;
    let filtering_for_palette = filtering;
    let loops_for_palette = loops;
    view! {
        <Dialog
            open={open}
            on_open_change={move |next: bool| on_open_change.call(next)}
        >
            <DialogOverlay />
            <DialogContent
                class={content_class}
                show_close_button={show_close_button}
                content={move || {
                    provide_context(InCommandDialog);
                    let body = content_for_palette();
                    let palette = view! {
                        <Command
                            value={value_for_palette.clone()}
                            on_value_change={on_value_change_for_palette.clone()}
                            highlighted_value={highlighted_for_palette.clone()}
                            on_highlighted_value_change={on_highlighted_change_for_palette.clone()}
                            filter={filter_for_palette.clone()}
                            filtering={filtering_for_palette.clone()}
                            loops={loops_for_palette}
                        >
                            {body}
                        </Command>
                    };
                    let scope = FocusScope(
                        FocusScopeProps::builder()
                            .trapped(false)
                            .auto_focus(false)
                            .restore(true)
                            .child(palette)
                            .build(),
                    );
                    view! {
                        <>
                            <DialogHeader class={SR_ONLY_CLASS}>
                                <DialogTitle>{text(title_for_content.clone())}</DialogTitle>
                                <DialogDescription>{text(description_for_content.clone())}</DialogDescription>
                            </DialogHeader>
                            {scope}
                        </>
                    }
                }}
            />
        </Dialog>
    }
}

/// The search field with the search icon in front of it.
///
/// `label` names the input for assistive technology, `placeholder` shows while
/// it is empty, `disabled` blocks editing, and `class` is reactive and merges
/// over the input style.
#[component]
pub fn CommandInput(
    #[prop(default)] label: Prop<String>,
    #[prop(default)] placeholder: Prop<String>,
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
) -> impl View {
    let in_dialog = use_context::<InCommandDialog>().is_some();
    let wrapper_class = if in_dialog {
        INPUT_WRAPPER_CLASS.merge(INPUT_WRAPPER_DIALOG_CLASS)
    } else {
        INPUT_WRAPPER_CLASS
    };
    let icon_class = if in_dialog {
        SEARCH_ICON_CLASS.merge(SEARCH_ICON_DIALOG_CLASS)
    } else {
        SEARCH_ICON_CLASS
    };
    let merged = {
        let user = class;
        move || {
            let base = if in_dialog {
                INPUT_CLASS.merge(INPUT_DIALOG_CLASS)
            } else {
                INPUT_CLASS
            };
            base.merge(user.get())
        }
    };
    let input = CommandInputPrimitive(
        rui::primitives::command::InputProps::builder()
            .label(label)
            .placeholder(placeholder)
            .disabled(disabled)
            .class(merged)
            .build(),
    );
    view! {
        <div class={wrapper_class}>
            <svg src={rui::icons::SEARCH.svg()} class={icon_class} />
            {input}
        </div>
    }
}

/// The scrollable list of commands with role `listbox`.
///
/// `label` names the list for assistive technology and `class` is reactive
/// and merges over the list style.
#[component]
pub fn CommandList(
    #[prop(default)] label: Prop<String>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let merged = {
        let user = class;
        move || LIST_CLASS.merge(user.get())
    };
    CommandListPrimitive(
        rui::primitives::command::ListProps::builder()
            .label(label)
            .class(merged)
            .children(children)
            .build(),
    )
}

/// The message shown while no command matches the search.
///
/// `class` is reactive and merges over the message style.
#[component]
pub fn CommandEmpty(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || EMPTY_CLASS.merge(user.get())
    };
    CommandEmptyPrimitive(
        PartProps::builder()
            .class(merged)
            .children(children)
            .build(),
    )
}

/// The message shown while asynchronous results are pending.
///
/// Mount it conditionally while loading. `class` is reactive and merges over
/// the message style.
#[component]
pub fn CommandLoading(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || LOADING_CLASS.merge(user.get())
    };
    CommandLoadingPrimitive(
        PartProps::builder()
            .class(merged)
            .children(children)
            .build(),
    )
}

/// A group of commands with an optional heading.
///
/// A group whose items are all filtered out hides together with its heading,
/// unless `force_mount` is true. `class` is reactive and merges over the group
/// style.
#[component]
pub fn CommandGroup(
    #[prop(default)] heading: Prop<String>,
    #[prop(default)] force_mount: Prop<bool>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let in_dialog = use_context::<InCommandDialog>().is_some();
    let merged = {
        let user = class;
        move || {
            let base = if in_dialog {
                GROUP_CLASS.merge(GROUP_DIALOG_CLASS)
            } else {
                GROUP_CLASS
            };
            base.merge(user.get())
        }
    };
    let mut builder = rui::primitives::command::GroupProps::builder()
        .force_mount(force_mount)
        .heading_class(GROUP_HEADING_CLASS)
        .class(merged)
        .children(children);
    match &heading {
        Prop::Value(value) if value.is_empty() => {}
        _ => builder = builder.heading(heading.clone()),
    }
    CommandGroupPrimitive(builder.build())
}

/// One command entry with role `option`.
///
/// `value` is the unique value filtered by default and passed to `on_select`;
/// `keywords` adds terms the filter also matches. `icon` shows a Lucide icon
/// in front of the children; without children the value is shown as text.
/// `disabled` entries are skipped by navigation, `force_mount` keeps the entry
/// visible during a search, and `class` is reactive and merges over the item
/// style.
#[component]
pub fn CommandItem(
    value: String,
    #[prop(default)] keywords: Vec<String>,
    #[prop(default)] disabled: Prop<bool>,
    #[prop(default)] force_mount: Prop<bool>,
    icon: Option<rui::icons::Icon>,
    class: Prop<Class>,
    on_select: rui::Callback<String>,
    children: rui::Children,
) -> impl View {
    let in_dialog = use_context::<InCommandDialog>().is_some();
    let merged = {
        let user = class;
        move || {
            let base = if in_dialog {
                ITEM_CLASS.merge(ITEM_DIALOG_CLASS)
            } else {
                ITEM_CLASS
            };
            base.merge(user.get())
        }
    };
    let icon_class = if in_dialog {
        ITEM_ICON_CLASS.merge(ITEM_ICON_DIALOG_CLASS)
    } else {
        ITEM_ICON_CLASS
    };
    let mut body = rui::Children::new();
    if let Some(icon) = icon {
        body = body.child(view! { <svg src={icon.svg()} class={icon_class} /> });
    }
    if children.is_empty() {
        body = body.child(rui::text(value.clone()));
    } else {
        body = body.child(children);
    }
    CommandItemPrimitive(
        rui::primitives::command::ItemProps::builder()
            .value(value)
            .keywords(keywords)
            .disabled(disabled)
            .force_mount(force_mount)
            .class(merged)
            .on_select(move |selected: String| on_select.call(selected))
            .children(body)
            .build(),
    )
}

/// A horizontal rule between command groups.
///
/// The separator hides while the search text is non-empty. `class` is
/// reactive and merges over the separator style.
#[component]
pub fn CommandSeparator(class: Prop<Class>) -> impl View {
    let merged = {
        let user = class;
        move || SEPARATOR_CLASS.merge(user.get())
    };
    CommandSeparatorPrimitive(PartProps::builder().class(merged).build())
}

/// A keyboard shortcut shown at the trailing edge of a command entry.
///
/// With a `shortcut`, it shows the platform-aware label and exposes the spoken
/// label to assistive technology; without one it shows `children`. It
/// registers no shortcut; the application handles the keys. `class` is reactive
/// and merges over the shortcut style.
#[component]
pub fn CommandShortcut(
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

/// A command palette story with groups, icons, shortcuts, a disabled entry,
/// and the empty message.
#[story]
pub fn default() -> impl View {
    use rui::icons::{CALENDAR, COPY, FOLDER, MOON, SETTINGS, TRASH_2};
    let calendar = Shortcut::parse("CmdOrCtrl+K").expect("valid shortcut");
    let copy = Shortcut::parse("CmdOrCtrl+C").expect("valid shortcut");
    let settings = Shortcut::parse("CmdOrCtrl+,").expect("valid shortcut");
    view! {
        <div class="h-[340px] w-[440px] rounded-md border border-border shadow-md">
            <Command>
                <CommandInput label="Search commands" placeholder="Type a command or search..." />
                <CommandList label="Commands">
                    <CommandEmpty>"No commands found."</CommandEmpty>
                    <CommandGroup heading="Suggestions">
                        <CommandItem value="calendar" icon={CALENDAR}>
                            "Open calendar"
                            <CommandShortcut shortcut={calendar} />
                        </CommandItem>
                        <CommandItem value="copy" icon={COPY}>
                            "Copy link"
                            <CommandShortcut shortcut={copy} />
                        </CommandItem>
                        <CommandItem value="delete" icon={TRASH_2} disabled=true>
                            "Delete project"
                        </CommandItem>
                        <CommandItem value="folder" icon={FOLDER}>
                            "Open folder"
                        </CommandItem>
                    </CommandGroup>
                    <CommandSeparator />
                    <CommandGroup heading="Settings">
                        <CommandItem value="settings" icon={SETTINGS}>
                            "Settings"
                            <CommandShortcut shortcut={settings} />
                        </CommandItem>
                        <CommandItem value="theme" icon={MOON}>
                            "Toggle theme"
                        </CommandItem>
                    </CommandGroup>
                </CommandList>
            </Command>
        </div>
    }
}

/// A command palette story without a matching entry.
#[story]
pub fn empty() -> impl View {
    use rui::icons::{CALENDAR, COPY, SETTINGS};
    let search = signal(String::from("zzz"));
    view! {
        <div class="h-[260px] w-[440px] rounded-md border border-border shadow-md">
            <Command value={search} on_value_change={move |next: String| search.set(next)}>
                <CommandInput label="Search commands" placeholder="Type a command or search..." />
                <CommandList label="Commands">
                    <CommandEmpty>"No commands found."</CommandEmpty>
                    <CommandGroup heading="Suggestions">
                        <CommandItem value="calendar" icon={CALENDAR}>"Open calendar"</CommandItem>
                        <CommandItem value="copy" icon={COPY}>"Copy link"</CommandItem>
                    </CommandGroup>
                    <CommandSeparator />
                    <CommandGroup heading="Settings">
                        <CommandItem value="settings" icon={SETTINGS}>"Settings"</CommandItem>
                    </CommandGroup>
                </CommandList>
            </Command>
        </div>
    }
}

/// A command palette story with asynchronous results while filtering is off.
#[story]
pub fn async_loading() -> impl View {
    let search = signal(String::from("ship"));
    view! {
        <div class="h-[260px] w-[440px] rounded-md border border-border shadow-md">
            <Command
                value={search}
                on_value_change={move |next: String| search.set(next)}
                filtering={false}
            >
                <CommandInput label="Search deployments" placeholder="Search deployments..." />
                <CommandList label="Deployments">
                    <CommandGroup heading="Results">
                        <CommandItem value="deploy-production" icon={rui::icons::DOWNLOAD}>
                            "Deploy to production"
                        </CommandItem>
                        <CommandItem value="deploy-staging" icon={rui::icons::DOWNLOAD}>
                            "Deploy to staging"
                        </CommandItem>
                    </CommandGroup>
                    <CommandSeparator />
                    <CommandLoading>"Syncing results..."</CommandLoading>
                </CommandList>
            </Command>
        </div>
    }
}

/// A command palette dialog story opened by a button or CmdOrCtrl+K.
#[story]
pub fn dialog() -> impl View {
    rui::view::component(
        "CommandPaletteStory",
        rui::view::SourceLocation::new(file!(), line!(), column!()),
        || {
            use rui::icons::{CALENDAR, COPY, MOON, SETTINGS, TRASH_2};
            use rui::primitives::pressable::{Pressable, PressableProps};
            let open = signal(false);
            let calendar = Shortcut::parse("CmdOrCtrl+K").expect("valid shortcut");
            let copy = Shortcut::parse("CmdOrCtrl+C").expect("valid shortcut");
            let settings = Shortcut::parse("CmdOrCtrl+,").expect("valid shortcut");
            use_shortcut(
                Shortcut::parse("CmdOrCtrl+K").expect("valid shortcut"),
                move |_cx| {
                    open.update(|value| *value = !*value);
                    true
                },
            )
            .allow_in_modal(true);
            view! {
                <div class="flex flex-col items-start gap-4">
                    <Pressable
                        label="Open command palette"
                        class={TRIGGER_CLASS}
                        on:press={move || open.set(true)}
                    >
                        "Open command palette"
                    </Pressable>
                    <CommandDialog
                        open={open}
                        on_open_change={move |next: bool| open.set(next)}
                        content={move || view! {
                            <>
                                <CommandInput label="Search commands" placeholder="Type a command or search..." />
                                <CommandList label="Commands">
                                    <CommandEmpty>"No commands found."</CommandEmpty>
                                    <CommandGroup heading="Suggestions">
                                        <CommandItem
                                            value="calendar"
                                            icon={CALENDAR}
                                            on_select={move |_: String| open.set(false)}
                                        >
                                            "Open calendar"
                                            <CommandShortcut shortcut={calendar} />
                                        </CommandItem>
                                        <CommandItem
                                            value="copy"
                                            icon={COPY}
                                            on_select={move |_: String| open.set(false)}
                                        >
                                            "Copy link"
                                            <CommandShortcut shortcut={copy} />
                                        </CommandItem>
                                        <CommandItem
                                            value="delete"
                                            icon={TRASH_2}
                                            disabled=true
                                        >
                                            "Delete project"
                                        </CommandItem>
                                    </CommandGroup>
                                    <CommandSeparator />
                                    <CommandGroup heading="Settings">
                                        <CommandItem
                                            value="settings"
                                            icon={SETTINGS}
                                            on_select={move |_: String| open.set(false)}
                                        >
                                            "Settings"
                                            <CommandShortcut shortcut={settings} />
                                        </CommandItem>
                                        <CommandItem
                                            value="theme"
                                            icon={MOON}
                                            on_select={move |_: String| open.set(false)}
                                        >
                                            "Toggle theme"
                                        </CommandItem>
                                    </CommandGroup>
                                </CommandList>
                            </>
                        }}
                    />
                </div>
            }
        },
    )
}
```
::

## Installation

:cli-command{command="add command"}

## Ownership

Copies the component source to `src/ui/command.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot command --story default`
- `empty` — `cargo rui screenshot command --story empty`
- `async_loading` — `cargo rui screenshot command --story async_loading`
- `dialog` — `cargo rui screenshot command --story dialog`
