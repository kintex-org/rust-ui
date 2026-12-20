---
title: "Menus"
order: 10
---

# Menus

The menu-like primitives from `rui::primitives` — `menu` (the basis for
dropdown menus), `context_menu`, `select` and `combobox` — provide
behavior, state and accessibility without pixel styling; the appearance
comes via `class`. The model is the WAI-ARIA Authoring Practices.

Common foundation:

- **Overlay:** The expanding parts (`Content`, `SubContent`) render on
  the overlay layer and position themselves at the trigger. Outside click,
  focus outside and Escape close the topmost layer. When closed, the
  subtree remains mounted and is taken out of layout, hit test and
  accessibility tree — the item registration thereby remains. Unlike the
  overlays in [Overlays](/guide/overlays), these `Content` parts take their
  children directly, no content factory.
- **Navigation:** The entries register themselves in a roving group. Menu
  and context menu thereby move the real keyboard focus (roving tabindex
  after the WAI-ARIA menu pattern); select and combobox leave the focus on
  the trigger or input field and point via `aria-activedescendant` to the
  active entry. Every navigation skips deactivated entries (`disabled`).
- **Typeahead:** Characters collect in a buffer with a timer on the tree
  clock: after 500 ms without a key the buffer is empty again; pressing
  the same character repeatedly cycles between the hits.
- **State:** `open`/`default_open`/`on_open_change` as well as
  `value`/`default_value`/`on_value_change` follow the
  controlled/uncontrolled pattern; in `view!` you bind signals
  directly to the props.

## Menu

`menu` is the basis for dropdown menus; `context_menu` reuses the same
entries.

| Part | Role | Purpose |
| --- | --- | --- |
| `Root` | – | State (`open`), provides the context of the layer |
| `Trigger` | – | Opens per click, `aria-haspopup="menu"`, `aria-expanded` |
| `Content` | `menu` | The expanding layer, positioned at the trigger |
| `Item` | `menuitem` | Activation per Enter, space or click; `close_on_select`, `on_select` |
| `CheckboxItem` | `menuitemcheckbox` | Toggle entry with `checked`/`on_checked_change`, `aria-checked` |
| `RadioGroup` / `RadioItem` | `group` / `menuitemradio` | Exclusive selection with `value`/`on_value_change`, `aria-checked` |
| `Group` / `Label` / `Separator` | `group` / – / `separator` | Structuring |
| `Sub` / `SubTrigger` / `SubContent` | – / `menuitem` / `menu` | Submenus as own overlay layers |

Keyboard model: arrow up/down moves highlight and focus (with wrap-around),
Home/End jump to the edges, typeahead jumps via the label start,
Enter and space activate the highlighted entry and close the menu,
Escape closes the open layer and returns the focus to the trigger.
Arrow right opens a submenu, arrow left closes it; hover opens submenus
delayed and closes them delayed, so that the pointer can cross the gap
between trigger and content.

State attributes: `data-state` (open/closed), `data-highlighted`,
`data-disabled`, `aria-checked` on checkbox and radio entries.

```rust
use rui::prelude::*;
use rui::primitives::menu;

fn main() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <menu::Root>
            <menu::Trigger label="Edit">"Edit"</menu::Trigger>
            <menu::Content class="flex w-64 flex-col gap-1 rounded-md border border-border bg-background p-2">
                <menu::Item
                    value="copy"
                    label="Copy"
                    class="rounded px-2 py-1 text-sm"
                >
                    "Copy"
                </menu::Item>
                <menu::Item
                    value="paste"
                    label="Paste"
                    class="rounded px-2 py-1 text-sm"
                >
                    "Paste"
                </menu::Item>
                <menu::Separator class="bg-border" />
                <menu::Sub>
                    <menu::SubTrigger label="Share" class="rounded px-2 py-1 text-sm">
                        "Share"
                    </menu::SubTrigger>
                    <menu::SubContent class="flex w-64 flex-col gap-1 rounded-md border border-border bg-background p-2">
                        <menu::Item
                            value="mail"
                            label="By email"
                            class="rounded px-2 py-1 text-sm"
                        >
                            "By email"
                        </menu::Item>
                    </menu::SubContent>
                </menu::Sub>
            </menu::Content>
        </menu::Root>
    });
    assert!(tree.node(root).is_some());
}
```

Checkbox and radio entries bind their state to signals like other
controlled props:

