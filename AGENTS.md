# AGENTS.md

This repository contains **rust-ui**: a Rust toolkit for native desktop interfaces with
Tailwind-style utility classes, headless primitives, copyable components, its own
wgpu renderer, and an inspect server. The name is `rust-ui`; the crates are not
published on crates.io (`publish = false`). The contracts in `docs/content/5.reference/architecture.md`

## Commands

Before every commit, all checks must pass:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
cargo build --workspace
```

- Format the code: `cargo fmt --all`.
- Check one crate: `cargo test -p rui-core` (including doc tests); only doc tests:
  `cargo test -p rui-style --doc`.
- Dependency checks: `python3 scripts/check-dependencies.py` and
  `cargo deny --all-features --locked check`.
- Update snapshot goldens: `RUI_UPDATE_SNAPSHOTS=1 cargo test -p hello`.

## Runnable examples

Window app (opens a real window, see `fixtures/hello/src/main.rs`):

```rust
use rui::prelude::*;

fn main() -> Result<(), rui::PlatformError> {
    rui::app::App::window("Demo", rui::Size::new(640.0, 480.0)).run(|| {
        view! {
            <div class="flex items-center justify-center bg-zinc-100">
                <button class="rounded-lg bg-zinc-900 px-4 py-2 text-zinc-50">"Click me"</button>
            </div>
        }
    })
}
```

Headless test with the real layout, text, and render pipeline (skipped when no
GPU adapter is available; `CI` or `RUI_REQUIRE_GPU` forces it):

```rust
use rui::prelude::*;
use rui::test::{HeadlessApp, Query, TestError};

#[test]
fn button_click_renders() -> Result<(), TestError> {
    let mut app = HeadlessApp::new(rui::Size::new(320.0, 200.0), 1.0, view! {
        <button test_id="ok" role="button" label="OK">"OK"</button>
    })?;
    app.click(Query::by_test_id("ok"))?;
    let image = app.screenshot()?;
    assert_eq!((image.width, image.height), (320, 200));
    Ok(())
}
```

- The workspace uses edition 2024, a shared version, `rust-version = "1.98"`,
  `publish = false`, and shared lints: `unsafe_code = "deny"`,
  `missing_docs = "warn"`, `rust_2018_idioms = "warn"`, Clippy `all = "warn"`,
  `dbg_macro = "deny"`.
- The MSRV is 1.98 (current stable minus two). Do not raise dependencies without
  checking the MSRV; new dependencies belong in `[workspace.dependencies]`.

## Dependency rules

Dependencies point only downwards:

```text
rui-style        no other rui crate (+ toml)
rui-template     no other rui crate (+ syn, quote, proc-macro2)
rui-core         -> rui-style (+ raw-window-handle)
rui-macros       -> rui-style, rui-template (+ syn, quote, proc-macro2)
rui-layout       -> rui-core, rui-style (+ taffy)
rui-text         -> rui-core, rui-style (+ parley, fontique, skrifa, tiny-skia)
rui-render       -> rui-core, rui-style (+ wgpu, tiny-skia, resvg, kurbo, image, raw-window-handle)
rui-platform     -> rui-core, rui-style (+ winit, accesskit, accesskit_winit, arboard, muda, tray-icon, raw-window-handle, objc2, objc2-app-kit, objc2-foundation, block2, windows, zbus, smithay-client-toolkit, png)
rui-primitives   -> rui-core, rui-style
rui-inspect      -> rui-core (+ serde, serde_json, getrandom)
rui-test         -> rui-core, rui-layout, rui-text, rui-render (+ serde)
rui-icons        no other rui crate (generated Lucide constants)
rui-code         no other rui crate (syntax highlighter)
rui-markdown     no other rui crate (+ pulldown-cmark)
cargo-rui        -> rui-style (+ serde, toml, getrandom)
rui              facade; wires all implementations (+ rui-template optional with feature hot-reload, rui-icons optional with feature icons, rui-code optional with feature code, rui-markdown optional with feature markdown)
```

- `rui-test` is the documented exception to "one rui crate per direction": the
  headless app deliberately drives the real implementations (Taffy, Parley, Wgpu),
  so snapshot and interaction tests exercise the same path as the window.

- `image` is a direct dependency of `rui-render` with default features off and
  only the `jpeg` and `webp` decoders enabled; it is already in the transitive
  graph through `arboard` and `resvg`.

- `rui-icons` is optional in `rui` and otherwise only a dev-dependency of
  `rui-render`, whose test rasterizes every icon. `src/generated.rs` comes from
  `python3 -I scripts/generate-icons.py`; do not edit it by hand.

- `rui-code` is optional in `rui` behind the feature `code`, which enables the
  crate without languages. `code-<language>` enables one lexer (`code-rust`,
  `code-markdown`, ...) and `code-all` enables all of them; the language
  features forward to `rui-code`.
- `rui-markdown` is optional in `rui` behind the feature `markdown`, which
  exposes the parser as `rui::markdown`.

- Each external crate knows exactly one rui crate. Exceptions: `raw-window-handle`,
  `serde`, `serde_json`, `getrandom` (in `rui-inspect` and `cargo-rui`), `toml`, `tiny-skia` (in
  `rui-render` and `rui-text`), `syn`, `quote`, `proc-macro2` (in `rui-macros`
  and `rui-template`).
- `rui-core` knows neither wgpu, winit, parley, fontique, skrifa, taffy nor accesskit.
  It defines only the traits `LayoutEngine`, `TextSystem`, `TextLayout`, `TextEditor`,
  `Renderer` and `Platform`, plus platform-independent types.
- Only `rui-platform` knows operating system crates.
- Dependency policy: the project is backed by an organization or used by at least
  three large projects; it has at least two active maintainers, a release within
  the last 12 months, and an MIT or Apache-2.0 license (`docs/content/5.reference/dependencies.md`,
  Policy section).
- Macro expansions always use `::rui::__rt::...`. `rui-core` provides `__rt`, and
  `rui` re-exports it. Crates without a facade (for example `rui-primitives`) write
  `extern crate rui_core as rui;` at the crate root.

## Structure and file layout

- `crates/rui-core/src/` has one file per area: `geom`, `reactive`, `tree`,
  `view`, `events`, `focus`, `pipeline`, `anim`, `scroll`, `list`, `overlay`,
  `access`, `scene`, `traits`, `hot_patch`, `hash`. `lib.rs` re-exports the core
  types and holds `__rt`.
- `crates/rui-primitives/src/` has one file per primitive (30 files). New
  primitives need their own file and a `pub mod` line in `lib.rs`; do not split
  existing files.
- `lib.rs` files and `mod` lines are kept complete so parallel tasks can work
  in separate files.
- Every crate manifest keeps `[lints] workspace = true` and inherits version,
  edition, MSRV, license, and `publish` from `workspace.package`.

## Contracts and style

- The M0 contracts are in `docs/content/5.reference/architecture.md`. They are the interface for
  parallel work; change signatures only with a justification and a doc update.
- `Prop`, `Condition`, `StyleDecl` and `Class` must remain constructible in
  `const` contexts. Therefore `Prop` and `Condition` use only `&'static str` and
  `&'static [..]` (no `String`/`Cow`) and are `Copy`.
