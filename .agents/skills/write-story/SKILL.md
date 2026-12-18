---
name: write-story
description: Write stories with #[story] for rust-ui components and views and render them in tests. Use when a component should document example states or a story is added.
---

# Writing a Story

`#[story]` marks an argument-less function that returns a view as a
named example state. The macro keeps the function normally callable and
additionally places a `#[used]` descriptor in a linker section. `cargo rui
screenshot` finds these descriptors and renders the stories headless
(`--list`, `--story <name>`, `--all`, `--size WxH`, `--scale`, `--dark`,
`--out`). Stories remain directly callable functions for tests and own
gallery views.

## Steps

1. **Create the function.** The function must be argument-less and not generic
   and must be neither `async` nor `unsafe` nor `const`. The return type is
   `impl View`.
2. **Assign a name.** The default is the function name. With
   `#[story(name = "Error case")]` or `#[story("Error case")]` you set a
   display name.
3. **Show state.** A story builds the component with concrete props and
   covers the important axes (default, variants, sizes, error states).
   Use the same theme tokens as the component; no test IDs needed
   unless the test accesses them.
4. **Multiple stories.** At least one `#[story]` per component, usually
   `default` plus a story for variants or special cases.
5. **Render and verify.** In a test use `HeadlessApp::new(..., default())`
   (see [Writing a headless test](../write-headless-test/SKILL.md))
   or display all stories in a gallery view. A pure mount test with
   `UiTree::new()` checks the structure without a GPU.

## Example

```rust
use rui::prelude::*;

const PILL_CLASS: Class =
    tw!("inline-flex items-center rounded-full px-2 py-0.5 text-xs font-medium");

/// A small status pill whose colour comes from the caller.
#[component]
pub fn StatusPill(label: String, class: Prop<Class>) -> impl View {
    let merged = {
        let user = class;
        move || PILL_CLASS.merge(user.get())
    };
    view! { <span class={merged}>{label}</span> }
}

/// The default story.
#[story]
pub fn default() -> impl View {
    view! { <StatusPill label="Ready" /> }
}

/// A story for the error state.
#[story("Error case")]
pub fn error_state() -> impl View {
    view! {
        <StatusPill
            label="Error"
            class="bg-destructive text-destructive-foreground"
        />
    }
}

fn main() {
    let mut tree = UiTree::new();
    let root = tree.mount_view(default());
    assert!(tree.node(root).is_some());
}
```

With a headless test a story can also be rendered and queried:

```rust,no_run
use rui::prelude::*;
use rui::test::{HeadlessApp, Query};

#[story]
pub fn empty_state() -> impl View {
    view! {
        <div class="flex flex-col gap-2 p-4" test_id="empty">
            <span class="text-sm text-muted-foreground">"No entries"</span>
        </div>
    }
}

fn main() -> Result<(), rui::test::TestError> {
    let mut app = HeadlessApp::new(Size::new(240.0, 120.0), 1.0, empty_state())?;
    let element = app.query_one(&Query::by_test_id("empty"))?;
    assert_eq!(element.test_id.as_deref(), Some("empty"));
    Ok(())
}
```

## Verifying

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
```

In the repository: `cargo clippy --workspace --all-targets -- -D warnings` and
`cargo test --workspace`. Forgetting the `#[story]` argument rules or violating
the conditions of the macro makes the compiler report `RUI3006`.
