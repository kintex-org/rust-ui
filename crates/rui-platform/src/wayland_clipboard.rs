//! Wayland clipboard and primary selection on the application's own connection.
//!
//! # Topology
//!
//! [`WaylandClipboard`] spawns a worker thread that dispatches its own
//! `wayland_client::EventQueue` on the **application's** Wayland connection.
//! [`WaylandClipboard::new`] receives that `Connection` ready-made from the
//! caller together with a `winit::event_loop::OwnedDisplayHandle` clone. The
//! worker holds the handle until it exits: on Wayland, winit's
//! `OwnedDisplayHandle` wraps a clone of the event loop's wayland-client
//! `Connection` (winit 0.30, `platform_impl/linux/mod.rs`), so the display
//! stays connected while the worker runs, even if the UI side tears down
//! first. On the passed connection the worker binds `wl_data_device_manager`
//! (normal clipboard, `primary = false`) and
//! `zwp_primary_selection_device_manager_v1` (primary selection,
//! `primary = true`) through `smithay-client-toolkit` 0.19, plus its own
//! `wl_pointer` and `wl_keyboard` per `wl_seat` for serial tracking. The UI
//! thread sends commands over a channel; [`WaylandClipboard::read`] and
//! [`WaylandClipboard::write`] block with a finite timeout ([`IO_TIMEOUT`])
//! and map expiry to [`PlatformError::Clipboard`]. Initialization
//! ([`WaylandClipboard::new`]) waits up to [`INIT_TIMEOUT`] for the registry,
//! globals, and an initial roundtrip on the passed connection. Winit and this
//! queue can read the shared socket concurrently; wayland-client's
//! `prepare_read`/`read_events` protocol serializes those reads. This guest
//! pattern was exercised together with same-client input fan-out on Sway 1.10
//! in headless mode, without implying a guarantee for other compositors.
//!
//! # Serials
//!
//! `wl_data_device.set_selection` and
//! `zwp_primary_selection_device_v1.set_selection` expect the serial of the
//! input event that triggered the request. The worker therefore binds its own
//! `wl_pointer` (via `smithay-client-toolkit`'s [`PointerHandler`]) and
//! `wl_keyboard` (via a raw [`Dispatch`] impl, without the xkbcommon feature)
//! on every seat and records the last enter/press/key serials per seat in
//! [`SeatSerials`]; [`ClipboardState::write_payload`] passes the newest tracked
//! serial **of the same seat** it writes to. Serial 0 is only the documented
//! fallback when no input serial was ever observed on that seat.
//! Drag-and-drop offer serials keep feeding the same per-seat tracker.
//!
//! Whether a compositor delivers input events and selection offers to these
//! additional bindings of the *same* client (same-client fan-out), and which
//! serials it accepts for `set_selection`, is compositor-specific. Two-client
//! clipboard and primary-selection transfers passed on Sway 1.10 in headless
//! mode. GNOME/Mutter and KDE/KWin still require empirical verification on
//! those compositors.
//!
//! # Shutdown
//!
//! [`WaylandClipboard::shutdown`] sends the wakeable [`Command::Quit`] and
//! waits up to the caller-supplied `timeout` for the worker's completion
//! signal; on success the thread is joined. On timeout it returns
//! [`PlatformError::Clipboard`] and keeps the handle for a retry. The worker
//! still holds its `OwnedDisplayHandle` clone then, so the display connection
//! cannot be freed underneath it; it exits on its own when the command channel
//! closes, when the finite dispatch timeout ([`DISPATCH_TIMEOUT`]) wakes the
//! loop, or on a dispatch error. [`Drop`] waits only
//! [`SHUTDOWN_FALLBACK_TIMEOUT`] and then detaches the join handle, so
//! teardown never blocks indefinitely: a timed-out worker leaks at most a
//! thread and an open display connection, never memory safety.
//!
//! # Errors and empty results
//!
//! A missing global maps to [`PlatformError::Unsupported`] with a message
//! naming the protocol (`wl_data_device_manager` or
//! `zwp_primary_selection_device_manager_v1`). Timeouts, I/O failures, a
//! stopped worker thread, and a shutdown timeout map to
//! [`PlatformError::Clipboard`]. No selection offer, an offer without a
//! matching MIME type, and an empty transfer all map to `Ok(None)`. So does
//! undecodable image data. An image or file list beyond its transfer limit
//! ([`MAX_PNG_BYTES`], [`MAX_URI_LIST_BYTES`]) is an error. Connecting to the
//! display is the caller's responsibility; [`WaylandClipboard::new`] only
//! reports failures of the worker setup on the passed connection.
//!
//! # Reading without deadlock
//!
//! Selection transfers use pipes drained by dedicated reader and writer threads
//! while the dispatch thread keeps processing Wayland events. Self-paste therefore
//! works because the `send` request is dispatched concurrently. A peer that stops
//! reading or writing can leave its transfer thread blocked until the connection
//! closes; a UI timeout returns an error but cannot cancel that operating-system
//! read or write.

use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender as MpscSender};
use std::thread::JoinHandle;
use std::time::Duration;

use rui_core::scene::Image;
use rui_core::traits::PlatformError;
use smithay_client_toolkit::data_device_manager::data_device::{DataDevice, DataDeviceHandler};
use smithay_client_toolkit::data_device_manager::data_offer::{
    DataOfferHandler, DragOffer, SelectionOffer,
};
use smithay_client_toolkit::data_device_manager::data_source::{
    CopyPasteSource, DataSourceHandler,
};
use smithay_client_toolkit::data_device_manager::{
    DataDeviceManagerState, ReadPipe, WritePipe,
};
use smithay_client_toolkit::primary_selection::device::{
    PrimarySelectionDevice, PrimarySelectionDeviceHandler,
};
use smithay_client_toolkit::primary_selection::offer::PrimarySelectionOffer;
use smithay_client_toolkit::primary_selection::selection::{
    PrimarySelectionSource, PrimarySelectionSourceHandler,
};
use smithay_client_toolkit::primary_selection::PrimarySelectionManagerState;
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::reexports::calloop::channel::{
    Channel, Event as ChannelEvent, Sender as CalloopSender, channel,
};
use smithay_client_toolkit::reexports::calloop::EventLoop;
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::wl_data_device::WlDataDevice;
use smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction;
use smithay_client_toolkit::reexports::client::protocol::wl_data_source::WlDataSource;
use smithay_client_toolkit::reexports::client::protocol::wl_keyboard::{
    Event as WlKeyboardEvent, WlKeyboard,
};
use smithay_client_toolkit::reexports::client::protocol::wl_pointer::WlPointer;
use smithay_client_toolkit::reexports::client::protocol::wl_seat::WlSeat;
use smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface;
use smithay_client_toolkit::reexports::client::{Connection, Dispatch, QueueHandle};
use smithay_client_toolkit::reexports::protocols::wp::primary_selection::zv1::client::zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1;
use smithay_client_toolkit::reexports::protocols::wp::primary_selection::zv1::client::zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1;
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::{
    delegate_data_device, delegate_pointer, delegate_primary_selection, delegate_registry,
    delegate_seat, registry_handlers,
};
use winit::event_loop::OwnedDisplayHandle;

use crate::clipboard_formats::{decode_png, encode_png, parse_uri_list};

