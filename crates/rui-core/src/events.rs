//! Platform-neutral input events and event dispatch context.

use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::access::AccessAction;
use crate::geom::{Point, Size};
use crate::traits::{
    Clipboard, MemoryClipboard, SystemSettings, UrlError, WindowCommand, validate_open_url,
};
use crate::tree::NodeId;

/// Semantic event kind registered on elements with `Element::on`.
///
/// # Example
///
/// ```rust
/// use rui_core::events::Event;
///
/// let click = Event::Click;
/// assert_ne!(click, Event::Press);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Event {
    /// Pointer button pressed on the element.
    Press,
    /// Pointer button released on the element.
    Release,
    /// Completed click (press and release).
    Click,
    /// Double click.
    DoubleClick,
    /// Triple click.
    TripleClick,
    /// Pointer entered the element bounds.
    PointerEnter,
    /// Pointer left the element bounds.
    PointerLeave,
    /// Pointer moved while over the element.
    Move,
    /// Key pressed while the element has focus.
    KeyDown,
    /// Key released while the element has focus.
    KeyUp,
    /// Text input or IME message targeted at the element.
    ///
    /// Fired for key text, IME commits, IME preedit updates, IME enable/disable,
    /// and IME delete-surrounding requests; handlers distinguish the cases
    /// through [`EventCtx::input`].
    TextInput,
    /// Editable value changed while typing.
    Input,
    /// Committed value change.
    Change,
    /// Form or input submission.
    Submit,
    /// Element received focus.
    Focus,
    /// Element lost focus.
    Blur,
    /// Scroll wheel or touchpad scroll over the element.
    Scroll,
    /// Pointer drag started.
    DragStart,
    /// Pointer moved during a drag.
    Drag,
    /// Pointer drag ended.
    DragEnd,
    /// Dropped data or files.
    Drop,
    /// The element's content-box size, border-box size, or scale factor changed.
    ///
    /// Dispatched by the frame pipeline after layout, on the first layout and
    /// whenever the content size, the border-box size, or the scale changes.
    /// The event carries the content size and scale; handlers read the border
    /// box from the node's published bounds
    /// ([`NodeRef::bounds`](crate::view::NodeRef::bounds)). Resize events do
    /// not bubble.
    Resize,
}

/// Phase of event propagation through the tree.
///
/// ```rust
/// use rui_core::events::EventPhase;
///
/// assert_ne!(EventPhase::Capture, EventPhase::Bubble);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventPhase {
    /// Top-down phase from the root towards the target.
    Capture,
    /// Bottom-up phase from the target back to the root.
    Bubble,
}

/// Modifier key state at the time of an event.
///
/// # Example
///
/// ```rust
/// use rui_core::events::Modifiers;
///
/// let mods = Modifiers::new(true, false, false, false);
/// assert!(mods.shift);
/// assert!(!mods.is_empty());
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    /// Shift key is held.
    pub shift: bool,
    /// Control key is held.
    pub control: bool,
    /// Alt or Option key is held.
    pub alt: bool,
    /// Meta or Command key is held.
    pub meta: bool,
    /// Caps Lock is active.
    pub caps_lock: bool,
}

impl Modifiers {
    /// No modifier keys.
    pub const NONE: Self = Self {
        shift: false,
        control: false,
        alt: false,
        meta: false,
        caps_lock: false,
    };

    /// Creates modifiers from shift, control, alt, and meta flags.
    ///
    /// ```rust
    /// use rui_core::events::Modifiers;
    ///
    /// let mods = Modifiers::new(false, true, false, false);
    /// assert!(mods.control);
    /// ```
    pub const fn new(shift: bool, control: bool, alt: bool, meta: bool) -> Self {
        Self {
            shift,
            control,
            alt,
            meta,
            caps_lock: false,
        }
    }

    /// Returns `true` when no modifier key is active.
    ///
    /// ```rust
    /// use rui_core::events::Modifiers;
    ///
    /// assert!(Modifiers::NONE.is_empty());
    /// ```
    pub const fn is_empty(&self) -> bool {
        !self.shift && !self.control && !self.alt && !self.meta && !self.caps_lock
    }
}

/// Pointer button identifier.
///
/// ```rust
/// use rui_core::events::MouseButton;
///
/// assert_ne!(MouseButton::Left, MouseButton::Right);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
    /// Primary button (usually left).
    Left,
    /// Secondary button (usually right).
    Right,
    /// Middle button.
    Middle,
    /// Back/auxiliary button.
    Back,
    /// Forward/auxiliary button.
    Forward,
    /// Other platform button code.
    Other(u16),
}

/// Set of currently pressed pointer buttons.
///
/// ```rust
/// use rui_core::events::{MouseButton, MouseButtons};
///
/// let buttons = MouseButtons { left: true, ..MouseButtons::default() };
/// assert!(buttons.pressed(MouseButton::Left));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MouseButtons {
    /// Primary button down.
    pub left: bool,
    /// Secondary button down.
    pub right: bool,
    /// Middle button down.
    pub middle: bool,
    /// Back button down.
    pub back: bool,
    /// Forward button down.
    pub forward: bool,
}

