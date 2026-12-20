//! Shared editing core for the text field primitives.
//!
//! [`TextField`] implements the whole editing behavior — pointer and keyboard
//! selection, platform shortcut conventions, clipboard and primary selection,
//! IME composition, and controlled value binding — on top of a [`TextEditor`]
//! created through the tree's [`EditorFactory`]. [`TextInput`](crate::text_input)
//! and [`TextArea`](crate::text_area) are thin wrappers that differ only in
//! role, line handling, and submit behavior.
//!
//! Fields without an editor factory mounted on the tree degrade to a static,
//! read-only rendering of their value; password fields mount without a text
//! child.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use rui_core::access::AccessRole;
use rui_core::events::{
    Event, EventCtx, ImeEvent, InputEvent, Key, KeyState, Modifiers, MouseButton, NamedKey,
};
use rui_core::geom::{Point, Rect};
use rui_core::reactive::{Callback, IntoProp, Prop, Signal, effect, on_cleanup, signal, untrack};
use rui_core::scene::Image;
use rui_core::traits::{
    Affinity, Clipboard, CursorMovement, DeleteGranularity, EditorHandle, Preedit, SelectionMode,
    TextEditor, TextSelection,
};
use rui_core::tree::{BuildCx, DirtyFlags, NodeId, TreeHandle};
use rui_core::view::{Element, NodeRef, View, div, text};
use rui_style::Class;

use crate::field::{Attributes, connect_control, inherit_disabled, inherit_invalid};
use crate::input_group::{InputGroupContext, connect_field};

/// Platform conventions for text editing shortcuts.
///
/// Word-wise navigation uses Option on macOS and Control elsewhere; clipboard
/// and history shortcuts use Command on macOS and Control elsewhere. The
/// primary selection is a Linux convention. The default follows the compile
/// target; tests override it with the `platform` builder method on
/// [`TextInput`](crate::text_input::TextInput) and
/// [`TextArea`](crate::text_area::TextArea).
///
/// # Example
///
/// ```rust
/// use rui_primitives::text_input::TextPlatform;
///
/// assert_ne!(TextPlatform::MacOs, TextPlatform::Linux);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextPlatform {
    /// macOS conventions (Option/Command modifiers).
    MacOs,
    /// Linux conventions (Control modifier, primary selection).
    Linux,
    /// Windows conventions (Control modifier).
    Windows,
}

impl Default for TextPlatform {
    fn default() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

impl TextPlatform {
    /// Returns whether the modifier means word-wise movement on this platform.
    /// Ctrl+Alt (AltGr) never counts, so AltGr characters do not move by words.
    fn word_modifier(self, mods: Modifiers) -> bool {
        match self {
            Self::MacOs => mods.alt && !mods.control,
            _ => mods.control && !mods.alt,
        }
    }

    /// Returns whether the modifier means command shortcuts on this platform.
    /// Ctrl+Alt (AltGr) never counts, so AltGr characters do not fire shortcuts.
    fn command_modifier(self, mods: Modifiers) -> bool {
        match self {
            Self::MacOs => mods.meta,
            _ => mods.control && !mods.alt,
        }
    }

    fn is_mac(self) -> bool {
        matches!(self, Self::MacOs)
    }

    fn is_linux(self) -> bool {
        matches!(self, Self::Linux)
    }
}

/// Single-line or multi-line field behavior.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldKind {
    SingleLine,
    MultiLine,
}

/// Pause after which continued typing starts a new undo group.
const UNDO_GROUP_PAUSE: Duration = Duration::from_millis(500);

/// Editing action resolved from a key press through the platform conventions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldAction {
    Move(CursorMovement, bool),
    Back(DeleteGranularity),
    Forward(DeleteGranularity),
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
    Submit,
    Newline,
    Ignore,
}

/// Maps a key press to an editing action. This is the single decision point
/// for platform shortcut differences: macOS uses Command for shortcuts and
/// Option for word-wise movement, other platforms use Control for both.
///
/// `submit_on_enter` makes Enter submit a multi-line field; Shift or Option/Alt
/// then inserts the newline.
fn resolve_action(
    platform: TextPlatform,
    multi: bool,
    submit_on_enter: bool,
    key: &Key,
    mods: Modifiers,
) -> FieldAction {
    let command = platform.command_modifier(mods);
    let word = platform.word_modifier(mods);
    let shift = mods.shift;
    let mac = platform.is_mac();
    // Emacs-style Control bindings on macOS (Ctrl+A/E/K). Ctrl+Alt never
    // counts, so AltGr characters do not fire shortcuts.
    let emacs = mac && mods.control && !mods.alt && !mods.meta;
    match key {
        Key::Named(NamedKey::ArrowLeft) if command && mac => {
            FieldAction::Move(CursorMovement::LineStart, shift)
        }
        Key::Named(NamedKey::ArrowRight) if command && mac => {
            FieldAction::Move(CursorMovement::LineEnd, shift)
        }
        Key::Named(NamedKey::ArrowUp) if command && mac => {
            FieldAction::Move(CursorMovement::DocumentStart, shift)
        }
        Key::Named(NamedKey::ArrowDown) if command && mac => {
            FieldAction::Move(CursorMovement::DocumentEnd, shift)
        }
        Key::Named(NamedKey::ArrowLeft) if word => {
            FieldAction::Move(CursorMovement::WordLeft, shift)
        }
        Key::Named(NamedKey::ArrowRight) if word => {
            FieldAction::Move(CursorMovement::WordRight, shift)
        }
        Key::Named(NamedKey::ArrowLeft) => FieldAction::Move(CursorMovement::CharacterLeft, shift),
        Key::Named(NamedKey::ArrowRight) => {
            FieldAction::Move(CursorMovement::CharacterRight, shift)
        }
        // Single-line fields on macOS jump to the document ends on plain
        // Up/Down, like the system text fields do.
        Key::Named(NamedKey::ArrowUp) if mac && !multi && !word => {
            FieldAction::Move(CursorMovement::DocumentStart, shift)
        }
        Key::Named(NamedKey::ArrowDown) if mac && !multi && !word => {
            FieldAction::Move(CursorMovement::DocumentEnd, shift)
        }
        Key::Named(NamedKey::ArrowUp) if multi => FieldAction::Move(CursorMovement::Up, shift),
        Key::Named(NamedKey::ArrowDown) if multi => FieldAction::Move(CursorMovement::Down, shift),
        Key::Named(NamedKey::Home) if command => {
            FieldAction::Move(CursorMovement::DocumentStart, shift)
        }
        Key::Named(NamedKey::End) if command => {
            FieldAction::Move(CursorMovement::DocumentEnd, shift)
        }
        Key::Named(NamedKey::Home) => FieldAction::Move(CursorMovement::LineStart, shift),
        Key::Named(NamedKey::End) => FieldAction::Move(CursorMovement::LineEnd, shift),
        Key::Named(NamedKey::Backspace) if command && mac => {
            FieldAction::Back(DeleteGranularity::Line)
        }
        Key::Named(NamedKey::Backspace) if word => FieldAction::Back(DeleteGranularity::Word),
        Key::Named(NamedKey::Backspace) => FieldAction::Back(DeleteGranularity::Character),
        // Windows and Linux convention: Shift+Insert pastes, Ctrl+Insert
        // copies, and Shift+Delete cuts.
        Key::Named(NamedKey::Insert) if command && !mac => FieldAction::Copy,
        Key::Named(NamedKey::Insert) if shift && !mac => FieldAction::Paste,
        Key::Named(NamedKey::Delete) if shift && !command && !mac => FieldAction::Cut,
        Key::Named(NamedKey::Delete) if word => FieldAction::Forward(DeleteGranularity::Word),
        Key::Named(NamedKey::Delete) => FieldAction::Forward(DeleteGranularity::Character),
        Key::Named(NamedKey::Enter) if multi && command => FieldAction::Submit,
        Key::Named(NamedKey::Enter) if multi && !(submit_on_enter && !shift && !mods.alt) => {
            FieldAction::Newline
        }
        Key::Named(NamedKey::Enter) => FieldAction::Submit,
        Key::Character(c) if emacs => match c.to_ascii_lowercase().as_str() {
            "a" => FieldAction::Move(CursorMovement::LineStart, shift),
            "e" => FieldAction::Move(CursorMovement::LineEnd, shift),
            "k" => FieldAction::Forward(DeleteGranularity::Line),
            _ => FieldAction::Ignore,
        },
        Key::Character(c) if command => match c.to_ascii_lowercase().as_str() {
            "a" => FieldAction::SelectAll,
            "c" => FieldAction::Copy,
            "x" => FieldAction::Cut,
            "v" => FieldAction::Paste,
            "z" if shift => FieldAction::Redo,
            "z" => FieldAction::Undo,
            "y" if !mac => FieldAction::Redo,
            _ => FieldAction::Ignore,
        },
        _ => FieldAction::Ignore,
    }
}