/// Name of the core protocol global providing the normal clipboard.
const DATA_DEVICE_PROTOCOL: &str = "wl_data_device_manager";
/// Name of the unstable protocol global providing the primary selection.
const PRIMARY_SELECTION_PROTOCOL: &str = "zwp_primary_selection_device_manager_v1";
/// MIME types offered for text, in preference order; matching is case-insensitive.
const TEXT_MIME_TYPES: &[&str] = &[
    "text/plain;charset=utf-8",
    "text/plain",
    "utf8_string",
    "string",
    "text",
];
/// MIME type offered and read for images.
const IMAGE_MIME_TYPES: &[&str] = &["image/png"];
/// MIME type read for copied files.
const FILE_MIME_TYPES: &[&str] = &["text/uri-list"];
/// Largest encoded image accepted from another application.
const MAX_PNG_BYTES: u64 = 128 * 1024 * 1024;
/// Largest file list accepted from another application.
const MAX_URI_LIST_BYTES: u64 = 4 * 1024 * 1024;
/// Maximum time [`WaylandClipboard::new`] waits for the worker thread to initialize.
const INIT_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum time [`WaylandClipboard::read`] and [`WaylandClipboard::write`] block.
const IO_TIMEOUT: Duration = Duration::from_secs(2);
/// Backstop wake-up for the worker's dispatch loop: even when no Wayland events
/// and no channel message arrive, the loop wakes at least this often so a missed
/// [`Command::Quit`] or a closed command channel is noticed.
const DISPATCH_TIMEOUT: Duration = Duration::from_millis(100);
/// Bounded wait used by [`Drop`] and by the error paths of
/// [`WaylandClipboard::new`] before detaching the worker handle.
const SHUTDOWN_FALLBACK_TIMEOUT: Duration = Duration::from_millis(500);

// Compile-time check on every target this module builds for: the worker thread
// receives both values by move, so they must be `Send`. Verified by compile;
// no unsafe impls are needed or permitted in this crate outside `native.rs`.
const _: fn() = || {
    fn assert_send<T: Send>() {}
    assert_send::<OwnedDisplayHandle>();
    assert_send::<Connection>();
};

/// What a read asks the selection for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Text,
    Image,
    Files,
}

impl Format {
    /// Accepted MIME types in preference order.
    fn mime_types(self) -> &'static [&'static str] {
        match self {
            Self::Text => TEXT_MIME_TYPES,
            Self::Image => IMAGE_MIME_TYPES,
            Self::Files => FILE_MIME_TYPES,
        }
    }

    /// Largest accepted transfer; text is unlimited.
    fn limit(self) -> Option<u64> {
        match self {
            Self::Text => None,
            Self::Image => Some(MAX_PNG_BYTES),
            Self::Files => Some(MAX_URI_LIST_BYTES),
        }
    }
}

/// Data this application serves as a selection.
#[derive(Debug, Clone)]
struct Payload {
    mime_types: &'static [&'static str],
    bytes: Arc<[u8]>,
}

impl Payload {
    fn text(text: &str) -> Self {
        Self {
            mime_types: TEXT_MIME_TYPES,
            bytes: Arc::from(text.as_bytes()),
        }
    }

    fn png(bytes: Vec<u8>) -> Self {
        Self {
            mime_types: IMAGE_MIME_TYPES,
            bytes: Arc::from(bytes),
        }
    }

    /// Returns the bytes for a requested MIME type that was offered.
    fn serve(&self, mime: &str) -> Option<Arc<[u8]>> {
        self.mime_types
            .iter()
            .any(|offered| offered.eq_ignore_ascii_case(mime))
            .then(|| Arc::clone(&self.bytes))
    }
}

/// Picks the preferred MIME type for `format` out of the types an offer
/// advertises.
///
/// Returns the offered string (with its original casing) so the `receive`
/// request names exactly what the source advertised. Returns `None` when the
/// offer does not carry the format.
fn pick_mime(format: Format, offered: &[String]) -> Option<String> {
    format.mime_types().iter().find_map(|wanted| {
        offered
            .iter()
            .find(|mime| mime.eq_ignore_ascii_case(wanted))
            .cloned()
    })
}

/// Translates raw transfer bytes into clipboard text.
///
/// Empty transfers map to `None` (nothing to paste); invalid UTF-8 is replaced
/// lossily instead of failing the whole read.
fn bytes_to_text(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        None
    } else {
        Some(String::from_utf8_lossy(bytes).into_owned())
    }
}

/// Returns whether `serial` is newer than `best`, tolerating `u32` wrap-around.
fn is_newer_serial(serial: u32, best: u32) -> bool {
    serial != best && serial.wrapping_sub(best) < (1 << 31)
}

/// A failure reported by the worker thread, translated into [`PlatformError`]
/// on the UI thread.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Failure {
    /// The compositor or session does not provide the requested protocol.
    Unsupported(String),
    /// The operation was attempted but failed.
    Failed(String),
}

impl Failure {
    /// Maps the failure onto the platform error type exposed by `rui-core`.
    fn into_platform_error(self) -> PlatformError {
        match self {
            Self::Unsupported(message) => PlatformError::Unsupported(message),
            Self::Failed(message) => PlatformError::Clipboard(message),
        }
    }
}

/// Which clipboard protocols the worker thread could bind at startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Caps {
    /// `wl_data_device_manager` bound and at least one seat device exists.
    clipboard: bool,
    /// `zwp_primary_selection_device_manager_v1` bound and a seat device exists.
    primary_selection: bool,
}

impl Caps {
    /// Validates that the protocol behind `primary` is available.
    fn check(self, primary: bool) -> Result<(), Failure> {
        if primary {
            if self.primary_selection {
                Ok(())
            } else {
                Err(Failure::Unsupported(format!(
                    "primary selection is not supported by this compositor ({PRIMARY_SELECTION_PROTOCOL} is not available)"
                )))
            }
        } else if self.clipboard {
            Ok(())
        } else {
            Err(Failure::Unsupported(format!(
                "the wayland clipboard is not supported by this compositor ({DATA_DEVICE_PROTOCOL} is not available or no seat is present)"
            )))
        }
    }
}

/// Wrap-around-aware accumulator for the newest observed serial.
///
/// [`SeatSerials`] folds its per-kind serials through this tracker to pick the
/// serial passed to `set_selection`.
#[derive(Debug, Default)]
struct SerialTracker {
    best: Option<u32>,
}

impl SerialTracker {
    /// Records `serial` when it is newer than everything observed so far.
    fn observe(&mut self, serial: u32) {
        let replace = match self.best {
            None => true,
            Some(best) => is_newer_serial(serial, best),
        };
        if replace {
            self.best = Some(serial);
        }
    }

    /// Returns the best known serial, or 0 when none was ever observed.
    fn get(&self) -> u32 {
        self.best.unwrap_or(0)
    }
}

/// Last input serials observed on one seat, by event kind.
///
/// Each field holds the most recently received serial of its kind (last
/// received wins); [`SeatSerials::newest`] folds them wrap-around-aware into
/// the single value passed to `set_selection`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct SeatSerials {
    /// Serial of the last `wl_pointer.enter` event on this seat.
    pointer_enter: Option<u32>,
    /// Serial of the last `wl_pointer.button` press on this seat.
    pointer_press: Option<u32>,
    /// Serial of the last `wl_keyboard.enter` event on this seat.
    keyboard_enter: Option<u32>,
    /// Serial of the last `wl_keyboard.key` event on this seat.
    keyboard_key: Option<u32>,
    /// Serial of the last drag-and-drop offer on this seat.
    dnd: Option<u32>,
}

impl SeatSerials {
    /// Records the serial of a pointer enter event (last received wins).
    fn observe_pointer_enter(&mut self, serial: u32) {
        self.pointer_enter = Some(serial);
    }

    /// Records the serial of a pointer button press (last received wins).
    fn observe_pointer_press(&mut self, serial: u32) {
        self.pointer_press = Some(serial);
    }

    /// Records the serial of a keyboard enter event (last received wins).
    fn observe_keyboard_enter(&mut self, serial: u32) {
        self.keyboard_enter = Some(serial);
    }

