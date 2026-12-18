//! Visible-gate showcase: text styles, emoji, ring, shadow, opacity, hover.
mod support;

use rui::prelude::*;
use rui::test::{Query, Tolerance, assert_snapshot_with};

fn tolerance() -> Tolerance {
    Tolerance {
        max_channel_delta: 3,
        max_different_fraction: 0.002,
    }
}

/// Showcase view exercising text styles, emoji, rounded borders, ring with
/// offset, shadow on an overflow-hidden element, opacity, and a hover state.
fn showcase_view() -> impl View {
    view! {
        <div class="flex flex-col gap-3 bg-white p-6">
            <div class="flex gap-4">
                <span>"Normal"</span>
                <span class="font-bold">"Bold"</span>
                <span class="italic">"Italic"</span>
                <span class="underline">"Underlined"</span>
                <span class="line-through">"Struck"</span>
            </div>
            <p class="text-lg">"Emoji: 🎉 🚀 🌟"</p>
            <div class="rounded-xl border border-zinc-300 p-4">
                <span>"Rounded border box"</span>
            </div>
            <div class="ring-2 ring-offset-2 rounded-lg bg-zinc-100 p-3">
                <span>"Ring with offset"</span>
            </div>
            <div class="h-16 overflow-hidden rounded-lg bg-zinc-100 shadow-lg">
                <div class="h-40 bg-zinc-300 p-2">"Shadow clipped by overflow-hidden"</div>
            </div>
            <div class="bg-zinc-900 p-3 opacity-50">
                <span class="text-zinc-50">"Half opacity"</span>
            </div>
            <div test_id="hover-target" class="bg-zinc-200 p-4 hover:bg-zinc-500">
                <span>"Hover target"</span>
            </div>
        </div>
    }
}

#[test]
fn showcase_renders_all_features() {
    let Some(mut app) = support::app_with(showcase_view()) else {
        return;
    };
    // The pointer rests on the target after the click, so the hover style shows.
    app.click(Query::by_test_id("hover-target")).expect("click");
    let image = app.screenshot().expect("screenshot");
    assert_snapshot_with("showcase", &image, tolerance());
}
