//! Custom font and custom title bar example.
//!
//! Run with `cargo run -p hello --example window_chrome`. The window registers
//! the bundled JetBrains Mono font under `Example Mono` and hides the macOS
//! title bar while positioning the traffic lights; the title bar row is a drag
//! region with a button inside it.

use rui::app::App;
use rui::prelude::*;
use rui::{TitleBarOptions, WindowOptions};

const FONT: &[u8] = include_bytes!("../../../crates/rui-text/assets/JetBrainsMono-Variable.ttf");

fn view() -> impl View {
    view! {
        <div class="flex h-full w-full flex-col bg-background text-foreground">
            <div
                class="flex h-12 shrink-0 select-none items-center gap-3 border-b border-border bg-muted/40 pl-20 pr-3"
                data-rui-drag-region
            >
                <span class="text-sm font-medium">"Custom window"</span>
                <button
                    class="rounded-md border border-border bg-background px-2 py-1 text-xs font-medium hover:bg-accent focus-visible:ring-[3px] focus-visible:ring-ring/50 outline-none"
                    role="button"
                    label="Action"
                    on:click={|_cx: &mut EventCtx<'_>| {}}
                >
                    "Action"
                </button>
            </div>
            <div class="flex min-h-0 flex-1 flex-col gap-3 p-6">
                <span class="font-[Example_Mono] text-lg">"Example Mono"</span>
                <span class="text-lg">"Default font"</span>
            </div>
        </div>
    }
}

fn main() -> Result<(), rui::PlatformError> {
    let options = WindowOptions::new("rust-ui - Custom Chrome", Size::new(640.0, 400.0))
        .with_titlebar(TitleBarOptions {
            hidden_title: true,
            traffic_light_position: Some(Point::new(12.0, 10.0)),
        });
    App::new(options).with_font("Example Mono", FONT).run(view)
}
