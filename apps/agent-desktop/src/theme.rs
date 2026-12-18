//! Light/dark class pairs for the app, selected by the app's own `dark`
//! signal.
//!
//! The facade exposes no runtime dark-mode override for applications: the
//! tree's dark flag is driven by the platform (the operating system theme),
//! and `dark:` variants follow that flag. So that the settings switch can
//! really re-theme the running app in both the window and headless tests,
//! this app picks its color classes from its own signal instead. Layout,
//! spacing, radius, and typography utilities stay static and come from the
//! theme tokens as usual.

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
    /// use agent_desktop::theme::Classes;
    /// use rui::prelude::*;
    ///
    /// const PAIR: Classes = Classes::new(tw!("bg-white"), tw!("bg-zinc-950"));
    /// ```
    pub const fn new(light: Class, dark: Class) -> Self {
        Self { light, dark }
    }

    /// Returns the class for the given theme flag.
    pub fn get(&self, dark: bool) -> Class {
        if dark {
            self.dark.clone()
        } else {
            self.light.clone()
        }
    }

    /// Returns a reactive closure yielding the class of the active theme.
    pub fn reactive(self, dark: Signal<bool>) -> impl Fn() -> Class {
        move || self.get(dark.get())
    }

    /// Returns a reactive closure yielding `base` merged with the class of the
    /// active theme; the theme class wins on conflicts.
    pub fn merged(self, dark: Signal<bool>, base: Class) -> impl Fn() -> Class {
        move || base.clone().merge(self.get(dark.get()))
    }
}

/// The app root: window background and default text color.
pub const APP: Classes = Classes::new(
    tw!("bg-zinc-50 text-zinc-900"),
    tw!("bg-zinc-950 text-zinc-100"),
);

/// The sidebar surface and its right border.
pub const SIDEBAR: Classes = Classes::new(
    tw!("border-zinc-200 bg-zinc-100/80"),
    tw!("border-zinc-800 bg-zinc-900"),
);

/// The chat panel surface.
pub const PANEL: Classes = Classes::new(tw!("bg-white"), tw!("bg-zinc-950"));

/// Header bars and their bottom border.
pub const HEADER: Classes = Classes::new(
    tw!("border-zinc-200 bg-white"),
    tw!("border-zinc-800 bg-zinc-950"),
);

/// Secondary, muted text.
pub const MUTED: Classes = Classes::new(tw!("text-zinc-500"), tw!("text-zinc-400"));

/// A list row at rest.
pub const ROW: Classes = Classes::new(tw!("text-zinc-600"), tw!("text-zinc-400"));

/// A list row under the pointer.
pub const ROW_HOVER: Classes = Classes::new(
    tw!("hover:bg-zinc-200/70 hover:text-zinc-900"),
    tw!("hover:bg-zinc-800 hover:text-zinc-50"),
);

/// The selected list row: a soft accent wash; it carries its own hover
/// variants so the selection stays visible under the pointer.
pub const ROW_SELECTED: Classes = Classes::new(
    tw!("bg-indigo-50 text-indigo-900 hover:bg-indigo-50"),
    tw!("bg-indigo-500/15 text-indigo-100 hover:bg-indigo-500/15"),
);

/// The icon in front of a row at rest.
pub const ROW_ICON: Classes = Classes::new(tw!("text-zinc-400"), tw!("text-zinc-500"));

/// The icon in front of the selected row.
pub const ROW_ICON_SELECTED: Classes = Classes::new(tw!("text-indigo-600"), tw!("text-indigo-400"));

/// Text inputs and the composer, with the accent as focus ring.
pub const INPUT: Classes = Classes::new(
    tw!(
        "border-zinc-200 bg-white text-zinc-900 shadow-sm focus:border-indigo-500 focus:ring-2 focus:ring-indigo-500/25"
    ),
    tw!(
        "border-zinc-700 bg-zinc-900 text-zinc-100 focus:border-indigo-400 focus:ring-2 focus:ring-indigo-400/30"
    ),
);

/// The primary button (send, confirm).
pub const PRIMARY_BUTTON: Classes = Classes::new(
    tw!("bg-indigo-600 text-white shadow-sm hover:bg-indigo-500 active:bg-indigo-700"),
    tw!("bg-indigo-500 text-white shadow-sm hover:bg-indigo-400 active:bg-indigo-600"),
);

