//! Internal helpers shared by the primitive modules.
//!
//! This module is private to the crate. It holds the mechanisms several
//! primitives build on: controllable state (controlled from outside or
//! uncontrolled with a `default_*` prop), the part root that renders either the
//! primitive's own element or adopts a child element (`as_child`), the
//! type-ahead buffer with its timer-driven reset, and the index arithmetic the
//! list-based primitives share with the roving navigation.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rui_core::access::AccessRole;
use rui_core::events::{
    Event, EventCtx, InputEvent, Key, KeyEvent, KeyState, MouseButton, NamedKey, TimerId,
};
use rui_core::geom::Point;
use rui_core::reactive::{Callback, IntoProp, Prop, Signal, on_cleanup, signal};
use rui_core::tree::BuildCx;
use rui_core::view::{
    AnyView, Children, Element, ElementPatch, NodeRef, SourceLocation, View, component,
};
use rui_core::{NodeId, div};
use rui_style::{
    Class, Condition, Display, Length, PointerEvents, Position as CssPosition, Prop as StyleProp,
    StyleDecl,
};

use crate::roving::RovingItem;

/// Returns a unique DOM id prefix for a primitive instance.
pub(crate) fn next_id_prefix(kind: &str) -> String {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    format!("{kind}-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed))
}

/// Encodes a value for use inside a DOM identifier.
///
/// ASCII alphanumerics pass through; every other UTF-8 byte becomes `%XX`. The
/// encoding is injective, so distinct values never produce the same id and
/// `aria-controls`/`aria-activedescendant` linkage cannot collide.
pub(crate) fn id_slice(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// Window after which an unused type-ahead buffer is cleared.
pub(crate) const TYPEAHEAD_TIMEOUT: Duration = Duration::from_millis(500);

/// Accumulated type-ahead input with a timer-driven reset.
///
/// Single character keys extend the buffer and arm a one-shot timer on the tree
/// clock; when the timer fires, the buffer is empty again and the next key
/// starts a new query. Repeating one character cycles through the matches
/// instead of extending the query, matching
/// [`RovingGroup::typeahead`](crate::roving::RovingGroup::typeahead).
#[derive(Clone)]
pub(crate) struct Typeahead {
    inner: Rc<RefCell<TypeaheadState>>,
}

#[derive(Default)]
struct TypeaheadState {
    query: String,
    timer: Option<TimerId>,
}

impl Typeahead {
    /// Creates an empty buffer.
    pub(crate) fn new() -> Self {
        Self {
            inner: Rc::new(RefCell::new(TypeaheadState::default())),
        }
    }

    /// Consumes a key press and returns the accumulated query in lower case.
    ///
    /// Returns `None` when the key is no printable single character, carries a
    /// Control/Alt/Meta modifier, or is not a press. The query is extended and
    /// the reset timer re-armed on every accepted key.
    pub(crate) fn feed(&self, cx: &mut EventCtx<'_>, key: &KeyEvent) -> Option<String> {
        if key.state != KeyState::Pressed
            || key.modifiers.control
            || key.modifiers.alt
            || key.modifiers.meta
        {
            return None;
        }
        let Key::Character(text) = &key.key else {
            return None;
        };
        let mut chars = text.chars();
        let character = chars.next()?;
        if chars.next().is_some() {
            return None;
        }
        let mut state = self.inner.borrow_mut();
        let repeated =
            !state.query.is_empty() && state.query.chars().all(|typed| typed == character);
        if state.query.is_empty() || repeated {
            state.query.clear();
        }
        state.query.push(character);
        if let Some(previous) = state.timer.take() {
            cx.cancel_timer(previous);
        }
        let shared = Rc::clone(&self.inner);
        let timer = cx.schedule_at(cx.now() + TYPEAHEAD_TIMEOUT, move || {
            let mut state = shared.borrow_mut();
            state.query.clear();
            state.timer = None;
        });
        state.timer = Some(timer);
        let query = state.query.to_lowercase();
        drop(state);
        Some(query)
    }
}

/// Returns the value of the enabled item `delta` steps from `current`,
/// wrapping around, or the first/last enabled item when `current` is unknown.
///
/// The navigation only computes the target; unlike
/// [`RovingGroup::navigate`](crate::roving::RovingGroup::navigate) it moves no
/// focus, so list-based primitives can highlight an option while the keyboard
/// focus stays on their trigger.
pub(crate) fn step_enabled(
    items: &[RovingItem],
    current: Option<&str>,
    delta: isize,
) -> Option<String> {
    let enabled: Vec<&RovingItem> = items.iter().filter(|item| !item.disabled.get()).collect();
    if enabled.is_empty() {
        return None;
    }
    let index = match current.and_then(|current| {
        enabled
            .iter()
            .position(|item| item.value.as_str() == current)
    }) {
        Some(index) => (index as isize + delta).rem_euclid(enabled.len() as isize) as usize,
        None if delta >= 0 => 0,
        None => enabled.len() - 1,
    };
    Some(enabled[index].value.clone())
}

/// Returns the first (`end` false) or last enabled item value.
pub(crate) fn edge_enabled(items: &[RovingItem], end: bool) -> Option<String> {
    let mut enabled = items.iter().filter(|item| !item.disabled.get());
    let target = if end {
        enabled.next_back()
    } else {
        enabled.next()
    }?;
    Some(target.value.clone())
}

/// Returns the enabled item whose label starts with `query`.
///
/// A single character (fresh or repeated) cycles to the next match, an
/// accumulated prefix keeps the current item while it still matches and jumps
/// to the first match otherwise. Returns `None` when the highlight stays or
/// nothing matches; the caller decides whether the existing highlight keeps.
pub(crate) fn prefix_enabled(
    items: &[RovingItem],
    query: &str,
    current: Option<&str>,
) -> Option<String> {
    let query = query.to_lowercase();
    if query.is_empty() {
        return None;
    }
    let matches: Vec<&RovingItem> = items
        .iter()
        .filter(|item| {
            !item.disabled.get() && item.label.get().trim().to_lowercase().starts_with(&query)
        })
        .collect();
    if matches.is_empty() {
        return None;
    }
    if query.chars().count() > 1 {
        if matches
            .iter()
            .any(|item| Some(item.value.as_str()) == current)
        {
            return None;
        }
        return Some(matches[0].value.clone());
    }
    let next = match current.and_then(|current| {
        matches
            .iter()
            .position(|item| item.value.as_str() == current)
    }) {
        Some(index) => matches[(index + 1) % matches.len()],
        None => matches[0],
    };
    if Some(next.value.as_str()) == current {
        return None;
    }
    Some(next.value.clone())
}

/// Returns whether a label contains `query`, ignoring case.
pub(crate) fn label_contains(query: &str, label: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty() || label.to_lowercase().contains(&query)
}

/// Class that places a zero-sized, non-interactive fixed anchor at `point`.
///
/// Context menus anchor their content at the pointer position through such an
/// anchor element, so the overlay positioner follows the point like any other
/// anchor.
pub(crate) fn fixed_point_class(point: Point) -> Class {
    let decls = vec![
        StyleDecl::new(Condition::Always, StyleProp::Position(CssPosition::Fixed)),
        StyleDecl::new(Condition::Always, StyleProp::InsetLeft(Length::Px(point.x))),
        StyleDecl::new(Condition::Always, StyleProp::InsetTop(Length::Px(point.y))),
        StyleDecl::new(Condition::Always, StyleProp::Width(Length::Px(0.0))),
        StyleDecl::new(Condition::Always, StyleProp::Height(Length::Px(0.0))),
        StyleDecl::new(
            Condition::Always,
            StyleProp::PointerEvents(PointerEvents::None),
        ),
    ];
    Class {
        decls: std::borrow::Cow::Owned(decls),
        source: std::borrow::Cow::Borrowed("primitive-point-anchor"),
        group: false,
    }
}

/// Class that shifts an element vertically by `offset` logical pixels.
pub(crate) fn translate_y_class(offset: f32) -> Class {
    let decls = vec![StyleDecl::new(
        Condition::Always,
        StyleProp::TranslateY(Length::Px(offset)),
    )];
    Class {
        decls: std::borrow::Cow::Owned(decls),
        source: std::borrow::Cow::Borrowed("primitive-shift"),
        group: false,
    }
}

/// Class that hides a mounted element from layout, painting, hit testing, and
/// the accessibility tree.
///
/// List parts stay mounted while closed so their items keep their registration;
/// this class makes them inert in the meantime, and the overlay layer of a
/// hidden portal no longer takes part in stacking or dismissal.
pub(crate) fn hidden_class() -> Class {
    const HIDDEN: Class = Class::from_static(
        "hidden",
        &[StyleDecl::new(
            Condition::Always,
            StyleProp::Display(Display::None),
        )],
    );
    HIDDEN
}

/// Returns whether the event stems from the primary pointer button or from
/// touch/pen input, mirroring the tree's own primary-button check. Secondary
/// mouse buttons must neither press buttons nor start drags.
pub(crate) fn is_primary_pointer(cx: &EventCtx<'_>) -> bool {
    match cx.input() {
        InputEvent::Pointer(pointer) => {
            pointer.button.is_none() || matches!(pointer.button, Some(MouseButton::Left))
        }
        _ => true,
    }
}

/// Tracks an uninterrupted Space press so activation happens on key up only
/// when the key down reached the same element. A focus change in between, or
/// a key up without a preceding key down on the element, leaves the press
/// disarmed and nothing activates.
#[derive(Clone, Copy)]
pub(crate) struct SpacePress {
    armed: Signal<bool>,
}

impl SpacePress {
    /// Creates a disarmed tracker.
    pub(crate) fn new() -> Self {
        Self {
            armed: signal(false),
        }
    }

    /// Consumes a Space key down and arms the press. Returns true when the
    /// event was a Space key down. Auto-repeat is consumed without re-arming.
    pub(crate) fn key_down(&self, cx: &mut EventCtx<'_>, key: &KeyEvent) -> bool {
        if key.state != KeyState::Pressed || !matches!(&key.key, Key::Named(NamedKey::Space)) {
            return false;
        }
        cx.prevent_default();
        if !key.repeat {
            self.armed.set(true);
        }
        true
    }

    /// Consumes a Space key up and returns true when the press activates.
    pub(crate) fn key_up(&self, cx: &mut EventCtx<'_>, key: &KeyEvent) -> bool {
        if key.state != KeyState::Released || !matches!(&key.key, Key::Named(NamedKey::Space)) {
            return false;
        }
        cx.prevent_default();
        if self.armed.get() {
            self.armed.set(false);
            true
        } else {
            false
        }
    }

    /// Disarms the press; call on blur.
    pub(crate) fn disarm(&self) {
        self.armed.set(false);
    }
}

/// State that is either controlled from outside or held internally.
///
/// `read` evaluates the current value (the external binding when controlled,
/// the internal signal otherwise). `write` is called on user interaction: it
/// notifies `on_change` and, when uncontrolled, updates the internal signal.
/// A write that does not change the value does neither.
pub(crate) struct Control<T: Clone + 'static> {
    pub(crate) read: Prop<T>,
    pub(crate) write: Rc<dyn Fn(T)>,
}

impl<T: Clone + 'static> Clone for Control<T> {
    fn clone(&self) -> Self {
        Self {
            read: self.read.clone(),
            write: Rc::clone(&self.write),
        }
    }
}

