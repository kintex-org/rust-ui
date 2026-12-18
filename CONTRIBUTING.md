# Contributing

Contributions are welcome. The authoritative rules for code, dependencies,
tests, and commits are in [AGENTS.md](AGENTS.md).

## Prerequisites

- Rust with edition 2024 and MSRV 1.98 (`rust-version` in the root
  `Cargo.toml`).
- For headless and window tests, a wgpu-capable GPU adapter; on Linux,
  software Vulkan (Mesa lavapipe) is sufficient, as used in CI.

## Checks before a commit

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
cargo build --workspace
python3 scripts/check-dependencies.py
cargo deny --all-features --locked check
```

On Linux, window and headless tests need the system packages from
`.github/workflows/ci.yml` (Wayland/X11, GTK, Vulkan/lavapipe). If no GPU
adapter is available, headless tests skip silently; `RUI_REQUIRE_GPU=1` or
`CI=1` forces them.

## Parallel worktrees

The `coding.json` file in the root directory tells the "coding" tool how to
install, start, build, and test the workspace in multiple adjacent Git
worktrees. Scripts receive their ports through `CODING_PORT_*` variables
(the Notes app reads `NOTES_API_PORT`, and the inspect server reads
`RUI_INSPECT`) and store local data under `$CODING_DATA_DIR`. Without these
variables, the previous behavior with random ports is preserved.

## Commits and pull requests

PR titles follow [Conventional Commits](https://www.conventionalcommits.org),
for example `feat(text): add ligatures` or `fix: keep focus on close`. The title
becomes the squash commit from which release-please derives the version and
changelog ([docs/content/5.reference/releasing.md](docs/content/5.reference/releasing.md)).

## Security reports

Please do not open public issues for security vulnerabilities. Report them
privately through GitHub Security Advisories on this repository.

## License

Contributions are under the same dual license, `MIT OR Apache-2.0`; see
[LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE).