/// Key handler that runs before the editor of a text field.
pub(crate) type KeyIntercept = Rc<dyn Fn(&mut EventCtx<'_>) -> bool>;

/// Paste handler that runs before the clipboard text is inserted.
type PasteIntercept = Rc<dyn Fn(&PasteContent) -> bool>;

/// Everything a paste into a text field offers.
///
/// Applications often copy several formats at once, so more than one part can
/// be present. A file manager also copies the file names as text and sometimes
/// an icon as the image; the image is therefore left out when there are files.
///
/// # Example
///
/// ```rust
/// use rui_primitives::text_area::{PasteContent, TextAreaProps};
///
/// let props = TextAreaProps::builder()
///     .on_paste(|content: &PasteContent| {
///         // Attach images and files, and let the field insert plain text.
///         content.image.is_some() || !content.files.is_empty()
///     })
///     .build();
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PasteContent {
    /// The clipboard text.
    pub text: Option<String>,
    /// The clipboard image as straight-alpha RGBA8 pixels.
    pub image: Option<Image>,
    /// Absolute paths of copied files; they may not exist.
    pub files: Vec<PathBuf>,
}

impl PasteContent {
    fn read(clipboard: &dyn Clipboard) -> Self {
        let files = clipboard.read_files();
        Self {
            text: clipboard.read(),
            image: if files.is_empty() {
                clipboard.read_image()
            } else {
                None
            },
            files,
        }
    }
}

/// Frames after which a caret rectangle reflects the layout of an edit: timers
/// run before the layout of their frame, so the second one sees the result.
const CARET_SETTLE_FRAMES: u8 = 2;

/// Reads and edits a mounted text field from outside.
///
/// Create the handle, pass it to the field with `.handle(handle)`, and keep a
/// clone. One handle drives one field; the field mounted last wins. Without a
/// mounted field the handle reads as empty and edits do nothing.
///
/// Offsets are UTF-8 byte offsets into [`text`](Self::text). Offsets behind the
/// end or inside a character move back to the closest valid offset.
///
/// [`text`](Self::text), [`selection`](Self::selection), and
/// [`caret_rect`](Self::caret_rect) are reactive: an effect, memo, or view
/// closure that calls them runs again after edits and caret moves.
///
/// Edits behave like typing: they respect `max_length`, fire `on_change`,
/// follow the controlled value, and form an undo step of their own. They do
/// nothing while the field is disabled, read-only, or composing IME text.
///
/// # Example
///
/// ```rust
/// use rui_primitives::text_area::{TextAreaProps, TextFieldHandle};
///
/// let handle = TextFieldHandle::new();
/// let props = TextAreaProps::builder().handle(handle.clone()).build();
/// assert!(!handle.is_bound(), "bound once the field is mounted");
/// ```
#[derive(Clone)]
pub struct TextFieldHandle {
    inner: Rc<HandleInner>,
}

struct HandleInner {
    binding: RefCell<Option<Binding>>,
    revision: Signal<u64>,
    /// Rectangle handed out last, compared once the layout has settled.
    last_rect: Cell<Option<Rect>>,
    /// Frames left until that comparison; zero when none is scheduled.
    settle: Cell<u8>,
}

#[derive(Clone)]
struct Binding {
    node: NodeId,
    field: FieldCx,
}

impl Default for TextFieldHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl TextFieldHandle {
    /// Creates a handle that is not bound to a field yet.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextFieldHandle;
    ///
    /// let handle = TextFieldHandle::new();
    /// assert_eq!(handle.text(), "");
    /// assert_eq!(handle.caret_rect(), None);
    /// ```
    pub fn new() -> Self {
        Self {
            inner: Rc::new(HandleInner {
                binding: RefCell::new(None),
                revision: signal(0),
                last_rect: Cell::new(None),
                settle: Cell::new(0),
            }),
        }
    }

    /// Returns whether a mounted field uses this handle.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextFieldHandle;
    ///
    /// assert!(!TextFieldHandle::new().is_bound());
    /// ```
    pub fn is_bound(&self) -> bool {
        self.inner.binding.borrow().is_some()
    }

    /// Returns a counter that changes after every edit and caret move, and when
    /// the layout moves a caret rectangle read through
    /// [`caret_rect`](Self::caret_rect).
    ///
    /// The counter may change without a visible difference. Moving the whole
    /// field, for example by scrolling a container, does not change it.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::effect;
    /// use rui_primitives::text_input::TextFieldHandle;
    ///
    /// let handle = TextFieldHandle::new();
    /// let revision = handle.revision();
    /// effect(move || {
    ///     let _changed = revision.get();
    /// });
    /// ```
    pub fn revision(&self) -> Signal<u64> {
        self.inner.revision
    }

    /// Returns the committed text, without a running IME composition.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextFieldHandle;
    ///
    /// assert_eq!(TextFieldHandle::new().text(), "");
    /// ```
    pub fn text(&self) -> String {
        self.track();
        self.binding()
            .map(|binding| binding.field.editor.borrow().text().to_string())
            .unwrap_or_default()
    }

    /// Returns the selection; the caret is its `focus`.
    ///
    /// During an IME composition this is the place where the composed text will
    /// be inserted.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextFieldHandle;
    ///
    /// assert!(TextFieldHandle::new().selection().is_collapsed());
    /// ```
    pub fn selection(&self) -> TextSelection {
        self.track();
        self.binding()
            .map(|binding| binding.field.text_selection())
            .unwrap_or(TextSelection::new(0, 0))
    }

    /// Selects a range; equal offsets place the caret.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::traits::TextSelection;
    /// use rui_primitives::text_input::TextFieldHandle;
    ///
    /// // Without a mounted field this does nothing.
    /// TextFieldHandle::new().set_selection(TextSelection::new(0, 4));
    /// ```
    pub fn set_selection(&self, selection: TextSelection) {
        if let Some(Binding { node, field }) = self.binding() {
            untrack(|| field.select_text(node, selection));
        }
    }

    /// Returns the caret rectangle in window coordinates.
    ///
    /// Returns `None` before the first frame that painted the field. Directly
    /// after an edit the position is based on the previous frame, so a field
    /// that grew or scrolled may report it slightly off. Reactive readers run
    /// again with the settled position.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextFieldHandle;
    ///
    /// assert_eq!(TextFieldHandle::new().caret_rect(), None);
    /// ```
    pub fn caret_rect(&self) -> Option<Rect> {
        self.track();
        let binding = self.binding()?;
        let rect = binding.caret_rect();
        self.inner.last_rect.set(rect);
        let idle = self.inner.settle.replace(CARET_SETTLE_FRAMES) == 0;
        if idle {
            schedule_settle(&self.inner, &binding.field.tree);
        }
        rect
    }

    /// Inserts text at the caret, replacing the selection.
    ///
    /// Returns whether the edit changed the text. A controlled value can still
    /// reject the change afterwards.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextFieldHandle;
    ///
    /// assert!(!TextFieldHandle::new().insert_at_caret("no field yet"));
    /// ```
    pub fn insert_at_caret(&self, text: &str) -> bool {
        self.binding()
            .is_some_and(|Binding { node, field }| untrack(|| field.replace(node, None, text)))
    }

    /// Replaces a byte range and places the caret behind the new text.
    ///
    /// Returns whether the edit changed the text. A controlled value can still
    /// reject the change afterwards.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextFieldHandle;
    ///
    /// // A slash menu replaces the typed "/da" like this.
    /// assert!(!TextFieldHandle::new().replace_range(0..3, "2026-12-19 "));
    /// ```
    pub fn replace_range(&self, range: Range<usize>, text: &str) -> bool {
        self.binding().is_some_and(|Binding { node, field }| {
            untrack(|| field.replace(node, Some(range), text))
        })
    }

    /// Moves the keyboard focus to the field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextFieldHandle;
    ///
    /// // Without a mounted field this does nothing.
    /// TextFieldHandle::new().focus();
    /// ```
    pub fn focus(&self) {
        if let Some(Binding { node, field }) = self.binding() {
            field.tree.request_focus(node, true);
        }
    }

    /// Clones the binding so no borrow is held while callbacks run.
    fn binding(&self) -> Option<Binding> {
        self.inner.binding.borrow().clone()
    }

    fn track(&self) {
        let _ = self.inner.revision.try_get();
    }

    fn bind(&self, node: NodeId, field: &FieldCx) {
        let binding = Binding {
            node,
            field: field.clone(),
        };
        *self.inner.binding.borrow_mut() = Some(binding);
        self.inner.notify();
    }

    /// Releases the field, unless another one took over the handle.
    fn unbind(&self, node: NodeId) {
        let mut binding = self.inner.binding.borrow_mut();
        if binding.as_ref().is_some_and(|bound| bound.node == node) {
            let released = binding.take();
            // Dropping the field can run user destructors that use the handle.
            drop(binding);
            drop(released);
        }
    }
}

impl HandleInner {
    fn notify(&self) {
        untrack(|| {
            self.revision
                .try_update(|revision| *revision = revision.wrapping_add(1));
        });
    }
}

impl Binding {
    fn caret_rect(&self) -> Option<Rect> {
        let to_window = self.field.tree.editor_layout_map(self.node)?.inverse()?;
        let editor = self.field.editor.borrow();
        let layout = editor.layout()?;
        let focus = editor.selection().focus;
        let caret = layout
            .caret_rect(focus, Affinity::Downstream)
            .or_else(|| layout.caret_rect(focus, Affinity::Upstream))?;
        let corners = [
            Point::new(caret.left(), caret.top()),
            Point::new(caret.right(), caret.top()),
            Point::new(caret.left(), caret.bottom()),
            Point::new(caret.right(), caret.bottom()),
        ]
        .map(|corner| to_window.transform_point(corner));
        let (mut min, mut max) = (corners[0], corners[0]);
        for corner in corners {
            min = Point::new(min.x.min(corner.x), min.y.min(corner.y));
            max = Point::new(max.x.max(corner.x), max.y.max(corner.y));
        }
        Some(Rect::new(min.x, min.y, max.x - min.x, max.y - min.y))
    }
}

/// Compares the caret rectangle again after the next layout and notifies the
/// readers when it moved.
fn schedule_settle(inner: &Rc<HandleInner>, tree: &TreeHandle) {
    let weak: Weak<HandleInner> = Rc::downgrade(inner);
    tree.schedule_at(tree.now(), move || {
        let Some(inner) = weak.upgrade() else {
            return;
        };
        let left = inner.settle.get().saturating_sub(1);
        inner.settle.set(left);
        let binding = inner.binding.borrow().clone();
        let Some(binding) = binding else {
            inner.settle.set(0);
            return;
        };
        if left > 0 {
            schedule_settle(&inner, &binding.field.tree);
        } else if binding.caret_rect() != inner.last_rect.get() {
            inner.notify();
        }
    });
    tree.request_frame();
}

/// Moves an offset back to the closest character boundary inside the text.
fn floor_boundary(text: &str, offset: usize) -> usize {
    text.floor_char_boundary(offset.min(text.len()))
}

/// Character that replaces every character of an obscured field in the buffer
/// of the editor. Selections of such an editor refer to that buffer.
const OBSCURE_CHAR: char = '\u{2022}';

/// Maps an editor offset to an offset in the real text.
fn buffer_to_text(text: &str, obscured: bool, offset: usize) -> usize {
    if !obscured {
        return floor_boundary(text, offset);
    }
    text.char_indices()
        .nth(offset / OBSCURE_CHAR.len_utf8())
        .map_or(text.len(), |(index, _)| index)
}

/// Maps an offset in the real text to an editor offset.
fn text_to_buffer(text: &str, obscured: bool, offset: usize) -> usize {
    let offset = floor_boundary(text, offset);
    if obscured {
        text[..offset].chars().count() * OBSCURE_CHAR.len_utf8()
    } else {
        offset
    }
}

/// Builder-style properties shared by both text field primitives.
pub(crate) struct TextFieldProps {
    pub value: Option<Prop<String>>,
    pub default_value: Option<String>,
    pub placeholder: Option<Prop<String>>,
    pub disabled: Prop<bool>,
    pub invalid: Prop<bool>,
    pub readonly: Prop<bool>,
    pub password: bool,
    pub max_length: Option<usize>,
    pub on_change: Option<Callback<String>>,
    pub on_submit: Option<Callback<()>>,
    pub platform: TextPlatform,
    pub class: Option<Prop<Class>>,
    pub label: Option<Prop<String>>,
    pub test_id: Option<String>,
    pub node_ref: Option<NodeRef>,
    /// Sees every key press first; returning true keeps it from the editor.
    pub intercept: Option<KeyIntercept>,
    pub on_paste: Option<PasteIntercept>,
    pub submit_on_enter: bool,
    pub handle: Option<TextFieldHandle>,
    /// Moves the caret behind a text that replaces the value from outside.
    pub caret_at_end: bool,
}

impl Default for TextFieldProps {
    fn default() -> Self {
        Self {
            value: None,
            default_value: None,
            placeholder: None,
            disabled: Prop::value(false),
            invalid: Prop::value(false),
            readonly: Prop::value(false),
            password: false,
            max_length: None,
            on_change: None,
            on_submit: None,
            platform: TextPlatform::default(),
            class: None,
            label: None,
            test_id: None,
            node_ref: None,
            intercept: None,
            on_paste: None,
            submit_on_enter: false,
            handle: None,
            caret_at_end: false,
        }
    }
}

/// Shared builder and mounting logic for text fields.
pub(crate) struct TextField {
    props: TextFieldProps,
}

impl TextField {
    pub(crate) fn new() -> Self {
        Self {
            props: TextFieldProps::default(),
        }
    }

    pub(crate) fn value<M>(mut self, value: impl rui_core::reactive::IntoProp<String, M>) -> Self {
        self.props.value = Some(value.into_prop());
        self
    }

    pub(crate) fn default_value(mut self, value: impl Into<String>) -> Self {
        self.props.default_value = Some(value.into());
        self
    }

    pub(crate) fn placeholder<M>(
        mut self,
        placeholder: impl rui_core::reactive::IntoProp<String, M>,
    ) -> Self {
        self.props.placeholder = Some(placeholder.into_prop());
        self
    }

    pub(crate) fn disabled<M>(
        mut self,
        disabled: impl rui_core::reactive::IntoProp<bool, M>,
    ) -> Self {
        self.props.disabled = disabled.into_prop();
        self
    }

    pub(crate) fn readonly<M>(
        mut self,
        readonly: impl rui_core::reactive::IntoProp<bool, M>,
    ) -> Self {
        self.props.readonly = readonly.into_prop();
        self
    }

    pub(crate) fn invalid<M>(mut self, invalid: impl IntoProp<bool, M>) -> Self {
        self.props.invalid = invalid.into_prop();
        self
    }

    pub(crate) fn password(mut self, password: bool) -> Self {
        self.props.password = password;
        self
    }

    pub(crate) fn max_length(mut self, max_length: usize) -> Self {
        self.props.max_length = Some(max_length);
        self
    }

    pub(crate) fn on_change<M>(
        mut self,
        callback: impl rui_core::reactive::IntoCallback<String, M>,
    ) -> Self {
        self.props.on_change = Some(callback.into_callback());
        self
    }

    pub(crate) fn on_submit<M>(
        mut self,
        callback: impl rui_core::reactive::IntoCallback<(), M>,
    ) -> Self {
        self.props.on_submit = Some(callback.into_callback());
        self
    }

    pub(crate) fn platform(mut self, platform: TextPlatform) -> Self {
        self.props.platform = platform;
        self
    }

    pub(crate) fn class<M>(mut self, class: impl rui_core::reactive::IntoProp<Class, M>) -> Self {
        self.props.class = Some(class.into_prop());
        self
    }

    pub(crate) fn label<M>(mut self, label: impl rui_core::reactive::IntoProp<String, M>) -> Self {
        self.props.label = Some(label.into_prop());
        self
    }

    pub(crate) fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.props.test_id = Some(test_id.into());
        self
    }

    /// Sets the key handler that runs before the editor.
    pub(crate) fn intercept(mut self, intercept: KeyIntercept) -> Self {
        self.props.intercept = Some(intercept);
        self
    }

    /// Sets the public key handler; a handled key also skips its default.
    pub(crate) fn on_key(self, handler: impl Fn(&mut EventCtx<'_>) -> bool + 'static) -> Self {
        self.intercept(Rc::new(move |cx| {
            let handled = handler(cx);
            if handled {
                cx.prevent_default();
            }
            handled
        }))
    }

    pub(crate) fn on_paste(mut self, handler: impl Fn(&PasteContent) -> bool + 'static) -> Self {
        self.props.on_paste = Some(Rc::new(handler));
        self
    }

    pub(crate) fn submit_on_enter(mut self, submit_on_enter: bool) -> Self {
        self.props.submit_on_enter = submit_on_enter;
        self
    }

    pub(crate) fn handle(mut self, handle: TextFieldHandle) -> Self {
        self.props.handle = Some(handle);
        self
    }

    /// Moves the caret to the end when the value changes from outside.
    pub(crate) fn caret_at_end(mut self, caret_at_end: bool) -> Self {
        self.props.caret_at_end = caret_at_end;
        self
    }

    pub(crate) fn node_ref(mut self, node_ref: NodeRef) -> Self {
        self.props.node_ref = Some(node_ref);
        self
    }

    /// Mounts the field with the given role and line kind.
    ///
    /// Callers mount through [`FieldMount`] inside the component scope created
    /// by the primitive's component function, so reactive effects created while
    /// mounting are owned by the field's node and disposed with it instead of
    /// leaking into whatever owner happened to be active at the call site.
    pub(crate) fn mount(self, cx: &mut BuildCx<'_>, kind: FieldKind) -> NodeId {
        let mut props = self.props;
        let connection = connect(&mut props, kind);
        let role = match kind {
            FieldKind::SingleLine => AccessRole::TextInput,
            FieldKind::MultiLine => AccessRole::MultilineTextInput,
        };
        let Some(factory) = cx.tree().editor_factory() else {
            return mount_static(cx, &props, role, connection);
        };
        let mut editor = factory.create_editor();
        let initial = props
            .value
            .as_ref()
            .map(|value| value.get())
            .or_else(|| props.default_value.clone())
            .unwrap_or_default();
        editor.set_text(&initial);
        editor.set_obscured(props.password);
        editor.set_max_length(props.max_length);
        let editor: EditorHandle = Rc::new(RefCell::new(editor));
        let field = FieldCx {
            editor: Rc::clone(&editor),
            tree: cx.handle(),
            state: Rc::new(RefCell::new(FieldState::default())),
            disabled: props.disabled.clone(),
            readonly: props.readonly.clone(),
            value: props.value.clone(),
            on_change: props.on_change.clone(),
            on_submit: props.on_submit.clone(),
            platform: props.platform,
            kind,
            intercept: props.intercept.clone(),
            on_paste: props.on_paste.clone(),
            submit_on_enter: props.submit_on_enter,
            handle: props.handle.clone(),
        };

        let mut element = div()
            .role(role)
            .attr("tabindex", "0")
            .attr("data-disabled", {
                let disabled = props.disabled.clone();
                move || disabled.get()
            })
            .attr("data-readonly", {
                let readonly = props.readonly.clone();
                move || readonly.get()
            })
            .attr("aria-invalid", {
                let invalid = props.invalid.clone();
                move || if invalid.get() { "true" } else { "false" }
            })
            .attr("data-invalid", {
                let invalid = props.invalid.clone();
                move || invalid.get()
            })
            .attr("disabled", {
                let disabled = props.disabled.clone();
                move || disabled.get()
            })
            .on(Event::Press, {
                let field = field.clone();
                move |cx| field.on_press(cx)
            })
            .on(Event::Move, {
                let field = field.clone();
                move |cx| field.on_move(cx)
            })
            .on(Event::Release, {
                let field = field.clone();
                move |cx| field.on_release(cx)
            })
            .on(Event::DoubleClick, {
                let field = field.clone();
                move |cx| field.on_multi_click(cx, SelectionMode::Word)
            })
            .on(Event::TripleClick, {
                let field = field.clone();
                move |cx| field.on_multi_click(cx, SelectionMode::Line)
            })
            .on(Event::KeyDown, {
                let field = field.clone();
                move |cx| field.on_key_down(cx)
            })
            .on(Event::TextInput, {
                let field = field.clone();
                move |cx| field.on_text_input(cx)
            })
            .on(Event::Blur, {
                let field = field.clone();
                move |cx| field.on_blur(cx)
            });
        if let Some(placeholder) = &props.placeholder {
            let placeholder = placeholder.clone();
            element = element.attr("placeholder", move || placeholder.get());
        }
        if let Some(class) = &props.class {
            element = element.class(class.clone());
        }
        if let Some(label) = &props.label {
            element = element.label(label.clone());
        }
        if let Some(test_id) = &props.test_id {
            element = element.test_id(test_id.clone());
        }
        if let Some(node_ref) = &props.node_ref {
            element = element.node_ref(node_ref.clone());
        }
        let id = connection.apply(element).mount(cx);
        cx.tree_mut().set_editor(id, Some(editor));

        if let Some(handle) = &props.handle {
            handle.bind(id, &field);
            on_cleanup({
                let handle = handle.clone();
                move || handle.unbind(id)
            });
            // A new width wraps the text again and moves the caret.
            let size = cx.handle().size_signal(id);
            let inner = Rc::downgrade(&handle.inner);
            effect(move || {
                let _ = size.try_get();
                if let Some(inner) = inner.upgrade() {
                    inner.notify();
                }
            });
        }

        // Controlled value: external changes replace the editor text.
        if let Some(value) = &props.value {
            let value = value.clone();
            let editor = Rc::clone(&field.editor);
            let field = field.clone();
            let caret_at_end = props.caret_at_end;
            effect(move || {
                let next = value.get();
                // Never destroy a running composition; the commit re-checks
                // the prescribed value after it ends.
                if editor.borrow().preedit().is_some() {
                    return;
                }
                if next != editor.borrow().text() {
                    {
                        let mut editor = editor.borrow_mut();
                        editor.set_text(&next);
                        if caret_at_end {
                            editor.set_selection(TextSelection::new(next.len(), next.len()));
                        }
                    }
                    field.invalidate(id, true);
                }
            });
        }
        id
    }
}

/// Links of a text field to the field and the input group around it.
struct Connection {
    attributes: Attributes,
    group: Option<InputGroupContext>,
}

/// Registers the text field with its surroundings and merges their state.
fn connect(props: &mut TextFieldProps, kind: FieldKind) -> Connection {
    props.disabled = inherit_disabled(props.disabled.clone());
    props.invalid = inherit_invalid(props.invalid.clone());
    let mut attributes = connect_control(None);
    let group = connect_field(
        &mut attributes,
        matches!(kind, FieldKind::MultiLine),
        props.disabled.clone(),
        props.invalid.clone(),
    );
    Connection { attributes, group }
}

impl Connection {
    fn apply(self, mut element: Element) -> Element {
        for (name, value) in self.attributes {
            element = element.attr(name, value);
        }
        match self.group {
            Some(group) => element
                .on(Event::Focus, move |_cx| group.focused.set(true))
                .on(Event::Blur, move |_cx| group.focused.set(false)),
            None => element,
        }
    }
}

/// View adapter that mounts a field inside the component scope created by the
/// primitive's component function.
pub(crate) struct FieldMount {
    pub(crate) field: TextField,
    pub(crate) kind: FieldKind,
}

impl View for FieldMount {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        self.field.mount(cx, self.kind)
    }
}