impl MouseButtons {
    /// Returns whether the given button is pressed.
    ///
    /// ```rust
    /// use rui_core::events::{MouseButton, MouseButtons};
    ///
    /// let buttons = MouseButtons::default();
    /// assert!(!buttons.pressed(MouseButton::Left));
    /// ```
    pub const fn pressed(&self, button: MouseButton) -> bool {
        match button {
            MouseButton::Left => self.left,
            MouseButton::Right => self.right,
            MouseButton::Middle => self.middle,
            MouseButton::Back => self.back,
            MouseButton::Forward => self.forward,
            MouseButton::Other(_) => false,
        }
    }
}

/// Opaque pointer identifier for multi-touch and pen input.
///
/// ```rust
/// use rui_core::events::PointerId;
///
/// let id = PointerId(1);
/// assert_eq!(id.0, 1);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PointerId(pub u64);

/// Pointer event phase.
///
/// ```rust
/// use rui_core::events::PointerPhase;
///
/// assert_ne!(PointerPhase::Down, PointerPhase::Up);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PointerPhase {
    /// Pointer button or contact pressed.
    Down,
    /// Pointer moved.
    Move,
    /// Pointer button or contact released.
    Up,
    /// Pointer sequence cancelled by the platform.
    Cancel,
    /// Pointer entered a window or element.
    Enter,
    /// Pointer left a window or element.
    Leave,
}

/// Device kind that produced a pointer event.
///
/// ```rust
/// use rui_core::events::PointerKind;
///
/// assert_eq!(PointerKind::default(), PointerKind::Mouse);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum PointerKind {
    /// Mouse or trackpad pointer.
    #[default]
    Mouse,
    /// Touch contact.
    Touch,
    /// Stylus or pen.
    Pen,
}

/// Pointer input event in window logical pixels.
///
/// # Example
///
/// ```rust
/// use rui_core::events::{PointerEvent, PointerPhase};
/// use rui_core::geom::Point;
///
/// let event = PointerEvent::new(PointerPhase::Down, Point::new(10.0, 20.0));
/// assert_eq!(event.position, Point::new(10.0, 20.0));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct PointerEvent {
    /// Pointer identifier.
    pub pointer_id: PointerId,
    /// Event phase.
    pub phase: PointerPhase,
    /// Position in window logical pixels.
    pub position: Point,
    /// Movement since the previous event.
    pub delta: Point,
    /// Button that changed, when applicable.
    pub button: Option<MouseButton>,
    /// Currently pressed buttons.
    pub buttons: MouseButtons,
    /// Active modifiers.
    pub modifiers: Modifiers,
    /// Device kind.
    pub kind: PointerKind,
}

impl PointerEvent {
    /// Creates a mouse pointer event with no delta, buttons, or modifiers.
    ///
    /// ```rust
    /// use rui_core::events::{PointerEvent, PointerPhase};
    /// use rui_core::geom::Point;
    ///
    /// let event = PointerEvent::new(PointerPhase::Move, Point::new(1.0, 2.0));
    /// assert_eq!(event.kind, rui_core::events::PointerKind::Mouse);
    /// ```
    pub fn new(phase: PointerPhase, position: Point) -> Self {
        Self {
            pointer_id: PointerId(0),
            phase,
            position,
            delta: Point::ZERO,
            button: None,
            buttons: MouseButtons::default(),
            modifiers: Modifiers::NONE,
            kind: PointerKind::Mouse,
        }
    }
}

/// Named non-character keyboard keys.
///
/// ```rust
/// use rui_core::events::NamedKey;
///
/// assert_ne!(NamedKey::Enter, NamedKey::Escape);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NamedKey {
    /// Enter or Return.
    Enter,
    /// Escape.
    Escape,
    /// Tab.
    Tab,
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// Insert.
    Insert,
    /// Home.
    Home,
    /// End.
    End,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
    /// Up arrow.
    ArrowUp,
    /// Down arrow.
    ArrowDown,
    /// Left arrow.
    ArrowLeft,
    /// Right arrow.
    ArrowRight,
    /// Space bar without text composition.
    Space,
    /// Shift key.
    Shift,
    /// Control key.
    Control,
    /// Alt or Option key.
    Alt,
    /// Meta or Command key.
    Meta,
    /// Caps Lock.
    CapsLock,
    /// Num Lock.
    NumLock,
    /// Scroll Lock.
    ScrollLock,
    /// Print Screen.
    PrintScreen,
    /// Pause.
    Pause,
    /// Context menu key.
    ContextMenu,
    /// Function key F1.
    F1,
    /// Function key F2.
    F2,
    /// Function key F3.
    F3,
    /// Function key F4.
    F4,
    /// Function key F5.
    F5,
    /// Function key F6.
    F6,
    /// Function key F7.
    F7,
    /// Function key F8.
    F8,
    /// Function key F9.
    F9,
    /// Function key F10.
    F10,
    /// Function key F11.
    F11,
    /// Function key F12.
    F12,
}

