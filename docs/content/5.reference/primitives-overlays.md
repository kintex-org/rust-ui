---
title: "Overlay Primitives: Dialog, AlertDialog, Popover, Tooltip, Toast"
order: 4
---

# Overlay Primitives: Dialog, AlertDialog, Popover, Tooltip, Toast

This document describes the five overlay primitives in `rui-primitives`:
`dialog`, `alert_dialog`, `popover`, `tooltip`, and `toast`. They build on
the overlay layer from `/reference/architecture` (portal, popper, dismissable,
focus scope, `OverlayPriority`, scroll lock, presence, focus restoration)
and follow the parts pattern from `/reference/primitives`: primitives provide
behavior, state, and accessibility, but no pixel styling.

## Common Pattern

- **Parts with builder:** Each primitive consists of named parts
  (`Root`, `Trigger`, `Content`, …), each as a props struct, builder, and
  part function. The builder throws with a clear message at `build()` when
  required props are missing.
- **State:** `open` as a controlled prop (typically a `Signal`),
  `default_open` for uncontrolled usage, `on_open_change` as a callback.
  The state is mirrored in `data-state="open|closed"`.
- **`as_child`:** Parts with their own element (Trigger, Close, Title, …)
  instead adopt the child element with `as_child`.
- **Content factory:** `Content` takes its children via a factory
  (`content(|| …)`) so that every opening cycle builds fresh views;
  static children cannot be mounted twice.
- **Presence:** Closing layers remain mounted during the exit animation
  and, from the start of the fade-out, no longer count for dismissing,
  focus trap, scroll lock, or the accessibility tree; focus returns
  immediately.

## Dialog

`dialog` is modal: role `dialog`, `aria-modal="true"`, focus trap in the
content, and scroll lock behind the dialog. `Title` and `Description`
assign `id` attributes that `Content` links via `aria-labelledby` and
`aria-describedby`; the pipeline resolves the references for the
accessibility tree.

- **Opening:** `Trigger` toggles via click, Enter, or space and carries
  `aria-haspopup="dialog"`, `aria-expanded`, and `aria-controls`.
- **Closing:** Escape, a press on the `Overlay` layer (outside the
  content), or `Close`. A press inside the content does not close.
- **Focus:** On opening, focus moves into the content (otherwise onto the
  content node itself), Tab stays trapped, and on closing focus returns to
  the trigger.
- **Nesting:** Multiple open dialogs stack via the core's dismiss stack;
  Escape and outside clicks always only affect the topmost layer, so
  nested dialogs close from top to bottom.

## AlertDialog

`alert_dialog` shares the machinery and the props with `dialog` (the props
are re-exported; only the function names differ), but sets role
`alertdialog` and behaves more strictly:

- A press next to the content does **not** close; the user must choose an
  action.
- Initial focus lies on `Cancel` instead of the first focusable element.
- `Cancel` closes without side effects, `Action` runs `on_action` and
  then closes. Escape still closes and returns focus to the trigger.

## Popover

`popover` is not modal (role `dialog` without `aria-modal`) and positions
its content at the trigger via `Popper`:

- **Positioning:** `side`, `align`, `offset`, `flip`, `shift`, and `arrow`
  on `Content`; `data-side` and `data-align` mirror the resolved placement
  for styling.
- **Closing:** Escape, a press next to it, or focus leaving the content.
  The trigger is exempted from "outside" via `outside_ignore`, so that
  toggling closes exactly once.
- **Focus:** On opening, focus moves into the content; on closing, back to
  the trigger — but only when the focus did not move on. An outside press or
  focus leaving the content keeps the focus on the element the user reached
  (a clicked field, a Tab target); Escape, the close button, and a toggle by
  the trigger return it to the trigger. Since the popover is not modal, Tab
  leaves it again; the focus-outside dismiss then closes it.

## Tooltip

`tooltip` (role `tooltip`) opens on hover with delay and immediately on
keyboard focus:

- **Provider:** `Provider` shares `delay` (default `DEFAULT_DELAY` =
  700 ms) and `skip_delay` (default `DEFAULT_SKIP_DELAY` = 300 ms) for a
  group. After a tooltip closes, another tooltip of the same provider
  opens within the skip window without delay; after that the normal delay
  applies again.
