//! Small pieces shared by the views.

use rui::icons::Icon;
use rui::prelude::*;

use super::button::{Button, ButtonProps, Size, Variant};
use super::items::empty::{
    Empty, EmptyContent, EmptyContentProps, EmptyDescription, EmptyDescriptionProps, EmptyHeader,
    EmptyHeaderProps, EmptyMedia, EmptyMediaProps, EmptyProps, EmptyTitle, EmptyTitleProps,
};
use super::items::tooltip::{
    Tooltip, TooltipContent, TooltipContentProps, TooltipProps, TooltipTrigger, TooltipTriggerProps,
};
use crate::git::{ChangeKind, FileChange};

/// The look of the registry input, for fields that need the primitive's keys or
/// focus.
pub(crate) const FIELD: Class = tw!(
    "flex h-9 w-full min-w-0 items-center overflow-hidden rounded-md border border-input bg-transparent px-3 text-sm text-foreground outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 dark:bg-input/30"
);

/// A shortcut shown as text, such as `⌘O`.
pub(crate) fn shortcut(spec: &str) -> Option<Shortcut> {
    Shortcut::parse(spec).ok()
}

/// A small button inside a list. It is not a tab stop: the list itself is
/// one, and offers the same action on a key.
pub(crate) fn row_button(
    label: &'static str,
    test_id: String,
    class: Class,
    on_press: impl Fn() + 'static,
    content: impl View,
) -> impl View {
    view! {
        <div
            class={tw!("flex h-6 shrink-0 select-none items-center justify-center gap-1 rounded-md px-2 text-xs font-medium text-foreground hover:bg-secondary").merge(class)}
            role="button"
            label={label}
            tabindex="-1"
            test_id={test_id}
            on:click={move |cx: &mut EventCtx<'_>| {
                on_press();
                cx.stop_propagation();
            }}
        >
            {content}
        </div>
    }
}

/// A square button with an icon, named for screen readers and by a tooltip.
pub(crate) fn icon_button(
    label: &'static str,
    keys: Option<&'static str>,
    glyph: impl Fn() -> Icon + 'static,
    test_id: &'static str,
    on_press: impl Fn() + 'static,
) -> impl View {
    let glyph = move || glyph().svg().to_string();
    let hint = match keys.and_then(shortcut) {
        Some(keys) => format!("{label} ({})", keys.label()),
        None => label.to_string(),
    };
    view! {
        <Tooltip>
            <TooltipTrigger as_child>
                <Button
                    variant={Variant::Ghost}
                    size={Size::IconSm}
                    label={label}
                    test_id={test_id}
                    on_press={move |()| on_press()}
                >
                    <svg src={glyph} class="size-4"/>
                </Button>
            </TooltipTrigger>
            <TooltipContent content={move || text(hint.clone())}/>
        </Tooltip>
    }
}

/// A centered state: an icon, a title and what to do.
pub(crate) fn placeholder(
    glyph: Icon,
    title: impl Into<String>,
    description: impl Into<String>,
    action: Option<AnyView>,
) -> impl View {
    let title = title.into();
    let description = description.into();
    let action = action.map(|action| view! { <EmptyContent>{action}</EmptyContent> });
    view! {
        <Empty class="h-full w-full border-0">
            <EmptyHeader>
                <EmptyMedia variant={super::items::empty::Variant::Icon}>
                    <svg src={glyph.svg()} class="size-5"/>
                </EmptyMedia>
                <EmptyTitle>{text(title)}</EmptyTitle>
                <EmptyDescription>{text(description)}</EmptyDescription>
            </EmptyHeader>
            {action}
        </Empty>
    }
}

/// The color of a kind of change.
pub(crate) fn kind_class(kind: ChangeKind) -> Class {
    match kind {
        ChangeKind::Added | ChangeKind::Untracked => tw!("text-added"),
        ChangeKind::Modified | ChangeKind::TypeChanged => tw!("text-modified"),
        ChangeKind::Deleted | ChangeKind::Conflicted => tw!("text-removed"),
        ChangeKind::Renamed | ChangeKind::Copied => tw!("text-renamed"),
    }
}

/// The letter of a change, with its name for screen readers.
pub(crate) fn kind_mark(kind: ChangeKind) -> impl View {
    view! {
        <span
            class={tw!("w-3 shrink-0 text-center font-mono text-xs font-semibold").merge(kind_class(kind))}
            label={kind.label()}
        >
            {kind.letter().to_string()}
        </span>
    }
}

/// The folder part of a file, empty at the top level.
pub(crate) fn folder(file: &FileChange) -> String {
    let path = file.path.display();
    match path.trim_end_matches('/').rsplit_once('/') {
        Some((folder, _)) => folder.to_string(),
        None => String::new(),
    }
}

/// How long ago `time` was, in words.
pub(crate) fn ago(now: i64, time: i64) -> String {
    let seconds = (now - time).max(0);
    let (value, unit) = match seconds {
        0..60 => return String::from("just now"),
        60..3_600 => (seconds / 60, "min"),
        3_600..86_400 => (seconds / 3_600, "h"),
        86_400..2_592_000 => (seconds / 86_400, "d"),
        2_592_000..31_536_000 => (seconds / 2_592_000, "mo"),
        _ => (seconds / 31_536_000, "y"),
    };
    format!("{value} {unit} ago")
}

#[cfg(test)]
mod tests {
    use super::ago;

    #[test]
    fn ages_are_rounded_down_to_the_largest_unit() {
        assert_eq!(ago(100, 90), "just now");
        assert_eq!(ago(7_300, 0), "2 h ago");
        assert_eq!(ago(3 * 86_400, 0), "3 d ago");
        assert_eq!(ago(0, 500), "just now");
    }
}