/// Logical key value.
///
/// ```rust
/// use rui_core::events::{Key, NamedKey};
///
/// let enter = Key::Named(NamedKey::Enter);
/// let letter = Key::Character(String::from("a"));
/// assert_ne!(enter, letter);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// Printable character or composed text.
    Character(String),
    /// Named non-character key.
    Named(NamedKey),
    /// Platform could not map the key.
    Unidentified,
}

/// Whether a key was pressed or released.
///
/// ```rust
/// use rui_core::events::KeyState;
///
/// assert_ne!(KeyState::Pressed, KeyState::Released);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyState {
    /// Key pressed or auto-repeated.
    Pressed,
    /// Key released.
    Released,
}

/// Keyboard input event.
///
/// # Example
///
/// ```rust
/// use rui_core::events::{Key, KeyEvent, KeyState, NamedKey};
///
/// let event = KeyEvent::new(Key::Named(NamedKey::Enter), KeyState::Pressed);
/// assert!(!event.repeat);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct KeyEvent {
    /// Logical key.
    pub key: Key,
    /// Physical key position independent of the active keyboard layout.
    pub physical_key: Key,
    /// Key value ignoring all modifiers, when the platform reports one.
    ///
    /// On macOS this is the layout key before Option/Shift/Command altered
    /// it; winit provides it through `key_without_modifiers`. Unidentified
    /// when the platform does not supply the value or a synthetic event has
    /// none.
    pub key_without_modifiers: Key,
    /// Pressed or released state.
    pub state: KeyState,
    /// Active modifiers.
    pub modifiers: Modifiers,
    /// Text produced by this key, if any.
    pub text: Option<String>,
    /// Whether this is an auto-repeat event.
    pub repeat: bool,
    /// Whether the key is part of an active IME composition.
    pub is_composing: bool,
}

impl KeyEvent {
    /// Creates a key event with no text, repeat, or modifiers.
    ///
    /// ```rust
    /// use rui_core::events::{Key, KeyEvent, KeyState, NamedKey};
    ///
    /// let event = KeyEvent::new(Key::Named(NamedKey::Tab), KeyState::Pressed);
    /// assert_eq!(event.modifiers, rui_core::events::Modifiers::NONE);
    /// ```
    pub fn new(key: Key, state: KeyState) -> Self {
        Self {
            key,
            physical_key: Key::Unidentified,
            key_without_modifiers: Key::Unidentified,
            state,
            modifiers: Modifiers::NONE,
            text: None,
            repeat: false,
            is_composing: false,
        }
    }

    /// Sets the physical key position and returns the updated event.
    ///
    /// ```rust
    /// use rui_core::events::{Key, KeyEvent, KeyState, NamedKey};
    ///
    /// let event = KeyEvent::new(Key::Character(String::from("z")), KeyState::Pressed)
    ///     .with_physical_key(Key::Character(String::from("y")));
    /// assert_eq!(event.physical_key, Key::Character(String::from("y")));
    /// ```
    pub fn with_physical_key(mut self, physical_key: Key) -> Self {
        self.physical_key = physical_key;
        self
    }

    /// Sets the layout key without modifiers and returns the updated event.
    ///
    /// ```rust
    /// use rui_core::events::{Key, KeyEvent, KeyState, NamedKey};
    ///
    /// let event = KeyEvent::new(Key::Character(String::from("@")), KeyState::Pressed)
    ///     .with_key_without_modifiers(Key::Character(String::from("l")));
    /// assert_eq!(event.key_without_modifiers, Key::Character(String::from("l")));
    /// ```
    pub fn with_key_without_modifiers(mut self, key_without_modifiers: Key) -> Self {
        self.key_without_modifiers = key_without_modifiers;
        self
    }
}

/// Input method events, including preedit and commit.
///
/// # Example
///
/// ```rust
/// use rui_core::events::ImeEvent;
///
/// let preedit = ImeEvent::Preedit { text: String::from("に"), cursor: Some(3..3) };
/// let commit = ImeEvent::Commit(String::from("日本"));
/// assert_ne!(preedit, commit);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImeEvent {
    /// Input method became active for the focused element.
    Enabled,
    /// Input method became inactive.
    Disabled,
    /// Uncommitted composition text.
    Preedit {
        /// Composition text shown in place of the cursor.
        text: String,
        /// Cursor range inside `text` in UTF-8 bytes, if the platform reports one.
        cursor: Option<Range<usize>>,
    },
    /// Committed text inserted into the document.
    Commit(String),
    /// Platform asks to delete text before and after the caret.
    ///
    /// `before` and `after` are UTF-8 byte counts in the editor's buffer
    /// domain, matching the Wayland text-input protocol's
    /// `delete_surrounding_text`; editors round the range outward to grapheme
    /// cluster boundaries. winit 0.30 does not forward the event yet, so the
    /// platform backend delivers it once platform-native wires it up.
    DeleteSurrounding {
        /// UTF-8 bytes before the caret to delete.
        before: usize,
        /// UTF-8 bytes after the caret to delete.
        after: usize,
    },
}

