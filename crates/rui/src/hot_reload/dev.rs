//! Dev-server transport for `cargo rui dev` (feature `hot-reload`).
//!
//! The listener is active only when the `hot-reload` feature is compiled in
//! and both environment variables are set: [`dev::ENV_ADDR`] holds the loopback
//! address `127.0.0.1:<port>` the listener binds, and [`dev::ENV_TOKEN`] holds the
//! per-session token `cargo rui dev` generated. The token never appears in
//! log output. Without the feature or the variables, nothing is bound and
//! [`dev::DevListener::from_env`] returns `None`.
//!
//! `cargo rui dev` watches the package sources, keeps the build-time baseline
//! of every file, and sends the baseline together with the edited source over
//! the connection. The diff runs inside the app through
//! [`patches_for`], so the wire carries source text only
//! and no patch type has to be serialized. Received updates wait in a queue;
//! [`dev::DevListener::poll`] drains it on the UI thread between frames, applies
//! the patches to the tree (which marks nodes dirty and requests a frame), and
//! the next redraw shows the result. The tree is never touched from the
//! connection threads.
//!
//! # Wire protocol
//!
//! Each frame is a `u32` big-endian payload length followed by the payload
//! (at most 16 MiB). The first frame from the client is the token as raw
//! bytes; the app answers with one status byte (`0` accepted, `1` denied,
//! then the connection closes). Every later client frame is an update:
//! command byte `1`, then `u32` length + file name, `u32` length + baseline
//! source, `u32` length + current source. The file name is relative to the
//! workspace root with `/` separators, matching `file!()` in the build. The
//! app answers each update with one status frame: `0` unchanged, `1` patched
//! followed by a `u32` patch count, `2` rebuild required followed by a
//! `u32` length + reason, `3` syntax error followed by a `u32` length +
//! message.
//!
//! # Example
//!
//! ```rust
//! use rui::hot_reload::dev::DevListener;
//! use rui::UiTree;
//!
//! let listener = DevListener::new("127.0.0.1:41782", "0123456789abcdef0123456789abcdef");
//! let mut tree = UiTree::new();
//! // A listener that was never started has no pending updates.
//! assert!(listener.poll(&mut tree).is_empty());
//! ```

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::Waker;
use std::thread;

use rui_core::hot_patch::{HotApplyReport, HotChildAddress, HotChildList, HotLocation, HotPatch};
use rui_core::tree::UiTree;

use super::{HotUpdate, patches_for};

/// Environment variable with the loopback address the dev listener binds.
///
/// # Example
///
/// ```rust
/// use rui::hot_reload::dev::ENV_ADDR;
///
/// assert_eq!(ENV_ADDR, "RUI_HOT_RELOAD_ADDR");
/// ```
pub const ENV_ADDR: &str = "RUI_HOT_RELOAD_ADDR";

/// Environment variable with the per-session token of the dev listener.
///
/// # Example
///
/// ```rust
/// use rui::hot_reload::dev::ENV_TOKEN;
///
/// assert_eq!(ENV_TOKEN, "RUI_HOT_RELOAD_TOKEN");
/// ```
pub const ENV_TOKEN: &str = "RUI_HOT_RELOAD_TOKEN";

/// Minimum accepted token length in bytes, mirroring the inspect server.
const MIN_TOKEN_LEN: usize = 16;

/// Largest accepted frame payload in bytes.
const MAX_FRAME_LEN: usize = 16 * 1024 * 1024;

/// Update command byte in a client frame.
const COMMAND_UPDATE: u8 = 1;

/// Auth answer: token accepted.
const AUTH_OK: u8 = 0;
/// Auth answer: token denied; the connection closes right after.
const AUTH_DENIED: u8 = 1;

/// Update answer: the sources are formally equal.
const STATUS_UNCHANGED: u8 = 0;
/// Update answer: patches follow as a `u32` count.
const STATUS_PATCHED: u8 = 1;
/// Update answer: rebuild required; a length-prefixed reason follows.
const STATUS_REBUILD: u8 = 2;
/// Update answer: syntax error; a length-prefixed message follows.
const STATUS_SYNTAX: u8 = 3;

/// One received update waiting for the UI thread.
struct QueuedUpdate {
    file: String,
    update: HotUpdate,
}

