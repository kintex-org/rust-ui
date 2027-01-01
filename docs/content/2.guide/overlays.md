---
title: "Overlays"
order: 9
---

# Overlays

The overlay primitives from `rui::primitives` — `dialog`, `alert_dialog`,
`popover`, `tooltip` and `toast` — provide behavior, focus guidance and
accessibility without pixel styling; the appearance comes via `class`.
They build on the overlay layer of the core (portal layers, positioning
at the anchor, dismiss stack, focus scopes, scroll lock).

Common pattern of all parts:

- **State:** `open` as a controlled prop (typically a `Signal`),
  `default_open` for uncontrolled use, `on_open_change` as a callback.
  The state mirrors itself in `data-state="open|closed"` and can thus be
  styled via `data-[state=open]:…` variants.
- **Parts:** Every primitive consists of named parts (`Root`, `Trigger`,
  `Content`, …), each with props struct, builder and part function. In
  `view!` you use them as tags with module path, e.g. `<dialog::Root>`;
  the props type is derived from the tag name (`dialog::RootProps`).
- **`as_child`:** parts with their own element (trigger, close, title, …)
  take over the child element instead with `as_child`.
- **Content factory:** `Content` of dialog, alert dialog, popover and
  tooltip takes its content via a factory (`content={|| …}`), so that
  every opening cycle builds fresh views; static children cannot be
  mounted twice.

## Dialog

`dialog` is modal: role `dialog`, `aria-modal="true"`, focus trap in the
content and scroll lock behind the dialog. `Title` and `Description`
assign `id` attributes that `Content` links via `aria-labelledby` and
`aria-describedby`; the pipeline resolves the references for the
accessibility tree.

- **Opening:** `Trigger` toggles per click, Enter or space and carries
  `aria-haspopup="dialog"`, `aria-expanded` and `aria-controls`.
- **Closing:** Escape, a press on the `Overlay` layer outside the content
  or `Close`. A press inside the content does not close.
- **Focus:** when opening, the focus moves into the content (otherwise
  onto the content node itself), Tab remains trapped, and when closing
  the focus returns to the trigger. Several open dialogs stack via the
  dismiss stack; Escape and outside clicks always only affect the topmost
  layer.

```rust
use rui::prelude::*;
use rui::primitives::dialog;

fn main() {
    let open = signal(false);
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <dialog::Root open={open}>
            <dialog::Trigger
                label="Delete project"
                class="rounded-md bg-primary px-3 py-1 text-sm text-primary-foreground"
            >
                "Delete project"
            </dialog::Trigger>
            <dialog::Overlay class="bg-zinc-900/50" />
            <dialog::Content
                class="flex w-72 flex-col gap-3 rounded-lg border border-border bg-background p-4 text-foreground"
                content={|| view! {
                    <>
                        <dialog::Title label="Really delete?">
                            "Really delete?"
                        </dialog::Title>
                        <dialog::Description label="This step cannot be undone.">
                            "This step cannot be undone."
                        </dialog::Description>
                        <dialog::Close
                            label="Cancel"
                            class="rounded-md border border-border px-3 py-1 text-sm"
                        >
                            "Cancel"
                        </dialog::Close>
                    </>
                }}
            />
        </dialog::Root>
    });
    assert!(tree.node(root).is_some());
}
```

## AlertDialog

`alert_dialog` shares the machinery and the props with `dialog` (the props
are re-exported, only the function names differ), but sets role
`alertdialog` and behaves more strictly:

- A press next to the content does **not** close; the user must choose an
  action.
- The initial focus is on `Cancel` instead of on the first focusable
  element.
- `Cancel` closes without side effect, `Action` executes `on_action` and
  closes afterwards. Escape still closes and returns the focus to the
  trigger.

```rust
use rui::prelude::*;
use rui::primitives::alert_dialog;

fn main() {
    let open = signal(false);
    let confirmed = signal(false);
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <alert_dialog::Root open={open}>
            <alert_dialog::Trigger label="Delete file">
                "Delete file"
            </alert_dialog::Trigger>
            <alert_dialog::Content
                class="flex w-72 flex-col gap-3 rounded-lg border border-border bg-background p-4 text-foreground"
                content={move || view! {
                    <>
                        <alert_dialog::Title label="Delete file?">
                            "Delete file?"
                        </alert_dialog::Title>
                        <alert_dialog::Cancel label="Cancel">
                            "Cancel"
                        </alert_dialog::Cancel>
                        <alert_dialog::Action
                            label="Delete"
                            on_action={move || confirmed.set(true)}
                            class="rounded-md bg-primary px-3 py-1 text-sm text-primary-foreground"
                        >
                            "Delete"
                        </alert_dialog::Action>
                    </>
                }}
            />
        </alert_dialog::Root>
    });
    assert!(tree.node(root).is_some());
}
```

## Popover

`popover` is not modal (role `dialog` without `aria-modal`) and positions
its content at the trigger:

- **Positioning:** `side`, `align`, `offset`, `flip`, `shift` and `arrow`
  on `Content`; `data-side` and `data-align` mirror the resolved
  placement for styling. `Side` and `Align` come from
  `rui::primitives::popover`.
- **Closing:** Escape, a press next to it or focus that leaves the
  content. The trigger is exempt from the outside check, so that toggling
  closes exactly once.
- **Focus:** when opening, the focus moves into the content, when closing
  back to the trigger. Since the popover is not modal, Tab leaves it
  again; the focus-outside dismiss then closes it.

