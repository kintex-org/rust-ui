---
title: "Testing"
order: 13
---

# Testing

`rui::test` contains `HeadlessApp`: a windowless app with fixed logical
size, scale factor, virtual clock and the real pipeline (Taffy layout,
Parley text with the bundled fonts, wgpu capture). A headless test needs
no window, but a wgpu adapter.

## Creating a HeadlessApp

`HeadlessApp::new(size, scale, root) -> Result<HeadlessApp, TestError>`
renders the first frame and yields `TestError::Render` on a missing
adapter. In tests you skip the check without adapter, provided neither
`CI` nor `RUI_REQUIRE_GPU` is set:

```rust,no_run
use rui::prelude::*;
use rui::test::{HeadlessApp, Query};

fn app() -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(320.0, 200.0), 1.0, view! {
        <div class="p-4" test_id="root"><span>"Hello"</span></div>
    }) {
        Ok(app) => Some(app),
        Err(error)
            if std::env::var_os("CI").is_some()
                || std::env::var_os("RUI_REQUIRE_GPU").is_some() =>
        {
            panic!("Headless test needs a wgpu adapter: {error}");
        }
        Err(_) => None,
    }
}

fn main() {
    if let Some(mut app) = app() {
        assert_eq!(app.query(&Query::by_test_id("root")).unwrap().len(), 1);
    }
}
```

With `CI=1` or `RUI_REQUIRE_GPU=1` a missing adapter fails instead of
silently skipping. Typical accesses to the app:

- `size()`, `scale()`, `now()`, `frames()`, `next_wakeup()`, `ime_area()`,
  `needs_frame()`, `animations_idle()`, `tree()`, `tree_mut()`,
  `renderer()`, `scene()`,
- `wait_for_animations(timeout) -> Result<u32, TestError>`,
- `execute(Command) -> Result<CommandResult, TestError>`.

## Queries

`Query` filters visible elements via `role`, `name`, `text` and `test_id`;
the constructors `Query::by_role`, `by_name`, `by_text`, `by_test_id` each
set one filter, you combine them with `.role(...)`, `.name(...)`,
`.text(...)`, `.test_id(...)`.

- `app.query(&query)` yields `Vec<Element>` in document order,
- `app.query_one(&query)` yields exactly one element or
  `TestError::NotFound`/`TestError::Ambiguous`,
- `Element` has `id`, `role`, `name`, `text`, `value`, `text_selection`,
  `test_id`, `bounds`, `focused`, `disabled` as well as `node_id()` and
  `center()`.

Interactions take a `Query` or a `Point` (converted into `Target`):
`click`, `hover`, `type_text`, `key`, `key_with(key, modifiers)`,
`scroll(target, dx, dy)`, `drag(from, to)`, `drag_steps(from, to, steps)`,
`pointer_event(...)`. `input(InputEvent)` dispatches a raw input event
(including IME preedit/commit) and yields whether the tree handled it.
`Command` mirrors all actions serializably (`serde`) as tags (`click`,
`type_text`, `screenshot`, `wait_for`, `advance_time`, ...); `execute`
yields the fitting `CommandResult`.

```rust,no_run
use rui::prelude::*;
use rui::test::{HeadlessApp, Query, TestError};

fn main() -> Result<(), TestError> {
    let count = signal(0_i32);
    let label = memo(move || format!("Count: {}", count.get()));
    let mut app = HeadlessApp::new(Size::new(320.0, 200.0), 1.0, view! {
        <div class="flex flex-col items-center gap-2 p-4">
            <span class="text-lg" test_id="counter">{label}</span>
            <button
                test_id="increment"
                role="button"
                label="Increment"
                class="rounded-md bg-primary px-3 py-1 text-primary-foreground"
                on:click={move |_cx: &mut EventCtx<'_>| count.update(|value| *value += 1)}
            >
                "Increment"
            </button>
        </div>
    })?;

    app.click(Query::by_test_id("increment"))?;
    assert_eq!(app.query(&Query::by_text("Count: 1"))?.len(), 1);

    let button = app.query_one(&Query::by_role(AccessRole::Button).name("Increment"))?;
    assert!(button.bounds.size.width > 0.0);
    Ok(())
}
```

