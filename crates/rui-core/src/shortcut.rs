//! Application-wide keyboard shortcuts with platform-aware labels.
//!
//! [`Shortcut`] parses the accelerator syntax used by [`MenuEntry`](crate::traits::MenuEntry)
//! and resolves `CmdOrCtrl` for a [`TextPlatform`]. Register a shortcut from a
//! component body with [`use_shortcut`]; the registration belongs to the
//! component's reactive scope and disappears together with it.
//!
//! Shortcuts fire while any element is focused and when nothing is focused.
//! Focused `KeyDown` handlers run first and can prevent the shortcut with
//! `prevent_default`; ESC first dismisses the topmost overlay; text fields keep
//! their editing keys and typing shortcuts; IME compositions and AltGr text
//! input never trigger shortcuts.
//!
//! # Example
//!
//! ```rust
//! use rui_core::events::{InputEvent, Key, KeyEvent, KeyState, Modifiers};
//! use rui_core::reactive::signal;
//! use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
//! use rui_core::tree::UiTree;
//! use rui_core::view::{SourceLocation, component, div};
//!
//! let fired = signal(false);
//! let flag = fired;
//! let shortcut = Shortcut::parse_for("CmdOrCtrl+K", TextPlatform::Linux).unwrap();
//! let mut tree = UiTree::new();
//! tree.mount_view(component(
//!     "Demo",
//!     SourceLocation::new("demo.rs", 1, 1),
//!     move || {
//!         use_shortcut(shortcut, move |_cx| {
//!             flag.set(true);
//!             true
//!         });
//!         div()
//!     },
//! ));
//! let mut event = KeyEvent::new(Key::Character(String::from("k")), KeyState::Pressed);
//! event.modifiers = Modifiers::new(false, true, false, false);
//! assert!(tree.handle_event(InputEvent::Key(event)));
//! assert!(fired.get());
//! ```

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::{Rc, Weak};
use std::sync::OnceLock;
use std::time::Instant;

use crate::events::{
    EventActions, InputEvent, Key, KeyEvent, KeyState, Modifiers, NamedKey, TimerAction, TimerId,
};
use crate::overlay::{OverlayContext, OverlayId};
use crate::reactive::{IntoProp, Prop, WeakOwner, on_cleanup, use_context};
use crate::traits::{Clipboard, UrlError, WindowCommand, validate_open_url};
use crate::tree::{NodeId, UiTree};

/// Platform conventions for shortcuts and text editing.
///
/// Word-wise navigation uses Option on macOS and Control elsewhere; clipboard
/// and history shortcuts use Command on macOS and Control elsewhere. The
/// primary selection is a Linux convention. [`TextPlatform::default`] follows
/// the compile target; tests pass an explicit platform to
/// [`Shortcut::parse_for`], [`Shortcut::label_for`], [`Shortcut::parts_for`]
/// and [`Shortcut::spoken_label_for`], or pin one with [`TextPlatform::pin`]
/// when a rendered view must look the same on every host.
///
/// # Example
///
/// ```rust
/// use rui_core::shortcut::TextPlatform;
///
/// assert_ne!(TextPlatform::MacOs, TextPlatform::Linux);
/// assert_eq!(TextPlatform::default(), {
///     if cfg!(target_os = "macos") {
///         TextPlatform::MacOs
///     } else if cfg!(target_os = "windows") {
///         TextPlatform::Windows
///     } else {
///         TextPlatform::Linux
///     }
/// });
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextPlatform {
    /// macOS conventions (Option/Command modifiers).
    MacOs,
    /// Linux conventions (Control modifier, primary selection).
    Linux,
    /// Windows conventions (Control modifier).
    Windows,
}

/// The platform pinned with [`TextPlatform::pin`], when a test pinned one.
static PINNED_PLATFORM: OnceLock<TextPlatform> = OnceLock::new();

impl Default for TextPlatform {
    fn default() -> Self {
        if let Some(pinned) = PINNED_PLATFORM.get() {
            return *pinned;
        }
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

impl TextPlatform {
    /// Pins the platform that [`TextPlatform::default`] returns for the rest
    /// of the process.
    ///
    /// Shortcut labels follow the host platform, so a view that shows them
    /// renders different pixels on macOS than on other systems. Snapshot
    /// tests pin the platform their goldens were recorded on, which keeps the
    /// pictures comparable on every host. Call it once at the start of the
    /// test, before any view is built. Pinning the same platform again is a
    /// no-op; pinning a different one panics.
    ///
    /// The example is `no_run` because the pin holds for the whole process
    /// and doc tests share one: a running example would change the platform
    /// other doc tests see.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui_core::shortcut::{Shortcut, TextPlatform};
    ///
    /// TextPlatform::pin(TextPlatform::MacOs);
    /// assert_eq!(TextPlatform::default(), TextPlatform::MacOs);
    /// assert_eq!(Shortcut::parse("CmdOrCtrl+K").unwrap().label(), "⌘K");
    /// ```
    pub fn pin(platform: TextPlatform) {
        if let Some(pinned) = PINNED_PLATFORM.get() {
            assert!(
                *pinned == platform,
                "TextPlatform::pin called with {platform:?} after {pinned:?} was already pinned"
            );
            return;
        }
        let _ = PINNED_PLATFORM.set(platform);
    }

    fn is_mac(&self) -> bool {
        matches!(self, Self::MacOs)
    }
}

/// Error returned when a shortcut string cannot be parsed.
///
/// The variant carries the offending token so diagnostics can name the bad
/// part of the input.
///
/// # Example
///
/// ```rust
/// use rui_core::shortcut::{Shortcut, ShortcutError};
///
/// let error = Shortcut::parse("Ctrl+NotAKey").unwrap_err();
/// assert_eq!(
///     error,
///     ShortcutError::UnknownKey {
///         token: String::from("NotAKey")
///     }
/// );
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShortcutError {
    /// The input is empty or only whitespace.
    Empty,
    /// A `+`-separated token is empty, as in `Ctrl+` or `Ctrl++`.
    EmptyToken {
        /// The full shortcut string.
        input: String,
    },
    /// A token before the key is not a known modifier.
    UnknownModifier {
        /// The unrecognized modifier token.
        token: String,
    },
    /// The key token is not a supported key name or character.
    UnknownKey {
        /// The unrecognized key token.
        token: String,
    },
}

impl fmt::Display for ShortcutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("shortcut must not be empty"),
            Self::EmptyToken { input } => write!(f, "empty token in shortcut {input:?}"),
            Self::UnknownModifier { token } => write!(f, "unknown shortcut modifier {token:?}"),
            Self::UnknownKey { token } => write!(f, "unknown shortcut key {token:?}"),
        }
    }
}

impl std::error::Error for ShortcutError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ShortcutKey {
    Named(NamedKey),
    Character(char),
}

/// A keyboard shortcut parsed from the native menu accelerator syntax.
///
/// Accepted modifiers are `Ctrl`/`Control`, `Alt`/`Option`, `Shift`,
/// `Cmd`/`Command`/`Meta`/`Super`, and `CmdOrCtrl` (with its aliases
/// `CommandOrControl`, `CommandOrCtrl`, `CmdOrCtrl`, and `CmdOrControl`).
/// `CmdOrCtrl` becomes Command on macOS and Control elsewhere; [`Shortcut::parse`]
/// uses the compile target and [`Shortcut::parse_for`] selects the platform
/// explicitly.
///
/// Keys accept named keys (`Escape`, `Enter`, `Space`, `Left`/`ArrowLeft`,
/// `F5`, and so on), code names (`KeyK`, `Digit1`), and single ASCII
/// characters.
///
/// # Example
///
/// ```rust
/// use rui_core::shortcut::{Shortcut, TextPlatform};
///
/// let shortcut = Shortcut::parse_for("CmdOrCtrl+Shift+K", TextPlatform::Linux).unwrap();
/// assert_eq!(shortcut.label_for(TextPlatform::Linux), "Ctrl+Shift+K");
/// assert_eq!(shortcut.menu_shortcut(), "Ctrl+Shift+K");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Shortcut {
    control: bool,
    alt: bool,
    shift: bool,
    meta: bool,
    key: ShortcutKey,
}

impl Shortcut {
    /// Parses a shortcut string using the compile target's platform conventions.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::shortcut::Shortcut;
    ///
    /// let shortcut = Shortcut::parse("Alt+T").unwrap();
    /// assert_eq!(shortcut.menu_shortcut(), "Alt+T");
    /// ```
    pub fn parse(input: &str) -> Result<Self, ShortcutError> {
        Self::parse_for(input, TextPlatform::default())
    }

