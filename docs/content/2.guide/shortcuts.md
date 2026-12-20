---
title: "Keyboard shortcuts"
order: 20
---

# Keyboard shortcuts

`use_shortcut` registers an application-wide keyboard shortcut. It fires no
matter which element has focus, and also when nothing is focused. The
registration belongs to the reactive scope of the component that called it:
when the component is removed, the shortcut is removed with it.

`Shortcut` uses the same accelerator syntax as native menu entries
(`CmdOrCtrl+K`, `Alt+T`, `Shift+F5`, `Escape`, ...). `CmdOrCtrl` is Command
on macOS and Control elsewhere. `Shortcut::parse` uses the compile target's
conventions; `Shortcut::parse_for(text, platform)` selects
`TextPlatform::MacOs`, `Linux` or `Windows` explicitly, which is how tests
cover both conventions on one host. Parsing returns a typed `ShortcutError`
whose variant names the bad token.

## Palette, sidebar and toast shortcuts

The registry items use the same API: `SidebarProvider` registers
`CmdOrCtrl+B` and toggles through `use_sidebar().toggle()`, `ToastViewport`
registers `Alt+T` with `.allow_in_modal(true)` to focus its notification
region, the command dialog story registers `CmdOrCtrl+K` with
`.allow_in_modal(true)` to toggle the palette, and `AppShell` registers its
own `CmdOrCtrl+B`. `Kbd`, `KbdGroup`, `DropdownMenuShortcut`,
`ContextMenuShortcut` and `CommandShortcut` accept a `Shortcut` and show its
platform label, parts and spoken label.

The three app-shell shortcuts are direct calls in the component body:

```rust
use rui::prelude::*;
use rui::view::{NodeRef, Show};

#[component]
fn Shell() -> impl View {
    let palette_open = signal(false);
    let sidebar_open = signal(true);
    let toast_region = NodeRef::new();

    // Cmd+K on macOS, Ctrl+K elsewhere: open the command palette.
    use_shortcut(
        Shortcut::parse("CmdOrCtrl+K").expect("valid shortcut"),
        move |_cx| {
            palette_open.set(true);
            true
        },
    );

    // Cmd+B on macOS, Ctrl+B elsewhere: toggle the sidebar.
    use_shortcut(
        Shortcut::parse("CmdOrCtrl+B").expect("valid shortcut"),
        move |_cx| {
            sidebar_open.set(!sidebar_open.get());
            true
        },
    );

    // Alt+T: focus the toast region. Option+T also produces "†" as text on
    // macOS; matching still uses the physical key and the shortcut fires.
    let toast_ref = toast_region.clone();
    use_shortcut(
        Shortcut::parse("Alt+T").expect("valid shortcut"),
        move |cx| {
            if let Some(node) = toast_ref.id() {
                cx.focus(node);
            }
            true
        },
    );

    view! {
        <div class="flex h-screen">
            <Show when={sidebar_open}>
                <aside class="w-56 border-r border-border p-2">"Sidebar"</aside>
            </Show>
            <div class="flex flex-1 flex-col gap-2 p-4">
                <div
                    node_ref={toast_region}
                    tabindex="0"
                    label="Notifications"
                    class="rounded border border-border p-2"
                >
                    "Toast region"
                </div>
                <Show when={palette_open}>
                    <div class="rounded border border-border p-2">"Command palette"</div>
                </Show>
            </div>
        </div>
    }
}

fn main() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(Shell(ShellProps::builder().build()));
    assert!(tree.node(root).is_some());
}
```

The handler returns `true` when it handled the key; returning `false` declines
so an older enabled registration of the same shortcut can run. The newest
enabled registration is asked first. `enabled` accepts a bool, signal, memo or
closure, so a shortcut can be switched off reactively without removing it:

```rust
use rui::prelude::*;
use rui::view::div;

let enabled = signal(true);
let shortcut = Shortcut::parse("CmdOrCtrl+K").expect("valid shortcut");
let mut tree = UiTree::new();
tree.mount_view(rui::view::component(
    "Demo",
    rui::view::SourceLocation::new("demo.rs", 1, 1),
    move || {
        let _registration = use_shortcut(shortcut, |_cx| true).enabled(enabled);
        div()
    },
));
```

