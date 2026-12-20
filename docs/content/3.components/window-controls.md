---
title: "Window Controls"
description: "Minimize, maximize or restore, and close buttons for frameless windows"
name: "window-controls"
module: "src/ui/window_controls.rs"
group: "Components"
order: 17
categories: ["action"]
stories: ["default","custom_order"]
---

::component-preview{name="window-controls" story="default"}
```rust
// Window controls — reference registry component.
//
// Copied into projects by `cargo rui add window-controls`; from then on the
// code belongs to the project. Minimize, maximize or restore, and close
// buttons for frameless windows, mainly on Linux and usable on Windows.
//
// The item is not meant for macOS: the native traffic lights already exist
// there, and a window that hides its title still keeps them. On macOS the
// buttons are not hidden by magic; simply do not render them.
//
// `WindowControls` issues `WindowCommand::Minimize`, `ToggleMaximize`, and
// `Close`. The maximize button swaps its icon and accessible label between
// "Maximize" and "Restore" through the reactive `window_maximized()` signal.
// Each button has an accessible name, a visible focus ring, hover and active
// states, and light and dark tokens; close turns destructive on hover.
//
// The sizes and states come from the shadcn/ui ghost icon button (`size-9`,
// `outline-none`, `focus-visible:ring-[3px]`, `motion-reduce:`), with explicit
// `active:` and destructive close states added because shadcn/ui has no
// window-control component. Differences from shadcn/ui:
// - There is no component to copy verbatim, so the base is the ghost icon
//   button with `active:` states and a destructive close hover.
// - The buttons are plain `button` elements with pointer and Enter/Space
//   handling, as the registry `button` item is built on `Pressable` without an
//   `EventCtx`.

use rui::events::{InputEvent, Key, KeyState, NamedKey};
use rui::prelude::*;
use rui::{BuildCx, NodeId, View, WindowCommand};

const PANEL_CLASS: Class = tw!("flex shrink-0 items-center");

variants! {
    ControlStyle {
        base: "inline-flex size-9 shrink-0 select-none items-center justify-center rounded-md text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none",
        kind: {
            normal: "text-foreground hover:bg-accent hover:text-accent-foreground active:bg-accent active:text-accent-foreground dark:hover:bg-accent/50 dark:active:bg-accent/50",
            close: "text-foreground hover:bg-destructive hover:text-destructive-foreground active:bg-destructive active:text-destructive-foreground",
        },
    }
}

/// One button of [`WindowControls`].
///
/// `order` of the controls uses this enum to choose which buttons exist and
/// in which direction; omit a variant to leave that button out.
///
/// # Example
///
/// ```rust,ignore
/// // Inside the copied `src/ui/window_controls.rs` module:
/// use rui::prelude::*;
///
/// let order = vec![
///     WindowControl::Minimize,
///     WindowControl::Maximize,
///     WindowControl::Close,
/// ];
/// let view = view! { <WindowControls order={order} /> };
/// ```
///
/// The example is ignored as a standalone doctest because the copied
/// component lives in the application's `ui` module, where `WindowControls`
/// and `WindowControl` are in scope together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WindowControl {
    /// Minimizes the window with `WindowCommand::Minimize`.
    Minimize,
    /// Maximizes or restores the window with `WindowCommand::ToggleMaximize`.
    Maximize,
    /// Requests closing the window with `WindowCommand::Close`.
    Close,
}

/// Default order of the window control buttons.
fn default_order() -> Vec<WindowControl> {
    vec![
        WindowControl::Minimize,
        WindowControl::Maximize,
        WindowControl::Close,
    ]
}

/// A small wrapper that reads the reactive maximized signal at mount time.
struct WithMaximized<F>(F);

impl<F, V> View for WithMaximized<F>
where
    F: FnOnce(Signal<bool>) -> V + 'static,
    V: View,
{
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let maximized = cx.handle().window_maximized();
        (self.0)(maximized).mount(cx)
    }
}

fn control_style(control: WindowControl) -> Class {
    match control {
        WindowControl::Close => ControlStyle::new(Kind::Close),
        WindowControl::Minimize | WindowControl::Maximize => {
            ControlStyle::new(Kind::Normal)
        }
    }
}

fn control_command(control: WindowControl) -> WindowCommand {
    match control {
        WindowControl::Minimize => WindowCommand::Minimize,
        WindowControl::Maximize => WindowCommand::ToggleMaximize,
        WindowControl::Close => WindowCommand::Close,
    }
}

fn control_label(control: WindowControl, maximized: Signal<bool>) -> Prop<String> {
    match control {
        WindowControl::Minimize => Prop::value(String::from("Minimize")),
        WindowControl::Maximize => Prop::closure(move || {
            String::from(if maximized.get() {
                "Restore"
            } else {
                "Maximize"
            })
        }),
        WindowControl::Close => Prop::value(String::from("Close")),
    }
}

fn control_icon(control: WindowControl, maximized: Signal<bool>) -> Prop<String> {
    match control {
        WindowControl::Minimize => Prop::value(String::from(rui::icons::MINUS.svg())),
        WindowControl::Maximize => Prop::closure(move || {
            let icon = if maximized.get() {
                rui::icons::COPY
            } else {
                rui::icons::SQUARE
            };
            String::from(icon.svg())
        }),
        WindowControl::Close => Prop::value(String::from(rui::icons::X.svg())),
    }
}

