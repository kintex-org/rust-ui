//! winit, accesskit, arboard, muda, and tray-icon backend implementing
//! [`rui_core::traits::Platform`].
//!
//! Only this crate talks to operating-system crates. Everything above it stays
//! portable and testable without a window.

/// Accessibility adapter (AccessKit).
pub mod access;
/// Clipboard and primary selection access.
pub mod clipboard;
/// File dialogs.
pub mod dialogs;
/// Input method integration.
pub mod ime;
/// Platform input translation into `rui-core` events.
pub mod input;
/// Application menus and tray.
pub mod menus;
/// Native window management.
pub mod window;

#[cfg(any(target_os = "linux", all(test, unix)))]
mod clipboard_formats;
mod native;
mod open_url;
mod settings;
#[cfg(target_os = "linux")]
mod wayland_clipboard;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Wake, Waker};
use std::time::{Duration, Instant};

use accesskit_winit::WindowEvent as AccessKitWindowEvent;
use rui_core::access::AccessUpdate;
use rui_core::events::{InputEvent, WindowEvent as InputWindowEvent};
use rui_core::geom::{Point, Rect, Size};
use rui_core::traits::{
    AppHandler, Cursor, MenuSpec, OpenDialogCallback, OpenDialogOptions, Platform, PlatformError,
    SaveDialogCallback, SaveDialogOptions, SystemSettings, TraySpec, WindowCommand, WindowHandle,
    WindowId, WindowOptions, WindowTarget,
};
use rui_core::tree::ColorScheme;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent as WinitWindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use winit::window::{Theme, WindowId as WinitWindowId};

use crate::access::{AccessState, action_target};
#[cfg(target_os = "linux")]
use crate::clipboard::ClipboardDisplayBackend;
use crate::clipboard::SharedClipboard;
use crate::input::{
    file_dropped, file_hovered, file_left, focus_changed, logical_size, theme_is_dark,
};
use crate::menus::{NativeMenus, install_event_handlers};
use crate::settings::SystemSettingsProvider;
use crate::window::{PendingWindow, WindowEntry, cursor_icon, resize_direction, window_attributes};

#[cfg(not(target_os = "linux"))]
const SETTINGS_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Longest time a redraw is held back, and so the interval between the
/// throttled redraws of an occluded window.
const HELD_REDRAW_INTERVAL: Duration = Duration::from_millis(250);

#[cfg(not(target_os = "linux"))]
fn settings_poll_due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|last| now.saturating_duration_since(last) >= SETTINGS_POLL_INTERVAL)
}

#[cfg(not(target_os = "linux"))]
fn settings_deadline(last: Option<Instant>) -> Option<Instant> {
    last.map(|last| last + SETTINGS_POLL_INTERVAL)
}

fn earliest_deadline(first: Option<Instant>, second: Option<Instant>) -> Option<Instant> {
    match (first, second) {
        (Some(first), Some(second)) => Some(first.min(second)),
        (Some(deadline), None) | (None, Some(deadline)) => Some(deadline),
        (None, None) => None,
    }
}

/// Arms the deadline that delivers held redraws.
///
/// The first held-back request arms the deadline; further requests keep the
/// armed deadline so a steady requester cannot starve it.
fn held_redraw_deadline(armed: Option<Instant>, now: Instant) -> Option<Instant> {
    armed.or(Some(now + HELD_REDRAW_INTERVAL))
}

fn prefer_observed_theme(
    polled: SystemSettings,
    current: SystemSettings,
    theme_observed: bool,
) -> SystemSettings {
    if theme_observed {
        SystemSettings {
            dark_mode: current.dark_mode,
            ..polled
        }
    } else {
        polled
    }
}

/// Native dialog result returned through the event-loop proxy.
enum DialogResult {
    Open(Result<Option<Vec<PathBuf>>, PlatformError>),
    Save(Result<Option<PathBuf>, PlatformError>),
}

/// User callback parked until its native dialog finishes.
enum DialogCallback {
    Open(Option<WindowId>, OpenDialogCallback),
    Save(Option<WindowId>, SaveDialogCallback),
}

impl DialogCallback {
    fn parent(&self) -> Option<WindowId> {
        match self {
            Self::Open(parent, _) | Self::Save(parent, _) => *parent,
        }
    }

    fn fail(self) {
        self.fail_with("event loop closed before the file dialog completed");
    }

    fn fail_with(self, message: &str) {
        let error = PlatformError::Dialog(String::from(message));
        match self {
            Self::Open(_, callback) => callback(Err(error)),
            Self::Save(_, callback) => callback(Err(error)),
        }
    }

    fn complete(self, result: DialogResult) {
        match (self, result) {
            (Self::Open(_, callback), DialogResult::Open(result)) => callback(result),
            (Self::Save(_, callback), DialogResult::Save(result)) => callback(result),
            (callback, _) => callback.fail_with("dialog result kind did not match the request"),
        }
    }
}

fn fail_pending_dialogs(callbacks: &mut BTreeMap<u64, DialogCallback>) {
    for (_, callback) in std::mem::take(callbacks) {
        callback.fail();
    }
}

fn fail_window_dialogs(callbacks: &mut BTreeMap<u64, DialogCallback>, window: WindowId) {
    let ids = callbacks
        .iter()
        .filter(|(_, callback)| callback.parent() == Some(window))
        .map(|(id, _)| *id)
        .collect::<Vec<_>>();
    for id in ids {
        if let Some(callback) = callbacks.remove(&id) {
            callback.fail_with("window closed before the file dialog completed");
        }
    }
}

fn complete_dialog(
    callbacks: &mut BTreeMap<u64, DialogCallback>,
    id: u64,
    result: DialogResult,
) -> bool {
    let Some(callback) = callbacks.remove(&id) else {
        return false;
    };
    callback.complete(result);
    true
}

/// User events sent through the winit event loop proxy.
enum UserEvent {
    /// Another thread or an async task asked the loop to wake the app.
    Wake,
    /// A complete settings snapshot from the Linux portal worker.
    #[cfg(target_os = "linux")]
    Settings(SystemSettings),
    /// AccessKit activation, action, or deactivation notification.
    AccessKit(accesskit_winit::Event),
    /// Native application or tray menu activation.
    Menu(muda::MenuEvent),
    /// Native file dialog completed.
    Dialog {
        /// Request identifier used to recover the parked callback.
        id: u64,
        /// Platform-independent result.
        result: DialogResult,
    },
    /// Tray icon mouse notification.
    Tray,
    /// The display that shows a window refreshed.
    #[cfg(target_os = "macos")]
    FrameTick(WindowId),
}

impl From<accesskit_winit::Event> for UserEvent {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::AccessKit(event)
    }
}

/// Waker backing `Platform::waker`, usable from any thread.
struct ProxyWake {
    proxy: Option<EventLoopProxy<UserEvent>>,
}

impl Wake for ProxyWake {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        if let Some(proxy) = &self.proxy {
            let _ = proxy.send_event(UserEvent::Wake);
        }
    }
}

/// Action chosen for a double click on the title bar or drag region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TitleBarDoubleClick {
    ToggleMaximize,
    Minimize,
    None,
}

/// Maps the macOS `AppleActionOnDoubleClick` preference and the window's
/// resizability to an action. Non-resizable windows never change size.
fn title_bar_double_click_action(setting: Option<&str>, resizable: bool) -> TitleBarDoubleClick {
    let action = match setting
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("minimize") => TitleBarDoubleClick::Minimize,
        Some("none") => TitleBarDoubleClick::None,
        Some("maximize") | Some("zoom") | None => TitleBarDoubleClick::ToggleMaximize,
        Some(_) => TitleBarDoubleClick::ToggleMaximize,
    };
    if !resizable && action == TitleBarDoubleClick::ToggleMaximize {
        TitleBarDoubleClick::None
    } else {
        action
    }
}