/// Pointer and composition state shared between handlers.
#[derive(Default)]
struct FieldState {
    drag_anchor: Option<usize>,
    pointer_pressed: bool,
    /// Time of the last inserted text, for pause-based undo grouping.
    last_edit: Option<Instant>,
    /// Word- or line-wise drag extension after a double- or triple-click;
    /// `None` drags character-wise. Kept across releases so a press inside
    /// the picked range continues the word/line drag.
    drag_mode: Option<SelectionMode>,
    /// Range picked by the multi-click that a word/line drag extends.
    drag_range: Option<(usize, usize)>,
    /// Caret target when a press inside a picked range is released without
    /// dragging: the click places the caret instead of keeping the range.
    press_collapse: Option<usize>,
    /// Text offset at which the running composition will insert its text.
    compose_at: usize,
}

/// Cloneable context captured by all field handlers.
#[derive(Clone)]
struct FieldCx {
    editor: EditorHandle,
    tree: TreeHandle,
    state: Rc<RefCell<FieldState>>,
    disabled: Prop<bool>,
    readonly: Prop<bool>,
    value: Option<Prop<String>>,
    on_change: Option<Callback<String>>,
    on_submit: Option<Callback<()>>,
    platform: TextPlatform,
    kind: FieldKind,
    intercept: Option<KeyIntercept>,
    on_paste: Option<PasteIntercept>,
    submit_on_enter: bool,
    handle: Option<TextFieldHandle>,
}

