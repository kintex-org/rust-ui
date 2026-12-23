//! Gate integration tests for milestones M3 and M4: the reference registry
//! components rendered together, a full agent flow driven only through the
//! inspect JSON-RPC/MCP API, and a hot-reload class patch visible in the
//! inspect tree.
//!
//! The registry components are included verbatim from `registry/items/`, the
//! same way `fixtures/registry-fixture` compiles them, so this crate fails to
//! build when a registry component stops compiling. The macros check their
//! class literals against `crates/rui/theme.toml`, which adds the registry
//! color tokens on top of the built-in defaults.
//!
//! GPU-dependent tests skip when no wgpu adapter is available, unless `CI`
//! or `RUI_REQUIRE_GPU` is set.

use rui::test::HeadlessApp;
use rui::{Size, View, view};

/// The reference registry sources, included verbatim like in
/// `fixtures/registry-fixture`. `app-shell` imports its sibling components from
/// `super`, so all modules live under this one parent.
#[allow(dead_code)] // one app uses a part of the copied components
mod registry {
    pub mod button {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../registry/items/button.rs"
        ));
    }
    pub mod input {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../registry/items/input.rs"
        ));
    }
    pub mod dialog {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../registry/items/dialog.rs"
        ));
    }
    pub mod dropdown_menu {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../registry/items/dropdown-menu.rs"
        ));
    }
    pub mod select {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../registry/items/select.rs"
        ));
    }
    pub mod toast {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../registry/items/toast.rs"
        ));
    }
    pub mod tooltip {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../registry/items/tooltip.rs"
        ));
    }
    pub mod app_shell {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../registry/items/app-shell.rs"
        ));
    }
}

fn app(root: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(640.0, 480.0), 1.0, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless gate test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless gate test: {error}");
            None
        }
    }
}

/// Renders the dialog, dropdown-menu, select, tooltip and toast components
/// plus the app-shell block together in one window.
fn gallery() -> impl View {
    view! {
        <div class="flex flex-col gap-4 p-4">
            {registry::dialog::default()}
            {registry::dropdown_menu::default()}
            {registry::select::default()}
            {registry::tooltip::default()}
            {registry::toast::default()}
            {registry::app_shell::default()}
        </div>
    }
}

#[test]
fn registry_components_render_together_and_are_queryable() {
    let Some(mut app) = app(gallery()) else {
        return;
    };

    // The real layout, text and render pipeline runs over the whole gallery.
    let image = app.screenshot().expect("gallery screenshot");
    assert_eq!((image.width, image.height), (640, 480));

    // Every component is queryable through the semantic tree.
    let buttons = app
        .query(&rui::test::Query::by_role(rui::AccessRole::Button))
        .expect("query buttons");
    assert!(!buttons.is_empty(), "the gallery mounts buttons");

    for (label, component) in [
        ("Open dialog", "dialog"),
        ("Open menu", "dropdown-menu"),
        ("Workspace", "select"),
        ("Help", "tooltip"),
    ] {
        let found = app
            .query(&rui::test::Query::by_name(label))
            .unwrap_or_else(|error| panic!("query {component} failed: {error}"));
        assert!(
            !found.is_empty(),
            "the {component} component is queryable by name {label:?}"
        );
    }
    for (text, component) in [("Notify", "toast"), ("Acme Inc", "app-shell")] {
        let found = app
            .query(&rui::test::Query::by_text(text))
            .unwrap_or_else(|error| panic!("query {component} failed: {error}"));
        assert!(
            !found.is_empty(),
            "the {component} component is queryable by text {text:?}"
        );
    }
}

