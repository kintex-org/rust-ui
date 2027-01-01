//! Hot-reload integration for applications.
//!
//! The `hot-reload` feature of the `rui` facade wires the template diff from
//! `rui-template` to the patch types of `rui_core::hot_patch`. Without the
//! feature the module only reports [`enabled`](crate::hot_reload::enabled), and
//! nothing of `rui-template` (including `syn`) is built.
//!
//! File watching and the dev-server session live in `cargo rui dev`; the
//! loopback transport that delivers source updates to the running app is the
//! `dev` submodule (feature `hot-reload` and environment variables required). A
//! transport hands [`HotPatch`](rui_core::hot_patch::HotPatch) values to
//! [`UiTree::apply_hot_patches`] or a whole [`HotOverrides`](rui_core::hot_patch::HotOverrides) table to
//! [`UiTree::set_hot_overrides`].

use std::task::Waker;

use rui_core::tree::UiTree;

/// Whether the `hot-reload` feature was enabled when building `rui`.
///
/// # Example
///
/// ```rust
/// use rui::hot_reload::FEATURE_ENABLED;
///
/// assert_eq!(FEATURE_ENABLED, cfg!(feature = "hot-reload"));
/// ```
pub const FEATURE_ENABLED: bool = cfg!(feature = "hot-reload");

/// Returns whether hot-reload support is compiled into this build.
///
/// # Example
///
/// ```rust
/// use rui::hot_reload::enabled;
///
/// assert_eq!(enabled(), cfg!(feature = "hot-reload"));
/// ```
pub fn enabled() -> bool {
    FEATURE_ENABLED
}

#[cfg(feature = "hot-reload")]
pub use self::template::{HotUpdate, convert_patch, patches_for, update_from_diff};

/// Loopback transport that receives source updates from `cargo rui dev`.
///
/// Only compiled with the `hot-reload` feature; the listener itself is active
/// only when the environment variables [`dev::ENV_ADDR`] and
/// [`dev::ENV_TOKEN`] are set.
#[cfg(feature = "hot-reload")]
pub mod dev;

/// Internal hook that wires the dev listener into [`crate::app::App::run`].
///
/// Without the `hot-reload` feature, or when the environment variables are
/// unset, the hook is inert and costs nothing.
pub(crate) struct DevHook {
    #[cfg(feature = "hot-reload")]
    listener: Option<dev::DevListener>,
}

impl DevHook {
    /// Creates the hook from the process environment.
    pub(crate) fn from_env() -> Self {
        #[cfg(feature = "hot-reload")]
        {
            Self {
                listener: dev::DevListener::from_env(),
            }
        }
        #[cfg(not(feature = "hot-reload"))]
        {
            Self {}
        }
    }

    /// Starts the listener with the platform waker when one is configured.
    pub(crate) fn start(&self, waker: Waker) {
        #[cfg(feature = "hot-reload")]
        if let Some(listener) = &self.listener
            && let Err(error) = listener.start(waker)
        {
            eprintln!("rust-ui: hot reload listener failed: {error}");
        }
        #[cfg(not(feature = "hot-reload"))]
        let _ = waker;
    }

    /// Applies queued updates to `tree` on the UI thread.
    pub(crate) fn poll(&self, tree: &mut UiTree) {
        #[cfg(feature = "hot-reload")]
        if let Some(listener) = &self.listener {
            listener.poll(tree);
        }
        #[cfg(not(feature = "hot-reload"))]
        let _ = tree;
    }
}

#[cfg(feature = "hot-reload")]
mod template {
    use rui_core::hot_patch::{
        HotApplyReport, HotAttrValue, HotChildAddress, HotChildList, HotClassMacro, HotLocation,
        HotParent, HotPatch, HotStaticAttr, HotStaticChild, HotStaticElement,
    };
    use rui_core::tree::UiTree;
    use rui_template::{
        ChildAddress, ChildList, ClassMacroKind, DiffOutcome, ParentAnchor, Patch, SourcePosition,
        StaticAttrValue, StaticElementSpec,
    };

    /// A source change that can be applied to a running tree.
    ///
    /// Mirrors the diff outcome of `rui-template` with the plain patch types of
    /// [`rui_core::hot_patch`], so an application never touches `rui-template`
    /// types and a transport can carry the patches as data.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::hot_reload::HotUpdate;
    ///
    /// let update = HotUpdate::Unchanged;
    /// assert!(update.patches().is_empty());
    /// assert!(!update.requires_rebuild());
    /// ```
    #[derive(Clone, Debug, PartialEq)]
    pub enum HotUpdate {
        /// No semantic change; formatting, comments, and moved lines differ only.
        Unchanged,
        /// All changes are covered by patches.
        Patches(Vec<HotPatch>),
        /// A rebuild is required; `patches` still describe changes that work on
        /// their own.
        RebuildRequired {
            /// Why the running build has to be replaced.
            reason: String,
            /// Baseline position of the offending change.
            location: HotLocation,
            /// Patches that are valid in isolation.
            patches: Vec<HotPatch>,
        },
        /// The baseline or the edited file has a syntax error.
        SyntaxError {
            /// Parser message, including a `RUI` code where one exists.
            message: String,
            /// Position of the syntax error, if the parser could attribute one.
            location: Option<HotLocation>,
        },
    }

