//! Platform input translation into `rui-core` events.
//!
//! Everything in this module is independent of a real window: the platform loop
//! collects winit fields, feeds them into `EventTranslator`, and forwards the
//! resulting [`InputEvent`]s to the application handler.

use std::path::PathBuf;

use rui_core::events::{
    FileDropEvent, ImeEvent, InputEvent, Key, KeyEvent, KeyState, Modifiers, MouseButton,
    MouseButtons, NamedKey, PointerEvent, PointerId, PointerKind, PointerPhase, ScrollEvent,
    ScrollPhase, WindowEvent,
};
use rui_core::geom::{Point, Size};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{
    ElementState, Ime, MouseButton as WinitMouseButton, MouseScrollDelta, TouchPhase,
};
use winit::keyboard::{
    Key as WinitKey, KeyCode, ModifiersState, NamedKey as WinitNamedKey, PhysicalKey,
};
use winit::window::Theme;

use crate::ime::preedit_cursor;

/// Logical pixels produced by one line of wheel scrolling.
pub(crate) const LINE_SCROLL_PIXELS: f32 = 40.0;

fn sanitize_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// Converts a physical pointer position into window logical pixels.
pub(crate) fn logical_point(position: PhysicalPosition<f64>, scale: f32) -> Point {
    let scale = sanitize_scale(scale) as f64;
    Point::new((position.x / scale) as f32, (position.y / scale) as f32)
}

/// Converts a bottom-left-origin point in logical pixels (AppKit window
/// coordinates) into rust-ui's top-left-origin window coordinates.
///
/// AppKit window coordinates are already logical pixels on macOS, so only
/// the y axis flips.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn top_left_point(x: f64, y: f64, height: f64) -> Point {
    Point::new(x as f32, (height - y) as f32)
}

/// Converts a physical window size into logical pixels.
pub(crate) fn logical_size(size: PhysicalSize<u32>, scale: f32) -> Size {
    let scale = sanitize_scale(scale);
    Size::new(size.width as f32 / scale, size.height as f32 / scale)
}

/// Maps winit modifiers plus the tracked Caps Lock state into core modifiers.
pub(crate) fn modifiers_from_state(state: ModifiersState, caps_lock: bool) -> Modifiers {
    Modifiers {
        shift: state.shift_key(),
        control: state.control_key(),
        alt: state.alt_key(),
        meta: state.super_key(),
        caps_lock,
    }
}

/// Maps a winit named key onto the core named key.
pub(crate) fn named_key(key: WinitNamedKey) -> Key {
    let named = match key {
        WinitNamedKey::Enter => NamedKey::Enter,
        WinitNamedKey::Escape => NamedKey::Escape,
        WinitNamedKey::Tab => NamedKey::Tab,
        WinitNamedKey::Backspace => NamedKey::Backspace,
        WinitNamedKey::Delete => NamedKey::Delete,
        WinitNamedKey::Insert => NamedKey::Insert,
        WinitNamedKey::Home => NamedKey::Home,
        WinitNamedKey::End => NamedKey::End,
        WinitNamedKey::PageUp => NamedKey::PageUp,
        WinitNamedKey::PageDown => NamedKey::PageDown,
        WinitNamedKey::ArrowUp => NamedKey::ArrowUp,
        WinitNamedKey::ArrowDown => NamedKey::ArrowDown,
        WinitNamedKey::ArrowLeft => NamedKey::ArrowLeft,
        WinitNamedKey::ArrowRight => NamedKey::ArrowRight,
        WinitNamedKey::Space => NamedKey::Space,
        WinitNamedKey::Shift => NamedKey::Shift,
        WinitNamedKey::Control => NamedKey::Control,
        WinitNamedKey::Alt => NamedKey::Alt,
        WinitNamedKey::Meta | WinitNamedKey::Super => NamedKey::Meta,
        WinitNamedKey::CapsLock => NamedKey::CapsLock,
        WinitNamedKey::NumLock => NamedKey::NumLock,
        WinitNamedKey::ScrollLock => NamedKey::ScrollLock,
        WinitNamedKey::PrintScreen => NamedKey::PrintScreen,
        WinitNamedKey::Pause => NamedKey::Pause,
        WinitNamedKey::ContextMenu => NamedKey::ContextMenu,
        WinitNamedKey::F1 => NamedKey::F1,
        WinitNamedKey::F2 => NamedKey::F2,
        WinitNamedKey::F3 => NamedKey::F3,
        WinitNamedKey::F4 => NamedKey::F4,
        WinitNamedKey::F5 => NamedKey::F5,
        WinitNamedKey::F6 => NamedKey::F6,
        WinitNamedKey::F7 => NamedKey::F7,
        WinitNamedKey::F8 => NamedKey::F8,
        WinitNamedKey::F9 => NamedKey::F9,
        WinitNamedKey::F10 => NamedKey::F10,
        WinitNamedKey::F11 => NamedKey::F11,
        WinitNamedKey::F12 => NamedKey::F12,
        _ => return Key::Unidentified,
    };
    Key::Named(named)
}