/// Event-loop decision after a callback and its follow-up work completed.
#[derive(Clone, Debug, PartialEq, Eq)]
enum LoopDecision {
    /// Keep waiting for input, timers, or the waker.
    Continue,
    /// Exit cleanly because the last window was closed.
    Exit,
    /// Exit with an error because window creation failed and nothing is left.
    Fail(PlatformError),
}

/// Chooses the pointer position for a file drop event: the OS-reported
/// position when the platform provides one, otherwise the last tracked
/// position.
///
/// During an OS file drag the window receives no cursor-move events, so the
/// tracked position can be stale or (0,0) after CursorLeft.
fn drop_position(os: Option<Point>, tracked: Point) -> Point {
    os.unwrap_or(tracked)
}

/// How a native menu activation is routed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuActivation {
    /// Forward the item id to the app's menu handler.
    App,
    /// Ask every window to close through the regular close path.
    #[cfg(target_os = "macos")]
    CloseWindows,
}

/// Decides how a native menu activation is routed.
///
/// The macOS application menu's Quit item must not call `terminate:` (which
/// skips the app's close handler), so the platform turns it into
/// `CloseRequested` on every window; the close handler decides whether the
/// loop exits.
#[cfg(target_os = "macos")]
fn menu_activation(id: &str) -> MenuActivation {
    if id == crate::menus::MACOS_QUIT_ID {
        MenuActivation::CloseWindows
    } else {
        MenuActivation::App
    }
}

/// Decides how a native menu activation is routed; every id goes to the app.
#[cfg(not(target_os = "macos"))]
fn menu_activation(_id: &str) -> MenuActivation {
    MenuActivation::App
}

/// Platform state shared by the pre-run facade and the running event loop.
struct PlatformState {
    windows: BTreeMap<WindowId, WindowEntry>,
    winit_ids: HashMap<WinitWindowId, WindowId>,
    pending: Vec<PendingWindow>,
    next_window_id: u64,
    next_dialog_id: u64,
    dialog_callbacks: BTreeMap<u64, DialogCallback>,
    clipboard: Rc<SharedClipboard>,
    menus: NativeMenus,
    settings: SystemSettingsProvider,
    last_settings: SystemSettings,
    settings_initialized: bool,
    theme_observed: bool,
    #[cfg(not(target_os = "linux"))]
    last_settings_poll: Option<Instant>,
    next_wakeup: Option<Instant>,
    /// Deadline for the next throttled redraw of occluded windows.
    held_redraw_at: Option<Instant>,
    exit_requested: bool,
    running: bool,
    proxy: Option<EventLoopProxy<UserEvent>>,
    queued_events: Vec<(WindowId, InputEvent)>,
    last_create_error: Option<String>,
    fatal_error: Option<PlatformError>,
}

impl PlatformState {
    fn new() -> Self {
        Self {
            windows: BTreeMap::new(),
            winit_ids: HashMap::new(),
            pending: Vec::new(),
            next_window_id: 1,
            next_dialog_id: 1,
            dialog_callbacks: BTreeMap::new(),
            clipboard: Rc::new(SharedClipboard::new()),
            menus: NativeMenus::new(),
            settings: SystemSettingsProvider::new(),
            last_settings: SystemSettings::default(),
            settings_initialized: false,
            theme_observed: false,
            #[cfg(not(target_os = "linux"))]
            last_settings_poll: None,
            next_wakeup: None,
            held_redraw_at: None,
            exit_requested: false,
            running: false,
            proxy: None,
            queued_events: Vec::new(),
            last_create_error: None,
            fatal_error: None,
        }
    }

    /// Creates all queued windows through the active event loop.
    fn drain_pending(&mut self, event_loop: &ActiveEventLoop) {
        let pending = std::mem::take(&mut self.pending);
        for pending_window in pending {
            let attributes = window_attributes(&pending_window.options);
            match event_loop.create_window(attributes) {
                Ok(window) => {
                    let winit_id = window.id();
                    let Some(proxy) = self.proxy.clone() else {
                        self.fail_window_creation(
                            pending_window.id,
                            String::from("event-loop proxy unavailable"),
                        );
                        continue;
                    };
                    let scale = window.scale_factor() as f32;
                    let access = AccessState::new(event_loop, &window, proxy, scale);
                    #[cfg(target_os = "windows")]
                    if let Err(error) = self.menus.attach_window(&window) {
                        self.fail_window_creation(pending_window.id, error.to_string());
                        continue;
                    }
                    window.set_visible(true);
                    #[cfg(target_os = "macos")]
                    let clock = self.proxy.clone().and_then(|proxy| {
                        let id = pending_window.id;
                        let tick = move || {
                            let _ = proxy.send_event(UserEvent::FrameTick(id));
                        };
                        crate::native::FrameClock::new(&window, Box::new(tick))
                    });
                    #[cfg_attr(not(target_os = "macos"), expect(unused_mut))]
                    let mut entry = WindowEntry::new(
                        window,
                        access,
                        pending_window.options.transparent,
                        pending_window.options.titlebar,
                    );
                    #[cfg(target_os = "macos")]
                    entry.set_clock(clock);
                    entry.apply_titlebar();
                    if pending_window.redraw_requested {
                        entry.window.request_redraw();
                    }
                    self.winit_ids.insert(winit_id, pending_window.id);
                    self.windows.insert(pending_window.id, entry);
                }
                Err(error) => {
                    self.fail_window_creation(pending_window.id, error.to_string());
                }
            }
        }
    }

