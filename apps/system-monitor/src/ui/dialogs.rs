//! The confirmation before a signal, the shortcut list and the chart data.

use std::time::Duration;

use rui::prelude::*;
use rui::primitives::virtual_list::VirtualList;
use rui::reactive::Signal;
use rui::view::NodeRef;

use super::items::alert_dialog::{
    AlertDialog, AlertDialogAction, AlertDialogActionProps, AlertDialogCancel,
    AlertDialogCancelProps, AlertDialogContent, AlertDialogContentProps, AlertDialogDescription,
    AlertDialogDescriptionProps, AlertDialogFooter, AlertDialogFooterProps, AlertDialogHeader,
    AlertDialogHeaderProps, AlertDialogOverlay, AlertDialogOverlayProps, AlertDialogProps,
    AlertDialogTitle, AlertDialogTitleProps, Variant as ActionVariant,
};
use super::items::kbd::{KbdGroup, KbdGroupProps};
use super::items::sheet::{
    Sheet, SheetContent, SheetContentProps, SheetDescription, SheetDescriptionProps, SheetHeader,
    SheetHeaderProps, SheetOverlay, SheetOverlayProps, SheetProps, SheetTitle, SheetTitleProps,
    Side,
};
use super::{ReturnFocus, ReturnFocusProps, Ui};
use crate::Action;
use crate::format;
use crate::history::Point;
use crate::sample::Termination;

pub(crate) fn confirm(ui: Ui) -> impl View {
    let state = ui.state;
    let (open, pending) = (state.confirm_open, state.pending);
    let text = move || {
        pending.with(|pending| {
            pending.as_ref().map(|pending| {
                let (verb, mut effect) = match pending.how {
                    Termination::Quit => (
                        "Quit",
                        String::from("It is asked to exit and may save its work first."),
                    ),
                    Termination::Force => (
                        "Force quit",
                        String::from("It is stopped at once. Unsaved work is lost."),
                    ),
                };
                if pending.is_self {
                    effect.push_str(" This is the system monitor itself.");
                }
                (
                    format!("{verb} {}?", pending.name),
                    format!("PID {}. {effect}", pending.key.pid),
                    verb,
                )
            })
        })
    };
    let closing = state.clone();
    let table = ui.table.clone();
    let body = move || {
        let accept = state.clone();
        // The text stays while the dialog fades out.
        let (title, description, verb) =
            rui::reactive::untrack(text).unwrap_or_else(|| (String::new(), String::new(), "Quit"));
        view! {
            <>
                <AlertDialogHeader>
                    <AlertDialogTitle>{title}</AlertDialogTitle>
                    <AlertDialogDescription>{description}</AlertDialogDescription>
                </AlertDialogHeader>
                <AlertDialogFooter>
                    <AlertDialogCancel>"Cancel"</AlertDialogCancel>
                    <AlertDialogAction
                        variant={ActionVariant::Destructive}
                        on_action={move || accept.confirm_end()}
                    >
                        {verb}
                    </AlertDialogAction>
                </AlertDialogFooter>
                <ReturnFocus table={table.clone()} />
            </>
        }
    };
    let content = AlertDialogContent(AlertDialogContentProps::builder().content(body).build());
    view! {
        <AlertDialog
            open={open}
            on_open_change={move |next: bool| {
                if !next {
                    closing.cancel_end();
                }
            }}
        >
            <AlertDialogOverlay />
            {content}
        </AlertDialog>
    }
}

pub(crate) fn shortcuts_sheet(ui: Ui) -> impl View {
    let open = ui.state.shortcuts_open;
    let table = ui.table;
    let content = SheetContent(
        SheetContentProps::builder()
            .side(Side::Right)
            .content(move || shortcut_list(table.clone()))
            .build(),
    );
    view! {
        <Sheet open={open} on_open_change={move |next: bool| open.set(next)}>
            <SheetOverlay />
            {content}
        </Sheet>
    }
}

/// A line of the help sheet.
fn help_line(title: &'static str, keys: impl View) -> impl View {
    view! {
        <div class="flex items-center justify-between gap-4 py-1.5 text-sm">
            <span class="min-w-0">{title}</span>
            {keys}
        </div>
    }
}

/// The keys of the focused table, one or two per line.
const TABLE_KEYS: [(&str, &[&str]); 8] = [
    ("Move the selection", &["ArrowUp", "ArrowDown"]),
    ("First or last process", &["Home", "End"]),
    ("Close or open a tree branch", &["ArrowLeft", "ArrowRight"]),
    ("Show details", &["Enter"]),
    ("Quit the selected process", &["Delete"]),
    ("Force quit", &["Shift+Delete"]),
    ("Pause or resume", &["Space"]),
    ("Clear the search or selection", &["Escape"]),
];

