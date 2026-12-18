//! A tiny local HTTP server that serves the notes REST API from memory.
//!
//! [`MockServer`] binds `127.0.0.1` (a random free port by default, a fixed
//! one via [`MockOptions::port`]) and answers on a background thread, so the
//! app can exercise the full network path (worker thread → [`super::HttpApi`]
//! → TCP → this server) without an external service. Latency and error
//! injection are configurable through [`MockOptions`]; the seed data is
//! deterministic.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use super::json::{self, Json, note_to_json};
use super::{NewNote, Note, PER_PAGE, url_decode};

/// The configuration of a [`MockServer`].
#[derive(Clone, Debug)]
pub struct MockOptions {
    /// How many deterministic seed notes the server starts with.
    pub notes: usize,
    /// An artificial delay before every response.
    pub latency: Duration,
    /// When set, every Nth request fails with status 500.
    pub fail_every: Option<u32>,
    /// The port to bind on `127.0.0.1`; `0` (the default) picks a random free
    /// port. Binding an occupied port fails with an error.
    pub port: u16,
}

impl Default for MockOptions {
    fn default() -> Self {
        Self {
            notes: 500,
            latency: Duration::ZERO,
            fail_every: None,
            port: 0,
        }
    }
}

/// A running mock server; dropping it stops the background thread.
///
/// # Example
///
/// ```rust,no_run
/// // `no_run`: the example binds a local TCP port, which doctests should not do.
/// use notes_api::MockServer;
///
/// let server = MockServer::start().expect("server starts");
/// println!("listening on {}", server.url());
/// ```
pub struct MockServer {
    url: String,
    address: std::net::SocketAddr,
    shutdown: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl MockServer {
    /// Starts a server with the default options (500 notes, no latency, a
    /// random free port).
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// // `no_run`: the example binds a local TCP port, which doctests should not do.
    /// use notes_api::MockServer;
    ///
    /// let server = MockServer::start().expect("server starts");
    /// assert!(server.url().starts_with("http://127.0.0.1:"));
    /// ```
    pub fn start() -> std::io::Result<Self> {
        Self::with_options(MockOptions::default())
    }

    /// Starts a server with the given options.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// // `no_run`: the example binds a local TCP port, which doctests should not do.
    /// use notes_api::{MockOptions, MockServer};
    /// use std::time::Duration;
    ///
    /// let server = MockServer::with_options(MockOptions {
    ///     notes: 50,
    ///     latency: Duration::from_millis(20),
    ///     fail_every: Some(10),
    ///     port: 8080,
    /// })
    /// .expect("server starts");
    /// ```
    pub fn with_options(options: MockOptions) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", options.port))?;
        let address = listener.local_addr()?;
        let state = Arc::new(Mutex::new(ServerState::new(&options)));
        let shutdown = Arc::new(AtomicBool::new(false));
        let thread = {
            let shutdown = shutdown.clone();
            let state = state.clone();
            std::thread::spawn(move || {
                for connection in listener.incoming() {
                    if shutdown.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(stream) = connection else {
                        break;
                    };
                    let state = state.clone();
                    let options = options.clone();
                    std::thread::spawn(move || handle_connection(stream, state, &options));
                }
            })
        };
        Ok(Self {
            url: format!("http://{address}"),
            address,
            shutdown,
            thread: Some(thread),
        })
    }

