//! Integration tests for the inspect backend against a real `HeadlessApp`:
//! semantic tree with source locations, queries, input through the normal
//! event pipeline, live class changes with screenshots, `wait_for`, `state`,
//! `logs`, and an end-to-end MCP session over loopback HTTP including the
//! token and origin security checks.
//!
//! GPU-dependent tests skip when no wgpu adapter is available, unless `CI`
//! or `RUI_REQUIRE_GPU` is set.

#![cfg(all(debug_assertions, feature = "inspect"))]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use rui::core::events::EventCtx;
use rui::core::view::View;
use rui::inspect::{
    HeadlessInspect, InspectBackend, InspectConfig, LogBuffer, LogKind, LogsRequest, Query,
    ScreenshotRequest, SetClassRequest, StateRequest, Target, TreeNode, TreeRequest,
    WaitForOutcome, generate_token,
};
use rui::overlay::Portal;
use rui::primitives::text_input::{TextInput, TextInputProps};
use rui::test::HeadlessApp;
use rui::{Size, div, signal, text, view};

fn app(root: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(320.0, 240.0), 1.0, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless inspect test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless inspect test: {error}");
            None
        }
    }
}

fn backend(app: &mut HeadlessApp) -> HeadlessInspect<'_> {
    HeadlessInspect::new(app, Arc::new(LogBuffer::new(16)))
}

fn find<'a>(node: &'a TreeNode, test_id: &str) -> Option<&'a TreeNode> {
    if node.test_id.as_deref() == Some(test_id) {
        return Some(node);
    }
    node.children.iter().find_map(|child| find(child, test_id))
}