    /// Records the serial of a keyboard key event (last received wins).
    fn observe_keyboard_key(&mut self, serial: u32) {
        self.keyboard_key = Some(serial);
    }

    /// Records the serial of a drag-and-drop offer (last received wins).
    fn observe_dnd(&mut self, serial: u32) {
        self.dnd = Some(serial);
    }

    /// Folds all tracked kinds through the wrap-around-aware [`SerialTracker`].
    fn tracker(&self) -> SerialTracker {
        let mut tracker = SerialTracker::default();
        for serial in [
            self.pointer_enter,
            self.pointer_press,
            self.keyboard_enter,
            self.keyboard_key,
            self.dnd,
        ]
        .into_iter()
        .flatten()
        {
            tracker.observe(serial);
        }
        tracker
    }

    /// Returns the newest tracked serial across all kinds, tolerating `u32`
    /// wrap-around, or `None` when nothing was ever observed on this seat.
    fn newest(&self) -> Option<u32> {
        self.tracker().best
    }

    /// Returns the serial to pass to `set_selection` on this seat: the newest
    /// tracked serial, or 0 as the documented fallback when no input serial
    /// ever arrived here.
    fn get(&self) -> u32 {
        self.tracker().get()
    }
}

/// Pure seat-selection policy for [`ClipboardState::write_payload`], kept free of
/// Wayland objects so it is deterministically unit-testable.
///
/// `candidates` holds one `(has_device, serials)` pair per seat, in seat order.
/// Returns the index of the seat to write to together with the serial to pass
/// to `set_selection` **on that same seat**:
///
/// - seats without the required device are skipped;
/// - among the rest, a seat with an observed serial beats a seat without one,
///   and the wrap-around-aware newest serial wins (ties keep the earlier seat);
/// - with no observed serial anywhere, the first candidate wins and the serial
///   is 0 (the documented fallback).
fn select_write_target(candidates: &[(bool, SeatSerials)]) -> Option<(usize, u32)> {
    let mut best: Option<(usize, Option<u32>)> = None;
    for (index, (has_device, serials)) in candidates.iter().enumerate() {
        if !has_device {
            continue;
        }
        let serial = serials.newest();
        best = Some(match best {
            None => (index, serial),
            Some((best_index, best_serial)) => match (best_serial, serial) {
                (Some(current), Some(next)) if is_newer_serial(next, current) => (index, serial),
                (None, Some(_)) => (index, serial),
                _ => (best_index, best_serial),
            },
        });
    }
    best.map(|(index, _)| (index, candidates[index].1.get()))
}

/// A command sent from the UI thread to the worker thread.
enum Command {
    /// Store `payload` as the selection of the protocol behind `primary`.
    Write {
        payload: Payload,
        primary: bool,
        reply: MpscSender<Result<(), Failure>>,
    },
    /// Read the current selection of the protocol behind `primary`.
    Read {
        format: Format,
        primary: bool,
        reply: MpscSender<ReadReply>,
    },
    /// Stop the worker thread; sending wakes the dispatch loop.
    Quit,
}

/// Raw bytes of a read; `None` when the selection does not carry the format.
type ReadReply = Result<Option<Vec<u8>>, Failure>;

/// The outcome of a drained receive pipe, sent back by a reader thread.
struct ReadFinished {
    id: u64,
    result: Result<Vec<u8>, String>,
}

/// A read whose data transfer is still in flight.
struct PendingRead {
    id: u64,
    reply: MpscSender<ReadReply>,
}

/// A live copy/paste source and the data it serves.
struct ActiveCopy {
    source: CopyPasteSource,
    payload: Payload,
}

/// A live primary selection source and the data it serves.
struct ActiveSelection {
    source: PrimarySelectionSource,
    payload: Payload,
}

/// The clipboard devices and input bindings created for one seat.
struct SeatDevices {
    seat: WlSeat,
    data_device: DataDevice,
    primary_device: Option<PrimarySelectionDevice>,
    /// The worker's own `wl_pointer` binding for serial tracking, bound when
    /// the seat advertises the pointer capability.
    pointer: Option<WlPointer>,
    /// The worker's own raw `wl_keyboard` binding for serial tracking, bound
    /// when the seat advertises the keyboard capability.
    keyboard: Option<WlKeyboard>,
    /// Last input serials observed on this seat.
    serials: SeatSerials,
}

/// User data attached to each raw `wl_keyboard` binding: the seat it belongs
/// to, so key serials are attributed to that seat without a proxy lookup.
#[derive(Debug, Clone)]
struct KeyboardSeatData {
    seat: WlSeat,
}

/// A selection offer of either protocol, unified for reading.
enum Offer {
    Clipboard(SelectionOffer),
    Primary(PrimarySelectionOffer),
}

impl Offer {
    /// Runs `callback` with the MIME types the offer advertises.
    fn with_mime_types<T>(&self, callback: impl Fn(&[String]) -> T) -> T {
        match self {
            Self::Clipboard(offer) => offer.with_mime_types(callback),
            Self::Primary(offer) => offer.with_mime_types(callback),
        }
    }

    /// Requests the data of `mime` into a new pipe.
    fn receive(&self, mime: String) -> Result<ReadPipe, String> {
        match self {
            Self::Clipboard(offer) => offer
                .receive(mime)
                .map_err(|error| format!("failed to request clipboard data: {error}")),
            Self::Primary(offer) => offer
                .receive(mime)
                .map_err(|error| format!("failed to request primary selection data: {error}")),
        }
    }
}

/// Clipboard and primary selection access on the application's Wayland
/// connection.
///
/// Created with [`WaylandClipboard::new`] from a `Connection` bound to the app
/// display and an [`OwnedDisplayHandle`] clone; fails with
/// [`PlatformError::Unsupported`] when the compositor provides no usable
/// clipboard protocol, so callers can fall back to another backend. See the
/// module documentation for the serial, same-client fan-out, and shutdown
/// caveats.
pub(crate) struct WaylandClipboard {
    caps: Caps,
    commands: CalloopSender<Command>,
    /// `None` once [`WaylandClipboard::shutdown`] succeeded.
    worker: Option<WorkerHandle>,
}

/// Join handle and completion signal of the worker thread.
struct WorkerHandle {
    join: JoinHandle<()>,
    /// Receives `()` when the worker thread is about to exit; a disconnect
    /// (sender dropped, e.g. after a panic) also means the thread is gone.
    done: mpsc::Receiver<()>,
}

impl WaylandClipboard {
    /// Spawns the worker thread on the passed connection and waits for its
    /// registry, globals, and initial roundtrip.
    ///
    /// `conn` must be bound to the application's Wayland display (created by
    /// the caller); `display` is cloned into the worker and held until it
    /// exits, keeping the display connection alive. Returns
    /// [`PlatformError::Unsupported`] when the compositor provides no usable
    /// clipboard protocol, and [`PlatformError::Clipboard`] on timeouts or
    /// setup failures.
    pub(crate) fn new(
        conn: Connection,
        display: OwnedDisplayHandle,
    ) -> Result<Self, PlatformError> {
        let (init_tx, init_rx) = mpsc::channel::<Result<Caps, Failure>>();
        let (command_tx, command_rx) = channel::<Command>();
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let join = std::thread::Builder::new()
            .name(String::from("rui-wayland-clipboard"))
            .spawn(move || thread_main(conn, display, init_tx, command_rx, done_tx))
            .map_err(|error| {
                PlatformError::Clipboard(format!(
                    "failed to spawn the wayland clipboard thread: {error}"
                ))
            })?;
        let mut worker = Some(WorkerHandle {
            join,
            done: done_rx,
        });
        let caps = match init_rx.recv_timeout(INIT_TIMEOUT) {
            Ok(Ok(caps)) => caps,
            Ok(Err(failure)) => {
                // The worker reported the failure and exits; join it promptly.
                let _ = stop_worker(&mut worker, &command_tx, SHUTDOWN_FALLBACK_TIMEOUT);
                return Err(failure.into_platform_error());
            }
            Err(RecvTimeoutError::Timeout) => {
                let _ = stop_worker(&mut worker, &command_tx, SHUTDOWN_FALLBACK_TIMEOUT);
                return Err(PlatformError::Clipboard(String::from(
                    "timed out initializing the wayland clipboard",
                )));
            }
            Err(RecvTimeoutError::Disconnected) => {
                let _ = stop_worker(&mut worker, &command_tx, SHUTDOWN_FALLBACK_TIMEOUT);
                return Err(PlatformError::Clipboard(String::from(
                    "the wayland clipboard thread stopped during initialization",
                )));
            }
        };
        Ok(Self {
            caps,
            commands: command_tx,
            worker,
        })
    }

