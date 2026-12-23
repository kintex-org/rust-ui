//! Context menu primitive: a menu opened at a pointer position.
//!
//! - Parts: [`Root`](crate::context_menu::Root) (state),
//!   [`Trigger`](crate::context_menu::Trigger) (the area that opens the menu),
//!   and [`Content`](crate::context_menu::Content) (role `menu`); the items and
//!   groups are the ones from [`menu`] and are re-exported here
//! - Opening: a right-click at the pointer position, a long press through a
//!   timer, and Shift+F10 or the context-menu key anchored at the trigger
//! - Keyboard, state attributes, and focus return: the same model as
//!   [`menu`], because both share the menu level
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_core::view::Children;
//! use rui_primitives::context_menu::{Content, ContentProps, Item, ItemProps, Root, RootProps, Trigger, TriggerProps};
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(Root(
//!     RootProps::builder()
//!         .children(
//!             Children::new()
//!                 .child(Trigger(TriggerProps::builder().label("Canvas").build()))
//!                 .child(Content(
//!                     ContentProps::builder()
//!                         .children(Children::new().child(Item(
//!                             ItemProps::builder().value("paste").label("Paste").build(),
//!                         )))
//!                         .build(),
//!                 )),
//!         )
//!         .build(),
//! ));
//! assert!(tree.node(root).is_some());
//! ```

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use rui_core::events::{Event, InputEvent, Key, KeyState, MouseButton, NamedKey, TimerId};
use rui_core::geom::Point;
use rui_core::reactive::{
    Callback, IntoCallback, IntoProp, Prop, Signal, on_cleanup, provide_context, signal,
    use_context,
};
use rui_core::tree::TreeHandle;
use rui_core::view::{Children, NodeRef, SourceLocation, View, component};
use rui_style::Class;

use crate::menu::{self, CaptureHandle, MenuContext, OpenFocus};
use crate::popper::{Align, Popper, PopperProps, Side, mounted_list};
use crate::shared::{PartRoot, controllable, fixed_point_class, is_primary_pointer};

/// Items, groups, and submenus of a context menu. They are the parts of the
/// [`menu`] primitive and read the menu level that
/// [`Content`] provides.
pub use crate::menu::{
    CheckboxItem, CheckboxItemProps, Group, GroupProps, Item, ItemProps, Label, LabelProps,
    RadioGroup, RadioGroupProps, RadioItem, RadioItemProps, Separator, SeparatorProps, Sub,
    SubContent, SubContentProps, SubProps, SubTrigger, SubTriggerProps,
};

/// Default delay before a primary press turns into a long press.
const LONG_PRESS_DELAY: Duration = Duration::from_millis(500);

/// Maximum pointer travel in logical pixels that still counts as a long press.
const LONG_PRESS_SLOP: f32 = 10.0;

/// Context that [`Root`](crate::context_menu::Root) provides to its parts.
#[derive(Clone)]
pub(crate) struct ContextMenuContext {
    menu: MenuContext,
    anchor: Signal<Point>,
    anchor_ref: NodeRef,
    /// Pending long-press timer as a plain cell: the timer callback runs on
    /// the tree clock and must not write a signal after the root unmounted.
    long_press: Rc<Cell<Option<TimerId>>>,
    press_point: Signal<Point>,
    /// Tree handle captured at mount, so the trigger cleanup can cancel a
    /// pending long press.
    tree: Rc<RefCell<Option<TreeHandle>>>,
}

/// Sets the anchor position and opens the menu level at it.
fn open_at(context: &ContextMenuContext, position: Point, focus: OpenFocus) {
    context.anchor.set(position);
    menu::open_level(&context.menu, focus);
}

/// Cancels a pending long press.
fn cancel_long_press(context: &ContextMenuContext, cx: &mut rui_core::events::EventCtx<'_>) {
    if let Some(timer) = context.long_press.get() {
        cx.cancel_timer(timer);
        context.long_press.set(None);
    }
}

/// Cancels a pending long press when the trigger unmounts, so the timer
/// callback never opens a menu whose trigger is gone and never writes the
/// disposed signals of a removed root.
fn cancel_long_press_on_cleanup(context: &ContextMenuContext) {
    let Some(handle) = context.tree.borrow().clone() else {
        return;
    };
    if let Some(timer) = context.long_press.take() {
        handle.cancel_timer(timer);
    }
}

/// Props for [`Root`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::context_menu::RootProps;
///
/// let _props = RootProps::builder().default_open(false).build();
/// ```
pub struct RootProps {
    pub(crate) open: Option<Prop<bool>>,
    pub(crate) default_open: bool,
    pub(crate) on_open_change: Callback<bool>,
    pub(crate) disabled: Prop<bool>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`RootProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::context_menu::RootProps;
///
/// let _builder = RootProps::builder();
/// ```
#[derive(Default)]
pub struct RootPropsBuilder {
    open: Option<Prop<bool>>,
    default_open: bool,
    on_open_change: Option<Callback<bool>>,
    disabled: Option<Prop<bool>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl RootProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn builder() -> RootPropsBuilder {
        RootPropsBuilder::default()
    }
}

impl RootPropsBuilder {
    /// Sets the controlled open state.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::context_menu::RootProps;
    ///
    /// let open = signal(false);
    /// let _props = RootProps::builder().open(open).build();
    /// ```
    pub fn open<M>(mut self, open: impl IntoProp<bool, M>) -> Self {
        self.open = Some(open.into_prop());
        self
    }

    /// Sets the initial open state of an uncontrolled menu.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::RootProps;
    ///
    /// let _props = RootProps::builder().default_open(true).build();
    /// ```
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }

    /// Sets the callback fired with the requested open state.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::RootProps;
    ///
    /// let _props = RootProps::builder().on_open_change(|_open| {}).build();
    /// ```
    pub fn on_open_change<M>(mut self, callback: impl IntoCallback<bool, M>) -> Self {
        self.on_open_change = Some(callback.into_callback());
        self
    }

    /// Sets whether the whole menu is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::RootProps;
    ///
    /// let _props = RootProps::builder().disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::RootProps;
    /// use rui_style::Class;
    ///
    /// let _props = RootProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the test identifier used by inspection and tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::RootProps;
    ///
    /// let _props = RootProps::builder().test_id("canvas-menu").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Adopts the first child element instead of rendering an own `div`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::RootProps;
    ///
    /// let _props = RootProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children of the root.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::context_menu::RootProps;
    ///
    /// let _props = RootProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the root.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::context_menu::RootProps;
    ///
    /// let _props = RootProps::builder().child(div()).build();
    /// ```
    pub fn child(mut self, child: impl View) -> Self {
        let children = self.children.take().unwrap_or_default().child(child);
        self.children = Some(children);
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn build(self) -> RootProps {
        RootProps {
            open: self.open,
            default_open: self.default_open,
            on_open_change: self.on_open_change.unwrap_or_else(|| Callback::new(|_| {})),
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the context menu root and provides the context its parts read.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::context_menu::{Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(RootProps::builder().build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    component(
        "ContextMenu.Root",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let RootProps {
                open,
                default_open,
                on_open_change,
                disabled,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let control = controllable(open, default_open, on_open_change);
            let set_open = Rc::clone(&control.write);
            let menu_context = menu::level_context(
                control.read.clone(),
                set_open,
                NodeRef::new(),
                disabled.clone(),
                None,
            );
            // The re-exported menu parts read the menu level directly.
            provide_context(menu_context.clone());
            let context = ContextMenuContext {
                menu: menu_context,
                anchor: signal(Point::ZERO),
                anchor_ref: NodeRef::new(),
                long_press: Rc::new(Cell::new(None)),
                press_point: signal(Point::ZERO),
                tree: Rc::new(RefCell::new(None)),
            };
            provide_context(context.clone());
            on_cleanup({
                let context = context.clone();
                move || cancel_long_press_on_cleanup(&context)
            });

            CaptureHandle {
                child: PartRoot::new(as_child)
                    .class(class)
                    .test_id(test_id)
                    .attr("data-disabled", {
                        let disabled = disabled.clone();
                        move || disabled.get()
                    })
                    .finish(children),
                tree: Rc::clone(&context.tree),
            }
        },
    )
}

/// Props for [`Trigger`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::context_menu::TriggerProps;
///
/// let _props = TriggerProps::builder().label("Canvas").build();
/// ```
pub struct TriggerProps {
    pub(crate) label: Option<Prop<String>>,
    pub(crate) disabled: Prop<bool>,
    pub(crate) long_press_delay: Duration,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`TriggerProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::context_menu::TriggerProps;
///
/// let _builder = TriggerProps::builder();
/// ```
#[derive(Default)]
pub struct TriggerPropsBuilder {
    label: Option<Prop<String>>,
    disabled: Option<Prop<bool>>,
    long_press_delay: Option<Duration>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl TriggerProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().build();
    /// ```
    pub fn builder() -> TriggerPropsBuilder {
        TriggerPropsBuilder::default()
    }
}

impl TriggerPropsBuilder {
    /// Sets the accessible name of the trigger area.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().label("Canvas").build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets whether the trigger is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets how long a primary press must be held to open the menu.
    ///
    /// # Example
    ///
    /// ```rust
    /// use std::time::Duration;
    ///
    /// use rui_primitives::context_menu::TriggerProps;
    ///
    /// let _props = TriggerProps::builder()
    ///     .long_press_delay(Duration::from_millis(300))
    ///     .build();
    /// ```
    pub fn long_press_delay(mut self, delay: Duration) -> Self {
        self.long_press_delay = Some(delay);
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::TriggerProps;
    /// use rui_style::Class;
    ///
    /// let _props = TriggerProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the test identifier used by inspection and tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().test_id("canvas").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Adopts the first child element instead of rendering an own `div`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children of the trigger area.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::context_menu::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the trigger area.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::context_menu::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().child(div()).build();
    /// ```
    pub fn child(mut self, child: impl View) -> Self {
        let children = self.children.take().unwrap_or_default().child(child);
        self.children = Some(children);
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().build();
    /// ```
    pub fn build(self) -> TriggerProps {
        TriggerProps {
            label: self.label,
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            long_press_delay: self.long_press_delay.unwrap_or(LONG_PRESS_DELAY),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the area that opens the context menu.
///
/// A right-click opens the menu at the pointer, holding the primary button
/// opens it after `long_press_delay`, and Shift+F10 or the context-menu key
/// opens it at the trigger.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::context_menu::{Root, RootProps, Trigger, TriggerProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Trigger(TriggerProps::builder().label("Canvas").build()))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Trigger(props: TriggerProps) -> impl View {
    component(
        "ContextMenu.Trigger",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let TriggerProps {
                label,
                disabled,
                long_press_delay,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context = use_context::<ContextMenuContext>()
                .expect("ContextMenu.Trigger must be placed inside ContextMenu.Root");
            on_cleanup({
                let context = context.clone();
                move || cancel_long_press_on_cleanup(&context)
            });
            let menu = context.menu.clone();
            let node_ref = menu.trigger.clone();
            let open = menu.open.clone();
            let context_for_press = context.clone();
            let context_for_key = context.clone();
            let disabled_for_press = disabled.clone();
            let disabled_for_key = disabled.clone();

            PartRoot::new(as_child)
                .class(class)
                .label(label)
                .test_id(test_id)
                .node_ref(node_ref)
                .attr("tabindex", "0")
                .attr("aria-haspopup", "menu")
                .attr("aria-expanded", {
                    let open = open.clone();
                    move || if open.get() { "true" } else { "false" }
                })
                .attr("aria-controls", menu.content_id())
                .attr(
                    "data-state",
                    move || if open.get() { "open" } else { "closed" },
                )
                .attr("disabled", {
                    let menu = context.menu.clone();
                    let disabled = disabled.clone();
                    move || disabled.get() || menu.disabled.get()
                })
                .attr("data-disabled", {
                    let menu = context.menu.clone();
                    let disabled = disabled.clone();
                    move || disabled.get() || menu.disabled.get()
                })
                .on(Event::Press, move |cx| {
                    if disabled_for_press.get() || context_for_press.menu.disabled.get() {
                        return;
                    }
                    let right_button = matches!(
                        cx.input(),
                        InputEvent::Pointer(pointer)
                            if matches!(pointer.button, Some(MouseButton::Right))
                    );
                    if right_button {
                        if let Some(position) = cx.pointer_position() {
                            open_at(&context_for_press, position, OpenFocus::Content);
                        }
                        return;
                    }
                    if !is_primary_pointer(cx) {
                        return;
                    }
                    let Some(position) = cx.pointer_position() else {
                        return;
                    };
                    cancel_long_press(&context_for_press, cx);
                    context_for_press.press_point.set(position);
                    let open_context = context_for_press.clone();
                    let timer = cx.schedule_at(cx.now() + long_press_delay, move || {
                        open_context.long_press.set(None);
                        let position = open_context.press_point.get();
                        open_at(&open_context, position, OpenFocus::Content);
                    });
                    context_for_press.long_press.set(Some(timer));
                })
                .on(Event::Release, {
                    let context = context.clone();
                    move |cx| cancel_long_press(&context, cx)
                })
                .on(Event::PointerLeave, {
                    let context = context.clone();
                    move |cx| cancel_long_press(&context, cx)
                })
                .on(Event::Move, {
                    let context = context.clone();
                    move |cx| {
                        let Some(position) = cx.pointer_position() else {
                            return;
                        };
                        if position.distance(context.press_point.get()) > LONG_PRESS_SLOP {
                            cancel_long_press(&context, cx);
                        }
                    }
                })
                .on(Event::KeyDown, move |cx| {
                    let InputEvent::Key(key) = cx.input() else {
                        return;
                    };
                    if key.state != KeyState::Pressed
                        || cx.target() != cx.current_target()
                        || disabled_for_key.get()
                        || context_for_key.menu.disabled.get()
                    {
                        return;
                    }
                    let menu_key = match &key.key {
                        Key::Named(NamedKey::ContextMenu) => true,
                        Key::Named(NamedKey::F10) => key.modifiers.shift,
                        _ => false,
                    };
                    if !menu_key {
                        return;
                    }
                    cx.prevent_default();
                    let position = context_for_key
                        .menu
                        .trigger
                        .bounds()
                        .map(|bounds| Point::new(bounds.left(), bounds.bottom()))
                        .unwrap_or(Point::ZERO);
                    open_at(&context_for_key, position, OpenFocus::First);
                })
                .finish(children)
        },
    )
}

/// Props for [`Content`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::context_menu::ContentProps;
///
/// let _props = ContentProps::builder().build();
/// ```
pub struct ContentProps {
    pub(crate) side: Side,
    pub(crate) align: Align,
    pub(crate) offset: f32,
    pub(crate) padding: f32,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) children: Children,
}

/// Builder for [`ContentProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::context_menu::ContentProps;
///
/// let _builder = ContentProps::builder();
/// ```
#[derive(Default)]
pub struct ContentPropsBuilder {
    side: Option<Side>,
    align: Option<Align>,
    offset: Option<f32>,
    padding: Option<f32>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    children: Option<Children>,
}

impl ContentProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::ContentProps;
    ///
    /// let _props = ContentProps::builder().build();
    /// ```
    pub fn builder() -> ContentPropsBuilder {
        ContentPropsBuilder::default()
    }
}

impl ContentPropsBuilder {
    /// Sets the preferred side of the pointer position.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::ContentProps;
    /// use rui_primitives::popper::Side;
    ///
    /// let _props = ContentProps::builder().side(Side::Right).build();
    /// ```
    pub fn side(mut self, side: Side) -> Self {
        self.side = Some(side);
        self
    }

    /// Sets the alignment along the pointer position.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::ContentProps;
    /// use rui_primitives::popper::Align;
    ///
    /// let _props = ContentProps::builder().align(Align::End).build();
    /// ```
    pub fn align(mut self, align: Align) -> Self {
        self.align = Some(align);
        self
    }

    /// Sets the gap between pointer and content in logical pixels.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::ContentProps;
    ///
    /// let _props = ContentProps::builder().offset(2.0).build();
    /// ```
    pub fn offset(mut self, offset: f32) -> Self {
        self.offset = Some(offset);
        self
    }

    /// Sets the minimum distance to the viewport edges.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::ContentProps;
    ///
    /// let _props = ContentProps::builder().padding(8.0).build();
    /// ```
    pub fn padding(mut self, padding: f32) -> Self {
        self.padding = Some(padding);
        self
    }

    /// Sets the class binding forwarded to the menu element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::ContentProps;
    /// use rui_style::Class;
    ///
    /// let _props = ContentProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the test identifier used by inspection and tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::ContentProps;
    ///
    /// let _props = ContentProps::builder().test_id("canvas-menu").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Sets the items rendered inside the menu.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::context_menu::ContentProps;
    ///
    /// let _props = ContentProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the menu.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::context_menu::ContentProps;
    ///
    /// let _props = ContentProps::builder().child(div()).build();
    /// ```
    pub fn child(mut self, child: impl View) -> Self {
        let children = self.children.take().unwrap_or_default().child(child);
        self.children = Some(children);
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::context_menu::ContentProps;
    ///
    /// let _props = ContentProps::builder().build();
    /// ```
    pub fn build(self) -> ContentProps {
        ContentProps {
            side: self.side.unwrap_or(Side::Bottom),
            align: self.align.unwrap_or(Align::Start),
            offset: self.offset.unwrap_or(2.0),
            padding: self.padding.unwrap_or(8.0),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the context menu on the overlay layer at the last pointer position.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::context_menu::{Content, ContentProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Content(ContentProps::builder().build()))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Content(props: ContentProps) -> impl View {
    component(
        "ContextMenu.Content",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let ContentProps {
                side,
                align,
                offset,
                padding,
                class,
                test_id,
                children,
            } = props;
            let context = use_context::<ContextMenuContext>()
                .expect("ContextMenu.Content must be placed inside ContextMenu.Root");
            let menu = context.menu.clone();
            let open = menu.open.clone();
            let anchor = context.anchor;
            let marker = {
                let anchor_ref = context.anchor_ref.clone();
                rui_core::view::div()
                    .class(move || fixed_point_class(anchor.get()))
                    .attr("aria-hidden", "true")
                    .node_ref(anchor_ref)
            };
            let panel =
                menu::content_panel(&menu, open.clone(), side, class, test_id, None, children);
            let on_dismiss = {
                let menu = menu.clone();
                move |reason| menu::dismiss_level(&menu, reason)
            };
            let popper = mounted_list(open, move |hidden| {
                Popper(
                    PopperProps::builder()
                        .anchor_node(context.anchor_ref.clone())
                        .side(side)
                        .align(align)
                        .offset(offset)
                        .padding(padding)
                        .dismiss_on_escape(true)
                        .dismiss_on_outside_pointer(true)
                        .dismiss_on_focus_outside(true)
                        .trap_focus(false)
                        .restore_focus(false)
                        .auto_focus(false)
                        .outside_ignore(menu.trigger.clone())
                        .on_dismiss(on_dismiss)
                        .class(hidden)
                        .child(panel)
                        .build(),
                )
            });
            rui_core::view::div().child(marker).child(popper)
        },
    )
}
