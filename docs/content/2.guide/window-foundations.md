---
title: "Window foundations"
order: 19
---

# Window foundations

This guide covers the engine pieces behind custom window chrome: registering
fonts from the app builder, macOS hidden-title windows, declarative drag
regions, window commands with a readable maximized state, and opening external
URLs.

## Custom fonts

`App::with_font(family, bytes)` registers OpenType font data under a family
name. The family is the same value used by `font-[Family]` classes and by
theme `font` tokens that map to `Family`:

```toml
# theme.toml
[font]
display = "Display"
```

```rust,no_run
use rui::prelude::*;

fn main() -> Result<(), rui::PlatformError> {
    let display = std::fs::read("Display.ttf").expect("font file");
    App::window("Fonts", Size::new(640.0, 480.0))
        .with_font("Display", display)
        .run(|| view! { <div class="font-display">"Hello"</div> })
}
```

Invalid font bytes do not panic: `run` returns a `PlatformError` naming the
family before a window opens. `HeadlessApp::new_with_fonts(size, scale, root,
fonts)` accepts the same `(family, bytes)` pairs for tests.

## macOS title bar

`WindowOptions::titlebar` carries `TitleBarOptions`:

```rust,no_run
use rui::prelude::*;

fn main() -> Result<(), rui::PlatformError> {
    let options = WindowOptions::new("Layered", Size::new(900.0, 600.0))
        .with_titlebar(TitleBarOptions {
            hidden_title: true,
            traffic_light_position: Some(Point::new(14.0, 10.0)),
        });
    rui::app::run(options, || div().child(text("Content under the title bar")))
}
```

`hidden_title` hides the title and lets content paint below a transparent
title bar. `traffic_light_position` places the close, minimize, and zoom
buttons at a logical-pixel offset from the window's top-left corner; the
position is re-applied after resize, full-screen transitions, and appearance
changes. Both options are honored only on macOS. Every other platform ignores
them and keeps its regular native decorations.

## Drag regions

Mark an element with the `data-rui-drag-region` attribute (exported as
`DRAG_REGION_ATTRIBUTE`):

```rust,no_run
use rui::prelude::*;

fn main() -> Result<(), rui::PlatformError> {
    App::window("Drag", Size::new(640.0, 480.0)).run(|| view! {
        <div class="flex h-screen flex-col">
            <div data-rui-drag-region class="flex h-10 items-center gap-2 px-3">
                <button on:click={|_cx: &mut EventCtx<'_>| {}}>"Menu"</button>
                <span class="select-none">"Title"</span>
            </div>
            <div class="flex-1">"Content"</div>
        </div>
    })
}
```

A primary press on the region requests a window drag, and a double click
requests the platform title bar double-click action (on macOS the
`AppleActionOnDoubleClick` preference chooses maximize, minimize, or nothing;
other platforms toggle maximize). Interactive descendants keep their own
clicks and drags: buttons, text inputs, links, focusable controls, elements
with click or press handlers, and selectable text are excluded from the drag
region hit test. The value `false` or `0` disables a nested region.

## Window commands and maximized state

UI elements issue window commands through `EventCtx::window_command`:

- `WindowCommand::StartDrag` and `WindowCommand::Resize(ResizeEdge)`,
- `WindowCommand::Minimize`,
- `WindowCommand::ToggleMaximize` to maximize or restore,
- `WindowCommand::Close` to request closing through the normal close handler,
- `WindowCommand::SetTitle(String)`.

While a window is open, the app runner mirrors the platform's maximized state
into `UiTree::window_maximized()` / `TreeHandle::window_maximized()`, a reactive
`Signal<bool>` updated on resize and window state changes. Components can bind
maximize/restore icons and labels to it. `Platform::window_maximized(id)` reads
the current state directly from a platform backend.

## Opening external URLs

`Platform::open_url(url)` validates the URL and asks the operating system to
open it in the default browser. Only `http` and `https` URLs are accepted;
validation rejects leading or embedded whitespace, control characters,
backslashes, option-like leading `-`, malformed schemes, and missing hosts. A
disallowed scheme returns the typed `PlatformError::Url(UrlError::UnsupportedScheme(..))`.
The URL is never passed through a shell, and Linux and Windows start the system
launcher with the URL as a single argument. `validate_open_url(url)` exposes
the same check when an app wants to validate before showing a control.
