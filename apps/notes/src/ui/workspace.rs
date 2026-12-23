//! The open folder: sidebar with the tree, tabs, panes and status bar.

use rui::icons::{FILE_PLUS, FILE_TEXT, FOLDER_OPEN, FOLDER_PLUS, SEARCH, TRIANGLE_ALERT};
use rui::prelude::*;
use rui::view::{For, Show};

use super::common::{glyph, icon_button, keys, when};
use super::items::button::{Button, ButtonProps, Size as ButtonSize, Variant as ButtonVariant};
use super::items::empty::{
    Empty, EmptyDescription, EmptyDescriptionProps, EmptyHeader, EmptyHeaderProps, EmptyMedia,
    EmptyMediaProps, EmptyProps, EmptyTitle, EmptyTitleProps, Variant,
};
use super::items::resizable::{
    ResizableHandle, ResizableHandleProps, ResizablePanel, ResizablePanelGroup,
    ResizablePanelGroupProps, ResizablePanelProps,
};
use super::items::sidebar::{
    Sidebar, SidebarFooter, SidebarFooterProps, SidebarHeader, SidebarHeaderProps, SidebarInset,
    SidebarInsetProps, SidebarProps, SidebarProvider, SidebarProviderProps, SidebarRail,
    SidebarRailProps,
};
use super::items::spinner::{Spinner, SpinnerProps};
use super::{editor, preview, status, tabs, tree};
use crate::state::commands::Action;
use crate::state::{AppState, Mode, Palette, Scan};

pub(super) fn workspace(state: AppState) -> impl View {
    let open = state.sidebar();
    view! {
        <SidebarProvider
            class={tw!("h-full min-h-0 overflow-hidden")}
            open={open}
            on_open_change={move |next: bool| open.set(next)}
        >
            <Sidebar resizable={true} min_width={208.0} max_width={420.0}>
                {sidebar(state.clone())}
                <SidebarRail />
            </Sidebar>
            <SidebarInset class={tw!("min-h-0 min-w-0 overflow-hidden")}>
                {tabs::tabs(state.clone())}
                {main(state.clone())}
                {status::status(state)}
            </SidebarInset>
        </SidebarProvider>
    }
}

fn sidebar(state: AppState) -> impl View {
    let folder = state.folder_signal();
    let name = move || folder.get().unwrap_or_default();
    let index = state.index();
    let count = move || {
        index.with(|index| match (index.notes.len(), index.truncated) {
            (1, false) => String::from("1 note"),
            (count, false) => format!("{count} notes"),
            (count, true) => format!("First {count} notes shown"),
        })
    };
    let new_note = state.clone();
    let new_folder = state.clone();
    let search = state.clone();
    let choose = state.clone();
    let scan = state.scan();
    let phase = memo(move || match scan.get() {
        Scan::Pending => 0,
        Scan::Ready => 1,
        Scan::Failed(_) => 2,
    });
    let body = For::new(
        move || vec![phase.get()],
        |phase| *phase,
        move |phase| match phase {
            0 => AnyView::new(view! {
                <div class="flex items-center gap-2 px-4 py-3 text-[13px] text-muted-foreground">
                    <Spinner label={String::from("Reading notes")} />
                    "Reading notes…"
                </div>
            }),
            1 => AnyView::new(tree::tree(state.clone())),
            _ => AnyView::new(failed(state.clone())),
        },
    );
    view! {
        <>
            <SidebarHeader class={tw!("flex-row items-center gap-0.5 py-1.5 pl-3 pr-2")}>
                <span class="min-w-0 flex-1 truncate text-[13px] font-semibold" test_id="folder-name">
                    {name}
                </span>
                {icon_button("New note", FILE_PLUS, "new-note", move || new_note.ask_new_note())}
                {icon_button("New folder", FOLDER_PLUS, "new-folder", move || new_folder.ask_new_folder())}
                {icon_button("Search all notes", SEARCH, "search", move || search.show_palette(Palette::Search))}
            </SidebarHeader>
            <div class="min-h-0 flex-1 overflow-hidden">{body}</div>
            <SidebarFooter class={tw!("flex-row items-center gap-2 border-t border-sidebar-border py-1 pl-3 pr-2")}>
                <span class="min-w-0 flex-1 truncate text-[12px] text-muted-foreground" test_id="note-count">
                    {count}
                </span>
                {icon_button("Open another folder", FOLDER_OPEN, "open-folder", move || choose.choose_folder())}
            </SidebarFooter>
        </>
    }
}