    /// Parses a shortcut string for an explicit platform convention.
    ///
    /// Tests use the explicit platform to exercise macOS and non-macOS
    /// conventions on one host.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::shortcut::{Shortcut, TextPlatform};
    ///
    /// let mac = Shortcut::parse_for("CmdOrCtrl+K", TextPlatform::MacOs).unwrap();
    /// let linux = Shortcut::parse_for("CmdOrCtrl+K", TextPlatform::Linux).unwrap();
    /// assert_eq!(mac.label_for(TextPlatform::MacOs), "⌘K");
    /// assert_eq!(linux.label_for(TextPlatform::Linux), "Ctrl+K");
    /// assert_ne!(mac, linux);
    /// ```
    pub fn parse_for(input: &str, platform: TextPlatform) -> Result<Self, ShortcutError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(ShortcutError::Empty);
        }
        let tokens: Vec<&str> = trimmed.split('+').map(str::trim).collect();
        if tokens.iter().any(|token| token.is_empty()) {
            return Err(ShortcutError::EmptyToken {
                input: input.to_string(),
            });
        }
        let (key_token, modifier_tokens) = tokens.split_last().expect("non-empty tokens");
        let mut control = false;
        let mut alt = false;
        let mut shift = false;
        let mut meta = false;
        for token in modifier_tokens {
            match token.to_ascii_uppercase().as_str() {
                "CONTROL" | "CTRL" => control = true,
                "OPTION" | "ALT" => alt = true,
                "SHIFT" => shift = true,
                "COMMAND" | "CMD" | "SUPER" | "META" => meta = true,
                "COMMANDORCONTROL" | "COMMANDORCTRL" | "CMDORCTRL" | "CMDORCONTROL" => {
                    if platform.is_mac() {
                        meta = true;
                    } else {
                        control = true;
                    }
                }
                _ => {
                    return Err(ShortcutError::UnknownModifier {
                        token: (*token).to_string(),
                    });
                }
            }
        }
        let key = parse_shortcut_key(key_token)?;
        Ok(Self {
            control,
            alt,
            shift,
            meta,
            key,
        })
    }

    /// Returns a string that can be passed to
    /// [`MenuEntry::Item`](crate::traits::MenuEntry::Item) and parses in the
    /// native menu accelerator syntax to the same modifier combination and key.
    ///
    /// `CmdOrCtrl` is emitted as the resolved modifier (`Cmd` or `Ctrl`), and
    /// shifted symbol keys are emitted as `Shift` plus their base key.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::shortcut::{Shortcut, TextPlatform};
    /// use rui_core::traits::MenuEntry;
    ///
    /// let shortcut = Shortcut::parse_for("CmdOrCtrl+K", TextPlatform::Linux).unwrap();
    /// let entry = MenuEntry::Item {
    ///     id: String::from("palette"),
    ///     label: String::from("Command palette"),
    ///     enabled: true,
    ///     checked: false,
    ///     shortcut: Some(shortcut.menu_shortcut()),
    /// };
    /// assert!(matches!(entry, MenuEntry::Item { shortcut: Some(ref text), .. } if text == "Ctrl+K"));
    /// ```
    pub fn menu_shortcut(&self) -> String {
        let mut tokens: Vec<String> = Vec::new();
        let mut shift = self.shift;
        let key = match self.key {
            ShortcutKey::Named(named) => named_menu_token(named).to_string(),
            ShortcutKey::Character(character) => {
                if let Some(base) = shifted_base(character) {
                    shift = true;
                    base.to_string()
                } else if character.is_ascii_alphabetic() {
                    character.to_ascii_uppercase().to_string()
                } else {
                    character.to_string()
                }
            }
        };
        if self.control {
            tokens.push(String::from("Ctrl"));
        }
        if self.alt {
            tokens.push(String::from("Alt"));
        }
        if self.meta {
            tokens.push(String::from("Cmd"));
        }
        if shift {
            tokens.push(String::from("Shift"));
        }
        tokens.push(key);
        tokens.join("+")
    }

    /// Returns the whole shortcut label for the compile target's platform.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::shortcut::Shortcut;
    ///
    /// let shortcut = Shortcut::parse("Alt+T").unwrap();
    /// assert!(shortcut.label().ends_with('T'));
    /// ```
    pub fn label(&self) -> String {
        self.label_for(TextPlatform::default())
    }

    /// Returns the whole shortcut label for an explicit platform.
    ///
    /// macOS uses Apple's modifier order (control, option, shift, command) and
    /// symbols such as `⌃⌥⇧⌘K`; other platforms join words with `+`, as in
    /// `Ctrl+Alt+Shift+K`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::shortcut::{Shortcut, TextPlatform};
    ///
    /// let shortcut = Shortcut::parse_for("Ctrl+Alt+Shift+Cmd+K", TextPlatform::MacOs).unwrap();
    /// assert_eq!(shortcut.label_for(TextPlatform::MacOs), "⌃⌥⇧⌘K");
    /// let shortcut = Shortcut::parse_for("Ctrl+Alt+Shift+K", TextPlatform::Linux).unwrap();
    /// assert_eq!(shortcut.label_for(TextPlatform::Linux), "Ctrl+Alt+Shift+K");
    /// ```
    pub fn label_for(&self, platform: TextPlatform) -> String {
        let parts = self.parts_for(platform);
        if platform.is_mac() {
            parts.concat()
        } else {
            parts.join("+")
        }
    }

    /// Returns the separate key parts for the compile target's platform.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::shortcut::Shortcut;
    ///
    /// let shortcut = Shortcut::parse("CmdOrCtrl+K").unwrap();
    /// assert!(!shortcut.parts().is_empty());
    /// ```
    pub fn parts(&self) -> Vec<String> {
        self.parts_for(TextPlatform::default())
    }

    /// Returns the separate key parts for an explicit platform, suitable for
    /// rendering each part in its own `Kbd` element.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::shortcut::{Shortcut, TextPlatform};
    ///
    /// let shortcut = Shortcut::parse_for("Ctrl+Shift+K", TextPlatform::MacOs).unwrap();
    /// assert_eq!(shortcut.parts_for(TextPlatform::MacOs), vec!["⌃", "⇧", "K"]);
    /// let shortcut = Shortcut::parse_for("Ctrl+Shift+K", TextPlatform::Linux).unwrap();
    /// assert_eq!(shortcut.parts_for(TextPlatform::Linux), vec!["Ctrl", "Shift", "K"]);
    /// ```
    pub fn parts_for(&self, platform: TextPlatform) -> Vec<String> {
        let mut parts = Vec::new();
        let mac = platform.is_mac();
        if self.control {
            parts.push(String::from(if mac { "⌃" } else { "Ctrl" }));
        }
        if self.alt {
            parts.push(String::from(if mac { "⌥" } else { "Alt" }));
        }
        if self.shift {
            parts.push(String::from(if mac { "⇧" } else { "Shift" }));
        }
        if self.meta {
            parts.push(String::from(match platform {
                TextPlatform::MacOs => "⌘",
                TextPlatform::Windows => "Win",
                TextPlatform::Linux => "Super",
            }));
        }
        parts.push(match self.key {
            ShortcutKey::Named(named) => key_label(named, platform).to_string(),
            ShortcutKey::Character(character) => {
                if character.is_ascii_alphabetic() {
                    character.to_ascii_uppercase().to_string()
                } else {
                    character.to_string()
                }
            }
        });
        parts
    }

    /// Returns a spoken label for the compile target's platform, for example
    /// `"Command K"` for accessibility descriptions.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::shortcut::Shortcut;
    ///
    /// let shortcut = Shortcut::parse("Alt+T").unwrap();
    /// assert!(shortcut.spoken_label().contains('T'));
    /// ```
    pub fn spoken_label(&self) -> String {
        self.spoken_label_for(TextPlatform::default())
    }

    /// Returns a spoken label for an explicit platform.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::shortcut::{Shortcut, TextPlatform};
    ///
    /// let shortcut = Shortcut::parse_for("CmdOrCtrl+K", TextPlatform::MacOs).unwrap();
    /// assert_eq!(shortcut.spoken_label_for(TextPlatform::MacOs), "Command K");
    /// let shortcut = Shortcut::parse_for("CmdOrCtrl+K", TextPlatform::Linux).unwrap();
    /// assert_eq!(shortcut.spoken_label_for(TextPlatform::Linux), "Control K");
    /// ```
    pub fn spoken_label_for(&self, platform: TextPlatform) -> String {
        let mut parts: Vec<String> = Vec::new();
        let mac = platform.is_mac();
        if self.control {
            parts.push(String::from("Control"));
        }
        if self.alt {
            parts.push(String::from(if mac { "Option" } else { "Alt" }));
        }
        if self.shift {
            parts.push(String::from("Shift"));
        }
        if self.meta {
            parts.push(String::from(match platform {
                TextPlatform::MacOs => "Command",
                TextPlatform::Windows => "Windows",
                TextPlatform::Linux => "Super",
            }));
        }
        let key = match self.key {
            ShortcutKey::Named(NamedKey::Meta) => match platform {
                TextPlatform::MacOs => String::from("Command"),
                TextPlatform::Windows => String::from("Windows"),
                TextPlatform::Linux => String::from("Super"),
            },
            ShortcutKey::Named(named) => spoken_key(named).to_string(),
            ShortcutKey::Character(character) => spoken_character(character),
        };
        parts.push(key);
        parts.join(" ")
    }

    /// Returns whether an unmodified shortcut key belongs to a focused text
    /// field: characters and Space type text, and the named editing/navigation
    /// keys keep their field meaning. Function keys, Escape and other named
    /// keys remain available to app-wide shortcuts.
    pub(crate) fn belongs_to_text_field(&self) -> bool {
        if self.control || self.alt || self.meta {
            return false;
        }
        match self.key {
            ShortcutKey::Character(_) => true,
            ShortcutKey::Named(named) => matches!(
                named,
                NamedKey::Space
                    | NamedKey::Enter
                    | NamedKey::Tab
                    | NamedKey::Backspace
                    | NamedKey::Delete
                    | NamedKey::ArrowUp
                    | NamedKey::ArrowDown
                    | NamedKey::ArrowLeft
                    | NamedKey::ArrowRight
                    | NamedKey::Home
                    | NamedKey::End
                    | NamedKey::PageUp
                    | NamedKey::PageDown
            ),
        }
    }

    fn modifiers_match(&self, modifiers: Modifiers) -> bool {
        if self.control != modifiers.control
            || self.alt != modifiers.alt
            || self.meta != modifiers.meta
        {
            return false;
        }
        // Letters and named keys keep an explicit Shift rule. Digits and
        // symbols may need Shift on some layouts (German "/" = Shift+7,
        // French digits), so a matching produced character does not depend on
        // whether Shift was held, unless the shortcut itself names Shift.
        let strict_shift = match self.key {
            ShortcutKey::Named(_) => true,
            ShortcutKey::Character(character) if character.is_ascii_alphabetic() => true,
            ShortcutKey::Character(_) => false,
        };
        if strict_shift {
            self.shift == modifiers.shift
        } else {
            !self.shift || modifiers.shift
        }
    }

    pub(crate) fn matches_key_event(&self, key: &KeyEvent) -> bool {
        if !self.modifiers_match(key.modifiers) {
            return false;
        }
        if self.matches_actual(&key.key, key.modifiers) {
            return true;
        }
        if key.modifiers.alt
            && key.key_without_modifiers != Key::Unidentified
            && self.matches_actual(&key.key_without_modifiers, key.modifiers)
        {
            return true;
        }
        let without_is_latin = key.key_without_modifiers == Key::Unidentified
            || is_latin_logical_key(&key.key_without_modifiers);
        if !is_latin_logical_key(&key.key) || (key.modifiers.alt && !without_is_latin) {
            return self.matches_actual(&key.physical_key, key.modifiers);
        }
        false
    }

    fn matches_actual(&self, actual: &Key, modifiers: Modifiers) -> bool {
        match (self.key, actual) {
            (ShortcutKey::Named(expected), Key::Named(found)) => expected == *found,
            (ShortcutKey::Named(NamedKey::Space), Key::Character(text)) => {
                text == " " && self.shift == modifiers.shift
            }
            (ShortcutKey::Character(expected), Key::Named(NamedKey::Space)) => {
                expected == ' ' && self.shift == modifiers.shift
            }
            (ShortcutKey::Character(expected), Key::Character(text)) => {
                let mut chars = text.chars();
                let (Some(actual), None) = (chars.next(), chars.next()) else {
                    return false;
                };
                if expected.is_ascii_alphabetic() && actual.is_ascii_alphabetic() {
                    return expected.eq_ignore_ascii_case(&actual);
                }
                if actual == expected {
                    return true;
                }
                if modifiers.shift
                    && self.shift
                    && let Some(base) = shifted_base(actual)
                {
                    return base == expected;
                }
                false
            }
            _ => false,
        }
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label())
    }
}

