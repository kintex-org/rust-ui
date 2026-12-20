---
title: "Dependencies"
order: 8
---

# Dependencies

This file records the policy, the current inventory, the backing entities, risks, exit plans
and the quarterly check. Which crate may use what is stated in `AGENTS.md`
(Dependency rules section).

## Policy

rust-ui only takes on dependencies that are backed by an organization or
that large projects build on. Small one-person crates are replaced by in-house code.

1. Admission only if an organization or company backs the crate or at least three large projects build on it. Bindings to vendor interfaces (windows-rs, objc2, zbus) count as platform.
2. At least two active maintainers, a release in the last 12 months, license MIT or Apache-2.0, so that a fork is possible at any time.
3. Convenience crates are written in-house when the replacement stays under about 2,000 lines. First example: file dialogs instead of rfd.
4. Every dependency is used by exactly one rust-ui crate (mostly `rui-platform`) and sits behind its own trait.
5. Per dependency there is an exit plan: fork under our own organization, `cargo vendor` as an emergency snapshot.
6. CI checks licenses, security advisories and duplicate versions with `cargo deny`. Once per quarter the activity of every dependency is checked. The number of transitive dependencies has a budget.
7. One ecosystem per area: text, 2D graphics and SVG all come from Linebender instead of three individual projects.

## Checks

- **Licenses, advisories, duplicate versions, forbidden `rfd`:** `deny.toml` is
  evaluated by `cargo deny check --all-features --locked`. Only
  licenses that actually occur and are compatible with MIT/Apache-2.0 are allowed; currently there are
  no license exceptions. Known multiple versions are listed individually
  with a reason in `deny.toml`; new
  duplicates fail. Four transitive unmaintained advisories
  (RUSTSEC-2026-0192 for `ttf-parser` via winit/sctk-adwaita as well as
  RUSTSEC-2026-0370/0371/0372 for `zvariant`, `zbus_names` and `zvariant_derive`
  via accesskit/zbus 5) are recorded with justification in `deny.toml` and are
  re-evaluated in the quarterly check.
- **Budget and assignment:** `python3 scripts/check-dependencies.py` reads
  `cargo metadata --locked` and checks:
  - at most **460** external transitive packages (as of December 2026: **425**,
    including multiple versions; the `image` crate was already in the graph via
    `arboard` and `resvg`, so enabling its JPEG/WebP decoders adds no packages),
  - every externally and directly used crate is assigned to exactly the allowed rui crates
    (`raw-window-handle`, `serde`, `serde_json`, `getrandom`, `tiny-skia`, `toml`,
    `syn`, `quote`, `proc-macro2` as documented exceptions),
  - `rfd` does not occur.
- Both checks run in `.github/workflows/ci.yml` as separate jobs. The
  workspace MSRV is checked separately with the `rust-version` from `Cargo.toml`.

## Direct dependencies

As of December 2026.

| Dependency | rui crate | Backed by | Risk | Exit plan |
| --- | --- | --- | --- | --- |
| `wgpu` | `rui-render` | gfx-rs project; WebGPU in Firefox | Low | Not needed; emergency `cargo vendor` |
| `winit` | `rui-platform` | rust-windowing, several maintainers | Low | In-house popups if necessary via Wayland backend with smithay-client-toolkit; `cargo vendor` |
| `taffy` | `rui-layout` | DioxusLabs; Servo, Bevy, Zed/GPUI, Slint, Blitz | Low | Fork under our own organization; `cargo vendor` |
| `pulldown-cmark` | `rui-markdown` | pulldown-cmark GitHub organization; used by rustdoc, mdBook, iced and Slint | Low | Fork; `cargo vendor` |
| `parley` | `rui-text` | Linebender, funded among others by NLnet | Medium | Fork; monitor funding; `cargo vendor` |
| `fontique` | `rui-text` | Linebender | Medium | Fork; `cargo vendor` |
| `skrifa` | `rui-text` | Linebender | Medium | Fork; `cargo vendor` |
| `unicode-segmentation` | `rui-text` | unicode-rs organization; already used transitively via parley | Low | Fork; `cargo vendor` |
| `tiny-skia` | `rui-render`, `rui-text` (exception) | Linebender | Medium | Fork; `cargo vendor` |
| `resvg` | `rui-render` | Linebender | Medium | Fork; `cargo vendor` |
| `kurbo` | `rui-render` | Linebender | Medium | Fork; `cargo vendor` |
| `image` | `rui-render` (JPEG/WebP only) | image-rs organization (`github.com/image-rs/image`); authors "The image-rs Developers"; two maintainers listed in the crate README (`@197g`, `@fintelia`); release 0.25.10 in the registry cache/lockfile; already transitive via `arboard` and `resvg` | Low | Fork; `cargo vendor` |
| `accesskit` | `rui-platform` | AccessKit project, funding Google/NLnet | Medium | Fork; adapter code remains manageable; `cargo vendor` |
| `accesskit_winit` | `rui-platform` | AccessKit project | Medium | Fork; `cargo vendor` |
| `arboard` | `rui-platform` | Repo at 1Password, not an official product | Medium | In-house clipboard via OS bindings; `cargo vendor` |
| `muda` | `rui-platform` | Tauri program (Commons Conservancy) | Low | `cargo vendor` |
| `tray-icon` | `rui-platform` | Tauri program (Commons Conservancy) | Low | `cargo vendor` |
| `objc2`, `objc2-app-kit`, `objc2-foundation`, `block2` | `rui-platform` | objc2 project; basis of the macOS ecosystem | Medium | Encapsulate AppKit access; `cargo vendor` |
| `windows` | `rui-platform` | Microsoft; Windows ecosystem | Low | Encapsulate Win32/COM access; `cargo vendor` |
| `zbus` | `rui-platform` | dbus2 project; among others accesskit and XDG portal | Medium | Fork; `cargo vendor` |
| `smithay-client-toolkit` | `rui-platform` | Smithay project; also basis of winit's Wayland backend | Medium | Fork; `cargo vendor` |
| `png` | `rui-platform` (Linux) | image-rs organization; already used transitively via arboard and resvg | Low | Fork; `cargo vendor` |
| `raw-window-handle` | `rui-core`, `rui-platform`, `rui-render` (exception) | rust-windowing | Low | Small trait crate; fork or own types; `cargo vendor` |
| `serde` | `rui-inspect`, `cargo-rui`, `rui-test` (exception) | serde team, David Tolnay | Low | Fork; `cargo vendor` |
| `serde_json` | `rui-inspect` | serde team, David Tolnay; standard JSON parser, used in many large Rust projects | Low | Fork; `cargo vendor` |
| `getrandom` | `rui-inspect`, `cargo-rui` (exception) | rust-random organization, several maintainers; system interface for OS randomness (session tokens for inspect and dev server) | Low | Fork; `cargo vendor` |
| `toml` | `rui-style`, `cargo-rui` (exception) | toml-rs, several maintainers | Low | Fork; `cargo vendor` |
| `syn` | `rui-macros`, `rui-template` (exception) | David Tolnay | Low | Fork; `cargo vendor` |
| `quote` | `rui-macros`, `rui-template` (exception) | David Tolnay | Low | Fork; `cargo vendor` |
| `proc-macro2` | `rui-macros`, `rui-template` (exception) | David Tolnay | Low | Fork; `cargo vendor` |

