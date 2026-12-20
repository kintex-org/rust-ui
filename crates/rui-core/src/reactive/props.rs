//! Reactive property bindings and component callbacks.

use std::fmt;
use std::sync::Arc;

use super::graph::{Memo, Signal, untrack};
use crate::scene::{EncodedImage, Image, ImageSrc};

/// A property that is either a static value, a signal, a memo, or a closure.
///
/// Used by view builders to accept both static and reactive inputs.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::{signal, Prop};
///
/// let title = signal(String::from("Hello"));
/// let prop: Prop<String> = title.into();
/// assert_eq!(prop.get(), "Hello");
/// ```
pub enum Prop<T> {
    /// Static value.
    Value(T),
    /// Reactive signal.
    Signal(Signal<T>),
    /// Derived reactive value.
    Memo(Memo<T>),
    /// Arbitrary closure evaluated on read.
    Closure(Arc<dyn Fn() -> T>),
}

impl<T> Clone for Prop<T>
where
    T: Clone,
{
    fn clone(&self) -> Self {
        match self {
            Self::Value(value) => Self::Value(value.clone()),
            Self::Signal(signal) => Self::Signal(*signal),
            Self::Memo(memo) => Self::Memo(*memo),
            Self::Closure(f) => Self::Closure(f.clone()),
        }
    }
}

impl<T> fmt::Debug for Prop<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Value(_) => f.write_str("Prop::Value(..)"),
            Self::Signal(signal) => write!(f, "Prop::Signal({signal:?})"),
            Self::Memo(memo) => write!(f, "Prop::Memo({memo:?})"),
            Self::Closure(_) => f.write_str("Prop::Closure(..)"),
        }
    }
}

impl<T> Prop<T> {
    /// Creates a static value property.
    ///
    /// ```rust
    /// use rui_core::reactive::Prop;
    ///
    /// let prop = Prop::value(3_u32);
    /// assert_eq!(prop.get(), 3);
    /// ```
    pub fn value(value: T) -> Self {
        Self::Value(value)
    }

    /// Creates a signal-backed property.
    ///
    /// ```rust
    /// use rui_core::reactive::{signal, Prop};
    ///
    /// let prop = Prop::signal(signal(1_u8));
    /// assert_eq!(prop.get(), 1);
    /// ```
    pub fn signal(signal: Signal<T>) -> Self {
        Self::Signal(signal)
    }

    /// Creates a memo-backed property.
    ///
    /// ```rust
    /// use rui_core::reactive::{memo, Prop};
    ///
    /// let prop = Prop::memo(memo(|| 7_u8));
    /// assert_eq!(prop.get(), 7);
    /// ```
    pub fn memo(memo: Memo<T>) -> Self {
        Self::Memo(memo)
    }

    /// Creates a closure-backed property.
    ///
    /// ```rust
    /// use rui_core::reactive::Prop;
    ///
    /// let prop = Prop::closure(|| String::from("dynamic"));
    /// assert_eq!(prop.get(), "dynamic");
    /// ```
    pub fn closure(f: impl Fn() -> T + 'static) -> Self
    where
        T: 'static,
    {
        Self::Closure(Arc::new(f))
    }

    /// Returns whether the property is a static value that can never change.
    pub(crate) fn is_value(&self) -> bool {
        matches!(self, Self::Value(_))
    }

    /// Evaluates the property.
    ///
    /// ```rust
    /// use rui_core::reactive::Prop;
    ///
    /// assert_eq!(Prop::Value(5_u8).get(), 5);
    /// ```
    pub fn get(&self) -> T
    where
        T: Clone + 'static,
    {
        match self {
            Self::Value(value) => value.clone(),
            Self::Signal(signal) => signal.get(),
            Self::Memo(memo) => memo.get(),
            Self::Closure(f) => f(),
        }
    }

    /// Borrows the property value for the duration of the closure and tracks
    /// reactive reads.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::{Prop, signal};
    ///
    /// let items = signal(vec![1_u32, 2, 3]);
    /// let prop: Prop<Vec<u32>> = Prop::signal(items);
    /// assert_eq!(prop.with(|values| values.len()), 3);
    /// ```
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R
    where
        T: 'static,
    {
        match self {
            Self::Value(value) => f(value),
            Self::Signal(signal) => signal.with(f),
            Self::Memo(memo) => memo.with(f),
            Self::Closure(closure) => f(&closure()),
        }
    }

    /// Borrows the property value for the duration of the closure without
    /// tracking reactive reads.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::{Prop, signal};
    ///
    /// let items = signal(vec![1_u32, 2, 3]);
    /// let prop: Prop<Vec<u32>> = Prop::signal(items);
    /// assert_eq!(prop.with_untracked(|values| values.len()), 3);
    /// ```
    pub fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R
    where
        T: 'static,
    {
        match self {
            Self::Value(value) => f(value),
            Self::Signal(signal) => signal.with_untracked(f),
            Self::Memo(memo) => memo.with_untracked(f),
            Self::Closure(closure) => f(&untrack(|| closure())),
        }
    }
}

impl<T> From<T> for Prop<T> {
    fn from(value: T) -> Self {
        Self::Value(value)
    }
}

impl<T> From<Signal<T>> for Prop<T> {
    fn from(signal: Signal<T>) -> Self {
        Self::Signal(signal)
    }
}

impl<T> From<Memo<T>> for Prop<T> {
    fn from(memo: Memo<T>) -> Self {
        Self::Memo(memo)
    }
}

impl From<&'static str> for Prop<String> {
    fn from(value: &'static str) -> Self {
        Self::Value(String::from(value))
    }
}

