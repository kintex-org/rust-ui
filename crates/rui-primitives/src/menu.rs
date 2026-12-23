//! Menu primitive and the base for dropdown menus.
//!
//! - Parts: [`Root`](crate::menu::Root) (state), [`Trigger`](crate::menu::Trigger),
//!   [`Content`](crate::menu::Content) (role `menu`),
//!   [`Item`](crate::menu::Item) (role `menuitem`),
//!   [`CheckboxItem`](crate::menu::CheckboxItem) (role `menuitemcheckbox`),
//!   [`RadioGroup`](crate::menu::RadioGroup) and
//!   [`RadioItem`](crate::menu::RadioItem) (role `menuitemradio`),
//!   [`Group`](crate::menu::Group), [`Label`](crate::menu::Label),
//!   [`Separator`](crate::menu::Separator), and the submenu parts
//!   [`Sub`](crate::menu::Sub), [`SubTrigger`](crate::menu::SubTrigger), and
//!   [`SubContent`](crate::menu::SubContent)
//! - Keyboard: Up/Down move the highlight and focus (wrapping), Home/End jump to
//!   the first/last enabled item, type-ahead jumps to an item by its label
//!   through a timer-reset buffer, Enter and Space activate the highlighted
//!   item and close the menu, Escape closes the open level and returns focus to
//!   its trigger, Right opens a submenu, Left closes it
//! - State: controlled via `open` or uncontrolled via `default_open`; parts
//!   expose `data-state`, `data-highlighted`, `data-disabled`, and `aria-*`
//!
//! The menu opens on the overlay layer through [`Popper`](crate::popper::Popper),
//! so outside presses, focus outside, and Escape dismiss it, and the focus
//! returns to the trigger. Nested submenus are further overlay layers: Escape
//! closes the innermost one first. Highlighting moves keyboard focus, which is
//! the roving-tabindex model of the WAI-ARIA menu pattern; disabled items are
//! skipped by every navigation.
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_core::view::Children;
//! use rui_primitives::menu::{Content, ContentProps, Item, ItemProps, Root, RootProps, Trigger, TriggerProps};
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(Root(
//!     RootProps::builder()
//!         .children(
//!             Children::new()
//!                 .child(Trigger(TriggerProps::builder().label("Edit").build()))
//!                 .child(Content(
//!                     ContentProps::builder()
//!                         .children(Children::new().child(Item(
//!                             ItemProps::builder().value("copy").label("Copy").build(),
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
use std::time::{Duration, Instant};

use rui_core::access::AccessRole;
use rui_core::events::{Event, EventCtx, InputEvent, Key, KeyState, NamedKey, TimerId};
use rui_core::geom::{Point, Rect};
use rui_core::reactive::{
    Callback, IntoCallback, IntoProp, Memo, Prop, Signal, effect, memo, on_cleanup,
    provide_context, signal, use_context,
};
use rui_core::tree::{BuildCx, NodeId, TreeHandle};
use rui_core::view::{AnyView, Children, NodeRef, SourceLocation, View, component};
use rui_style::Class;

use crate::popper::{Align, DismissReason, Popper, PopperProps, Side, mounted_list, placed_panel};
use crate::roving::{Orientation, RovingGroup, RovingItem};
use crate::shared::{
    PartRoot, Typeahead, controllable, edge_enabled, id_slice, is_primary_pointer, next_id_prefix,
    prefix_enabled,
};

/// Delay before hovering a submenu trigger opens the submenu.
const HOVER_OPEN_DELAY: Duration = Duration::from_millis(100);

/// Delay before leaving a submenu trigger closes the submenu again. Entering the
/// submenu content cancels the pending close, so the pointer may cross the gap
/// between trigger and content.
const HOVER_CLOSE_DELAY: Duration = Duration::from_millis(300);

/// Which item a freshly opened menu level focuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenFocus {
    /// Focus the content without highlighting an item (pointer). A highlight
    /// the pointer is not on would look like a stuck hover.
    Content,
    /// Focus the first enabled item (Enter, Space, Down, Right).
    First,
    /// Focus the last enabled item (Up, Left of a horizontal bar).
    Last,
}

/// Context that a menu level provides to its parts.
///
/// The root and every [`Sub`](crate::menu::Sub) create one, so a part always
/// reads the state of its own level.
#[derive(Clone)]
pub(crate) struct MenuContext {
    pub(crate) open: Prop<bool>,
    pub(crate) set_open: Rc<dyn Fn(bool)>,
    pub(crate) close_self: Rc<dyn Fn()>,
    pub(crate) close_all: Rc<dyn Fn()>,
    pub(crate) group: RovingGroup,
    pub(crate) highlight: Signal<Option<String>>,
    pub(crate) trigger: NodeRef,
    pub(crate) content: NodeRef,
    pub(crate) id_prefix: String,
    pub(crate) disabled: Prop<bool>,
    pub(crate) typeahead: Typeahead,
    pub(crate) parent: Option<Rc<MenuContext>>,
    pub(crate) hover: HoverTimers,
    /// The one tab stop of the level, computed once per change in a memo so
    /// every item binding only compares its identity with it.
    pub(crate) tab_stop: Memo<Option<String>>,
    /// Tree handle captured at mount, so cleanups can cancel pending timers.
    pub(crate) tree: Rc<RefCell<Option<TreeHandle>>>,
    /// Pointer path from this level toward an open submenu, if any.
    grace: Rc<RefCell<Option<SubmenuGrace>>>,
}

/// Pointer hover handling of a submenu level.
pub(crate) struct HoverBehavior {
    context: MenuContext,
}

impl HoverBehavior {
    /// Cancels a pending close and records that the pointer is inside.
    fn content_enter(&self, cx: &mut EventCtx<'_>) {
        cancel_hover_close(cx, &self.context);
        if let Some(parent) = &self.context.parent {
            parent.grace.take();
        }
    }

    /// Re-arms the delayed close when the pointer leaves the submenu content.
    fn content_leave(&self, cx: &mut EventCtx<'_>) {
        schedule_hover_close(cx, &self.context);
    }
}

/// Pending hover timers of a submenu level.
///
/// Plain cells instead of signals: the timer callbacks run on the tree clock
/// and must stay writable when a level unmounts, where a signal write would
/// panic. The level cancels the timers in its cleanup instead.
#[derive(Clone)]
pub(crate) struct HoverTimers {
    opening: Rc<Cell<Option<TimerId>>>,
    closing: Rc<Cell<Option<TimerId>>>,
}

/// Triangle between the point where the pointer left a submenu trigger and the
/// near edge of the open submenu.
///
/// While the pointer moves through it toward the submenu, the items in between
/// neither take the highlight nor close the submenu.
struct SubmenuGrace {
    apex: Point,
    near_x: f32,
    top: f32,
    bottom: f32,
    last_x: f32,
    deadline: Instant,
    /// Item under the pointer that gets the highlight if the submenu closes.
    pending: Option<String>,
}

impl SubmenuGrace {
    /// Distance the triangle starts behind the pointer, so a steep path out of
    /// the trigger still counts as heading for the submenu.
    const BLEED: f32 = 5.0;

    /// Returns `None` when the submenu is not beside the pointer.
    fn new(pointer: Point, submenu: Rect, now: Instant) -> Option<Self> {
        let (near_x, bleed) = if submenu.left() > pointer.x {
            (submenu.left(), -Self::BLEED)
        } else if submenu.right() < pointer.x {
            (submenu.right(), Self::BLEED)
        } else {
            return None;
        };
        Some(Self {
            apex: Point::new(pointer.x + bleed, pointer.y),
            near_x,
            top: submenu.top(),
            bottom: submenu.bottom(),
            last_x: pointer.x,
            deadline: now + HOVER_CLOSE_DELAY,
            pending: None,
        })
    }

    /// Returns whether the pointer is still on its way to the submenu.
    fn holds(&mut self, pointer: Point, now: Instant) -> bool {
        let span = self.near_x - self.apex.x;
        let moved = pointer.x - self.last_x;
        self.last_x = pointer.x;
        let progress = (pointer.x - self.apex.x) / span;
        if now >= self.deadline || moved * span < 0.0 || !(0.0..=1.0).contains(&progress) {
            return false;
        }
        let top = self.apex.y + (self.top - self.apex.y) * progress;
        let bottom = self.apex.y + (self.bottom - self.apex.y) * progress;
        (top..=bottom).contains(&pointer.y)
    }
}

impl MenuContext {
    /// Returns whether this level is a submenu.
    fn is_sub(&self) -> bool {
        self.parent.is_some()
    }

    /// Closes the whole menu tree and returns the focus to the root trigger.
    fn close_all(&self) {
        (self.close_all)();
    }

    /// Moves focus and the highlight to `value`.
    fn highlight_value(&self, value: &str) {
        self.highlight.set(Some(value.to_string()));
        self.group.focus_value(value);
    }

    /// Handles a pointer move over an item: the highlight and the focus follow
    /// the pointer, and a disabled item clears them.
    ///
    /// Only real pointer moves count. A `PointerEnter` also fires when the
    /// keyboard scrolls the list under a resting pointer, and would then steal
    /// the highlight. Returns whether the item is the hovered one.
    fn hover_item(
        &self,
        cx: &mut EventCtx<'_>,
        identity: &str,
        node: &NodeRef,
        disabled: bool,
    ) -> bool {
        if !self.open.get() {
            return false;
        }
        let Some(pointer) = cx.pointer_position() else {
            return false;
        };
        {
            let mut grace = self.grace.borrow_mut();
            if let Some(path) = grace.as_mut() {
                if path.holds(pointer, cx.now()) {
                    path.pending = (!disabled).then(|| identity.to_string());
                    return false;
                }
                *grace = None;
            }
        }
        if disabled {
            if self.highlight.get().is_some() {
                self.clear_highlight(cx);
            }
            return false;
        }
        if self.highlight.get().as_deref() != Some(identity) {
            self.highlight.set(Some(identity.to_string()));
        }
        if let Some(node) = node.id() {
            cx.focus(node);
        }
        true
    }

    /// Clears the highlight when the pointer leaves the highlighted item.
    fn leave_item(&self, cx: &mut EventCtx<'_>, identity: &str) {
        if let Some(path) = self.grace.borrow_mut().as_mut()
            && path.pending.as_deref() == Some(identity)
        {
            path.pending = None;
        }
        let by_pointer = matches!(cx.input(), InputEvent::Pointer(_));
        if by_pointer && self.open.get() && self.highlight.get().as_deref() == Some(identity) {
            self.clear_highlight(cx);
        }
    }

    /// Removes the highlight and parks the focus on the content element, which
    /// keeps the arrow keys working without a highlighted item.
    fn clear_highlight(&self, cx: &mut EventCtx<'_>) {
        self.highlight.set(None);
        if let Some(content) = self.content.id() {
            cx.focus(content);
        }
    }

    /// Returns the DOM id of this level's content element.
    pub(crate) fn content_id(&self) -> String {
        format!("{}-content", self.id_prefix)
    }

    /// Returns the DOM id of an item element.
    pub(crate) fn item_id(&self, value: &str) -> String {
        format!("{}-item-{}", self.id_prefix, id_slice(value))
    }
}

/// Builds the context of one menu level.
pub(crate) fn level_context(
    open: Prop<bool>,
    set_open: Rc<dyn Fn(bool)>,
    trigger: NodeRef,
    disabled: Prop<bool>,
    parent: Option<Rc<MenuContext>>,
) -> MenuContext {
    let highlight = signal(None);
    let close_self: Rc<dyn Fn()> = {
        let set_open = Rc::clone(&set_open);
        let trigger = trigger.clone();
        Rc::new(move || {
            set_open(false);
            highlight.set(None);
            trigger.focus();
        })
    };
    let close_all = match &parent {
        Some(parent) => Rc::clone(&parent.close_all),
        None => Rc::clone(&close_self),
    };
    let group = RovingGroup::new(Orientation::Vertical, true);
    // The tab stop is computed once per change for the whole level: the
    // highlighted enabled item, or the first enabled item when nothing is
    // highlighted. Every item binding only compares its identity with it,
    // instead of cloning and scanning the group per item.
    let tab_stop = {
        let group = group.clone();
        memo(move || {
            let current = highlight.get();
            group.with_items(|items| {
                let highlighted_present = current.as_deref().is_some_and(|value| {
                    items
                        .iter()
                        .any(|item| !item.disabled.get() && item.value == value)
                });
                if highlighted_present {
                    current.clone()
                } else {
                    items
                        .iter()
                        .find(|item| !item.disabled.get())
                        .map(|item| item.value.clone())
                }
            })
        })
    };
    MenuContext {
        open,
        set_open,
        close_self,
        close_all,
        group,
        highlight,
        trigger,
        content: NodeRef::new(),
        id_prefix: next_id_prefix("menu"),
        disabled,
        typeahead: Typeahead::new(),
        parent,
        hover: HoverTimers {
            opening: Rc::new(Cell::new(None)),
            closing: Rc::new(Cell::new(None)),
        },
        tab_stop,
        tree: Rc::new(RefCell::new(None)),
        grace: Rc::new(RefCell::new(None)),
    }
}

/// Props for [`Root`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::RootProps;
///
/// let _props = RootProps::builder().default_open(true).build();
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
/// use rui_primitives::menu::RootProps;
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
    /// use rui_primitives::menu::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn builder() -> RootPropsBuilder {
        RootPropsBuilder::default()
    }
}

