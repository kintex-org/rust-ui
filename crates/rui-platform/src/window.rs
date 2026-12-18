//! Native window creation and management.

use std::sync::Arc;

use rui_core::geom::{Rect, Size};
use rui_core::traits::{Cursor, ResizeEdge, WindowOptions};
use winit::dpi::LogicalSize;
use winit::window::{CursorIcon, ResizeDirection, Window, WindowAttributes};

use crate::access::AccessState;
use crate::ime::{ImeNativeState, ImeTransition};
use crate::input::{EventTranslator, logical_size};

/// Live state of one native window.
pub(crate) struct WindowEntry {
    /// Dropped before the native window so the adapter can detach safely.
    pub(crate) access: AccessState,
    pub(crate) window: Arc<Window>,
    pub(crate) size: Size,
    pub(crate) scale: f32,
    pub(crate) translator: EventTranslator,
    pub(crate) redraw_requested: bool,
    pub(crate) transparent: bool,
    ime_allowed: bool,
    ime_area: Option<Rect>,
    ime_focused: bool,
    ime_session: u64,
    ime_applied: ImeNativeState,
}

impl WindowEntry {
    /// Creates the entry from a freshly created winit window and its adapter.
    pub(crate) fn new(
        window: Window,
        redraw_requested: bool,
        access: AccessState,
        transparent: bool,
    ) -> Self {
        let scale = window.scale_factor() as f32;
        let size = logical_size(window.inner_size(), scale);
        let focused = window.has_focus();
        Self {
            access,
            window: Arc::new(window),
            size,
            scale,
            translator: EventTranslator::new(scale),
            redraw_requested,
            transparent,
            ime_allowed: false,
            ime_area: None,
            ime_focused: focused,
            ime_session: 0,
            ime_applied: ImeNativeState::DISABLED,
        }
    }

    pub(crate) fn set_ime_allowed(&mut self, allowed: bool) {
        self.ime_allowed = allowed;
        self.sync_ime();
    }

    pub(crate) fn set_ime_area(&mut self, area: Option<Rect>) {
        self.ime_area = area;
        self.sync_ime();
    }

    /// Records the focused editor; the next area/allowed sync applies it.
    pub(crate) fn set_ime_session(&mut self, session: u64) {
        self.ime_session = session;
    }

    pub(crate) fn set_focused(&mut self, focused: bool) {
        self.ime_focused = focused;
        self.sync_ime();
    }

    pub(crate) fn sync_ime(&mut self) {
        let desired = ImeNativeState::desired_for_session(
            self.ime_allowed,
            self.ime_focused,
            self.ime_area,
            self.scale,
            self.ime_session,
        );
        match desired.transition(self.ime_applied) {
            ImeTransition::None => {}
            ImeTransition::Enable(position, size) => {
                self.window.set_ime_allowed(true);
                self.window.set_ime_cursor_area(position, size);
            }
            ImeTransition::Move(position, size) => {
                self.window.set_ime_cursor_area(position, size);
            }
            ImeTransition::Restart(position, size) => {
                self.window.set_ime_allowed(false);
                self.window.set_ime_allowed(true);
                self.window.set_ime_cursor_area(position, size);
            }
            ImeTransition::Disable => self.window.set_ime_allowed(false),
        }
        self.ime_applied = desired;
    }
}

/// A window requested through `Platform::create_window` that still waits for
/// the event loop to create its native handle.
pub(crate) struct PendingWindow {
    pub(crate) id: rui_core::traits::WindowId,
    pub(crate) options: WindowOptions,
    pub(crate) redraw_requested: bool,
}

/// Builds winit window attributes from the core window options.
pub(crate) fn window_attributes(options: &WindowOptions) -> WindowAttributes {
    let mut attributes = Window::default_attributes()
        .with_title(options.title.clone())
        .with_inner_size(LogicalSize::new(
            f64::from(options.size.width),
            f64::from(options.size.height),
        ))
        .with_resizable(options.resizable)
        .with_decorations(options.decorations)
        .with_transparent(options.transparent)
        // AccessKit must be attached before the first show; the caller shows the
        // window immediately after creating its adapter.
        .with_visible(false);
    if let Some(min_size) = options.min_size {
        attributes = attributes.with_min_inner_size(LogicalSize::new(
            f64::from(min_size.width),
            f64::from(min_size.height),
        ));
    }
    attributes
}

/// Maps a core cursor shape onto the native cursor icon.
pub(crate) fn cursor_icon(cursor: Cursor) -> CursorIcon {
    match cursor {
        Cursor::Default => CursorIcon::Default,
        Cursor::Pointer => CursorIcon::Pointer,
        Cursor::Text => CursorIcon::Text,
        Cursor::Crosshair => CursorIcon::Crosshair,
        Cursor::Move => CursorIcon::Move,
        Cursor::NotAllowed => CursorIcon::NotAllowed,
        Cursor::Grab => CursorIcon::Grab,
        Cursor::Grabbing => CursorIcon::Grabbing,
        Cursor::ResizeHorizontal => CursorIcon::EwResize,
        Cursor::ResizeVertical => CursorIcon::NsResize,
        Cursor::ResizeNwSe => CursorIcon::NwseResize,
        Cursor::ResizeNeSw => CursorIcon::NeswResize,
        Cursor::Wait => CursorIcon::Wait,
        Cursor::Progress => CursorIcon::Progress,
        Cursor::Help => CursorIcon::Help,
    }
}

/// Maps a core resize edge onto the native winit resize direction.
pub(crate) fn resize_direction(edge: ResizeEdge) -> ResizeDirection {
    match edge {
        ResizeEdge::Top => ResizeDirection::North,
        ResizeEdge::TopRight => ResizeDirection::NorthEast,
        ResizeEdge::Right => ResizeDirection::East,
        ResizeEdge::BottomRight => ResizeDirection::SouthEast,
        ResizeEdge::Bottom => ResizeDirection::South,
        ResizeEdge::BottomLeft => ResizeDirection::SouthWest,
        ResizeEdge::Left => ResizeDirection::West,
        ResizeEdge::TopLeft => ResizeDirection::NorthWest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_resize_edges_map_to_distinct_directions() {
        assert_eq!(resize_direction(ResizeEdge::Top), ResizeDirection::North);
        assert_eq!(
            resize_direction(ResizeEdge::TopRight),
            ResizeDirection::NorthEast
        );
        assert_eq!(resize_direction(ResizeEdge::Right), ResizeDirection::East);
        assert_eq!(
            resize_direction(ResizeEdge::BottomRight),
            ResizeDirection::SouthEast
        );
        assert_eq!(resize_direction(ResizeEdge::Bottom), ResizeDirection::South);
        assert_eq!(
            resize_direction(ResizeEdge::BottomLeft),
            ResizeDirection::SouthWest
        );
        assert_eq!(resize_direction(ResizeEdge::Left), ResizeDirection::West);
        assert_eq!(
            resize_direction(ResizeEdge::TopLeft),
            ResizeDirection::NorthWest
        );
    }
}
