//! Geometry primitives in logical pixels.

use std::ops::{Add, Mul, Neg, Sub};

/// A 2D point in logical pixels.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::Point;
///
/// let p = Point::new(3.0, 4.0);
/// assert_eq!(p.distance(Point::ZERO), 5.0);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    /// Horizontal coordinate.
    pub x: f32,
    /// Vertical coordinate.
    pub y: f32,
}

impl Point {
    /// Origin point `(0, 0)`.
    pub const ZERO: Self = Self::new(0.0, 0.0);

    /// Creates a point.
    ///
    /// ```rust
    /// use rui_core::geom::Point;
    ///
    /// assert_eq!(Point::new(1.0, 2.0), Point { x: 1.0, y: 2.0 });
    /// ```
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Creates a point with both coordinates set to `value`.
    ///
    /// ```rust
    /// use rui_core::geom::Point;
    ///
    /// assert_eq!(Point::splat(2.0), Point::new(2.0, 2.0));
    /// ```
    pub const fn splat(value: f32) -> Self {
        Self { x: value, y: value }
    }

    /// Euclidean distance between two points.
    ///
    /// ```rust
    /// use rui_core::geom::Point;
    ///
    /// assert_eq!(Point::new(0.0, 0.0).distance(Point::new(0.0, 2.0)), 2.0);
    /// ```
    pub fn distance(self, other: Self) -> f32 {
        ((other.x - self.x).powi(2) + (other.y - self.y).powi(2)).sqrt()
    }

    /// Linear interpolation towards `other` with clamped factor `t`.
    ///
    /// ```rust
    /// use rui_core::geom::Point;
    ///
    /// assert_eq!(Point::new(0.0, 0.0).lerp(Point::new(10.0, 20.0), 0.5), Point::new(5.0, 10.0));
    /// ```
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self::new(
            self.x + (other.x - self.x) * t,
            self.y + (other.y - self.y) * t,
        )
    }
}

impl Add for Point {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl Sub for Point {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self::Output {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl Mul<f32> for Point {
    type Output = Self;

    fn mul(self, rhs: f32) -> Self::Output {
        Self::new(self.x * rhs, self.y * rhs)
    }
}

impl Neg for Point {
    type Output = Self;

    fn neg(self) -> Self::Output {
        Self::new(-self.x, -self.y)
    }
}

/// A width and height in logical pixels.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::Size;
///
/// let size = Size::new(320.0, 180.0);
/// assert_eq!(size.area(), 57600.0);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    /// Width in logical pixels.
    pub width: f32,
    /// Height in logical pixels.
    pub height: f32,
}

impl Size {
    /// Zero size.
    pub const ZERO: Self = Self::new(0.0, 0.0);

    /// Creates a size.
    ///
    /// ```rust
    /// use rui_core::geom::Size;
    ///
    /// assert_eq!(Size::new(4.0, 5.0), Size { width: 4.0, height: 5.0 });
    /// ```
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }

    /// Creates a size with equal width and height.
    ///
    /// ```rust
    /// use rui_core::geom::Size;
    ///
    /// assert_eq!(Size::splat(8.0), Size::new(8.0, 8.0));
    /// ```
    pub const fn splat(value: f32) -> Self {
        Self {
            width: value,
            height: value,
        }
    }

    /// Area in square logical pixels.
    ///
    /// ```rust
    /// use rui_core::geom::Size;
    ///
    /// assert_eq!(Size::new(2.0, 3.0).area(), 6.0);
    /// ```
    pub fn area(self) -> f32 {
        self.width * self.height
    }

    /// Returns `true` when either dimension is zero or negative.
    ///
    /// ```rust
    /// use rui_core::geom::Size;
    ///
    /// assert!(Size::new(0.0, 10.0).is_empty());
    /// assert!(!Size::new(1.0, 1.0).is_empty());
    /// ```
    pub fn is_empty(self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }
}

/// Edge insets in logical pixels, ordered like CSS padding or margin.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::{Insets, Size};
///
/// let insets = Insets::symmetric(8.0, 4.0);
/// assert_eq!(insets.size(), Size::new(16.0, 8.0));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    /// Top edge.
    pub top: f32,
    /// Right edge.
    pub right: f32,
    /// Bottom edge.
    pub bottom: f32,
    /// Left edge.
    pub left: f32,
}

