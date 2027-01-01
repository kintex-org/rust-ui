//! Variant conditions and resolution context.

/// Named viewport breakpoints following the Tailwind scale.
///
/// The breakpoint values are defaults; the theme can override them. The parser
/// therefore lowers breakpoint prefixes to `Condition::MinWidth` with the
/// resolved pixel value instead of storing the enum in the condition.
///
/// # Example
///
/// ```rust
/// use rui_style::Breakpoint;
///
/// assert_eq!(Breakpoint::Md.min_width(), 768.0);
/// assert_eq!(Breakpoint::from_prefix("2xl"), Some(Breakpoint::TwoXl));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Breakpoint {
    /// `sm:` with a minimum width of 640 px.
    Sm,
    /// `md:` with a minimum width of 768 px.
    Md,
    /// `lg:` with a minimum width of 1024 px.
    Lg,
    /// `xl:` with a minimum width of 1280 px.
    Xl,
    /// `2xl:` with a minimum width of 1536 px.
    TwoXl,
}

impl Breakpoint {
    /// Returns the default minimum window width in logical pixels for this breakpoint.
    ///
    /// ```rust
    /// use rui_style::Breakpoint;
    ///
    /// assert_eq!(Breakpoint::Sm.min_width(), 640.0);
    /// ```
    pub const fn min_width(self) -> f32 {
        match self {
            Self::Sm => 640.0,
            Self::Md => 768.0,
            Self::Lg => 1024.0,
            Self::Xl => 1280.0,
            Self::TwoXl => 1536.0,
        }
    }

    /// Parses the prefix used in classes such as `md:` or `2xl:`.
    ///
    /// ```rust
    /// use rui_style::Breakpoint;
    ///
    /// assert_eq!(Breakpoint::from_prefix("lg"), Some(Breakpoint::Lg));
    /// assert_eq!(Breakpoint::from_prefix("huge"), None);
    /// ```
    pub fn from_prefix(prefix: &str) -> Option<Self> {
        match prefix {
            "sm" => Some(Self::Sm),
            "md" => Some(Self::Md),
            "lg" => Some(Self::Lg),
            "xl" => Some(Self::Xl),
            "2xl" => Some(Self::TwoXl),
            _ => None,
        }
    }
}

/// Interactive states that can activate a styled element.
///
/// # Example
///
/// ```rust
/// use rui_style::States;
///
/// let states = States { hover: true, ..States::default() };
/// assert!(states.hover);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct States {
    /// Pointer is over the element or one of its descendants.
    pub hover: bool,
    /// Element has keyboard or pointer focus.
    pub focus: bool,
    /// Element has focus and the last input came from the keyboard.
    pub focus_visible: bool,
    /// Element is being pressed.
    pub active: bool,
    /// Element is disabled.
    pub disabled: bool,
    /// An ancestor marked as a group is hovered.
    pub group_hover: bool,
    /// The element is playing its exit animation: it was removed from a
    /// `For`, `Show`, or `Switch` item whose top element declares `exit:`
    /// classes, or it sits inside an exiting `Presence`.
    pub exiting: bool,
}

/// A style condition that decides when its declarations apply.
///
/// Conditions can be combined with `Condition::All`, which corresponds to
/// stacked prefixes such as `dark:hover:`. Combined conditions are constructible
/// in constants because the list is borrowed.
///
/// # Example
///
/// ```rust
/// use rui_style::{Condition, ResolveCx, States};
///
/// let cx = ResolveCx { states: States { hover: true, ..States::default() }, dark: true, ..ResolveCx::default() };
/// let combo = Condition::all(&[Condition::Dark, Condition::Hover]);
/// assert!(combo.matches(&cx));
/// ```
/// ```rust
/// use rui_style::{Breakpoint, Condition, ResolveCx};
///
/// let cx = ResolveCx { window_width: 800.0, ..ResolveCx::default() };
/// assert!(Condition::MinWidth(Breakpoint::Md.min_width()).matches(&cx));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Condition {
    /// Always applies.
    #[default]
    Always,
    /// `hover:` prefix.
    Hover,
    /// `focus:` prefix.
    Focus,
    /// `focus-visible:` prefix.
    FocusVisible,
    /// `active:` prefix.
    Active,
    /// `disabled:` prefix.
    Disabled,
    /// `dark:` prefix.
    Dark,
    /// `group-hover:` prefix.
    GroupHover,
    /// `motion-reduce:` prefix.
    MotionReduce,
    /// `exit:` prefix: applies while the element plays its exit animation.
    Exiting,
    /// Minimum viewport width in logical pixels, as produced by breakpoint prefixes.
    ///
    /// The parser resolves `md:` to `MinWidth(768.0)` using the theme's breakpoint
    /// token, so a theme can change breakpoints without changing the condition.
    MinWidth(f32),
    /// `data-[key=value]:` attribute prefix.
    Data {
        /// Attribute key without the `data-` prefix, for example `state`.
        key: &'static str,
        /// Expected attribute value, for example `open`.
        value: &'static str,
    },
    /// Conjunction of several conditions, as produced by stacked prefixes.
    All(&'static [Condition]),
}