/// Maps a winit logical key value onto a core key.
pub(crate) fn logical_key(key: &WinitKey) -> Key {
    match key {
        WinitKey::Named(named) => named_key(*named),
        WinitKey::Character(text) => Key::Character(text.to_string()),
        _ => Key::Unidentified,
    }
}

fn character(value: &str) -> Key {
    Key::Character(String::from(value))
}

/// Maps a winit physical key position onto a core key.
///
/// Physical keys keep the base US-layout label of the key position, so
/// `KeyCode::KeyW` becomes `Character("w")` on every layout.
pub(crate) fn physical_key(physical: PhysicalKey) -> Key {
    let PhysicalKey::Code(code) = physical else {
        return Key::Unidentified;
    };
    let named = match code {
        KeyCode::Enter | KeyCode::NumpadEnter => Some(NamedKey::Enter),
        KeyCode::Escape => Some(NamedKey::Escape),
        KeyCode::Tab => Some(NamedKey::Tab),
        KeyCode::Backspace => Some(NamedKey::Backspace),
        KeyCode::Delete => Some(NamedKey::Delete),
        KeyCode::Insert => Some(NamedKey::Insert),
        KeyCode::Home => Some(NamedKey::Home),
        KeyCode::End => Some(NamedKey::End),
        KeyCode::PageUp => Some(NamedKey::PageUp),
        KeyCode::PageDown => Some(NamedKey::PageDown),
        KeyCode::ArrowUp => Some(NamedKey::ArrowUp),
        KeyCode::ArrowDown => Some(NamedKey::ArrowDown),
        KeyCode::ArrowLeft => Some(NamedKey::ArrowLeft),
        KeyCode::ArrowRight => Some(NamedKey::ArrowRight),
        KeyCode::Space => Some(NamedKey::Space),
        KeyCode::ShiftLeft | KeyCode::ShiftRight => Some(NamedKey::Shift),
        KeyCode::ControlLeft | KeyCode::ControlRight => Some(NamedKey::Control),
        KeyCode::AltLeft | KeyCode::AltRight => Some(NamedKey::Alt),
        KeyCode::SuperLeft | KeyCode::SuperRight => Some(NamedKey::Meta),
        KeyCode::CapsLock => Some(NamedKey::CapsLock),
        KeyCode::NumLock => Some(NamedKey::NumLock),
        KeyCode::ScrollLock => Some(NamedKey::ScrollLock),
        KeyCode::PrintScreen => Some(NamedKey::PrintScreen),
        KeyCode::Pause => Some(NamedKey::Pause),
        KeyCode::ContextMenu => Some(NamedKey::ContextMenu),
        KeyCode::F1 => Some(NamedKey::F1),
        KeyCode::F2 => Some(NamedKey::F2),
        KeyCode::F3 => Some(NamedKey::F3),
        KeyCode::F4 => Some(NamedKey::F4),
        KeyCode::F5 => Some(NamedKey::F5),
        KeyCode::F6 => Some(NamedKey::F6),
        KeyCode::F7 => Some(NamedKey::F7),
        KeyCode::F8 => Some(NamedKey::F8),
        KeyCode::F9 => Some(NamedKey::F9),
        KeyCode::F10 => Some(NamedKey::F10),
        KeyCode::F11 => Some(NamedKey::F11),
        KeyCode::F12 => Some(NamedKey::F12),
        _ => None,
    };
    if let Some(named) = named {
        return Key::Named(named);
    }
    let label = match code {
        KeyCode::KeyA => "a",
        KeyCode::KeyB => "b",
        KeyCode::KeyC => "c",
        KeyCode::KeyD => "d",
        KeyCode::KeyE => "e",
        KeyCode::KeyF => "f",
        KeyCode::KeyG => "g",
        KeyCode::KeyH => "h",
        KeyCode::KeyI => "i",
        KeyCode::KeyJ => "j",
        KeyCode::KeyK => "k",
        KeyCode::KeyL => "l",
        KeyCode::KeyM => "m",
        KeyCode::KeyN => "n",
        KeyCode::KeyO => "o",
        KeyCode::KeyP => "p",
        KeyCode::KeyQ => "q",
        KeyCode::KeyR => "r",
        KeyCode::KeyS => "s",
        KeyCode::KeyT => "t",
        KeyCode::KeyU => "u",
        KeyCode::KeyV => "v",
        KeyCode::KeyW => "w",
        KeyCode::KeyX => "x",
        KeyCode::KeyY => "y",
        KeyCode::KeyZ => "z",
        KeyCode::Digit0 | KeyCode::Numpad0 => "0",
        KeyCode::Digit1 | KeyCode::Numpad1 => "1",
        KeyCode::Digit2 | KeyCode::Numpad2 => "2",
        KeyCode::Digit3 | KeyCode::Numpad3 => "3",
        KeyCode::Digit4 | KeyCode::Numpad4 => "4",
        KeyCode::Digit5 | KeyCode::Numpad5 => "5",
        KeyCode::Digit6 | KeyCode::Numpad6 => "6",
        KeyCode::Digit7 | KeyCode::Numpad7 => "7",
        KeyCode::Digit8 | KeyCode::Numpad8 => "8",
        KeyCode::Digit9 | KeyCode::Numpad9 => "9",
        KeyCode::Minus | KeyCode::NumpadSubtract => "-",
        KeyCode::Equal | KeyCode::NumpadEqual => "=",
        KeyCode::NumpadAdd => "+",
        KeyCode::NumpadMultiply => "*",
        KeyCode::NumpadDivide => "/",
        KeyCode::NumpadDecimal | KeyCode::Period => ".",
        KeyCode::NumpadComma | KeyCode::Comma => ",",
        KeyCode::BracketLeft => "[",
        KeyCode::BracketRight => "]",
        KeyCode::Backslash | KeyCode::IntlBackslash | KeyCode::IntlRo => "\\",
        KeyCode::Semicolon => ";",
        KeyCode::Quote => "'",
        KeyCode::Backquote => "`",
        KeyCode::Slash => "/",
        _ => return Key::Unidentified,
    };
    character(label)
}