fn keys(accelerators: &[&str]) -> impl View + use<> {
    let groups: Vec<_> = accelerators
        .iter()
        .map(|accelerator| {
            let shortcut = Shortcut::parse(accelerator).expect("a valid shortcut");
            rui::AnyView::new(view! { <KbdGroup shortcut={Some(shortcut)} /> })
        })
        .collect();
    view! { <div class="flex shrink-0 gap-2">{groups}</div> }
}

fn shortcut_list(table: NodeRef) -> impl View {
    let window: Vec<_> = Action::ALL
        .into_iter()
        .map(|action| {
            rui::AnyView::new(help_line(
                action.title(),
                view! { <KbdGroup shortcut={Some(action.shortcut())} /> },
            ))
        })
        .collect();
    let rows: Vec<_> = TABLE_KEYS
        .iter()
        .map(|&(title, accelerators)| rui::AnyView::new(help_line(title, keys(accelerators))))
        .collect();
    view! {
        <>
            <SheetHeader>
                <SheetTitle>"Keyboard shortcuts"</SheetTitle>
                <SheetDescription>"Quitting always asks before it sends anything."</SheetDescription>
            </SheetHeader>
            <div class="min-h-0 flex-1 overflow-y-auto px-4 pb-4" test_id="shortcut-list">
                <h3 class="pt-1 pb-1 text-xs font-medium text-muted-foreground">"Anywhere"</h3>
                {window}
                <h3 class="pt-4 pb-1 text-xs font-medium text-muted-foreground">"In the process table"</h3>
                {rows}
            </div>
            <ReturnFocus table={table} />
        </>
    }
}

pub(crate) fn history_sheet(ui: Ui) -> impl View {
    let (open, history) = (ui.state.history_open, ui.state.history);
    let table = ui.table;
    let content = SheetContent(
        SheetContentProps::builder()
            .side(Side::Right)
            .content(move || history_table(history, table.clone()))
            .build(),
    );
    view! {
        <Sheet open={open} on_open_change={move |next: bool| open.set(next)}>
            <SheetOverlay />
            {content}
        </Sheet>
    }
}

/// One line of the data table, ready to print.
#[derive(Clone, PartialEq)]
struct Line {
    at: Duration,
    age: String,
    cpu: String,
    memory: String,
    load: String,
}

fn line(point: &Point, newest: Duration) -> Line {
    Line {
        at: point.at,
        age: format::ago(newest.saturating_sub(point.at)),
        cpu: point
            .cpu
            .map_or_else(|| String::from("–"), |cpu| format!("{cpu:.0}")),
        memory: format::bytes(point.memory),
        load: point
            .load
            .map_or_else(|| String::from("–"), |load| format!("{load:.2}")),
    }
}

fn history_table(history: Signal<crate::history::History>, table: NodeRef) -> impl View {
    let lines = memo(move || {
        history.with(|history| {
            let newest = history.latest().map_or(Duration::ZERO, |point| point.at);
            history
                .points()
                .rev()
                .map(|point| line(point, newest))
                .collect::<Vec<_>>()
        })
    });
    let list = VirtualList::new(
        lines,
        |line: &Line| line.at,
        |line: &Line, _| {
            let label = format!(
                "{}: CPU {} percent, memory {}, load {}",
                line.age, line.cpu, line.memory, line.load
            );
            let (age, cpu, memory, load) = (
                line.age.clone(),
                line.cpu.clone(),
                line.memory.clone(),
                line.load.clone(),
            );
            view! {
                <div class="flex h-6 w-full items-center gap-2 px-4 font-mono text-xs" label={label}>
                    <span class="flex-1 font-sans text-muted-foreground">{age}</span>
                    <span class="flex w-12 justify-end">{cpu}</span>
                    <span class="flex w-20 justify-end">{memory}</span>
                    <span class="flex w-14 justify-end">{load}</span>
                </div>
            }
        },
    )
    .row_height(24.0)
    .label("Samples, newest first")
    .class(tw!("min-h-0 flex-1"));
    view! {
        <>
            <SheetHeader>
                <SheetTitle>"Chart data"</SheetTitle>
                <SheetDescription>"The samples of the last five minutes, newest first."</SheetDescription>
            </SheetHeader>
            <div class="flex shrink-0 gap-2 border-b border-border px-4 pb-1 text-xs font-medium text-muted-foreground">
                <span class="flex-1">"Time"</span>
                <span class="flex w-12 justify-end">"CPU %"</span>
                <span class="flex w-20 justify-end">"Memory"</span>
                <span class="flex w-14 justify-end">"Load"</span>
            </div>
            {list}
            <ReturnFocus table={table} />
        </>
    }
}