struct Inner {
    addr: String,
    token: String,
    queue: Mutex<Vec<QueuedUpdate>>,
    waker: Mutex<Option<Waker>>,
    local_addr: Mutex<Option<std::net::SocketAddr>>,
    shutdown: AtomicBool,
}

impl Inner {
    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// A dev-server listener that receives source updates from `cargo rui dev`.
///
/// Cloning a listener shares the same queue and shutdown state. The listener
/// binds only in [`start`](Self::start); [`new`](Self::new) and
/// [`from_env`](Self::from_env) never touch the network.
///
/// # Example
///
/// ```rust
/// use rui::hot_reload::dev::DevListener;
///
/// let listener = DevListener::new("127.0.0.1:41782", "0123456789abcdef0123456789abcdef");
/// let clone = listener.clone();
/// assert!(clone.poll(&mut rui::UiTree::new()).is_empty());
/// ```
#[derive(Clone)]
pub struct DevListener {
    inner: Arc<Inner>,
}

impl DevListener {
    /// Creates a listener for `addr` (`127.0.0.1:<port>`) and `token` without
    /// binding yet.
    ///
    /// The token should come from operating-system randomness; [`start`](Self::start)
    /// rejects tokens shorter than 16 bytes.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::hot_reload::dev::DevListener;
    ///
    /// let listener = DevListener::new("127.0.0.1:41782", "0123456789abcdef0123456789abcdef");
    /// let _ = listener;
    /// ```
    pub fn new(addr: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            inner: Arc::new(Inner {
                addr: addr.into(),
                token: token.into(),
                queue: Mutex::new(Vec::new()),
                waker: Mutex::new(None),
                local_addr: Mutex::new(None),
                shutdown: AtomicBool::new(false),
            }),
        }
    }

    /// Creates a listener from [`ENV_ADDR`] and [`ENV_TOKEN`], or returns
    /// `None` when either variable is unset or empty.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui::hot_reload::dev::DevListener;
    ///
    /// // Reads the process environment; the example does not run because doc
    /// // tests cannot set environment variables (std::env::set_var is unsafe
    /// // in Edition 2024).
    /// let listener = DevListener::from_env();
    /// ```
    pub fn from_env() -> Option<Self> {
        let addr = std::env::var(ENV_ADDR)
            .ok()
            .filter(|value| !value.is_empty())?;
        let token = std::env::var(ENV_TOKEN)
            .ok()
            .filter(|value| !value.is_empty())?;
        Some(Self::new(addr, token))
    }