/// Maps a winit mouse button onto the core button type.
pub(crate) fn mouse_button(button: WinitMouseButton) -> MouseButton {
    match button {
        WinitMouseButton::Left => MouseButton::Left,
        WinitMouseButton::Right => MouseButton::Right,
        WinitMouseButton::Middle => MouseButton::Middle,
        WinitMouseButton::Back => MouseButton::Back,
        WinitMouseButton::Forward => MouseButton::Forward,
        WinitMouseButton::Other(code) => MouseButton::Other(code),
    }
}

fn scroll_phase(phase: TouchPhase) -> ScrollPhase {
    match phase {
        TouchPhase::Started => ScrollPhase::Started,
        TouchPhase::Moved => ScrollPhase::Moved,
        TouchPhase::Ended => ScrollPhase::Ended,
        TouchPhase::Cancelled => ScrollPhase::Cancelled,
    }
}

/// Maps the system theme onto the core dark-mode flag.
pub(crate) fn theme_is_dark(theme: Theme) -> bool {
    matches!(theme, Theme::Dark)
}

/// Builds a dropped-files event.
pub(crate) fn file_dropped(paths: Vec<PathBuf>, position: Point) -> InputEvent {
    InputEvent::FileDrop(FileDropEvent::Dropped { paths, position })
}

/// Builds a hovered-files event.
pub(crate) fn file_hovered(paths: Vec<PathBuf>, position: Point) -> InputEvent {
    InputEvent::FileDrop(FileDropEvent::Hovered { paths, position })
}

/// Builds a drag-left event.
pub(crate) fn file_left() -> InputEvent {
    InputEvent::FileDrop(FileDropEvent::Left)
}

/// Stateful translator for all pointer, keyboard, IME, scroll, and drop events
/// of one window.
pub(crate) struct EventTranslator {
    scale: f32,
    modifiers: Modifiers,
    last_pointer: Option<Point>,
    buttons: MouseButtons,
    last_touch: Option<(u64, Point)>,
    composing: bool,
}

impl EventTranslator {
    /// Creates a translator for a window with the given scale factor.
    pub(crate) fn new(scale: f32) -> Self {
        Self {
            scale: sanitize_scale(scale),
            modifiers: Modifiers::NONE,
            last_pointer: None,
            buttons: MouseButtons::default(),
            last_touch: None,
            composing: false,
        }
    }

    /// Updates the scale factor used for subsequent physical-to-logical conversions.
    pub(crate) fn set_scale(&mut self, scale: f32) {
        self.scale = sanitize_scale(scale);
    }

    /// Returns the last known pointer position in logical pixels.
    pub(crate) fn pointer_position(&self) -> Point {
        self.last_pointer.unwrap_or(Point::ZERO)
    }

