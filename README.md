# rust-ui

A Rust toolkit for native desktop interfaces, built the way you build for the
web with Tailwind and shadcn/ui: utility classes, headless primitives and
components you copy into your project. No webview.

![Component gallery with the button variants and sizes](apps/showcase/tests/snapshots/light.png)

> [!WARNING]
> This repository is experimental. APIs can change or break at any time.
> See [platform status](#platform-status) for what has been tested.

- **Styling:** Tailwind-like utility classes are checked at compile time and
  resolved to typed, `const`-constructible styles.
- **Headless primitives:** behavior, state and accessibility without a look of
  their own.
- **Components you own:** `cargo rui add` copies the source into your project.
- **Own core:** element tree, fine-grained signals and a wgpu renderer. Layout
  (taffy), text (parley/fontique), windowing (winit) and accessibility
  (accesskit) sit behind traits.
- **Tooling for agents and tests:** a local inspect/MCP server in debug builds,
  machine-readable error codes and a headless test harness.

## Example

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

## Installation

rust-ui is distributed through GitHub, not crates.io. It needs Rust 1.98 or
newer and a GPU adapter supported by wgpu.

<!-- x-release-please-start-version -->

Add the framework to your `Cargo.toml`:

```toml
[dependencies]
rui = { git = "https://github.com/kintex-org/rust-ui", tag = "0.4.2" }
```

Install the CLI, or download a binary from the
[releases](https://github.com/kintex-org/rust-ui/releases):

```bash
cargo install --git https://github.com/kintex-org/rust-ui --tag 0.4.2 --locked cargo-rui
```

<!-- x-release-please-end -->

Pushes to `main` publish betas, listed as prereleases on the releases page. Use
a beta's tag to try changes early.

Then set up the project and copy your first component:

```bash
cargo rui init
cargo rui add button
```

The [getting started guide](docs/content/2.guide/getting-started.md) covers the
rest. On Linux you also need the system packages listed in
[`.github/workflows/ci.yml`](.github/workflows/ci.yml).

## Platform status

| Platform | Automated tests | Tested in a real window |
| --- | --- | --- |
| macOS | CI | yes |
| Linux | CI with software Vulkan | not yet |
| Windows | CI for the CLI only, the rest is just compiled | not yet |

Screen readers (VoiceOver, Orca, Narrator) and Japanese input through fcitx5
and ibus have not been tested by hand on any platform. The
[acceptance record](docs/content/5.reference/acceptance.md) lists every check and
its evidence.

## Apps

| [git-client](apps/README.md#git-client) | [notes](apps/README.md#notes) |
| --- | --- |
| ![Git client with staged and unstaged files and a highlighted diff](apps/git-client/tests/snapshots/changes-dark.png) | ![Markdown notes with a folder tree, tabs, the source and its preview](apps/notes/tests/snapshots/split-light.png) |

| [system-monitor](apps/README.md#system-monitor) | [showcase](apps/README.md#showcase) |
| --- | --- |
| ![System monitor with CPU, memory and load charts, a process table and details](apps/system-monitor/tests/snapshots/system-monitor/dark.png) | ![Component gallery in the dark theme](apps/showcase/tests/snapshots/dark.png) |

The pictures are the snapshot goldens of the apps, rendered from test data. Run
an app from a checkout:

```bash
cargo run --release -p git-client -- /path/to/repo
cargo run --release -p notes -- /path/to/folder
cargo run --release -p system-monitor
cargo run -p showcase
```

[apps/README.md](apps/README.md) says what each one does and where it stops, and
[registry/](registry/README.md) holds the copy-paste components and blocks.

## Crates

| Crate | Purpose |
| --- | --- |
| `rui` | Facade that re-exports everything and wires the backends |
| `rui-core` | Element tree, signals, geometry, events, focus, scene, backend traits |
| `rui-style` | Classes, conditions, properties, theme, resolution, diagnostics |
| `rui-macros`, `rui-template` | `view!`, `variants!`, `#[component]`, `#[story]` and their parser |
| `rui-layout` | taffy behind `LayoutEngine` |
| `rui-text` | parley/fontique behind `TextSystem` and `TextEditor` |
| `rui-render` | wgpu renderer, glyph atlas and headless capture |
| `rui-platform` | Windows, accessibility, clipboard, dialogs and menus |
| `rui-primitives` | Headless primitives |
| `rui-inspect` | Inspect/MCP server for debug builds |
| `rui-test` | Test harness and snapshot comparison |
| `rui-icons` | Lucide icons as constants, optional through the feature `icons` |
| `rui-code` | Incremental syntax highlighter, optional through the feature `code` (with `code-<language>` and `code-all`) |
| `rui-markdown` | Markdown parser for complete and streamed text, optional through the feature `markdown` |
| `cargo-rui` | The `cargo rui` CLI |

## Documentation

- [Guides](docs/content/2.guide/), from layout and state to testing and packaging
- [Components](docs/content/3.components/) and [blocks](docs/content/4.blocks/)
- [Architecture](docs/content/5.reference/architecture.md)
- [Differences from Tailwind](docs/content/5.reference/tailwind-differences.md)
- [Performance measurements](docs/content/5.reference/performance.md)
- [Error codes](docs/content/5.reference/error-codes.md), also through `cargo rui explain <code>`
- API docs: `cargo doc --workspace --no-deps --open`

## Contributing

Issues and pull requests are welcome in English.
[CONTRIBUTING.md](CONTRIBUTING.md) lists the checks and the commit format.

## License

Licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at
your option. The registry components derive from shadcn/ui, and the bundled
fonts have their own licenses; see
[THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