/// Resolves a controlled/`default_*` pair into a [`Control`].
///
/// `write` compares the new value with the current one, read untracked, and
/// does nothing when they are equal: an unchanged value triggers no
/// `on_change` notification and no internal write.
pub(crate) fn controllable<T: Clone + PartialEq + 'static>(
    controlled: Option<Prop<T>>,
    default: T,
    on_change: Callback<T>,
) -> Control<T> {
    match controlled {
        Some(read) => {
            let compare = read.clone();
            Control {
                read,
                write: Rc::new(move |value| {
                    if compare.with_untracked(|current| *current == value) {
                        return;
                    }
                    on_change.call(value);
                }),
            }
        }
        None => {
            let internal = signal(default);
            let notify = on_change;
            Control {
                read: Prop::Signal(internal),
                write: Rc::new(move |value| {
                    if internal.with_untracked(|current| *current == value) {
                        return;
                    }
                    notify.call(value.clone());
                    internal.set(value);
                }),
            }
        }
    }
}

/// The element a part renders: its own element or a patch for a child element.
///
/// Both [`Element`] and [`ElementPatch`] expose the same builder methods, so
/// parts build their attributes and handlers once against this enum and decide
/// between own element and `as_child` adoption only when finishing.
pub(crate) enum PartRoot {
    Own(Element),
    Patch(ElementPatch),
}

