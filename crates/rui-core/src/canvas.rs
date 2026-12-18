//! Retained 2D canvas drawing.
//!
//! A canvas node stores a draw closure ([`CanvasDraw`]). The frame pipeline
//! invokes the closure after layout with the content size and a fresh
//! [`CanvasContext`]; the context records a list of finished draw commands
//! ([`CanvasCommand`]) that the pipeline turns into [`SceneItem::Path`] and
//! [`SceneItem::GlyphRun`](crate::scene::SceneItem::GlyphRun) scene items.
//!
//! # Recording model
//!
//! The context works like the web canvas API: path commands accumulate into
//! the current path, and `fill()`, `stroke()`, and `fill_and_stroke()` each
//! append one finished command that captures the path together with the fill
//! and stroke paint of that moment, in call order. The current path is kept
//! after `fill()` until `begin_path()` starts a new one, so a path can be
//! filled and stroked with different paints. `fill_text()` records a text
//! command that the pipeline shapes through the [`TextSystem`] into glyph
//! runs.
//!
//! # Coordinates
//!
//! All coordinates are logical pixels relative to the canvas element's
//! content box (inside border and padding). The draw closure receives the
//! current content size and can adapt its drawing.
//!
//! [`TextSystem`]: crate::traits::TextSystem
//! [`SceneItem::Path`]: crate::scene::SceneItem::Path

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use rui_style::Rgba;

use crate::geom::{Point, Size};
use crate::reactive::EntityId;
use crate::scene::{Brush, LineCap, LineJoin, PathCommand, PathPrimitive, Stroke};
use crate::traits::TextStyle;

/// One finished draw command recorded by a [`CanvasContext`].
///
/// # Example
///
/// ```rust
/// use rui_core::canvas::{CanvasCommand, CanvasContext};
/// use rui_core::geom::Point;
/// use rui_style::Rgba;
///
/// let mut ctx = CanvasContext::new();
/// ctx.set_fill(Rgba::BLACK);
/// ctx.move_to(Point::new(0.0, 0.0));
/// ctx.line_to(Point::new(10.0, 10.0));
/// ctx.fill();
/// let commands = ctx.finish();
/// assert!(matches!(commands.as_slice(), [CanvasCommand::Path(_)]));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum CanvasCommand {
    /// A path filled, stroked, or both with the paint of the recording moment.
    Path(PathPrimitive),
    /// A text draw command, shaped into glyph runs by the frame pipeline.
    Text(CanvasText),
}

/// A recorded text draw command.
///
/// The pipeline shapes `text` with `style` through the text system and
/// positions the resulting glyph runs at `origin`.
///
/// # Example
///
/// ```rust
/// use rui_core::canvas::CanvasText;
/// use rui_core::geom::Point;
/// use rui_core::traits::TextStyle;
/// use rui_style::Rgba;
///
/// let text = CanvasText {
///     text: String::from("Hi"),
///     origin: Point::new(4.0, 12.0),
///     style: TextStyle::new(12.0, Rgba::BLACK),
/// };
/// assert_eq!(text.origin.x, 4.0);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasText {
    /// UTF-8 text content.
    pub text: String,
    /// Baseline start position in content-local logical pixels.
    pub origin: Point,
    /// Text style used for shaping and paint color.
    pub style: TextStyle,
}

/// A 2D drawing context passed to a canvas draw closure.
///
/// The context records path commands and paint state. Each call of
/// [`fill`](Self::fill), [`stroke`](Self::stroke), or
/// [`fill_and_stroke`](Self::fill_and_stroke) appends one finished
/// [`CanvasCommand`] that captures the current path and the paint of that
/// moment, in call order. The current path is kept until
/// [`begin_path`](Self::begin_path) starts a new one.
///
/// # Example
///
/// ```rust
/// use rui_core::canvas::CanvasContext;
/// use rui_core::geom::Point;
/// use rui_style::Rgba;
///
/// let mut ctx = CanvasContext::new();
/// ctx.begin_path();
/// ctx.move_to(Point::new(10.0, 10.0));
/// ctx.line_to(Point::new(100.0, 10.0));
/// ctx.line_to(Point::new(50.0, 90.0));
/// ctx.close_path();
/// ctx.set_fill(Rgba::new(0.2, 0.4, 0.8, 1.0));
/// ctx.fill();
/// assert_eq!(ctx.finish().len(), 1);
/// ```
pub struct CanvasContext {
    commands: Vec<CanvasCommand>,
    current_path: Vec<PathCommand>,
    fill: Option<Brush>,
    stroke: Option<Stroke>,
}

