---
title: "Layout and styling"
order: 2
---

# Layout and styling

rust-ui styles elements with Tailwind-like utility classes. The classes
are translated into typed style declarations and resolved without a CSS
cascade.

## Classes and resolution

Classes live in the `class` attribute. In `view!`, `tw!` and `variants!`
string literals are checked at compile time against `theme.toml` (or the
built-in default theme) and expanded to static `Class` values.
Other expressions, e.g. `class={signal}` or `class={move || ...}`, are
bound at runtime via `IntoProp<Class>`.

There are no selectors and no stylesheet order. `resolve()`
applies all matching declarations in a fixed variant order:

Base < group-hover < hover < focus < focus-visible < active < disabled
< data-[…] < motion-reduce < breakpoints (ascending) < dark

At equal rank the later listed declaration or class wins.
`Class::merge` appends classes; the classes of the caller thereby win
on conflicts. `tw!` produces a `const`-capable `Class`.

```rust
use rui::prelude::*;
use rui::style::{Display, Length, ResolveCx, resolve};

const CARD: Class = tw!("flex flex-col gap-2 rounded-lg bg-background p-4 text-foreground");

fn main() {
    let style = resolve(&[&CARD], &ResolveCx::default(), &Default::default());
    assert_eq!(style.display, Display::Flex);
    assert_eq!(style.padding_left, Length::Px(16.0));

    const BASE: Class = tw!("px-4 py-2");
    let merged = BASE.merge(tw!("px-6"));
    let style = resolve(&[&merged], &ResolveCx::default(), &Default::default());
    assert_eq!(style.padding_left, Length::Px(24.0));
}
```

Supported among others are flex and grid layout, positioning,
sizes, padding and margin, borders, radius, ring, shadow, colors,
typography, overflow, transforms, filters (blur) and transitions. Colors
from the Tailwind palette like `zinc-100` and semantic tokens like
`background`, `foreground`, `primary`, `muted`, `border`, `ring` and
`destructive` come from the theme. The complete list of deviations and
not supported utilities is in
[tailwind-differences](/reference/tailwind-differences); the
machine-readable list is provided by `rui_style::utility_catalog()`.

## Positioning

