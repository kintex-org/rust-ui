---
title: "Differences from Tailwind CSS v4"
order: 2
---

# Differences from Tailwind CSS v4

This document records where the rust-ui style parser and its runtime
resolution differ from Tailwind CSS v4. Authoritative are the contracts in
`/reference/architecture` and the utility list from `utility_catalog()`.

## Basic Model

- rust-ui has no CSS cascade and no selectors. Each class sets fields of
  `ComputedStyle`; there is no browser and no stylesheet order.
- Multiple classes are resolved not via the source order of a CSS file but
  via a fixed variant rank in `resolve()`. Within the same rank, the
  later-listed class wins.
- Split fields (`Transform`, gradients, `Transition`, shadows, grid) ensure
  that different utilities of the same area do not overwrite each other.
  A utility with multiple targets (e.g. `p-4`) expands into multiple
  `StyleDecl`s.
- `group` is a pure marker on `Class` (`Class::group`); it produces no CSS
  rule. `group-hover:` evaluates `ResolveCx::states.group_hover`.

## Variants and Rank Order

- Supported are `hover:`, `focus:`, `focus-visible:`, `active:`, `disabled:`,
  `dark:`, `group-hover:`, `motion-reduce:`, breakpoints from
  `Theme.breakpoint` (default `sm` to `2xl`), and `data-[key=value]:`.
  Variants can be stacked arbitrarily (`dark:hover:bg-zinc-800`,
  `dark:focus-visible:ring-2`).
- Not supported are arbitrary variants (`[&:hover]:`), `peer-*`, `has-*`,
  `group-has-*`, `not-*`, `supports-*`, named groups (`group/name`),
  `@container`, and variants with their own selector.
- The rank order is collision-free and follows the variant order of
  Tailwind CSS v4 (`packages/tailwindcss/src/variants.ts`): base <
  `group-hover` < `hover` < `focus` < `focus-visible` < `active` <
  `disabled` < `data-[…]` < `motion-reduce` < breakpoints (ascending by
  minimum width) < `dark`. In Tailwind v4, `dark` is registered after
  `hover` and the breakpoints; therefore `dark:bg-x` wins against
  `hover:bg-y`, and `dark:hover:…` ranks above both. Stacked variants are
  compared as a descending-sorted key list: first the highest variant,
  then the next; on a tie, the later-listed class or declaration wins.
  Unlike a rank sum, `hover:` + `focus-visible:` no longer collide with
  `active:`. Within the data category, key and value sort.
- `data-[key=value]:` must contain `key=value` at the top level. The key is
  checked without the `data-` prefix against `ResolveCx::attributes`.

## Inheritance

`resolve()` starts with `ComputedStyle::inherit_from(parent)`. Only the
values named in the contract are inherited: typography (`font_family`,
`font_size`, `font_weight`, `font_style`, `line_height`, `letter_spacing`,
`text_align`, `text_decoration`, `white_space`), `foreground`, `cursor`,
and `user_select`. `text_overflow` and `line_clamp` are not inherited, as
in CSS. Layout, box, background, border, shadow, transform, filter, and
transition fields are not inherited.

## Typography, Lengths, and Units

- Lengths know only `Px`, `Rem`, `Percent`, `Auto`, and the intrinsic
  keywords `MinContent`, `MaxContent`, and `FitContent`. `vw`/`vh`/`dvh`,
  `em` (except as a line-height multiplier or `tracking-*`), `ch`, `ex`,
  container units, and general `calc()` expressions are not mapped in
  utilities; `calc()` is evaluated in theme and CSS values with typed units
  (`Number`/`Length`). `+`/`-` require equal units, `*` allows
  number×number, length×number, and number×length (not length×length), `/`
  allows number/number and length/number (not number/length or
  length/length). `px` stays `px`; `rem`/`em` are computed with 16 px. A
  unitless result is invalid as a length but a multiplier as a line height.
- The Tailwind spacing scale is dynamic but bound to `Theme.spacing_base`.
  By default `spacing_base` is 4 px; a numeric value `n` is converted as
  `n * base / 16` into `rem`, so that `p-4` corresponds to 1rem (16 px) and
  scales with `ResolveCx.rem_px`. Named tokens from `Theme.spacing` are
  used directly.