`rui-macros` and `rui-template` are the documented exceptions for `syn`, `quote` and
`proc-macro2`. `proc-macro2`'s feature `span-locations` is only active behind the default feature
`source-scan` of `rui-template`; `rui-macros` depends without default features and
does not pull it in. Thus line and column tracking only occurs when scanning.

Transitive platform crates: `ksni` (StatusNotifier tray backend of `tray-icon`
under Linux), `wayland-client`/`wayland-protocols` (Wayland protocols via winit
and smithay-client-toolkit) as well as HarfRust as the shaping backend of parley (Google
Fonts, low risk).

Not included and forbidden in `deny.toml`: `rfd` (single maintainer,
file dialogs are implemented in-house via `windows-rs`, `objc2` and the XDG portal).

## Bundled assets

`rui-text` embeds font files (`include_bytes!` in
`crates/rui-text/src/fonts.rs`) so that text layout runs deterministically without system fonts: Inter and JetBrains Mono (SIL OFL 1.1) as well as Twemoji
Mozilla (graphics CC-BY-4.0, code Apache-2.0). Origin, attribution and the
references to the full license texts are in
[THIRD_PARTY_LICENSES.md](https://github.com/kintex-org/rust-ui/blob/main/THIRD_PARTY_LICENSES.md); the license files
lie next to the fonts in `crates/rui-text/assets/`.

`rui-icons` contains the Lucide icons (ISC, parts from Feather under MIT) as generated
constants. `scripts/generate-icons.py` pins the release version and the SHA-256 of the
archive and of the license text; `python3 -I scripts/generate-icons.py --check` compares
the committed files with the pinned release. The license text is in
`crates/rui-icons/assets/Lucide-LICENSE.txt`. Builds need no network.

## General exit plan

1. Primary: fork under our own organization once the upstream policy
   (at least two active maintainers, release in the last 12 months, license
   MIT/Apache-2.0) is no longer met.
2. Emergency snapshot: `cargo vendor` and freeze the vendoring source in the repo,
   so that builds remain independent of crates.io and upstream changes.
3. Since every crate sits behind its own trait (`LayoutEngine`, `TextSystem`,
   `Renderer`, `Platform`), a swap remains limited to one crate backend.
4. `rui` remains the only dependency of an app; apps do not see the backends.

## Quarterly check

Next run: **March 2027**, then every three months (end of March, June, September,
December). Responsible: maintainers of the repository. Result as a short note
in the respective quarterly issue or pull request.

- [ ] Activity of every direct dependency checked: at least two active
      maintainers, release in the last 12 months (crates.io/git repository).
- [ ] Backing entity still present; risk assessment in the table updated.
- [ ] `cargo deny check --all-features --locked` green; advisories and
      license changes reviewed and still no unjustified exceptions needed.
- [ ] Duplicate versions in `deny.toml` checked; superfluous `skip` entries
      removed, new ones justified or eliminated via update.
- [ ] Budget in `scripts/check-dependencies.py` checked: current state versus
      460, increase only with justification and countermeasure.
- [ ] Assignment of external crates to rui crates matches `AGENTS.md` and
      `/reference/architecture`; deviations clarified.
- [ ] Exit plans still realistic, in particular for Linebender crates,
      `accesskit` and `arboard`.
