---
name: write-headless-test
description: Write behavior and snapshot tests for rust-ui apps with HeadlessApp, queries, virtual clock and snapshots. Use when a UI state, an interaction or an appearance is verified automatically.
---

# Writing a Headless Test

`rui::test::HeadlessApp` runs the real pipeline (Taffy layout, Parley text
with bundled fonts, wgpu capture) without a window. A test needs no
window event loop, but a wgpu adapter.

## Steps

1. **Create the test file.** Integration tests live under `tests/` in the package (e.g.
   `tests/interaction.rs`), unit tests in the module. `app.screenshot()` returns an
   RGBA8 `Image`.
2. **Handle GPU failure.** `HeadlessApp::new(size, scale, root)` returns
   `Result<HeadlessApp, TestError>`. Without an adapter return `None`, provided
   neither `CI` nor `RUI_REQUIRE_GPU` is set; otherwise fail with the error
   so CI does not silently skip.
3. **Query.** `Query::by_test_id`, `by_role`, `by_name`, `by_text` and the
   builders `.role(...)`, `.name(...)`, `.text(...)`, `.test_id(...)`. `query`
   returns `Vec<Element>` in document order, `query_one` exactly one element.
   `Element` offers among others `id`, `role`, `name`, `text`, `value`,
   `text_selection`, `test_id`, `bounds`, `focused` and `disabled`.
4. **Interact.** `click`, `hover`, `type_text`, `key`, `key_with`,
   `scroll(target, dx, dy)`, `drag`, `drag_steps`, `pointer_event`. The targets
   are `Query` or `Point`. For text input set focus
   (`click`), then `type_text`; the field must be focusable and queryable.
5. **Control time.** The virtual clock only runs when work is pending.
   `advance_time(Duration)` returns the number of rendered frames,
   `wait_for(&query, timeout)` pumps until a hit,
   `wait_for_animations(timeout)` until no animation is running anymore;
   `set_dark_mode(bool)` switches the dark theme.
6. **Snapshots.** `assert_snapshot(name, &image)`,
   `assert_snapshot_with(name, &image, tolerance)`,
   `assert_snapshot_with_options(name, &image, &options)` or
   `check_snapshot(name, &image, &options)`. Goldens live under
   `tests/snapshots/<name>.png` (or `RUI_SNAPSHOT_DIR`). On deviation
   `<name>.actual.png`, `.diff.png`, `.diff.txt` are created; if the golden is
   missing, `.actual.png` and `.diff.txt` are created. Update with
   `RUI_UPDATE_SNAPSHOTS=1 cargo test -p <package>` (the variable is active
   unless it is empty, `0`, `false`, `no` or `off`).
7. **Without GPU.** For pure tree logic use `rui::test::Harness` with stub
   services; `compare_images(&a, &b, Tolerance { max_channel_delta,
   max_different_fraction })` compares images without file access.

## Example

```rust,no_run
use rui::prelude::*;
use rui::test::{HeadlessApp, Query, TestError};

fn app() -> Option<HeadlessApp> {
    let root = view! {
        <div class="flex flex-col items-center gap-2 p-4">
            <span class="text-lg" test_id="counter">"Count: 0"</span>
            <button
                test_id="increment"
                role="button"
                label="Increment"
                class="rounded-md bg-primary px-3 py-1 text-primary-foreground"
            >
                "Increment"
            </button>
        </div>
    };
    match HeadlessApp::new(Size::new(320.0, 200.0), 1.0, root) {
        Ok(app) => Some(app),
        Err(error)
            if std::env::var_os("CI").is_some()
                || std::env::var_os("RUI_REQUIRE_GPU").is_some() =>
        {
            panic!("Headless test requires a wgpu adapter: {error}");
        }
        Err(_) => None,
    }
}

#[test]
fn increment_button_is_queryable() -> Result<(), TestError> {
    let Some(mut app) = app() else {
        return Ok(());
    };
    let button = app.query_one(&Query::by_role(AccessRole::Button).name("Increment"))?;
    assert!(button.bounds.size.width > 0.0);
    app.click(Query::by_test_id("increment"))?;
    assert_eq!(app.query(&Query::by_text("Count: 0"))?.len(), 1);
    Ok(())
}
```

The test in this example is `rust,no_run` because the doc-test harness does not
require a GPU adapter; as a real integration test it runs with the skip pattern
above. A complete example with counter state, virtual clock and snapshot
can be found in [docs/content/2.guide/testing.md](../../../docs/content/2.guide/testing.md).

## Verifying

```bash
RUI_REQUIRE_GPU=1 cargo test -p <package> --test <testfile>
RUI_REQUIRE_GPU=1 cargo test --workspace
RUI_UPDATE_SNAPSHOTS=1 cargo test -p <package>
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
```

Review snapshot changes before committing (`git diff --stat` and
`.diff.txt`); only update goldens for intended UI changes.