    /// Binds the configured address and spawns the accept thread.
    ///
    /// Every accepted connection must authenticate with the token in its first
    /// frame; each connection is then served on its own thread. Received
    /// updates are queued and `waker` is woken so the event loop schedules a
    /// wakeup, where [`poll`](Self::poll) applies them on the UI thread.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use rui::hot_reload::dev::DevListener;
    ///
    /// // Binds a socket and spawns threads; the example does not run in doc
    /// // tests.
    /// let listener = DevListener::new("127.0.0.1:41782", "0123456789abcdef0123456789abcdef");
    /// listener
    ///     .start(std::task::Waker::noop().clone())
    ///     .expect("bind dev listener");
    /// ```
    pub fn start(&self, waker: Waker) -> std::io::Result<()> {
        if self.inner.token.len() < MIN_TOKEN_LEN {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("dev listener token shorter than {MIN_TOKEN_LEN} bytes"),
            ));
        }
        if self.inner.shutdown.load(Ordering::SeqCst) {
            return Err(std::io::Error::other("dev listener was shut down"));
        }
        let listener = TcpListener::bind(&self.inner.addr)?;
        *Inner::lock(&self.inner.local_addr) = listener.local_addr().ok();
        *Inner::lock(&self.inner.waker) = Some(waker);
        let inner = Arc::clone(&self.inner);
        thread::spawn(move || accept_loop(inner, listener));
        Ok(())
    }

    /// Drains queued updates and applies them to `tree` on the calling (UI)
    /// thread.
    ///
    /// Patch file names are resolved against the source locations compiled
    /// into the tree first, so a `/`-separated name from the dev server also
    /// matches the `\\`-separated `file!()` form on Windows. Each update
    /// replaces the recorded overrides of its file: overrides of a file whose
    /// source returned to the build baseline are reverted, so the tree shows
    /// the baseline state again without a restart. Each applied update logs a
    /// one-line summary to stderr; the non-empty reports are returned for
    /// tests and embedders.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::hot_reload::dev::DevListener;
    /// use rui::UiTree;
    ///
    /// let listener = DevListener::new("127.0.0.1:41782", "0123456789abcdef0123456789abcdef");
    /// let mut tree = UiTree::new();
    /// assert!(listener.poll(&mut tree).is_empty());
    /// ```
    pub fn poll(&self, tree: &mut UiTree) -> Vec<HotApplyReport> {
        let updates: Vec<QueuedUpdate> = {
            let mut queue = Inner::lock(&self.inner.queue);
            queue.drain(..).collect()
        };
        if updates.is_empty() {
            return Vec::new();
        }
        let known = known_files(tree);
        let mut reports = Vec::new();
        for queued in updates {
            let file = known
                .get(&normalize_separators(&queued.file))
                .cloned()
                .unwrap_or_else(|| queued.file.clone());
            let mut patches = queued.update.patches().to_vec();
            for patch in &mut patches {
                resolve_patch_files(patch, &known);
            }
            let report = tree.replace_hot_overrides_for_file(&file, patches);
            if !report.is_empty() {
                eprintln!(
                    "rust-ui: hot reload {}: {} applied, {} without target, {} unsupported",
                    file,
                    report.applied().len(),
                    report.no_targets().len(),
                    report.unsupported().len(),
                );
                reports.push(report);
            }
        }
        reports
    }

    /// Stops the accept loop and refuses further connections.
    ///
    /// Connections that are already served run until the client disconnects.
    /// Calling `shutdown` on a listener that was never started is a no-op.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::hot_reload::dev::DevListener;
    ///
    /// let listener = DevListener::new("127.0.0.1:41782", "0123456789abcdef0123456789abcdef");
    /// listener.shutdown();
    /// ```
    pub fn shutdown(&self) {
        self.inner.shutdown.store(true, Ordering::SeqCst);
        // Unblock a pending accept by connecting to ourselves.
        if let Some(addr) = *Inner::lock(&self.inner.local_addr) {
            let _ = TcpStream::connect(addr);
        }
    }
}

fn accept_loop(inner: Arc<Inner>, listener: TcpListener) {
    for stream in listener.incoming() {
        if inner.shutdown.load(Ordering::SeqCst) {
            return;
        }
        match stream {
            Ok(stream) => {
                let inner = Arc::clone(&inner);
                thread::spawn(move || serve_connection(inner, stream));
            }
            Err(_) => {
                if inner.shutdown.load(Ordering::SeqCst) {
                    return;
                }
            }
        }
    }
}

fn serve_connection(inner: Arc<Inner>, mut stream: TcpStream) {
    let Ok(auth) = read_frame(&mut stream) else {
        return;
    };
    if !constant_time_eq(&auth, inner.token.as_bytes()) {
        let _ = stream.write_all(&frame(&[AUTH_DENIED]));
        return;
    }
    if stream.write_all(&frame(&[AUTH_OK])).is_err() {
        return;
    }
    loop {
        if inner.shutdown.load(Ordering::SeqCst) {
            return;
        }
        let Ok(payload) = read_frame(&mut stream) else {
            return;
        };
        let Some((file, baseline, current)) = parse_update(&payload) else {
            return;
        };
        let update = patches_for(&file, &baseline, &current);
        let answer = status_frame(&update);
        // Unchanged updates are queued too: when a file returns to its build
        // baseline the diff is empty, and the UI thread must still drop the
        // file's recorded overrides. Only syntax errors keep the last state.
        if !matches!(update, HotUpdate::SyntaxError { .. }) {
            Inner::lock(&inner.queue).push(QueuedUpdate { file, update });
            if let Some(waker) = Inner::lock(&inner.waker).as_ref() {
                waker.wake_by_ref();
            }
        }
        if stream.write_all(&answer).is_err() {
            return;
        }
    }
}

/// Reads one length-prefixed frame; EOF and oversized frames are errors.
fn read_frame(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut header = [0_u8; 4];
    stream.read_exact(&mut header)?;
    let len = u32::from_be_bytes(header) as usize;
    if len > MAX_FRAME_LEN {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "dev frame above the size limit",
        ));
    }
    let mut payload = vec![0_u8; len];
    stream.read_exact(&mut payload)?;
    Ok(payload)
}

