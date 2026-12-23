---
title: "Menu Primitives: Menu, ContextMenu, Select, Combobox"
order: 5
---

# Menu Primitives: Menu, ContextMenu, Select, Combobox

This document describes the menu-like primitives from `rui-primitives`:
`menu` (the basis for dropdown menus), `context_menu`, `select`, and
`combobox`. It follows the patterns from `/reference/primitives` (parts,
builders, controlled/uncontrolled state, `as_child`) and the contracts from
`/reference/architecture` (overlay layer, presence, focus restoration). The
WAI-ARIA Authoring Practices are the role model; the primitives provide
behavior, state, and accessibility, but no pixel styling.

## Shared Foundation

All four primitives build on the same building blocks:

- **Overlay:** The expanding parts (`Content`, `SubContent`) render via
  `popper::Popper` on the overlay layer. Outside click, focus outside, and
  Escape close the topmost layer; `outside_ignore` exempts the trigger
  from the outside check. When closed, the subtree remains mounted and is
  taken out of layout, hit test, and accessibility tree via
  `display: none` (helper class `hidden_class`) — the item registration is
  thereby preserved.
- **Navigation:** The entries register themselves in a `roving::RovingGroup`.
  Menu and ContextMenu thereby move the real keyboard focus (roving
  tabindex per the WAI-ARIA menu pattern); Select and Combobox leave focus
  on the trigger or input field respectively and point to the active entry
  via `aria-activedescendant`. The shared index arithmetic (`step_enabled`,
  `edge_enabled`, `prefix_enabled` in `shared.rs`) skips disabled entries
  and wraps around.
- **Typeahead:** `shared::Typeahead` collects characters via a timer on the
  tree clock (`EventCtx::schedule_at`): after 500 ms without a key the
  buffer is empty again; repeating the same character switches between the
  matches.
- **State:** `open`/`default_open`/`on_open_change` as well as
  `value`/`default_value`/`on_value_change` follow the
  controlled/uncontrolled pattern from `shared::controllable`.

## Menu (Dropdown Menu Basis)

`menu` is the basis for dropdown menus; `context_menu` reuses the same
entries.

| Part | Role | Purpose |
| --- | --- | --- |
| `Root` | – | State (`open`), provides the `MenuContext` of the layer |
| `Trigger` | – | Opens on click, `aria-haspopup="menu"`, `aria-expanded` |
| `Content` | `menu` | The expanding layer, positioned at the trigger |
| `Item` | `menuitem` | Activation via Enter, space, or click; `close_on_select` |
| `CheckboxItem` | `menuitemcheckbox` | Toggle entry with `aria-checked` |
| `RadioGroup` / `RadioItem` | `group` / `menuitemradio` | Exclusive selection with `aria-checked` |
| `Group` / `Label` / `Separator` | `group` / – / `separator` | Structuring |
| `Sub` / `SubTrigger` / `SubContent` | – / `menuitem` / `menu` | Submenus as own overlay layers |

Keyboard model: arrow up/down moves highlight and focus (with wrap-around),
Home/End jump to the edges, typeahead jumps via the label start, Enter and
space activate the highlighted entry and close the menu, Escape closes the
open layer and returns focus to the trigger. Arrow right opens a submenu,
arrow left closes it. Disabled entries are skipped by every navigation.

Pointer model: highlight and focus follow the pointer, so the keyboard
continues at the hovered entry. Opened via pointer, the menu does not
highlight any entry yet; opened via keyboard, the first one (arrow up: the
last one). If the pointer leaves the entries or rests on a disabled one,
the highlight is dropped and focus lies on `Content`. Only genuine pointer
movements (`Event::Move`) count, so that a list moved under the resting
pointer does not move the highlight; this also applies to `Select` and
`Combobox`. Hover opens submenus after 100 ms and closes them 300 ms after
leaving. On the way diagonally to the open submenu, the crossed sibling
entries remain without effect; any other switch to a sibling closes the
submenu immediately.

State attributes: `data-state` (open/closed), `data-highlighted`,
`data-disabled`, `aria-checked` on checkbox and radio entries.

## ContextMenu

`context_menu` opens the same menu at the pointer position instead of at
the trigger. The entries (`Item`, `CheckboxItem`, `RadioGroup`, `Sub`, …)
are the parts from `menu` and are re-exported here; `Root` additionally
provides the `MenuContext` that these parts read.

| Part | Purpose |
| --- | --- |
| `Root` | State like `menu::Root` |
| `Trigger` | The area that opens the menu; `long_press_delay` adjustable |
| `Content` | Positioned at an invisible fixed-point anchor at the pointer position |

Opening: right-click at the pointer position, long press (default 500 ms,
abort on release, leaving, or more than 10 px pointer travel) as well as
Shift+F10 or the menu key, anchored at the lower edge of the trigger.
Keyboard, state attributes, and focus restoration correspond to `menu`.