    fn pointer_event(
        &self,
        pointer_id: PointerId,
        phase: PointerPhase,
        position: Point,
        delta: Point,
        button: Option<MouseButton>,
        kind: PointerKind,
    ) -> InputEvent {
        InputEvent::Pointer(PointerEvent {
            pointer_id,
            phase,
            position,
            delta,
            button,
            buttons: self.buttons,
            modifiers: self.modifiers,
            kind,
        })
    }

    /// Translates a cursor movement event.
    pub(crate) fn cursor_moved(&mut self, position: PhysicalPosition<f64>) -> InputEvent {
        let position = logical_point(position, self.scale);
        let delta = match self.last_pointer {
            Some(previous) => Point::new(position.x - previous.x, position.y - previous.y),
            None => Point::ZERO,
        };
        self.last_pointer = Some(position);
        self.pointer_event(
            PointerId(0),
            PointerPhase::Move,
            position,
            delta,
            None,
            PointerKind::Mouse,
        )
    }

    /// Translates a cursor entering the window.
    pub(crate) fn cursor_entered(&self) -> InputEvent {
        self.pointer_event(
            PointerId(0),
            PointerPhase::Enter,
            self.pointer_position(),
            Point::ZERO,
            None,
            PointerKind::Mouse,
        )
    }

    /// Translates a cursor leaving the window.
    pub(crate) fn cursor_left(&mut self) -> InputEvent {
        let position = self.pointer_position();
        self.last_pointer = None;
        self.pointer_event(
            PointerId(0),
            PointerPhase::Leave,
            position,
            Point::ZERO,
            None,
            PointerKind::Mouse,
        )
    }

    /// Translates a mouse button press or release.
    pub(crate) fn mouse_input(
        &mut self,
        state: ElementState,
        button: WinitMouseButton,
    ) -> InputEvent {
        let button = mouse_button(button);
        let phase = match state {
            ElementState::Pressed => {
                set_button(&mut self.buttons, button, true);
                PointerPhase::Down
            }
            ElementState::Released => {
                set_button(&mut self.buttons, button, false);
                PointerPhase::Up
            }
        };
        self.pointer_event(
            PointerId(0),
            phase,
            self.pointer_position(),
            Point::ZERO,
            Some(button),
            PointerKind::Mouse,
        )
    }

    /// Translates a touch contact event.
    pub(crate) fn touch(
        &mut self,
        id: u64,
        phase: TouchPhase,
        location: PhysicalPosition<f64>,
    ) -> InputEvent {
        let position = logical_point(location, self.scale);
        let delta = match (self.last_touch, phase) {
            (Some((last_id, previous)), _) if last_id == id => {
                Point::new(position.x - previous.x, position.y - previous.y)
            }
            _ => Point::ZERO,
        };
        let phase = match phase {
            TouchPhase::Started => {
                self.last_touch = Some((id, position));
                PointerPhase::Down
            }
            TouchPhase::Moved => {
                self.last_touch = Some((id, position));
                PointerPhase::Move
            }
            TouchPhase::Ended => {
                self.last_touch = None;
                PointerPhase::Up
            }
            TouchPhase::Cancelled => {
                self.last_touch = None;
                PointerPhase::Cancel
            }
        };
        self.pointer_event(
            PointerId(id),
            phase,
            position,
            delta,
            None,
            PointerKind::Touch,
        )
    }

    /// Translates a mouse wheel or trackpad scroll event.
    ///
    /// Winit reports positive deltas for scrolling up and left, while
    /// `ScrollEvent.delta` is the content offset change (positive scrolls
    /// toward the end), so both axes are negated here.
    pub(crate) fn scroll(&self, delta: MouseScrollDelta, phase: TouchPhase) -> InputEvent {
        let delta = match delta {
            MouseScrollDelta::LineDelta(x, y) => {
                Point::new(-x * LINE_SCROLL_PIXELS, -y * LINE_SCROLL_PIXELS)
            }
            MouseScrollDelta::PixelDelta(position) => {
                let scale = sanitize_scale(self.scale);
                Point::new(-position.x as f32 / scale, -position.y as f32 / scale)
            }
        };
        InputEvent::Scroll(ScrollEvent {
            position: self.pointer_position(),
            delta,
            phase: scroll_phase(phase),
            modifiers: self.modifiers,
        })
    }

    /// Translates a modifier state change.
    pub(crate) fn modifiers_changed(&mut self, state: ModifiersState) -> InputEvent {
        self.modifiers = modifiers_from_state(state, self.modifiers.caps_lock);
        InputEvent::ModifiersChanged(self.modifiers)
    }

