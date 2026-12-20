---
title: "Primitives: Patterns and Conventions"
order: 3
---

# Primitives: Patterns and Conventions

This document defines the pattern that all headless primitives in
`rui-primitives` follow. It describes the M3 primitives `pressable`,
`checkbox`, `switch`, `radio_group`, `slider`, `tabs`, the later
`collapsible`, `toggle`, `toggle_group`, `field`, and `input_group`, and the
shared navigation in `roving`. Radix UI and Base UI are the role models: primitives
provide behavior, state, and accessibility, but no pixel styling. The copied
components in the project (registry) depend on this crate and bring the
styling with them.

## Parts

Each primitive consists of named parts, for example `tabs::Root`,
`tabs::List`, `tabs::Tab`, `tabs::Panel`. A part is a hand-written
component made of three pieces:

1. a props struct (`TabProps`),
2. a builder (`TabProps::builder() ... .build()`) with setters that
   accept `IntoProp`/`IntoCallback` (value, `Signal`, `Memo`, `Prop`,
   closure),
3. the part function (`fn Tab(props: TabProps) -> impl View`).

This form is deliberately chosen so that the expansion of the `view!`
macro can call it directly (`TabProps::builder() ... .build()` plus
`component_call`). Since `rui-primitives` must not depend on `rui-macros`,
the parts are hand-written.

Each part function wraps its body in `component("Tabs.Tab", ...)`.
This way the body only runs at mount inside its own owner: `provide_context`
in the root and `use_context` in the children work reliably, and internal
state (signals) lives exactly as long as the part subtree.

```rust
use rui_core::view::{Children, component, SourceLocation};
use rui_primitives::tabs::{Root, RootProps, Tab, TabProps};

let view = Root(
    RootProps::builder()
        .default_value("one")
        .children(
            Children::new().child(Tab(
                TabProps::builder().value("one").label("One").build(),
            )),
        )
        .build(),
);
```

The builder throws with a clear message at `build()` when required props
(for example `value` on `Tab`) are missing.

## State: controlled or uncontrolled

Stateful parts accept three props:

| Prop | Meaning |
| --- | --- |
| `value` (or `checked`) | Controlled state as `IntoProp<T>`, typically a `Signal`. User interaction only calls `on_change`; the owner updates the signal. |
| `default_value` (or `default_checked`) | Initial value for uncontrolled usage. The primitive holds an internal signal and writes to it itself. |
| `on_change` | `Callback<T>`, called on every genuine value change by the user. |

The internal helper `shared::controllable` resolves the pair into
`Control { read, write }`: `read` always returns the current value
(external binding or internal signal), `write` notifies `on_change` and,
for uncontrolled usage, additionally writes to the internal signal. A call
with an unchanged value does not trigger `on_change`.

```rust
use rui_core::reactive::signal;
use rui_primitives::checkbox::{CheckState, Root, RootProps};

// Uncontrolled: the primitive manages the state itself.
let uncontrolled = Root(RootProps::builder().default_checked(CheckState::Checked).build());

// Controlled: the owner owns the signal.
let checked = signal(CheckState::Unchecked);
let controlled = Root(
    RootProps::builder()
        .checked(checked)
        .on_change(|next: CheckState| { /* set signal */ })
        .build(),
);
```

## State as attributes

State appears as a `data-*` attribute on the rendered element so that
components can style without knowing the primitives:

| Attribute | Values | Primitive |
| --- | --- | --- |
| `data-state` | `checked` / `unchecked` / `indeterminate` | Checkbox, Switch |
| `data-state` | `checked` / `unchecked` | Radio item |
| `data-state` | `active` / `inactive` | Tab, Panel |
| `data-state` | `open` / `closed` | Collapsible |
| `data-state` | `on` / `off` | Toggle, ToggleGroup item |
| `data-first`, `data-last` | `true` at the ends of the group | ToggleGroup item |
| `data-invalid` | `true` when invalid | Field, its control, text fields, InputGroup |
| `data-field`, `data-state` | `true` around a Field, with the state of its control | Field label |
| `data-in-label` | `true` inside a label | Field |
| `data-focused`, `data-multiline` | `true` for the field inside | InputGroup (root), `data-multiline` also on addons |
| `data-inline-start`, `data-inline-end`, `data-block-start`, `data-block-end` | `true` when an addon sits there | InputGroup (root) and its field |
| `data-pressed` | present while pressed | Pressable |
| `data-disabled` | present when disabled | all interactive parts |
| `data-orientation` | `horizontal` / `vertical` | RadioGroup, Slider, Tabs, ToggleGroup |

