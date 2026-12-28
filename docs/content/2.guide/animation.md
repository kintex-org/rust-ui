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
`out`, `in-out`, `spring`, custom) or
`ease-[cubic-bezier(...)]`/`ease-[spring(...)]`/`ease-[linear]`.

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

## Spring easing

`ease-spring` is a spring with stiffness 170, damping 26 and mass 1;
`ease-[spring(300,30,1)]` sets the parameters directly, and a theme token
such as `--ease-snappy: spring(300,30,1)` names one. In Rust the timing is
`Easing::Spring(Spring)`. Springs ignore `duration-*`: the end comes from
the spring's settling time, capped at 10 s, while `duration-0` still turns
the transition off. Zero, negative or non-finite parameters are parse
errors. When a running transition is retargeted and the new timing is a
spring without delay, the current velocity carries over per component, so
interrupting a motion does not jump.

```rust
use rui::prelude::*;

const SNAPPY: Class = tw!("transition-opacity ease-[spring(300,30,1)]");

fn main() {
    let style = rui::style::resolve(&[&SNAPPY], &Default::default(), &Default::default());
    assert!(matches!(style.transition.easing, rui::Easing::Spring(_)));
}
```

## Layout transitions

`transition-layout` opts a node into layout motion, and
`transition-[layout,opacity]` combines it with property flags. When layout
moves the node, it animates from its previous bounds to the new ones: the
position changes through the paint offset and the size through the painted
box, which clips its content. Children keep their final layout and are
never scaled. `transition` and `transition-all` deliberately exclude
layout, so existing apps look the same.

Bounds are measured against the nearest `transition-layout` or scroll
ancestor, so user scrolling never triggers motion and nested motion does
not add up twice. Position-only motion changes only the paint offset: the
node's cached paint is reused and no layout pass runs per frame. First
mount, window resize, scale change and the return from `display: none`
record a fresh baseline instead of animating. Hit testing and
`visual_bounds` follow the painted box while published bounds stay
layout-based.

```rust,no_run
use rui::prelude::*;
use rui::view::For;

fn main() {
    // Reordered rows glide from their old bounds to their new ones.
    let items = signal(vec![1_u32, 2, 3]);
    let list = div().class(tw!("flex flex-col")).child(For::new(
        items,
        |item| *item,
        |item| {
            div()
                .class(tw!("transition-layout duration-200 h-10 w-10 bg-primary"))
                .child(text(format!("Row {item}")))
        },
    ));
    let _ = list;
}
```

In a `VirtualList` the row content is a child of the absolutely positioned
row wrapper, so the class belongs on the wrapper: pass it through
`VirtualList::row_class`. When the list corrects its scroll offset in the
same frame as a reflow to keep a keyed anchor, the measurement absorbs the
scroll delta and anchored rows stay still.

## Shared elements

A node with `layout_id="cover"` in `view!` or `.layout_id("cover")` on
`Element`/`ElementPatch` hands its bounds to the next node with the same
identifier. When the old node unmounts and the new one mounts in the same
frame, the arriving node flies from the old bounds to its own — it needs
`transition-layout`, which supplies the timing. There is no cross-fade: the
old node is hidden and the new node travels. The flight paints on top of
its own root through the ancestors' transforms but without their clips or
opacity, so it flies over `overflow-hidden` ancestors while dialogs still
cover it; hit testing follows the painted box and clipping ancestors still
limit where the node can be clicked. Two live nodes with the same
identifier log a warning once and the last mounted node wins.

```rust,no_run
use rui::prelude::*;
use rui::view::Show;

fn main() {
    // The cover flies from the list to the detail view when `open` toggles.
    let open = signal(false);
    let view = div().class(tw!("flex flex-col")).child(Show::new(
        open,
        || {
            div()
                .class(tw!("transition-layout duration-300 h-40 w-full bg-primary"))
                .layout_id("cover")
        },
        || {
            div()
                .class(tw!("transition-layout duration-300 h-20 w-20 bg-primary"))
                .layout_id("cover")
        },
    ));
    let _ = view;
}
```

## Exit animations

The `exit:` variant applies classes while a removed item plays its exit
animation: `transition-opacity exit:opacity-0` on the top element of a
`For` row or a `Show`/`Switch` branch. The item leaves the layout
immediately, so siblings close the gap while it fades behind them, and it
is removed — with its owner disposed exactly once, so `on_cleanup` runs
then — once no finite animation runs in its subtree. Exiting nodes get no
hit testing, focus or accessibility entry. Coming back mid-exit (the same
`For` key or `Show`/`Switch` branch) revives the same node and reverses
from its current state. Without an `exit:` class the removal is immediate,
as before. `Presence` keeps its current behavior and stays in the layout;
`exit:` classes also match inside an exiting `Presence`.

```rust,no_run
use rui::prelude::*;
use rui::view::For;

fn main() {
    // Removed rows fade out while the rows below move up.
    let items = signal(vec![1_u32, 2, 3]);
    let list = div().class(tw!("flex flex-col")).child(For::new(
        items,
        |item| *item,
        |item| {
            div()
                .class(tw!(
                    "transition-opacity duration-200 exit:opacity-0 h-10 w-10 bg-primary"
                ))
                .child(text(format!("Row {item}")))
        },
    ));
    let _ = list;
}
```

A `VirtualList` passes an exit filter to its keyed `For`: only rows deleted
from the data exit, rows that merely scrolled out of the mounted window are
removed immediately. Put the `exit:` classes on the row wrapper through
`row_class`.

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

Endless animations without a delay follow one clock shared by the tree:
they start at the most recent cycle boundary instead of at zero on mount,
so a remounted, re-shown, or late-mounted spinner joins the phase the tree
is already in and two spinners stay in step. This differs from CSS, where
every element starts its animation at zero — a late-mounted `animate-ping`
or `animate-bounce` can begin mid-cycle. Finite animations and animations
with a delay still start on mount.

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
starts. Layout transitions record the new bounds without animating,
shared-element flights are skipped, and exit animations remove the node in
the same frame. `motion-reduce:transition-none` additionally removes the
transition from the computed style. Classes like
`motion-reduce:transition-none` in components are the usual way to
reliably switch off motion. The window platform forwards reduced motion
into the tree via `SettingsChanged`; `HeadlessApp` has no setter of its
own for it.

In tests you control time with `HeadlessApp::advance_time` and
`wait_for_animations` (see [Testing](/guide/testing)).
