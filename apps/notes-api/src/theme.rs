//! Light/dark class pairs for the app, selected by the app's own `dark`
//! signal.
//!
//! Like the other reference apps, this app picks its color classes from its
//! own signal instead of `dark:` variants: the facade gives apps no runtime
//! access to the tree's dark flag, which follows the operating system theme.
//!
//! The palette is neutral zinc with one indigo accent: the accent marks the
//! primary action, the selection, and the focus ring, everything else stays
//! quiet.

use rui::prelude::*;

/// A pair of classes, one for the light and one for the dark theme.
#[derive(Clone)]
pub struct Classes {
    /// The class applied while the light theme is active.
    pub light: Class,
    /// The class applied while the dark theme is active.
    pub dark: Class,
}

impl Classes {
    /// Creates a light/dark pair.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::theme::Classes;
    /// use rui::prelude::*;
    ///
    /// const PAIR: Classes = Classes::new(tw!("bg-white"), tw!("bg-zinc-950"));
    /// ```
    pub const fn new(light: Class, dark: Class) -> Self {
        Self { light, dark }
    }

    /// Returns the class for the given theme flag.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::theme::Classes;
    /// use rui::prelude::*;
    ///
    /// let pair = Classes::new(tw!("bg-white"), tw!("bg-zinc-950"));
    /// assert_eq!(pair.get(false).source, "bg-white");
    /// assert_eq!(pair.get(true).source, "bg-zinc-950");
    /// ```
    pub fn get(&self, dark: bool) -> Class {
        if dark {
            self.dark.clone()
        } else {
            self.light.clone()
        }
    }

    /// Returns a reactive closure yielding `base` merged with the class of the
    /// active theme; the theme class wins on conflicts.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::theme::Classes;
    /// use rui::prelude::*;
    ///
    /// let dark = signal(false);
    /// let pair = Classes::new(tw!("bg-white"), tw!("bg-zinc-950"));
    /// let class = pair.merged(dark, tw!("rounded-md"));
    /// assert_eq!(class().source, "rounded-md bg-white");
    /// ```
    pub fn merged(self, dark: Signal<bool>, base: Class) -> impl Fn() -> Class {
        move || base.clone().merge(self.get(dark.get()))
    }
}

/// The app root: window background and default text color.
pub const APP: Classes = Classes::new(
    tw!("bg-zinc-50 text-zinc-900"),
    tw!("bg-zinc-950 text-zinc-100"),
);

/// The detail surface and its borders.
pub const PANEL: Classes = Classes::new(
    tw!("border-zinc-200 bg-white"),
    tw!("border-zinc-800 bg-zinc-950"),
);

/// The list sidebar: a shade away from the detail surface.
pub const SIDEBAR: Classes = Classes::new(
    tw!("border-zinc-200 bg-zinc-50"),
    tw!("border-zinc-800 bg-zinc-900"),
);

/// The header bar and its border.
pub const BAR: Classes = Classes::new(
    tw!("border-zinc-200 bg-white"),
    tw!("border-zinc-800 bg-zinc-950"),
);

/// The footers (list footer and status bar) and their border.
pub const FOOTER: Classes = Classes::new(
    tw!("border-zinc-200 bg-zinc-50"),
    tw!("border-zinc-800 bg-zinc-900"),
);

/// Secondary, muted text.
pub const MUTED: Classes = Classes::new(tw!("text-zinc-500"), tw!("text-zinc-400"));

/// A list row at rest.
pub const ROW: Classes = Classes::new(tw!("text-zinc-700"), tw!("text-zinc-300"));

/// A list row under the pointer.
pub const ROW_HOVER: Classes = Classes::new(
    tw!("hover:bg-zinc-200/60 hover:text-zinc-900"),
    tw!("hover:bg-zinc-800 hover:text-zinc-50"),
);

/// The selected list row: a soft accent wash.
pub const ROW_SELECTED: Classes = Classes::new(
    tw!("bg-indigo-50 text-indigo-900 hover:bg-indigo-50"),
    tw!("bg-indigo-500/15 text-indigo-100 hover:bg-indigo-500/15"),
);