impl CanvasContext {
    /// Creates an empty drawing context.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::canvas::CanvasContext;
    ///
    /// let ctx = CanvasContext::new();
    /// assert!(ctx.finish().is_empty());
    /// ```
    pub fn new() -> Self {
        Self {
            commands: Vec::new(),
            current_path: Vec::new(),
            fill: None,
            stroke: None,
        }
    }

    /// Starts a new path, discarding the current path commands.
    ///
    /// Recorded commands are not affected; only the uncommitted current path
    /// is cleared.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::canvas::CanvasContext;
    /// use rui_core::geom::Point;
    /// use rui_style::Rgba;
    ///
    /// let mut ctx = CanvasContext::new();
    /// ctx.set_fill(Rgba::BLACK);
    /// ctx.move_to(Point::new(0.0, 0.0));
    /// ctx.fill();
    /// ctx.begin_path();
    /// ctx.fill();
    /// // The second fill() has an empty path and records nothing.
    /// assert_eq!(ctx.finish().len(), 1);
    /// ```
    pub fn begin_path(&mut self) {
        self.current_path.clear();
    }

    /// Moves the pen to `point` without drawing.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::canvas::CanvasContext;
    /// use rui_core::geom::Point;
    ///
    /// let mut ctx = CanvasContext::new();
    /// ctx.move_to(Point::new(10.0, 20.0));
    /// ```
    pub fn move_to(&mut self, point: Point) {
        self.current_path.push(PathCommand::MoveTo(point));
    }

    /// Draws a straight line to `point`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::canvas::CanvasContext;
    /// use rui_core::geom::Point;
    ///
    /// let mut ctx = CanvasContext::new();
    /// ctx.line_to(Point::new(50.0, 50.0));
    /// ```
    pub fn line_to(&mut self, point: Point) {
        self.current_path.push(PathCommand::LineTo(point));
    }

    /// Draws a quadratic Bezier curve.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::canvas::CanvasContext;
    /// use rui_core::geom::Point;
    ///
    /// let mut ctx = CanvasContext::new();
    /// ctx.quad_to(Point::new(25.0, 0.0), Point::new(50.0, 50.0));
    /// ```
    pub fn quad_to(&mut self, control: Point, point: Point) {
        self.current_path.push(PathCommand::QuadTo(control, point));
    }

    /// Draws a cubic Bezier curve.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::canvas::CanvasContext;
    /// use rui_core::geom::Point;
    ///
    /// let mut ctx = CanvasContext::new();
    /// ctx.cubic_to(
    ///     Point::new(15.0, 0.0),
    ///     Point::new(35.0, 0.0),
    ///     Point::new(50.0, 50.0),
    /// );
    /// ```
    pub fn cubic_to(&mut self, control0: Point, control1: Point, point: Point) {
        self.current_path
            .push(PathCommand::CubicTo(control0, control1, point));
    }

    /// Closes the current subpath.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::canvas::CanvasContext;
    ///
    /// let mut ctx = CanvasContext::new();
    /// ctx.close_path();
    /// ```
    pub fn close_path(&mut self) {
        self.current_path.push(PathCommand::Close);
    }

    /// Sets the fill paint for subsequent `fill()` calls.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::canvas::CanvasContext;
    /// use rui_style::Rgba;
    ///
    /// let mut ctx = CanvasContext::new();
    /// ctx.set_fill(Rgba::new(1.0, 0.0, 0.0, 1.0));
    /// ```
    pub fn set_fill(&mut self, color: Rgba) {
        self.fill = Some(Brush::Solid(color));
    }

    /// Sets the stroke paint for subsequent `stroke()` calls.
    ///
    /// The line cap starts as [`LineCap::Butt`] and the line join as
    /// [`LineJoin::Miter`]; change them with [`set_line_cap`](Self::set_line_cap)
    /// and [`set_line_join`](Self::set_line_join).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::canvas::CanvasContext;
    /// use rui_style::Rgba;
    ///
    /// let mut ctx = CanvasContext::new();
    /// ctx.set_stroke(Rgba::BLACK, 2.0);
    /// ```
    pub fn set_stroke(&mut self, color: Rgba, width: f32) {
        self.stroke = Some(Stroke {
            width,
            color,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
        });
    }