    /// Translates a keyboard event with logical and physical key values.
    pub(crate) fn key(
        &mut self,
        logical: &WinitKey,
        key_without_modifiers: &WinitKey,
        physical: PhysicalKey,
        text: Option<&str>,
        state: ElementState,
        repeat: bool,
    ) -> InputEvent {
        let caps_lock_key = matches!(logical, WinitKey::Named(WinitNamedKey::CapsLock))
            || matches!(physical, PhysicalKey::Code(KeyCode::CapsLock));
        if caps_lock_key && state == ElementState::Pressed && !repeat {
            self.modifiers.caps_lock = !self.modifiers.caps_lock;
        }
        let state = match state {
            ElementState::Pressed => KeyState::Pressed,
            ElementState::Released => KeyState::Released,
        };
        InputEvent::Key(KeyEvent {
            key: logical_key(logical),
            physical_key: physical_key(physical),
            key_without_modifiers: logical_key(key_without_modifiers),
            state,
            modifiers: self.modifiers,
            text: text.map(str::to_owned),
            repeat,
            is_composing: self.composing,
        })
    }

    /// Translates an IME event and tracks composition state for key events.
    pub(crate) fn ime(&mut self, ime: &Ime) -> InputEvent {
        let event = match ime {
            Ime::Enabled => ImeEvent::Enabled,
            Ime::Disabled => {
                self.composing = false;
                ImeEvent::Disabled
            }
            Ime::Preedit(text, cursor) => {
                self.composing = !text.is_empty();
                ImeEvent::Preedit {
                    text: text.clone(),
                    cursor: preedit_cursor(text, *cursor),
                }
            }
            Ime::Commit(text) => {
                self.composing = false;
                ImeEvent::Commit(text.clone())
            }
        };
        InputEvent::Ime(event)
    }
}

fn set_button(buttons: &mut MouseButtons, button: MouseButton, pressed: bool) {
    match button {
        MouseButton::Left => buttons.left = pressed,
        MouseButton::Right => buttons.right = pressed,
        MouseButton::Middle => buttons.middle = pressed,
        MouseButton::Back => buttons.back = pressed,
        MouseButton::Forward => buttons.forward = pressed,
        MouseButton::Other(_) => {}
    }
}

