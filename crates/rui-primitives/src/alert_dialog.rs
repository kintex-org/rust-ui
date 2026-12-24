//! AlertDialog primitive.
//!
//! - Parts: [`Root`](crate::alert_dialog::Root) (state),
//!   [`Trigger`](crate::alert_dialog::Trigger),
//!   [`Overlay`](crate::alert_dialog::Overlay) (backdrop),
//!   [`Content`](crate::alert_dialog::Content) (role `alertdialog`),
//!   [`Title`](crate::alert_dialog::Title),
//!   [`Description`](crate::alert_dialog::Description),
//!   [`Cancel`](crate::alert_dialog::Cancel), and
//!   [`Action`](crate::alert_dialog::Action)
//! - Keyboard: Escape closes, focus stays inside while open and starts on
//!   [`Cancel`](crate::alert_dialog::Cancel); closing returns focus to the
//!   trigger
//! - Modal with scroll lock; a pointer press beside the content does **not**
//!   close the dialog, so the user has to choose an action
//! - State: controlled via `open` or uncontrolled via `default_open`;
//!   `data-state` is `open` or `closed`
//!
//! AlertDialog shares the part props and the layer machinery of
//! [`dialog`](crate::dialog); the props are re-exported here, so only the
//! function names differ. Content mounts through a factory for the same
//! reason as in `dialog`.
//!
//! # Example
//!
//! ```rust
//! use rui_core::reactive::signal;
//! use rui_core::tree::UiTree;
//! use rui_core::view::Children;
//! use rui_primitives::alert_dialog::{
//!     Action, ActionProps, Cancel, CancelProps, Content, ContentProps, Root, RootProps, Title,
//!     TitleProps, Trigger, TriggerProps,
//! };
//!
//! let open = signal(false);
//! let view = Root(
//!     RootProps::builder()
//!         .open(open)
//!         .children(
//!             Children::new()
//!                 .child(Trigger(TriggerProps::builder().label("Delete").build()))
//!                 .child(Content(
//!                     ContentProps::builder()
//!                         .content(|| {
//!                             Children::new()
//!                                 .child(Title(TitleProps::builder().build()))
//!                                 .child(Cancel(CancelProps::builder().label("Cancel").build()))
//!                                 .child(Action(ActionProps::builder().label("Delete").build()))
//!                         })
//!                         .build(),
//!                 )),
//!         )
//!         .build(),
//! );
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(view);
//! assert!(tree.node(root).is_some());
//! ```

use rui_core::reactive::{Callback, IntoCallback, IntoProp, Prop};
use rui_core::view::{Children, View};
use rui_style::Class;

pub use crate::dialog::CloseProps as CancelProps;
pub use crate::dialog::{
    ContentProps, DescriptionProps, OverlayProps, RootProps, TitleProps, TriggerProps,
};
use crate::dialog::{
    ContentSpec, Kind, LayerSpec, PartSpec, RootSpec, alert_button, content, description, overlay,
    root, title, trigger,
};

/// Props for [`Action`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::alert_dialog::ActionProps;
///
/// let _props = ActionProps::builder().label("Delete").build();
/// ```
pub struct ActionProps {
    pub(crate) class: Prop<Class>,
    pub(crate) label: Option<Prop<String>>,
    pub(crate) test_id: Option<String>,
    pub(crate) as_child: bool,
    pub(crate) children: Children,
    pub(crate) on_action: Callback<()>,
}

/// Builder for [`ActionProps`].
///
/// # Example
///
/// ```rust
/// use rui_primitives::alert_dialog::ActionProps;
///
/// let _builder = ActionProps::builder();
/// ```
#[derive(Default)]
pub struct ActionPropsBuilder {
    class: Option<Prop<Class>>,
    label: Option<Prop<String>>,
    test_id: Option<String>,
    as_child: bool,
    children: Option<Children>,
    on_action: Option<Callback<()>>,
}

impl ActionProps {
    /// Creates a builder with all props unset.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::alert_dialog::ActionProps;
    ///
    /// let _props = ActionProps::builder().build();
    /// ```
    pub fn builder() -> ActionPropsBuilder {
        ActionPropsBuilder::default()
    }
}

impl ActionPropsBuilder {
    /// Sets the class binding forwarded to the rendered element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::alert_dialog::ActionProps;
    /// use rui_style::Class;
    ///
    /// let _props = ActionProps::builder().class(Class::EMPTY).build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets the accessible name of the action button.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::alert_dialog::ActionProps;
    ///
    /// let _props = ActionProps::builder().label("Delete project").build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Sets the test identifier used by inspection and tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::alert_dialog::ActionProps;
    ///
    /// let _props = ActionProps::builder().test_id("confirm").build();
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
    /// use rui_primitives::alert_dialog::ActionProps;
    ///
    /// let _props = ActionProps::builder().as_child(true).build();
    /// ```
    pub fn as_child(mut self, as_child: bool) -> Self {
        self.as_child = as_child;
        self
    }

    /// Sets the children rendered inside the action button.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::view::Children;
    /// use rui_primitives::alert_dialog::ActionProps;
    ///
    /// let _props = ActionProps::builder().children(Children::new()).build();
    /// ```
    pub fn children(mut self, children: Children) -> Self {
        self.children = Some(children);
        self
    }

    /// Sets the callback that runs before the dialog closes.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::alert_dialog::ActionProps;
    ///
    /// let _props = ActionProps::builder().on_action(|| {}).build();
    /// ```
    pub fn on_action<M>(mut self, on_action: impl IntoCallback<(), M>) -> Self {
        self.on_action = Some(on_action.into_callback());
        self
    }