#[cfg(all(debug_assertions, feature = "inspect"))]
mod inspect_flow {
    //! The acceptance criterion "an agent completes a UI task via
    //! MCP only": the whole flow runs through JSON-RPC tools/call over
    //! loopback HTTP with the session token, never by touching the app
    //! directly.

    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};
    use std::sync::Arc;
    use std::sync::mpsc::{self, Receiver};
    use std::thread;
    use std::time::{Duration, Instant};

    use rui::core::events::EventCtx;
    use rui::inspect::{
        HeadlessInspect, HeadlessInspectServer, InspectConfig, LogBuffer, generate_token,
    };
    use rui::prelude::*;
    use rui::primitives::text_input::{TextInput, TextInputProps};
    use rui::test::HeadlessApp;
    use rui::{Size, signal, text, view};

    use super::registry;

    fn app(root: impl View) -> Option<HeadlessApp> {
        match HeadlessApp::new(Size::new(640.0, 480.0), 1.0, root) {
            Ok(app) => Some(app),
            Err(error) => {
                if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some()
                {
                    panic!("headless inspect gate test requires a wgpu adapter: {error}");
                }
                eprintln!("skipping headless inspect gate test: {error}");
                None
            }
        }
    }

    /// A small task app: a counter button, a text input, and a registry
    /// dialog that an agent opens through the inspect API.
    fn task_view() -> impl View {
        let count = signal(0_u32);
        let open = signal(false);
        view! {
            <div class="flex flex-col gap-2 p-4">
                <button
                    class="rounded-lg bg-primary px-4 py-2"
                    test_id="increment"
                    role="button"
                    label="Increment"
                    on:press={move |_: &mut EventCtx<'_>| count.set(count.get() + 1)}
                >
                    "Increment"
                </button>
                <span test_id="count">{move || text(count.get().to_string())}</span>
                <TextInput test_id="draft" label="Message" class="w-[200px]" />
                <registry::dialog::Dialog
                    open={open}
                    on_open_change={move |next: bool| open.set(next)}
                >
                    <registry::dialog::DialogTrigger label="Open dialog">
                        "Open dialog"
                    </registry::dialog::DialogTrigger>
                    <registry::dialog::DialogOverlay />
                    <registry::dialog::DialogContent content={move || view! {
                        <>
                            <registry::dialog::DialogTitle>"Gate dialog"</registry::dialog::DialogTitle>
                            <registry::dialog::DialogClose label="Cancel">"Cancel"</registry::dialog::DialogClose>
                        </>
                    }} />
                </registry::dialog::Dialog>
            </div>
        }
    }

    /// One HTTP request per connection, like the rui-inspect server tests.
    fn exchange(addr: SocketAddr, request: &[u8]) -> (u16, String) {
        let mut stream = TcpStream::connect(addr).expect("connect inspect server");
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .expect("read timeout");
        stream
            .set_write_timeout(Some(Duration::from_secs(30)))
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

    fn post(addr: SocketAddr, token: Option<&str>, body: &str) -> Vec<u8> {
        let mut head = format!("POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n", addr.port());
        if let Some(token) = token {
            head.push_str(&format!("Authorization: Bearer {token}\r\n"));
        }
        head.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        ));
        let mut request = head.into_bytes();
        request.extend_from_slice(body.as_bytes());
        request
    }

    fn call(id: u64, name: &str, arguments: &str) -> String {
        format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"method\":\"tools/call\",\"params\":{{\"name\":\"{name}\",\"arguments\":{arguments}}}}}"
        )
    }

    /// Runs `requests` on a client thread while the test thread polls the
    /// server, and returns the (status, body) pairs in order.
    fn run_client(
        server: &mut HeadlessInspectServer<'_>,
        addr: SocketAddr,
        requests: Vec<Vec<u8>>,
    ) -> Vec<(u16, String)> {
        type Response = (u16, String);
        let expected = requests.len();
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
        let deadline = Instant::now() + Duration::from_secs(120);
        while responses.len() < expected && Instant::now() < deadline {
            server.poll();
            while let Ok(response) = rx.try_recv() {
                responses.push(response);
            }
            if responses.len() < expected {
                thread::sleep(Duration::from_millis(1));
            }
        }
        client.join().expect("client thread");
        responses
    }

    /// The inner text of a tool result appears JSON-escaped inside the
    /// JSON-RPC response body; accept both forms.
    fn body_mentions(body: &str, needle: &str) -> bool {
        body.contains(needle) || body.contains(&needle.replace('"', "\\\""))
    }

    #[test]
    fn agent_completes_a_ui_task_via_mcp_only() {
        let Some(mut app) = app(task_view()) else {
            return;
        };
        let logs = Arc::new(LogBuffer::new(16));
        let token = generate_token();
        let backend = HeadlessInspect::new(&mut app, logs);
        let mut server = backend
            .serve(InspectConfig::new(0, token.clone()))
            .expect("inspect server");
        let addr = server.local_addr();

        let initialize = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{},\"clientInfo\":{\"name\":\"gate-test\",\"version\":\"0\"}}}".to_string();
        let requests = vec![
            // 1. List the tree.
            post(addr, Some(&token), &initialize),
            post(addr, Some(&token), &call(2, "tree", "{}")),
            // 2. Query the button by role and label.
            post(
                addr,
                Some(&token),
                &call(3, "query", "{\"role\":\"button\",\"name\":\"Increment\"}"),
            ),
            // 3. Click it.
            post(
                addr,
                Some(&token),
                &call(
                    4,
                    "click",
                    "{\"target\":{\"kind\":\"query\",\"query\":{\"test_id\":\"increment\"}}}",
                ),
            ),
            // The click ran through the event pipeline: the counter is "1".
            post(addr, Some(&token), &call(5, "query", "{\"text\":\"1\"}")),
            // 4. Type into the text input (click focuses it first).
            post(
                addr,
                Some(&token),
                &call(
                    6,
                    "click",
                    "{\"target\":{\"kind\":\"query\",\"query\":{\"test_id\":\"draft\"}}}",
                ),
            ),
            post(
                addr,
                Some(&token),
                &call(7, "type", "{\"text\":\"hello gate\"}"),
            ),
            post(
                addr,
                Some(&token),
                &call(8, "query", "{\"test_id\":\"draft\"}"),
            ),
            // 5. Open the dialog through its trigger.
            post(
                addr,
                Some(&token),
                &call(
                    9,
                    "click",
                    "{\"target\":{\"kind\":\"query\",\"query\":{\"role\":\"button\",\"name\":\"Open dialog\"}}}",
                ),
            ),
            post(
                addr,
                Some(&token),
                &call(10, "query", "{\"role\":\"dialog\"}"),
            ),
            // 6. Take a screenshot.
            post(addr, Some(&token), &call(11, "screenshot", "{}")),
            // 7. Read the logs.
            post(addr, Some(&token), &call(12, "logs", "{}")),
            // A request without the token is rejected as a real client would
            // expect.
            post(
                addr,
                None,
                &call(13, "query", "{\"test_id\":\"increment\"}"),
            ),
        ];
        let responses = run_client(&mut server, addr, requests);
        assert_eq!(responses.len(), 13, "all requests answered: {responses:?}");

        let (status, body) = &responses[0];
        assert_eq!(*status, 200);
        assert!(body.contains("2025-06-18"), "{body}");

        // 1. The tree lists the task app.
        let (status, body) = &responses[1];
        assert_eq!(*status, 200);
        assert!(body_mentions(body, "\"role\":\"button\""), "{body}");
        assert!(body_mentions(body, "Increment"), "{body}");

        // 2. The button is found by role and label.
        let (status, body) = &responses[2];
        assert_eq!(*status, 200);
        assert!(body_mentions(body, "\"name\":\"Increment\""), "{body}");

        // 3. The click succeeded and incremented the counter.
        let (status, body) = &responses[3];
        assert_eq!(*status, 200);
        assert!(body_mentions(body, "\"result\":\"done\""), "{body}");
        let (status, body) = &responses[4];
        assert_eq!(*status, 200);
        assert!(
            body_mentions(body, "\"text\":\"1\""),
            "the click incremented the counter: {body}"
        );

        // 4. The typed text reached the input.
        let (status, body) = &responses[7];
        assert_eq!(*status, 200);
        assert!(
            body_mentions(body, "\"value\":\"hello gate\""),
            "the input holds the typed text: {body}"
        );

        // 5. The dialog opened and is queryable by role.
        let (status, body) = &responses[9];
        assert_eq!(*status, 200);
        assert!(
            body_mentions(body, "\"role\":\"dialog\""),
            "the dialog is open: {body}"
        );
        assert!(body_mentions(body, "Gate dialog"), "{body}");

        // 6. The screenshot returns a PNG image.
        let (status, body) = &responses[10];
        assert_eq!(*status, 200);
        assert!(body.contains("\"type\":\"image\""), "{body}");
        assert!(body.contains("\"mimeType\":\"image/png\""), "{body}");

        // 7. The logs answer with an entries page.
        let (status, body) = &responses[11];
        assert_eq!(*status, 200);
        assert!(body_mentions(body, "\"entries\":"), "{body}");

        // The unauthenticated request was rejected.
        let (status, _) = &responses[12];
        assert_eq!(*status, 401, "missing token must be unauthorized");

        server.shutdown();
    }
}

