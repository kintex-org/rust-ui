---
title: "Screens and navigation"
order: 8
---

# Screens and navigation

Apps mostly consist of several screens (lists, forms, details).
The switch between them is controlled via a signal; the views from
`rui::view` and the primitives from `rui::primitives` take over the
mounting and unmounting of the subtrees.

## Conditional areas with `Show`

`Show` mounts exactly one of two branches depending on an
`IntoProp<bool>`. In `view!` there is the control element
`<Show when={...} fallback={...}>` for this, outside the macro the
builder `Show::new(when, children, fallback)`. Only the chosen branch is
built; both branch closures are `FnMut` and are evaluated untracked.
If the value switches back before the next frame (true → false → true),
the existing subtree remains.

```rust
use rui::events::InputEvent;
use rui::prelude::*;
use rui::view::Show;

fn main() {
    let open = signal(true);
    let mut tree = UiTree::new();
    let _root = tree.mount_view(div().child(Show::new(
        open,
        || text("Visible"),
        || text("Hidden"),
    )));
    let texts = |tree: &UiTree| -> Vec<String> {
        tree.nodes()
            .filter_map(|node| match node.kind() {
                rui::core::tree::NodeKind::Text { content } => Some(content.get()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(texts(&tree), vec!["Visible"]);

    open.set(false);
    // Child updates are applied at the end of the next event delivery.
    tree.handle_event(InputEvent::ModifiersChanged(Modifiers::NONE));
    assert_eq!(texts(&tree), vec!["Hidden"]);
}
```

## Several screens with `Switch`

`Switch` is the counterpart to `Show` for more than two cases: it takes a
`Prop<K>` (typically an enum, `K: PartialEq + Clone + 'static`), a set of
cases (key → closure) and optionally a fallback. It mounts exactly one
branch as a fragment with its own owner; a switch disposes the old subtree
including owner and mounts the new one in the next child update — the same
mechanism as with `Show`. An unchanged key does not rebuild, and A → B → A
within one frame keeps the existing subtree.

`Switch` is a builder API; the `view!` macro has no `<Switch>` element.

```rust
use rui::events::InputEvent;
use rui::prelude::*;

#[derive(Clone, Copy, PartialEq)]
enum Screen {
    List,
    Form,
}

fn main() {
    let screen = signal(Screen::List);
    let mut tree = UiTree::new();
    let _root = tree.mount_view(
        Switch::new(screen)
            .case(Screen::List, || div().test_id("list").child(text("List")))
            .case(Screen::Form, || div().test_id("form").child(text("Form")))
            .fallback(|| text("?")),
    );
    let has = |tree: &UiTree, id: &str| tree.nodes().any(|node| node.test_id() == Some(id));
    assert!(has(&tree, "list"));
    assert!(!has(&tree, "form"));

    screen.set(Screen::Form);
    tree.handle_event(InputEvent::ModifiersChanged(Modifiers::NONE));
    assert!(!has(&tree, "list"));
    assert!(has(&tree, "form"));

    screen.set(Screen::List);
    tree.handle_event(InputEvent::ModifiersChanged(Modifiers::NONE));
    assert!(has(&tree, "list"));
    assert!(!has(&tree, "form"));
}
```

Without `fallback`, a non-matching key mounts nothing.

## Preserving states with `keep_alive`

By default `Switch` disposes the old branch including owner on a switch.
With `.keep_alive()` inactive branches remain mounted instead, but are
resolved to `display: none`: they take no space, are not painted, receive
no clicks, are skipped during tab traversal and are missing in the
accessibility tree. Their reactive states remain — signals, text inputs,
scroll offsets and running effects — and a return shows the existing
subtree without rebuilding. Branches are built lazily at the first
activation.

On a branch switch the focus moves into the new branch if it lay in the
old branch or on no element: the first focusable element in document
order, preferably an element with `autofocus` attribute. With
`keep_alive`, on return the element is restored that held the focus when
the branch was hidden; `.focus_on_change(false)` switches the focus
change off. The container of the activated branch additionally receives a
polite `aria-live` attribute (if it has none), so that screen readers
announce the screen change — they get the focus announcement and the
content of the live region.

```rust
use rui::events::InputEvent;
use rui::prelude::*;

#[derive(Clone, Copy, PartialEq)]
enum Screen {
    List,
    Form,
}

fn main() {
    let screen = signal(Screen::List);
    let mut tree = UiTree::new();
    let _root = tree.mount_view(
        Switch::new(screen)
            .case(Screen::List, || div().test_id("list").child(text("List")))
            .case(Screen::Form, || div().test_id("form").child(text("Form")))
            .keep_alive(),
    );
    let has = |tree: &UiTree, id: &str| tree.nodes().any(|node| node.test_id() == Some(id));
    assert!(has(&tree, "list"));
    assert!(!has(&tree, "form"));

    screen.set(Screen::Form);
    tree.handle_event(InputEvent::ModifiersChanged(Modifiers::NONE));
    // Both branches remain mounted; the inactive one is only hidden.
    assert!(has(&tree, "list"));
    assert!(has(&tree, "form"));

    screen.set(Screen::List);
    tree.handle_event(InputEvent::ModifiersChanged(Modifiers::NONE));
    assert!(has(&tree, "list"));
    assert!(has(&tree, "form"));
}
```

## Fading in and out with `Presence`

