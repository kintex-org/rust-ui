//! Window foundations story: a custom font, a custom title bar, drag regions,
//! window controls, a scroll area with a sticky header, and an external link.
//!
//! The story uses the bundled JetBrains Mono font from the repository under
//! the family [`FONT_FAMILY`] (license: `crates/rui-text/assets/JetBrainsMono-OFL.txt`).

use rui::events::{InputEvent, Key, KeyState, MouseButton, NamedKey};
use rui::prelude::*;
use rui::{ResizeEdge, TitleBarOptions, WindowCommand, WindowOptions};

mod window_controls {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/items/window-controls.rs"
    ));
}

/// Family name registered for the bundled story font.
///
/// # Example
///
/// ```rust
/// assert_eq!(window_story::FONT_FAMILY, "Story Mono");
/// ```
pub const FONT_FAMILY: &str = "Story Mono";

/// JetBrains Mono Variable, used as the story's own font family.
///
/// # Example
///
/// ```rust
/// assert!(window_story::FONT_DATA.starts_with(&[0, 1, 0, 0]));
/// ```
pub const FONT_DATA: &[u8] =
    include_bytes!("../../../crates/rui-text/assets/JetBrainsMono-Variable.ttf");

/// Platform chrome used by the story.
///
/// # Example
///
/// ```rust
/// use window_story::WindowChrome;
///
/// let chrome = WindowChrome::Frameless;
/// assert_ne!(chrome, WindowChrome::MacOs);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowChrome {
    /// macOS: hidden title with positioned traffic lights and content kept
    /// clear of them.
    MacOs,
    /// Frameless Linux and Windows: no decorations, the `window-controls`
    /// item, and resize edges built from [`WindowCommand::Resize`].
    Frameless,
}

/// Window options for the story's chrome mode.
///
/// On macOS `MacOs` hides the title and places the traffic lights at
/// `traffic_light_y`; `Frameless` turns decorations off on every platform.
///
/// # Example
///
/// ```rust
/// use window_story::{WindowChrome, window_options};
///
/// let options = window_options(WindowChrome::Frameless, 10.0);
/// assert!(!options.decorations);
/// let macos = window_options(WindowChrome::MacOs, 10.0);
/// assert!(macos.titlebar.hidden_title);
/// assert!(macos.titlebar.traffic_light_position.is_some());
/// ```
pub fn window_options(chrome: WindowChrome, traffic_light_y: f32) -> WindowOptions {
    let size = Size::new(760.0, 520.0);
    match chrome {
        WindowChrome::MacOs => {
            WindowOptions::new("rust-ui - Window Story", size).with_titlebar(TitleBarOptions {
                hidden_title: true,
                traffic_light_position: Some(Point::new(12.0, traffic_light_y)),
            })
        }
        WindowChrome::Frameless => {
            let mut options = WindowOptions::new("rust-ui - Window Story", size);
            options.decorations = false;
            options
        }
    }
}

