//! TextArea primitive: a multi-line text field.
//!
//! - Role: `textbox` (multi-line, [`AccessRole::MultilineTextInput`](rui_core::access::AccessRole::MultilineTextInput))
//! - Keyboard: like [`TextInput`](crate::text_input), plus Up/Down line
//!   navigation, Enter inserting a newline, and Ctrl+Enter (Cmd+Enter on macOS)
//!   firing `on_submit`
//! - IME: preedit with underline, commit, cancel; no shortcuts while composing
//! - Auto height: the field grows with its content unless a class fixes the
//!   height, in which case it scrolls to keep the caret visible
//!
//! The field renders and edits through a [`TextEditor`](rui_core::traits::TextEditor)
//! created from the tree's editor factory. Without a factory the field
//! degrades to a static read-only rendering of its value; password fields mount
//! without a text child.
//!
//! The primitive is a component: `view!` expands `<TextArea … />` to
//! [`TextAreaProps::builder()`](crate::text_area::TextAreaProps::builder)
//! and calls [`TextArea`](crate::text_area::TextArea) with the built props.

use rui_core::reactive::{IntoCallback, IntoProp};
use rui_core::view::{NodeRef, SourceLocation, View, component_def};
use rui_style::Class;

use crate::text_field::{FieldKind, FieldMount, TextField};

pub use crate::text_field::TextPlatform;

/// Props for the [`TextArea`] component.
///
/// # Example
///
/// ```rust
/// use rui_primitives::text_area::TextAreaProps;
///
/// let props = TextAreaProps::builder()
///     .placeholder("Description")
///     .default_value("Line one\nLine two")
///     .build();
/// ```
pub struct TextAreaProps {
    field: TextField,
}

impl TextAreaProps {
    /// Starts building [`TextAreaProps`].
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_area::TextAreaProps;
    ///
    /// let props = TextAreaProps::builder().build();
    /// ```
    pub fn builder() -> TextAreaPropsBuilder {
        TextAreaPropsBuilder {
            field: TextField::new(),
        }
    }
}

/// Builder for [`TextAreaProps`], returned by [`TextAreaProps::builder()`].
pub struct TextAreaPropsBuilder {
    field: TextField,
}

impl TextAreaPropsBuilder {
    /// Binds a controlled value; external changes replace the editor text.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_primitives::text_area::TextAreaProps;
    ///
    /// let value = signal(String::from("hi"));
    /// let props = TextAreaProps::builder().value(value).build();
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
    /// use rui_primitives::text_area::TextAreaProps;
    ///
    /// let props = TextAreaProps::builder().default_value("hello").build();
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
    /// use rui_primitives::text_area::TextAreaProps;
    ///
    /// let props = TextAreaProps::builder()
    ///     .placeholder("Description")
    ///     .build();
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
    /// use rui_primitives::text_area::TextAreaProps;
    ///
    /// let props = TextAreaProps::builder().disabled(true).build();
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
    /// use rui_primitives::text_area::TextAreaProps;
    ///
    /// let props = TextAreaProps::builder().invalid(true).build();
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
    /// use rui_primitives::text_area::TextAreaProps;
    ///
    /// let props = TextAreaProps::builder().readonly(true).build();
    /// ```
    pub fn readonly<M>(mut self, readonly: impl IntoProp<bool, M>) -> Self {
        self.field = self.field.readonly(readonly);
        self
    }

    /// Limits the text length in characters without splitting grapheme
    /// clusters.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_area::TextAreaProps;
    ///
    /// let props = TextAreaProps::builder().max_length(500).build();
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
    /// use rui_primitives::text_area::TextAreaProps;
    ///
    /// let props = TextAreaProps::builder()
    ///     .on_change(|text: String| {
    ///         assert!(!text.is_empty());
    ///     })
    ///     .build();
    /// ```
    pub fn on_change<M>(mut self, callback: impl IntoCallback<String, M>) -> Self {
        self.field = self.field.on_change(callback);
        self
    }

    /// Sets the callback fired when Ctrl+Enter (Cmd+Enter on macOS) submits the
    /// field.
    ///
    /// Plain Enter inserts a newline without firing `on_submit`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_area::TextAreaProps;
    ///
    /// let props = TextAreaProps::builder().on_submit(|| {}).build();
    /// ```
    pub fn on_submit<M>(mut self, callback: impl IntoCallback<(), M>) -> Self {
        self.field = self.field.on_submit(callback);
        self
    }

    /// Overrides the platform conventions used for shortcuts.
    ///
    /// The default follows the compile target; tests set it explicitly.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_area::{TextAreaProps, TextPlatform};
    ///
    /// let props = TextAreaProps::builder()
    ///     .platform(TextPlatform::Windows)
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
    /// use rui_primitives::text_area::TextAreaProps;
    /// use rui_style::Class;
    ///
    /// let props = TextAreaProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::text_area::TextAreaProps;
    ///
    /// let props = TextAreaProps::builder().label("Description").build();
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
    /// use rui_primitives::text_area::TextAreaProps;
    ///
    /// let props = TextAreaProps::builder().test_id("description").build();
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
    /// use rui_primitives::text_area::TextAreaProps;
    ///
    /// let props = TextAreaProps::builder()
    ///     .node_ref(NodeRef::new())
    ///     .build();
    /// ```
    pub fn node_ref(mut self, node_ref: NodeRef) -> Self {
        self.field = self.field.node_ref(node_ref);
        self
    }

    /// Builds the [`TextAreaProps`].
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::text_area::TextAreaProps;
    ///
    /// let props = TextAreaProps::builder().build();
    /// ```
    pub fn build(self) -> TextAreaProps {
        TextAreaProps { field: self.field }
    }
}

/// Multi-line text field with cursor, selection, undo, and IME support.
///
/// The component mounts inside its own scope, so effects created while
/// mounting (the controlled-value sync) are disposed with the field node.
/// `view!` calls this function with the props built from the tag attributes.
///
/// # Example
///
/// ```rust
/// use rui_primitives::text_area::{TextArea, TextAreaProps};
///
/// let field = TextArea(TextAreaProps::builder().placeholder("Description").build());
/// ```
#[allow(non_snake_case)]
pub fn TextArea(props: TextAreaProps) -> impl View {
    component_def(
        "TextArea",
        SourceLocation::new(file!(), line!(), column!()),
        move || FieldMount {
            field: props.field,
            kind: FieldKind::MultiLine,
        },
    )
}
