//! Local inspect server integration.
//!
//! Re-exports the `rui-inspect` crate so applications reach it as
//! `rui::inspect::*` when the `inspect` feature is enabled. The transport and
//! tool dispatch share the serializable command API of `rui::test`.
//!
//! In debug builds the module also contains the backend implementations that
//! connect a running app to the server: `HeadlessInspect` drives a
//! [`rui::test::HeadlessApp`](rui_test::HeadlessApp) directly (tests without
//! network), and the window wiring started from `rui::app::App` when the
//! `RUI_INSPECT` environment variable is set. Both share one core over
//! `UiTree` and the frame services, so tests and agents speak the same
//! language. Release builds compile none of this: the server transport is a
//! stub and the backend module is not compiled. The backend items are
//! `#[cfg(debug_assertions)]`-gated; their doctests wrap the example code in
//! [`debug_doctest!`], a doc-hidden macro whose expansion is selected in the
//! linked rlib, so the examples compile in debug and release test runs alike.

pub use rui_inspect::*;

/// `set_class` target has no source location to address a class patch at.
///
/// Class changes run through the hot-patch mechanism, which addresses nodes
/// by the source location recorded at build time. Nodes built without
/// `view!` and without an explicit `.source_location(...)` cannot be
/// re-classed live.
///
/// # Example
///
/// ```rust
/// use rui::inspect::RUI8800_NO_SOURCE_LOCATION;
///
/// assert_eq!(RUI8800_NO_SOURCE_LOCATION, "RUI8800");
/// ```
pub const RUI8800_NO_SOURCE_LOCATION: &str = "RUI8800";

/// A live class change was rejected by the tree.
///
/// The new class text did not parse against the default theme, or no mounted
/// node matched the patch address. Style parser diagnostics are reported in
/// the message and collected in the inspect log buffer as style warnings.
///
/// # Example
///
/// ```rust
/// use rui::inspect::RUI8801_CLASS_PATCH_REJECTED;
///
/// assert_eq!(RUI8801_CLASS_PATCH_REJECTED, "RUI8801");
/// ```
pub const RUI8801_CLASS_PATCH_REJECTED: &str = "RUI8801";

/// Expands to its tokens when the linked rlib was built with debug
/// assertions, and to an empty `main` otherwise.
///
/// Doc-hidden helper for the doctests of the debug-only inspect backend.
/// Cargo compiles doctests with debug assertions enabled even under
/// `cargo test --release`, while the rlib those doctests link is built
/// without them — a cfg guard inside the example code cannot see that
/// difference, because the doctest session evaluates `debug_assertions` as
/// true in both modes. Selecting the expansion here, in the rlib the
/// doctest links against, keeps debug-only example code compiling in both
/// modes: debug rlibs pass the tokens through, release rlibs replace them
/// with an empty `main`.
#[doc(hidden)]
#[cfg(debug_assertions)]
#[macro_export]
macro_rules! debug_doctest {
    ($($tokens:tt)*) => {
        $($tokens)*
    };
}

/// Release-build definition of [`debug_doctest!`]: the example tokens are
/// dropped and replaced by an empty `main`, so the doctest still compiles
/// against a rlib that does not contain the debug-only API.
#[doc(hidden)]
#[cfg(not(debug_assertions))]
#[macro_export]
macro_rules! debug_doctest {
    ($($tokens:tt)*) => {
        fn main() {}
    };
}

#[cfg(debug_assertions)]
mod backend;

#[cfg(debug_assertions)]
pub use backend::{HeadlessInspect, HeadlessInspectServer};

#[cfg(debug_assertions)]
pub(crate) use backend::{WindowFrame, WindowInspect, env_requested, start_window_inspect};