const TITLE_BAR_CLASS: Class = tw!(
    "flex shrink-0 select-none items-center gap-2 border-b border-border bg-muted/40 text-foreground"
);
const TITLE_BAR_MACOS_CLASS: Class = tw!("h-14 pl-20 pr-3");
const TITLE_BAR_FRAMELESS_CLASS: Class = tw!("h-10 pl-3 pr-0");
const TITLE_BUTTON_CLASS: Class = tw!(
    "rounded-md border border-border bg-background px-2 py-1 text-xs font-medium text-foreground outline-none transition-colors hover:bg-accent hover:text-accent-foreground active:bg-accent focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 motion-reduce:transition-none"
);
const LINK_BUTTON_CLASS: Class = tw!(
    "w-fit rounded-sm text-sm font-medium text-primary underline outline-none hover:no-underline focus-visible:ring-[3px] focus-visible:ring-ring/50"
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyTrigger {
    Activate,
    Armed,
    Ignore,
}

fn key_down(cx: &mut EventCtx<'_>, armed: Signal<bool>) -> KeyTrigger {
    let InputEvent::Key(key) = cx.input() else {
        return KeyTrigger::Ignore;
    };
    if key.state != KeyState::Pressed || key.is_composing || cx.target() != cx.current_target() {
        return KeyTrigger::Ignore;
    }
    match key.key {
        Key::Named(NamedKey::Enter) => {
            cx.prevent_default();
            armed.set(false);
            if key.repeat {
                KeyTrigger::Ignore
            } else {
                KeyTrigger::Activate
            }
        }
        Key::Named(NamedKey::Space) => {
            cx.prevent_default();
            if !key.repeat {
                armed.set(true);
            }
            KeyTrigger::Armed
        }
        _ => KeyTrigger::Ignore,
    }
}

fn key_up(cx: &mut EventCtx<'_>, armed: Signal<bool>) -> bool {
    let InputEvent::Key(key) = cx.input() else {
        return false;
    };
    if key.state != KeyState::Released || cx.target() != cx.current_target() {
        return false;
    }
    if matches!(key.key, Key::Named(NamedKey::Space)) {
        cx.prevent_default();
        if key.is_composing {
            armed.set(false);
        } else if armed.get() {
            armed.set(false);
            return true;
        }
    }
    false
}

fn open_example_url(cx: &mut EventCtx<'_>) {
    let _ = cx.open_url("https://example.com");
}

fn is_primary_pointer(cx: &EventCtx<'_>) -> bool {
    match cx.input() {
        InputEvent::Pointer(pointer) => {
            pointer.button.is_none() || matches!(pointer.button, Some(MouseButton::Left))
        }
        _ => true,
    }
}

fn resize_edge(edge: ResizeEdge, class: Class, test_id: &'static str) -> impl View {
    view! {
        <div
            class={class}
            test_id={test_id}
            on:press={move |cx: &mut EventCtx<'_>| {
                if !is_primary_pointer(cx) {
                    return;
                }
                cx.prevent_default();
                cx.window_command(WindowCommand::Resize(edge));
            }}
        />
    }
}

fn resize_edges() -> impl View {
    let top = tw!("absolute top-0 right-1.5 left-1.5 z-50 h-1.5 cursor-ns-resize");
    let bottom = tw!("absolute right-1.5 bottom-0 left-1.5 z-50 h-1.5 cursor-ns-resize");
    let left = tw!("absolute top-1.5 bottom-1.5 left-0 z-50 w-1.5 cursor-ew-resize");
    let right = tw!("absolute top-1.5 right-0 bottom-1.5 z-50 w-1.5 cursor-ew-resize");
    let top_left = tw!("absolute top-0 left-0 z-50 h-1.5 w-1.5 cursor-nwse-resize");
    let top_right = tw!("absolute top-0 right-0 z-50 h-1.5 w-1.5 cursor-nesw-resize");
    let bottom_left = tw!("absolute bottom-0 left-0 z-50 h-1.5 w-1.5 cursor-nesw-resize");
    let bottom_right = tw!("absolute right-0 bottom-0 z-50 h-1.5 w-1.5 cursor-nwse-resize");
    view! {
        <>
            {resize_edge(ResizeEdge::Top, top, "resize-top")}
            {resize_edge(ResizeEdge::Bottom, bottom, "resize-bottom")}
            {resize_edge(ResizeEdge::Left, left, "resize-left")}
            {resize_edge(ResizeEdge::Right, right, "resize-right")}
            {resize_edge(ResizeEdge::TopLeft, top_left, "resize-top-left")}
            {resize_edge(ResizeEdge::TopRight, top_right, "resize-top-right")}
            {resize_edge(ResizeEdge::BottomLeft, bottom_left, "resize-bottom-left")}
            {resize_edge(ResizeEdge::BottomRight, bottom_right, "resize-bottom-right")}
        </>
    }
}