    /// Sets the stroke line cap style.
    ///
    /// Does nothing when no stroke paint is set.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::canvas::CanvasContext;
    /// use rui_core::scene::LineCap;
    /// use rui_style::Rgba;
    ///
    /// let mut ctx = CanvasContext::new();
    /// ctx.set_stroke(Rgba::BLACK, 2.0);
    /// ctx.set_line_cap(LineCap::Round);
    /// ```
    pub fn set_line_cap(&mut self, cap: LineCap) {
        if let Some(stroke) = &mut self.stroke {
            stroke.line_cap = cap;
        }
    }

    /// Sets the stroke line join style.
    ///
    /// Does nothing when no stroke paint is set.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::canvas::CanvasContext;
    /// use rui_core::scene::LineJoin;
    /// use rui_style::Rgba;
    ///
    /// let mut ctx = CanvasContext::new();
    /// ctx.set_stroke(Rgba::BLACK, 2.0);
    /// ctx.set_line_join(LineJoin::Round);
    /// ```
    pub fn set_line_join(&mut self, join: LineJoin) {
        if let Some(stroke) = &mut self.stroke {
            stroke.line_join = join;
        }
    }

    /// Records the current path as a filled shape.
    ///
    /// The command captures the current path and the fill paint of this
    /// moment. The path is kept, so a later `stroke()` strokes the same path.
    /// Does nothing when the current path is empty. When no fill paint was
    /// set, the command records no fill and draws nothing.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::canvas::CanvasContext;
    /// use rui_core::geom::Point;
    /// use rui_style::Rgba;
    ///
    /// let mut ctx = CanvasContext::new();
    /// ctx.set_fill(Rgba::new(0.0, 1.0, 0.0, 1.0));
    /// ctx.move_to(Point::new(0.0, 0.0));
    /// ctx.line_to(Point::new(10.0, 0.0));
    /// ctx.line_to(Point::new(5.0, 10.0));
    /// ctx.close_path();
    /// ctx.fill();
    /// assert_eq!(ctx.finish().len(), 1);
    /// ```
    pub fn fill(&mut self) {
        if self.current_path.is_empty() {
            return;
        }
        self.commands.push(CanvasCommand::Path(PathPrimitive {
            commands: self.current_path.clone(),
            fill: self.fill.clone(),
            stroke: None,
        }));
    }

    /// Records the current path as a stroked outline.
    ///
    /// The command captures the current path and the stroke paint of this
    /// moment. The path is kept, so a later `fill()` fills the same path.
    /// Does nothing when the current path is empty. When no stroke paint was
    /// set, the command records no stroke and draws nothing.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::canvas::CanvasContext;
    /// use rui_core::geom::Point;
    /// use rui_style::Rgba;
    ///
    /// let mut ctx = CanvasContext::new();
    /// ctx.set_stroke(Rgba::BLACK, 1.0);
    /// ctx.move_to(Point::new(0.0, 0.0));
    /// ctx.line_to(Point::new(10.0, 10.0));
    /// ctx.stroke();
    /// assert_eq!(ctx.finish().len(), 1);
    /// ```
    pub fn stroke(&mut self) {
        if self.current_path.is_empty() {
            return;
        }
        self.commands.push(CanvasCommand::Path(PathPrimitive {
            commands: self.current_path.clone(),
            fill: None,
            stroke: self.stroke,
        }));
    }

    /// Records the current path with both fill and stroke.
    ///
    /// The command captures the current path together with the fill and
    /// stroke paint of this moment. Does nothing when the current path is
    /// empty.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::canvas::CanvasContext;
    /// use rui_core::geom::Point;
    /// use rui_style::Rgba;
    ///
    /// let mut ctx = CanvasContext::new();
    /// ctx.set_fill(Rgba::new(1.0, 1.0, 1.0, 1.0));
    /// ctx.set_stroke(Rgba::BLACK, 1.0);
    /// ctx.move_to(Point::new(0.0, 0.0));
    /// ctx.line_to(Point::new(10.0, 0.0));
    /// ctx.line_to(Point::new(10.0, 10.0));
    /// ctx.close_path();
    /// ctx.fill_and_stroke();
    /// assert_eq!(ctx.finish().len(), 1);
    /// ```
    pub fn fill_and_stroke(&mut self) {
        if self.current_path.is_empty() {
            return;
        }
        self.commands.push(CanvasCommand::Path(PathPrimitive {
            commands: self.current_path.clone(),
            fill: self.fill.clone(),
            stroke: self.stroke,
        }));
    }

