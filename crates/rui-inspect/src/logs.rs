//! Bounded ring buffer for panics and style/accessibility warnings.

use std::collections::VecDeque;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// Category of a log entry captured for the `logs` tool.
///
/// # Example
///
/// ```rust
/// use rui_inspect::LogKind;
///
/// assert_eq!(LogKind::Panic, LogKind::Panic);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogKind {
    /// A panic caught by an installed hook.
    Panic,
    /// A warning emitted by the style parser.
    StyleWarning,
    /// A warning emitted by the accessibility lints.
    AccessibilityWarning,
}

/// Source location attached to a log entry.
///
/// # Example
///
/// ```rust
/// use rui_inspect::LogLocation;
///
/// let location = LogLocation { file: String::from("src/ui.rs"), line: 12 };
/// assert_eq!(location.line, 12);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLocation {
    /// File where the event was recorded.
    pub file: String,
    /// One-based line number.
    pub line: u32,
}

/// One stored log entry.
///
/// # Example
///
/// ```rust
/// use rui_inspect::{LogEntry, LogKind};
///
/// let entry = LogEntry {
///     seq: 1,
///     kind: LogKind::StyleWarning,
///     message: String::from("unknown class flx"),
///     location: None,
/// };
/// assert_eq!(entry.seq, 1);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    /// Monotonic sequence number, starting at 1.
    pub seq: u64,
    /// Entry category.
    pub kind: LogKind,
    /// Human-readable message.
    pub message: String,
    /// Optional source location.
    pub location: Option<LogLocation>,
}

/// Position in the log sequence used to read only new entries.
///
/// A cursor returned by [LogBuffer::cursor] or [LogsPage::next_cursor]
/// points at the next sequence number to deliver.
///
/// # Example
///
/// ```rust
/// use rui_inspect::LogCursor;
///
/// let cursor = LogCursor::new(3);
/// assert_eq!(cursor.get(), 3);
/// assert_eq!(LogCursor::default(), LogCursor::new(0));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LogCursor(u64);

impl LogCursor {
    /// Creates a cursor at the given sequence number.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::LogCursor;
    ///
    /// assert_eq!(LogCursor::new(7).get(), 7);
    /// ```
    pub const fn new(sequence: u64) -> Self {
        Self(sequence)
    }

