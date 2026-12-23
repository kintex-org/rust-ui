//! `cargo rui init` — creates `rui.toml`, `theme.toml`, `AGENTS.md`,
//! `src/ui/` with its `mod.rs`, and `.rui/`.

use crate::error::{Error, codes};
use crate::json::Json;
use crate::project::STATE_DIR;
use crate::{CommandOutput, Context};

use super::{output, result_json};

/// The `theme.toml` written by `init`: semantic tokens in the shadcn style.
const THEME_TEMPLATE: &str = r#"# rust-ui theme tokens (semantic defaults inspired by shadcn)
[spacing]
base = "4px"

[color]
background = "oklch(1 0 0)"
foreground = "oklch(0.141 0.005 285.823)"
primary = "oklch(0.21 0.006 285.885)"
primary-foreground = "oklch(0.985 0 0)"
secondary = "oklch(0.967 0.001 286.375)"
secondary-foreground = "oklch(0.21 0.006 285.885)"
muted = "oklch(0.967 0.001 286.375)"
accent = "oklch(0.967 0.001 286.375)"
accent-foreground = "oklch(0.21 0.006 285.885)"
border = "oklch(0.92 0.004 286.32)"
input = "oklch(0.92 0.004 286.32)"
ring = "oklch(0.705 0.015 286.067)"

[color.dark]
background = "oklch(0.141 0.005 285.823)"
foreground = "oklch(0.985 0 0)"
primary = "oklch(0.92 0.004 286.32)"
primary-foreground = "oklch(0.21 0.006 285.885)"
secondary = "oklch(0.274 0.006 286.033)"
secondary-foreground = "oklch(0.985 0 0)"
muted = "oklch(0.274 0.006 286.033)"
accent = "oklch(0.274 0.006 286.033)"
accent-foreground = "oklch(0.985 0 0)"
border = "oklch(1 0 0 / 0.1)"
input = "oklch(1 0 0 / 0.15)"
ring = "oklch(0.552 0.016 285.938)"

# Corner radii of shadcn/ui, derived from its 10 px base radius.
[radius]
sm = "6px"
md = "8px"
lg = "10px"
xl = "14px"
"#;

/// The `AGENTS.md` written by `init`: project commands, the component rules,
/// headless tests, stories, inspect and pointers to the rust-ui docs and
/// skills. English like the other embedded templates.
const AGENTS_TEMPLATE: &str = r##"# AGENTS.md

Rules for agents working in this rust-ui project. The framework documentation
lives in the rust-ui repository: `llms.txt` (agent overview), `docs/content/2.guide/`
(handbook) and `.agents/skills/` (skills for typical tasks).

## Commands

- `cargo run` — start the window app.
- `cargo test` — run all tests, including doctests. Headless tests need a
  wgpu adapter; without one they skip unless `CI` or `RUI_REQUIRE_GPU` is set.
- `cargo fmt --all -- --check` and
  `cargo clippy --all-targets -- -D warnings` — both must be green before
  committing.
- `cargo rui add <name>` — copy a registry component into `src/ui/`.
- `cargo rui diff <name>` — show registry changes to a copied component
  (exit code 3 when it changed).
- `cargo rui update <name>` — three-way merge registry changes into the
  copied files (exit code 4 on conflict markers).
- `cargo rui screenshot <component> [--story <name> | --all | --list]` —
  render `#[story]` functions headless as PNG.
- `cargo rui dev` — load class and `view!` template changes into the running
  app without recompiling.

## Components

- Components live in `src/ui/` (the `[ui] dir` from `rui.toml`) and are owned
  by this project: copied registry code belongs to you, change it freely.
- `cargo rui init` created `src/ui/mod.rs`; `cargo rui add` appends the
  `pub mod <name>;` lines for copied files. Declare self-written components
  in that file yourself.
- Every public item carries an English rustdoc comment with an `# Example`
  that runs as a doctest.

## Headless tests

`rui::test::HeadlessApp` runs the real pipeline (layout, text, wgpu capture)
without a window:

```rust
use rui::prelude::*;
use rui::test::{HeadlessApp, Query, TestError};

#[test]
fn button_click_works() -> Result<(), TestError> {
    let mut app = HeadlessApp::new(Size::new(320.0, 200.0), 1.0, view! {
        <button test_id="ok" role="button" label="OK">"OK"</button>
    })?;
    app.click(Query::by_test_id("ok"))?;
    assert_eq!(app.query(&Query::by_test_id("ok"))?.len(), 1);
    Ok(())
}
```

Without a GPU adapter, return early instead of failing, unless `CI` or
`RUI_REQUIRE_GPU` is set. Guide: `docs/content/2.guide/testing.md` in the rust-ui
repository; skill: `.agents/skills/write-headless-test/SKILL.md`.

## Stories

`#[story]` marks an argumentless function returning `impl View` as a named
example state; `cargo rui screenshot` renders the stories headless:

```rust
use rui::prelude::*;

/// The default story.
#[story]
pub fn default() -> impl View {
    view! { <button class="rounded-md bg-primary px-3 py-1">"OK"</button> }
}
```

Guide: `docs/content/2.guide/components-stories.md`; skill:
`.agents/skills/write-story/SKILL.md`.

## Inspect

With the `inspect` feature enabled and a debug build, `RUI_INSPECT` starts a
local MCP/JSON-RPC server that lets agents drive the running app:

```toml
[dependencies]
rui = { path = "../rust-ui/crates/rui", features = ["inspect"] }
```

```bash
RUI_INSPECT=1 cargo run      # random free port
RUI_INSPECT=9229 cargo run   # fixed port
```

