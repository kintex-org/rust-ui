//! Integration tests for [`HttpApi`] against a real [`MockServer`] over
//! loopback TCP.
//!
//! Loopback is not "the network": the tests bind `127.0.0.1` with a random
//! port, use a fixed seed (the deterministic mock data), and need no external
//! service. They run locally like every other test; nothing is `#[ignore]`d.

use std::time::Duration;

use notes_api::api::{Api, HttpApi, MockOptions, MockServer, NewNote};
use notes_api::{ApiError, Note};

fn client(server: &MockServer) -> HttpApi {
    HttpApi::new(server.url(), Duration::from_secs(5)).expect("valid mock URL")
}

#[test]
fn lists_pages_and_searches() {
    let server = MockServer::with_options(MockOptions {
        notes: 45,
        ..MockOptions::default()
    })
    .expect("server starts");
    let api = client(&server);

    let first = api.list("", 1).expect("first page");
    assert_eq!(first.page, 1);
    assert_eq!(first.total, 45);
    assert_eq!(first.items.len(), 20);
    assert!(first.has_more());
    // Newest first.
    assert!(first.items[0].id > first.items[1].id);

    let third = api.list("", 3).expect("third page");
    assert_eq!(third.items.len(), 5);
    assert!(!third.has_more());

    let searched = api.list("meeting", 1).expect("search");
    assert!(searched.total > 0);
    assert!(
        searched
            .items
            .iter()
            .all(|note| note.title.to_lowercase().contains("meeting"))
    );

    let none = api.list("nonexistent", 1).expect("empty search");
    assert_eq!(none.total, 0);
    assert!(none.items.is_empty());
}

#[test]
fn gets_creates_updates_and_deletes() {
    let server = MockServer::with_options(MockOptions {
        notes: 3,
        ..MockOptions::default()
    })
    .expect("server starts");
    let api = client(&server);

    let note = api.get(1).expect("existing note");
    assert_eq!(note.id, 1);

    assert_eq!(api.get(99), Err(ApiError::Status(404)));

    let created = api
        .create(&NewNote::new("New", "Text", true))
        .expect("create");
    assert_eq!(created.title, "New");
    assert!(created.done);
    assert!(created.id > 3, "the server assigns the next id");
    assert_eq!(api.get(created.id).expect("created note").title, "New");

    let updated = api
        .update(created.id, &NewNote::new("Changed", "New text", false))
        .expect("update");
    assert_eq!(updated.title, "Changed");
    assert!(!updated.done);

    api.delete(created.id).expect("delete");
    assert_eq!(api.get(created.id), Err(ApiError::Status(404)));
    assert_eq!(api.delete(created.id), Err(ApiError::Status(404)));
}

#[test]
fn create_validates_the_title_server_side() {
    let server = MockServer::with_options(MockOptions {
        notes: 1,
        ..MockOptions::default()
    })
    .expect("server starts");
    let api = client(&server);
    assert_eq!(
        api.create(&NewNote::new("   ", "Text", false)),
        Err(ApiError::Status(422))
    );
}

#[test]
fn error_injection_fails_every_nth_request() {
    let server = MockServer::with_options(MockOptions {
        notes: 5,
        fail_every: Some(2),
        ..MockOptions::default()
    })
    .expect("server starts");
    let api = client(&server);
    // Request 1 succeeds, request 2 fails, request 3 succeeds.
    assert!(api.list("", 1).is_ok());
    assert_eq!(api.list("", 1), Err(ApiError::Status(500)));
    assert!(api.list("", 1).is_ok());
}

#[test]
fn unreachable_server_reports_a_network_error() {
    // Port 9 (discard) is closed on loopback; connecting fails fast.
    let api = HttpApi::new("http://127.0.0.1:9", Duration::from_millis(500)).expect("valid URL");
    match api.list("", 1) {
        Err(ApiError::Network(_)) | Err(ApiError::Timeout) => {}
        other => panic!("expected a network error, got {other:?}"),
    }
}

#[test]
fn https_urls_are_rejected() {
    assert!(HttpApi::new("https://example.com", Duration::from_secs(1)).is_err());
}

#[test]
fn latency_option_delays_responses() {
    let server = MockServer::with_options(MockOptions {
        notes: 1,
        latency: Duration::from_millis(50),
        ..MockOptions::default()
    })
    .expect("server starts");
    let api = client(&server);
    let start = std::time::Instant::now();
    api.list("", 1).expect("list");
    assert!(
        start.elapsed() >= Duration::from_millis(50),
        "the configured latency applies"
    );
}

#[test]
fn created_notes_appear_at_the_top_of_page_one() {
    let server = MockServer::with_options(MockOptions {
        notes: 25,
        ..MockOptions::default()
    })
    .expect("server starts");
    let api = client(&server);
    let created = api
        .create(&NewNote::new("Fresh", "", false))
        .expect("create");
    let first = api.list("", 1).expect("page one");
    assert_eq!(first.items[0].id, created.id, "newest first");
    assert_eq!(first.total, 26);
}

#[test]
fn note_round_trip_preserves_unicode_and_line_breaks() {
    let server = MockServer::start().expect("server starts");
    let api = client(&server);
    let created = api
        .create(&NewNote::new(
            "Greetings 😀",
            "Line 1\nLine 2 with \"Quotes\"",
            false,
        ))
        .expect("create");
    let fetched = api.get(created.id).expect("get");
    assert_eq!(
        fetched,
        Note::new(
            created.id,
            "Greetings 😀",
            "Line 1\nLine 2 with \"Quotes\"",
            false
        )
    );
}

#[test]
fn fixed_port_is_reported_and_answers() {
    // Probe a free port, release it, and let the server take it over.
    let probe = std::net::TcpListener::bind("127.0.0.1:0").expect("probe binds");
    let port = probe.local_addr().expect("probe address").port();
    drop(probe);
    let server = MockServer::with_options(MockOptions {
        port,
        ..MockOptions::default()
    })
    .expect("server starts on the chosen port");
    assert_eq!(server.url(), format!("http://127.0.0.1:{port}"));
    let api = client(&server);
    assert_eq!(api.list("", 1).expect("list answers").total, 500);
}

#[test]
fn occupied_port_returns_an_error() {
    // Hold the port with a listener so the bind provably fails.
    let blocker = std::net::TcpListener::bind("127.0.0.1:0").expect("blocker binds");
    let port = blocker.local_addr().expect("blocker address").port();
    let result = MockServer::with_options(MockOptions {
        port,
        ..MockOptions::default()
    });
    assert!(result.is_err(), "an occupied port must not fall back");
}
