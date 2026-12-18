---
title: "Animation"
order: 11
---

# Animation

rust-ui animates in the frame pipeline step based on the computed style. All
points in time come in as `Instant` from the outside, so that windows and the
virtual clock of the tests drive the same code.

## Transitions

`transition`, `transition-all`, `transition-colors`, `transition-opacity`,
`transition-shadow`, `transition-transform` and
`transition-[<properties>]` set property flags (`color`, `opacity`,
`transform`, `shadow`). Every `transition-*` utility except
`transition-none` implicitly sets a duration of 150 ms and
`cubic-bezier(0.4, 0, 0.2, 1)`, unless a `duration-*`/`ease-*` class is
set; explicit values win regardless of the order.
`duration-*` and `delay-*` accept milliseconds as a number or
`[200ms]`/`[0.2s]`; `ease-*` uses theme tokens (`linear`, `ease`, `in`,
`out`, `in-out`, custom) or `ease-[cubic-bezier(...)]`/`ease-[linear]`.

Multiple `transition-*` classes overwrite the flags; they do not combine
them. Animatable are color (five fields: `background_color`,
`foreground`, `border_color`, `outline_color`, `ring_color`), `opacity`,
`transform` and `shadow`. A changed style property starts the
transition from the current to the new value; translations with pixel and
percentage parts are interpolated component-wise and resolved against
the element size when applied.

```rust
use rui::prelude::*;
use rui::style::{ResolveCx, resolve};

const FADE: Class = tw!("transition-opacity duration-300 ease-out motion-reduce:transition-none");

fn main() {
    let normal = resolve(&[&FADE], &ResolveCx::default(), &Default::default());
    assert_eq!(normal.transition.duration_ms, 300.0);
    assert!(normal.transition.properties.contains(rui::TransitionProperties::OPACITY));

    let reduced = resolve(
        &[&FADE],
        &ResolveCx { reduced_motion: true, ..ResolveCx::default() },
        &Default::default(),
    );
    assert!(reduced.transition.properties.is_empty());
}
```

## Keyframes

`animate-*` reads theme tokens from `Theme.animate` or sets no animation
with `animate-none`. The built-in theme defines `fade-in`,
`spin`, `ping`, `pulse` and `bounce`. Custom keyframes live in
`Theme.keyframes`: from `@keyframes` blocks inside `@theme` during the
CSS import or from `[keyframes.<name>]` in `theme.toml`; the runtime checks
the theme keyframes first and then falls back to its built-in keyframes
(`spin`, `pulse`, `ping`, `bounce`, `fade-in`, `fade-out`). Theme keyframes
drive `opacity`, transform (`translate`/`scale`/`rotate`), the five color
fields and shadow. An animation name without a definition logs once to
`stderr` and does not animate. The fill mode is `none`: after the end of a
finite animation the element shows its computed style again.

Keyframe animations drive several tracks in parallel (e.g. `ping`: scale
and opacity) with easing per segment; missing 0-%/100-% frames are filled
in from the base value. If a transform track runs, it fully replaces the
static transform.

```rust
use rui::prelude::*;
use rui::style::{ResolveCx, resolve};

const SPINNER: Class = tw!("animate-spin");

fn main() {
    let style = resolve(&[&SPINNER], &ResolveCx::default(), &Default::default());
    let animation = style.animation.expect("animation set");
    assert_eq!(animation.name, "spin");
}
```

## Presence

`Presence::new(when, || view)` keeps a child mounted as long as `when` is
true, and after switching to `false` for as long as no finite animation is
running in the subtree; infinite animations do not block the removal. The
child view or a descendant declares the exit style itself; typical is
`data-[state=closed]:opacity-0` together with `transition-opacity` and a
`data-state` that reads the same signal as `when`. If `when` becomes
`true` again during the exit, the existing subtree remains.

```rust,no_run
use std::time::Duration;
use rui::prelude::*;
use rui::view::Presence;
use rui::test::HeadlessApp;

fn main() -> Result<(), rui::test::TestError> {
    let open = signal(true);
    let mut app = HeadlessApp::new(Size::new(200.0, 100.0), 1.0, view! {
        <div class="bg-background p-4">
            {Presence::new(open, move || {
                let state = move || if open.get() { "open" } else { "closed" };
                view! {
                    <div
                        class="h-10 w-10 bg-primary transition-opacity duration-200 data-[state=closed]:opacity-0"
                        data-state={state}
                    />
                }
            })}
        </div>
    })?;

    open.set(false);
    app.advance_time(Duration::from_millis(100))?;
    app.wait_for_animations(Duration::from_millis(500))?;
    assert!(app.animations_idle());
    Ok(())
}
```

## Reduced motion

The style knows the variant `motion-reduce:`, which is resolved via
`ResolveCx.reduced_motion`. On the tree, `UiTree::set_reduced_motion(bool)`
or `WindowEvent::SettingsChanged(SystemSettings)` sets the flag; while it
is active, transitions jump directly to the target value instead of
starting, and after it is switched off again no catch-up transition
starts. `motion-reduce:transition-none` additionally removes the
transition from the computed style. Classes like
`motion-reduce:transition-none` in components are the usual way to
reliably switch off motion. The window platform forwards reduced motion
into the tree via `SettingsChanged`; `HeadlessApp` has no setter of its
own for it.

In tests you control time with `HeadlessApp::advance_time` and
`wait_for_animations` (see [Testing](/guide/testing)).