    /// Translates one winit window event using the state of its window.
    fn translate_event(&mut self, id: WindowId, event: WinitWindowEvent) -> Option<InputEvent> {
        if let WinitWindowEvent::ThemeChanged(theme) = &event {
            if let Some(entry) = self.windows.get_mut(&id) {
                entry.apply_titlebar();
            }
            return Some(self.theme_changed(id, theme_is_dark(*theme)));
        }
        let entry = self.windows.get_mut(&id)?;
        match event {
            WinitWindowEvent::CursorMoved { position, .. } => {
                Some(entry.translator.cursor_moved(position))
            }
            WinitWindowEvent::CursorEntered { .. } => Some(entry.translator.cursor_entered()),
            WinitWindowEvent::CursorLeft { .. } => Some(entry.translator.cursor_left()),
            WinitWindowEvent::MouseInput { state, button, .. } => {
                Some(entry.translator.mouse_input(state, button))
            }
            WinitWindowEvent::MouseWheel { delta, phase, .. } => {
                Some(entry.translator.scroll(delta, phase))
            }
            WinitWindowEvent::ModifiersChanged(modifiers) => {
                Some(entry.translator.modifiers_changed(modifiers.state()))
            }
            WinitWindowEvent::KeyboardInput { event, .. } => {
                let key_without_modifiers = event.key_without_modifiers();
                Some(entry.translator.key(
                    &event.logical_key,
                    &key_without_modifiers,
                    event.physical_key,
                    event.text.as_deref(),
                    event.state,
                    event.repeat,
                ))
            }
            WinitWindowEvent::Ime(ime) => Some(entry.translator.ime(&ime)),
            WinitWindowEvent::Focused(focused) => {
                entry.set_focused(focused);
                entry.apply_titlebar();
                Some(focus_changed(focused))
            }
            WinitWindowEvent::Resized(physical) => {
                let logical = logical_size(physical, entry.scale);
                entry.size = logical;
                entry.apply_titlebar();
                // Windows reports no occlusion, but gives a minimized window
                // an empty client area.
                #[cfg(target_os = "windows")]
                if entry
                    .occlusion
                    .set_occluded(physical.width == 0 || physical.height == 0)
                {
                    entry.window.request_redraw();
                }
                Some(InputEvent::Window(InputWindowEvent::Resized(logical)))
            }
            WinitWindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let scale = scale_factor as f32;
                entry.scale = if scale.is_finite() && scale > 0.0 {
                    scale
                } else {
                    1.0
                };
                entry.translator.set_scale(entry.scale);
                entry.size = logical_size(entry.window.inner_size(), entry.scale);
                entry.access.scale_changed(entry.scale);
                entry.sync_ime();
                entry.apply_titlebar();
                Some(InputEvent::Window(InputWindowEvent::ScaleFactorChanged(
                    entry.scale,
                )))
            }
            WinitWindowEvent::DroppedFile(path) => {
                let position = drop_position(
                    crate::native::pointer_position(&entry.window, entry.scale),
                    entry.translator.pointer_position(),
                );
                Some(file_dropped(vec![path], position))
            }
            WinitWindowEvent::HoveredFile(path) => {
                let position = drop_position(
                    crate::native::pointer_position(&entry.window, entry.scale),
                    entry.translator.pointer_position(),
                );
                Some(file_hovered(vec![path], position))
            }
            WinitWindowEvent::HoveredFileCancelled => Some(file_left()),
            WinitWindowEvent::Occluded(occluded) => {
                // Occlusion is tracked per window to hold back redraw
                // requests; the event itself is not forwarded to the app.
                if entry.occlusion.set_occluded(occluded) {
                    entry.window.request_redraw();
                }
                None
            }
            WinitWindowEvent::Touch(touch) => Some(entry.translator.touch(
                touch.id,
                touch.phase,
                touch.location,
            )),
            _ => None,
        }
    }

    /// Polls native preferences at most once per second, including while idle.
    #[cfg(not(target_os = "linux"))]
    fn refresh_settings(&mut self) {
        if !settings_poll_due(self.last_settings_poll, Instant::now()) {
            return;
        }
        let polled = self.settings.read();
        self.last_settings_poll = Some(Instant::now());
        self.apply_settings(polled);
    }

    fn apply_settings(&mut self, polled: SystemSettings) {
        let settings = prefer_observed_theme(polled, self.last_settings, self.theme_observed);
        if self.settings_initialized && settings == self.last_settings {
            return;
        }
        self.settings_initialized = true;
        self.last_settings = settings;
        for id in self.window_ids() {
            self.queued_events.push((
                id,
                InputEvent::Window(InputWindowEvent::SettingsChanged(settings)),
            ));
        }
    }

    fn theme_changed(&mut self, id: WindowId, dark: bool) -> InputEvent {
        self.theme_observed = true;
        if self.last_settings.dark_mode != dark {
            self.last_settings.dark_mode = dark;
            self.queued_events.push((
                id,
                InputEvent::Window(InputWindowEvent::SettingsChanged(self.last_settings)),
            ));
        }
        InputEvent::Window(InputWindowEvent::ThemeChanged(dark))
    }

    /// Records a failed window creation and reports it to the app.
    fn fail_window_creation(&mut self, id: WindowId, message: String) {
        self.pending.retain(|pending| pending.id != id);
        self.last_create_error = Some(message.clone());
        self.queued_events.push((
            id,
            InputEvent::Window(InputWindowEvent::CreateFailed(message)),
        ));
    }

    /// Decides whether the event loop keeps running, exits cleanly, or fails.
    ///
    /// Evaluated once after all post-callback work (window creation and queued
    /// event delivery) finished. Open or pending windows always win; a failed
    /// creation only ends the loop when no window is open or pending after
    /// `CreateFailed` was delivered. An app that never requested a window
    /// keeps waiting as before.
    fn loop_action(&self) -> LoopDecision {
        if !self.windows.is_empty() || !self.pending.is_empty() {
            return LoopDecision::Continue;
        }
        if let Some(message) = &self.last_create_error {
            return LoopDecision::Fail(PlatformError::Window(format!(
                "no window could be created: {message}"
            )));
        }
        if self.exit_requested {
            return LoopDecision::Exit;
        }
        LoopDecision::Continue
    }

    /// Queues a close request for delivery to the app handler.
    fn queue_close_requested(&mut self, id: WindowId) {
        if self.windows.contains_key(&id) || self.pending.iter().any(|pending| pending.id == id) {
            self.queued_events
                .push((id, InputEvent::Window(InputWindowEvent::CloseRequested)));
        }
    }

    /// Delivers the redraw of every window that has held one for too long.
    fn deliver_held_redraws(&mut self) {
        for entry in self.windows.values_mut() {
            entry.deliver_overdue_redraw();
        }
    }

    /// Routes a native menu activation.
    ///
    /// Returns the item id for the app's menu handler, or `None` when the
    /// platform handled it: the macOS application menu's Quit asks every
    /// window to close through the regular close path, so the app's close
    /// handler decides whether the loop exits.
    fn route_menu_activation(&mut self, id: &str) -> Option<String> {
        match menu_activation(id) {
            MenuActivation::App => Some(id.to_owned()),
            #[cfg(target_os = "macos")]
            MenuActivation::CloseWindows => {
                for window in self.window_ids() {
                    self.queue_close_requested(window);
                }
                None
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn stop_workers(&mut self) -> Result<(), PlatformError> {
        let settings = self.settings.stop();
        let clipboard = self.clipboard.shutdown();
        settings.and(clipboard)
    }

    fn destroy_window(&mut self, id: WindowId) {
        fail_window_dialogs(&mut self.dialog_callbacks, id);
        #[cfg(target_os = "windows")]
        if let Some(entry) = self.windows.get(&id) {
            let _ = self.menus.detach_window(&entry.window);
        }
        if let Some(entry) = self.windows.remove(&id) {
            self.winit_ids.remove(&entry.window.id());
        }
        self.pending.retain(|pending| pending.id != id);
        if self.running && self.windows.is_empty() && self.pending.is_empty() {
            self.exit_requested = true;
        }
    }
}

impl Platform for PlatformState {
    fn create_window(&mut self, options: WindowOptions) -> Result<WindowId, PlatformError> {
        self.exit_requested = false;
        let id = WindowId(self.next_window_id);
        self.next_window_id += 1;
        self.pending.push(PendingWindow {
            id,
            options,
            redraw_requested: false,
        });
        Ok(id)
    }

    fn close_window(&mut self, id: WindowId) -> Result<(), PlatformError> {
        let existed = self.windows.contains_key(&id) || self.pending.iter().any(|p| p.id == id);
        if !existed {
            return Err(PlatformError::Window(format!("unknown window {}", id.0)));
        }
        self.destroy_window(id);
        Ok(())
    }

    fn window_ids(&self) -> Vec<WindowId> {
        let mut ids: Vec<WindowId> = self
            .windows
            .keys()
            .copied()
            .chain(self.pending.iter().map(|pending| pending.id))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    fn window_size(&self, id: WindowId) -> Option<Size> {
        if let Some(entry) = self.windows.get(&id) {
            return Some(entry.size);
        }
        self.pending
            .iter()
            .find(|pending| pending.id == id)
            .map(|pending| pending.options.size)
    }

    fn scale_factor(&self, id: WindowId) -> f32 {
        self.windows.get(&id).map_or(1.0, |entry| entry.scale)
    }

    fn clipboard(&self) -> Rc<dyn rui_core::traits::Clipboard> {
        self.clipboard.clone()
    }

    fn clipboard_write(&mut self, text: &str) -> Result<(), PlatformError> {
        self.clipboard.write_system(text)
    }

    fn clipboard_read(&mut self) -> Result<Option<String>, PlatformError> {
        self.clipboard.read_system()
    }

    fn primary_selection_write(&mut self, text: &str) -> Result<(), PlatformError> {
        self.clipboard.write_primary_system(text)
    }

    fn primary_selection_read(&mut self) -> Result<Option<String>, PlatformError> {
        self.clipboard.read_primary_system()
    }

    fn set_cursor(&mut self, id: WindowId, cursor: Cursor) {
        if let Some(entry) = self.windows.get(&id) {
            entry.window.set_cursor(cursor_icon(cursor));
        }
    }

    fn set_ime_area(&mut self, id: WindowId, area: Option<Rect>) {
        if let Some(entry) = self.windows.get_mut(&id) {
            entry.set_ime_area(area);
        }
    }

    fn set_ime_allowed(&mut self, id: WindowId, allowed: bool) {
        if let Some(entry) = self.windows.get_mut(&id) {
            entry.set_ime_allowed(allowed);
        }
    }

    fn set_ime_session(&mut self, id: WindowId, session: u64) {
        if let Some(entry) = self.windows.get_mut(&id) {
            entry.set_ime_session(session);
        }
    }

    fn update_access(&mut self, id: WindowId, update: AccessUpdate) {
        if let Some(entry) = self.windows.get_mut(&id) {
            entry.access.update(update);
        }
    }

    fn request_redraw(&mut self, id: WindowId) {
        let mut held = false;
        if let Some(entry) = self.windows.get_mut(&id) {
            held = !entry.request_redraw();
        } else if let Some(pending) = self.pending.iter_mut().find(|pending| pending.id == id) {
            pending.redraw_requested = true;
        }
        if held {
            // The window waits for the next refresh or is occluded. Without a
            // refresh, a throttled redraw later keeps apps that rely on
            // continuous frames making progress.
            self.held_redraw_at = held_redraw_deadline(self.held_redraw_at, Instant::now());
        }
    }

    fn open_file_dialog(&mut self, options: OpenDialogOptions, callback: OpenDialogCallback) {
        let Some(proxy) = self.proxy.clone() else {
            callback(Err(PlatformError::Unsupported(String::from(
                "file dialogs require a running event loop",
            ))));
            return;
        };
        // The public contract has no per-dialog parent; use the first window.
        let parent_id = self.windows.keys().next().copied();
        let parent = parent_id
            .and_then(|id| self.windows.get(&id))
            .and_then(|entry| crate::dialogs::parent_for_window(&entry.window));
        let callback_parent = if parent.is_some() { parent_id } else { None };
        let id = self.next_dialog_id;
        self.next_dialog_id += 1;
        self.dialog_callbacks
            .insert(id, DialogCallback::Open(callback_parent, callback));
        crate::dialogs::open_async(options, parent, move |result| {
            let _ = proxy.send_event(UserEvent::Dialog {
                id,
                result: DialogResult::Open(result),
            });
        });
    }

    fn save_file_dialog(&mut self, options: SaveDialogOptions, callback: SaveDialogCallback) {
        let Some(proxy) = self.proxy.clone() else {
            callback(Err(PlatformError::Unsupported(String::from(
                "file dialogs require a running event loop",
            ))));
            return;
        };
        let parent_id = self.windows.keys().next().copied();
        let parent = parent_id
            .and_then(|id| self.windows.get(&id))
            .and_then(|entry| crate::dialogs::parent_for_window(&entry.window));
        let callback_parent = if parent.is_some() { parent_id } else { None };
        let id = self.next_dialog_id;
        self.next_dialog_id += 1;
        self.dialog_callbacks
            .insert(id, DialogCallback::Save(callback_parent, callback));
        crate::dialogs::save_async(options, parent, move |result| {
            let _ = proxy.send_event(UserEvent::Dialog {
                id,
                result: DialogResult::Save(result),
            });
        });
    }

    fn set_menu(&mut self, menu: Option<MenuSpec>) -> Result<(), PlatformError> {
        self.menus.set_menu(menu, self.running)
    }

    fn set_tray(&mut self, tray: Option<TraySpec>) -> Result<(), PlatformError> {
        self.menus.set_tray(tray, self.running)
    }

    fn system_settings(&mut self) -> SystemSettings {
        #[cfg(target_os = "linux")]
        {
            let sampled = self.settings.read();
            prefer_observed_theme(sampled, self.last_settings, self.theme_observed)
        }
        #[cfg(not(target_os = "linux"))]
        {
            self.settings.read()
        }
    }

    fn schedule_wakeup(&mut self, deadline: Instant) {
        self.next_wakeup = Some(match self.next_wakeup {
            Some(existing) => existing.min(deadline),
            None => deadline,
        });
    }

    fn waker(&self) -> Waker {
        Waker::from(Arc::new(ProxyWake {
            proxy: self.proxy.clone(),
        }))
    }

    fn window_command(&mut self, id: WindowId, command: WindowCommand) {
        if let WindowCommand::Close = &command {
            self.queue_close_requested(id);
            return;
        }
        if let WindowCommand::OpenUrl(url) = &command {
            if let Err(error) = Platform::open_url(self, url) {
                eprintln!("rust-ui: failed to open URL: {error}");
            }
            return;
        }
        let Some(entry) = self.windows.get(&id) else {
            return;
        };
        match command {
            WindowCommand::StartDrag => {
                let _ = entry.window.drag_window();
            }
            WindowCommand::Resize(edge) => {
                let _ = entry.window.drag_resize_window(resize_direction(edge));
            }
            WindowCommand::Minimize => entry.window.set_minimized(true),
            WindowCommand::ToggleMaximize => {
                entry.window.set_maximized(!entry.window.is_maximized());
            }
            WindowCommand::SetTitle(title) => entry.window.set_title(&title),
            WindowCommand::SetColorScheme(scheme) => {
                entry.window.set_theme(scheme.map(|scheme| match scheme {
                    ColorScheme::Light => Theme::Light,
                    ColorScheme::Dark => Theme::Dark,
                }));
                entry.apply_titlebar();
                // The window reports no system theme while it has its own, so
                // a change in the meantime is picked up when it follows again.
                let system = entry.window.theme().filter(|_| scheme.is_none());
                if let Some(theme) = system {
                    let event = self.theme_changed(id, theme_is_dark(theme));
                    self.queued_events.push((id, event));
                }
            }
            WindowCommand::TitleBarDoubleClick => {
                #[cfg(target_os = "macos")]
                let setting = crate::native::title_bar_double_click_setting();
                #[cfg(not(target_os = "macos"))]
                let setting: Option<String> = None;
                match title_bar_double_click_action(setting.as_deref(), entry.window.is_resizable())
                {
                    TitleBarDoubleClick::ToggleMaximize => {
                        entry.window.set_maximized(!entry.window.is_maximized());
                    }
                    TitleBarDoubleClick::Minimize => entry.window.set_minimized(true),
                    TitleBarDoubleClick::None => {}
                }
            }
            WindowCommand::OpenUrl(_) => {}
            WindowCommand::Close => {}
        }
    }

    fn window_maximized(&self, id: WindowId) -> bool {
        self.windows
            .get(&id)
            .is_some_and(|entry| entry.window.is_maximized())
    }

    fn window_occluded(&self, id: WindowId) -> bool {
        self.windows
            .get(&id)
            .is_some_and(|entry| entry.occlusion.is_occluded())
    }

    fn open_url(&mut self, url: &str) -> Result<(), PlatformError> {
        open_url::open(url)
    }
}

/// Event-loop driver that owns the app handler and forwards callbacks.
struct Runner<A: AppHandler> {
    app: A,
    state: PlatformState,
    started: bool,
}

impl<A: AppHandler> Runner<A> {
    #[cfg(not(target_os = "linux"))]
    fn fire_due_settings_poll(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.windows.is_empty() && self.state.pending.is_empty() {
            return;
        }
        if !settings_poll_due(self.state.last_settings_poll, Instant::now()) {
            return;
        }
        self.after_callback(event_loop);
    }

    fn fire_due_wakeup(&mut self, event_loop: &ActiveEventLoop) {
        let Some(deadline) = self.state.next_wakeup else {
            return;
        };
        if deadline > Instant::now() {
            return;
        }
        self.state.next_wakeup = None;
        self.app.wakeup(&mut self.state);
        self.after_callback(event_loop);
    }

    fn fire_due_held_redraw(&mut self) {
        let Some(deadline) = self.state.held_redraw_at else {
            return;
        };
        if deadline > Instant::now() {
            return;
        }
        self.state.held_redraw_at = None;
        self.state.deliver_held_redraws();
    }

    fn access_kit_event(&mut self, event: accesskit_winit::Event) {
        let Some(rui_id) = self.state.winit_ids.get(&event.window_id).copied() else {
            return;
        };
        match event.window_event {
            AccessKitWindowEvent::InitialTreeRequested => {
                if let Some(entry) = self.state.windows.get_mut(&rui_id) {
                    entry.access.request_full_tree();
                    entry.window.request_redraw();
                }
            }
            AccessKitWindowEvent::ActionRequested(request) => {
                let translated = self
                    .state
                    .windows
                    .get(&rui_id)
                    .and_then(|entry| action_target(&entry.access, &request));
                if let Some((node, action)) = translated {
                    self.app
                        .access_action(&mut self.state, rui_id, node, action);
                }
            }
            AccessKitWindowEvent::AccessibilityDeactivated => {
                if let Some(entry) = self.state.windows.get_mut(&rui_id) {
                    entry.access.deactivated();
                }
            }
        }
    }

    fn update_control_flow(&self, event_loop: &ActiveEventLoop) {
        #[cfg(not(target_os = "linux"))]
        let settings = if self.state.windows.is_empty() && self.state.pending.is_empty() {
            None
        } else {
            settings_deadline(self.state.last_settings_poll)
        };
        #[cfg(target_os = "linux")]
        let settings = None;
        match earliest_deadline(
            earliest_deadline(self.state.next_wakeup, settings),
            self.state.held_redraw_at,
        ) {
            Some(deadline) => event_loop.set_control_flow(ControlFlow::WaitUntil(deadline)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }

    fn after_callback(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(not(target_os = "linux"))]
        self.state.refresh_settings();
        loop {
            self.state.drain_pending(event_loop);
            if self.state.queued_events.is_empty() {
                break;
            }
            let queued = std::mem::take(&mut self.state.queued_events);
            for (id, event) in queued {
                self.app.event(&mut self.state, id, event);
            }
        }
        match self.state.loop_action() {
            LoopDecision::Continue => {
                // A failure reported while another window keeps the app alive
                // must not turn into a fatal error when that window closes later.
                self.state.last_create_error = None;
                self.update_control_flow(event_loop);
            }
            LoopDecision::Exit => {
                self.state.exit_requested = false;
                event_loop.exit();
            }
            LoopDecision::Fail(error) => {
                self.state.fatal_error = Some(error);
                event_loop.exit();
            }
        }
    }
}

impl<A: AppHandler> ApplicationHandler<UserEvent> for Runner<A> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.state.drain_pending(event_loop);
        if !self.started {
            self.started = true;
            // Attach the menu and tray stored before the loop ran. On macOS
            // this runs after applicationDidFinishLaunching, so winit's
            // default menu cannot overwrite the application's own menu.
            if let Err(error) = self.state.menus.attach_pending() {
                self.state.fatal_error = Some(error);
                event_loop.exit();
                return;
            }
            self.app.ready(&mut self.state);
        }
        self.after_callback(event_loop);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WinitWindowId,
        event: WinitWindowEvent,
    ) {
        let Some(rui_id) = self.state.winit_ids.get(&window_id).copied() else {
            return;
        };
        if let Some(entry) = self.state.windows.get_mut(&rui_id) {
            entry.access.process_event(&entry.window, &event);
        }
        match event {
            WinitWindowEvent::RedrawRequested => {
                if let Some(entry) = self.state.windows.get_mut(&rui_id) {
                    entry.apply_titlebar();
                    entry.sync_occlusion();
                    entry.frame_drawn();
                    let handle: Arc<dyn WindowHandle> = entry.window.clone();
                    let target = WindowTarget::new(
                        rui_id,
                        handle,
                        entry.size,
                        entry.scale,
                        entry.transparent,
                    );
                    self.app.redraw(&mut self.state, &target);
                }
            }
            WinitWindowEvent::CloseRequested => {
                if self.state.windows.contains_key(&rui_id) {
                    self.app.event(
                        &mut self.state,
                        rui_id,
                        InputEvent::Window(InputWindowEvent::CloseRequested),
                    );
                }
            }
            other => {
                if let Some(translated) = self.state.translate_event(rui_id, other)
                    && self.state.windows.contains_key(&rui_id)
                {
                    self.app.event(&mut self.state, rui_id, translated);
                }
            }
        }
        self.after_callback(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Wake => self.app.wakeup(&mut self.state),
            #[cfg(target_os = "linux")]
            UserEvent::Settings(settings) => self.state.apply_settings(settings),
            UserEvent::AccessKit(event) => self.access_kit_event(event),
            UserEvent::Menu(event) => {
                let id = event.id.0;
                if let Some(id) = self.state.route_menu_activation(&id) {
                    self.app.menu_event(&mut self.state, &id);
                }
            }
            UserEvent::Dialog { id, result } => {
                complete_dialog(&mut self.state.dialog_callbacks, id, result);
            }
            UserEvent::Tray => self.app.wakeup(&mut self.state),
            #[cfg(target_os = "macos")]
            UserEvent::FrameTick(id) => {
                if let Some(entry) = self.state.windows.get_mut(&id) {
                    entry.frame_tick();
                }
                // The redraw came in time; the next one gets a new deadline.
                if !self.state.windows.values().any(WindowEntry::holds_redraw) {
                    self.state.held_redraw_at = None;
                }
                return;
            }
        }
        self.after_callback(event_loop);
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, _cause: winit::event::StartCause) {
        #[cfg(not(target_os = "linux"))]
        self.fire_due_settings_poll(event_loop);
        self.fire_due_wakeup(event_loop);
        self.fire_due_held_redraw();
        self.update_control_flow(event_loop);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(not(target_os = "linux"))]
        self.fire_due_settings_poll(event_loop);
        self.fire_due_wakeup(event_loop);
        self.fire_due_held_redraw();
        self.update_control_flow(event_loop);
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "linux")]
        if let Err(error) = self.state.stop_workers()
            && self.state.fatal_error.is_none()
        {
            self.state.fatal_error = Some(error);
        }
    }
}