## Virtual clock

The app has a fixed virtual clock. `advance_time(duration)` only renders
frames when work is pending and yields the number of rendered frames;
`wait_for(&query, timeout)` pumps frames and time until the query hits
exactly one element or `TestError::Timeout` occurs. `wait_for_animations`
steps the clock until no animation is running anymore. `set_dark_mode(dark)`
switches the tree and renders the new frame. An idle tree renders no
frames:

```rust,no_run
use std::time::Duration;
use rui::prelude::*;
use rui::test::{HeadlessApp, Query, TestError};

fn main() -> Result<(), TestError> {
    let flag = signal(false);
    let mut app = HeadlessApp::new(Size::new(200.0, 100.0), 1.0, view! {
        <div
            class="h-10 w-10 bg-primary transition-opacity duration-200"
            class:opacity-0={flag}
            test_id="box"
        />
    })?;
    assert!(!app.needs_frame());
    let idle_frames = app.advance_time(Duration::from_secs(1))?;
    assert_eq!(idle_frames, 0);

    flag.set(true);
    app.advance_time(Duration::from_millis(100))?;
    app.wait_for_animations(Duration::from_millis(500))?;
    assert!(app.animations_idle());

    let _element = app.wait_for(&Query::by_test_id("box"), Duration::from_millis(100))?;
    Ok(())
}
```

## Screenshots and snapshots

`app.screenshot()` yields an RGBA8 `Image` (at scale factor > 1 in
physical pixels). `rui::test::{compare_images, Tolerance}` compares
images without file access; `Tolerance` has `max_channel_delta` and
`max_different_fraction`:

```rust
use rui::Image;
use rui::test::{Tolerance, compare_images};

fn main() {
    let a = Image::new(2, 2, vec![10; 16]);
    let b = Image::new(2, 2, vec![12; 16]);
    let diff = compare_images(
        &a,
        &b,
        Tolerance { max_channel_delta: 3, max_different_fraction: 0.0 },
    );
    assert!(diff.is_match());
}
```

For golden files there are `assert_snapshot(name, &image)`,
`assert_snapshot_with(name, &image, tolerance)` and
`assert_snapshot_with_options(name, &image, &options)` as well as
`check_snapshot(name, &image, &SnapshotOptions)`. Goldens live by default
under `tests/snapshots/<name>.png` relative to the package directory;
`RUI_SNAPSHOT_DIR` overrides the directory. On deviation the harness
writes `<name>.actual.png`, `<name>.diff.png` and `<name>.diff.txt` next
to the golden; on a missing golden, `.actual.png` and `.diff.txt` are
created.

```rust,no_run
use rui::prelude::*;
use rui::test::{HeadlessApp, Tolerance, assert_snapshot_with};

fn main() -> Result<(), rui::test::TestError> {
    let mut app = HeadlessApp::new(Size::new(320.0, 200.0), 1.0, view! {
        <div class="flex items-center justify-center bg-background p-4" test_id="card">
            <span class="text-sm text-foreground">"Card"</span>
        </div>
    })?;
    let image = app.screenshot()?;
    assert_snapshot_with(
        "demo/card",
        &image,
        Tolerance { max_channel_delta: 3, max_different_fraction: 0.002 },
    );
    Ok(())
}
```

You update or create goldens with `RUI_UPDATE_SNAPSHOTS=1`; the variable
counts as active provided it is not empty, `0`, `false`, `no` or `off`:

```bash
RUI_UPDATE_SNAPSHOTS=1 cargo test -p hello
```

The example `fixtures/hello` has snapshot and interaction tests; see
[fixtures/hello/tests/snapshot.rs](https://github.com/kintex-org/rust-ui/blob/main/fixtures/hello/tests/snapshot.rs) and
[fixtures/hello/tests/interaction.rs](https://github.com/kintex-org/rust-ui/blob/main/fixtures/hello/tests/interaction.rs).
For tests without GPU, `rui::test::Harness` encapsulates the tree with
stub services for `UiTree::handle_event` and `UiTree::frame`.
