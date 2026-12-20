---
title: "Textarea"
description: "Multi-line text area with placeholder, length limit, Enter to submit, read-only, disabled, and invalid states"
name: "textarea"
module: "src/ui/textarea.rs"
group: "Form Controls"
order: 2
categories: ["form"]
stories: ["default","slash_menu"]
---

::component-preview{name="textarea" story="default"}
```rust
// Textarea — reference registry component.
//
// Copied into projects by `cargo rui add textarea`; from then on the code
// belongs to the project. Built on the `TextArea` primitive for multi-line
// editing, cursor movement, selection, undo, and clipboard handling. Classes
// follow the shadcn/ui textarea; `class` is reactive and
// merges over the base style. The `slash_menu` story shows a chat composer with
// a command menu at the caret.

use rui::events::InputEvent;
use rui::prelude::*;
use rui::primitives::popper::{Align, Popper, PopperProps, Side};
use rui::primitives::text_area::{TextArea, TextAreaProps, TextFieldHandle};
use rui::style::{Length, StyleDecl};
use rui::view::{NodeRef, Show};

const TEXTAREA_CLASS: Class = tw!("flex min-h-16 w-full py-2 min-w-0 rounded-md border border-input bg-transparent px-3 text-sm text-foreground shadow-xs transition-[color,box-shadow] outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50 data-[invalid=true]:border-destructive data-[invalid=true]:ring-destructive/20 dark:data-[invalid=true]:ring-destructive/40 dark:bg-input/30 motion-reduce:transition-none");

/// A multi-line text area with placeholder, bound value, disabled and invalid
/// states, and an accessible label.
///
/// A reactive `value` controls the text; a plain string acts as the initial
/// value of an uncontrolled field. `on_change` fires on edits, `on_submit`
/// fires on Ctrl+Enter / Cmd+Enter, and `class` is reactive. With
/// `submit_on_enter`, Enter submits as well and Shift+Enter inserts a newline.
/// `readonly` keeps the field focusable without edits, and `max_length` limits
/// the text in characters.
#[component]
pub fn Textarea(
    #[prop(default)] value: Prop<String>,
    #[prop(default)] placeholder: Prop<String>,
    #[prop(default)] disabled: Prop<bool>,
    #[prop(default)] invalid: Prop<bool>,
    #[prop(default)] readonly: Prop<bool>,
    #[prop(default)] submit_on_enter: bool,
    max_length: Option<usize>,
    #[prop(default)] label: Prop<String>,
    class: Prop<Class>,
    on_change: rui::Callback<String>,
    on_submit: rui::Callback,
) -> impl View {
    let merged = {
        let user = class;
        move || TEXTAREA_CLASS.merge(user.get())
    };
    let mut builder = TextAreaProps::builder()
        .placeholder(placeholder)
        .disabled(disabled)
        .invalid(invalid)
        .readonly(readonly)
        .submit_on_enter(submit_on_enter)
        .label(label)
        .class(merged)
        .on_change(move |text: String| on_change.call(text))
        .on_submit(move || on_submit.invoke());
    if let Some(max_length) = max_length {
        builder = builder.max_length(max_length);
    }
    if let Prop::Value(initial) = &value {
        builder = builder.default_value(initial.clone());
    } else {
        builder = builder.value(value.clone());
    }
    TextArea(builder.build())
}

/// A textarea story with label and helper text.
#[story]
pub fn default() -> impl View {
    let message = signal(String::new());
    view! {
        <div class="flex w-80 flex-col gap-1.5">
            <span class="text-sm font-medium leading-none">"Your message"</span>
            <Textarea
                label="Your message"
                placeholder="Type your message here."
                value={message}
                class="h-24"
                on:change={move |text: String| message.set(text)}
            />
            <span class="text-xs text-muted-foreground">
                "Press Enter for a new line."
            </span>
        </div>
    }
}

const MENU_CLASS: Class = tw!("z-50 w-56 overflow-hidden rounded-md border border-border bg-popover p-1 text-popover-foreground shadow-md");
const MENU_ITEM_CLASS: Class = tw!("flex w-full cursor-default select-none items-center rounded-sm px-2 py-1.5 text-sm data-[highlighted=true]:bg-accent data-[highlighted=true]:text-accent-foreground");

/// Commands of the composer story: the name after the slash and its text.
const COMMANDS: [(&str, &str); 4] = [
    ("explain", "Explain this step by step: "),
    ("summarize", "Summarize the conversation so far."),
    ("shorten", "Make this shorter: "),
    ("translate", "Translate to English: "),
];

/// A chat composer: Enter sends, Shift+Enter breaks the line, and typing `/`
/// opens a command menu at the caret.
#[story]
pub fn slash_menu() -> impl View {
    view! { <Composer /> }
}

/// Finds the command typed in front of the caret: the offset of its slash and
/// the letters behind it. The slash starts a word.
fn slash_command(before_caret: &str) -> Option<(usize, String)> {
    let start = before_caret.rfind(char::is_whitespace).map_or(0, |at| {
        at + before_caret[at..].chars().next().map_or(0, char::len_utf8)
    });
    let typed = before_caret[start..].strip_prefix('/')?;
    Some((start, typed.to_lowercase()))
}

#[component]
fn Composer() -> impl View {
    let field = TextFieldHandle::new();
    let frame = NodeRef::new();
    let marker = NodeRef::new();
    let message = signal(String::new());
    let sent = signal(String::new());
    let highlighted = signal(0_usize);
    // Slash of the menu that Escape closed; it stays closed for that word.
    let dismissed = signal(None::<usize>);

    let command = memo({
        let field = field.clone();
        move || {
            let text = field.text();
            let caret = field.selection();
            caret
                .is_collapsed()
                .then(|| slash_command(&text[..caret.focus]))
                .flatten()
        }
    });
    let matches = memo(move || match command.get() {
        Some((start, typed)) if dismissed.get() != Some(start) => COMMANDS
            .into_iter()
            .filter(|(name, _)| name.starts_with(&typed))
            .collect(),
        _ => Vec::new(),
    });
    let open = memo(move || !matches.get().is_empty());
    effect(move || {
        if command.get().is_none() {
            dismissed.set(None);
        }
        highlighted.set(0);
    });

    let close = move || dismissed.set(command.get_untracked().map(|(start, _)| start));
    let choose = {
        let field = field.clone();
        move |index: usize| {
            let chosen = matches.get_untracked().get(index).copied();
            if let (Some((start, _)), Some((_, text))) = (command.get_untracked(), chosen) {
                field.replace_range(start..field.selection().focus, text);
                field.focus();
            }
        }
    };
    let on_key = {
        let choose = choose.clone();
        move |cx: &mut EventCtx<'_>| {
            let InputEvent::Key(key) = cx.input() else {
                return false;
            };
            let count = matches.get_untracked().len();
            if count == 0 || key.modifiers != Modifiers::NONE {
                return false;
            }
            let current = highlighted.get_untracked();
            match &key.key {
                Key::Named(NamedKey::ArrowDown) => highlighted.set((current + 1) % count),
                Key::Named(NamedKey::ArrowUp) => highlighted.set((current + count - 1) % count),
                Key::Named(NamedKey::Enter | NamedKey::Tab) => choose(current),
                Key::Named(NamedKey::Escape) => close(),
                _ => return false,
            }
            true
        }
    };

    // An invisible marker follows the caret, so the menu moves along with it.
    let marker_class = {
        let (field, frame) = (field.clone(), frame.clone());
        move || {
            let (Some(caret), Some(frame)) = (field.caret_rect(), frame.bounds()) else {
                return Class::EMPTY;
            };
            let px = |prop: fn(Length) -> StyleProp, value: f32| {
                StyleDecl::new(Condition::Always, prop(Length::Px(value)))
            };
            Class {
                decls: std::borrow::Cow::Owned(vec![
                    px(StyleProp::InsetLeft, caret.left() - frame.left()),
                    px(StyleProp::InsetTop, caret.top() - frame.top()),
                    px(StyleProp::Height, caret.size.height),
                ]),
                source: std::borrow::Cow::Borrowed("caret-marker"),
                group: false,
            }
        }
    };
    let menu = {
        let (frame, marker) = (frame.clone(), marker.clone());
        move || {
            let choose = choose.clone();
            let rows = move || {
                let mut rows = rui::Children::new();
                for (index, (name, _)) in matches.get().into_iter().enumerate() {
                    let choose = choose.clone();
                    rows = rows.child(view! {
                        <div
                            role="option"
                            class={MENU_ITEM_CLASS}
                            data-highlighted={move || highlighted.get() == index}
                            aria-selected={move || highlighted.get() == index}
                            on:click={move |_| choose(index)}
                        >
                            {format!("/{name}")}
                        </div>
                    });
                }
                rows
            };
            Popper(
                PopperProps::builder()
                    .anchor(marker.clone())
                    .side(Side::Bottom)
                    .align(Align::Start)
                    .offset(4.0)
                    .auto_focus(false)
                    .restore_focus(false)
                    .outside_ignore(frame.clone())
                    .on_dismiss(move |_| close())
                    .role(rui::AccessRole::ListBox)
                    .attr("aria-label", "Commands")
                    .class(MENU_CLASS)
                    .child(rows)
                    .build(),
            )
        }
    };

    let area = TextArea(
        TextAreaProps::builder()
            .label("Message")
            .placeholder("Ask anything, or type / for commands")
            .value(message)
            .submit_on_enter(true)
            .handle(field)
            .on_key(on_key)
            .on_change(move |text: String| message.set(text))
            .on_submit(move || {
                let text = message.get_untracked();
                if !text.trim().is_empty() {
                    sent.set(text);
                    message.set(String::new());
                }
            })
            .class(TEXTAREA_CLASS)
            .build(),
    );
    view! {
        <div class="flex w-80 flex-col gap-1.5">
            <div node_ref={frame} class="relative">
                {area}
                <div node_ref={marker} class="pointer-events-none absolute w-px" class={marker_class} />
            </div>
            <span class="text-xs text-muted-foreground">
                {move || match sent.get() {
                    text if text.is_empty() => String::from("Enter sends, Shift+Enter breaks the line."),
                    text => format!("Sent: {text}"),
                }}
            </span>
            {Show::new(open, menu, || ())}
        </div>
    }
}
```
::

## Installation

:cli-command{command="add textarea"}

## Ownership

Copies the component source to `src/ui/textarea.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot textarea --story default`
- `slash_menu` — `cargo rui screenshot textarea --story slash_menu`