/// Platform backend backed by winit 0.30 and its companion crates.
///
/// # Example
///
/// ```no_run
/// use rui_platform::WinitPlatform;
///
/// let _platform = WinitPlatform::new();
/// ```
pub struct WinitPlatform {
    event_loop: Option<EventLoop<UserEvent>>,
    init_error: Option<String>,
    inner: PlatformState,
}

impl WinitPlatform {
    /// Creates the platform and its event loop.
    ///
    /// ```no_run
    /// use rui_platform::WinitPlatform;
    ///
    /// let _platform = WinitPlatform::new();
    /// ```
    pub fn new() -> Self {
        let mut inner = PlatformState::new();
        let mut builder = EventLoop::<UserEvent>::with_user_event();
        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::EventLoopBuilderExtMacOS as _;

            // The platform installs its own application menu (see menus);
            // winit's default menu would call terminate: on Cmd+Q and skip
            // the app's close handler.
            builder.with_default_menu(false);
        }
        #[cfg(target_os = "windows")]
        {
            use winit::platform::windows::EventLoopBuilderExtWindows as _;

            let accelerator = inner.menus.accelerator_handle();
            let _ = builder.with_msg_hook(move |message| {
                crate::native::translate_accelerator(message, accelerator.get())
            });
        }
        match builder.build() {
            Ok(event_loop) => {
                #[cfg(target_os = "linux")]
                {
                    use raw_window_handle::HasDisplayHandle as _;

                    let display = event_loop.owned_display_handle();
                    let backend = display.display_handle().ok().map_or(
                        ClipboardDisplayBackend::Automatic,
                        |handle| match handle.as_raw() {
                            raw_window_handle::RawDisplayHandle::Wayland(_) => {
                                ClipboardDisplayBackend::Wayland
                            }
                            raw_window_handle::RawDisplayHandle::Xlib(_)
                            | raw_window_handle::RawDisplayHandle::Xcb(_) => {
                                ClipboardDisplayBackend::X11
                            }
                            _ => ClipboardDisplayBackend::Automatic,
                        },
                    );
                    let display = if backend == ClipboardDisplayBackend::Wayland {
                        Some(display)
                    } else {
                        None
                    };
                    inner.clipboard.set_display_backend(backend, display);
                }
                inner.proxy = Some(event_loop.create_proxy());
                let menu_proxy = event_loop.create_proxy();
                let tray_proxy = event_loop.create_proxy();
                install_event_handlers(
                    move |event| {
                        let _ = menu_proxy.send_event(UserEvent::Menu(event));
                    },
                    move |_| {
                        let _ = tray_proxy.send_event(UserEvent::Tray);
                    },
                );
                Self {
                    event_loop: Some(event_loop),
                    init_error: None,
                    inner,
                }
            }
            Err(error) => Self {
                event_loop: None,
                init_error: Some(error.to_string()),
                inner,
            },
        }
    }

    /// Runs the event loop and forwards platform events to `app`.
    ///
    /// Windows created via [`Platform::create_window`] before `run` are
    /// materialized when the event loop resumes. On macOS and Windows, native
    /// settings are polled at most once per second while a window exists. On
    /// Linux, a background worker sends initial portal values and subsequent
    /// changes without blocking the loop. The loop otherwise blocks in
    /// `ControlFlow::Wait` and wakes for input,
    /// requested redraws, timers from [`Platform::schedule_wakeup`], or the
    /// [`Platform::waker`].
    ///
    /// Closing the last open window exits the loop and `run` returns `Ok(())`.
    /// Creating a replacement window in the same callback keeps the loop alive.
    /// If window creation fails, the app receives
    /// [`rui_core::events::WindowEvent::CreateFailed`] and the failed id is
    /// removed from [`Platform::window_ids`]. When no open or pending window
    /// remains after that event was delivered, the loop ends and `run` returns
    /// `PlatformError::Window`; this also applies when a replacement window fails
    /// after the previous window was closed. An app that never requests a window
    /// keeps waiting for timers, wakes, and input as before. If the loop exits
    /// or the parent window closes before a native dialog completes, its parked
    /// callback receives `PlatformError::Dialog` instead of being dropped silently.
    ///
    /// ```no_run
    /// use rui_core::traits::{AppHandler, PlatformError};
    /// use rui_platform::WinitPlatform;
    ///
    /// fn start(platform: &mut WinitPlatform, app: impl AppHandler) -> Result<(), PlatformError> {
    ///     platform.run(app)
    /// }
    /// ```
    pub fn run(&mut self, app: impl AppHandler) -> Result<(), PlatformError> {
        if let Some(error) = self.init_error.take() {
            return Err(PlatformError::Other(error));
        }
        let event_loop = self.event_loop.take().ok_or_else(|| {
            PlatformError::Other(String::from("the event loop cannot be run twice"))
        })?;
        let mut state = std::mem::replace(&mut self.inner, PlatformState::new());
        state.running = true;
        #[cfg(target_os = "linux")]
        if let Some(proxy) = state.proxy.clone() {
            state.settings.start(proxy);
        }
        let mut runner = Runner {
            app,
            state,
            started: false,
        };
        let result = event_loop.run_app(&mut runner);
        #[cfg(target_os = "linux")]
        if let Err(error) = runner.state.stop_workers()
            && runner.state.fatal_error.is_none()
        {
            runner.state.fatal_error = Some(error);
        }
        runner.state.running = false;
        runner.state.exit_requested = false;
        let mut state = runner.state;
        fail_pending_dialogs(&mut state.dialog_callbacks);
        let fatal_error = state.fatal_error.take();
        self.inner = state;
        if let Some(error) = fatal_error {
            return Err(error);
        }
        result.map_err(|error| PlatformError::Other(error.to_string()))
    }
}

