---
title: "Sidebar"
description: "Collapsible, resizable application sidebar with groups, nested collapsible groups, icon-only mode, and floating or inset frames"
name: "sidebar"
module: "src/ui/sidebar.rs"
group: "Layout"
order: 3
categories: ["layout","navigation"]
stories: ["default","icon_mode","floating","inset","nested"]
---

::component-preview{name="sidebar" story="default"}
```rust
// Sidebar — reference registry component.
//
// Copied into projects by `cargo rui add sidebar`; from then on the code
// belongs to the project. Classes follow the shadcn/ui sidebar (`sidebar.tsx`
// in new-york-v4) with the `sidebar*` theme tokens. The parts compose the
// `collapsible` item for nested groups, `tooltip` for collapsed icon buttons,
// and `input`, `separator`, and `skeleton` for their matching parts. The
// desktop frame replaces the mobile sheet: there is no breakpoint hiding and
// no sheet fallback.
//
// Differences from shadcn/ui, because the style engine has no selector,
// custom-property, or layout-transition support:
// - The sidebar width in pixels lives in the provider context instead of
//   `--sidebar-width` CSS variables, and the gap/container widths come from
//   reactive classes. Width transitions do not run.
// - `group-data-*`, `peer-data-*`, `has-data-*`, `in-data-*` and `after:*`
//   selectors do not exist. Parts read `open`, the active item, the menu
//   button size, and an action's presence through context and apply reactive
//   classes; the rail's 2 px line is an absolute child, `group-hover:` stands
//   in for `peer-hover:`, and the `grow`/`shrink`/`padding` transitions are
//   color transitions.
// - Child selectors (`[&_svg]`, `[&>span:last-child]`) do not exist: icons
//   carry `size-4 shrink-0` themselves and menu text is wrapped in a
//   truncating span.
// - `outline` uses `ring-1 ring-sidebar-border` and `hover:ring-sidebar-accent`
//   in place of the `shadow-[0_0_0_1px_var(--sidebar-border)]` ring.
// - Group labels, badges, sub menus, actions, and the menu skeleton text use
//   `hidden` instead of `-mt-8 opacity-0` or group selectors, so they leave
//   the accessibility tree too. The menu button text is visually hidden instead
//   (1 px absolute clip at opacity 0), so the children text still names the
//   button in icon mode when no `label` or `tooltip` is given.
//   `SidebarContent` uses `min-h-full` instead of `min-h-svh`.
// - `SidebarTrigger` renders a pressable with the ghost icon button classes
//   and an explicit accessible label instead of a `sr-only` span.
// - The sidebar frame is positioned inside its root (not `fixed` to the
//   viewport), so it works in previews and embedded layouts; the root reserves
//   the gap and mirrors to the right side with `order-last`.
// - `SidebarMenuButton` takes its accessible name from `label`, then the
//   tooltip while collapsed, then its children text; the tooltip is gated to
//   collapsed state through the context (the tooltip item has no `hidden`
//   prop). An optional `icon` prop takes a `rui::icons` constant because icons
//   cannot be styled through child selectors. `aria-disabled:` becomes
//   `disabled:`, and `tabular-nums` is omitted. `SidebarMenuAction` with
//   `show_on_hover` reveals on `focus-visible:`; `group-focus-within` does not
//   exist, so the rest of the item does not reveal it.
// - Resizable mode is an optional `Sidebar` setting with pixel bounds in the
//   provider context; the frame draws the clamped width. The rail becomes a
//   focusable `separator` with its width value, pointer capture, arrow keys, and
//   Home/End; a plain click on it does not toggle in that mode, so it can be
//   focused without collapsing. When the sidebar is collapsed to icons, the
//   rail is a non-focusable toggle button instead of an adjustable separator.
//   Dragging ends when a move arrives without the primary button pressed.
//   `SidebarState` replaces the React hook `useSidebar`.
// - The mobile sheet and cookie persistence are not part of this item. The
//   provider registers the app-wide Cmd/Ctrl+B shortcut through `use_shortcut`
//   and toggles the sidebar with `use_sidebar().toggle()`.
//
// `class` is reactive on every part.

use std::rc::Rc;

use rui::events::{InputEvent, Key, KeyState, MouseButton, NamedKey, PointerKind};
use rui::prelude::*;
use rui::primitives::pressable::{Pressable, PressableProps};
use rui::primitives::tooltip as tooltip_primitive;
use rui::reactive::{effect, on_cleanup};
use rui::view::Show;
use rui::{Length, StyleDecl, StyleProp};

use super::collapsible;
use super::{input, separator, skeleton, tooltip};

/// Default width of an expanded sidebar in logical pixels (`16rem`).
pub const DEFAULT_WIDTH: f64 = 256.0;
/// Width of the icon-only sidebar in logical pixels (`3rem`).
pub const ICON_WIDTH: f32 = 48.0;
/// Gap step that widens the floating and inset icon sidebar (`--spacing(4)`).
const FLOATING_ICON_EXTRA: f32 = 16.0;
/// Width added to floating and inset icon containers (`2px` border).
const FLOATING_CONTAINER_EXTRA: f32 = 2.0;
/// Step in logical pixels for the resizable rail's arrow keys.
const RESIZE_STEP: f64 = 16.0;

const PROVIDER_CLASS: Class = tw!("flex min-h-full w-full");
const PROVIDER_INSET_CLASS: Class = tw!("bg-sidebar");
const ROOT_CLASS: Class = tw!("relative z-10 block h-full shrink-0 text-sidebar-foreground");
const GAP_CLASS: Class = tw!("relative h-full w-full bg-transparent");
const CONTAINER_CLASS: Class = tw!("absolute inset-y-0 z-10 flex");
const LEFT_CLASS: Class = tw!("left-0");
const RIGHT_CLASS: Class = tw!("right-0");
const LEFT_BORDER_CLASS: Class = tw!("border-r border-sidebar-border");
const RIGHT_BORDER_CLASS: Class = tw!("border-l border-sidebar-border");
const FLOATING_PADDING_CLASS: Class = tw!("p-2");
const INNER_CLASS: Class = tw!("flex h-full w-full flex-col bg-sidebar");
const FLOATING_INNER_CLASS: Class = tw!("rounded-lg border border-sidebar-border shadow-sm");
const NONE_CLASS: Class = tw!("flex h-full flex-col bg-sidebar text-sidebar-foreground");
const ORDER_LAST_CLASS: Class = tw!("order-last");
const HIDDEN_CLASS: Class = tw!("hidden");
const TRIGGER_CLASS: Class = tw!("inline-flex shrink-0 select-none items-center justify-center gap-2 whitespace-nowrap rounded-md text-sm font-medium transition-all outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 motion-reduce:transition-none hover:bg-accent hover:text-accent-foreground dark:hover:bg-accent/50 size-7");
const RAIL_CLASS: Class = tw!("group absolute inset-y-0 z-20 flex w-4 -translate-x-1/2 transition-all ease-linear");
const RAIL_LEFT_CLASS: Class = tw!("-right-4");
const RAIL_RIGHT_CLASS: Class = tw!("left-0");
const RAIL_LINE_CLASS: Class =
    tw!("absolute inset-y-0 left-1/2 w-[2px] group-hover:bg-sidebar-border");
const RAIL_CURSOR_CLASS: Class = tw!("cursor-ew-resize");
const INSET_CLASS: Class = tw!("relative flex w-full flex-1 flex-col bg-background");
const INSET_VARIANT_CLASS: Class = tw!("m-2 ml-0 rounded-xl shadow-sm");
const INSET_COLLAPSED_CLASS: Class = tw!("m-2 ml-2 rounded-xl shadow-sm");
const HEADER_CLASS: Class = tw!("flex flex-col gap-2 p-2");
const FOOTER_CLASS: Class = tw!("flex flex-col gap-2 p-2");
const CONTENT_CLASS: Class =
    tw!("flex min-h-0 flex-1 flex-col gap-2 overflow-auto");
const CONTENT_ICON_CLASS: Class = tw!("overflow-hidden");
const GROUP_CLASS: Class = tw!("relative flex w-full min-w-0 flex-col p-2");
const GROUP_LABEL_CLASS: Class = tw!(
    "flex h-8 shrink-0 items-center rounded-md px-2 text-xs font-medium text-sidebar-foreground/70 ring-sidebar-ring outline-hidden focus-visible:ring-2"
);
const GROUP_ACTION_CLASS: Class = tw!(
    "absolute top-3.5 right-3 flex aspect-square w-5 items-center justify-center rounded-md p-0 text-sidebar-foreground ring-sidebar-ring outline-hidden transition-transform hover:bg-sidebar-accent hover:text-sidebar-accent-foreground focus-visible:ring-2"
);
const GROUP_CONTENT_CLASS: Class = tw!("w-full text-sm");
const MENU_CLASS: Class = tw!("flex w-full min-w-0 flex-col gap-1");
const MENU_ITEM_CLASS: Class = tw!("group relative");
const MENU_BUTTON_BASE: Class = tw!("flex w-full items-center gap-2 overflow-hidden rounded-md p-2 text-left text-sm ring-sidebar-ring outline-hidden transition-colors hover:bg-sidebar-accent hover:text-sidebar-accent-foreground focus-visible:ring-2 active:bg-sidebar-accent active:text-sidebar-accent-foreground disabled:pointer-events-none disabled:opacity-50 data-[active=true]:bg-sidebar-accent data-[active=true]:font-medium data-[active=true]:text-sidebar-accent-foreground data-[state=open]:hover:bg-sidebar-accent data-[state=open]:hover:text-sidebar-accent-foreground");
const MENU_BUTTON_OUTLINE: Class = tw!("bg-background ring-1 ring-sidebar-border hover:bg-sidebar-accent hover:text-sidebar-accent-foreground hover:ring-sidebar-accent");
const MENU_BUTTON_ACTION_SPACE: Class = tw!("pr-8");
const MENU_BUTTON_ICON_SIZE: Class = tw!("size-8");
const MENU_BUTTON_TEXT: Class = tw!("truncate");
const VISUALLY_HIDDEN_CLASS: Class = tw!("pointer-events-none absolute h-px w-px overflow-hidden opacity-0");
const MENU_ACTION_CLASS: Class = tw!(
    "absolute right-1 flex aspect-square w-5 items-center justify-center rounded-md p-0 text-sidebar-foreground ring-sidebar-ring outline-hidden transition-transform hover:bg-sidebar-accent hover:text-sidebar-accent-foreground focus-visible:ring-2 group-hover:text-sidebar-accent-foreground"
);
const MENU_ACTION_HOVER_CLASS: Class = tw!("opacity-0 group-hover:opacity-100 focus-visible:opacity-100 data-[state=open]:opacity-100");
const MENU_BADGE_CLASS: Class = tw!(
    "pointer-events-none absolute right-1 flex h-5 min-w-5 items-center justify-center rounded-md px-1 text-xs font-medium text-sidebar-foreground select-none group-hover:text-sidebar-accent-foreground"
);
const ACTIVE_TEXT_CLASS: Class = tw!("text-sidebar-accent-foreground");
const MENU_SKELETON_CLASS: Class = tw!("flex h-8 items-center gap-2 rounded-md px-2");
const MENU_SUB_CLASS: Class = tw!(
    "mx-3.5 flex min-w-0 translate-x-px flex-col gap-1 border-l border-sidebar-border px-2.5 py-0.5"
);
const MENU_SUB_ITEM_CLASS: Class = tw!("group relative");
const MENU_SUB_BUTTON_CLASS: Class = tw!("flex h-7 min-w-0 -translate-x-px items-center gap-2 overflow-hidden rounded-md px-2 text-sidebar-foreground ring-sidebar-ring outline-hidden hover:bg-sidebar-accent hover:text-sidebar-accent-foreground focus-visible:ring-2 active:bg-sidebar-accent active:text-sidebar-accent-foreground disabled:pointer-events-none disabled:opacity-50 data-[active=true]:bg-sidebar-accent data-[active=true]:text-sidebar-accent-foreground");
const INPUT_CLASS: Class = tw!("h-8 w-full bg-background shadow-none");
const SEPARATOR_CLASS: Class = tw!("mx-2 w-auto bg-sidebar-border");

/// Which side of the frame the sidebar sits on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Side {
    /// The leading (left) side.
    #[default]
    Left,
    /// The trailing (right) side.
    Right,
}

impl Side {
    fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// Frame style of the sidebar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Variant {
    /// Docked to the window edge with a border.
    #[default]
    Sidebar,
    /// Floating with padding, rounded corners, a border, and a shadow.
    Floating,
    /// The inset frame: padded sidebar next to a rounded inset content area.
    Inset,
}

impl Variant {
    fn as_str(self) -> &'static str {
        match self {
            Self::Sidebar => "sidebar",
            Self::Floating => "floating",
            Self::Inset => "inset",
        }
    }
}

/// How the sidebar collapses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Collapsible {
    /// Slides fully closed, hiding its content.
    #[default]
    Offcanvas,
    /// Collapses to a 48 px column with icon-only buttons.
    Icon,
    /// Stays expanded and cannot collapse.
    None,
}

impl Collapsible {
    fn as_str(self) -> &'static str {
        match self {
            Self::Offcanvas => "offcanvas",
            Self::Icon => "icon",
            Self::None => "none",
        }
    }
}

/// Open state of the sidebar context.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    /// The sidebar is open.
    Expanded,
    /// The sidebar is collapsed.
    Collapsed,
}

/// Look variant of [`SidebarMenuButton`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MenuVariant {
    /// Transparent until hovered or active.
    #[default]
    Default,
    /// A bordered, elevated row on the sidebar background.
    Outline,
}

/// Size of [`SidebarMenuButton`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MenuSize {
    /// 32 px high.
    #[default]
    Default,
    /// 28 px high with smaller text.
    Sm,
    /// 48 px high.
    Lg,
}

/// Size of [`SidebarMenuSubButton`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SubButtonSize {
    /// 14 px text (default).
    #[default]
    Md,
    /// 12 px text.
    Sm,
}

/// Access to the sidebar state from inside a [`SidebarProvider`].
///
/// Obtain a clone with [`use_sidebar`] and call [`toggle`](Self::toggle) or
/// [`set_open`](Self::set_open) from an application shortcut handler.
#[derive(Clone)]
pub struct SidebarContext {
    open: Prop<bool>,
    width: Prop<f64>,
    write_open: Rc<dyn Fn(bool)>,
    write_width: Rc<dyn Fn(f64)>,
    inset_count: Signal<usize>,
}

impl SidebarContext {
    /// Returns whether the sidebar is open.
    pub fn open(&self) -> bool {
        self.open.get()
    }

    /// Returns whether the sidebar is collapsed.
    pub fn collapsed(&self) -> bool {
        !self.open.get()
    }

    /// Returns the open or collapsed state.
    pub fn state(&self) -> State {
        if self.open.get() {
            State::Expanded
        } else {
            State::Collapsed
        }
    }

    /// Sets the open state and notifies `on_open_change`.
    pub fn set_open(&self, open: bool) {
        (self.write_open)(open);
    }

    /// Toggles the open state and notifies `on_open_change`.
    pub fn toggle(&self) {
        let next = self.open.with_untracked(|open| !*open);
        self.set_open(next);
    }

    fn width(&self) -> f64 {
        self.width.get()
    }

    fn set_width(&self, width: f64) {
        (self.write_width)(width);
    }
}

/// Returns the sidebar context of the enclosing [`SidebarProvider`].
///
/// # Panics
///
/// Panics when called outside a [`SidebarProvider`].
pub fn use_sidebar() -> SidebarContext {
    use_context::<SidebarContext>()
        .expect("use_sidebar must be used within a SidebarProvider")
}

/// State shared by the parts of one sidebar frame.
#[derive(Clone)]
struct SidebarLayout {
    side: Side,
    variant: Variant,
    collapsible: Collapsible,
    resizable: bool,
    min_width: f64,
    max_width: f64,
    icon_collapsed: Prop<bool>,
}

impl SidebarLayout {
    fn is_icon_collapsed(&self) -> bool {
        self.icon_collapsed.get()
    }

    fn bounds(&self) -> (f64, f64) {
        let low = sanitize_width(self.min_width);
        let high = sanitize_width(self.max_width).max(low);
        (low, high)
    }
}

/// State one menu item shares with its button, action, and badge.
#[derive(Clone)]
struct MenuItemState {
    actions: Signal<usize>,
    size: Signal<MenuSize>,
    active: Signal<bool>,
}

impl MenuItemState {
    fn new() -> Self {
        Self {
            actions: signal(0),
            size: signal(MenuSize::Default),
            active: signal(false),
        }
    }
}

fn sidebar_context() -> SidebarContext {
    use_context::<SidebarContext>().expect("sidebar part must be placed inside SidebarProvider")
}

fn layout_context() -> SidebarLayout {
    use_context::<SidebarLayout>().expect("sidebar part must be placed inside Sidebar")
}

fn sanitize_width(width: f64) -> f64 {
    if width.is_finite() {
        width.max(0.0)
    } else {
        0.0
    }
}

fn clamp_width(layout: &SidebarLayout, width: f64) -> f64 {
    let (low, high) = layout.bounds();
    sanitize_width(width).clamp(low, high)
}

fn width_class(width: f64) -> Class {
    Class {
        decls: vec![StyleDecl::new(
            Condition::Always,
            StyleProp::Width(Length::Px(sanitize_width(width) as f32)),
        )]
        .into(),
        source: "sidebar-width".into(),
        group: false,
    }
}

fn max_width_class(percent: f32) -> Class {
    let percent = if percent.is_finite() {
        percent.clamp(0.0, 100.0)
    } else {
        70.0
    };
    Class {
        decls: vec![StyleDecl::new(
            Condition::Always,
            StyleProp::MaxWidth(Length::Percent(percent)),
        )]
        .into(),
        source: "sidebar-skeleton-width".into(),
        group: false,
    }
}

fn format_width(value: f64) -> String {
    let rounded = (sanitize_width(value) * 100.0).round() / 100.0;
    let rounded = if rounded == 0.0 { 0.0 } else { rounded };
    let text = format!("{rounded:.2}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        String::from("0")
    } else {
        trimmed.to_string()
    }
}

fn display_width(context: &SidebarContext, layout: &SidebarLayout) -> f64 {
    if layout.resizable {
        clamp_width(layout, context.width())
    } else {
        sanitize_width(context.width())
    }
}

fn gap_width(context: &SidebarContext, layout: &SidebarLayout) -> f32 {
    if layout.collapsible == Collapsible::Offcanvas && context.collapsed() {
        return 0.0;
    }
    if layout.is_icon_collapsed() {
        return match layout.variant {
            Variant::Floating | Variant::Inset => ICON_WIDTH + FLOATING_ICON_EXTRA,
            Variant::Sidebar => ICON_WIDTH,
        };
    }
    display_width(context, layout) as f32
}

fn container_width(context: &SidebarContext, layout: &SidebarLayout) -> f32 {
    if layout.is_icon_collapsed() {
        return match layout.variant {
            Variant::Floating | Variant::Inset => {
                ICON_WIDTH + FLOATING_ICON_EXTRA + FLOATING_CONTAINER_EXTRA
            }
            Variant::Sidebar => ICON_WIDTH,
        };
    }
    display_width(context, layout) as f32
}

fn menu_button_class(
    variant: MenuVariant,
    size: MenuSize,
    icon_collapsed: bool,
    has_action: bool,
) -> Class {
    let mut class = MENU_BUTTON_BASE;
    if !icon_collapsed && has_action {
        class = class.merge(MENU_BUTTON_ACTION_SPACE);
    }
    if icon_collapsed {
        class = class.merge(MENU_BUTTON_ICON_SIZE).merge(tw!("justify-center"));
        if size == MenuSize::Lg {
            class = class.merge(tw!("p-0"));
        } else {
            class = class.merge(tw!("p-2"));
        }
    } else {
        class = class.merge(match size {
            MenuSize::Default => tw!("h-8 text-sm"),
            MenuSize::Sm => tw!("h-7 text-xs"),
            MenuSize::Lg => tw!("h-12 text-sm"),
        });
    }
    match variant {
        MenuVariant::Default => class,
        MenuVariant::Outline => class.merge(MENU_BUTTON_OUTLINE),
    }
}

fn menu_action_top(size: MenuSize) -> Class {
    match size {
        MenuSize::Sm => tw!("top-1"),
        MenuSize::Default => tw!("top-1.5"),
        MenuSize::Lg => tw!("top-2.5"),
    }
}

fn is_primary_pointer(cx: &EventCtx<'_>) -> bool {
    match cx.input() {
        InputEvent::Pointer(pointer) => {
            pointer.button.is_none() || matches!(pointer.button, Some(MouseButton::Left))
        }
        _ => true,
    }
}

fn bool_control(
    binding: Prop<bool>,
    on_change: rui::Callback<bool>,
) -> (Prop<bool>, Rc<dyn Fn(bool)>) {
    match binding {
        Prop::Value(initial) => {
            let internal = signal(initial);
            (
                Prop::Signal(internal),
                Rc::new(move |next| {
                    on_change.call(next);
                    internal.set(next);
                }),
            )
        }
        other => (other, Rc::new(move |next| on_change.call(next))),
    }
}

fn width_control(
    binding: Prop<f64>,
    on_change: rui::Callback<f64>,
) -> (Prop<f64>, Rc<dyn Fn(f64)>) {
    match binding {
        Prop::Value(initial) => {
            let internal = signal(initial);
            (
                Prop::Signal(internal),
                Rc::new(move |next| {
                    let next = sanitize_width(next);
                    on_change.call(next);
                    internal.set(next);
                }),
            )
        }
        other => (
            other,
            Rc::new(move |next| on_change.call(sanitize_width(next))),
        ),
    }
}

/// Holds the open and width state of a sidebar frame.
///
/// A reactive `open` controls the sidebar; a plain boolean sets its initial
/// state (default `true`). A reactive `width` sets the expanded width in
/// logical pixels; a plain number sets the initial width (default
/// [`DEFAULT_WIDTH`]). `on_open_change` fires with the requested open state,
/// `on_width_change` fires with the next width in pixels when the resizable
/// rail is dragged or moved with the keyboard, and `class` is reactive on the
/// wrapper. The provider wraps its children in the tooltip provider with a
/// zero delay and registers the app-wide `CmdOrCtrl+B` shortcut, which
/// toggles the sidebar through [`use_sidebar`].
#[component]
pub fn SidebarProvider(
    #[prop(default = true)] open: Prop<bool>,
    #[prop(default = DEFAULT_WIDTH)] width: Prop<f64>,
    class: Prop<Class>,
    on_open_change: rui::Callback<bool>,
    on_width_change: rui::Callback<f64>,
    children: rui::Children,
) -> impl View {
    let (open_prop, write_open) = bool_control(open, on_open_change);
    let (width_prop, write_width) = width_control(width, on_width_change);
    let context = SidebarContext {
        open: open_prop,
        width: width_prop,
        write_open,
        write_width,
        inset_count: signal(0),
    };
    provide_context(context.clone());
    let sidebar = use_sidebar();
    use_shortcut(
        Shortcut::parse("CmdOrCtrl+B").expect("valid shortcut"),
        move |_cx| {
            sidebar.toggle();
            true
        },
    );
    let merged = {
        let user = class;
        let context = context.clone();
        move || {
            let base = if context.inset_count.get() > 0 {
                PROVIDER_CLASS.merge(PROVIDER_INSET_CLASS)
            } else {
                PROVIDER_CLASS
            };
            base.merge(user.get())
        }
    };
    view! {
        <tooltip::TooltipProvider>
            <div class={merged} data-slot="sidebar-wrapper">{children}</div>
        </tooltip::TooltipProvider>
    }
}

/// The sidebar frame with an optional rail.
///
/// `side` places the frame left or right, `variant` selects the docked,
/// floating, or inset frame, and `collapsible` selects offcanvas, icon, or no
/// collapsing. With `resizable` the rail resizes the expanded width in pixels
/// between `min_width` and `max_width`; pointer drags use pointer capture and
/// the keyboard supports Left/Right, Home, and End. `class` is reactive on the
/// container (or on the frame itself when `collapsible` is `None`).
#[component]
pub fn Sidebar(
    #[prop(default)] side: Side,
    #[prop(default)] variant: Variant,
    #[prop(default)] collapsible: Collapsible,
    #[prop(default)] resizable: bool,
    #[prop(default = 160.0)] min_width: f64,
    #[prop(default = 400.0)] max_width: f64,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let context = sidebar_context();
    let icon_collapsed = {
        let context = context.clone();
        Prop::closure(move || collapsible == Collapsible::Icon && context.collapsed())
    };
    let layout = SidebarLayout {
        side,
        variant,
        collapsible,
        resizable,
        min_width,
        max_width,
        icon_collapsed,
    };
    provide_context(layout.clone());
    if variant == Variant::Inset {
        context.inset_count.update(|count| *count += 1);
        let cleanup = context.clone();
        on_cleanup(move || cleanup.inset_count.update(|count| *count = count.saturating_sub(1)));
    }
    if collapsible == Collapsible::None {
        let merged = {
            let user = class;
            let context = context.clone();
            let layout = layout.clone();
            move || {
                let width = gap_width(&context, &layout) as f64;
                NONE_CLASS.merge(width_class(width)).merge(user.get())
            }
        };
        return view! {
            <div
                class={merged}
                data-slot="sidebar"
                data-sidebar="sidebar"
                data-side={side.as_str()}
                data-variant={variant.as_str()}
                data-state="expanded"
            >
                {children}
            </div>
        };
    }
    let root_merged = {
        let context = context.clone();
        let layout = layout.clone();
        move || {
            let mut class = ROOT_CLASS;
            if side == Side::Right {
                class = class.merge(ORDER_LAST_CLASS);
            }
            if collapsible == Collapsible::Offcanvas && context.collapsed() {
                class = class.merge(HIDDEN_CLASS);
            }
            class.merge(width_class(gap_width(&context, &layout) as f64))
        }
    };
    let container_merged = {
        let user = class;
        let context = context.clone();
        let layout = layout.clone();
        let side_classes = match (variant, side) {
            (Variant::Sidebar, Side::Left) => LEFT_CLASS.merge(LEFT_BORDER_CLASS),
            (Variant::Sidebar, Side::Right) => RIGHT_CLASS.merge(RIGHT_BORDER_CLASS),
            (_, Side::Left) => LEFT_CLASS,
            (_, Side::Right) => RIGHT_CLASS,
        };
        let padded = matches!(variant, Variant::Floating | Variant::Inset);
        let hidden = collapsible == Collapsible::Offcanvas;
        move || {
            let mut class = CONTAINER_CLASS.merge(&side_classes);
            if padded {
                class = class.merge(FLOATING_PADDING_CLASS);
            }
            if hidden && context.collapsed() {
                class = class.merge(HIDDEN_CLASS);
            }
            class
                .merge(width_class(container_width(&context, &layout) as f64))
                .merge(user.get())
        }
    };
    let inner_merged = {
        move || {
            if variant == Variant::Floating {
                INNER_CLASS.merge(FLOATING_INNER_CLASS)
            } else {
                INNER_CLASS
            }
        }
    };
    let state = {
        let context = context.clone();
        move || {
            if context.open() {
                String::from("expanded")
            } else {
                String::from("collapsed")
            }
        }
    };
    let collapsible_state = {
        let context = context.clone();
        move || {
            if context.collapsed() {
                String::from(collapsible.as_str())
            } else {
                String::new()
            }
        }
    };
    view! {
        <div
            class={root_merged}
            data-slot="sidebar"
            data-side={side.as_str()}
            data-variant={variant.as_str()}
            data-state={state}
            data-collapsible={collapsible_state}
        >
            <div class={GAP_CLASS} data-slot="sidebar-gap" />
            <div class={container_merged} data-slot="sidebar-container">
                <div class={inner_merged} data-sidebar="sidebar" data-slot="sidebar-inner">
                    {children}
                </div>
            </div>
        </div>
    }
}

/// The button that toggles the sidebar.
///
/// It has the ghost icon button look with a 28 px box, a `label` for assistive
/// technology (default "Toggle sidebar"), and an optional `on_press` callback
/// that runs before the toggle. `class` is reactive.
#[component]
pub fn SidebarTrigger(
    #[prop(default)] label: Prop<String>,
    class: Prop<Class>,
    on_press: rui::Callback,
    children: rui::Children,
) -> impl View {
    let context = sidebar_context();
    let merged = {
        let user = class;
        move || TRIGGER_CLASS.merge(user.get())
    };
    let name = {
        let label = label;
        move || {
            let label = label.get();
            if label.is_empty() {
                String::from("Toggle sidebar")
            } else {
                label
            }
        }
    };
    let body = if children.is_empty() {
        rui::Children::new().child(
            view! { <svg src={rui::icons::PANEL_LEFT.svg()} class="size-4 shrink-0" /> },
        )
    } else {
        children
    };
    let inner = div()
        .attr("data-slot", "sidebar-trigger")
        .attr("data-sidebar", "trigger")
        .child(body);
    Pressable(
        PressableProps::builder()
            .as_child(true)
            .class(merged)
            .label(name)
            .on_press(move || {
                on_press.invoke();
                context.toggle();
            })
            .children(rui::Children::new().child(inner))
            .build(),
    )
}

/// The edge strip of the sidebar.
///
/// It toggles the sidebar on click. With the sidebar's `resizable` mode and an
/// expanded sidebar, it is a focusable `separator` named "Resize sidebar" that
/// publishes the current width in pixels, drags the edge with pointer capture,
/// and resizes with Left/Right, Home, and End; a plain click does not toggle it
/// and a drag never toggles it. While an icon sidebar is collapsed, the rail is
/// a non-focusable toggle button instead and does not resize. `class` is
/// reactive.
#[component]
pub fn SidebarRail(class: Prop<Class>) -> impl View {
    let context = sidebar_context();
    let layout = layout_context();
    let side_class = match layout.side {
        Side::Left => RAIL_LEFT_CLASS,
        Side::Right => RAIL_RIGHT_CLASS,
    };
    let can_resize = {
        let layout = layout.clone();
        Prop::closure(move || layout.resizable && !layout.is_icon_collapsed())
    };
    let resize_branch = {
        let context = context.clone();
        let layout = layout.clone();
        let side_class = side_class.clone();
        let class = class.clone();
        move || {
            let drag_start = signal(None::<(f64, f64)>);
            let moved = signal(false);
            let merged = rail_merged(context.clone(), layout.clone(), side_class.clone(), class.clone());
            let value = {
                let context = context.clone();
                let layout = layout.clone();
                move || {
                    let (low, high) = layout.bounds();
                    format_width(clamp_width(&layout, context.width()).min(high).max(low))
                }
            };
            let min = {
                let layout = layout.clone();
                move || format_width(layout.bounds().0)
            };
            let max = {
                let layout = layout.clone();
                move || format_width(layout.bounds().1)
            };
            let mut rail = div()
                .class(merged)
                .attr("data-slot", "sidebar-rail")
                .attr("data-sidebar", "rail")
                .role(AccessRole::Separator)
                .attr("aria-label", "Resize sidebar")
                .attr("title", "Resize sidebar")
                .attr("tabindex", "0")
                .attr("aria-orientation", "vertical")
                .attr("aria-valuenow", value)
                .attr("aria-valuemin", min)
                .attr("aria-valuemax", max)
                .on(Event::Press, {
                    let context = context.clone();
                    let layout = layout.clone();
                    move |cx: &mut EventCtx<'_>| {
                        if !is_primary_pointer(cx) {
                            return;
                        }
                        let Some(position) = cx.pointer_position() else {
                            return;
                        };
                        let width = clamp_width(&layout, context.width());
                        drag_start.set(Some((f64::from(position.x), width)));
                        moved.set(false);
                        cx.capture_pointer();
                        cx.stop_propagation();
                    }
                })
                .on(Event::Move, {
                    let context = context.clone();
                    let layout = layout.clone();
                    move |cx: &mut EventCtx<'_>| {
                        if drag_start.get().is_none() {
                            return;
                        }
                        let pressed = match cx.input() {
                            InputEvent::Pointer(pointer)
                                if pointer.kind == PointerKind::Mouse =>
                            {
                                pointer.buttons.left
                            }
                            _ => true,
                        };
                        if !pressed {
                            drag_start.set(None);
                            cx.release_pointer();
                            return;
                        }
                        let Some((start_x, start_width)) = drag_start.get() else {
                            return;
                        };
                        let Some(position) = cx.pointer_position() else {
                            return;
                        };
                        let x = f64::from(position.x);
                        let delta = match layout.side {
                            Side::Left => x - start_x,
                            Side::Right => start_x - x,
                        };
                        if delta != 0.0 {
                            moved.set(true);
                        }
                        let next = clamp_width(&layout, start_width + delta);
                        let current = sanitize_width(context.width());
                        if (next - current).abs() > 1e-6 {
                            context.set_width(next);
                        }
                        cx.stop_propagation();
                    }
                })
                .on(Event::Release, move |cx: &mut EventCtx<'_>| {
                    if drag_start.get().is_some() {
                        drag_start.set(None);
                        cx.release_pointer();
                        cx.stop_propagation();
                        if moved.get() {
                            cx.prevent_default();
                        }
                    }
                })
                .on(Event::KeyDown, {
                    let context = context.clone();
                    let layout = layout.clone();
                    move |cx: &mut EventCtx<'_>| {
                        let InputEvent::Key(key) = cx.input() else {
                            return;
                        };
                        if key.state != KeyState::Pressed || cx.target() != cx.current_target() {
                            return;
                        }
                        let (low, high) = layout.bounds();
                        let current = clamp_width(&layout, context.width());
                        let next = match &key.key {
                            Key::Named(NamedKey::ArrowLeft) => match layout.side {
                                Side::Left => Some(current - RESIZE_STEP),
                                Side::Right => Some(current + RESIZE_STEP),
                            },
                            Key::Named(NamedKey::ArrowRight) => match layout.side {
                                Side::Left => Some(current + RESIZE_STEP),
                                Side::Right => Some(current - RESIZE_STEP),
                            },
                            Key::Named(NamedKey::Home) => Some(low),
                            Key::Named(NamedKey::End) => Some(high),
                            _ => None,
                        };
                        if let Some(target) = next {
                            cx.prevent_default();
                            let next = target.clamp(low, high);
                            if (next - sanitize_width(context.width())).abs() > 1e-6 {
                                context.set_width(next);
                            }
                            cx.stop_propagation();
                        }
                    }
                })
                .on(Event::Change, {
                    let context = context.clone();
                    let layout = layout.clone();
                    move |cx: &mut EventCtx<'_>| {
                        let InputEvent::Access(access) = cx.input() else {
                            return;
                        };
                        let rui::AccessAction::SetNumericValue(target) = &access.action else {
                            return;
                        };
                        if cx.target() != cx.current_target() {
                            return;
                        }
                        let next = clamp_width(&layout, *target);
                        if (next - sanitize_width(context.width())).abs() > 1e-6 {
                            context.set_width(next);
                        }
                    }
                });
            rail = rail.child(view! { <div class={RAIL_LINE_CLASS} /> });
            rail
        }
    };
    let toggle_branch = {
        let context = context.clone();
        let layout = layout.clone();
        let side_class = side_class.clone();
        let class = class.clone();
        move || {
            let merged = rail_merged(context.clone(), layout.clone(), side_class.clone(), class.clone());
            let context_for_click = context.clone();
            div()
                .class(merged)
                .attr("data-slot", "sidebar-rail")
                .attr("data-sidebar", "rail")
                .role(AccessRole::Button)
                .attr("aria-label", "Toggle sidebar")
                .attr("title", "Toggle sidebar")
                .attr("tabindex", "-1")
                .child(view! { <div class={RAIL_LINE_CLASS} /> })
                .on(Event::Click, move |cx: &mut EventCtx<'_>| {
                    cx.stop_propagation();
                    context_for_click.toggle();
                })
        }
    };
    Show::new(can_resize, resize_branch, toggle_branch)
}

fn rail_merged(
    context: SidebarContext,
    layout: SidebarLayout,
    side_class: Class,
    user: Prop<Class>,
) -> impl Fn() -> Class + 'static {
    move || {
        let mut class = RAIL_CLASS.merge(&side_class).merge(RAIL_CURSOR_CLASS);
        if layout.collapsible == Collapsible::Offcanvas && context.collapsed() {
            class = class.merge(HIDDEN_CLASS);
        }
        class.merge(user.get())
    }
}

/// The main content area beside the sidebar.
///
/// With the inset variant it takes margins, rounded corners, and a shadow and
/// follows the collapsed state of the sidebar. `class` is reactive.
#[component]
pub fn SidebarInset(class: Prop<Class>, children: rui::Children) -> impl View {
    let context = sidebar_context();
    let merged = {
        let user = class;
        move || {
            let class = if context.inset_count.get() > 0 {
                if context.collapsed() {
                    INSET_CLASS.merge(INSET_COLLAPSED_CLASS)
                } else {
                    INSET_CLASS.merge(INSET_VARIANT_CLASS)
                }
            } else {
                INSET_CLASS
            };
            class.merge(user.get())
        }
    };
    view! {
        <main class={merged} data-slot="sidebar-inset">{children}</main>
    }
}

/// A search or text input styled for the sidebar. `class` is reactive.
#[component]
pub fn SidebarInput(
    #[prop(default)] value: Prop<String>,
    #[prop(default)] placeholder: Prop<String>,
    #[prop(default)] disabled: Prop<bool>,
    #[prop(default)] invalid: Prop<bool>,
    #[prop(default)] label: Prop<String>,
    class: Prop<Class>,
    on_change: rui::Callback<String>,
) -> impl View {
    let merged = {
        let user = class;
        move || INPUT_CLASS.merge(user.get())
    };
    view! {
        <input::Input
            value={value}
            placeholder={placeholder}
            disabled={disabled}
            invalid={invalid}
            label={label}
            class={merged}
            on_change={move |text: String| on_change.call(text)}
        />
    }
}

/// The top area of the sidebar. `class` is reactive.
#[component]
pub fn SidebarHeader(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || HEADER_CLASS.merge(user.get())
    };
    view! {
        <div class={merged} data-slot="sidebar-header" data-sidebar="header">{children}</div>
    }
}

/// The bottom area of the sidebar. `class` is reactive.
#[component]
pub fn SidebarFooter(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || FOOTER_CLASS.merge(user.get())
    };
    view! {
        <div class={merged} data-slot="sidebar-footer" data-sidebar="footer">{children}</div>
    }
}

/// The scrolling middle area of the sidebar.
///
/// It takes the remaining height, scrolls with `overflow-auto`, and hides
/// overflow in icon mode. `class` is reactive.
#[component]
pub fn SidebarContent(class: Prop<Class>, children: rui::Children) -> impl View {
    let layout = layout_context();
    let merged = {
        let user = class;
        move || {
            if layout.is_icon_collapsed() {
                CONTENT_CLASS.merge(CONTENT_ICON_CLASS).merge(user.get())
            } else {
                CONTENT_CLASS.merge(user.get())
            }
        }
    };
    view! {
        <div class={merged} data-slot="sidebar-content" data-sidebar="content">{children}</div>
    }
}

/// A horizontal divider in the sidebar. `class` is reactive.
#[component]
pub fn SidebarSeparator(
    #[prop(default)] orientation: separator::Orientation,
    class: Prop<Class>,
) -> impl View {
    let merged = {
        let user = class;
        move || SEPARATOR_CLASS.merge(user.get())
    };
    view! {
        <separator::Separator orientation={orientation} class={merged} />
    }
}

/// A section of navigation entries. `class` is reactive.
#[component]
pub fn SidebarGroup(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || GROUP_CLASS.merge(user.get())
    };
    view! {
        <div class={merged} data-slot="sidebar-group" data-sidebar="group">{children}</div>
    }
}

/// The small heading of a [`SidebarGroup`], hidden in icon mode. `class` is
/// reactive.
#[component]
pub fn SidebarGroupLabel(class: Prop<Class>, children: rui::Children) -> impl View {
    let layout = layout_context();
    let merged = {
        let user = class;
        move || {
            let mut class = GROUP_LABEL_CLASS;
            if layout.is_icon_collapsed() {
                class = class.merge(HIDDEN_CLASS);
            }
            class.merge(user.get())
        }
    };
    view! {
        <div class={merged} data-slot="sidebar-group-label" data-sidebar="group-label">
            {children}
        </div>
    }
}

/// A small icon button in the corner of a [`SidebarGroup`], hidden in icon
/// mode. `label` names it for assistive technology, `on_press` handles
/// activation, and `class` is reactive.
#[component]
pub fn SidebarGroupAction(
    #[prop(default)] label: Prop<String>,
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
    on_press: rui::Callback,
    children: rui::Children,
) -> impl View {
    let layout = layout_context();
    let merged = {
        let user = class;
        move || {
            let mut class = GROUP_ACTION_CLASS;
            if layout.is_icon_collapsed() {
                class = class.merge(HIDDEN_CLASS);
            }
            class.merge(user.get())
        }
    };
    let aria_label = {
        let label = label.clone();
        move || {
            let text = label.get();
            if text.is_empty() {
                String::from("Group action")
            } else {
                text
            }
        }
    };
    let inner = div()
        .attr("data-slot", "sidebar-group-action")
        .attr("data-sidebar", "group-action")
        .attr("aria-label", aria_label.clone())
        .child(children);
    Pressable(
        PressableProps::builder()
            .as_child(true)
            .class(merged)
            .label(aria_label)
            .disabled(disabled)
            .on_press(move || on_press.invoke())
            .children(rui::Children::new().child(inner))
            .build(),
    )
}

/// The content of a [`SidebarGroup`]. `class` is reactive.
#[component]
pub fn SidebarGroupContent(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || GROUP_CONTENT_CLASS.merge(user.get())
    };
    view! {
        <div class={merged} data-slot="sidebar-group-content" data-sidebar="group-content">
            {children}
        </div>
    }
}

/// A vertical list of sidebar menu items. `class` is reactive.
#[component]
pub fn SidebarMenu(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || MENU_CLASS.merge(user.get())
    };
    view! {
        <ul class={merged} data-slot="sidebar-menu" data-sidebar="menu">{children}</ul>
    }
}

/// One entry of a [`SidebarMenu`]; it shares menu button state with its action
/// and badge. `class` is reactive.
#[component]
pub fn SidebarMenuItem(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || MENU_ITEM_CLASS.merge(user.get())
    };
    provide_context(MenuItemState::new());
    view! {
        <li class={merged} data-slot="sidebar-menu-item" data-sidebar="menu-item">{children}</li>
    }
}

/// A clickable row of the sidebar menu.
///
/// `active` selects the active highlight, `variant` and `size` style the row,
/// `disabled` blocks activation, and `icon` shows a Lucide icon before the
/// children. `label` names the button in any state; without it, the tooltip
/// names the button while the sidebar is collapsed, and otherwise the children
/// text names it in both expanded and icon mode (where the text is only
/// visually hidden). The tooltip is shown only while collapsed. In icon mode
/// the row becomes a 32 px square. `on_press` handles activation and `class`
/// is reactive.
#[component]
pub fn SidebarMenuButton(
    #[prop(default)] active: Prop<bool>,
    #[prop(default)] size: MenuSize,
    #[prop(default)] variant: MenuVariant,
    #[prop(default)] tooltip: Prop<String>,
    #[prop(default)] disabled: Prop<bool>,
    #[prop(default)] label: Prop<String>,
    #[prop(default)] icon: Option<rui::icons::Icon>,
    class: Prop<Class>,
    on_press: rui::Callback,
    children: rui::Children,
) -> impl View {
    let context = sidebar_context();
    let layout = layout_context();
    let item = use_context::<MenuItemState>().unwrap_or_else(MenuItemState::new);
    item.size.set(size);
    {
        let active_signal = item.active;
        let active_prop = active.clone();
        effect(move || active_signal.set(active_prop.get()));
    }
    {
        on_cleanup(move || {
            item.active.set(false);
            item.size.set(MenuSize::Default);
        });
    }
    let merged = {
        let user = class;
        let layout = layout.clone();
        let item = item.clone();
        move || {
            menu_button_class(
                variant,
                size,
                layout.is_icon_collapsed(),
                item.actions.get() > 0,
            )
            .merge(user.get())
        }
    };
    let accessible_name = {
        let label = label;
        let tooltip = tooltip.clone();
        let context = context.clone();
        let layout = layout.clone();
        move || {
            let explicit = label.get();
            if !explicit.is_empty() {
                explicit
            } else if context.collapsed() || layout.is_icon_collapsed() {
                tooltip.get()
            } else {
                String::new()
            }
        }
    };
    let text_class = {
        let layout = layout.clone();
        move || {
            if layout.is_icon_collapsed() {
                MENU_BUTTON_TEXT.merge(VISUALLY_HIDDEN_CLASS)
            } else {
                MENU_BUTTON_TEXT
            }
        }
    };
    let mut body = rui::Children::new();
    if let Some(icon) = icon {
        body = body.child(view! { <svg src={icon.svg()} class="size-4 shrink-0" /> });
    }
    if !children.is_empty() {
        body = body.child(view! { <span class={text_class}>{children}</span> });
    }
    let active_attr = {
        let active = active.clone();
        move || active.get().to_string()
    };
    let inner = div()
        .attr("data-slot", "sidebar-menu-button")
        .attr("data-sidebar", "menu-button")
        .attr("data-size", match size {
            MenuSize::Default => "default",
            MenuSize::Sm => "sm",
            MenuSize::Lg => "lg",
        })
        .attr("data-active", active_attr)
        .attr("aria-label", accessible_name.clone())
        .child(body);
    let button = Pressable(
        PressableProps::builder()
            .as_child(true)
            .class(merged)
            .label(accessible_name)
            .disabled(disabled)
            .on_press(move || on_press.invoke())
            .children(rui::Children::new().child(inner))
            .build(),
    );
    let tooltip_open = signal(false);
    let visible_open = {
        let context = context.clone();
        let tooltip = tooltip.clone();
        move || context.collapsed() && !tooltip.get().is_empty() && tooltip_open.get()
    };
    let on_tooltip_change = {
        let context = context.clone();
        let tooltip = tooltip.clone();
        move |next: bool| {
            let allowed = context.collapsed() && !tooltip.get().is_empty();
            tooltip_open.set(next && allowed);
        }
    };
    let content = {
        let tooltip = tooltip;
        move || {
            let tooltip = tooltip.clone();
            view! { <span>{move || tooltip.get()}</span> }
        }
    };
    let trigger = tooltip_primitive::Trigger(
        tooltip_primitive::TriggerProps::builder()
            .as_child(true)
            .children(rui::Children::new().child(button))
            .build(),
    );
    let content = tooltip::TooltipContent(
        tooltip::TooltipContentProps::builder()
            .content(content)
            .build(),
    );
    tooltip_primitive::Root(
        tooltip_primitive::RootProps::builder()
            .as_child(true)
            .open(visible_open)
            .on_open_change(on_tooltip_change)
            .children(rui::Children::new().child(trigger).child(content))
            .build(),
    )
}

/// A small action button at the trailing edge of a menu row, hidden in icon
/// mode. With `show_on_hover` it stays invisible until the menu item is
/// hovered, the action receives keyboard focus (`focus-visible:`), or its
/// trigger is open; `group-focus-within` does not exist, so focusing another
/// child of the item does not reveal it. `label` names it for assistive
/// technology, `disabled` blocks activation, `on_press` handles activation,
/// and `class` is reactive.
#[component]
pub fn SidebarMenuAction(
    #[prop(default)] show_on_hover: bool,
    #[prop(default)] label: Prop<String>,
    #[prop(default)] disabled: Prop<bool>,
    class: Prop<Class>,
    on_press: rui::Callback,
    children: rui::Children,
) -> impl View {
    let layout = layout_context();
    let item = use_context::<MenuItemState>().unwrap_or_else(MenuItemState::new);
    item.actions.update(|count| *count += 1);
    {
        let item = item.clone();
        on_cleanup(move || {
            item.actions.update(|count| *count = count.saturating_sub(1));
        });
    }
    let merged = {
        let user = class;
        let layout = layout.clone();
        let item = item.clone();
        move || {
            let mut class = MENU_ACTION_CLASS.merge(menu_action_top(item.size.get()));
            if item.active.get() {
                class = class.merge(ACTIVE_TEXT_CLASS);
            }
            if show_on_hover {
                class = class.merge(MENU_ACTION_HOVER_CLASS);
            }
            if layout.is_icon_collapsed() {
                class = class.merge(HIDDEN_CLASS);
            }
            class.merge(user.get())
        }
    };
    let aria_label = {
        let label = label.clone();
        move || {
            let text = label.get();
            if text.is_empty() {
                String::from("Menu action")
            } else {
                text
            }
        }
    };
    let inner = div()
        .attr("data-slot", "sidebar-menu-action")
        .attr("data-sidebar", "menu-action")
        .attr("aria-label", aria_label.clone())
        .child(children);
    Pressable(
        PressableProps::builder()
            .as_child(true)
            .class(merged)
            .label(aria_label)
            .disabled(disabled)
            .on_press(move || on_press.invoke())
            .children(rui::Children::new().child(inner))
            .build(),
    )
}

/// A small badge at the trailing edge of a menu row, hidden in icon mode.
/// `class` is reactive.
#[component]
pub fn SidebarMenuBadge(class: Prop<Class>, children: rui::Children) -> impl View {
    let layout = layout_context();
    let item = use_context::<MenuItemState>().unwrap_or_else(MenuItemState::new);
    let merged = {
        let user = class;
        move || {
            let mut class = MENU_BADGE_CLASS.merge(menu_action_top(item.size.get()));
            if item.active.get() {
                class = class.merge(ACTIVE_TEXT_CLASS);
            }
            if layout.is_icon_collapsed() {
                class = class.merge(HIDDEN_CLASS);
            }
            class.merge(user.get())
        }
    };
    view! {
        <div class={merged} data-slot="sidebar-menu-badge" data-sidebar="menu-badge">
            {children}
        </div>
    }
}

/// A loading placeholder shaped like a menu row.
///
/// `show_icon` adds the 16 px icon block and `width` limits the text block to
/// a percentage of the row (default 70), replacing the random width of
/// shadcn/ui. In icon mode the text block is hidden and the icon keeps its
/// 16 px size. `class` is reactive.
#[component]
pub fn SidebarMenuSkeleton(
    #[prop(default)] show_icon: bool,
    #[prop(default = 70.0)] width: f32,
    class: Prop<Class>,
) -> impl View {
    let merged = {
        let user = class;
        move || MENU_SKELETON_CLASS.merge(user.get())
    };
    let layout = layout_context();
    let text_class = {
        let layout = layout.clone();
        let base = max_width_class(width).merge(tw!("h-4 flex-1"));
        move || {
            if layout.is_icon_collapsed() {
                base.clone().merge(HIDDEN_CLASS)
            } else {
                base.clone()
            }
        }
    };
    let mut body = rui::Children::new();
    if show_icon {
        body = body.child(view! { <skeleton::Skeleton class="size-4 shrink-0 rounded-md" /> });
    }
    body = body.child(view! { <skeleton::Skeleton class={text_class} /> });
    view! {
        <div class={merged} data-slot="sidebar-menu-skeleton" data-sidebar="menu-skeleton">
            {body}
        </div>
    }
}

/// A submenu list nested under a menu item, hidden in icon mode. `class` is
/// reactive.
#[component]
pub fn SidebarMenuSub(class: Prop<Class>, children: rui::Children) -> impl View {
    let layout = layout_context();
    let merged = {
        let user = class;
        move || {
            let mut class = MENU_SUB_CLASS;
            if layout.is_icon_collapsed() {
                class = class.merge(HIDDEN_CLASS);
            }
            class.merge(user.get())
        }
    };
    view! {
        <ul class={merged} data-slot="sidebar-menu-sub" data-sidebar="menu-sub">{children}</ul>
    }
}

/// One entry of a [`SidebarMenuSub`]. `class` is reactive.
#[component]
pub fn SidebarMenuSubItem(class: Prop<Class>, children: rui::Children) -> impl View {
    let merged = {
        let user = class;
        move || MENU_SUB_ITEM_CLASS.merge(user.get())
    };
    view! {
        <li class={merged} data-slot="sidebar-menu-sub-item" data-sidebar="menu-sub-item">
            {children}
        </li>
    }
}

/// A link row inside a [`SidebarMenuSub`], hidden in icon mode.
///
/// `active` selects the active highlight, `size` selects the text size,
/// `disabled` blocks activation, and `icon` shows a Lucide icon before the
/// children. `label` names the link when its text is not enough, `on_press`
/// handles activation, and `class` is reactive.
#[component]
pub fn SidebarMenuSubButton(
    #[prop(default)] active: Prop<bool>,
    #[prop(default)] size: SubButtonSize,
    #[prop(default)] disabled: Prop<bool>,
    #[prop(default)] label: Prop<String>,
    #[prop(default)] icon: Option<rui::icons::Icon>,
    class: Prop<Class>,
    on_press: rui::Callback,
    children: rui::Children,
) -> impl View {
    let layout = layout_context();
    let merged = {
        let user = class;
        let layout = layout.clone();
        move || {
            let mut class = MENU_SUB_BUTTON_CLASS.merge(match size {
                SubButtonSize::Sm => tw!("text-xs"),
                SubButtonSize::Md => tw!("text-sm"),
            });
            if layout.is_icon_collapsed() {
                class = class.merge(HIDDEN_CLASS);
            }
            class.merge(user.get())
        }
    };
    let mut body = rui::Children::new();
    if let Some(icon) = icon {
        body = body.child(view! {
            <svg
                src={icon.svg()}
                class="size-4 shrink-0 text-sidebar-accent-foreground"
            />
        });
    }
    if !children.is_empty() {
        body = body.child(view! { <span class="truncate">{children}</span> });
    }
    let active_attr = {
        let active = active.clone();
        move || active.get().to_string()
    };
    let disabled_click = disabled.clone();
    let disabled_key = disabled.clone();
    let press_click = on_press.clone();
    let press_key = on_press;
    div()
        .role(AccessRole::Link)
        .class(merged)
        .label(label)
        .attr("data-slot", "sidebar-menu-sub-button")
        .attr("data-sidebar", "menu-sub-button")
        .attr(
            "data-size",
            match size {
                SubButtonSize::Md => "md",
                SubButtonSize::Sm => "sm",
            },
        )
        .attr("data-active", active_attr)
        .attr("tabindex", "0")
        .attr("aria-disabled", {
            let disabled = disabled.clone();
            move || disabled.get()
        })
        .attr("disabled", {
            let disabled = disabled.clone();
            move || disabled.get()
        })
        .on(Event::Click, move |cx: &mut EventCtx<'_>| {
            if disabled_click.get() {
                return;
            }
            cx.stop_propagation();
            press_click.invoke();
        })
        .on(Event::KeyDown, move |cx: &mut EventCtx<'_>| {
            let InputEvent::Key(key) = cx.input() else {
                return;
            };
            if key.state != KeyState::Pressed || cx.target() != cx.current_target() {
                return;
            }
            if disabled_key.get() || key.repeat {
                return;
            }
            if matches!(
                key.key,
                Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space)
            ) {
                cx.prevent_default();
                press_key.invoke();
            }
        })
        .child(body)
}

/// A story frame with a full sidebar, nested collapsible group, and inset
/// content.
fn demo_sidebar(
    variant: Variant,
    collapsible: Collapsible,
    open: Prop<bool>,
    nested_open: bool,
) -> impl View {
    let active = signal(String::from("Home"));
    let search = signal(String::new());
    view! {
        <SidebarProvider open={open} class="h-full">
            <Sidebar variant={variant} collapsible={collapsible}>
                <SidebarHeader>
                    <SidebarMenu>
                        <SidebarMenuItem>
                            <SidebarMenuButton
                                icon={rui::icons::LAYERS}
                                tooltip="Acme Inc"
                                label="Acme Inc"
                                size={MenuSize::Lg}
                            >
                                <span class="flex flex-col gap-0.5 text-left leading-tight">
                                    <span class="truncate text-sm font-semibold">"Acme Inc"</span>
                                    <span class="truncate text-xs text-sidebar-foreground/70">"Enterprise"</span>
                                </span>
                            </SidebarMenuButton>
                        </SidebarMenuItem>
                    </SidebarMenu>
                    <SidebarInput
                        label="Search"
                        placeholder="Search..."
                        value={search}
                        on_change={move |text: String| search.set(text)}
                    />
                </SidebarHeader>
                <SidebarContent>
                    <SidebarGroup>
                        <SidebarGroupLabel>"Platform"</SidebarGroupLabel>
                        <SidebarGroupAction label="Add platform" on_press={move || active.set(String::from("New"))}>
                            <svg src={rui::icons::PLUS.svg()} class="size-4 shrink-0" />
                        </SidebarGroupAction>
                        <SidebarGroupContent>
                            <SidebarMenu>
                                <SidebarMenuItem>
                                    <SidebarMenuButton
                                        icon={rui::icons::HOUSE}
                                        active={move || active.get() == "Home"}
                                        tooltip="Home"
                                        label="Home"
                                        on_press={move || active.set(String::from("Home"))}
                                    >
                                        "Home"
                                    </SidebarMenuButton>
                                </SidebarMenuItem>
                                <SidebarMenuItem>
                                    <SidebarMenuButton
                                        icon={rui::icons::INBOX}
                                        active={move || active.get() == "Inbox"}
                                        tooltip="Inbox"
                                        label="Inbox"
                                        on_press={move || active.set(String::from("Inbox"))}
                                    >
                                        "Inbox"
                                    </SidebarMenuButton>
                                    <SidebarMenuBadge>"24"</SidebarMenuBadge>
                                </SidebarMenuItem>
                                <SidebarMenuItem>
                                    <collapsible::Collapsible open={nested_open} class="w-full">
                                        <collapsible::CollapsibleTrigger as_child=true>
                                            <SidebarMenuButton
                                                icon={rui::icons::FOLDERS}
                                                tooltip="Projects"
                                                label="Projects"
                                            >
                                                "Projects"
                                            </SidebarMenuButton>
                                        </collapsible::CollapsibleTrigger>
                                        <collapsible::CollapsibleContent>
                                            <SidebarMenuSub>
                                                <SidebarMenuSubItem>
                                                    <SidebarMenuSubButton
                                                        active={move || active.get() == "Design System"}
                                                        label="Design System"
                                                        on_press={move || active.set(String::from("Design System"))}
                                                    >
                                                        "Design System"
                                                    </SidebarMenuSubButton>
                                                </SidebarMenuSubItem>
                                                <SidebarMenuSubItem>
                                                    <SidebarMenuSubButton
                                                        active={move || active.get() == "Mobile App"}
                                                        label="Mobile App"
                                                        on_press={move || active.set(String::from("Mobile App"))}
                                                    >
                                                        "Mobile App"
                                                    </SidebarMenuSubButton>
                                                </SidebarMenuSubItem>
                                            </SidebarMenuSub>
                                        </collapsible::CollapsibleContent>
                                    </collapsible::Collapsible>
                                </SidebarMenuItem>
                                <SidebarMenuItem>
                                    <SidebarMenuButton
                                        icon={rui::icons::SETTINGS}
                                        tooltip="Settings"
                                        label="Settings"
                                        variant={MenuVariant::Outline}
                                        on_press={move || active.set(String::from("Settings"))}
                                    >
                                        "Settings"
                                    </SidebarMenuButton>
                                    <SidebarMenuAction
                                        show_on_hover=true
                                        label="More settings"
                                        on_press={move || active.set(String::from("Settings"))}
                                    >
                                        <svg src={rui::icons::MORE_HORIZONTAL.svg()} class="size-4 shrink-0" />
                                    </SidebarMenuAction>
                                </SidebarMenuItem>
                                <SidebarMenuItem>
                                    <SidebarMenuButton
                                        icon={rui::icons::MESSAGE_SQUARE}
                                        tooltip="Archived"
                                        label="Archived"
                                        disabled=true
                                    >
                                        "Archived"
                                    </SidebarMenuButton>
                                </SidebarMenuItem>
                            </SidebarMenu>
                        </SidebarGroupContent>
                    </SidebarGroup>
                    <SidebarSeparator />
                    <SidebarGroup>
                        <SidebarGroupLabel>"Loading"</SidebarGroupLabel>
                        <SidebarGroupContent>
                            <SidebarMenuSkeleton show_icon=true />
                            <SidebarMenuSkeleton width={85.0} />
                        </SidebarGroupContent>
                    </SidebarGroup>
                </SidebarContent>
                <SidebarFooter>
                    <SidebarMenu>
                        <SidebarMenuItem>
                            <SidebarMenuButton
                                icon={rui::icons::USER_ROUND}
                                tooltip="Ada Lovelace"
                                label="Ada Lovelace"
                            >
                                "Ada Lovelace"
                            </SidebarMenuButton>
                        </SidebarMenuItem>
                    </SidebarMenu>
                </SidebarFooter>
                <SidebarRail />
            </Sidebar>
            <SidebarInset>
                <header class="flex h-12 shrink-0 items-center gap-2 border-b border-border px-3">
                    <SidebarTrigger />
                    <span class="text-sm font-medium">"Dashboard"</span>
                </header>
                <div class="flex flex-1 flex-col gap-3 p-6">
                    <span class="text-sm text-muted-foreground">
                        {move || format!("Selected: {}", active.get())}
                    </span>
                    <div class="flex flex-wrap gap-2">
                        <button class="inline-flex h-8 items-center justify-center rounded-md bg-primary px-3 text-sm font-medium text-primary-foreground">
                            "New project"
                        </button>
                        <button class="inline-flex h-8 items-center justify-center rounded-md border border-border bg-background px-3 text-sm font-medium text-foreground">
                            "Share"
                        </button>
                    </div>
                </div>
            </SidebarInset>
        </SidebarProvider>
    }
}

/// An expanded sidebar with groups, a nested collapsible group, a badge, an
/// action, and a footer.
#[story]
pub fn default() -> impl View {
    demo_sidebar(Variant::Sidebar, Collapsible::Offcanvas, Prop::Value(true), false)
}

/// The icon-only sidebar state.
#[story]
pub fn icon_mode() -> impl View {
    demo_sidebar(Variant::Sidebar, Collapsible::Icon, Prop::Value(false), false)
}

/// The floating sidebar frame.
#[story]
pub fn floating() -> impl View {
    demo_sidebar(Variant::Floating, Collapsible::Offcanvas, Prop::Value(true), false)
}

/// The inset sidebar frame.
#[story]
pub fn inset() -> impl View {
    demo_sidebar(Variant::Inset, Collapsible::Offcanvas, Prop::Value(true), false)
}

/// The sidebar with its nested collapsible group open.
#[story]
pub fn nested() -> impl View {
    demo_sidebar(Variant::Sidebar, Collapsible::Offcanvas, Prop::Value(true), true)
}
```
::

## Installation

:cli-command{command="add sidebar"}

## Ownership

Copies the component source to `src/ui/sidebar.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot sidebar --story default`
- `icon_mode` — `cargo rui screenshot sidebar --story icon_mode`
- `floating` — `cargo rui screenshot sidebar --story floating`
- `inset` — `cargo rui screenshot sidebar --story inset`
- `nested` — `cargo rui screenshot sidebar --story nested`