In addition, the parts set the real semantic attributes: `disabled`,
`aria-checked` (`true`/`false`/`mixed`), `aria-selected`, `aria-valuenow`,
`aria-valuemin`, `aria-valuemax`, `aria-orientation`, `aria-controls`,
`aria-labelledby`, `tabindex`. The frame pipeline reads exactly these
attributes for the accessibility tree (role, name, value, checked state,
disabled, focus).

All attributes are reactive: the parts pass closures to `attr` that read
signals. `bind_reactive` on the node re-evaluates the bindings on change
and marks the node dirty.

## as_child

Every part that renders an element accepts `as_child(true)`. It then
renders no own `div`, but mounts its child and applies role, attributes,
and handlers as an `ElementPatch` to the first real element of the child
(`BuildCx::mount_as_child`). The shared helper `shared::PartRoot` keeps
both paths (own element or patch) together via the same builder chain.

```rust
use rui_core::view::{Children, div};
use rui_primitives::pressable::{Pressable, PressableProps};

let view = Pressable(
    PressableProps::builder()
        .as_child(true)
        .on_press(|| { /* ... */ })
        .children(Children::new().child(div().test_id("own-button")))
        .build(),
);
```

`as_child` expects exactly one element child; fragments are skipped when
searching for the target element.

## Role and keyboard

Roles and keyboard models follow the WAI-ARIA Authoring Practices (APG):

| Primitive | Role | Keyboard |
| --- | --- | --- |
| Pressable | `button` | Enter on press, space on release |
| Checkbox | `checkbox` | Space toggles (down prevents scrolling, up toggles) |
| Switch | `switch` | Space toggles |
| RadioGroup | `radiogroup`, `radio` | all four arrow keys move focus and selection, Home/End jump to the first/last element, space selects |
| Slider | `slider` (per thumb) | arrows by `step`, PageUp/PageDown by `big_step`, Home/End to `min`/reached maximum; left/right swap in RTL |
| Tabs | `tablist`, `tab`, `tabpanel` | arrows per orientation, Home/End; automatic or manual (Enter/space) |
| Collapsible | `button` (trigger, with `aria-expanded`) | Enter and space open and close |
| Toggle | `button` with `aria-pressed` | Enter and space toggle |
| ToggleGroup | `group` with `radio` (single) or `button` items with `aria-pressed` (`multiple`) | arrows per orientation and Home/End only move the focus, Enter and space toggle |
| Field | `group` (field and set), `alert` (error) | none of its own |
| InputGroup | `group` (root and addons) | none of its own |
| Command | `combobox` (input), `listbox`, `group`, `option`, `status` | ArrowUp/Down, Home/End move the highlight, Enter selects, optional looping; focus stays in the input |

Pressable activates exactly once per press: Enter on key-down, space on
key-up. Auto-repeat is ignored; if the element loses focus between down
and up (e.g. through Tab), the space activation is discarded.
Accessibility click actions go through the same `Click` handler as mouse
clicks; the tree itself produces no click from Enter or space.

The slider captures the pointer when dragging the thumb: the drag ends
with up or cancel, a leave does not end it. A pointer cancel dispatches a
`Release` in the tree to the capture or press target so that Pressable and
slider drags clean up reliably without triggering a click. Steps snap to
the step grid without float drift (three times 0.1 remains 0.3), and
`min == max` is allowed: the value stays put, there is no division by
zero. With vertical orientation the Y axis runs inverted (top is `max`).
Reached maximum means: the largest grid value <= `max` (HTML range rule;
min 0, max 10, step 4 reaches 8, never a grid-free 10). The End key,
pointer mapping, `aria-valuemax`, and geometry refer to this value. A
press on the track jumps to the nearest thumb, focuses it, and continues
the same press as a drag; this also applies to presses on the range or
other track children — only a press on a thumb (or its descendants) does
not bubble into the track handler (the thumb stops the propagation
chain). The choice skips disabled thumbs; if all are disabled, nothing
happens. If both thumbs are at the same value, the pull direction decides
once, at the first value change of the drag, which thumb moves (toward
the maximum the end thumb, toward the minimum the start thumb; a disabled
thumb is skipped); after that the index is fixed and one thumb stops at
the other instead of pushing it along.

