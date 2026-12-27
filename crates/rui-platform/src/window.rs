//! Native window creation and management.

use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(any(target_os = "macos", test))]
use rui_core::geom::Point;
use rui_core::geom::{Rect, Size};
use rui_core::traits::{Cursor, ResizeEdge, TitleBarOptions, WindowOptions};
use winit::dpi::LogicalSize;
use winit::window::{CursorIcon, ResizeDirection, Window, WindowAttributes};

use crate::access::AccessState;
use crate::ime::{ImeNativeState, ImeTransition};
use crate::input::{EventTranslator, logical_size};

/// Time a new window has to become visible before it can count as hidden.
const OPENING_TIME: Duration = Duration::from_secs(1);

/// Spreads the redraws of one window over the refreshes of its display.
///
/// winit delivers a requested redraw at once. An animation that asks for the
/// next frame while it draws one would run ahead of the display until the
/// surface has no texture left and then block the UI thread for most of every
/// refresh, with input waiting behind it. So a window draws once per refresh,
/// and a further request waits for the next tick of its frame clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FramePacing {
    /// The clock ticks; otherwise requests are delivered at once.
    running: bool,
    /// A frame was drawn or requested since the last tick.
    busy: bool,
    held: bool,
}

impl FramePacing {
    /// Records a redraw request; returns `true` when it is delivered now.
    pub(crate) fn request_redraw(&mut self) -> bool {
        if self.running && self.busy {
            self.held = true;
            return false;
        }
        self.busy = self.running;
        true
    }

    /// Records a drawn frame; returns `true` when the clock has to start.
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn frame_drawn(&mut self) -> bool {
        self.busy = true;
        !std::mem::replace(&mut self.running, true)
    }

    /// Records a refresh of the display; returns `true` when a held redraw is
    /// due. A refresh without a frame since the last one stops the clock.
    pub(crate) fn tick(&mut self) -> bool {
        let due = std::mem::take(&mut self.held);
        self.running = due || self.busy;
        self.busy = due;
        due
    }

    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn is_running(&self) -> bool {
        self.running
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn holds_redraw(&self) -> bool {
        self.held
    }
}

/// Occlusion state of one window and the redraw requests held back while
/// the window is occluded.
///
/// Redraw requests of an occluded window are coalesced and delivered at most
/// every 250 ms. This presents real changes without drawing infinite
/// animations, and keeps apps that rely on continuous frames (for example
/// `RUI_SMOKE_FRAMES` runs) making progress while occluded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct OcclusionState {
    occluded: bool,
    held_redraw: bool,
}

impl OcclusionState {
    /// Records a redraw request; returns `true` when it is delivered now.
    pub(crate) fn request_redraw(&mut self) -> bool {
        self.held_redraw = true;
        self.take_if_visible()
    }

    /// Records an occlusion change; returns `true` when the window shows again
    /// and has to be redrawn. That does not depend on a held request, so the
    /// current animation phase appears even after an idle hidden period.
    pub(crate) fn set_occluded(&mut self, occluded: bool) -> bool {
        let shows_again = self.occluded && !occluded;
        self.occluded = occluded;
        self.take_if_visible() || shows_again
    }