fn failed(state: AppState) -> impl View {
    let scan = state.scan();
    let message = move || match scan.get() {
        Scan::Failed(message) => message,
        _ => String::new(),
    };
    view! {
        <div class="flex flex-col items-start gap-2 px-4 py-3" role="alert">
            <p class="text-[13px] font-medium">"The folder cannot be read."</p>
            <p class="text-[12px] text-muted-foreground">{message}</p>
            <Button size={ButtonSize::Sm} variant={ButtonVariant::Outline} on_press={move || state.rescan()}>
                "Try again"
            </Button>
        </div>
    }
}

fn main(state: AppState) -> impl View {
    let active = state.active();
    let none = memo(move || active.get().is_none());
    let empty = state.clone();
    Show::new(
        move || none.get(),
        move || nothing_open(empty.clone()),
        move || panes(state.clone()),
    )
}

fn nothing_open(state: AppState) -> impl View {
    let row = |action: Action| {
        view! {
            <div class="flex w-64 items-center justify-between gap-6 text-[13px] text-muted-foreground">
                <span>{action.label()}</span>
                {keys(action)}
            </div>
        }
    };
    let new_note = state;
    view! {
        <div class="flex min-h-0 flex-1 items-center justify-center" test_id="nothing-open">
            <Empty>
                <EmptyHeader>
                    <EmptyMedia variant={Variant::Icon}>
                        {glyph(FILE_TEXT, tw!("size-5 text-muted-foreground"))}
                    </EmptyMedia>
                    <EmptyTitle>"No note open"</EmptyTitle>
                    <EmptyDescription>"Pick one in the sidebar, or:"</EmptyDescription>
                </EmptyHeader>
                <div class="flex flex-col gap-1.5">
                    {row(Action::QuickOpen)}
                    {row(Action::SearchNotes)}
                    {row(Action::CommandPalette)}
                </div>
                <Button on_press={move || new_note.ask_new_note()}>"New note"</Button>
            </Empty>
        </div>
    }
}

/// Editor and preview next to each other. Both stay mounted across mode
/// changes, so the editors keep their undo history.
fn panes(state: AppState) -> impl View {
    let mode = state.mode();
    let ratio = signal(50.0_f64);
    let sizes = memo(move || match mode.get() {
        Mode::Editor => vec![100.0, 0.0],
        Mode::Split => vec![ratio.get(), 100.0 - ratio.get()],
        Mode::Preview => vec![0.0, 100.0],
    });
    let hidden_in = move |hidden: Mode| {
        when(
            move || mode.get() == hidden,
            tw!("hidden"),
            tw!("min-h-0 min-w-0"),
        )
    };
    let split = move || mode.get() == Mode::Split;
    let with_preview = memo(move || mode.get() != Mode::Editor);
    let preview_state = state.clone();
    view! {
        <div class="flex min-h-0 flex-1 flex-col">
            <ResizablePanelGroup
                class={tw!("min-h-0 flex-1")}
                label="Editor and preview"
                sizes={sizes}
                on_sizes_change={move |next: Vec<f64>| {
                    if mode.get_untracked() == Mode::Split
                        && let Some(first) = next.first()
                    {
                        ratio.set(first.clamp(25.0, 75.0));
                    }
                }}
            >
                <ResizablePanel class={hidden_in(Mode::Preview)}>
                    {editor::editors(state)}
                </ResizablePanel>
                <ResizableHandle
                    label="Resize the preview"
                    class={when(split, tw!("shrink-0"), tw!("hidden"))}
                />
                <ResizablePanel class={hidden_in(Mode::Editor)}>
                    {Show::new(
                        move || with_preview.get(),
                        move || preview::preview(preview_state.clone()),
                        || (),
                    )}
                </ResizablePanel>
            </ResizablePanelGroup>
        </div>
    }
}

/// An alert line with its actions, above a note.
pub(super) fn notice(message: impl View, actions: impl View) -> impl View {
    view! {
        <div
            class="flex shrink-0 flex-wrap items-center gap-3 border-b border-border bg-warning px-4 py-2 text-[13px] text-warning-foreground"
            role="alert"
            test_id="notice"
        >
            {glyph(TRIANGLE_ALERT, tw!("size-4 shrink-0"))}
            <span class="min-w-0 flex-1">{message}</span>
            {actions}
        </div>
    }
}