/// Builds the story view for the given chrome mode.
///
/// The title bar is a drag region with a title and one normal button. Below it
/// are the custom font next to the default font, a link-like button that opens
/// `https://example.com`, and a scroll area with a `sticky top-0` header.
///
/// # Example
///
/// ```rust
/// use rui::prelude::*;
/// use window_story::{WindowChrome, story_view};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(story_view(WindowChrome::Frameless));
/// assert!(tree.node(root).is_some());
/// ```
pub fn story_view(chrome: WindowChrome) -> impl View {
    let clicks = signal(0u32);
    let title_bar_class = TITLE_BAR_CLASS.merge(match chrome {
        WindowChrome::MacOs => TITLE_BAR_MACOS_CLASS,
        WindowChrome::Frameless => TITLE_BAR_FRAMELESS_CLASS,
    });
    let controls = match chrome {
        WindowChrome::Frameless => AnyView::new(view! { <window_controls::WindowControls /> }),
        WindowChrome::MacOs => AnyView::new(div()),
    };
    let rows: Vec<String> = (1..=24).map(|index| format!("Row {index}")).collect();
    let title_armed = signal(false);
    let url_armed = signal(false);
    view! {
        <div
            class="relative flex h-full w-full flex-col overflow-hidden bg-background text-foreground"
            test_id="window-story"
        >
            <div
                class={title_bar_class}
                data-rui-drag-region
                test_id="title-bar"
            >
                <span class="text-sm font-medium" test_id="title">"Window Story"</span>
                <button
                    role="button"
                    label="Title bar button"
                    test_id="title-button"
                    class={TITLE_BUTTON_CLASS}
                    on:click={move |cx: &mut EventCtx<'_>| {
                        if cx.is_default_prevented() {
                            return;
                        }
                        clicks.update(|count| *count += 1);
                    }}
                    on:key-down={move |cx: &mut EventCtx<'_>| {
                        if key_down(cx, title_armed) == KeyTrigger::Activate {
                            clicks.update(|count| *count += 1);
                        }
                    }}
                    on:key-up={move |cx: &mut EventCtx<'_>| {
                        if key_up(cx, title_armed) {
                            clicks.update(|count| *count += 1);
                        }
                    }}
                    on:blur={move |_cx: &mut EventCtx<'_>| title_armed.set(false)}
                >
                    {move || format!("Clicked {}", clicks.get())}
                </button>
                <div class="ml-auto flex items-center">{controls}</div>
            </div>
            <div class="flex min-h-0 flex-1 flex-col gap-4 p-6">
                <div class="flex flex-wrap items-baseline gap-4">
                    <span class="font-[Story_Mono] text-lg" test_id="custom-font">"Story Mono"</span>
                    <span class="text-lg" test_id="default-font">"Default font"</span>
                </div>
                <p class="text-sm text-muted-foreground">
                    "The title bar is a drag region; the button inside it stays clickable."
                </p>
                <button
                    role="button"
                    label="Open example.com"
                    test_id="open-url"
                    class={LINK_BUTTON_CLASS}
                    on:click={move |cx: &mut EventCtx<'_>| {
                        if cx.is_default_prevented() {
                            return;
                        }
                        open_example_url(cx);
                    }}
                    on:key-down={move |cx: &mut EventCtx<'_>| {
                        if key_down(cx, url_armed) == KeyTrigger::Activate {
                            open_example_url(cx);
                        }
                    }}
                    on:key-up={move |cx: &mut EventCtx<'_>| {
                        if key_up(cx, url_armed) {
                            open_example_url(cx);
                        }
                    }}
                    on:blur={move |_cx: &mut EventCtx<'_>| url_armed.set(false)}
                >
                    "Open https://example.com"
                </button>
                <div
                    class="flex min-h-0 flex-1 flex-col overflow-y-auto rounded-lg border border-border bg-background"
                    test_id="scroll-area"
                >
                    <div
                        class="sticky top-0 z-10 flex h-10 shrink-0 items-center border-b border-border bg-muted/95 px-3 text-sm font-semibold"
                        test_id="sticky-header"
                    >
                        "Sticky header"
                    </div>
                    <For each={rows} key={|row: &String| row.clone()}>
                        <div class="flex h-11 shrink-0 items-center border-b border-border px-3 text-sm">
                            {item.clone()}
                        </div>
                    </For>
                </div>
            </div>
            {match chrome {
                WindowChrome::Frameless => AnyView::new(resize_edges()),
                WindowChrome::MacOs => AnyView::new(div()),
            }}
        </div>
    }
}
