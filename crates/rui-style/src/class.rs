//! Style declarations and classes.

use std::borrow::{Borrow, Cow};

use crate::condition::Condition;
use crate::diagnostic::Diagnostic;
use crate::prop::Prop;
use crate::theme::Theme;

/// A single style declaration: a condition and the property it applies.
///
/// # Example
///
/// ```rust
/// use rui_style::{Condition, Display, Prop, StyleDecl};
///
/// const FLEX: StyleDecl = StyleDecl::new(Condition::Always, Prop::Display(Display::Flex));
/// assert_eq!(FLEX.condition, Condition::Always);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct StyleDecl {
    /// Condition under which this declaration applies.
    pub condition: Condition,
    /// Property written by this declaration.
    pub prop: Prop,
}

impl StyleDecl {
    /// Creates a declaration in a const context.
    ///
    /// ```rust
    /// use rui_style::{Condition, Length, Prop, StyleDecl};
    ///
    /// const PAD: StyleDecl = StyleDecl::new(Condition::Always, Prop::PaddingLeft(Length::px(8.0)));
    /// assert_eq!(PAD.condition, Condition::Always);
    /// ```
    pub const fn new(condition: Condition, prop: Prop) -> Self {
        Self { condition, prop }
    }
}

/// A parsed class or a const-built group of style declarations.
///
/// Both fields are `Cow` values, so compile-time classes built from static data
/// can live in `const` items without allocation, while merged and runtime-parsed
/// classes can own their data. Classes that declare a Tailwind-style `group`
/// carry the marker in `group` so `group-hover:` variants can find them.
///
/// # Example
///
/// ```rust
/// use std::borrow::Cow;
/// use rui_style::{Class, Condition, Display, Prop, StyleDecl};
///
/// const FLEX: Class = Class {
///     decls: Cow::Borrowed(&[StyleDecl::new(Condition::Always, Prop::Display(Display::Flex))]),
///     source: Cow::Borrowed("flex"),
///     group: false,
/// };
/// assert_eq!(FLEX.source, "flex");
/// assert!(!FLEX.is_group());
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Class {
    /// Declarations produced by this class.
    pub decls: Cow<'static, [StyleDecl]>,
    /// Original class text, used in diagnostics and inspection.
    pub source: Cow<'static, str>,
    /// Whether this class marks its element as a `group` for `group-*` variants.
    pub group: bool,
}

impl Class {
    /// Empty class with no declarations.
    ///
    /// ```rust
    /// use rui_style::Class;
    ///
    /// assert!(Class::EMPTY.is_empty());
    /// ```
    pub const EMPTY: Self = Self {
        decls: Cow::Borrowed(&[]),
        source: Cow::Borrowed(""),
        group: false,
    };

    /// Creates a class from static source text and declarations in a const context.
    ///
    /// ```rust
    /// use rui_style::{Class, Condition, Display, Prop, StyleDecl};
    ///
    /// const FLEX: Class = Class::from_static(
    ///     "flex",
    ///     &[StyleDecl::new(Condition::Always, Prop::Display(Display::Flex))],
    /// );
    /// assert_eq!(FLEX.source, "flex");
    /// ```
    pub const fn from_static(source: &'static str, decls: &'static [StyleDecl]) -> Self {
        Self {
            decls: Cow::Borrowed(decls),
            source: Cow::Borrowed(source),
            group: false,
        }
    }

    /// Marks the class as a `group` in a const context.
    ///
    /// ```rust
    /// use rui_style::Class;
    ///
    /// const CARD: Class = Class::from_static("group", &[]).with_group();
    /// assert!(CARD.is_group());
    /// ```
    pub const fn with_group(mut self) -> Self {
        self.group = true;
        self
    }

    /// Returns whether the class marks its element as a `group`.
    ///
    /// ```rust
    /// use rui_style::Class;
    ///
    /// assert!(!Class::EMPTY.is_group());
    /// ```
    pub const fn is_group(&self) -> bool {
        self.group
    }

    /// Returns the declarations of this class.
    ///
    /// ```rust
    /// use rui_style::Class;
    ///
    /// assert!(Class::EMPTY.decls().is_empty());
    /// ```
    pub fn decls(&self) -> &[StyleDecl] {
        &self.decls
    }

    /// Returns the original class text.
    ///
    /// ```rust
    /// use rui_style::Class;
    ///
    /// assert_eq!(Class::EMPTY.source(), "");
    /// ```
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Returns `true` when the class has no declarations.
    ///
    /// ```rust
    /// use rui_style::Class;
    ///
    /// assert!(Class::EMPTY.is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.decls.is_empty()
    }

    /// Concatenates two classes; declarations from `other` win on conflict.
    ///
    /// Accepts either an owned `Class` or a `&Class`. The result keeps the source
    /// strings separated by a single space and stays a group if either input is one.
    ///
    /// ```rust
    /// use rui_style::{Class, Condition, Display, Prop, StyleDecl};
    ///
    /// const FLEX: Class = Class::from_static(
    ///     "flex",
    ///     &[StyleDecl::new(Condition::Always, Prop::Display(Display::Flex))],
    /// );
    /// const BLOCK: Class = Class::from_static(
    ///     "block",
    ///     &[StyleDecl::new(Condition::Always, Prop::Display(Display::Block))],
    /// );
    /// let merged = FLEX.merge(BLOCK);
    /// assert_eq!(merged.source(), "flex block");
    /// assert_eq!(merged.decls().len(), 2);
    /// ```
    pub fn merge<C: Borrow<Class>>(&self, other: C) -> Class {
        let other = other.borrow();
        let mut decls = Vec::with_capacity(self.decls.len() + other.decls.len());
        decls.extend_from_slice(&self.decls);
        decls.extend_from_slice(&other.decls);
        let source = match (self.source.is_empty(), other.source.is_empty()) {
            (true, _) => other.source.to_string(),
            (_, true) => self.source.to_string(),
            (false, false) => format!("{} {}", self.source, other.source),
        };
        Class {
            decls: Cow::Owned(decls),
            source: Cow::Owned(source),
            group: self.group || other.group,
        }
    }
}

impl Default for Class {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl From<&Class> for Class {
    fn from(class: &Class) -> Self {
        class.clone()
    }
}

/// Parses a space-separated class string against the theme.
///
/// Supports stacked variants, arbitrary values, color opacity suffixes, and the
/// complete v0.1 utility table. Diagnostics use the `RUI1xxx` code range with
/// byte spans and edit-distance suggestions.
///
/// # Example
///
/// ```rust
/// use rui_style::{parse_class, Theme};
///
/// let class = parse_class("flex p-4", &Theme::default()).expect("valid classes");
/// assert_eq!(class.source(), "flex p-4");
/// assert_eq!(class.decls().len(), 5);
/// ```
pub fn parse_class(source: &str, theme: &Theme) -> Result<Class, Vec<Diagnostic>> {
    crate::parser::parse_class(source, theme)
}