fn control_test_id(control: WindowControl) -> &'static str {
    match control {
        WindowControl::Minimize => "window-minimize",
        WindowControl::Maximize => "window-maximize",
        WindowControl::Close => "window-close",
    }
}

fn control_button(control: WindowControl, maximized: Signal<bool>) -> impl View {
    let style = control_style(control);
    let label = control_label(control, maximized);
    let icon = control_icon(control, maximized);
    let test_id = control_test_id(control);
    let click_command = control_command(control);
    let enter_command = control_command(control);
    let space_command = control_command(control);
    let space_armed = signal(false);
    view! {
        <button
            role="button"
            label={label}
            test_id={test_id}
            class={style}
            on:click={move |cx: &mut EventCtx<'_>| {
                if cx.is_default_prevented() {
                    return;
                }
                cx.window_command(click_command.clone());
            }}
            on:key-down={move |cx: &mut EventCtx<'_>| {
                let InputEvent::Key(key) = cx.input() else {
                    return;
                };
                if key.state != KeyState::Pressed
                    || key.is_composing
                    || cx.target() != cx.current_target()
                {
                    return;
                }
                match key.key {
                    Key::Named(NamedKey::Enter) => {
                        cx.prevent_default();
                        space_armed.set(false);
                        if !key.repeat {
                            cx.window_command(enter_command.clone());
                        }
                    }
                    Key::Named(NamedKey::Space) => {
                        cx.prevent_default();
                        if !key.repeat {
                            space_armed.set(true);
                        }
                    }
                    _ => {}
                }
            }}
            on:key-up={move |cx: &mut EventCtx<'_>| {
                let InputEvent::Key(key) = cx.input() else {
                    return;
                };
                if key.state != KeyState::Released || cx.target() != cx.current_target() {
                    return;
                }
                if matches!(key.key, Key::Named(NamedKey::Space)) {
                    cx.prevent_default();
                    if key.is_composing {
                        space_armed.set(false);
                    } else if space_armed.get() {
                        space_armed.set(false);
                        cx.window_command(space_command.clone());
                    }
                }
            }}
            on:blur={move |_cx: &mut EventCtx<'_>| space_armed.set(false)}
        >
            <svg src={icon} class="size-4 shrink-0" />
        </button>
    }
}

/// Minimize, maximize or restore, and close buttons for frameless windows.
///
/// `order` chooses the buttons and their direction; omit a variant to leave
/// that button out, and pass the list reversed for desktops that put the
/// controls first. The default is `Minimize`, `Maximize`, `Close`. The
/// maximize button switches its icon and accessible name to "Restore" from
/// `window_maximized()`. `class` is reactive and merges over the panel style.
///
/// The item is for frameless windows, mainly on Linux and Windows. On macOS
/// use the native traffic lights instead; nothing hides the buttons there
/// automatically.
///
/// # Example
///
/// ```rust,ignore
/// // Inside the copied `src/ui/window_controls.rs` module:
/// use rui::prelude::*;
///
/// fn title_bar() -> impl View {
///     view! {
///         <div class="flex h-10 items-center justify-between px-3" data-rui-drag-region>
///             <span>"Title"</span>
///             <WindowControls order={vec![
///                 WindowControl::Close,
///                 WindowControl::Minimize,
///             ]} />
///         </div>
///     }
/// }
/// ```
///
/// The example is ignored as a standalone doctest because the copied
/// component lives in the application's `ui` module, where `WindowControls`
/// and `WindowControl` are in scope together.
#[component]
pub fn WindowControls(
    #[prop(default = default_order())] order: Vec<WindowControl>,
    class: Prop<Class>,
) -> impl View {
    let panel = {
        let user = class.clone();
        move || PANEL_CLASS.merge(user.get())
    };
    WithMaximized(move |maximized| {
        let mut buttons: Vec<AnyView> = Vec::with_capacity(order.len());
        for control in order {
            buttons.push(AnyView::new(control_button(control, maximized)));
        }
        view! {
            <div
                class={panel}
                role="group"
                label="Window controls"
                test_id="window-controls"
            >
                {buttons}
            </div>
        }
    })
}

/// The default controls in a frameless title bar.
#[story]
pub fn default() -> impl View {
    view! {
        <div class="flex h-10 w-80 items-center justify-between rounded-md border border-border bg-background pl-3 pr-1 text-sm text-foreground">
            <span class="select-none">"Window title"</span>
            <WindowControls />
        </div>
    }
}

/// A window without maximize, with the close button first.
#[story]
pub fn custom_order() -> impl View {
    view! {
        <div class="flex h-10 items-center justify-between rounded-md border border-border bg-background px-3 text-sm text-foreground">
            <WindowControls order={vec![WindowControl::Close, WindowControl::Minimize]} />
            <span class="select-none">"Window title"</span>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add window-controls"}

## Ownership

Copies the component source to `src/ui/window_controls.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot window-controls --story default`
- `custom_order` — `cargo rui screenshot window-controls --story custom_order`
