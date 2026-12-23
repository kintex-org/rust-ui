# Changelog

## [0.4.0](https://github.com/kintex-org/rust-ui/compare/0.3.0...0.4.0) (2026-12-23)


### ⚠ BREAKING CHANGES

* redraw only what changed and fix rendering, input, and tooling ([#24](https://github.com/kintex-org/rust-ui/issues/24))

### Features

* **apps:** add git-client, notes and system-monitor reference apps ([#20](https://github.com/kintex-org/rust-ui/issues/20)) ([5c9deb3](https://github.com/kintex-org/rust-ui/commit/5c9deb3c559602ec2f0d7575855a8259877afb00))


### Performance Improvements

* redraw only what changed and fix rendering, input, and tooling ([#24](https://github.com/kintex-org/rust-ui/issues/24)) ([32a2b54](https://github.com/kintex-org/rust-ui/commit/32a2b54b461d3d62b2c5f7848ecdfeaa499baaed))

## [0.3.0](https://github.com/kintex-org/rust-ui/compare/0.2.0...0.3.0) (2026-12-23)


### ⚠ BREAKING CHANGES

* **core:** BuildCx::mount_as_child returns the mounted root instead of the patched element. Bind a NodeRef through the ElementPatch to reach the element. Siblings of an as_child element are now shown.

### Bug Fixes

* **core:** fix memory leaks and performance issues in text, render… ([#16](https://github.com/kintex-org/rust-ui/issues/16)) ([10483a1](https://github.com/kintex-org/rust-ui/commit/10483a167ccf3654eaac2b2ff4fa75d224f25fbb))

## [0.2.0](https://github.com/kintex-org/rust-ui/compare/0.1.0...0.2.0) (2026-12-20)


### ⚠ BREAKING CHANGES

* **registry:** ToastKind has three more variants and ToastData can no longer be built as a struct literal. A copied toast component has to handle the new kinds in its icon match.

### Bug Fixes

* **registry:** add components and text selection across the rui stack ([#9](https://github.com/kintex-org/rust-ui/issues/9)) ([275e4c2](https://github.com/kintex-org/rust-ui/commit/275e4c2705f6cfe57ff10978b63e08ff283c5b3e))

## 0.1.0 (2026-12-18)


### Features

* init ([c2d3790](https://github.com/kintex-org/rust-ui/commit/c2d379026b4a3866e289e141cef49369f98e53a8))