fn parse_shortcut_key(token: &str) -> Result<ShortcutKey, ShortcutError> {
    let upper = token.to_ascii_uppercase();
    let named = match upper.as_str() {
        "ENTER" => Some(ShortcutKey::Named(NamedKey::Enter)),
        "ESCAPE" | "ESC" => Some(ShortcutKey::Named(NamedKey::Escape)),
        "TAB" => Some(ShortcutKey::Named(NamedKey::Tab)),
        "BACKSPACE" => Some(ShortcutKey::Named(NamedKey::Backspace)),
        "DELETE" => Some(ShortcutKey::Named(NamedKey::Delete)),
        "INSERT" => Some(ShortcutKey::Named(NamedKey::Insert)),
        "HOME" => Some(ShortcutKey::Named(NamedKey::Home)),
        "END" => Some(ShortcutKey::Named(NamedKey::End)),
        "PAGEUP" => Some(ShortcutKey::Named(NamedKey::PageUp)),
        "PAGEDOWN" => Some(ShortcutKey::Named(NamedKey::PageDown)),
        "ARROWUP" | "UP" => Some(ShortcutKey::Named(NamedKey::ArrowUp)),
        "ARROWDOWN" | "DOWN" => Some(ShortcutKey::Named(NamedKey::ArrowDown)),
        "ARROWLEFT" | "LEFT" => Some(ShortcutKey::Named(NamedKey::ArrowLeft)),
        "ARROWRIGHT" | "RIGHT" => Some(ShortcutKey::Named(NamedKey::ArrowRight)),
        "SPACE" => Some(ShortcutKey::Named(NamedKey::Space)),
        "CAPSLOCK" => Some(ShortcutKey::Named(NamedKey::CapsLock)),
        "NUMLOCK" => Some(ShortcutKey::Named(NamedKey::NumLock)),
        "SCROLLLOCK" => Some(ShortcutKey::Named(NamedKey::ScrollLock)),
        "PRINTSCREEN" => Some(ShortcutKey::Named(NamedKey::PrintScreen)),
        "PAUSE" | "PAUSEBREAK" => Some(ShortcutKey::Named(NamedKey::Pause)),
        "CONTEXTMENU" | "MENU" | "APPS" => Some(ShortcutKey::Named(NamedKey::ContextMenu)),
        "F1" => Some(ShortcutKey::Named(NamedKey::F1)),
        "F2" => Some(ShortcutKey::Named(NamedKey::F2)),
        "F3" => Some(ShortcutKey::Named(NamedKey::F3)),
        "F4" => Some(ShortcutKey::Named(NamedKey::F4)),
        "F5" => Some(ShortcutKey::Named(NamedKey::F5)),
        "F6" => Some(ShortcutKey::Named(NamedKey::F6)),
        "F7" => Some(ShortcutKey::Named(NamedKey::F7)),
        "F8" => Some(ShortcutKey::Named(NamedKey::F8)),
        "F9" => Some(ShortcutKey::Named(NamedKey::F9)),
        "F10" => Some(ShortcutKey::Named(NamedKey::F10)),
        "F11" => Some(ShortcutKey::Named(NamedKey::F11)),
        "F12" => Some(ShortcutKey::Named(NamedKey::F12)),
        _ => None,
    };
    if let Some(named) = named {
        return Ok(named);
    }
    if let Some(character) = code_name_character(&upper) {
        return Ok(ShortcutKey::Character(character));
    }
    let mut chars = token.chars();
    if let (Some(character), None) = (chars.next(), chars.next())
        && character.is_ascii_graphic()
    {
        return Ok(ShortcutKey::Character(if character.is_ascii_uppercase() {
            character.to_ascii_lowercase()
        } else {
            character
        }));
    }
    Err(ShortcutError::UnknownKey {
        token: token.to_string(),
    })
}

