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

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rui_core::access::AccessRole;
use rui_core::events::{
    Event, EventCtx, ImeEvent, InputEvent, Key, KeyState, Modifiers, MouseButton, NamedKey,
};
use rui_core::geom::Point;
use rui_core::reactive::{Callback, IntoProp, Prop, effect};
use rui_core::traits::{
    Clipboard, CursorMovement, DeleteGranularity, EditorHandle, Preedit, SelectionMode, TextEditor,
    TextSelection,
};
use rui_core::tree::{BuildCx, DirtyFlags, NodeId, TreeHandle};
use rui_core::view::{NodeRef, View, div, text};
use rui_style::Class;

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
fn resolve_action(platform: TextPlatform, multi: bool, key: &Key, mods: Modifiers) -> FieldAction {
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
        Key::Named(NamedKey::Enter) if multi => FieldAction::Newline,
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
        let props = self.props;
        let role = match kind {
            FieldKind::SingleLine => AccessRole::TextInput,
            FieldKind::MultiLine => AccessRole::MultilineTextInput,
        };
        let Some(factory) = cx.tree().editor_factory() else {
            return mount_static(cx, &props, role);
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
        let id = element.mount(cx);
        cx.tree_mut().set_editor(id, Some(editor));

        // Controlled value: external changes replace the editor text.
        if let Some(value) = &props.value {
            let value = value.clone();
            let editor = Rc::clone(&field.editor);
            let tree = field.tree.clone();
            let caret_at_end = props.caret_at_end;
            effect(move || {
                let next = value.get();
                // Never destroy a running composition; the commit re-checks
                // the prescribed value after it ends.
                if editor.borrow().preedit().is_some() {
                    return;
                }
                if next != editor.borrow().text() {
                    let mut editor = editor.borrow_mut();
                    editor.set_text(&next);
                    if caret_at_end {
                        editor.set_selection(TextSelection::new(next.len(), next.len()));
                    }
                    tree.invalidate(
                        id,
                        DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS,
                    );
                    tree.request_frame();
                }
            });
        }
        id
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
}

impl FieldCx {
    fn is_disabled(&self) -> bool {
        self.disabled.get()
    }

    fn is_readonly(&self) -> bool {
        self.readonly.get()
    }

    /// Marks the field dirty; text changes also invalidate layout.
    fn invalidate(&self, node: NodeId, text_changed: bool) {
        let flags = if text_changed {
            DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::ACCESS
        } else {
            DirtyFlags::PAINT | DirtyFlags::ACCESS
        };
        self.tree.invalidate(node, flags);
        self.tree.request_frame();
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
            on_change.call(self.editor.borrow().text().to_string());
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
        self.notify_change();
        self.sync_controlled(node);
        self.invalidate(node, true);
        self.sync_primary(clipboard);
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
        let filtered: String = if self.kind == FieldKind::SingleLine {
            text.chars().filter(|c| *c != '\n' && *c != '\r').collect()
        } else {
            text.to_string()
        };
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
                    }
                    // A primary-selection paste starts its own undo group.
                    self.editor.borrow_mut().close_undo_group();
                    self.break_group_on_pause(event.now());
                    self.insert(node, &clipboard, &text);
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
        let act = resolve_action(self.platform, multi, &key.key, key.modifiers);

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
                // Obscured (password) fields never copy their text.
                if !self.editor.borrow().is_obscured() {
                    let selected = self.editor.borrow().selected_text();
                    if !selected.is_empty() {
                        let clipboard = event.clipboard();
                        clipboard.write(&selected);
                        self.sync_primary(&clipboard);
                    }
                }
                event.prevent_default();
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
                    if let Some(text) = clipboard.read() {
                        // A paste never merges with the preceding typing group.
                        self.editor.borrow_mut().close_undo_group();
                        self.break_group_on_pause(event.now());
                        self.insert(node, &clipboard, &text);
                    }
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
                if let Some(on_submit) = &self.on_submit {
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
fn mount_static(cx: &mut BuildCx<'_>, props: &TextFieldProps, role: AccessRole) -> NodeId {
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
            resolve_action(TextPlatform::MacOs, false, &left, CMD),
            FieldAction::Move(CursorMovement::LineStart, false)
        );
        assert_eq!(
            resolve_action(TextPlatform::MacOs, false, &left, OPTION),
            FieldAction::Move(CursorMovement::WordLeft, false)
        );
        assert_eq!(
            resolve_action(TextPlatform::MacOs, false, &left, CONTROL),
            FieldAction::Move(CursorMovement::CharacterLeft, false),
            "control is not a word modifier on macOS"
        );
        assert_eq!(
            resolve_action(
                TextPlatform::MacOs,
                false,
                &left,
                Modifiers::new(true, false, false, true)
            ),
            FieldAction::Move(CursorMovement::LineStart, true),
            "shift extends the selection"
        );
        assert_eq!(
            resolve_action(TextPlatform::MacOs, false, &character("z"), CMD),
            FieldAction::Undo
        );
        assert_eq!(
            resolve_action(TextPlatform::MacOs, false, &character("z"), CONTROL),
            FieldAction::Ignore,
            "control+z is not a shortcut on macOS"
        );
        assert_eq!(
            resolve_action(
                TextPlatform::MacOs,
                false,
                &character("z"),
                Modifiers::new(true, false, false, true)
            ),
            FieldAction::Redo
        );
        assert_eq!(
            resolve_action(TextPlatform::MacOs, false, &named(NamedKey::Backspace), CMD),
            FieldAction::Back(DeleteGranularity::Line)
        );
        assert_eq!(
            resolve_action(
                TextPlatform::MacOs,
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
                resolve_action(platform, false, &left, CONTROL),
                FieldAction::Move(CursorMovement::WordLeft, false)
            );
            assert_eq!(
                resolve_action(platform, false, &left, OPTION),
                FieldAction::Move(CursorMovement::CharacterLeft, false),
                "alt is not a word modifier off macOS"
            );
            assert_eq!(
                resolve_action(platform, false, &character("z"), CONTROL),
                FieldAction::Undo
            );
            assert_eq!(
                resolve_action(
                    platform,
                    false,
                    &character("z"),
                    Modifiers::new(true, true, false, false)
                ),
                FieldAction::Redo
            );
            assert_eq!(
                resolve_action(platform, false, &character("y"), CONTROL),
                FieldAction::Redo
            );
            assert_eq!(
                resolve_action(platform, false, &character("z"), CMD),
                FieldAction::Ignore,
                "command is not a shortcut off macOS"
            );
            assert_eq!(
                resolve_action(platform, false, &named(NamedKey::Home), CONTROL),
                FieldAction::Move(CursorMovement::DocumentStart, false)
            );
            assert_eq!(
                resolve_action(platform, false, &named(NamedKey::Home), Modifiers::NONE),
                FieldAction::Move(CursorMovement::LineStart, false)
            );
        }
    }

    #[test]
    fn enter_submits_single_line_and_inserts_newline_in_text_areas() {
        let enter = named(NamedKey::Enter);
        assert_eq!(
            resolve_action(TextPlatform::Linux, false, &enter, Modifiers::NONE),
            FieldAction::Submit
        );
        assert_eq!(
            resolve_action(TextPlatform::Linux, true, &enter, Modifiers::NONE),
            FieldAction::Newline
        );
    }

    #[test]
    fn command_enter_submits_text_areas() {
        let enter = named(NamedKey::Enter);
        assert_eq!(
            resolve_action(TextPlatform::Linux, true, &enter, CONTROL),
            FieldAction::Submit
        );
        assert_eq!(
            resolve_action(TextPlatform::Windows, true, &enter, CONTROL),
            FieldAction::Submit
        );
        assert_eq!(
            resolve_action(TextPlatform::MacOs, true, &enter, CMD),
            FieldAction::Submit
        );
        assert_eq!(
            resolve_action(TextPlatform::MacOs, true, &enter, CONTROL),
            FieldAction::Newline,
            "Ctrl+Enter is not the macOS submit shortcut"
        );
        assert_eq!(
            resolve_action(TextPlatform::Linux, true, &enter, Modifiers::NONE),
            FieldAction::Newline,
            "plain Enter still inserts a newline"
        );
        assert_eq!(
            resolve_action(TextPlatform::Linux, false, &enter, CONTROL),
            FieldAction::Submit,
            "single-line submit is unchanged"
        );
    }

    #[test]
    fn shift_extends_movement_actions() {
        let right = named(NamedKey::ArrowRight);
        assert_eq!(
            resolve_action(TextPlatform::Linux, false, &right, SHIFT),
            FieldAction::Move(CursorMovement::CharacterRight, true)
        );
        assert_eq!(
            resolve_action(TextPlatform::Linux, false, &right, Modifiers::NONE),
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
            resolve_action(TextPlatform::Linux, false, &character("a"), altgr),
            FieldAction::Ignore,
            "ctrl+alt (AltGr) must not trigger ctrl shortcuts"
        );
        assert_eq!(
            resolve_action(
                TextPlatform::Linux,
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
                &named(NamedKey::ArrowLeft),
                altgr
            ),
            FieldAction::Move(CursorMovement::CharacterLeft, false),
            "ctrl+alt is not option word navigation on macOS"
        );
    }
}
