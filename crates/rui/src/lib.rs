//! Single-dependency facade for rust-ui.
//!
//! `rui` re-exports the core runtime, the style system, the procedural macros,
//! and wires the concrete backends behind `rui-core`'s traits. Applications
//! depend on this crate only.
//!
//! # Example
//!
//! ```rust
//! use rui::style::Class;
//! use rui::{div, text, UiTree};
//!
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(div().class(Class::EMPTY).child(text("Hello")));
//! assert!(tree.node(root).is_some());
//! ```
//!
//! Styled declarations are `const`-constructible and resolved through [`style`]:
//!
//! ```rust
//! use rui::style::{resolve, Class, Display, Prop, ResolveCx, StyleDecl};
//! use rui::Condition;
//!
//! const FLEX: Class = Class::from_static(
//!     "flex",
//!     &[StyleDecl::new(Condition::Always, Prop::Display(Display::Flex))],
//! );
//! let style = resolve(&[&FLEX], &ResolveCx::default(), &Default::default());
//! assert_eq!(style.display, Display::Flex);
//! ```
//!
//! The [`view!`], [`tw!`], [`variants!`], `#[component]`, `#[story]`, and
//! `#[derive(Store)]` macros are implemented and expand through `::rui::__rt::…`.
//! `#[component]` generates a props builder and runs the body on mount, while
//! `view!` checks class literals against the project theme at compile time:
//!
//! ```rust
//! use rui::{View, component, view};
//!
//! #[component]
//! pub fn Greeting() -> impl View {
//!     rui::div().child(rui::text("Hello"))
//! }
//!
//! let mut tree = rui::UiTree::new();
//! let root = tree.mount_view(Greeting(GreetingProps::builder().build()));
//! assert!(tree.node(root).is_some());
//!
//! let planned = view! {
//!     <div class="flex flex-col gap-2 p-4">
//!         <span class="text-sm">"Hello"</span>
//!     </div>
//! };
//! let mut tree = rui::UiTree::new();
//! let root = tree.mount_view(planned);
//! assert!(tree.node(root).is_some());
//! ```
//!
//! # Layout of the facade
//!
//! - [`core`]: element tree, reactivity, events, scene, and backend traits
//! - [`style`]: classes, conditions, properties, theme, and diagnostics
//! - [`prelude`]: common application and view types in one import
//! - [`app`]: window bootstrap, root view, and backend wiring
//! - [`backend`]: wired implementations of the backend traits
//! - [`gpu`]: wgpu type re-exports for applications sharing a device
//! - [`layout`], [`text_backend`], [`render`], [`platform`], [`primitives`],
//!   [`mod@test`]: the implementation crates
//! - `inspect` and [`hot_reload`]: optional integrations behind the `inspect`
//!   and `hot-reload` Cargo features
//! - `icons`: the Lucide icons as constants, behind the `icons` Cargo feature;
//!   `icons-lookup` adds the lookup by name
//! - `code`: the syntax highlighter, behind the `code` Cargo feature. `code`
//!   enables the crate without languages, `code-<language>` enables one lexer
//!   (`code-rust`, `code-typescript`, `code-python`, `code-markdown`, ...),
//!   and `code-all` enables every language; disabled or unknown names fall
//!   back to plain text in `code::Language::from_name`. `code_view` adds the
//!   incremental line model and the worker for large code blocks.
//! - `markdown`: the Markdown document model and incremental parser behind
//!   the `markdown` Cargo feature, re-exported as `markdown`.
//! - [`__rt`]: runtime support surface used by macro expansions
//!
//! Streaming Markdown keeps finished blocks and reparses only the trailing
//! open block:
//!
//! ```rust
//! use rui::markdown::{Block, MarkdownStream};
//!
//! let mut stream = MarkdownStream::new();
//! let delta = stream.append("# Hello\n\nSome **bold** text");
//! assert_eq!(delta.added.len(), 2);
//! assert!(matches!(stream.blocks()[0].block, Block::Heading { level: 1, .. }));
//! stream.append(" and more");
//! stream.finish();
//! assert_eq!(stream.blocks().len(), 2);
//! ```

pub use rui_core as core;
pub use rui_core::__rt;
pub use rui_core::*;

pub use rui_core::reactive::Store;
pub use rui_macros::{Store, component, story, tw, variants, view};

