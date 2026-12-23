//! Everything about the selected process, and the way to end it.

use rui::AnyView;
use rui::prelude::*;
use rui::primitives::pressable::{Pressable, PressableProps};

use super::items::button::{Button, ButtonProps, Size as ButtonSize, Variant};
use super::items::empty::{
    Empty, EmptyDescription, EmptyDescriptionProps, EmptyHeader, EmptyHeaderProps, EmptyMedia,
    EmptyMediaProps, EmptyProps, EmptyTitle, EmptyTitleProps, Variant as MediaVariant,
};
use super::toolbar::ICON_BUTTON;
use super::{Ui, clipped};
use crate::format;
use crate::sample::Termination;
use crate::state::{AppState, Selected};

pub(crate) fn details(ui: Ui) -> impl View {
    let state = ui.state;
    let selected = state.selected;
    let key = memo(move || {
        selected.with(|selected| selected.as_ref().map(|selected| selected.process.info.key))
    });
    let content = move || -> AnyView {
        match key.get() {
            None => AnyView::new(nothing_selected()),
            Some(_) => AnyView::new(panel(state.clone())),
        }
    };
    view! {
        <div
            class="flex min-h-0 min-w-0 flex-1 flex-col bg-chrome"
            role="region"
            label="Process details"
            test_id="details"
        >
            {content}
        </div>
    }
}

fn nothing_selected() -> impl View {
    view! {
        <Empty class="flex-1">
            <EmptyHeader>
                <EmptyMedia variant={MediaVariant::Icon}>
                    <svg src={rui::icons::SQUARE_MOUSE_POINTER.svg()} class="size-5" />
                </EmptyMedia>
                <EmptyTitle>"No process selected"</EmptyTitle>
                <EmptyDescription>"Pick a row to see its details or to quit it."</EmptyDescription>
            </EmptyHeader>
        </Empty>
    }
}

/// One labelled value.
fn field(label: &'static str, value: impl Fn() -> String + 'static) -> impl View {
    view! {
        <div class="flex items-center justify-between gap-3 py-1">
            <span class="shrink-0 text-muted-foreground">{label}</span>
            <div class="flex min-w-0 justify-end font-mono text-xs select-text">{clipped(value)}</div>
        </div>
    }
}