/// Translates a window focus change.
pub(crate) fn focus_changed(focused: bool) -> InputEvent {
    InputEvent::Window(WindowEvent::Focused(focused))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_event(event: InputEvent) -> KeyEvent {
        match event {
            InputEvent::Key(key) => key,
            other => panic!("expected key event, got {other:?}"),
        }
    }

    fn pointer_event(event: InputEvent) -> PointerEvent {
        match event {
            InputEvent::Pointer(pointer) => pointer,
            other => panic!("expected pointer event, got {other:?}"),
        }
    }

    fn scroll_event(event: InputEvent) -> ScrollEvent {
        match event {
            InputEvent::Scroll(scroll) => scroll,
            other => panic!("expected scroll event, got {other:?}"),
        }
    }

    #[test]
    fn modifiers_include_tracked_caps_lock() {
        let mods = modifiers_from_state(
            ModifiersState::SHIFT | ModifiersState::CONTROL | ModifiersState::ALT,
            true,
        );
        assert!(mods.shift);
        assert!(mods.control);
        assert!(mods.alt);
        assert!(!mods.meta);
        assert!(mods.caps_lock);
    }

    #[test]
    fn key_carries_logical_and_physical_values() {
        let mut translator = EventTranslator::new(2.0);
        let event = key_event(translator.key(
            &WinitKey::Character("z".into()),
            &WinitKey::Character("z".into()),
            PhysicalKey::Code(KeyCode::KeyY),
            Some("z"),
            ElementState::Pressed,
            false,
        ));
        assert_eq!(event.key, Key::Character(String::from("z")));
        assert_eq!(event.physical_key, Key::Character(String::from("y")));
        assert_eq!(
            event.key_without_modifiers,
            Key::Character(String::from("z"))
        );
        assert_eq!(event.state, KeyState::Pressed);
        assert_eq!(event.text.as_deref(), Some("z"));
        assert!(!event.repeat);
        assert!(!event.is_composing);
        assert_eq!(event.modifiers, Modifiers::NONE);
    }

    #[test]
    fn key_carries_key_without_modifiers() {
        let mut translator = EventTranslator::new(1.0);
        let event = key_event(translator.key(
            &WinitKey::Character("@".into()),
            &WinitKey::Character("l".into()),
            PhysicalKey::Code(KeyCode::KeyL),
            Some("@"),
            ElementState::Pressed,
            false,
        ));
        assert_eq!(event.key, Key::Character(String::from("@")));
        assert_eq!(
            event.key_without_modifiers,
            Key::Character(String::from("l"))
        );
    }

    #[test]
    fn key_repeat_and_release_keep_modifiers() {
        let mut translator = EventTranslator::new(1.0);
        translator.modifiers_changed(ModifiersState::SHIFT | ModifiersState::SUPER);
        let event = key_event(translator.key(
            &WinitKey::Named(WinitNamedKey::F5),
            &WinitKey::Named(WinitNamedKey::F5),
            PhysicalKey::Code(KeyCode::F5),
            None,
            ElementState::Pressed,
            true,
        ));
        assert_eq!(event.key, Key::Named(NamedKey::F5));
        assert_eq!(event.physical_key, Key::Named(NamedKey::F5));
        assert!(event.modifiers.shift);
        assert!(event.modifiers.meta);
        assert!(event.repeat);

        let released = key_event(translator.key(
            &WinitKey::Character("A".into()),
            &WinitKey::Character("A".into()),
            PhysicalKey::Code(KeyCode::KeyA),
            None,
            ElementState::Released,
            false,
        ));
        assert_eq!(released.state, KeyState::Released);
        assert!(released.text.is_none());
        assert!(released.modifiers.shift);
    }

    #[test]
    fn named_and_unmapped_keys() {
        assert_eq!(
            logical_key(&WinitKey::Named(WinitNamedKey::Escape)),
            Key::Named(NamedKey::Escape)
        );
        assert_eq!(
            logical_key(&WinitKey::Named(WinitNamedKey::ArrowLeft)),
            Key::Named(NamedKey::ArrowLeft)
        );
        assert_eq!(
            logical_key(&WinitKey::Named(WinitNamedKey::Super)),
            Key::Named(NamedKey::Meta)
        );
        assert_eq!(
            logical_key(&WinitKey::Named(WinitNamedKey::Help)),
            Key::Unidentified
        );
        assert_eq!(
            physical_key(PhysicalKey::Code(KeyCode::Space)),
            Key::Named(NamedKey::Space)
        );
        assert_eq!(
            physical_key(PhysicalKey::Code(KeyCode::ControlRight)),
            Key::Named(NamedKey::Control)
        );
        assert_eq!(
            physical_key(PhysicalKey::Unidentified(
                winit::keyboard::NativeKeyCode::Unidentified
            )),
            Key::Unidentified
        );
    }

    #[test]
    fn caps_lock_toggles_on_press_only() {
        let mut translator = EventTranslator::new(1.0);
        let pressed = key_event(translator.key(
            &WinitKey::Named(WinitNamedKey::CapsLock),
            &WinitKey::Named(WinitNamedKey::CapsLock),
            PhysicalKey::Code(KeyCode::CapsLock),
            None,
            ElementState::Pressed,
            false,
        ));
        assert!(pressed.modifiers.caps_lock);
        let repeat = key_event(translator.key(
            &WinitKey::Named(WinitNamedKey::CapsLock),
            &WinitKey::Named(WinitNamedKey::CapsLock),
            PhysicalKey::Code(KeyCode::CapsLock),
            None,
            ElementState::Pressed,
            true,
        ));
        assert!(repeat.modifiers.caps_lock);
        let released = key_event(translator.key(
            &WinitKey::Named(WinitNamedKey::CapsLock),
            &WinitKey::Named(WinitNamedKey::CapsLock),
            PhysicalKey::Code(KeyCode::CapsLock),
            None,
            ElementState::Released,
            false,
        ));
        assert!(released.modifiers.caps_lock);
        let second = key_event(translator.key(
            &WinitKey::Named(WinitNamedKey::CapsLock),
            &WinitKey::Named(WinitNamedKey::CapsLock),
            PhysicalKey::Code(KeyCode::CapsLock),
            None,
            ElementState::Pressed,
            false,
        ));
        assert!(!second.modifiers.caps_lock);
    }

    #[test]
    fn ime_events_are_forwarded_and_mark_composition() {
        let mut translator = EventTranslator::new(1.0);
        assert_eq!(
            translator.ime(&Ime::Enabled),
            InputEvent::Ime(ImeEvent::Enabled)
        );
        assert_eq!(
            translator.ime(&Ime::Preedit(String::from("に"), Some((0, 3)))),
            InputEvent::Ime(ImeEvent::Preedit {
                text: String::from("に"),
                cursor: Some(0..3),
            })
        );
        let composing = key_event(translator.key(
            &WinitKey::Named(WinitNamedKey::Enter),
            &WinitKey::Named(WinitNamedKey::Enter),
            PhysicalKey::Code(KeyCode::Enter),
            None,
            ElementState::Pressed,
            false,
        ));
        assert!(composing.is_composing);

        assert_eq!(
            translator.ime(&Ime::Commit(String::from("日本"))),
            InputEvent::Ime(ImeEvent::Commit(String::from("日本")))
        );
        let committed = key_event(translator.key(
            &WinitKey::Character("a".into()),
            &WinitKey::Character("a".into()),
            PhysicalKey::Code(KeyCode::KeyA),
            Some("a"),
            ElementState::Pressed,
            false,
        ));
        assert!(!committed.is_composing);
        assert_eq!(
            translator.ime(&Ime::Disabled),
            InputEvent::Ime(ImeEvent::Disabled)
        );
    }

    #[test]
    fn scroll_wheel_is_in_lines_and_trackpad_in_pixels_with_phases() {
        let mut translator = EventTranslator::new(2.0);
        translator.cursor_moved(PhysicalPosition::new(40.0, 80.0));
        translator.modifiers_changed(ModifiersState::CONTROL);

        let wheel = scroll_event(
            translator.scroll(MouseScrollDelta::LineDelta(0.0, -1.0), TouchPhase::Moved),
        );
        assert_eq!(wheel.position, Point::new(20.0, 40.0));
        assert_eq!(wheel.delta, Point::new(0.0, LINE_SCROLL_PIXELS));
        assert_eq!(wheel.phase, ScrollPhase::Moved);
        assert!(wheel.modifiers.control);

        let started = scroll_event(translator.scroll(
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(10.0, 20.0)),
            TouchPhase::Started,
        ));
        assert_eq!(started.delta, Point::new(-5.0, -10.0));
        assert_eq!(started.phase, ScrollPhase::Started);

        let ended = scroll_event(translator.scroll(
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 0.0)),
            TouchPhase::Ended,
        ));
        assert_eq!(ended.phase, ScrollPhase::Ended);

        let cancelled = scroll_event(
            translator.scroll(MouseScrollDelta::LineDelta(1.0, 0.0), TouchPhase::Cancelled),
        );
        assert_eq!(cancelled.delta, Point::new(-LINE_SCROLL_PIXELS, 0.0));
        assert_eq!(cancelled.phase, ScrollPhase::Cancelled);
    }

    #[test]
    fn scroll_wheel_up_and_left_produce_negative_deltas() {
        let translator = EventTranslator::new(1.0);

        // Winit reports wheel-up as LineDelta(0, 1); the content offset must
        // decrease, so delta.y is negative.
        let wheel_up = scroll_event(
            translator.scroll(MouseScrollDelta::LineDelta(0.0, 1.0), TouchPhase::Moved),
        );
        assert_eq!(wheel_up.delta, Point::new(0.0, -LINE_SCROLL_PIXELS));

        let trackpad_up = scroll_event(translator.scroll(
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 20.0)),
            TouchPhase::Moved,
        ));
        assert_eq!(trackpad_up.delta, Point::new(0.0, -20.0));

        // Winit reports positive x for scrolling left, which also moves the
        // offset toward the start.
        let wheel_left = scroll_event(
            translator.scroll(MouseScrollDelta::LineDelta(1.0, 0.0), TouchPhase::Moved),
        );
        assert_eq!(wheel_left.delta, Point::new(-LINE_SCROLL_PIXELS, 0.0));

        let trackpad_left = scroll_event(translator.scroll(
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(20.0, 0.0)),
            TouchPhase::Moved,
        ));
        assert_eq!(trackpad_left.delta, Point::new(-20.0, 0.0));
    }

    #[test]
    fn pointer_tracks_scale_delta_buttons_and_enter_leave() {
        let mut translator = EventTranslator::new(2.0);
        let entered = pointer_event(translator.cursor_entered());
        assert_eq!(entered.phase, PointerPhase::Enter);
        assert_eq!(entered.position, Point::ZERO);

        let moved = pointer_event(translator.cursor_moved(PhysicalPosition::new(20.0, 40.0)));
        assert_eq!(moved.phase, PointerPhase::Move);
        assert_eq!(moved.position, Point::new(10.0, 20.0));
        assert_eq!(moved.delta, Point::ZERO);
        assert_eq!(moved.kind, PointerKind::Mouse);
        assert!(!moved.buttons.left);

        let moved_again = pointer_event(translator.cursor_moved(PhysicalPosition::new(30.0, 50.0)));
        assert_eq!(moved_again.position, Point::new(15.0, 25.0));
        assert_eq!(moved_again.delta, Point::new(5.0, 5.0));

        let down =
            pointer_event(translator.mouse_input(ElementState::Pressed, WinitMouseButton::Left));
        assert_eq!(down.phase, PointerPhase::Down);
        assert_eq!(down.button, Some(MouseButton::Left));
        assert_eq!(down.position, Point::new(15.0, 25.0));
        assert!(down.buttons.left);
        assert!(!down.buttons.right);

        let right =
            pointer_event(translator.mouse_input(ElementState::Pressed, WinitMouseButton::Right));
        assert!(right.buttons.left && right.buttons.right);
        let other = pointer_event(
            translator.mouse_input(ElementState::Pressed, WinitMouseButton::Other(7)),
        );
        assert_eq!(other.button, Some(MouseButton::Other(7)));
        let dragged = pointer_event(translator.cursor_moved(PhysicalPosition::new(40.0, 60.0)));
        assert!(
            dragged.buttons.left,
            "mouse moves while the button is held report it pressed"
        );
        let up =
            pointer_event(translator.mouse_input(ElementState::Released, WinitMouseButton::Left));
        assert_eq!(up.phase, PointerPhase::Up);
        assert!(!up.buttons.left && up.buttons.right);

        let left = pointer_event(translator.cursor_left());
        assert_eq!(left.phase, PointerPhase::Leave);
        let reentered = pointer_event(translator.cursor_moved(PhysicalPosition::new(100.0, 100.0)));
        assert_eq!(reentered.delta, Point::ZERO);
    }

    #[test]
    fn touch_events_map_to_pointer_kinds() {
        let mut translator = EventTranslator::new(2.0);
        let down = pointer_event(translator.touch(
            3,
            TouchPhase::Started,
            PhysicalPosition::new(10.0, 20.0),
        ));
        assert_eq!(down.pointer_id, PointerId(3));
        assert_eq!(down.kind, PointerKind::Touch);
        assert_eq!(down.phase, PointerPhase::Down);
        assert_eq!(down.position, Point::new(5.0, 10.0));
        assert!(
            down.buttons == MouseButtons::default(),
            "touch events carry no mouse buttons"
        );
        let moved = pointer_event(translator.touch(
            3,
            TouchPhase::Moved,
            PhysicalPosition::new(14.0, 26.0),
        ));
        assert_eq!(moved.phase, PointerPhase::Move);
        assert_eq!(moved.delta, Point::new(2.0, 3.0));
        assert!(moved.buttons == MouseButtons::default());
        let up = pointer_event(translator.touch(
            3,
            TouchPhase::Ended,
            PhysicalPosition::new(14.0, 26.0),
        ));
        assert_eq!(up.phase, PointerPhase::Up);
        let cancel = pointer_event(translator.touch(
            4,
            TouchPhase::Cancelled,
            PhysicalPosition::new(0.0, 0.0),
        ));
        assert_eq!(cancel.phase, PointerPhase::Cancel);
    }

    #[test]
    fn top_left_point_flips_the_y_axis() {
        assert_eq!(top_left_point(10.0, 20.0, 100.0), Point::new(10.0, 80.0));
        assert_eq!(top_left_point(0.0, 100.0, 100.0), Point::new(0.0, 0.0));
        assert_eq!(top_left_point(5.0, 0.0, 100.0), Point::new(5.0, 100.0));
    }

    #[test]
    fn window_helpers_convert_size_theme_focus_and_files() {
        assert_eq!(
            logical_size(PhysicalSize::new(1600, 1200), 2.0),
            Size::new(800.0, 600.0)
        );
        assert_eq!(
            logical_size(PhysicalSize::new(100, 50), 0.0),
            Size::new(100.0, 50.0)
        );
        assert!(theme_is_dark(Theme::Dark));
        assert!(!theme_is_dark(Theme::Light));
        assert_eq!(
            focus_changed(true),
            InputEvent::Window(WindowEvent::Focused(true))
        );
        let path = PathBuf::from("/tmp/a.txt");
        assert_eq!(
            file_dropped(vec![path.clone()], Point::new(1.0, 2.0)),
            InputEvent::FileDrop(FileDropEvent::Dropped {
                paths: vec![path.clone()],
                position: Point::new(1.0, 2.0),
            })
        );
        assert_eq!(
            file_hovered(vec![path.clone()], Point::new(3.0, 4.0)),
            InputEvent::FileDrop(FileDropEvent::Hovered {
                paths: vec![path],
                position: Point::new(3.0, 4.0),
            })
        );
        assert_eq!(file_left(), InputEvent::FileDrop(FileDropEvent::Left));
    }
}