- Negative values are supported for margin, `space-*`, insets, translate,
  rotate, `z-*`, `order-*`, grid lines, and scale. Negative padding, size,
  gap, or border values are invalid and yield RUI1004 with a suggestion
  without the minus.
- Fractions (`1/2` etc.) are mapped as percent for sizes, `basis-*`,
  insets, and translate. Padding, margin, gap, space, and leading do not
  accept fractions.
- `w-screen`/`h-screen` are mapped to `100 %` because `Length` knows no
  viewport unit. `translate-x-full`/`-full` also become `100 %`.
- `max-w-*` additionally uses the fixed Tailwind scale `xs` to `7xl` (20rem
  to 80rem); `max-w-prose` and `max-w-screen-*` are not mapped.
- `leading-<number>` uses the spacing base and keeps `LineHeight::Rem` for
  rem tokens (scales with `rem_px`); px tokens yield `LineHeight::Px`.
  `text-<size>/<line-height>` uses the same parser.
  `--text-*--line-height: calc(1.25 / 0.875)` yields a multiplier (~1.43)
  and no pixels.
- Like Tailwind v4, only `leading-*` sets the shared leading value: the
  line height implied by a `text-*` size token becomes the last matching
  `leading-*` value when one exists, and the token's own line height
  otherwise. `leading-none md:text-sm` therefore keeps `leading-none` at
  the `md` breakpoint, and `leading-none text-sm` keeps it in either
  order. The slash form `text-sm/6` sets the line height directly and does
  not affect other declarations: `text-sm/6 md:text-lg` resolves to the
  `lg` line height, and `leading-none text-sm/6` resolves to `6` because
  the slash declaration comes later.
- The built-in text size scale `text-xs` to `text-9xl` corresponds to
  Tailwind: `xs` to `4xl` pair the size with a rem line height (`xs` 1rem,
  `sm` 1.25rem, `base` 1.5rem, `lg`/`xl` 1.75rem, `2xl` 2rem, `3xl` 2.25rem,
  `4xl` 2.5rem) as `LineHeight::Rem`, which becomes absolute pixels when
  resolved and does not scale with the element's font size; `5xl` to `9xl`
  remain `LineHeight::Multiplier(1.0)`.
- `tracking-*` uses Tailwind em values for keywords and arbitrary `em`
  values; they are only offset after all other props with the element's
  final `font_size` (`Prop::LetterSpacingEm`), regardless of the order
  relative to `text-*`. Pixel values (`tracking-[2px]`) and bare numbers
  remain logical pixels (`Prop::LetterSpacing`).
  `ComputedStyle::letter_spacing` continues to store the resolved logical
  pixels.
- Percent values in `text-[<percent>]` refer to the inherited font size of
  the parent element, not to a size previously set on the same element.
- `font-*` uses weight keywords (100 to 900), theme font tokens, or
  arbitrary `font-[…]` values (number = weight, otherwise family). Numeric
  weights without brackets (`font-700`) are not supported.
- `text-*` first resolves text size tokens, then color tokens; `text-[…]`
  recognizes colors by `#`, `rgb/rgba`, `hsl/hsla`, `oklch`, or
  `transparent/black/white`; otherwise the value is read as a length. Named
  CSS colors like `red` are not recognized (use hex, `rgb`, `hsl`, `oklch`,
  or a theme token). `overline`, `text-wrap`, `decoration-*` strengths, and
  `underline-offset-*` are not mapped.
- `truncate` sets, like Tailwind, `text-overflow: ellipsis`,
  `white-space: nowrap`, and hidden overflow on both axes.

## Colors, Opacity, and Gradients