Disabled elements are not focusable, are skipped in the tab order, and
are omitted from navigation. Keyboard activation always goes through the
same code paths as mouse activation (`on_change`/`on_press`) so that
controlled and uncontrolled usage work the same.

Only the primary mouse button (and touch/pen) triggers `Press` in the
primitives; right and middle click neither set `data-pressed` nor start a
drag (`shared::is_primary_pointer`). Keyboard handlers only react when
`target == current_target` holds: if a part contains a focused child
(close button in a tab, input field), its space, Enter, or arrow does not
trigger the parent part. Click handlers skip activation when a descendant
has consumed the event (`prevent_default` is visible via the bubble
chain; `stop_propagation` ends it anyway).

Space toggles for checkbox, switch, radio, and tabs only on key-up and
only if the key-down happened on the same element. The shared helper
`shared::SpacePress` arms on down (repeat excluded), disarms on blur, and
activates only on an armed up; if focus moves on between down and up,
nothing toggles.

## Collapsible

`collapsible::Root` holds the open state, `Trigger` switches it, and `Content`
shows or hides the section. The trigger refers to the content through
`aria-controls`. Content takes its body in one of two ways:

- `children` mounts the body once. Closed content is hidden, takes no focus, and
  keeps its state, for example the text of an input.
- `content` takes a factory. The body exists only while the section is open,
  unless `force_mount(true)` keeps it mounted.

The height changes at once, because the engine cannot animate it.

## Field

`field::Root` connects one control with its texts. No ids are needed: the first
control inside registers itself, and the parts refer to each other.

- `Label` and `Title` name the control through `aria-labelledby`. A control with
  a non-empty `label` of its own keeps that name.
- `Description` and `Error` describe it through `aria-describedby`, in this
  order. `Error` has the role `alert`.
- A click on `Label` focuses the control and also toggles a checkbox, a switch,
  or a radio item. It uses the `for` attribute (contract 9 in
  `architecture.md`), so the label itself takes no focus.
- `disabled` and `invalid` of the field are merged with those of the control.
  A field validates nothing.

These controls connect: `text_input`, `text_area`, `select::Trigger`,
`combobox::Input`, `checkbox`, `switch`, `radio_group::Root`, and
`radio_group::Item` in a field of its own inside the group. The slider does not
connect.

A `Label` around a whole `Root` makes the field a card: the click area is the
label, and its `data-state` follows the control. `field::Set` with `Legend`
groups several fields, is named by the legend, and can disable all of them.

## InputGroup

`input_group::Root` frames one `text_input` or `text_area` and its `Addon`
parts. The text field registers itself, and the root publishes its focus,
invalid, and disabled state, so the frame can draw the focus ring. Root and
field also know on which sides addons sit, for their padding. A click on an
addon focuses the field through the `for` attribute; focusable content such as a
button keeps its own click.

## Command

`command::Root` hosts a searchable, keyboard-driven list of actions, modeled
on shadcn/ui's Command (cmdk). The parts are `Input` (role `combobox`), `List`
(role `listbox`), `Group` (role `group`, named by its heading through
`aria-labelledby`), `Item` (role `option`), `Empty`, `Loading` (both role
`status` with `aria-live="polite"`), and `Separator`.

- Filtering: each item has a `value` that is unique within its root, optional
  `keywords`, `disabled`, and an `on_select` callback. The default filter ranks
  exact, prefix, start of a word, contiguous, and scattered-letter matches,
  ignores case, and works on Unicode scalar values. `Root::filter` replaces it;
  an empty or whitespace-only search shows every item and never calls the
  filter, and `filtering(false)` keeps every item visible for asynchronously
  fetched results. `force_mount(true)` keeps an item or group visible. The
  filter must depend only on its arguments: scores are cached once per search
  and item revision, so filtering and navigation do not re-run the filter per
  item and signal reads inside a filter do not trigger a new scoring pass.