/// Phase of a scroll gesture reported by a wheel or touchpad.
///
/// # Example
///
/// ```rust
/// use rui_core::events::ScrollPhase;
///
/// assert_ne!(ScrollPhase::Started, ScrollPhase::Ended);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScrollPhase {
    /// A trackpad or touch gesture started.
    Started,
    /// An ongoing scroll update, also used for discrete mouse wheel steps.
    #[default]
    Moved,
    /// The gesture ended.
    Ended,
    /// The gesture was cancelled by the platform.
    Cancelled,
}

/// Scroll wheel or touchpad scroll event.
///
/// # Example
///
/// ```rust
/// use rui_core::events::{ScrollEvent, ScrollPhase};
/// use rui_core::geom::Point;
///
/// let event = ScrollEvent::new(Point::new(10.0, 10.0), Point::new(0.0, -40.0));
/// assert_eq!(event.delta.y, -40.0);
/// assert_eq!(event.phase, ScrollPhase::Moved);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollEvent {
    /// Pointer position in window logical pixels.
    pub position: Point,
    /// Scroll delta in logical pixels, as a change of the content offset:
    /// positive `y` scrolls toward the end of the content (down), negative `y`
    /// toward the start (up); positive `x` scrolls right, negative `x` left.
    pub delta: Point,
    /// Gesture phase distinguishing wheel steps from trackpad gestures.
    pub phase: ScrollPhase,
    /// Active modifiers.
    pub modifiers: Modifiers,
}

impl ScrollEvent {
    /// Creates a scroll event with no modifiers and phase `ScrollPhase::Moved`.
    ///
    /// ```rust
    /// use rui_core::events::ScrollEvent;
    /// use rui_core::geom::Point;
    ///
    /// let event = ScrollEvent::new(Point::ZERO, Point::new(0.0, 20.0));
    /// assert_eq!(event.modifiers, rui_core::events::Modifiers::NONE);
    /// ```
    pub fn new(position: Point, delta: Point) -> Self {
        Self {
            position,
            delta,
            phase: ScrollPhase::Moved,
            modifiers: Modifiers::NONE,
        }
    }

    /// Sets the gesture phase and returns the updated event.
    ///
    /// ```rust
    /// use rui_core::events::{ScrollEvent, ScrollPhase};
    /// use rui_core::geom::Point;
    ///
    /// let event = ScrollEvent::new(Point::ZERO, Point::new(0.0, 20.0))
    ///     .with_phase(ScrollPhase::Ended);
    /// assert_eq!(event.phase, ScrollPhase::Ended);
    /// ```
    pub fn with_phase(mut self, phase: ScrollPhase) -> Self {
        self.phase = phase;
        self
    }
}

/// Window-level events delivered through the same pipeline as input.
///
/// ```rust
/// use rui_core::events::WindowEvent;
///
/// let event = WindowEvent::Focused(true);
/// assert!(matches!(event, WindowEvent::Focused(true)));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum WindowEvent {
    /// Window gained or lost focus.
    Focused(bool),
    /// Window size changed in logical pixels.
    Resized(Size),
    /// Scale factor changed.
    ScaleFactorChanged(f32),
    /// A close was requested by the native close button or `WindowCommand::Close`.
    ///
    /// The window stays open until the app calls `Platform::close_window`.
    CloseRequested,
    /// The window could not be created and its id was removed from `window_ids`.
    ///
    /// The string carries the platform error message. When no open or pending
    /// window remains after this event was delivered, the event loop ends and
    /// `WinitPlatform::run` returns a `PlatformError::Window`.
    CreateFailed(String),
    /// System dark mode preference changed (`true` means dark).
    ThemeChanged(bool),
    /// One or more operating-system preferences changed.
    SettingsChanged(SystemSettings),
}

/// File drag-and-drop event.
///
/// ```rust
/// use rui_core::events::{FileDropEvent, WindowEvent};
/// use rui_core::geom::Point;
///
/// let event = FileDropEvent::Hovered { paths: vec![], position: Point::ZERO };
/// assert!(matches!(event, FileDropEvent::Hovered { .. }));
/// let _ = WindowEvent::CloseRequested;
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum FileDropEvent {
    /// Files hover over the window at the given position.
    Hovered {
        /// Paths being dragged.
        paths: Vec<PathBuf>,
        /// Pointer position in window logical pixels.
        position: Point,
    },
    /// Files were dropped at the given position.
    Dropped {
        /// Dropped paths.
        paths: Vec<PathBuf>,
        /// Pointer position in window logical pixels.
        position: Point,
    },
    /// Dragged files left the window.
    Left,
}