impl FieldCx {
    fn is_disabled(&self) -> bool {
        self.disabled.get()
    }

    fn is_readonly(&self) -> bool {
        self.readonly.get()
    }

    /// Marks the field dirty and notifies the handle; text changes also
    /// invalidate layout.
    fn invalidate(&self, node: NodeId, text_changed: bool) {
        let flags = if text_changed {
            DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS
        } else {
            DirtyFlags::PAINT | DirtyFlags::ACCESS
        };
        self.tree.invalidate(node, flags);
        self.tree.request_frame();
        if let Some(handle) = &self.handle {
            handle.inner.notify();
        }
    }

    /// Returns the selection in offsets of the committed text.
    fn text_selection(&self) -> TextSelection {
        let editor = self.editor.borrow();
        let text = editor.text();
        if editor.preedit().is_some() {
            let caret = floor_boundary(text, self.state.borrow().compose_at);
            return TextSelection::new(caret, caret);
        }
        let selection = editor.selection();
        let map = |offset| buffer_to_text(text, editor.is_obscured(), offset);
        TextSelection::new(map(selection.anchor), map(selection.focus))
    }

    /// Selects a range given in offsets of the committed text. A running
    /// composition keeps its caret.
    fn select_text(&self, node: NodeId, selection: TextSelection) {
        if self.editor.borrow().preedit().is_none() {
            self.move_selection(selection);
            self.invalidate(node, false);
        }
    }