impl RootPropsBuilder {
    /// Sets the controlled open state; user interaction calls `on_open_change`
    /// and the owner updates this binding.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::menu::RootProps;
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
    /// use rui_primitives::menu::RootProps;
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
    /// use rui_primitives::menu::RootProps;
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
    /// use rui_primitives::menu::RootProps;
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
    /// use rui_primitives::menu::RootProps;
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
    /// use rui_primitives::menu::RootProps;
    ///
    /// let _props = RootProps::builder().test_id("menu").build();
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
    /// use rui_primitives::menu::RootProps;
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
    /// use rui_primitives::menu::RootProps;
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
    /// use rui_primitives::menu::RootProps;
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
    /// use rui_primitives::menu::RootProps;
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

/// Renders the menu root and provides the context its parts read.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::menu::{Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(RootProps::builder().build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    component(
        "Menu.Root",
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
            provide_context(level_context(
                control.read.clone(),
                set_open,
                NodeRef::new(),
                disabled.clone(),
                None,
            ));

            PartRoot::new(as_child)
                .class(class)
                .test_id(test_id)
                .attr("data-disabled", {
                    let disabled = disabled.clone();
                    move || disabled.get()
                })
                .finish(children)
        },
    )
}

/// Props for [`Trigger`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::TriggerProps;
///
/// let _props = TriggerProps::builder().label("File").build();
/// ```
pub struct TriggerProps {
    pub(crate) label: Option<Prop<String>>,
    pub(crate) disabled: Prop<bool>,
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
/// use rui_primitives::menu::TriggerProps;
///
/// let _builder = TriggerProps::builder();
/// ```
#[derive(Default)]
pub struct TriggerPropsBuilder {
    label: Option<Prop<String>>,
    disabled: Option<Prop<bool>>,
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
    /// use rui_primitives::menu::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().build();
    /// ```
    pub fn builder() -> TriggerPropsBuilder {
        TriggerPropsBuilder::default()
    }
}

impl TriggerPropsBuilder {
    /// Sets the accessible name of the trigger.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().label("File").build();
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
    /// use rui_primitives::menu::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().disabled(true).build();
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
    /// use rui_primitives::menu::TriggerProps;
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
    /// use rui_primitives::menu::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().test_id("trigger").build();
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
    /// use rui_primitives::menu::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children of the trigger.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::menu::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the trigger.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::menu::TriggerProps;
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
    /// use rui_primitives::menu::TriggerProps;
    ///
    /// let _props = TriggerProps::builder().build();
    /// ```
    pub fn build(self) -> TriggerProps {
        TriggerProps {
            label: self.label,
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the menu trigger.
///
/// The trigger has role `button`, `aria-haspopup="menu"`, the current
/// `aria-expanded`, and `data-state` `open`/`closed`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::menu::{Root, RootProps, Trigger, TriggerProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Trigger(TriggerProps::builder().label("File").build()))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Trigger(props: TriggerProps) -> impl View {
    component(
        "Menu.Trigger",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let TriggerProps {
                label,
                disabled,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context =
                use_context::<MenuContext>().expect("Menu.Trigger must be placed inside Menu.Root");
            let node_ref = context.trigger.clone();
            let open = context.open.clone();
            let context_for_key = context.clone();
            let disabled_for_key = disabled.clone();

            PartRoot::new(as_child)
                .class(class)
                .role(Some(AccessRole::Button))
                .label(label)
                .test_id(test_id)
                .node_ref(node_ref)
                .attr("tabindex", "0")
                .attr("aria-haspopup", "menu")
                .attr("aria-expanded", {
                    let open = open.clone();
                    move || if open.get() { "true" } else { "false" }
                })
                .attr("aria-controls", context.content_id())
                .attr(
                    "data-state",
                    move || if open.get() { "open" } else { "closed" },
                )
                .attr("disabled", {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    move || disabled.get() || context.disabled.get()
                })
                .attr("data-disabled", {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    move || disabled.get() || context.disabled.get()
                })
                .on(Event::Press, {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    move |cx| {
                        if !is_primary_pointer(cx) || disabled.get() || context.disabled.get() {
                            return;
                        }
                        if context.open.get() {
                            (context.close_self)();
                        } else {
                            open_level(&context, OpenFocus::Content);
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
                        || context_for_key.disabled.get()
                    {
                        return;
                    }
                    match &key.key {
                        Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space) => {
                            cx.prevent_default();
                            if !key.repeat && !context_for_key.open.get() {
                                open_level(&context_for_key, OpenFocus::First);
                            }
                        }
                        Key::Named(NamedKey::ArrowDown) => {
                            cx.prevent_default();
                            if !key.repeat {
                                open_level(&context_for_key, OpenFocus::First);
                            }
                        }
                        Key::Named(NamedKey::ArrowUp) => {
                            cx.prevent_default();
                            if !key.repeat {
                                open_level(&context_for_key, OpenFocus::Last);
                            }
                        }
                        _ => {}
                    }
                })
                .finish(children)
        },
    )
}

/// Opens a menu level and highlights the item it asks for.
///
/// The content stays mounted while closed, so the item is already registered
/// and can take focus in the same dispatch that opens the level.
pub(crate) fn open_level(context: &MenuContext, focus: OpenFocus) {
    let items = context.group.items();
    let target = match focus {
        OpenFocus::Content => {
            context.highlight.set(None);
            (context.set_open)(true);
            context.content.focus();
            return;
        }
        OpenFocus::First => edge_enabled(&items, false),
        OpenFocus::Last => edge_enabled(&items, true),
    };
    (context.set_open)(true);
    if let Some(value) = target {
        context.highlight_value(&value);
    } else {
        context.trigger.focus();
    }
}

/// Props for [`Content`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::ContentProps;
/// use rui_primitives::popper::Side;
///
/// let _props = ContentProps::builder().side(Side::Bottom).build();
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
/// use rui_primitives::menu::ContentProps;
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
    /// use rui_primitives::menu::ContentProps;
    ///
    /// let _props = ContentProps::builder().build();
    /// ```
    pub fn builder() -> ContentPropsBuilder {
        ContentPropsBuilder::default()
    }
}

impl ContentPropsBuilder {
    /// Sets the preferred side of the anchor.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::ContentProps;
    /// use rui_primitives::popper::Side;
    ///
    /// let _props = ContentProps::builder().side(Side::Top).build();
    /// ```
    pub fn side(mut self, side: Side) -> Self {
        self.side = Some(side);
        self
    }

    /// Sets the alignment along the anchor.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::ContentProps;
    /// use rui_primitives::popper::Align;
    ///
    /// let _props = ContentProps::builder().align(Align::End).build();
    /// ```
    pub fn align(mut self, align: Align) -> Self {
        self.align = Some(align);
        self
    }

    /// Sets the gap between anchor and content in logical pixels.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::ContentProps;
    ///
    /// let _props = ContentProps::builder().offset(8.0).build();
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
    /// use rui_primitives::menu::ContentProps;
    ///
    /// let _props = ContentProps::builder().padding(12.0).build();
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
    /// use rui_primitives::menu::ContentProps;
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
    /// use rui_primitives::menu::ContentProps;
    ///
    /// let _props = ContentProps::builder().test_id("menu").build();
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
    /// use rui_primitives::menu::ContentProps;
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
    /// use rui_primitives::menu::ContentProps;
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
    /// use rui_primitives::menu::ContentProps;
    ///
    /// let _props = ContentProps::builder().build();
    /// ```
    pub fn build(self) -> ContentProps {
        ContentProps {
            side: self.side.unwrap_or(Side::Bottom),
            align: self.align.unwrap_or(Align::Start),
            offset: self.offset.unwrap_or(4.0),
            padding: self.padding.unwrap_or(8.0),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the menu content on the overlay layer while the menu is open.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::menu::{Content, ContentProps, Root, RootProps};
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
        "Menu.Content",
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
            let context =
                use_context::<MenuContext>().expect("Menu.Content must be placed inside Menu.Root");
            let open = context.open.clone();
            let on_dismiss = {
                let context = context.clone();
                move |reason| dismiss_level(&context, reason)
            };
            let panel = content_panel(&context, open.clone(), side, class, test_id, None, children);
            mounted_list(open, move |hidden| {
                Popper(
                    PopperProps::builder()
                        .anchor_node(context.trigger.clone())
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
                        .outside_ignore(context.trigger.clone())
                        .on_dismiss(on_dismiss)
                        .class(hidden)
                        .child(panel)
                        .build(),
                )
            })
        },
    )
}

/// Closes a level for an overlay dismissal.
///
/// Only Escape returns the focus to the trigger; an outside press or a focus
/// change already points the focus at its new target.
pub(crate) fn dismiss_level(context: &MenuContext, reason: DismissReason) {
    if reason == DismissReason::Escape {
        (context.close_self)();
    } else {
        (context.set_open)(false);
        context.highlight.set(None);
    }
}

/// Renders the element with role `menu` that holds the items of one level.
pub(crate) fn content_panel(
    context: &MenuContext,
    open: Prop<bool>,
    side: Side,
    class: Prop<Class>,
    test_id: Option<String>,
    hover: Option<Rc<HoverBehavior>>,
    children: Children,
) -> impl View + use<> {
    let context = context.clone();
    placed_panel(side, move |side| {
        let mut root = PartRoot::own()
            .role(Some(AccessRole::Menu))
            .class(class)
            .test_id(test_id)
            .node_ref(context.content.clone())
            .attr("id", context.content_id())
            .attr("data-side", side)
            .attr(
                "data-state",
                move || if open.get() { "open" } else { "closed" },
            )
            .attr("tabindex", "-1")
            .on(Event::KeyDown, {
                let context = context.clone();
                move |cx| content_key_down(cx, &context)
            });
        if let Some(hover) = hover {
            root = root
                .on(Event::PointerEnter, {
                    let hover = Rc::clone(&hover);
                    move |cx| hover.content_enter(cx)
                })
                .on(Event::PointerLeave, {
                    let hover = Rc::clone(&hover);
                    move |cx| hover.content_leave(cx)
                });
        }
        root.finish(children)
    })
}

/// Handles a key press while the content itself has the focus, which is the
/// case after the pointer left the items.
fn content_key_down(cx: &mut EventCtx<'_>, context: &MenuContext) {
    let InputEvent::Key(key) = cx.input() else {
        return;
    };
    if key.state != KeyState::Pressed || cx.target() != cx.current_target() {
        return;
    }
    let items = context.group.items();
    let next = match &key.key {
        Key::Named(NamedKey::ArrowDown) | Key::Named(NamedKey::Home) => edge_enabled(&items, false),
        Key::Named(NamedKey::ArrowUp) | Key::Named(NamedKey::End) => edge_enabled(&items, true),
        Key::Named(NamedKey::ArrowLeft) if context.is_sub() => {
            cx.prevent_default();
            (context.close_self)();
            return;
        }
        _ => context
            .typeahead
            .feed(cx, key)
            .and_then(|query| prefix_enabled(&items, &query, None)),
    };
    if let Some(next) = next {
        cx.prevent_default();
        context.highlight_value(&next);
    }
}

/// Shared description of one selectable menu item.
struct ItemSpec {
    identity: String,
    label: Option<Prop<String>>,
    disabled: Prop<bool>,
    role: AccessRole,
    checked: Option<Prop<bool>>,
    state: Option<Prop<String>>,
    on_activate: Rc<dyn Fn()>,
    class: Prop<Class>,
    test_id: Option<String>,
    as_child: bool,
    children: Children,
}

/// Renders one menu item with its registration and keyboard handling.
fn render_item(spec: ItemSpec) -> AnyView {
    let context = use_context::<MenuContext>()
        .expect("menu items must be placed inside Menu.Root or Menu.Sub");
    let node_ref = NodeRef::new();
    let item = RovingItem::new(
        spec.identity.clone(),
        spec.label.clone().unwrap_or(Prop::Value(String::new())),
        node_ref.clone(),
    )
    .disabled(spec.disabled.clone());
    let token = item.token();
    context.group.register(item);
    on_cleanup({
        let group = context.group.clone();
        move || group.unregister(token)
    });

    let activate: Rc<dyn Fn()> = {
        let context = context.clone();
        let disabled = spec.disabled.clone();
        let on_activate = Rc::clone(&spec.on_activate);
        Rc::new(move || {
            if disabled.get() || context.disabled.get() {
                return;
            }
            on_activate();
        })
    };
    let identity = spec.identity;
    let context_for_highlight = context.clone();
    let mut root = PartRoot::new(spec.as_child)
        .class(spec.class)
        .role(Some(spec.role))
        .label(spec.label)
        .test_id(spec.test_id)
        .node_ref(node_ref.clone())
        .attr("id", context.item_id(&identity))
        .attr("data-highlighted", {
            let context = context.clone();
            let identity = identity.clone();
            move || context.highlight.get().as_deref() == Some(identity.as_str())
        })
        .attr("tabindex", {
            let context = context.clone();
            let identity = identity.clone();
            move || item_tabindex(&context, &identity)
        })
        .attr("disabled", {
            let context = context.clone();
            let disabled = spec.disabled.clone();
            move || disabled.get() || context.disabled.get()
        })
        .attr("aria-disabled", {
            let context = context.clone();
            let disabled = spec.disabled.clone();
            move || disabled.get() || context.disabled.get()
        })
        .attr("data-disabled", {
            let context = context.clone();
            let disabled = spec.disabled.clone();
            move || disabled.get() || context.disabled.get()
        })
        .on(Event::Focus, {
            let identity = identity.clone();
            move |_cx| context_for_highlight.highlight.set(Some(identity.clone()))
        })
        .on(Event::Move, {
            let context = context.clone();
            let identity = identity.clone();
            let disabled = spec.disabled.clone();
            move |cx| {
                let disabled = disabled.get() || context.disabled.get();
                context.hover_item(cx, &identity, &node_ref, disabled);
            }
        })
        .on(Event::PointerLeave, {
            let context = context.clone();
            let identity = identity.clone();
            move |cx| context.leave_item(cx, &identity)
        })
        .on(Event::Click, {
            let activate = Rc::clone(&activate);
            move |cx| {
                if cx.is_default_prevented() {
                    return;
                }
                activate();
            }
        })
        .on(Event::KeyDown, {
            let context = context.clone();
            let identity = identity.clone();
            let activate = Rc::clone(&activate);
            move |cx| item_key_down(cx, &context, &identity, &activate)
        });
    if let Some(checked) = spec.checked {
        root = root.attr(
            "aria-checked",
            move || {
                if checked.get() { "true" } else { "false" }
            },
        );
    }
    if let Some(state) = spec.state {
        root = root.attr("data-state", move || state.get());
    }
    root.finish(spec.children)
}

/// Returns the `tabindex` of an item: the highlighted item is the tab stop,
/// and when nothing is highlighted the first enabled item keeps the level
/// reachable. The tab stop is computed once per level in a memo; the item
/// only compares its identity with it.
fn item_tabindex(context: &MenuContext, identity: &str) -> String {
    let tabbable = context.tab_stop.get().as_deref() == Some(identity);
    String::from(if tabbable { "0" } else { "-1" })
}

/// Handles a key press on a focused menu item.
fn item_key_down(
    cx: &mut EventCtx<'_>,
    context: &MenuContext,
    identity: &str,
    activate: &Rc<dyn Fn()>,
) {
    let InputEvent::Key(key) = cx.input() else {
        return;
    };
    if key.state != KeyState::Pressed || cx.target() != cx.current_target() {
        return;
    }
    match &key.key {
        Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space) => {
            cx.prevent_default();
            if !key.repeat {
                activate();
            }
        }
        Key::Named(NamedKey::ArrowDown) | Key::Named(NamedKey::ArrowUp) => {
            if let Some(next) = context.group.navigate(identity, key) {
                cx.prevent_default();
                context.highlight.set(Some(next));
            }
        }
        Key::Named(NamedKey::Home) | Key::Named(NamedKey::End) => {
            if let Some(next) = context.group.navigate_edge(identity, key) {
                cx.prevent_default();
                context.highlight.set(Some(next));
            }
        }
        Key::Named(NamedKey::ArrowLeft) => {
            if context.is_sub() {
                cx.prevent_default();
                (context.close_self)();
            }
        }
        _ => {
            if let Some(query) = context.typeahead.feed(cx, key) {
                let items = context.group.items();
                if let Some(next) = prefix_enabled(&items, &query, Some(identity)) {
                    cx.prevent_default();
                    context.highlight_value(&next);
                }
            }
        }
    }
}

/// Props for [`Item`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::ItemProps;
///
/// let _props = ItemProps::builder().value("copy").label("Copy").build();
/// ```
pub struct ItemProps {
    pub(crate) value: Option<String>,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) disabled: Prop<bool>,
    pub(crate) close_on_select: bool,
    pub(crate) on_select: Callback<String>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`ItemProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::ItemProps;
///
/// let _builder = ItemProps::builder();
/// ```
#[derive(Default)]
pub struct ItemPropsBuilder {
    value: Option<String>,
    label: Option<Prop<String>>,
    disabled: Option<Prop<bool>>,
    close_on_select: Option<bool>,
    on_select: Option<Callback<String>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl ItemProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::ItemProps;
    ///
    /// let _props = ItemProps::builder().build();
    /// ```
    pub fn builder() -> ItemPropsBuilder {
        ItemPropsBuilder::default()
    }
}

impl ItemPropsBuilder {
    /// Sets the identifying value of the item; it defaults to the label.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::ItemProps;
    ///
    /// let _props = ItemProps::builder().value("copy").build();
    /// ```
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// Sets the accessible name and the type-ahead text of the item.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::ItemProps;
    ///
    /// let _props = ItemProps::builder().label("Copy").build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets whether the item is disabled; disabled items are skipped.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::ItemProps;
    ///
    /// let _props = ItemProps::builder().disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets whether activating the item closes the menu.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::ItemProps;
    ///
    /// let _props = ItemProps::builder().close_on_select(false).build();
    /// ```
    pub fn close_on_select(mut self, close: bool) -> Self {
        self.close_on_select = Some(close);
        self
    }