fn counter_view() -> impl View {
    let count = signal(0_u32);
    view! {
        <div class="flex flex-col p-4">
            <button
                class="rounded-lg bg-primary px-4 py-2"
                test_id="increment"
                label="Increment"
                on:press={move |_: &mut EventCtx<'_>| count.set(count.get() + 1)}
            >
                "Increment"
            </button>
            <span test_id="count">{move || text(count.get().to_string())}</span>
        </div>
    }
}

#[test]
fn tree_contains_roles_classes_layout_and_source_locations() {
    let Some(mut app) = app(view! {
        <div class="flex flex-col p-4" test_id="root">
            <button class="rounded-lg bg-primary px-4 py-2" test_id="save" label="Save">
                "Save"
            </button>
        </div>
    }) else {
        return;
    };
    let mut backend = backend(&mut app);
    let tree = backend.tree(&TreeRequest::default()).expect("tree");
    let root = find(&tree, "root").expect("root node");
    assert_eq!(root.role, "generic");
    assert!(
        root.classes
            .iter()
            .any(|class| class == "flex flex-col p-4"),
        "classes: {:?}",
        root.classes
    );
    let source = root.source.as_ref().expect("source location");
    assert!(source.file.ends_with("inspect.rs"), "file: {}", source.file);
    assert!(source.line > 0);
    assert!(source.column.is_some());
    assert!(root.bounds.width > 0.0 && root.bounds.height > 0.0);

    let save = find(&tree, "save").expect("save node");
    assert_eq!(save.role, "button");
    assert_eq!(save.name.as_deref(), Some("Save"));
    assert!(!save.hidden);

    // The depth limit cuts children below the requested depth.
    let shallow = backend
        .tree(&TreeRequest { max_depth: Some(0) })
        .expect("shallow tree");
    assert!(shallow.children.is_empty());
    let one_level = backend
        .tree(&TreeRequest { max_depth: Some(1) })
        .expect("one level tree");
    assert!(!one_level.children.is_empty());
    assert!(
        one_level
            .children
            .iter()
            .all(|child| child.children.is_empty())
    );
}

#[test]
fn tree_and_query_include_overlay_content() {
    let Some(mut app) = app(div()
        .child(div().test_id("main").child(text("Main")))
        .child(
            Portal::new()
                .test_id("layer")
                .child(div().test_id("dialog").child(text("Dialog"))),
        ))
    else {
        return;
    };
    let mut backend = backend(&mut app);

    // Queries see the overlay layer like any other content.
    let dialog = backend
        .query(&Query::new().test_id("dialog"))
        .expect("query");
    assert_eq!(dialog.len(), 1, "overlay content is queryable");
    let dialog_text = backend.query(&Query::new().text("Dialog")).expect("query");
    assert_eq!(dialog_text.len(), 1);

    // The tree wraps both roots when an overlay layer is mounted.
    let tree = backend.tree(&TreeRequest::default()).expect("tree");
    assert_eq!(tree.role, "window", "synthetic wrapper root");
    assert_eq!(tree.id, 0, "wrapper id does not collide with node ids");
    assert_eq!(tree.children.len(), 2, "main root and overlay root");
    assert!(find(&tree, "main").is_some(), "main content present");
    assert!(find(&tree, "dialog").is_some(), "overlay content present");

    // Clicking overlay content runs through the same pipeline.
    backend
        .click(&Target::Query {
            query: Query::new().test_id("dialog"),
        })
        .expect("click overlay content");
}

#[test]
fn query_filters_by_role_name_text_and_test_id() {
    let Some(mut app) = app(view! {
        <div class="p-4">
            <button test_id="save" label="Save">"Save"</button>
            <span test_id="greeting">"Hello"</span>
        </div>
    }) else {
        return;
    };
    let mut backend = backend(&mut app);

    let by_id = backend.query(&Query::new().test_id("save")).expect("query");
    assert_eq!(by_id.len(), 1);
    assert_eq!(by_id[0].role, "button");
    assert!(by_id[0].bounds.width > 0.0);

    let by_role = backend.query(&Query::new().role("button")).expect("query");
    assert_eq!(by_role.len(), 1);

    let by_name = backend.query(&Query::new().name("Save")).expect("query");
    assert_eq!(by_name.len(), 1);

    let by_text = backend.query(&Query::new().text("Hello")).expect("query");
    assert_eq!(by_text.len(), 1);
    assert_eq!(by_text[0].role, "static_text");

    let combined = backend
        .query(&Query::new().role("button").name("Save").test_id("save"))
        .expect("query");
    assert_eq!(combined.len(), 1);

    let missing = backend
        .query(&Query::new().test_id("missing"))
        .expect("query");
    assert!(missing.is_empty());
}

#[test]
fn click_runs_through_the_event_pipeline() {
    let Some(mut app) = app(counter_view()) else {
        return;
    };
    let mut backend = backend(&mut app);
    assert!(
        backend
            .query(&Query::new().text("1"))
            .expect("query")
            .is_empty()
    );

    backend
        .click(&Target::Query {
            query: Query::new().test_id("increment"),
        })
        .expect("click");

    let count = backend.query(&Query::new().text("1")).expect("query");
    assert_eq!(count.len(), 1, "the click incremented the counter text");

    // Clicking a missing target fails with a clear error.
    let error = backend
        .click(&Target::Query {
            query: Query::new().test_id("missing"),
        })
        .expect_err("missing target");
    assert!(error.message.contains("missing"), "{}", error.message);
}

#[test]
fn translated_nodes_report_painted_bounds_and_click_there() {
    let presses = signal(0_u32);
    let root = view! {
        <div class="w-[320px] h-[240px]">
            <button
                class="w-[100px] h-[40px] translate-x-[150px]"
                test_id="moved"
                label="Moved"
                on:press={move |_: &mut EventCtx<'_>| presses.set(presses.get() + 1)}
            >
                "Moved"
            </button>
        </div>
    };
    let Some(mut app) = app(root) else {
        return;
    };
    let mut backend = backend(&mut app);
    let tree = backend.tree(&TreeRequest::default()).expect("tree");
    let node = find(&tree, "moved").expect("translated button");
    // Layout box x 0..100; the translate paints it at x 150..250.
    assert_eq!(
        node.bounds.x, 150.0,
        "inspect bounds must include the translate: {:?}",
        node.bounds
    );
    backend
        .click(&Target::Query {
            query: Query::new().test_id("moved"),
        })
        .expect("click");
    assert_eq!(
        presses.get(),
        1,
        "the inspect click must land on the painted position"
    );
}

#[test]
fn type_text_reaches_the_focused_text_input() {
    let Some(mut app) = app(view! {
        <div class="p-4">
            <TextInput test_id="field" class="w-[200px]" />
        </div>
    }) else {
        return;
    };
    let mut backend = backend(&mut app);
    backend
        .click(&Target::Query {
            query: Query::new().test_id("field"),
        })
        .expect("click");
    backend.type_text("hello").expect("type");

    let fields = backend
        .query(&Query::new().test_id("field"))
        .expect("query");
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].value.as_deref(), Some("hello"));
    assert!(fields[0].focused, "the clicked field keeps focus");

    // A named key runs through the same pipeline.
    backend
        .key("Backspace", rui::inspect::ModifierState::default())
        .expect("key");
    let fields = backend
        .query(&Query::new().test_id("field"))
        .expect("query");
    assert_eq!(fields[0].value.as_deref(), Some("hell"));

    let error = backend
        .key("NotAKey", rui::inspect::ModifierState::default())
        .expect_err("unknown key");
    assert!(error.message.contains("NotAKey"), "{}", error.message);
}

