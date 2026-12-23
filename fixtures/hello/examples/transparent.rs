//! Transparent window example: a floating card over the desktop.
//!
//! Run with `cargo run -p hello --example transparent`. The window opts into
//! `WindowOptions::transparent`; the renderer carries the flag through
//! `WindowTarget` and configures the surface with a non-opaque composite alpha
//! mode, so unpainted pixels show what is behind the window.

use rui::WindowOptions;
use rui::app::App;
use rui::prelude::*;

fn transparent_view() -> impl View {
    view! {
        <div class="flex min-h-screen items-center justify-center">
            <div class="flex w-[320px] flex-col gap-3 rounded-2xl border border-zinc-200 bg-white/90 p-6 shadow-2xl">
                <h1 class="text-xl font-semibold text-zinc-900">"Floating card"</h1>
                <p class="text-sm text-zinc-600">"Unpainted pixels show the desktop behind this window."</p>
            </div>
        </div>
    }
}

fn main() -> Result<(), rui::PlatformError> {
    let mut options = WindowOptions::new("rust-ui - Transparent", Size::new(420.0, 260.0));
    options.transparent = true;
    App::new(options).run(transparent_view)
}