    /// Stops the worker thread and joins it, waiting at most `timeout`.
    ///
    /// Sends the wakeable [`Command::Quit`] and waits for the worker's
    /// completion signal. On success the thread is joined and later calls are
    /// no-ops. On timeout returns [`PlatformError::Clipboard`] and keeps the
    /// handle so a later call can retry; the worker still holds its
    /// [`OwnedDisplayHandle`] clone, so the display connection stays alive
    /// until the worker exits on its own (closed command channel,
    /// [`DISPATCH_TIMEOUT`] backstop wake-up, or a dispatch error).
    pub(crate) fn shutdown(&mut self, timeout: Duration) -> Result<(), PlatformError> {
        stop_worker(&mut self.worker, &self.commands, timeout)
    }

    /// Stores `text` as the normal clipboard (`primary = false`) or primary
    /// selection (`primary = true`).
    ///
    /// A fresh protocol source is created per call and kept alive until the
    /// compositor cancels it. Missing protocols map to
    /// [`PlatformError::Unsupported`], timeouts to [`PlatformError::Clipboard`].
    pub(crate) fn write(&mut self, text: &str, primary: bool) -> Result<(), PlatformError> {
        self.write_payload(Payload::text(text), primary)
    }

    /// Stores an image as the normal clipboard, offered as `image/png`.
    pub(crate) fn write_image(&mut self, image: &Image) -> Result<(), PlatformError> {
        let bytes = encode_png(image).ok_or_else(|| {
            PlatformError::Clipboard(String::from("failed to encode the clipboard image"))
        })?;
        self.write_payload(Payload::png(bytes), false)
    }

    fn write_payload(&mut self, payload: Payload, primary: bool) -> Result<(), PlatformError> {
        self.caps
            .check(primary)
            .map_err(Failure::into_platform_error)?;
        let (reply_tx, reply_rx) = mpsc::channel::<Result<(), Failure>>();
        self.commands
            .send(Command::Write {
                payload,
                primary,
                reply: reply_tx,
            })
            .map_err(|_| {
                PlatformError::Clipboard(String::from(
                    "the wayland clipboard thread is not running",
                ))
            })?;
        match reply_rx.recv_timeout(IO_TIMEOUT) {
            Ok(result) => result.map_err(Failure::into_platform_error),
            Err(RecvTimeoutError::Timeout) => Err(PlatformError::Clipboard(String::from(
                "timed out writing to the wayland clipboard",
            ))),
            Err(RecvTimeoutError::Disconnected) => Err(PlatformError::Clipboard(String::from(
                "the wayland clipboard thread stopped",
            ))),
        }
    }

    /// Reads the current normal clipboard (`primary = false`) or primary
    /// selection (`primary = true`) as text.
    ///
    /// Returns `Ok(None)` when there is no selection offer, the offer carries no
    /// text MIME type, or the transfer is empty. Missing protocols map to
    /// [`PlatformError::Unsupported`], timeouts to [`PlatformError::Clipboard`].
    pub(crate) fn read(&mut self, primary: bool) -> Result<Option<String>, PlatformError> {
        let bytes = self.read_bytes(Format::Text, primary)?;
        Ok(bytes.as_deref().and_then(bytes_to_text))
    }

    /// Reads the normal clipboard as an image from `image/png`.
    pub(crate) fn read_image(&mut self) -> Result<Option<Image>, PlatformError> {
        let bytes = self.read_bytes(Format::Image, false)?;
        Ok(bytes.as_deref().and_then(decode_png))
    }

    /// Reads the local files of the normal clipboard from `text/uri-list`.
    pub(crate) fn read_files(&mut self) -> Result<Vec<PathBuf>, PlatformError> {
        let bytes = self.read_bytes(Format::Files, false)?;
        Ok(bytes.as_deref().map(parse_uri_list).unwrap_or_default())
    }

    fn read_bytes(
        &mut self,
        format: Format,
        primary: bool,
    ) -> Result<Option<Vec<u8>>, PlatformError> {
        self.caps
            .check(primary)
            .map_err(Failure::into_platform_error)?;
        let (reply_tx, reply_rx) = mpsc::channel::<ReadReply>();
        self.commands
            .send(Command::Read {
                format,
                primary,
                reply: reply_tx,
            })
            .map_err(|_| {
                PlatformError::Clipboard(String::from(
                    "the wayland clipboard thread is not running",
                ))
            })?;
        match reply_rx.recv_timeout(IO_TIMEOUT) {
            Ok(result) => result.map_err(Failure::into_platform_error),
            Err(RecvTimeoutError::Timeout) => Err(PlatformError::Clipboard(String::from(
                "timed out reading from the wayland clipboard",
            ))),
            Err(RecvTimeoutError::Disconnected) => Err(PlatformError::Clipboard(String::from(
                "the wayland clipboard thread stopped",
            ))),
        }
    }
}

impl Drop for WaylandClipboard {
    fn drop(&mut self) {
        // Bounded wait only: a wedged worker must never block UI teardown
        // indefinitely. On timeout the join handle is detached on purpose; the
        // worker still holds its `OwnedDisplayHandle` clone, so the display
        // cannot be freed underneath it, and it exits on its own via the closed
        // command channel, the dispatch-timeout backstop, or a dispatch error.
        if stop_worker(&mut self.worker, &self.commands, SHUTDOWN_FALLBACK_TIMEOUT).is_err() {
            drop(self.worker.take());
        }
    }
}

/// Signals the worker to stop and waits up to `timeout` for its completion
/// signal. On success the thread is joined and `worker` is set to `None`. On
/// timeout the handle is kept for a retry and [`PlatformError::Clipboard`] is
/// returned; the caller decides whether to retry or detach.
fn stop_worker(
    worker: &mut Option<WorkerHandle>,
    commands: &CalloopSender<Command>,
    timeout: Duration,
) -> Result<(), PlatformError> {
    let finished = {
        let Some(handle) = worker.as_ref() else {
            return Ok(());
        };
        // Wake the dispatch loop; a closed channel means the worker is gone.
        let _ = commands.send(Command::Quit);
        handle.done.recv_timeout(timeout)
    };
    match finished {
        Ok(()) | Err(RecvTimeoutError::Disconnected) => {
            // The worker signalled completion (or panicked, dropping the
            // sender); the thread is at its end, so join returns promptly.
            if let Some(handle) = worker.take() {
                let _ = handle.join.join();
            }
            Ok(())
        }
        Err(RecvTimeoutError::Timeout) => Err(PlatformError::Clipboard(format!(
            "timed out after {timeout:?} stopping the wayland clipboard worker"
        ))),
    }
}