    /// The part of [`Self::select_text`] that notifies nobody.
    fn move_selection(&self, selection: TextSelection) {
        let mut editor = self.editor.borrow_mut();
        let obscured = editor.is_obscured();
        let anchor = text_to_buffer(editor.text(), obscured, selection.anchor);
        let focus = text_to_buffer(editor.text(), obscured, selection.focus);
        editor.set_selection(TextSelection::new(anchor, focus));
    }

    /// Replaces `range`, or the selection without one, as an undo step of its
    /// own. Returns whether the edit changed the text.
    fn replace(&self, node: NodeId, range: Option<Range<usize>>, text: &str) -> bool {
        if self.is_disabled() || self.is_readonly() || self.editor.borrow().preedit().is_some() {
            return false;
        }
        let before = self.text_selection();
        let range = range.unwrap_or_else(|| before.normalized());
        let filtered = self.filter(text);
        let (start, end, same) = {
            let editor = self.editor.borrow();
            let old = editor.text();
            let a = floor_boundary(old, range.start);
            let b = floor_boundary(old, range.end);
            let (start, end) = (a.min(b), a.max(b));
            (start, end, old[start..end] == filtered)
        };
        if same {
            // Nothing to edit, so no undo step and no `on_change`.
            self.select_text(node, TextSelection::new(end, end));
            return false;
        }
        self.editor.borrow_mut().close_undo_group();
        self.move_selection(TextSelection::new(start, end));
        let changed = {
            let mut editor = self.editor.borrow_mut();
            let old = editor.text().to_string();
            editor.insert_text(&filtered);
            editor.close_undo_group();
            editor.text() != old
        };
        if changed {
            self.commit_edit(node);
        } else {
            // `max_length` left no room.
            self.move_selection(before);
        }
        changed
    }

    /// Drops line breaks in single-line fields.
    fn filter(&self, text: &str) -> String {
        if self.kind == FieldKind::SingleLine {
            text.chars().filter(|c| *c != '\n' && *c != '\r').collect()
        } else {
            text.to_string()
        }
    }

    /// Maps a window position into editor layout coordinates through the
    /// published map, so ancestor transforms and the scroll offset are
    /// respected.
    fn local_point(&self, node: NodeId, position: Point) -> Option<Point> {
        let map = self.tree.editor_layout_map(node)?;
        Some(map.transform_point(position))
    }

    fn notify_change(&self) {
        if let Some(on_change) = &self.on_change {
            // The callback may edit through the handle, so release the editor.
            let text = self.editor.borrow().text().to_string();
            on_change.call(text);
        }
    }

    /// Publishes the selection to the primary selection on Linux. Obscured
    /// (password) fields never publish their text.
    fn sync_primary(&self, clipboard: &Rc<dyn Clipboard>) {
        if !self.platform.is_linux() || self.editor.borrow().is_obscured() {
            return;
        }
        let selected = self.editor.borrow().selected_text();
        if !selected.is_empty() {
            clipboard.write_primary(&selected);
        }
    }

    /// Runs after an edit changed the text: notify, re-apply a rejected or
    /// transformed controlled value, invalidate, sync primary.
    fn after_edit(&self, node: NodeId, clipboard: &Rc<dyn Clipboard>) {
        self.commit_edit(node);
        self.sync_primary(clipboard);
    }

    /// The part of [`Self::after_edit`] that needs no clipboard.
    fn commit_edit(&self, node: NodeId) {
        self.notify_change();
        self.sync_controlled(node);
        self.invalidate(node, true);
    }

    /// Re-applies the controlled value when the owner rejected or transformed
    /// the last change, so the field shows the prescribed value. A running
    /// composition is left untouched; the commit re-checks after it ends.
    fn sync_controlled(&self, node: NodeId) {
        let Some(value) = &self.value else {
            return;
        };
        if self.editor.borrow().preedit().is_some() {
            return;
        }
        let prescribed = value.get();
        if prescribed != self.editor.borrow().text() {
            self.editor.borrow_mut().set_text(&prescribed);
            self.invalidate(node, true);
        }
    }

    /// Clears the preedit and re-checks the controlled value afterwards.
    fn clear_preedit(&self, node: NodeId) {
        if self.editor.borrow().preedit().is_some() {
            self.editor.borrow_mut().set_preedit(None);
            self.sync_controlled(node);
            self.invalidate(node, true);
        }
    }

    /// Runs an edit operation and notifies only when the text actually
    /// changed; selection-only changes still repaint and sync the primary
    /// selection, but do not fire `on_change`.
    fn edit_text(
        &self,
        node: NodeId,
        clipboard: &Rc<dyn Clipboard>,
        op: impl FnOnce(&mut dyn TextEditor),
    ) {
        let (before_text, before_selection) = {
            let editor = self.editor.borrow();
            (editor.text().to_string(), editor.selection())
        };
        {
            let mut editor = self.editor.borrow_mut();
            op(editor.as_mut());
        }
        let (text_changed, selection_changed) = {
            let editor = self.editor.borrow();
            (
                editor.text() != before_text.as_str(),
                editor.selection() != before_selection,
            )
        };
        if text_changed {
            self.after_edit(node, clipboard);
        } else if selection_changed {
            self.invalidate(node, false);
            self.sync_primary(clipboard);
        }
    }