    /// Returns the base URL of the server, for example `http://127.0.0.1:49152`.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// // `no_run`: the example binds a local TCP port, which doctests should not do.
    /// use notes_api::MockServer;
    ///
    /// let server = MockServer::start().expect("server starts");
    /// assert!(server.url().starts_with("http://127.0.0.1:"));
    /// ```
    pub fn url(&self) -> &str {
        &self.url
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        // Wake the accept loop so it can observe the shutdown flag.
        let _ = TcpStream::connect(self.address);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct ServerState {
    notes: Vec<Note>,
    next_id: u64,
    requests: u64,
}

impl ServerState {
    fn new(options: &MockOptions) -> Self {
        let notes = seed_notes(options.notes);
        let next_id = notes.iter().map(|note| note.id).max().unwrap_or(0) + 1;
        Self {
            notes,
            next_id,
            requests: 0,
        }
    }
}

/// The deterministic seed data: `count` notes with repeating topics.
fn seed_notes(count: usize) -> Vec<Note> {
    const TOPICS: &[&str] = &[
        "Shopping", "Meeting", "Idea", "Invoice", "Trip", "Project", "Recipe", "Book",
    ];
    (0..count)
        .map(|index| {
            let topic = TOPICS[index % TOPICS.len()];
            Note::new(
                (index + 1) as u64,
                format!("{topic} {:05}", index + 1),
                format!(
                    "Note {0} about {1}.\nSecond line with content {0}.",
                    index + 1,
                    topic.to_lowercase()
                ),
                index % 7 == 0,
            )
        })
        .collect()
}

fn handle_connection(mut stream: TcpStream, state: Arc<Mutex<ServerState>>, options: &MockOptions) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let Some(request) = read_request(&mut stream) else {
        return;
    };
    if !options.latency.is_zero() {
        std::thread::sleep(options.latency);
    }
    let response = {
        let mut state = state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.requests += 1;
        if options
            .fail_every
            .is_some_and(|every| state.requests.is_multiple_of(u64::from(every.max(1))))
        {
            Response::json(
                500,
                &Json::Object(vec![(
                    String::from("error"),
                    Json::String(String::from("injected error")),
                )]),
            )
        } else {
            route(&mut state, &request)
        }
    };
    let _ = response.write_to(&mut stream);
}

struct Request {
    method: String,
    path: String,
    body: Vec<u8>,
}

/// Reads one request head and body; returns `None` on malformed input.
fn read_request(stream: &mut TcpStream) -> Option<Request> {
    let mut received = Vec::new();
    let head_end = loop {
        if let Some(end) = find_subslice(&received, b"\r\n\r\n") {
            break end;
        }
        if received.len() > 65536 {
            return None;
        }
        let mut chunk = [0_u8; 4096];
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            return None;
        }
        received.extend_from_slice(&chunk[..read]);
    };
    let head = std::str::from_utf8(&received[..head_end]).ok()?;
    let mut lines = head.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = String::from(parts.next()?);
    let path = String::from(parts.next()?);
    let mut content_length = 0_usize;
    for line in lines {
        let (name, value) = line.split_once(':')?;
        if name.trim().eq_ignore_ascii_case("content-length") {
            content_length = value.trim().parse().ok()?;
        }
    }
    if content_length > 1_000_000 {
        return None;
    }
    let mut body = received[head_end + 4..].to_vec();
    while body.len() < content_length {
        let mut chunk = [0_u8; 4096];
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            return None;
        }
        body.extend_from_slice(&chunk[..read]);
    }
    body.truncate(content_length);
    Some(Request { method, path, body })
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

struct Response {
    status: u16,
    body: Vec<u8>,
}

impl Response {
    fn json(status: u16, value: &Json) -> Self {
        Self {
            status,
            body: json::stringify(value).into_bytes(),
        }
    }

    fn empty(status: u16) -> Self {
        Self {
            status,
            body: Vec::new(),
        }
    }

    fn error(status: u16, message: &str) -> Self {
        Self::json(
            status,
            &Json::Object(vec![(
                String::from("error"),
                Json::String(String::from(message)),
            )]),
        )
    }

    fn write_to(self, stream: &mut TcpStream) -> std::io::Result<()> {
        let reason = match self.status {
            200 => "OK",
            201 => "Created",
            204 => "No Content",
            400 => "Bad Request",
            404 => "Not Found",
            422 => "Unprocessable Entity",
            _ => "Internal Server Error",
        };
        let head = format!(
            "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.status,
            reason,
            self.body.len()
        );
        stream.write_all(head.as_bytes())?;
        stream.write_all(&self.body)?;
        stream.flush()
    }
}

fn route(state: &mut ServerState, request: &Request) -> Response {
    let (path, query) = request
        .path
        .split_once('?')
        .map_or((request.path.as_str(), ""), |(path, query)| (path, query));
    let segments: Vec<&str> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    match (request.method.as_str(), segments.as_slice()) {
        ("GET", ["notes"]) => list_notes(state, query),
        ("GET", ["notes", id]) => get_note(state, id),
        ("POST", ["notes"]) => create_note(state, &request.body),
        ("PUT", ["notes", id]) => update_note(state, id, &request.body),
        ("DELETE", ["notes", id]) => delete_note(state, id),
        _ => Response::error(404, "Unknown path"),
    }
}

fn query_param<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.split('&').find_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        (name == key).then_some(value)
    })
}