    pub(crate) fn is_occluded(&self) -> bool {
        self.occluded
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn holds_redraw(&self) -> bool {
        self.held_redraw
    }

    /// Delivers one throttled redraw while occluded; returns `true` when a
    /// redraw was held.
    pub(crate) fn deliver_throttled(&mut self) -> bool {
        if self.occluded && self.held_redraw {
            self.held_redraw = false;
            true
        } else {
            false
        }
    }

    fn take_if_visible(&mut self) -> bool {
        if !self.occluded && self.held_redraw {
            self.held_redraw = false;
            true
        } else {
            false
        }
    }
}

/// Live state of one native window.
pub(crate) struct WindowEntry {
    /// Dropped before the native window so the adapter can detach safely.
    pub(crate) access: AccessState,
    pub(crate) window: Arc<Window>,
    pub(crate) size: Size,
    pub(crate) scale: f32,
    pub(crate) translator: EventTranslator,
    pub(crate) occlusion: OcclusionState,
    created: Instant,
    pacing: FramePacing,
    #[cfg(target_os = "macos")]
    clock: Option<crate::native::FrameClock>,
    pub(crate) transparent: bool,
    titlebar: TitleBarOptions,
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
        access: AccessState,
        transparent: bool,
        titlebar: TitleBarOptions,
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
            occlusion: OcclusionState::default(),
            created: Instant::now(),
            pacing: FramePacing::default(),
            #[cfg(target_os = "macos")]
            clock: None,
            transparent,
            titlebar,
            ime_allowed: false,
            ime_area: None,
            ime_focused: focused,
            ime_session: 0,
            ime_applied: ImeNativeState::DISABLED,
        }
    }

    /// Draws at the pace of `clock` from now on.
    #[cfg(target_os = "macos")]
    pub(crate) fn set_clock(&mut self, clock: Option<crate::native::FrameClock>) {
        self.clock = clock;
    }

    /// Requests a redraw; returns `false` when it is held back.
    pub(crate) fn request_redraw(&mut self) -> bool {
        let deliver = self.occlusion.request_redraw() && self.pacing.request_redraw();
        if deliver {
            self.window.request_redraw();
        }
        deliver
    }

    /// Notes that a frame is being drawn.
    pub(crate) fn frame_drawn(&mut self) {
        #[cfg(target_os = "macos")]
        if let Some(clock) = &self.clock
            && self.pacing.frame_drawn()
        {
            clock.set_running(true);
        }
    }

    /// Delivers a redraw held back for the next refresh of the display.
    pub(crate) fn frame_tick(&mut self) {
        if self.pacing.tick() {
            self.window.request_redraw();
        }
        #[cfg(target_os = "macos")]
        if let Some(clock) = &self.clock
            && !self.pacing.is_running()
        {
            clock.set_running(false);
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn holds_redraw(&self) -> bool {
        self.occlusion.holds_redraw() || self.pacing.holds_redraw()
    }

    /// Delivers a redraw held back for too long: the window is hidden, or its
    /// frame clock stopped ticking, for example because the display sleeps.
    pub(crate) fn deliver_overdue_redraw(&mut self) {
        if self.occlusion.deliver_throttled() {
            self.window.request_redraw();
        } else {
            self.frame_tick();
        }
    }

    /// Notices a window that was opened out of sight, for example on another
    /// space. macOS only reports changes, so no event says so. A window that is
    /// just opening is not visible yet either and has to draw its first frames.
    pub(crate) fn sync_occlusion(&mut self) {
        #[cfg(target_os = "macos")]
        if self.created.elapsed() >= OPENING_TIME && crate::native::window_hidden(&self.window) {
            self.occlusion.set_occluded(true);
        }
        // The event is reliable elsewhere.
        #[cfg(not(target_os = "macos"))]
        let _ = (self.created, OPENING_TIME);
    }

    /// Re-applies the configured macOS title bar geometry.
    pub(crate) fn apply_titlebar(&self) {
        #[cfg(target_os = "macos")]
        crate::native::apply_titlebar(&self.window, self.titlebar);
        // Other platforms ignore the option, so the field stays harmless.
        #[cfg(not(target_os = "macos"))]
        let _ = self.titlebar;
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

/// Platform attributes derived from the window title bar options.
#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct TitleBarStyle {
    /// Make the title bar transparent.
    pub(crate) transparent_titlebar: bool,
    /// Hide the window title text.
    pub(crate) hidden_title: bool,
    /// Extend content behind the title bar.
    pub(crate) full_size_content: bool,
    /// Requested traffic-light offset in logical pixels.
    pub(crate) traffic_light_position: Option<Point>,
}

/// Maps the platform-neutral title bar options to native attributes.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn titlebar_style(options: &WindowOptions) -> TitleBarStyle {
    TitleBarStyle {
        transparent_titlebar: options.titlebar.hidden_title,
        hidden_title: options.titlebar.hidden_title,
        full_size_content: options.titlebar.hidden_title,
        traffic_light_position: options.titlebar.traffic_light_position,
    }
}

/// Geometry of the native title bar container and its traffic lights.
#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TrafficLightGeometry {
    /// Height of the title bar container view.
    pub(crate) container_height: f32,
    /// Bottom origin of the container in window coordinates.
    pub(crate) container_origin_y: f32,
    /// Origins of the close, minimize, and zoom buttons in container space.
    pub(crate) button_origins: [(f32, f32); 3],
}

