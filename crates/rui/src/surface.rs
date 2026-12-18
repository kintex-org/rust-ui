//! Surface component for application-painted GPU textures.
//!
//! `Surface` mounts a node that displays a texture the application paints
//! through a registered paint function. The paint function lives in the
//! `rui_render::surface_paint` registry on the UI thread; the renderer invokes
//! it before the UI pass into a renderer-owned texture at the element's
//! physical size, then displays that texture like any other surface.
//!
//! The function runs inside a signal observer: signals it reads are tracked,
//! and a change repaints the surface (the registration's `on_change` callback
//! requests a frame). A repaint also happens when the element's physical size
//! changes or `request_surface_repaint` is called. Panics and errors in the
//! function are caught and leave the registration active.
//!
//! The registration is released when the mounting scope is disposed, which
//! happens when the component unmounts (for example through `Show`); the
//! renderer frees the texture on its next frame. Mount `Surface` through
//! `view!` or another component scope so the cleanup is attached to the
//! component's owner.
//!
//! # Example
//!
//! ```rust
//! use rui::surface::{Surface, SurfacePaintCx, SurfaceProps};
//!
//! let surface = Surface(SurfaceProps::builder()
//!     .surface(rui::SurfaceId(1))
//!     .paint(|cx: &mut SurfacePaintCx<'_>| {
//!         let _ = (cx.device, cx.queue, &cx.encoder, cx.target);
//!         let _ = (cx.format, cx.width, cx.height);
//!         Ok(())
//!     })
//!     .class(rui::tw!("w-64 h-64"))
//!     .build());
//! ```

use rui_core::reactive::{IntoProp, Prop, on_cleanup};
use rui_core::scene::SurfaceId;
use rui_core::tree::{BuildCx, NodeId};
use rui_core::view::View;
use rui_render::surface_paint::{
    SurfacePaintFn, register_surface_paint, request_surface_repaint, unregister_surface_paint,
};
use rui_style::Class;

pub use rui_render::surface_paint::SurfacePaintCx;

/// Props for the [`Surface`] component.
///
/// Built with [`SurfaceProps::builder`]; `surface` and `paint` are required,
/// `class`, `test_id`, and `label` are optional.
///
/// # Example
///
/// ```rust
/// use rui::surface::{SurfacePaintCx, SurfaceProps};
///
/// let props = SurfaceProps::builder()
///     .surface(rui::SurfaceId(1))
///     .paint(|_cx: &mut SurfacePaintCx<'_>| Ok(()))
///     .test_id("main-surface")
///     .build();
/// ```
pub struct SurfaceProps {
    surface: SurfaceId,
    paint: Box<SurfacePaintFn>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    label: Option<Prop<String>>,
}

impl SurfaceProps {
    /// Returns a builder for surface props.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::surface::{SurfacePaintCx, SurfaceProps};
    ///
    /// let props = SurfaceProps::builder()
    ///     .surface(rui::SurfaceId(1))
    ///     .paint(|_cx: &mut SurfacePaintCx<'_>| Ok(()))
    ///     .build();
    /// ```
    pub fn builder() -> SurfacePropsBuilder {
        SurfacePropsBuilder {
            surface: None,
            paint: None,
            class: None,
            test_id: None,
            label: None,
        }
    }
}

/// Builder for [`SurfaceProps`], created by [`SurfaceProps::builder`].
///
/// # Example
///
/// ```rust
/// use rui::surface::{SurfacePaintCx, SurfaceProps};
///
/// let props = SurfaceProps::builder()
///     .surface(rui::SurfaceId(1))
///     .paint(|_cx: &mut SurfacePaintCx<'_>| Ok(()))
///     .build();
/// ```
pub struct SurfacePropsBuilder {
    surface: Option<SurfaceId>,
    paint: Option<Box<SurfacePaintFn>>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    label: Option<Prop<String>>,
}

impl SurfacePropsBuilder {
    /// Sets the id of the painted surface. Required.
    ///
    /// The id is static: the paint registration is bound to it for the
    /// lifetime of the mounting scope. Use a `Viewport` with a reactive
    /// `surface` prop to swap displayed textures.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::surface::{SurfacePaintCx, SurfaceProps};
    ///
    /// let props = SurfaceProps::builder()
    ///     .surface(rui::SurfaceId(1))
    ///     .paint(|_cx: &mut SurfacePaintCx<'_>| Ok(()))
    ///     .build();
    /// ```
    pub fn surface(mut self, id: SurfaceId) -> Self {
        self.surface = Some(id);
        self
    }