/// Accessibility action targeted at a specific node.
///
/// # Example
///
/// ```rust
/// use rui_core::access::AccessAction;
/// use rui_core::events::AccessEvent;
/// use rui_core::tree::NodeId;
///
/// let event = AccessEvent::new(NodeId(2), AccessAction::Click);
/// assert_eq!(event.node, NodeId(2));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct AccessEvent {
    /// Node requested by the assistive technology.
    pub node: NodeId,
    /// Requested action and its data.
    pub action: AccessAction,
}

impl AccessEvent {
    /// Creates a targeted accessibility event.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::access::AccessAction;
    /// use rui_core::events::AccessEvent;
    /// use rui_core::tree::NodeId;
    ///
    /// let event = AccessEvent::new(NodeId(2), AccessAction::Focus);
    /// assert_eq!(event.action, AccessAction::Focus);
    /// ```
    pub fn new(node: NodeId, action: AccessAction) -> Self {
        Self { node, action }
    }
}

/// Platform-neutral input event accepted by `UiTree::handle_event`.
///
/// # Example
///
/// ```rust
/// use rui_core::events::{InputEvent, WindowEvent};
///
/// let event = InputEvent::Window(WindowEvent::Focused(false));
/// assert!(matches!(event, InputEvent::Window(WindowEvent::Focused(false))));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum InputEvent {
    /// Pointer input.
    Pointer(PointerEvent),
    /// Keyboard input.
    Key(KeyEvent),
    /// Input method events.
    Ime(ImeEvent),
    /// Scroll input.
    Scroll(ScrollEvent),
    /// Modifier keys changed without a key event.
    ModifiersChanged(Modifiers),
    /// Window-level event.
    Window(WindowEvent),
    /// File drag-and-drop event.
    FileDrop(FileDropEvent),
    /// Accessibility action targeted at a node.
    Access(AccessEvent),
    /// Element content-box resize notification, dispatched by the frame
    /// pipeline to `on:resize` handlers.
    Resize(ResizeEvent),
}

/// Payload of an [`InputEvent::Resize`] notification.
///
/// # Example
///
/// ```rust
/// use rui_core::events::ResizeEvent;
/// use rui_core::geom::Size;
///
/// let event = ResizeEvent { size: Size::new(200.0, 100.0), scale: 2.0 };
/// assert_eq!(event.size.width, 200.0);
/// assert_eq!(event.scale, 2.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResizeEvent {
    /// Content-box size in logical pixels (inside border and padding).
    pub size: Size,
    /// Device scale factor; physical pixels are `size * scale`.
    pub scale: f32,
}

/// Event handler stored on a node and invoked by the dispatcher.
///
/// ```rust
/// use rui_core::events::EventHandler;
///
/// let handler: EventHandler = Box::new(|_cx| {});
/// let _ = handler;
/// ```
pub type EventHandler = Box<dyn for<'a, 'b> FnMut(&'a mut EventCtx<'b>) + 'static>;

/// Identifier of a timer scheduled on the tree clock.
///
/// # Example
///
/// ```rust
/// use rui_core::events::TimerId;
///
/// let id = TimerId(7);
/// assert_eq!(id.0, 7);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TimerId(pub u64);

impl TimerId {
    pub(crate) fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// One timer change requested during an event handler.
pub(crate) enum TimerAction {
    Schedule {
        id: TimerId,
        deadline: Instant,
        callback: Box<dyn FnOnce()>,
    },
    Cancel(TimerId),
}

/// Deferred actions collected while an event handler runs.
///
/// The tree reads these after dispatch to apply focus changes, pointer capture,
/// timers, and window commands. Standalone `EventCtx` values keep their own
/// action list so primitive tests can call the methods without a tree.
#[derive(Default)]
pub(crate) struct EventActions {
    pub(crate) focus: Option<NodeId>,
    pub(crate) capture_pointer: bool,
    pub(crate) capture_node: Option<NodeId>,
    pub(crate) release_pointer: bool,
    pub(crate) default_prevented: bool,
    pub(crate) frame_requested: bool,
    pub(crate) timers: Vec<TimerAction>,
    pub(crate) window_commands: Vec<WindowCommand>,
}

/// Mutable context passed to event handlers.
///
/// # Example
///
/// ```rust
/// use rui_core::events::{Event, EventCtx, EventPhase, InputEvent, Modifiers, WindowEvent};
/// use rui_core::tree::NodeId;
///
/// let input = InputEvent::Window(WindowEvent::Focused(true));
/// let mut cx = EventCtx::new(
///     Event::Click,
///     &input,
///     NodeId(1),
///     NodeId(1),
///     EventPhase::Bubble,
///     Modifiers::NONE,
///     None,
/// );
/// cx.stop_propagation();
/// assert!(cx.is_propagation_stopped());
/// ```
pub struct EventCtx<'a> {
    event: Event,
    input: &'a InputEvent,
    target: NodeId,
    current_target: NodeId,
    phase: EventPhase,
    modifiers: Modifiers,
    pointer_position: Option<Point>,
    propagation_stopped: bool,
    default_prevented: bool,
    now: Instant,
    clipboard: Rc<dyn Clipboard>,
    actions: Rc<RefCell<EventActions>>,
}