`Presence` keeps a subtree mounted as long as `when` is true, and after
the switch to false until the exit animation ends. This is suited for
areas that should fade out with `transition-*` classes: the exit marks
the subtree as `presence_exiting` (no hit test, no focus, not in the
accessibility tree) and removes it as soon as no finite animation is
running anymore. A re-entry during the exit cancels the removal.

```rust
use rui::events::InputEvent;
use rui::prelude::*;
use rui::view::Presence;

fn main() {
    let open = signal(true);
    let mut tree = UiTree::new();
    let _root = tree.mount_view(Presence::new(open, || div().test_id("panel")));
    let has_panel = |tree: &UiTree| tree.nodes().any(|node| node.test_id() == Some("panel"));
    assert!(has_panel(&tree));

    open.set(false);
    tree.handle_event(InputEvent::ModifiersChanged(Modifiers::NONE));
    // The exit begins: the subtree remains mounted until the end of the
    // animation and is only removed then.
    assert!(has_panel(&tree));
}
```

Details on transitions and keyframes are in
[Animation](/guide/animation).

## Tabs

For navigable areas on the same level the tabs primitive is the finished
solution: `tabs::Root` holds the state (controlled via `value` or
uncontrolled via `default_value`), `tabs::List` is the tab bar,
`tabs::Tab` a single tab and `tabs::Panel` the belonging content.
Arrow keys move the focus (with wrap-around), Home/End jump to the edges;
with `ActivationMode::Automatic` the focus change also activates, with
`ActivationMode::Manual` only Enter or space.

```rust
use rui::prelude::*;
use rui::primitives::tabs::{List, ListProps, Panel, PanelProps, Root, RootProps, Tab, TabProps};
use rui::view::Children;

fn main() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(Root(
        RootProps::builder()
            .default_value("one")
            .children(
                Children::new()
                    .child(List(
                        ListProps::builder()
                            .children(
                                Children::new()
                                    .child(Tab(TabProps::builder().value("one").label("One").build()))
                                    .child(Tab(TabProps::builder().value("two").label("Two").build())),
                            )
                            .build(),
                    ))
                    .child(Panel(
                        PanelProps::builder()
                            .value("one")
                            .children(Children::new().child(text("Content one")))
                            .build(),
                    ))
                    .child(Panel(
                        PanelProps::builder()
                            .value("two")
                            .children(Children::new().child(text("Content two")))
                            .build(),
                    )),
            )
            .build(),
    ));
    assert!(tree.node(root).is_some());
}
```

Static panel content remains mounted (hidden when inactive); factory
content is unmounted on inactivity. Tabs and panels are linked via
`aria-controls`/`aria-labelledby`.


## Navigation stack with back action

For forward/back navigation a signal holds a stack of screens
(`Vec<Screen>`); a `memo` derives the current screen for `Switch`.
A back action pops the stack — here bound to the Escape key via a
`KeyDown` handler on the root element. Keyboard events go to the focused
element; the handler on the root element receives them via the bubble
phase as soon as the focus is within the app.

```rust
use rui::events::{InputEvent, KeyEvent, KeyState};
use rui::prelude::*;

#[derive(Clone, Copy, PartialEq)]
enum Screen {
    List,
    Form,
}

fn main() {
    let stack = signal(vec![Screen::List]);
    let screen = memo(move || stack.get().last().copied().unwrap_or(Screen::List));
    let mut tree = UiTree::new();
    let root = tree.mount_view(
        div()
            .attr("tabindex", "0")
            .on(Event::KeyDown, move |cx| {
                let InputEvent::Key(key) = cx.input() else {
                    return;
                };
                if key.state == KeyState::Pressed && key.key == Key::Named(NamedKey::Escape) {
                    stack.update(|stack| {
                        if stack.len() > 1 {
                            stack.pop();
                        }
                    });
                }
            })
            .child(
                Switch::new(screen)
                    .case(Screen::List, || div().test_id("list").child(text("List")))
                    .case(Screen::Form, || div().test_id("form").child(text("Form")))
                    .keep_alive(),
            ),
    );
    let has = |tree: &UiTree, id: &str| tree.nodes().any(|node| node.test_id() == Some(id));

    // Forward: a screen comes onto the stack.
    stack.update(|stack| stack.push(Screen::Form));
    tree.handle_event(InputEvent::ModifiersChanged(Modifiers::NONE));
    assert!(has(&tree, "form"));

    // Back: Escape pops the stack; the focus is in the root element.
    tree.focus_mut().focus(root, false);
    tree.handle_event(InputEvent::Key(KeyEvent::new(
        Key::Named(NamedKey::Escape),
        KeyState::Pressed,
    )));
    tree.handle_event(InputEvent::ModifiersChanged(Modifiers::NONE));
    assert!(has(&tree, "list"));
}
```

## What when?

| Need | Tool |
| --- | --- |
| One area on/off (two states) | `Show` / `<Show>` |
| One screen out of many (enum-driven) | `Switch` |
| Screen switch with preserved state (inputs, scroll) | `Switch` with `.keep_alive()` |
| Forward/back navigation | `Vec<Screen>` signal + `memo` + `Switch` |
| Fade area with exit animation in/out | `Presence` |
| Same-rank, directly selectable screens | `tabs::Root` with `Tab`/`Panel` |

`For` for list-like repetitions and `Portal` for overlays (dialogs,
menus) are in [State and reactivity](/guide/state) or
[Overlays](/guide/overlays).