    /// Inserts text honoring readonly, `max_length`, and single-line filtering.
    /// Callers that continue typing call [`Self::break_group_on_pause`] first
    /// with the dispatch time of the triggering event.
    fn insert(&self, node: NodeId, clipboard: &Rc<dyn Clipboard>, text: &str) -> bool {
        if self.is_readonly() {
            return false;
        }
        let filtered = self.filter(text);
        if filtered.is_empty() {
            return false;
        }
        // max_length is enforced by the editor at grapheme cluster boundaries.
        let changed = {
            let before = self.editor.borrow().text().to_string();
            self.editor.borrow_mut().insert_text(&filtered);
            self.editor.borrow().text() != before.as_str()
        };
        if changed {
            self.after_edit(node, clipboard);
        }
        changed
    }

    /// Closes the open undo group when typing resumes after a pause and records
    /// the edit time. The time is the dispatch timestamp from `EventCtx::now()`
    /// (set by the tree from `handle_event_at`), so tests control grouping
    /// through the virtual time.
    fn break_group_on_pause(&self, now: Instant) {
        let paused = self
            .state
            .borrow()
            .last_edit
            .is_some_and(|last| now.saturating_duration_since(last) > UNDO_GROUP_PAUSE);
        if paused {
            self.editor.borrow_mut().close_undo_group();
        }
        self.state.borrow_mut().last_edit = Some(now);
    }

    /// Pastes as a separate undo group. The paste hook goes first.
    fn paste(&self, event: &EventCtx<'_>, clipboard: &Rc<dyn Clipboard>, content: PasteContent) {
        if self.on_paste.as_ref().is_some_and(|hook| hook(&content)) {
            return;
        }
        if let Some(text) = content.text {
            // A paste never merges with the preceding typing group.
            self.editor.borrow_mut().close_undo_group();
            self.break_group_on_pause(event.now());
            self.insert(event.current_target(), clipboard, &text);
        }
    }

    fn on_press(&self, event: &mut EventCtx<'_>) {
        if self.is_disabled() {
            return;
        }
        let InputEvent::Pointer(pointer) = event.input() else {
            return;
        };
        let pointer = pointer.clone();
        let node = event.current_target();
        if pointer.button == Some(MouseButton::Middle) {
            // Linux primary selection: middle click pastes at the click point.
            if self.platform.is_linux() && !self.is_readonly() {
                let clipboard = event.clipboard();
                if let Some(text) = clipboard.read_primary() {
                    if let Some(local) = self.local_point(node, pointer.position) {
                        self.editor
                            .borrow_mut()
                            .select_at(local, SelectionMode::Simple);
                        self.invalidate(node, false);
                    }
                    let content = PasteContent {
                        text: Some(text),
                        ..PasteContent::default()
                    };
                    self.paste(event, &clipboard, content);
                }
            }
            return;
        }
        if pointer.button.is_some() && pointer.button != Some(MouseButton::Left) {
            return;
        }
        event.capture_pointer();
        self.state.borrow_mut().pointer_pressed = true;
        let Some(local) = self.local_point(node, pointer.position) else {
            return;
        };
        if pointer.modifiers.shift {
            self.state.borrow_mut().drag_mode = None;
            self.state.borrow_mut().drag_range = None;
            self.state.borrow_mut().press_collapse = None;
            let hit = self
                .editor
                .borrow()
                .layout()
                .and_then(|layout| layout.hit_test(local));
            if let Some(hit) = hit {
                // Shift+click extends the existing selection from its anchor;
                // dragging afterwards continues from the same anchor.
                let anchor = self.editor.borrow().selection().anchor;
                self.editor
                    .borrow_mut()
                    .set_selection(TextSelection::new(anchor, hit.byte_index));
                self.state.borrow_mut().drag_anchor = Some(anchor);
            }
        } else {
            let hit = self
                .editor
                .borrow()
                .layout()
                .and_then(|layout| layout.hit_test(local));
            let (mode, range) = {
                let state = self.state.borrow();
                (state.drag_mode, state.drag_range)
            };
            let selection = self.editor.borrow().selection();
            let picked = selection.normalized();
            // A press inside the range a multi-click picked continues a
            // word/line-wise drag instead of collapsing the selection.
            let keep = match (hit, mode, range) {
                (Some(hit), Some(mode), Some((os, oe)))
                    if picked.start == os
                        && picked.end == oe
                        && hit.byte_index >= os
                        && hit.byte_index <= oe =>
                {
                    Some((mode, (os, oe), hit.byte_index))
                }
                _ => None,
            };
            match keep {
                Some((mode, range, byte)) => {
                    let mut state = self.state.borrow_mut();
                    state.drag_mode = Some(mode);
                    state.drag_range = Some(range);
                    state.drag_anchor = Some(selection.anchor);
                    state.press_collapse = Some(byte);
                }
                None => {
                    self.editor
                        .borrow_mut()
                        .select_at(local, SelectionMode::Simple);
                    let focus = self.editor.borrow().selection().focus;
                    let mut state = self.state.borrow_mut();
                    state.drag_anchor = Some(focus);
                    state.drag_mode = None;
                    state.drag_range = None;
                    state.press_collapse = None;
                }
            }
        }
        self.invalidate(node, false);
        let clipboard = event.clipboard();
        self.sync_primary(&clipboard);
    }

    fn on_move(&self, event: &mut EventCtx<'_>) {
        if self.is_disabled() || !self.state.borrow().pointer_pressed {
            return;
        }
        let InputEvent::Pointer(pointer) = event.input() else {
            return;
        };
        let pointer = pointer.clone();
        let node = event.current_target();
        let (anchor, mode, range) = {
            let state = self.state.borrow();
            (state.drag_anchor, state.drag_mode, state.drag_range)
        };
        let Some(local) = self.local_point(node, pointer.position) else {
            return;
        };
        let changed = match (mode, range) {
            (Some(mode), Some((os, oe))) => {
                // Word- or line-wise extension after a multi-click: the
                // selection keeps the picked range and grows by whole words
                // or lines under the cursor, in either direction.
                let mut editor = self.editor.borrow_mut();
                editor.select_at(local, mode);
                let picked = editor.selection().normalized();
                let (anchor, focus) = if picked.start >= oe {
                    (os, picked.end.max(oe))
                } else if picked.end <= os {
                    (oe, picked.start.min(os))
                } else {
                    (os, oe)
                };
                if (anchor.min(focus), anchor.max(focus)) != (os, oe) {
                    // The drag grew the selection: no collapse on release.
                    self.state.borrow_mut().press_collapse = None;
                }
                editor.set_selection(TextSelection::new(anchor, focus));
                true
            }
            _ => {
                let Some(anchor) = anchor else {
                    return;
                };
                let hit = self
                    .editor
                    .borrow()
                    .layout()
                    .and_then(|layout| layout.hit_test(local));
                if let Some(hit) = hit {
                    self.editor
                        .borrow_mut()
                        .set_selection(TextSelection::new(anchor, hit.byte_index));
                    true
                } else {
                    false
                }
            }
        };
        if changed {
            self.invalidate(node, false);
            let clipboard = event.clipboard();
            self.sync_primary(&clipboard);
        }
    }

    fn on_release(&self, event: &mut EventCtx<'_>) {
        let collapse = self.state.borrow_mut().press_collapse.take();
        self.state.borrow_mut().pointer_pressed = false;
        self.state.borrow_mut().drag_anchor = None;
        if let Some(byte) = collapse {
            // Pressed and released inside a picked word/line without
            // dragging: place the caret at the press point. The drag mode
            // stays armed for a following press-drag inside the range.
            let node = event.current_target();
            self.editor
                .borrow_mut()
                .set_selection(TextSelection::new(byte, byte));
            self.invalidate(node, false);
        }
        let clipboard = event.clipboard();
        self.sync_primary(&clipboard);
    }

    fn on_multi_click(&self, event: &mut EventCtx<'_>, mode: SelectionMode) {
        if self.is_disabled() {
            return;
        }
        let Some(position) = event.pointer_position() else {
            return;
        };
        let node = event.current_target();
        let Some(local) = self.local_point(node, position) else {
            return;
        };
        self.editor.borrow_mut().select_at(local, mode);
        // Dragging afterwards extends the picked word or line wise.
        let picked = self.editor.borrow().selection().normalized();
        let mut state = self.state.borrow_mut();
        state.drag_mode = Some(mode);
        state.drag_range = Some((picked.start, picked.end));
        state.drag_anchor = Some(picked.start);
        drop(state);
        self.invalidate(node, false);
        let clipboard = event.clipboard();
        self.sync_primary(&clipboard);
    }