/// Computes the title bar container and traffic light geometry.
///
/// All values are logical pixels. `position` is the top-left offset of the
/// buttons from the window top-left corner. The container grows to keep the
/// buttons clickable for tall offsets; their top edge sits at `position.y`.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn traffic_light_geometry(
    window_height: f32,
    native_height: f32,
    button_width: f32,
    button_height: f32,
    gap: f32,
    position: Point,
) -> TrafficLightGeometry {
    let container_height = native_height.max(button_height + 2.0 * position.y);
    let container_origin_y = window_height - container_height;
    let y = container_height - position.y - button_height;
    let stride = button_width + gap;
    TrafficLightGeometry {
        container_height,
        container_origin_y,
        button_origins: [
            (position.x, y),
            (position.x + stride, y),
            (position.x + 2.0 * stride, y),
        ],
    }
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
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::WindowAttributesExtMacOS as _;

        let style = titlebar_style(options);
        if style.transparent_titlebar {
            attributes = attributes
                .with_titlebar_transparent(true)
                .with_title_hidden(style.hidden_title)
                .with_fullsize_content_view(style.full_size_content);
        }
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
    fn an_animation_draws_once_per_refresh() {
        let mut pacing = FramePacing::default();
        // An idle window draws at once and starts its clock.
        assert!(pacing.request_redraw());
        assert!(pacing.frame_drawn());
        // The next frame waits for the refresh, however often it is asked for.
        assert!(!pacing.request_redraw());
        assert!(!pacing.request_redraw());
        assert!(pacing.tick());
        assert!(!pacing.frame_drawn(), "the clock already runs");
        assert!(!pacing.request_redraw());
        assert!(pacing.tick());
        assert!(!pacing.frame_drawn());
    }

    #[test]
    fn the_frame_clock_stops_after_the_last_frame() {
        let mut pacing = FramePacing::default();
        assert!(pacing.request_redraw());
        pacing.frame_drawn();
        assert!(!pacing.tick());
        assert!(pacing.is_running());
        // Nothing was drawn for this refresh, so a request need not wait.
        assert!(pacing.request_redraw());
        pacing.frame_drawn();
        assert!(!pacing.tick());
        assert!(!pacing.tick());
        assert!(!pacing.is_running());
        assert!(pacing.request_redraw());
    }

    #[test]
    fn occlusion_holds_redraws_until_the_window_is_visible() {
        let mut state = OcclusionState::default();
        // A visible window delivers every request immediately.
        assert!(state.request_redraw());
        assert!(state.request_redraw());

        // An occluded window holds requests back.
        assert!(!state.set_occluded(true));
        assert!(!state.request_redraw());
        assert!(!state.request_redraw());

        // Becoming visible delivers exactly one held redraw.
        assert!(state.set_occluded(false));
        assert!(!state.set_occluded(false));
        assert!(state.request_redraw());

        // It redraws even when nothing was requested while it was hidden.
        assert!(!state.set_occluded(true));
        assert!(state.is_occluded());
        assert!(state.set_occluded(false));
        assert!(!state.is_occluded());
    }

    #[test]
    fn occluded_request_burst_delivers_one_throttled_redraw() {
        let mut state = OcclusionState::default();
        state.set_occluded(true);
        for _ in 0..20 {
            assert!(!state.request_redraw());
        }
        assert!(state.deliver_throttled());
        assert!(!state.deliver_throttled());
    }

    #[test]
    fn occluded_window_still_progresses_through_throttled_redraws() {
        // A smoke run requests a redraw after every frame; while occluded the
        // throttled delivery keeps the run terminating.
        let mut state = OcclusionState::default();
        state.set_occluded(true);
        for _ in 0..5 {
            assert!(!state.request_redraw(), "held back while occluded");
            assert!(state.deliver_throttled(), "throttled delivery");
            assert!(!state.deliver_throttled(), "one delivery per request");
        }
    }

    #[test]
    fn hidden_title_maps_to_transparent_full_size_titlebar() {
        let options =
            WindowOptions::new("Demo", Size::new(400.0, 300.0)).with_titlebar(TitleBarOptions {
                hidden_title: true,
                traffic_light_position: Some(Point::new(14.0, 10.0)),
            });
        let style = titlebar_style(&options);
        assert!(style.transparent_titlebar);
        assert!(style.hidden_title);
        assert!(style.full_size_content);
        assert_eq!(style.traffic_light_position, Some(Point::new(14.0, 10.0)));

        let plain = titlebar_style(&WindowOptions::default());
        assert!(!plain.transparent_titlebar);
        assert!(!plain.hidden_title);
        assert!(!plain.full_size_content);
        assert_eq!(plain.traffic_light_position, None);
    }

    #[test]
    fn traffic_light_geometry_handles_top_offsets() {
        for (offset, expected_height, expected_origin_y, expected_top) in [
            (0.0, 28.0, 14.0, 0.0),
            (10.0, 34.0, 10.0, 10.0),
            (20.0, 54.0, 20.0, 20.0),
            (30.0, 74.0, 30.0, 30.0),
        ] {
            let geometry =
                traffic_light_geometry(800.0, 28.0, 14.0, 14.0, 8.0, Point::new(12.0, offset));
            assert_eq!(geometry.container_height, expected_height);
            assert_eq!(geometry.container_origin_y, 800.0 - expected_height);
            assert_eq!(
                geometry.button_origins,
                [
                    (12.0, expected_origin_y),
                    (12.0 + 14.0 + 8.0, expected_origin_y),
                    (12.0 + 2.0 * (14.0 + 8.0), expected_origin_y),
                ]
            );
            let top_edge = geometry.container_height - (geometry.button_origins[0].1 + 14.0);
            assert_eq!(top_edge, expected_top);
        }
    }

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
