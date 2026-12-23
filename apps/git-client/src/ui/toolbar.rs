//! The bar above the main view: branch, sync actions and window controls.

use rui::icons;
use rui::prelude::*;

use super::button::{Button, ButtonProps, Size, Variant};
use super::common::icon_button;
use super::items::sidebar::{SidebarTrigger, SidebarTriggerProps};
use super::items::spinner::{Spinner, SpinnerProps};
use crate::AppState;

pub(crate) fn toolbar(state: AppState) -> impl View {
    let snapshot = state.ui.snapshot;
    let busy = state.ui.busy;
    let status_error = state.ui.status_error;
    let head = memo(move || snapshot.get().status.head.clone());
    let merging = move || snapshot.get().merging;
    let idle = move || busy.get().is_none();
    let has_remote = move || !snapshot.get().remotes.is_empty();
    let upstream = move || {
        let head = head.get();
        match head.upstream {
            Some(upstream) => upstream,
            None if head.branch.is_some() && head.oid.is_some() => String::from("Not published"),
            None => String::new(),
        }
    };
    let counts = move || {
        let head = head.get();
        let mut parts = Vec::new();
        if head.ahead > 0 {
            parts.push(format!("↑{}", head.ahead));
        }
        if head.behind > 0 {
            parts.push(format!("↓{}", head.behind));
        }
        parts.join(" ")
    };
    let push_label = move || {
        let head = head.get();
        if head.upstream.is_none() && head.branch.is_some() {
            "Publish branch"
        } else {
            "Push"
        }
    };
    let dark = state
        .handle
        .borrow()
        .as_ref()
        .map(|handle| handle.color_scheme());
    let fetch = state.clone();
    let pull = state.clone();
    let push = state.clone();
    let cancel = state.clone();
    let palette = state.clone();
    let theme = state.clone();
    let refresh = state;
    view! {
        <div class="flex h-12 shrink-0 items-center gap-2 border-b border-border px-3" test_id="toolbar">
            <SidebarTrigger/>
            <svg src={icons::GIT_BRANCH.svg()} class="size-4 shrink-0 text-muted-foreground"/>
            {text(move || head.get().name()).class(tw!("min-w-0 truncate font-semibold")).test_id("head-name")}
            <span class="shrink-0 font-mono text-xs text-foreground" test_id="head-counts">{counts}</span>
            {text(upstream).class(tw!("min-w-0 truncate text-xs text-muted-foreground")).test_id("head-upstream")}
            <Show when={merging}>
                <span class="shrink-0 rounded-sm bg-secondary px-1.5 py-0.5 text-xs font-medium">"Merging"</span>
            </Show>
            <div class="min-w-0 flex-1"/>
            {move || status_error.get().map(|error| {
                text(format!("Status failed: {error}"))
                    .class(tw!("min-w-0 max-w-[280px] truncate text-xs text-destructive-text"))
                    .role(rui::AccessRole::Alert)
            })}
            {move || busy.get().map(|running| {
                let cancel = cancel.clone();
                let stop = running.network.then(|| view! {
                    <Button
                        variant={Variant::Ghost}
                        size={Size::Xs}
                        test_id="cancel"
                        on_press={move |()| cancel.cancel()}
                    >
                        "Cancel"
                    </Button>
                });
                view! {
                    <div class="flex shrink-0 items-center gap-2 text-xs text-muted-foreground" test_id="busy">
                        <Spinner/>
                        {format!("{}…", running.name)}
                        {stop}
                    </div>
                }
            })}
            <Button
                variant={Variant::Outline}
                size={Size::Sm}
                test_id="fetch"
                disabled={move || !idle() || !has_remote()}
                on_press={move |()| fetch.command("fetch")}
            >
                <svg src={icons::DOWNLOAD.svg()} class="size-4"/>
                "Fetch"
            </Button>
            <Button
                variant={Variant::Outline}
                size={Size::Sm}
                test_id="pull"
                disabled={move || !idle() || head.get().upstream.is_none()}
                on_press={move |()| pull.command("pull")}
            >
                <svg src={icons::ARROW_DOWN_TO_LINE.svg()} class="size-4"/>
                "Pull"
            </Button>
            <Button
                variant={Variant::Outline}
                size={Size::Sm}
                test_id="push"
                disabled={move || !idle() || !has_remote() || head.get().branch.is_none() || head.get().oid.is_none()}
                on_press={move |()| push.command("push")}
            >
                <svg src={icons::ARROW_UP_FROM_LINE.svg()} class="size-4"/>
                {push_label}
            </Button>
            <div class="flex shrink-0 items-center">
                {icon_button("Command palette", Some("CmdOrCtrl+K"), || icons::SEARCH, "open-palette", move || palette.command("palette"))}
                {icon_button(
                    "Switch theme",
                    Some("CmdOrCtrl+Shift+D"),
                    move || match dark.map(|scheme| scheme.get()) {
                        Some(rui::tree::ColorScheme::Dark) => icons::SUN,
                        _ => icons::MOON,
                    },
                    "toggle-theme",
                    move || theme.command("theme"),
                )}
                {icon_button("Refresh", Some("CmdOrCtrl+R"), || icons::REFRESH_CW, "refresh", move || refresh.command("refresh"))}
            </div>
        </div>
    }
}