impl Insets {
    /// Zero insets.
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0, 0.0);

    /// Creates insets from top, right, bottom, and left values.
    ///
    /// ```rust
    /// use rui_core::geom::Insets;
    ///
    /// assert_eq!(Insets::new(1.0, 2.0, 3.0, 4.0).left, 4.0);
    /// ```
    pub const fn new(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }

    /// Creates insets with the same value on all four edges.
    ///
    /// ```rust
    /// use rui_core::geom::Insets;
    ///
    /// assert_eq!(Insets::all(2.0), Insets::new(2.0, 2.0, 2.0, 2.0));
    /// ```
    pub const fn all(value: f32) -> Self {
        Self::new(value, value, value, value)
    }

    /// Creates insets from horizontal and vertical values.
    ///
    /// ```rust
    /// use rui_core::geom::Insets;
    ///
    /// assert_eq!(Insets::symmetric(8.0, 4.0), Insets::new(4.0, 8.0, 4.0, 8.0));
    /// ```
    pub const fn symmetric(horizontal: f32, vertical: f32) -> Self {
        Self::new(vertical, horizontal, vertical, horizontal)
    }

    /// Total horizontal inset (left plus right).
    ///
    /// ```rust
    /// use rui_core::geom::Insets;
    ///
    /// assert_eq!(Insets::new(0.0, 3.0, 0.0, 4.0).horizontal(), 7.0);
    /// ```
    pub const fn horizontal(self) -> f32 {
        self.left + self.right
    }

    /// Total vertical inset (top plus bottom).
    ///
    /// ```rust
    /// use rui_core::geom::Insets;
    ///
    /// assert_eq!(Insets::new(3.0, 0.0, 4.0, 0.0).vertical(), 7.0);
    /// ```
    pub const fn vertical(self) -> f32 {
        self.top + self.bottom
    }

    /// Total size occupied by the insets.
    ///
    /// ```rust
    /// use rui_core::geom::{Insets, Size};
    ///
    /// assert_eq!(Insets::all(2.0).size(), Size::new(4.0, 4.0));
    /// ```
    pub const fn size(self) -> Size {
        Size::new(self.horizontal(), self.vertical())
    }
}

/// Corner radii in logical pixels, ordered clockwise from the top left.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::Corners;
///
/// let corners = Corners::all(6.0);
/// assert_eq!(corners.top_left, corners.bottom_right);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corners {
    /// Top-left radius.
    pub top_left: f32,
    /// Top-right radius.
    pub top_right: f32,
    /// Bottom-right radius.
    pub bottom_right: f32,
    /// Bottom-left radius.
    pub bottom_left: f32,
}

impl Corners {
    /// Zero radii.
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0, 0.0);

    /// Creates corners clockwise from the top left.
    ///
    /// ```rust
    /// use rui_core::geom::Corners;
    ///
    /// assert_eq!(Corners::new(1.0, 2.0, 3.0, 4.0).bottom_left, 4.0);
    /// ```
    pub const fn new(top_left: f32, top_right: f32, bottom_right: f32, bottom_left: f32) -> Self {
        Self {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
        }
    }

    /// Creates corners with the same radius everywhere.
    ///
    /// ```rust
    /// use rui_core::geom::Corners;
    ///
    /// assert_eq!(Corners::all(4.0), Corners::new(4.0, 4.0, 4.0, 4.0));
    /// ```
    pub const fn all(radius: f32) -> Self {
        Self::new(radius, radius, radius, radius)
    }
}

/// An axis-aligned rectangle in logical pixels.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::{Point, Rect, Size};
///
/// let rect = Rect::new(10.0, 20.0, 100.0, 50.0);
/// assert!(rect.contains(Point::new(50.0, 40.0)));
/// assert_eq!(rect.size, Size::new(100.0, 50.0));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// Top-left origin.
    pub origin: Point,
    /// Width and height.
    pub size: Size,
}

impl Rect {
    /// Zero rect at the origin.
    pub const ZERO: Self = Self::from_origin_size(Point::ZERO, Size::ZERO);

