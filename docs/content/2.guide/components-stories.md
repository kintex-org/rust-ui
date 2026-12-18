---
title: "Components and stories"
order: 5
---

# Components and stories

## `#[component]`

`#[component]` turns a function with simple parameters into a
component. The macro keeps the function, but creates a
`<Name>Props` struct with a builder and calls the function with the
built props. The body of the function only runs when mounting, in its own
child `Owner`; signals, effects and `on_cleanup` tasks created there
live as long as the component. A `provide_context` in a component can be
read by `use_context` in its children.

Props types and builder:

| Parameter | Call in the builder / in `view!` | Default |
| --- | --- | --- |
| `name: T` | static value `T` (for `String` also `&'static str`) | Required |
| `name: Prop<T>` | `IntoProp<T>`: value, `Signal`, `Memo`, `Prop`, `Fn() -> T` | Required |
| `name: impl IntoProp<T>` | like `Prop<T>` | Required |
| `class: Class` | static `Class` | `Class::EMPTY` |
| `class: Prop<Class>` | reactive; `class:*` on the tag accepts signals | `Class::EMPTY` |
| `on_x: Callback` / `Callback<A>` | `Callback`, `Fn()`, `Fn(A)` (for `()` also `Fn()`) | empty callback |
| `children: Children` | `Children` or element content of the tag | empty |
| `name: Option<T>` | `T`, `Option<T>`, optional callbacks | `None` |

`#[prop(optional)]` and `#[prop(default)]` use `Default` for the
type, `#[prop(default = expression)]` sets an explicit default. A
missing required prop aborts at `build()` with a clear message; a
signal passed to a static prop is a compile error with a hint towards
`Prop<T>`. Unknown props in a `view!` tag are compile errors, because
the builder only has the declared setters.

`view!` calls a component via its path (`<Button>`,
`<dialog::Root>`): it creates `<Path>Props::builder()`, the attributes in
the order of the tag and finally `.build()`. Attributes become
snake_case methods (`test_id` → `test_id`, `disabled` without value →
`disabled(true)`); `on:<event>` calls `on_<event>` for the supported
event names (`on:click` → `on_click`, `on:press` → `on_press`,
`on:change` → `on_change`, `on:resize` → `on_resize`, among others).
`class:utility={condition}` calls `class_if`. Children can be passed as
element content or as a `children={...}` attribute, not
both.

```rust
use rui::prelude::*;

const CARD_CLASS: Class = tw!("flex flex-col gap-2 rounded-lg border border-border bg-background p-4 text-foreground");

#[component]
pub fn CounterCard(label: String, class: Class, children: Children) -> impl View {
    view! {
        <div class={CARD_CLASS.merge(class)}>
            <h3 class="text-base font-semibold">{label}</h3>
            {children}
        </div>
    }
}

fn main() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <CounterCard label="Status" class="w-64">
            <p class="text-sm text-muted-foreground">"All set."</p>
        </CounterCard>
    });
    assert!(tree.node(root).is_some());
}
```

Reactive props and callbacks:

```rust
use rui::prelude::*;

const BUTTON_CLASS: Class = tw!("rounded-md bg-primary px-3 py-1 text-primary-foreground hover:bg-primary/90");

#[component]
pub fn CounterButton(
    count: Prop<i32>,
    class: Prop<Class>,
    on_click: Callback,
) -> impl View {
    let merged = {
        let user = class;
        move || BUTTON_CLASS.merge(user.get())
    };
    let text = move || format!("Count: {}", count.get());
    let click = move |_cx: &mut EventCtx<'_>| on_click.invoke();
    view! {
        <button class={merged} on:click={click}>{text}</button>
    }
}

fn main() {
    let count = signal(0_i32);
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <CounterButton
            count={count}
            class="w-40"
            on:click={move || count.update(|value| *value += 1)}
        />
    });
    assert!(tree.node(root).is_some());
}
```

A component can also be called directly without `view!`:

```rust
use rui::prelude::*;

#[component]
pub fn Greeting(name: String) -> impl View {
    view! { <p class="text-sm">{format!("Hello, {name}!")}</p> }
}

fn main() {
    let _view = Greeting(GreetingProps::builder().name("Ada").build());
}
```

## Stories

`#[story]` marks a function as a story for the headless preview.
The function must be argument-less, non-generic and neither `async` nor
`unsafe` nor `const`; the return type must be a view. The name defaults
to the function name and can be set with `#[story(name = "Outline")]` or
`#[story("Outline")]`. The macro keeps the function callable
and additionally places a `#[used]` descriptor in a linker section
(Linux `rui_stories`, macOS `__DATA,__rui_stories`, Windows
`.rdata$rui_stories$m`) with name, stable ID from file, line and column
as well as a constructor function that yields `AnyView`.

`cargo rui screenshot` renders these stories headless as PNG: `--list` lists
all stories, `--story <name>` selects one, `--all` renders all; without `--out`
the CLI writes to `<target_directory>/rui-screenshots`. Stories remain
directly callable functions that you can also use in tests or in your own
gallery view.

```rust
use rui::prelude::*;

const CHIP_CLASS: Class = tw!("inline-flex items-center rounded-md px-2 py-0.5 text-xs font-medium");

#[component]
pub fn Chip(label: String, class: Prop<Class>) -> impl View {
    let merged = {
        let user = class;
        move || CHIP_CLASS.merge(user.get())
    };
    view! { <span class={merged}>{label}</span> }
}

#[story]
pub fn default() -> impl View {
    view! {
        <div class="flex gap-2 p-4">
            <Chip label="Default" />
            <Chip label="Highlighted" class="bg-primary text-primary-foreground" />
        </div>
    }
}

#[story(name = "Dark")]
pub fn dark() -> impl View {
    view! {
        <div class="rounded-md bg-zinc-900 p-4">
            <Chip label="Dark" class="bg-zinc-50 text-zinc-900" />
        </div>
    }
}

fn main() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(default());
    assert!(tree.node(root).is_some());
}
```

The story functions remain normal functions; `default()` can be rendered
in a test with `HeadlessApp::new(..., default())` (see
[Testing](/guide/testing)). Further hints on writing stories are in
[Writing a story](https://github.com/kintex-org/rust-ui/blob/main/.agents/skills/write-story/SKILL.md).

## Copying reference components

The registry components `button`, `card`, `input`, `switch` and `tabs`
are copyable source code in the shadcn style: each file is self-contained,
carries a header comment, English rustdoc, at least one `#[story]` and
uses theme tokens and, if needed, the primitives from `rui-primitives`.
`cargo rui add <name>` copies the file to `src/ui/`, adds tokens and
Cargo dependencies; `diff` and `update` manage later changes. More on
this in [registry/README.md](https://github.com/kintex-org/rust-ui/blob/main/registry/README.md) and in
[Building a component](https://github.com/kintex-org/rust-ui/blob/main/.agents/skills/build-component/SKILL.md).
