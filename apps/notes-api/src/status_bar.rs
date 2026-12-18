//! The status bar: request count, last latency, and the offline indicator.

use rui::prelude::*;

use crate::state::AppState;
use crate::theme;

/// The status bar below the main area.
///
/// It shows how many requests the app started, the latency of the last
/// completed request, and an "Offline" badge while the last request failed.
#[component]
pub fn StatusBar(state: AppState) -> impl View {
    let dark = state.dark;
    let count_text = {
        let state = state.clone();
        move || format!("Requests: {}", state.request_count.get())
    };
    let latency_text = {
        let state = state.clone();
        move || format!("Latency: {} ms", state.last_latency_ms.get())
    };
    let offline = {
        let state = state.clone();
        move || state.offline.get()
    };
    view! {
        <div
            class={theme::FOOTER.merged(dark, tw!("flex h-9 shrink-0 items-center justify-between border-t px-4 text-xs"))}
            test_id="status-bar"
        >
            <div class="flex items-center gap-4">
                <span class={theme::MUTED.merged(dark, tw!("text-xs"))} test_id="status-count">
                    {count_text}
                </span>
                <span class={theme::MUTED.merged(dark, tw!("text-xs"))} test_id="status-latency">
                    {latency_text}
                </span>
            </div>
            <Show when={offline}>
                <span
                    class={theme::OFFLINE_BADGE.merged(dark, tw!("rounded-full px-2.5 py-0.5 font-medium"))}
                    test_id="offline-badge"
                >
                    "Offline"
                </span>
            </Show>
        </div>
    }
}