    /// Creates a rect from x, y, width, and height.
    ///
    /// ```rust
    /// use rui_core::geom::{Point, Rect, Size};
    ///
    /// let rect = Rect::new(1.0, 2.0, 3.0, 4.0);
    /// assert_eq!(rect.origin, Point::new(1.0, 2.0));
    /// assert_eq!(rect.size, Size::new(3.0, 4.0));
    /// ```
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self::from_origin_size(Point::new(x, y), Size::new(width, height))
    }

    /// Creates a rect from an origin and a size.
    ///
    /// ```rust
    /// use rui_core::geom::{Point, Rect, Size};
    ///
    /// let rect = Rect::from_origin_size(Point::new(1.0, 2.0), Size::new(3.0, 4.0));
    /// assert_eq!(rect.right(), 4.0);
    /// ```
    pub const fn from_origin_size(origin: Point, size: Size) -> Self {
        Self { origin, size }
    }

    /// Creates a rect from minimum and maximum corners.
    ///
    /// ```rust
    /// use rui_core::geom::{Point, Rect};
    ///
    /// let rect = Rect::from_min_max(Point::new(1.0, 2.0), Point::new(5.0, 8.0));
    /// assert_eq!(rect.size, rui_core::geom::Size::new(4.0, 6.0));
    /// ```
    pub const fn from_min_max(min: Point, max: Point) -> Self {
        Self::new(min.x, min.y, max.x - min.x, max.y - min.y)
    }

    /// Left edge.
    pub const fn left(self) -> f32 {
        self.origin.x
    }

    /// Top edge.
    pub const fn top(self) -> f32 {
        self.origin.y
    }

    /// Right edge.
    pub const fn right(self) -> f32 {
        self.origin.x + self.size.width
    }

    /// Bottom edge.
    pub const fn bottom(self) -> f32 {
        self.origin.y + self.size.height
    }

    /// Center point.
    ///
    /// ```rust
    /// use rui_core::geom::{Point, Rect};
    ///
    /// assert_eq!(Rect::new(0.0, 0.0, 10.0, 20.0).center(), Point::new(5.0, 10.0));
    /// ```
    pub fn center(self) -> Point {
        Point::new(
            self.origin.x + self.size.width * 0.5,
            self.origin.y + self.size.height * 0.5,
        )
    }

    /// Returns `true` when the point lies inside or on the edges of the rect.
    ///
    /// ```rust
    /// use rui_core::geom::{Point, Rect};
    ///
    /// let rect = Rect::new(0.0, 0.0, 10.0, 10.0);
    /// assert!(rect.contains(Point::new(10.0, 10.0)));
    /// assert!(!rect.contains(Point::new(11.0, 0.0)));
    /// ```
    pub fn contains(self, point: Point) -> bool {
        point.x >= self.left()
            && point.x <= self.right()
            && point.y >= self.top()
            && point.y <= self.bottom()
    }

    /// Returns a rect shrunk by the given insets.
    ///
    /// ```rust
    /// use rui_core::geom::{Insets, Rect};
    ///
    /// let rect = Rect::new(0.0, 0.0, 20.0, 20.0).inset(Insets::all(2.0));
    /// assert_eq!(rect, Rect::new(2.0, 2.0, 16.0, 16.0));
    /// ```
    pub fn inset(self, insets: Insets) -> Self {
        Self::new(
            self.origin.x + insets.left,
            self.origin.y + insets.top,
            (self.size.width - insets.horizontal()).max(0.0),
            (self.size.height - insets.vertical()).max(0.0),
        )
    }

    /// Returns a rect translated by `delta`.
    ///
    /// ```rust
    /// use rui_core::geom::{Point, Rect};
    ///
    /// let rect = Rect::new(0.0, 0.0, 10.0, 10.0).translate(Point::new(5.0, 6.0));
    /// assert_eq!(rect.origin, Point::new(5.0, 6.0));
    /// ```
    pub fn translate(self, delta: Point) -> Self {
        Self::from_origin_size(self.origin + delta, self.size)
    }
}

/// A 2D affine transform.
///
/// The coefficients follow the convention
/// `x' = m11 * x + m21 * y + m31` and `y' = m12 * x + m22 * y + m32`.
///
/// # Example
///
/// ```rust
/// use rui_core::geom::{Affine, Point};
///
/// let t = Affine::translate(10.0, 20.0);
/// assert_eq!(t.transform_point(Point::new(1.0, 2.0)), Point::new(11.0, 22.0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    /// Horizontal scale / first column x coefficient.
    pub m11: f32,
    /// Vertical shear / first column y coefficient.
    pub m12: f32,
    /// Horizontal shear / second column x coefficient.
    pub m21: f32,
    /// Vertical scale / second column y coefficient.
    pub m22: f32,
    /// Horizontal translation.
    pub m31: f32,
    /// Vertical translation.
    pub m32: f32,
}

impl Affine {
    /// Identity transform.
    pub const IDENTITY: Self = Self {
        m11: 1.0,
        m12: 0.0,
        m21: 0.0,
        m22: 1.0,
        m31: 0.0,
        m32: 0.0,
    };