/// Type-erased callback handle with an optional argument type.
///
/// For a no-argument callback use [`Callback::from_fn`] or construct with
/// `Callback::<()>::new(|()| ...)`. The default argument type is `()`.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::Callback;
/// use std::cell::Cell;
/// use std::rc::Rc;
///
/// let seen = Rc::new(Cell::new(0_u32));
/// let target = seen.clone();
/// let cb = Callback::new(move |value: u32| target.set(value));
/// cb.call(9);
/// assert_eq!(seen.get(), 9);
///
/// let no_args: Callback = Callback::from_fn(|| {});
/// no_args.invoke();
/// ```
pub struct Callback<A = ()> {
    f: Arc<dyn Fn(A)>,
}

impl<A> Clone for Callback<A> {
    fn clone(&self) -> Self {
        Self { f: self.f.clone() }
    }
}

impl<A> fmt::Debug for Callback<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Callback(..)")
    }
}

impl<A> Callback<A> {
    /// Creates a callback from a closure.
    ///
    /// ```rust
    /// use rui_core::reactive::Callback;
    ///
    /// let cb = Callback::new(|value: i32| assert_eq!(value, 2));
    /// cb.call(2);
    /// ```
    pub fn new(f: impl Fn(A) + 'static) -> Self {
        Self { f: Arc::new(f) }
    }

    /// Invokes the callback.
    ///
    /// ```rust
    /// use rui_core::reactive::Callback;
    ///
    /// let cb = Callback::new(|_: i32| {});
    /// cb.call(1);
    /// ```
    pub fn call(&self, arg: A) {
        (self.f)(arg);
    }
}

impl Callback<()> {
    /// Creates a no-argument callback from a closure.
    ///
    /// ```rust
    /// use rui_core::reactive::Callback;
    ///
    /// let cb = Callback::from_fn(|| {});
    /// cb.invoke();
    /// ```
    pub fn from_fn(f: impl Fn() + 'static) -> Self {
        Self {
            f: Arc::new(move |()| f()),
        }
    }

    /// Invokes a no-argument callback.
    ///
    /// ```rust
    /// use rui_core::reactive::Callback;
    ///
    /// let cb = Callback::from_fn(|| {});
    /// cb.invoke();
    /// ```
    pub fn invoke(&self) {
        self.call(());
    }
}

/// Marker type selecting the plain-value implementation of `IntoProp`.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::ValueTag;
///
/// let _ = ValueTag;
/// ```
pub struct ValueTag;

/// Marker type selecting the `Signal` implementation of `IntoProp`.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::SignalTag;
///
/// let _ = SignalTag;
/// ```
pub struct SignalTag;

/// Marker type selecting the `Memo` implementation of `IntoProp`.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::MemoTag;
///
/// let _ = MemoTag;
/// ```
pub struct MemoTag;

/// Marker type selecting the stored `Prop` implementation of `IntoProp`.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::PropTag;
///
/// let _ = PropTag;
/// ```
pub struct PropTag;

/// Marker type selecting the closure implementation of `IntoProp`.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::ClosureTag;
///
/// let _ = ClosureTag;
/// ```
pub struct ClosureTag;

/// Marker type selecting the `&'static str` to `String` conversion of `IntoProp`.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::StrTag;
///
/// let _ = StrTag;
/// ```
pub struct StrTag;

/// Marker type selecting plain and string conversions to [`ImageSrc`].
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::ImageSrcTag;
///
/// let _ = ImageSrcTag;
/// ```
pub struct ImageSrcTag;

/// Marker type selecting closure conversions returning a string to [`ImageSrc`].
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::ImageClosureTag;
///
/// let _ = ImageClosureTag;
/// ```
pub struct ImageClosureTag;

/// Marker type selecting attribute conversions from plain values.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::AttrTag;
///
/// let _ = AttrTag;
/// ```
pub struct AttrTag;

