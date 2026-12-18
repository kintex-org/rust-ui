//! API layer of the notes example: types, the [`Api`] trait, and the error enum.
//!
//! The app talks to a small JSON REST API:
//!
//! | Method | Path | Body | Response |
//! | --- | --- | --- | --- |
//! | `GET` | `/notes?q={query}&page={page}` | – | `200` page of notes |
//! | `GET` | `/notes/{id}` | – | `200` note, `404` if missing |
//! | `POST` | `/notes` | new note | `201` created note |
//! | `PUT` | `/notes/{id}` | note fields | `200` updated note, `404` if missing |
//! | `DELETE` | `/notes/{id}` | – | `204`, `404` if missing |
//!
//! A note looks like `{"id":1,"title":"...","body":"...","done":false}`, a
//! page like `{"items":[...],"page":1,"per_page":20,"total":500}`. Errors
//! carry a JSON body of the form `{"error":"message"}` next to their status
//! code.
//!
//! Three implementations exist:
//!
//! - [`HttpApi`] — a minimal HTTP/1.1 JSON client over `std::net::TcpStream`
//!   for `http://` URLs. TLS/https is out of scope for this example; a real
//!   app would use a crate such as `reqwest` or `ureq` instead.
//! - [`MockServer`] — a tiny local HTTP server on a background thread that
//!   serves the same REST API from in-memory data, so the app exercises the
//!   full network path against `HttpApi` by default.
//! - [`FakeApi`] — a deterministic in-process fake for tests with scripted
//!   responses, so tests need no timing.

mod fake;
mod http;
mod json;
mod mock_server;

pub use fake::{FakeApi, RecordedRequest};
pub use http::HttpApi;
pub use mock_server::{MockOptions, MockServer};

use std::fmt;

/// One note as stored on the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// Stable id assigned by the server.
    pub id: u64,
    /// The single-line title.
    pub title: String,
    /// The multi-line body.
    pub body: String,
    /// Whether the note is marked as done.
    pub done: bool,
}

impl Note {
    /// Creates a note; used by the mock server and the tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::Note;
    ///
    /// let note = Note::new(7, "Shopping", "Milk\nBread", false);
    /// assert_eq!(note.id, 7);
    /// assert_eq!(note.title, "Shopping");
    /// ```
    pub fn new(id: u64, title: impl Into<String>, body: impl Into<String>, done: bool) -> Self {
        Self {
            id,
            title: title.into(),
            body: body.into(),
            done,
        }
    }
}

/// The fields a client sends to create or update a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewNote {
    /// The single-line title.
    pub title: String,
    /// The multi-line body.
    pub body: String,
    /// Whether the note is marked as done.
    pub done: bool,
}

impl NewNote {
    /// Creates the payload for a create or update request.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::NewNote;
    ///
    /// let draft = NewNote::new("Idea", "Text", false);
    /// assert_eq!(draft.title, "Idea");
    /// ```
    pub fn new(title: impl Into<String>, body: impl Into<String>, done: bool) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            done,
        }
    }
}

/// One page of a paginated list response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page<T> {
    /// The items of this page, in server order.
    pub items: Vec<T>,
    /// The 1-based page number.
    pub page: u32,
    /// How many items the server puts on one page.
    pub per_page: u32,
    /// The total number of items matching the query.
    pub total: usize,
}

impl<T> Page<T> {
    /// Creates a page; used by the mock server, the fake, and the tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::{Note, Page};
    ///
    /// let page = Page::new(vec![Note::new(1, "A", "", false)], 1, 20, 45);
    /// assert!(page.has_more());
    /// ```
    pub fn new(items: Vec<T>, page: u32, per_page: u32, total: usize) -> Self {
        Self {
            items,
            page,
            per_page,
            total,
        }
    }

    /// Returns `true` when more pages exist after this one.
    ///
    /// # Example
    ///
    /// ```rust
    /// use notes_api::Page;
    ///
    /// let last: Page<u8> = Page::new(vec![1, 2], 3, 2, 6);
    /// assert!(!last.has_more());
    /// ```
    pub fn has_more(&self) -> bool {
        (self.page as usize) * (self.per_page as usize) < self.total
    }
}

/// The failure modes of an API call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApiError {
    /// The connection failed or the stream broke (DNS, refused, reset).
    Network(String),
    /// The server answered with a non-success status code.
    Status(u16),
    /// The body was not valid JSON or did not match the expected shape.
    Decode(String),
    /// The request exceeded the configured timeout.
    Timeout,
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(message) => write!(f, "Network error: {message}"),
            Self::Status(status) => write!(f, "HTTP status {status}"),
            Self::Decode(message) => write!(f, "Unreadable response: {message}"),
            Self::Timeout => write!(f, "Timeout"),
        }
    }
}

impl std::error::Error for ApiError {}

/// The blocking API of the notes server.
///
/// Every method blocks the calling thread; the app therefore never calls them
/// on the UI thread but on worker threads (see [`crate::AppState`]). The
/// trait is `Send + Sync` so one implementation can serve many workers.
pub trait Api: Send + Sync {
    /// Lists the notes matching `query` (case-insensitive substring of title
    /// and body) on the 1-based `page`.
    fn list(&self, query: &str, page: u32) -> Result<Page<Note>, ApiError>;

    /// Fetches one note by id.
    fn get(&self, id: u64) -> Result<Note, ApiError>;

    /// Creates a note and returns it with its server-assigned id.
    fn create(&self, note: &NewNote) -> Result<Note, ApiError>;

    /// Replaces the fields of the note `id` and returns the updated note.
    fn update(&self, id: u64, note: &NewNote) -> Result<Note, ApiError>;

    /// Deletes the note `id`.
    fn delete(&self, id: u64) -> Result<(), ApiError>;
}

/// The number of notes the server puts on one page.
pub const PER_PAGE: u32 = 20;

/// Percent-encodes everything except the unreserved URL characters.
pub(crate) fn url_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Decodes a percent-encoded query component; `+` reads as a space.
pub(crate) fn url_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 3 <= bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        out.push(byte);
                        index += 3;
                    }
                    Err(_) => {
                        out.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_has_more_matches_the_arithmetic() {
        let page: Page<u8> = Page::new(vec![1; 20], 1, 20, 20);
        assert!(!page.has_more());
        let page: Page<u8> = Page::new(vec![1; 20], 1, 20, 21);
        assert!(page.has_more());
        let page: Page<u8> = Page::new(vec![1; 5], 2, 20, 21);
        assert!(!page.has_more());
    }

    #[test]
    fn errors_display_messages() {
        assert_eq!(ApiError::Timeout.to_string(), "Timeout");
        assert_eq!(ApiError::Status(500).to_string(), "HTTP status 500");
        assert!(
            ApiError::Network(String::from("refused"))
                .to_string()
                .contains("refused")
        );
        assert!(
            ApiError::Decode(String::from("broken"))
                .to_string()
                .contains("broken")
        );
    }
}
