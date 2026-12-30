---
title: "Architecture and Contracts (M0)"
order: 6
---

# Architecture and Contracts (M0)

This document describes the layers, the ten contracts from the M0 brief, the
task names and the planned macro syntax along with its expansion. The contracts are
implemented as real code with rustdoc in the crates; **if this document and the
contract code disagree, the contract code wins** (signatures, types, doc tests). Stubs
not yet implemented are listed at the end under [M0 status](#m0-status-and-stubs) and
[deviations](#deviations-and-decisions).

## Layers and Dependencies

```text
rui (facade, re-exports everything, wires up backends)
├── rui-core ────── rui-style
├── rui-template ── syn, quote, proc-macro2 (optional via feature `hot-reload`)
├── rui-macros ──── rui-style, rui-template, syn, quote, proc-macro2
├── rui-layout ──── rui-core, rui-style, taffy
├── rui-text ────── rui-core, rui-style, parley, fontique, skrifa, tiny-skia
├── rui-render ──── rui-core, rui-style, wgpu, tiny-skia, resvg, kurbo, raw-window-handle
├── rui-platform ── rui-core, rui-style, winit, accesskit, accesskit_winit,
│                   arboard, muda, tray-icon, raw-window-handle, objc2,
│                   objc2-app-kit, objc2-foundation, block2, windows, zbus,
│                   smithay-client-toolkit, png
├── rui-primitives ─ rui-core, rui-style
├── rui-inspect ─── rui-core, serde, serde_json, getrandom
├── rui-test ────── rui-core, rui-layout, rui-text, rui-render, serde
└── rui-icons ───── (no dependencies; optional via feature `icons`)
cargo-rui ───────── rui-style, serde, toml, getrandom
```

Rules:

- `rui-style` knows no other rui crate; its only external dependency is `toml`
  (theme loading, documented exception).
- `rui-core` knows neither wgpu, winit, parley, taffy nor accesskit; it defines only
  contracts (traits) and platform-neutral types.
- `rui-template` holds the shared `view!` parser and the template comparison;
  it knows no other rui crate.
- `rui` depends on `rui-template` only with the `hot-reload` feature (patch conversion
  for the application side). Without the feature, `rui` does not build `rui-template` as
  a normal dependency; `syn` then comes solely via `rui-macros` (proc macro).
- `rui` depends on `rui-icons` only with the `icons` feature and re-exports it as
  `rui::icons`. It is a facade feature because the crates are not on crates.io, so
  registry items cannot request them as crates. `rui-icons` has no dependencies; the
  only other crate that knows it is `rui-render`, as a dev-dependency for the test that
  rasterizes every icon.
- Every external crate knows exactly one rui crate. Exceptions: `raw-window-handle`,
  `serde`, `toml`, `tiny-skia` (in `rui-render` and `rui-text`), `syn`, `quote`,
  `proc-macro2` (in `rui-macros` and `rui-template`), `getrandom` (in `rui-inspect`
  and `cargo-rui`, for session tokens).
- Only `rui-platform` knows operating system crates; only `rui-render` knows wgpu.
- `rui` is an app's only dependency and wires the implementations in
  `rui::backend`.
- Macro expansions always use paths under `::rui::__rt::…` (contract 10).
- The workspace includes `apps/*` and `fixtures/*` as members; a new folder there is
  picked up without changing the root `Cargo.toml`. The packages under `bench/` are
  listed one by one, because `bench/tauri-react` has its own workspace. `registry/`
  stays outside via `exclude`.
- `repository` in the root `Cargo.toml` is matched against `git remote get-url origin`
  (`https://github.com/kintex-org/rust-ui.git`).

## Task Names

Stubs with `todo!()` and the status table name tasks, not milestones. The
names are:

| Task | Scope |
| --- | --- |
| `style-engine` | `parse_class`, theme loading, suggestion logic, style resolution |
| `reactive` | `signal`/`memo`/`effect`, `spawn_local`/`resource` executor, effect fine-tuning |
| `core-tree` | frame pipeline (layout/paint/animation), hit test, capture/bubble, hot reload |
| `macros` | `view!` parser/expansion, `variants!` generator, `#[component]` props, `#[story]` |
| `layout` | `TaffyLayoutEngine` (style mapping, `compute`, `mark_dirty`, `mark_measured`) |
| `text-system` | `ParleyTextSystem` (fonts, shaping, layout, glyph rasterization) |
| `render-core` | `WgpuRenderer` (device, pipelines, capture, `window_closed`) |
| `platform-window` | windows, event loop contract (`AppHandler`), input translation, clipboard, IME, dialogs, window commands, waker |
| `text-input` | `TextEditor` implementation behind `create_editor` |
| `platform-native` | menus/tray, accessibility adapter (`update_access`), primary selection |
| `gate-m0` | acceptance of the M0 foundation across all crates |

## Contract 1 — Style System (`rui-style`)

Colors are sRGB with `f32` channels and not premultiplied: `Rgba` with `Rgba::new(r,
g, b, a)` and constants like `Rgba::BLACK`. `ThemeColor` carries one value each for light and
dark (`ThemeColor::same(color)` for both modes). Lengths are `Length { Px(f32),
Rem(f32), Percent(f32), Auto, MinContent, MaxContent, FitContent }` with the helpers `px`,
`rem`, `percent`, `auto`, `is_intrinsic()` and `resolve(rem_px, percent_base) ->
Option<f32>` (intrinsic values and `Auto` yield `None`; `resolve_rem` resolves only `Rem`).

`Prop` has one variant per field of `ComputedStyle`; each variant sets exactly one
field. `Condition` is composable: `Always`, `Hover`, `Focus`, `FocusVisible`, `Active`,
`Disabled`, `Dark`, `GroupHover`, `MotionReduce`, `MinWidth(f32)`, `Data { key, value }`
for `data-[key=value]:` and `All(&'static [Condition])` as a conjunction (stacked
prefixes like `dark:hover:`). `Breakpoint` (`sm`, `md`, `lg`, `xl`, `2xl`) remains as a
theme helper with `min_width()`/`from_prefix`; conditions store the
resolved pixel value in `MinWidth(f32)` so that a theme can change breakpoints.

`StyleDecl { condition, prop }` is a declaration; `Class { decls:
Cow<'static, [StyleDecl]>, source: Cow<'static, str>, group: bool }` is a class.
`Class::EMPTY`, `Class::from_static(source, decls)`, `StyleDecl::new(condition, prop)`
and `Class::with_group()` are `const fn` so that macros can produce static constants.
`group` marks `group-hover` triggers; `merge` ORs the flag:

```rust
use rui_style::{Class, Condition, Display, Prop, ResolveCx, States, StyleDecl, resolve};

const FLEX: Class = Class::from_static(
    "flex",
    &[StyleDecl::new(Condition::Always, Prop::Display(Display::Flex))],
);
const HOVER: Class = Class::from_static(
    "hover:opacity-80",
    &[StyleDecl::new(Condition::Hover, Prop::Opacity(0.8))],
);

let cx = ResolveCx {
    states: States { hover: true, ..States::default() },
    ..ResolveCx::default()
};
let style = resolve(&[&FLEX, &HOVER], &cx, &Default::default());
assert_eq!(style.display, Display::Flex);
assert_eq!(style.opacity, 0.8);
```

Split fields (one field per class so that utility classes do not overwrite each
other):

- `Transform` has the variants `TranslateX(Length)`, `TranslateY(Length)`,
  `ScaleX(f32)`, `ScaleY(f32)` and `Rotate(f32)`; `Prop::Transform(&'static [Transform])`
  collects the operations.
- Gradients: `GradientDirection(GradientDirection)` (eight directions plus
  `angle_deg()`), `GradientFrom/FromPosition/Via/ViaPosition/To/ToPosition` with
  `ThemeColor` or `f32`; `LinearGradient` is the resolved type
  (`new(direction, from, to)`, `with_via`, `with_positions`);
  `ComputedStyle::background_gradient()` builds it from the fields.
- `Transition` consists of `properties: TransitionProperties` (bitflags `NONE`,
  `COLOR`, `OPACITY`, `TRANSFORM`, `SHADOW` with `union`/`contains`/`is_empty`/`BitOr`),
  `duration_ms`, `delay_ms` and `easing: Easing` (`new`, `with_properties`).
  `ComputedStyle::transition` is no longer an `Option`. Non-empty
  `TransitionProperties` implicitly set 150 ms and
  `cubic-bezier(0.4, 0, 0.2, 1)` in `resolve()`, provided no explicit `TransitionDuration` or
  `TransitionEasing` declaration matches; explicit values win regardless of
  order. `transition-[…]` parses property lists (`color`/`background-color`/
  `border-color`, `opacity`, `box-shadow`, `transform`/`translate`/`scale`/`rotate`,
  `all`).
- Shadows: `Shadow.color` is `ThemeColor`, `Prop::Shadow(&'static [Shadow])` carries
  multiple shadows, `Theme::get_shadow` yields `Option<&'static [Shadow]>`;
  `ComputedStyle::shadows` is `Vec<ResolvedShadow>` with resolved `Rgba`.
- Grid and areas: `GridTemplate::Tracks(&'static [GridTrack])` with `GridTrack`
  (`length/px/fr/auto/min_content/max_content/min_max`) and `GridTrackSize`; props
  `GridRows`, `GridRowSpan`, `GridColumnStart/End`, `GridRowStart/End`,
  `GridAutoFlow`, `AlignContent`, `JustifyItems`, `JustifySelf`, `Order`, `SpaceX`,
  `SpaceY` (evaluated by `rui-layout`) as well as `ObjectFit`. `ComputedStyle` carries all
  resolved fields (incl. `align_content`, `justify_items`, `justify_self`, `order`,
  `space_x`, `space_y`, `grid_rows`, `grid_row_span`, `grid_column_start/end`,
  `grid_row_start/end`, `grid_auto_flow`, `object_fit`). `ObjectFit` is a single
  type in `rui-style` and is re-exported by `rui_core::scene`.

Further fields and rules:

- `ComputedStyle::inherit_from(parent)` copies only inheritable fields (typography,
  foreground, cursor, text selection); `text_overflow` and `line_clamp` are not
  inherited. `has_own_foreground` says whether the element sets its text color itself;
  the value alone does not reveal that, because own and inherited colors can be equal.
  `has_own_user_select` says the same for `user_select`.
- `LineHeight` has the variant `Rem(f32)`; `resolve()` converts it with
  `ResolveCx.rem_px` into `Px`. `Prop::LetterSpacingEm(f32)` carries em values and is
  multiplied by the element's final `font_size` after all props;
  `Prop::LetterSpacing(f32)` remains logical pixels. Percentage font sizes refer to
  the inherited parent size.
- Line height declarations use three `Prop` variants: `Prop::LineHeight` sets
  the line height directly (the `text-<size>/<line-height>` slash form),
  `Prop::ExplicitLineHeight` carries a `leading-*` utility, and
  `Prop::ImpliedLineHeight` carries the line height implied by a `text-*` size
  token. An `ImpliedLineHeight` resolves to the last matching
  `ExplicitLineHeight` value when a `leading-*` matches, and to its own value
  otherwise, so `leading-none md:text-sm` keeps `leading-none` at the
  breakpoint while `text-sm/6 md:text-lg` resolves to the `lg` line height.
- The window root is resolved in `frame_root_inner` with
  `line_height = LineHeight::Multiplier(1.5)` as the inherited starting value
  (Tailwind preflight): text without its own `text-*` or `leading-*` class inherits the
  multiplier 1.5 (with the default font size of 16 px, i.e. 24 px line height);
  `text-*` tokens and `leading-*` override it.
- Widths, offsets and blur carry `Length` instead of `f32`: `BorderTopWidth`,
  `BorderRightWidth`, `BorderBottomWidth`, `BorderLeftWidth`, `OutlineWidth`,
  `OutlineOffset`, `RingWidth`, `RingOffset`, `Blur`, `BackdropBlur`. `resolve()` resolves
  `Rem` with `rem_px`.
- `border`, `ring` and `outline` use `currentColor`: if explicit
  `BorderColor`/`RingColor`/`OutlineColor` declarations are missing, `resolve()` inserts the
  element's final `foreground` (regardless of order).
  `ComputedStyle::default()` uses `Rgba::BLACK` as the border/ring/outline color;
  explicit colors including `transparent` are preserved.
- `ResolveCx<'a>` bundles `states: States`, `attributes: &'a [(&'a str, &'a str)]`,
  `window_width`, `dark`, `rem_px` and `reduced_motion`.
- `resolve(&[&Class], &ResolveCx, &ComputedStyle) -> ComputedStyle` sorts all
  matching declarations by a collision-free, ordered variant sequence
  (base < `group-hover` < `hover` < `focus` < `focus-visible` < `active` <
  `disabled` < `data-[…]` < `motion-reduce` < breakpoints ascending < `dark`;
  stacked variants compare the highest variant first, then the next) and
  then applies them in that order; on a tie, the later
  declaration or class wins. `Rem` lengths are resolved to `Px`; `Percent`, `Auto`
  and intrinsic lengths remain symbolic. Colors are chosen from
  `ThemeColor` based on `dark`.
- `Theme` holds the default tokens and getters (`get_color`, `get_spacing`,
  `get_radius`, `get_font`, `get_text`, `get_shadow`, `get_breakpoint`, `get_ease`,
  `get_animate`, `get_keyframes`) as well as `keyframes: BTreeMap<String,
  ThemeKeyframes>` with static stops (`opacity`, transform, color fields, shadows,
  easing). `Theme::from_toml`/`Theme::from_toml_file` load `theme.toml`
  (namespaces color incl. `[color.dark]`, spacing, radius, font, text, shadow,
  breakpoint, ease, animate, keyframes) over the defaults. `import_css_theme` yields
  `ThemeImport { theme, warnings: Vec<ThemeWarning> }` and reads `@theme`, `:root`,
  global dark selectors (`.dark`, `:root.dark`, `:root[data-theme="dark"]`,
  `html.dark`), blocks inside `@layer` as well as `@keyframes` inside
  `@theme`; bare HSL triples are read like `hsl(...)`. Entries that cannot be
  represented are reported as `ThemeWarning { name, reason }`; structural
  syntax errors and unknown keyframe properties remain `ThemeError`.
- `parse_class(&str, &Theme) -> Result<Class, Vec<Diagnostic>>` parses runtime strings
  (registry preview, hot reload) against the utility table and the theme. Variants
  are stacked; arbitrary values and token references are resolved. `transition-[…]`
  accepts property lists; side-specific border colors and `ring-offset-<color>`
  yield RUI1004 with a clear reason and suggestion. On errors the parser returns
  all diagnoses as `Diagnostic { code, message, suggestion, span }` with byte span
  and edit-distance suggestion. `utility_catalog()` yields the machine-readable list
  of supported utilities (`UtilityInfo`).
- Additional `Prop` variants for resetting optional fields:
  `ClearAspectRatio`, `ClearLineClamp`, `ClearAnimation`, `ClearGradient`,
  `ClearGridColumnStart/End`, `ClearGridRowStart/End`; also added are
  `Prop::LetterSpacingEm`, `Prop::ExplicitLineHeight` (`leading-*`) and
  `Prop::ImpliedLineHeight` (`text-*` token line height, yields to the last
  matching `ExplicitLineHeight`),
  `Prop::AnimationWithKeyframes` (carries theme keyframes
  for macro and runtime classes) and the `Length` payloads of the width, offset
  and blur props. `ComputedStyle::animation_keyframes` holds the theme keyframes
  belonging to the animation descriptor. `ComputedStyle` keeps all
  field names and variants; only the default colors for border, ring and outline
  are `Rgba::BLACK` (currentColor).
- Parser deviations from Tailwind v4 are in `/reference/tailwind-differences`.
- Error codes: RUI1001–RUI1005 in `/reference/error-codes`.

## Contract 2 — Geometry (`rui_core::geom`)

All values are logical pixels (`f32`): `Point { x, y }`, `Size { width, height }`,
`Insets { top, right, bottom, left }`, `Corners { top_left, top_right, bottom_right,
bottom_left }`, `Rect` (`new`, `from_origin_size`, `from_min_max`,
`left/top/right/bottom`, `center`, `contains`, `inset`, `translate`) and `Affine`
(`translate`, `scale`, `rotate`, `transform_point`, `then`).

## Contract 3 — Reactivity (`rui_core::reactive`)

Fine-grained signals with a thread-local runtime:

- `signal(T) -> Signal<T>` is a `Copy` handle with `get`, `get_untracked`, `with`,
  `with_untracked`, `set`, `update`.
- `memo(|| …) -> Memo<T>` caches a derived value (`get`, `with`).
- `effect(|| …) -> Effect` runs once and again on changes of signals read;
  cleanups via `on_cleanup`; `Effect::dispose` ends the effect. Schedules are bundled with
  `batch(|| …)`; effects run **synchronously after the outermost `batch`**.
  `flush_effects()` is public and runs pending effects immediately.
  `UiTree::handle_event` runs every event dispatch in a `batch`.
  `untrack(|| …)` reads without a dependency.
- Memos and effects belong to the creation owner and each run in their own
  run owner, which is disposed before every recomputation or repeated effect run.
  `use_context` sees the context of the creation site; signals, effects
  and `on_cleanup` created in the body belong to the run owner.
- `resource(|| async …) -> Resource<T>` with `ResourceState<T>`, `state`, `get`,
  `is_loading`; `spawn_local` starts a local future. Signal reads while polling
  without an observed effect/memo do not count as dependencies.
- The executor needs no tokio: `register_platform_waker` takes the platform waker
  (it is woken immediately if tasks are already waiting or on remote updates), `run_ready_tasks`
  applies remote updates and polls due tasks. The platform calls `run_ready_tasks` in
  `AppHandler::wakeup`. `SignalSender<T>` (`set`, `update`) brings values from foreign
  threads or runtimes into a signal; values for disposed signals are discarded.
- `Store` (`signals()`), `store_field` and `store_field_opaque` form the runtime side
  for `#[derive(Store)]`: one named signal per field along with a debug value for inspect `state`.
- `Owner` manages lifetime and context: `Owner::new`, `child`, `current`, `try_current`,
  `with`, `dispose`; `provide_context` and `use_context::<T>()` pass values through the
  tree. Dropping the last `Owner` handle disposes the scope just like
  `dispose()`.
- `Prop<T>` is `Value(T)`, `Signal`, `Memo` or `Closure` (constructors `value`,
  `signal`, `memo`, `closure`, plus `get`); `Callback<A = ()>` encapsulates an event handler
  (`new`, `call`, `from_fn`, `invoke`).

Property binding (`IntoProp`):

```rust
pub trait IntoProp<T, Marker> {
    fn into_prop(self) -> Prop<T>;
}
```

Implementations with their own marker types (they prevent overlap with `From<T>`):
`ValueTag` for every `'static` value, `SignalTag` for `Signal<T>`, `MemoTag` for
`Memo<T>`, `PropTag` for `Prop<T>`, `ClosureTag` for `Fn() -> T`, `StrTag` for
`&'static str` into `String`. `ImageSrcTag` converts `&'static str`, `String`,
`Arc<str>`, `Image`, `Arc<Image>`, `Arc<[u8]>`, `EncodedImage`, and string
signals/memos/props into `ImageSrc`; `ImageClosureTag` does the same for closures
returning a string.
For attributes, `AttrValue` (`&'static str`,
`String`, `bool`: `true` → `Some("true")`, `false` → `None`) is added with `AttrTag`,
`AttrSignalTag`, `AttrMemoTag` and `AttrClosureTag`.

`IntoCallback<A, Marker>` (markers `CallbackTag`, `FnArgTag`, `FnZeroTag`) turns
`Callback<A>`, `Fn(A)` and `Fn()` into a `Callback<A>`.

## Contract 4 — View and Element Tree (`rui_core::view`, `rui_core::tree`)

```rust
pub trait View: 'static {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId;
}
```

- `AnyView::new(view)` erases the type; `Children` collects children (`new`, `child`,
  `push`, `len`, `is_empty`) and mounts as a `Fragment`. `Fragment`, `ComponentView`,
  `For`, `Show`, `Option<V>`, `Vec<V>` and `Fn() -> V` mount as
  `NodeKind::Fragment` nodes that pass layout and paint through transparently.
- `View` is implemented for `AnyView`, `Children`, `Fragment`, `()`, `String`,
  `&'static str`, `Signal<String>`, `Memo<String>`, `Option<V>`, `Vec<V>`,
  `Fn() -> V` (dynamic content in the fragment) as well as `For`, `Show` and
  `ComponentView`. Strings, `Signal<String>` and `Memo<String>` are mounted as text nodes.
- Builders: `div()`, `text(IntoProp<String>)`,
  `img(IntoProp<ImageSrc>, alt)`, `svg(IntoProp<String>)` yield an `Element`.
  `ImageSrc` is a path/inline SVG string, decoded RGBA (`Image` or `Arc<Image>`,
  including clipboard images), or encoded image bytes (`Arc<[u8]>`,
  `EncodedImage`); `From` conversions and existing string/reactive string callers
  keep compiling. `Image::new_opaque` marks pixels the creator promises are
  fully opaque, so the renderer uploads them without a copy or premultiply
  pass; `Image::new` keeps the alpha path. Content identity is computed
  once for bytes (content hash) and is pointer-based for RGBA, so repeated
  frames do not hash pixels. Methods: `class(IntoProp<Class>)`,
  `class_if(IntoProp<bool>, IntoProp<Class>)`, `style` (`InlineStyle` closure),
  `attr(name, IntoProp<Option<String>>)`, `role`, `label(IntoProp<String>)`,
  `test_id`, `on(Event, handler)`, `child`, `children`, `node_ref(NodeRef)`,
  `source_location(SourceLocation)`. `ElementPatch` offers the same reactive
  class, attribute and label bindings.
- `rich_text()` yields an `Element` backed by `NodeKind::RichText`; `<rich_text>`
  in `view!` expands to it, and the facade, prelude and `__rt` export it. `<p>`
  remains a `div` with role `Paragraph`. The children of a rich text node are real
  nodes in the same tree: text nodes and inline element nodes (`div()`, `<a>`,
  `<span>`-like elements, including nested elements) with their normal classes,
  roles, labels, handlers, `node_ref`, `tabindex`, attributes and reactive
  fragments (`For`/`Show`, `Option`, `Vec`, `Fn() -> V`). Their computed styles,
  hover/focus/active state and events are resolved by the regular tree and style
  pipeline, but they do not get layout boxes: the rich text node measures the
  flattened inline content as one paragraph and paints it as one block. Block-only
  styles on inline children (width, height, flex/grid, margins, display kinds,
  vertical padding and transforms) are ignored; `display: none` still hides the
  child and its subtree, as does `keep_alive_hidden`/`presence_exiting`.
- `attr` takes `&'static str`/`String`/`bool` directly (`false` removes the
  attribute), also `Option<String>`, signals, memos and closures. `None` removes
  the attribute upon evaluation.
- `Node` stores `ClassBinding { class: Prop<Class>, condition: Option<Prop<bool>> }`,
  `AttributeBinding { name, value: Prop<Option<String>> }` and `label:
  Option<Prop<String>>`; `classes()`, `attributes()` and `label()` evaluate the bindings
  on every call (returned as owned `Vec`/`Option<String>`).
- `NodeRef::new()` is bound at mount time and yields `id()`/`is_bound()` as well as
  `focus()`, `blur()`, `bounds()`, `scroll_into_view()` and `document_order(&other)`
  via a TreeHandle. `document_order` compares the document order of two
  nodes within the same root based on the order that `publish_bounds` writes
  into the shared tree state per frame (like `bounds`: before the first frame
  `None`; indices start per root). Composite widgets use this to navigate in
  document order, even when `For` moves nodes without a remount.
  `SourceLocation::new(file, line, column)` records the source location.
- `Node` offers getters for `id`, `parent`, `children`, `kind`, `classes`,
  `inline_style`, `attributes`, `role`, `label`, `test_id`, `source_location` and
  `computed_style`.
- `BuildCx`: `new(tree)`, `create_node(kind)`, `append_child`, `set_children`,
  `find_first_element`, `apply_patch`, `mount_as_child`, `bind_node_ref`, `handle()`.
- `as_child`: a child is mounted and an `ElementPatch` is applied to the first real
  element; fragments are skipped (`find_first_element`). `mount_as_child` returns
  the mounted root, so siblings of that element stay in the tree; the element
  itself is reachable through the patch's `node_ref`.

Reactive tree access without `&mut UiTree`:

```rust
pub struct DirtyFlags; // NONE, STYLE, LAYOUT, PAINT, ACCESS, CHILDREN
impl DirtyFlags {
    pub const fn union(self, other: Self) -> Self;
    pub const fn contains(self, other: Self) -> bool;
    pub const fn is_empty(self) -> bool;
}

#[derive(Clone, Debug, Default)]
pub struct TreeHandle { /* weak reference to the shared queue */ }

impl TreeHandle {
    pub fn invalidate(&self, node: NodeId, flags: DirtyFlags);
    pub fn request_focus(&self, node: NodeId, visible: bool);
    pub fn blur(&self);
    pub fn scroll_into_view(&self, node: NodeId);
    pub fn scroll_to(&self, node: NodeId, offset: Point);
    pub fn scroll_metrics(&self, node: NodeId) -> Signal<ScrollMetrics>;
    pub fn size_signal(&self, node: NodeId) -> Signal<Size>;
    pub fn is_scroll_locked(&self) -> bool;
    pub fn bounds(&self, node: NodeId) -> Option<Rect>;
    pub fn request_frame(&self);
}
```

- `UiTree::handle()` yields a `TreeHandle`; `BuildCx::handle()` and `NodeRef`
  use the same access.
- `UiTree::frame` works off the queue at the beginning (apply focus/blur,
  consume invalidations and scroll requests) and then writes a
  bounds snapshot of the last frame (`Option<Rect>`; in M0 `Rect::ZERO` for live
  nodes, `None` before the first frame).
- `request_focus(node, visible)` and `blur()` are applied via the regular focus change;
  they dispatch `Focus`/`Blur` handlers like pointer or tab focus.
- `UiTree::needs_frame()` reports pending frame work (requests, dirty nodes,
  `force_frame`); `UiTree::set_frame_request_callback(Rc<dyn Fn()>)` wakes the
  event loop once on the transition from idle to requested, after releasing the
  shared queue.

Components and context:

```rust
pub fn component<V: View>(
    name: &'static str,
    location: SourceLocation,
    body: impl FnOnce() -> V + 'static,
) -> ComponentView;
```

- The body runs only in `mount`, in its own child owner of the current
  owner. Children are mounted within this owner; this is how
  `use_context` in a child finds values that the parent component provided via `provide_context`.
- Every fragment and component node has its own owner (`Node.owner`).
  `remove_subtree` disposes the owner (cleanups run), `mount_view` disposes the
  owners of the previous tree. `ComponentView` carries the name for diagnostics and the
  `SourceLocation` on the fragment node.
- `For::new(each, key, children)` (`each: IntoProp<Vec<T>>`, `key: Fn(&T) -> K`,
  `children: Fn(&T) -> V`) and `Show::new(when, children, fallback)` (`when:
  IntoProp<bool>`, both branches as `FnMut`, only the chosen one runs) mount as a
  fragment with their own owner. `For` reconciles by key; a changed item with an
  unchanged key does not rebuild its row (signals in the item are read), and
  returned keys discard still-pending changes. Each `For` row mounts in its own
  child owner of the list owner, stored with the entry: removing a row disposes
  that owner after the subtree removal (cleanups run exactly once, effects stop,
  shortcuts unregister), reused rows keep their owner, and disposing the list
  disposes every row owner — the same per-branch owner model `Show` uses.
  Reactive values a row closure creates are released with the row, so a handle
  kept beyond its row's lifetime must use the `try_` accessors. `Show` rebuilds
  only on an actual change of the bool value (true -> false -> true before the
  frame keeps the subtree) and evaluates the branch closures untracked.
  `Switch::new(value)` with `.case(key, closure)` per case and optional
  `.fallback(closure)` is the multi-branch counterpart to `Show`: `value` is an
  `IntoProp<K>` with `K: PartialEq + Clone + 'static` (typically an enum), exactly
  one branch is mounted; a switch disposes the old subtree along with its owner and
  mounts the new one in the next child update via `queue_child_update`; an
  unchanged key and A -> B -> A before the frame keep the subtree; the
  case closures are `FnMut` and run untracked. Without a fallback, a non-matching
  key mounts nothing. `Switch` is builder-only; `view!` has no
  `<Switch>` element. With `.keep_alive()`, inactive branches stay mounted
  and hide via the node flag `keep_alive_hidden`, which
  `resolve_style_tree` passes through top-down and resolves to `display: none` on every node of the
  subtree; they are thus excluded from layout, paint,
  hit test, focus traversal and the accessibility tree, while
  owners, effects, editors and scroll offsets are preserved
  (`clamp_scroll_offset` skips hidden keep-alive nodes so that
  the offset is not clamped to the collapsed content size).
  Branches are built lazily on first activation; a return shows
  the existing subtree without rebuilding. On a branch switch, focus
  moves into the new branch if it was in the old branch or on nothing
  — first focusable element in document order, preferably with an
  `autofocus` attribute; with keep-alive, the branch's most recently focused element
  is restored; `.focus_on_change(false)` disables the
  focus change. The container of the activated branch receives a polite
  `aria-live` attribute (if none is present) so that screen readers
  announce the change. Focus application runs via
  `TreeShared.branch_focus_requests`, which the frame pipeline processes after
  style resolution in `process_branch_focus_requests`, so that
  freshly revealed branches already have current styles.

Events and platform services in `EventCtx`:

- `EventCtx::clipboard() -> Rc<dyn Clipboard>`, `focus(NodeId)`,
  `capture_pointer()`, `release_pointer()`, `window_command(WindowCommand)` and
  `now() -> Instant` (the timestamp from `handle_event_at`, for time windows like
  typeahead).
- `prevent_default()` sets a flag in the shared `EventActions` queue;
  `is_default_prevented()` reads this shared flag in addition to its own, so that
  handlers further up in the bubble chain recognize that a descendant has consumed
  the event.
- `UiTree` owns an `Rc<dyn Clipboard>` (default `MemoryClipboard`) with
  `clipboard()`/`set_clipboard()`, collects `take_window_commands()` and performs
  `pointer_capture()`. Actions from handlers are applied after dispatch;
  `focus` sets programmatic focus (`focus-visible` after the last input)
  via the same focus change including `Focus`/`Blur` dispatch.

```rust
use rui_core::access::AccessRole;
use rui_core::events::Event;
use rui_core::tree::UiTree;
use rui_core::view::{Children, div, text};

let children = Children::new().child(text("Hello")).child(text("World"));
let mut tree = UiTree::new();
let root = tree.mount_view(
    div()
        .attr("data-state", "open")
        .role(AccessRole::Button)
        .label("Save")
        .test_id("save")
        .on(Event::Click, |ctx| {
            ctx.stop_propagation();
        })
        .child(children),
);
assert!(tree.node(root).is_some());
```

## Contract 5 — Layout (`rui_core::traits::LayoutEngine`)

```rust
pub enum AvailableSpace {
    Definite(f32),
    MinContent,
    MaxContent,
}

pub struct MeasureInput {
    pub node: LayoutId,
    pub available_width: AvailableSpace,
    pub available_height: AvailableSpace,
}

pub struct NodeLayout {
    pub rect: Rect,
    pub content_size: Size,
    pub padding: Insets,
    pub border: Insets,
}

pub trait LayoutEngine {
    fn create_node(&mut self, style: &ComputedStyle) -> LayoutId;
    fn update_node(&mut self, id: LayoutId, style: &ComputedStyle);
    fn remove_node(&mut self, id: LayoutId);
    fn set_children(&mut self, parent: LayoutId, children: &[LayoutId]);
    fn mark_dirty(&mut self, id: LayoutId);
    fn mark_measured(&mut self, id: LayoutId, measured: bool);
    fn compute(
        &mut self,
        root: LayoutId,
        available: Size,
        scale: f32,
        measure: &mut dyn FnMut(MeasureInput) -> Size,
    ) -> LayoutOutput;
}
```

`compute` rounds to device pixels with `scale` and calls `measure` for measured nodes
(`mark_measured(id, true)`) with available space per axis (`AvailableSpace`);
`mark_dirty(id)` marks a node when only its measured content has changed.
`LayoutOutput { root_size, nodes }` contains `NodeLayout` relative to the respective
parent node (root relative to the window); `nodes` is a
`rui_core::hash::FastMap`. `NodeLayout::new(rect)` sets
`content_size = rect.size` and padding/border to zero; `with_parts(rect,
content_size, padding, border)` sets all parts. `rui-layout` implements the
contract with `TaffyLayoutEngine`; approximations and boundary conditions are in the
crate docs.

`AvailableSpace::resolve` yields `Definite(v) -> Some(v)`, `MinContent ->
Some(0.0)` and `MaxContent -> None`. A text backend measures `Some(0.0)` as the
min-content width (longest unbreakable word, no word break, no ellipsis), so that
min and max content differ and text can shrink in flex lines.

## Contract 6 — Text (`rui_core::traits::TextSystem`, `TextLayout`, `TextEditor`)

- `TextSystem`: `register_font(name, data) -> Result<FontId, TextError>`,
  `layout(&[TextSpan], &ParagraphStyle, max_width: Option<f32>, scale: f32) ->
  Result<Rc<dyn TextLayout>, TextError>` (cacheable), `rasterize_glyph(&
  GlyphRasterRequest<'_>) -> Option<GlyphBitmap>` and `create_editor() ->
  Box<dyn TextEditor>`. A default method `layout_with_inline_padding(&[TextSpan],
  &[InlineSpanPadding], &ParagraphStyle, max_width, scale)` extends the same
  shaping path with per-span horizontal inline padding (`left`/`right` in logical
  pixels, `InlineSpanPadding` in `rui_core::traits`); its default ignores the
  padding and calls `layout`, so existing stubs compile. `rui-text` inserts
  zero-height inline boxes at the padded span boundaries so the padding takes part
  in line breaking, and excludes the internal padding markers from `text()` and
  all byte indices. Layout caches key on the span text, typography, padding,
  paragraph settings and width, but not on color: a color-only change must reuse
  the shaped layout and only repaints.
- `FontId` identifies a font instance from blob, face index, normalized
  axis coordinates and synthesis (slant, artificial bold); the ID remains stable across
  `register_font` and cache hits.
- `GlyphRasterRequest<'a>`: `font`, `size_px` (physical pixels after scaling),
  `glyph_id: u32`, `subpixel_x`, `synthetic_oblique: Option<f32>` and `variations:
  &'a [(u32, f32)]` for variable axes. The backend decides between grayscale
  and color bitmap and reports the choice in `GlyphBitmap.format`. `rasterize_glyph` uses
  the instance stored in `FontId`; non-empty `variations` override the
  stored axes, `synthetic_oblique: Some(_)` overrides the stored
  slant. Artificial bold draws an additionally horizontally shifted contour.
- `GlyphBitmap.format`: `Grayscale` is an 8-bit coverage mask (row by row);
  `Color` is straight-alpha RGBA8 from the backend; the renderer premultiplies
  color bitmaps when caching them in the atlas and the color shader blends them
  directly. COLR layers are composited with their own pixmap and
  matching blend mode; palette index `0xFFFF` (foreground color) is drawn
  as black times alpha for lack of a color in the contract.
- `TextLayout`: `size()`, `glyph_runs()`, `hit_test(Point)`, `caret_rect(byte_index,
  Affinity)`, `selection_rects(Range<usize>)`, `lines() -> &[LineMetrics]`,
  `decorations() -> Vec<TextDecorationLine>`, `text() -> &str` and
  `span_ranges() -> &[Range<usize>]`; `text()` returns the laid-out text after
  whitespace processing, and `span_ranges()` returns one laid-out byte range per
  input span (empty ranges for spans dropped by whitespace collapsing or
  truncation; the ellipsis extends the range of the span whose style it uses;
  the returned slice has the input span count). Both new methods have defaults
  (`""` and `&[]`) so that stubs keep compiling. `span_rects() -> Vec<Vec<Rect>>`
  returns the selection rectangles of every span; the default calls
  `selection_rects` per span, Parley walks the lines once. `word_range(Point) ->
  Option<Range<usize>>` returns the word at a point; the default splits by character
  class, Parley by Unicode words. `LineMetrics { range, baseline, height }`
  describes a visible line. `TextDecorationLine { rect, color }` describes
  an underline or strikethrough per visible line and run in
  layout-local logical pixels; the thickness is at least 1 px, the backend reports
  the span color. The default implementation of `decorations()` yields an empty
  Vec. The paint step outputs each line as a filled quad in the same layer as the
  glyph runs, with the same origin as the glyphs (border plus padding,
  including scroll offset if applicable) and the same clip as well as the same opacity;
  the fill uses `style.foreground` like the glyphs, not the cached
  `TextDecorationLine.color`. Since `TextDecorationLine` carries no kind, all
  decorations are drawn after the glyphs; underlines therefore cannot be
  sorted beneath the glyphs. For rich text the paint step resolves every glyph
  run's color and every decoration's color from the source text node's current
  foreground at paint time, so multi-color runs share one shaped layout and color
  changes (including light/dark switches) do not reshape.
- Byte indices (`hit_test`, `caret_rect`, `selection_rects`, `lines()` and
  `PositionedGlyph.cluster`) refer to the processed text: for `Normal`,
  `NoWrap` and `PreLine` to the text after whitespace collapsing, for `Pre` and
  `PreWrap` to the input text including tabs and line breaks.
- **Tabs:** in `Pre` and `PreWrap` a tab ends at the next stop, every four spaces
  of the first span (Tailwind's `tab-size: 4`), counted from the last line break in
  the text. It stays one character and yields no glyph. Editors draw no glyph
  either, but keep the fixed advance of the font, because Parley's editor has one
  style for the whole buffer.
- `TextStyle` (family, size, weight, slant, color, `decoration`,
  letter spacing, `line_height`) and `ParagraphStyle` (alignment, `max_lines`,
  line height, `white_space`, `text_overflow`, `tabular_numbers`). The same
  line height is in both styles so that editor text, placeholder, caret and
  TextArea height use the same line boxes. For `NoWrap` and `Pre`, Parley aligns
  `Left`/`Center`/`Right` relative to `max_width`; if the text does not fit,
  it starts on the left. `LineHeight::Rem(v)` is resolved with 16 px if the value
  arrives directly at the backend. `max_width = Some(0.0)` is the min-content convention:
  `rui-text` switches off `OverflowWrap::BreakWord` and ellipsis and measures the longest
  unbreakable word; `None` is max content. With `text_overflow: Ellipsis` the text is
  truncated to the largest prefix that fits `max_lines` and `max_width` and ends with one
  ellipsis; with preserved whitespace (`Pre`, `PreWrap`, `PreLine`) each hard line that
  overflows the width is truncated with its own ellipsis and the other hard lines are
  kept, while `max_lines` still clamps the visible lines with one ellipsis at the end.
  The frame pipeline re-lays-out text after the
  final `LayoutEngine::compute` with the final content width (rect minus
  padding/border from `NodeLayout`) and draws that layout.
- `TextEditor`: `text`, `set_text`, `selection`/`set_selection(TextSelection {
  anchor, focus })`, `move_cursor(CursorMovement, extend_selection)`, `insert_text`,
  `delete_backward/delete_forward(DeleteGranularity)`, `set_preedit`/`preedit`,
  `undo`, `redo`, `select_all` as well as `set_style/style`, `set_width/width`,
  `layout() -> Option<Rc<dyn TextLayout>>`, `selected_text() -> String` and
  `select_at(Point, SelectionMode)` with `SelectionMode { Simple, Word, Line }`.
  `measure(Option<f32>) -> Option<Size>` (default method) measures the size the
  content would occupy at a width without changing the editor's own width,
  style, selection, or shaped layout (`None` is max-content, `Some(0.0)` the
  min-content longest word, `Some(v)` a definite width); the default returns
  `None`, so the pipeline falls back to shaping the live editor. `ParleyEditor`
  shapes a dedicated measurement editor that mirrors the live buffer (including
  preedit and password obscuring) and styles, and caches the sizes per width,
  invalidated wherever the shaped content changes.
  `character_lengths()` (default method) yields the UTF-8 byte lengths of the
  selectable characters of the committed text; the default counts Unicode
  scalar values, `ParleyEditor` overrides it with grapheme clusters so that
  the accessibility text grid matches the editor's selection granularity.
  `set_max_length(Option<usize>)` (default method) limits insertions to
  whole grapheme clusters; `delete_surrounding(before, after)` (default) deletes
  the byte range on both sides of the caret (Wayland text-input unit byte),
  rounded to valid cluster boundaries.
  `set_obscured`/`is_obscured` (default methods) switch password mode:
  the buffer shapes a replacement character (U+2022) per character; `text`/`set_text` and
  inserted content remain in the plain-text domain; selection and layout offsets
  index the buffer. The preedit is also obscured in password mode.
  `scroll_offset`/`set_scroll_offset` (default methods) carry the
  caret scroll offset on the editor; `close_undo_group` (default) closes the
  open undo group so that the next edit begins a new one. `set_text`
  keeps a still-matching selection and clamps overlong offsets to the
  text end (parley snaps to grapheme boundaries) instead of discarding them.
- `EditorFactory` (`rui_core::traits`) vends `Box<dyn TextEditor>` and is the
  counterpart to the `Clipboard` pattern: `UiTree::set_editor_factory` stores the
  factory, `UiTree::set_editor(node, editor)` attaches an editor to a node.
  `ParleyTextSystem::editor_factory()` yields a factory whose editors share the
  font store with the pipeline via `Rc<RefCell<FontStore>>`.
- `PositionedGlyph.glyph_id` is `u32`.
- `rui-text` implements `ParleyTextSystem` on parley/fontique/skrifa and fills
  glyphs with tiny-skia (documented exception); `TextSystem` and `TextLayout`
  are fully implemented. Since the `text-input` task, `create_editor` yields
  a `ParleyEditor` on parley's `PlainEditor` driver: grapheme cluster deletion,
  word/line/document navigation, bidi, diff undo with grouping
  (each group holds only range, old and new text instead of full-text copies;
  consecutive similar edits merge given contiguous
  selection and adjacent ranges; movements and preedit close the
  group; at most 1000 groups and 1 MiB of text bytes; `set_text` clears the
  stacks; no groups arise during a preedit). The editor shapes
  like the plain-text path (parley scale 1.0 without quantization) so that
  editor text, placeholder and caret end up on the same baselines; pure
  color changes to the style do not trigger new shaping because the paint step
  overwrites the color anyway.
  `text()` reports only the committed text (parley's `SplitString` without compose
  range); parley underlines the preedit itself via `StyleProperty::Underline`
  on the compose range, and `collect_decorations` takes over the strokes into
  `TextLayout::decorations()`. The layout cache is an LRU with 4096
  entries and a 64 MiB byte budget on the estimated heap size of the entries
  (key text, built text, glyphs, clusters and lines), evicting the least
  recently used entries first; an entry larger than the budget still stays
  cached. Entries are keyed by content, paragraph settings and width; `scale`
  is validated but is not part of the key, and the `LayoutContext` is reused.
- `rui-text` embeds Inter, JetBrains Mono and Twemoji Mozilla; system fonts can be
  disabled via `ParleyTextSystem::without_system_fonts`. The Twemoji graphics
  are under CC-BY-4.0: apps that pass on the embedded font must include the
  attribution (Twemoji project, link to the license, note on changes);
  the license texts are in `crates/rui-text/assets/` (`Twemoji-LICENSE.md`,
  `Inter-LICENSE.txt`, `JetBrainsMono-OFL.txt`).

## Contract 7 — Scene and Renderer (`rui_core::scene`, `Renderer`)

The `Scene` is a display list of `Layer`s (`LayerId`). A layer bundles
`SceneItem`s, clipping (`Clip`, rectangular or by radius), opacity and transform.
Cloned scenes share their layers until `layers_mut` or `push_layer` changes one of them.
Items live in the local space of their layer; `transform` maps local space to the space of the
parent layer (root: window). `clips` lie in the parent layer's space and take effect
after the transform, so they are not moved by the layer's own transform; `opacity` applies
to the whole group including child layers. `SceneItem`s are `Quad` (fill as `Brush`:
color or `Gradient`, `Border`, corners), `Shadow`, `GlyphRun` (its `Glyphs` share one list of
`PositionedGlyph`s between clones; moving them changes only an offset, and reading yields each
glyph by value at its final position),
`Image` (`ImagePrimitive` with `ImageSource::Rgba`, `ImageSource::Svg`,
`ImageSource::File` or `ImageSource::Encoded`, optional `tint` and `ObjectFit`),
`Path` (`PathPrimitive` with
`PathCommand`, `Stroke`, `LineCap`, `LineJoin`), `Blur` (`rect`, `radii`, `radius`,
`backdrop`), `Surface` (`SurfaceId` for external wgpu textures) and
`SceneItem::Layer(Layer)` for nested groups. A layer keeps its items in `LayerItems`: clones share
one list until one of them is written to, which copies it first, and `is_same_list` tells a
renderer that a nested layer was not painted again. An element with its own
transform and `overflow-hidden` is an outer layer with transform (and
opacity if applicable) that contains an inner
clip layer; the clip applies only to content and children and uses the padding box
(element rect minus border, corner radii reduced by the border). Background,
border, outer shadows, ring, inset shadows, backdrop blur and outline remain
outside the clip in the outer layer. The ring is drawn like a shadow before background
and content in a rect enlarged by offset plus width (corner radii
grow along, zero radii stay zero); the outline is drawn last. `Image { width, height, data }`
is RGBA8, row by row.

```rust
pub trait WindowHandle: HasWindowHandle + HasDisplayHandle + Send + Sync + 'static {}

pub struct WindowTarget {
    pub window: WindowId,
    pub handle: Arc<dyn WindowHandle>,
    pub size: Size,
    pub scale: f32,
    pub transparent: bool,
}

pub trait Renderer {
    fn render(
        &mut self,
        scene: &Scene,
        target: &WindowTarget,
        text: &mut dyn TextSystem,
    ) -> Result<(), RenderError>;
    fn capture(
        &mut self,
        scene: &Scene,
        size: Size,
        scale: f32,
        text: &mut dyn TextSystem,
    ) -> Result<Image, RenderError>;
    fn window_closed(&mut self, window: WindowId);
}
```

`WindowTarget` owns its handle via `Arc<dyn WindowHandle>` (blanket implementation
for `HasWindowHandle + HasDisplayHandle + Send + Sync`), so that the renderer can hold the surface
across frames without needing `unsafe`; `WindowTarget::new(window, handle,
size, scale, transparent)` creates it. `transparent` mirrors
`WindowOptions::transparent` and passes the request for a transparent window through
to the renderer: `rui-render` then chooses a
non-opaque `CompositeAlphaMode` from the surface capabilities (preferring `PreMultiplied`, because the shaders
premultiply anyway and clear to alpha 0; if there is no matching mode, the
surface stays opaque and this is logged once). `render` and `capture` receive the
`TextSystem` because glyphs
are rasterized by the text backend. `window_closed` frees surface resources.
`capture` renders offscreen and yields an RGBA8 `Image`. `rui-render` implements
`Renderer` with `WgpuRenderer`: window surface via `raw-window-handle` with resize and
recovery (`Outdated` reconfigures, `Lost` discards the old surface before
recreating it), device-lost detection through wgpu's device-lost callback
(rendering on a lost device returns `RenderError::DeviceLost`), headless capture to RGBA8 and PNG, instancing pipelines for quad, shadow,
glyph, image and composite, scissor and SDF clipping (more than eight round clips are
resolved via an offscreen chain), nested layers via `SceneItem::Layer` and
offscreen layers only for group opacity below 1, non-translation transforms or
clip overflow. If a shifted group consists only of a borderless `Quad`, its
opacity is computed directly into the fill color without an offscreen layer.
Offscreen textures are cropped to the visible content, rounded to 64
pixels and released after a period of disuse; the pool also holds a byte
budget and evicts the least recently used textures first, never those of
the current frame, and window-sized exact intermediates are dropped as soon
as the target size changes. Input colors are
straight-alpha sRGB; mixing happens browser-style in sRGB space, premultiplied in
unorm targets (`Rgba8Unorm`; windows prefer a non-sRGB format from the capabilities
or use a non-sRGB `view_formats` view, otherwise sRGB fallback); `scale` maps
logical to physical pixels, and `capture` again yields straight-alpha RGBA8.
Image and color glyph textures are uploaded premultiplied (straight-alpha
`scene::Image` pixels and backend color bitmaps are converted at upload) and
sampled directly, so bilinear filtering blends color and coverage together
instead of producing dark fringes at transparent edges. An image created with
`Image::new_opaque` skips the copy and the premultiply pass: its pixels are
written to the texture directly. The JPEG, WebP, and PNG decoders set the
opaque promise themselves when the source has no alpha channel. A new image
also takes over the texture of a dead same-size image that the current frame
did not draw, so a stream of same-size frames (video) rotates a small set of
textures instead of allocating one per frame.
From the first such takeover on, images of at least 256 KiB are written into
staging buffers that stay mapped and are reused (`upload.rs`), instead of the
new buffer that `Queue::write_texture` allocates per call. The pool owns at most
four buffers and releases those unused for 120 frames, or when a window closes.
`WgpuRenderer::image_uploader` returns a `Send` handle to the same buffers:
`ImageUploader::prepare` fills one on the calling thread, and the renderer then
only records the GPU copy. Images that were not prepared upload as before.
Glyph atlases grow up to `max_texture_dimension_2d` and then add further pages;
before growing a page beyond 2048 pixels or adding a new page, they remove
glyphs that have been unused for at least 120 frames, repack the page and also limit
the negative cache for empty or missing glyphs. Pure translation offsets are
summed over the layer chain and rounded once per level to whole physical pixels;
geometry, text, gradients and clips of a level use the same offset; the glyph pen
is `glyph.x * scale + integer offset`, and offscreen composites of pure translations
also land on whole physical pixels. Outer shadows are cut out with the rounded
element shape so that they do not appear in the interior with opaque or translucent fill
and no bright seam arises at the edge. Target and image sizes above
the device limit yield `RenderError` instead of wgpu validation errors. `Blur` runs multi-stage
on the GPU: with `backdrop: true`, the running pass is ended before the item; the
affected area plus a radius-dependent margin is copied from the current target (window or
surrounding group layer) into a texture, downscaled in stages, blurred,
upscaled and inserted with the round corners as a mask; afterwards a new pass continues painting with
`LoadOp::Load`. Every sampling pass clamps its UVs half a texel inside the
copied region, so the alignment padding of the rounded pool textures is never
sampled. If the element with the backdrop blur itself lies in an
offscreen layer (own opacity below 1, transform or clip), the renderer
copies the area instead from the enclosing pass at the point where the layer
is inserted, and draws the blurred result at the bottom into the layer: it lies in
that group, is masked with its transform and inserted with its opacity.
To do this, such layers are taken inline into the enclosing pass (after its
previous draws, before the composite). Translation and scaling are exact; for
rotation, the axis-aligned bounding box counts as the copied region. If `COPY_SRC` is
missing on the window target, a scene whose backdrop blur copies out of the
target renders into an intermediate target and transfers at the end
(premultiplied alpha is preserved); an own-layer blur alone does not force the
intermediate.
With
`backdrop: false`, the layer itself is blurred before it is inserted, and it may
bleed past the element boundary. The radius is the CSS standard deviation times the
scale factor from the theme; radius 0 draws as without blur; scenes without blur use
exactly the same passes and textures as before. Layers with non-unit scaling use fixed
quantized rasterization stages above and below 1 (up to 16, with smaller
power-of-two stages for extreme minification), limited by
`max_texture_dimension_2d` and the offscreen byte budget; paths, SVG, canvas
and glyphs use the same stage, and a running scaling animation within a stage
rasterizes nothing anew.
Window frames redraw only what changed. The renderer compares each scene with
the last one it drew for the window (`damage.rs`) and collects at most four
non-overlapping rectangles in physical pixels; they include the area that shadows,
blurs and glyphs reach outside their node, before and after the change. A layer
that needs an offscreen texture is damaged as a whole, and a backdrop blur that
touches the damage adds its complete region. After two small changes in a row
(at most half of the window) the renderer keeps the window picture in a texture of
its own (`retained.rs`): later frames clear and draw only the damaged rectangles
there and copy the picture to the drawable, because a swapchain hands out
drawables with undefined content. The result is identical to a full redraw. A
frame is drawn completely and directly when the size or the scale factor
changes, when image availability changes or a file retry is due, when the
damage is larger, or when the target format is outside the supported
`Rgba8Unorm` and `Bgra8Unorm` formats. Each window remembers the latest surface
version at draw time. A repaint, resize, or removal advances the affected
surface's version. The next comparison for each window treats newer surfaces
as changed items, including their clips and enclosing layers. Manually
registered textures damage their bounds every frame because the renderer
cannot observe writes to them. The renderer computes damage before planning.
Then planning skips every item whose conservative bounds miss it (`DamageFilter` in
`damage.rs`), so a small animation no longer encodes and uploads the whole
scene; a layer with its own texture is planned fully or not at all, because a
partial raster would shift its sampling grid. Partial frames do not advance
the caches: evictions and the cancellation of pending image jobs run only on a
full plan, which is forced after 120 partial frames, when the decoded image
budget is exceeded, and when an image retry is due. Image availability is a
version counter instead of a hash of the planned images, so it is known before
planning; the loader clock of partial frames stays frozen so images outside
the damage count as used. Scene content that reaches outside its bounds in a
new way must be covered in `damage.rs`; `tests/partial.rs` compares random
scenes drawn both ways, including sequences longer than the forced full plan
interval.
Instance buffers upload only the range that differs from the previous frame.
`WgpuRenderer::frame_timings` and `redrawn_share` report the cost of the last
frame.
Paths are rasterized by tiny-skia, SVG by resvg (with
`currentColor` tint from `ImagePrimitive::tint`, hardened against external references,
blocked image href resolvers, depth limits and size limits capped to the image
limits), both in bounded caches; inline SVG validation reuses the SVG cache. Path
bitmaps are cached by content relative to their padded bounds origin, quantized to a
sixteenth of a physical pixel, so scrolling by whole pixels reuses the cached bitmap
and only subpixel drift across a quantization step rasterizes anew; a path whose
padded bounds exceed 4096 physical pixels is cropped to the visible region plus one
pixel of margin and clamped to that maximum, so memory stays bounded and the visible
part is still drawn, and the crop window is part of the cache key.
`ImageSource::File` and `ImageSource::Encoded` detect the format by content (PNG
via tiny-skia, JPEG and WebP via the `image` crate with default features off and
only `jpeg`/`webp` enabled, SVG as text) and decode on a bounded worker pool
(at most four worker threads, at most 64 submitted jobs); pre-decoded RGBA
uploads directly. Pending entries beyond the submitted cap wait without dropping
their jobs, are submitted on later frames when slots free, and jobs whose
sources are no longer drawn are cancelled before decoding. Dropping the pool
stops workers after the current job and discards queued work. Files are opened
only when they are regular files, file reads are capped with `take(limit + 1)`,
and the intrinsic size probe walks JPEG segments and WebP chunks by seeking
(reading only the start of dimension chunks and bounded EXIF metadata) with a
segment limit. Limits are checked before allocation: 16 MiB encoded bytes, 16,384
pixels per side, 64 MiB decoded per image, 64 MiB total decoded cache, and 64
cached failures. The decoded cache and the GPU texture cache each hold 64 MiB
by default and evict least recently used entries between frames — what the
current frame draws always stays, even over the budget. Both budgets are
configurable with `WgpuRenderer::set_image_cache_limit` (or
`App::with_image_cache_limit`, which also covers rebuilds after device loss);
`0` releases everything the frame did not draw, so unmounted images free their
memory on the next frame. Corrupt or truncated files return failures and never
panic.
JPEG/WebP EXIF orientation is applied to decoded pixels and swaps the intrinsic
width/height. While a decode is pending nothing is painted and layout uses the
header size when known; completion wakes the renderer's installed waker
(`WgpuRenderer::set_image_waker`) to request a redraw, and changed sources are
reported through `take_image_layout_changes` so the application invalidates
matching image nodes for layout and late files measure again. `HeadlessApp`
selects synchronous decoding (`ImageLoadingMode::Sync`) and preloads scene images
for deterministic screenshots. Failed files are retried after a 500 ms backoff
doubling up to 30 s, or immediately when the file's size or modification time
changes, instead of decoding every frame; only failed files drawn in the latest
frame schedule a retry wakeup. `ImageLoadState` exposes Loading, Loaded, and
Failed to views through `image_load_state(&ImageSource) -> ImageLoadState` and
`set_image_load_state`. `image_load_state` returns the current value and tracks
the read, so no signal handle leaves the registry: the state is known from the
first frame that draws the image, a read inside an effect/memo/binding subscribes
to updates, and an untracked read keeps nothing alive. Registry entries are
allocated only when asked through `image_load_state`; `set_image_load_state`
returns `false` before hashing while the registry is empty, and entries with no
readers are pruned at the end of `UiTree::frame`. File and SVG text source ids
use content identity (content hash and length), RGBA sources keep allocation
identity, and encoded bytes use their precomputed content identity. Cache
eviction runs after the current frame's sources are known, never evicts entries
or failures drawn in the latest frame, applies the failure limit in
`finish_frame`, and drops decoded pixels within the existing byte-bounded cache
rules. `Surface` items draw their texture from the
`SurfaceRegistry`; a thread-local paint registration in `rui-render` lets the
renderer paint into its own texture in physical element size before the UI pass (device,
queue, encoder including target, format and size), again only on new size, changed
read signals or explicit request. Registered textures must be single-sampled 2D
textures with one array layer and hold premultiplied sRGB values; unusable
textures (unfilterable format, missing `TEXTURE_BINDING`, multisampled, array,
or an sRGB format whose non-sRGB view format is not listed in `view_formats`)
are rejected with a `RenderError` instead of a wgpu validation panic, and paint
targets larger than the device texture limit are scaled down uniformly while
the drawn rectangle stays the logical rect. `Surface.opacity` scales the drawn
texture through the image instance.

## Contract 8 — Platform, Inputs and Event Loop (`rui_core::traits`, `rui_core::events`, `rui_core::access`)

Platform-neutral input types:

- `InputEvent`: `Pointer(PointerEvent)`, `Key(KeyEvent)`, `Ime(ImeEvent)`,
  `Scroll(ScrollEvent)`, `ModifiersChanged(Modifiers)`, `Window(WindowEvent)`,
  `FileDrop(FileDropEvent)`, `Access(AccessEvent)`.
- `PointerEvent` (`PointerId`, `PointerPhase`, `PointerKind`, position, buttons,
  modifiers), `KeyEvent` (`Key`, `NamedKey`, `KeyState`, logical `key` and
  physical `physical_key` key, modifiers, text, repeat), `ScrollEvent`
  (position, delta, `ScrollPhase` with `Started`/`Moved`/`Ended`/`Cancelled`,
  modifiers). `ScrollEvent.delta` is the change of the content offset:
  positive `y` scrolls to the end of the content (down), negative `y` to the
  beginning (up), positive `x` to the right. The platform layer
  negates the winit deltas for this, where positive `y` means scrolling up.
- `ImeEvent`: `Enabled`, `Disabled`, `Preedit { text, cursor }`, `Commit(String)`,
  `DeleteSurrounding { before, after }`.
- `WindowEvent`: `Focused`, `Resized`, `ScaleFactorChanged`, `CloseRequested`,
  `CreateFailed(String)`, `ThemeChanged`, `SettingsChanged(SystemSettings)`.
  `FileDropEvent`: `Hovered`, `Dropped`, `Left`. Hovered and dropped positions
  come from the OS on macOS (`NSWindow.mouseLocationOutsideOfEventStream`,
  converted to top-left logical coordinates) and Windows (`GetCursorPos` plus
  `ScreenToClient`), because no cursor-move events reach the window during a
  native file drag; other systems keep the last tracked pointer position.
- `Event` (semantic handlers: `Press`, `Release`, `Click`, `DoubleClick`,
  `PointerEnter`, `PointerLeave`, `Move`, `KeyDown`, `KeyUp`, `TextInput`, `Input`,
  `Change`, `Submit`, `Focus`, `Blur`, `Scroll`, `DragStart`, `Drag`, `DragEnd`,
  `Drop`) with `EventCtx` (`event`, `input`, `target`, `current_target`, `phase`,
  `modifiers`, `pointer_position`, `stop_propagation`, `prevent_default`,
  `clipboard`, `focus`, `capture_pointer`, `release_pointer`, `window_command`,
  `open_url`, `now`) and `EventHandler`. `EventCtx::now()` yields the dispatch time from
  `handle_event_at` so that handlers can make time-dependent decisions (such as
  undo grouping) without their own clock and tests can control virtual time.

`Platform` comprises:

- Windows: `create_window(WindowOptions)`, `close_window(WindowId)`,
  `window_ids()`, `window_size(WindowId)`, `scale_factor(WindowId)`,
  `request_redraw(WindowId)` and `window_command(WindowId, WindowCommand)`.
  `window_occluded(WindowId)` reports a hidden, minimized, or completely
  covered window. Its tree still updates when a timer is due, a task finishes,
  or the state changes. After real input, state, or tree-changing timer work,
  the app also presents the new image while the window is occluded. Infinite
  animations and caret blink request no hidden frame
  (`UiTree::needs_hidden_frame`); an active finite transition started by real
  work continues until its final value is presented, while its delay phase
  waits for the scheduled wakeup. Becoming visible always
  requests one redraw, and animations go on at the phase of that moment.
  Redraw requests of an occluded window are coalesced and delivered at most
  every 250 ms, so frame-driven runs (such as `RUI_SMOKE_FRAMES`) still
  terminate. A skipped hidden frame does not arm the render-retry backoff;
  pending real work is re-requested through the same 250 ms throttle until it
  presents. On macOS, a surface that was already visible can report `Occluded`; the
  renderer replaces it once per occlusion episode, keeps the old surface until
  the replacement presents, and then detaches the old Metal sublayer.
  On macOS 14 and later a `CADisplayLink` paces the redraws of a visible
  window: a redraw that is requested within one display interval of the last
  one waits for the next tick instead of blocking the UI thread in the
  swapchain. The first redraw after a pause is delivered at once, and the link
  is paused while nothing asks for a redraw. The 250 ms deadline also covers a
  link that stops ticking. Other systems deliver redraws immediately.
- `WindowCommand`: `StartDrag`, `Resize(ResizeEdge)` with the eight directions
  `Top`, `TopRight`, `Right`, `BottomRight`, `Bottom`, `BottomLeft`, `Left`,
  `TopLeft`, `Minimize`, `ToggleMaximize`, `Close`, `SetTitle(String)`,
  `SetColorScheme(Option<ColorScheme>)`, `OpenUrl(String)`, `TitleBarDoubleClick`.
  `UiTree::set_color_scheme` queues `SetColorScheme`, so the native frame matches
  the content; `None` follows the system again.
  `Close` takes the same path as the native close button: the platform backend
  reports `WindowEvent::CloseRequested` to `AppHandler::event`, and only
  `Platform::close_window` destroys the window. The app can therefore prevent or defer closing.
- Window creation: if `create_window` fails during the running event loop,
  the backend reports `WindowEvent::CreateFailed(String)` on the assigned
  `WindowId` and removes the window from `window_ids`. The decision
  to continue / exit / error is made only after post-processing of a
  callback: as long as an open or pending window exists, the
  loop keeps running (even if the last window is closed in the same callback
  and immediately replaced). If after delivery of `CreateFailed` no
  open and no pending window remains, the loop ends and `run` yields
  `PlatformError::Window`; this also applies when a replacement window for the just
  closed last window fails. An app that runs without windows from the start
  keeps waiting for timers, wakers and inputs as before.
- Cursor and IME per window: `set_cursor(WindowId, Cursor)`,
  `set_ime_area(WindowId, Option<Rect>)`, `set_ime_allowed(WindowId, bool)` and
  `set_ime_session(WindowId, u64)`. IME is only active when
  `set_ime_allowed(true)`, window focus and a set area are present
  together. The app runner derives the allowance from `UiTree::ime_allowed` and
  passes it to the backend on every frame together with the area and the focused
  editor session. The area remains in logical
  window coordinates; the backend scales position and size with the current
  scale factor into physical pixels. `None`, withdrawn allowance or focus loss
  deactivate IME. The window state is the only place holding the last
  sent effective native state for allowance, area and session:
  unchanged frames call neither `set_ime_allowed` nor
  `set_ime_cursor_area`; focus, area and scaling changes still
  trigger the necessary transition.
  An editor change starts the native
  composition once anew instead of only moving the old session; a
  caret movement within the same editor remains a `Move`. Preedit cursors
  remain validated UTF-8 byte offsets.
- Accessibility: `update_access(WindowId, AccessUpdate)`; `AccessAction` (`Click`,
  `Focus`, `Blur`, `Toggle`, `Increment`, `Decrement`, `SetValue(String)`,
  `SetNumericValue(f64)`, `ReplaceSelectedText(String)`,
  `SetTextSelection(AccessTextSelection)`,
  `ScrollUp`, `ScrollDown`, `Expand`, `Collapse`) is the platform-neutral type for
  assistive technology actions. The AccessKit adapter becomes active only upon a
  screen reader request and receives a complete tree beforehand.
- Clipboard: `clipboard()` yields the shared handler handle;
  `clipboard_write/read` and `primary_selection_write/read` access directly.
  The object-safe trait `Clipboard` offers `read`, `write`, `read_primary`,
  `write_primary`, `read_image() -> Option<Image>`, `write_image(&Image)` and
  `read_files() -> Vec<PathBuf>`; the last three have defaults that do nothing.
  Images are the straight RGBA8 `scene::Image`, limited to
  `MAX_CLIPBOARD_IMAGE_BYTES` (128 MiB decoded); larger, empty or malformed
  content reads as `None`. Wayland exchanges `image/png` and `text/uri-list`,
  bounds both transfers and accepts only absolute local paths. The default in the tree is `MemoryClipboard`; the native facade
  uses the same system handle as the platform backend. macOS, Windows and
  X11 use arboard. The actual winit display handle chooses the Wayland path.
  The smithay-client-toolkit worker uses the same `wl_display` connection with
  its own event queue and its own seat bindings for enter, press and key serials.
  On exit it is stopped with a bounded wait and joined on success;
  its display handle holds the connection until the worker ends. Copying, own
  and foreign pasting as well as primary selection are proven with two clients under Sway
  1.10 in headless mode; GNOME/Mutter and KDE/KWin are not
  runtime-tested. UI operations have finite timeouts; a non-responsive
  transfer client can still keep its separate transfer thread blocked.
- File dialogs asynchronously with callback: `open_file_dialog(OpenDialogOptions,
  OpenDialogCallback)` and `save_file_dialog(SaveDialogOptions, SaveDialogCallback)`;
  the callbacks receive `Result<Option<Vec<PathBuf>>, PlatformError>` or
  `Result<Option<PathBuf>, PlatformError>`. `OpenDialogOptions`/
  `SaveDialogOptions`/`FileFilter` describe title, start folder, filters,
  multi-selection and folder selection via `select_directories`. macOS uses
  AppKit panels, Windows `IFileOpenDialog`/`IFileSaveDialog`, Linux the
  XDG desktop portal; native waiting does not run on the event loop thread,
  the result callback is led back there via the winit proxy. The
  macOS filter API used maps extension lists but not filter names.
  The first window is used as parent: as AppKit sheet, Windows owner
  or X11 portal handle. Wayland parenting requires `xdg_foreign` and is not
  available via winit; with multiple windows there is currently no choice.
  If the event loop ends or the parent window closes first, the
  parked callback receives `PlatformError::Dialog` instead. A late native
  response no longer triggers a second callback after this error callback.
  In addition, the free functions `rui_core::dialog::open_file_dialog`
  and `save_file_dialog` (re-exported by `rui`) enqueue jobs into a
  thread-local queue that the app runner drains everywhere it
  executes window commands, and after wakeups even without windows. Every successfully
  enqueued job additionally triggers the registered platform waker so that
  re-entrant callbacks and tasks also get their turn without further input events.
  Without a running app, the callback immediately receives `PlatformError::Unsupported`; on exit,
  still-waiting jobs fail with `PlatformError::Dialog`. The
  Linux dialog parent now passes only the X11 handle string to the portal (no
  `Arc<Window>` anymore), while Windows deliberately keeps the window Arc because
  the owner HWND must stay alive for the modal `Show` call.
- Menus and tray: `set_menu(Option<MenuSpec>)` with `MenuSpec`/`MenuEntry`,
  `set_tray(Option<TraySpec>)` with RGBA icon and context menu. macOS installs
  the global menu bar; Windows attaches per HWND and translates accelerators
  via the winit message hook; on Linux/BSD a winit menu handle is missing and
  `set_menu(Some(_))` reports `Unsupported`. Tray uses the ksni backend on Linux.
  The high-level `rui::app::App` facade installs its menu via
  `App::on_menu(MenuSpec, handler)` and optionally a tray icon via
  `App::tray(TraySpec)` before the event loop starts; the specs are validated
  immediately (so `App::run` still returns spec errors) and the native menu
  and tray icon are attached when the event loop resumes, before `ready`, so
  winit's `applicationDidFinishLaunching` cannot overwrite the menu with its
  default menu. `Unsupported` (such as the
  menu bar on Linux/BSD) is printed exactly once as a warning to stderr
  and startup continues; all other installation errors
  still come back from `App::run`. Tray context menu activations
  run through the same `on_menu` handler as menu IDs (shared
  ID namespace). The handler receives the item ID and, on
  `true`, requests the same `CloseRequested`/`close_window` path as the native
  close button; the close handler can still veto closing.
  On macOS the event loop is built with `with_default_menu(false)` and the
  platform installs its own application menu (About, Services, Hide, Hide
  Others, Show All, Quit) in front of the app's entries, also when the app
  sets no menu. Its Quit item is a regular menu item whose reserved ID the
  platform routes to `CloseRequested` on every window, so quitting runs
  through the close handler instead of calling `terminate:` (muda's predefined
  quit item and winit's default menu both call `terminate:` and skip the close
  handler). Quitting from the Dock or on logout still bypasses the close
  handler: winit owns the application delegate, so there is no safe hook for
  `applicationShouldTerminate:`.
- System settings: `system_settings() -> SystemSettings` as well as
  `WindowEvent::SettingsChanged` for dark mode, reduced motion and
  font scaling, as far as the operating system exposes the values.
  `ResolveCx.rem_px` is resolved with `16.0 * font_scale`. macOS and Windows
  poll for changes at most once per second while a window exists,
  even when idle. On Linux, a background thread connects to the
  portal once, subscribes to `SettingChanged` and then reads the initial values outside
  the UI thread; there is no per-second polling. New snapshots run via the
  event loop proxy; unreadable or invalid values keep the last
  known value.
  On exit, closing the D-Bus connection
  also runs outside the UI thread; waiting for the worker is limited to two seconds.
  `ThemeChanged` updates dark mode immediately and additionally queues
  `SettingsChanged`. After the first theme event, the effective
  window tone takes precedence over a deviating read value; without theme events,
  e.g. on X11/Wayland, the portal or polling values remain authoritative.
  `reduced_motion` is passed for the initial value and every later change via
  `WindowEvent::SettingsChanged` to `UiTree::set_reduced_motion`. This
  method is the only write point of the tree state; the platform does not
  control animations directly.
- Window foundations:
  - `App::with_font(family, data)` registers OpenType font faces on the text
    system before mounting the root view. Invalid bytes make `run` return
    `PlatformError::Other` naming the family before a window is created. The
    renderer initialization thread starts before the text system is awaited, so
    both still overlap. Family names resolve through `font-[Family]` classes and
    theme `font` tokens; families may contain spaces (`font-[Display_Face]` or
    a theme token) and multiple faces may share one family, with `font-bold`
    selecting the bold face or variable weight instance.
    `HeadlessApp::new_with_fonts(size, scale, root, fonts)` accepts the same
    `(family, bytes)` pairs; invalid data returns `TestError::InvalidArgument`
    before GPU setup. Tests use the two bundled variable Inter faces plus the
    two static fixtures; no static bold fixture exists in the repository.
  - `WindowOptions.titlebar: TitleBarOptions { hidden_title, traffic_light_position }`
    (`WindowOptions::with_titlebar`) is honored only on macOS. `hidden_title`
    sets the transparent title bar, hidden title, and full-size content view.
    `traffic_light_position` places the close/minimize/zoom buttons in logical
    pixels from the window's top-left corner: the native title bar container
    (the superview of the button superview) grows to
    `max(native height, button height + 2 * position.y)`, is moved to
    `window height - container height`, and the buttons keep their original
    spacing with their top edge at `position.y`. Existing frames are left
    untouched on redraw. Other platforms ignore these options. Automated tests
    cover option mapping and the geometry function; the native placement was
    not observed in a real window, including resize, full-screen, and
    appearance changes.
  - An element marked with `data-rui-drag-region`
    (`rui_core::DRAG_REGION_ATTRIBUTE`) is a window drag region. Hit testing
    walks physical parents only, so overlay content opened from a region
    trigger is not part of the region. A primary press queues
    `WindowCommand::StartDrag`; a second press within 500 ms at the same point
    queues `WindowCommand::TitleBarDoubleClick`, which on macOS follows
    `AppleActionOnDoubleClick` (`Minimize`, `None`, otherwise maximize) and
    elsewhere toggles maximize; non-resizable windows never change size.
    Interactive descendants (buttons, inputs, links, editors, focusable roles
    including tree items, separators and splitters, handlers for press,
    release, click, double/triple click, key, text input and drag events, and
    selectable text) keep their own clicks and drags; handlers on the region
    itself do not disable dragging. A new pointer down clears a stale drag
    region press before anything else, and an Up of another mouse button does
    not consume it.
  - `Platform::window_maximized(id) -> bool` (default `false`) reports the
    native maximized state. The app runner queries it after window creation and
    after `Resized`, `ScaleFactorChanged`, and `Focused` window events only
    (pointer moves and redraws do not query it) and mirrors the value into
    `UiTree::window_maximized()` / `TreeHandle::window_maximized() -> Signal<bool>`
    through `UiTree::set_window_maximized(bool)`.
  - `UiTree::window_focused()` / `TreeHandle::window_focused() -> Signal<bool>`
    reports whether the window has the keyboard focus. It needs no platform
    query: it starts as `true` and follows `WindowEvent::Focused`, and it
    notifies only when the value changes. The handle of a dropped tree returns a
    new signal that holds `true`.
  - `EventCtx::open_url(url)` and `TreeHandle::open_url(url)` validate with
    `validate_open_url(url) -> Result<(), UrlError>` and return the error
    immediately without queueing anything on failure. A valid URL queues
    `WindowCommand::OpenUrl(String)`; the tree handle queues it in the shared
    request queue, wakes the runner, and works outside event dispatch. The app
    runner validates again, flushes the command to `Platform::open_url`
    (launch failures go to stderr with user info, query, and fragment removed),
    and requests a redraw. Raw `WindowCommand::OpenUrl` commands are validated
    by the runner and the platform backend so they cannot bypass validation.
    `Platform::open_url` validates again and opens only `http` and `https`:
    `NSWorkspace` on macOS, `xdg-open` with the URL as the single argument on
    Linux, and `ShellExecuteW` with the URL as the single `lpFile` on Windows.
    Leading or embedded whitespace, control characters, backslashes, quotes,
    angle brackets, backticks, malformed schemes, missing hosts, and every
    non-http(s) scheme are rejected with `PlatformError::Url(UrlError)`. The
    default `Platform` implementation validates and then returns
    `PlatformError::Unsupported`. No shell is used. Platform opening was not
    exercised against a real browser in automated tests.
- Time and waking: `schedule_wakeup(Instant)` and `waker() -> std::task::Waker`
  (Send + Sync, for async tasks). The platform keeps the earliest
  registered deadline and consumes it when triggered. `AppRunner::wakeup`
  therefore re-registers a still-future frame deadline, even after a wake
  by a task or the tray; an already due deadline is not re-registered
  so that no busy loop arises. A due caret or
  animation wakeup marks the tree for the next frame.

```rust
pub trait AppHandler {
    fn ready(&mut self, platform: &mut dyn Platform);
    fn event(&mut self, platform: &mut dyn Platform, window: WindowId, event: InputEvent);
    fn redraw(&mut self, platform: &mut dyn Platform, target: &WindowTarget);
    fn wakeup(&mut self, platform: &mut dyn Platform);
    fn menu_event(&mut self, platform: &mut dyn Platform, id: &str);
    fn access_action(
        &mut self,
        platform: &mut dyn Platform,
        window: WindowId,
        node: NodeId,
        action: AccessAction,
    );
}
```

`AppHandler` is the contract between event loop and app; `WinitPlatform::run(&mut self,
app: impl AppHandler) -> Result<(), PlatformError>` starts the loop.
`rui-platform` implements `Platform` with `WinitPlatform` (winit 0.30, accesskit,
accesskit_winit, arboard, muda, tray-icon). Access actions keep their target
`NodeId` and run via `InputEvent::Access` in the same tree dispatch as
other inputs. The native dialog, menu, tray and settings backends lie
exclusively in this crate.

`unsafe_code` remains forbidden workspace-wide. Only unavoidable raw AppKit,
HWND and COM calls lie in `crates/rui-platform/src/native.rs`; the module
has an explicit `allow(unsafe_code)` and every block a SAFETY rationale.
The only other module with a local `allow(unsafe_code)` is the reader of the
linker section in `crates/rui-test/src/story_section.rs` (see below). All
other modules use safe wrappers.

## Contract 9 — UiTree, Events and Frame Pipeline (`rui_core::tree`, `pipeline`, `access`)

`UiTree` is the retained root and testable without window and GPU:

- `new()`, `roots()`, `root()`, `mount_view(view)`, `mount_root(view)`,
  `mount_child(parent, view)`, `node(id)`, `node_mut(id)`, `nodes()`,
  `remove_subtree(id)`, `focus()`/`focus_mut()` (with `FocusScope`/`FocusManager`
  for focus traps and focus restoration), `owner()`, `handle()`, `clipboard()`/
  `set_clipboard()`, `set_editor_factory()`, `set_editor(node, editor)`,
  `take_window_commands()`, `pointer_capture()`,
  `needs_frame()`, `set_frame_request_callback(Rc<dyn Fn()>)`, `handle_event(event)`
  and `handle_event_at(event, now)`.
- **One `UiTree` per window:** hit test, focus, hover, pointer capture and
  `force_frame` apply to all roots of the same tree; multiple windows must
  therefore not share a `UiTree`. Multiple roots are only document roots of the same
  window: `mount_root` attaches another document root (`roots()` in
  mount order, `root()` yields the first); `frame_root(root, services, size,
  scale, now)` drives exactly this root with its own layout/paint/access cache and
  its own window size. `mount_view` still replaces the whole tree.
- `NodeId` packs a generation (upper 32 bits) and a reused slot
  (lower 32 bits); the first ID remains `NodeId(1)`. Removed slots are
  reused; stale IDs no longer resolve (`node`/`node_mut` yield
  `None`). `reset_tree` replaces the tree, keeps the generations and hands the
  old layout and accessibility nodes to the next frame round as pending removals.
  It also retires the per-node size and scroll-metrics signals like
  `release_node_slot` does and clears the published editor layout origins and
  the sticky node count, so a second `mount_view` starts from clean state.
- `handle_event(event: InputEvent) -> bool` (or `handle_event_at(event, now)`;
  `handle_event` delegates with `Instant::now()`) processes pointer, keyboard, IME, scroll,
  file drop, modifiers and window events in one `batch`. Capture handlers run
  from the root to the target, bubble handlers from the target to the root; `stop_propagation`
  ends both phases; `prevent_default` suppresses default actions like the
  tab focus change. Handler actions (`focus`, pointer capture/release,
  `window_command`) are applied after dispatch. After returning, all
  effects have run and pending reactive child updates are applied; a focus change,
  `WindowCommand::Close` or reactive removal of nodes during delivery
  leads to no panic.
  IME events of all variants (`Enabled`, `Disabled`,
  `Preedit`, `Commit`, `DeleteSurrounding`) are dispatched as `Event::TextInput` to the
  focused node; handlers distinguish the variant via
  `EventCtx::input()`. A running composition remains bound to its owning
  editor: after a focus change, the old editor discards its
  preedit, and late events do not reach the new editor until the native
  disable/enable boundary. Keyboard shortcuts during a running composition
  do not trigger the text field handlers.
- Pointer: hit test via `hit_test(point)` respects paint order (`z-index`,
  positioned children after static siblings at the same z-index when the
  sibling list contains a sticky node, stable child order), transform inverse,
  overflow clips including radii,
  `display: none` and `pointer-events-none` (children are checked before the self test;
  sibling lists without fragment children or a z-order effect between the
  siblings iterate the stored child order directly instead of allocating and
  sorting a copy — the results are identical, and a point outside a clipped
  node's clip skips its whole subtree;
  multiple roots in reverse mount order). Inline descendants of a rich text node
  are hit-tested against their stored line fragments instead of their union
  `bounds`: a link wrapped over two lines is hittable on both line fragments and
  not in the vertical gap between them; padding regions belong to the inline
  element's fragments. Pointer focus finds the nearest focusable element (the
  inline link), hover chains include rich text ancestors, and the cursor uses the
  hovered node's inherited cursor style. `Enter` on a focused node with role
  `Link` dispatches `Click` through the regular event path when `KeyDown` was not
  prevented. The hit test
  inverse-transforms the pointer point; transformed elements
  receive pointer events at their painted position. **Boundary:** Two bounds
  families coexist. `NodeRef::bounds` and `TreeHandle::bounds` remain
  layout-based plus scroll and sticky offsets and do not contain the
  transformation — primitives like the slider deliberately position
  thumbs with paint-time transformations and do their pointer math on these
  layout bounds. `UiTree::visual_bounds`, the accessibility tree, test
  harness queries and inspect clicks instead publish the painted box: scroll
  and sticky offsets plus the transforms of the node and its ancestors, as an
  axis-aligned bounding box for rotations, so pointer targets derived from
  them land on the painted position. While a transform animation runs, the
  accessibility tree updates when the animation settles, so it ends on the
  final position. Scroll requests (`scroll_into_view`,
  `scroll_rect_into_view`) work in the layout space of the scrolled bounds,
  without transforms. The element's own border box
  remains hittable on the border even with `overflow-hidden`; children are clipped to the
  padding box (minus border, radii reduced by the border).
  Pointer capture
  redirects move/release to the capture node and is implicitly released after a
  primary `Up` and after `Cancel`; the release of another button still delivers
  its `Release` event but tears down neither the primary press, drag, text
  selection, nor capture (a capture started by that button's own press is
  released again by its release, so no stale capture remains). Capture on the
  pressed node itself never suppresses its click. A strict ancestor that
  captures on press (scroll containers, drag handles) still allows the child's
  click while the pointer never left the drag slop — 3 px, 8 px for touch,
  measured as the greatest travel from the press point, so dragging away and
  back is not a click; the click then goes to the nearest common ancestor of
  the pressed node and the node under the release, as without capture, and the
  `Release` still goes to the capture node. Capture on any unrelated node
  suppresses the click.
  `PointerPhase::Leave` only clears hover and ends neither press
  nor drag. Window focus loss does not end a press or drag because the platform keeps
  delivering moves and the release while the button is held; instead, a mouse `Move`
  that reports no pressed buttons ends an active press, capture, or drag before it is
  dispatched: `Release` goes to the captured or pressed target without a `Click`,
  pressed/active state is cleared, and the engine's drag, text-selection drag, and
  window-drag-press states are reset. Touch and pen moves carry no mouse buttons and
  never trigger this rule. An unclaimed touch drag — no drag handler ran, no pointer
  capture, no default-prevented press, no running text-selection drag — scrolls once
  the finger moves beyond an 8px slop: each move scrolls the press target's scroll
  chain by the negated finger delta so the content follows the finger, and the
  gesture does not end in a `Click`. Taps (also with sub-slop movement) and claimed
  gestures such as sliders, resizable handles, and text fields keep their existing
  behavior. Click sequences yield `Click`, `DoubleClick` and `TripleClick` with a
  window of 500 ms (after that the count starts over; after the third click the
  next begins at 1). `Click` goes to the nearest common ancestor of press
  and release target (fragments are skipped where possible); on press, the
  ancestor chain is stored, and removed targets fall back to the next still
  living ancestor for click, pressed state (`active:`), drag, and hover (the
  hovered node falls back to its nearest surviving ancestor, so surviving
  ancestors keep their hover chain without a second `PointerEnter` or a
  missing `PointerLeave`).
  Hover chains yield `PointerEnter`/`PointerLeave`; drag starts after 3 px of movement
  (`DragStart`, `Drag`, `DragEnd`); the subsequent click is only suppressed if
  a `DragStart` handler actually ran, an unrelated node captured the pointer,
  or an ancestor capture saw the pointer leave the drag slop. After layout, a
  resting pointer is hit-tested again and `FrameOutput::cursor` reflects the
  result in the same frame, while hover styles follow in the next frame.
  File drop yields `DragStart`/`Drag`/`DragEnd` and `Drop`.
- Focus: tab order sorts positive `tabindex` ascending before `0` in
  document order; negative, `disabled` and `display: none` are skipped.
  Tab from a focused node that is no tab candidate (for example
  `tabindex=-1`) continues from that node's position in document order in
  both directions, also inside focus traps, instead of jumping to the
  start or end.
  `focus_visible` follows `:focus-visible` in the browser: set after keyboard focus
  (`Tab`), not after pointer focus. Programmatic focus (`NodeRef::focus`,
  `EventCtx::focus`, initial focus of scopes and overlays) sets it as long as the
  last input was not a pointer press; a modifier key alone does not count as
  keyboard operation. Text fields (editor nodes, roles `TextInput` and
  `MultilineTextInput`, nodes with `aria-autocomplete`) are always
  `focus-visible`, even after a click; a select with role `ComboBox` is not a
  text field.
  `FocusManager::push_scope_for`
  limits the tab order to the subtree; `pop_scope` restores the previous
  focus (`focus_visible = false`). `WindowEvent::Focused(false)` remembers
  the focused node along with `focus_visible` and resets the modifiers;
  `Focused(true)` restores focus if the node still exists.
  Focus and blur requests via `TreeHandle`/`NodeRef` run through `set_focus` and
  dispatch `Focus`/`Blur`; the frame pipeline removes focus from nodes that
  become `display: none` or `disabled` or lie under a hidden ancestor.
- Labels: the attribute `for` names a control by its `id`, as in HTML. After a
  primary click whose default was not prevented, the nearest ancestor with `for`
  focuses its control and dispatches a `Click` to it when its role is `Button`,
  `Checkbox`, `Switch` or `Radio`; other controls only take the focus. Focusable
  content between the click and the label handles its own click, so a label can
  contain its control. A control that cannot take the focus itself (`RadioGroup`)
  passes it to its first tab stop without a click, and a disabled control stays
  untouched.
  `for` does not make the label focusable and adds no accessibility action; the
  name comes from `aria-labelledby`.
- Color scheme at runtime: the tree's effective dark flag starts from the
  platform messages (`WindowEvent::ThemeChanged`/`SettingsChanged`) and can be overridden per
  tree via `UiTree::set_color_scheme(Some(ColorScheme::Dark))`
  (`None` follows the platform message again). `UiTree::color_scheme()` and
  `TreeHandle::color_scheme()` yield a `Signal<ColorScheme>` created lazily in the tree owner,
  which is updated on every effective change;
  `TreeHandle::set_color_scheme` enqueues the override into the request queue
  (applied at the next frame or at the end of `handle_event`). On an
  effective change, all styles are marked dirty so that `dark:` variants
  and dark theme colors resolve anew in the next frame; while an override
  is active, platform messages do not change the effective value.
- `frame(services: &mut FrameServices, size: Size, scale: f32, now: Instant) ->
  FrameOutput` with
  `FrameOutput { changed, scene, a11y, next_wakeup, cursor, ime_area }` and
  `FrameServices { layout, text }`. `changed` reports real tree or state work:
  style, layout, structure, input, presence, environment changes, and timer
  callbacks that changed the tree. Animation-only sampling, caret blink phase
  toggles, and bare redraw requests report `false`; the app combines this bit
  with `needs_hidden_frame` to decide whether an occluded window must present.
  The pipeline works incrementally:
  1. Requests from `TreeHandle` (invalidations, focus, scroll, child updates) and
     due effects are worked off; the bounds snapshot is published.
  2. Style resolution only for dirty nodes (and descendants on inherited changes) with
     `States` (hover, focus, focus-visible, active, disabled, group_hover),
     `data-*` attributes, `window_width` for breakpoints and dark mode from
     `WindowEvent::ThemeChanged`; inheritance comes from `ComputedStyle::inherit_from`,
     variant rules remain in `rui-style::resolve`. A comparison of the layout keys
     separates layout from pure paint changes (color, shadow, transform, opacity,
     ring, outline, z-index, cursor, pointer-events). After the first style resolution,
     the pipeline checks whether the focused node is still visible and not disabled;
     otherwise it is blurred, snapshot and styles of the subtree are
     updated and resolved anew before layout.
  3. Layout: `LayoutEngine::compute` runs only when layout is dirty (size/scaling
     changed, layout-relevant style, `CHILDREN`/`LAYOUT` flag or pending
     removal); the output is built for the whole root tree. Text, rich text, image
     and SVG are `mark_measured`; text layouts are cached per node (color is not a
     cache key), and static text content is compared against the cached key by
     reference, so a node whose content, style, width, and scale are unchanged
     skips the content clone and key rebuild. A rich text node feeds the
     flattened text of its inline
     descendants as ordered `TextSpan`s (one per visible text node, with the
     inherited/computed style of that text node and the summed horizontal padding
     of the inline ancestors attached to the first/last span of each inline
     element) to the text system and reads the paragraph style from the rich text
     root. Inline descendants are not layout nodes; layout changes in their
     subtree mark the rich text node dirty, and after layout the pipeline derives
     per-line fragment rectangles for every inline text/element node from
     `TextLayout::span_rects` plus element padding. They are kept relative to the
     content origin and computed again only when the shaped layout or the inline
     nodes (structure, visibility, padding) change. Each
     inline node's `bounds` is the union of its fragments (for `bounds()`,
     `scroll_into_view()` and accessibility); fragments are stored relative to the
     bounds for hit testing. Images without size specifications measure their intrinsic size via the
     image sizer set on the `UiTree` (`set_image_sizer`) (PNG IHDR, JPEG SOF with
     EXIF orientation, WebP VP8/VP8L/VP8X with EXIF orientation, SVG
     width/height/viewBox, encoded bytes, and RGBA). File probing accepts only
     regular files, seeks through JPEG segments and WebP chunks with a segment
     limit, and keys file sizes by metadata while encoded sizes key on content
     id, so changed files re-measure; if one side is specified, the
     other follows the aspect ratio, and a change of `src` triggers layout. After
     `compute`, for text nodes whose width, text or style has changed, the
     text layout is requested anew with the final content width (rect minus padding/border from
     `NodeLayout`) and drawn; alignment uses
     this width. Padding and border come from `NodeLayout` (`content_size`,
     `padding`, `border`). On removal, all `set_children` calls are executed before the
     `remove_node` calls. After layout and scroll clamping, one top-down pass
     recomputes the incremental `sticky_offset` of every sticky node relative
     to its nearest scroll container (per axis) and its parent's content box
     including margins; the pass is skipped when the tree has no sticky nodes,
     and scroll-only changes recompute it without layout. Nested sticky nodes
     include ancestor sticky shifts; `display: none` stores zero.
  4. Paint: produces a `Scene` with `LayerId::ROOT`. Elements with transform,
     opacity or clip become `SceneItem::Layer`; transform/opacity lie in the
     outer layer; `overflow-hidden` yields an inner clip layer on the
     padding box (rect minus border, radii reduced by the border) that clips only content
     and children. Background, border, outer shadows, ring, inset shadows,
     backdrop blur and outline remain unclipped in the outer layer. The ring is drawn before
     the background in a rect enlarged by offset plus width
     (corner radii grow along, radius 0 stays 0); the outline is drawn last. Items live
     locally; the transform maps local to the parent space; clips lie in the
     parent space after the transformation; opacity applies group-wide. `z-index` is
     sorted stably; frames, ring, outline, shadows, gradients and blur are produced as
     items.
     Canvas nodes (`NodeKind::Canvas`) call their draw function after
     layout with the content size and output the recorded commands as
     `SceneItem::Path`/`GlyphRun`, clipped to the element including `rounded-*`;
     read signals trigger only redrawing, no layout, and without signal or
     size change it is not called again. Viewport nodes (`NodeKind::Surface`)
     produce `SceneItem::Surface` in the content box, clipped including `rounded-*`.
     Text nodes first output their glyph runs and then, for each
     `TextDecorationLine`, a filled quad at the content origin like the glyphs
     (border plus padding, including scroll offset if applicable) with
     `style.foreground` as fill; the quads lie in the same layer, clip and
     the same opacity as the glyphs. Because of the missing kind, all
     decorations are drawn after the glyphs. Child placement includes the
     child's `sticky_offset` in addition to scroll offsets, and paint culling /
     cached subtrees use the same shifted position. When a sibling list
     contains a sticky child, positioned children (`relative`, `absolute`,
     `fixed`, `sticky`) sort after static siblings within the same `z-index`
     in stable document order; lists without sticky children keep the
     z-index-only order. Rich text nodes paint their own box
     like other elements and, in the content layer, paint inline element
     backgrounds (solid or gradient, with per-fragment corner radii), glyph runs
     split by resolved per-span colors, span-colored decorations, and inline
     borders/rings/outlines per line fragment (focus rings therefore follow
     wrapped links/fragments). Inline horizontal padding is part of the fragment
     geometry (first fragment gets left padding, last fragment right padding)
     and participates in line breaking through the text backend. Unchanged
     subtrees use the paint cache. Without changes to snapshot, dirty flags, removals or
     frame request, neither layout nor text nor paint is executed; the frame
     yields the cached scene and an empty `AccessUpdate`.
  5. Accessibility: `AccessUpdate` contains only changed, moved, or removed nodes as well as
     a changed focus; a node that only moved (for example inside a scrolled container)
     is reported as a bare `(NodeId, Rect)` entry in `moved` instead of a full copy, and
     consumers apply it to their stored node. Consumers apply `nodes`, then `moved`, then
     `removed`; when updates from several frames are merged, a later full node supersedes
     earlier moves and removals of the same id, and a later removal supersedes earlier
     nodes and moves. `AccessNode` carries role, name, description, value,
     states, bounds and children. `active_descendant` resolves `aria-activedescendant`
     via the `id` attribute to the referenced node so that composite
     widgets (select, combobox) can keep focus on the container and still point to the
     active entry. Nodes with `display: none` (including descendants), hiding inherited from
     hidden ancestors, or `aria-hidden="true"` are reported neither
     as nodes nor as children or text; when they are hidden, their
     IDs appear in `removed`.
     `access_actions(node)` lists the supported
     `AccessAction`s; `access_action(node, action)` translates them into synthetic
     events (`Click`/`Toggle`/`Expand`/`Collapse` → `Click`,
     `Increment`/`Decrement` → `KeyDown`, `SetValue` → `TextInput` with
     `InputEvent::Access` so editable consumers replace the whole value
     (respecting read-only, disabled and `max_length`, as one undo step with
     the caret at the end), `SetNumericValue` → `Change` with `InputEvent::Access`,
     `ScrollUp`/`ScrollDown` → `Scroll` followed by the wheel scroll chain
     unless default-prevented, `Focus`/`Blur` → focus;
     text selection actions also reach handlers as `InputEvent::Access`).
- Editor nodes (`Node.editor` via `UiTree::set_editor`, factory via
  `UiTree::set_editor_factory`) measure, lay out and draw the pipeline
  themselves: the editor yields the content size; the pipeline synchronizes style
  (so that CSS classes take effect, including line height via `TextStyle.line_height`)
  and content width from the computed style and draws glyph runs,
  selection quads (semi-transparent in foreground color), decorations
  (IME preedit underline) and the caret. Measurement goes through
  `TextEditor::measure` when the editor provides it, so a flex row asking for
  min-content, max-content, and definite widths does not reshape the live
  editor per width. The editor's shaped layout cache is invalidated only by
  text, style, width, or preedit changes; cursor moves and selection changes
  keep it, because caret and selection geometry is computed from the layout on
  demand. With an empty editor, the
  `placeholder` attribute appears dimmed. The pipeline scrolls automatically to the caret;
  the scroll offset lies on the editor itself
  (`TextEditor::scroll_offset`/`set_scroll_offset`) so that it moves with the primitive
  and does not lie in the tree's general scroll system. If a
  single-line field is higher than its line, the pipeline centers the content
  vertically via a negative `y` offset; multi-line fields begin at the top.
  Published
  are the layout origins in `TreeShared.layout_origins` for the
  pointer mapping (`TreeHandle::editor_layout_origin`, built from
  `UiTree::window_to_local_affine`, which traverses the same ancestor chain as the
  hit test and skips fragments everywhere). `FrameOutput::ime_area`
  follows the caret through node position, scroll offset and ancestor transformations
  into window space. The caret blinks via `next_wakeup` (1 s period) only with
  focus, collapsed selection and visible cursor; every text or
  selection change restarts the blink phase.
  Accessibility reports the
  editor text as value; for password fields, however, neither text nor selection;
  the adapter discards both based on the `obscured` flag even when a
  producer sets them erroneously. The app runner passes `UiTree::ime_allowed` (focused editor node, not
  disabled, not readonly) to `Platform::set_ime_allowed`
  on every frame; the change detection for allowance and area lies solely in the
  window state.
- `AccessNode { id, role, label, description, value, obscured, numeric_value,
  min_numeric_value, max_numeric_value, numeric_value_step, numeric_value_jump,
  bounds, checked, disabled, focused, expanded, selected, orientation, live, modal,
  children, test_id, actions, text_selection, editor_selection, character_lengths, … }`
  and `AccessUpdate { nodes, moved, removed, focus, focus_cleared }` are own,
  platform-neutral types; the platform adapter translates them into AccessKit.
  The semantic roles include `Table`, `Row`, `Cell`, `ColumnHeader`, `RowHeader`,
  `Tree`, `TreeItem`, `Separator` and `Splitter` (written in `view!` as
  `role="table"`, `"row"`, `"cell"`, `"columnheader"`, `"rowheader"`, `"tree"`,
  `"treeitem"`, `"separator"` and `"splitter"`).
  `focus: None` means unchanged with `focus_cleared == false` and
  cleared with `true`. AccessKit receives the newest focus on every update and the root
  when there is no focus. The cache rebuilds the complete
  current tree upon later activation; 64-bit `NodeId`s including generation remain
  losslessly preserved and bounds are output with the scale factor.
  The adapter maintains
  child-to-parent and root sets incrementally; normal changes cost
  proportional to their nodes and edges, even with an active screen reader. A
  full reconciliation remains limited to inconsistent references and detected rootless
  cycles. An already emitted, afterwards empty tree keeps an empty
  synthetic root so that AccessKit discards the old content. Static text
  stands in `value` because AccessKit reads the content of a `Label` from it; an
  explicit `aria-label` remains the accessible name in `label`.
  An empty label or `aria-label` names nothing, so `aria-labelledby` or the
  contents follow. `checked` also carries `aria-pressed` of toggle buttons, which
  keep the role `Button` and offer the `Toggle` action.
  `aria-valuenow`, `-valuemin` and `-valuemax` yield the numeric value range;
  `aria-orientation`, `aria-live` and `aria-modal` the remaining states. A rich
  text node resolves to role `Paragraph` by default. Its paragraph text is
  represented once, in document order: plain text nodes stay `StaticText` nodes
  carrying their own value, while an inline element with role `Link` publishes
  one `Link` node with the concatenated text of its descendants as its name and
  its fragment-union bounds; text descendants of such a content-consuming inline
  element are omitted from the accessibility tree so nothing is announced twice.
  Nested/other inline elements keep their own roles and bounds. Since ARIA
  knows no step value, `data-a11y-step` and `data-a11y-big-step` read the
  step sizes; `Status` is `polite` by default, `Alert` by default
  `assertive`; explicit `aria-live` values override these defaults.
  `text_selection` addresses AccessKit text positions with grapheme indices;
  `character_lengths` contains their UTF-8 byte lengths. `editor_selection` on the
  other hand holds the editor selection as UTF-8 byte offsets for the headless test API.
  Every editable field additionally publishes a synthetic
  `TextRun` child node (ID with the highest bit set, which does not occur in real `NodeId`s):
  it carries the value, `character_lengths`, `word_starts`
  (word starts as character indices, first character always) as well as
  `character_positions`/`character_widths` per character. The character grid
  comes from `TextEditor::character_lengths()` — with the `ParleyEditor` thus from
  grapheme clusters — and the byte offsets of the editor selection are mapped onto it
  as character indices. Positions and widths lie in the
  coordinate space of the run bounds (the pipeline maps them from layout space via the
  window-to-layout mapping); the adapter scales
  them like the bounds with the scale factor. Password fields publish
  neither run nor metrics; during a preedit, positions and
  widths remain empty. Orphaned runs (field removed, hidden or editor
  lost) are removed in the same `AccessUpdate`.
- Owner and removal: the parent link of an `Owner` is weak; if the last
  handle drops, the scope is disposed and the context search is cut off. The tree holds the
  handles of its nodes strongly and, when removing a subtree, explicitly disposes
  owners and effects (`on_cleanup` runs exactly once; effects of removed nodes no longer run).
  Component bodies and child mounts run `untrack`; reactive `Fn() ->
  V` views, `For` and `Show` rebuild their subtree on signal change,
  whereby `For` keeps nodes and state of equal keys even when reordering and
  discards pending changes on returned keys; `Show` rebuilds only on a
  changed bool value (true -> false -> true before the frame keeps the
  subtree) and evaluates the branch closures untracked.
  Every evaluation of an `Fn() -> V` view receives its own owner, living until replacement;
  the old subtree can keep reading its signals until removal,
  and the owner is disposed only after `remove_subtree` of the old subtree.
  Child updates are noted via `TreeHandle::queue_child_update` and applied at the
  next `frame`/`frame_root` or at the end of `handle_event`.
  `Show` branches are `FnMut`; `For` keys are `K: PartialEq + 'static`;
  `Switch` cases are `FnMut` with keys `K: PartialEq + Clone + 'static`.

`spawn_local` and `resource` are implemented: the local `reactive` executor
registers the platform waker, polls due tasks in `run_ready_tasks` and accepts
remote values via `SignalSender`.

### Timers and Tree Clock

The tree runs its own clock (tree clock) and a timer queue in the
shared state; timers are thus testable without window and GPU.
`TimerId(pub u64)` uniquely identifies a timer (atomic counter, starting at
1). Two ways schedule timers:

- `EventCtx::schedule_at(deadline, callback) -> TimerId` and
  `EventCtx::cancel_timer(id)` during event delivery: the actions are applied
  to the tree's queue only after dispatch, like the other handler actions
  (`focus`, pointer capture, `window_command`).
  `EventCtx::now()` yields the dispatch timestamp that the tree sets from the
  `now` argument of `handle_event_at`.
- `TreeHandle::schedule_at(deadline, callback) -> TimerId` and
  `TreeHandle::cancel_timer(id)` write directly into the shared state and
  can thus also be called outside handlers. `TreeHandle::now()` yields
  the most recently seen timestamp of the tree clock (frame or dispatched
  event); before the first frame/event, the fallback `Instant::now()`.

At the beginning of every frame, `run_due_timers(now)` runs (pipeline.rs, before
`apply_requests`): the due timers (`deadline <= now`) are snapshotted in
`(deadline, TimerId)` order, but each callback is taken out of the queue only
just before it runs, so a callback can still cancel another due timer; the
callbacks execute in one `batch`. Timers scheduled during the run are not part
of the snapshot and wait for the next frame, so a callback that reschedules
itself with an already due deadline cannot loop within one frame. Afterwards
`force_frame` is set when a callback ran, so that the effects become visible in
the same frame. Pending timers report via
`next_timer_wakeup()` (earliest deadline) and do not mark the tree as needing a frame
before their due time. The pipeline mixes this wakeup into
`FrameOutput::next_wakeup` (earliest wakeup wins) — in the single-root path
as well as in the mixed path of main and overlay root, so that timers from
portal content also wake the event loop.

### Animation Step (M1)

The `anim` module is expanded. After style resolution, the step `step_animations` runs in `frame_root_inner`
(pipeline.rs):

1. **Target detection:** for every node with `transition-*`/`animate-*`, the
   animatable values are read from `computed_style` (`extract_targets`) and compared with the
   stored targets. On change, `NodeAnimations::set_target` starts or retargets
   a transition — from the currently displayed value, never
   from the old target (clean reversing).
2. **Keyframe sync:** the style descriptor (`Animation`) is compared with the stored
   descriptor (name, duration, delay, easing, iterations). Only on change
   does the animation restart; a finished finite animation does not restart.
   The start time comes from `keyframe_start` (anim.rs): an endless animation
   without a delay starts at the most recent cycle boundary of the tree's
   shared clock — the epoch in `PipelineState.animation_epoch`, set once by
   the first frame and shared by the document and the overlay root — so
   remounting, hiding/showing, and late mounting never change its phase
   (a deliberate difference from CSS, where each element starts at zero).
   Finite animations and animations with a delay start at the frame's `now`.
3. **Sampling:** running transitions and keyframes are sampled at the frame `now`.
   Changed values mark exclusively `DirtyFlags::PAINT` (never layout). Finished
   transitions and keyframes clean up their sampled values (fill mode `none`); in the
   subtree marked as `presence_exiting`, the end value of a finished
   keyframe animation remains until removal so that nothing flashes.
4. **Wakeup:** `next_wakeup(now)` yields the delay end during the delay phase
   (for transitions and keyframes), otherwise the early end of all finite
   animations. `RootState.animations_active` reports active (not delayed)
   animations to `UiTree::needs_frame()` so that frames keep coming. The
   frame output combines this wakeup with the caret blinking of the editor nodes
   (earliest wakeup wins).
   `display:none` nodes are skipped, their animations cleared and the
   targets synchronized so that no false transition starts when fading in.

Animated lengths interpolate mixed percentage/pixel values component-wise
(CSS `calc`) and are resolved against the element size only in paint and hit test.
`TransitionProperties::COLOR` drives the five color fields separately;
colors derived from `currentColor` and children without their own text color
(`has_own_foreground = false`) follow the animated text color of the parent,
without starting their own transition; children with their own text color keep
it. Shadow lists interpolate pairwise; the shorter list is padded with
transparent shadows of equal geometry. Keyframes consist of
several property tracks with easing per segment; missing 0% and
100% frames are synthesized from the base value, and a transform track
fully replaces the static transform (CSS behavior). Resolution
(`anim_keyframes_with_theme`/`anim_keyframes_in_theme`) checks theme keyframes
before the built-in ones of the same name and caches the converted tracks;
`anim_keyframes` remains the pure built-in lookup.

Reduced motion is changed exclusively via `UiTree::set_reduced_motion`.
`WindowEvent::SettingsChanged` feeds the initial value and later platform changes
into it. The animation step clears running animations, synchronizes the
targets and marks `PAINT` dirty on deleted samples so that the cache shows the
end state. The hit test uses the animated transform (`effective_transform`
in tree.rs).

### Layout Motion, Shared Elements, and Item Exits (M1)

Layout motion runs after the layout loop and before paint, when the bounds
are final. `step_layout_motion` (pipeline.rs) compares every node opted into
`transition-layout` with its last bounds, measured against the nearest
`transition-layout` or scroll ancestor (`motion_origin`), so user scrolling
never triggers motion. Sampling marks only `PAINT`: position-only motion
changes the offset at which the parent places the node, reusing its cached
paint without a layout pass. A scroll correction applied in the same frame
as a reflow (a `VirtualList` keeping its keyed anchor) is absorbed
cumulatively into the measurement space, so anchored rows stay still. The
paint offset and painted size flow through one helper into paint, paint
bounds, incoming clips, hit test, `visual_bounds`, the window-to-local
affine, and accessibility bounds; published bounds stay layout-based.

Shared elements record their painted window rect and velocity per
`layout_id` when `remove_subtrees` (or an item exit) takes the node; the
arriving node claims the record in `step_shared_flights` in the same frame,
and unclaimed records are dropped at the end of the frame. The flight
transition lives in the arriving node's parent space, so it rides along
when an ancestor moves, and paints last in the root layer through a layer
that applies the ancestors' transforms but not their clips or opacity.

Item exits park the removed node in the parent's `exiting_children` list:
style resolution, paint, and subtree removal include the list, while
`effective_children` excludes it, so layout, hit test, Tab order, and
accessibility skip the node and siblings close the gap. `For`, `Show`, and
`Switch` start an exit only when the removed item's top element declares
`exit:` classes (`UiTree::declares_exit`); `For::with_exit_filter` lets a
virtualized list exclude rows that only left the mounted window. The
pipeline removes the node and disposes its owner once no finite animation
runs in the subtree (`process_exit_watches`, with a warmup frame like
`Presence`); a returning key or branch revives the same node
(`UiTree::revive_exit`). Reduced motion jumps all three: layout slots
record the new bounds, flights are skipped, and exits remove in the same
frame.

### Presence

`Presence` (view.rs) keeps a subtree mounted as long as `when` is true, and
after switching to false until the exit animation ends. The control is a
small state machine (`PresenceLifecycle`: Closed, Open, Exiting) with a
stored desired state and at most one planned child update that reads the desired state
when executed; multiple signal changes before the frame
therefore discard no mount and do not mount twice. The exit marks the
subtree as `presence_exiting` (no hit test, no focus, not in the
accessibility tree); children attached later also inherit the trait via their
ancestors. Removal happens after the animation step when no finite animation
is running anymore in the own subtree (`subtree_animations_idle_at`, time-based
instead of as a frame count) — foreign spinners elsewhere and endless keyframes in the
own subtree do not block; a pure delay phase does not wake every
frame. A warmup frame gives a re-entry directly after exit begin the chance
to keep using the existing subtree.

`ExitVisibility` (view.rs) uses the same state machine for content that
stays mounted when closed, such as menu lists with registered entries. Instead of
removing the child, it sets the signal `visible` to
false after the exit animation; the caller then hides the child. Anchor popovers start with the
desired side in `data-side`; if the first layout yields a different one, the
running keyframe animation swaps its values and keeps its progress.
`PositionOptions::match_anchor_width` gives the content the anchor's width as
minimum width (`PositionResult::anchor_size`).

### Overlay Layer (M3)

A `Portal` mounts its content physically under the overlay root fragment and
maintains logical parenthood via a placeholder. The layers lie in
stacking order (`Normal` before `Notification`); `hit_test`, painting,
accessibility visibility and modal locks follow it. A layer hidden via `display: none`
(such as a closed menu list that stays mounted)
counts neither for stacking order, hit test, painting nor dismiss. `compute_position` remains
a pure function (table tests in `crates/rui-core/tests/overlay_position.rs`);
the positioner uses the affine chain `window_to_local_affine_framing` for the
anchor AABB, limits the size to the minimum of user class and available
space and shifts the bounds in the first frame to the computed place. The side
is decided from the unconstrained natural size: when the content changes while
a limit is active, the position and its limit are dropped so the content
measures without the limit, then the position is recomputed and the limit
re-imposed (a capped layout can hide the natural size, since flex children
shrink instead of overflowing). The natural measuring pass is side-effect
free for the measured subtree: it does not write layout results back into the
node bounds (the measured size is captured for placement instead), does not
clamp scroll offsets, does not publish bounds, metrics or size signals, and
does not scroll the caret. All of that resumes once the constrained layout for
the new position has run, where offsets clamp against the real range; until
then the tree keeps painting and hit-testing the last constrained state, so a
frame never shows the intermediate unconstrained layout. Nothing outside the
measured overlay loses its clamping or publishing in these passes. Dismiss
checks only the topmost normal, non-hiding layer;
`outside_ignore` subtrees count as outside neither for pointer nor focus.
Focus
scopes lie before their children; modal layers without focusable
content focus the content node itself; and the return runs via `set_focus` with
focus events and the remembered `focus-visible` marking. Focus changes of both
roots are merged via `AccessUpdate::focus_cleared`/`clear_focus()` such
that a set focus beats a deletion; when closing the
last overlay, the pipeline frames the overlay root once more so that
accessibility removals, layout removals and `focus_cleared` arrive in the same frame
and the tree rests afterwards. During `presence_exiting`, a layer
no longer counts for closing, scroll lock, focus trap or background accessibility,
and focus returns immediately.

The focus return path (`apply_focus_restore`) gives the remembered focus only
back if the focus lies in the closed subtree when closing or is empty,
or the node outside is no longer validly focusable;
a valid focusable focus outside remains standing regardless of the
order (focus then close or vice versa) and also with delayed
removal after an exit animation. Jointly closing
nested scopes still yield the outermost stored target.
`publish_focus_state` runs after every focus change (including
`set_focus_inner`, `apply_focus_restore`, auto focus, part removal and
clearing of focus) and follows `logical_parent` with the physical parent as
fallback: `is_focused_within` thus applies to portal content in its
logical trigger environment in the main tree, not for the physical
overlay layer or the overlay root. It also publishes the visibility of the
focus, which `TreeHandle::is_focus_visible` returns. `begin_frame`/`end_frame` run
once per frame, even when main and overlay root are framed
one after another; a `force_frame` of one root set by the layout loop
survives the pass of the other. Layout, text, caret, animation,
accessibility and scroll state are stored per `RootState`; the
paint cache discards only invalid entries when framing a root and
keeps valid ones of the other root, and the paint counters sum both
runs. A `Presence` exit whose fragment is registered in the main root
while the exit animation runs in the overlay `RootState` is processed after the end
of the animation by the owning root and removed.
Behavior tests: `crates/rui-primitives/tests/overlay.rs`; real
pipeline tests (Taffy, Parley, rendering, scaling 1.0/1.5, arrow,
presence, select popover with VirtualList, anchor clip under `overflow-hidden`,
quiet text field with caret and `backdrop-blur` on the dialog layer):
`crates/rui/tests/overlay.rs`.

### Application Shortcuts (`rui_core::shortcut`)

`Shortcut` is a `Copy` value parsed from the native menu accelerator syntax:
modifiers (`Ctrl`/`Control`, `Alt`/`Option`, `Shift`, `Cmd`/`Command`/`Meta`/
`Super`, `CmdOrCtrl` and aliases), named keys (`Escape`, `Enter`, `Tab`,
`Space`, arrows, `F1`–`F12`, navigation and lock keys), code names (`KeyK`,
`Digit1`) and single ASCII characters. `ShortcutError` names the bad part
(`Empty`, `EmptyToken { input }`, `UnknownModifier { token }`,
`UnknownKey { token }`). `Shortcut::parse` uses the target platform;
`Shortcut::parse_for(input, platform)` takes the shared
`TextPlatform` (`MacOs`, `Linux`, `Windows`, default target), moved to
`rui-core` so text fields and shortcuts use one convention type; the text
field modules re-export it at their existing paths. `CmdOrCtrl` becomes
Command (Meta) on macOS and Control elsewhere. `Shortcut::menu_shortcut()`
returns the resolved accelerator string accepted by
`MenuEntry::Item { shortcut }` and `muda`; tests in `rui-platform` compare
the parsed `muda::accelerator::Accelerator` with the direct menu string.

Labels are platform-aware: `label()`/`label_for(platform)` produce Apple's
modifier order with symbols on macOS (`⌃⌥⇧⌘K`, `↩`, `⎋`, `↑`) and `+`-joined
names elsewhere (`Ctrl+Alt+Shift+K`, `Enter`, `Esc`, `↑`). Meta is `⌘`/
`Command` on macOS, `Win`/`Windows` on Windows and `Super` on Linux;
`parts()`/`parts_for(platform)` yield the individual keys for `KbdGroup`;
`spoken_label()`/`spoken_label_for(platform)` yield accessibility text such
as `Command K`, `Windows K` or `Super K`. `Display` uses the target-platform
label. The parser accepts no main-keyboard `Plus` token because the native
menu parser (`muda`) only names `NumpadPlus`/`NumpadAdd` for the numpad; minus
is accepted as `-`/`Minus`, and `CmdOrCtrl+=` is the documented zoom-in form.

`use_shortcut(shortcut, handler) -> ShortcutHandle` registers in the
current reactive `Owner` while a view of a `UiTree` is mounted (the tree
installs a private `ShortcutHost` context on its owner; the registry lives in
the tree and is cleared on `reset_tree`). The handler is
`FnMut(&mut ShortcutCtx<'_>) -> bool`; `true` handles and `false` declines to
the next older registration. `ShortcutHandle` is cloneable and offers
`enabled(IntoProp<bool>)` (reactive), `allow_in_modal(bool)`, `repeat(bool)`
and `remove()`. `on_cleanup` removes the entry when the component's owner is
disposed, so removed components take their shortcuts with them. The registry
never borrows itself across a handler call: dispatch snapshots matching
candidates with an active flag and an `Rc<RefCell<handler>>`, drops the
borrow, evaluates `enabled` and invokes handlers inside the registration's
weak owner context. Handlers may therefore register or remove shortcuts,
including their own, or remove their own component without panicking or
double-borrowing. The registry is only read on key presses, never per frame;
a key press scans at most the registered shortcuts from newest to oldest.

`ShortcutCtx` mirrors the target-free part of `EventCtx`: `key_event()`,
`input()`, `modifiers()`, `now()`, `clipboard()`, `focus(NodeId)`,
`request_frame()`, `window_command()`, `open_url()`, `schedule_at()` and
`cancel_timer()`. It shares `EventActions`; after a handling handler returns,
the tree applies them with the same `apply_event_actions` path as event
handlers. Shortcuts have no target or bubble path; there is no synthetic
target node.

`UiTree::handle_key` order for a pressed key: focused `KeyDown` handlers run
first and `prevent_default` suppresses shortcuts; Escape first calls
`dismiss_top_overlay`, and only a successful dismissal consumes Escape before
shortcuts (a non-modal overlay with `dismiss_on_escape(false)` lets the
app-wide Escape shortcut through, while a modal without Escape dismissal
still blocks outside shortcuts through the modal rule); then
`shortcut::handle_key_shortcut` runs, before link activation, static text
selection, Tab focus, keyboard scrolling and text input. If a shortcut fires,
it counts as handled and the remaining defaults do not run. Shortcut dispatch
ignores active IME compositions (`KeyEvent::is_composing` or
`tree.ime_composition`). AltGr suppression (Ctrl+Alt with non-control produced
text) applies only to Windows and Linux; macOS has no AltGr, and control
characters alone do not count as text. Repeats are skipped unless the
registration sets `repeat(true)`. A focused editable text field
(`pipeline::is_text_field`) blocks unmodified characters, Space, Enter, Tab,
Backspace, Delete, arrows, Home/End and PageUp/PageDown; function keys,
Escape and other named keys still fire, as do Command/Control/Alt shortcuts.
Text field editing keys are also kept by their `KeyDown` `prevent_default`.

Matching compares Control/Alt/Meta exactly and ignores Caps Lock. Letters and
named keys keep an explicit Shift rule; digits and symbols match by produced
character, so Shift needed by a layout (German `/` = Shift+7, `=` = Shift+0;
French AZERTY digits) does not matter unless the shortcut names Shift. Case is
case-insensitive, `CmdOrCtrl+Shift+/` also matches `"?"`, and letters keep
strict Shift. `KeyEvent` carries `key_without_modifiers` (a public field filled
from winit's `key_without_modifiers`; adding it is breaking for struct
literals, `KeyEvent::new` leaves it `Unidentified`); when Alt/Option is held,
matching also tries that key, so macOS Option results such as `@`, `[` or `|`
and dead keys still match `Alt+L`, `Alt+5`, `Alt+7` or `Alt+N`, and QWERTZ
`Alt+Z` matches the key labelled Z instead of physical Y. The physical fallback
remains for non-Latin layouts (Cyrillic `CmdOrCtrl+K` through physical `k`).
Text input continues to receive the original `key` and `text` unchanged.

**Modal layers:** while `top_modal_index()` is open, dispatch skips
registrations unless `allow_in_modal` is set or the registration is inside
the top modal content. The registration records the closest `OverlayContext`
id at registration time; it is inside when that id is the modal's own layer or
its placeholder is logically within the modal content (`UiTree::is_within`).
This reuses the tree's existing modal overlay entries and focus-trap stack
(no second modal mechanism). Escape dismissal of overlays runs before
shortcuts; only a dismissed overlay wins over app-wide Escape, while a modal
that ignores Escape still blocks outside shortcuts through this rule.

**Native menu interaction:** On macOS the operating system normally consumes
a key event matching a menu accelerator before the window receives it (Windows
menu accelerators can consume it too). A `MenuEntry::Item` shortcut and a
`use_shortcut` registration for the same combination can therefore double
trigger on platforms where the menu does not consume the key; use one source
or keep the action idempotent. Construct the menu string with
`Shortcut::menu_shortcut()` so both paths agree. Tests:
`crates/rui-core/tests/shortcuts.rs` (both platform conventions, ordering,
text fields, AltGr/IME, repeats, overlays, modal filtering, matching layouts,
cleanup, dynamic handlers), unit tests in `rui-core::shortcut`, and the
accelerator agreement test in `rui-platform::menus`.

**Registry wiring:** `Kbd` and `KbdGroup` take an optional `Shortcut` while
keeping children-based use: `Kbd` shows the whole platform label and
`KbdGroup` lays out `parts()`, both exposing `spoken_label()` as their
accessible label. `DropdownMenuShortcut`, `ContextMenuShortcut` and
`CommandShortcut` take an optional `Shortcut` (label plus spoken label) and
still accept children; they display only and register nothing. `SidebarProvider`
registers `CmdOrCtrl+B` through `use_shortcut` and toggles with
`use_sidebar().toggle()`. `ToastViewport` registers `Alt+T` with
`allow_in_modal(true)`, focusing a notification-landmark node mounted in a
notification layer so focus can move there from a trapping modal. `AppShell`
registers `CmdOrCtrl+B` with `use_shortcut` (focusing the toggle before hiding
a focused sidebar item and staying blocked by its modal dialog); its old
key-down path is removed so one press toggles once. The command dialog story
registers `CmdOrCtrl+K` with `allow_in_modal(true)` to toggle the palette.
Tests: `registry_app_shell_shortcut_is_app_wide_and_modal_blocked`,
`registry_sidebar_provider_shortcut_toggles_once_and_cleans_up`,
`registry_shortcuts_render_platform_labels_and_keep_children`,
`registry_toast_viewport_focuses_notifications_with_alt_t`,
`registry_toast_shortcut_works_inside_a_modal_dialog`,
`registry_command_dialog_story_toggles_with_cmd_k` in
`fixtures/registry-fixture/src/lib.rs`, plus the Kbd light/dark showcase
snapshots.

### Scroll, Signal Channels and Paint Culling (M1)

- **Metric and size signals:** `TreeHandle::scroll_metrics(node)` yields a
  `Signal<ScrollMetrics>` (`offset`, `viewport`, `content`); `TreeHandle::size_signal(node)`
  a `Signal<Size>` (border box size, like a ResizeObserver). The signals arise
  lazily in the tree's owner so that they outlive individual consumers. When their
  node is removed they are released at the end of the frame, or as soon as no effect
  or memo observes them any more; read a handle that may outlive the node with
  `try_get`. The position signals of closed overlays are released the same way. After every
  layout/scroll/structure round, `publish_metrics` collects changed values under a short
  borrow, releases them and only then sets the signals; this way effects run outside
  the borrow and can request new child updates, invalidations or
  size classes in the same frame. Unchanged values are not set. `publish_bounds`
  publishes bounds, content and padding boxes as well as the document order only
  when layout, scroll offset (scroll revision) or structure have changed; pure
  paint changes like a color do not trigger republishing
  (`TreeHandle::bounds_publish_count` counts the rounds). Every round also
  increments the `BoundsVersion` context signal (readable via
  `TreeHandle::bounds_version` as well), which composite widgets read to
  recompute document-order dependent state, such as a roving group's tab
  stop, when positions move without any other signal changing. The version
  is set outside the shared borrow like the metrics signals. Accessibility bounds and
  `FrameOutput::ime_area` remain bound to the respective current box.
- **Layout loop:** `frame_root_inner` runs through style resolution, layout,
  publishing and requests in a loop with at most `MAX_LAYOUT_PASSES = 4`
  rounds. A round ends with `apply_requests`, which applies among others scroll requests
  (`TreeHandle::scroll_to`, `scroll_into_view`, `NodeRef::scroll_into_view`,
  `AccessAction::ScrollUp/Down`), focus, invalidation and child requests;
  afterwards it is checked whether new style/layout work or requests are present. If the
  limit is reached with remaining work (e.g. oscillating size dependency),
  the loop aborts; the frame draws the last valid state and
  `tree.force_frame = true` ensures a follow-up frame instead of an endless loop in the
  frame. Scroll requests are applied clamped, increment the scroll revision,
  mark the container PAINT dirty and update metrics and bounds in the same
  round; `UiTree::set_scroll_offset` clamps synchronously.
- **Scrolling, focus and keyboard:** wheel/trackpad scrolls the next scrollable
  ancestor under the pointer and passes the rest on to further scroll containers.
  Arrow keys, PageUp/PageDown, Home/End as well as Space/Shift+Space scroll the next
  scrollable ancestor of the focused node or — without focus — the first
  scrollable container. A focused text field (`is_text_input`) receives its
  keys itself and does not trigger container scrolling; focused controls (button,
  checkbox, switch) consume Space/Shift+Space with `prevent_default` and therefore
  do not scroll. `UiTree::lock_scroll`/`unlock_scroll` (nestable) set
  `TreeHandle::is_scroll_locked`; while locked, wheel, keyboard and drag scrolling
  are suppressed, and the `ScrollArea` thumb starts no drag (no
  `data-state="dragging"` from a press on lock). If the thumb loses
  pointer capture or viewport/thumb are removed during a drag, the
  drag ends cleanly without a hanging state and without panic.
- **Sticky positioning:** `position: sticky` nodes are shifted visually
  relative to their nearest scroll-container ancestor per axis using their set
  `top`/`right`/`bottom`/`left` insets (`top` wins over `bottom`, `left` over
  `right`, percentages resolve against the container padding box), then
  clamped to the parent's content box with margins. The shift is stored as an
  incremental `sticky_offset` and applied by published/access bounds, paint,
  culling, hit testing, window-to-local mapping, scroll_into_view, overlays
  and text selection. Outer scroll containers move the inner container and its
  sticky descendants together; nested sticky descendants include ancestor
  sticky shifts. When a sibling list contains a sticky node, positioned
  children (`relative`, `absolute`, `fixed`, `sticky`) paint and hit-test after
  static siblings at the same `z-index` in document order; `z-index` remains
  primary and lists without sticky nodes keep the existing order. Trees
  without sticky nodes skip the pass; scroll-only changes update offsets
  without layout.
- **Modal scroll lock:** with an open modal, `scroll_allowed_for` applies to
  wheel/trackpad, overscroll chaining and the keyboard ways (arrows, PageUp/Down,
  Home/End, Space/Shift+Space), including the default scroll area resolved without focus;
  only targets inside the modal content or in a notification layer scroll. Non-modal overlays produce no
  topmost modal layer and do not lock scrolling of a list beneath.
- **Overscroll:** `ComputedStyle.overscroll_x`/`overscroll_y: Overscroll` (`Auto`,
  `Contain`, `None`) are parsed from `overscroll-*`, `overscroll-x-*` and `overscroll-y-*`
  and resolved in `rui-style::resolve`; later classes override per axis,
  the shorthands set both axes. During scroll chaining (wheel and keyboard), a
  scroll container with `Auto` passes the unconsumed rest to the next ancestor;
  `Contain` and `None` block propagation on the respective axis
  (`x`/`y` independent). Since no local bounce/overscroll effect is modeled,
  `Contain` and `None` currently behave the same here; the deviation is in
  `/reference/tailwind-differences`.
- **Paint culling:** `paint_node` receives the current clip in parent space. A
  conservative local bound (`paint_local_bounds`) comprises the own box, outer
  shadows including blur/spread extension, ring, outline, blur as well as the effective
  child bounds with animated transform and scroll offset, so that even a child lying
  outside the clip continues to be drawn because of a visible descendant.
  If this bound does not overlap the clip, the node yields no scene items and
  does not descend into children; on uncertainty or mere edge contact, it is painted.
  The bounds are memoized across frames in the root state: the frame drops the
  entries of paint-dirty nodes before painting (the same signal that drops cached
  paint output), and an older entry is served only while the node is clean.
  The children's clip is the intersection of ancestor clip and own clip, mapped
  through the inverse of the child transform into child space (singular transform → paint unclipped).
  Only unclipped nodes read and write the paint cache; clipped
  subtrees are rebuilt per frame, and scrolling marks the container
  PAINT dirty so that scenes are correct again after scrolling back.

### Text Selection (`rui_core::text_selection`)

- **Scope:** static text is selectable where `select-text` or `select-all` applies.
  The topmost element of a contiguous selectable subtree is the scope; a selection
  starts and ends in one scope and covers its text in document order. `select-none`
  subtrees and controls (buttons, inputs, menu items, tabs, options and similar roles)
  that do not set `select-*` themselves are left out of highlight and copied text.
- **State:** the tree holds at most one selection. Each end is a text node plus a byte
  offset into its laid-out text, with the layout owner as a fallback for replaced
  inline runs. Appended text therefore leaves the selection in place, a shortened text
  clamps it, and it is cleared when the node of an end is gone. A static selection
  collapses the selections of all text fields; a selection in the focused text field
  clears the static one.
- **Pointer:** the selection starts on a primary press that no handler prevented and
  without pointer capture. It extends once the pointer moved more than 3 px, by word
  after a double press and by paragraph (up to a hard line break) after a triple press.
  Shift+press moves the free end. A drag that selects suppresses the click, so links
  only activate without movement. `on:dragstart` handlers and pointer capture win.
  A press on a control or on `select-none` content keeps the selection; a press on
  other unselectable content clears it.
- **Auto-scroll:** while the drag is past the edge of the nearest scroll container that
  can still scroll that way, every frame scrolls by elapsed time (120 px/s plus 12 px/s
  per pixel of distance, at most 2400 px/s and 100 ms per step) and reports the next
  step as `next_wakeup`.
- **Keys:** after the handlers of the focused path and overlay dismissal, Cmd/Ctrl+C
  copies, Cmd/Ctrl+A selects the scope around the focus or the current selection
  unless a text field is focused, and Escape clears. A focused text field without a
  selection of its own leaves Copy to the static selection. On platforms with a primary
  selection it is written on release and on Cmd/Ctrl+A.
- **Copied text:** blocks are joined with one line break and inline runs of a rich text
  paragraph with none. Soft wraps add nothing. `whitespace-pre` and
  `whitespace-pre-wrap` are copied verbatim, including empty lines.
- **Paint:** `sync_selection` runs after layout and before paint, computes the byte ranges
  per text layout and marks only text with a changed range PAINT dirty. The highlight
  lies behind the glyphs in the same layer and uses the color of text fields
  (foreground at 30 %). Without a selection it returns immediately.
- **Virtualized lists:** `TextRows`, registered with `UiTree::set_text_rows(container, rows)`,
  supplies row keys and the text of rows that are not mounted. Selection ends then name
  the row as well. `VirtualList` registers itself; `VirtualList::copy_text` supplies the
  text of unmounted rows, which are otherwise missing from the copied text.
- **Access:** `UiTree::selected_text()`, `UiTree::clear_text_selection()`,
  `TreeHandle::selected_text() -> Signal<Option<String>>` (created lazily, updated after
  the frame) and `TreeHandle::clear_text_selection()`.
- **Limits:** truncated text is copied as laid out, including the ellipsis. Every text
  outside a `rich_text` is a block, also flex siblings on one line. `cursor-default` cannot be told from
  an unset cursor, so the text cursor replaces both; links keep their own cursor. A scope inside
  a recycled row is cleared with the row, and in a list nested in a row of another list only
  mounted rows count. If `copy_text` supplies other text than the row renders, for
  example Markdown, a partly selected end row uses the rendered text. The selection of
  static text is not reported to AccessKit.

Tests: `crates/rui/tests/text_selection.rs` (Taffy and Parley without a GPU) and the unit
tests of the module.

### Integration Gate M1/M2 (Core and Text Input)

The gate is complete; the points are secured by tests:

- **`aria-invalid`:** `AccessInvalid` (`True`/`Grammar`/`Spelling`) hangs on the
  `AccessNode` (`invalid`); `build_access_node` reads the attribute
  `aria-invalid` (`true`/`1`/`grammar`/`spelling`); the AccessKit adapter
  maps it to `Invalid`. `TextInput`/`TextArea` set it via the
  `invalid` prop (additionally `data-invalid` for styling). Tests:
  `rui-core/tests/core_tree.rs` (attribute parsing, reactive incremental
  update), `rui-primitives/tests/text_field.rs` (prop reaches the
  access node), adapter test in `rui-platform/src/access.rs`.
- **TextArea submission:** Ctrl+Enter (Linux/Windows) or Cmd+Enter (macOS)
  triggers `on_submit`; Enter inserts a line break. With
  `submit_on_enter(true)` Enter submits too, and Shift+Enter or Alt+Enter
  inserts the line break. A key that belongs to a composition never submits,
  and neither does the key repeat of a held Enter. The shortcut resolution lies in `resolve_action` (`rui-primitives/src/text_field.rs`,
  unit tests there); the integration test is in `rui/tests/text_input.rs`.
- **Reactive executor in `HeadlessApp`:** `pump`, `advance_time` and
  `wait_for_animations` call `run_ready_tasks` so that `spawn_local`/
  `resource` and `SignalSender` updates progress in headless tests
  (`rui-test/tests/headless.rs`).
- **IME follows focus:** `drive_ime` (`rui/src/app.rs`) reports after every
  frame the session (focused editor node), cursor rect and allowance to
  the platform backend; when leaving a field, it first deactivates,
  then clears session and area so that no transient restart arises.
  A field change restarts the native composition via the new session.
  Tests: `rui/src/app.rs` (all focus transitions incl. overlay root and
  read-only), `rui-platform/src/ime.rs` (disable/restart transitions).
- **Text for screen readers:** see the `AccessNode` descriptions in contract 9
  (synthetic `TextRun` child node, grapheme character grid from
  `TextEditor::character_lengths()`, `text_selection` as character indices,
  positions/widths in run coordinate space, scaled in the adapter). Tests:
  `rui/tests/text_input.rs` (run content, multibyte and combining characters,
  selection offsets), adapter tests in `rui-platform/src/access.rs`.
- **Primary selection (Linux):** selection is written into the primary selection via the existing
  `Clipboard` abstraction
  (`sync_primary` in `rui-primitives/src/text_field.rs`, Linux only, password
  fields never); middle click inserts at the click position; macOS/Windows are
  no-ops. Tests with the memory clipboard of the headless harness in
  `rui/tests/text_input.rs`.
- **Real windows:** `RUI_SMOKE_FRAMES=<n>` lets `App::run` close the window after
  n drawn frames via the regular `CloseRequested` path;
  `fixtures/hello`, `fixtures/cube` and `bench/chat`
  thereby start a real window in smoke runs and terminate themselves
  cleanly.
- **Parallel start:** `App::run` starts font discovery
  (`ParleyTextSystem::start_with_system_fonts`, font store build incl.
  system font scan) and GPU initialization (`WgpuRenderer::try_new`) on
  background threads before `WinitPlatform::new()` runs. The text system build
  is joined before `mount_view` (mounts can create editors; no text
  renders without fonts); the renderer only at the first `redraw` — this way
  GPU initialization overlaps with platform setup and window creation.
  If the inspect server is active (`RUI_INSPECT`), `poll_inspect` joins the
  renderer initialization already at the first tool call if it is still
  running, so that e.g. `screenshot` does not fail spuriously. An
  initialization error closes the window and is returned after the loop end
  as `PlatformError::Other`. Prerequisite: `FontStore` and
  `WgpuRenderer` are `Send` (checked by compiling); window creation
  remains in the UI thread in the event loop.
- **Frame retry:** when `WgpuRenderer::render` acquired no surface texture
  (reported through `WgpuRenderer::take_frame_skipped`) or returned an error,
  the app runner retries the frame after a delay that doubles from 50 ms up
  to 1 s, driven by a platform wakeup instead of an immediate redraw request,
  so a recovering surface never spins in a tight loop. A persisting render
  error is printed to stderr only once.
- **Device-lost recovery:** `GpuContext` registers wgpu's device-lost callback
  and sets a thread-safe flag shared across clones. Rendering on a lost device
  returns `RenderError::DeviceLost` instead of panicking. The app runner drives
  recovery through a `DeviceRecovery` state machine that decides whether to
  notify the app, rebuild now, wait until a deadline, or stop. When the
  renderer owns its device (`WgpuRenderer::try_new`), the runner drops the
  renderer, builds a new one through the same creation path, and repaints
  fully; all caches, atlases, pools, and pipelines are rebuilt with the
  renderer, and the image waker is reinstalled. Painted surfaces repaint on
  the next frame because the paint registry is thread-local. Textures
  registered through `WgpuRenderer::register_surface` belong to the old device
  and are lost; the app is notified through `App::on_device_lost` and must
  re-register them. The handler runs exactly once per loss episode; a new loss
  after a presented frame notifies again. The first rebuild attempt is
  immediate; failed rebuilds are retried after a backoff that doubles from
  50 ms up to 1 s, up to 10 attempts per episode, so a driver reset that takes
  seconds can recover and a permanently broken GPU does not loop. A rebuild
  that succeeded but was lost again before any presented frame counts against
  the same budget; a presented frame resets it. After the last attempt the
  runner prints one message, schedules no more wakeups, and keeps the window
  and the event loop alive so the app can still save and close normally.
  When the application shares its own GPU context (`App::with_gpu_context`),
  the runner notifies once through `App::on_device_lost`, prints once, and
  never rebuilds or retries the application-owned device. Note that
  `GpuContext::from_parts` installs a device-lost callback on the device,
  replacing any callback the application registered itself (wgpu keeps only
  one); `GpuContext::is_device_lost` and `App::on_device_lost` are the
  supported way to observe the loss.

## Contract 10 — Macro Paths (`::rui::__rt::…`)

- Macro expansions always produce paths under `::rui::__rt::…`.
- `rui-core` provides `__rt` with the submodules `reactive`, `view`, `events`,
  `style`, `access` and `tree` as well as direct re-exports of the frequent types: `Event`,
  `EventCtx`, `InputEvent`, `Modifiers`, `AccessRole`, `Callback`, `signal`, `Signal`,
  `Memo`, `Prop`, `IntoProp`, `IntoCallback`, `AttrValue`, `TreeHandle`,
  `DirtyFlags`, `BuildCx`, `NodeId`, `NodeKind`, `SourceLocation`, `Children`,
  `Children`-Builder, `div`, `text`, `rich_text`, `img`, `svg`, `component`,
  `ComponentView`, `For`, `Show`, `Switch`, `Element`, `ElementPatch`, `AnyView`,
  `View`.
- `rui` re-exports `__rt` unchanged (`pub use rui_core::__rt;`).
- Crates without a facade, in particular `rui-primitives`, write at the crate root
  `extern crate rui_core as rui;`. This way `::rui::__rt::…` also resolves there; a test
  in `rui-primitives` checks exactly that.

## Planned Macro Syntax and Expansions

The parsers and generators are implemented by the `macros` task; the following
expansions describe the target picture.

### `view!`

Syntax:

- Intrinsic tags (`div`, `text`, `rich_text`, `img`, `svg`) become builders from
  `::rui::__rt::view::…`. Further HTML-like tags map to `div` with
  matching attributes/roles for now (`<a>` gets role `Link`, `<span>` is a plain
  `div`, and inside `<rich_text>` both act as inline elements). The implicit
  tag roles come from `rui_template::TAG_ROLES`. An explicit `role` attribute
  replaces the tag role: a known string literal becomes the explicit role, an
  unknown string literal is a compile error (`RUI3007`), and a dynamic value
  resolves at runtime — a known role name wins, any other value falls back to
  the tag role (emitted as `.role_fallback(…)`).
- `class="…"` is parsed at compile time, checked against utility table and theme
  and becomes `Class::from_static(source, &[…])` with static `StyleDecl`s. Unknown
  classes, missing tokens and wrong variants are compile errors with suggestion.
  `class={expr}` passes a dynamic `Class` (or via parser a runtime string
  with warnings) to `.class(expr)` (accepts `IntoProp<Class>`).
- Conditional classes: `class:bg-red-500=has_error` becomes
  `.class_if(has_error, Class::… )`; the condition may be a `Prop<bool>`
  (`Signal`/`Memo`/closure) so that the switch stays reactive.
- `on:press=handler` becomes `.on(::rui::__rt::events::Event::Press, handler)`; on
  components, `on:press` becomes the prop `on_press` (`Callback`). `on:*` covers all
  variants of `Event`.
- Remaining attributes like `data-state="open"` or `attr={expr}` become
  `.attr("data-state", value)`; values run through `IntoProp<Option<String>>`; `bool`
  switches attributes on/off (`false` removes).
- Children: tags and blocks become `.child(…)`; `{children}` passes `Children` on as
  a fragment; text literals become text nodes.
- `as_child`: the child is mounted and the rest of the attributes is applied as `ElementPatch` to
  the first real element (`BuildCx::mount_as_child`).
- Components (`#[component]`) and primitive parts are called with named props.
  Paths like `dialog::Root` or `primitive::Pressable` are resolved like in Rust in
  scope; all runtime helpers produced by the macro come from
  `::rui::__rt::…`.

Components in `view!`:

```rust
view! {
    <dialog::Root open=x>
        <dialog::Trigger as_child>
            <Button variant=Variant::Outline>"Open"</Button>
        </dialog::Trigger>
    </dialog::Root>
}
```

becomes:

```rust
{
    let __rui_props = dialog::RootProps::builder()
        .open(::rui::__rt::IntoProp::into_prop(x))
        .children(::rui::__rt::Children::new().child(/* … */))
        .build();
    ::rui::__rt::component_call(
        "dialog::Root",
        ::rui::__rt::SourceLocation::new(file!(), line!(), column!()),
        move || dialog::Root(__rui_props),
    )
}
```

The props and children are built eagerly when evaluating `view!`; only the
component call and the body are moved into the `move` closure. The body runs
only in `mount` in its own child owner, never when building the props. The eager
evaluation allows several siblings with the same non-`Copy` variable as well as
components in `<Show>` and `<For>` closures.

`component_call` yields the source location of the call site. A `#[component]` callee
takes over this location in its own scope (see `component_def` below); a
hand-written component without macro mounts the scope nodes itself — this way exactly one
scope node with name and call-site source location arises per component call instead of two.

### `#[component]`

```rust
#[component]
pub fn Button(
    #[prop(default)] variant: Variant,
    #[prop(default)] size: Size,
    class: Class,
    on_press: Callback,
    children: Children,
) -> impl View
```

The `macros` task replaces the pass-through attribute with:

- `ButtonProps` with a builder (`ButtonProps::builder()`, setter per prop,
  `build()`) and `fn Button(props: ButtonProps) -> impl View`.
- `name: Prop<T>` and `name: impl IntoProp<T>` bind a `Prop<T>` in the body; the
  setters accept all `IntoProp` forms (value, `Signal`, `Memo`, `Prop`, closure,
  for `String` also `&'static str`). Correspondingly, `class: Prop<Class>` or
  `impl IntoProp<Class>` binds a `Prop<Class>`.
- Simple parameters `name: T` and `class: Class` bind `T` or `Class`. Their
  setters accept only static values (`T` itself, for `String` also
  `&'static str`) and reject `Signal`, `Memo`, `Prop` and closures with a
  compile error that refers to `Prop<T>` or `Prop<Class>`. Integer literals
  like `count=42` continue to be derived from the parameter type.
- Optional props: `#[prop(optional)]` uses `Default`; `#[prop(default = expr)]`
  sets an explicit default; `Option<T>` is `None` by default and accepts
  `T` (for `String` also `&'static str`), closures with `Option<Callback<A>>` as well as
  passed-through `Option` values.
- Callback parameters (`Callback`, `Callback<A>`, `impl IntoCallback<A>`, `impl Fn…`)
  use `IntoCallback<A>` (`Fn()` or `Fn(A)`); `children` becomes `Children`.
- `class_if`: with `class: Class`, condition (`bool`) and class are static; with
  `class: Prop<Class>`, condition and class are reactive via `IntoProp`.
- `on:press` on a component becomes the prop `on_press`; unknown props are a
  compile error. Required props without default are enforced via marker types in the builder;
  a missing required prop is a compile error with prop and
  component name.
- The function body is encapsulated in `::rui::__rt::component_def(name, SourceLocation,
  || …)` and runs only in `mount`. On a call from `view!`, the
  scope takes over the source location of the call site (`component_call`); on a direct
  call, the definition site remains; the scope node also carries the
  component name (`Node::component_name`).
- `#[derive(Store)]` receives visibility and generics of the original struct; store fields
  and accessors take over the visibility of the respective fields. Generic fields
  get the necessary `Debug`/`'static` bounds only in the impl blocks.

Hand-written example without macro (as a test in
`crates/rui-core/tests/contracts_round2.rs`):

```rust
#[derive(Clone)]
struct ButtonProps {
    class: Prop<Class>,
    label: Prop<String>,
    on_press: Callback<()>,
}

impl ButtonProps {
    fn builder() -> ButtonPropsBuilder { /* defaults, setters with IntoProp/IntoCallback */ }
}

fn Button(props: ButtonProps) -> impl View {
    let ButtonProps { class, label, on_press } = props;
    div()
        .class(class)
        .label(label)
        .on(Event::Click, move |_cx| on_press.invoke())
}

let view = component(
    "Button",
    SourceLocation::new("button.rs", 12, 1),
    || Button(ButtonProps::builder().class(Class::EMPTY).label("OK").on_press(|| {}).build()),
);
```

### `variants!`

Syntax:

```rust
variants! {
    ButtonStyle {
        base: "inline-flex items-center justify-center gap-2 rounded-md text-sm font-medium
               transition-colors focus-visible:ring-2 disabled:opacity-50",
        variant: {
            default: "bg-primary text-primary-foreground hover:bg-primary/90",
            outline: "border border-input hover:bg-accent",
            ghost:   "hover:bg-accent",
        },
        size: { sm: "h-8 px-3", md: "h-9 px-4", lg: "h-10 px-6" },
    }
}
```

Expansion (target picture of the `macros` task):

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant { Default, Outline, Ghost }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size { Sm, Md, Lg }
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonStyle { variant: Variant, size: Size }

impl ButtonStyle {
    pub fn new(variant: Variant, size: Size) -> ::rui::__rt::style::Class {
        // base plus the selected classes per axis; each utility compile-checked
        ::rui::__rt::style::Class::from_static("…", &[/* checked StyleDecls */])
    }
    pub fn merge(self, class: ::rui::__rt::style::Class) -> ::rui::__rt::style::Class {
        self.class().merge(class)
    }
}
```

The axis names become PascalCase enums with PascalCase variants; `new` takes the
axes in declaration order and yields a `Class` that is merged via
`merge(class)` with the caller's own class (`class` wins).

### `#[story]`

```rust
#[story]
pub fn outline() -> impl View {
    view! {
        <Button variant=Variant::Outline>"Outline"</Button>
    }
}
```

`#[story]` registers a story with name and function in the linker section; the name is
the function name by default and can be overridden with `#[story(name = "…")]`.
The ID is `concat!(file!(), ":", line!(), ":", column!())`. `cargo rui screenshot button
--story outline` finds and renders it; headless rendering uses the same
`HeadlessApp`/`Command::Screenshot` path as `rui-test`.

### Linker Sections (Screenshot and Hot Reload Contract)

`#[story]` and `view!` (debug builds only) register their entries as `#[used]`
statics in own linker sections. Section names and `#[repr(C)]` layout are the
contract for the later screenshot and hot reload tasks:

```rust
#[repr(C)]
struct RuiStoryEntry {
    name: &'static str,
    id: &'static str,
    build: fn() -> ::rui::__rt::AnyView,
}

#[repr(C)]
struct RuiTemplateEntry {
    id: &'static str,
    description: &'static str,
}
```

- Linux: `rui_stories` and `rui_templates` are valid C identifiers (without a leading
  dot) so that the linker creates `__start_…`/`__stop_…` symbols.
- macOS: `__DATA,__rui_stories` and `__DATA,__rui_templates`.
- Windows: `.rdata$rui_stories$m` and `.rdata$rui_templates$m`; the `$` grouping
  allows start and end sentinels in `.rdata$rui_stories$a`/`.rdata$rui_stories$z`
  or `.rdata$rui_templates$a`/`.rdata$rui_templates$z`.
- The IDs are `concat!(file!(), ":", line!(), ":", column!())`; the entries contain
  only `&'static str` and function pointers so that readers can scan them over the
  section without allocation.
- Windows is verified on no real linker; the names and the
  sentinel grouping follow the contract, and zeroed `$` filler slots are skipped based on
  their raw bytes (unit test).
- Linux is verified on x86_64 in a Debian container (rustc 1.100.1) with debug and
  release builds against rust-lld 23.1.5 (default `-fuse-ld=lld`, additionally with
  explicit `-Wl,-z,start-stop-gc`) and against GNU ld (bfd):
  `tests/story_reader.rs` ran through with 6 passed tests each, and
  `cargo rui screenshot --list` of a probe project listed all stories. The
  `#[used]` statics of `rui_stories` (9 entries incl. sentinels, 360 bytes) and
  `rui_templates` (7 entries, 224 bytes) remained fully
  intact despite `--gc-sections`; no macro or sentinel intervention was necessary.

### Story Runner and `cargo rui screenshot`

The reader of the linker section lives in `rui-test` (`story_section.rs`): the only module in
`rui-test` with local `#![allow(unsafe_code)]`, SAFETY comments and tests. It reads
the boundaries of the section (Linux `__start_rui_stories`/`__stop_rui_stories`, macOS
`section$start$__DATA$__rui_stories`/`section$end$__DATA$__rui_stories`, Windows the
addresses of the sentinels in `.rdata$rui_stories$a`/`.rdata$rui_stories$z`), copies the
entries immediately into own values and filters out the empty sentinel entries; an empty
section yields an empty list; zeroed filler slots between entries are skipped based on
their raw bytes (without reading a `StoryEntry`), and a section length that is not a
multiple of the entry size is an error instead of silently yielding an empty list.
`rui::test::stories()` yields per story `name`, `id`, `source_file` (normalized to `/`)
and `component` (file stem, e.g. `button`), sorted by
`(source_file, id, name)`. `rui::test::render_story` calls the story function, mounts
the view with `HeadlessApp::new_with_dark_mode` (dark mode is applied via
`WindowEvent::ThemeChanged` before the first frame so that `transition-colors`
does not start from light to dark), advances the virtual clock in 16 ms steps until
`animations_idle()` (upper limit 5000 ms; endless animations like `animate-spin` are
photographed deterministically at the fixed virtual time) and executes
`Command::Screenshot`. The PNG is composited over opaque black: the real
default window clears its opaque surface to transparent pixels, which the screen shows as
black. Without a background class, the image content is therefore opaque black (not
transparent or white) and corresponds to the window; in dark mode, components with
light dark text colors remain readable because the same black ground as in the window applies. Stories
with a different background continue to set `bg-*`.

`cargo-rui` binds neither wgpu nor user code. It determines with
`cargo metadata --no-deps --format-version 1` the `workspace_root` and `target_directory`
(the environment variable `CARGO` is respected if set) and creates a small
Cargo package under `<target_directory>/rui-runner/<package>-<hash12>`. The folder name contains
a SHA-256 hash of the canonical project path so that workspace members do not
overwrite each other and no foreign `<project>/target` is created. The manifest has its own
`[workspace]`, `[[bin]]` `rui-screenshot-runner-<hash12>` (cargo puts the binaries of all
packages with one target directory into one folder, so parallel runs need different names), a path dependency on the
user's library and the complete `rui` specification from `Cargo.toml` or, with
`workspace = true`, from `[workspace.dependencies]` (including `git` with `branch`/`tag`/`rev`,
`registry`, `package`, `features` and `default-features`; member `features` are
merged; member `default-features` overrides the workspace value; relative
paths are made absolute). `[patch]` of the workspace root is taken over with paths made absolute,
and the `Cargo.lock` of the workspace root is copied into the
runner folder as a starting point so that stories use the same versions as the app. The
generated runner contains `extern crate <lib> as _;`; Rust links the rlib and the
`#[used]` story statics of the user library remain intact, as do stories from
path dependencies that the user library links. Because the runner is its own package,
`file!()` IDs of path dependencies are emitted as absolute paths; component
resolution therefore compares exactly, via path suffix on
`<ui_dir>/<name>.rs` and finally via unique file stem.

`cargo-rui` starts `cargo` and the runner exclusively with argument lists
(`std::process::Command`), never via a shell. Within one `screenshot` call,
the runner is built once. `cargo build` runs with piped stderr, which is passed live and
unchanged through to stderr; the tail remains for error messages,
compiler diagnoses are read from the JSON stdout. With `--json`, stdout remains exactly one
valid JSON document. IDs and output paths do not go to the runner as arguments,
but as hex-encoded lines in a request file in the working folder
(`work-<pid>-<n>` under the runner folder, cleaned up afterwards); this way there is no
argv length limit. The runner speaks a JSON file protocol (`list` and `render`) and
writes results atomically after each story (including `current` ID). Each story is
rendered individually in `catch_unwind` (with silent panic hook) so that a panicking story
does not lose the remaining results. If a story terminates the process (`abort`, `exit`,
stack overflow), the parent marks the current story as the guilty story with
`RUI0031` and restarts the runner for the remaining stories; already written
results remain intact. A hanging story is terminated after the time limit per story
(default 60 s; `RUI_STORY_TIMEOUT_MS` in milliseconds overrides it) and reported with
`RUI0030` including the limit; afterwards the remaining stories continue.
Error codes: `RUI0024` selection (unknown/ambiguous/invalid), `RUI0025` runner not
buildable, `RUI0026` runner/protocol error, `RUI0027` no GPU adapter or render error,
`RUI0028` story panicked, `RUI0029` invalid render options or scaled image size above
16384×16384 (width times scale and height times scale, rounded up, are checked before the
runner start), `RUI0030` time limit per story exceeded, `RUI0031` story terminated the
runner process.

CLI: `cargo rui screenshot [component] [--story <name> | --all | --list] [--size WxH]
[--scale <f>] [--dark] [--out <dir>] [--json] [--dry-run]`. A component is resolved via
`[ui] dir` + `<name>.rs`; unknown or ambiguous names name suggestions.
A relative `--out` is resolved against the project root. Without `--out`, the CLI writes
to `<target_directory>/rui-screenshots` (from `cargo metadata`); files as
`<sanitized_component>/<sanitized_story>.png` (ASCII alphanumeric, `-`, `_`; everything else
becomes `_`; empty names become `stories`/`story`; collisions receive `-2`, `-3`; long
names an 8-digit SHA-256 suffix; Windows device names a `_`). `--dry-run` builds the
runner for listing but does not render and writes nothing. `--list` needs no GPU.
`--json` yields stable schemas: list `{"ok":true,"command":"screenshot","mode":"list",
"stories":[…]}`; render `{"ok":…,"command":"screenshot","mode":"render","dry_run":…,
"dark":…,"scale":…,"size":{"width":…,"height":…},"out":…,"results":[…]}`, per result
`name,id,source_file,component,status` (`rendered`/`planned`/`panicked`/`failed`), `path`,
on success `width`/`height`, on errors `code`/`message`; on partial errors `results` remains
complete; exit code 1 with top-level `code`/`message`.

Reusable library API in `cargo_rui::screenshot` (for inspect and hot reload):
`StoryInfo { name, id, source_file, component }`, `RenderOptions { width, height, scale,
dark }`, `StoryImage { width, height, png }`, `StoryRenderOutcome::{Rendered { story, image },
Failed { story, code, message }}`, `list_stories(project_root: &Path) ->
Result<Vec<StoryInfo>, Error>`, `render_stories(project_root: &Path, stories: &[StoryInfo],
options: &RenderOptions) -> Result<Vec<StoryRenderOutcome>, Error>`, `render_story(
project_root: &Path, story: &StoryInfo, options: &RenderOptions) -> Result<StoryImage, Error>`.
`render_stories` renders a batch in one runner call; individual errors remain as
`Failed` in the list. Invalid options (including `width * scale`/`height * scale`
above 16384) yield `RUI0029` before the runner start.

The runner is verified on macOS with `-Wl,-dead_strip` (section boundaries via
`section$start$`/`section$end$`, stories from several modules and from a
path dependency). On Linux (x86_64 container, rustc 1.100.1), both
`tests/story_reader.rs` (debug and release, each with rust-lld and GNU ld) and
`cargo rui screenshot --list` ran against a probe project with all three stories,
including the template section in the debug build. Windows is not tested against a real
linker; the names, sentinels and sentinel address ranges follow the contract above.

### Template Comparison and Hot Reload Patches (`rui-template`)

`rui-template` bundles the shared `view!` parser (also used by `rui-macros`)
with the file scan (`scan_file`) and the comparison `diff_source(baseline,
current)`. The comparison works only on source text and yields pure data (strings,
numbers, enums, no `syn` types) so that patches can be serialized later.
File watching, `cargo rui dev`, transfer and applying in the `UiTree` are not
part of this crate.

- **Scan and positions:** `scan_file(file, source)` finds all `view!`, `tw!`
  and `variants!` calls, also qualified as `rui::view!`, in closures,
  components, macro arguments and nested in expressions of a `view!`.
  `macro_rules!` bodies do not count as target macros. Positions are 1-based for
  line and character column and match `line!()`/`column!()`; this is proven by
  `fixtures/hello/tests/template_positions.rs` with a real `view!` call in a
  CRLF file with umlauts before the tag. The file name comes from the caller. The crate does not
  check classes (that is taken over later by `rui_style::parse_class` with theme).
- **Formal equality:** normalized tokens without comments and
  layout are compared. Pure formatting, comments and shifted lines yield
  `DiffOutcome::Unchanged`. A syntax error in baseline or current file yields
  `DiffOutcome::SyntaxError` with message and optional position, never a panic
  or patch.
- **Baseline and addressing:** every patch names positions from the baseline of the
  last build, never positions of the new file. An element or a component
  is addressed via the baseline tag position (`SourcePosition`, matching
  `SourceLocation` from `view!`). Child lists carry a `ParentAnchor`:
  `Element` with baseline tag position; `Template` for lists without a parent element
  (children of a root fragment, root text of a `view!` block, children of
  root `for`/`show`). The `path` of a `ChildList` consists of baseline indices
  of transparent containers (fragment, `for`, `show`); with a root `for`/`show`
  it begins with `[0]`; root text uses the template anchor with `child_index` 0.
  Components are addressed like elements; their children are compared like element children.
- **Classes:** static `class` literals on elements and components yield
  `Patch::Class` (change, addition, removal). For components, only static
  `class` literals and the renaming of an existing `class:name=condition` with
  unchanged normalized expression are patchable; every other prop change on a
  component (static attributes, handlers, `as_child`, dynamic class,
  added/removed props) as well as several `class` attributes with differences
  yield rebuild. `class:name=condition` is assigned via the normalized condition;
  change of the expression or duplicate conditions with differences yield
  rebuild; a unique name change with equal condition yields `Patch::ConditionalClass`.
  Dynamic class expressions are only compared: equal source, equal
  nested macros and equal length yield no change; otherwise rebuild.
- **Text, attributes, subtrees:** static text is addressed via `ChildAddress`
  and changed as `Patch::Text`, inserted (`old: None`) or removed (`new: None`);
  this also applies to root text and text directly under fragments, `for` and `show`.
  Static attributes (string, number, bool, `test_id`, `label`, `role`; `test-id` and
  `node-ref` are canonicalized) yield `Patch::Attribute`. Static intrinsic
  subtrees (only intrinsic elements without expressions, handlers, components, `for`/
  `show`, `as_child` or conditional classes; duplicate static attributes and several
  `class` attributes exclude the subtree) are paired exactly via `StaticElementSpec`:
  value changes are reported as class, attribute or text patch instead of
  replacement. Multiple children are paired via a sequence of anchors (non-static
  elements, fragments, `for`, `show`, expressions); the anchor sequence must remain
  equal, otherwise rebuild. Structural changes are reported as `Patch::InsertSubtree`
  (complete description), `Patch::RemoveSubtree`, `Patch::MoveSubtree` or
  `Patch::Text` without old/new value.
- **Order and indices:** value patches stand before structural patches.
  Structural patches are produced depth-first post-order; indices refer to
  the working list after earlier structural patches of the same list
  have been applied. `MoveSubtree` removes the entry at `from_index` and inserts it
  at `to_index` into the shortened list; only static elements are moved,
  text and anchors remain standing; blocking elements are moved around them.
  If the list cannot be transformed into the target order, the result is rebuild.
  Inserted subtrees have no baseline position.
- **`tw!` and `variants!`:** only literal value changes are patchable
  (`Patch::ClassText` with macro kind, baseline call position of the macro name,
  literal index, semantic key `argN` or `Style.base`/`Style.axis.variant`,
  old and new class text). Changed signatures, count or keys of the
  literals yield rebuild. Nested templates in expressions are compared recursively
  provided the outer structure remains unchanged.
- **Rebuild:** every change outside the templates, a changed order of
  `view!`/`tw!`/`variants!` calls, changed expressions, handlers, `for`/`show`
  headers, component props, dynamic attributes/children, switch between static
  and dynamic, duplicate attributes/conditions or non-mappable reorderings
  yield `DiffOutcome::RebuildRequired` with understandable reason and source position.
  If individual patches are still valid, they stand in the field `patches`; in case of doubt,
  rebuild instead of patching wrongly.
- **Consecutive changes:** the comparison is stateless and always compares
  against the build's baseline. A change that is taken back to the baseline state
  again yields `DiffOutcome::Unchanged` and restores the
  original state. For intermediate states: first send changes against the
  baseline; after a rebuild, the new file becomes the baseline.
- **Feature `source-scan`:** `scan_file`, `diff_source` and `span-locations` of
  `proc-macro2` hang on the default feature `source-scan`. `rui-macros` depends with
  `default-features = false`; `cargo tree -p rui-macros -e features -i proc-macro2`
  shows no `span-locations`; `cargo tree -p rui-template -e features -i proc-macro2`
  shows it via `source-scan`. This way only tools carry the line/column tracking
  along; normal macro builds do not. The `view!` error codes, texts and spans remain
  unchanged.

### Applying the Patches in the Tree (`rui_core::hot_patch`)

`rui-template` yields only data. They are applied by `rui-core`; the facade
translates the patch types. `rui-core` does not know `rui-template`:
`crates/rui-core/src/hot_patch.rs` mirrors the patch data as
`Clone + Debug + PartialEq` types (`HotPatch`, `HotLocation`, `HotParent`,
`HotChildList`, `HotChildAddress`, `HotAttrValue`, `HotStaticElement`, `HotClassMacro`)
and holds an override table per `UiTree` (`HotOverrides`).

- **Addressing:** `HotLocation { file, line, column }` compares with the
  `SourceLocation` that `view!` stores in `Node::source_location`. The file name is
  `Cow<'static, str>` because patches come from a dev server with read file names.
  A patch applies to **all** nodes with matching position, because the same
  component can be mounted multiple times. `HotParent::Element` addresses child lists
  (baseline tag position) plus optional `path` from indices of transparent containers.
- **Table per `UiTree`, not global:** every tree owns its nodes; multiple
  windows and tests thereby remain independent, and a transport gives the table
  exactly to the tree that needs it. `HotOverrides` is `Clone`: an app with multiple
  windows installs the same table per tree via `UiTree::set_hot_overrides`.
- **Applying:** `UiTree::apply_hot_patches` changes only node contents (class bindings,
  attributes, `label`, `test_id`, `role`, text, children), marks the affected nodes
  `STYLE`/`LAYOUT`/`PAINT`/`ACCESS` dirty and requests a frame. Style and layout
  are computed exclusively by the next frame; the patch path pushes nothing past the
  frame flow.
- **Replacement per file:** `UiTree::replace_hot_overrides_for_file` applies an update
  as replacement of the overrides of its file: the value patches recorded for the file
  are first applied inversely (the nodes return to their
  baseline values) and removed from the table; afterwards the new
  patches are applied and recorded. An empty patch set thereby restores the
  baseline state of the file without restart; identical patches are a no-op;
  overrides of other files remain untouched.
- **Classes:** `HotPatch::Class` replaces the unconditional binding whose source text corresponds to the
  old literal, appends one at `old: None` and removes it at
  `new: None`. `ConditionalClass` hits the conditional binding with equal
  source text; the normalized condition expression serves only as documentation. New
  class texts are parsed by `rui_style::parse_class` (with `Theme::default()`); an unknown
  class name lands as "not applicable" in the report instead of in the tree.
- **`tw!`/`variants!`:** their result is a `Class` value without runtime position.
  `HotPatch::ClassText` therefore replaces the literal text as a whole token in the
  class bindings of the nodes (`p-4` does not hit `p-4x`); per binding, the first
  occurrence is replaced. Static bindings are replaced by the parsed value;
  reactive bindings keep their binding — a wrapper substitutes the text each
  time the binding is evaluated, and repeated patches update the substitution
  list of the existing wrapper instead of growing a chain of wrappers. A patch
  whose exact inverse is already in the substitution list cancels the last such
  entry, whatever the binding currently evaluates to — this is how
  `replace_hot_overrides_for_file` reverts a recorded patch — and an emptied
  list restores the original binding and drops the wrapper. Wrappers of removed
  nodes are dropped when the tree frees the node, and every binding of a node
  is checked and parsed before any of them changes.
- **Attributes:** `label`, `test_id`, `role` and free attributes are set,
  overwritten or removed (`Bool(false)` removes, like with the macro). `src`,
  `alt` and `markup` are routed to the node kind that consumes them (the `src`
  and `alt` properties of an `Image` node, the `markup` of an `Svg` node)
  instead of becoming generic attributes; on every other node kind they stay
  generic attributes, exactly like the baseline macro expansion. Removing
  `src`, `alt` or `markup` from such a node yields "not applicable", because a
  rebuild is required. Role names
  come from the same table as the inspect query. An unknown role or the
  removal of a role yields "not applicable", because the implicit tag role cannot be
  reconstructed without rebuild.
- **Text and children:** `HotPatch::Text` replaces, inserts or removes a text child at
  an index of the child list (replace only if the old or already the new
  text stands there). When the parent anchor is a `<text>` or `<svg>` node, the
  content lives in the anchor itself: a patch at index 0 replaces, fills or
  empties that content, and any other index yields "not applicable".
  `InsertSubtree`, `RemoveSubtree` and `MoveSubtree` change existing
  children; inserted static subtrees mount with the same builders as the
  compiled baseline: `<text>`, `<img>` and `<svg>` become text, image and SVG
  nodes, and every other tag becomes a `div` with the implicit role of its
  tag. The tag-to-role table lives in `rui-template` (`TAG_ROLES`, next to the
  parser) and is mirrored in `rui-core` (`tree::TAG_ROLES`), which cannot
  depend on `rui-template`; a test in the `rui` facade compares both tables.
- **Nodes mounted later:** value patches (class, conditional class, attribute,
  text replacement, `ClassText`) remain in the table, and `Element::mount` reads them
  via `apply_hot_mount_overrides` / `apply_hot_mount_child_overrides`. Nodes from
  `Show`, `For`, `Presence` or `Portal` thus start with the overrides. Structural
  patches apply once, because the source text of a later mount still contains the old
  structure.
- **Report:** `HotApplyReport` separates `applied`, `no_targets` (position, binding or
  child not mounted) and `unsupported` (reason in plain text). No new error codes
  arise: the report is not a user diagnosis path.
- **Facade:** `rui::hot_reload` (feature `hot-reload`) converts with `convert_patch`,
  `update_from_diff` and `patches_for` into `rui_core::hot_patch` types and yields
  `HotUpdate` (`Unchanged`, `Patches`, `RebuildRequired`, `SyntaxError`). The
  file names of the baseline must be supplied by the caller, because template positions carry only
  line and column.
- **End-to-end test:** `crates/rui/tests/hot_reload.rs` builds the baseline fixture, reads
  the changed source text as diff input, checks classes and computed style,
  `RebuildRequired` on a structural change, the overrides of newly mounted
  `Show`/`For`/`Presence`/`Portal` content and (with GPU adapter) the changed
  recording. A self dev dependency in `crates/rui/Cargo.toml` activates the feature
  for the tests so that `cargo test --workspace` executes them.
- **Transfer and dev server:** file watching, `cargo rui dev` and the
  transfer between processes are implemented since the dev server step; see
  [dev server and transfer](#dev-server-and-transfer-cargo-rui-dev). The types
  were prepared for this: `Clone`, `Debug`, `PartialEq`, no new dependency in
  `rui-core`.
- **Boundaries:** lists with `HotParent::Template` (root of a `view!` block) have
  no runtime position and report `no_targets`; `for`/`show` anchors are resolved via the
  child indices and report `no_targets` if the `path` does not match.
  Value patches on component call sites (e.g. a changed static
  `class` literal on `<Card …>`) also report `no_targets`: the call position
  is carried by the component's scope node; the class lies on the root element in the
  component body with definition site. Value patches thereby remain in the
  override table and appear in the apply report; `cargo rui dev` does not automatically
  rebuild for `no_targets` (the message stands on the app's stderr).

### Dev Server and Transfer (`cargo rui dev`)

`cargo rui dev` is the dev side of hot reload stage 1 (classes and `view!` templates
without recompiling; stage 2 subsecond is not part of it). The command builds the app
of the current package, starts it and reloads changes to classes and templates into the
running process.

- **Diff location — decision:** the comparison runs in the app via
  `rui::hot_reload::patches_for` (feature `hot-reload`, pulls in `rui-template` with `syn`
  only in dev builds). `cargo rui dev` sends file name, baseline
  and current source text per change over the loopback connection; the app computes the
  `HotUpdate` and answers with the result. Reasoning against the alternative (diff
  in `cargo-rui`): (1) no new dependency edge `cargo-rui → rui-template`; the
  CLI remains without `syn`; (2) `rui-core` and `rui-template` remain serde-free — a
  serialization of the `HotPatch` types would require serde in `rui-core`, which its
  dependency contract forbids; only source text strings go over the wire;
  (3) the patch conversion (`convert_patch`, `update_from_diff`) exists exactly
  once in the facade instead of twice in CLI and app. Costs: `syn` lands
  feature-gated in the dev binary, and per change the full source texts travel over
  loopback (small files, dev only).
- **Feature forwarding:** the build runs with `--features rui/hot-reload` (Cargo's
  `package/feature` syntax for direct dependencies). Prerequisite is a
  dependency named `rui` in the package; if it is missing or renamed
  (`package = …`), the command aborts with RUI0034 and names the remedy. Users
  can alternatively set the feature permanently in their Cargo.toml.
- **Flow:** `cargo metadata --no-deps` determines package, workspace root and
  binary targets (exactly one binary or `--bin <name>`, otherwise RUI0033). After every
  successful build (`cargo build --message-format=json-render-diagnostics
  --features rui/hot-reload --bin …`, stderr passed through live, `executable` from the
  JSON artifacts, diagnosis tail on RUI0035), the command reads all `src/**/*.rs`
  of the package as baseline, chooses a free loopback port, creates a
  session token and starts the binary with `RUI_HOT_RELOAD_ADDR` and
  `RUI_HOT_RELOAD_TOKEN` in the environment. The token is never logged.
- **Polling and baseline:** checking happens with a fixed period (default 500 ms,
  `--poll <ms>`) via content comparison of all `src/**/*.rs` of the package. The baseline
  remains constant during a session (contract of `diff_source`: always compare against the
  build state); after a rebuild it is read anew. New files
  have an empty baseline; deleted ones an empty actual state.
- **Transport and security:** like with the inspect server, only the app binds to
  `127.0.0.1` (address from the environment variable), and every connection
  authenticates itself in the first frame with the token (64 hex characters from 32 bytes
  of OS randomness via `getrandom`, newly used in `cargo-rui`; comparison in constant
  time; with a wrong token the connection is closed). Per connection,
  one own thread runs. Frames are `u32` big-endian length prefix plus payload (max.
  16 MiB). Update frame: command byte `1`, then three length-prefixed UTF-8 strings
  (file name, baseline, actual state). Answer frame: `0` unchanged, `1` patched plus
  `u32` count, `2` rebuild necessary plus reason, `3` syntax error plus message.
  If the app cannot reach the listener (e.g. missing feature), the command warns and
  the session continues without hot reload; if the connection breaks in the middle of the
  session, likewise.
- **File names:** the file name in the update is relative to the workspace root with
  `/` separators — exactly the form that `file!()` reports in the build (Cargo compiles
  workspace members from the workspace root). On Windows,
  `file!()` contains backslashes; the app therefore resolves the patch file names before applying
  against the `SourceLocation` files compiled into the tree (separator
  normalized, only in the UI thread where the tree is accessible).
- **App side:** `rui::hot_reload::dev::DevListener` exists only with feature
  `hot-reload` and becomes active only when both environment variables are set. It
  receives the updates, computes the diff in the connection thread and places the
  `HotUpdate`s into a queue whose waker wakes the event loop. `App::run` wires
  via a small `DevHook`: `start(waker)` in `AppHandler::ready`,
  `poll(&mut tree)` in `AppHandler::wakeup` — the patches are thus applied in the UI thread
  between frames onto the tree (onto all with multiple document roots),
  mark the nodes dirty and request the next frame via the frame callback;
  no access to the tree from foreign threads takes place. Every update
  replaces the overrides of its file via `replace_hot_overrides_for_file`; also
  `Unchanged` updates are enqueued so that a file reset to the build state
  loses its overrides without restart. `app.rs` is minimally touched
  at four places (field, construction, `ready`, `wakeup`); IME and
  focus code remains untouched.
- **Rebuild:** if the app reports `RebuildRequired`, the command names the reason on
  stderr and automatically rebuilds without `--no-rebuild`: terminate and reap the child, rebuild,
  new baseline, new port and new token, restart. On `SyntaxError`
  there is only the message with reason; the session continues. `--no-rebuild`
  switches off the automatic restart (warning with hint).
- **Outputs:** progress live on stderr (text mode); `--json` collects the
  events (`build`, `started`, `patched`, `unchanged`, `rebuild-required`,
  `rebuild`, `syntax-error`, `warning`, `app-exited`) into a stable document that appears on
  stdout at session end; the app output is thereby redirected to stderr
  so that stdout remains pure JSON. Exit codes like with the other commands: 0 on
  clean app end, 1 with RUI code on errors, 2 on usage errors. Ctrl-C
  terminates the command; the child runs in the same console or process group and
  receives the signals along.
- **Error codes:** RUI0032 project not resolvable, RUI0033 no or ambiguous
  binary, RUI0034 `rui` dependency missing or renamed, RUI0035 build
  failed (diagnoses in the message), RUI0036 app not startable or terminated with
  status unequal 0. The placeholder code RUI0017 is omitted.
- **Boundaries:** changes during a running build can produce patch positions
  that the compiled state no longer hits (value patches remain in the
  override table; rebuild in case of doubt). The app runner holds one tree; apps with
  own trees per window would have to install the override table per tree
  (prepared via `UiTree::set_hot_overrides`). Value patches without target (`no_targets`,
  e.g. at component call sites) do not automatically trigger a
  rebuild in `cargo rui dev`; the apply report on the app's stderr names them.
- **Tests:** `crates/rui/tests/hot_reload_dev.rs` (real loopback transport against
  `DevListener` and a real `UiTree` with compiled `view!` fixture:
  file change → patch arrives → node has new class; wrong token is
  rejected; `RebuildRequired` with reason; unchanged state); unit tests of the CLI
  (`cli/cargo-rui/src/dev.rs` and `cli/cargo-rui/src/dev/`: polling recognizes
  changes, new and deleted files; `RebuildRequired` triggers build and restart with fake process;
  `--no-rebuild` warns; syntax error without rebuild; missing
  listener degrades to warning; wire codec; token generation) and
  `cli/cargo-rui/tests/dev.rs` (real `cargo rui dev` on a fixture project with
  real `rui` app without window: feature forwarding, build, start, polling,
  transport, patch in the tree, clean session end).

### Macro Status in M0

| Macro | Status | Scope |
| --- | --- | --- |
| `#[component]` | implemented (`macros`) | props struct, builder, defaults, `component` encapsulation, source location |
| `#[story]` | implemented (`macros`) | story registration via linker section on Linux, macOS and Windows |
| `view!` | implemented (`macros`) | parser, checked classes, source locations, debug template descriptions |
| `variants!` | implemented (`macros`) | enums with default, style struct with `new`, `class` and `merge` |

## M0 Status and Stubs

| Crate | Functional in M0 | `todo!()` / Stub (Task) |
| --- | --- | --- |
| `rui-style` | All types, `const` construction, `resolve` with collision-free variant order, `merge`, `Theme` defaults, diagnostics, split transform/gradient/transition/shadow/grid fields, `parse_class` (all v0.1 utility groups, variants, arbitrary values, tokens), `Theme::from_toml`/`from_toml_file`, `import_css_theme` (incl. `ThemeImport`/`ThemeWarning`), `utility_catalog`, contrast computation | – |
| `rui-core` | `geom`, `reactive` (incl. `flush_effects`, local `spawn_local`/`resource` executor with waker/`SignalSender`, `IntoProp`, `IntoCallback`), `view`/`tree` (incl. `TreeHandle`, `ComponentView`, `For`/`Show`/`Switch` with reactive rebuild (Switch additionally with keep-alive branches, focus change and live region announcement), `ColorScheme` with override and reactive signal, `Fn() -> V` views with own owner per evaluation, untracked component/child mounts, one `UiTree` per window with multiple document roots, generation-bearing `NodeId`s with slot reuse, `needs_frame`/frame callback, `handle_event_at`, `ElementPatch`, bindings, owner, `hot_patch` with override table, patch application and mount overrides), `events` (incl. `EventCtx` services, capture/bubble, `TripleClick`), `shortcut` (`Shortcut` parsing/labels/parts/spoken text/`menu_shortcut`, scoped `use_shortcut`, `ShortcutCtx`, modal filtering, platform `TextPlatform`), `focus` (tab order, `focus-visible`, scopes, focus preservation across window focus loss), `access` (incl. `AccessAction`, incremental `AccessUpdate`, `access_actions`/`access_action`, hiding of hidden subtrees), `scene` types, anim/scene types, `scroll`, `list`, `overlay` (portal layers, positioning with anchor AABB and size limiting, dismiss stack, `OverlayPriority`, focus scope/modal locks, focus merge via `AccessUpdate::focus_cleared`, cleanup of the overlay root in the frame), traits (`LayoutEngine`, `TextSystem`, `TextEditor`, `Renderer`, `Platform`, `AppHandler`, `Clipboard`, `MemoryClipboard`), incremental frame pipeline (`Style`/layout dirty/access update, layout/text/paint caches, layer/transform/clip/opacity, padding box clip, ring/outline geometry, final text layout, editor nodes (measurement, paint, caret blinking via `next_wakeup`, auto scroll, placeholder), hit test, canvas/surface nodes (`NodeKind::Canvas` with command recording and signal-driven redrawing, `NodeKind::Surface` for viewports), intrinsic image sizes via `set_image_sizer`, `ImageSrc` in-memory view sources and image load-state signals) | – |
| `rui-macros` | `view!`, `tw!`, `variants!`, `#[component]`, `#[story]`, `#[derive(Store)]`, theme checking and template/story registration | – |
| `rui-template` | Shared `view!` parser, file scan (`scan_file`) and template comparison (`diff_source`) with syn-free patch, rebuild and syntax error types; classes are not checked | – |
| `rui-layout` | `TaffyLayoutEngine`: style mapping (block, flex, grid, inline approximation), node management, targeted dirty marking, measure callback, content size, pixel rounding, benchmark with 10,000 nodes | – |
| `rui-text` | `ParleyTextSystem`: embedded fonts (Inter, JetBrains Mono, Twemoji Mozilla), system font switch, shaping with fallback/bidi/ellipsis/line clamp/decorations, hit test, caret/selection, glyph rasterization (outlines, grayscale AA, subpixel, bitmap and COLR emoji), LRU layout cache (4096 entries, 64 MiB), `ParleyEditor` (`create_editor`/`editor_factory`) with grapheme cluster deletion, word/line/document navigation, bidi, diff undo with grouping and byte limit, IME preedit and password mode, module files `fonts`, `layout`, `raster`, `editor` | – |
| `rui-render` | `WgpuRenderer` (`render-core`): `GpuContext` with shared instance/adapter/device, window surface with format choice and Outdated/Lost recovery, headless capture (`RGBA8`, PNG), instancing pipelines for quad/shadow/glyph/image/composite, growing glyph atlas with multiple pages, eviction after 120 frames and bounded negative cache, scissor/SDF clipping with offscreen resolution over eight round clips, nested layers (`SceneItem::Layer`), cropped offscreen layers with release, pixel snapping of pure translations, shadow cutout at the element shape, multi-stage GPU blur for `blur-*`/`backdrop-blur-*` (backdrop copy with mask insertion, intermediate target without `COPY_SRC`), quantized rasterization stages above and below 1 for scaled layers, tiny-skia paths, resvg SVG with `currentColor` tint, file and encoded images (PNG/JPEG/WebP/SVG) decoded on a bounded worker pool with EXIF orientation, retries, load-state signals, and byte-bounded cache, external wgpu textures via `SurfaceRegistry` with thread-local paint registration | – |
| `rui-platform` | `WinitPlatform` with winit 0.30 event loop, multiple windows, event translation (pointer, scroll with phases, keyboard logical/physical, modifiers, file drop, focus, resize, scaling, system theme, IME), redraw/timer/waker, cursor and window commands including `CreateFailed`; IME activation and candidate window, on-demand AccessKit adapter with targeted actions, numeric values and text selection properties, arboard on macOS/Windows/X11 as well as Wayland clipboard and primary selection on the app connection, asynchronous native dialogs without `rfd`, muda menus including Windows accelerators, tray, settings polling on macOS/Windows and portal worker on Linux | Linux/BSD menu bar without winit handle; Wayland runtime-tested under Sway 1.10 headless, GNOME/Mutter and KDE/KWin open |
| `rui-primitives` | 29 primitive module files with roles/keyboard/particularities, additionally `roving`, `popper`, `dismissable`, `focus_scope`, `scroll_area` and `virtual_list`; `text_input`/`text_area`/`text_field` as components with cursor/selection via mouse and keyboard, double/triple click, word- and line-wise dragging, platform conventions (`TextPlatform`), undo/redo, clipboard and primary selection, IME (preedit/commit/cancel), `value`/`default_value`, placeholder, disabled/readonly/password/`max_length`, `on_change`/`on_submit`/`on_key`/`on_paste`, `submit_on_enter` (TextArea), `TextFieldHandle`, auto scroll, blinking caret and auto height (TextArea) as well as accessibility (role, value, text selection), `::rui::__rt` alias test | behavior of the remaining primitives (later tasks) |
| `rui-inspect` | `InspectConfig`/`InspectLimits`, `InspectServer` with own HTTP thread, `poll` handover to the UI thread, waker, `InspectBackend` trait, serializable tool types, JSON-RPC 2.0/MCP protocol (`2025-06-18`, streamable HTTP, stateless), tool schemas and dispatch (`tree`, `query`, `click`, `type`, `key`, `scroll`, `drag`, `screenshot`, `state`, `set_class`, `wait_for`, `logs`), token generation and constant-time comparison, host/origin checking, limits, timeouts, `LogBuffer` ring buffer, debug build gate with release stub, error codes RUI9001–RUI9012 | accessibility lints as own pass (LogKind prepared) |
| `rui-test` | `HeadlessApp` (fixed size/scaling, virtual clock, supplied fonts, real Taffy/Parley/Wgpu path, drives the reactive executor in `pump`/`advance_time`/`wait_for_animations` via `run_ready_tasks`), serializable `Command`/`CommandResult` types with shared execution (basis for the inspect server), `query`/`click`/`hover`/`type_text`/`key`/`scroll`/`drag`/`screenshot`/`wait_for`/`advance_time` (query-based pointer targets fail with `TestError::UnreachableTarget` when the element center lies outside the window or is clipped away by an ancestor scroll container; explicit point targets are unchanged), `Tolerance`, `SnapshotDiff`, `compare_images` (global fraction limit plus a clustered-strong-pixel check per 8x8 tile, both thresholds derived from `Tolerance` so loose tolerances stay usable), `diff_image`, golden files with update mode via `RUI_UPDATE_SNAPSHOTS` and diff artifacts `*.actual.png`/`*.diff.png`/`*.diff.txt`, story reader (`stories`) and `render_story` via an encapsulated linker section module with sentinels, `access_map` accessor and public `parse_key_name` for the inspect bridge in `rui`; queries also see the overlay root | – |
| `rui-icons` | Lucide icons as one `Icon` constant per icon (`name`, `svg`, `svg_with_stroke_width`), generated by `scripts/generate-icons.py` from a pinned release; `ALL` and `by_name` only with feature `lookup` (facade: `icons-lookup`) | – |
| `rui` | Facade: re-exports of all crates, `__rt`, macros, `backend` module, modules `app`, `canvas`, `viewport`, `inspect`, `hot_reload` (patch conversion with feature `hot-reload`) as well as `hot_reload::dev` (loopback transport for `cargo rui dev`, feature- and environment-variable-controlled, wired via `DevHook` in `App::run`); `inspect` (feature `inspect`, debug only): `InspectBackend` implementations for `HeadlessApp` (`HeadlessInspect`/`HeadlessInspectServer`) and the window app (start via `RUI_INSPECT`, poll on the UI thread, token file with 0600, panic hook), shared core via `UiTree`/accessibility map, `set_class` via hot patches, screenshot readback with element crop, error codes RUI8800–RUI8801 | `state` enumerates only signals of the tree owner; `set_class` changes all nodes with the same source location and parses against `Theme::default()` |
| `cargo-rui` | Library plus thin binary: `init`, `add` (recursive dependencies, tokens light/dark, fixed list of workspace crates), `diff`, `update` (three-way merge with conflict markers, refusal on unresolved markers RUI0023), `search`, `registry build`, `theme import`, `explain` (incl. RUI0042), `screenshot` (story detection via generated runner under `<target_directory>/rui-runner/<project-hash>`, component/`--story` filter, `--all`, `--list`, `--size`, `--scale`, `--dark`, `--out`, `--locked`, `--offline`, `--dry-run`, stable `--json` schemas, safe file names, partial error preservation incl. panic/abort/timeout isolation with restart, live progress on stderr, request file protocol, full `rui` dependency specification with workspace inheritance, `[patch]` and `Cargo.lock`, network error RUI0048, library API in `cargo_rui::screenshot`), `bundle` (`[bundle]` in `rui.toml` strictly validated incl. `binary`, icon list and `publisher`; release build in the project folder with `--message-format=json-render-diagnostics` and binary selection via `--bin`/`[bundle] binary`/`default-run`/only binary, `executable` from Cargo JSON; `.app`/DMG with icon choice `.icns`/`.png` (PNG via `sips`), staged `/Applications` link, `codesign` without `--deep`, notarization only with `--sign-identity` and signed DMG; AppImage only with PNG/SVG icon and Hicolor from PNG IHDR; Flatpak manifest/build plus `.flatpak` via `flatpak build-bundle` (host binary must match the runtime's glibc); MSI with architecture from the build target, `RemoveFolder` and `publisher`; `--target-triple` for cross compilation with advance checking of Rust target (RUI0049) and linker (RUI0050); `--locked`/`--offline` pass-through; network error RUI0048; pure metadata generators, warnings in the result for missing icons; tools only per argument list, live progress on stderr in text mode, error tail from stdout and stderr, missing tools RUI0045, host boundaries reported, output directory with marking `.cargo-rui-bundle` and unique target folders, `--force` only in marked directory, relative roots are made absolute, `--json`, `--dry-run`, `--force`), `--json` with stable schema, `--dry-run`, `--force`; registries embedded (`registry/`), per `@namespace` in `rui.toml`, URL (only https/localhost, redirects checked per hop) and local path; state in `.rui/lock.json` plus originals in `.rui/original/`; target paths symlink-checked (RUI0042), size limits, atomic write accesses with rollback, `dev` (hot reload stage 1: package resolution via `cargo metadata`, build with `--features rui/hot-reload`, baseline snapshot of `src/**/*.rs`, polling with fixed period, loopback transport with session token from `getrandom`, automatic rebuild on `RebuildRequired` except `--no-rebuild`, live progress on stderr, `--json` event protocol, error codes RUI0032–RUI0036) | – |
| `apps/*` | Workspace members per glob: `showcase` (component catalog), `git-client` (changes, history and branches over the installed `git`), `notes` (Markdown notes in a folder of `.md` files) and `system-monitor` (CPU, memory, load and processes) | – |
| `bench/` | `perf` (measuring app for the acceptance budgets: virtualized 10,000-line list, scroll and idle measurement as JSON line), `bench-rui` (app shell and interaction scenarios for the Tauri comparison) and `chat` (streaming-chat scenario with contract tests and the `bench_chat` binary); `bench/tauri-react` is not a member | – |
| `fixtures/*` | Workspace members per glob: `hello` (card with text, button, counter, hover and dark mode plus snapshot/interaction tests), `cube` (rotating 3D cube with depth test in a `Viewport`, shared device via `App::with_gpu_context`, own texture with reallocation on `on:resize`, rotation via pointer drag), `window-story` (custom fonts, title bar, drag regions and window controls) and `registry-fixture` | – |
| `registry/` | Reference registry with components and blocks (`items/`, `index.json`, schema), outside the workspace (`exclude`); the CLI embeds a copy generated from the index; `fixtures/registry-fixture` compiles the sources verbatim | – |

## Deviations and Decisions

- `Prop`, `Condition` and `StyleDecl` are `Copy` and use `&'static str` or
  `&'static [..]` instead of `Cow`/`String` so that they are constructible in `const` contexts.
  `Class` keeps `Cow<'static, [StyleDecl]>` and `Cow<'static, str>` as well as the
  new `bool` field `group`. Runtime strings, condition/track/shadow slices and
  animation names are deduplicated via a shared interner and held as
  `'static` data.
- `Condition::Breakpoint` was replaced by `MinWidth(f32)`; `Breakpoint` remains as a
  theme helper. `Transform`, gradient, `Transition` and `Shadow` are split per field
  (see contract 1).
- `Prop::Shadow` carries `&'static [Shadow]`; `Theme::get_shadow` yields the slice;
  `ComputedStyle` holds resolved `ResolvedShadow`s with `Rgba`.
- `Prop` declarations cover all fields of `ComputedStyle`; comfort classes like
  `p-4` are later expanded by the parser into these declarations.
- `into_prop` is solved via marker types (`ValueTag`, `SignalTag`, `MemoTag`,
  `PropTag`, `ClosureTag`, `StrTag`, `ImageSrcTag`, `ImageClosureTag`, `Attr*`) so that the blanket implementation for
  values does not collide with `Signal`/`Memo`/`Prop`/closure. `attr` accepts besides
  the required forms additionally signals/memos/closures (with `AttrValue` values);
  with reactive `class: Prop<Class>`, `class_if` takes condition and class via
  `IntoProp`; with `class: Class`, both are static.
- `EventCtx` stores actions in a shared queue (`EventActions`) and
  applies them after dispatch; `EventCtx::focus` and `NodeRef::focus` set
  programmatic focus whose `focus-visible` follows the last input.
  `TreeHandle::request_focus(node, visible)` explicitly determines it; it and
  `TreeHandle::blur()` run via `set_focus` and dispatch `Focus`/`Blur` events
  like pointer or tab focus. A focus change dispatches `Blur` to the old node
  first; `Focus` reaches the new target only when it is still the focused node
  afterwards, because a `Blur` handler can move the focus again through
  `EventCtx::focus` (applied at the end of the `Blur` dispatch).
- `Node::classes()`, `attributes()` and `label()` return evaluated, own values
  (`Vec<Class>`, `Vec<(Cow, Cow)>`, `Option<String>`) because the bindings
  are evaluated reactively. `NodeKind::Text` continues to store `Prop<String>`.
- `ComponentView` mounts as a `Fragment` node with `SourceLocation`; the component name
  serves diagnostics and `ComponentView::name()` but does not lie in the `NodeKind`.
- `TreeHandle::invalidate` and `scroll_into_view` are placed into the shared queue
  and consumed by `UiTree::frame`; `bounds` yields `None` before the first frame,
  afterwards in M0 `Rect::ZERO` for live nodes (real boxes are delivered by `core-tree`).
  `mount_view` disposes the owners of the previous tree; `remove_subtree` disposes the
  owner of the removed node.
- `window_command` and `waker` are part of the `Platform` contract; `AppHandler` receives
  `&mut dyn Platform` in all callbacks so that the app can work without a backend reference.
  `WinitPlatform::run` takes `&mut self` and `impl AppHandler`. `CloseRequested`
  does not close automatically; the window lives until `Platform::close_window`. Failing
  window creation is delivered as `WindowEvent::CreateFailed`; if afterwards no
  open or pending window remains, `run` ends with `PlatformError::Window`. An app without
  ever requested window keeps waiting as before.
- `Platform` keeps the direct `clipboard_*` methods; the handler side uses the
  object-safe `Clipboard` trait (`read`/`write`/`read_primary`/`write_primary`/
  `read_image`/`write_image`/`read_files`
  without error return; platform errors become `None`). The default in the `UiTree` is
  `MemoryClipboard`.
- `OpenDialogCallback`/`SaveDialogCallback` are own box callbacks; the dialogs
  no longer block and deliver their result via the callback.
- `GlyphRasterRequest` no longer contains a `format` field; the text backend chooses
  grayscale or color and reports it in `GlyphBitmap.format`. `GlyphRasterRequest`
  has a lifetime for `variations`; `glyph_id` is `u32` everywhere
  (`GlyphRasterRequest`, `PositionedGlyph`).
- `TextLayout::lines` yields `&[LineMetrics]`; `TextEditor` has `set_style/style`,
  `set_width/width`, `set_alignment`, `set_wrap`, `layout`, `selected_text`,
  `select_at(Point, SelectionMode)` as well as `set_obscured`/`is_obscured`
  (default methods) for password mode. `ParleyEditor` uses `set_alignment`
  via the same `map_alignment` path as static text and switches off wrapping of single-line fields with
  `set_wrap(false)`; the pipeline synchronizes
  `text_align`, wrapping and content width per frame. The horizontal scroll limits
  of an editor come from the glyph extents so that negative offsets through
  overflowing RTL text also remain reachable.
- `WindowTarget` is without lifetime and owns `Arc<dyn WindowHandle>`
  (`HasWindowHandle + HasDisplayHandle + Send + Sync`) plus `WindowId`;
  `WindowTarget::new` creates it. `Renderer::render/capture` take `&mut dyn
  TextSystem`; `window_closed(WindowId)` frees surface resources.
- `LayoutEngine::compute` has the `scale` parameter; `mark_dirty(id)` and
  `mark_measured(id, bool)` are own methods. `MeasureInput` uses `AvailableSpace`
  per axis; `NodeLayout` carries `content_size`, `padding` and `border`. The pipeline
  stores the parts from `NodeLayout` on the node and uses them for the final
  text layout, paint and hit test.
- `ObjectFit` lives in `rui-style` and is re-exported by `rui_core::scene` so that
  `Prop::ObjectFit` and `ImagePrimitive.fit` use the same type.
- `rui::inspect` is now a module (`crates/rui/src/inspect.rs`) with
  `pub use rui_inspect::*;` instead of `pub use rui_inspect as inspect;` so that the
  equally named placeholder module file is included. The paths
  `rui::inspect::InspectConfig` etc. remain intact.
- `parse_class`, `theme.toml` loading, CSS import and `utility_catalog` are implemented by the
  `style-engine` task; `TaffyLayoutEngine` and `ParleyTextSystem` are
  implemented (since `text-input` including `create_editor`/`ParleyEditor`).
  `WgpuRenderer` and `WinitPlatform` are implemented; remaining not
  supported modules and platform boundaries stand in the status table above.
- `tiny-skia` is used besides `rui-render` also in `rui-text` for glyph filling and for
  COLR layers (documented exception in `AGENTS.md`,
  `/reference/dependencies` and `scripts/check-dependencies.py`).
- The parser extends `Prop` by clear variants (`ClearAspectRatio`, `ClearLineClamp`,
  `ClearAnimation`, `ClearGradient`, `ClearGridColumnStart/End`, `ClearGridRowStart/End`)
  without changing fields of `ComputedStyle`. Diagnosis spans point to the
  utility part (or the variant prefix), and `parse_class` collects several diagnoses.
  Numeric spacing tokens are converted into `rem` according to `spacing_base` so that
  `p-4` scales with `rem_px`. `resolve` orders variants by a collision-free,
  ordered variant sequence instead of by a rank sum or CSS order; details
  and boundaries in `/reference/tailwind-differences`.
- `TaffyLayoutEngine` sets `space-x`/`space-y` as additional margin on
  `margin-left`/`margin-top` of all in-flow children except the first in logical
  order (hidden as well as absolute/fixed children do not count) and sorts
  children of flex/grid parents stably by `order`. Approximations: `inline-*` are
  laid out as block level; `Rem` uses 16 px; intrinsic
  `MinContent`/`MaxContent`/`FitContent` in `min-*`/`max-*` are treated like `auto`.
- `spawn_local` and `resource` are implemented with the local `reactive` executor
  (platform waker, `run_ready_tasks`, `SignalSender`). The frame pipeline is
  implemented: style resolution with states, `group-hover`, `data-*`, breakpoints and
  dark mode via `rui-style::resolve`; layout only on layout dirty; paint with
  layers/clip/transform/z-index/effects and cache; hit test with
  transform/clip/z-index/pointer-events; incremental `AccessUpdate` along with
  hiding of hidden subtrees as well as `hit_test`/`access_actions`/`access_action`
  on the tree. `Show` takes `FnMut` branches, rebuilds only on changed bool value and
  evaluates untracked; `For` requires `K: PartialEq + 'static` and discards
  pending changes when keys return to the current state;
  `Fn() -> V` rebuilds on writing signals and gives every evaluation its own
  owner; reactive child updates are noted via
  `TreeHandle::queue_child_update` (also sets the frame request) and
  applied only at the next `frame`/`frame_root` or at the end of `handle_event`.
  `Event::TripleClick`, `Element::on_capture` and `ElementPatch::on_capture` supplement
  the event contract; a click is only suppressed if a `DragStart` handler ran
  or another node captured the pointer; click target is the nearest common
  ancestor of press and release, with fallback to surviving ancestors of removed
  targets. `Node::dirty_flags`/`Node::bounds`, `UiTree::needs_frame`,
  `set_frame_request_callback` and `handle_event_at` as well as `UiTree::roots`,
  `mount_root`/`frame_root` (one `UiTree` per window) supplement the tree API;
  `reset_tree` carries old layout/access nodes along as removals, and `NodeId`s
  carry a generation for reused slots.
  The tree holds owner handles
  strongly; the parent link remains weak; `remove_subtree` disposes owners and effects
  explicitly (cleanup exactly once); component bodies and child mounts run
  `untrack`. The pipeline removes layout nodes only after all
  `set_children` calls of the round and caches scene, layout, text and paint per
  root; a pure color change triggers neither layout nor text recomputation.
  If hover, active or focus change, only nodes are resolved anew whose state
  or `group-hover` has changed. The accessibility tree rebuilds only changed
  nodes and the nodes whose name or description depends on them;
  scrolling updates only the bounds there.
- Additional types/helpers beyond the brief: `InlineStyle`, `Easing::sample`,
  `Spring`, `OverlayStack`/`position_overlay`, `reconcile_keys`/`KeyedDiff`,
  `ScrollState`, `FocusManager`, `schedule_wakeup`, `rui_test::compare_images`,
  `IntoProp` markers, `AttrValue`, `IntoCallback`, `ClassBinding`, `AttributeBinding`,
  `DirtyFlags`, `TreeHandle`, `ComponentView`, `For`, `Show`, `Switch`,
  `ColorScheme`, `WindowHandle`,
  `WindowCommand`, `Clipboard`/`MemoryClipboard`, `AppHandler`, `AccessAction`,
  `SelectionMode`, `LineMetrics`, `TextDecorationLine`, `TransitionProperties`, `GradientDirection`,
  `GridTrack`/`GridTrackSize`, `ThemeImport`/`ThemeWarning`.
- `GlyphBitmap` implements only `PartialEq` (contains `f32` values).
- Doc examples for placeholders are `no_run` (compile, do not run); examples
  in `rui-macros` that reference `::rui::__rt` are `ignore` because `rui-macros`
  does not depend on `rui` (no cycle).
- `cargo rui init` is already usable in M0 (slim scope without token merge);
  `rui.toml` is written via serde/toml; `theme.toml` as a template with semantic
  tokens. The CLI (M4, cli-core) is library plus thin binary: JSON parsing,
  SHA-256 and diff/merge are implemented crate-internally (dependency policy,
  no new external crates); URL registries run via the system `curl` after
  strict scheme checking; TOML changes happen line-based so that comments
  and formatting are preserved.
- The task `text-input` (M2) creates the `EditorFactory` trait after the
  `Clipboard` pattern: `UiTree::set_editor_factory` stores the factory;
  `ParleyTextSystem::editor_factory()` vends editors that share the font store via
  `Rc<RefCell<FontStore>>` with the pipeline (the store was converted for this from
  `FontStore` to `Rc<RefCell<FontStore>>`). `HeadlessApp` and `App::run`
  wire the factory before `mount_view`; without a factory, `TextInput`/`TextArea`
  render statically (read-only).
- `ParleyEditor` separates two offset domains: `text()`/`set_text()`/inserting work
  in plain text; selection and layout index the parley buffer (plain text plus
  active preedit; replacement characters in password mode). The mapping uses
  character indices (1:1 between buffer and plain text plus preedit); offsets within
  the preedit clamp to its beginning. In password mode, the preedit is also
  obscured (one replacement character per character; cursor range converted via character indices)
  so that no plain text leaks.
- Undo is diff-based (`EditGroup { kind, range, old, new, sel_before, sel_after }`;
  range/old/new in the real-text domain, the selections in the buffer domain):
  consecutive edits merge only with equal kind, matching
  selection chain (`sel_after` of the last group = `sel_before` of the new edit) and
  adjacent ranges (`joins`/`merge_group`); during a preedit
  no groups arise; `set_text` clears both stacks; at most 1000 groups and
  1 MiB undo text; the oldest groups drop out first. When applying, `apply_group`
  clamps the ranges into the current text so that undocumented
  compose-time changes do not break the undo. Deletion works on
  grapheme clusters (own `backdelete_cluster`/`delete_cluster` on parley's
  `logical_clusters`, since parley's default deletes character-wise).
- `TextInput`/`TextArea` share the core in `rui-primitives/src/text_field.rs`:
  `TextPlatform { MacOs, Linux, Windows }` (default from `cfg!(target_os)`, adjustable per
  `.platform(...)` prop in tests) determines word navigation (Alt on macOS,
  otherwise Ctrl), command modifier (Cmd on macOS, otherwise Ctrl) and primary selection
  (Linux only). The shortcut resolution lies in the one testable function
  `resolve_action` (unit tests in `text_field.rs`). The handlers distinguish
  IME variants via `EventCtx::input()`; during a composition,
  shortcuts do not trigger (Escape aborts), and keys with `is_composing` do not edit.
  Password fields never copy, cut or publish (clipboard,
  primary selection, accessibility value). The undo grouping additionally separates
  after a pause of 500 ms (`UNDO_GROUP_PAUSE`, time via `EventCtx::now()` from
  `handle_event_at`, never `Instant::now()` in the logic) and before every insertion from
  clipboard or primary selection (`TextEditor::close_undo_group`).
- `on_key` runs before the commands of the field; `true` calls
  `prevent_default`, so neither the field nor the default of the tree (Tab,
  overlay Escape, text input) sees the key. `on_paste` gets a `PasteContent`
  with text, image and files; without a handler, or when it returns `false`,
  the text is pasted.
- `TextFieldHandle` is a cloneable handle bound while the field is mounted.
  Offsets are UTF-8 bytes of the value, also for password fields; offsets
  inside a character move down to its start. `insert_at_caret` and
  `replace_range` take the path of typed text (own undo group, `max_length`,
  `on_change`, controlled value) and return `false` when nothing changed, the
  field is unbound, disabled, read-only or composing. Reads are tracked by the
  reactive runtime through `revision()`. `caret_rect()` combines the current
  editor layout with the transform of the last painted frame; when the field
  moves or grows, `revision()` changes again in the following frame. Scrolling
  an ancestor alone does not change it.
- Known boundaries of the M2 state: caret affinity is a heuristic (downstream,
  fallback upstream) because the trait does not pass through parley's affinity; the
  visual line end with bidi can be a non-len byte offset; word dragging
  snaps character-wise; the selection color derives from the foreground color
  (no token yet); editors shape at scale 1.0 (with quantize=false like the
  plain text path). A `SetTextSelection` requested by assistive technology
  reaches the handlers as `InputEvent::Access` but is not yet applied by `TextInput`/`TextArea`
  to the editor selection.
- Open need at `rui-platform`: dead key reporting and CJK word segmentation
  (ICU4X data; otherwise parley warns "No segmentation model for complex script") are
  to be checked. The manual test checklist lies in `/reference/ime-matrix`.

## Inspect Server (`rui-inspect`)

`rui-inspect` contains the independent half of the inspect server: HTTP transport,
security, JSON-RPC 2.0/MCP protocol, tool schemas and dispatch onto a
backend trait. The wiring into a running app lies in the facade `rui`
(`crates/rui/src/inspect/`) because `rui-inspect` according to the dependency rule may only depend on
`rui-core` and the implementation needs the real backends
(`rui-layout`, `rui-text`, `rui-render`, `rui-test`).

### Backend Boundary

The UI tree is not `Send`. The server therefore runs on its own thread and
hands every backend request over a channel to the UI thread. The app
implements `InspectBackend` on the UI thread and calls `InspectServer::poll(&mut
backend)` in the event loop; the waker passed at start wakes the loop as soon as
a request waits. All methods run synchronously on the UI thread:
`tree(&TreeRequest) -> TreeNode`, `query(&Query) -> Vec<Element>`,
`click(&Target)`, `type_text(&str)`, `key(&str, ModifierState)`,
`scroll(&Target, f32, f32)`, `drag(&Target, &Target, u32)`,
`screenshot(&ScreenshotRequest) -> Screenshot`, `state(&StateRequest) -> StateSnapshot`,
`set_class(&SetClassRequest) -> SetClassResult`, `wait_for(&Query) -> WaitForOutcome`
and `logs(&LogsRequest) -> LogsPage`. Errors are delivered by `BackendError { code, message }`.

`wait_for` does not block the UI thread: the backend call checks the state once
and yields `WaitForOutcome::Pending` or `WaitForOutcome::Matched(Element)`. The
HTTP worker thread repeats the check via the channel (default interval 10 ms) and
ends the call at `timeout_ms` with `RUI9010`. `InspectLimits::max_wait_timeout_ms`
(default 60,000 ms) limits the argument: the tool schema names it as `maximum`;
larger values are rejected with JSON-RPC error `-32602` (Invalid Params).
The `steps` argument of `drag` is limited to 1000 (`MAX_DRAG_STEPS`) so a
hostile value cannot freeze the UI thread: the tool schema names `minimum` 0
and `maximum` 1000, and larger values are rejected with `-32602`.
If the client closes the connection, the worker ends the wait loop instead of further
waking the UI thread.

Every single UI request additionally has a `request_timeout_ms` limit; if the
answer fails to appear (hanging or closed UI thread), the worker answers with
JSON-RPC error `-32603` and `RUI9008` instead of hanging. The server remembers
waiting callers (`pending`): `poll` skips requests whose callers have already
given up via timeout or shutdown. If a backend call is already running at timeout,
it may still finish on the UI thread; its answer is however
discarded and not stored in `UiState.responses`.

The type names and JSON fields correspond to `rui_test` (`Query`, `Target` with tag `kind`,
`Element`, `ModifierState`, `TreeRequest` extensions). Differences stand below.

### Transport and MCP

The server binds exclusively to `127.0.0.1`; port `0` chooses a free port, and
`local_addr()`/`base_url()`/`config().port` yield the actual port. It
implements the **streamable HTTP** transport form of the MCP specification with a
single endpoint `POST /mcp` and one JSON-RPC 2.0 object per HTTP request
(no batch). The supported protocol version is `2025-06-18` (`PROTOCOL_VERSION`);
`2025-03-26` and `2025-11-25` are additionally accepted in version negotiation and in the optional
header `MCP-Protocol-Version`. The endpoint is stateless: no
`Mcp-Session-Id` is assigned; notifications (e.g.
`notifications/initialized`) are answered by the server with `202 Accepted` without body, and
`GET`/`DELETE` yield `405 Method Not Allowed` because no SSE stream is offered.

Supported are `initialize` (including version negotiation and
`capabilities.tools`), `notifications/initialized`, `ping`, `tools/list` with
JSON schemas for all twelve tools (`tree`, `query`, `click`, `type`, `key`,
`scroll`, `drag`, `screenshot`, `state`, `set_class`, `wait_for`, `logs`) and
`tools/call`. `screenshot` yields the PNG content as MCP `image` block with Base64 and
`mimeType: image/png`; `set_class` yields screenshot plus metadata. JSON-RPC errors
use the standard codes `-32700` (Parse Error), `-32600` (Invalid Request), `-32601`
(Method Not Found), `-32602` (Invalid Params) and `-32603` (Internal Error).
Invalid JSON yields HTTP 400 with `-32700`; unknown methods/arguments yield
HTTP 200 with JSON-RPC error. Tool arguments are decoded strictly
(`deny_unknown_fields`): an unknown field, also nested inside `query`,
`target` or `modifiers`, is rejected with `-32602` instead of being ignored.
Backend errors are reported as MCP tool result with
`isError: true` and `{code, message}` in the text content; `wait_for` timeout with
`RUI9010`.

### Security and Boundaries

Every request needs `Authorization: Bearer <token>`. `generate_token()` creates a
64-digit hex token from 32 bytes of OS randomness (`getrandom`); `constant_time_eq`
compares it without early abort and without truncated length differences.
`InspectServer::start` rejects empty or shorter tokens than 16 bytes before binding with
`RUI9012`. `InspectConfig` and `InspectServer` redact the token in `Debug`;
error messages never contain it. `Host` must be exactly `127.0.0.1:<port>` or
`localhost:<port>`; a present `Origin` header must be
`http://127.0.0.1:<port>` or `http://localhost:<port>`, otherwise HTTP 403
(`RUI9003`). `InspectLimits` limits header size (`max_header_bytes`, HTTP 431),
body size (`max_body_bytes`, HTTP 413), concurrent connections
(`max_connections`, HTTP 503), read time (`read_timeout_ms`, HTTP 408) and the
`wait_for` timeout (`max_wait_timeout_ms`); `request_timeout_ms` limits the
waiting time on the UI thread. Rejected connections beyond `max_connections`
receive a 503 answer for at most 250 ms (bounded number of parallel
rejections; beyond that they are closed immediately). After the answer the
worker closes its sending side and reads on for at most 100 ms, so a client
that is still sending receives the answer instead of a reset; `shutdown()` also
closes these sockets and interrupts their waiting time. Failing `accept` calls
(e.g. `EMFILE`) wait with a short backoff interruptible by shutdown
(10 ms to 250 ms) instead of spinning fully. `shutdown()` and `Drop` set the
shutdown signal, wake the accept loop via loopback connection, close active and
rejected sockets, join server and worker threads and free the port.

### Debug-Only Gate and Logs

The transport modules (`http`, `protocol`, `util`, `server`) are compiled only under
`#[cfg(all(debug_assertions, feature = "server"))]`; the feature `server`
is default. In release (and with `--no-default-features`), `server_stub.rs`
is included instead: API-compatible, but `InspectServer::start` yields
`InspectError::Disabled` (`RUI9011`), and no socket/HTTP/protocol code lands in the
binary. The facade must re-export/start `rui_inspect` only behind `#[cfg(debug_assertions)]`
and must not activate the server in release; the
implementations of `InspectBackend` should also lie behind this gate.

`LogBuffer` is a `Mutex`-protected ring buffer with monotone sequence numbers from 1
for `LogKind::{Panic, StyleWarning, AccessibilityWarning}` and optional
`LogLocation`. `cursor()` yields a cursor; `read_since(cursor, limit)` or
`read(&LogsRequest)` yield only new entries, report overwritten entries in
`dropped` and a `next_cursor` for continued reading.

### Backend Implementation in the Facade (`rui`)

`crates/rui/src/inspect/backend.rs` implements `InspectBackend` twice via
a shared core that works on `UiTree` and its accessibility map
(the same source that `HeadlessApp::query` matches). Queries and the `tree` tree
also see the overlay root (dialogs, menus, tooltips, toasts); with mounted
overlay layer, `tree` hangs the document root and the overlay root under
a synthetic wrapper node (id 0, role `window`; real node IDs
begin at 1):

- **`HeadlessInspect`** encloses a `&mut HeadlessApp` for tests without network.
  Inputs run as the same pointer/key events that `rui-test` dispatches;
  the app pumps frames itself (`advance_time(Duration::ZERO)`) so that virtual
  clock, frame counter and dialog queue remain consistent. `serve(config)` places
  a real `InspectServer` in front (`HeadlessInspectServer`, poll on the
  test thread). `rui-test` provides `HeadlessApp::access_map` and a
  public `parse_key_name` for this; the bridge deliberately lies in `rui`
  so that `rui-test` does not depend on `rui-inspect`.
- **Window app**: `App::run` starts the server only with `debug_assertions` AND
  feature `inspect` AND set environment variable `RUI_INSPECT` (`1`/`true`/
  `on`/`yes` or port number for a free or fixed port). The waker is
  the platform waker (`EventLoopProxy` via `Platform::waker`); `poll` runs in
  `AppHandler::event` and `AppHandler::wakeup` on the UI thread. The backend
  pump mirrors the headless pump (`run_ready_tasks`, frame only on
  `needs_frame`, accessibility map and scene of the last frame); consumed
  accessibility updates are flushed by the runner after the poll to the platform
  adapter, and a backend frame requests a redraw. Screenshots run
  via the offscreen readback `Renderer::capture` (window or element resolved per query,
  cropped to the element bounds).

**Token announcement (decision):** URL and session token are written exactly
once into a file (`RUI_INSPECT_FILE` or
`$TMPDIR/rui-inspect-<pid>.txt`, format `url=…`/`token=…` lines, under Unix
with 0600 rights); stdout names only URL and file path. If writing
fails, the server does not start instead of revealing the token on stdout. Tokens
never appear in logs or error messages; the file is deleted on exit. Panics land via a chained panic hook in the `LogBuffer`;
style parser warnings arise at the `set_class` parse and are also pushed before the
error. Accessibility lints (clickable without name, contrast
below 4.5:1) are envisioned as `LogKind::AccessibilityWarning` but not yet
implemented as an own lint pass.

**Boundaries of the tools:**

- `set_class` uses the hot reload override mechanics (`HotPatch::Class` on the
  compiled source location address). Thereby the following applies: the target node needs a
  source location (`view!` or `.source_location(...)`, otherwise `RUI8800`); all nodes
  with the same source location (e.g. list elements from one `view!` site)
  are changed along; the new class parses against `Theme::default()` (like
  hot reload), not against a project theme; parse errors report `RUI8801`
  and land as style warning in the log. `state` lists the signals that the
  reactive core makes enumerable via `Owner::signals()` on the tree owner
  (named with `.named()`/`#[derive(Store)]`); signals in component
  child owners or signals created before mount are not yet enumerable via the public
  core API and do not appear.

### Differences to `rui_test`

`rui-inspect` must not depend on `rui-test` and defines `Query`, `Target`,
`Element`, `ModifierState`, `Rect` and `Point` anew with the same field names and the same
JSON form. Common are `query`, `click`, `type` (in `rui-test`
`Command::TypeText { text }`, as tool `type` with field `text`), `key`, `scroll`,
`drag` (default `steps = 4`), `screenshot` (in `rui-inspect` with optional `element`,
in `rui-test` always the whole window), `wait_for` (`query` + `timeout_ms`, result
`element` + `elapsed_ms`; `rui-test` measures virtual time, the server real
milliseconds) and parts of the result texts (`{"result":"done"}`,
`{"result":"query","elements":[...]}`, `{"result":"waited",...}`). Additionally
there are `tree`, `state`, `set_class` and `logs`; `hover`, `advance_time` and
`set_dark_mode` from `rui-test` are not exposed as inspect tools. The
`state` value is an arbitrary JSON value in `StateSnapshot`; `set_class` sets the
complete class list and yields `element_id`, `class` and screenshot.

## Checks

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
cargo build --workspace
python3 scripts/check-dependencies.py
cargo deny --all-features --locked check
```

The contracts are secured by unit tests and doc tests in the crates, among others
`rui-style/tests/contract.rs` (const, resolve, merge, diagnostics, split fields,
grid, intrinsic lengths, MinWidth, group) and `rui-style/tests/style_engine.rs`
(tables per utility group, diagnoses with suggestions, variant rank, theme TOML/
CSS import, catalog, color conversion, const construction, deterministic fuzzing),
`rui-style/tests/theme_import.rs` (realistic shadcn v3/v4 `globals.css` files with
HSL and oklch format, `@layer` and warnings),
`rui-core/tests/contract.rs` (geom,
reactive, tree, events, list, overlay, scroll) and
`rui-core/tests/contracts_round2.rs` (IntoProp/IntoCallback/AttrValue, reactive
bindings, view impls, `For`/`Show`, component context and owner disposal,
`TreeHandle`/`NodeRef`/`BuildCx::handle`, event services, batch effects,
hand-written props without macro) as well as `rui-core/tests/core_tree.rs` (frame pipeline
with counting layout/text dummies, dirty separation, style states, padding box clip
and ring/outline geometry, final text layout, hit test, events with
capture/bubble/pointer capture/drag/file drop, click target and time window,
focus/tab/scopes and window focus restoration, incremental `AccessUpdate`
including actions and hidden subtrees, one `UiTree` per window with multiple
roots, generation-bearing `NodeId`s, `reset_tree` removals,
`needs_frame`/frame callback, reactive `Fn`/`For`/`Show` rebuilds, untracked
mounts and owner cleanup), `rui/tests/transforms.rs` (transform hit test with
real pipeline path: translate/scale/rotate hit at the painted position,
not at the untransformed one), `rui/tests/text_layout.rs` (min/max content with real
`TaffyLayoutEngine` and `ParleyTextSystem`), `rui-text/tests/editor.rs` (editor:
clusters incl. ZWJ/CRLF/combining characters, navigation, bidi, undo grouping,
preedit, dead keys, password mode, selection clamping),
`rui/tests/text_input.rs` (headless harness: mouse/keyboard selection,
platform conventions, clipboard/primary selection, simulated Japanese and
Chinese IME sequences, dead keys, emoji, password, max_length, auto height,
caret-following `ime_area` incl. transformations, undo pauses, dragging outside
the box, click counting, window focus restoration, accessibility), furthermore
`rui-primitives` (alias path and unit tests of the shortcut resolution `resolve_action`),
`rui` (facade and macro paths) as well as `rui-test` (snapshot comparison) and
`rui-inspect` (loopback integration tests with real HTTP/MCP, fake backend,
handshake, all tools, token/host/origin protection, limits, timeouts,
timeout/shutdown skipping, rejected connections with deadline and
concurrency limit, client abort on `wait_for`, token length,
constant-time comparison, parallel clients and shutdown) as well as the hot reload dev tests
`crates/rui/tests/hot_reload_dev.rs` (loopback transport with real `UiTree`, token protection),
`cli/cargo-rui/src/dev.rs` and `cli/cargo-rui/src/dev/` (session loop with fake host,
polling, wire codec) and `cli/cargo-rui/tests/dev.rs` (real `cargo rui dev` on a
fixture project).