/// Wraps a payload in a length-prefixed frame.
fn frame(payload: &[u8]) -> Vec<u8> {
    let mut framed = Vec::with_capacity(4 + payload.len());
    framed.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    framed.extend_from_slice(payload);
    framed
}

/// Parses an update frame into file name, baseline, and current source.
fn parse_update(payload: &[u8]) -> Option<(String, String, String)> {
    let (command, rest) = payload.split_first()?;
    if *command != COMMAND_UPDATE {
        return None;
    }
    let (file, rest) = take_str(rest)?;
    let (baseline, rest) = take_str(rest)?;
    let (current, rest) = take_str(rest)?;
    if !rest.is_empty() {
        return None;
    }
    Some((file, baseline, current))
}

/// Takes a `u32` length-prefixed UTF-8 string from the front of `rest`.
fn take_str(rest: &[u8]) -> Option<(String, &[u8])> {
    let (len_bytes, rest) = rest.split_at_checked(4)?;
    let len = u32::from_be_bytes(len_bytes.try_into().ok()?) as usize;
    let (bytes, rest) = rest.split_at_checked(len)?;
    let text = std::str::from_utf8(bytes).ok()?;
    Some((text.to_string(), rest))
}

/// Builds the status answer for one computed update.
fn status_frame(update: &HotUpdate) -> Vec<u8> {
    match update {
        HotUpdate::Unchanged => frame(&[STATUS_UNCHANGED]),
        HotUpdate::Patches(patches) => {
            let mut payload = vec![STATUS_PATCHED];
            payload.extend_from_slice(&(patches.len() as u32).to_be_bytes());
            frame(&payload)
        }
        HotUpdate::RebuildRequired { reason, .. } => {
            frame(&length_prefixed(STATUS_REBUILD, reason))
        }
        HotUpdate::SyntaxError { message, .. } => frame(&length_prefixed(STATUS_SYNTAX, message)),
    }
}

fn length_prefixed(status: u8, text: &str) -> Vec<u8> {
    let mut payload = vec![status];
    payload.extend_from_slice(&(text.len() as u32).to_be_bytes());
    payload.extend_from_slice(text.as_bytes());
    payload
}

/// Compares two byte slices without short-circuiting on the first mismatch.
fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let max_len = left.len().max(right.len());
    let mut diff = u8::from(left.len() != right.len());
    for index in 0..max_len {
        let a = left.get(index).copied().unwrap_or(0);
        let b = right.get(index).copied().unwrap_or(0);
        diff |= a ^ b;
    }
    diff == 0
}

/// Maps separator-normalized file names to the exact `file!()` form compiled
/// into the tree.
fn known_files(tree: &UiTree) -> HashMap<String, String> {
    let mut known = HashMap::new();
    for node in tree.nodes() {
        if let Some(location) = node.source_location() {
            known
                .entry(normalize_separators(location.file))
                .or_insert_with(|| location.file.to_string());
        }
    }
    known
}

fn normalize_separators(file: &str) -> String {
    file.replace('\\', "/")
}

/// Rewrites one patch location to the exact compiled file name when the tree
/// knows the file under separator normalization.
fn resolve_location(location: &mut HotLocation, known: &HashMap<String, String>) {
    let key = normalize_separators(&location.file);
    if let Some(original) = known.get(&key) {
        location.file = Cow::Owned(original.clone());
    }
}

fn resolve_child_list(list: &mut HotChildList, known: &HashMap<String, String>) {
    match &mut list.parent {
        rui_core::hot_patch::HotParent::Element { location }
        | rui_core::hot_patch::HotParent::Template { location } => {
            resolve_location(location, known);
        }
    }
}

fn resolve_child_address(address: &mut HotChildAddress, known: &HashMap<String, String>) {
    resolve_child_list(&mut address.parent, known);
}