/// Entry point of the worker thread; signals completion on every exit path.
fn thread_main(
    conn: Connection,
    display: OwnedDisplayHandle,
    init_tx: MpscSender<Result<Caps, Failure>>,
    commands: Channel<Command>,
    done_tx: mpsc::Sender<()>,
) {
    run_worker(conn, display, init_tx, commands);
    // Completion signal for `stop_worker`; a send error just means the
    // receiver is gone.
    let _ = done_tx.send(());
}

/// Runs the worker loop. `display` is declared first so it drops last: the
/// display connection must outlive every Wayland object created from the
/// passed connection, including the calloop `WaylandSource` inside
/// `event_loop`. winit's `OwnedDisplayHandle` keeps the display connected
/// until its last clone drops.
fn run_worker(
    conn: Connection,
    display: OwnedDisplayHandle,
    init_tx: MpscSender<Result<Caps, Failure>>,
    commands: Channel<Command>,
) {
    let _display_guard = display;
    let (mut event_loop, mut state, caps) = match initialize(conn, commands) {
        Ok(setup) => setup,
        Err(failure) => {
            let _ = init_tx.send(Err(failure));
            return;
        }
    };
    if init_tx.send(Ok(caps)).is_err() {
        // The UI side gave up waiting; exit instead of running without a caller.
        return;
    }
    while !state.exit {
        // Finite timeout as a backstop wake-up: a missed Quit or a closed
        // command channel is noticed even when no Wayland events arrive.
        if event_loop
            .dispatch(Some(DISPATCH_TIMEOUT), &mut state)
            .is_err()
        {
            break;
        }
    }
}

/// Binds the globals on the passed connection and builds the event loop and
/// its state. The connection is the application's own, created by the caller.
/// Pointer and keyboard bindings happen later in [`SeatHandler::new_capability`]
/// once seat capabilities are dispatched.
fn initialize(
    conn: Connection,
    commands: Channel<Command>,
) -> Result<(EventLoop<'static, ClipboardState>, ClipboardState, Caps), Failure> {
    let (globals, mut event_queue) =
        registry_queue_init::<ClipboardState>(&conn).map_err(|error| {
            Failure::Failed(format!(
                "failed to initialize the wayland registry: {error}"
            ))
        })?;
    let qh = event_queue.handle();

    let data_device_manager = DataDeviceManagerState::bind(&globals, &qh).map_err(|error| {
        Failure::Unsupported(format!("{DATA_DEVICE_PROTOCOL} is not available: {error}"))
    })?;
    let primary_selection_manager = PrimarySelectionManagerState::bind(&globals, &qh).ok();
    let seat_state = SeatState::new(&globals, &qh);
    let registry_state = RegistryState::new(&globals);

    let mut seats = Vec::new();
    for seat in seat_state.seats() {
        let data_device = data_device_manager.get_data_device(&qh, &seat);
        let primary_device = primary_selection_manager
            .as_ref()
            .map(|manager| manager.get_selection_device(&qh, &seat));
        seats.push(SeatDevices {
            seat,
            data_device,
            primary_device,
            pointer: None,
            keyboard: None,
            serials: SeatSerials::default(),
        });
    }
    if seats.is_empty() {
        return Err(Failure::Unsupported(String::from(
            "the compositor did not advertise any wl_seat global, so no clipboard device can be created",
        )));
    }
    let caps = Caps {
        clipboard: true,
        primary_selection: primary_selection_manager.is_some()
            && seats.iter().any(|seat| seat.primary_device.is_some()),
    };

    let (read_result_tx, read_result_rx) = channel::<ReadFinished>();
    let mut state = ClipboardState {
        registry_state,
        seat_state,
        data_device_manager,
        primary_selection_manager,
        conn: conn.clone(),
        qh,
        seats,
        caps,
        copy_sources: Vec::new(),
        selection_sources: Vec::new(),
        pending_read: None,
        next_read_id: 0,
        read_results: read_result_tx,
        exit: false,
    };

    // Dispatch the initial burst (seat capabilities, current selection offers)
    // so the first read observes the current clipboard contents. Capability
    // events bind the worker's pointer and keyboard objects on the way.
    event_queue
        .roundtrip(&mut state)
        .map_err(|error| Failure::Failed(format!("wayland roundtrip failed: {error}")))?;

    let event_loop: EventLoop<'static, ClipboardState> = EventLoop::try_new().map_err(|error| {
        Failure::Failed(format!(
            "failed to create the clipboard event loop: {error}"
        ))
    })?;
    let loop_handle = event_loop.handle();
    WaylandSource::new(conn, event_queue)
        .insert(loop_handle.clone())
        .map_err(|error| {
            Failure::Failed(format!(
                "failed to insert the wayland event source: {error}"
            ))
        })?;
    loop_handle
        .insert_source(
            commands,
            |event, _, state: &mut ClipboardState| match event {
                ChannelEvent::Msg(command) => state.handle_command(command),
                ChannelEvent::Closed => state.exit = true,
            },
        )
        .map_err(|error| {
            Failure::Failed(format!(
                "failed to insert the clipboard command channel: {error}"
            ))
        })?;
    loop_handle
        .insert_source(read_result_rx, |event, _, state: &mut ClipboardState| {
            if let ChannelEvent::Msg(finished) = event {
                state.handle_read_finished(finished);
            }
        })
        .map_err(|error| {
            Failure::Failed(format!(
                "failed to insert the clipboard result channel: {error}"
            ))
        })?;

    Ok((event_loop, state, caps))
}

/// The worker thread's state; all Wayland objects live on this thread.
struct ClipboardState {
    registry_state: RegistryState,
    seat_state: SeatState,
    data_device_manager: DataDeviceManagerState,
    primary_selection_manager: Option<PrimarySelectionManagerState>,
    conn: Connection,
    qh: QueueHandle<ClipboardState>,
    seats: Vec<SeatDevices>,
    caps: Caps,
    copy_sources: Vec<ActiveCopy>,
    selection_sources: Vec<ActiveSelection>,
    pending_read: Option<PendingRead>,
    next_read_id: u64,
    read_results: CalloopSender<ReadFinished>,
    exit: bool,
}

impl ClipboardState {
    /// Applies one command received from the UI thread.
    fn handle_command(&mut self, command: Command) {
        match command {
            Command::Write {
                payload,
                primary,
                reply,
            } => {
                let result = self.write_payload(payload, primary);
                let _ = reply.send(result);
            }
            Command::Read {
                format,
                primary,
                reply,
            } => self.start_read(format, primary, reply),
            Command::Quit => self.exit = true,
        }
    }

    /// Creates a fresh source, sets it as the selection, and keeps it alive
    /// until the compositor cancels it.
    ///
    /// The seat and the serial are chosen together by [`select_write_target`]:
    /// the newest tracked input serial wins, and `set_selection` is issued on
    /// the same seat the serial was observed on.
    fn write_payload(&mut self, payload: Payload, primary: bool) -> Result<(), Failure> {
        self.caps.check(primary)?;
        let candidates: Vec<(bool, SeatSerials)> = self
            .seats
            .iter()
            .map(|entry| {
                let has_device = if primary {
                    entry.primary_device.is_some()
                } else {
                    true
                };
                (has_device, entry.serials)
            })
            .collect();
        let Some((index, serial)) = select_write_target(&candidates) else {
            return Err(Failure::Failed(if primary {
                String::from("no wayland seat with a primary selection device is available")
            } else {
                String::from("no wayland seat with a clipboard device is available")
            }));
        };
        if primary {
            let Some(manager) = self.primary_selection_manager.as_ref() else {
                return Err(Failure::Unsupported(format!(
                    "primary selection is not supported by this compositor ({PRIMARY_SELECTION_PROTOCOL} is not available)"
                )));
            };
            let Some(device) = self.seats[index].primary_device.as_ref() else {
                return Err(Failure::Failed(String::from(
                    "no wayland seat with a primary selection device is available",
                )));
            };
            let source =
                manager.create_selection_source(&self.qh, payload.mime_types.iter().copied());
            source.set_selection(device, serial);
            self.selection_sources
                .push(ActiveSelection { source, payload });
        } else {
            let source = self
                .data_device_manager
                .create_copy_paste_source(&self.qh, payload.mime_types.iter().copied());
            source.set_selection(&self.seats[index].data_device, serial);
            self.copy_sources.push(ActiveCopy { source, payload });
        }
        // Push the set_selection request out before acknowledging the write.
        self.conn.flush().map_err(|error| {
            Failure::Failed(format!("failed to flush the wayland selection: {error}"))
        })?;
        Ok(())
    }

