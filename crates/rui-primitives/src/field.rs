//! Field primitive: connects a form control with its label, description, and
//! error.
//!
//! - Parts: [`Root`](crate::field::Root) (role `group`),
//!   [`Label`](crate::field::Label), [`Title`](crate::field::Title),
//!   [`Description`](crate::field::Description),
//!   [`Error`](crate::field::Error) (role `alert`), and for several fields
//!   [`Set`](crate::field::Set) (role `group`) with its
//!   [`Legend`](crate::field::Legend)
//! - Pointer: a click on the label focuses the control and toggles a checkbox,
//!   switch, or radio button
//! - State: `disabled` and `invalid` of the field reach the control and the
//!   label; nothing is validated here
//!
//! The first text input, text area, select, combobox, checkbox, switch, radio
//! group, or radio item inside a field becomes its control, no matter how deep
//! it is nested. Label and title name it through `aria-labelledby` unless it
//! has a `label` of its own, and description and error describe it through
//! `aria-describedby`.
//!
//! A label can also contain the field, which turns the whole field into the
//! click area of its control. The label then exposes `data-field` and the
//! `data-state` of the control, and the field exposes `data-in-label`.
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_core::view::{Children, text};
//! use rui_primitives::field::{Label, PartProps, Root, RootProps};
//! use rui_primitives::text_input::{TextInput, TextInputProps};
//!
//! let label = PartProps::builder()
//!     .children(Children::new().child(text("Email")))
//!     .build();
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(Root(
//!     RootProps::builder()
//!         .children(
//!             Children::new()
//!                 .child(Label(label))
//!                 .child(TextInput(TextInputProps::builder().build())),
//!         )
//!         .build(),
//! ));
//! assert!(tree.node(root).is_some());
//! ```

use std::sync::atomic::{AtomicU64, Ordering};

use rui_core::access::AccessRole;
use rui_core::reactive::{
    IntoProp, Prop, Signal, on_cleanup, provide_context, signal, use_context,
};
use rui_core::view::{Children, SourceLocation, View, component};
use rui_style::Class;

use crate::shared::PartRoot;

/// Attributes a part or control adds to its element.
pub(crate) type Attributes = Vec<(&'static str, Prop<Option<String>>)>;

/// The field or field set around a part or control.
#[derive(Clone)]
struct FieldScope(Option<FieldContext>);

/// Id of the label around a field, and where the field stores its context.
#[derive(Clone)]
struct OuterLabel(Option<(String, InnerField)>);

/// The field that a label contains.
type InnerField = Signal<Option<FieldContext>>;

/// State shared by the parts of one field or field set.
#[derive(Clone)]
struct FieldContext {
    /// A set has no control of its own; only its state reaches the controls.
    is_set: bool,
    disabled: Prop<bool>,
    invalid: Prop<bool>,
    controls: Signal<Vec<ControlEntry>>,
    names: Signal<Vec<NameEntry>>,
    descriptions: Signal<Vec<String>>,
    errors: Signal<Vec<String>>,
    /// Id of the label around the field.
    outer_label: Option<String>,
}

#[derive(Clone)]
struct ControlEntry {
    id: String,
    state: Option<Prop<String>>,
}

#[derive(Clone)]
struct NameEntry {
    id: String,
    /// The field inside this label, which the label then belongs to.
    inner: Option<InnerField>,
}

impl FieldContext {
    fn new(is_set: bool, disabled: Prop<bool>, invalid: Prop<bool>) -> Self {
        Self {
            is_set,
            disabled: inherit_disabled(disabled),
            invalid,
            controls: signal(Vec::new()),
            names: signal(Vec::new()),
            descriptions: signal(Vec::new()),
            errors: signal(Vec::new()),
            outer_label: None,
        }
    }

    fn control_id(&self) -> Option<String> {
        self.controls
            .with(|controls| controls.first().map(|control| control.id.clone()))
    }

    fn control_state(&self) -> Option<String> {
        let state = self
            .controls
            .with(|controls| controls.first().and_then(|control| control.state.clone()));
        state.map(|state| state.get())
    }

    fn labelled_by(&self) -> Option<String> {
        let ids: Vec<String> = self
            .names
            .get()
            .into_iter()
            .filter(|name| name.inner.is_none_or(|inner| inner.get().is_none()))
            .map(|name| name.id)
            .collect();
        join_ids(ids).or_else(|| self.outer_label.clone())
    }

    fn described_by(&self) -> Option<String> {
        let mut ids = self.descriptions.get();
        ids.extend(self.errors.get());
        join_ids(ids)
    }
}

fn join_ids(ids: Vec<String>) -> Option<String> {
    (!ids.is_empty()).then(|| ids.join(" "))
}

fn next_id(part: &str) -> String {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    format!("field-{part}-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed))
}

fn field_scope() -> Option<FieldContext> {
    use_context::<FieldScope>().and_then(|scope| scope.0)
}

/// Adds an entry until the current scope is disposed.
fn register<T: Clone + 'static>(
    list: Signal<Vec<T>>,
    entry: T,
    is_entry: fn(&T, &str) -> bool,
    id: &str,
) {
    list.update(|entries| entries.push(entry));
    let id = String::from(id);
    on_cleanup(move || list.update(|entries| entries.retain(|entry| !is_entry(entry, &id))));
}

fn register_id(list: Signal<Vec<String>>, id: &str) {
    register(list, String::from(id), |entry, id| entry == id, id);
}

fn register_name(context: &FieldContext, id: &str, inner: Option<InnerField>) {
    let entry = NameEntry {
        id: String::from(id),
        inner,
    };
    register(context.names, entry, |entry, id| entry.id == id, id);
}

fn either(own: Prop<bool>, other: Prop<bool>) -> Prop<bool> {
    Prop::closure(move || own.get() || other.get())
}

/// Combines the `disabled` prop of a control with the field or set around it.
pub(crate) fn inherit_disabled(own: Prop<bool>) -> Prop<bool> {
    match field_scope() {
        Some(context) => either(own, context.disabled),
        None => own,
    }
}

/// Combines the `invalid` prop of a control with the field around it.
pub(crate) fn inherit_invalid(own: Prop<bool>) -> Prop<bool> {
    match field_scope() {
        Some(context) => either(own, context.invalid),
        None => own,
    }
}

/// Hides the surrounding field from the controls inside the current scope.
pub(crate) fn isolate_field() {
    provide_context(FieldScope(None));
}

/// Registers a control with the field around it and returns the attributes of
/// its element. `state` is the `data-state` that a surrounding label mirrors.
pub(crate) fn connect_control(state: Option<Prop<String>>) -> Attributes {
    let Some(context) = field_scope().filter(|context| !context.is_set) else {
        return Vec::new();
    };
    let id = next_id("control");
    let entry = ControlEntry {
        id: id.clone(),
        state,
    };
    register(context.controls, entry, |entry, id| entry.id == id, &id);

    // Only the first control carries the name and the description.
    let reference = |read: fn(&FieldContext) -> Option<String>| {
        let context = context.clone();
        let id = id.clone();
        Prop::closure(move || {
            (context.control_id().as_ref() == Some(&id))
                .then(|| read(&context))
                .flatten()
        })
    };
    vec![
        ("aria-labelledby", reference(FieldContext::labelled_by)),
        ("aria-describedby", reference(FieldContext::described_by)),
        ("id", Prop::Value(Some(id))),
    ]
}

/// Returns the invalid state of the field around a control that has no
/// `invalid` prop.
pub(crate) fn invalid_attributes() -> Attributes {
    let Some(context) = field_scope().filter(|context| !context.is_set) else {
        return Vec::new();
    };
    let invalid = context.invalid;
    let value = Prop::closure(move || invalid.get().then(|| String::from("true")));
    vec![("aria-invalid", value.clone()), ("data-invalid", value)]
}

/// Props for [`Root`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::field::RootProps;
///
/// let _props = RootProps::builder().build();
/// ```
pub struct RootProps {
    pub(crate) disabled: Prop<bool>,
    pub(crate) invalid: Prop<bool>,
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
/// use rui_primitives::field::RootProps;
///
/// let _props = RootProps::builder().build();
/// ```
#[derive(Default)]
pub struct RootPropsBuilder {
    disabled: Option<Prop<bool>>,
    invalid: Option<Prop<bool>>,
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
    /// use rui_primitives::field::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn builder() -> RootPropsBuilder {
        RootPropsBuilder::default()
    }
}

impl RootPropsBuilder {
    /// Sets whether the control is disabled and the label dimmed.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::field::RootProps;
    ///
    /// let _props = RootProps::builder().disabled(true).build();
    /// ```
    pub fn disabled<M>(mut self, disabled: impl IntoProp<bool, M>) -> Self {
        self.disabled = Some(disabled.into_prop());
        self
    }

    /// Sets whether the control is invalid.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::field::RootProps;
    ///
    /// let _props = RootProps::builder().invalid(true).build();
    /// ```
    pub fn invalid<M>(mut self, invalid: impl IntoProp<bool, M>) -> Self {
        self.invalid = Some(invalid.into_prop());
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::field::RootProps;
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
    /// use rui_primitives::field::RootProps;
    ///
    /// let _props = RootProps::builder().test_id("part").build();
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
    /// use rui_primitives::field::RootProps;
    ///
    /// let _props = RootProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the part (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::field::RootProps;
    ///
    /// let _props = RootProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::field::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn build(self) -> RootProps {
        RootProps {
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            invalid: self.invalid.unwrap_or(Prop::Value(false)),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders one field with role `group`.
///
/// `data-disabled` and `data-invalid` expose the state for styling, and
/// `data-in-label` tells that a [`Label`] contains the field.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::field::{Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(RootProps::builder().invalid(true).build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    component(
        "Field.Root",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let mut context = FieldContext::new(false, props.disabled, props.invalid);
            let label = use_context::<OuterLabel>();
            let in_label = label.as_ref().is_some_and(|label| label.0.is_some());
            if let Some((id, inner)) = label.and_then(|label| label.0) {
                context.outer_label = Some(id);
                inner.set(Some(context.clone()));
                on_cleanup(move || inner.set(None));
            }
            provide_context(OuterLabel(None));
            provide_context(FieldScope(Some(context.clone())));

            PartRoot::new(props.as_child)
                .class(props.class)
                .role(Some(AccessRole::Group))
                .test_id(props.test_id)
                .attr("data-disabled", move || context.disabled.get())
                .attr("data-invalid", move || context.invalid.get())
                .attr("data-in-label", in_label)
                .finish(props.children)
        },
    )
}

/// Props for [`Label`], [`Title`], [`Description`], [`Error`], and [`Legend`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::field::PartProps;
///
/// let _props = PartProps::builder().build();
/// ```
pub struct PartProps {
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`PartProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::field::PartProps;
///
/// let _props = PartProps::builder().build();
/// ```
#[derive(Default)]
pub struct PartPropsBuilder {
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl PartProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::field::PartProps;
    ///
    /// let _props = PartProps::builder().build();
    /// ```
    pub fn builder() -> PartPropsBuilder {
        PartPropsBuilder::default()
    }
}

impl PartPropsBuilder {
    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::field::PartProps;
    /// use rui_style::Class;
    ///
    /// let _props = PartProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::field::PartProps;
    ///
    /// let _props = PartProps::builder().test_id("part").build();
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
    /// use rui_primitives::field::PartProps;
    ///
    /// let _props = PartProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the part (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::field::PartProps;
    ///
    /// let _props = PartProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::field::PartProps;
    ///
    /// let _props = PartProps::builder().build();
    /// ```
    pub fn build(self) -> PartProps {
        PartProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the label that names the control and activates it on a click.
///
/// Inside a [`Root`] it belongs to that field. Around a [`Root`] it belongs to
/// the field it contains; `data-field` is then `true`, and `data-state`
/// mirrors the checkbox, switch, or radio button inside.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{Children, text};
/// use rui_primitives::field::{Label, PartProps, Root, RootProps};
///
/// let label = Label(
///     PartProps::builder()
///         .children(Children::new().child(text("Email")))
///         .build(),
/// );
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .children(Children::new().child(label))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Label(props: PartProps) -> impl View {
    component(
        "Field.Label",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let id = next_id("label");
            let outer = field_scope().filter(|context| !context.is_set);
            let inner = signal(None::<FieldContext>);
            if let Some(context) = &outer {
                register_name(context, &id, Some(inner));
            }
            provide_context(OuterLabel(Some((id.clone(), inner))));
            let field = Prop::closure(move || inner.get().or_else(|| outer.clone()));

            PartRoot::new(props.as_child)
                .class(props.class)
                .test_id(props.test_id)
                .attr("id", id)
                .attr("for", {
                    let field = field.clone();
                    move || field.get().and_then(|field| field.control_id())
                })
                .attr("data-disabled", move || {
                    field.get().is_some_and(|field| field.disabled.get())
                })
                .attr("data-field", move || inner.get().is_some())
                .attr("data-state", move || {
                    inner.get().and_then(|field| field.control_state())
                })
                .finish(props.children)
        },
    )
}

/// Registers a text part and renders it with its id.
fn text_part(
    props: PartProps,
    part: &str,
    role: Option<AccessRole>,
    register: fn(&FieldContext, &str),
) -> impl View {
    let id = next_id(part);
    let context = field_scope();
    if let Some(context) = &context {
        register(context, &id);
    }
    PartRoot::new(props.as_child)
        .class(props.class)
        .role(role)
        .test_id(props.test_id)
        .attr("id", id)
        .attr("data-disabled", move || {
            context.as_ref().is_some_and(|field| field.disabled.get())
        })
        .finish(props.children)
}

/// Renders a text that names the control without reacting to clicks.
///
/// It fits inside a [`Label`] that contains the whole field, where the label
/// handles the click and the title keeps the name short.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{Children, text};
/// use rui_primitives::field::{PartProps, Root, RootProps, Title};
///
/// let title = Title(
///     PartProps::builder()
///         .children(Children::new().child(text("Two-factor login")))
///         .build(),
/// );
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .children(Children::new().child(title))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Title(props: PartProps) -> impl View {
    component(
        "Field.Title",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            text_part(props, "title", None, |context, id| {
                if !context.is_set {
                    register_name(context, id, None);
                }
            })
        },
    )
}

/// Renders a text that describes the control, or the [`Set`] outside a field.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{Children, text};
/// use rui_primitives::field::{Description, PartProps, Root, RootProps};
///
/// let description = Description(
///     PartProps::builder()
///         .children(Children::new().child(text("We never share it.")))
///         .build(),
/// );
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .children(Children::new().child(description))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Description(props: PartProps) -> impl View {
    component(
        "Field.Description",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            text_part(props, "description", None, |context, id| {
                register_id(context.descriptions, id);
            })
        },
    )
}

/// Renders an error with role `alert` that also describes the control.
///
/// It shows whenever it is mounted; mount it only while there is an error.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{Children, text};
/// use rui_primitives::field::{Error, PartProps, Root, RootProps};
///
/// let error = Error(
///     PartProps::builder()
///         .children(Children::new().child(text("Enter an email address.")))
///         .build(),
/// );
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .invalid(true)
///         .children(Children::new().child(error))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Error(props: PartProps) -> impl View {
    component(
        "Field.Error",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            text_part(props, "error", Some(AccessRole::Alert), |context, id| {
                register_id(context.errors, id);
            })
        },
    )
}

/// Props for [`Set`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::field::SetProps;
///
/// let _props = SetProps::builder().build();
/// ```
pub struct SetProps {
    pub(crate) disabled: Prop<bool>,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`SetProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::field::SetProps;
///
/// let _props = SetProps::builder().build();
/// ```
#[derive(Default)]
pub struct SetPropsBuilder {
    disabled: Option<Prop<bool>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl SetProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::field::SetProps;
    ///
    /// let _props = SetProps::builder().build();
    /// ```
    pub fn builder() -> SetPropsBuilder {
        SetPropsBuilder::default()
    }
}

impl SetPropsBuilder {
    /// Sets whether every control inside the set is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::field::SetProps;
    ///
    /// let _props = SetProps::builder().disabled(true).build();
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
    /// use rui_primitives::field::SetProps;
    /// use rui_style::Class;
    ///
    /// let _props = SetProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::field::SetProps;
    ///
    /// let _props = SetProps::builder().test_id("part").build();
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
    /// use rui_primitives::field::SetProps;
    ///
    /// let _props = SetProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the part (or adopted with
    /// `as_child`).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::field::SetProps;
    ///
    /// let _props = SetProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Builds the props with defaults for every unset field.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::field::SetProps;
    ///
    /// let _props = SetProps::builder().build();
    /// ```
    pub fn build(self) -> SetProps {
        SetProps {
            disabled: self.disabled.unwrap_or(Prop::Value(false)),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders a group of fields with role `group`, like an HTML `fieldset`.
///
/// Its [`Legend`] names it, and a [`Description`] outside the fields describes
/// it.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::field::{Set, SetProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Set(SetProps::builder().disabled(true).build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Set(props: SetProps) -> impl View {
    component(
        "Field.Set",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = FieldContext::new(true, props.disabled, Prop::Value(false));
            provide_context(FieldScope(Some(context.clone())));

            PartRoot::new(props.as_child)
                .class(props.class)
                .role(Some(AccessRole::Group))
                .test_id(props.test_id)
                .attr("aria-labelledby", {
                    let context = context.clone();
                    move || context.labelled_by()
                })
                .attr("aria-describedby", {
                    let context = context.clone();
                    move || context.described_by()
                })
                .attr("data-disabled", move || context.disabled.get())
                .finish(props.children)
        },
    )
}

/// Renders the text that names a [`Set`].
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{Children, text};
/// use rui_primitives::field::{Legend, PartProps, Set, SetProps};
///
/// let legend = Legend(
///     PartProps::builder()
///         .children(Children::new().child(text("Address")))
///         .build(),
/// );
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Set(
///     SetProps::builder()
///         .children(Children::new().child(legend))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Legend(props: PartProps) -> impl View {
    component(
        "Field.Legend",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            text_part(props, "legend", None, |context, id| {
                if context.is_set {
                    register_name(context, id, None);
                }
            })
        },
    )
}