#[cfg(target_os = "linux")]
impl Drop for WinitPlatform {
    fn drop(&mut self) {
        if let Err(error) = self.inner.stop_workers() {
            eprintln!("rust-ui: failed to stop platform workers: {error}");
        }
    }
}

impl Default for WinitPlatform {
    fn default() -> Self {
        Self::new()
    }
}

/// # Example
///
/// ```no_run
/// use rui_core::traits::{Platform, WindowOptions};
/// use rui_platform::WinitPlatform;
///
/// let mut platform = WinitPlatform::new();
/// let window = platform.create_window(WindowOptions::default());
/// let _ = window;
/// ```
impl Platform for WinitPlatform {
    fn create_window(&mut self, options: WindowOptions) -> Result<WindowId, PlatformError> {
        Platform::create_window(&mut self.inner, options)
    }

    fn close_window(&mut self, id: WindowId) -> Result<(), PlatformError> {
        Platform::close_window(&mut self.inner, id)
    }

    fn window_ids(&self) -> Vec<WindowId> {
        Platform::window_ids(&self.inner)
    }

    fn window_size(&self, id: WindowId) -> Option<Size> {
        Platform::window_size(&self.inner, id)
    }

    fn scale_factor(&self, id: WindowId) -> f32 {
        Platform::scale_factor(&self.inner, id)
    }