    fn on_key_down(&self, event: &mut EventCtx<'_>) {
        let InputEvent::Key(key) = event.input() else {
            return;
        };
        let key = key.clone();
        if key.state != KeyState::Pressed {
            return;
        }
        let node = event.current_target();
        // While an IME composition is active no shortcuts fire; Escape cancels.
        let composing = key.is_composing || self.editor.borrow().preedit().is_some();
        if composing {
            if key.key == Key::Named(NamedKey::Escape) {
                self.clear_preedit(node);
                event.stop_propagation();
            }
            return;
        }
        if self.is_disabled() {
            return;
        }
        if self
            .intercept
            .as_ref()
            .is_some_and(|intercept| intercept(event))
        {
            return;
        }
        let multi = self.kind == FieldKind::MultiLine;
        let act = resolve_action(
            self.platform,
            multi,
            self.submit_on_enter,
            &key.key,
            key.modifiers,
        );

        match act {
            FieldAction::Ignore => {}
            FieldAction::Move(movement, extend) => {
                self.editor.borrow_mut().move_cursor(movement, extend);
                self.invalidate(node, false);
                let clipboard = event.clipboard();
                self.sync_primary(&clipboard);
                event.prevent_default();
            }
            FieldAction::Back(granularity) => {
                if !self.is_readonly() {
                    let clipboard = event.clipboard();
                    self.edit_text(node, &clipboard, |editor| {
                        editor.delete_backward(granularity);
                    });
                }
                event.prevent_default();
            }
            FieldAction::Forward(granularity) => {
                if !self.is_readonly() {
                    let clipboard = event.clipboard();
                    self.edit_text(node, &clipboard, |editor| {
                        editor.delete_forward(granularity);
                    });
                }
                event.prevent_default();
            }
            FieldAction::SelectAll => {
                self.editor.borrow_mut().select_all();
                self.invalidate(node, false);
                let clipboard = event.clipboard();
                self.sync_primary(&clipboard);
                event.prevent_default();
            }
            FieldAction::Copy => {
                let selected = self.editor.borrow().selected_text();
                // Without a selection of its own the field leaves the shortcut
                // to selected static text.
                if !selected.is_empty() {
                    // Obscured (password) fields never copy their text.
                    if !self.editor.borrow().is_obscured() {
                        let clipboard = event.clipboard();
                        clipboard.write(&selected);
                        self.sync_primary(&clipboard);
                    }
                    event.prevent_default();
                }
            }
            FieldAction::Cut => {
                // Obscured (password) fields never cut their text.
                if !self.is_readonly() && !self.editor.borrow().is_obscured() {
                    let selected = self.editor.borrow().selected_text();
                    if !selected.is_empty() {
                        let clipboard = event.clipboard();
                        clipboard.write(&selected);
                        self.editor.borrow_mut().insert_text("");
                        self.after_edit(node, &clipboard);
                    }
                }
                event.prevent_default();
            }
            FieldAction::Paste => {
                if !self.is_readonly() {
                    let clipboard = event.clipboard();
                    // Decoding an image costs time, so only the hook pays for it.
                    let content = if self.on_paste.is_some() {
                        PasteContent::read(clipboard.as_ref())
                    } else {
                        PasteContent {
                            text: clipboard.read(),
                            ..PasteContent::default()
                        }
                    };
                    self.paste(event, &clipboard, content);
                }
                event.prevent_default();
            }
            FieldAction::Undo => {
                if !self.is_readonly() {
                    let clipboard = event.clipboard();
                    self.edit_text(node, &clipboard, |editor| editor.undo());
                }
                event.prevent_default();
            }
            FieldAction::Redo => {
                if !self.is_readonly() {
                    let clipboard = event.clipboard();
                    self.edit_text(node, &clipboard, |editor| editor.redo());
                }
                event.prevent_default();
            }
            FieldAction::Submit => {
                // A held Enter must not send a message over and over.
                let held = self.submit_on_enter && key.repeat;
                if let Some(on_submit) = self.on_submit.as_ref().filter(|_| !held) {
                    on_submit.invoke();
                }
                event.prevent_default();
            }
            FieldAction::Newline => {
                let clipboard = event.clipboard();
                self.break_group_on_pause(event.now());
                self.insert(node, &clipboard, "\n");
                event.prevent_default();
            }
        }
    }

    fn on_text_input(&self, event: &mut EventCtx<'_>) {
        if self.is_disabled() {
            return;
        }
        let input = event.input().clone();
        let node = event.current_target();
        match input {
            InputEvent::Key(key) => {
                if key.is_composing || self.editor.borrow().preedit().is_some() {
                    return;
                }
                if let Some(text) = key.text {
                    let clipboard = event.clipboard();
                    self.break_group_on_pause(event.now());
                    self.insert(node, &clipboard, &text);
                }
            }
            InputEvent::Ime(ImeEvent::Preedit { text, cursor }) => {
                if self.is_readonly() {
                    return;
                }
                if text.is_empty() {
                    self.clear_preedit(node);
                } else {
                    if self.editor.borrow().preedit().is_none() {
                        let start = self.text_selection().normalized().start;
                        self.state.borrow_mut().compose_at = start;
                    }
                    self.editor
                        .borrow_mut()
                        .set_preedit(Some(Preedit { text, cursor }));
                    self.invalidate(node, true);
                }
            }
            InputEvent::Ime(ImeEvent::Commit(text)) => {
                if self.is_readonly() {
                    return;
                }
                if self.editor.borrow().preedit().is_some() {
                    self.editor.borrow_mut().set_preedit(None);
                }
                let clipboard = event.clipboard();
                // No pause check here: the commit continues the composition's
                // undo group instead of starting a new one after a pause.
                self.insert(node, &clipboard, &text);
            }
            InputEvent::Ime(ImeEvent::DeleteSurrounding { before, after }) => {
                if self.is_readonly() {
                    return;
                }
                let clipboard = event.clipboard();
                self.edit_text(node, &clipboard, |editor| {
                    editor.delete_surrounding(before, after);
                });
            }
            InputEvent::Ime(ImeEvent::Disabled) if self.editor.borrow().preedit().is_some() => {
                self.clear_preedit(node);
            }
            _ => {}
        }
    }

    fn on_blur(&self, event: &mut EventCtx<'_>) {
        self.state.borrow_mut().pointer_pressed = false;
        self.state.borrow_mut().drag_anchor = None;
        self.clear_preedit(event.current_target());
    }
}