fn panel(state: AppState) -> impl View {
    let (selected, summary, command_line) = (state.selected, state.summary, state.command_line);
    fn read(
        selected: rui::reactive::Signal<Option<Selected>>,
        value: impl Fn(&Selected) -> String + 'static,
    ) -> impl Fn() -> String + 'static {
        move || selected.with(|selected| selected.as_ref().map(&value).unwrap_or_default())
    }

    let name = read(selected, |s| s.process.info.name.clone());
    let status = read(selected, |s| {
        if s.exited {
            String::from("Exited")
        } else {
            s.process.info.state.label().to_string()
        }
    });
    let pid = read(selected, |s| s.process.info.key.pid.to_string());
    let user = read(selected, |s| match s.process.info.user.as_str() {
        "" => String::from("not reported"),
        user => user.to_string(),
    });
    let cpu = read(selected, |s| match s.process.cpu {
        _ if s.exited => String::from("–"),
        Some(cpu) => format!("{cpu:.1} %"),
        None => String::from("Measuring"),
    });
    let memory = {
        move || {
            let total = summary.with(|summary| summary.map_or(0, |summary| summary.memory.total));
            selected.with(|selected| {
                selected.as_ref().map_or_else(String::new, |s| {
                    let used = s.process.info.memory;
                    if total == 0 {
                        format::bytes(used)
                    } else {
                        let share = used as f64 / total as f64 * 100.0;
                        format!("{} ({share:.1} %)", format::bytes(used))
                    }
                })
            })
        }
    };
    let time = read(selected, |s| format::cpu_time(s.process.info.cpu_time));
    let threads = read(selected, |s| {
        s.process
            .info
            .threads
            .map_or_else(|| String::from("not reported"), |n| n.to_string())
    });
    let running = move || {
        let now = summary.with(|summary| summary.map_or(0, |summary| summary.now));
        selected.with(|selected| {
            selected
                .as_ref()
                .filter(|selected| !selected.exited)
                .and_then(|selected| selected.process.info.started)
                .and_then(|started| now.checked_sub(started))
                .map_or_else(|| String::from("–"), format::span)
        })
    };
    let command = move || {
        let Some((key, path)) = selected.with(|selected| {
            selected
                .as_ref()
                .map(|s| (s.process.info.key, s.process.info.path.clone()))
        }) else {
            return String::new();
        };
        match command_line.get() {
            Some((known, Some(line))) if known == key => line,
            // The sample already holds the path where the line is unknown.
            Some((known, None)) if known == key && !path.is_empty() => path,
            Some((known, None)) if known == key => String::from("Not available"),
            _ => String::from("Reading…"),
        }
    };

    let parent = {
        let state = state.clone();
        move || -> AnyView {
            let pid = state
                .selected
                .with(|s| s.as_ref().map_or(0, |s| s.process.info.parent));
            match state.parent_of_selected() {
                Some(parent) => {
                    let key = parent.info.key;
                    let text = format!("{} ({})", parent.info.name, key.pid);
                    let label = format!("Select the parent, {text}");
                    let state = state.clone();
                    AnyView::new(view! {
                        <Pressable
                            class="flex min-w-0 rounded-sm font-mono text-xs underline hover:bg-accent outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50"
                            label={label}
                            test_id="details-parent"
                            on:press={move || state.select(Some(key))}
                        >
                            {clipped(text)}
                        </Pressable>
                    })
                }
                None => AnyView::new(view! {
                    <span class="font-mono text-xs">
                        {if pid == 0 { String::from("none") } else { pid.to_string() }}
                    </span>
                }),
            }
        }
    };

    let exited = memo(move || selected.with(|s| s.as_ref().is_some_and(|s| s.exited)));
    let protected = memo(move || {
        selected.with(|s| {
            s.as_ref()
                .is_some_and(|s| s.exited || s.process.info.key.pid <= 1)
        })
    });
    let notice = move || -> Option<AnyView> {
        exited.get().then(|| {
            AnyView::new(view! {
                <p class="rounded-md bg-muted px-2 py-1.5 text-xs" role="status" test_id="details-exited">
                    "This process has exited. The values are the last ones seen."
                </p>
            })
        })
    };
    let (close, quit, force) = (state.clone(), state.clone(), state);
    view! {
        <div class="flex min-h-0 flex-1 flex-col">
            <div class="flex shrink-0 items-start gap-2 px-4 pt-3">
                <div class="min-w-0 flex-1">
                    <h2 class="flex min-w-0 text-base font-semibold select-text" test_id="details-name">{clipped(name)}</h2>
                    <p class="text-xs text-muted-foreground" test_id="details-status">{status}</p>
                </div>
                <Pressable class={ICON_BUTTON} label="Close details" on:press={move || close.set_details_open(false)}>
                    <svg src={rui::icons::X.svg()} class="size-4" />
                </Pressable>
            </div>
            <div class="min-h-0 flex-1 overflow-y-auto px-4 py-2 text-[13px]">
                {notice}
                {field("PID", pid)}
                <div class="flex items-center justify-between gap-3 py-1">
                    <span class="shrink-0 text-muted-foreground">"Parent"</span>
                    {parent}
                </div>
                {field("User", user)}
                {field("CPU", cpu)}
                {field("Memory", memory)}
                {field("CPU time", time)}
                {field("Threads", threads)}
                {field("Running for", running)}
                <div class="mt-2 flex flex-col gap-1">
                    <span class="text-muted-foreground">"Command line"</span>
                    <p class="rounded-md border border-border bg-background px-2 py-1.5 font-mono text-xs select-text" test_id="details-command">
                        {command}
                    </p>
                </div>
            </div>
            <div class="flex shrink-0 gap-2 border-t border-border p-3">
                <Button
                    variant={Variant::Outline}
                    size={ButtonSize::Sm}
                    class="flex-1"
                    disabled={protected}
                    on_press={move || quit.request_end(Termination::Quit)}
                >
                    "Quit…"
                </Button>
                <Button
                    variant={Variant::Destructive}
                    size={ButtonSize::Sm}
                    class="flex-1"
                    disabled={protected}
                    on_press={move || force.request_end(Termination::Force)}
                >
                    "Force quit…"
                </Button>
            </div>
        </div>
    }
}
