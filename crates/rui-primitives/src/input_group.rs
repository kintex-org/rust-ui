//! Input group primitive: a text field with addons that act as one control.
//!
//! - Parts: [`Root`](crate::input_group::Root) (role `group`) and
//!   [`Addon`](crate::input_group::Addon) (role `group`); the field itself is
//!   a [`TextInput`](crate::text_input::TextInput) or
//!   [`TextArea`](crate::text_area::TextArea) inside the root
//! - Pointer: a click on an addon focuses the field, except on a button or
//!   other focusable content of the addon
//! - State: the root mirrors the field as `data-focused`, `data-invalid`,
//!   `data-disabled`, and `data-multiline`
//!
//! Root and field also tell which addons are present, as
//! `data-inline-start`, `data-inline-end`, `data-block-start`, and
//! `data-block-end`, so both can adapt their layout.
//!
//! # Example
//!
//! ```rust
//! use rui_core::tree::UiTree;
//! use rui_core::view::{Children, text};
//! use rui_primitives::input_group::{Addon, AddonProps, Root, RootProps};
//! use rui_primitives::text_input::{TextInput, TextInputProps};
//!
//! let addon = AddonProps::builder()
//!     .children(Children::new().child(text("https://")))
//!     .build();
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(Root(
//!     RootProps::builder()
//!         .children(
//!             Children::new()
//!                 .child(Addon(addon))
//!                 .child(TextInput(TextInputProps::builder().label("Address").build())),
//!         )
//!         .build(),
//! ));
//! assert!(tree.node(root).is_some());
//! ```

use rui_core::access::AccessRole;
use rui_core::reactive::{
    IntoProp, Prop, Signal, on_cleanup, provide_context, signal, use_context,
};
use rui_core::view::{Children, SourceLocation, View, component};
use rui_style::Class;

use crate::field::Attributes;
use crate::shared::{PartRoot, next_id_prefix};

/// Side of the field on which an addon sits.
///
/// # Example
///
/// ```rust
/// use rui_primitives::input_group::Align;
///
/// assert_eq!(Align::default(), Align::InlineStart);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    /// Before the text, on the same line.
    #[default]
    InlineStart,
    /// Behind the text, on the same line.
    InlineEnd,
    /// Above the field, over the full width.
    BlockStart,
    /// Below the field, over the full width.
    BlockEnd,
}

impl Align {
    /// Attribute that tells root and field about an addon on this side.
    const SIDES: [(&'static str, Self); 4] = [
        ("data-inline-start", Self::InlineStart),
        ("data-inline-end", Self::InlineEnd),
        ("data-block-start", Self::BlockStart),
        ("data-block-end", Self::BlockEnd),
    ];

    fn as_str(self) -> &'static str {
        match self {
            Self::InlineStart => "inline-start",
            Self::InlineEnd => "inline-end",
            Self::BlockStart => "block-start",
            Self::BlockEnd => "block-end",
        }
    }
}

/// The text field that registered with the group.
#[derive(Clone)]
struct GroupField {
    id: String,
    multiline: bool,
    disabled: Prop<bool>,
    invalid: Prop<bool>,
}

/// Context that [`Root`] provides to its addons and its field.
#[derive(Clone, Copy)]
pub(crate) struct InputGroupContext {
    field: Signal<Option<GroupField>>,
    pub(crate) focused: Signal<bool>,
    addons: Signal<Vec<Align>>,
}

impl InputGroupContext {
    fn field_is(self, read: fn(&GroupField) -> bool) -> bool {
        self.field.get().is_some_and(|field| read(&field))
    }

    fn sides(self) -> impl Iterator<Item = (&'static str, Prop<Option<String>>)> {
        Align::SIDES.into_iter().map(move |(name, side)| {
            let present = move || self.addons.with(|addons| addons.contains(&side));
            (name, Prop::closure(move || Some(present().to_string())))
        })
    }
}

/// Registers a text field with the group around it and extends the attributes
/// of its element. The addons refer to the `id` among them, or to a new one.
pub(crate) fn connect_field(
    attributes: &mut Attributes,
    multiline: bool,
    disabled: Prop<bool>,
    invalid: Prop<bool>,
) -> Option<InputGroupContext> {
    let context = use_context::<InputGroupContext>()?;
    let known = attributes
        .iter()
        .find(|(name, _)| *name == "id")
        .and_then(|(_, id)| id.get());
    let id = known.unwrap_or_else(|| {
        let id = next_id_prefix("input-group-field");
        attributes.push(("id", Prop::Value(Some(id.clone()))));
        id
    });
    attributes.extend(context.sides());
    context.field.set(Some(GroupField {
        id: id.clone(),
        multiline,
        disabled,
        invalid,
    }));
    on_cleanup(move || {
        // A replacement may have registered before this field goes away.
        let current = context
            .field
            .with(|field| field.as_ref().is_some_and(|field| field.id == id));
        if current {
            context.field.set(None);
            context.focused.set(false);
        }
    });
    Some(context)
}

/// Props for [`Root`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::input_group::RootProps;
///
/// let _props = RootProps::builder().build();
/// ```
pub struct RootProps {
    pub(crate) label: Option<Prop<String>>,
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
/// use rui_primitives::input_group::RootProps;
///
/// let _props = RootProps::builder().build();
/// ```
#[derive(Default)]
pub struct RootPropsBuilder {
    label: Option<Prop<String>>,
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
    /// use rui_primitives::input_group::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn builder() -> RootPropsBuilder {
        RootPropsBuilder::default()
    }
}

impl RootPropsBuilder {
    /// Sets the accessible name of the group.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::input_group::RootProps;
    ///
    /// let _props = RootProps::builder().label("Name").build();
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
    /// use rui_primitives::input_group::RootProps;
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
    /// use rui_primitives::input_group::RootProps;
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
    /// use rui_primitives::input_group::RootProps;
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
    /// use rui_primitives::input_group::RootProps;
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
    /// use rui_primitives::input_group::RootProps;
    ///
    /// let _props = RootProps::builder().build();
    /// ```
    pub fn build(self) -> RootProps {
        RootProps {
            label: self.label,
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders the frame around a text field and its addons with role `group`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::input_group::{Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(RootProps::builder().build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    component(
        "InputGroup.Root",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = InputGroupContext {
                field: signal(None),
                focused: signal(false),
                addons: signal(Vec::new()),
            };
            provide_context(context);

            PartRoot::new(props.as_child)
                .class(props.class)
                .role(Some(AccessRole::Group))
                .label(props.label)
                .test_id(props.test_id)
                .attr("data-focused", move || context.focused.get())
                .attr("data-invalid", move || {
                    context.field_is(|field| field.invalid.get())
                })
                .attr("data-disabled", move || {
                    context.field_is(|field| field.disabled.get())
                })
                .attr("data-multiline", move || {
                    context.field_is(|field| field.multiline)
                })
                .attrs(context.sides())
                .finish(props.children)
        },
    )
}

/// Props for [`Addon`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::input_group::AddonProps;
///
/// let _props = AddonProps::builder().build();
/// ```
pub struct AddonProps {
    pub(crate) align: Align,
    pub(crate) class: Prop<Class>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
}

/// Builder for [`AddonProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::input_group::AddonProps;
///
/// let _props = AddonProps::builder().build();
/// ```
#[derive(Default)]
pub struct AddonPropsBuilder {
    align: Option<Align>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
}

impl AddonProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::input_group::AddonProps;
    ///
    /// let _props = AddonProps::builder().build();
    /// ```
    pub fn builder() -> AddonPropsBuilder {
        AddonPropsBuilder::default()
    }
}

impl AddonPropsBuilder {
    /// Sets the side of the field (default [`Align::InlineStart`]).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::input_group::AddonProps;
    /// use rui_primitives::input_group::Align;
    ///
    /// let _props = AddonProps::builder().align(Align::BlockEnd).build();
    /// ```
    pub fn align(mut self, align: Align) -> Self {
        self.align = Some(align);
        self
    }

    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::input_group::AddonProps;
    /// use rui_style::Class;
    ///
    /// let _props = AddonProps::builder().class(Class::EMPTY).build();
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
    /// use rui_primitives::input_group::AddonProps;
    ///
    /// let _props = AddonProps::builder().test_id("part").build();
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
    /// use rui_primitives::input_group::AddonProps;
    ///
    /// let _props = AddonProps::builder().as_child(true).build();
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
    /// use rui_primitives::input_group::AddonProps;
    ///
    /// let _props = AddonProps::builder().children(Children::new()).build();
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
    /// use rui_primitives::input_group::AddonProps;
    ///
    /// let _props = AddonProps::builder().build();
    /// ```
    pub fn build(self) -> AddonProps {
        AddonProps {
            align: self.align.unwrap_or_default(),
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
        }
    }
}

/// Renders texts, icons, or buttons next to the field.
///
/// `data-align` exposes the side, and `data-disabled` and `data-multiline`
/// mirror the field.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{Children, text};
/// use rui_primitives::input_group::{Addon, AddonProps, Align, Root, RootProps};
///
/// let addon = AddonProps::builder()
///     .align(Align::InlineEnd)
///     .children(Children::new().child(text("USD")))
///     .build();
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .children(Children::new().child(Addon(addon)))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Addon(props: AddonProps) -> impl View {
    component(
        "InputGroup.Addon",
        SourceLocation::new(file!(), line!(), column!()),
        move || {
            let context = use_context::<InputGroupContext>()
                .expect("InputGroup.Addon must be placed inside InputGroup.Root");
            let align = props.align;
            context.addons.update(|addons| addons.push(align));
            on_cleanup(move || {
                context.addons.update(|addons| {
                    if let Some(index) = addons.iter().position(|side| *side == align) {
                        addons.remove(index);
                    }
                });
            });

            PartRoot::new(props.as_child)
                .class(props.class)
                .role(Some(AccessRole::Group))
                .test_id(props.test_id)
                .attr("for", move || context.field.get().map(|field| field.id))
                .attr("data-align", align.as_str())
                .attr("data-disabled", move || {
                    context.field_is(|field| field.disabled.get())
                })
                .attr("data-multiline", move || {
                    context.field_is(|field| field.multiline)
                })
                .finish(props.children)
        },
    )
}
