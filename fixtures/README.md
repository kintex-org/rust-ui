# Fixtures

Packages that exercise the toolkit in tests and manual checks.

| Path | Package | Purpose |
| --- | --- | --- |
| `fixtures/hello` | `hello` | Card with a button, counter, hover and dark mode; snapshot, interaction, and source location tests; window examples |
| `fixtures/cube` | `cube` | Rotating 3D cube in a `Viewport` with a shared wgpu device |
| `fixtures/window-story` | `window-story` | Custom fonts, custom title bars, drag regions, window controls, and resize edges |
| `fixtures/registry-fixture` | `registry-fixture` | Compiles every registry item verbatim and tests its behavior |

Run one with `cargo run -p <package>` (`registry-fixture` is a library only) and
test it with `cargo test -p <package>`. `RUI_SMOKE_FRAMES=5` closes a window
after five drawn frames. Regenerate the `hello` goldens with
`RUI_UPDATE_SNAPSHOTS=1 cargo test -p hello`.

## window-story

On macOS the window hides the title and positions the native traffic lights,
keeping the title bar content clear of them; Linux and Windows disable
decorations and render the registry `window-controls` item plus resize edges
that issue `WindowCommand::Resize`. The bundled JetBrains Mono font is licensed
as noted in `crates/rui-text/assets/JetBrainsMono-OFL.txt`. The optional
`--traffic-light-y <px>` argument sets the macOS traffic light offset (default
10). `cargo test -p window-story` renders the view headless and checks the
custom font, drag region, window commands, link, sticky header, and frameless
resize edges.