fn list_notes(state: &ServerState, query: &str) -> Response {
    let search = query_param(query, "q").map(url_decode).unwrap_or_default();
    let page = query_param(query, "page")
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(1)
        .max(1);
    let search = search.to_lowercase();
    let mut matching: Vec<Note> = state
        .notes
        .iter()
        .filter(|note| {
            search.is_empty()
                || note.title.to_lowercase().contains(&search)
                || note.body.to_lowercase().contains(&search)
        })
        .cloned()
        .collect();
    // Newest first, so a created note shows up at the top of page 1.
    matching.sort_by_key(|note| std::cmp::Reverse(note.id));
    let total = matching.len();
    let start = ((page - 1) as usize) * (PER_PAGE as usize);
    let items: Vec<Json> = matching
        .into_iter()
        .skip(start)
        .take(PER_PAGE as usize)
        .map(|note| note_to_json(&note))
        .collect();
    Response::json(
        200,
        &Json::Object(vec![
            (String::from("items"), Json::Array(items)),
            (String::from("page"), Json::Number(f64::from(page))),
            (String::from("per_page"), Json::Number(f64::from(PER_PAGE))),
            (String::from("total"), Json::Number(total as f64)),
        ]),
    )
}

fn parse_id(segment: &str) -> Option<u64> {
    segment.parse::<u64>().ok()
}

fn get_note(state: &ServerState, id: &str) -> Response {
    let Some(id) = parse_id(id) else {
        return Response::error(404, "Note not found");
    };
    match state.notes.iter().find(|note| note.id == id) {
        Some(note) => Response::json(200, &note_to_json(note)),
        None => Response::error(404, "Note not found"),
    }
}

/// Reads the note fields from a request body; missing fields are a 400.
fn read_new_note(body: &[u8]) -> Result<NewNote, Response> {
    let text = std::str::from_utf8(body).map_err(|_| Response::error(400, "Body is not UTF-8"))?;
    let value = json::parse(text).map_err(|_| Response::error(400, "Body is not JSON"))?;
    let title = value
        .get("title")
        .and_then(Json::as_str)
        .ok_or_else(|| Response::error(400, "title missing"))?;
    let body_text = value
        .get("body")
        .and_then(Json::as_str)
        .ok_or_else(|| Response::error(400, "body missing"))?;
    let done = value
        .get("done")
        .and_then(Json::as_bool)
        .ok_or_else(|| Response::error(400, "done missing"))?;
    Ok(NewNote::new(title, body_text, done))
}

fn create_note(state: &mut ServerState, body: &[u8]) -> Response {
    let draft = match read_new_note(body) {
        Ok(draft) => draft,
        Err(response) => return response,
    };
    if draft.title.trim().is_empty() {
        return Response::error(422, "Title must not be empty");
    }
    let note = Note::new(state.next_id, draft.title, draft.body, draft.done);
    state.next_id += 1;
    state.notes.push(note.clone());
    Response::json(201, &note_to_json(&note))
}

fn update_note(state: &mut ServerState, id: &str, body: &[u8]) -> Response {
    let Some(id) = parse_id(id) else {
        return Response::error(404, "Note not found");
    };
    let draft = match read_new_note(body) {
        Ok(draft) => draft,
        Err(response) => return response,
    };
    if draft.title.trim().is_empty() {
        return Response::error(422, "Title must not be empty");
    }
    let Some(note) = state.notes.iter_mut().find(|note| note.id == id) else {
        return Response::error(404, "Note not found");
    };
    note.title = draft.title;
    note.body = draft.body;
    note.done = draft.done;
    Response::json(200, &note_to_json(note))
}

fn delete_note(state: &mut ServerState, id: &str) -> Response {
    let Some(id) = parse_id(id) else {
        return Response::error(404, "Note not found");
    };
    let before = state.notes.len();
    state.notes.retain(|note| note.id != id);
    if state.notes.len() == before {
        Response::error(404, "Note not found")
    } else {
        Response::empty(204)
    }
}

#[cfg(test)]
mod tests {
    use super::super::json::{new_note_to_json, page_from_json, parse};
    use super::*;

    #[test]
    fn seed_notes_are_deterministic() {
        let first = seed_notes(500);
        let second = seed_notes(500);
        assert_eq!(first, second);
        assert_eq!(first.len(), 500);
        assert_eq!(first[0].title, "Shopping 00001");
        assert!(first.iter().any(|note| note.done));
        assert!(first.iter().all(|note| note.id >= 1));
    }