## Select

`select` is a value selection with an anchored listbox; keyboard focus
remains on the trigger.

| Part | Role | Purpose |
| --- | --- | --- |
| `Root` | – | `value`/`default_value`/`on_value_change`, `placeholder` |
| `Trigger` | `combobox` | Opens on click, Enter, or space; `aria-activedescendant` |
| `Value` | – | Shows the label of the selected value or the placeholder |
| `Content` | `listbox` | The list; `position` controls the alignment |
| `Item` | `option` | `aria-selected`, `data-highlighted` |

Keyboard model: if the list is open, arrows, Home/End, and typeahead only
move the highlight; Enter or space accept it. If the list is closed,
arrows and typeahead change the value directly. A held arrow key only runs
through the open list. Escape closes and leaves focus on the trigger. A
disabled entry is never committed: Enter and space ignore a highlight whose
entry became disabled while the list was open, and opening does not
highlight a disabled selection — the highlight falls back to the first
enabled entry, as with an empty selection.

Alignment: `ContentProps::position` defaults to
`ListPosition::ItemAligned` — the list shifts so that the selected entry
covers the trigger (via `item_height`). Without a selected entry or with
`item_height = 0` it falls back to `ListPosition::Popper` (normal
anchoring next to the trigger); the `data-position` attribute reports the
mode actually used.

## Animation on Opening and Closing

The lists remain mounted even when closed. The panel of Menu, SubContent,
ContextMenu, and Combobox carries `data-state` and `data-side`; when
closing it remains visible until its `animate-out` animation ends and is
not operable during that time. Select closes immediately.

## Combobox

`combobox` combines a text field with a filtering list; focus remains in
the input field and, as with every text field, is `focus-visible` there
even after a click.

| Part | Role | Purpose |
| --- | --- | --- |
| `Root` | – | Text (`value`), `open`, `on_select`, `loading`, `disabled` |
| `Input` | `combobox` | `aria-expanded`, `aria-controls`, `aria-activedescendant`, `aria-autocomplete="list"` |
| `Anchor` | – | Frame around `Input` and `Trigger`; anchors the list, `data-focused`, `data-disabled` |
| `Trigger` | `button` | Opens and closes the list; focus goes into the text field |
| `Empty` | – | Content of the list as long as no option matches |
| `Content` | `listbox` | `aria-busy` on `loading`, `data-empty` without matches |
| `Item` | `option` | Filters itself, `aria-selected` on text equality with the label |

With `editor(true)` the `Input` is a real text field with cursor,
selection, clipboard, and IME; a click opens the list. Without `editor`,
typing only appends characters and Backspace deletes the last one.

Filtering is based on the text typed since opening (label contains the
text, case-insensitive). If the list reopens after a selection, it
therefore shows all options again and highlights the selected one.

Keyboard model: arrows move the active option, Home/End jump to the edges
without `editor`, Enter accepts the active option (text becomes the label,
`on_select` fires with the value), Escape closes the list. Tab moves the
focus on, and Escape with a closed list bubbles so a surrounding dialog can
close; named keys other than Space never insert text, and text with control
characters is rejected. Non-matching options are hidden via
`display: none` and skipped by navigation — the registration maps the
filter via the entry's `disabled` prop.

The application controls asynchronous results from the outside: it swaps
the `Item` children (e.g. behind a `Show`) and sets the `loading` prop
while waiting, which the list mirrors as `aria-busy`; without a matching
entry the list reports `data-empty`. When the swap removes the highlighted
option, the highlight moves to the first matching option, so
`aria-activedescendant` always names a mounted option, and Enter ignores a
value that no registered option names.

## Tests

The behavior tests live in `crates/rui-primitives/tests/menus.rs` and run
without window and GPU via the `TreeHarness` from `tests/support/tree.rs`
(stub layout, stub text system, virtual clock). They cover: roles and
state attributes, arrow navigation skipping disabled entries, Home/End,
typeahead with explicit time (`harness.advance`), Enter/space/Escape with
focus restoration, submenus (arrow right/left, Escape only for the
innermost layer), right-click, long press with timer and abort, Shift+F10
and menu key, select value change open and closed, combobox filter,
Backspace, selection via Enter, and asynchronous results with `aria-busy`
and `data-empty`. The combobox with a real text field is checked by
`crates/rui-primitives/tests/combobox.rs` via the headless app.

```bash
cargo test -p rui-primitives --test menus
```

## Limits and Open Points

- `aria-selected` of the combobox options compares the text exactly with
  the label (including case).
- Boolean-shaped `data-*` attributes are absent on `false` instead of
  `"false"` (convention from `rui-core`; `aria-*` attributes like
  `aria-busy` are explicitly written as `"true"`/`"false"` instead).
- Typeahead evaluates single character events; multi-character text from
  IME composition is ignored.