fn code_name_character(upper: &str) -> Option<char> {
    if upper.len() == 1 {
        let character = upper.chars().next()?;
        if character.is_ascii_alphanumeric() {
            return Some(character.to_ascii_lowercase());
        }
        return Some(character);
    }
    if let Some(rest) = upper.strip_prefix("KEY")
        && let [letter] = rest.as_bytes()
        && letter.is_ascii_uppercase()
    {
        return Some(letter.to_ascii_lowercase() as char);
    }
    if let Some(rest) = upper.strip_prefix("DIGIT")
        && let [digit] = rest.as_bytes()
        && digit.is_ascii_digit()
    {
        return Some(*digit as char);
    }
    Some(match upper {
        "BACKQUOTE" => '`',
        "BACKSLASH" | "INTLBACKSLASH" => '\\',
        "BRACKETLEFT" => '[',
        "BRACKETRIGHT" => ']',
        "COMMA" => ',',
        "EQUAL" => '=',
        "MINUS" => '-',
        "PERIOD" => '.',
        "QUOTE" => '\'',
        "SEMICOLON" => ';',
        "SLASH" => '/',
        _ => return None,
    })
}

fn named_menu_token(named: NamedKey) -> &'static str {
    match named {
        NamedKey::Enter => "Enter",
        NamedKey::Escape => "Escape",
        NamedKey::Tab => "Tab",
        NamedKey::Backspace => "Backspace",
        NamedKey::Delete => "Delete",
        NamedKey::Insert => "Insert",
        NamedKey::Home => "Home",
        NamedKey::End => "End",
        NamedKey::PageUp => "PageUp",
        NamedKey::PageDown => "PageDown",
        NamedKey::ArrowUp => "ArrowUp",
        NamedKey::ArrowDown => "ArrowDown",
        NamedKey::ArrowLeft => "ArrowLeft",
        NamedKey::ArrowRight => "ArrowRight",
        NamedKey::Space => "Space",
        NamedKey::Shift => "Shift",
        NamedKey::Control => "Control",
        NamedKey::Alt => "Alt",
        NamedKey::Meta => "Meta",
        NamedKey::CapsLock => "CapsLock",
        NamedKey::NumLock => "NumLock",
        NamedKey::ScrollLock => "ScrollLock",
        NamedKey::PrintScreen => "PrintScreen",
        NamedKey::Pause => "Pause",
        NamedKey::ContextMenu => "ContextMenu",
        NamedKey::F1 => "F1",
        NamedKey::F2 => "F2",
        NamedKey::F3 => "F3",
        NamedKey::F4 => "F4",
        NamedKey::F5 => "F5",
        NamedKey::F6 => "F6",
        NamedKey::F7 => "F7",
        NamedKey::F8 => "F8",
        NamedKey::F9 => "F9",
        NamedKey::F10 => "F10",
        NamedKey::F11 => "F11",
        NamedKey::F12 => "F12",
    }
}

fn key_label(named: NamedKey, platform: TextPlatform) -> &'static str {
    let mac = platform.is_mac();
    match named {
        NamedKey::Enter => {
            if mac {
                "↩"
            } else {
                "Enter"
            }
        }
        NamedKey::Escape => {
            if mac {
                "⎋"
            } else {
                "Esc"
            }
        }
        NamedKey::Tab => {
            if mac {
                "⇥"
            } else {
                "Tab"
            }
        }
        NamedKey::Backspace => {
            if mac {
                "⌫"
            } else {
                "Backspace"
            }
        }
        NamedKey::Delete => {
            if mac {
                "⌦"
            } else {
                "Delete"
            }
        }
        NamedKey::Insert => "Ins",
        NamedKey::Home => {
            if mac {
                "↖"
            } else {
                "Home"
            }
        }
        NamedKey::End => {
            if mac {
                "↘"
            } else {
                "End"
            }
        }
        NamedKey::PageUp => {
            if mac {
                "⇞"
            } else {
                "PageUp"
            }
        }
        NamedKey::PageDown => {
            if mac {
                "⇟"
            } else {
                "PageDown"
            }
        }
        NamedKey::ArrowUp => "↑",
        NamedKey::ArrowDown => "↓",
        NamedKey::ArrowLeft => "←",
        NamedKey::ArrowRight => "→",
        NamedKey::Space => "Space",
        NamedKey::Shift => {
            if mac {
                "⇧"
            } else {
                "Shift"
            }
        }
        NamedKey::Control => {
            if mac {
                "⌃"
            } else {
                "Ctrl"
            }
        }
        NamedKey::Alt => {
            if mac {
                "⌥"
            } else {
                "Alt"
            }
        }
        NamedKey::Meta => match platform {
            TextPlatform::MacOs => "⌘",
            TextPlatform::Windows => "Win",
            TextPlatform::Linux => "Super",
        },
        NamedKey::CapsLock => {
            if mac {
                "⇪"
            } else {
                "Caps"
            }
        }
        NamedKey::NumLock => "Num",
        NamedKey::ScrollLock => "Scroll",
        NamedKey::PrintScreen => "PrtSc",
        NamedKey::Pause => "Pause",
        NamedKey::ContextMenu => "Menu",
        NamedKey::F1 => "F1",
        NamedKey::F2 => "F2",
        NamedKey::F3 => "F3",
        NamedKey::F4 => "F4",
        NamedKey::F5 => "F5",
        NamedKey::F6 => "F6",
        NamedKey::F7 => "F7",
        NamedKey::F8 => "F8",
        NamedKey::F9 => "F9",
        NamedKey::F10 => "F10",
        NamedKey::F11 => "F11",
        NamedKey::F12 => "F12",
    }
}

fn spoken_key(named: NamedKey) -> &'static str {
    match named {
        NamedKey::Enter => "Enter",
        NamedKey::Escape => "Escape",
        NamedKey::Tab => "Tab",
        NamedKey::Backspace => "Backspace",
        NamedKey::Delete => "Delete",
        NamedKey::Insert => "Insert",
        NamedKey::Home => "Home",
        NamedKey::End => "End",
        NamedKey::PageUp => "Page Up",
        NamedKey::PageDown => "Page Down",
        NamedKey::ArrowUp => "Up Arrow",
        NamedKey::ArrowDown => "Down Arrow",
        NamedKey::ArrowLeft => "Left Arrow",
        NamedKey::ArrowRight => "Right Arrow",
        NamedKey::Space => "Space",
        NamedKey::Shift => "Shift",
        NamedKey::Control => "Control",
        NamedKey::Alt => "Alt",
        NamedKey::Meta => "Command",
        NamedKey::CapsLock => "Caps Lock",
        NamedKey::NumLock => "Num Lock",
        NamedKey::ScrollLock => "Scroll Lock",
        NamedKey::PrintScreen => "Print Screen",
        NamedKey::Pause => "Pause",
        NamedKey::ContextMenu => "Context Menu",
        NamedKey::F1 => "F1",
        NamedKey::F2 => "F2",
        NamedKey::F3 => "F3",
        NamedKey::F4 => "F4",
        NamedKey::F5 => "F5",
        NamedKey::F6 => "F6",
        NamedKey::F7 => "F7",
        NamedKey::F8 => "F8",
        NamedKey::F9 => "F9",
        NamedKey::F10 => "F10",
        NamedKey::F11 => "F11",
        NamedKey::F12 => "F12",
    }
}

fn spoken_character(character: char) -> String {
    if character.is_ascii_alphabetic() {
        return character.to_ascii_uppercase().to_string();
    }
    let name = match character {
        '?' => "Question Mark",
        '/' => "Slash",
        '.' => "Period",
        ',' => "Comma",
        ';' => "Semicolon",
        ':' => "Colon",
        '\'' => "Apostrophe",
        '"' => "Quote",
        '-' => "Minus",
        '_' => "Underscore",
        '=' => "Equals",
        '+' => "Plus",
        '[' => "Left Bracket",
        ']' => "Right Bracket",
        '\\' => "Backslash",
        '`' => "Backtick",
        '!' => "Exclamation Mark",
        '@' => "At Sign",
        '#' => "Hash",
        '$' => "Dollar Sign",
        '%' => "Percent",
        '^' => "Caret",
        '&' => "Ampersand",
        '*' => "Asterisk",
        '(' => "Left Parenthesis",
        ')' => "Right Parenthesis",
        '{' => "Left Brace",
        '}' => "Right Brace",
        '|' => "Pipe",
        '~' => "Tilde",
        '<' => "Less Than",
        '>' => "Greater Than",
        other => return other.to_string(),
    };
    String::from(name)
}