    #[test]
    fn query_param_find_pairs() {
        assert_eq!(query_param("q=abc&page=2", "q"), Some("abc"));
        assert_eq!(query_param("q=abc&page=2", "page"), Some("2"));
        assert_eq!(query_param("q=abc", "page"), None);
        assert_eq!(query_param("", "q"), None);
    }

    #[test]
    fn routing_rejects_unknown_paths() {
        let mut state = ServerState::new(&MockOptions::default());
        let request = Request {
            method: String::from("GET"),
            path: String::from("/nope"),
            body: Vec::new(),
        };
        assert_eq!(route(&mut state, &request).status, 404);
        let request = Request {
            method: String::from("PATCH"),
            path: String::from("/notes"),
            body: Vec::new(),
        };
        assert_eq!(route(&mut state, &request).status, 404);
    }

    #[test]
    fn listing_filters_and_paginates() {
        let options = MockOptions {
            notes: 45,
            ..MockOptions::default()
        };
        let mut state = ServerState::new(&options);
        let request = Request {
            method: String::from("GET"),
            path: String::from("/notes?page=2"),
            body: Vec::new(),
        };
        let response = route(&mut state, &request);
        assert_eq!(response.status, 200);
        let page = page_from_json(&parse(std::str::from_utf8(&response.body).unwrap()).unwrap())
            .expect("page decodes");
        assert_eq!(page.page, 2);
        assert_eq!(page.total, 45);
        assert_eq!(page.items.len(), 20);
        assert!(page.has_more());
        // Newest first.
        assert!(page.items[0].id > page.items[1].id);

        let request = Request {
            method: String::from("GET"),
            path: String::from("/notes?q=meeting"),
            body: Vec::new(),
        };
        let response = route(&mut state, &request);
        let page = page_from_json(&parse(std::str::from_utf8(&response.body).unwrap()).unwrap())
            .expect("page decodes");
        assert!(page.total > 0);
        assert!(
            page.items
                .iter()
                .all(|note| note.title.to_lowercase().contains("meeting"))
        );
    }

    #[test]
    fn create_validates_the_title() {
        let mut state = ServerState::new(&MockOptions::default());
        let body = json::stringify(&new_note_to_json(&NewNote::new("  ", "Text", false)));
        let request = Request {
            method: String::from("POST"),
            path: String::from("/notes"),
            body: body.into_bytes(),
        };
        assert_eq!(route(&mut state, &request).status, 422);
        let body = json::stringify(&new_note_to_json(&NewNote::new("New", "Text", false)));
        let request = Request {
            method: String::from("POST"),
            path: String::from("/notes"),
            body: body.into_bytes(),
        };
        let response = route(&mut state, &request);
        assert_eq!(response.status, 201);
        assert_eq!(state.notes.len(), 501);
    }

    #[test]
    fn update_and_delete_report_missing_notes() {
        let mut state = ServerState::new(&MockOptions {
            notes: 3,
            ..MockOptions::default()
        });
        let body = json::stringify(&new_note_to_json(&NewNote::new("T", "B", false)));
        let request = Request {
            method: String::from("PUT"),
            path: String::from("/notes/99"),
            body: body.clone().into_bytes(),
        };
        assert_eq!(route(&mut state, &request).status, 404);
        let request = Request {
            method: String::from("DELETE"),
            path: String::from("/notes/99"),
            body: Vec::new(),
        };
        assert_eq!(route(&mut state, &request).status, 404);
        let request = Request {
            method: String::from("DELETE"),
            path: String::from("/notes/2"),
            body: Vec::new(),
        };
        assert_eq!(route(&mut state, &request).status, 204);
        assert_eq!(state.notes.len(), 2);
        let request = Request {
            method: String::from("PUT"),
            path: String::from("/notes/1"),
            body: body.into_bytes(),
        };
        assert_eq!(route(&mut state, &request).status, 200);
        assert_eq!(state.notes[0].title, "T");
    }

    #[test]
    fn malformed_bodies_are_rejected() {
        let mut state = ServerState::new(&MockOptions::default());
        for body in [
            &b""[..],
            b"not json",
            b"{\"title\":\"T\"}", // body and done missing
            b"\xFF\xFE",
        ] {
            let request = Request {
                method: String::from("POST"),
                path: String::from("/notes"),
                body: body.to_vec(),
            };
            assert_eq!(route(&mut state, &request).status, 400, "body {body:?}");
        }
    }
}