```rust
use rui::prelude::*;
use rui::primitives::menu;

fn main() {
    let wrap = signal(true);
    let sort = signal(String::from("name"));
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <menu::Root>
            <menu::Trigger label="View">"View"</menu::Trigger>
            <menu::Content class="flex w-64 flex-col gap-1 rounded-md border border-border bg-background p-2">
                <menu::CheckboxItem
                    value="wrap"
                    label="Word wrap"
                    checked={wrap}
                    class="rounded px-2 py-1 text-sm"
                >
                    "Word wrap"
                </menu::CheckboxItem>
                <menu::RadioGroup value={sort}>
                    <menu::RadioItem
                        value="name"
                        label="Name"
                        class="rounded px-2 py-1 text-sm"
                    >
                        "Name"
                    </menu::RadioItem>
                    <menu::RadioItem
                        value="date"
                        label="Date"
                        class="rounded px-2 py-1 text-sm"
                    >
                        "Date"
                    </menu::RadioItem>
                </menu::RadioGroup>
            </menu::Content>
        </menu::Root>
    });
    assert!(tree.node(root).is_some());
}
```

## ContextMenu

`context_menu` opens the same menu at the pointer position instead of at
the trigger. The entries (`Item`, `CheckboxItem`, `RadioGroup`, `Sub`, …)
are the parts from `menu` and are re-exported here.

- **Opening:** right-click at the pointer position, long press (default
  500 ms, adjustable via `long_press_delay` on the trigger, cancelled on
  release, leaving or too large a pointer path) as well as Shift+F10 or
  the menu key, anchored at the lower edge of the trigger.
- **Keyboard, state attributes and focus return** correspond to `menu`.

```rust
use rui::prelude::*;
use rui::primitives::context_menu;

fn main() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <context_menu::Root>
            <context_menu::Trigger
                label="Desktop"
                class="flex h-48 w-64 items-center justify-center rounded-md border border-border bg-muted text-sm text-muted-foreground"
            >
                "Right-click or Shift+F10"
            </context_menu::Trigger>
            <context_menu::Content class="flex w-64 flex-col gap-1 rounded-md border border-border bg-background p-2">
                <context_menu::Item
                    value="paste"
                    label="Paste"
                    class="rounded px-2 py-1 text-sm"
                >
                    "Paste"
                </context_menu::Item>
                <context_menu::Item
                    value="delete"
                    label="Delete"
                    class="rounded px-2 py-1 text-sm"
                >
                    "Delete"
                </context_menu::Item>
            </context_menu::Content>
        </context_menu::Root>
    });
    assert!(tree.node(root).is_some());
}
```

## Select

`select` is a value selection with an anchored listbox; the keyboard focus
remains on the trigger.

| Part | Role | Purpose |
| --- | --- | --- |
| `Root` | – | `value`/`default_value`/`on_value_change`, `placeholder` |
| `Trigger` | `combobox` | Opens per click, Enter or space; `aria-activedescendant` |
| `Value` | – | Shows the label of the chosen value or the placeholder |
| `Content` | `listbox` | The list; `position` controls the alignment |
| `Item` | `option` | `aria-selected`, `data-highlighted` |

Keyboard model: if the list is open, arrows, Home/End and typeahead only
move the highlight; Enter or space adopt it. If the list is closed,
arrows and typeahead change the value directly. Escape closes and leaves
the focus on the trigger.

Alignment: the `Content` prop `position` defaults to
`ListPosition::ItemAligned` — the list shifts so that the chosen entry
covers the trigger (via `item_height`). Without a chosen entry or with
`item_height = 0` it falls back to `ListPosition::Popper`
(normal anchoring next to the trigger); the `data-position` attribute
reports the actually used mode.

```rust
use rui::prelude::*;
use rui::primitives::select;

fn main() {
    let size = signal(String::from("medium"));
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <select::Root value={size} placeholder="Choose size">
            <select::Trigger
                label="Size"
                class="flex h-9 w-64 items-center rounded-md border border-input bg-background px-3 text-sm text-foreground"
            >
                <select::Value placeholder="Choose size" />
            </select::Trigger>
            <select::Content class="flex w-64 flex-col gap-1 rounded-md border border-border bg-background p-2">
                <select::Item
                    value="small"
                    label="Small"
                    class="rounded px-2 py-1 text-sm"
                >
                    "Small"
                </select::Item>
                <select::Item
                    value="medium"
                    label="Medium"
                    class="rounded px-2 py-1 text-sm"
                >
                    "Medium"
                </select::Item>
            </select::Content>
        </select::Root>
    });
    assert!(tree.node(root).is_some());
}
```

## Combobox

`combobox` combines a text field with a filtering list; the focus remains
in the input field.

