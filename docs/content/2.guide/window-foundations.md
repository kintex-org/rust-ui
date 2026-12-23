---
title: "Window foundations"
order: 19
---

# Window foundations

This guide covers the engine pieces behind custom window chrome: registering
fonts from the app builder, macOS hidden-title windows, declarative drag
regions, window commands with a readable maximized state, the window focus, and
opening external URLs.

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

Register every face of a family under the same name; `font-bold` selects the
bold face (variable fonts use their weight axis) and family names may contain
spaces (`font-[Display_Face]` or a theme token whose value is `Display Face`).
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
native title bar container grows for tall offsets so the buttons stay
clickable, and the position is re-applied after resize, full-screen
transitions, and appearance changes. Both options are honored only on macOS.
Every other platform ignores them and keeps its regular native decorations.

Automated tests cover the option mapping and the traffic-light geometry for
offsets `0`, `10`, `20`, and `30`. In a real macOS window (`cargo run -p
window-story`) the traffic lights were observed at offsets `0`, `10`, `20`,
and `30`, after resizing the window, and after double-click maximize/restore;
entering full screen hid the native traffic lights. Dragging by the title bar
was not observed because the synthetic desktop drag released the pointer
before the queued mouse-down reached the app. Leaving full screen and a
light/dark appearance change were not observed; changing the appearance would
require changing the system setting. The custom font, the sticky header, the
button inside the title bar clicking without dragging, and opening
`https://example.com` in the default browser were observed in the same macOS
run. Linux and Windows frameless windows, `window-controls`, and the resize
edges were tested headless only.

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
other platforms toggle maximize; non-resizable windows never change size).
Interactive descendants keep their own clicks and drags: buttons, text inputs,
links, editors, focusable roles (including tree items, separators and
splitters), handlers for press, release, click, double/triple click, key, text
input and drag events, and selectable text are excluded from the drag region
hit test. Handlers on the region itself do not disable dragging. The hit test
walks physical parents only, so overlay content opened from a region trigger
is not part of the region. A new pointer down clears a stale drag press, and
an Up of another mouse button does not consume it. The value `false` or `0`
disables a nested region.

## Window commands and maximized state

UI elements issue window commands through `EventCtx::window_command`:

- `WindowCommand::StartDrag` and `WindowCommand::Resize(ResizeEdge)`,
- `WindowCommand::Minimize`,
- `WindowCommand::ToggleMaximize` to maximize or restore,
- `WindowCommand::Close` to request closing through the normal close handler,
- `WindowCommand::SetTitle(String)`,
- `WindowCommand::SetColorScheme(Option<ColorScheme>)` to draw the native frame
  light or dark. `UiTree::set_color_scheme` and `TreeHandle::set_color_scheme`
  issue it, so the title bar matches the content; `None` follows the system.

While a window is open, the app runner mirrors the platform's maximized state
into `UiTree::window_maximized()` / `TreeHandle::window_maximized()`, a reactive
`Signal<bool>` updated after window creation and after `Resized`,
`ScaleFactorChanged`, and `Focused` window events (not on pointer moves or
redraws). Components can bind maximize/restore icons and labels to it.
`Platform::window_maximized(id)` reads the current state directly from a
platform backend.

## Window focus

`TreeHandle::window_focused()` and `UiTree::window_focused()` return a
`Signal<bool>` that says whether the window has the keyboard focus. It starts as
`true` and follows the window's focus events. Read it to reload data that may
have changed while the user was elsewhere, or to save before they leave.

An effect runs once when it is created, so compare with the previous value to
act only when the focus comes back:

```rust
use std::cell::Cell;
use std::rc::Rc;

use rui::events::{InputEvent, WindowEvent};
use rui::prelude::*;

fn main() {
    let mut tree = UiTree::new();
    let focused = tree.handle().window_focused();
    let reloads = Rc::new(Cell::new(0));
    let counted = Rc::clone(&reloads);
    let had_focus = Cell::new(true);
    effect(move || {
        let has_focus = focused.get();
        if !had_focus.replace(has_focus) && has_focus {
            // Reload here.
            counted.set(counted.get() + 1);
        }
    });
    assert_eq!(reloads.get(), 0);

    tree.handle_event(InputEvent::Window(WindowEvent::Focused(false)));
    tree.handle_event(InputEvent::Window(WindowEvent::Focused(true)));
    assert_eq!(reloads.get(), 1);
}
```

In a `HeadlessApp` test, send the same events with `app.input(...)`.

## Opening external URLs

From event handlers call `EventCtx::open_url(url)`; from link callbacks and
tasks call `TreeHandle::open_url(url)`. Both validate immediately with
`validate_open_url` and return `Result<(), UrlError>`; an invalid URL queues
nothing. A valid URL queues `WindowCommand::OpenUrl(String)`. The tree handle
puts it in the shared request queue, so it also works outside events, wakes the
app runner, and requests a redraw. The runner flushes it to
`Platform::open_url(url)`, which validates again; a launch failure is printed
to stderr without the URL's user info, query, or fragment. Raw
`WindowCommand::OpenUrl` commands are validated by the runner and platform
backend, so they cannot bypass validation.

```rust,no_run
use rui::prelude::*;

fn main() -> Result<(), rui::PlatformError> {
    App::window("Links", Size::new(480.0, 320.0)).run(|| {
        div().on(Event::Click, |cx: &mut EventCtx<'_>| {
            let _ = cx.open_url("https://example.com/docs");
        })
    })
}
```

Only `http` and `https` URLs are accepted; validation rejects leading or
embedded whitespace, control characters, backslashes, quotes, angle brackets,
backticks, option-like leading `-`, malformed schemes, and missing hosts. A
disallowed scheme returns the typed `PlatformError::Url(UrlError::UnsupportedScheme(..))`.
The URL is never passed through a shell, and Linux and Windows start the system
launcher with the URL as a single argument. `validate_open_url(url)` exposes
the same check when an app wants to validate before showing a control. Opening
a URL in a real browser is not exercised by automated tests.