    /// Records a text draw command.
    ///
    /// `origin` is the baseline start position in content-local logical
    /// pixels (the left edge of the text on its baseline). The frame pipeline
    /// shapes `text` with `style` through the text system and emits the
    /// result as glyph run scene items; the style color paints the glyphs.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::canvas::{CanvasCommand, CanvasContext};
    /// use rui_core::geom::Point;
    /// use rui_core::traits::TextStyle;
    /// use rui_style::Rgba;
    ///
    /// let mut ctx = CanvasContext::new();
    /// ctx.fill_text("Hello", Point::new(4.0, 16.0), TextStyle::new(16.0, Rgba::BLACK));
    /// let commands = ctx.finish();
    /// assert!(matches!(commands.as_slice(), [CanvasCommand::Text(_)]));
    /// ```
    pub fn fill_text(&mut self, text: impl Into<String>, origin: Point, style: TextStyle) {
        self.commands.push(CanvasCommand::Text(CanvasText {
            text: text.into(),
            origin,
            style,
        }));
    }

    /// Finishes the context and returns the recorded commands in call order.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::canvas::CanvasContext;
    /// use rui_core::geom::Point;
    /// use rui_style::Rgba;
    ///
    /// let mut ctx = CanvasContext::new();
    /// ctx.set_fill(Rgba::BLACK);
    /// ctx.move_to(Point::new(0.0, 0.0));
    /// ctx.line_to(Point::new(8.0, 8.0));
    /// ctx.fill();
    /// let commands = ctx.finish();
    /// assert_eq!(commands.len(), 1);
    /// ```
    pub fn finish(self) -> Vec<CanvasCommand> {
        self.commands
    }
}

impl Default for CanvasContext {
    fn default() -> Self {
        Self::new()
    }
}

/// Runtime state of a canvas node, shared between the tree and the pipeline.
pub(crate) struct CanvasState {
    /// Incremented by the invalidation effect when a tracked signal changes.
    pub(crate) generation: Cell<u64>,
    /// Reactive observer the pipeline commits draw dependencies to.
    pub(crate) effect_id: Cell<Option<EntityId>>,
}

/// Type of the callback stored in a [`CanvasDraw`].
pub(crate) type CanvasDrawFn = dyn Fn(&mut CanvasContext, Size);

/// A canvas draw closure stored on a canvas node.
///
/// Wraps the application closure together with the runtime state the frame
/// pipeline uses for dependency tracking. The pipeline invokes the closure
/// after layout with the content size; signals read inside the closure are
/// tracked and trigger a redraw (not a layout) when they change.
///
/// Create one `CanvasDraw` per mounted canvas node: cloning shares the
/// dependency-tracking state, so two nodes mounting the same clone would
/// invalidate only the first.
///
/// # Example
///
/// ```rust
/// use rui_core::canvas::{CanvasContext, CanvasDraw};
/// use rui_core::geom::Point;
/// use rui_style::Rgba;
///
/// let draw = CanvasDraw::new(|ctx: &mut CanvasContext, size| {
///     ctx.set_fill(Rgba::BLACK);
///     ctx.move_to(Point::new(0.0, 0.0));
///     ctx.line_to(Point::new(size.width, size.height));
///     ctx.fill();
/// });
/// ```
#[derive(Clone)]
pub struct CanvasDraw {
    callback: Rc<CanvasDrawFn>,
    /// Runtime state shared with the frame pipeline.
    pub(crate) state: Rc<CanvasState>,
}

impl fmt::Debug for CanvasDraw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CanvasDraw(..)")
    }
}

impl CanvasDraw {
    /// Creates a canvas draw closure.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::canvas::{CanvasContext, CanvasDraw};
    ///
    /// let draw = CanvasDraw::new(|ctx: &mut CanvasContext, size| {
    ///     let _ = (ctx, size);
    /// });
    /// ```
    pub fn new(draw: impl Fn(&mut CanvasContext, Size) + 'static) -> Self {
        Self {
            callback: Rc::new(draw),
            state: Rc::new(CanvasState {
                generation: Cell::new(0),
                effect_id: Cell::new(None),
            }),
        }
    }