impl PartRoot {
    /// Starts a part that renders its own `div` element.
    pub(crate) fn own() -> Self {
        Self::Own(div())
    }

    /// Starts a part that adopts its child element (`as_child`).
    pub(crate) fn patch() -> Self {
        Self::Patch(ElementPatch::new())
    }

    /// Selects own element or `as_child` patch from the part's `as_child` prop.
    pub(crate) fn new(as_child: bool) -> Self {
        if as_child { Self::patch() } else { Self::own() }
    }

    /// Appends a class binding.
    pub(crate) fn class<M>(self, class: impl IntoProp<Class, M>) -> Self {
        match self {
            Self::Own(element) => Self::Own(element.class(class)),
            Self::Patch(patch) => Self::Patch(patch.class(class)),
        }
    }

    /// Appends a class binding while the condition evaluates to true.
    pub(crate) fn class_if<CM, KM>(
        self,
        condition: impl IntoProp<bool, CM>,
        class: impl IntoProp<Class, KM>,
    ) -> Self {
        match self {
            Self::Own(element) => Self::Own(element.class_if(condition, class)),
            Self::Patch(patch) => Self::Patch(patch.class_if(condition, class)),
        }
    }

    /// Sets a reactive attribute.
    pub(crate) fn attr<M>(
        self,
        name: &'static str,
        value: impl IntoProp<Option<String>, M>,
    ) -> Self {
        match self {
            Self::Own(element) => Self::Own(element.attr(name, value)),
            Self::Patch(patch) => Self::Patch(patch.attr(name, value)),
        }
    }