- Visibility: a group with no visible item hides together with its heading
  (`heading_class` styles the heading), and `Separator` hides while the search
  text is non-empty. `Empty` shows when
  no item is visible; `Loading` is mounted by the app while it waits.
- Highlight and order: a changed search highlights the best ranked match (ties:
  first in document order) and scrolls it into view. Arrow up/down, Home, and
  End walk the visible, enabled items in document order. The DOM order stays
  the document order of the composed children, because the parts mount as
  static children; filtering updates reactive visibility on the mounted items
  and never rebuilds unchanged item views. Navigation uses
  `NodeRef::document_order` from the last published frame as `roving` does, so
  `For` insertions and reorders work without remounting; new nodes wait for the
  next frame before a highlight fallback uses their position.
- Highlight behavior: when asynchronous items arrive, a highlight whose value
  still exists stays, otherwise it falls back to the first visible item in
  document order. Hovering highlights an item and a click selects it. The
  highlighted item scrolls into view.
- Keyboard and focus: the input has role `combobox` with `aria-expanded="true"`
  and points at the highlighted option through `aria-activedescendant`. Arrow
  up/down, Home, and End move the highlight in document order, Enter selects,
  and `loops(true)` wraps at the ends, skipping disabled and hidden items.
  Enter during an IME composition does not select. Items carry
  `tabindex="-1"` and never enter the tab order or steal focus from the input;
  the selected option exposes `aria-selected`.
- State: the search text (`value`/`default_value`/`on_value_change`) and the
  highlighted value
  (`highlighted_value`/`default_highlighted_value`/`on_highlighted_value_change`)
  are controlled or uncontrolled.
- Dialog: inside `dialog::Content` the dialog's initial focus lands in the
  command input, and Escape closes the dialog.

## Slider geometry

Slider parts set their functional geometry themselves so that components
can position them without knowing internals:

- `Track` sets `position: relative` and is thus the containing block for
  the percentage values of thumb and range.
- `Thumb` reactively sets `position: absolute` with `left`/`top` in
  percent of the track (mirrored in RTL, inverted vertically) plus a
  paint-time translate of -50 % on both axes that centers the thumb on
  its value. Size, color, and appearance remain with the caller.
- `Range` reactively spans between the thumbs (from `min` for a single
  value) and centers itself on the cross axis; thickness and color remain
  with the caller.

The geometry classes are reactive `Class` bindings: `bind_reactive`
re-evaluates them on every value change. Since the translate only
resolves against the own size at paint time, the layout bounds remain the
percentage position; the hit test accounts for the translate.

## roving: shared arrow navigation

`roving` encapsulates the roving tabindex mechanics for composite widgets:

- `RovingGroup::new(orientation, loops)` creates a group.
  `Orientation::Horizontal` maps left/right, `Vertical` maps up/down,
  `Both` maps all four arrows (radio groups per APG).
  `RovingGroup::with_direction(orientation, loops, direction)` additionally
  sets the writing direction: `Direction::Rtl` swaps left/right for
  horizontal navigation; `new` corresponds to `Ltr`. Since the tree has no
  global direction concept, RadioGroup and Tabs take the direction as a
  `direction` prop.
- Parts register themselves at mount with `register(RovingItem)` and
  unregister via `on_cleanup` with `unregister(token)`. Each `RovingItem`
  carries a unique token: when a new item replaces an old one (same
  value), the position is preserved, and the delayed cleanup of the old
  item does not delete the new registration. `RovingItem` also carries
  value, label (for typeahead), disabled binding, and a `NodeRef`.
- The navigation order follows the document order of the `NodeRef`s
  (`NodeRef::document_order`, read from the tree order published per
  frame), not the registration order. This way items that `For` moves
  with stable keys also navigate correctly without remounting them; the
  tab-stop fallback uses the same order. However, the document order is
  only a total order once all items have a published position: between
  mount and the next frame it is still missing for new items, and sorting
  a partial order can panic. As long as not all positions are known, the
  registration order decides.