- Supported color formats: hex (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`),
  `rgb()`/`rgba()` (comma and space syntax incl. `/ alpha`), `hsl()`/`hsla()`
  with `deg`/`turn`/`rad`/`grad`, `oklch()`, as well as `transparent`,
  `black`, `white`.
- The opacity notation `/90` (0 to 100), `/[0.5]`, and `/[50%]` multiplies
  the existing alpha component of the token or arbitrary color and is
  supported for `bg-*`, `text-*`, `border-*`, `ring-*`, `outline-*`, and
  `from-*`/`via-*`/`to-*`.
- `border`, `ring`, and `outline` without an explicit color class use
  `currentColor` like Tailwind v4: `resolve()` inserts the element's final
  `foreground`, regardless of class order. Explicit colors (including
  `*-transparent`) remain unchanged.
- The built-in theme contains the Tailwind palette as sRGB hex
  approximations instead of the original oklch values from Tailwind v4. Own
  themes can use oklch/hex/rgb/hsl.
- Gradients are only mapped linear and only in the eight Tailwind
  directions (`bg-linear-to-*`; the older spelling `bg-gradient-to-*` is
  accepted as an alias). `bg-radial`, `bg-conic`, interpolation color
  spaces, angle specifications, and arbitrary gradient definitions are
  missing. `from-*`/`via-*`/`to-*` accept colors or percentage positions
  from 0 % to 100 %. `bg-none` clears the gradient stops.
- `bg-cover`, `bg-contain`, `bg-center`, `bg-position` utilities, and
  `bg-clip-*` are not mapped.

## Borders, Radius, Ring, Outline, Shadows

- Border widths (`border`, `border-<width>`, `border-<side>-<width>`)
  support the sides `t`, `r`, `b`, `l`, and `x`/`y`. Border colors
  (`border-<color>`) apply globally; side-specific colors
  (`border-t-primary`, `border-l-transparent`) are not mapped and yield
  RUI1004 with suggestion `border-<color>`. `border-none` sets the widths
  to 0; `border-solid`/`dashed`/`dotted`/`double` yield RUI1004 because
  `ComputedStyle` has no border style fields. The CSS-wide color keywords
  `current` and `inherit` are not supported as color values anywhere;
  `border-current` and `border-inherit` yield RUI1002, and the border
  default already resolves to `currentColor` via the element's `foreground`.
- Widths and offsets (`BorderTopWidth` etc., `OutlineWidth`/`OutlineOffset`,
  `RingWidth`/`RingOffset`) as well as `Blur`/`BackdropBlur` carry
  `Length`; `rem` values scale with `ResolveCx.rem_px`, `px` values remain
  logical.
- `rounded` uses 4 px as the base; tokens come from `Theme.radius`. Sides
  `t/r/b/l`, logical sides `s/e` (mapped to left/right in LTR), corners
  `tl/tr/br/bl`, and arbitrary lengths are supported. RTL-specific
  mirroring does not take place.
- `ring` has 1 px width; `ring-offset-*` sets only the width, no offset
  color. Offset colors (`ring-offset-primary`) yield RUI1004 with
  suggestion `ring-offset-2`; `ring-inset` is not mapped. Shadows come from
  `Theme.shadow` or as an arbitrary box shadow list
  (`shadow-[0_1px_2px_black]`); `shadow` (without suffix) uses the theme
  token `sm`. Shadow color utilities are not mapped.
- `outline` has 1 px width; `outline-none` and `outline-hidden` set the
  width to 0. Outline styles (`solid`/`dashed` etc.) are not mapped.
  `outline-offset-*` and outline colors are supported.

## Effects, Transforms, Motion

- `opacity-*` accepts 0 to 100 or arbitrary `[0..1]`/`[N%]` values.
- `blur`/`backdrop-blur` use the fixed Tailwind v4 scale (`none`, `xs` to
  `3xl`) as well as `blur-[<length>]` (px/rem; `rem` scales with `rem_px`);
  further filters (`brightness`, `contrast`, `saturate`, `grayscale`,
  `invert`, `sepia`, `hue-rotate`, `drop-shadow`, `backdrop-*`) are missing.
  Rendering happens on the GPU in stages (downscale, blur, upscale); the
  radius is the CSS standard deviation times the scaling factor; radius 0
  draws like without blur. `backdrop-blur-*` copies the region behind the
  element plus a radius-dependent margin from the enclosing layer (with an
  opacity or filter group on the ancestor from its layer, as in CSS),
  blurs it, and inserts it with the rounded corners (`rounded-*`) as a
  mask; `blur-*` blurs the own layer and may bleed past the element
  boundary. If the element itself carries an opacity below 1, a transform,
  or a clip, the renderer renders it into its own group: the blurred
  backdrop lies at the bottom of the group, the content above it, and the
  group is inserted with the element's opacity — as in CSS. Translation
  and scaling are mapped exactly; with rotation, the copied region is the
  axis-aligned bounding box of the transformed element and the sampled
  image does not rotate along, while the mask exactly follows the rotated
  box. With a translucent background, the direct path (opacity 1, pure
  translation) and the group path treat the mask differently (the direct
  path replaces the background in the mask, the group path layers the
  blurred content on top), so that a fade at exactly opacity 1 can show an
  alpha jump there; with an opaque background both paths are
  pixel-identical.
- Transforms are two-dimensional: `translate-x/y-*`, `scale-*`/`scale-x/y-*`
  and `rotate-*`. `scale-95` sets both axes; `scale-x-*`/`scale-y-*` only
  one. `transform-origin`, `skew-*`, `matrix`, `transform-none`, and 3D
  transforms are missing. Layers with non-unit scaling use fixed quantized
  rasterization stages above and below 1 (up to 16, with smaller power-of-two
  stages for extreme minification, limited by the texture and offscreen byte
  budgets) instead of being re-rasterized every frame; within a stage, a
  running scaling animation remains equally sharp.
- `transition`/`transition-all` set all four supported property flags
  (`color`, `opacity`, `transform`, `shadow`); `transition-colors`,
  `-opacity`, `-shadow`, and `-transform` each set one flag. Layout motion
  is opt-in only: `transition-layout` (or `layout` in a
  `transition-[...]` list) animates a node from its previous to its new
  bounds, which Tailwind does not have.
  `transition-[<properties>]` accepts lists of `color`, `background-color`,
  `border-color`, `opacity`, `box-shadow`,
  `transform`/`translate`/`scale`/`rotate`, and `all`; unsupported names
  yield RUI1004 with suggestion `transition-[color,box-shadow]`. Multiple
  `transition-*` classes overwrite the flags per the later-wins principle,
  so they do not combine automatically.
- Every `transition-*` utility except `transition-none` implicitly sets
  150 ms duration and `cubic-bezier(0.4, 0, 0.2, 1)`, provided no
  `duration-*`/`ease-*` class is set. An explicit `duration-*` or `ease-*`
  wins regardless of order (`duration-300 transition-colors` stays at
  300 ms).
- `duration-*`/`delay-*` accept milliseconds as a number or
  `[200ms]`/`[0.2s]`. `ease-*` uses theme tokens (`linear`, `ease`, `in`,
  `out`, `in-out`, `spring`, own) or arbitrary `ease-[cubic-bezier(...)]`/
  `ease-[spring(...)]`/`ease-[linear]` values. Springs (`ease-spring`,
  `ease-[spring(stiffness,damping,mass)]`, `Easing::Spring`) are a rust-ui
  extension: Tailwind has no spring timings. They ignore `duration-*`,
  settle within a cap of 10 s, and carry the velocity over when a running
  transition is retargeted.
- The `exit:` variant is a rust-ui extension (Tailwind has no exit
  variant): `exit:opacity-0` applies while a removed `For`/`Show`/`Switch`
  item plays its exit animation. The item leaves the layout immediately
  and is removed once no finite animation runs in its subtree.
- `animate-in`/`animate-out` (tailwindcss-animate) start an animation of
  150 ms with `ease`; `duration-*`, `delay-*`, and `ease-*` change it.
  Start and end
  set `fade-in-*`/`fade-out-*`, `zoom-in-*`/`zoom-out-*`,
  `slide-in-from-{top,bottom,left,right}-*` and `slide-out-to-…-*`. While
  it runs, its transform replaces a static one (`translate-*`, `scale-*`,
  `rotate-*`) on the same element.
- Other `animate-*` only use theme tokens from `Theme.animate` as well as
  `animate-none`; arbitrary keyframe utilities are not mapped.
- Endless keyframe animations without a delay follow one clock shared by
  the tree instead of starting at zero on mount as in CSS: a remounted,
  re-shown, or late-mounted `animate-spin`, `animate-ping`, or
  `animate-bounce` joins the phase the tree is already in and can begin
  mid-cycle. Finite animations and animations with a delay still start on
  mount.
- Theme-defined keyframes arise from `@keyframes` blocks inside `@theme`
  during CSS import or from `[keyframes.<name>]` in `theme.toml` and
  overwrite same-named built-in keyframes (`spin`, `pulse`, `ping`,
  `bounce`, `fade-in`, `fade-out`). An animation name without a definition
  (neither theme keyframe nor built-in) triggers a one-time warning on
  stderr and does not animate; the element remains in the computed style.
  Supported are `opacity`, transform (`translate`/`scale`/`rotate`), the
  five color fields, and box shadows; unknown keyframe properties are a
  `ThemeError`.
- Fill mode is `none` (CSS default): after the end of a finite keyframe
  animation, the element shows its computed style again. `fade-out` under
  `Presence` keeps its end value only during the exit so that nothing
  flashes before removal. The exit boundary is time-based (end of the
  running finite animations) instead of a frame count; endless animations
  do not block removal, and a pure delay phase does not wake every frame.
- `transition-colors` animates the five color fields `background_color`,
  `foreground`, `border_color`, `outline_color`, and `ring_color`
  separately; if only one changes, only its transition runs. Colors derived
  from `currentColor` (border, ring, outline without own color class)
  follow the animated text color, and children without their own text
  color show the animated value of the parent without starting their own
  transition. An animated text color does not trigger a new text layout.
- Shadow lists are interpolated pairwise; the shorter list is padded with
  transparent shadows of equal geometry so that `shadow-none` to
  `shadow-lg` and back runs smoothly. If an entry switches between `inset`
  and non-`inset`, it jumps at halftime.
- Keyframe animations drive multiple property tracks simultaneously (e.g.
  `ping`: scale and opacity) with easing per segment; missing 0 % and
  100 % frames are added from the element's base value as in CSS. If a
  track runs on the transform, the animated value completely replaces the
  static transform (CSS behavior: the animation sets the same `transform`
  property); static translate/scale/rotate components are not mixed in.
- Mixed lengths in animated transforms (`Percent` and `Px`, e.g.
  `translate-x-full` to `translate-x-6`) interpolate component-wise like
  CSS `calc()` and are resolved against the real element size in paint and
  hit test.

## Grid, Layout, and Interaction

- `grid-cols-*`/`grid-rows-*` support `none`, numbers 1 to 12 (equal
  columns/rows), and arbitrary track lists with `px`/`rem`/`%`/`fr`/`auto`/
  `min-content`/`max-content`/`minmax(a,b)`. `repeat(...)`, `subgrid`, and
  named lines are missing.
- `col-span-*`/`row-span-*` accept positive integers (also `[n]`), but no
  `-full`; `col-auto`/`row-auto` as well as `col-start-auto`/`col-end-auto`/
  `row-start-auto`/`row-end-auto` clear the placement via the new clear
  props.
- `object-*` knows only the five `ObjectFit` values; `object-position` is
  not mapped.
- `cursor-*` supports the values present in `CursorStyle` (incl.
  `ew/ns/col/row` and `nwse/nesw-resize` names). Further CSS cursors like
  `cell` or `zoom-in` are missing.
- `select-*` and `pointer-events-*` cover the `UserSelect` and
  `PointerEvents` variants respectively.
- Static text is not selectable by default: `select-auto` behaves like
  `select-none` except that a press on it clears a selection. `select-text`
  opts a subtree in, and its topmost element bounds the selection, while a
  browser selects across the whole page. Buttons, menus and other controls
  inside are only selectable with their own `select-text`. `select-all`
  selects the whole element on click.
- `overscroll-auto`, `overscroll-contain`, `overscroll-none`, and the
  axis-specific `overscroll-x-*`/`overscroll-y-*` control scroll chaining
  (mouse wheel, trackpad, and keyboard) to nested scroll containers. Later
  classes overwrite the axis they act on; the shorthands set both axes.
  Since rust-ui models no local overscroll effects like rubber band or
  bounce, `overscroll-contain` and `overscroll-none` behave identically
  here: both interrupt the propagation of the rest to the parent
  container.
- `sticky` uses the nearest scroll-container ancestor per axis (`overflow`
  other than `visible`) and clamps the shifted box to the parent's content box
  with its margins. Set insets apply, percentages resolve against the scroll
  container, `top` wins over `bottom` and `left` over `right`. When a sibling
  list contains a sticky element, positioned children (`relative`, `absolute`,
  `fixed`, `sticky`) paint and hit-test after static siblings at the same
  `z-index` in document order; without sticky siblings the existing order is
  unchanged, and explicit `z-*` remains the primary stacking order. There is no
  viewport sticky shift without a scroll-container ancestor, no elastic
  overscroll, and `VirtualList` sticky elements stay inside their row.
- Container queries, float, columns, blend modes, `box-sizing` utilities,
  and further filters are not part of the v0.1 scope.

## Theme and CSS Import

- `Theme::default()` provides semantic tokens (shadcn-inspired), the
  Tailwind palette (`slate` to `rose` in 11 steps), radius, font, text,
  shadow, breakpoint, ease, and animation tokens. `Theme::from_toml` layers
  user values over the defaults; `[color.dark]` sets the dark value of an
  already existing color token and otherwise reports an error. Unknown TOML
  namespaces are errors.
- `import_css_theme` returns `ThemeImport { theme, warnings }`. Read are
  `@theme` (also `@theme inline`), `:root`/`:host`, and global dark
  selectors (`.dark`, `html.dark`, `:root.dark`, `:root[data-theme="dark"]`,
  `[data-color-scheme=dark]`, and `[data-mode=dark]` variants). Blocks
  inside `@layer` are evaluated recursively; `@media (prefers-color-scheme:
  dark)` reads `:root` blocks as dark values, other `@media` blocks are
  ignored. Nested blocks in a theme block (e.g. `@keyframes`) are skipped
  when reading the declarations; custom properties therein do not count as
  tokens of the outer block. Selectors like `.dark .foo` do not count as a
  global dark theme. The older shadcn format with bare HSL values
  (`--primary: 222.2 47.4% 11.2%`) is read like `hsl(...)`. `var(...)` is
  resolved with fallback up to depth 16; `calc()` is evaluated with typed
  units (`Number`/`Length`).
- Namespaced CSS variables (`--color-*`, `--spacing`/`--spacing-*`,
  `--radius-*`, `--font-*`, `--text-*` incl. `--line-height`, `--shadow-*`,
  `--breakpoint-*`, `--ease-*`, `--animate-*`) are adopted; unnamed
  `:root` variables are used as color tokens provided no `--color-*` token
  of the same name exists and the value looks like a color. Unsupported
  color functions like `oklab()`, `lab()`, or `color-mix()` are reported as
  a warning; non-colors like `--radius: 0.625rem` remain without warning.
- Non-representable entries are skipped and reported as
  `ThemeWarning { name, reason }`: unresolvable `var(...)` references
  (e.g. `--font-sans: var(--font-geist-sans)`), `initial` resets, and
  namespace wildcards like `--color-*`, shadow helper variables
  (`--shadow-color`, `--shadow-blur`, `--shadow-opacity`), invalid values
  of known tokens, unsupported color functions in unnamed variables, and
  calc expressions with wrong units. Already-set defaults remain.
  Structural CSS syntax errors (unterminated comments/strings, mismatched
  or missing brackets) still yield `Err(ThemeError)`.

## Diagnostics and Catalog

- `parse_class` collects multiple diagnostics per call and returns them as
  `Vec<Diagnostic>`. The spans point to the utility token (for RUI1003 to
  the variant prefix including `:`; for RUI1005 to the empty input or the
  empty token).
- Suggestions arise via edit distance (Levenshtein) with a threshold of at
  least 1 and at most one third of the longer string. Suggestions are
  separate by class (RUI1001), token (RUI1002), variant (RUI1003), and
  value (RUI1004); RUI1005 suggests `flex`.
- Unsupported but frequently used utilities yield RUI1004 with a clear
  reason and suggestion: side-specific border colors, `ring-offset-<color>`,
  and non-animatable names in `transition-[…]`.
- `utility_catalog()` returns a static, machine-readable list of all
  utility families with group, pattern, example, and description. Examples
  are classes valid with the default theme (secured by integration tests).