    /// Creates a transform from the six coefficients.
    ///
    /// ```rust
    /// use rui_core::geom::Affine;
    ///
    /// assert_eq!(Affine::new(1.0, 0.0, 0.0, 1.0, 0.0, 0.0), Affine::IDENTITY);
    /// ```
    pub const fn new(m11: f32, m12: f32, m21: f32, m22: f32, m31: f32, m32: f32) -> Self {
        Self {
            m11,
            m12,
            m21,
            m22,
            m31,
            m32,
        }
    }

    /// Translation transform.
    ///
    /// ```rust
    /// use rui_core::geom::{Affine, Point};
    ///
    /// assert_eq!(Affine::translate(2.0, 3.0).transform_point(Point::ZERO), Point::new(2.0, 3.0));
    /// ```
    pub const fn translate(tx: f32, ty: f32) -> Self {
        Self::new(1.0, 0.0, 0.0, 1.0, tx, ty)
    }

    /// Uniform or non-uniform scale transform.
    ///
    /// ```rust
    /// use rui_core::geom::{Affine, Point};
    ///
    /// assert_eq!(Affine::scale(2.0, 3.0).transform_point(Point::new(1.0, 1.0)), Point::new(2.0, 3.0));
    /// ```
    pub const fn scale(sx: f32, sy: f32) -> Self {
        Self::new(sx, 0.0, 0.0, sy, 0.0, 0.0)
    }

    /// Clockwise rotation by `radians` (positive angles rotate x towards y).
    ///
    /// ```rust
    /// use rui_core::geom::{Affine, Point};
    ///
    /// let p = Affine::rotate(std::f32::consts::FRAC_PI_2).transform_point(Point::new(1.0, 0.0));
    /// assert!(p.x.abs() < 1.0e-5 && (p.y - 1.0).abs() < 1.0e-5);
    /// ```
    pub fn rotate(radians: f32) -> Self {
        let (sin, cos) = radians.sin_cos();
        Self::new(cos, sin, -sin, cos, 0.0, 0.0)
    }

    /// Transforms a point.
    ///
    /// ```rust
    /// use rui_core::geom::{Affine, Point};
    ///
    /// assert_eq!(Affine::IDENTITY.transform_point(Point::new(3.0, 4.0)), Point::new(3.0, 4.0));
    /// ```
    pub fn transform_point(self, point: Point) -> Point {
        Point::new(
            self.m11 * point.x + self.m21 * point.y + self.m31,
            self.m12 * point.x + self.m22 * point.y + self.m32,
        )
    }

    /// Returns the inverse transform, or `None` when the matrix is singular.
    ///
    /// ```rust
    /// use rui_core::geom::{Affine, Point};
    ///
    /// let t = Affine::translate(5.0, 0.0).then(Affine::scale(2.0, 2.0));
    /// let inverse = t.inverse().expect("invertible");
    /// assert_eq!(inverse.transform_point(t.transform_point(Point::new(1.0, 2.0))), Point::new(1.0, 2.0));
    /// ```
    pub fn inverse(self) -> Option<Self> {
        let det = self.m11 * self.m22 - self.m21 * self.m12;
        if det.abs() < 1.0e-12 {
            return None;
        }
        let inv = 1.0 / det;
        let m11 = self.m22 * inv;
        let m12 = -self.m12 * inv;
        let m21 = -self.m21 * inv;
        let m22 = self.m11 * inv;
        let m31 = -(m11 * self.m31 + m21 * self.m32);
        let m32 = -(m12 * self.m31 + m22 * self.m32);
        Some(Self {
            m11,
            m12,
            m21,
            m22,
            m31,
            m32,
        })
    }

    /// Returns the composition that applies `self` first and `next` second.
    ///
    /// ```rust
    /// use rui_core::geom::{Affine, Point};
    ///
    /// let t = Affine::translate(5.0, 0.0).then(Affine::scale(2.0, 2.0));
    /// assert_eq!(t.transform_point(Point::new(1.0, 0.0)), Point::new(12.0, 0.0));
    /// ```
    pub fn then(self, next: Self) -> Self {
        Self {
            m11: next.m11 * self.m11 + next.m21 * self.m12,
            m12: next.m12 * self.m11 + next.m22 * self.m12,
            m21: next.m11 * self.m21 + next.m21 * self.m22,
            m22: next.m12 * self.m21 + next.m22 * self.m22,
            m31: next.m11 * self.m31 + next.m21 * self.m32 + next.m31,
            m32: next.m12 * self.m31 + next.m22 * self.m32 + next.m32,
        }
    }
}

impl Default for Affine {
    fn default() -> Self {
        Self::IDENTITY
    }
}