    /// Starts reading the current selection; replies `Ok(None)` immediately when
    /// there is no offer or no matching MIME type, otherwise replies when the reader
    /// thread finishes the transfer.
    fn start_read(&mut self, format: Format, primary: bool, reply: MpscSender<ReadReply>) {
        if let Err(failure) = self.caps.check(primary) {
            let _ = reply.send(Err(failure));
            return;
        }
        let Some(offer) = self.current_offer(primary) else {
            let _ = reply.send(Ok(None));
            return;
        };
        let Some(mime) = offer.with_mime_types(|offered| pick_mime(format, offered)) else {
            let _ = reply.send(Ok(None));
            return;
        };
        let pipe = match offer.receive(mime) {
            Ok(pipe) => pipe,
            Err(message) => {
                let _ = reply.send(Err(Failure::Failed(message)));
                return;
            }
        };
        // Flush so the compositor forwards the receive request before the
        // reader thread starts waiting for data.
        if let Err(error) = self.conn.flush() {
            let _ = reply.send(Err(Failure::Failed(format!(
                "failed to flush the wayland receive request: {error}"
            ))));
            return;
        }
        let fd: OwnedFd = pipe.into();
        self.next_read_id = self.next_read_id.wrapping_add(1);
        let id = self.next_read_id;
        let result_tx = self.read_results.clone();
        let spawn = std::thread::Builder::new()
            .name(String::from("rui-wayland-clipboard-read"))
            .spawn(move || {
                let result = read_to_limit(std::fs::File::from(fd), format.limit());
                let _ = result_tx.send(ReadFinished { id, result });
            });
        match spawn {
            Ok(_handle) => {
                // Replaces any stale pending read: its receiver is gone or will
                // observe a send error, and its completion is ignored by id.
                self.pending_read = Some(PendingRead { id, reply });
            }
            Err(error) => {
                let _ = reply.send(Err(Failure::Failed(format!(
                    "failed to spawn the clipboard reader thread: {error}"
                ))));
            }
        }
    }

    /// Returns the current selection offer of the protocol behind `primary`.
    fn current_offer(&self, primary: bool) -> Option<Offer> {
        if primary {
            self.seats.iter().find_map(|seat| {
                seat.primary_device
                    .as_ref()
                    .and_then(|device| device.data().selection_offer())
                    .map(Offer::Primary)
            })
        } else {
            self.seats.iter().find_map(|seat| {
                seat.data_device
                    .data()
                    .selection_offer()
                    .map(Offer::Clipboard)
            })
        }
    }

    /// Completes a pending read when the reader thread reports its result.
    fn handle_read_finished(&mut self, finished: ReadFinished) {
        let matches = self
            .pending_read
            .as_ref()
            .is_some_and(|pending| pending.id == finished.id);
        if !matches {
            // Stale completion of an abandoned read.
            return;
        }
        let Some(pending) = self.pending_read.take() else {
            return;
        };
        let result = match finished.result {
            Ok(bytes) => Ok(Some(bytes)),
            Err(message) => Err(Failure::Failed(message)),
        };
        let _ = pending.reply.send(result);
    }

    /// Returns the seat entry that owns `pointer`.
    fn seat_entry_by_pointer(&mut self, pointer: &WlPointer) -> Option<&mut SeatDevices> {
        self.seats
            .iter_mut()
            .find(|entry| entry.pointer.as_ref() == Some(pointer))
    }

    /// Returns the seat entry for `seat`.
    fn seat_entry_by_seat(&mut self, seat: &WlSeat) -> Option<&mut SeatDevices> {
        self.seats.iter_mut().find(|entry| &entry.seat == seat)
    }

    /// Records the serial of a drag-and-drop offer on the seat that owns
    /// `device`.
    fn observe_drag_serial(&mut self, device: &WlDataDevice) {
        let Some(index) = self
            .seats
            .iter()
            .position(|entry| entry.data_device.inner() == device)
        else {
            return;
        };
        let serial = self.seats[index]
            .data_device
            .data()
            .drag_offer()
            .map(|offer| offer.serial);
        if let Some(serial) = serial {
            self.seats[index].serials.observe_dnd(serial);
        }
    }
}

impl DataDeviceHandler for ClipboardState {
    fn enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        data_device: &WlDataDevice,
        _x: f64,
        _y: f64,
        _surface: &WlSurface,
    ) {
        self.observe_drag_serial(data_device);
    }

    fn leave(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _data_device: &WlDataDevice) {}

    fn motion(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _data_device: &WlDataDevice,
        _x: f64,
        _y: f64,
    ) {
    }

    fn selection(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _data_device: &WlDataDevice,
    ) {
        // Reads poll `selection_offer()` on demand; a NULL selection does not
        // invoke this handler, so there is nothing to react to here.
    }

    fn drop_performed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        data_device: &WlDataDevice,
    ) {
        self.observe_drag_serial(data_device);
    }
}

impl DataOfferHandler for ClipboardState {
    fn source_actions(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _offer: &mut DragOffer,
        _actions: DndAction,
    ) {
    }

    fn selected_action(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _offer: &mut DragOffer,
        _actions: DndAction,
    ) {
    }
}

impl DataSourceHandler for ClipboardState {
    fn accept_mime(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _source: &WlDataSource,
        _mime: Option<String>,
    ) {
    }

    fn send_request(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        source: &WlDataSource,
        mime: String,
        fd: WritePipe,
    ) {
        let bytes = self
            .copy_sources
            .iter()
            .find(|active| active.source.inner() == source)
            .and_then(|active| active.payload.serve(&mime));
        spawn_writer(fd, bytes);
    }

    fn cancelled(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, source: &WlDataSource) {
        self.copy_sources
            .retain(|active| active.source.inner() != source);
    }

    fn dnd_dropped(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _source: &WlDataSource) {
    }

    fn dnd_finished(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _source: &WlDataSource,
    ) {
    }

    fn action(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _source: &WlDataSource,
        _action: DndAction,
    ) {
    }
}

impl PrimarySelectionDeviceHandler for ClipboardState {
    fn selection(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _device: &ZwpPrimarySelectionDeviceV1,
    ) {
        // Reads poll `selection_offer()` on demand.
    }
}

impl PrimarySelectionSourceHandler for ClipboardState {
    fn send_request(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        source: &ZwpPrimarySelectionSourceV1,
        mime: String,
        write_pipe: WritePipe,
    ) {
        let bytes = self
            .selection_sources
            .iter()
            .find(|active| active.source.inner() == source)
            .and_then(|active| active.payload.serve(&mime));
        spawn_writer(write_pipe, bytes);
    }

    fn cancelled(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        source: &ZwpPrimarySelectionSourceV1,
    ) {
        self.selection_sources
            .retain(|active| active.source.inner() != source);
    }
}