pub use rui_style as style;
pub use rui_style::Prop as StyleProp;
pub use rui_style::Shadow as StyleShadow;
pub use rui_style::{
    AlignContent, AlignItems, AlignSelf, Animation, Breakpoint, Class, ComputedStyle, Condition,
    CursorStyle, Diagnostic, Display, Easing, FlexDirection, FlexWrap, FontSizeToken, FontStyle,
    GradientDirection, GridAutoFlow, GridTemplate, GridTrack, GridTrackSize, InlineStyle,
    JustifyContent, JustifyItems, JustifySelf, Length, LineHeight, LinearGradient, Overflow,
    PointerEvents, Position, ResolveCx, ResolvedShadow, Rgba, Spring, States, StyleDecl, TextAlign,
    TextDecoration, TextOverflow, Theme, ThemeColor, Transform, Transition, TransitionProperties,
    UserSelect, WhiteSpace, auto, parse_class, percent, px, rem,
};

#[cfg(feature = "code")]
pub use rui_code as code;
#[cfg(feature = "icons")]
pub use rui_icons as icons;
pub use rui_layout as layout;
#[cfg(feature = "markdown")]
pub use rui_markdown as markdown;
pub use rui_platform as platform;
pub use rui_primitives as primitives;
pub use rui_render as render;
pub use rui_test as test;
pub use rui_text as text_backend;

/// Application bootstrap helpers.
pub mod app;
/// Canvas drawing integration.
pub mod canvas;
#[cfg(feature = "code")]
pub mod code_view;
/// GPU types for applications sharing a wgpu device.
pub mod gpu;
/// Hot-reload integration hooks.
pub mod hot_reload;
/// Local inspect server integration, enabled by the `inspect` feature.
#[cfg(feature = "inspect")]
pub mod inspect;
/// Application-painted surface integration.
pub mod surface;
/// Viewport and external surface integration.
pub mod viewport;

/// Common application and view types for `use rui::prelude::*;`.
///
/// # Example
///
/// ```rust
/// use rui::prelude::*;
///
/// let _counter = signal(0_u32);
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(
///     div()
///         .class(tw!("flex p-4"))
///         .child(text("Hello")),
/// );
/// assert!(tree.node(root).is_some());
/// ```
pub mod prelude {
    pub use crate::StyleProp;
    pub use crate::app::App;
    pub use crate::dialog::{open_file_dialog, save_file_dialog};
    pub use crate::events::{Event, EventCtx, Key, Modifiers, NamedKey};
    pub use crate::geom::{Point, Rect, Size};
    pub use crate::reactive::{
        IntoProp, Prop, Signal, batch, effect, memo, provide_context, signal, use_context,
    };
    pub use crate::shortcut::{
        Shortcut, ShortcutCtx, ShortcutError, ShortcutHandle, TextPlatform, use_shortcut,
    };
    pub use crate::style::{Class, Condition, Theme};
    pub use crate::tree::{ColorScheme, NodeId, UiTree};
    pub use crate::view::{AnyView, Switch, View, div, img, rich_text, svg, text};
    pub use crate::{AccessRole, component, story, tw, variants, view};
}

/// Concrete backend implementations wired behind the `rui-core` traits.
///
/// # Example
///
/// ```rust
/// use rui::backend::TaffyLayoutEngine;
///
/// let engine = TaffyLayoutEngine::new();
/// assert_eq!(engine.node_count(), 0);
/// ```
pub mod backend {
    pub use rui_layout::TaffyLayoutEngine;
    pub use rui_platform::WinitPlatform;
    pub use rui_render::WgpuRenderer;
    pub use rui_text::ParleyTextSystem;
}

#[cfg(doctest)]
mod guide_doctests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facade_reexports_core_and_macros() {
        let mut tree = UiTree::new();
        let root = tree.mount_view(div().class(Class::EMPTY).child(text("hi")));
        assert!(tree.node(root).is_some());
        let _signal = signal(1_u32);
        let _style_prop = StyleProp::Opacity(0.5);
        let _style_shadow = StyleShadow::new(0.0, 1.0, 2.0, 0.0, ThemeColor::same(Rgba::BLACK));
        let _ = backend::TaffyLayoutEngine::new();
    }

    #[cfg(feature = "markdown")]
    #[test]
    fn facade_reexports_markdown() {
        let mut stream = markdown::MarkdownStream::new();
        let delta = stream.append("# Title\n\nBody");
        assert_eq!(delta.added.len(), 2);
        stream.finish();
        assert_eq!(stream.blocks().len(), 2);
    }
}