impl<'a> EventCtx<'a> {
    /// Creates an event context for dispatch or primitive tests.
    ///
    /// ```rust
    /// use rui_core::events::{Event, EventCtx, EventPhase, InputEvent, Modifiers, WindowEvent};
    /// use rui_core::tree::NodeId;
    ///
    /// let input = InputEvent::Window(WindowEvent::CloseRequested);
    /// let cx = EventCtx::new(Event::KeyDown, &input, NodeId(1), NodeId(1), EventPhase::Bubble, Modifiers::NONE, None);
    /// assert_eq!(cx.event(), Event::KeyDown);
    /// ```
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        event: Event,
        input: &'a InputEvent,
        target: NodeId,
        current_target: NodeId,
        phase: EventPhase,
        modifiers: Modifiers,
        pointer_position: Option<Point>,
    ) -> Self {
        Self {
            event,
            input,
            target,
            current_target,
            phase,
            modifiers,
            pointer_position,
            propagation_stopped: false,
            default_prevented: false,
            now: Instant::now(),
            clipboard: Rc::new(MemoryClipboard::new()),
            actions: Rc::new(RefCell::new(EventActions::default())),
        }
    }

    /// Replaces the clipboard and shared action queue used by the tree dispatcher.
    pub(crate) fn set_services(
        &mut self,
        clipboard: Rc<dyn Clipboard>,
        actions: Rc<RefCell<EventActions>>,
    ) {
        self.clipboard = clipboard;
        self.actions = actions;
    }

    /// Semantic event kind.
    ///
    /// ```rust
    /// use rui_core::events::{Event, EventCtx, EventPhase, InputEvent, Modifiers, WindowEvent};
    /// use rui_core::tree::NodeId;
    ///
    /// let input = InputEvent::Window(WindowEvent::CloseRequested);
    /// let cx = EventCtx::new(Event::Click, &input, NodeId(1), NodeId(1), EventPhase::Bubble, Modifiers::NONE, None);
    /// assert_eq!(cx.event(), Event::Click);
    /// ```
    pub fn event(&self) -> Event {
        self.event
    }

    /// Original platform-neutral input event.
    pub fn input(&self) -> &'a InputEvent {
        self.input
    }

    /// Resize payload when this context dispatches an [`Event::Resize`].
    ///
    /// Returns `None` for every other event.
    ///
    /// ```rust
    /// use rui_core::events::{Event, EventCtx, EventPhase, InputEvent, Modifiers, ResizeEvent};
    /// use rui_core::geom::Size;
    /// use rui_core::tree::NodeId;
    ///
    /// let input = InputEvent::Resize(ResizeEvent { size: Size::new(40.0, 20.0), scale: 1.0 });
    /// let cx = EventCtx::new(Event::Resize, &input, NodeId(1), NodeId(1), EventPhase::Bubble, Modifiers::NONE, None);
    /// assert_eq!(cx.resize().map(|event| event.size), Some(Size::new(40.0, 20.0)));
    /// ```
    pub fn resize(&self) -> Option<ResizeEvent> {
        match self.input {
            InputEvent::Resize(event) => Some(*event),
            _ => None,
        }
    }

    /// Node that originally received the event.
    pub fn target(&self) -> NodeId {
        self.target
    }

    /// Node whose handler is currently running.
    pub fn current_target(&self) -> NodeId {
        self.current_target
    }

    /// Current propagation phase.
    pub fn phase(&self) -> EventPhase {
        self.phase
    }

    /// Active modifier keys.
    pub fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    /// Pointer position in window logical pixels, if the event has one.
    pub fn pointer_position(&self) -> Option<Point> {
        self.pointer_position
    }

    /// Stops further propagation of the event.
    ///
    /// ```rust
    /// use rui_core::events::{Event, EventCtx, EventPhase, InputEvent, Modifiers, WindowEvent};
    /// use rui_core::tree::NodeId;
    ///
    /// let input = InputEvent::Window(WindowEvent::CloseRequested);
    /// let mut cx = EventCtx::new(Event::Click, &input, NodeId(1), NodeId(1), EventPhase::Bubble, Modifiers::NONE, None);
    /// cx.stop_propagation();
    /// assert!(cx.is_propagation_stopped());
    /// ```
    pub fn stop_propagation(&mut self) {
        self.propagation_stopped = true;
    }

    /// Prevents the default action for the event.
    ///
    /// ```rust
    /// use rui_core::events::{Event, EventCtx, EventPhase, InputEvent, Modifiers, WindowEvent};
    /// use rui_core::tree::NodeId;
    ///
    /// let input = InputEvent::Window(WindowEvent::CloseRequested);
    /// let mut cx = EventCtx::new(Event::KeyDown, &input, NodeId(1), NodeId(1), EventPhase::Bubble, Modifiers::NONE, None);
    /// cx.prevent_default();
    /// assert!(cx.is_default_prevented());
    /// ```
    pub fn prevent_default(&mut self) {
        self.default_prevented = true;
        self.actions.borrow_mut().default_prevented = true;
    }

    /// Returns whether propagation was stopped by a handler.
    pub fn is_propagation_stopped(&self) -> bool {
        self.propagation_stopped
    }

    /// Returns whether the default action was prevented, either by this handler
    /// or by any earlier handler in the same dispatch. Handlers further up the
    /// bubble chain can therefore detect that a descendant consumed the event.
    pub fn is_default_prevented(&self) -> bool {
        self.default_prevented || self.actions.borrow().default_prevented
    }

    /// Timestamp of the input event being dispatched.
    ///
    /// The tree sets this from the `now` argument of
    /// [`UiTree::handle_event_at`](crate::tree::UiTree::handle_event_at);
    /// contexts built by hand carry their construction time.
    ///
    /// ```rust
    /// use rui_core::events::{Event, EventCtx, EventPhase, InputEvent, Modifiers, WindowEvent};
    /// use rui_core::tree::NodeId;
    /// use std::time::Instant;
    ///
    /// let input = InputEvent::Window(WindowEvent::CloseRequested);
    /// let cx = EventCtx::new(Event::KeyDown, &input, NodeId(1), NodeId(1), EventPhase::Bubble, Modifiers::NONE, None);
    /// assert!(cx.now() <= Instant::now());
    /// ```
    pub fn now(&self) -> Instant {
        self.now
    }

    /// Overwrites the dispatch timestamp; used by the tree dispatcher.
    pub(crate) fn set_now(&mut self, now: Instant) {
        self.now = now;
    }

    /// Returns the clipboard object shared with the UI tree.
    ///
    /// ```rust
    /// use rui_core::events::{Event, EventCtx, EventPhase, InputEvent, Modifiers, WindowEvent};
    /// use rui_core::tree::NodeId;
    ///
    /// let input = InputEvent::Window(WindowEvent::CloseRequested);
    /// let cx = EventCtx::new(Event::Click, &input, NodeId(1), NodeId(1), EventPhase::Bubble, Modifiers::NONE, None);
    /// cx.clipboard().write("copied");
    /// assert_eq!(cx.clipboard().read().as_deref(), Some("copied"));
    /// ```
    pub fn clipboard(&self) -> Rc<dyn Clipboard> {
        Rc::clone(&self.clipboard)
    }

    /// Requests keyboard focus for a node after dispatch completes.
    ///
    /// `focus-visible` follows the last input: handlers of a key show the focus
    /// ring, handlers of a pointer press do not. Text fields always show it.
    ///
    /// ```rust
    /// use rui_core::events::{Event, EventCtx, EventPhase, InputEvent, Modifiers, WindowEvent};
    /// use rui_core::tree::NodeId;
    ///
    /// let input = InputEvent::Window(WindowEvent::CloseRequested);
    /// let mut cx = EventCtx::new(Event::Click, &input, NodeId(1), NodeId(1), EventPhase::Bubble, Modifiers::NONE, None);
    /// cx.focus(NodeId(2));
    /// ```
    pub fn focus(&mut self, node: NodeId) {
        self.actions.borrow_mut().focus = Some(node);
    }

    /// Captures the pointer for the node whose handler runs until
    /// `release_pointer` is called.
    ///
    /// Moves and the release go to the capture node. Capture on the pressed
    /// node itself never suppresses its click; a strict ancestor that captures
    /// on press still allows the child's click while the pointer never left
    /// the drag slop (3 px, 8 px for touch), and capture on an unrelated node
    /// suppresses the click.
    ///
    /// ```rust
    /// use rui_core::events::{Event, EventCtx, EventPhase, InputEvent, Modifiers, WindowEvent};
    /// use rui_core::tree::NodeId;
    ///
    /// let input = InputEvent::Window(WindowEvent::CloseRequested);
    /// let mut cx = EventCtx::new(Event::Press, &input, NodeId(1), NodeId(1), EventPhase::Bubble, Modifiers::NONE, None);
    /// cx.capture_pointer();
    /// ```
    pub fn capture_pointer(&mut self) {
        let mut actions = self.actions.borrow_mut();
        actions.capture_pointer = true;
        actions.capture_node = Some(self.current_target);
        actions.release_pointer = false;
    }

    /// Releases a previously captured pointer after dispatch completes.
    ///
    /// ```rust
    /// use rui_core::events::{Event, EventCtx, EventPhase, InputEvent, Modifiers, WindowEvent};
    /// use rui_core::tree::NodeId;
    ///
    /// let input = InputEvent::Window(WindowEvent::CloseRequested);
    /// let mut cx = EventCtx::new(Event::Release, &input, NodeId(1), NodeId(1), EventPhase::Bubble, Modifiers::NONE, None);
    /// cx.release_pointer();
    /// ```
    pub fn release_pointer(&mut self) {
        let mut actions = self.actions.borrow_mut();
        actions.release_pointer = true;
        actions.capture_pointer = false;
        actions.capture_node = None;
    }

    /// Requests a new frame after the current dispatch completes.
    ///
    /// Use this after updating content that is drawn outside the tree (for
    /// example an external GPU texture displayed through a viewport): the
    /// next frame redraws the scene without re-running layout.
    ///
    /// ```rust
    /// use rui_core::events::{Event, EventCtx, EventPhase, InputEvent, Modifiers, WindowEvent};
    /// use rui_core::tree::NodeId;
    ///
    /// let input = InputEvent::Window(WindowEvent::CloseRequested);
    /// let mut cx = EventCtx::new(Event::Press, &input, NodeId(1), NodeId(1), EventPhase::Bubble, Modifiers::NONE, None);
    /// cx.request_frame();
    /// ```
    pub fn request_frame(&mut self) {
        self.actions.borrow_mut().frame_requested = true;
    }

    /// Schedules a one-shot callback on the tree clock at an absolute deadline.
    ///
    /// The callback runs at the start of the first frame whose timestamp is at
    /// or after `deadline`, so the timer is deterministic under a virtual clock
    /// and does not keep an idle tree rendering before it is due. The returned
    /// identifier cancels the timer through [`EventCtx::cancel_timer`].
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{Event, EventCtx, EventPhase, InputEvent, Modifiers, TimerId, WindowEvent};
    /// use rui_core::tree::NodeId;
    /// use std::time::{Duration, Instant};
    ///
    /// let input = InputEvent::Window(WindowEvent::CloseRequested);
    /// let mut cx = EventCtx::new(Event::Press, &input, NodeId(1), NodeId(1), EventPhase::Bubble, Modifiers::NONE, None);
    /// let id: TimerId = cx.schedule_at(Instant::now() + Duration::from_millis(20), || {});
    /// cx.cancel_timer(id);
    /// ```
    pub fn schedule_at(&mut self, deadline: Instant, callback: impl FnOnce() + 'static) -> TimerId {
        let id = TimerId::next();
        self.actions
            .borrow_mut()
            .timers
            .push(TimerAction::Schedule {
                id,
                deadline,
                callback: Box::new(callback),
            });
        id
    }

    /// Cancels a timer scheduled with [`EventCtx::schedule_at`].
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{Event, EventCtx, EventPhase, InputEvent, Modifiers, TimerId, WindowEvent};
    /// use rui_core::tree::NodeId;
    /// use std::time::{Duration, Instant};
    ///
    /// let input = InputEvent::Window(WindowEvent::CloseRequested);
    /// let mut cx = EventCtx::new(Event::Press, &input, NodeId(1), NodeId(1), EventPhase::Bubble, Modifiers::NONE, None);
    /// let id = cx.schedule_at(Instant::now() + Duration::from_millis(20), || {});
    /// cx.cancel_timer(id);
    /// ```
    pub fn cancel_timer(&mut self, id: TimerId) {
        self.actions
            .borrow_mut()
            .timers
            .push(TimerAction::Cancel(id));
    }

    /// Queues a window management command to be forwarded to the platform.
    ///
    /// ```rust
    /// use rui_core::events::{Event, EventCtx, EventPhase, InputEvent, Modifiers, WindowEvent};
    /// use rui_core::traits::WindowCommand;
    /// use rui_core::tree::NodeId;
    ///
    /// let input = InputEvent::Window(WindowEvent::CloseRequested);
    /// let mut cx = EventCtx::new(Event::Click, &input, NodeId(1), NodeId(1), EventPhase::Bubble, Modifiers::NONE, None);
    /// cx.window_command(WindowCommand::StartDrag);
    /// ```
    pub fn window_command(&mut self, command: WindowCommand) {
        self.actions.borrow_mut().window_commands.push(command);
    }

    /// Validates a URL and queues [`WindowCommand::OpenUrl`] for the runner.
    ///
    /// The URL is validated immediately with
    /// [`validate_open_url`]; an invalid URL
    /// returns the error and queues nothing. A valid URL is forwarded by the
    /// app runner to [`Platform::open_url`](crate::traits::Platform::open_url),
    /// which validates it again.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{Event, EventCtx, EventPhase, InputEvent, Modifiers, WindowEvent};
    /// use rui_core::traits::{UrlError, WindowCommand};
    /// use rui_core::tree::NodeId;
    ///
    /// let input = InputEvent::Window(WindowEvent::CloseRequested);
    /// let mut cx = EventCtx::new(Event::Click, &input, NodeId(1), NodeId(1), EventPhase::Bubble, Modifiers::NONE, None);
    /// assert_eq!(
    ///     cx.open_url(" https://example.com"),
    ///     Err(UrlError::LeadingWhitespace)
    /// );
    /// cx.open_url("https://example.com").unwrap();
    /// ```
    pub fn open_url(&mut self, url: &str) -> Result<(), UrlError> {
        validate_open_url(url)?;
        self.actions
            .borrow_mut()
            .window_commands
            .push(WindowCommand::OpenUrl(url.to_owned()));
        Ok(())
    }
}