The app writes `url=` and `token=` lines to a connection file (mode 0600 on
Unix; `$TMPDIR/rui-inspect-<pid>.txt`, override with `RUI_INSPECT_FILE`).
Connect to `http://127.0.0.1:<port>/mcp` with the header
`Authorization: Bearer <token>`. Tools: `tree`, `query`, `click`, `type`,
`key`, `scroll`, `drag`, `screenshot`, `state`, `set_class`, `wait_for`,
`logs`. Release builds compile the server out. Guide:
`docs/content/2.guide/inspect.md`; skill: `.agents/skills/use-inspect/SKILL.md`.

## Skills

In the rust-ui repository under `.agents/skills/`: `build-component`,
`adapt-theme`, `write-story`, `write-headless-test`, `build-overlay-menu`,
`use-inspect`. Start at `llms.txt` and `.agents/skills/README.md`.
"##;

/// Runs `init` in `ctx.root()`.
///
/// Creates `rui.toml`, `theme.toml` with semantic light/dark tokens, an
/// `AGENTS.md` with the project rules, the UI directory with its `mod.rs`
/// module file, and the `.rui/` state directory. Refuses to overwrite an
/// existing `rui.toml` with RUI0002 unless `ctx.is_force()`.
///
/// # Example
///
/// ```
/// let dir = std::env::temp_dir().join(format!("cargo-rui-doc-init-{}", std::process::id()));
/// let _ = std::fs::remove_dir_all(&dir);
/// std::fs::create_dir_all(&dir).unwrap();
/// let ctx = cargo_rui::Context::new(&dir);
/// let output = cargo_rui::commands::init(&ctx).unwrap();
/// assert_eq!(output.exit_code, 0);
/// assert!(dir.join("rui.toml").is_file());
/// assert!(dir.join("theme.toml").is_file());
/// assert!(dir.join("AGENTS.md").is_file());
/// assert!(dir.join("src/ui").is_dir());
/// assert!(dir.join("src/ui/mod.rs").is_file());
/// // A second init refuses to overwrite.
/// assert!(cargo_rui::commands::init(&ctx).is_err());
/// std::fs::remove_dir_all(&dir).unwrap();
/// ```
pub fn init(ctx: &Context) -> Result<CommandOutput, Error> {
    let root = ctx.root();
    let manifest_path = root.join("rui.toml");
    if manifest_path.exists() && !ctx.is_force() {
        return Err(Error::new(
            codes::ALREADY_INITIALIZED,
            format!(
                "{} already exists; refusing to overwrite (pass --force to replace it)",
                manifest_path.display()
            ),
        ));
    }
    let name = crate::paths::canonicalize(root)
        .ok()
        .and_then(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "app".to_string());
    let manifest = format!(
        "# rust-ui project manifest\n\n[project]\nname = \"{}\"\n\n[ui]\ndir = \"src/ui\"\n\n# Own registries resolve `@name/item` references. Values are https URLs of an\n# index.json or local paths relative to this file.\n# [registries]\n# acme = \"https://registry.example.com/index.json\"\n",
        name.replace('\\', "\\\\").replace('"', "\\\"")
    );

    let mut created: Vec<&str> = Vec::new();
    let mut skipped: Vec<&str> = Vec::new();
    for (file, content) in [
        ("rui.toml", manifest.as_str()),
        ("theme.toml", THEME_TEMPLATE),
        ("AGENTS.md", AGENTS_TEMPLATE),
    ] {
        let path = root.join(file);
        if path.exists() && !ctx.is_force() {
            skipped.push(file);
            continue;
        }
        created.push(file);
        if !ctx.is_dry_run() {
            crate::project::write_atomic(&path, content)?;
        }
    }
    for dir in ["src/ui", STATE_DIR] {
        let path = root.join(dir);
        if path.is_dir() {
            skipped.push(dir);
            continue;
        }
        created.push(dir);
        if !ctx.is_dry_run() {
            std::fs::create_dir_all(&path).map_err(|error| {
                Error::new(
                    codes::IO_FAILED,
                    format!("cannot create {}: {error}", path.display()),
                )
            })?;
        }
    }
    // The module file `add` extends with `pub mod` lines for every copied
    // component, so copied components compile without manual wiring.
    let mod_file = "src/ui/mod.rs";
    let mod_path = root.join(mod_file);
    if mod_path.exists() && !ctx.is_force() {
        skipped.push(mod_file);
    } else {
        created.push(mod_file);
        if !ctx.is_dry_run() {
            crate::project::write_atomic(&mod_path, crate::project::UI_MOD_TEMPLATE)?;
        }
    }

    let verb = if ctx.is_dry_run() {
        "would create"
    } else {
        "created"
    };
    let mut text = String::new();
    if !created.is_empty() {
        text.push_str(&format!("{verb} {}\n", created.join(", ")));
    }
    if !skipped.is_empty() {
        text.push_str(&format!("kept existing {}\n", skipped.join(", ")));
    }
    if created.is_empty() && skipped.is_empty() {
        text.push_str("nothing to do\n");
    }
    let json = result_json(
        "init",
        vec![
            ("root".to_string(), Json::string(root.display().to_string())),
            ("dry_run".to_string(), Json::Bool(ctx.is_dry_run())),
            (
                "created".to_string(),
                Json::array(created.iter().map(|item| Json::string(*item)).collect()),
            ),
            (
                "kept".to_string(),
                Json::array(skipped.iter().map(|item| Json::string(*item)).collect()),
            ),
        ],
    );
    Ok(output(0, text, json))
}