`.repeat(true)` opts into auto-repeat events (off by default).
`.allow_in_modal(true)` lets a shortcut registered outside a modal dialog
fire while the dialog is open; by default a modal blocks all shortcuts outside
its content. `.remove()` removes a registration immediately; a handler may
register or remove shortcuts or remove its own component while it runs.

## Labels for the Kbd item and menus

A `Shortcut` offers the platform-aware whole label, the separate key parts for
a `KbdGroup`, and a spoken text for accessibility:

```rust
use rui::prelude::*;

let mac = Shortcut::parse_for("CmdOrCtrl+Shift+K", TextPlatform::MacOs).unwrap();
assert_eq!(mac.label_for(TextPlatform::MacOs), "⇧⌘K");
assert_eq!(mac.parts_for(TextPlatform::MacOs), vec!["⇧", "⌘", "K"]);
assert_eq!(mac.spoken_label_for(TextPlatform::MacOs), "Shift Command K");

let linux = Shortcut::parse_for("CmdOrCtrl+Shift+K", TextPlatform::Linux).unwrap();
assert_eq!(linux.label_for(TextPlatform::Linux), "Ctrl+Shift+K");
assert_eq!(linux.parts_for(TextPlatform::Linux), vec!["Ctrl", "Shift", "K"]);
assert_eq!(linux.spoken_label_for(TextPlatform::Linux), "Control Shift K");
assert_eq!(linux.label(), linux.label_for(TextPlatform::default()));

// MenuEntry takes the same syntax. menu_shortcut() returns the resolved form
// accepted by native menus for the platform used to parse the shortcut.
let menu_shortcut = Shortcut::parse("CmdOrCtrl+K").unwrap().menu_shortcut();
let entry = rui::MenuEntry::Item {
    id: String::from("palette"),
    label: String::from("Command palette"),
    enabled: true,
    checked: false,
    shortcut: Some(menu_shortcut),
};
assert!(matches!(entry, rui::MenuEntry::Item { .. }));
```

On macOS the label uses Apple's modifier order (control, option, shift,
command) and symbols such as `⌃⌥⇧⌘K`; elsewhere modifiers are joined with
`+`, as in `Ctrl+Alt+Shift+K`. Meta is labelled `Win`/`Windows` on Windows and
`Super` on Linux. Enter, Escape, arrows and function keys have
platform-appropriate names (`↩`, `⎋`, `↑` on macOS; `Enter`, `Esc`, `↑`
elsewhere). The spoken text uses full modifier names (`Command K`,
`Control K`, `Option T`).

## Layouts, symbols and Option

Matching uses the logical key and its produced character, with these layout
rules:

- Letters and named keys keep an explicit Shift rule: `Shift+K` arrives as
  `"K"`, and `K` does not match a shifted key.
- Digits and symbols follow the produced character, so the Shift that a
  layout needs to produce it does not matter unless the shortcut names Shift:
  on a German keyboard `CmdOrCtrl+/` matches `/` (Shift+7), `CmdOrCtrl+=`
  matches `=` (Shift+0), and on French AZERTY `CmdOrCtrl+1` matches a shifted
  `1`. `CmdOrCtrl+Shift+/` also matches both `/` and `?`. Letters stay strict.
- Option/Alt on macOS changes the logical key (`Option+L` is `@`, `Option+5`
  is `[`, `Option+7` is `|`, `Option+N` is a dead key). Matching uses the
  layout key without modifiers (`KeyEvent::key_without_modifiers`, carried
  from winit) while Alt is held, so `Alt+L`, `Alt+5`, `Alt+7` and `Alt+N`
  match without depending on the produced text. On German QWERTZ `Alt+Z`
  matches the key labelled Z rather than physical Y. The physical fallback is
  kept for non-Latin layouts such as Cyrillic, where `CmdOrCtrl+K` still works
  through the physical key position.
- The menu parser (`muda`) has no accelerator name for the main-keyboard plus
  key; it only knows `NumpadPlus`/`NumpadAdd` for the numeric keypad. Write
  zoom in as `CmdOrCtrl+=`, not `CmdOrCtrl+Plus` or `CmdOrCtrl++` (both are
  parse errors). On a US layout press the `=`/`+` key without Shift, or use
  `CmdOrCtrl+Shift+=` for the shifted plus symbol. On a German layout `=` is
  Shift+0, so `CmdOrCtrl+=` matches the `=` key; the separate unshifted `+`
  key produces `+` and does not match `CmdOrCtrl+=`.

## When a shortcut fires