/// The icon in front of a note row: open notes stay quiet.
pub const ROW_ICON_OPEN: Classes = Classes::new(tw!("text-zinc-400"), tw!("text-zinc-500"));

/// The icon in front of a note row: finished notes use the accent.
pub const ROW_ICON_DONE: Classes = Classes::new(tw!("text-indigo-600"), tw!("text-indigo-400"));

/// Text inputs, with the accent as focus ring.
pub const INPUT: Classes = Classes::new(
    tw!(
        "border-zinc-200 bg-white text-zinc-900 shadow-sm focus:border-indigo-500 focus:ring-2 focus:ring-indigo-500/25"
    ),
    tw!(
        "border-zinc-700 bg-zinc-900 text-zinc-100 focus:border-indigo-400 focus:ring-2 focus:ring-indigo-400/30"
    ),
);

/// The primary button (new, save, retry).
pub const PRIMARY_BUTTON: Classes = Classes::new(
    tw!("bg-indigo-600 text-white shadow-sm hover:bg-indigo-500 active:bg-indigo-700"),
    tw!("bg-indigo-500 text-white shadow-sm hover:bg-indigo-400 active:bg-indigo-600"),
);

/// A quiet bordered button (cancel, load more).
pub const QUIET_BUTTON: Classes = Classes::new(
    tw!("border-zinc-200 bg-white text-zinc-700 shadow-sm hover:bg-zinc-50 hover:text-zinc-900"),
    tw!("border-zinc-700 bg-zinc-900 text-zinc-200 hover:bg-zinc-800 hover:text-zinc-50"),
);

/// A borderless icon button (theme switch).
pub const GHOST_BUTTON: Classes = Classes::new(
    tw!("text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900"),
    tw!("text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100"),
);

/// A soft destructive button (delete in the detail toolbar).
pub const DANGER_SOFT_BUTTON: Classes = Classes::new(
    tw!("bg-red-50 text-red-700 hover:bg-red-100"),
    tw!("bg-red-500/15 text-red-300 hover:bg-red-500/25"),
);

/// A solid destructive button (the confirmation in the delete dialog).
pub const DANGER_BUTTON: Classes = Classes::new(
    tw!("bg-red-600 text-white shadow-sm hover:bg-red-500 active:bg-red-700"),
    tw!("bg-red-500 text-white shadow-sm hover:bg-red-400 active:bg-red-600"),
);

/// Dialog surfaces.
pub const SURFACE: Classes = Classes::new(
    tw!("border-zinc-200 bg-white text-zinc-900"),
    tw!("border-zinc-700 bg-zinc-900 text-zinc-100"),
);

/// The modal backdrop behind dialogs; equal in both themes.
pub const BACKDROP: Class = tw!("bg-black/40");

/// Skeleton placeholders while loading.
pub const SKELETON: Classes = Classes::new(tw!("bg-zinc-200"), tw!("bg-zinc-800"));

/// The offline badge in the status bar.
pub const OFFLINE_BADGE: Classes = Classes::new(
    tw!("bg-red-100 text-red-700"),
    tw!("bg-red-500/20 text-red-300"),
);

/// Validation error text in the editor dialog.
pub const ERROR_TEXT: Classes = Classes::new(tw!("text-red-600"), tw!("text-red-400"));

/// The brand tile in the header.
pub const BRAND_TILE: Classes = Classes::new(
    tw!("bg-linear-to-br from-indigo-500 to-violet-600 text-white shadow-sm"),
    tw!("bg-linear-to-br from-indigo-500 to-violet-600 text-white shadow-sm"),
);

/// The pill that marks a finished note.
pub const PILL_DONE: Classes = Classes::new(
    tw!("bg-indigo-50 text-indigo-700"),
    tw!("bg-indigo-500/15 text-indigo-300"),
);

/// The pill that marks an open note.
pub const PILL_OPEN: Classes = Classes::new(
    tw!("bg-zinc-100 text-zinc-600"),
    tw!("bg-zinc-800 text-zinc-300"),
);