- `navigate(current, key)` moves focus by one element (skips disabled,
  wraps on `loops`), `navigate_edge` jumps to Home/End,
  `typeahead(current, key, now)` jumps to the next element whose label
  starts with the typed query. Characters within 500 ms accumulate into a
  multi-character prefix, after which a new search begins; repeating the
  same character cycles onward. A single character (fresh or repeated)
  cycles onward; an accumulated prefix holds focus as long as the current
  item still matches it and only jumps to the first match when it no
  longer matches. `None` thereby means both "focus stays" and "no match".
  The comparison uses Unicode lowercasing ("Å" finds "å"). `now` comes
  from `EventCtx::now()`.
- The group only moves focus and returns the target value; what a movement
  means (select, activate, only highlight) is decided by the consuming
  primitive. Menus and select will use the same group later.

Tabs and radio groups set the `tabindex` reactively: the selected element
gets `0`, all others `-1`; without a selection or when the selected
element was removed, the first activatable element gets `0` so that the
group keeps a tab stop.

## Tabs panels

Static panel content (`PanelProps::children(Children)`, the form that
`view!` element bodies expand into) mounts once and stays mounted; during
inactivity `display: none` hides it (`data-state="inactive"`, invisible
to the accessibility tree). Factory content (`PanelProps::content(|| ...)`)
on the other hand unmounts on inactivity and remounts on activation with
fresh views; `force_mount(true)` also keeps factory panels mounted. Tab
and panel are linked via `aria-controls` (on the tab) and `aria-labelledby`
(on the panel); the element IDs consist of a prefix per tabs root and the
percent-encoded tab value (`id_slice` encodes every non-alphanumeric byte
as `%XX`, so that "a b", "a-b", "π", and "ñ" get different IDs).

## Overlay primitives: Portal, Popper, Dismissable, FocusScope

The overlay layer above the window is rendered by the tree as its own root
fragment. A `Portal` physically mounts its content into this layer but
maintains logical parenthood via a placeholder: context, event bubbling,
focus navigation, and tab order remain at the original location, while
`hit_test` and painting respect the stacking order of the layers. The
topmost layer reacts first; `Dismissable` rules (Escape, click outside,
focus outside) always check only the topmost layer. Nested layers thereby
close from top to bottom.

`Popper` positions content at a node, rectangle, or point via
`PositionOptions` (side, alignment, offset, flip, shift, padding, size
limit, arrow). The computation is the pure function
`rui_core::overlay::compute_position`; the positioner reactively updates
`data-side`, `data-align`, and the position class when anchor, viewport,
or content size change, and already moves the bounds to the computed
place in the first frame. `PopperProps::arrow` renders the `Arrow` part
with `data-popper-arrow`; `Arrow` can also be used individually inside a
`Portal`.

