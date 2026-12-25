//! Typed Tailwind-style styling for rust-ui.
//!
//! `rui-style` has no dependency on other rust-ui crates. It defines colors, lengths,
//! theme tokens, variant conditions, typed properties, classes, and style resolution.
//! Classes are designed to be built in `const` contexts by the procedural macros.
//!
//! # Example
//!
//! ```rust
//! use rui_style::{resolve, Class, Condition, Display, Prop, ResolveCx, StyleDecl};
//!
//! const FLEX: Class = Class::from_static(
//!     "flex",
//!     &[StyleDecl::new(Condition::Always, Prop::Display(Display::Flex))],
//! );
//! let style = resolve(&[&FLEX], &ResolveCx::default(), &Default::default());
//! assert_eq!(style.display, Display::Flex);
//! ```

mod catalog;
mod class;
mod color;
mod computed;
mod condition;
mod diagnostic;
mod inline;
mod intern;
mod length;
mod parser;
mod prop;
mod resolve;
mod theme;
mod theme_io;

pub use catalog::{UtilityInfo, utility_catalog};
pub use class::{Class, StyleDecl, parse_class};
pub use color::{ColorError, Rgba, ThemeColor, contrast_ratio};
pub use computed::{ComputedStyle, ResolvedShadow};
pub use condition::{Breakpoint, Condition, ResolveCx, States};
pub use diagnostic::{
    Diagnostic, RUI1001_UNKNOWN_CLASS, RUI1002_UNKNOWN_TOKEN, RUI1003_UNKNOWN_VARIANT,
    RUI1004_INVALID_VALUE, RUI1005_EMPTY_CLASS,
};
pub use inline::InlineStyle;
pub use length::{Length, auto, percent, px, rem};
pub use prop::{
    AlignContent, AlignItems, AlignSelf, Animation, AnimationMotion, CursorStyle, Display, Easing,
    FlexDirection, FlexWrap, FontStyle, GradientDirection, GridAutoFlow, GridTemplate, GridTrack,
    GridTrackSize, JustifyContent, JustifyItems, JustifySelf, LineHeight, LinearGradient,
    ObjectFit, Overflow, Overscroll, PointerEvents, Position, Prop, Shadow, Spring, TextAlign,
    TextDecoration, TextOverflow, Transform, Transition, TransitionProperties, UserSelect,
    WhiteSpace,
};
pub use resolve::resolve;
pub use theme::{FontSizeToken, Theme, ThemeKeyframeStop, ThemeKeyframeTransform, ThemeKeyframes};
pub use theme_io::{ThemeError, ThemeImport, ThemeWarning, import_css_theme};