/// Marker type selecting attribute conversions from signals.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::AttrSignalTag;
///
/// let _ = AttrSignalTag;
/// ```
pub struct AttrSignalTag;

/// Marker type selecting attribute conversions from memos.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::AttrMemoTag;
///
/// let _ = AttrMemoTag;
/// ```
pub struct AttrMemoTag;

/// Marker type selecting attribute conversions from closures.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::AttrClosureTag;
///
/// let _ = AttrClosureTag;
/// ```
pub struct AttrClosureTag;

/// Conversion trait implemented by view properties that accept static values,
/// signals, memos, stored properties, or closures.
///
/// The `Marker` type parameter keeps the implementations apart so a plain value
/// can never overlap with the reactive wrappers. Builder methods take
/// `impl IntoProp<T, M>` and therefore accept all of these forms.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::{IntoProp, Prop, memo, signal};
///
/// let plain: Prop<u32> = 1_u32.into_prop();
/// let reactive = signal(2_u32);
/// let from_signal: Prop<u32> = reactive.into_prop();
/// let derived = memo(move || reactive.get() + 1);
/// let from_memo: Prop<u32> = derived.into_prop();
/// let from_closure: Prop<u32> = (|| 3_u32).into_prop();
/// assert_eq!(plain.get(), 1);
/// assert_eq!(from_signal.get(), 2);
/// assert_eq!(from_memo.get(), 3);
/// assert_eq!(from_closure.get(), 3);
/// ```
pub trait IntoProp<T, Marker> {
    /// Converts the value into a property binding.
    ///
    /// ```rust
    /// use rui_core::reactive::{IntoProp, Prop};
    ///
    /// let prop: Prop<u8> = 7_u8.into_prop();
    /// assert_eq!(prop.get(), 7);
    /// ```
    fn into_prop(self) -> Prop<T>;
}

impl<T: 'static> IntoProp<T, ValueTag> for T {
    fn into_prop(self) -> Prop<T> {
        Prop::Value(self)
    }
}

impl<T: 'static> IntoProp<T, SignalTag> for Signal<T> {
    fn into_prop(self) -> Prop<T> {
        Prop::Signal(self)
    }
}

impl<T: 'static> IntoProp<T, MemoTag> for Memo<T> {
    fn into_prop(self) -> Prop<T> {
        Prop::Memo(self)
    }
}

impl<T: 'static> IntoProp<T, PropTag> for Prop<T> {
    fn into_prop(self) -> Prop<T> {
        self
    }
}

impl<T: 'static, F: Fn() -> T + 'static> IntoProp<T, ClosureTag> for F {
    fn into_prop(self) -> Prop<T> {
        Prop::closure(self)
    }
}

impl IntoProp<String, StrTag> for &'static str {
    fn into_prop(self) -> Prop<String> {
        Prop::Value(String::from(self))
    }
}

impl IntoProp<ImageSrc, ImageSrcTag> for &'static str {
    fn into_prop(self) -> Prop<ImageSrc> {
        Prop::Value(ImageSrc::from(self))
    }
}

impl IntoProp<ImageSrc, ImageSrcTag> for String {
    fn into_prop(self) -> Prop<ImageSrc> {
        Prop::Value(ImageSrc::from(self))
    }
}

impl IntoProp<ImageSrc, ImageSrcTag> for Arc<str> {
    fn into_prop(self) -> Prop<ImageSrc> {
        Prop::Value(ImageSrc::from(self))
    }
}

impl IntoProp<ImageSrc, ImageSrcTag> for Image {
    fn into_prop(self) -> Prop<ImageSrc> {
        Prop::Value(ImageSrc::from(self))
    }
}

impl IntoProp<ImageSrc, ImageSrcTag> for Arc<Image> {
    fn into_prop(self) -> Prop<ImageSrc> {
        Prop::Value(ImageSrc::from(self))
    }
}

impl IntoProp<ImageSrc, ImageSrcTag> for Arc<[u8]> {
    fn into_prop(self) -> Prop<ImageSrc> {
        Prop::Value(ImageSrc::from(self))
    }
}

impl IntoProp<ImageSrc, ImageSrcTag> for EncodedImage {
    fn into_prop(self) -> Prop<ImageSrc> {
        Prop::Value(ImageSrc::from(self))
    }
}

impl IntoProp<ImageSrc, ImageSrcTag> for Signal<String> {
    fn into_prop(self) -> Prop<ImageSrc> {
        Prop::closure(move || ImageSrc::from(self.get()))
    }
}

impl IntoProp<ImageSrc, ImageSrcTag> for Memo<String> {
    fn into_prop(self) -> Prop<ImageSrc> {
        Prop::closure(move || ImageSrc::from(self.get()))
    }
}