    fn clipboard(&self) -> Rc<dyn rui_core::traits::Clipboard> {
        Platform::clipboard(&self.inner)
    }

    fn clipboard_write(&mut self, text: &str) -> Result<(), PlatformError> {
        Platform::clipboard_write(&mut self.inner, text)
    }

    fn clipboard_read(&mut self) -> Result<Option<String>, PlatformError> {
        Platform::clipboard_read(&mut self.inner)
    }

    fn primary_selection_write(&mut self, text: &str) -> Result<(), PlatformError> {
        Platform::primary_selection_write(&mut self.inner, text)
    }

    fn primary_selection_read(&mut self) -> Result<Option<String>, PlatformError> {
        Platform::primary_selection_read(&mut self.inner)
    }

    fn set_cursor(&mut self, id: WindowId, cursor: Cursor) {
        Platform::set_cursor(&mut self.inner, id, cursor);
    }

    fn set_ime_area(&mut self, id: WindowId, area: Option<Rect>) {
        Platform::set_ime_area(&mut self.inner, id, area);
    }

    fn set_ime_allowed(&mut self, id: WindowId, allowed: bool) {
        Platform::set_ime_allowed(&mut self.inner, id, allowed);
    }

    fn set_ime_session(&mut self, id: WindowId, session: u64) {
        Platform::set_ime_session(&mut self.inner, id, session);
    }

    fn update_access(&mut self, id: WindowId, update: AccessUpdate) {
        Platform::update_access(&mut self.inner, id, update);
    }

    fn request_redraw(&mut self, id: WindowId) {
        Platform::request_redraw(&mut self.inner, id);
    }

    fn open_file_dialog(&mut self, options: OpenDialogOptions, callback: OpenDialogCallback) {
        Platform::open_file_dialog(&mut self.inner, options, callback);
    }

    fn save_file_dialog(&mut self, options: SaveDialogOptions, callback: SaveDialogCallback) {
        Platform::save_file_dialog(&mut self.inner, options, callback);
    }

    fn set_menu(&mut self, menu: Option<MenuSpec>) -> Result<(), PlatformError> {
        Platform::set_menu(&mut self.inner, menu)
    }

    fn set_tray(&mut self, tray: Option<TraySpec>) -> Result<(), PlatformError> {
        Platform::set_tray(&mut self.inner, tray)
    }

    fn system_settings(&mut self) -> SystemSettings {
        Platform::system_settings(&mut self.inner)
    }

    fn schedule_wakeup(&mut self, deadline: Instant) {
        Platform::schedule_wakeup(&mut self.inner, deadline);
    }

    fn waker(&self) -> Waker {
        Platform::waker(&self.inner)
    }

    fn window_maximized(&self, id: WindowId) -> bool {
        Platform::window_maximized(&self.inner, id)
    }

    fn window_occluded(&self, id: WindowId) -> bool {
        Platform::window_occluded(&self.inner, id)
    }

    fn open_url(&mut self, url: &str) -> Result<(), PlatformError> {
        Platform::open_url(&mut self.inner, url)
    }