`FocusScope` optionally traps focus (`trapped`), sets the initial focus to
the first focusable child (`auto_focus`), and restores the previous focus
on removal (`restore`). The scope is created before mounting the children
so that the remembered focus and the order of nested scopes are correct;
`auto_focus` does not override a focus already set in the content. The
restoration runs via `set_focus` with `Focus`/`Blur` events and the
previous `focus-visible` marking; if the target is disabled, invisible,
or removed, focus remains empty. A valid focusable focus outside the
closed subtree is not stolen, neither with focus-then-close order nor
with delayed removal after an exit animation; nested scopes closing
together still restore the outermost stored target. Modal layers set
these defaults automatically, lock pointer and scrolling of the
background (including space with pointer, overscroll chaining, and the
keyboard's standard scroll range), and hide it from the accessibility
tree. Non-modal overlays do not lock scrolling of an underlying list. If
a modal layer contains no focusable element, its content node itself
receives programmatic focus (`tabindex="-1"`). When a modal layer closes,
focus and scroll lock are returned.

The focus data of main and overlay root are merged via
`AccessUpdate::focus_cleared` and `AccessUpdate::clear_focus()` (set beats
cleared), so that a focus change between tree and layer also arrives in
the frame of disappearing. After the last overlay closes, the overlay
root is rendered once more so that removed nodes arrive in the same frame
in `FrameOutput::a11y.removed` and in the layout removals, and
`needs_frame()` then rests.

The size limit of a positioned layer is the minimum of the user class
(`max-w-*`/`max-h-*`, including `%` and `rem` values) and the available
space. Anchors are computed as the axis-aligned rectangle of the corners
drawn via the affine chain (`window_to_local_affine_framing`); the overlay
thereby also follows scaled, moved, or animated ancestors and comes to
rest after the animation.

`outside_ignore(NodeRef)` on `Portal`, `Dismissable`, and `Popper` (can be
set multiple times) exempts a subtree from "outside", e.g. the trigger
that toggles the popover; a press or focus inside it counts neither as an
outside click nor as focus leaving, so that toggling closes exactly once.
`Portal::priority(OverlayPriority::Notification)` creates a permanently
topmost layer: drawn and clickable above all normal layers, visible to
screen readers despite an open modal, but not part of the dismiss stack.
A press on a notification does not close a dialog beneath it.

`Presence` keeps a closing layer mounted during the exit animation. From
the start of the fade-out, the layer no longer counts as topmost layer,
modal, focus trap, or scroll lock, is skipped in hit test and
accessibility tree, focus returns immediately, and on completion the
portal's overlay layers are also removed; the exit animation runs in the
overlay `RootState`, and removal is processed by the root that holds the
exit as soon as the other root is also at rest.

The table tests of the pure position computation live in
`crates/rui-core/tests/overlay_position.rs`; the GPU-free behavior tests
with three nested layers, focus traps, modal locks, notification,
`outside_ignore`, and presence in `crates/rui-primitives/tests/overlay.rs`;
real pipeline tests with Taffy, Parley, and rendering in
`crates/rui/tests/overlay.rs`.

## view! syntax

All parts can be written directly in `view!`; the macro expands element
bodies to `.children(Children...)` and events like `on:change` to the
matching props. Props accept values, signals, and closures:

```rust
use rui::primitives::tabs;
use rui::view;

let view = view! {
    <tabs::Root default_value="one">
        <tabs::List label="Views">
            <tabs::Tab value="one" label="One" class="data-[state=active]:font-bold">
                "One"
            </tabs::Tab>
            <tabs::Tab value="two" label="Two">"Two"</tabs::Tab>
        </tabs::List>
        <tabs::Panel value="one">"Content one"</tabs::Panel>
        <tabs::Panel value="two">"Content two"</tabs::Panel>
    </tabs::Root>
};
```

The evidence lives in `crates/rui/tests/primitives_view.rs` (all six
primitives with module paths, value/signal/closure props, `on:change`,
`as_child`, and `data-[state=checked]:` classes).

## Tests## Tests

Each primitive has harness tests under `crates/rui-primitives/tests/`
that drive the real headless pipeline (`rui_test::HeadlessApp` with
Taffy, Parley, and Wgpu; `rui-test` is a dev-dependency of `rui-primitives`;
the production dependencies remain unchanged). Per primitive, the tests
cover: mouse, keyboard, role, name, state (attributes and accessibility
tree), controlled and uncontrolled usage. Touch and drag run via raw
`InputEvent`s to `HeadlessApp::tree_mut()` because the command protocol
has no variant for that.

```bash
cargo test -p rui-primitives
```

The tests skip themselves without a GPU adapter like the hello tests;
`CI` or `RUI_REQUIRE_GPU` force them. The review evidence in
`tests/review.rs` additionally runs without window and GPU via
`tests/support/tree.rs`: a `TreeHarness` drives the real `UiTree` with
stub layout and stub text system (the same pattern as
`rui-core/tests/core_tree.rs`) and checks mouse, keyboard, roles,
accessibility nodes, controlled and uncontrolled usage, and drag
behavior. The `view!` integration is tested by
`crates/rui/tests/primitives_view.rs` and the geometry with real layout
by the slider tests in `tests/slider.rs`.

## Limits and open points

- Typeahead evaluates single character events; multi-character text
  (e.g. from IME composition) is ignored. The window and cycling control
  live in `roving` and are thus available to menus, select, and combobox.
- With two thumbs at the same value, the pull direction decides which
  thumb moves (pointer path). The keyboard always moves the focused thumb
  and clamps it at the sibling thumb; on the blocked edge an arrow press
  does nothing there.
- `Direction` is a prop because the tree has no global writing-direction
  concept.