- Use `todo!()` only where a later task will provide the implementation, with a
  clear message naming the task or milestone. Do not use `todo!()` in code that
  must already work according to the contract. `todo!()` sites in placeholder
  examples are `no_run` or `ignore`.
- Rules and states belong in `rui-style` (`resolve`), not in the tree; the tree
  stores classes, inline style, and computed style per node.
- Error codes follow `docs/content/5.reference/error-codes.md` (ranges per crate). Register new codes
  there and explain them through `cargo rui explain`.
- **Language:** All repository content must be English, including documentation,
  code comments, user-facing strings, commit messages, and PR titles and
  descriptions. AI agents must not add content in other languages, even when the
  user writes in another language. Answer the user in their language, but write
  repository changes in English.
- No unrequested renames, formatting passes, or additional dependencies.

## Testing requirements

- Every behavior change needs tests: unit tests in the module, integration tests
  under `crates/<crate>/tests/`, or doc tests. New features without passing tests
  are not complete.
- Core logic must remain testable without a window or GPU: `UiTree::handle_event`
  and `UiTree::frame` can be called with `FrameServices` and trait stubs;
  `rui_test::Harness` encapsulates the tree, and `rui_test::compare_images`
  compares RGBA8 images with `Tolerance`.
- Tests do not depend on real windows, GPU adapters, the network, or randomness
  without a fixed seed; points in time are passed explicitly.
- Doc tests count as tests and run with `cargo test`.

## Doc example for every public API element

- Every public API element (`pub fn`, `pub struct`, `pub enum`, `pub trait`,
  `pub mod`, public constants, and aliases) has a rustdoc comment with
  `# Example` and an example.
- Examples must run as doc tests unless the element is an explicit placeholder;
  for placeholders use `no_run` (compiles but does not run) or `ignore` (requires
  missing context, for example `::rui` in `rui-macros`) with a reason in the text.
- Exception: the generated icon constants in `rui-icons` have a one-line doc
  each; the examples are at the crate and at `Icon`.
- `missing_docs` is a warning and becomes an error with `-D warnings`; `cargo doc`
  must be warning-free.

## Commits

- No mention of AI in commits, code, comments, or documentation.
- No `Co-Authored-By:` lines (including from tools or models).
- No secrets, tokens, or keys in files, commands, or answers.
- Commit messages and PR titles follow Conventional Commits (`feat(text): ...`,
  `fix: ...`, breaking changes with `!`), are imperative and short, and have an
  optional body with context; one topic per commit. release-please derives the
  version and changelog from them.
- Do not manually change versions or `CHANGELOG.md` (`docs/content/5.reference/releasing.md`).
- Do not publish to crates.io (`publish = false`); do not create tags or releases
  without explicit instruction, and do not push or force-push unless explicitly
  requested.

## Where things live

- `docs/content/5.reference/architecture.md` - all contracts 1-10, macro syntax and expansions, M0 status.
- `docs/content/5.reference/error-codes.md` - RUI code ranges and assigned codes.
- `docs/content/5.reference/releasing.md` - release process with release-please.
- `apps/` - the apps `showcase`, `git-client`, `notes` and `system-monitor`
  (`apps/README.md`).
- `registry/`, `.agents/` - reference registry and agent skills.
- `bench/`, `fixtures/` - benchmark packages with the Tauri comparison, and the
  gate, story, and registry test packages.
