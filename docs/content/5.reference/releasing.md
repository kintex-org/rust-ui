---
title: "Release"
order: 7
---

# Release

Releases are created with [release-please](https://github.com/googleapis/release-please).
The crates are not published on crates.io (`publish = false`);
apps integrate `rui` as a git dependency with the release tag.

## Process

1. Every pull request carries a title following
   [Conventional Commits](https://www.conventionalcommits.org). It becomes the
   commit message on squash merge; `pr-title.yml` checks it.
2. Every push to `main` starts the `Release` workflow
   (`.github/workflows/release.yml`). It updates the release PR with the
   next version and the changelog, runs the CI and publishes a
   **beta** as a prerelease, e.g. `0.2.0-beta.41`.
3. **Merging the release PR is the actual release.** Instead of a beta,
   the workflow sets the tag `<version>`, creates a draft release, runs the
   CI, builds the assets and publishes it once all are uploaded.

If a job fails, the release remains a draft. After a transient
error, restart the failed jobs. If the error is in the code, merge the fix
and publish a new version with the next release PR; tags
are not moved.

## Betas

- The version is that of the open release PR plus the workflow run number.
  If there is no release PR (only `docs:`, `chore:` etc. since the last
  release), it is the next patch version.
- If a new push arrives during the CI, it cancels the previous one's CI; then
  only the beta of the latest state appears. An actual release is never
  cancelled.
- A commit that already has a release tag gets no beta; only the CI runs.
- A beta is never the "latest" release.
- The finished binaries report the beta version (`scripts/set-version.py`). The
  tag points to the unchanged commit of `main`; anyone building themselves with `cargo install
  --git … --tag` therefore sees the version of the last release.

## Versions

| Commit | Before 1.0 | From 1.0 |
| --- | --- | --- |
| `fix:`, `perf:` | Patch | Patch |
| `feat:` | Minor | Minor |
| `feat!:` or `BREAKING CHANGE:` | Minor | Major |

`refactor:` and `revert:` appear in the changelog; `docs:`, `chore:`, `test:`,
`build:`, `ci:` and `style:` do not.

Do not change versions by hand. release-please maintains `[workspace.package]`
and the internal dependencies in `Cargo.toml`, the workspace packages in
`Cargo.lock`, `CHANGELOG.md`, `.release-please-manifest.json` and the
installation commands at the `x-release-please` markers in README,
"Getting Started", "Installation" and the docs start page. The versions of the registry components are independent of this.

`initial-version` ensures that the first release PR suggests `0.1.0` (without
this setting it would be `1.0.0`); after that the value has no effect anymore.

## One-time setup

The workflow needs the organization's release app. A PR opened with `GITHUB_TOKEN`
would not start any CI. As long as the variable is missing, only the CI runs on `main`;
betas and releases are skipped.

1. Install the release app for this repository.
2. Enable the repository in the organization for the secret
   `RELEASE_APP_PRIVATE_KEY` and the variable `RELEASE_APP_CLIENT_ID`.

## Release assets

- `cargo-rui-<version>-linux-x64.tar.gz`
- `cargo-rui-<version>-linux-arm64.tar.gz`
- `cargo-rui-<version>-macos-universal.tar.gz` (arm64 and x86_64)
- `cargo-rui-<version>-windows-x64.zip`
- `rust-ui-registry-<version>.tar.gz` (hostable registry directory from
  `cargo rui registry build registry`)
- `SHA256SUMS.txt` (SHA-256 over all other assets)

Every archive contains the license files, every CLI archive the binary `cargo-rui`
(on Windows `cargo-rui.exe`). If it is on the `PATH`, `cargo rui ...` is
available. The binaries are not signed.