- **Keyboard:** Focus on the trigger opens immediately, Escape closes.
  The trigger refers to the content via `aria-describedby`.
- **Pointer:** Hover opens after the delay, leaving closes immediately.
  Pressing the trigger closes an open tooltip and cancels a pending open;
  the tooltip stays closed until the pointer leaves and returns.
- The content never takes focus and positions itself at the trigger via
  `Popper`.

## Toast

`toast` renders queue-based notifications:

- **Parts:** `Provider` (queue and defaults: `max_visible` =
  `DEFAULT_MAX_VISIBLE` = 3, `duration` = `DEFAULT_DURATION` = 5 s) and
  `Viewport` (the notification layer). `Queue` holds `ToastData` entries
  (`info`, `success`, `warning`, `error`, `loading`; optional
  `description`, `duration`, own `id`, `action`, `cancel`); the viewport shows the oldest `max_visible` entries and moves waiting ones
  up as soon as one leaves.
- **Roles:** `ToastKind::Error` yields role `alert`, every other kind role
  `status`; a warning is advisory and does not interrupt. The role and
  `data-kind` follow the kind when a toast is replaced. The live priority remains unset in the core accessibility
  tree; the platform adapter applies the role defaults (status polite,
  alert assertive).
- **Timing:** Each entry fades out after its duration on the tree clock.
  Hover over the toast or focus on one of its buttons pauses the timer and
  remembers the remaining time; it resumes once neither applies. A loading
  toast has no timer.
- **Actions:** `ToastData::action` and `ToastData::cancel` take a label,
  which is also the accessible name, and a callback with a
  `ToastActionEvent`. The toast closes afterwards unless the callback calls
  `prevent_dismiss` or replaced the toast. Tab order: cancel, action, close.
- **Replacing:** `Queue::push` with a queued `id`, or `Queue::update`,
  changes the mounted element in place. Position, focus, and hover pause
  stay; the timer starts again with the new duration. If the update removes
  the focused button, focus moves to the close button.
- **Equality:** `ToastData` compares its content. Callbacks are equal only
  when they are the same allocation, so a clone equals its original.
- **Closing:** The close button per toast removes the entry from the
  queue. Since the viewport renders the button itself, it gets its hit
  area via the viewport's `close_class` hook.
- **Layer:** The viewport runs as an `OverlayPriority::Notification`
  layer: drawn and clickable above normal layers, visible to screen
  readers despite an open modal, but not part of the dismiss stack. A
  press on a notification does not close a dialog beneath it.

## Timers on the Tree Clock

Tooltip and toast schedule their delays on the core's tree clock, not via
wall-clock timers:

- `TreeHandle::schedule_at(deadline, callback)` returns a `TimerId`,
  `TreeHandle::cancel_timer` cancels, `TreeHandle::now()` reads the last
  frame or event time.
- `EventCtx::schedule_at`/`cancel_timer` schedule from within event
  handlers; the actions are applied after dispatch.
- Due timers run at frame start (`run_due_timers`), and
  `FrameOutput::next_wakeup` reports the next deadline so that a resting
  app wakes exactly when a timer is due.

Tests and applications thus control time explicitly via frame timestamps
instead of waiting.

## Tests

The GPU-free behavior tests live in `crates/rui-primitives/tests/overlays.rs`
and drive the real `UiTree` via `tests/support/tree.rs` (stub layout, stub
text system, virtual clock with explicit time points): roles and linked
labels, focus trap and focus restoration, closing behavior (Escape,
outside click, focus outside), popover placement with `data-side`,
tooltip delay and skip window, toast timer with pause, close button, and
queue. The overlay layer itself is tested in
`crates/rui-primitives/tests/overlay.rs` (three nested layers, focus
traps, modal locks, notification, presence) and with a real pipeline in
`crates/rui/tests/overlay.rs`.

## Limits and Open Points

- The popover's focus-outside dismiss closes as soon as focus lands on an
  element outside; a click on a non-focusable element outside closes via
  the outside-pointer dismiss.