```rust
use rui::prelude::*;
use rui::primitives::popover;

fn main() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <popover::Root>
            <popover::Trigger label="Details">"Details"</popover::Trigger>
            <popover::Content
                side={popover::Side::Bottom}
                align={popover::Align::Center}
                offset={8.0}
                class="flex w-64 flex-col gap-2 rounded-md border border-border bg-background p-4 text-sm text-foreground"
                content={|| view! {
                    <>
                        <span>"Additional information about the entry"</span>
                        <popover::Close label="Close">"Close"</popover::Close>
                    </>
                }}
            />
        </popover::Root>
    });
    assert!(tree.node(root).is_some());
}
```

## Tooltip

`tooltip` (role `tooltip`) opens on hover with delay and on keyboard
focus immediately:

- **Provider:** `Provider` shares `delay` (default `DEFAULT_DELAY` =
  700 ms) and `skip_delay` (default `DEFAULT_SKIP_DELAY` = 300 ms) for a
  group. After closing one tooltip, another tooltip of the same provider
  opens within the skip window without delay.
- **Keyboard:** focus on the trigger opens immediately, Escape closes.
  Pointer focus does not open, also when it is restored after an overlay
  closes or the window regains focus.
  The trigger refers via `aria-describedby` to the content.
- **Pointer:** hover opens after the delay, leaving closes immediately,
  also when scrolling or a layout change moves the trigger away.
  The content never takes the focus and positions itself at the trigger.

```rust
use rui::prelude::*;
use rui::primitives::tooltip;

fn main() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <tooltip::Provider delay={std::time::Duration::from_millis(400)}>
            <tooltip::Root>
                <tooltip::Trigger label="Help">"Help"</tooltip::Trigger>
                <tooltip::Content
                    content={|| view! {
                        <span class="rounded-md bg-zinc-900 px-2 py-1 text-xs text-zinc-50">
                            "Opens the help"
                        </span>
                    }}
                />
            </tooltip::Root>
        </tooltip::Provider>
    });
    assert!(tree.node(root).is_some());
}
```

## Toast

`toast` renders queue-based notifications:

- **Parts:** `Provider` (queue and defaults: `max_visible` =
  `DEFAULT_MAX_VISIBLE` = 3, `duration` = `DEFAULT_DURATION` = 5 s) and
  `Viewport` (the notification layer). `Queue` holds `ToastData` entries
  (`info`, `success`, `warning`, `error`, `loading`; optional
  `description`, `duration`, own `id`, buttons); the viewport shows the oldest `max_visible`
  entries and moves waiting ones up as soon as one leaves.
- **Roles:** `ToastKind::Error` yields role `alert`, every other kind role
  `status`. A warning is advisory and waits its turn in the screen reader;
  use an error for a message that has to interrupt.
- **Timing:** every entry fades out after its duration on the tree clock.
  Hover over the toast or focus on one of its buttons pauses the timer;
  leaving or blur resumes. A loading toast stays until it is replaced or
  dismissed, even with a `duration`.
- **Actions:** `ToastData::action` and `ToastData::cancel` add one button
  each. Activating one runs its callback and closes the toast, unless the
  callback calls `ToastActionEvent::prevent_dismiss` or replaced the toast.
- **Replacing:** `Queue::push` with a queued `id` updates that toast in
  place: it keeps its position and focus, and the timer starts again with
  the new duration. `Queue::update` does the same but returns `false` when
  the user already dismissed the toast.
- **Closing:** the close button per toast removes the entry from the
  queue. Since the viewport renders the button itself, it gets its hit
  area via the `close_class` hook of the viewport; the styling of the
  toast elements runs via `item_class`, `action_class`, and
  `cancel_class`. `content_class` wraps title and description in one
  element for a toast laid out as a row.
- **Layer:** the viewport runs as a notification layer: drawn above
  normal layers and clickable, visible for screen readers despite an open
  modal, but not part of the dismiss stack. A press on a notification
  does not close a dialog below it.

```rust
use rui::prelude::*;
use rui::primitives::toast;

fn main() {
    let queue = toast::Queue::new();
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <toast::Provider queue={queue.clone()} max_visible={3}>
            <toast::Viewport class="flex flex-col gap-2 p-4" />
        </toast::Provider>
    });
    assert!(tree.node(root).is_some());

    queue.push(toast::ToastData::info("Saved"));
    queue.push(
        toast::ToastData::error("Error while saving")
            .description("Please try again."),
    );
    assert_eq!(queue.len(), 2);

    let upload = toast::ToastData::loading("Uploading").cancel("Stop", |_| {});
    let id = upload.id;
    queue.push(upload);
    queue.update(id, toast::ToastData::success("Uploaded").action("Open", |_| {}));
    assert_eq!(queue.len(), 3);
}
```

## Animation and reduced motion

Closing layers remain mounted during the exit animation and no longer
count for closing, focus trap, scroll lock or the accessibility tree from
the start of the fading out; the focus returns immediately. The content
declares the exit style itself, typically via `data-[state=closed]:opacity-0`
together with `transition-opacity` and `duration-*` — the same pattern as
with `Presence` in [Animation](/guide/animation). If reduced motion is active
(`motion-reduce:` or `UiTree::set_reduced_motion`), transitions jump
directly to the target value.

## Timers on the tree clock

Tooltip and toast schedule their delays on the tree clock of the core
(`TreeHandle::schedule_at`, `EventCtx::schedule_at`), not via wall clock
timers. Due timers run at frame start, and `FrameOutput::next_wakeup`
reports the next deadline. Tests and applications thus control time
explicitly via frame timestamps instead of waiting (see
[Testing](/guide/testing)).

In-depth, roles, focus details and the limits of the primitives are in
[primitives-overlays](/reference/primitives-overlays); menu-like
overlays are described in [Menus](/guide/menus).