/// Rewrites every location of one patch to the compiled file name form.
fn resolve_patch_files(patch: &mut HotPatch, known: &HashMap<String, String>) {
    match patch {
        HotPatch::Class { target, .. }
        | HotPatch::ConditionalClass { target, .. }
        | HotPatch::Attribute { target, .. } => resolve_location(target, known),
        HotPatch::Text { target, .. } | HotPatch::RemoveSubtree { target } => {
            resolve_child_address(target, known);
        }
        HotPatch::InsertSubtree { parent, .. } | HotPatch::MoveSubtree { parent, .. } => {
            resolve_child_list(parent, known);
        }
        HotPatch::ClassText { invocation, .. } => resolve_location(invocation, known),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        let payload = b"hello";
        let framed = frame(payload);
        assert_eq!(&framed[..4], &(5_u32.to_be_bytes()));
        assert_eq!(&framed[4..], payload);
    }

    #[test]
    fn update_frames_parse() {
        let mut payload = vec![COMMAND_UPDATE];
        for part in ["src/app.rs", "fn a() {}", "fn b() {}"] {
            payload.extend_from_slice(&(part.len() as u32).to_be_bytes());
            payload.extend_from_slice(part.as_bytes());
        }
        let (file, baseline, current) = parse_update(&payload).expect("update parses");
        assert_eq!(file, "src/app.rs");
        assert_eq!(baseline, "fn a() {}");
        assert_eq!(current, "fn b() {}");
        assert!(parse_update(&payload[..payload.len() - 1]).is_none());
        assert!(parse_update(&[9, 0, 0, 0, 0]).is_none());
    }

    #[test]
    fn status_frames_encode_all_outcomes() {
        assert_eq!(
            status_frame(&HotUpdate::Unchanged),
            frame(&[STATUS_UNCHANGED])
        );
        let patched = status_frame(&HotUpdate::Patches(Vec::new()));
        assert_eq!(patched[4], STATUS_PATCHED);
        let rebuild = status_frame(&HotUpdate::RebuildRequired {
            reason: String::from("structure changed"),
            location: HotLocation::new("src/app.rs", 1, 1),
            patches: Vec::new(),
        });
        assert_eq!(rebuild[4], STATUS_REBUILD);
        assert!(String::from_utf8_lossy(&rebuild).contains("structure changed"));
        let syntax = status_frame(&HotUpdate::SyntaxError {
            message: String::from("unexpected token"),
            location: None,
        });
        assert_eq!(syntax[4], STATUS_SYNTAX);
    }

    #[test]
    fn constant_time_comparison_checks_length_and_content() {
        assert!(constant_time_eq(b"token", b"token"));
        assert!(!constant_time_eq(b"token", b"tokeN"));
        assert!(!constant_time_eq(b"token", b"token-longer"));
        assert!(!constant_time_eq(&[0_u8; 1], &[0_u8; 257]));
    }

    #[test]
    fn short_tokens_are_rejected_at_start() {
        let listener = DevListener::new("127.0.0.1:0", "short");
        let error = listener
            .start(std::task::Waker::noop().clone())
            .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    }

    #[test]
    fn patch_files_resolve_against_compiled_locations() {
        let mut tree = UiTree::new();
        tree.mount_view(
            rui_core::view::div().source_location(rui_core::view::SourceLocation::new(
                "src\\app.rs",
                2,
                5,
            )),
        );
        let known = known_files(&tree);
        assert_eq!(
            known.get("src/app.rs").map(String::as_str),
            Some("src\\app.rs")
        );

        let mut patch = HotPatch::Class {
            target: HotLocation::new("src/app.rs", 2, 5),
            old: Some(String::from("flex")),
            new: Some(String::from("grid")),
        };
        resolve_patch_files(&mut patch, &known);
        let HotPatch::Class { target, .. } = patch else {
            panic!("class patch");
        };
        assert_eq!(target.file, "src\\app.rs");
        assert!(target.matches(rui_core::view::SourceLocation::new("src\\app.rs", 2, 5)));
    }

    #[test]
    fn unknown_files_stay_untouched() {
        let known = HashMap::new();
        let mut patch = HotPatch::ClassText {
            kind: rui_core::hot_patch::HotClassMacro::Tw,
            invocation: HotLocation::new("src/other.rs", 4, 7),
            literal_index: 0,
            old: String::from("p-4"),
            new: String::from("p-6"),
        };
        resolve_patch_files(&mut patch, &known);
        let HotPatch::ClassText { invocation, .. } = patch else {
            panic!("class text patch");
        };
        assert_eq!(invocation.file, "src/other.rs");
    }
}