#[test]
fn set_class_changes_classes_and_screenshot_size() {
    let Some(mut app) = app(view! {
        <div class="p-4">
            <div test_id="box" class="w-[40px] h-[40px] bg-primary" />
        </div>
    }) else {
        return;
    };
    let mut backend = backend(&mut app);
    let element_request = ScreenshotRequest {
        element: Some(Query::new().test_id("box")),
    };
    let before = backend.screenshot(&element_request).expect("screenshot");
    assert_eq!((before.width, before.height), (40, 40));
    assert!(before.png.starts_with(&[0x89, b'P', b'N', b'G']));

    let result = backend
        .set_class(&SetClassRequest {
            target: Query::new().test_id("box"),
            class: String::from("w-[80px] h-[40px] bg-primary"),
        })
        .expect("set_class");
    assert_eq!(result.class, "w-[80px] h-[40px] bg-primary");
    assert!(result.screenshot.png.starts_with(&[0x89, b'P', b'N', b'G']));

    let tree = backend.tree(&TreeRequest::default()).expect("tree");
    let node = find(&tree, "box").expect("box node");
    assert_eq!(
        node.classes,
        vec![String::from("w-[80px] h-[40px] bg-primary")]
    );

    let after = backend.screenshot(&element_request).expect("screenshot");
    assert_eq!((after.width, after.height), (80, 40));
    assert_ne!(before.png, after.png, "the wider box renders differently");
}

#[test]
fn set_class_without_source_location_fails_with_code() {
    let Some(mut app) = app(div().test_id("plain").child(text("hi"))) else {
        return;
    };
    let mut backend = backend(&mut app);
    let error = backend
        .set_class(&SetClassRequest {
            target: Query::new().test_id("plain"),
            class: String::from("p-4"),
        })
        .expect_err("builder nodes carry no source location");
    assert_eq!(error.code, rui::inspect::RUI8800_NO_SOURCE_LOCATION);
    assert!(
        error.message.contains("source location"),
        "{}",
        error.message
    );
}