/// Mounts a read-only rendering when the tree has no editor factory.
fn mount_static(
    cx: &mut BuildCx<'_>,
    props: &TextFieldProps,
    role: AccessRole,
    connection: Connection,
) -> NodeId {
    let content = props
        .value
        .as_ref()
        .map(|value| value.get())
        .or_else(|| props.default_value.clone())
        .unwrap_or_default();
    let mut element = div()
        .role(role)
        .attr("tabindex", "0")
        .attr("data-disabled", {
            let disabled = props.disabled.clone();
            move || disabled.get()
        })
        .attr("aria-invalid", {
            let invalid = props.invalid.clone();
            move || if invalid.get() { "true" } else { "false" }
        })
        .attr("data-invalid", {
            let invalid = props.invalid.clone();
            move || invalid.get()
        })
        .attr("disabled", {
            let disabled = props.disabled.clone();
            move || disabled.get()
        });
    if let Some(class) = &props.class {
        element = element.class(class.clone());
    }
    if let Some(label) = &props.label {
        element = element.label(label.clone());
    }
    if let Some(test_id) = &props.test_id {
        element = element.test_id(test_id.clone());
    }
    if let Some(node_ref) = &props.node_ref {
        element = element.node_ref(node_ref.clone());
    }
    element = connection.apply(element);
    if props.password {
        return element.mount(cx);
    }
    element.child(text(content)).mount(cx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(key: NamedKey) -> Key {
        Key::Named(key)
    }

    fn character(c: &str) -> Key {
        Key::Character(String::from(c))
    }

    const CMD: Modifiers = Modifiers::new(false, false, false, true);
    const CONTROL: Modifiers = Modifiers::new(false, true, false, false);
    const OPTION: Modifiers = Modifiers::new(false, false, true, false);
    const SHIFT: Modifiers = Modifiers::new(true, false, false, false);

    #[test]
    fn macos_resolves_command_and_option_conventions() {
        let left = named(NamedKey::ArrowLeft);
        assert_eq!(
            resolve_action(TextPlatform::MacOs, false, false, &left, CMD),
            FieldAction::Move(CursorMovement::LineStart, false)
        );
        assert_eq!(
            resolve_action(TextPlatform::MacOs, false, false, &left, OPTION),
            FieldAction::Move(CursorMovement::WordLeft, false)
        );
        assert_eq!(
            resolve_action(TextPlatform::MacOs, false, false, &left, CONTROL),
            FieldAction::Move(CursorMovement::CharacterLeft, false),
            "control is not a word modifier on macOS"
        );
        assert_eq!(
            resolve_action(
                TextPlatform::MacOs,
                false,
                false,
                &left,
                Modifiers::new(true, false, false, true)
            ),
            FieldAction::Move(CursorMovement::LineStart, true),
            "shift extends the selection"
        );
        assert_eq!(
            resolve_action(TextPlatform::MacOs, false, false, &character("z"), CMD),
            FieldAction::Undo
        );
        assert_eq!(
            resolve_action(TextPlatform::MacOs, false, false, &character("z"), CONTROL),
            FieldAction::Ignore,
            "control+z is not a shortcut on macOS"
        );
        assert_eq!(
            resolve_action(
                TextPlatform::MacOs,
                false,
                false,
                &character("z"),
                Modifiers::new(true, false, false, true)
            ),
            FieldAction::Redo
        );
        assert_eq!(
            resolve_action(
                TextPlatform::MacOs,
                false,
                false,
                &named(NamedKey::Backspace),
                CMD
            ),
            FieldAction::Back(DeleteGranularity::Line)
        );
        assert_eq!(
            resolve_action(
                TextPlatform::MacOs,
                false,
                false,
                &named(NamedKey::Backspace),
                OPTION
            ),
            FieldAction::Back(DeleteGranularity::Word)
        );
    }

    #[test]
    fn linux_and_windows_resolve_control_conventions() {
        for platform in [TextPlatform::Linux, TextPlatform::Windows] {
            let left = named(NamedKey::ArrowLeft);
            assert_eq!(
                resolve_action(platform, false, false, &left, CONTROL),
                FieldAction::Move(CursorMovement::WordLeft, false)
            );
            assert_eq!(
                resolve_action(platform, false, false, &left, OPTION),
                FieldAction::Move(CursorMovement::CharacterLeft, false),
                "alt is not a word modifier off macOS"
            );
            assert_eq!(
                resolve_action(platform, false, false, &character("z"), CONTROL),
                FieldAction::Undo
            );
            assert_eq!(
                resolve_action(
                    platform,
                    false,
                    false,
                    &character("z"),
                    Modifiers::new(true, true, false, false)
                ),
                FieldAction::Redo
            );
            assert_eq!(
                resolve_action(platform, false, false, &character("y"), CONTROL),
                FieldAction::Redo
            );
            assert_eq!(
                resolve_action(platform, false, false, &character("z"), CMD),
                FieldAction::Ignore,
                "command is not a shortcut off macOS"
            );
            assert_eq!(
                resolve_action(platform, false, false, &named(NamedKey::Home), CONTROL),
                FieldAction::Move(CursorMovement::DocumentStart, false)
            );
            assert_eq!(
                resolve_action(
                    platform,
                    false,
                    false,
                    &named(NamedKey::Home),
                    Modifiers::NONE
                ),
                FieldAction::Move(CursorMovement::LineStart, false)
            );
        }
    }

    #[test]
    fn enter_submits_single_line_and_inserts_newline_in_text_areas() {
        let enter = named(NamedKey::Enter);
        assert_eq!(
            resolve_action(TextPlatform::Linux, false, false, &enter, Modifiers::NONE),
            FieldAction::Submit
        );
        assert_eq!(
            resolve_action(TextPlatform::Linux, true, false, &enter, Modifiers::NONE),
            FieldAction::Newline
        );
    }

    #[test]
    fn command_enter_submits_text_areas() {
        let enter = named(NamedKey::Enter);
        assert_eq!(
            resolve_action(TextPlatform::Linux, true, false, &enter, CONTROL),
            FieldAction::Submit
        );
        assert_eq!(
            resolve_action(TextPlatform::Windows, true, false, &enter, CONTROL),
            FieldAction::Submit
        );
        assert_eq!(
            resolve_action(TextPlatform::MacOs, true, false, &enter, CMD),
            FieldAction::Submit
        );
        assert_eq!(
            resolve_action(TextPlatform::MacOs, true, false, &enter, CONTROL),
            FieldAction::Newline,
            "Ctrl+Enter is not the macOS submit shortcut"
        );
        assert_eq!(
            resolve_action(TextPlatform::Linux, true, false, &enter, Modifiers::NONE),
            FieldAction::Newline,
            "plain Enter still inserts a newline"
        );
        assert_eq!(
            resolve_action(TextPlatform::Linux, false, false, &enter, CONTROL),
            FieldAction::Submit,
            "single-line submit is unchanged"
        );
    }

    #[test]
    fn submit_on_enter_swaps_plain_enter_and_shift_enter() {
        let enter = named(NamedKey::Enter);
        for (platform, command) in [
            (TextPlatform::MacOs, CMD),
            (TextPlatform::Linux, CONTROL),
            (TextPlatform::Windows, CONTROL),
        ] {
            let action = |mods| resolve_action(platform, true, true, &enter, mods);
            assert_eq!(action(Modifiers::NONE), FieldAction::Submit);
            assert_eq!(action(command), FieldAction::Submit);
            assert_eq!(action(SHIFT), FieldAction::Newline);
            assert_eq!(action(OPTION), FieldAction::Newline);
        }
    }

    #[test]
    fn offsets_map_between_text_and_obscured_buffer() {
        let text = "aü日";
        assert_eq!(floor_boundary(text, 2), 1);
        assert_eq!(floor_boundary(text, usize::MAX), text.len());
        assert_eq!(text_to_buffer(text, false, 2), 1);
        for (real, buffer) in [(0, 0), (1, 3), (3, 6), (6, 9)] {
            assert_eq!(text_to_buffer(text, true, real), buffer);
            assert_eq!(buffer_to_text(text, true, buffer), real);
        }
        assert_eq!(buffer_to_text(text, true, usize::MAX), text.len());
    }

    #[test]
    fn shift_extends_movement_actions() {
        let right = named(NamedKey::ArrowRight);
        assert_eq!(
            resolve_action(TextPlatform::Linux, false, false, &right, SHIFT),
            FieldAction::Move(CursorMovement::CharacterRight, true)
        );
        assert_eq!(
            resolve_action(TextPlatform::Linux, false, false, &right, Modifiers::NONE),
            FieldAction::Move(CursorMovement::CharacterRight, false)
        );
    }
}

#[cfg(test)]
mod altgr_tests {
    use super::*;

    fn named(key: NamedKey) -> Key {
        Key::Named(key)
    }

    fn character(c: &str) -> Key {
        Key::Character(String::from(c))
    }

    #[test]
    fn altgr_is_not_a_shortcut_modifier() {
        let altgr = Modifiers::new(false, true, true, false);
        assert_eq!(
            resolve_action(TextPlatform::Linux, false, false, &character("a"), altgr),
            FieldAction::Ignore,
            "ctrl+alt (AltGr) must not trigger ctrl shortcuts"
        );
        assert_eq!(
            resolve_action(
                TextPlatform::Linux,
                false,
                false,
                &named(NamedKey::ArrowLeft),
                altgr
            ),
            FieldAction::Move(CursorMovement::CharacterLeft, false),
            "ctrl+alt must not word-jump on Linux"
        );
        assert_eq!(
            resolve_action(
                TextPlatform::MacOs,
                false,
                false,
                &named(NamedKey::ArrowLeft),
                altgr
            ),
            FieldAction::Move(CursorMovement::CharacterLeft, false),
            "ctrl+alt is not option word navigation on macOS"
        );
    }
}