/// A quiet bordered button (cancel).
pub const QUIET_BUTTON: Classes = Classes::new(
    tw!("border-zinc-200 bg-white text-zinc-700 shadow-sm hover:bg-zinc-50 hover:text-zinc-900"),
    tw!("border-zinc-700 bg-zinc-900 text-zinc-200 hover:bg-zinc-800 hover:text-zinc-50"),
);

/// A quiet icon button.
pub const ICON_BUTTON: Classes = Classes::new(
    tw!("text-zinc-500 hover:bg-zinc-200/70 hover:text-zinc-900"),
    tw!("text-zinc-400 hover:bg-zinc-800 hover:text-zinc-50"),
);

/// The user message bubble.
pub const BUBBLE_USER: Classes = Classes::new(
    tw!("bg-indigo-600 text-white"),
    tw!("bg-indigo-500 text-white"),
);

/// The agent message bubble.
pub const BUBBLE_AGENT: Classes = Classes::new(
    tw!("bg-zinc-100 text-zinc-900"),
    tw!("bg-zinc-800/80 text-zinc-100"),
);

/// The agent avatar tile; equal in both themes.
pub const AVATAR: Class = tw!("bg-linear-to-br from-indigo-500 to-violet-600 text-white shadow-sm");

/// The brand tile at the top of the sidebar; equal in both themes.
pub const BRAND_TILE: Class =
    tw!("bg-linear-to-br from-indigo-500 to-violet-600 text-white shadow-sm");

/// The project pill in the chat header.
pub const PILL: Classes = Classes::new(
    tw!("bg-zinc-100 text-zinc-600"),
    tw!("bg-zinc-800 text-zinc-300"),
);

/// Code blocks inside messages: always dark, like an editor; the header
/// strip carries the language.
pub const CODE_HEAD: Class = tw!("bg-zinc-800 text-zinc-400");

/// The code area of a code block.
pub const CODE_BODY: Class = tw!("bg-zinc-900 text-zinc-100");

/// The border of a code block.
pub const CODE_BORDER: Classes = Classes::new(tw!("border-zinc-800"), tw!("border-zinc-700"));

/// Dialog and menu surfaces.
pub const SURFACE: Classes = Classes::new(
    tw!("border-zinc-200 bg-white text-zinc-900"),
    tw!("border-zinc-700 bg-zinc-900 text-zinc-100"),
);

/// A menu entry at rest.
pub const MENU_ITEM: Classes = Classes::new(
    tw!("text-zinc-700 hover:bg-zinc-100"),
    tw!("text-zinc-200 hover:bg-zinc-800"),
);

/// The destructive menu entry (delete).
pub const MENU_DESTRUCTIVE: Classes = Classes::new(
    tw!("text-red-600 hover:bg-red-50"),
    tw!("text-red-400 hover:bg-red-500/15"),
);

/// The modal backdrop behind dialogs; equal in both themes.
pub const BACKDROP: Class = tw!("bg-black/40");

/// The switch track.
pub const SWITCH_TRACK: Classes = Classes::new(
    tw!("bg-zinc-300 data-[state=checked]:bg-indigo-600"),
    tw!("bg-zinc-700 data-[state=checked]:bg-indigo-500"),
);

/// The switch thumb.
pub const SWITCH_THUMB: Classes = Classes::new(tw!("bg-white"), tw!("bg-white"));

/// The tab list background.
pub const TAB_LIST_BG: Classes = Classes::new(tw!("bg-zinc-100"), tw!("bg-zinc-800"));

/// The active tab trigger background.
pub const TAB_ACTIVE: Classes = Classes::new(
    tw!("text-zinc-600 data-[state=active]:bg-white data-[state=active]:text-zinc-900"),
    tw!("text-zinc-400 data-[state=active]:bg-zinc-900 data-[state=active]:text-zinc-50"),
);

/// The tooltip surface; equal in both themes.
pub const TOOLTIP: Class = tw!("rounded-md bg-zinc-900 px-2 py-1 text-xs text-zinc-50 shadow-lg");