#[test]
fn set_class_with_unknown_class_reports_style_warning() {
    let Some(mut app) = app(view! {
        <div test_id="box" class="p-4" />
    }) else {
        return;
    };
    let logs = Arc::new(LogBuffer::new(16));
    let mut backend = HeadlessInspect::new(&mut app, Arc::clone(&logs));
    let error = backend
        .set_class(&SetClassRequest {
            target: Query::new().test_id("box"),
            class: String::from("flx"),
        })
        .expect_err("unknown class");
    assert_eq!(error.code, rui::inspect::RUI8801_CLASS_PATCH_REJECTED);

    let page = backend.logs(&LogsRequest::default()).expect("logs");
    assert!(
        page.entries
            .iter()
            .any(|entry| entry.kind == LogKind::StyleWarning && entry.message.contains("flx")),
        "entries: {:?}",
        page.entries
    );
}

#[test]
fn wait_for_reports_matched_and_pending() {
    let Some(mut app) = app(view! {
        <div class="p-4">
            <button test_id="save" label="Save">"Save"</button>
        </div>
    }) else {
        return;
    };
    let mut backend = backend(&mut app);
    match backend
        .wait_for(&Query::new().test_id("save"))
        .expect("wait_for")
    {
        WaitForOutcome::Matched(element) => {
            assert_eq!(element.test_id.as_deref(), Some("save"));
        }
        WaitForOutcome::Pending => panic!("existing element must match immediately"),
    }
    match backend
        .wait_for(&Query::new().test_id("missing"))
        .expect("wait_for")
    {
        WaitForOutcome::Pending => {}
        WaitForOutcome::Matched(element) => panic!("unexpected match: {element:?}"),
    }
}

#[test]
fn state_lists_named_signals_with_path_filter() {
    let Some(mut app) = app(view! { <div test_id="root" /> }) else {
        return;
    };
    // A named signal owned by the tree owner is what the core enumerates.
    app.tree().owner().with(|| {
        let _counter = signal(7_u32).named("counter");
    });
    let mut backend = backend(&mut app);

    let snapshot = backend.state(&StateRequest::default()).expect("state");
    let counter = snapshot
        .signals
        .iter()
        .find(|signal| signal.path == "counter")
        .expect("named signal is listed");
    assert_eq!(counter.value.to_string(), "7");

    let filtered = backend
        .state(&StateRequest {
            path: Some(String::from("count")),
        })
        .expect("state");
    assert_eq!(filtered.signals.len(), 1);

    let missing = backend
        .state(&StateRequest {
            path: Some(String::from("missing")),
        })
        .expect("state");
    assert!(missing.signals.is_empty());
}

#[test]
fn logs_read_entries_with_cursor() {
    let Some(mut app) = app(view! { <div test_id="root" /> }) else {
        return;
    };
    let logs = Arc::new(LogBuffer::new(16));
    let mut backend = HeadlessInspect::new(&mut app, Arc::clone(&logs));
    logs.push(LogKind::Panic, "boom");
    logs.push(LogKind::StyleWarning, "unknown class flx");

    let page = backend.logs(&LogsRequest::default()).expect("logs");
    assert_eq!(page.entries.len(), 2);
    assert_eq!(page.entries[0].kind, LogKind::Panic);
    assert_eq!(page.entries[1].kind, LogKind::StyleWarning);

    let cursor = page.next_cursor;
    logs.push(LogKind::AccessibilityWarning, "unnamed button");
    let page = backend
        .logs(&LogsRequest {
            cursor: Some(cursor),
            limit: None,
        })
        .expect("logs");
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].kind, LogKind::AccessibilityWarning);
}

/// One HTTP request per connection, like the rui-inspect server tests.
fn exchange(addr: SocketAddr, request: &[u8]) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).expect("connect inspect server");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("read timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .expect("write timeout");
    stream.write_all(request).expect("write request");
    let mut response = Vec::new();
    stream.read_to_end(&mut response).expect("read response");
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("header terminator");
    let head = std::str::from_utf8(&response[..split]).expect("response head");
    let status = head
        .split_whitespace()
        .nth(1)
        .expect("status code")
        .parse()
        .expect("numeric status");
    let body = String::from_utf8_lossy(&response[split + 4..]).to_string();
    (status, body)
}