    /// Sets every attribute of a list.
    pub(crate) fn attrs(
        self,
        attributes: impl IntoIterator<Item = (&'static str, Prop<Option<String>>)>,
    ) -> Self {
        attributes
            .into_iter()
            .fold(self, |root, (name, value)| root.attr(name, value))
    }

    /// Sets the accessibility role when one is given.
    pub(crate) fn role(self, role: Option<AccessRole>) -> Self {
        match (self, role) {
            (Self::Own(element), Some(role)) => Self::Own(element.role(role)),
            (Self::Patch(patch), Some(role)) => Self::Patch(patch.role(role)),
            (other, None) => other,
        }
    }

    /// Sets the accessible name binding when one is given.
    pub(crate) fn label(self, label: Option<Prop<String>>) -> Self {
        match (self, label) {
            (Self::Own(element), Some(label)) => Self::Own(element.label(label)),
            (Self::Patch(patch), Some(label)) => Self::Patch(patch.label(label)),
            (other, None) => other,
        }
    }

    /// Sets the test identifier when one is given.
    pub(crate) fn test_id(self, test_id: Option<String>) -> Self {
        match (self, test_id) {
            (Self::Own(element), Some(id)) => Self::Own(element.test_id(id)),
            (Self::Patch(patch), Some(id)) => Self::Patch(patch.test_id(id)),
            (other, None) => other,
        }
    }

    /// Registers an event handler.
    pub(crate) fn on<F>(self, event: Event, handler: F) -> Self
    where
        F: for<'a, 'b> FnMut(&'a mut EventCtx<'b>) + 'static,
    {
        match self {
            Self::Own(element) => Self::Own(element.on(event, handler)),
            Self::Patch(patch) => Self::Patch(patch.on(event, handler)),
        }
    }

    /// Binds a node reference.
    pub(crate) fn node_ref(self, node_ref: NodeRef) -> Self {
        match self {
            Self::Own(element) => Self::Own(element.node_ref(node_ref)),
            Self::Patch(patch) => Self::Patch(patch.node_ref(node_ref)),
        }
    }

    /// Finishes the part: own elements mount `children` inside, patches adopt
    /// the first element of `children` (`as_child`).
    pub(crate) fn finish(self, children: Children) -> AnyView {
        match self {
            Self::Own(element) => AnyView::new(element.child(children)),
            Self::Patch(patch) => AnyView::new(AsChild {
                child: AnyView::new(children),
                patch,
            }),
        }
    }
}

/// View that mounts its child and applies the patch to the child's first
/// element, implementing the `as_child` contract.
struct AsChild {
    child: AnyView,
    patch: ElementPatch,
}

impl View for AsChild {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        cx.mount_as_child(self.child, self.patch)
    }
}