    /// Runs the draw closure with the given context and content size.
    pub(crate) fn invoke(&self, ctx: &mut CanvasContext, size: Size) {
        (self.callback)(ctx, size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn triangle(ctx: &mut CanvasContext) {
        ctx.move_to(Point::new(0.0, 0.0));
        ctx.line_to(Point::new(10.0, 0.0));
        ctx.line_to(Point::new(5.0, 10.0));
        ctx.close_path();
    }

    #[test]
    fn fill_captures_paint_of_the_moment_and_keeps_path() {
        let mut ctx = CanvasContext::new();
        triangle(&mut ctx);
        ctx.set_fill(Rgba::new(1.0, 0.0, 0.0, 1.0));
        ctx.fill();
        // The path persists after fill(); a new paint applies to the same path.
        ctx.set_fill(Rgba::new(0.0, 0.0, 1.0, 1.0));
        ctx.fill();
        let commands = ctx.finish();
        assert_eq!(commands.len(), 2);
        for (command, expected) in commands
            .iter()
            .zip([Rgba::new(1.0, 0.0, 0.0, 1.0), Rgba::new(0.0, 0.0, 1.0, 1.0)])
        {
            let CanvasCommand::Path(path) = command else {
                panic!("expected path command");
            };
            assert_eq!(path.commands.len(), 4);
            assert_eq!(path.fill, Some(Brush::Solid(expected)));
            assert_eq!(path.stroke, None);
        }
    }

    #[test]
    fn stroke_captures_stroke_of_the_moment() {
        let mut ctx = CanvasContext::new();
        ctx.set_stroke(Rgba::BLACK, 3.0);
        ctx.set_line_cap(LineCap::Round);
        ctx.set_line_join(LineJoin::Round);
        triangle(&mut ctx);
        ctx.stroke();
        let commands = ctx.finish();
        let [CanvasCommand::Path(path)] = commands.as_slice() else {
            panic!("expected one path command");
        };
        let stroke = path.stroke.expect("stroke recorded");
        assert_eq!(stroke.width, 3.0);
        assert_eq!(stroke.line_cap, LineCap::Round);
        assert_eq!(stroke.line_join, LineJoin::Round);
        assert_eq!(path.fill, None);
    }

    #[test]
    fn fill_and_stroke_captures_both_paints() {
        let mut ctx = CanvasContext::new();
        ctx.set_fill(Rgba::WHITE);
        ctx.set_stroke(Rgba::BLACK, 1.0);
        triangle(&mut ctx);
        ctx.fill_and_stroke();
        let commands = ctx.finish();
        let [CanvasCommand::Path(path)] = commands.as_slice() else {
            panic!("expected one path command");
        };
        assert_eq!(path.fill, Some(Brush::Solid(Rgba::WHITE)));
        assert!(path.stroke.is_some());
    }

    #[test]
    fn begin_path_clears_the_current_path() {
        let mut ctx = CanvasContext::new();
        ctx.set_fill(Rgba::BLACK);
        triangle(&mut ctx);
        ctx.fill();
        ctx.begin_path();
        // Empty path: fill() records nothing.
        ctx.fill();
        ctx.move_to(Point::new(1.0, 1.0));
        ctx.fill();
        let commands = ctx.finish();
        assert_eq!(commands.len(), 2);
        let CanvasCommand::Path(second) = &commands[1] else {
            panic!("expected path command");
        };
        assert_eq!(second.commands.len(), 1);
    }

    #[test]
    fn commands_are_recorded_in_call_order() {
        let mut ctx = CanvasContext::new();
        ctx.set_fill(Rgba::BLACK);
        ctx.set_stroke(Rgba::WHITE, 1.0);
        triangle(&mut ctx);
        ctx.fill();
        ctx.stroke();
        ctx.fill_text(
            "Hi",
            Point::new(0.0, 12.0),
            TextStyle::new(12.0, Rgba::BLACK),
        );
        let commands = ctx.finish();
        assert_eq!(commands.len(), 3);
        assert!(matches!(commands[0], CanvasCommand::Path(_)));
        assert!(matches!(commands[1], CanvasCommand::Path(_)));
        assert!(matches!(commands[2], CanvasCommand::Text(_)));
    }

    #[test]
    fn fill_text_records_text_command() {
        let mut ctx = CanvasContext::new();
        ctx.fill_text(
            "Hello",
            Point::new(4.0, 16.0),
            TextStyle::new(16.0, Rgba::new(0.0, 0.0, 1.0, 1.0)),
        );
        let commands = ctx.finish();
        let [CanvasCommand::Text(text)] = commands.as_slice() else {
            panic!("expected one text command");
        };
        assert_eq!(text.text, "Hello");
        assert_eq!(text.origin, Point::new(4.0, 16.0));
        assert_eq!(text.style.font_size, 16.0);
    }

    #[test]
    fn empty_path_records_nothing() {
        let mut ctx = CanvasContext::new();
        ctx.set_fill(Rgba::BLACK);
        ctx.set_stroke(Rgba::BLACK, 1.0);
        ctx.fill();
        ctx.stroke();
        ctx.fill_and_stroke();
        assert!(ctx.finish().is_empty());
    }
}
