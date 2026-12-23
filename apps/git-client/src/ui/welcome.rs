//! The screen shown while no repository is open.

use std::path::PathBuf;

use rui::icons;
use rui::prelude::*;

use super::button::{Button, ButtonProps, Size, Variant};
use super::common::shortcut;
use super::items::kbd::{Kbd, KbdProps};
use super::items::spinner::{Spinner, SpinnerProps};
use crate::AppState;

pub(crate) fn welcome(state: AppState) -> impl View {
    let opening = state.ui.opening;
    let error = state.ui.open_error;
    let recent = state.recent;
    let open = state.clone();
    let rows = state.clone();
    view! {
        <div class="flex min-h-0 flex-1 items-center justify-center overflow-y-auto p-8" test_id="welcome">
            <div class="flex w-[400px] max-w-full flex-col gap-6">
                <div class="flex flex-col gap-3">
                    <div class="flex size-10 items-center justify-center rounded-lg bg-primary text-primary-foreground">
                        <svg src={icons::FOLDER_GIT_2.svg()} class="size-5"/>
                    </div>
                    <div class="flex flex-col gap-1">
                        <span class="text-xl font-semibold tracking-tight" role="heading">"Open a repository"</span>
                        <span class="text-sm text-muted-foreground">"Pick a folder, or drop one on this window."</span>
                    </div>
                </div>
                <div class="flex items-center gap-3">
                    <Button test_id="open-repository" on_press={move |()| open.command("open")}>
                        "Open repository…"
                    </Button>
                    <Kbd shortcut={shortcut("CmdOrCtrl+O")}/>
                    <Show when={opening}>
                        <div class="flex items-center gap-2 text-sm text-muted-foreground">
                            <Spinner/>
                            "Reading the repository…"
                        </div>
                    </Show>
                </div>
                {move || error.get().map(|message| view! {
                    <div
                        class="rounded-md border border-destructive/40 px-3 py-2 text-sm text-destructive-text"
                        role="alert"
                        test_id="open-error"
                    >
                        {message}
                    </div>
                })}
                {move || recent_list(&rows, recent.get())}
            </div>
        </div>
    }
}

fn recent_list(state: &AppState, recent: Vec<PathBuf>) -> Option<impl View + use<>> {
    if recent.is_empty() {
        return None;
    }
    let rows: Vec<_> = recent
        .into_iter()
        .map(|path| {
            let name = path
                .file_name()
                .map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned());
            let parent = path
                .parent()
                .map(|parent| parent.display().to_string())
                .unwrap_or_default();
            let full = path.display().to_string();
            let state = state.clone();
            view! {
                <Button
                    variant={Variant::Ghost}
                    size={Size::Sm}
                    class="w-full justify-start gap-3"
                    label={format!("Open {full}")}
                    on_press={move |()| state.open(path.clone())}
                >
                    <svg src={icons::FOLDER.svg()} class="size-4 shrink-0 text-muted-foreground"/>
                    <span class="shrink-0 font-medium">{name}</span>
                    <span class="min-w-0 truncate text-xs font-normal text-muted-foreground">{parent}</span>
                </Button>
            }
        })
        .collect();
    Some(view! {
        <div class="flex flex-col gap-1">
            <span class="px-3 text-xs font-medium text-muted-foreground">"Recent"</span>
            {rows}
        </div>
    })
}
