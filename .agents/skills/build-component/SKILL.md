---
name: build-component
description: Build a rust-ui component with typed props, style variants and a story. Use when a new component is created under src/ui/ or in an app.
---

# Building a Component

A component is a function with `#[component]`. It is used in `view!` like a
tag, gets a generated props builder and encapsulates its own state. For bundled
components see [registry/README.md](../../../registry/README.md); here an own
one is created.

## Steps

1. **Create the file and module.** Create the component as its own file, in
   a project set up with `cargo rui init`, under `src/ui/<name>.rs`.
   Register it in `src/ui/mod.rs` (`pub mod badge;`), which `init` creates;
   `cargo rui add` adds the `pub mod` lines for copied components
   itself. Alternatively, `cargo rui add <name>` copies a
   reference component into `src/ui/`.
2. **Design the public API.** Parameters of `#[component]` become props:
   plain values are static (for `String` also `&'static str`),
   `Prop<T>`/`impl IntoProp<T>` are reactive, `class: Prop<Class>` accepts
   caller-side classes, `Callback`/`Callback<A>` are optional
   event handlers, `Children` is the element content. With `#[prop(default)]`
   or `#[prop(default = expression)]` props become optional.
3. **Declare the style.** Static classes as `const NAME: Class = tw!(...);`.
   Axes such as variant or size are described by `variants!`; this generates enums with
   `Default` (first option) and a style struct with `new(...)`, `Default`,
   `class(self)` and `merge(self, class)`. Use semantic theme tokens
   instead of fixed colors and `focus-visible:`/`disabled:`/`motion-reduce:` as in
   the reference components.
4. **Merge caller classes.** `class` is reactive: `let user = class; move ||
   BASE.merge(user.get())` gives the caller precedence.
5. **Rustdoc and story.** Every public item needs English rustdoc with
   `# Example`; the component gets at least one `#[story]` (see
   [Writing a story](../write-story/SKILL.md)).
6. **Test and verify.** With `UiTree::new()` + `mount_view` you can check
   mounting without a GPU; behavior and appearance are tested with `HeadlessApp`
   (see [Writing a headless test](../write-headless-test/SKILL.md)).

## Example

```rust
use rui::prelude::*;

variants! {
    BadgeStyle {
        base: "inline-flex items-center rounded-md px-2 py-0.5 text-xs font-medium",
        tone: {
            neutral: "bg-muted text-muted-foreground",
            accent: "bg-primary text-primary-foreground",
        },
    }
}

/// A compact status badge with a tone axis.
///
/// # Example
///
///     let props = BadgeProps::builder().label("New").build();
///     let _view = Badge(props);
#[component]
pub fn Badge(
    label: String,
    #[prop(default)] tone: Tone,
    class: Prop<Class>,
    on_click: Callback,
) -> impl View {
    let merged = {
        let user = class;
        move || BadgeStyle::new(tone).merge(user.get())
    };
    let click = move |_cx: &mut EventCtx<'_>| on_click.invoke();
    view! {
        <button class={merged} on:click={click}>{label}</button>
    }
}

/// The default badge story.
#[story]
pub fn default() -> impl View {
    view! { <Badge label="New" /> }
}

fn main() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(default());
    assert!(tree.node(root).is_some());
}
```

In the example `Badge` lives in the same file, so `BadgeProps`,
`Tone` and `BadgeStyle` are in `view!` scope. In an app you import them from the
component module (`use badge::{Badge, BadgeProps};`).

## Verifying

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
```

In the rust-ui repository these commands run across the entire workspace:
`cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`
and `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`. Unknown
classes or missing theme tokens are reported by the compiler with `RUI1001`–`RUI1005`;
`cargo rui explain RUI1001` explains the code.