/// Returns the base key for a symbol that needs Shift on a US keyboard layout.
fn shifted_base(character: char) -> Option<char> {
    Some(match character {
        '~' => '`',
        '!' => '1',
        '@' => '2',
        '#' => '3',
        '$' => '4',
        '%' => '5',
        '^' => '6',
        '&' => '7',
        '*' => '8',
        '(' => '9',
        ')' => '0',
        '_' => '-',
        '+' => '=',
        '{' => '[',
        '}' => ']',
        '|' => '\\',
        ':' => ';',
        '"' => '\'',
        '<' => ',',
        '>' => '.',
        '?' => '/',
        _ => return None,
    })
}

fn is_latin_logical_key(key: &Key) -> bool {
    match key {
        Key::Named(_) => true,
        Key::Character(text) => {
            let mut chars = text.chars();
            matches!((chars.next(), chars.next()), (Some(character), None) if character.is_ascii())
        }
        Key::Unidentified => false,
    }
}

/// Context passed to a shortcut handler.
///
/// It mirrors the parts of [`EventCtx`](crate::events::EventCtx) that make
/// sense without a target node: shortcuts fire app-wide even when nothing is
/// focused, so there is no target or bubble path. Focus, window commands and
/// frame requests are queued like in an event handler and applied after the
/// handler returns `true`.
///
/// # Example
///
/// ```rust
/// use rui_core::events::{InputEvent, Key, KeyEvent, KeyState, Modifiers};
/// use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
/// use rui_core::tree::UiTree;
/// use rui_core::view::{SourceLocation, component, div};
///
/// let mut tree = UiTree::new();
/// tree.mount_view(component("Demo", SourceLocation::new("demo.rs", 1, 1), move || {
///     use_shortcut(
///         Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap(),
///         |cx| {
///             let _modifiers = cx.modifiers();
///             let _ = cx.now();
///             cx.request_frame();
///             true
///         },
///     );
///     div()
/// }));
/// let mut event = KeyEvent::new(Key::Character(String::from("k")), KeyState::Pressed);
/// event.modifiers = Modifiers::new(false, true, false, false);
/// tree.handle_event(InputEvent::Key(event));
/// ```
pub struct ShortcutCtx<'a> {
    key: &'a KeyEvent,
    input: &'a InputEvent,
    modifiers: Modifiers,
    now: Instant,
    clipboard: Rc<dyn Clipboard>,
    actions: Rc<RefCell<EventActions>>,
}

impl<'a> ShortcutCtx<'a> {
    /// Returns the key event that triggered the shortcut.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{InputEvent, Key, KeyEvent, KeyState, Modifiers};
    /// use rui_core::reactive::signal;
    /// use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{SourceLocation, component, div};
    ///
    /// let seen = signal(false);
    /// let flag = seen;
    /// let mut tree = UiTree::new();
    /// tree.mount_view(component("Demo", SourceLocation::new("demo.rs", 1, 1), move || {
    ///     use_shortcut(
    ///         Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap(),
    ///         move |cx| {
    ///             flag.set(cx.key_event().state == KeyState::Pressed);
    ///             true
    ///         },
    ///     );
    ///     div()
    /// }));
    /// let mut event = KeyEvent::new(Key::Character(String::from("k")), KeyState::Pressed);
    /// event.modifiers = Modifiers::new(false, true, false, false);
    /// tree.handle_event(InputEvent::Key(event));
    /// assert!(seen.get());
    /// ```
    pub fn key_event(&self) -> &'a KeyEvent {
        self.key
    }

    /// Returns the raw input event that triggered the shortcut.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{InputEvent, Key, KeyEvent, KeyState};
    /// use rui_core::reactive::signal;
    /// use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{SourceLocation, component, div};
    ///
    /// let seen = signal(false);
    /// let flag = seen;
    /// let mut tree = UiTree::new();
    /// tree.mount_view(component("Demo", SourceLocation::new("demo.rs", 1, 1), move || {
    ///     use_shortcut(
    ///         Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap(),
    ///         move |cx| {
    ///             flag.set(matches!(cx.input(), InputEvent::Key(_)));
    ///             true
    ///         },
    ///     );
    ///     div()
    /// }));
    /// let mut event = KeyEvent::new(Key::Character(String::from("k")), KeyState::Pressed);
    /// event.modifiers = rui_core::events::Modifiers::new(false, true, false, false);
    /// tree.handle_event(InputEvent::Key(event));
    /// assert!(seen.get());
    /// ```
    pub fn input(&self) -> &'a InputEvent {
        self.input
    }

    /// Returns the active modifier keys of the triggering key event.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{InputEvent, Key, KeyEvent, KeyState, Modifiers};
    /// use rui_core::reactive::signal;
    /// use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{SourceLocation, component, div};
    ///
    /// let seen = signal(false);
    /// let flag = seen;
    /// let mut tree = UiTree::new();
    /// tree.mount_view(component("Demo", SourceLocation::new("demo.rs", 1, 1), move || {
    ///     use_shortcut(
    ///         Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap(),
    ///         move |cx| {
    ///             flag.set(cx.modifiers().control);
    ///             true
    ///         },
    ///     );
    ///     div()
    /// }));
    /// let mut event = KeyEvent::new(Key::Character(String::from("k")), KeyState::Pressed);
    /// event.modifiers = Modifiers::new(false, true, false, false);
    /// tree.handle_event(InputEvent::Key(event));
    /// assert!(seen.get());
    /// ```
    pub fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    /// Returns the timestamp of the dispatched key event.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{InputEvent, Key, KeyEvent, KeyState, Modifiers};
    /// use rui_core::reactive::signal;
    /// use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{SourceLocation, component, div};
    /// use std::time::Instant;
    ///
    /// let seen = signal(false);
    /// let flag = seen;
    /// let mut tree = UiTree::new();
    /// tree.mount_view(component("Demo", SourceLocation::new("demo.rs", 1, 1), move || {
    ///     use_shortcut(
    ///         Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap(),
    ///         move |cx| {
    ///             flag.set(cx.now() <= Instant::now());
    ///             true
    ///         },
    ///     );
    ///     div()
    /// }));
    /// let mut event = KeyEvent::new(Key::Character(String::from("k")), KeyState::Pressed);
    /// event.modifiers = Modifiers::new(false, true, false, false);
    /// tree.handle_event(InputEvent::Key(event));
    /// assert!(seen.get());
    /// ```
    pub fn now(&self) -> Instant {
        self.now
    }

    /// Returns the clipboard shared with the UI tree.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{InputEvent, Key, KeyEvent, KeyState, Modifiers};
    /// use rui_core::reactive::signal;
    /// use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{SourceLocation, component, div};
    ///
    /// let seen = signal(false);
    /// let flag = seen;
    /// let mut tree = UiTree::new();
    /// tree.mount_view(component("Demo", SourceLocation::new("demo.rs", 1, 1), move || {
    ///     use_shortcut(
    ///         Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap(),
    ///         move |cx| {
    ///             cx.clipboard().write("copied");
    ///             flag.set(cx.clipboard().read().as_deref() == Some("copied"));
    ///             true
    ///         },
    ///     );
    ///     div()
    /// }));
    /// let mut event = KeyEvent::new(Key::Character(String::from("k")), KeyState::Pressed);
    /// event.modifiers = Modifiers::new(false, true, false, false);
    /// tree.handle_event(InputEvent::Key(event));
    /// assert!(seen.get());
    /// ```
    pub fn clipboard(&self) -> Rc<dyn Clipboard> {
        Rc::clone(&self.clipboard)
    }

    /// Queues a focus change applied after the handler returns `true`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{InputEvent, Key, KeyEvent, KeyState, Modifiers};
    /// use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{NodeRef, SourceLocation, component, div};
    ///
    /// let target = NodeRef::new();
    /// let focus_target = target.clone();
    /// let check = target.clone();
    /// let mut tree = UiTree::new();
    /// tree.mount_view(component("Demo", SourceLocation::new("demo.rs", 1, 1), move || {
    ///     let focus_target = focus_target.clone();
    ///     use_shortcut(
    ///         Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap(),
    ///         move |cx| {
    ///             if let Some(id) = focus_target.id() {
    ///                 cx.focus(id);
    ///             }
    ///             true
    ///         },
    ///     );
    ///     div().node_ref(target.clone())
    /// }));
    /// let mut event = KeyEvent::new(Key::Character(String::from("k")), KeyState::Pressed);
    /// event.modifiers = Modifiers::new(false, true, false, false);
    /// tree.handle_event(InputEvent::Key(event));
    /// assert_eq!(tree.focus().focused(), check.id());
    /// ```
    pub fn focus(&mut self, node: NodeId) {
        self.actions.borrow_mut().focus = Some(node);
    }

    /// Requests another frame after the handler returns `true`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{InputEvent, Key, KeyEvent, KeyState, Modifiers};
    /// use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{SourceLocation, component, div};
    ///
    /// let mut tree = UiTree::new();
    /// tree.mount_view(component("Demo", SourceLocation::new("demo.rs", 1, 1), move || {
    ///     use_shortcut(
    ///         Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap(),
    ///         |cx| {
    ///             cx.request_frame();
    ///             true
    ///         },
    ///     );
    ///     div()
    /// }));
    /// let mut event = KeyEvent::new(Key::Character(String::from("k")), KeyState::Pressed);
    /// event.modifiers = Modifiers::new(false, true, false, false);
    /// tree.handle_event(InputEvent::Key(event));
    /// assert!(tree.needs_frame());
    /// ```
    pub fn request_frame(&mut self) {
        self.actions.borrow_mut().frame_requested = true;
    }

    /// Queues a window management command applied after the handler returns
    /// `true`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{InputEvent, Key, KeyEvent, KeyState, Modifiers};
    /// use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
    /// use rui_core::traits::WindowCommand;
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{SourceLocation, component, div};
    ///
    /// let mut tree = UiTree::new();
    /// tree.mount_view(component("Demo", SourceLocation::new("demo.rs", 1, 1), move || {
    ///     use_shortcut(
    ///         Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap(),
    ///         |cx| {
    ///             cx.window_command(WindowCommand::Minimize);
    ///             true
    ///         },
    ///     );
    ///     div()
    /// }));
    /// let mut event = KeyEvent::new(Key::Character(String::from("k")), KeyState::Pressed);
    /// event.modifiers = Modifiers::new(false, true, false, false);
    /// tree.handle_event(InputEvent::Key(event));
    /// assert_eq!(tree.take_window_commands(), vec![WindowCommand::Minimize]);
    /// ```
    pub fn window_command(&mut self, command: WindowCommand) {
        self.actions.borrow_mut().window_commands.push(command);
    }

    /// Validates a URL and queues [`WindowCommand::OpenUrl`] after the handler
    /// returns `true`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{InputEvent, Key, KeyEvent, KeyState, Modifiers};
    /// use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
    /// use rui_core::traits::{UrlError, WindowCommand};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{SourceLocation, component, div};
    ///
    /// let mut tree = UiTree::new();
    /// tree.mount_view(component("Demo", SourceLocation::new("demo.rs", 1, 1), move || {
    ///     use_shortcut(
    ///         Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap(),
    ///         |cx| {
    ///             assert_eq!(cx.open_url("file:///tmp/x"), Err(UrlError::UnsupportedScheme(String::from("file"))));
    ///             cx.open_url("https://example.com").unwrap();
    ///             true
    ///         },
    ///     );
    ///     div()
    /// }));
    /// let mut event = KeyEvent::new(Key::Character(String::from("k")), KeyState::Pressed);
    /// event.modifiers = Modifiers::new(false, true, false, false);
    /// tree.handle_event(InputEvent::Key(event));
    /// assert_eq!(
    ///     tree.take_window_commands(),
    ///     vec![WindowCommand::OpenUrl(String::from("https://example.com"))]
    /// );
    /// ```
    pub fn open_url(&mut self, url: &str) -> Result<(), UrlError> {
        validate_open_url(url)?;
        self.actions
            .borrow_mut()
            .window_commands
            .push(WindowCommand::OpenUrl(url.to_owned()));
        Ok(())
    }

    /// Schedules a one-shot callback on the tree clock.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{InputEvent, Key, KeyEvent, KeyState, Modifiers, TimerId};
    /// use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{SourceLocation, component, div};
    /// use std::time::{Duration, Instant};
    ///
    /// let mut tree = UiTree::new();
    /// tree.mount_view(component("Demo", SourceLocation::new("demo.rs", 1, 1), move || {
    ///     use_shortcut(
    ///         Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap(),
    ///         |cx| {
    ///             let id: TimerId = cx.schedule_at(Instant::now() + Duration::from_millis(10), || {});
    ///             cx.cancel_timer(id);
    ///             true
    ///         },
    ///     );
    ///     div()
    /// }));
    /// let mut event = KeyEvent::new(Key::Character(String::from("k")), KeyState::Pressed);
    /// event.modifiers = Modifiers::new(false, true, false, false);
    /// tree.handle_event(InputEvent::Key(event));
    /// ```
    pub fn schedule_at(&mut self, deadline: Instant, callback: impl FnOnce() + 'static) -> TimerId {
        let id = TimerId::next();
        self.actions
            .borrow_mut()
            .timers
            .push(TimerAction::Schedule {
                id,
                deadline,
                callback: Box::new(callback),
            });
        id
    }

    /// Cancels a timer scheduled with [`ShortcutCtx::schedule_at`].
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::events::{InputEvent, Key, KeyEvent, KeyState, Modifiers};
    /// use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{SourceLocation, component, div};
    /// use std::time::{Duration, Instant};
    ///
    /// let mut tree = UiTree::new();
    /// tree.mount_view(component("Demo", SourceLocation::new("demo.rs", 1, 1), move || {
    ///     use_shortcut(
    ///         Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap(),
    ///         |cx| {
    ///             let id = cx.schedule_at(Instant::now() + Duration::from_millis(10), || {});
    ///             cx.cancel_timer(id);
    ///             true
    ///         },
    ///     );
    ///     div()
    /// }));
    /// let mut event = KeyEvent::new(Key::Character(String::from("k")), KeyState::Pressed);
    /// event.modifiers = Modifiers::new(false, true, false, false);
    /// tree.handle_event(InputEvent::Key(event));
    /// ```
    pub fn cancel_timer(&mut self, id: TimerId) {
        self.actions
            .borrow_mut()
            .timers
            .push(TimerAction::Cancel(id));
    }
}