    fn window_command(&mut self, id: WindowId, command: WindowCommand) {
        Platform::window_command(&mut self.inner, id, command);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use rui_core::events::WindowEvent as CoreWindowEvent;

    use super::*;

    #[test]
    fn unsupported_platform_native_methods_do_not_panic() {
        let mut state = PlatformState::new();
        let window = Platform::create_window(&mut state, WindowOptions::default()).unwrap();

        Platform::update_access(&mut state, window, AccessUpdate::new());
        assert!(Platform::set_menu(&mut state, None).is_ok());
        #[cfg(not(target_os = "linux"))]
        {
            assert!(matches!(
                Platform::primary_selection_write(&mut state, "selection"),
                Err(PlatformError::Unsupported(_))
            ));
            assert!(matches!(
                Platform::primary_selection_read(&mut state),
                Err(PlatformError::Unsupported(_))
            ));
        }

        let open_result = Rc::new(RefCell::new(None));
        let open_slot = Rc::clone(&open_result);
        Platform::open_file_dialog(
            &mut state,
            OpenDialogOptions::default(),
            Box::new(move |result| *open_slot.borrow_mut() = Some(result)),
        );
        match open_result.borrow().as_ref() {
            Some(Err(PlatformError::Unsupported(message))) => {
                assert!(message.contains("running event loop"));
            }
            other => panic!("expected unsupported dialog error, got {other:?}"),
        }

        let save_result = Rc::new(RefCell::new(None));
        let save_slot = Rc::clone(&save_result);
        Platform::save_file_dialog(
            &mut state,
            SaveDialogOptions::default(),
            Box::new(move |result| *save_slot.borrow_mut() = Some(result)),
        );
        match save_result.borrow().as_ref() {
            Some(Err(PlatformError::Unsupported(message))) => {
                assert!(message.contains("running event loop"));
            }
            other => panic!("expected unsupported dialog error, got {other:?}"),
        }
    }

    #[test]
    fn pending_dialogs_fail_when_the_event_loop_closes() {
        let mut callbacks = BTreeMap::new();
        let open_result = Rc::new(RefCell::new(None));
        let open_slot = Rc::clone(&open_result);
        callbacks.insert(
            1,
            DialogCallback::Open(
                None,
                Box::new(move |result| {
                    *open_slot.borrow_mut() = Some(result);
                }),
            ),
        );
        let save_result = Rc::new(RefCell::new(None));
        let save_slot = Rc::clone(&save_result);
        callbacks.insert(
            2,
            DialogCallback::Save(
                None,
                Box::new(move |result| {
                    *save_slot.borrow_mut() = Some(result);
                }),
            ),
        );

        fail_pending_dialogs(&mut callbacks);

        assert!(callbacks.is_empty());
        assert!(matches!(
            open_result.borrow().as_ref(),
            Some(Err(PlatformError::Dialog(message))) if message.contains("event loop closed")
        ));
        assert!(matches!(
            save_result.borrow().as_ref(),
            Some(Err(PlatformError::Dialog(message))) if message.contains("event loop closed")
        ));
    }

    #[test]
    fn closing_a_parent_fails_only_its_dialog_callbacks() {
        let mut callbacks = BTreeMap::new();
        let first_window = WindowId(1);
        let second_window = WindowId(2);
        let first_result = Rc::new(RefCell::new(None));
        let first_slot = Rc::clone(&first_result);
        callbacks.insert(
            1,
            DialogCallback::Open(
                Some(first_window),
                Box::new(move |result| {
                    *first_slot.borrow_mut() = Some(result);
                }),
            ),
        );
        let second_result = Rc::new(RefCell::new(None));
        let second_slot = Rc::clone(&second_result);
        callbacks.insert(
            2,
            DialogCallback::Save(
                Some(second_window),
                Box::new(move |result| {
                    *second_slot.borrow_mut() = Some(result);
                }),
            ),
        );

        fail_window_dialogs(&mut callbacks, first_window);

        assert!(!callbacks.contains_key(&1));
        assert!(callbacks.contains_key(&2));
        assert!(matches!(
            first_result.borrow().as_ref(),
            Some(Err(PlatformError::Dialog(message))) if message.contains("window closed")
        ));
        assert!(second_result.borrow().is_none());
        assert!(!complete_dialog(
            &mut callbacks,
            1,
            DialogResult::Open(Ok(None))
        ));
    }

    #[test]
    fn dialog_completion_checks_kind_and_ignores_late_duplicates() {
        let mut callbacks = BTreeMap::new();
        let open_result = Rc::new(RefCell::new(None));
        let open_slot = Rc::clone(&open_result);
        callbacks.insert(
            7,
            DialogCallback::Open(
                None,
                Box::new(move |result| {
                    *open_slot.borrow_mut() = Some(result);
                }),
            ),
        );
        assert!(complete_dialog(
            &mut callbacks,
            7,
            DialogResult::Save(Ok(None))
        ));
        assert!(matches!(
            open_result.borrow().as_ref(),
            Some(Err(PlatformError::Dialog(message))) if message.contains("result kind")
        ));
        assert!(!complete_dialog(
            &mut callbacks,
            7,
            DialogResult::Open(Ok(None))
        ));

        let save_result = Rc::new(RefCell::new(None));
        let save_slot = Rc::clone(&save_result);
        callbacks.insert(
            8,
            DialogCallback::Save(
                None,
                Box::new(move |result| {
                    *save_slot.borrow_mut() = Some(result);
                }),
            ),
        );
        let path = PathBuf::from("/tmp/result.txt");
        assert!(complete_dialog(
            &mut callbacks,
            8,
            DialogResult::Save(Ok(Some(path.clone())))
        ));
        assert!(matches!(
            save_result.borrow().as_ref(),
            Some(Ok(Some(selected))) if selected == &path
        ));
    }

    #[test]
    fn title_bar_double_click_maps_system_preference() {
        assert_eq!(
            title_bar_double_click_action(Some("Minimize"), true),
            TitleBarDoubleClick::Minimize
        );
        assert_eq!(
            title_bar_double_click_action(Some(" none "), true),
            TitleBarDoubleClick::None
        );
        assert_eq!(
            title_bar_double_click_action(Some("Maximize"), true),
            TitleBarDoubleClick::ToggleMaximize
        );
        assert_eq!(
            title_bar_double_click_action(None, true),
            TitleBarDoubleClick::ToggleMaximize
        );
        assert_eq!(
            title_bar_double_click_action(Some("Maximize"), false),
            TitleBarDoubleClick::None
        );
        assert_eq!(
            title_bar_double_click_action(None, false),
            TitleBarDoubleClick::None
        );
        assert_eq!(
            title_bar_double_click_action(Some("Minimize"), false),
            TitleBarDoubleClick::Minimize
        );
    }

    #[test]
    fn pending_window_is_not_maximized() {
        let mut state = PlatformState::new();
        let window = Platform::create_window(&mut state, WindowOptions::default()).unwrap();
        assert!(!Platform::window_maximized(&state, window));
    }

    #[test]
    fn open_url_rejects_disallowed_schemes_before_launching() {
        let mut state = PlatformState::new();
        assert_eq!(
            Platform::open_url(&mut state, "file:///etc/passwd"),
            Err(PlatformError::Url(
                rui_core::traits::UrlError::UnsupportedScheme(String::from("file"))
            ))
        );
        assert_eq!(
            Platform::open_url(&mut state, " https://example.com"),
            Err(PlatformError::Url(
                rui_core::traits::UrlError::LeadingWhitespace
            ))
        );
    }

    #[test]
    fn close_command_requests_close_through_the_event_path() {
        let mut state = PlatformState::new();
        let window = Platform::create_window(&mut state, WindowOptions::default()).unwrap();
        Platform::window_command(&mut state, window, WindowCommand::Close);
        assert_eq!(
            state.queued_events,
            vec![(window, InputEvent::Window(CoreWindowEvent::CloseRequested))]
        );
    }

    #[test]
    fn failed_window_is_reported_and_removed_from_ids() {
        let mut state = PlatformState::new();
        let window = Platform::create_window(&mut state, WindowOptions::default()).unwrap();
        assert!(state.window_ids().contains(&window));

        state.fail_window_creation(window, String::from("no display"));
        assert!(!state.window_ids().contains(&window));
        assert!(state.window_size(window).is_none());
        assert_eq!(
            state.queued_events,
            vec![(
                window,
                InputEvent::Window(CoreWindowEvent::CreateFailed(String::from("no display")))
            )]
        );
        match state.loop_action() {
            LoopDecision::Fail(PlatformError::Window(message)) => {
                assert!(message.contains("no window could be created"));
                assert!(message.contains("no display"));
            }
            other => panic!("expected fatal window error, got {other:?}"),
        }
    }

    #[test]
    fn failed_window_keeps_running_when_another_window_exists() {
        let mut state = PlatformState::new();
        let first = Platform::create_window(&mut state, WindowOptions::default()).unwrap();
        let second = Platform::create_window(&mut state, WindowOptions::default()).unwrap();
        state.fail_window_creation(second, String::from("second failed"));
        assert_eq!(state.window_ids(), vec![first]);
        assert_eq!(state.loop_action(), LoopDecision::Continue);
    }

    #[test]
    fn closing_last_window_exits_only_when_nothing_is_pending() {
        let mut state = PlatformState::new();
        state.running = true;
        let first = Platform::create_window(&mut state, WindowOptions::default()).unwrap();
        Platform::close_window(&mut state, first).unwrap();
        assert_eq!(state.loop_action(), LoopDecision::Exit);

        // Closing the last window and creating its replacement in one callback
        // must keep the loop running.
        let mut replacement = PlatformState::new();
        replacement.running = true;
        let first = Platform::create_window(&mut replacement, WindowOptions::default()).unwrap();
        Platform::close_window(&mut replacement, first).unwrap();
        let second = Platform::create_window(&mut replacement, WindowOptions::default()).unwrap();
        assert!(!replacement.exit_requested);
        // Even a still-set close marker must not win over a pending window.
        replacement.exit_requested = true;
        assert_eq!(replacement.loop_action(), LoopDecision::Continue);
        assert!(replacement.window_ids().contains(&second));
    }

    #[test]
    fn failed_replacement_after_last_close_fails_the_run() {
        let mut state = PlatformState::new();
        state.running = true;
        let first = Platform::create_window(&mut state, WindowOptions::default()).unwrap();
        Platform::close_window(&mut state, first).unwrap();

        let second = Platform::create_window(&mut state, WindowOptions::default()).unwrap();
        state.fail_window_creation(second, String::from("display unavailable"));
        assert_eq!(
            state.queued_events,
            vec![(
                second,
                InputEvent::Window(CoreWindowEvent::CreateFailed(String::from(
                    "display unavailable"
                )))
            )]
        );
        match state.loop_action() {
            LoopDecision::Fail(PlatformError::Window(message)) => {
                assert!(message.contains("no window could be created"));
                assert!(message.contains("display unavailable"));
            }
            other => panic!("expected fatal window error, got {other:?}"),
        }
    }

    #[test]
    fn never_created_window_keeps_waiting() {
        let mut state = PlatformState::new();
        state.running = true;
        assert_eq!(state.loop_action(), LoopDecision::Continue);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn application_menu_quit_queues_close_requested_for_every_window() {
        let mut state = PlatformState::new();
        let first = Platform::create_window(&mut state, WindowOptions::default()).unwrap();
        let second = Platform::create_window(&mut state, WindowOptions::default()).unwrap();

        // The reserved Quit id is handled by the platform: every window gets
        // a CloseRequested, and the app's close handler decides per window.
        assert_eq!(
            state.route_menu_activation(crate::menus::MACOS_QUIT_ID),
            None
        );
        assert_eq!(
            state.queued_events,
            vec![
                (first, InputEvent::Window(CoreWindowEvent::CloseRequested)),
                (second, InputEvent::Window(CoreWindowEvent::CloseRequested)),
            ]
        );

        // Any other id reaches the app handler unchanged.
        assert_eq!(
            state.route_menu_activation("file-open"),
            Some(String::from("file-open"))
        );
        assert_eq!(state.queued_events.len(), 2);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn menu_activations_always_reach_the_app_handler() {
        let mut state = PlatformState::new();
        assert_eq!(
            state.route_menu_activation("quit"),
            Some(String::from("quit"))
        );
        assert!(state.queued_events.is_empty());
    }

    #[test]
    fn drop_position_prefers_the_os_position_and_keeps_the_tracked_fallback() {
        let tracked = Point::new(3.0, 4.0);
        assert_eq!(
            drop_position(Some(Point::new(1.0, 2.0)), tracked),
            Point::new(1.0, 2.0)
        );
        assert_eq!(drop_position(None, tracked), tracked);
    }

    #[test]
    fn held_redraw_deadline_arms_once_and_keeps_the_armed_deadline() {
        let start = Instant::now();
        let armed = held_redraw_deadline(None, start);
        assert_eq!(armed, Some(start + HELD_REDRAW_INTERVAL));
        // Further held requests keep the armed deadline instead of pushing
        // it out, so a steady requester cannot starve the delivery.
        assert_eq!(
            held_redraw_deadline(armed, start + Duration::from_millis(10)),
            armed
        );
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn settings_poll_has_an_idle_deadline() {
        let start = Instant::now();
        assert!(settings_poll_due(None, start));
        assert!(!settings_poll_due(
            Some(start),
            start + Duration::from_millis(999)
        ));
        assert!(settings_poll_due(
            Some(start),
            start + SETTINGS_POLL_INTERVAL
        ));
        assert_eq!(
            settings_deadline(Some(start)),
            Some(start + SETTINGS_POLL_INTERVAL)
        );

        let later = start + Duration::from_secs(2);
        assert_eq!(earliest_deadline(None, None), None);
        assert_eq!(earliest_deadline(Some(start), None), Some(start));
        assert_eq!(earliest_deadline(None, Some(later)), Some(later));
        assert_eq!(earliest_deadline(Some(later), Some(start)), Some(start));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn settings_query_does_not_consume_pending_changes() {
        let mut state = PlatformState::new();
        let window = Platform::create_window(&mut state, WindowOptions::default()).unwrap();
        state.settings_initialized = true;
        let previous = state.last_settings;
        let changed = SystemSettings {
            dark_mode: true,
            reduced_motion: true,
            font_scale: 1.25,
        };
        state.settings.store_snapshot(changed);

        assert_eq!(Platform::system_settings(&mut state), changed);
        assert_eq!(state.last_settings, previous);

        state.apply_settings(changed);
        assert_eq!(
            state.queued_events,
            vec![(
                window,
                InputEvent::Window(CoreWindowEvent::SettingsChanged(changed))
            )]
        );
    }

    #[test]
    fn observed_theme_wins_over_a_stale_polled_value() {
        let current = SystemSettings {
            dark_mode: true,
            reduced_motion: false,
            font_scale: 1.0,
        };
        let polled = SystemSettings {
            dark_mode: false,
            reduced_motion: true,
            font_scale: 1.25,
        };
        assert_eq!(
            prefer_observed_theme(polled, current, true),
            SystemSettings {
                dark_mode: true,
                ..polled
            }
        );
        assert_eq!(prefer_observed_theme(polled, current, false), polled);
    }

    #[test]
    fn theme_change_queues_full_settings_once() {
        let mut state = PlatformState::new();
        let window = WindowId(1);
        let event = state.theme_changed(window, true);
        let settings = state.last_settings;
        assert!(settings.dark_mode);
        assert!(state.theme_observed);
        assert_eq!(
            event,
            InputEvent::Window(CoreWindowEvent::ThemeChanged(true))
        );
        assert_eq!(
            state.queued_events,
            vec![(
                window,
                InputEvent::Window(CoreWindowEvent::SettingsChanged(settings))
            )]
        );

        let _ = state.theme_changed(window, true);
        assert_eq!(state.queued_events.len(), 1);
    }
}
