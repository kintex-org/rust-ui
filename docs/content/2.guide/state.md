---
title: "State and reactivity"
order: 3
---

# State and reactivity

The state of a rust-ui app lives in fine-grained signals. Signals, memos,
effects and tasks belong to an `Owner` and are disposed with it.

## Signals, memos and effects

- `signal(T) -> Signal<T>` is a `Copy` handle with `get`, `get_untracked`,
  `with`, `with_untracked`, `set`, `update` as well as `try_*` variants and
  `try_get`. `get`/`with` track dependencies, the `untracked` variants
  not. `set` and `update` notify the subscribers; values in
  `try_set`/`try_update` are only written with a living handle.
- `memo(|| ...) -> Memo<T>` caches a derived value (`T: PartialEq`);
  dependents only run again on an actually changed value. Memos are
  glitch-free.
- `effect(|| ...) -> Effect` runs once and again on changes of read
  signals. `on_cleanup(|| ...)` registers cleanup work for the current
  run; `Effect::dispose(self)` ends the effect. `batch(|| ...)` bundles
  updates; effects run synchronously **after the outermost** `batch`.
  `flush_effects()` executes pending effects immediately, `untrack(|| ...)`
  reads without dependency. `UiTree::handle_event` executes every event
  dispatch in a `batch`.
- `Owner::new()` manages lifetime and context (`child`, `current`,
  `try_current`, `with`, `dispose`); `provide_context` and
  `use_context::<T>()` pass values through components.

```rust
use std::cell::RefCell;
use std::rc::Rc;
use rui::reactive::{batch, effect, memo, signal, untrack};

fn main() {
    let count = signal(1_i32);
    let doubled = memo(move || count.get() * 2);
    assert_eq!(doubled.get(), 2);

    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&seen);
    let observer = effect(move || log.borrow_mut().push(doubled.get()));
    assert_eq!(*seen.borrow(), vec![2]);

    count.set(3);
    assert_eq!(*seen.borrow(), vec![2, 6]);

    batch(|| {
        count.set(4);
        count.set(5);
    });
    assert_eq!(*seen.borrow(), vec![2, 6, 10]);
    assert_eq!(untrack(|| count.get()), 5);

    observer.dispose();
    count.set(6);
    assert_eq!(*seen.borrow(), vec![2, 6, 10]);
}
```

In views, signals are passed to reactive bindings:
`div().child(signal_string)`, `text(signal_string)`, `class={signal}`,
`attr("data-state", closure)` or `label={prop}`. `IntoProp<T>` makes
values, `Signal<T>`, `Memo<T>`, `Prop<T>` and closures `Fn() -> T`
interchangeable; attributes additionally accept `AttrValue`
(`&'static str`, `String`, `bool`, `Option<String>`).

## Resources and the executor

`resource(|| async { ... }) -> Resource<T>` loads an asynchronous value on
the UI thread. The closure runs in an internal effect: signals that are
read when creating or polling are dependencies and start a new load on
change; the old task is cancelled and late results are discarded.
`ResourceState<T>` is `Pending`, `Ready(T)` or `Failed(String)`;
`state()`, `get()` and `is_loading()` read the state. `spawn_local(future)`
starts a local future. The executor needs no tokio: the platform
registers its waker (`register_platform_waker`), `App` calls
`run_ready_tasks` in its wakeup path; without a platform you can call
`register_platform_waker` and `run_ready_tasks` yourself.
`SignalSender<T>` (`signal.sender()`, `set`, `update`) brings values from
foreign threads into a signal; they are applied at the next
`run_ready_tasks`.

```rust
use rui::prelude::*;
use rui::reactive::{ResourceState, resource};

fn main() {
    let answer = resource(|| async { 21_u32 * 2 });
    assert_eq!(answer.state(), ResourceState::Ready(42));

    let name = resource(|| async { String::from("Ada") });
    let label = move || match name.state() {
        ResourceState::Pending => String::from("Loading ..."),
        ResourceState::Ready(value) => value,
        ResourceState::Failed(error) => format!("Error: {error}"),
    };
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <p class="text-sm text-muted-foreground">{label}</p>
    });
    assert!(tree.node(root).is_some());
}
```

## Store with `#[derive(Store)]`

`#[derive(Store)]` adds a store struct `<Name>Store` with the same
visibility and generics for a struct with named fields. Every field
becomes a `Signal<FieldType>`; the constructor `new(...)` takes the values
in field order, and for every field there is a same-named accessor method.
The signals are created with `store_field` including debug name, so that
the inspect state sees field names and debug values. `#[store(opaque)]`
uses `store_field_opaque` for types without `Debug`; `#[store(nested)]`
embeds another derived store and flattens its signals for
`Store::signals`.

```rust
use rui::Store;

struct Secret(u8);

#[derive(Store)]
struct Form {
    name: String,
    #[store(opaque)]
    token: Secret,
}

fn main() {
    let store = FormStore::new(String::from("Ada"), Secret(7));
    store.name().set(String::from("Grace"));
    assert_eq!(store.name().get(), "Grace");

    let signals = <FormStore as rui::reactive::Store>::signals(&store);
    assert_eq!(signals.len(), 2);
    assert_eq!(signals[0].name.as_deref(), Some("Form.name"));
    assert_eq!(signals[0].debug_value.as_deref(), Some("\"Grace\""));
    assert_eq!(signals[1].debug_value, None);
}
```

## Control flow in `view!`

`<For each=... key=...>` and `<Show when=... fallback=...>` control lists
and conditional areas:

- `<For>` takes `each` as `IntoProp<Vec<T>>` (value, signal, memo,
  closure), `key` as `Fn(&T) -> K` (`T: Clone + 'static`, `K: Eq + Hash +
  'static`; if `key` is missing, the value is cloned) and a child block or
  a closure `|item| view`. The child block sees `item` as `&T`. Rows are
  reconciled per key; a changed item with equal key does not rebuild its
  row as long as the row reads the data via signals.
- `<Show>` takes `when` as `IntoProp<bool>` and optional `fallback`; only
  the active branch is built. A `fallback` string literal is treated as
  text.

```rust
use rui::prelude::*;

fn main() {
    let items = signal(vec![String::from("Alpha"), String::from("Beta")]);
    let open = signal(true);
    let view = view! {
        <div class="flex flex-col gap-2 p-4">
            <Show when={open} fallback={text("Hidden")}>
                <For each={items} key={|item: &String| item.clone()}>
                    <p class="text-sm">{format!("{item}")}</p>
                </For>
            </Show>
        </div>
    };
    let mut tree = UiTree::new();
    let root = tree.mount_view(view);
    assert!(tree.node(root).is_some());
}
```

For huge lists with a visible window see
[Lists and scrolling](/guide/lists-scrolling).