type ShortcutHandler = dyn for<'a> FnMut(&mut ShortcutCtx<'a>) -> bool;

struct ShortcutEntry {
    id: u64,
    shortcut: Shortcut,
    enabled: Prop<bool>,
    repeats: bool,
    allow_in_modal: bool,
    overlay: Option<OverlayId>,
    active: Rc<Cell<bool>>,
    handler: Rc<RefCell<ShortcutHandler>>,
    owner: WeakOwner,
}

impl ShortcutEntry {
    fn candidate(&self) -> ShortcutCandidate {
        ShortcutCandidate {
            active: Rc::clone(&self.active),
            enabled: self.enabled.clone(),
            handler: Rc::clone(&self.handler),
            owner: self.owner.clone(),
        }
    }
}

struct ShortcutCandidate {
    active: Rc<Cell<bool>>,
    enabled: Prop<bool>,
    handler: Rc<RefCell<ShortcutHandler>>,
    owner: WeakOwner,
}

#[derive(Default)]
pub(crate) struct ShortcutRegistry {
    entries: Vec<ShortcutEntry>,
    next_id: u64,
}

impl ShortcutRegistry {
    fn insert(&mut self, mut entry: ShortcutEntry) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        entry.id = id;
        self.entries.push(entry);
        id
    }

    fn remove(&mut self, id: u64) {
        if let Some(position) = self.entries.iter().position(|entry| entry.id == id) {
            let entry = self.entries.remove(position);
            entry.active.set(false);
        }
    }

    pub(crate) fn clear(&mut self) {
        for entry in self.entries.drain(..) {
            entry.active.set(false);
        }
    }

    fn with_entry(&mut self, id: u64, update: impl FnOnce(&mut ShortcutEntry)) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id)
            && entry.active.get()
        {
            update(entry);
        }
    }
}

/// Cloneable handle to a registered shortcut.
///
/// The registration itself belongs to the reactive scope in which
/// [`use_shortcut`] was called; dropping the handle does not remove it. Use
/// [`ShortcutHandle::remove`] to remove it explicitly. The builder methods
/// update the registration in place and return the handle for chaining.
///
/// # Example
///
/// ```rust
/// use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
/// use rui_core::tree::UiTree;
/// use rui_core::view::{SourceLocation, component, div};
///
/// let mut tree = UiTree::new();
/// let handle = std::rc::Rc::new(std::cell::RefCell::new(None));
/// let slot = handle.clone();
/// tree.mount_view(component("Demo", SourceLocation::new("demo.rs", 1, 1), move || {
///     let registration = use_shortcut(
///         Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap(),
///         |_cx| true,
///     )
///     .repeat(true)
///     .allow_in_modal(true);
///     *slot.borrow_mut() = Some(registration);
///     div()
/// }));
/// if let Some(registration) = handle.borrow().clone() {
///     registration.remove();
/// }
/// ```
#[derive(Clone)]
pub struct ShortcutHandle {
    id: u64,
    registry: Weak<RefCell<ShortcutRegistry>>,
}