impl IntoProp<ImageSrc, ImageSrcTag> for Prop<String> {
    fn into_prop(self) -> Prop<ImageSrc> {
        Prop::closure(move || ImageSrc::from(self.get()))
    }
}

impl<F> IntoProp<ImageSrc, ImageClosureTag> for F
where
    F: Fn() -> String + 'static,
{
    fn into_prop(self) -> Prop<ImageSrc> {
        Prop::closure(move || ImageSrc::from(self()))
    }
}

/// Conversion of a value into an optional attribute string.
///
/// Strings become `Some(value)`, `true` becomes `Some("true")`, and `false`
/// becomes `None` so the attribute is removed.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::AttrValue;
///
/// assert_eq!("open".into_attr_value(), Some(String::from("open")));
/// assert_eq!(String::from("x").into_attr_value(), Some(String::from("x")));
/// assert_eq!(true.into_attr_value(), Some(String::from("true")));
/// assert_eq!(false.into_attr_value(), None);
/// ```
pub trait AttrValue {
    /// Converts the value into an optional attribute value.
    ///
    /// ```rust
    /// use rui_core::reactive::AttrValue;
    ///
    /// assert_eq!(false.into_attr_value(), None);
    /// ```
    fn into_attr_value(self) -> Option<String>;
}

impl AttrValue for &'static str {
    fn into_attr_value(self) -> Option<String> {
        Some(String::from(self))
    }
}

impl AttrValue for String {
    fn into_attr_value(self) -> Option<String> {
        Some(self)
    }
}

impl AttrValue for bool {
    fn into_attr_value(self) -> Option<String> {
        if self {
            Some(String::from("true"))
        } else {
            None
        }
    }
}

impl<T: AttrValue + 'static> IntoProp<Option<String>, AttrTag> for T {
    fn into_prop(self) -> Prop<Option<String>> {
        Prop::Value(self.into_attr_value())
    }
}

impl<T: AttrValue + Clone + 'static> IntoProp<Option<String>, AttrSignalTag> for Signal<T> {
    fn into_prop(self) -> Prop<Option<String>> {
        Prop::closure(move || self.get().into_attr_value())
    }
}

impl<T: AttrValue + Clone + 'static> IntoProp<Option<String>, AttrMemoTag> for Memo<T> {
    fn into_prop(self) -> Prop<Option<String>> {
        Prop::closure(move || self.get().into_attr_value())
    }
}

impl<F, T> IntoProp<Option<String>, AttrClosureTag> for F
where
    F: Fn() -> T + 'static,
    T: AttrValue + 'static,
{
    fn into_prop(self) -> Prop<Option<String>> {
        Prop::closure(move || self().into_attr_value())
    }
}

/// Marker type selecting a stored `Callback` in `IntoCallback`.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::CallbackTag;
///
/// let _ = CallbackTag;
/// ```
pub struct CallbackTag;

/// Marker type selecting a closure with an argument in `IntoCallback`.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::FnArgTag;
///
/// let _ = FnArgTag;
/// ```
pub struct FnArgTag;

/// Marker type selecting a zero-argument closure in `IntoCallback`.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::FnZeroTag;
///
/// let _ = FnZeroTag;
/// ```
pub struct FnZeroTag;

/// Conversion trait for component callbacks.
///
/// Accepts an existing `Callback` as well as closures implementing `Fn()` for
/// no-argument callbacks and `Fn(A)` for callbacks with one argument.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::{Callback, IntoCallback};
/// use std::cell::Cell;
/// use std::rc::Rc;
///
/// let seen = Rc::new(Cell::new(0_u32));
/// let target = seen.clone();
/// let callback: Callback<()> = (move || target.set(target.get() + 1)).into_callback();
/// callback.invoke();
/// assert_eq!(seen.get(), 1);
///
/// let with_arg: Callback<u32> = (|value: u32| assert_eq!(value, 4)).into_callback();
/// with_arg.call(4);
/// ```
pub trait IntoCallback<A, Marker> {
    /// Converts the value into a callback.
    ///
    /// ```rust
    /// use rui_core::reactive::{Callback, IntoCallback};
    ///
    /// let cb: Callback = (|| {}).into_callback();
    /// cb.invoke();
    /// ```
    fn into_callback(self) -> Callback<A>;
}

impl<A: 'static> IntoCallback<A, CallbackTag> for Callback<A> {
    fn into_callback(self) -> Callback<A> {
        self
    }
}

impl<A: 'static, F: Fn(A) + 'static> IntoCallback<A, FnArgTag> for F {
    fn into_callback(self) -> Callback<A> {
        Callback::new(self)
    }
}

impl<F: Fn() + 'static> IntoCallback<(), FnZeroTag> for F {
    fn into_callback(self) -> Callback<()> {
        Callback::from_fn(self)
    }
}