    impl HotUpdate {
        /// Returns the patches this update carries.
        ///
        /// # Example
        ///
        /// ```rust
        /// use rui::hot_reload::{HotUpdate, patches_for};
        ///
        /// let baseline = "fn app() { let _ = view! { <div class=\"flex\" /> }; }";
        /// let current = "fn app() { let _ = view! { <div class=\"grid\" /> }; }";
        /// let update = patches_for("src/app.rs", baseline, current);
        /// assert_eq!(update.patches().len(), 1);
        /// ```
        pub fn patches(&self) -> &[HotPatch] {
            match self {
                Self::Unchanged | Self::SyntaxError { .. } => &[],
                Self::Patches(patches) | Self::RebuildRequired { patches, .. } => patches,
            }
        }

        /// Returns whether the running build must be replaced.
        ///
        /// # Example
        ///
        /// ```rust
        /// use rui::hot_reload::{HotUpdate, patches_for};
        ///
        /// let baseline = "fn app() { let _ = view! { <div class=\"flex\" /> }; }";
        /// let current = "fn app() { let _ = view! { <div class=\"flex\" /> <span /> }; }";
        /// let update = patches_for("src/app.rs", baseline, current);
        /// assert!(update.requires_rebuild());
        /// ```
        pub fn requires_rebuild(&self) -> bool {
            matches!(
                self,
                Self::RebuildRequired { .. } | Self::SyntaxError { .. }
            )
        }

        /// Applies the patches of this update to `tree`.
        ///
        /// A rebuild is never started here: after a
        /// [`HotUpdate::RebuildRequired`] the caller rebuilds and then installs
        /// the new baseline. Applying the patches of such an update is still
        /// safe because they are valid in isolation.
        ///
        /// # Example
        ///
        /// ```rust
        /// use rui::hot_reload::{HotUpdate, patches_for};
        /// use rui::UiTree;
        ///
        /// let mut tree = UiTree::new();
        /// let report = HotUpdate::Unchanged.apply(&mut tree);
        /// assert!(report.is_complete());
        ///
        /// let baseline = "fn app() { let _ = view! { <div class=\"flex\" /> }; }";
        /// let current = "fn app() { let _ = view! { <div class=\"grid\" /> }; }";
        /// let update = patches_for("src/app.rs", baseline, current);
        /// // No node carries the baseline location yet, so the patch has no target.
        /// assert_eq!(update.apply(&mut tree).no_targets().len(), 1);
        /// ```
        pub fn apply(&self, tree: &mut UiTree) -> HotApplyReport {
            tree.apply_hot_patches(self.patches().iter().cloned())
        }
    }

    /// Converts one `rui-template` patch into an applyable core patch.
    ///
    /// `file` is the file name the baseline was built with, exactly as `file!()`
    /// reported it, because template positions carry line and column only.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::hot_reload::convert_patch;
    /// use rui_template::{Patch, SourcePosition};
    ///
    /// let patch = Patch::Class {
    ///     target: SourcePosition::new(3, 9),
    ///     old: Some(String::from("flex")),
    ///     new: Some(String::from("grid")),
    /// };
    /// let converted = convert_patch(patch, "src/app.rs");
    /// assert!(matches!(converted, rui::hot_patch::HotPatch::Class { .. }));
    /// ```
    pub fn convert_patch(patch: Patch, file: &str) -> HotPatch {
        match patch {
            Patch::Class { target, old, new } => HotPatch::Class {
                target: location(target, file),
                old,
                new,
            },
            Patch::ConditionalClass {
                target,
                condition,
                old,
                new,
            } => HotPatch::ConditionalClass {
                target: location(target, file),
                condition,
                old,
                new,
            },
            Patch::Text { target, old, new } => HotPatch::Text {
                target: child_address(target, file),
                old,
                new,
            },
            Patch::Attribute {
                target,
                name,
                old,
                new,
            } => HotPatch::Attribute {
                target: location(target, file),
                name,
                old: old.map(attr_value),
                new: new.map(attr_value),
            },
            Patch::InsertSubtree {
                parent,
                index,
                subtree,
            } => HotPatch::InsertSubtree {
                parent: child_list(parent, file),
                index,
                subtree: static_element(subtree),
            },
            Patch::RemoveSubtree { target, .. } => HotPatch::RemoveSubtree {
                target: child_address(target, file),
            },
            Patch::MoveSubtree {
                parent,
                from_index,
                to_index,
                ..
            } => HotPatch::MoveSubtree {
                parent: child_list(parent, file),
                from_index,
                to_index,
            },
            Patch::ClassText {
                kind,
                invocation,
                literal_index,
                old,
                new,
                ..
            } => HotPatch::ClassText {
                kind: class_macro(kind),
                invocation: location(invocation, file),
                literal_index,
                old,
                new,
            },
        }
    }