impl ShortcutHandle {
    /// Sets whether the registration is enabled; accepts a bool, signal, memo
    /// or closure.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    /// use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{SourceLocation, component, div};
    ///
    /// let enabled = signal(true);
    /// let mut tree = UiTree::new();
    /// tree.mount_view(component("Demo", SourceLocation::new("demo.rs", 1, 1), move || {
    ///     let _registration = use_shortcut(
    ///         Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap(),
    ///         |_cx| true,
    ///     )
    ///     .enabled(enabled);
    ///     div()
    /// }));
    /// ```
    pub fn enabled<M>(&self, enabled: impl IntoProp<bool, M>) -> Self {
        if let Some(registry) = self.registry.upgrade() {
            let enabled = enabled.into_prop();
            registry
                .borrow_mut()
                .with_entry(self.id, |entry| entry.enabled = enabled);
        }
        self.clone()
    }

    /// Allows the shortcut to fire while a modal dialog is open even though it
    /// was registered outside the modal.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{SourceLocation, component, div};
    ///
    /// let mut tree = UiTree::new();
    /// tree.mount_view(component("Demo", SourceLocation::new("demo.rs", 1, 1), move || {
    ///     let _registration = use_shortcut(
    ///         Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap(),
    ///         |_cx| true,
    ///     )
    ///     .allow_in_modal(true);
    ///     div()
    /// }));
    /// ```
    pub fn allow_in_modal(&self, allow: bool) -> Self {
        if let Some(registry) = self.registry.upgrade() {
            registry
                .borrow_mut()
                .with_entry(self.id, |entry| entry.allow_in_modal = allow);
        }
        self.clone()
    }

    /// Sets whether auto-repeat key events fire the shortcut; off by default.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{SourceLocation, component, div};
    ///
    /// let mut tree = UiTree::new();
    /// tree.mount_view(component("Demo", SourceLocation::new("demo.rs", 1, 1), move || {
    ///     let _registration = use_shortcut(
    ///         Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap(),
    ///         |_cx| true,
    ///     )
    ///     .repeat(true);
    ///     div()
    /// }));
    /// ```
    pub fn repeat(&self, repeat: bool) -> Self {
        if let Some(registry) = self.registry.upgrade() {
            registry
                .borrow_mut()
                .with_entry(self.id, |entry| entry.repeats = repeat);
        }
        self.clone()
    }

    /// Removes the shortcut; calling it again or after scope cleanup does
    /// nothing.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
    /// use rui_core::tree::UiTree;
    /// use rui_core::view::{SourceLocation, component, div};
    /// use std::cell::RefCell;
    /// use std::rc::Rc;
    ///
    /// let slot = Rc::new(RefCell::new(None));
    /// let saved = Rc::clone(&slot);
    /// let mut tree = UiTree::new();
    /// tree.mount_view(component("Demo", SourceLocation::new("demo.rs", 1, 1), move || {
    ///     *saved.borrow_mut() = Some(use_shortcut(
    ///         Shortcut::parse_for("Ctrl+K", TextPlatform::Linux).unwrap(),
    ///         |_cx| true,
    ///     ));
    ///     div()
    /// }));
    /// if let Some(handle) = slot.borrow().clone() {
    ///     handle.remove();
    ///     handle.remove();
    /// }
    /// ```
    pub fn remove(&self) {
        if let Some(registry) = self.registry.upgrade() {
            registry.borrow_mut().remove(self.id);
        }
    }
}

/// Registers an application-wide shortcut tied to the current reactive scope.
///
/// The handler runs whichever element has focus, and also when nothing is
/// focused. Returning `true` handles the key event; returning `false` declines
/// it so an older enabled registration of the same shortcut can run. The
/// registration is removed when the component's owner is disposed. Call this
/// while mounting a view in a [`UiTree`] (for example in a component body).
///
/// The handler receives a [`ShortcutCtx`] with focus, window command, timer
/// and clipboard methods. If no real target node exists, the context queues the
/// same action kinds as an event handler without pretending to have a node.
///
/// # Example
///
/// ```rust
/// use rui_core::events::{InputEvent, Key, KeyEvent, KeyState, Modifiers};
/// use rui_core::reactive::signal;
/// use rui_core::shortcut::{Shortcut, TextPlatform, use_shortcut};
/// use rui_core::tree::UiTree;
/// use rui_core::view::{SourceLocation, component, div};
///
/// let fired = signal(false);
/// let flag = fired;
/// let mut tree = UiTree::new();
/// tree.mount_view(component("Demo", SourceLocation::new("demo.rs", 1, 1), move || {
///     use_shortcut(
///         Shortcut::parse_for("CmdOrCtrl+K", TextPlatform::Linux).unwrap(),
///         move |_cx| {
///             flag.set(true);
///             true
///         },
///     );
///     div()
/// }));
/// let mut event = KeyEvent::new(Key::Character(String::from("k")), KeyState::Pressed);
/// event.modifiers = Modifiers::new(false, true, false, false);
/// assert!(tree.handle_event(InputEvent::Key(event)));
/// assert!(fired.get());
/// ```
pub fn use_shortcut<F>(shortcut: Shortcut, handler: F) -> ShortcutHandle
where
    F: for<'a> FnMut(&mut ShortcutCtx<'a>) -> bool + 'static,
{
    let host = use_context::<ShortcutHost>()
        .expect("use_shortcut must be called while mounting a view in a UiTree");
    let owner =
        crate::reactive::Owner::try_current().unwrap_or_else(crate::reactive::Owner::current);
    let overlay = use_context::<OverlayContext>().map(|context| context.id());
    let active = Rc::new(Cell::new(true));
    let registry = Rc::clone(&host.registry);
    let id = registry.borrow_mut().insert(ShortcutEntry {
        id: 0,
        shortcut,
        enabled: Prop::Value(true),
        repeats: false,
        allow_in_modal: false,
        overlay,
        active: Rc::clone(&active),
        handler: Rc::new(RefCell::new(handler)),
        owner: owner.downgrade(),
    });
    let cleanup = Rc::downgrade(&registry);
    on_cleanup(move || {
        if let Some(registry) = cleanup.upgrade() {
            registry.borrow_mut().remove(id);
        } else {
            active.set(false);
        }
    });
    ShortcutHandle {
        id,
        registry: Rc::downgrade(&registry),
    }
}

/// Shared host installed as reactive context on the tree owner.
#[derive(Clone)]
pub(crate) struct ShortcutHost {
    pub(crate) registry: Rc<RefCell<ShortcutRegistry>>,
}

impl ShortcutHost {
    pub(crate) fn new(registry: Rc<RefCell<ShortcutRegistry>>) -> Self {
        Self { registry }
    }
}

/// Returns whether Ctrl+Alt is AltGr text input on this platform.
///
/// macOS has no AltGr, and Ctrl+Option can deliver text or control characters
/// there, so only Windows and Linux suppress Ctrl+Alt shortcuts when visible
/// text was produced.
pub(crate) fn altgr_text_input(
    platform: TextPlatform,
    modifiers: Modifiers,
    text: Option<&str>,
) -> bool {
    if platform.is_mac() || !(modifiers.control && modifiers.alt) {
        return false;
    }
    text.is_some_and(|text| text.chars().any(|character| !character.is_control()))
}