| Part | Role | Purpose |
| --- | --- | --- |
| `Root` | – | Text (`value`), `open`, `on_select`, `loading`, `disabled` |
| `Input` | `combobox` | `aria-expanded`, `aria-controls`, `aria-activedescendant`, `aria-autocomplete="list"` |
| `Anchor` | – | Frame around `Input` and `Trigger`; anchors the list, `data-focused`, `data-disabled` |
| `Trigger` | `button` | Opens and closes the list; the focus goes into the text field |
| `Empty` | – | Content of the list as long as no option matches |
| `Content` | `listbox` | `aria-busy` on `loading`, `data-empty` without hits |
| `Item` | `option` | Filters itself, `aria-selected` on text equality with the label |

With `editor(true)` the `Input` is a real text field with cursor,
selection, clipboard and IME; a click opens the list. Without `editor`,
typing only appends characters and Backspace deletes the last one.

Filtering is by the text typed since opening (label contains the text,
case does not matter). If the list opens again after a selection, it
therefore shows all options again and highlights the chosen one.

Keyboard model: arrows move the active option, Home/End jump without
`editor` to the edges, Enter adopts the active option (text becomes the
label, `on_select` fires with the value), Escape closes the list.
Non-matching options are hidden and skipped by navigation.

The application controls asynchronous results from outside: it swaps the
`Item` children (e.g. behind a `Show`) and sets the `loading` prop while
waiting, which the list mirrors as `aria-busy`; without a matching entry
the list reports `data-empty`.

```rust
use rui::prelude::*;
use rui::primitives::combobox;

fn main() {
    let text = signal(String::new());
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <combobox::Root value={text}>
            <combobox::Input
                label="Fruit"
                placeholder="Search fruit"
                class="h-9 w-64 rounded-md border border-input bg-background px-3 text-sm text-foreground"
            />
            <combobox::Content class="flex w-64 flex-col gap-1 rounded-md border border-border bg-background p-2">
                <combobox::Item
                    value="apple"
                    label="Apple"
                    class="rounded px-2 py-1 text-sm"
                >
                    "Apple"
                </combobox::Item>
                <combobox::Item
                    value="pear"
                    label="Pear"
                    class="rounded px-2 py-1 text-sm"
                >
                    "Pear"
                </combobox::Item>
            </combobox::Content>
        </combobox::Root>
    });
    assert!(tree.node(root).is_some());
}
```

## Shortcuts and key labels

`Shortcut` is the single shortcut type for native menu accelerators, app-wide
`use_shortcut` registrations and visible labels. Parse the same accelerator
string as `MenuEntry::Item`, pass `menu_shortcut()` to the native menu, show
`label()` at the trailing edge of a menu item, and use `parts()` and
`spoken_label()` for `Kbd`/`KbdGroup` and accessible descriptions. The
registry's `DropdownMenuShortcut`, `ContextMenuShortcut` and
`CommandShortcut` accept an optional `shortcut` prop and keep their
children-based use, while `Kbd` shows `label()` and `KbdGroup` lays out
`parts()`. Avoid giving one action both a native menu accelerator and a
`use_shortcut` registration where the platform does not consume the menu
accelerator; either share one action or make it idempotent.

```rust
use rui::prelude::*;
use rui::primitives::menu;

fn main() {
    let shortcut = Shortcut::parse("CmdOrCtrl+Shift+P").expect("valid shortcut");
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <menu::Root>
            <menu::Trigger label="Profile">"Profile"</menu::Trigger>
            <menu::Content class="flex w-64 flex-col gap-1 rounded-md border border-border bg-background p-2">
                <menu::Item
                    value="profile"
                    label="Profile"
                    class="flex rounded px-2 py-1 text-sm"
                >
                    "Profile"
                    <span class="ml-auto text-xs text-muted-foreground">{shortcut.label()}</span>
                </menu::Item>
            </menu::Content>
        </menu::Root>
    });
    assert!(tree.node(root).is_some());
    assert!(!shortcut.parts().is_empty());
    assert!(!shortcut.spoken_label().is_empty());
    let entry = rui::MenuEntry::Item {
        id: String::from("profile"),
        label: String::from("Profile"),
        enabled: true,
        checked: false,
        shortcut: Some(shortcut.menu_shortcut()),
    };
    assert!(matches!(entry, rui::MenuEntry::Item { shortcut: Some(_), .. }));
}
```

## Tests

The examples above only mount; you check behavior (navigation, typeahead,
filter, focus return) with the headless app from [Testing](/guide/testing) or
GPU-free via the tree with stub services. In-depth, keyboard models,
state attributes and limits are in
[primitives-menus](/reference/primitives-menus).