    /// Sets the paint function. Required.
    ///
    /// The renderer invokes the function before the UI pass whenever the
    /// surface needs a repaint: on first use, when the physical element size
    /// changes, when a signal read inside the function changes, or after an
    /// explicit repaint request. The function records commands into the
    /// received encoder; returning `Err` reports a failure without panicking.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::surface::{SurfacePaintCx, SurfaceProps};
    ///
    /// let props = SurfaceProps::builder()
    ///     .surface(rui::SurfaceId(1))
    ///     .paint(|cx: &mut SurfacePaintCx<'_>| {
    ///         let _ = (cx.width, cx.height);
    ///         Ok(())
    ///     })
    ///     .build();
    /// ```
    pub fn paint(
        mut self,
        paint: impl for<'a, 'b> FnMut(&'a mut SurfacePaintCx<'b>) -> Result<(), String> + 'static,
    ) -> Self {
        self.paint = Some(Box::new(paint));
        self
    }

    /// Sets the CSS class for layout and styling. Accepts a plain [`Class`],
    /// a signal or memo of `Class`, a [`Prop`], or a closure returning `Class`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::surface::{SurfacePaintCx, SurfaceProps};
    ///
    /// let props = SurfaceProps::builder()
    ///     .surface(rui::SurfaceId(1))
    ///     .paint(|_cx: &mut SurfacePaintCx<'_>| Ok(()))
    ///     .class(rui::tw!("w-64 h-64"))
    ///     .build();
    /// ```
    pub fn class<M>(mut self, class: impl IntoProp<Class, M>) -> Self {
        self.class = Some(class.into_prop());
        self
    }

    /// Sets a test identifier for headless queries.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::surface::{SurfacePaintCx, SurfaceProps};
    ///
    /// let props = SurfaceProps::builder()
    ///     .surface(rui::SurfaceId(1))
    ///     .paint(|_cx: &mut SurfacePaintCx<'_>| Ok(()))
    ///     .test_id("main-surface")
    ///     .build();
    /// ```
    pub fn test_id(mut self, id: impl Into<String>) -> Self {
        self.test_id = Some(id.into());
        self
    }

    /// Sets the accessibility label. Accepts a plain string, a signal or memo
    /// of `String`, a [`Prop`], or a closure returning `String`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::surface::{SurfacePaintCx, SurfaceProps};
    ///
    /// let props = SurfaceProps::builder()
    ///     .surface(rui::SurfaceId(1))
    ///     .paint(|_cx: &mut SurfacePaintCx<'_>| Ok(()))
    ///     .label("3D view")
    ///     .build();
    /// ```
    pub fn label<M>(mut self, label: impl IntoProp<String, M>) -> Self {
        self.label = Some(label.into_prop());
        self
    }

    /// Builds the props.
    ///
    /// # Panics
    ///
    /// Panics when no `surface` id or no `paint` function was set.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::surface::{SurfacePaintCx, SurfaceProps};
    ///
    /// let props = SurfaceProps::builder()
    ///     .surface(rui::SurfaceId(1))
    ///     .paint(|_cx: &mut SurfacePaintCx<'_>| Ok(()))
    ///     .build();
    /// ```
    pub fn build(self) -> SurfaceProps {
        SurfaceProps {
            surface: self.surface.expect("SurfaceProps: `surface` is required"),
            paint: self.paint.expect("SurfaceProps: `paint` is required"),
            class: self.class,
            test_id: self.test_id,
            label: self.label,
        }
    }
}

/// A surface that displays a texture painted by the application.
///
/// Constructed from [`SurfaceProps`]; the `view!` macro builds it for
/// `<Surface surface={id} paint={…} class="…"/>` tags. The paint function is
/// registered on mount and unregistered when the mounting scope is disposed
/// (see the [module documentation](self)).
///
/// # Example
///
/// ```rust
/// use rui::surface::{Surface, SurfacePaintCx, SurfaceProps};
///
/// let surface = Surface(SurfaceProps::builder()
///     .surface(rui::SurfaceId(42))
///     .paint(|_cx: &mut SurfacePaintCx<'_>| Ok(()))
///     .build());
/// ```
pub struct Surface(pub SurfaceProps);

impl View for Surface {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let SurfaceProps {
            surface,
            paint,
            class,
            test_id,
            label,
        } = self.0;
        let handle = cx.handle();
        register_surface_paint(surface, paint, move || {
            request_surface_repaint(surface);
            handle.request_frame();
        });
        on_cleanup(move || {
            unregister_surface_paint(surface);
        });
        let mut element = rui_core::view::surface(surface);
        if let Some(class) = class {
            element = element.class(class);
        }
        if let Some(test_id) = test_id {
            element = element.test_id(test_id);
        }
        if let Some(label) = label {
            element = element.label(label);
        }
        element.mount(cx)
    }
}