impl PointerHandler for ClipboardState {
    fn pointer_frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        pointer: &WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            match &event.kind {
                PointerEventKind::Enter { serial } => {
                    if let Some(entry) = self.seat_entry_by_pointer(pointer) {
                        entry.serials.observe_pointer_enter(*serial);
                    }
                }
                PointerEventKind::Press { serial, .. } => {
                    if let Some(entry) = self.seat_entry_by_pointer(pointer) {
                        entry.serials.observe_pointer_press(*serial);
                    }
                }
                _ => {}
            }
        }
    }
}

/// Raw `wl_keyboard` dispatch without the xkbcommon feature: only serials are
/// tracked, so the keymap fd is closed unread and key events are never
/// interpreted.
impl Dispatch<WlKeyboard, KeyboardSeatData> for ClipboardState {
    fn event(
        state: &mut ClipboardState,
        _keyboard: &WlKeyboard,
        event: WlKeyboardEvent,
        data: &KeyboardSeatData,
        _conn: &Connection,
        _qh: &QueueHandle<ClipboardState>,
    ) {
        match event {
            WlKeyboardEvent::Enter { serial, .. } => {
                if let Some(entry) = state.seat_entry_by_seat(&data.seat) {
                    entry.serials.observe_keyboard_enter(serial);
                }
            }
            WlKeyboardEvent::Key { serial, .. } => {
                if let Some(entry) = state.seat_entry_by_seat(&data.seat) {
                    entry.serials.observe_keyboard_key(serial);
                }
            }
            // Close the keymap fd unread; this backend never interprets keymaps.
            WlKeyboardEvent::Keymap { fd, .. } => drop(fd),
            _ => {}
        }
    }
}

impl SeatHandler for ClipboardState {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _conn: &Connection, qh: &QueueHandle<Self>, seat: WlSeat) {
        let data_device = self.data_device_manager.get_data_device(qh, &seat);
        let primary_device = self
            .primary_selection_manager
            .as_ref()
            .map(|manager| manager.get_selection_device(qh, &seat));
        self.seats.push(SeatDevices {
            seat,
            data_device,
            primary_device,
            pointer: None,
            keyboard: None,
            serials: SeatSerials::default(),
        });
    }

    /// Binds the worker's own pointer and keyboard objects as soon as a seat
    /// advertises the capability. Initial capabilities arrive with the first
    /// capabilities event during the setup roundtrip; later ones arrive on
    /// hotplug.
    fn new_capability(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        seat: WlSeat,
        capability: Capability,
    ) {
        match capability {
            Capability::Pointer => {
                let needs_bind = self
                    .seats
                    .iter()
                    .find(|entry| entry.seat == seat)
                    .is_some_and(|entry| entry.pointer.is_none());
                if needs_bind {
                    let pointer = self.seat_state.get_pointer(qh, &seat).ok();
                    if let Some(entry) = self.seat_entry_by_seat(&seat) {
                        entry.pointer = pointer;
                    }
                }
            }
            Capability::Keyboard => {
                let needs_bind = self
                    .seats
                    .iter()
                    .find(|entry| entry.seat == seat)
                    .is_some_and(|entry| entry.keyboard.is_none());
                if needs_bind {
                    let keyboard = seat.get_keyboard(qh, KeyboardSeatData { seat: seat.clone() });
                    if let Some(entry) = self.seat_entry_by_seat(&seat) {
                        entry.keyboard = Some(keyboard);
                    }
                }
            }
            _ => {}
        }
    }

    fn remove_capability(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        seat: WlSeat,
        capability: Capability,
    ) {
        if let Some(entry) = self.seat_entry_by_seat(&seat) {
            match capability {
                Capability::Pointer => entry.pointer = None,
                Capability::Keyboard => entry.keyboard = None,
                _ => {}
            }
        }
    }

    fn remove_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, seat: WlSeat) {
        self.seats.retain(|entry| entry.seat != seat);
    }
}

impl ProvidesRegistryState for ClipboardState {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }

    registry_handlers![SeatState];
}

/// Writes a selection on a transfer thread so a full pipe cannot stall dispatch.
fn spawn_writer(mut pipe: WritePipe, bytes: Option<Arc<[u8]>>) {
    let spawn = std::thread::Builder::new()
        .name(String::from("rui-wayland-clipboard-write"))
        .spawn(move || {
            if let Some(bytes) = bytes {
                // The receiver may have gone away; closing the pipe still sends EOF.
                let _ = pipe.write_all(&bytes);
            }
        });
    // Detach on success. On failure the closure and its pipe are dropped here.
    drop(spawn);
}

/// Drains a receive pipe to EOF on a reader thread. A transfer beyond `limit`
/// fails; closing the pipe then stops the sender.
fn read_to_limit(source: impl Read, limit: Option<u64>) -> Result<Vec<u8>, String> {
    let limit = limit.unwrap_or(u64::MAX);
    let mut bytes = Vec::new();
    source
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| format!("failed to read clipboard data: {error}"))?;
    if bytes.len() as u64 > limit {
        return Err(format!("clipboard data exceeds {limit} bytes"));
    }
    Ok(bytes)
}

delegate_registry!(ClipboardState);
delegate_seat!(ClipboardState);
delegate_pointer!(ClipboardState);
delegate_data_device!(ClipboardState);
delegate_primary_selection!(ClipboardState);

#[cfg(test)]
mod tests {
    use super::*;

    fn offered(mimes: &[&str]) -> Vec<String> {
        mimes.iter().map(|mime| (*mime).to_owned()).collect()
    }

    /// Builds `SeatSerials` with only `keyboard_key` set, for candidate lists.
    fn key_serial(serial: u32) -> SeatSerials {
        SeatSerials {
            keyboard_key: Some(serial),
            ..SeatSerials::default()
        }
    }

    #[test]
    fn worker_inputs_are_send() {
        fn assert_send<T: Send>() {}
        assert_send::<OwnedDisplayHandle>();
        assert_send::<Connection>();
    }

    #[test]
    fn pick_text_mime_returns_none_without_offer() {
        assert_eq!(pick_mime(Format::Text, &[]), None);
    }

    #[test]
    fn pick_text_mime_returns_none_for_non_text() {
        assert_eq!(
            pick_mime(Format::Text, &offered(&["image/png", "application/x-foo"])),
            None
        );
    }

    #[test]
    fn pick_text_mime_matches_case_insensitively() {
        assert_eq!(
            pick_mime(Format::Text, &offered(&["TEXT/PLAIN;CHARSET=UTF-8"])),
            Some(String::from("TEXT/PLAIN;CHARSET=UTF-8"))
        );
    }

    #[test]
    fn pick_text_mime_prefers_utf8_over_legacy_types() {
        assert_eq!(
            pick_mime(
                Format::Text,
                &offered(&["STRING", "text/plain;charset=utf-8"])
            ),
            Some(String::from("text/plain;charset=utf-8"))
        );
    }

    #[test]
    fn pick_text_mime_accepts_utf8_string() {
        assert_eq!(
            pick_mime(Format::Text, &offered(&["UTF8_STRING"])),
            Some(String::from("UTF8_STRING"))
        );
    }

    #[test]
    fn payloads_serve_their_own_types_only() {
        let text = Payload::text("hi");
        for mime in ["text/plain", "Text/Plain;Charset=UTF-8", "UTF8_STRING"] {
            assert_eq!(text.serve(mime).as_deref(), Some(b"hi".as_slice()));
        }
        assert_eq!(text.serve("image/png"), None);
        assert_eq!(text.serve("text/html"), None);
        let image = Payload::png(vec![1]);
        assert_eq!(image.serve("image/png").as_deref(), Some([1].as_slice()));
        assert_eq!(image.serve("text/plain"), None);
    }