`relative`, `absolute`, `fixed` and `sticky` set the CSS positioning scheme.
`absolute` resolves against the nearest positioned ancestor, `fixed` against
the window. `sticky` stays in normal flow and shifts its visual (and
hit-test) position by its set `top`/`right`/`bottom`/`left` insets relative to
the nearest scroll container ancestor (per axis), clamped to its parent's
content box. `top` wins over `bottom` and `left` over `right`; nested sticky
elements take ancestor sticky shifts into account. When siblings include a
sticky element, positioned children (`relative`, `absolute`, `fixed`,
`sticky`) paint and hit-test after static siblings at the same `z-index` in
document order; without sticky siblings the existing order is unchanged, and
an explicit `z-*` still orders stacking. See
[Lists and scrolling](/guide/lists-scrolling#sticky-positioning) for the
scroll-container and `VirtualList` details.

Only typography fields, `foreground`, `cursor` and `user_select` are
inherited; `text_overflow` and `line_clamp` are not. The window root
starts with `line-height: 1.5`, as long as no `text-*` or
`leading-*` class overrides.

## Variants and states

Supported variants can be stacked:

- `hover:`, `focus:`, `focus-visible:`, `active:`, `disabled:`
- `group-hover:` (an ancestor carries the class `group`)
- `dark:`
- `motion-reduce:`
- `data-[key=value]:` against a `data-key="value"` attribute
- Breakpoints `sm:`, `md:`, `lg:`, `xl:`, `2xl:`

```rust
use rui::prelude::*;
use rui::style::{ResolveCx, States, resolve};

const BUTTON: Class = tw!(
    "bg-primary text-primary-foreground transition-colors hover:bg-primary/90 disabled:opacity-50 motion-reduce:transition-none"
);
const PANEL: Class = tw!("data-[state=open]:bg-background data-[state=closed]:bg-muted");

fn main() {
    let normal = resolve(&[&BUTTON], &ResolveCx::default(), &Default::default());
    let hovered = resolve(
        &[&BUTTON],
        &ResolveCx {
            states: States { hover: true, ..States::default() },
            ..ResolveCx::default()
        },
        &Default::default(),
    );
    assert_ne!(normal.background_color, hovered.background_color);
    assert_eq!(normal.foreground, hovered.foreground);

    let closed = resolve(
        &[&PANEL],
        &ResolveCx {
            attributes: &[("state", "closed")],
            ..ResolveCx::default()
        },
        &Default::default(),
    );
    let open = resolve(
        &[&PANEL],
        &ResolveCx {
            attributes: &[("state", "open")],
            ..ResolveCx::default()
        },
        &Default::default(),
    );
    assert_ne!(closed.background_color, open.background_color);
}
```

Elements in `view!` pick up states via their state and event attributes.
The primitives set `data-state`, `data-pressed`, `data-disabled` and
`data-orientation` themselves (see [primitives](/reference/primitives)).
For own states you bind `data-*` reactively with a closure, a signal
or a memo; `class:utility={condition}` adds a class reactively:

```rust
use rui::prelude::*;

fn main() {
    let open = signal(true);
    let active = signal(false);
    let view = view! {
        <div class="group flex flex-col gap-2 rounded-lg border border-border bg-background p-4">
            <button
                class="rounded-md bg-primary px-3 py-1 text-primary-foreground hover:bg-primary/90 group-hover:ring-2"
                data-state={move || if open.get() { "open" } else { "closed" }}
                class:font-semibold={active}
                on:click={move |_cx: &mut EventCtx<'_>| open.update(|value| *value = !*value)}
            >
                "Toggle"
            </button>
        </div>
    };
    let mut tree = UiTree::new();
    let root = tree.mount_view(view);
    assert!(tree.node(root).is_some());
}
```

The pipeline evaluates the states `hover`, `focus`, `active` and
`disabled` from hit and focus testing or the `disabled` attribute.
Breakpoints refer to the window width in logical pixels.

## Dark mode

Color tokens each carry a light and a dark value. The dark value
comes from `[color.dark]` in `theme.toml` or from the built-in theme.
Which value applies is decided by `ResolveCx.dark`: in the app
`WindowEvent::ThemeChanged(dark)` sets the flag of the tree (the window
backend translates the system theme), in `HeadlessApp` `set_dark_mode(bool)`
switches. `dark:` classes stand in variant rank above base, states and
breakpoints and therefore override base values of the same property.

```rust
use rui::prelude::*;
use rui::style::{ResolveCx, resolve};

const SURFACE: Class = tw!("bg-background text-foreground dark:bg-zinc-900 dark:text-zinc-50");

fn main() {
    let light = resolve(&[&SURFACE], &ResolveCx::default(), &Default::default());
    let dark = resolve(
        &[&SURFACE],
        &ResolveCx { dark: true, ..ResolveCx::default() },
        &Default::default(),
    );
    assert_ne!(light.background_color, dark.background_color);
    assert_ne!(light.foreground, dark.foreground);
}
```

## theme.toml

`Theme::from_toml` layers user values over the built-in default theme.
Supported namespaces are `spacing` (key `base` sets the base for
numeric spacings like `p-4`), `color` with `color.dark`, `radius`,
`font`, `text`, `shadow`, `breakpoint`, `ease`, `animate` and `keyframes`.
An unknown namespace is an error; `[color.dark]` must belong to an
existing light token. Colors accept oklch, hex, rgb and hsl.

```toml
[spacing]
base = "4px"

[color]
brand = "#112233"
background = "oklch(0.99 0 0)"

[color.dark]
brand = "oklch(0.8 0.1 250)"
background = "oklch(0.14 0.005 285.8)"

[radius]
card = "10px"

[text]
body = { size = "1rem", line_height = 1.6 }

[ease]
snappy = "cubic-bezier(0.2, 0, 0, 1)"

[animate]
fade-in = "fade-in 150ms ease-out"
flash = "flash 200ms linear"

[keyframes.flash]
"0%" = { opacity = "0" }
"50%" = { opacity = "1", transform = "scale(1.1)" }
"100%" = { opacity = "0" }
```

`[keyframes.<name>]` defines the keyframes of an animation. The keys
are selectors (`"0%"` to `"100%"`, `from` and `to`), the values tables
with the animatable properties `opacity`, `transform` (or `translate`,
`scale`, `rotate`), `background-color`/`background`, `color`/`foreground`,
`border-color`, `outline-color`, `ring-color`, `box-shadow` and
`animation-timing-function`/`easing`. `transform` takes CSS functions like
`translateX(10px) scale(0.9) rotate(45deg)`; `opacity` accepts numbers or
number strings. An unknown selector or an unknown property is a
`ThemeError` with keyframe name and property. Theme keyframes override
same-named built-in keyframes (`spin`, `pulse`, `ping`, `bounce`,
`fade-in`, `fade-out`).

`cargo rui init` writes semantic tokens in the shadcn style. `cargo rui
theme import <file.css>` reads a CSS theme (`@theme`, `:root`, global
dark selectors) and adds missing tokens in `theme.toml`; existing
tokens remain unchanged, non-representable entries appear as
warnings. Errors in `theme.toml` are reported by a macro as `RUI3003`.
Theme-driven details (colors, spacings, radii, shadows, breakpoints,
easings) are treated in more detail in [Adapting the theme](https://github.com/kintex-org/rust-ui/blob/main/.agents/skills/adapt-theme/SKILL.md).

## tw! and variants!

`tw!("...", ...)` takes one or more string literals, joins them with
spaces and produces a `Class`.

```rust
use rui::prelude::*;

const WRAP: Class = tw!("flex items-center", "gap-2 p-2");
```

`variants!` produces typed enums and a style struct from axes. Each
axis becomes a PascalCase enum with `Default` (first option); the struct
offers `new(...)` (yields a `Class` from `base` plus the axes in
declaration order), `Default`, `class(self)` and `merge(self, class)`.

```rust
use rui::prelude::*;

variants! {
    AlertStyle {
        base: "flex gap-2 rounded-md p-3 text-sm",
        tone: {
            info: "bg-muted text-muted-foreground",
            error: "bg-destructive text-destructive-foreground",
        },
    }
}

fn main() {
    let class = AlertStyle::new(Tone::Error).merge(tw!("w-full"));
    let style = rui::style::resolve(
        &[&class],
        &rui::style::ResolveCx::default(),
        &Default::default(),
    );
    assert_eq!(style.display, rui::Display::Flex);
    assert_eq!(Tone::default(), Tone::Info);
}
```

## Unknown classes

Unknown classes, missing theme tokens, unknown variants, invalid
values and empty classes are compile errors with stable code, suggestion
and byte span (`RUI1001`–`RUI1005`, see
[error-codes](/reference/error-codes)). `cargo rui explain RUI1001`
explains the code. At runtime `parse_class(&str, &Theme)` parses strings
and yields `Result<Class, Vec<Diagnostic>>`; the diagnoses contain `code`,
`message`, `suggestion` and `span`:

```rust
use rui::style::{Theme, parse_class};

fn main() {
    let theme = Theme::default();
    let class = parse_class("flex bg-background", &theme).expect("valid classes");
    assert_eq!(class.source(), "flex bg-background");

    let diagnostics = parse_class("flx", &theme).expect_err("unknown class");
    assert_eq!(diagnostics[0].code, "RUI1001");
    assert!(diagnostics[0].suggestion.is_some());
}
```

`parse_class` collects several diagnoses in one call. An unknown
class name in a macro literal prevents compiling in the first place.
