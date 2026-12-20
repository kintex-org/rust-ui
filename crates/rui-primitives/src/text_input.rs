//! TextInput primitive: a single-line text field.
//!
//! - Role: `textbox` (single line, [`AccessRole::TextInput`](rui_core::access::AccessRole::TextInput))
//! - Keyboard: cursor and selection by mouse and keyboard, double- and
//!   triple-click, word/line/document navigation after platform conventions,
//!   undo/redo with typing groups, cut/copy/paste
//! - IME: preedit with underline, commit, cancel; no shortcuts while composing
//! - Clipboard including primary selection on Linux
//!
//! The field renders and edits through a [`TextEditor`](rui_core::traits::TextEditor)
//! created from the tree's editor factory, which [`rui::app::App`](https://docs.rs/rui)
//! and `rui_test::HeadlessApp` install automatically. Without a factory the
//! field degrades to a static read-only rendering of its value; password fields
//! mount without a text child.
//!
//! The primitive is a component: `view!` expands `<TextInput … />` to
//! [`TextInputProps::builder()`](crate::text_input::TextInputProps::builder)
//! and calls [`TextInput`](crate::text_input::TextInput) with the built props.

use rui_core::events::EventCtx;
use rui_core::reactive::{IntoCallback, IntoProp};
use rui_core::view::{NodeRef, SourceLocation, View, component_def};
use rui_style::Class;

use crate::text_field::{FieldKind, FieldMount, TextField};

pub use crate::text_field::{PasteContent, TextFieldHandle, TextPlatform};

/// Props for the [`TextInput`] component.
///
/// # Example
///
/// ```rust
/// use rui_primitives::text_input::TextInputProps;
///
/// let props = TextInputProps::builder()
///     .placeholder("Email")
///     .max_length(254)
///     .test_id("email")
///     .build();
/// ```
pub struct TextInputProps {
    field: TextField,
}

impl TextInputProps {
    /// Starts building [`TextInputProps`].
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextInputProps;
    ///
    /// let props = TextInputProps::builder().build();
    /// ```
    pub fn builder() -> TextInputPropsBuilder {
        TextInputPropsBuilder {
            field: TextField::new(),
        }
    }
}

/// Builder for [`TextInputProps`], returned by [`TextInputProps::builder()`].
pub struct TextInputPropsBuilder {
    field: TextField,
}

impl TextInputPropsBuilder {
    /// Binds a controlled value; external changes replace the editor text.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::text_input::TextInputProps;
    ///
    /// let value = signal(String::from("hi"));
    /// let props = TextInputProps::builder().value(value).build();
    /// ```
    pub fn value<M>(mut self, value: impl IntoProp<String, M>) -> Self {
        self.field = self.field.value(value);
        self
    }

    /// Sets the initial value of an uncontrolled field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextInputProps;
    ///
    /// let props = TextInputProps::builder().default_value("hello").build();
    /// ```
    pub fn default_value(mut self, value: impl Into<String>) -> Self {
        self.field = self.field.default_value(value);
        self
    }

    /// Sets the placeholder shown while the field is empty.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextInputProps;
    ///
    /// let props = TextInputProps::builder().placeholder("Name").build();
    /// ```
    pub fn placeholder<M>(mut self, placeholder: impl IntoProp<String, M>) -> Self {
        self.field = self.field.placeholder(placeholder);
        self
    }