    /// Sets the callback fired with the item value when it activates.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::ItemProps;
    ///
    /// let _props = ItemProps::builder().on_select(|value: String| {
    ///     assert_eq!(value, "copy");
    /// });
    /// ```
    pub fn on_select<M>(mut self, callback: impl IntoCallback<String, M>) -> Self {
        self.on_select = Some(callback.into_callback());
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::ItemProps;
    /// use rui_style::Class;
    ///
    /// let _props = ItemProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::menu::ItemProps;
    ///
    /// let _props = ItemProps::builder().test_id("copy").build();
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
    /// use rui_primitives::menu::ItemProps;
    ///
    /// let _props = ItemProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children of the item.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::menu::ItemProps;
    ///
    /// let _props = ItemProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the item.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::menu::ItemProps;
    ///
    /// let _props = ItemProps::builder().child(div()).build();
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
    /// use rui_primitives::menu::ItemProps;
    ///
    /// let _props = ItemProps::builder().build();
    /// ```
    pub fn build(self) -> ItemProps {
        ItemProps {
            value: self.value,
            label: self.label,
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            close_on_select: self.close_on_select.unwrap_or(true),
            on_select: self.on_select.unwrap_or_else(|| Callback::new(|_| {})),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders a menu item with role `menuitem`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::menu::{Content, ContentProps, Item, ItemProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Content(
///             ContentProps::builder()
///                 .child(Item(ItemProps::builder().value("copy").label("Copy").build()))
///                 .build(),
///         ))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Item(props: ItemProps) -> impl View {
    component(
        "Menu.Item",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let ItemProps {
                value,
                label,
                disabled,
                close_on_select,
                on_select,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context =
                use_context::<MenuContext>().expect("Menu.Item must be placed inside Menu.Root");
            // The value the public callbacks receive: the given value or the
            // label text.
            let value = value.unwrap_or_else(|| label_text(&label));
            // Items without value and label would all share the empty identity
            // and collapse into one registration; they get a unique internal
            // identity that never reaches the public callbacks.
            let identity = if value.is_empty() {
                next_id_prefix("menu-item")
            } else {
                value.clone()
            };
            let activate: Rc<dyn Fn()> = {
                let on_select = on_select.clone();
                let context = context.clone();
                let value = value.clone();
                Rc::new(move || {
                    on_select.call(value.clone());
                    if close_on_select {
                        context.close_all();
                    }
                })
            };
            render_item(ItemSpec {
                identity,
                label,
                disabled,
                role: AccessRole::MenuItem,
                checked: None,
                state: None,
                on_activate: activate,
                class,
                test_id,
                as_child,
                children,
            })
        },
    )
}

/// Returns the current text of a label binding, or an empty string.
fn label_text(label: &Option<Prop<String>>) -> String {
    label.as_ref().map(|label| label.get()).unwrap_or_default()
}

/// Props for [`CheckboxItem`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::CheckboxItemProps;
///
/// let _props = CheckboxItemProps::builder()
///     .value("wrap")
///     .label("Word wrap")
///     .default_checked(true)
///     .build();
/// ```
pub struct CheckboxItemProps {
    pub(crate) value: Option<String>,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) disabled: Prop<bool>,
    pub(crate) checked: Option<Prop<bool>>,
    pub(crate) default_checked: bool,
    pub(crate) on_checked_change: Callback<bool>,
    pub(crate) close_on_select: bool,
    pub(crate) on_select: Callback<String>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`CheckboxItemProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::CheckboxItemProps;
///
/// let _builder = CheckboxItemProps::builder();
/// ```
#[derive(Default)]
pub struct CheckboxItemPropsBuilder {
    value: Option<String>,
    label: Option<Prop<String>>,
    disabled: Option<Prop<bool>>,
    checked: Option<Prop<bool>>,
    default_checked: bool,
    on_checked_change: Option<Callback<bool>>,
    close_on_select: Option<bool>,
    on_select: Option<Callback<String>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl CheckboxItemProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::CheckboxItemProps;
    ///
    /// let _props = CheckboxItemProps::builder().build();
    /// ```
    pub fn builder() -> CheckboxItemPropsBuilder {
        CheckboxItemPropsBuilder::default()
    }
}

impl CheckboxItemPropsBuilder {
    /// Sets the identifying value of the item; it defaults to the label.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::CheckboxItemProps;
    ///
    /// let _props = CheckboxItemProps::builder().value("wrap").build();
    /// ```
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// Sets the accessible name and the type-ahead text of the item.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::CheckboxItemProps;
    ///
    /// let _props = CheckboxItemProps::builder().label("Word wrap").build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets whether the item is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::CheckboxItemProps;
    ///
    /// let _props = CheckboxItemProps::builder().disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets the controlled checked state.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::menu::CheckboxItemProps;
    ///
    /// let checked = signal(false);
    /// let _props = CheckboxItemProps::builder().checked(checked).build();
    /// ```
    pub fn checked<M>(mut self, checked: impl IntoProp<bool, M>) -> Self {
        self.checked = Some(checked.into_prop());
        self
    }

    /// Sets the initial checked state of an uncontrolled item.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::CheckboxItemProps;
    ///
    /// let _props = CheckboxItemProps::builder().default_checked(true).build();
    /// ```
    pub fn default_checked(mut self, checked: bool) -> Self {
        self.default_checked = checked;
        self
    }

    /// Sets the callback fired with the next checked state.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::CheckboxItemProps;
    ///
    /// let _props = CheckboxItemProps::builder().on_checked_change(|_checked| {}).build();
    /// ```
    pub fn on_checked_change<M>(mut self, callback: impl IntoCallback<bool, M>) -> Self {
        self.on_checked_change = Some(callback.into_callback());
        self
    }

    /// Sets whether activating the item closes the menu.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::CheckboxItemProps;
    ///
    /// let _props = CheckboxItemProps::builder().close_on_select(false).build();
    /// ```
    pub fn close_on_select(mut self, close: bool) -> Self {
        self.close_on_select = Some(close);
        self
    }

    /// Sets the callback fired with the item value when it activates.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::CheckboxItemProps;
    ///
    /// let _props = CheckboxItemProps::builder().on_select(|value: String| {
    ///     assert_eq!(value, "wrap");
    /// });
    /// ```
    pub fn on_select<M>(mut self, callback: impl IntoCallback<String, M>) -> Self {
        self.on_select = Some(callback.into_callback());
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::CheckboxItemProps;
    /// use rui_style::Class;
    ///
    /// let _props = CheckboxItemProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::menu::CheckboxItemProps;
    ///
    /// let _props = CheckboxItemProps::builder().test_id("wrap").build();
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
    /// use rui_primitives::menu::CheckboxItemProps;
    ///
    /// let _props = CheckboxItemProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children of the item.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::menu::CheckboxItemProps;
    ///
    /// let _props = CheckboxItemProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the item.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::menu::CheckboxItemProps;
    ///
    /// let _props = CheckboxItemProps::builder().child(div()).build();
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
    /// use rui_primitives::menu::CheckboxItemProps;
    ///
    /// let _props = CheckboxItemProps::builder().build();
    /// ```
    pub fn build(self) -> CheckboxItemProps {
        CheckboxItemProps {
            value: self.value,
            label: self.label,
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            checked: self.checked,
            default_checked: self.default_checked,
            on_checked_change: self
                .on_checked_change
                .unwrap_or_else(|| Callback::new(|_| {})),
            close_on_select: self.close_on_select.unwrap_or(true),
            on_select: self.on_select.unwrap_or_else(|| Callback::new(|_| {})),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders a menu item with role `menuitemcheckbox`.
///
/// The item reports `aria-checked` and `data-state` `checked`/`unchecked` and
/// toggles its checked state when it activates.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::menu::{
///     CheckboxItem, CheckboxItemProps, Content, ContentProps, Root, RootProps,
/// };
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Content(
///             ContentProps::builder()
///                 .child(CheckboxItem(
///                     CheckboxItemProps::builder().label("Word wrap").build(),
///                 ))
///                 .build(),
///         ))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn CheckboxItem(props: CheckboxItemProps) -> impl View {
    component(
        "Menu.CheckboxItem",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let CheckboxItemProps {
                value,
                label,
                disabled,
                checked,
                default_checked,
                on_checked_change,
                close_on_select,
                on_select,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context = use_context::<MenuContext>()
                .expect("Menu.CheckboxItem must be placed inside Menu.Root");
            // The value the public callbacks receive: the given value or the
            // label text.
            let value = value.unwrap_or_else(|| label_text(&label));
            // Items without value and label would all share the empty identity
            // and collapse into one registration; they get a unique internal
            // identity that never reaches the public callbacks.
            let identity = if value.is_empty() {
                next_id_prefix("menu-item")
            } else {
                value.clone()
            };
            let control = controllable(checked, default_checked, on_checked_change);
            let state = control.read.clone();
            let activate: Rc<dyn Fn()> = {
                let control = control.clone();
                let on_select = on_select.clone();
                let value = value.clone();
                let context = context.clone();
                Rc::new(move || {
                    let next = !control.read.get();
                    (control.write)(next);
                    on_select.call(value.clone());
                    if close_on_select {
                        context.close_all();
                    }
                })
            };
            render_item(ItemSpec {
                identity,
                label,
                disabled,
                role: AccessRole::MenuItemCheckbox,
                checked: Some(state.clone()),
                state: Some(Prop::closure(move || {
                    String::from(if state.get() { "checked" } else { "unchecked" })
                })),
                on_activate: activate,
                class,
                test_id,
                as_child,
                children,
            })
        },
    )
}

/// Context that [`RadioGroup`](crate::menu::RadioGroup) provides to its items.
#[derive(Clone)]
pub(crate) struct RadioContext {
    value: Prop<String>,
    set_value: Rc<dyn Fn(String)>,
}

/// Props for [`RadioGroup`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::RadioGroupProps;
///
/// let _props = RadioGroupProps::builder().default_value("small").build();
/// ```
pub struct RadioGroupProps {
    pub(crate) value: Option<Prop<String>>,
    pub(crate) default_value: String,
    pub(crate) on_value_change: Callback<String>,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`RadioGroupProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::RadioGroupProps;
///
/// let _builder = RadioGroupProps::builder();
/// ```
#[derive(Default)]
pub struct RadioGroupPropsBuilder {
    value: Option<Prop<String>>,
    default_value: Option<String>,
    on_value_change: Option<Callback<String>>,
    label: Option<Prop<String>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl RadioGroupProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::RadioGroupProps;
    ///
    /// let _props = RadioGroupProps::builder().build();
    /// ```
    pub fn builder() -> RadioGroupPropsBuilder {
        RadioGroupPropsBuilder::default()
    }
}

impl RadioGroupPropsBuilder {
    /// Sets the controlled selected value.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::menu::RadioGroupProps;
    ///
    /// let value = signal(String::from("small"));
    /// let _props = RadioGroupProps::builder().value(value).build();
    /// ```
    pub fn value<M>(mut self, value: impl IntoProp<String, M>) -> Self {
        self.value = Some(value.into_prop());
        self
    }

    /// Sets the initial selected value of an uncontrolled group.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::RadioGroupProps;
    ///
    /// let _props = RadioGroupProps::builder().default_value("large").build();
    /// ```
    pub fn default_value(mut self, value: impl Into<String>) -> Self {
        self.default_value = Some(value.into());
        self
    }

    /// Sets the callback fired with the newly selected value.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::RadioGroupProps;
    ///
    /// let _props = RadioGroupProps::builder().on_value_change(|value: String| {
    ///     assert_eq!(value, "small");
    /// });
    /// ```
    pub fn on_value_change<M>(mut self, callback: impl IntoCallback<String, M>) -> Self {
        self.on_value_change = Some(callback.into_callback());
        self
    }

    /// Sets the accessible name of the group.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::RadioGroupProps;
    ///
    /// let _props = RadioGroupProps::builder().label("Text size").build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::RadioGroupProps;
    /// use rui_style::Class;
    ///
    /// let _props = RadioGroupProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::menu::RadioGroupProps;
    ///
    /// let _props = RadioGroupProps::builder().test_id("sizes").build();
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
    /// use rui_primitives::menu::RadioGroupProps;
    ///
    /// let _props = RadioGroupProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children of the group.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::menu::RadioGroupProps;
    ///
    /// let _props = RadioGroupProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the group.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::menu::RadioGroupProps;
    ///
    /// let _props = RadioGroupProps::builder().child(div()).build();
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
    /// use rui_primitives::menu::RadioGroupProps;
    ///
    /// let _props = RadioGroupProps::builder().build();
    /// ```
    pub fn build(self) -> RadioGroupProps {
        RadioGroupProps {
            value: self.value,
            default_value: self.default_value.unwrap_or_default(),
            on_value_change: self
                .on_value_change
                .unwrap_or_else(|| Callback::new(|_| {})),
            label: self.label,
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders a group of radio menu items with role `group`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::menu::{RadioGroup, RadioGroupProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(RadioGroup(
///     RadioGroupProps::builder().label("Text size").build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn RadioGroup(props: RadioGroupProps) -> impl View {
    component(
        "Menu.RadioGroup",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let RadioGroupProps {
                value,
                default_value,
                on_value_change,
                label,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let control = controllable(value, default_value, on_value_change);
            provide_context(RadioContext {
                value: control.read.clone(),
                set_value: Rc::clone(&control.write),
            });
            PartRoot::new(as_child)
                .class(class)
                .role(Some(AccessRole::Group))
                .label(label)
                .test_id(test_id)
                .finish(children)
        },
    )
}

/// Props for [`RadioItem`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::RadioItemProps;
///
/// let _props = RadioItemProps::builder().value("small").label("Small").build();
/// ```
pub struct RadioItemProps {
    pub(crate) value: String,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) disabled: Prop<bool>,
    pub(crate) close_on_select: bool,
    pub(crate) on_select: Callback<String>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`RadioItemProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::RadioItemProps;
///
/// let _builder = RadioItemProps::builder().value("small");
/// ```
#[derive(Default)]
pub struct RadioItemPropsBuilder {
    value: Option<String>,
    label: Option<Prop<String>>,
    disabled: Option<Prop<bool>>,
    close_on_select: Option<bool>,
    on_select: Option<Callback<String>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl RadioItemProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::RadioItemProps;
    ///
    /// let _props = RadioItemProps::builder().value("small").build();
    /// ```
    pub fn builder() -> RadioItemPropsBuilder {
        RadioItemPropsBuilder::default()
    }
}

impl RadioItemPropsBuilder {
    /// Sets the value this item selects in its group (required).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::RadioItemProps;
    ///
    /// let _props = RadioItemProps::builder().value("large").build();
    /// ```
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// Sets the accessible name and the type-ahead text of the item.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::RadioItemProps;
    ///
    /// let _props = RadioItemProps::builder().value("large").label("Large").build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets whether the item is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::RadioItemProps;
    ///
    /// let _props = RadioItemProps::builder().value("small").disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets whether activating the item closes the menu.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::RadioItemProps;
    ///
    /// let _props = RadioItemProps::builder()
    ///     .value("small")
    ///     .close_on_select(false)
    ///     .build();
    /// ```
    pub fn close_on_select(mut self, close: bool) -> Self {
        self.close_on_select = Some(close);
        self
    }

    /// Sets the callback fired with the item value when it activates.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::RadioItemProps;
    ///
    /// let _props = RadioItemProps::builder().value("small").on_select(|value: String| {
    ///     assert_eq!(value, "small");
    /// });
    /// ```
    pub fn on_select<M>(mut self, callback: impl IntoCallback<String, M>) -> Self {
        self.on_select = Some(callback.into_callback());
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::RadioItemProps;
    /// use rui_style::Class;
    ///
    /// let _props = RadioItemProps::builder().value("small").class(Class::EMPTY).build();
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
    /// use rui_primitives::menu::RadioItemProps;
    ///
    /// let _props = RadioItemProps::builder().value("small").test_id("size-small").build();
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
    /// use rui_primitives::menu::RadioItemProps;
    ///
    /// let _props = RadioItemProps::builder().value("small").as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children of the item.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::menu::RadioItemProps;
    ///
    /// let _props = RadioItemProps::builder().value("small").children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the item.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::menu::RadioItemProps;
    ///
    /// let _props = RadioItemProps::builder().value("small").child(div()).build();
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
    /// use rui_primitives::menu::RadioItemProps;
    ///
    /// let _props = RadioItemProps::builder().value("small").build();
    /// ```
    pub fn build(self) -> RadioItemProps {
        RadioItemProps {
            value: self.value.unwrap_or_default(),
            label: self.label,
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            close_on_select: self.close_on_select.unwrap_or(true),
            on_select: self.on_select.unwrap_or_else(|| Callback::new(|_| {})),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders a menu item with role `menuitemradio`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::menu::{
///     Content, ContentProps, RadioGroup, RadioGroupProps, RadioItem, RadioItemProps, Root,
///     RootProps,
/// };
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Content(
///             ContentProps::builder()
///                 .child(RadioGroup(
///                     RadioGroupProps::builder()
///                         .label("Text size")
///                         .child(RadioItem(
///                             RadioItemProps::builder().value("small").label("Small").build(),
///                         ))
///                         .build(),
///                 ))
///                 .build(),
///         ))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn RadioItem(props: RadioItemProps) -> impl View {
    component(
        "Menu.RadioItem",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let RadioItemProps {
                value,
                label,
                disabled,
                close_on_select,
                on_select,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context = use_context::<MenuContext>()
                .expect("Menu.RadioItem must be placed inside Menu.Root");
            let radio = use_context::<RadioContext>()
                .expect("Menu.RadioItem must be placed inside Menu.RadioGroup");
            let identity = value;
            let selected = {
                let radio = radio.clone();
                let identity = identity.clone();
                Prop::closure(move || radio.value.get() == identity)
            };
            let activate: Rc<dyn Fn()> = {
                let radio = radio.clone();
                let on_select = on_select.clone();
                let identity = identity.clone();
                let context = context.clone();
                Rc::new(move || {
                    (radio.set_value)(identity.clone());
                    on_select.call(identity.clone());
                    if close_on_select {
                        context.close_all();
                    }
                })
            };
            render_item(ItemSpec {
                identity,
                label,
                disabled,
                role: AccessRole::MenuItemRadio,
                checked: Some(selected.clone()),
                state: Some(Prop::closure(move || {
                    String::from(if selected.get() { "on" } else { "off" })
                })),
                on_activate: activate,
                class,
                test_id,
                as_child,
                children,
            })
        },
    )
}

/// Props for [`Group`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::GroupProps;
///
/// let _props = GroupProps::builder().label("Clipboard").build();
/// ```
pub struct GroupProps {
    pub(crate) label: Option<Prop<String>>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`GroupProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::GroupProps;
///
/// let _builder = GroupProps::builder();
/// ```
#[derive(Default)]
pub struct GroupPropsBuilder {
    label: Option<Prop<String>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl GroupProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::GroupProps;
    ///
    /// let _props = GroupProps::builder().build();
    /// ```
    pub fn builder() -> GroupPropsBuilder {
        GroupPropsBuilder::default()
    }
}

impl GroupPropsBuilder {
    /// Sets the accessible name of the group.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::GroupProps;
    ///
    /// let _props = GroupProps::builder().label("Clipboard").build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::GroupProps;
    /// use rui_style::Class;
    ///
    /// let _props = GroupProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::menu::GroupProps;
    ///
    /// let _props = GroupProps::builder().test_id("clipboard").build();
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
    /// use rui_primitives::menu::GroupProps;
    ///
    /// let _props = GroupProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children of the group.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::menu::GroupProps;
    ///
    /// let _props = GroupProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the group.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::menu::GroupProps;
    ///
    /// let _props = GroupProps::builder().child(div()).build();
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
    /// use rui_primitives::menu::GroupProps;
    ///
    /// let _props = GroupProps::builder().build();
    /// ```
    pub fn build(self) -> GroupProps {
        GroupProps {
            label: self.label,
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders a group of related menu items with role `group`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::menu::{Group, GroupProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Group(GroupProps::builder().label("Clipboard").build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Group(props: GroupProps) -> impl View {
    component(
        "Menu.Group",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let GroupProps {
                label,
                class,
                test_id,
                as_child,
                children,
            } = props;
            PartRoot::new(as_child)
                .class(class)
                .role(Some(AccessRole::Group))
                .label(label)
                .test_id(test_id)
                .finish(children)
        },
    )
}

/// Props for [`Label`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::LabelProps;
///
/// let _props = LabelProps::builder().build();
/// ```
pub struct LabelProps {
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`LabelProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::LabelProps;
///
/// let _builder = LabelProps::builder();
/// ```
#[derive(Default)]
pub struct LabelPropsBuilder {
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl LabelProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::LabelProps;
    ///
    /// let _props = LabelProps::builder().build();
    /// ```
    pub fn builder() -> LabelPropsBuilder {
        LabelPropsBuilder::default()
    }
}

impl LabelPropsBuilder {
    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::LabelProps;
    /// use rui_style::Class;
    ///
    /// let _props = LabelProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::menu::LabelProps;
    ///
    /// let _props = LabelProps::builder().test_id("caption").build();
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
    /// use rui_primitives::menu::LabelProps;
    ///
    /// let _props = LabelProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children of the label.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::menu::LabelProps;
    ///
    /// let _props = LabelProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the label.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::menu::LabelProps;
    ///
    /// let _props = LabelProps::builder().child(div()).build();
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
    /// use rui_primitives::menu::LabelProps;
    ///
    /// let _props = LabelProps::builder().build();
    /// ```
    pub fn build(self) -> LabelProps {
        LabelProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders a visual caption inside the menu.
///
/// The caption is hidden from assistive technology (`aria-hidden`): name the
/// surrounding [`Group`] through its `label` instead, so the
/// text is not announced twice.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::menu::{Label, LabelProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Label(LabelProps::builder().build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Label(props: LabelProps) -> impl View {
    component(
        "Menu.Label",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let LabelProps {
                class,
                test_id,
                as_child,
                children,
            } = props;
            PartRoot::new(as_child)
                .class(class)
                .test_id(test_id)
                .attr("aria-hidden", "true")
                .finish(children)
        },
    )
}

/// Props for [`Separator`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::SeparatorProps;
///
/// let _props = SeparatorProps::builder().build();
/// ```
pub struct SeparatorProps {
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
}

/// Builder for [`SeparatorProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::SeparatorProps;
///
/// let _builder = SeparatorProps::builder();
/// ```
#[derive(Default)]
pub struct SeparatorPropsBuilder {
    class: Option<Prop<Class>>,
    test_id: Option<String>,
}

impl SeparatorProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::SeparatorProps;
    ///
    /// let _props = SeparatorProps::builder().build();
    /// ```
    pub fn builder() -> SeparatorPropsBuilder {
        SeparatorPropsBuilder::default()
    }
}

impl SeparatorPropsBuilder {
    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::SeparatorProps;
    /// use rui_style::Class;
    ///
    /// let _props = SeparatorProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::menu::SeparatorProps;
    ///
    /// let _props = SeparatorProps::builder().test_id("divider").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::SeparatorProps;
    ///
    /// let _props = SeparatorProps::builder().build();
    /// ```
    pub fn build(self) -> SeparatorProps {
        SeparatorProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
        }
    }
}

/// Renders a separator with role `separator`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::menu::{Separator, SeparatorProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Separator(SeparatorProps::builder().build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Separator(props: SeparatorProps) -> impl View {
    component(
        "Menu.Separator",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let SeparatorProps { class, test_id } = props;
            PartRoot::own()
                .class(class)
                .role(Some(AccessRole::Separator))
                .test_id(test_id)
                .attr("aria-orientation", "horizontal")
                .attr("data-orientation", "horizontal")
                .finish(Children::new())
        },
    )
}

/// Props for [`Sub`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::SubProps;
///
/// let _props = SubProps::builder().build();
/// ```
pub struct SubProps {
    pub(crate) open: Option<Prop<bool>>,
    pub(crate) default_open: bool,
    pub(crate) on_open_change: Callback<bool>,
    pub(crate) disabled: Prop<bool>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`SubProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::SubProps;
///
/// let _builder = SubProps::builder();
/// ```
#[derive(Default)]
pub struct SubPropsBuilder {
    open: Option<Prop<bool>>,
    default_open: bool,
    on_open_change: Option<Callback<bool>>,
    disabled: Option<Prop<bool>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl SubProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::SubProps;
    ///
    /// let _props = SubProps::builder().build();
    /// ```
    pub fn builder() -> SubPropsBuilder {
        SubPropsBuilder::default()
    }
}

impl SubPropsBuilder {
    /// Sets the controlled open state of the submenu.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::menu::SubProps;
    ///
    /// let open = signal(false);
    /// let _props = SubProps::builder().open(open).build();
    /// ```
    pub fn open<M>(mut self, open: impl IntoProp<bool, M>) -> Self {
        self.open = Some(open.into_prop());
        self
    }

    /// Sets the initial open state of an uncontrolled submenu.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::SubProps;
    ///
    /// let _props = SubProps::builder().default_open(true).build();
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
    /// use rui_primitives::menu::SubProps;
    ///
    /// let _props = SubProps::builder().on_open_change(|_open| {}).build();
    /// ```
    pub fn on_open_change<M>(mut self, callback: impl IntoCallback<bool, M>) -> Self {
        self.on_open_change = Some(callback.into_callback());
        self
    }

    /// Sets whether the submenu trigger is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::SubProps;
    ///
    /// let _props = SubProps::builder().disabled(true).build();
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
    /// use rui_primitives::menu::SubProps;
    /// use rui_style::Class;
    ///
    /// let _props = SubProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::menu::SubProps;
    ///
    /// let _props = SubProps::builder().test_id("share").build();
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
    /// use rui_primitives::menu::SubProps;
    ///
    /// let _props = SubProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children of the submenu.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::menu::SubProps;
    ///
    /// let _props = SubProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the submenu.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::menu::SubProps;
    ///
    /// let _props = SubProps::builder().child(div()).build();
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
    /// use rui_primitives::menu::SubProps;
    ///
    /// let _props = SubProps::builder().build();
    /// ```
    pub fn build(self) -> SubProps {
        SubProps {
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

/// Renders a submenu level and provides its own context to its parts.
///
/// Closing the parent level also closes the submenu.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::menu::{Root, RootProps, Sub, SubProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Sub(SubProps::builder().build()))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Sub(props: SubProps) -> impl View {
    component(
        "Menu.Sub",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let SubProps {
                open,
                default_open,
                on_open_change,
                disabled,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let parent =
                use_context::<MenuContext>().expect("Menu.Sub must be placed inside Menu.Root");
            let control = controllable(open, default_open, on_open_change);
            let context = level_context(
                control.read.clone(),
                Rc::clone(&control.write),
                NodeRef::new(),
                disabled.clone(),
                Some(Rc::new(parent.clone())),
            );
            {
                let parent_open = parent.open.clone();
                let set_open = Rc::clone(&control.write);
                effect(move || {
                    if !parent_open.get() {
                        set_open(false);
                    }
                });
            }
            provide_context(context.clone());
            on_cleanup({
                let context = context.clone();
                move || cancel_hover_timers(&context)
            });
            CaptureHandle {
                child: PartRoot::new(as_child)
                    .class(class)
                    .test_id(test_id)
                    .attr("data-state", {
                        let open = control.read.clone();
                        move || if open.get() { "open" } else { "closed" }
                    })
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

/// Props for [`SubTrigger`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::SubTriggerProps;
///
/// let _props = SubTriggerProps::builder().label("Share").build();
/// ```
pub struct SubTriggerProps {
    pub(crate) label: Option<Prop<String>>,
    pub(crate) disabled: Prop<bool>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`SubTriggerProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::SubTriggerProps;
///
/// let _builder = SubTriggerProps::builder();
/// ```
#[derive(Default)]
pub struct SubTriggerPropsBuilder {
    label: Option<Prop<String>>,
    disabled: Option<Prop<bool>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl SubTriggerProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::SubTriggerProps;
    ///
    /// let _props = SubTriggerProps::builder().build();
    /// ```
    pub fn builder() -> SubTriggerPropsBuilder {
        SubTriggerPropsBuilder::default()
    }
}

impl SubTriggerPropsBuilder {
    /// Sets the accessible name and the type-ahead text of the trigger.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::SubTriggerProps;
    ///
    /// let _props = SubTriggerProps::builder().label("Share").build();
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
    /// use rui_primitives::menu::SubTriggerProps;
    ///
    /// let _props = SubTriggerProps::builder().disabled(true).build();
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
    /// use rui_primitives::menu::SubTriggerProps;
    /// use rui_style::Class;
    ///
    /// let _props = SubTriggerProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::menu::SubTriggerProps;
    ///
    /// let _props = SubTriggerProps::builder().test_id("share").build();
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
    /// use rui_primitives::menu::SubTriggerProps;
    ///
    /// let _props = SubTriggerProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children of the trigger.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::menu::SubTriggerProps;
    ///
    /// let _props = SubTriggerProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the trigger.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::menu::SubTriggerProps;
    ///
    /// let _props = SubTriggerProps::builder().child(div()).build();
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
    /// use rui_primitives::menu::SubTriggerProps;
    ///
    /// let _props = SubTriggerProps::builder().build();
    /// ```
    pub fn build(self) -> SubTriggerProps {
        SubTriggerProps {
            label: self.label,
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the submenu trigger with role `menuitem`.
///
/// The trigger opens the submenu on ArrowRight, Down, Enter, Space, a press, or
/// a short hover delay, and closes it on ArrowLeft.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::menu::{Root, RootProps, Sub, SubProps, SubTrigger, SubTriggerProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Sub(
///             SubProps::builder()
///                 .child(SubTrigger(SubTriggerProps::builder().label("Share").build()))
///                 .build(),
///         ))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn SubTrigger(props: SubTriggerProps) -> impl View {
    component(
        "Menu.SubTrigger",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let SubTriggerProps {
                label,
                disabled,
                class,
                test_id,
                as_child,
                children,
            } = props;
            let context = use_context::<MenuContext>()
                .expect("Menu.SubTrigger must be placed inside Menu.Sub");
            let parent = context
                .parent
                .clone()
                .expect("Menu.SubTrigger must be placed inside Menu.Sub");
            let identity = context.id_prefix.clone();
            let node_ref = context.trigger.clone();
            let item = RovingItem::new(
                identity.clone(),
                label.clone().unwrap_or(Prop::Value(String::new())),
                node_ref.clone(),
            )
            .disabled(disabled.clone());
            let token = item.token();
            parent.group.register(item);
            on_cleanup({
                let group = parent.group.clone();
                move || group.unregister(token)
            });
            on_cleanup({
                let context = context.clone();
                move || cancel_hover_timers(&context)
            });
            let open = context.open.clone();
            let parent_for_press = parent.clone();
            let context_for_press = context.clone();
            let disabled_for_press = disabled.clone();

            PartRoot::new(as_child)
                .class(class)
                .role(Some(AccessRole::MenuItem))
                .label(label)
                .test_id(test_id)
                .node_ref(node_ref.clone())
                .attr("id", context.item_id(&identity))
                .attr("aria-haspopup", "menu")
                .attr("aria-expanded", {
                    let open = open.clone();
                    move || if open.get() { "true" } else { "false" }
                })
                .attr("aria-controls", context.content_id())
                .attr("data-state", {
                    let open = open.clone();
                    move || if open.get() { "open" } else { "closed" }
                })
                .attr("data-highlighted", {
                    let context = parent.clone();
                    let identity = identity.clone();
                    move || context.highlight.get().as_deref() == Some(identity.as_str())
                })
                .attr("tabindex", {
                    let context = parent.clone();
                    let identity = identity.clone();
                    move || item_tabindex(&context, &identity)
                })
                .attr("disabled", {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    move || disabled.get() || context.disabled.get()
                })
                .attr("data-disabled", {
                    let context = context.clone();
                    let disabled = disabled.clone();
                    move || disabled.get() || context.disabled.get()
                })
                .on(Event::Focus, {
                    let context = parent.clone();
                    let identity = identity.clone();
                    move |_cx| context.highlight.set(Some(identity.clone()))
                })
                .on(Event::Press, move |cx| {
                    if !is_primary_pointer(cx)
                        || disabled_for_press.get()
                        || context_for_press.disabled.get()
                    {
                        return;
                    }
                    // Hovering has usually opened the submenu before the press
                    // arrives; the press must not close it again. The focus
                    // stays on the trigger, where the pointer is.
                    if !context_for_press.open.get() {
                        (context_for_press.set_open)(true);
                    }
                })
                .on(Event::PointerEnter, {
                    let context = context.clone();
                    move |cx| cancel_hover_close(cx, &context)
                })
                .on(Event::Move, {
                    let context = context.clone();
                    let parent = parent.clone();
                    let identity = identity.clone();
                    let disabled = disabled.clone();
                    move |cx| {
                        let disabled = disabled.get() || context.disabled.get();
                        if parent.hover_item(cx, &identity, &node_ref, disabled) {
                            schedule_hover_open(cx, &context);
                        }
                    }
                })
                .on(Event::PointerLeave, {
                    let context = context.clone();
                    let parent = parent.clone();
                    let identity = identity.clone();
                    move |cx| {
                        cancel_hover_open(cx, &context);
                        if !context.open.get() {
                            parent.leave_item(cx, &identity);
                            return;
                        }
                        let path = cx.pointer_position().zip(context.content.bounds());
                        *parent.grace.borrow_mut() = path.and_then(|(pointer, submenu)| {
                            SubmenuGrace::new(pointer, submenu, cx.now())
                        });
                        schedule_hover_close(cx, &context);
                    }
                })
                .on(Event::KeyDown, {
                    let parent = Rc::clone(&parent_for_press);
                    let context = context.clone();
                    let disabled = disabled.clone();
                    let identity = identity.clone();
                    move |cx| sub_trigger_key_down(cx, &context, &parent, &identity, &disabled)
                })
                .finish(children)
        },
    )
}

/// Handles a key press on the focused submenu trigger.
fn sub_trigger_key_down(
    cx: &mut EventCtx<'_>,
    context: &MenuContext,
    parent: &MenuContext,
    identity: &str,
    disabled: &Prop<bool>,
) {
    let InputEvent::Key(key) = cx.input() else {
        return;
    };
    if key.state != KeyState::Pressed || cx.target() != cx.current_target() {
        return;
    }
    if disabled.get() || context.disabled.get() {
        return;
    }
    // The keyboard takes over: a close left pending by the pointer must not
    // shut the submenu it is about to enter.
    cancel_hover_close(cx, context);
    match &key.key {
        Key::Named(NamedKey::ArrowRight)
        | Key::Named(NamedKey::Enter)
        | Key::Named(NamedKey::Space)
        | Key::Named(NamedKey::ArrowDown) => {
            cx.prevent_default();
            if key.repeat {
                return;
            }
            if context.open.get() {
                let items = context.group.items();
                if let Some(value) = edge_enabled(&items, false) {
                    context.highlight_value(&value);
                }
            } else {
                open_level(context, OpenFocus::First);
            }
        }
        Key::Named(NamedKey::ArrowUp) => {
            cx.prevent_default();
            if key.repeat {
                return;
            }
            if context.open.get() {
                let items = context.group.items();
                if let Some(value) = edge_enabled(&items, true) {
                    context.highlight_value(&value);
                }
            } else {
                open_level(context, OpenFocus::Last);
            }
        }
        Key::Named(NamedKey::ArrowLeft) => {
            if context.open.get() {
                cx.prevent_default();
                (context.close_self)();
            }
        }
        Key::Named(NamedKey::Home) | Key::Named(NamedKey::End) => {
            if let Some(next) = parent.group.navigate_edge(identity, key) {
                cx.prevent_default();
                parent.highlight.set(Some(next));
            }
        }
        _ => {
            if let Some(query) = parent.typeahead.feed(cx, key) {
                let items = parent.group.items();
                if let Some(next) = prefix_enabled(&items, &query, Some(identity)) {
                    cx.prevent_default();
                    parent.highlight_value(&next);
                }
            }
        }
    }
}

/// Schedules the delayed hover open of a submenu.
fn schedule_hover_open(cx: &mut EventCtx<'_>, context: &MenuContext) {
    if context.open.get() || context.hover.opening.get().is_some() {
        return;
    }
    let opening = Rc::clone(&context.hover.opening);
    let set_open = Rc::clone(&context.set_open);
    let parent = context.parent.clone();
    let timer = cx.schedule_at(cx.now() + HOVER_OPEN_DELAY, move || {
        opening.set(None);
        if parent.is_none_or(|parent| parent.open.get()) {
            set_open(true);
        }
    });
    context.hover.opening.set(Some(timer));
}

/// Cancels a pending hover open.
fn cancel_hover_open(cx: &mut EventCtx<'_>, context: &MenuContext) {
    if let Some(timer) = context.hover.opening.get() {
        cx.cancel_timer(timer);
        context.hover.opening.set(None);
    }
}

/// Schedules the delayed hover close of a submenu.
fn schedule_hover_close(cx: &mut EventCtx<'_>, context: &MenuContext) {
    if !context.open.get() {
        return;
    }
    let closing = Rc::clone(&context.hover.closing);
    let submenu = context.clone();
    let timer = cx.schedule_at(cx.now() + HOVER_CLOSE_DELAY, move || {
        closing.set(None);
        let Some(parent) = &submenu.parent else {
            return;
        };
        if !submenu.open.get() || !parent.open.get() {
            return;
        }
        (submenu.set_open)(false);
        submenu.highlight.set(None);
        // The focus must not stay inside the hidden submenu: it moves to the
        // item the pointer rests on, or back to the parent content.
        match parent.grace.take().and_then(|path| path.pending) {
            Some(value) => parent.highlight_value(&value),
            None => {
                parent.highlight.set(None);
                parent.content.focus();
            }
        }
    });
    context.hover.closing.set(Some(timer));
}

/// Cancels a pending hover close; entering the submenu content keeps it open.
fn cancel_hover_close(cx: &mut EventCtx<'_>, context: &MenuContext) {
    if let Some(timer) = context.hover.closing.get() {
        cx.cancel_timer(timer);
        context.hover.closing.set(None);
    }
}

/// Cancels the pending hover timers of a level when the level or one of its
/// parts unmounts. A timer callback that ran afterwards would write the
/// disposed signals of the removed submenu and panic.
fn cancel_hover_timers(context: &MenuContext) {
    let Some(handle) = context.tree.borrow().clone() else {
        return;
    };
    if let Some(timer) = context.hover.opening.take() {
        handle.cancel_timer(timer);
    }
    if let Some(timer) = context.hover.closing.take() {
        handle.cancel_timer(timer);
    }
}

/// Captures the tree handle at mount into `tree`, so the cleanup of a part
/// can cancel timers that are still pending when the part unmounts.
pub(crate) struct CaptureHandle<V> {
    pub(crate) child: V,
    pub(crate) tree: Rc<RefCell<Option<TreeHandle>>>,
}

impl<V: View> View for CaptureHandle<V> {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let id = self.child.mount(cx);
        *self.tree.borrow_mut() = Some(cx.handle());
        id
    }
}

/// Props for [`SubContent`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::SubContentProps;
/// use rui_primitives::popper::Side;
///
/// let _props = SubContentProps::builder().side(Side::Right).build();
/// ```
pub struct SubContentProps {
    pub(crate) side: Side,
    pub(crate) align: Align,
    pub(crate) offset: f32,
    pub(crate) padding: f32,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) children: Children,
}

/// Builder for [`SubContentProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::menu::SubContentProps;
///
/// let _builder = SubContentProps::builder();
/// ```
#[derive(Default)]
pub struct SubContentPropsBuilder {
    side: Option<Side>,
    align: Option<Align>,
    offset: Option<f32>,
    padding: Option<f32>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    children: Option<Children>,
}

impl SubContentProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::SubContentProps;
    ///
    /// let _props = SubContentProps::builder().build();
    /// ```
    pub fn builder() -> SubContentPropsBuilder {
        SubContentPropsBuilder::default()
    }
}

impl SubContentPropsBuilder {
    /// Sets the preferred side of the submenu trigger.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::SubContentProps;
    /// use rui_primitives::popper::Side;
    ///
    /// let _props = SubContentProps::builder().side(Side::Left).build();
    /// ```
    pub fn side(mut self, side: Side) -> Self {
        self.side = Some(side);
        self
    }

    /// Sets the alignment along the submenu trigger.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::SubContentProps;
    /// use rui_primitives::popper::Align;
    ///
    /// let _props = SubContentProps::builder().align(Align::Start).build();
    /// ```
    pub fn align(mut self, align: Align) -> Self {
        self.align = Some(align);
        self
    }

    /// Sets the gap between trigger and submenu in logical pixels.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::SubContentProps;
    ///
    /// let _props = SubContentProps::builder().offset(2.0).build();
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
    /// use rui_primitives::menu::SubContentProps;
    ///
    /// let _props = SubContentProps::builder().padding(8.0).build();
    /// ```
    pub fn padding(mut self, padding: f32) -> Self {
        self.padding = Some(padding);
        self
    }

    /// Sets the class binding forwarded to the submenu element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::menu::SubContentProps;
    /// use rui_style::Class;
    ///
    /// let _props = SubContentProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::menu::SubContentProps;
    ///
    /// let _props = SubContentProps::builder().test_id("share-menu").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.test_id = Some(test_id.into());
        self
    }

    /// Sets the items rendered inside the submenu.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::menu::SubContentProps;
    ///
    /// let _props = SubContentProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Appends one child view to the submenu.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_primitives::menu::SubContentProps;
    ///
    /// let _props = SubContentProps::builder().child(div()).build();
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
    /// use rui_primitives::menu::SubContentProps;
    ///
    /// let _props = SubContentProps::builder().build();
    /// ```
    pub fn build(self) -> SubContentProps {
        SubContentProps {
            side: self.side.unwrap_or(Side::Right),
            align: self.align.unwrap_or(Align::Start),
            offset: self.offset.unwrap_or(0.0),
            padding: self.padding.unwrap_or(8.0),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the submenu content on the overlay layer while the submenu is open.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::menu::{Root, RootProps, Sub, SubContent, SubContentProps, SubProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .child(Sub(
///             SubProps::builder()
///                 .child(SubContent(SubContentProps::builder().build()))
///                 .build(),
///         ))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn SubContent(props: SubContentProps) -> impl View {
    component(
        "Menu.SubContent",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let SubContentProps {
                side,
                align,
                offset,
                padding,
                class,
                test_id,
                children,
            } = props;
            let context = use_context::<MenuContext>()
                .expect("Menu.SubContent must be placed inside Menu.Sub");
            let parent = context
                .parent
                .clone()
                .expect("Menu.SubContent must be placed inside Menu.Sub");
            let open = context.open.clone();
            let on_dismiss = {
                let context = context.clone();
                move |reason| dismiss_level(&context, reason)
            };
            let hover = Rc::new(HoverBehavior {
                context: context.clone(),
            });
            let panel = content_panel(
                &context,
                open.clone(),
                side,
                class,
                test_id,
                Some(hover),
                children,
            );
            mounted_list(open, move |hidden| {
                Popper(
                    PopperProps::builder()
                        .anchor_node(context.trigger.clone())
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
                        .outside_ignore(context.trigger.clone())
                        .outside_ignore(parent.trigger.clone())
                        .on_dismiss(on_dismiss)
                        .class(hidden)
                        .child(panel)
                        .build(),
                )
            })
        },
    )
}