#[cfg(all(debug_assertions, feature = "inspect", feature = "hot-reload"))]
mod hot_reload_inspect {
    //! A class patch applied through the hot-reload path (`patches_for` +
    //! `HotUpdate::apply`, the same path `cargo rui dev` drives) must be
    //! visible in the inspect tree.

    use std::sync::Arc;

    use rui::hot_reload::patches_for;
    use rui::inspect::{HeadlessInspect, InspectBackend, LogBuffer, Query, TreeRequest};
    use rui::test::HeadlessApp;
    use rui::{Size, signal};

    mod fixture {
        include!("fixtures/hot_reload_baseline.rs");
    }

    const BASELINE: &str = include_str!("fixtures/hot_reload_baseline.rs");
    const CLASS_EDIT: &str = include_str!("fixtures/hot_reload_current.rs");

    fn find_class(node: &rui::inspect::TreeNode, needle: &str) -> bool {
        if node.classes.iter().any(|class| class == needle) {
            return true;
        }
        node.children.iter().any(|child| find_class(child, needle))
    }

    #[test]
    fn hot_reload_class_patch_is_visible_in_the_inspect_tree() {
        let open = signal(true);
        let mut app = match HeadlessApp::new(Size::new(320.0, 240.0), 1.0, fixture::panel(open)) {
            Ok(app) => app,
            Err(error) => {
                if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some()
                {
                    panic!("headless gate test requires a wgpu adapter: {error}");
                }
                eprintln!("skipping headless gate test: {error}");
                return;
            }
        };
        let file = app
            .tree()
            .nodes()
            .filter_map(|node| node.source_location())
            .map(|location| location.file.to_string())
            .next()
            .expect("the fixture carries source locations");

        // Apply the class edit through the hot-reload path.
        let update = patches_for(&file, BASELINE, CLASS_EDIT);
        assert!(
            matches!(update, rui::hot_reload::HotUpdate::Patches(_)),
            "{update:?}"
        );
        let report = update.apply(app.tree_mut());
        assert!(report.is_complete(), "{report:?}");

        // The inspect tree shows the patched classes and texts.
        let logs = Arc::new(LogBuffer::new(16));
        let mut backend = HeadlessInspect::new(&mut app, logs);
        let tree = backend.tree(&TreeRequest::default()).expect("tree");
        assert!(
            find_class(&tree, "grid gap-6 p-6"),
            "the patched container class is visible: {tree:?}"
        );
        assert!(
            find_class(&tree, "flex flex-col gap-4"),
            "the patched root class is visible: {tree:?}"
        );
        assert!(
            !find_class(&tree, "flex items-center gap-2 p-2"),
            "the baseline class is gone: {tree:?}"
        );
        let new_matches = backend.query(&Query::new().text("New")).expect("query");
        assert_eq!(new_matches.len(), 1, "the patched text is queryable");
        let old_matches = backend.query(&Query::new().text("Old")).expect("query");
        assert!(old_matches.is_empty(), "the baseline text is gone");
    }
}