impl Condition {
    /// Creates a `data-[key=value]:` condition from static strings.
    ///
    /// ```rust
    /// use rui_style::{Condition, ResolveCx};
    ///
    /// let cx = ResolveCx { attributes: &[("state", "open")], ..ResolveCx::default() };
    /// assert!(Condition::data("state", "open").matches(&cx));
    /// ```
    pub const fn data(key: &'static str, value: &'static str) -> Self {
        Self::Data { key, value }
    }

    /// Combines a static list of conditions.
    ///
    /// ```rust
    /// use rui_style::{Condition, ResolveCx, States};
    ///
    /// const DARK_HOVER: Condition = Condition::all(&[Condition::Dark, Condition::Hover]);
    /// let cx = ResolveCx { states: States { hover: true, ..States::default() }, dark: true, ..ResolveCx::default() };
    /// assert!(DARK_HOVER.matches(&cx));
    /// ```
    pub const fn all(conditions: &'static [Condition]) -> Self {
        Self::All(conditions)
    }

    /// Evaluates the condition against a resolution context.
    ///
    /// ```rust
    /// use rui_style::{Condition, ResolveCx};
    ///
    /// let cx = ResolveCx { dark: true, ..ResolveCx::default() };
    /// assert!(Condition::Dark.matches(&cx));
    /// assert!(!Condition::Hover.matches(&cx));
    /// ```
    pub fn matches(&self, cx: &ResolveCx<'_>) -> bool {
        match self {
            Self::Always => true,
            Self::Hover => cx.states.hover,
            Self::Focus => cx.states.focus,
            Self::FocusVisible => cx.states.focus_visible,
            Self::Active => cx.states.active,
            Self::Disabled => cx.states.disabled,
            Self::Dark => cx.dark,
            Self::GroupHover => cx.states.group_hover,
            Self::MotionReduce => cx.reduced_motion,
            Self::Exiting => cx.states.exiting,
            Self::MinWidth(min_width) => cx.window_width >= *min_width,
            Self::Data { key, value } => cx.attribute(key) == Some(*value),
            Self::All(conditions) => conditions.iter().all(|c| c.matches(cx)),
        }
    }
}

/// Context used to resolve classes into a computed style.
///
/// `attributes` holds `data-*` attributes with the `data-` prefix stripped.
///
/// # Example
///
/// ```rust
/// use rui_style::ResolveCx;
///
/// let cx = ResolveCx { window_width: 900.0, dark: true, ..ResolveCx::default() };
/// assert_eq!(cx.rem_px, 16.0);
/// assert_eq!(cx.attribute("missing"), None);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct ResolveCx<'a> {
    /// Interactive element states.
    pub states: States,
    /// `data-*` attributes, keyed without the `data-` prefix.
    pub attributes: &'a [(&'a str, &'a str)],
    /// Window width in logical pixels used for breakpoint conditions.
    pub window_width: f32,
    /// Whether the dark color scheme is active.
    pub dark: bool,
    /// Root font size in logical pixels.
    pub rem_px: f32,
    /// Whether reduced-motion preferences are active.
    pub reduced_motion: bool,
}

impl<'a> ResolveCx<'a> {
    /// Looks up a `data-*` attribute by its key without the `data-` prefix.
    ///
    /// ```rust
    /// use rui_style::ResolveCx;
    ///
    /// let cx = ResolveCx { attributes: &[("state", "open")], ..ResolveCx::default() };
    /// assert_eq!(cx.attribute("state"), Some("open"));
    /// ```
    pub fn attribute(&self, key: &str) -> Option<&'a str> {
        self.attributes
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| *v)
    }
}

impl Default for ResolveCx<'_> {
    fn default() -> Self {
        Self {
            states: States::default(),
            attributes: &[],
            window_width: 1024.0,
            dark: false,
            rem_px: 16.0,
            reduced_motion: false,
        }
    }
}