    #[test]
    fn pick_mime_separates_images_and_files() {
        let offer = offered(&["text/plain", "text/uri-list", "Image/PNG", "image/jpeg"]);
        assert_eq!(
            pick_mime(Format::Image, &offer).as_deref(),
            Some("Image/PNG")
        );
        assert_eq!(
            pick_mime(Format::Files, &offer).as_deref(),
            Some("text/uri-list")
        );
        assert_eq!(pick_mime(Format::Image, &offered(&["image/jpeg"])), None);
    }

    #[test]
    fn transfers_stop_at_their_limit() {
        assert_eq!(read_to_limit([1, 2].as_slice(), Some(2)), Ok(vec![1, 2]));
        assert!(read_to_limit([1, 2, 3].as_slice(), Some(2)).is_err());
        assert_eq!(read_to_limit([1, 2].as_slice(), None), Ok(vec![1, 2]));
        assert!(read_to_limit(std::io::repeat(0), Some(1024)).is_err());
    }

    #[test]
    fn bytes_to_text_maps_empty_to_none() {
        assert_eq!(bytes_to_text(&[]), None);
    }

    #[test]
    fn bytes_to_text_decodes_utf8() {
        let text = "hello π";
        assert_eq!(bytes_to_text(text.as_bytes()), Some(text.to_owned()));
    }

    #[test]
    fn bytes_to_text_replaces_invalid_utf8() {
        assert_eq!(
            bytes_to_text(&[0x66, 0xFF, 0x6F]),
            Some(String::from("f\u{FFFD}o"))
        );
    }

    #[test]
    fn caps_check_accepts_available_protocols() {
        let caps = Caps {
            clipboard: true,
            primary_selection: true,
        };
        assert_eq!(caps.check(false), Ok(()));
        assert_eq!(caps.check(true), Ok(()));
    }

    #[test]
    fn caps_check_rejects_missing_primary_selection() {
        let caps = Caps {
            clipboard: true,
            primary_selection: false,
        };
        assert_eq!(caps.check(false), Ok(()));
        match caps.check(true) {
            Err(Failure::Unsupported(message)) => {
                assert!(message.contains(PRIMARY_SELECTION_PROTOCOL));
            }
            other => panic!("expected Unsupported, got {other:?}"),
        }
    }

    #[test]
    fn caps_check_rejects_missing_clipboard() {
        let caps = Caps {
            clipboard: false,
            primary_selection: true,
        };
        match caps.check(false) {
            Err(Failure::Unsupported(message)) => {
                assert!(message.contains(DATA_DEVICE_PROTOCOL));
            }
            other => panic!("expected Unsupported, got {other:?}"),
        }
        assert_eq!(caps.check(true), Ok(()));
    }

    #[test]
    fn failure_maps_to_platform_error() {
        assert_eq!(
            Failure::Unsupported(String::from("no protocol")).into_platform_error(),
            PlatformError::Unsupported(String::from("no protocol"))
        );
        assert_eq!(
            Failure::Failed(String::from("io")).into_platform_error(),
            PlatformError::Clipboard(String::from("io"))
        );
    }

    #[test]
    fn serial_tracker_defaults_to_zero() {
        assert_eq!(SerialTracker::default().get(), 0);
    }

    #[test]
    fn serial_tracker_keeps_the_newest_serial() {
        let mut tracker = SerialTracker::default();
        tracker.observe(5);
        assert_eq!(tracker.get(), 5);
        tracker.observe(3);
        assert_eq!(tracker.get(), 5);
        tracker.observe(9);
        assert_eq!(tracker.get(), 9);
        tracker.observe(9);
        assert_eq!(tracker.get(), 9);
    }

    #[test]
    fn serial_tracker_handles_wrapping() {
        let mut tracker = SerialTracker::default();
        tracker.observe(u32::MAX - 1);
        assert_eq!(tracker.get(), u32::MAX - 1);
        tracker.observe(u32::MAX);
        assert_eq!(tracker.get(), u32::MAX);
        // After wrap-around, 0 is newer than u32::MAX.
        tracker.observe(0);
        assert_eq!(tracker.get(), 0);
        tracker.observe(5);
        assert_eq!(tracker.get(), 5);
    }

    #[test]
    fn is_newer_serial_compares_with_wrapping() {
        assert!(is_newer_serial(5, 3));
        assert!(!is_newer_serial(3, 5));
        assert!(!is_newer_serial(5, 5));
        assert!(is_newer_serial(0, u32::MAX));
        assert!(!is_newer_serial(u32::MAX, 0));
    }

    #[test]
    fn seat_serials_default_to_zero() {
        let serials = SeatSerials::default();
        assert_eq!(serials.newest(), None);
        assert_eq!(serials.get(), 0);
    }

    #[test]
    fn seat_serials_keep_the_last_serial_per_kind() {
        let mut serials = SeatSerials::default();
        serials.observe_pointer_enter(5);
        serials.observe_pointer_enter(3);
        assert_eq!(serials.pointer_enter, Some(3));
        serials.observe_keyboard_key(7);
        serials.observe_keyboard_key(2);
        assert_eq!(serials.keyboard_key, Some(2));
    }

    #[test]
    fn seat_serials_pick_the_newest_across_kinds() {
        let mut serials = SeatSerials::default();
        serials.observe_pointer_enter(90);
        serials.observe_keyboard_key(100);
        assert_eq!(serials.newest(), Some(100));
        assert_eq!(serials.get(), 100);
        serials.observe_pointer_press(150);
        assert_eq!(serials.newest(), Some(150));
    }

    #[test]
    fn seat_serials_include_dnd_serials() {
        let mut serials = SeatSerials::default();
        serials.observe_dnd(7);
        assert_eq!(serials.newest(), Some(7));
        assert_eq!(serials.get(), 7);
    }

    #[test]
    fn seat_serials_handle_wrapping() {
        let mut serials = SeatSerials::default();
        serials.observe_keyboard_key(u32::MAX);
        serials.observe_pointer_enter(0);
        // After wrap-around, 0 is newer than u32::MAX.
        assert_eq!(serials.newest(), Some(0));
    }

    #[test]
    fn select_write_target_returns_none_without_candidates() {
        assert_eq!(select_write_target(&[]), None);
        assert_eq!(
            select_write_target(&[(false, SeatSerials::default())]),
            None
        );
    }

    #[test]
    fn select_write_target_skips_seats_without_the_device() {
        let candidates = [(false, key_serial(99)), (true, key_serial(5))];
        assert_eq!(select_write_target(&candidates), Some((1, 5)));
    }

    #[test]
    fn select_write_target_falls_back_to_serial_zero() {
        let candidates = [(true, SeatSerials::default())];
        assert_eq!(select_write_target(&candidates), Some((0, 0)));
    }

    #[test]
    fn select_write_target_picks_the_seat_with_the_newest_serial() {
        let candidates = [(true, key_serial(5)), (true, key_serial(9))];
        assert_eq!(select_write_target(&candidates), Some((1, 9)));
    }

    #[test]
    fn select_write_target_prefers_an_observed_seat_over_an_unobserved_one() {
        let candidates = [(true, SeatSerials::default()), (true, key_serial(5))];
        assert_eq!(select_write_target(&candidates), Some((1, 5)));
        let candidates = [(true, key_serial(5)), (true, SeatSerials::default())];
        assert_eq!(select_write_target(&candidates), Some((0, 5)));
    }

    #[test]
    fn select_write_target_handles_wrapping() {
        let candidates = [(true, key_serial(u32::MAX)), (true, key_serial(0))];
        assert_eq!(select_write_target(&candidates), Some((1, 0)));
    }

    #[test]
    fn select_write_target_keeps_the_first_seat_on_a_tie() {
        let candidates = [(true, key_serial(5)), (true, key_serial(5))];
        assert_eq!(select_write_target(&candidates), Some((0, 5)));
    }
}