    /// Builds the props.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_primitives::alert_dialog::ActionProps;
    ///
    /// let _props = ActionProps::builder().build();
    /// ```
    pub fn build(self) -> ActionProps {
        ActionProps {
            class: self.class.unwrap_or(Prop::Value(Class::EMPTY)),
            label: self.label,
            test_id: self.test_id,
            as_child: self.as_child,
            children: self.children.unwrap_or_default(),
            on_action: self.on_action.unwrap_or_else(|| Callback::new(|_| {})),
        }
    }
}

/// Marks the alert dialog root and provides its context.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_primitives::alert_dialog::{Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(RootProps::builder().default_open(true).build()));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Root(props: RootProps) -> impl View {
    root(RootSpec {
        open: props.open,
        default_open: props.default_open,
        on_open_change: props.on_open_change,
        kind: Kind::AlertDialog,
        class: props.class,
        test_id: props.test_id,
        as_child: props.as_child,
        children: props.children,
    })
}

/// Renders the trigger with role `button` and `aria-haspopup="alertdialog"`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::alert_dialog::{Root, RootProps, Trigger, TriggerProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .children(Children::new().child(Trigger(
///             TriggerProps::builder().label("Delete").build(),
///         )))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Trigger(props: TriggerProps) -> impl View {
    trigger(
        "AlertDialog.Trigger",
        PartSpec {
            class: props.class,
            label: props.label,
            test_id: props.test_id,
            as_child: props.as_child,
            children: props.children,
        },
    )
}

/// Renders the backdrop on its own overlay layer below the content.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::alert_dialog::{Overlay, OverlayProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .default_open(true)
///         .children(Children::new().child(Overlay(OverlayProps::builder().build())))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Overlay(props: OverlayProps) -> impl View {
    overlay(
        "AlertDialog.Overlay",
        LayerSpec {
            class: props.class,
            test_id: props.test_id,
        },
    )
}

/// Renders the modal content with role `alertdialog`.
///
/// Escape closes, a pointer press beside the content does not. Focus starts on
/// [`Cancel`].
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::{Children, div};
/// use rui_primitives::alert_dialog::{Content, ContentProps, Root, RootProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .default_open(true)
///         .children(Children::new().child(Content(
///             ContentProps::builder().content(|| div()).build(),
///         )))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Content(props: ContentProps) -> impl View {
    content(
        "AlertDialog.Content",
        ContentSpec {
            class: props.class,
            test_id: props.test_id,
            content: props.content,
        },
    )
}

/// Renders the alert dialog title, referenced by `aria-labelledby`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::alert_dialog::{Content, ContentProps, Root, RootProps, Title, TitleProps};
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .default_open(true)
///         .children(Children::new().child(Content(
///             ContentProps::builder()
///                 .content(|| Title(TitleProps::builder().label("Delete?").build()))
///                 .build(),
///         )))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Title(props: TitleProps) -> impl View {
    title(
        "AlertDialog.Title",
        PartSpec {
            class: props.class,
            label: props.label,
            test_id: props.test_id,
            as_child: props.as_child,
            children: props.children,
        },
    )
}

/// Renders the alert dialog description, referenced by `aria-describedby`.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::alert_dialog::{
///     Content, ContentProps, Description, DescriptionProps, Root, RootProps,
/// };
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .default_open(true)
///         .children(Children::new().child(Content(
///             ContentProps::builder()
///                 .content(|| Description(DescriptionProps::builder().label("Details").build()))
///                 .build(),
///         )))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Description(props: DescriptionProps) -> impl View {
    description(
        "AlertDialog.Description",
        PartSpec {
            class: props.class,
            label: props.label,
            test_id: props.test_id,
            as_child: props.as_child,
            children: props.children,
        },
    )
}

/// Renders the cancel button; it takes the initial focus and closes the
/// dialog.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::alert_dialog::{
///     Cancel, CancelProps, Content, ContentProps, Root, RootProps,
/// };
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .default_open(true)
///         .children(Children::new().child(Content(
///             ContentProps::builder()
///                 .content(|| Cancel(CancelProps::builder().label("Cancel").build()))
///                 .build(),
///         )))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Cancel(props: CancelProps) -> impl View {
    alert_button(
        PartSpec {
            class: props.class,
            label: props.label,
            test_id: props.test_id,
            as_child: props.as_child,
            children: props.children,
        },
        "AlertDialog.Cancel",
        Callback::new(|_| {}),
        true,
    )
}

/// Renders the action button; it runs `on_action` and closes the dialog.
///
/// # Example
///
/// ```rust
/// use rui_core::tree::UiTree;
/// use rui_core::view::Children;
/// use rui_primitives::alert_dialog::{
///     Action, ActionProps, Content, ContentProps, Root, RootProps,
/// };
///
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(Root(
///     RootProps::builder()
///         .default_open(true)
///         .children(Children::new().child(Content(
///             ContentProps::builder()
///                 .content(|| Action(ActionProps::builder().label("Delete").build()))
///                 .build(),
///         )))
///         .build(),
/// ));
/// assert!(tree.node(root).is_some());
/// ```
#[allow(non_snake_case)]
pub fn Action(props: ActionProps) -> impl View {
    alert_button(
        PartSpec {
            class: props.class,
            label: props.label,
            test_id: props.test_id,
            as_child: props.as_child,
            children: props.children,
        },
        "AlertDialog.Action",
        props.on_action,
        false,
    )
}