    /// Sets whether the field is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextInputProps;
    ///
    /// let props = TextInputProps::builder().disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.field = self.field.disabled(disabled);
        self
    }

    /// Marks the field as invalid for assistive technology and styling.
    ///
    /// Sets `aria-invalid` and `data-invalid` on the rendered field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextInputProps;
    ///
    /// let props = TextInputProps::builder().invalid(true).build();
    /// ```
    pub fn invalid<M>(mut self, invalid: impl IntoProp<bool, M>) -> Self {
        self.field = self.field.invalid(invalid);
        self
    }

    /// Sets whether the field is read-only (focusable, not editable).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextInputProps;
    ///
    /// let props = TextInputProps::builder().readonly(true).build();
    /// ```
    pub fn readonly<M>(mut self, readonly: impl IntoProp<bool, M>) -> Self {
        self.field = self.field.readonly(readonly);
        self
    }

    /// Sets whether the field obscures its text like a password field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextInputProps;
    ///
    /// let props = TextInputProps::builder().password(true).build();
    /// ```
    pub fn password(mut self, password: bool) -> Self {
        self.field = self.field.password(password);
        self
    }

    /// Limits the text length in characters without splitting grapheme
    /// clusters.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextInputProps;
    ///
    /// let props = TextInputProps::builder().max_length(32).build();
    /// ```
    pub fn max_length(mut self, max_length: usize) -> Self {
        self.field = self.field.max_length(max_length);
        self
    }

    /// Sets the callback fired with the new text after every change.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextInputProps;
    ///
    /// let props = TextInputProps::builder()
    ///     .on_change(|text: String| {
    ///         assert!(!text.is_empty());
    ///     })
    ///     .build();
    /// ```
    pub fn on_change<M>(mut self, callback: impl IntoCallback<String, M>) -> Self {
        self.field = self.field.on_change(callback);
        self
    }

    /// Sets the callback fired when Enter submits the field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextInputProps;
    ///
    /// let props = TextInputProps::builder().on_submit(|| {}).build();
    /// ```
    pub fn on_submit<M>(mut self, callback: impl IntoCallback<(), M>) -> Self {
        self.field = self.field.on_submit(callback);
        self
    }

    /// Sets a handler that sees every key press before the field.
    ///
    /// Return true when the handler used the key; the field and the default
    /// action of the key are then skipped. The handler does not run while an
    /// IME composes text or while the field is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{InputEvent, Key, NamedKey};
    /// use rui_primitives::text_input::TextInputProps;
    ///
    /// let props = TextInputProps::builder()
    ///     .on_key(|cx| {
    ///         matches!(cx.input(), InputEvent::Key(key)
    ///             if key.key == Key::Named(NamedKey::Escape))
    ///     })
    ///     .build();
    /// ```
    pub fn on_key(mut self, handler: impl Fn(&mut EventCtx<'_>) -> bool + 'static) -> Self {
        self.field = self.field.on_key(handler);
        self
    }

    /// Sets a handler that sees pasted text, images, and files first.
    ///
    /// Return true when the handler used the content; the field then inserts
    /// nothing. Without a handler, or when it returns false, the field inserts
    /// the text. The handler does not run in a read-only or disabled field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::{PasteContent, TextInputProps};
    ///
    /// let props = TextInputProps::builder()
    ///     .on_paste(|content: &PasteContent| content.image.is_some())
    ///     .build();
    /// ```
    pub fn on_paste(mut self, handler: impl Fn(&PasteContent) -> bool + 'static) -> Self {
        self.field = self.field.on_paste(handler);
        self
    }

    /// Binds a [`TextFieldHandle`] that reads and edits the mounted field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::{TextInputProps, TextFieldHandle};
    ///
    /// let handle = TextFieldHandle::new();
    /// let props = TextInputProps::builder().handle(handle.clone()).build();
    /// ```
    pub fn handle(mut self, handle: TextFieldHandle) -> Self {
        self.field = self.field.handle(handle);
        self
    }

    /// Overrides the platform conventions used for shortcuts.
    ///
    /// The default follows the compile target; tests set it explicitly.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::{TextInputProps, TextPlatform};
    ///
    /// let props = TextInputProps::builder()
    ///     .platform(TextPlatform::MacOs)
    ///     .build();
    /// ```
    pub fn platform(mut self, platform: TextPlatform) -> Self {
        self.field = self.field.platform(platform);
        self
    }

    /// Appends a class binding for styling.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextInputProps;
    /// use rui_style::Class;
    ///
    /// let props = TextInputProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.field = self.field.class(class);
        self
    }

    /// Sets the accessible label.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextInputProps;
    ///
    /// let props = TextInputProps::builder().label("Email").build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.field = self.field.label(label);
        self
    }

    /// Sets the test identifier used by inspection and tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextInputProps;
    ///
    /// let props = TextInputProps::builder().test_id("email").build();
    /// ```
    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        self.field = self.field.test_id(test_id);
        self
    }

    /// Binds a node reference to the field's root element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::NodeRef;
    /// use rui_primitives::text_input::TextInputProps;
    ///
    /// let props = TextInputProps::builder()
    ///     .node_ref(NodeRef::new())
    ///     .build();
    /// ```
    pub fn node_ref(mut self, node_ref: NodeRef) -> Self {
        self.field = self.field.node_ref(node_ref);
        self
    }

    /// Builds the [`TextInputProps`].
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_input::TextInputProps;
    ///
    /// let props = TextInputProps::builder().build();
    /// ```
    pub fn build(self) -> TextInputProps {
        TextInputProps { field: self.field }
    }
}

/// Single-line text field with cursor, selection, undo, and IME support.
///
/// The component mounts inside its own scope, so effects created while
/// mounting (the controlled-value sync) are disposed with the field node.
/// `view!` calls this function with the props built from the tag attributes.
///
/// # Example
///
/// ```rust
/// use rui_primitives::text_input::{TextInput, TextInputProps};
///
/// let field = TextInput(TextInputProps::builder().placeholder("Email").build());
/// ```
#[allow(non_snake_case)]
pub fn TextInput(props: TextInputProps) -> impl View {
    component_def(
        "TextInput",
        SourceLocation::new(file!(), line!(), column!()),
        move || FieldMount {
            field: props.field,
            kind: FieldKind::SingleLine,
        },
    )
}
