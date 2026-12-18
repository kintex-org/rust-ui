//! Canvas drawing integration.
//!
//! The `Canvas` component mounts a canvas node whose draw closure the frame
//! pipeline invokes after layout with the content size. The closure records
//! commands on a `CanvasContext`; the pipeline turns them into path and
//! glyph run scene items, clipped to the element (including `rounded-*`
//! corners) and transformed like any other content.
//!
//! Signals read inside the draw closure are tracked: when one changes, only
//! the canvas is redrawn, no layout runs. Without a signal or size change the
//! closure is not called again.
//!
//! # Example
//!
//! ```rust
//! use rui::canvas::{Canvas, CanvasContext, CanvasProps};
//! use rui::core::geom::Point;
//! use rui::style::Rgba;
//!
//! let canvas = Canvas(CanvasProps::builder()
//!     .draw(|ctx: &mut CanvasContext, size| {
//!         ctx.set_fill(Rgba::new(0.2, 0.4, 0.8, 1.0));
//!         ctx.move_to(Point::new(10.0, 10.0));
//!         ctx.line_to(Point::new(size.width - 10.0, 10.0));
//!         ctx.line_to(Point::new(size.width / 2.0, size.height - 10.0));
//!         ctx.close_path();
//!         ctx.fill();
//!     })
//!     .build());
//! ```

pub use rui_core::canvas::{CanvasCommand, CanvasContext, CanvasText};

use rui_core::canvas::CanvasDraw;
use rui_core::geom::Size;
use rui_core::reactive::{IntoProp, Prop};
use rui_core::tree::{BuildCx, NodeId};
use rui_core::view::View;
use rui_style::Class;

/// Props for the [`Canvas`] component.
///
/// Built with [`CanvasProps::builder`]; `draw` is required, `class`,
/// `test_id`, and `label` are optional.
///
/// # Example
///
/// ```rust
/// use rui::canvas::{CanvasContext, CanvasProps};
///
/// let props = CanvasProps::builder()
///     .draw(|ctx: &mut CanvasContext, size| {
///         let _ = (ctx, size);
///     })
///     .test_id("main-canvas")
///     .build();
/// ```
pub struct CanvasProps {
    draw: CanvasDraw,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    label: Option<Prop<String>>,
}

impl CanvasProps {
    /// Returns a builder for canvas props.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::canvas::{CanvasContext, CanvasProps};
    ///
    /// let builder = CanvasProps::builder().draw(|ctx: &mut CanvasContext, size| {
    ///     let _ = (ctx, size);
    /// });
    /// let _props = builder.build();
    /// ```
    pub fn builder() -> CanvasPropsBuilder {
        CanvasPropsBuilder {
            draw: None,
            class: None,
            test_id: None,
            label: None,
        }
    }
}

/// Builder for [`CanvasProps`], created by [`CanvasProps::builder`].
///
/// # Example
///
/// ```rust
/// use rui::canvas::{CanvasContext, CanvasProps};
///
/// let props = CanvasProps::builder()
///     .draw(|ctx: &mut CanvasContext, size| {
///         let _ = (ctx, size);
///     })
///     .build();
/// ```
pub struct CanvasPropsBuilder {
    draw: Option<CanvasDraw>,
    class: Option<Prop<Class>>,
    test_id: Option<String>,
    label: Option<Prop<String>>,
}

impl CanvasPropsBuilder {
    /// Sets the draw closure invoked by the frame pipeline with the content
    /// size. Required.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::canvas::{CanvasContext, CanvasProps};
    /// use rui::core::geom::Point;
    /// use rui::style::Rgba;
    ///
    /// let props = CanvasProps::builder()
    ///     .draw(|ctx: &mut CanvasContext, size| {
    ///         ctx.set_fill(Rgba::BLACK);
    ///         ctx.move_to(Point::new(0.0, 0.0));
    ///         ctx.line_to(Point::new(size.width, size.height));
    ///         ctx.fill();
    ///     })
    ///     .build();
    /// ```
    pub fn draw(mut self, draw: impl Fn(&mut CanvasContext, Size) + 'static) -> Self {
        self.draw = Some(CanvasDraw::new(draw));
        self
    }

    /// Sets the CSS class for layout and styling. Accepts a plain [`Class`],
    /// a signal or memo of `Class`, a [`Prop`], or a closure returning `Class`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::canvas::{CanvasContext, CanvasProps};
    /// use rui::tw;
    ///
    /// let props = CanvasProps::builder()
    ///     .draw(|ctx: &mut CanvasContext, size| {
    ///         let _ = (ctx, size);
    ///     })
    ///     .class(tw!("w-64 h-64"))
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
    /// use rui::canvas::{CanvasContext, CanvasProps};
    ///
    /// let props = CanvasProps::builder()
    ///     .draw(|ctx: &mut CanvasContext, size| {
    ///         let _ = (ctx, size);
    ///     })
    ///     .test_id("main-canvas")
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
    /// use rui::canvas::{CanvasContext, CanvasProps};
    ///
    /// let props = CanvasProps::builder()
    ///     .draw(|ctx: &mut CanvasContext, size| {
    ///         let _ = (ctx, size);
    ///     })
    ///     .label("Drawing canvas")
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
    /// Panics when no `draw` closure was set.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::canvas::{CanvasContext, CanvasProps};
    ///
    /// let props = CanvasProps::builder()
    ///     .draw(|ctx: &mut CanvasContext, size| {
    ///         let _ = (ctx, size);
    ///     })
    ///     .build();
    /// ```
    pub fn build(self) -> CanvasProps {
        CanvasProps {
            draw: self.draw.expect("CanvasProps: `draw` is required"),
            class: self.class,
            test_id: self.test_id,
            label: self.label,
        }
    }
}

/// A canvas element that draws via a 2D context closure.
///
/// Constructed from [`CanvasProps`]; the `view!` macro builds it for
/// `<Canvas draw={…} class="…"/>` tags. The draw closure runs during the
/// frame pipeline after layout with the current content size; recorded
/// commands become path and glyph run scene items.
///
/// # Example
///
/// ```rust
/// use rui::canvas::{Canvas, CanvasContext, CanvasProps};
/// use rui::core::geom::Point;
/// use rui::style::Rgba;
///
/// let canvas = Canvas(CanvasProps::builder()
///     .draw(|ctx: &mut CanvasContext, size| {
///         ctx.set_fill(Rgba::new(0.9, 0.9, 0.9, 1.0));
///         ctx.move_to(Point::new(0.0, 0.0));
///         ctx.line_to(Point::new(size.width, 0.0));
///         ctx.line_to(Point::new(size.width, size.height));
///         ctx.line_to(Point::new(0.0, size.height));
///         ctx.close_path();
///         ctx.fill();
///     })
///     .build());
/// ```
pub struct Canvas(pub CanvasProps);

impl View for Canvas {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let CanvasProps {
            draw,
            class,
            test_id,
            label,
        } = self.0;
        let mut element = rui_core::view::canvas(draw);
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