/// Finishes a part root with click, Enter, and Space activation.
///
/// Space activates on key up and only when the matching key down reached the
/// same element; the tracker disarms on blur.
pub(crate) fn part_button(root: PartRoot, children: Children, activate: Rc<dyn Fn()>) -> AnyView {
    let space = SpacePress::new();
    AnyView::new(
        root.on(Event::Click, {
            let activate = Rc::clone(&activate);
            move |cx| {
                if cx.is_default_prevented() {
                    return;
                }
                activate();
            }
        })
        .on(Event::KeyDown, {
            let activate = Rc::clone(&activate);
            move |cx| {
                let InputEvent::Key(key) = cx.input() else {
                    return;
                };
                if key.state != KeyState::Pressed || cx.target() != cx.current_target() {
                    return;
                }
                match &key.key {
                    Key::Named(NamedKey::Enter) => {
                        cx.prevent_default();
                        if !key.repeat {
                            activate();
                        }
                    }
                    Key::Named(NamedKey::Space) => {
                        space.key_down(cx, key);
                    }
                    _ => {}
                }
            }
        })
        .on(Event::KeyUp, {
            let activate = Rc::clone(&activate);
            move |cx| {
                let InputEvent::Key(key) = cx.input() else {
                    return;
                };
                if key.state != KeyState::Released || cx.target() != cx.current_target() {
                    return;
                }
                if matches!(&key.key, Key::Named(NamedKey::Space)) && space.key_up(cx, key) {
                    activate();
                }
            }
        })
        .on(Event::Blur, move |_cx| space.disarm())
        .finish(children),
    )
}

/// Mounts a marker that requests focus for `target` when its owner is
/// disposed, unless `skip` flags that the focus already moved on.
///
/// Overlays that dismiss on an outside pointer press or on focus leaving the
/// content set `skip`: the focus then sits on the element the user interacted
/// with, and pulling it back to the trigger would steal it from a clicked
/// text field or a Tab target. Escape, a close button, and a toggle by the
/// trigger leave `skip` clear, so the focus returns to the trigger.
pub(crate) fn focus_on_cleanup(target: NodeRef, skip: Rc<Cell<bool>>) -> impl View {
    component(
        "overlay.FocusOnCleanup",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            on_cleanup(move || {
                if !skip.get() {
                    target.focus();
                }
            });
        },
    )
}
