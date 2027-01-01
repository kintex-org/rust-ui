# Changelog

## [0.7.2](https://github.com/kintex-org/rust-ui/compare/0.7.1...0.7.2) (2027-01-01)


### Bug Fixes

* **docs:** update npm packages with security alerts ([#59](https://github.com/kintex-org/rust-ui/issues/59)) ([ca3a2c7](https://github.com/kintex-org/rust-ui/commit/ca3a2c7d85a93cfdcb8a4ec373d2d62ab6f67761))
* **rui-inspect:** wait for rejected clients without a fixed timeout ([#56](https://github.com/kintex-org/rust-ui/issues/56)) ([4a0f6d1](https://github.com/kintex-org/rust-ui/commit/4a0f6d1a663c496905eb68711969ef9b3d61447e))


### Performance Improvements

* **core:** skip subtrees a hit test cannot reach ([#52](https://github.com/kintex-org/rust-ui/issues/52)) ([658bd93](https://github.com/kintex-org/rust-ui/commit/658bd936c17ff49a9f1f2be139e24510916a2a99))
* **render:** share glyph and layer lists and reuse uploads ([#50](https://github.com/kintex-org/rust-ui/issues/50)) ([dcaffc6](https://github.com/kintex-org/rust-ui/commit/dcaffc6dbd00badae99a8ea7229b2b4ebfd9e543))

## [0.7.1](https://github.com/kintex-org/rust-ui/compare/0.7.0...0.7.1) (2026-12-29)


### Bug Fixes

* **core:** keep large mounts from costing extra frame time ([#47](https://github.com/kintex-org/rust-ui/issues/47)) ([a6d476d](https://github.com/kintex-org/rust-ui/commit/a6d476def294ce7df484c90829726c20f1cce63e))

## [0.7.0](https://github.com/kintex-org/rust-ui/compare/0.6.0...0.7.0) (2026-12-28)


### Features

* **render:** reuse upload memory for streamed opaque images ([#44](https://github.com/kintex-org/rust-ui/issues/44)) ([56ecf51](https://github.com/kintex-org/rust-ui/commit/56ecf51faa269cc8bad7310e3b65775cb5e9f93c))


### Performance Improvements

* **core:** cache text shapings and make structure frames incremental ([#46](https://github.com/kintex-org/rust-ui/issues/46)) ([f9a276b](https://github.com/kintex-org/rust-ui/commit/f9a276ba4279595ed81a4b288f033ba94a76fea4))

## [0.6.0](https://github.com/kintex-org/rust-ui/compare/0.5.0...0.6.0) (2026-12-28)


### ⚠ BREAKING CHANGES

* **core:** Endless keyframe animations without a delay follow a clock shared by the tree instead of starting at zero on mount as in CSS. A late-mounted animate-ping or animate-bounce can begin mid-cycle.

### Bug Fixes

* **app:** present real changes in occluded windows ([#40](https://github.com/kintex-org/rust-ui/issues/40)) ([9100ae5](https://github.com/kintex-org/rust-ui/commit/9100ae54acad49d1fe6e078c22c38619ffd289c1))
* **core:** keep endless animations in step across remounts ([#42](https://github.com/kintex-org/rust-ui/issues/42)) ([c574b30](https://github.com/kintex-org/rust-ui/commit/c574b305f991af24b335698609f9002edd80deef))

## [0.5.0](https://github.com/kintex-org/rust-ui/compare/0.4.2...0.5.0) (2026-12-26)


### ⚠ BREAKING CHANGES

* Easing has a new Spring variant and Spring moved from rui-core to rui-style (re-exported from rui_core::anim). Exhaustive matches on Easing need a new arm.

### Features

* add layout motion with spring easing, layout transitions, shared elements, and exit animations ([#37](https://github.com/kintex-org/rust-ui/issues/37)) ([9d60b81](https://github.com/kintex-org/rust-ui/commit/9d60b8155dc399efd8cfa952f36ca7ce385c336f))

## [0.4.2](https://github.com/kintex-org/rust-ui/compare/0.4.1...0.4.2) (2026-12-25)


### Bug Fixes

* **core:** recompute cursor after hovered node replacement ([#31](https://github.com/kintex-org/rust-ui/issues/31)) ([bc72911](https://github.com/kintex-org/rust-ui/commit/bc7291198fcd4b3c861e152966abbd2c4ee76efc))
* **primitives:** keep tooltips closed on pointer focus and moves ([#34](https://github.com/kintex-org/rust-ui/issues/34)) ([73f3eb4](https://github.com/kintex-org/rust-ui/commit/73f3eb4a810692de99f9ef1ada7db17331781e31))


### Performance Improvements

* reduce CPU usage for small animations in large views ([#35](https://github.com/kintex-org/rust-ui/issues/35)) ([03b3952](https://github.com/kintex-org/rust-ui/commit/03b3952af4d3b90f2f861cc2a5d9f6aeb3fe1e4d))

## [0.4.1](https://github.com/kintex-org/rust-ui/compare/0.4.0...0.4.1) (2026-12-24)


### Bug Fixes

* **core:** fire resize, image cache, and pointer click gaps for 0.4.0 ([#27](https://github.com/kintex-org/rust-ui/issues/27)) ([c8dd111](https://github.com/kintex-org/rust-ui/commit/c8dd11135b9892bc8b8432ece785a37ace317c66))
* **deps:** update dependency better-sqlite3 to v13 ([#11](https://github.com/kintex-org/rust-ui/issues/11)) ([88926f8](https://github.com/kintex-org/rust-ui/commit/88926f8162daa795efa5cd17336d82ce80074517))
* **deps:** update dependency lucide-vue-next to v1 ([#13](https://github.com/kintex-org/rust-ui/issues/13)) ([faffd9a](https://github.com/kintex-org/rust-ui/commit/faffd9a5b1862640987d3391631594837151b748))
* **deps:** update dependency vue-router to v5 ([#14](https://github.com/kintex-org/rust-ui/issues/14)) ([3ebabaa](https://github.com/kintex-org/rust-ui/commit/3ebabaa96db10a52fdceecad5ca6608b977f7593))
* **deps:** update rust crate tray-icon to 0.29 ([#22](https://github.com/kintex-org/rust-ui/issues/22)) ([d2d718e](https://github.com/kintex-org/rust-ui/commit/d2d718edcea581e054256d2335917ee63e4216a9))
* **render:** rasterize minified layers at reduced scale ([#30](https://github.com/kintex-org/rust-ui/issues/30)) ([5f5601f](https://github.com/kintex-org/rust-ui/commit/5f5601f4d715742f1a108a2526353d76ab309853))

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