    /// Converts a diff outcome into an applyable update for one file.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::hot_reload::{HotUpdate, update_from_diff};
    /// use rui_template::{DiffOutcome, Patch, SourcePosition};
    ///
    /// let outcome = DiffOutcome::Patches(vec![Patch::Class {
    ///     target: SourcePosition::new(3, 9),
    ///     old: None,
    ///     new: Some(String::from("grid")),
    /// }]);
    /// let update = update_from_diff(outcome, "src/app.rs");
    /// assert!(matches!(update, HotUpdate::Patches(_)));
    /// ```
    pub fn update_from_diff(outcome: DiffOutcome, file: &str) -> HotUpdate {
        match outcome {
            DiffOutcome::Unchanged => HotUpdate::Unchanged,
            DiffOutcome::Patches(patches) => HotUpdate::Patches(convert_patches(patches, file)),
            DiffOutcome::RebuildRequired { reason, patches } => HotUpdate::RebuildRequired {
                reason: reason.message,
                location: location(reason.location, file),
                patches: convert_patches(patches, file),
            },
            DiffOutcome::SyntaxError(error) => HotUpdate::SyntaxError {
                message: error.message,
                location: error.location.map(|position| location(position, file)),
            },
        }
    }

    /// Compares two versions of one source file and returns the applyable patches.
    ///
    /// `file` must be the name `file!()` reported when the baseline was built.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::hot_reload::{HotUpdate, patches_for};
    ///
    /// let baseline = "fn app() { let _ = view! { <div class=\"flex\" /> }; }";
    /// let current = "fn app() { let _ = view! { <div class=\"flex\" /> }; } // moved";
    /// assert!(matches!(patches_for("src/app.rs", baseline, current), HotUpdate::Unchanged));
    /// ```
    pub fn patches_for(file: &str, baseline: &str, current: &str) -> HotUpdate {
        update_from_diff(rui_template::diff_source(baseline, current), file)
    }

    fn convert_patches(patches: Vec<Patch>, file: &str) -> Vec<HotPatch> {
        patches
            .into_iter()
            .map(|patch| convert_patch(patch, file))
            .collect()
    }

    fn location(position: SourcePosition, file: &str) -> HotLocation {
        HotLocation::new(file.to_string(), position.line, position.column)
    }

    fn child_list(list: ChildList, file: &str) -> HotChildList {
        let parent = match list.anchor {
            ParentAnchor::Element { baseline } => HotParent::Element {
                location: location(baseline, file),
            },
            ParentAnchor::Template { baseline } => HotParent::Template {
                location: location(baseline, file),
            },
        };
        HotChildList {
            parent,
            path: list.path,
        }
    }

    fn child_address(address: ChildAddress, file: &str) -> HotChildAddress {
        HotChildAddress {
            parent: child_list(address.parent, file),
            index: address.child_index,
        }
    }

    fn class_macro(kind: ClassMacroKind) -> HotClassMacro {
        match kind {
            ClassMacroKind::Tw => HotClassMacro::Tw,
            ClassMacroKind::Variants => HotClassMacro::Variants,
        }
    }

    fn attr_value(value: StaticAttrValue) -> HotAttrValue {
        match value {
            StaticAttrValue::String(text) => HotAttrValue::Text(text),
            StaticAttrValue::Number(number) => HotAttrValue::Number(number),
            StaticAttrValue::Bool(flag) => HotAttrValue::Bool(flag),
        }
    }

    fn static_element(spec: StaticElementSpec) -> HotStaticElement {
        HotStaticElement {
            tag: spec.tag,
            class: spec.class,
            attributes: spec
                .attributes
                .into_iter()
                .map(|attr| HotStaticAttr {
                    name: attr.name,
                    value: attr_value(attr.value),
                })
                .collect(),
            children: spec
                .children
                .into_iter()
                .map(|child| match child {
                    rui_template::StaticChildSpec::Element(element) => {
                        HotStaticChild::Element(static_element(element))
                    }
                    rui_template::StaticChildSpec::Text(text) => HotStaticChild::Text(text),
                })
                .collect(),
        }
    }
}