fn post(addr: SocketAddr, token: Option<&str>, origin: Option<&str>, body: &str) -> Vec<u8> {
    let mut head = format!("POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n", addr.port());
    if let Some(token) = token {
        head.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    if let Some(origin) = origin {
        head.push_str(&format!("Origin: {origin}\r\n"));
    }
    head.push_str(&format!(
        "Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    ));
    let mut request = head.into_bytes();
    request.extend_from_slice(body.as_bytes());
    request
}

/// Runs `requests` on a client thread while the test thread polls the
/// server, and returns the (status, body) pairs in order.
fn run_client(
    server: &mut rui::inspect::HeadlessInspectServer<'_>,
    addr: SocketAddr,
    requests: Vec<Vec<u8>>,
) -> Vec<(u16, String)> {
    type Response = (u16, String);
    let (tx, rx): (mpsc::Sender<Response>, Receiver<Response>) = mpsc::channel();
    let client = thread::spawn(move || {
        for request in requests {
            let response = exchange(addr, &request);
            if tx.send(response).is_err() {
                return;
            }
        }
    });
    let mut responses = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while responses.len() < 6 && Instant::now() < deadline {
        server.poll();
        while let Ok(response) = rx.try_recv() {
            responses.push(response);
        }
        if responses.len() < 6 {
            thread::sleep(Duration::from_millis(1));
        }
    }
    client.join().expect("client thread");
    responses
}

#[test]
fn mcp_session_over_loopback_http_with_token_security() {
    let Some(mut app) = app(counter_view()) else {
        return;
    };
    let logs = Arc::new(LogBuffer::new(16));
    let token = generate_token();
    let backend = HeadlessInspect::new(&mut app, logs);
    let mut server = backend
        .serve(InspectConfig::new(0, token.clone()))
        .expect("inspect server");
    let addr = server.local_addr();

    let initialize = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{},\"clientInfo\":{\"name\":\"inspect-test\",\"version\":\"0\"}}}".to_string();
    let query_increment = "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"query\",\"arguments\":{\"test_id\":\"increment\"}}}".to_string();
    let click_increment = "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"click\",\"arguments\":{\"target\":{\"kind\":\"query\",\"query\":{\"test_id\":\"increment\"}}}}}".to_string();
    let query_count = "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{\"name\":\"query\",\"arguments\":{\"text\":\"1\"}}}".to_string();

    let requests = vec![
        post(addr, Some(&token), None, &initialize),
        post(addr, Some(&token), None, &query_increment),
        post(addr, Some(&token), None, &click_increment),
        post(addr, Some(&token), None, &query_count),
        // Missing token is rejected with 401.
        post(addr, None, None, &query_increment),
        // A foreign origin is rejected with 403 even with a valid token.
        post(
            addr,
            Some(&token),
            Some("http://evil.example"),
            &query_increment,
        ),
    ];
    let responses = run_client(&mut server, addr, requests);
    assert_eq!(responses.len(), 6, "all requests answered: {responses:?}");

    let (status, body) = &responses[0];
    assert_eq!(*status, 200);
    assert!(body.contains("2025-06-18"), "{body}");

    let (status, body) = &responses[1];
    assert_eq!(*status, 200);
    assert!(body.contains("increment"), "{body}");
    assert!(body.contains("button"), "{body}");

    let (status, body) = &responses[2];
    assert_eq!(*status, 200);
    assert!(body.contains("done"), "{body}");

    // The click ran through the event pipeline: the counter text is now "1".
    let (status, body) = &responses[3];
    assert_eq!(*status, 200);
    assert!(
        body.contains("\"text\":\"1\"") || body.contains("\\\"text\\\":\\\"1\\\""),
        "{body}"
    );

    let (status, _) = &responses[4];
    assert_eq!(*status, 401, "missing token must be unauthorized");

    let (status, _) = &responses[5];
    assert_eq!(*status, 403, "foreign origin must be forbidden");

    server.shutdown();
}