/// Dispatches an application-wide shortcut for a pressed key event.
///
/// Returns `true` when a registration handled the event. Matching and handler
/// invocation happen without holding the registry borrow, so handlers may
/// register or remove shortcuts and remove their own component safely.
pub(crate) fn handle_key_shortcut(
    tree: &mut UiTree,
    key: &KeyEvent,
    input: &InputEvent,
    platform: TextPlatform,
) -> bool {
    if key.state != KeyState::Pressed {
        return false;
    }
    if key.is_composing || tree.ime_composition.is_some() {
        return false;
    }
    if altgr_text_input(platform, key.modifiers, key.text.as_deref()) {
        return false;
    }
    let focused = tree.focus.focused().filter(|id| tree.node(*id).is_some());
    let text_field =
        focused.is_some_and(|id| tree.node(id).is_some_and(crate::pipeline::is_text_field));
    let modal_index = tree.top_modal_index();
    let registry = Rc::clone(&tree.shortcut_registry);
    let candidates: Vec<ShortcutCandidate> = {
        let registry = registry.borrow();
        registry
            .entries
            .iter()
            .rev()
            .filter(|entry| entry.active.get())
            .filter(|entry| entry.shortcut.matches_key_event(key))
            .filter(|entry| !key.repeat || entry.repeats)
            .filter(|entry| !(text_field && entry.shortcut.belongs_to_text_field()))
            .filter(|entry| {
                modal_index.is_none_or(|index| {
                    entry.allow_in_modal || registration_in_modal(tree, index, entry.overlay)
                })
            })
            .map(ShortcutEntry::candidate)
            .collect()
    };
    for candidate in candidates {
        if !candidate.active.get() {
            continue;
        }
        if !candidate.enabled.get() {
            continue;
        }
        let Some(owner) = candidate.owner.upgrade() else {
            continue;
        };
        if owner.is_disposed() {
            continue;
        }
        let actions = Rc::new(RefCell::new(EventActions::default()));
        let mut cx = ShortcutCtx {
            key,
            input,
            modifiers: key.modifiers,
            now: tree.event_now,
            clipboard: Rc::clone(&tree.clipboard),
            actions: Rc::clone(&actions),
        };
        let handled = owner.with(|| {
            let mut handler = candidate.handler.borrow_mut();
            handler(&mut cx)
        });
        if handled {
            tree.apply_event_actions(&actions, input);
            return true;
        }
    }
    false
}

fn registration_in_modal(tree: &UiTree, modal_index: usize, overlay: Option<OverlayId>) -> bool {
    let Some(modal) = tree.overlay_entries.get(modal_index) else {
        return true;
    };
    let Some(overlay_id) = overlay else {
        return false;
    };
    if overlay_id == modal.id {
        return true;
    }
    tree.overlay_entries
        .iter()
        .find(|entry| entry.id == overlay_id)
        .is_some_and(|entry| tree.is_within(entry.placeholder, modal.content))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_holds_the_platform_for_the_process() {
        // Pin the host's own platform so the test cannot change what other
        // tests in this binary see, on any host.
        let host = TextPlatform::default();
        TextPlatform::pin(host);
        TextPlatform::pin(host);
        assert_eq!(TextPlatform::default(), host);
        assert_eq!(
            Shortcut::parse("CmdOrCtrl+K").unwrap().label(),
            Shortcut::parse_for("CmdOrCtrl+K", host)
                .unwrap()
                .label_for(host)
        );
    }

    #[test]
    fn parse_errors_name_the_bad_part() {
        assert_eq!(Shortcut::parse(""), Err(ShortcutError::Empty));
        assert_eq!(
            Shortcut::parse("Ctrl+"),
            Err(ShortcutError::EmptyToken {
                input: String::from("Ctrl+")
            })
        );
        assert_eq!(
            Shortcut::parse("Ctrl++"),
            Err(ShortcutError::EmptyToken {
                input: String::from("Ctrl++")
            })
        );
        assert_eq!(
            Shortcut::parse("Ctrl+Nope+K"),
            Err(ShortcutError::UnknownModifier {
                token: String::from("Nope")
            })
        );
        assert_eq!(
            Shortcut::parse("Ctrl+NotAKey"),
            Err(ShortcutError::UnknownKey {
                token: String::from("NotAKey")
            })
        );
    }

    #[test]
    fn menus_and_shortcuts_agree_on_syntax() {
        for (text, platform) in [
            ("CmdOrCtrl+K", TextPlatform::MacOs),
            ("CmdOrCtrl+K", TextPlatform::Linux),
            ("Alt+T", TextPlatform::Windows),
            ("Shift+F5", TextPlatform::MacOs),
            ("Escape", TextPlatform::Linux),
            ("Ctrl+Shift+/", TextPlatform::Linux),
            ("KeyX", TextPlatform::MacOs),
            ("Digit1", TextPlatform::Windows),
        ] {
            let shortcut = Shortcut::parse_for(text, platform).unwrap();
            let canonical = shortcut.menu_shortcut();
            let reparsed = Shortcut::parse_for(&canonical, platform).unwrap();
            assert_eq!(reparsed, shortcut, "{text:?} -> {canonical:?}");
        }
    }

    #[test]
    fn altgr_text_rule_is_platform_specific() {
        let modifiers = Modifiers::new(false, true, true, false);
        assert!(!altgr_text_input(TextPlatform::MacOs, modifiers, Some("@")));
        assert!(!altgr_text_input(
            TextPlatform::MacOs,
            modifiers,
            Some("\u{1}")
        ));
        assert!(altgr_text_input(TextPlatform::Linux, modifiers, Some("@")));
        assert!(altgr_text_input(
            TextPlatform::Windows,
            modifiers,
            Some("@")
        ));
        assert!(!altgr_text_input(
            TextPlatform::Linux,
            modifiers,
            Some("\u{1}")
        ));
        assert!(!altgr_text_input(
            TextPlatform::Windows,
            modifiers,
            Some("\u{1}")
        ));
        assert!(!altgr_text_input(TextPlatform::Linux, modifiers, None));
    }

    #[test]
    fn dispatch_applies_altgr_rule_per_platform() {
        let shortcut = Shortcut::parse_for("Ctrl+Alt+K", TextPlatform::Linux).unwrap();
        for (platform, expected) in [
            (TextPlatform::MacOs, true),
            (TextPlatform::Linux, false),
            (TextPlatform::Windows, false),
        ] {
            let fired = crate::reactive::signal(false);
            let flag = fired;
            let mut tree = UiTree::new();
            tree.mount_view(crate::view::component(
                "AltGrPlatform",
                crate::view::SourceLocation::new("shortcut.rs", 1, 1),
                move || {
                    use_shortcut(shortcut, move |_cx| {
                        flag.set(true);
                        true
                    });
                    crate::view::div()
                },
            ));
            let mut key = KeyEvent::new(Key::Character(String::from("k")), KeyState::Pressed);
            key.modifiers = Modifiers::new(false, true, true, false);
            key.text = Some(String::from("@"));
            let input = InputEvent::Key(key.clone());
            let handled = handle_key_shortcut(&mut tree, &key, &input, platform);
            assert_eq!(handled, expected, "{platform:?}");
            assert_eq!(fired.get(), expected, "{platform:?}");
        }
    }

    #[test]
    fn option_uses_key_without_modifiers() {
        let mut event = KeyEvent::new(Key::Character(String::from("@")), KeyState::Pressed)
            .with_physical_key(Key::Character(String::from("l")))
            .with_key_without_modifiers(Key::Character(String::from("l")));
        event.modifiers = Modifiers::new(false, false, true, false);
        event.text = Some(String::from("@"));
        let shortcut = Shortcut::parse_for("Alt+L", TextPlatform::MacOs).unwrap();
        assert!(shortcut.matches_key_event(&event));
        let shortcut = Shortcut::parse_for("Alt+L", TextPlatform::Linux).unwrap();
        assert!(shortcut.matches_key_event(&event));

        // On a non-Latin layout the physical fallback still applies even when
        // Option produced an ASCII symbol or the layout key is non-Latin.
        let mut cyrillic = KeyEvent::new(Key::Character(String::from("@")), KeyState::Pressed)
            .with_physical_key(Key::Character(String::from("k")))
            .with_key_without_modifiers(Key::Character(String::from("л")));
        cyrillic.modifiers = Modifiers::new(false, false, true, false);
        let shortcut = Shortcut::parse_for("Alt+K", TextPlatform::MacOs).unwrap();
        assert!(shortcut.matches_key_event(&cyrillic));
    }

    #[test]
    fn matching_uses_physical_keys_only_on_non_latin_layouts() {
        let shortcut = Shortcut::parse_for("CmdOrCtrl+K", TextPlatform::MacOs).unwrap();
        let mut event = KeyEvent::new(Key::Character(String::from("л")), KeyState::Pressed)
            .with_physical_key(Key::Character(String::from("k")));
        event.modifiers = Modifiers::new(false, false, false, true);
        assert!(shortcut.matches_key_event(&event));

        let shortcut = Shortcut::parse_for("Ctrl+Z", TextPlatform::Linux).unwrap();
        let mut event = KeyEvent::new(Key::Character(String::from("z")), KeyState::Pressed)
            .with_physical_key(Key::Character(String::from("y")));
        event.modifiers = Modifiers::new(false, true, false, false);
        assert!(shortcut.matches_key_event(&event));
        let mut wrong = KeyEvent::new(Key::Character(String::from("y")), KeyState::Pressed)
            .with_physical_key(Key::Character(String::from("z")));
        wrong.modifiers = Modifiers::new(false, true, false, false);
        assert!(!shortcut.matches_key_event(&wrong));
    }
}