For a pressed key, `UiTree` resolves shortcuts in this order:

1. The focused element's `KeyDown` handlers run first. If one calls
   `prevent_default`, no shortcut fires.
2. Escape first goes to the topmost open overlay. If the overlay dismisses,
   it wins over an app-wide Escape shortcut. A non-modal overlay with
   `dismiss_on_escape(false)` does not dismiss and lets the app-wide Escape
   shortcut through; a modal dialog with `dismiss_on_escape(false)` still
   blocks outside shortcuts through the modal rule.
3. Registered shortcuts are checked from newest to oldest. The first enabled
   handler that returns `true` handles the event, so neither scrolling, text
   input, Tab focus, link activation nor other defaults run afterwards.
4. Only if nothing handled the key do the remaining defaults (link activation,
   static text selection, Tab focus, keyboard scrolling, text input) run.

Text fields keep their editing keys: their `KeyDown` handler prevents default
for Command/Ctrl+A, C, X, V, Z and the arrow keys before shortcuts are
considered. Without Command, Control or Alt, a focused editable text field
owns characters, Space, Enter, Tab, Backspace, Delete, the arrow keys and
Home/End/PageUp/PageDown; those shortcuts do not fire there. Function keys
(`F1`, `F5`, `Shift+F5`, ...), Escape and other named keys still fire in a
field, as do shortcuts with Command/Control/Alt (for example `CmdOrCtrl+/`).

Two input cases never trigger a shortcut: an active IME composition
(`KeyEvent::is_composing` or a preedit on the focused editor), and AltGr on
Windows and Linux, recognized as Ctrl+Alt together with non-control produced
text. Control characters alone do not count as AltGr text. macOS has no
AltGr, so Ctrl+Option shortcuts can still fire when the combination delivers
text (for example `Ctrl+Alt+K`). Alt+T on macOS is not suppressed either:
Option+T produces a character as text, and the shortcut still fires.

Matching is case-insensitive and ignores Caps Lock. Shift is significant and
handled explicitly: `Shift+K` arrives as logical `"K"`, and
`CmdOrCtrl+Shift+/` may arrive as logical `"?"`. On Latin layouts, including
Dvorak and German QWERTZ, the logical key wins, so `Ctrl+Z` is the key labelled
Z regardless of its physical position. On non-Latin layouts such as Cyrillic,
a shortcut with an ASCII letter (`CmdOrCtrl+K`) falls back to `physical_key`
and still fires. Event modifiers include Shift, Control, Alt and Meta; Caps
Lock is ignored.

## Handler context

Shortcuts have no target node, so the handler receives `ShortcutCtx` instead
of `EventCtx`. It offers `key_event()`, `input()`, `modifiers()`, `now()`,
`clipboard()`, `focus(node)`, `request_frame()`, `window_command(command)`,
`open_url(url)`, `schedule_at(deadline, callback)` and `cancel_timer(id)`.
Like `EventCtx`, focus, frame requests, timers and window commands are queued
and applied after the handler returns `true`. Reactive signal updates notify
their bindings as usual; use `request_frame()` when something outside the
tree needs a redraw.

## Modal dialogs

While a modal overlay layer is open, its content is the only place whose
shortcuts fire by default. A registration made in the main tree or in a
non-modal overlay outside it is skipped. A registration made inside the modal
content (via the overlay's `OverlayContext`) still fires, and an outside
registration can opt in with `.allow_in_modal(true)` — useful for a global
Escape or a command palette toggle while a dialog is open. This modal rule is
what blocks an outside Escape shortcut when a modal has
`dismiss_on_escape(false)`.

## Native menus

A menu entry whose accelerator matches a shortcut is handled by the operating
system before the window receives the key event on macOS (and Windows
accelerators can consume it as well). If both a `MenuEntry` and a
`use_shortcut` registration use the same shortcut, the menu generally fires
and the tree shortcut does not, so one user action stays one trigger on
macOS; on platforms without native menu bars or when the menu does not
consume the key, the tree shortcut fires instead. Avoid relying on both:
either let the menu handler call the same action, or register only the tree
shortcut. If both must exist, make the action idempotent. Create the menu
entry with `shortcut.menu_shortcut()` so the accelerator string and the
shortcut registration mean the same combination.

## Cost

Registration touches the tree's shortcut registry only when it changes;
frames do not walk the registry. A key press scans at most the number of
registered shortcuts once, plus handlers that decline the key.
