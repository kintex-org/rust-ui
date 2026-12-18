---
name: build-overlay-menu
description: Compose an overlay (Dialog, AlertDialog, Popover, Tooltip, Toast) or menu (Menu, ContextMenu, Select, Combobox) from the headless primitives. Use when an app needs an overlay or menu.
---

# Building an Overlay or Menu

The headless primitives from `rui::primitives` provide behavior, state and
accessibility without pixel styling; the appearance comes via `class` on the
parts. The parts are used in `view!` as tags with module path
(`<dialog::Root>`, `<menu::Item>`); the props type derives from the
tag name (`dialog::RootProps`). Guide in the handbook:
[Overlays](../../../docs/content/2.guide/overlays.md) and
[Menus](../../../docs/content/2.guide/menus.md).

## Steps

1. **Choose a primitive.** Modal with focus trap: `dialog` or `alert_dialog`
   (the latter does not close on outside click and initially focuses `Cancel`).
   Non-modal at the trigger: `popover`. Hint on hover/focus: `tooltip`
   (with `Provider` for shared delay). Notifications:
   `toast` (with `Queue` and `Viewport`). Dropdown or context menu: `menu`
   or `context_menu`. Value selection: `select`. Text field with filtering
   list: `combobox`.
2. **Define state.** Controlled via `open` or `value` bound to a
   `Signal` with `on_open_change`/`on_value_change`, or uncontrolled via
   `default_open`/`default_value`. Do not mix both.
3. **Compose the parts.** `Root` wraps `Trigger` and `Content`.
   `Content` of Dialog, AlertDialog, Popover and Tooltip takes the content
   via a factory (`content={|| view! { … }}`) — with multiple
   root elements wrapped in a fragment `<>…</>`. `Content` of Menu,
   ContextMenu, Select and Combobox takes the entries directly as children.
4. **Add styling.** `class` on the parts; style states via variants like
   `data-[state=open]:…`, `data-[highlighted]:…`, `data-[side=…]:…` and
   `aria-checked` or `data-disabled`; guard transitions with
   `motion-reduce:transition-none`.
5. **Do not build accessibility yourself.** Roles, `aria-*` attributes,
   focus trap and focus return come from the primitive; set `label` on
   Trigger, Title and Description so screen readers have names.
6. **Test.** A mount test with `UiTree::new()` checks the structure without
   GPU; behavior (opening, keyboard, focus) is tested with `HeadlessApp`
   (see [Writing a headless test](../write-headless-test/SKILL.md)).

## Example

```rust
use rui::prelude::*;
use rui::primitives::menu;

fn main() {
    let last = signal(String::from("–"));
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <menu::Root>
            <menu::Trigger label="File">"File"</menu::Trigger>
            <menu::Content class="flex w-64 flex-col gap-1 rounded-md border border-border bg-background p-2">
                <menu::Item
                    value="open"
                    label="Open"
                    on_select={move |value: String| last.set(value)}
                    class="rounded px-2 py-1 text-sm"
                >
                    "Open"
                </menu::Item>
                <menu::Separator class="bg-border" />
                <menu::Item
                    value="quit"
                    label="Quit"
                    class="rounded px-2 py-1 text-sm"
                >
                    "Quit"
                </menu::Item>
            </menu::Content>
        </menu::Root>
    });
    assert!(tree.node(root).is_some());
}
```

## Verifying

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
```

In the rust-ui repository these commands run across the entire workspace:
`cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace` and
`RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`. The examples
of this skill are compiled as doc tests via `crates/rui/src/guide_doctests.rs`.