    /// Returns the sequence number this cursor points at.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::LogCursor;
    ///
    /// assert_eq!(LogCursor::new(7).get(), 7);
    /// ```
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Arguments of the `logs` tool.
///
/// # Example
///
/// ```rust
/// use rui_inspect::{LogCursor, LogsRequest};
///
/// let request = LogsRequest { cursor: Some(LogCursor::new(2)), limit: Some(10) };
/// assert_eq!(request.limit, Some(10));
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogsRequest {
    /// Cursor returned by a previous call; `None` reads all retained entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<LogCursor>,
    /// Maximum number of entries to return.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

/// Entries returned by the `logs` tool.
///
/// # Example
///
/// ```rust
/// use rui_inspect::{LogCursor, LogsPage};
///
/// let page = LogsPage { entries: Vec::new(), next_cursor: LogCursor::new(1), dropped: 0 };
/// assert_eq!(page.dropped, 0);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogsPage {
    /// Entries newer than the requested cursor.
    pub entries: Vec<LogEntry>,
    /// Cursor to pass to the next call to receive only newer entries.
    pub next_cursor: LogCursor,
    /// Number of entries overwritten before this cursor could read them.
    pub dropped: u64,
}

struct RingState {
    entries: VecDeque<LogEntry>,
    next_seq: u64,
    dropped_total: u64,
}

/// Thread-safe bounded ring buffer for panics, style warnings, and
/// accessibility warnings.
///
/// Entry sequence numbers start at 1 and increase monotonically. When the
/// buffer is full, the oldest entry is overwritten. Installing panic, style,
/// and accessibility hooks is left to the application wiring; this type only
/// provides storage and cursor-based reads.
///
/// # Example
///
/// ```rust
/// use rui_inspect::{LogBuffer, LogKind};
///
/// let buffer = LogBuffer::new(2);
/// let cursor = buffer.cursor();
/// buffer.push(LogKind::StyleWarning, "unknown class flx");
/// let page = buffer.read_since(cursor, None);
/// assert_eq!(page.entries.len(), 1);
/// assert_eq!(page.entries[0].message, "unknown class flx");
/// // The returned cursor reads only entries pushed after this one.
/// assert!(buffer.read_since(page.next_cursor, None).entries.is_empty());
/// ```
pub struct LogBuffer {
    capacity: usize,
    state: Mutex<RingState>,
}

impl LogBuffer {
    /// Creates a buffer retaining at most `capacity` entries (minimum 1).
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::LogBuffer;
    ///
    /// let buffer = LogBuffer::new(16);
    /// assert_eq!(buffer.capacity(), 16);
    /// ```
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            capacity,
            state: Mutex::new(RingState {
                entries: VecDeque::with_capacity(capacity),
                next_seq: 1,
                dropped_total: 0,
            }),
        }
    }

    /// Returns the maximum number of retained entries.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::LogBuffer;
    ///
    /// assert_eq!(LogBuffer::new(4).capacity(), 4);
    /// assert_eq!(LogBuffer::new(0).capacity(), 1);
    /// ```
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Returns the number of currently retained entries.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{LogBuffer, LogKind};
    ///
    /// let buffer = LogBuffer::new(4);
    /// buffer.push(LogKind::Panic, "boom");
    /// assert_eq!(buffer.len(), 1);
    /// ```
    pub fn len(&self) -> usize {
        self.lock().entries.len()
    }

    /// Returns whether the buffer currently holds no entries.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::LogBuffer;
    ///
    /// assert!(LogBuffer::new(4).is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.lock().entries.is_empty()
    }

    /// Appends an entry and returns its sequence number.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{LogBuffer, LogKind};
    ///
    /// let buffer = LogBuffer::new(4);
    /// assert_eq!(buffer.push(LogKind::Panic, "boom"), 1);
    /// ```
    pub fn push(&self, kind: LogKind, message: impl Into<String>) -> u64 {
        self.push_with_location(kind, message, None)
    }

    /// Appends an entry with an optional source location and returns its
    /// sequence number.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{LogBuffer, LogKind, LogLocation};
    ///
    /// let buffer = LogBuffer::new(4);
    /// let location = LogLocation { file: String::from("src/ui.rs"), line: 9 };
    /// let seq = buffer.push_with_location(LogKind::AccessibilityWarning, "unnamed button", Some(location));
    /// assert_eq!(seq, 1);
    /// ```
    pub fn push_with_location(
        &self,
        kind: LogKind,
        message: impl Into<String>,
        location: Option<LogLocation>,
    ) -> u64 {
        let mut state = self.lock();
        let seq = state.next_seq;
        state.next_seq += 1;
        if state.entries.len() == self.capacity {
            state.entries.pop_front();
            state.dropped_total += 1;
        }
        state.entries.push_back(LogEntry {
            seq,
            kind,
            message: message.into(),
            location,
        });
        seq
    }

    /// Returns a cursor at the current end of the buffer.
    ///
    /// Reading from this cursor later returns only entries pushed after this
    /// call.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{LogBuffer, LogKind};
    ///
    /// let buffer = LogBuffer::new(4);
    /// let cursor = buffer.cursor();
    /// buffer.push(LogKind::Panic, "boom");
    /// assert_eq!(buffer.read_since(cursor, None).entries.len(), 1);
    /// ```
    pub fn cursor(&self) -> LogCursor {
        LogCursor::new(self.lock().next_seq)
    }

    /// Returns the number of entries overwritten since the buffer was created.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{LogBuffer, LogKind};
    ///
    /// let buffer = LogBuffer::new(1);
    /// buffer.push(LogKind::Panic, "one");
    /// buffer.push(LogKind::Panic, "two");
    /// assert_eq!(buffer.dropped(), 1);
    /// ```
    pub fn dropped(&self) -> u64 {
        self.lock().dropped_total
    }

    /// Reads entries newer than `cursor`, optionally capped at `limit`.
    ///
    /// If the ring overwrote entries after `cursor`, those entries are reported
    /// in [LogsPage::dropped] and reading resumes at the oldest retained
    /// entry. The page's `next_cursor` continues after the last returned entry
    /// so a limited read can be continued without duplicating entries.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{LogBuffer, LogKind};
    ///
    /// let buffer = LogBuffer::new(2);
    /// let cursor = buffer.cursor();
    /// buffer.push(LogKind::StyleWarning, "a");
    /// buffer.push(LogKind::StyleWarning, "b");
    /// buffer.push(LogKind::StyleWarning, "c");
    /// let page = buffer.read_since(cursor, Some(1));
    /// assert_eq!(page.entries[0].message, "b");
    /// assert_eq!(page.dropped, 1);
    /// assert_eq!(page.next_cursor.get(), 3);
    /// ```
    pub fn read_since(&self, cursor: LogCursor, limit: Option<usize>) -> LogsPage {
        self.read_page(Some(cursor), limit)
    }

    /// Reads entries according to a tool request.
    ///
    /// `cursor: None` returns all retained entries from the oldest one and does
    /// not count old overwritten entries as dropped.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_inspect::{LogBuffer, LogKind, LogsRequest};
    ///
    /// let buffer = LogBuffer::new(4);
    /// buffer.push(LogKind::Panic, "boom");
    /// let page = buffer.read(&LogsRequest::default());
    /// assert_eq!(page.entries.len(), 1);
    /// ```
    pub fn read(&self, request: &LogsRequest) -> LogsPage {
        self.read_page(request.cursor, request.limit)
    }

    fn read_page(&self, cursor: Option<LogCursor>, limit: Option<usize>) -> LogsPage {
        let state = self.lock();
        let oldest = state
            .entries
            .front()
            .map(|entry| entry.seq)
            .unwrap_or(state.next_seq);
        let requested = cursor.map(|cursor| cursor.get());
        let mut start = requested.unwrap_or(oldest);
        let mut dropped = 0;
        if start < oldest {
            if requested.is_some() {
                dropped = oldest - start;
            }
            start = oldest;
        }
        if start > state.next_seq {
            start = state.next_seq;
        }
        let limit = limit.unwrap_or(usize::MAX);
        let entries: Vec<LogEntry> = state
            .entries
            .iter()
            .filter(|entry| entry.seq >= start)
            .take(limit)
            .cloned()
            .collect();
        let next_seq = match entries.last() {
            Some(entry) => entry.seq + 1,
            None => start.min(state.next_seq),
        };
        LogsPage {
            entries,
            next_cursor: LogCursor::new(next_seq),
            dropped,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, RingState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl std::fmt::Debug for LogBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = self.lock();
        f.debug_struct("LogBuffer")
            .field("capacity", &self.capacity)
            .field("len", &state.entries.len())
            .field("next_seq", &state.next_seq)
            .finish()
    }
}
