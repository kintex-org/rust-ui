//! Loopback integration tests for the inspect HTTP/MCP server.
//!
//! The real transport exists only with debug assertions and the default
//! `server` feature; other builds get the disabled stub (covered by
//! `tests/disabled_stub.rs`), so these tests compile only there.

#![cfg(all(debug_assertions, feature = "server"))]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rui_inspect::{
    BackendError, Element, InspectBackend, InspectConfig, InspectError, InspectLimits,
    InspectServer, LogBuffer, LogKind, LogsPage, LogsRequest, ModifierState, Query, Rect,
    Screenshot, ScreenshotRequest, SetClassRequest, SetClassResult, SignalValue, SourceLocation,
    StateRequest, StateSnapshot, Target, TreeNode, TreeRequest, WaitForOutcome, constant_time_eq,
    generate_token,
};
use serde_json::{Value, json};

const PNG_SIGNATURE: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
const PNG_SIGNATURE_BASE64: &str = "iVBORw0KGgo=";

fn fixture_elements() -> Vec<Element> {
    vec![
        Element {
            id: 1,
            role: String::from("generic"),
            name: None,
            text: None,
            value: None,
            text_selection: None,
            test_id: Some(String::from("root")),
            bounds: Rect::new(0.0, 0.0, 320.0, 200.0),
            focused: false,
            disabled: false,
        },
        Element {
            id: 2,
            role: String::from("button"),
            name: Some(String::from("Increment")),
            text: None,
            value: None,
            text_selection: None,
            test_id: Some(String::from("increment")),
            bounds: Rect::new(10.0, 20.0, 100.0, 30.0),
            focused: false,
            disabled: false,
        },
        Element {
            id: 3,
            role: String::from("static_text"),
            name: Some(String::from("Count")),
            text: Some(String::from("0")),
            value: Some(String::from("0")),
            text_selection: None,
            test_id: Some(String::from("count")),
            bounds: Rect::new(10.0, 60.0, 40.0, 20.0),
            focused: false,
            disabled: false,
        },
        Element {
            id: 4,
            role: String::from("button"),
            name: Some(String::from("Deferred")),
            text: None,
            value: None,
            text_selection: None,
            test_id: Some(String::from("eventual")),
            bounds: Rect::new(10.0, 90.0, 90.0, 30.0),
            focused: false,
            disabled: false,
        },
        Element {
            id: 5,
            role: String::from("generic"),
            name: None,
            text: None,
            value: None,
            text_selection: None,
            test_id: Some(String::from("card")),
            bounds: Rect::new(120.0, 20.0, 120.0, 80.0),
            focused: false,
            disabled: false,
        },
        Element {
            id: 6,
            role: String::from("button"),
            name: Some(String::from("Gated")),
            text: None,
            value: None,
            text_selection: None,
            test_id: Some(String::from("gated")),
            bounds: Rect::new(120.0, 120.0, 80.0, 30.0),
            focused: false,
            disabled: false,
        },
    ]
}

fn matches(query: &Query, element: &Element) -> bool {
    query
        .role
        .as_deref()
        .is_none_or(|role| element.role == role)
        && query
            .name
            .as_deref()
            .is_none_or(|name| element.name.as_deref() == Some(name))
        && query
            .text
            .as_deref()
            .is_none_or(|text| element.text.as_deref() == Some(text))
        && query
            .test_id
            .as_deref()
            .is_none_or(|test_id| element.test_id.as_deref() == Some(test_id))
}

fn fixture_tree() -> TreeNode {
    TreeNode {
        id: 1,
        role: String::from("generic"),
        name: Some(String::from("Root")),
        text: None,
        value: None,
        test_id: Some(String::from("root")),
        classes: vec![String::from("flex"), String::from("bg-zinc-100")],
        bounds: Rect::new(0.0, 0.0, 320.0, 200.0),
        focused: false,
        disabled: false,
        hidden: false,
        source: Some(SourceLocation {
            file: String::from("src/ui.rs"),
            line: 12,
            column: Some(5),
        }),
        children: vec![TreeNode {
            id: 2,
            role: String::from("button"),
            name: Some(String::from("Increment")),
            text: None,
            value: None,
            test_id: Some(String::from("increment")),
            classes: vec![String::from("rounded-lg")],
            bounds: Rect::new(10.0, 20.0, 100.0, 30.0),
            focused: true,
            disabled: false,
            hidden: false,
            source: Some(SourceLocation {
                file: String::from("src/ui.rs"),
                line: 15,
                column: None,
            }),
            children: Vec::new(),
        }],
    }
}

fn truncate_tree(node: &TreeNode, depth: u32, max_depth: Option<u32>) -> TreeNode {
    let mut copy = node.clone();
    if max_depth.is_some_and(|max| depth >= max) {
        copy.children.clear();
    } else {
        copy.children = copy
            .children
            .iter()
            .map(|child| truncate_tree(child, depth + 1, max_depth))
            .collect();
    }
    copy
}

struct FakeState {
    calls: Vec<String>,
    logs: Arc<LogBuffer>,
    wait_pending: u32,
    wait_calls: usize,
    wait_gate: bool,
    last_click: Option<Target>,
    last_type: Option<String>,
    last_key: Option<(String, ModifierState)>,
    last_scroll: Option<(Target, f32, f32)>,
    last_drag: Option<(Target, Target, u32)>,
    last_screenshot: Option<ScreenshotRequest>,
    last_state: Option<StateRequest>,
    last_set_class: Option<SetClassRequest>,
}

impl FakeState {
    fn new(logs: Arc<LogBuffer>) -> Self {
        Self {
            calls: Vec::new(),
            logs,
            wait_pending: 0,
            wait_calls: 0,
            wait_gate: true,
            last_click: None,
            last_type: None,
            last_key: None,
            last_scroll: None,
            last_drag: None,
            last_screenshot: None,
            last_state: None,
            last_set_class: None,
        }
    }
}

struct SharedFake {
    state: Mutex<FakeState>,
    cv: Condvar,
}

impl SharedFake {
    fn lock(&self) -> MutexGuard<'_, FakeState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn notify(&self) {
        self.cv.notify_all();
    }

    fn wait_until(&self, predicate: impl Fn(&FakeState) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut state = self.lock();
        while !predicate(&state) {
            let now = Instant::now();
            assert!(
                now < deadline,
                "timed out waiting for fake backend condition"
            );
            let (guard, _) = self
                .cv
                .wait_timeout(state, deadline.saturating_duration_since(now))
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state = guard;
        }
    }
}

struct FakeBackend {
    shared: Arc<SharedFake>,
}

impl InspectBackend for FakeBackend {
    fn tree(&mut self, request: &TreeRequest) -> Result<TreeNode, BackendError> {
        let mut state = self.shared.lock();
        state.calls.push(String::from("tree"));
        let max_depth = request.max_depth;
        drop(state);
        self.shared.notify();
        Ok(truncate_tree(&fixture_tree(), 0, max_depth))
    }

    fn query(&mut self, query: &Query) -> Result<Vec<Element>, BackendError> {
        let mut state = self.shared.lock();
        state.calls.push(String::from("query"));
        drop(state);
        self.shared.notify();
        if query.test_id.as_deref() == Some("fail") {
            return Err(BackendError::new("forced backend failure"));
        }
        if query.test_id.as_deref() == Some("none") {
            return Ok(Vec::new());
        }
        Ok(fixture_elements()
            .into_iter()
            .filter(|element| matches(query, element))
            .collect())
    }

    fn click(&mut self, target: &Target) -> Result<(), BackendError> {
        let mut state = self.shared.lock();
        state.calls.push(String::from("click"));
        state.last_click = Some(target.clone());
        drop(state);
        self.shared.notify();
        if let Target::Query { query } = target
            && query.test_id.as_deref() == Some("fail")
        {
            return Err(BackendError::new("cannot click missing element"));
        }
        Ok(())
    }

    fn type_text(&mut self, text: &str) -> Result<(), BackendError> {
        let mut state = self.shared.lock();
        state.calls.push(String::from("type"));
        state.last_type = Some(text.to_string());
        drop(state);
        self.shared.notify();
        Ok(())
    }

    fn key(&mut self, key: &str, modifiers: ModifierState) -> Result<(), BackendError> {
        let mut state = self.shared.lock();
        state.calls.push(String::from("key"));
        state.last_key = Some((key.to_string(), modifiers));
        drop(state);
        self.shared.notify();
        Ok(())
    }

    fn scroll(&mut self, target: &Target, dx: f32, dy: f32) -> Result<(), BackendError> {
        let mut state = self.shared.lock();
        state.calls.push(String::from("scroll"));
        state.last_scroll = Some((target.clone(), dx, dy));
        drop(state);
        self.shared.notify();
        Ok(())
    }

    fn drag(&mut self, from: &Target, to: &Target, steps: u32) -> Result<(), BackendError> {
        let mut state = self.shared.lock();
        state.calls.push(String::from("drag"));
        state.last_drag = Some((from.clone(), to.clone(), steps));
        drop(state);
        self.shared.notify();
        Ok(())
    }

    fn screenshot(&mut self, request: &ScreenshotRequest) -> Result<Screenshot, BackendError> {
        let mut state = self.shared.lock();
        state.calls.push(String::from("screenshot"));
        state.last_screenshot = Some(request.clone());
        drop(state);
        self.shared.notify();
        Ok(Screenshot {
            width: 2,
            height: 1,
            png: PNG_SIGNATURE.to_vec(),
        })
    }

    fn state(&mut self, request: &StateRequest) -> Result<StateSnapshot, BackendError> {
        let mut state = self.shared.lock();
        state.calls.push(String::from("state"));
        state.last_state = Some(request.clone());
        drop(state);
        self.shared.notify();
        let all = vec![
            SignalValue {
                path: String::from("Counter.count"),
                value: json!(3),
            },
            SignalValue {
                path: String::from("Counter.dark"),
                value: json!(false),
            },
        ];
        let signals = match &request.path {
            Some(path) => all
                .into_iter()
                .filter(|signal| signal.path.contains(path.as_str()))
                .collect(),
            None => all,
        };
        Ok(StateSnapshot { signals })
    }

    fn set_class(&mut self, request: &SetClassRequest) -> Result<SetClassResult, BackendError> {
        let mut state = self.shared.lock();
        state.calls.push(String::from("set_class"));
        state.last_set_class = Some(request.clone());
        drop(state);
        self.shared.notify();
        Ok(SetClassResult {
            element_id: 5,
            class: request.class.clone(),
            screenshot: Screenshot {
                width: 2,
                height: 1,
                png: PNG_SIGNATURE.to_vec(),
            },
        })
    }

    fn wait_for(&mut self, query: &Query) -> Result<WaitForOutcome, BackendError> {
        let mut state = self.shared.lock();
        state.calls.push(String::from("wait_for"));
        state.wait_calls += 1;
        if query.test_id.as_deref() == Some("never") {
            drop(state);
            self.shared.notify();
            return Ok(WaitForOutcome::Pending);
        }
        if query.test_id.as_deref() == Some("gated") && state.wait_gate {
            drop(state);
            self.shared.notify();
            return Ok(WaitForOutcome::Pending);
        }
        if state.wait_pending > 0 {
            state.wait_pending -= 1;
            drop(state);
            self.shared.notify();
            return Ok(WaitForOutcome::Pending);
        }
        let matched: Vec<Element> = fixture_elements()
            .into_iter()
            .filter(|element| matches(query, element))
            .collect();
        drop(state);
        self.shared.notify();
        if matched.len() == 1 {
            Ok(WaitForOutcome::Matched(matched[0].clone()))
        } else {
            Ok(WaitForOutcome::Pending)
        }
    }

    fn logs(&mut self, request: &LogsRequest) -> Result<LogsPage, BackendError> {
        let mut state = self.shared.lock();
        state.calls.push(String::from("logs"));
        let logs = Arc::clone(&state.logs);
        drop(state);
        self.shared.notify();
        Ok(logs.read(request))
    }
}

enum UiEvent {
    Wake,
    Stop,
}

struct Harness {
    addr: SocketAddr,
    token: String,
    shared: Arc<SharedFake>,
    logs: Arc<LogBuffer>,
    stop: Sender<UiEvent>,
    join: Option<JoinHandle<()>>,
}

impl Harness {
    fn start(limits: InspectLimits) -> Self {
        let token = generate_token();
        let config = InspectConfig::new(0, token.clone());
        let (sender, receiver) = mpsc::channel::<UiEvent>();
        let wake_sender = Arc::new(Mutex::new(sender.clone()));
        let server = InspectServer::start_with_limits(config, limits, move || {
            let sender = wake_sender
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let _ = sender.send(UiEvent::Wake);
        })
        .expect("start inspect server");
        let addr = server.local_addr();
        let logs = Arc::new(LogBuffer::new(4));
        let shared = Arc::new(SharedFake {
            state: Mutex::new(FakeState::new(Arc::clone(&logs))),
            cv: Condvar::new(),
        });
        let backend = FakeBackend {
            shared: Arc::clone(&shared),
        };
        let join = thread::spawn(move || {
            let mut server = server;
            let mut backend = backend;
            loop {
                while server.poll(&mut backend) > 0 {}
                match receiver.recv() {
                    Ok(UiEvent::Wake) => continue,
                    Ok(UiEvent::Stop) | Err(_) => break,
                }
            }
            server.shutdown();
        });
        Self {
            addr,
            token,
            shared,
            logs,
            stop: sender,
            join: Some(join),
        }
    }

    fn host(&self) -> String {
        format!("127.0.0.1:{}", self.addr.port())
    }

    fn request(&self, method: &str, path: &str, body: &Value) -> HttpResponse {
        self.request_custom(
            method,
            path,
            Some(&self.host()),
            None,
            Some(&self.token),
            Some("2025-06-18"),
            &serde_json::to_vec(body).unwrap(),
            &[],
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn request_custom(
        &self,
        method: &str,
        path: &str,
        host: Option<&str>,
        origin: Option<&str>,
        token: Option<&str>,
        protocol_version: Option<&str>,
        body: &[u8],
        extra_headers: &[(&str, &str)],
        allow_write_error: bool,
    ) -> HttpResponse {
        let mut head = format!("{method} {path} HTTP/1.1\r\n");
        if let Some(host) = host {
            head.push_str(&format!("Host: {host}\r\n"));
        }
        if let Some(origin) = origin {
            head.push_str(&format!("Origin: {origin}\r\n"));
        }
        if let Some(token) = token {
            head.push_str(&format!("Authorization: Bearer {token}\r\n"));
        }
        head.push_str("Content-Type: application/json\r\n");
        if let Some(version) = protocol_version {
            head.push_str(&format!("MCP-Protocol-Version: {version}\r\n"));
        }
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
        for (name, value) in extra_headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str("\r\n");
        let mut request = head.into_bytes();
        request.extend_from_slice(body);
        exchange(self.addr, &request, allow_write_error)
    }

    fn rpc(&self, method: &str, params: Option<Value>) -> HttpResponse {
        let mut body = json!({ "jsonrpc": "2.0", "id": 1, "method": method });
        if let Some(params) = params {
            body["params"] = params;
        }
        self.request("POST", "/mcp", &body)
    }

    fn call_tool(&self, name: &str, arguments: Value) -> Value {
        let response = self.rpc(
            "tools/call",
            Some(json!({ "name": name, "arguments": arguments })),
        );
        assert_eq!(response.status, 200, "tool {name} HTTP status");
        let body = response.json();
        assert!(
            body.get("error").is_none(),
            "tool {name} returned JSON-RPC error: {body}"
        );
        body["result"].clone()
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = self.stop.send(UiEvent::Stop);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

struct HttpResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpResponse {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|error| {
            panic!(
                "invalid JSON response body ({error}): {}",
                String::from_utf8_lossy(&self.body)
            )
        })
    }
}

fn exchange(addr: SocketAddr, request: &[u8], allow_write_error: bool) -> HttpResponse {
    let mut stream = TcpStream::connect(addr).expect("connect inspect server");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("read timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .expect("write timeout");
    if allow_write_error {
        let _ = stream.write_all(request);
    } else {
        stream.write_all(request).expect("write request");
    }
    let mut response = Vec::new();
    stream.read_to_end(&mut response).expect("read response");
    parse_response(&response)
}

fn parse_response(bytes: &[u8]) -> HttpResponse {
    let split = bytes
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .unwrap_or_else(|| {
            panic!(
                "response has no header terminator: {}",
                String::from_utf8_lossy(bytes)
            )
        });
    let head = std::str::from_utf8(&bytes[..split]).expect("response head UTF-8");
    let mut lines = head.split("\r\n");
    let status_line = lines.next().expect("status line");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .expect("status code")
        .parse()
        .expect("numeric status");
    let headers = lines
        .filter_map(|line| {
            line.split_once(':')
                .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
        })
        .collect();
    HttpResponse {
        status,
        headers,
        body: bytes[split + 4..].to_vec(),
    }
}

fn rpc_body(id: impl Into<Value>, method: &str, params: Option<Value>) -> Value {
    let id = id.into();
    let mut body = json!({ "jsonrpc": "2.0", "id": id, "method": method });
    if let Some(params) = params {
        body["params"] = params;
    }
    body
}

fn post_bytes(addr: SocketAddr, token: &str, body: &Value) -> Vec<u8> {
    let bytes = serde_json::to_vec(body).unwrap();
    let mut request = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        addr.port(),
        token,
        bytes.len()
    )
    .into_bytes();
    request.extend_from_slice(&bytes);
    request
}

#[test]
fn mcp_handshake_and_tool_listing() {
    let harness = Harness::start(InspectLimits::default());
    let init = harness.rpc(
        "initialize",
        Some(json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "test", "version": "1" }
        })),
    );
    assert_eq!(init.status, 200);
    let init = init.json();
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], "rui-inspect");
    assert!(init["result"]["capabilities"]["tools"].is_object());

    let fallback = harness
        .rpc(
            "initialize",
            Some(json!({ "protocolVersion": "1999-01-01", "capabilities": {} })),
        )
        .json();
    assert_eq!(fallback["result"]["protocolVersion"], "2025-06-18");

    let notification = harness.request(
        "POST",
        "/mcp",
        &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    );
    assert_eq!(notification.status, 202);
    assert!(notification.body.is_empty());
    let unknown_notification = harness.request(
        "POST",
        "/mcp",
        &json!({ "jsonrpc": "2.0", "method": "notifications/other" }),
    );
    assert_eq!(unknown_notification.status, 202);
    assert!(unknown_notification.body.is_empty());

    let ping = harness.rpc("ping", None);
    assert_eq!(ping.status, 200);
    assert_eq!(ping.json()["result"], json!({}));

    let list = harness.rpc("tools/list", None).json();
    let tools = list["result"]["tools"].as_array().expect("tools array");
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().expect("tool name"))
        .collect();
    for expected in [
        "tree",
        "query",
        "click",
        "type",
        "key",
        "scroll",
        "drag",
        "screenshot",
        "state",
        "set_class",
        "wait_for",
        "logs",
    ] {
        assert!(names.contains(&expected), "missing tool {expected}");
    }
    assert_eq!(names.len(), 12);
    for tool in tools {
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert!(
            tool["description"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
        );
    }
    let query_tool = tools
        .iter()
        .find(|tool| tool["name"] == "query")
        .expect("query tool");
    assert!(query_tool["inputSchema"]["properties"]["role"]["enum"].is_array());
}

#[test]
fn every_tool_dispatches_to_the_backend() {
    let harness = Harness::start(InspectLimits::default());

    let tree = harness.call_tool("tree", json!({}));
    let tree_text = tree["content"][0]["text"].as_str().expect("tree text");
    let tree_value: Value = serde_json::from_str(tree_text).expect("tree JSON");
    assert_eq!(tree_value["role"], "generic");
    assert_eq!(tree_value["classes"][0], "flex");
    assert_eq!(tree_value["source"]["file"], "src/ui.rs");
    assert_eq!(tree_value["bounds"]["width"], 320.0);
    assert_eq!(tree_value["children"].as_array().unwrap().len(), 1);
    let shallow = harness.call_tool("tree", json!({ "max_depth": 0 }));
    let shallow_value: Value =
        serde_json::from_str(shallow["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(shallow_value["children"].as_array().unwrap().is_empty());

    let query = harness.call_tool("query", json!({ "role": "button", "test_id": "increment" }));
    let query_value: Value =
        serde_json::from_str(query["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(query_value["result"], "query");
    assert_eq!(query_value["elements"].as_array().unwrap().len(), 1);
    assert_eq!(query_value["elements"][0]["name"], "Increment");
    assert_eq!(query_value["elements"][0]["bounds"]["height"], 30.0);

    let click = harness.call_tool(
        "click",
        json!({ "target": { "kind": "point", "x": 10.0, "y": 20.0 } }),
    );
    let click_value: Value =
        serde_json::from_str(click["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(click_value["result"], "done");

    harness.call_tool("type", json!({ "text": "hello" }));
    harness.call_tool(
        "key",
        json!({ "key": "Enter", "modifiers": { "shift": true } }),
    );
    harness.call_tool(
        "scroll",
        json!({ "target": { "kind": "point", "x": 5.0, "y": 6.0 }, "dx": 1.5, "dy": 42.0 }),
    );
    harness.call_tool(
        "drag",
        json!({
            "from": { "kind": "point", "x": 1.0, "y": 2.0 },
            "to": { "kind": "point", "x": 30.0, "y": 40.0 },
            "steps": 7
        }),
    );

    let screenshot = harness.call_tool("screenshot", json!({}));
    assert_eq!(screenshot["content"][0]["type"], "image");
    assert_eq!(screenshot["content"][0]["mimeType"], "image/png");
    assert_eq!(screenshot["content"][0]["data"], PNG_SIGNATURE_BASE64);

    let element_shot = harness.call_tool("screenshot", json!({ "element": { "test_id": "card" } }));
    assert_eq!(element_shot["content"][0]["data"], PNG_SIGNATURE_BASE64);

    let state = harness.call_tool("state", json!({ "path": "Counter.count" }));
    let state_value: Value =
        serde_json::from_str(state["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(state_value["signals"].as_array().unwrap().len(), 1);
    assert_eq!(state_value["signals"][0]["value"], 3);

    let set_class = harness.call_tool(
        "set_class",
        json!({ "target": { "test_id": "card" }, "class": "p-4 bg-red-500" }),
    );
    assert_eq!(set_class["content"][0]["type"], "image");
    assert_eq!(set_class["content"][0]["data"], PNG_SIGNATURE_BASE64);
    let metadata: Value =
        serde_json::from_str(set_class["content"][1]["text"].as_str().unwrap()).unwrap();
    assert_eq!(metadata["result"], "set_class");
    assert_eq!(metadata["element_id"], 5);
    assert_eq!(metadata["class"], "p-4 bg-red-500");

    harness.logs.push(LogKind::Panic, "panic one");
    harness
        .logs
        .push(LogKind::StyleWarning, "unknown class flx");
    let logs = harness.call_tool("logs", json!({}));
    let logs_value: Value =
        serde_json::from_str(logs["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(logs_value["entries"].as_array().unwrap().len(), 2);
    let cursor = logs_value["next_cursor"].as_u64().unwrap();
    harness
        .logs
        .push(LogKind::AccessibilityWarning, "unnamed button");
    let newer = harness.call_tool("logs", json!({ "cursor": cursor }));
    let newer_value: Value =
        serde_json::from_str(newer["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(newer_value["entries"].as_array().unwrap().len(), 1);
    assert_eq!(newer_value["entries"][0]["message"], "unnamed button");

    let state = harness.shared.lock();
    for expected in [
        "tree",
        "query",
        "click",
        "type",
        "key",
        "scroll",
        "drag",
        "screenshot",
        "state",
        "set_class",
        "logs",
    ] {
        assert!(
            state.calls.iter().any(|call| call == expected),
            "backend did not receive {expected}"
        );
    }
    assert_eq!(state.last_type.as_deref(), Some("hello"));
    assert_eq!(state.last_key.as_ref().unwrap().0, "Enter");
    assert!(state.last_key.as_ref().unwrap().1.shift);
    let (_, dx, dy) = state.last_scroll.as_ref().unwrap();
    assert_eq!((*dx, *dy), (1.5, 42.0));
    let (_, _, steps) = state.last_drag.as_ref().unwrap();
    assert_eq!(*steps, 7);
    assert_eq!(
        state.last_screenshot.as_ref().unwrap().element,
        Some(Query::new().test_id("card"))
    );
    assert_eq!(
        state.last_state.as_ref().unwrap().path.as_deref(),
        Some("Counter.count")
    );
    assert_eq!(
        state.last_set_class.as_ref().unwrap().class,
        "p-4 bg-red-500"
    );
    assert_eq!(state.last_click, Some(Target::Point { x: 10.0, y: 20.0 }));
}

#[test]
fn drag_default_steps_and_backend_error_mapping() {
    let harness = Harness::start(InspectLimits::default());
    harness.call_tool(
        "drag",
        json!({
            "from": { "kind": "point", "x": 0.0, "y": 0.0 },
            "to": { "kind": "point", "x": 4.0, "y": 4.0 }
        }),
    );
    assert_eq!(harness.shared.lock().last_drag.as_ref().unwrap().2, 4);

    let failure = harness.call_tool("query", json!({ "test_id": "fail" }));
    assert_eq!(failure["isError"], true);
    let text = failure["content"][0]["text"].as_str().unwrap();
    let parsed: Value = serde_json::from_str(text).unwrap();
    assert_eq!(parsed["code"], "RUI9009");
    assert!(
        parsed["message"]
            .as_str()
            .unwrap()
            .contains("forced backend failure")
    );

    let click_failure = harness.call_tool(
        "click",
        json!({ "target": { "kind": "query", "query": { "test_id": "fail" } } }),
    );
    assert_eq!(click_failure["isError"], true);
}

#[test]
fn unknown_tool_arguments_are_rejected() {
    let harness = Harness::start(InspectLimits::default());
    let point = json!({ "kind": "point", "x": 1.0, "y": 2.0 });
    let top_level = [
        ("tree", json!({ "max_depth": 1, "max_dept": 2 })),
        ("query", json!({ "test_id": "save", "testid": "save" })),
        (
            "click",
            json!({ "target": point.clone(), "targets": point.clone() }),
        ),
        ("type", json!({ "text": "hi", "txt": "hi" })),
        ("key", json!({ "key": "Enter", "keys": "Enter" })),
        (
            "scroll",
            json!({ "target": point.clone(), "dx": 1.0, "dy": 2.0, "delta": 1.0 }),
        ),
        (
            "drag",
            json!({ "from": point.clone(), "to": point.clone(), "step": 4 }),
        ),
        (
            "screenshot",
            json!({ "element": { "test_id": "card" }, "elements": {} }),
        ),
        (
            "state",
            json!({ "path": "Counter.count", "paths": "Counter.count" }),
        ),
        (
            "set_class",
            json!({ "target": { "test_id": "card" }, "class": "p-4", "classes": "p-4" }),
        ),
        (
            "wait_for",
            json!({ "query": { "test_id": "card" }, "timeout_ms": 10, "timeout": 10 }),
        ),
        ("logs", json!({ "cursor": 1, "limit": 1, "curser": 1 })),
    ];
    for (name, arguments) in &top_level {
        let response = harness.rpc(
            "tools/call",
            Some(json!({ "name": name, "arguments": arguments })),
        );
        assert_eq!(response.status, 200, "tool {name} HTTP status");
        let body = response.json();
        assert_eq!(
            body["error"]["code"], -32602,
            "tool {name} accepted an unknown top-level field: {body}"
        );
    }
    let nested = [
        ("query", json!({ "testid": "save" })),
        (
            "click",
            json!({ "target": { "kind": "query", "query": { "testid": "save" } } }),
        ),
        (
            "click",
            json!({ "target": { "kind": "point", "x": 1.0, "y": 2.0, "z": 3.0 } }),
        ),
        (
            "key",
            json!({ "key": "Enter", "modifiers": { "shift": true, "shfit": true } }),
        ),
        (
            "scroll",
            json!({
                "target": { "kind": "query", "query": { "testid": "save" } },
                "dx": 1.0,
                "dy": 2.0
            }),
        ),
        (
            "drag",
            json!({
                "from": { "kind": "query", "query": { "testid": "save" } },
                "to": point.clone()
            }),
        ),
        ("screenshot", json!({ "element": { "testid": "card" } })),
        (
            "set_class",
            json!({ "target": { "testid": "card" }, "class": "p-4" }),
        ),
        (
            "wait_for",
            json!({ "query": { "testid": "card" }, "timeout_ms": 10 }),
        ),
    ];
    for (name, arguments) in &nested {
        let response = harness.rpc(
            "tools/call",
            Some(json!({ "name": name, "arguments": arguments })),
        );
        assert_eq!(response.status, 200, "tool {name} HTTP status");
        let body = response.json();
        assert_eq!(
            body["error"]["code"], -32602,
            "tool {name} accepted an unknown nested field: {body}"
        );
        let message = body["error"]["message"].as_str().unwrap_or_default();
        assert!(
            message.contains("unknown field"),
            "tool {name} error message was {message}"
        );
    }
    assert!(
        harness.shared.lock().calls.is_empty(),
        "a rejected tool call reached the backend"
    );
}

#[test]
fn drag_steps_above_maximum_are_rejected() {
    let harness = Harness::start(InspectLimits::default());
    let list = harness.rpc("tools/list", None).json();
    let tools = list["result"]["tools"].as_array().expect("tools array");
    let drag = tools
        .iter()
        .find(|tool| tool["name"] == "drag")
        .expect("drag tool");
    let steps = &drag["inputSchema"]["properties"]["steps"];
    assert_eq!(steps["minimum"], 0);
    assert_eq!(steps["maximum"], 1000);

    let point = json!({ "kind": "point", "x": 1.0, "y": 2.0 });
    for steps in [1001u64, 4294967295] {
        let rejected = harness.rpc(
            "tools/call",
            Some(json!({
                "name": "drag",
                "arguments": { "from": point.clone(), "to": point.clone(), "steps": steps }
            })),
        );
        assert_eq!(rejected.status, 200);
        let body = rejected.json();
        assert_eq!(body["error"]["code"], -32602, "steps {steps}: {body}");
        let message = body["error"]["message"].as_str().expect("error message");
        assert!(message.contains("maximum"), "message was {message}");
        assert!(message.contains("1000"), "message was {message}");
    }
    assert!(harness.shared.lock().last_drag.is_none());

    harness.call_tool(
        "drag",
        json!({ "from": point.clone(), "to": point.clone(), "steps": 1000 }),
    );
    assert_eq!(harness.shared.lock().last_drag.as_ref().unwrap().2, 1000);
}

#[test]
fn wait_for_retries_without_blocking_ui_thread_and_times_out() {
    let harness = Harness::start(InspectLimits::default());
    let addr = harness.addr;
    let token = harness.token.clone();

    let client = thread::spawn(move || {
        let body = rpc_body(
            7,
            "tools/call",
            Some(json!({
                "name": "wait_for",
                "arguments": { "query": { "test_id": "gated" }, "timeout_ms": 3000 }
            })),
        );
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            addr.port(),
            token,
            serde_json::to_vec(&body).unwrap().len()
        );
        let mut bytes = request.into_bytes();
        bytes.extend_from_slice(&serde_json::to_vec(&body).unwrap());
        exchange(addr, &bytes, false).json()
    });

    harness.shared.wait_until(|state| state.wait_calls >= 1);

    // The UI thread must still serve other requests while wait_for is pending.
    let query = harness.call_tool("query", json!({ "test_id": "gated" }));
    let query_value: Value =
        serde_json::from_str(query["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(query_value["elements"].as_array().unwrap().len(), 1);

    {
        let mut state = harness.shared.lock();
        state.wait_gate = false;
    }
    harness.shared.notify();

    let result = client.join().expect("wait_for client thread");
    let waited: Value =
        serde_json::from_str(result["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(waited["result"], "waited");
    assert_eq!(waited["element"]["test_id"], "gated");
    assert!(waited["elapsed_ms"].is_u64());
    assert!(harness.shared.lock().wait_calls >= 2);

    {
        let mut state = harness.shared.lock();
        state.wait_pending = 2;
    }
    let deferred = harness.call_tool(
        "wait_for",
        json!({ "query": { "test_id": "eventual" }, "timeout_ms": 2000 }),
    );
    let deferred_value: Value =
        serde_json::from_str(deferred["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(deferred_value["element"]["test_id"], "eventual");

    let timeout = harness.call_tool(
        "wait_for",
        json!({ "query": { "test_id": "never" }, "timeout_ms": 30 }),
    );
    assert_eq!(timeout["isError"], true);
    let timeout_text = timeout["content"][0]["text"].as_str().unwrap();
    let timeout_json: Value = serde_json::from_str(timeout_text).unwrap();
    assert_eq!(timeout_json["code"], "RUI9010");
}

#[test]
fn missing_wrong_and_malformed_auth_are_rejected() {
    let harness = Harness::start(InspectLimits::default());
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" });
    let body_bytes = serde_json::to_vec(&body).unwrap();

    let missing = harness.request_custom(
        "POST",
        "/mcp",
        Some(&harness.host()),
        None,
        None,
        None,
        &body_bytes,
        &[],
        false,
    );
    assert_eq!(missing.status, 401);
    assert_eq!(missing.header("www-authenticate"), Some("Bearer"));
    let missing_json = missing.json();
    assert_eq!(missing_json["code"], "RUI9002");

    let wrong = harness.request_custom(
        "POST",
        "/mcp",
        Some(&harness.host()),
        None,
        Some("wrong-token"),
        None,
        &body_bytes,
        &[],
        false,
    );
    assert_eq!(wrong.status, 401);
    assert!(!String::from_utf8_lossy(&wrong.body).contains(&harness.token));

    let basic = format!(
        "POST /mcp HTTP/1.1\r\nHost: {}\r\nAuthorization: Basic {}\r\nContent-Length: {}\r\n\r\n",
        harness.host(),
        harness.token,
        body_bytes.len()
    );
    let mut basic = basic.into_bytes();
    basic.extend_from_slice(&body_bytes);
    let basic = exchange(harness.addr, &basic, false);
    assert_eq!(basic.status, 401);
}

#[test]
fn host_and_origin_are_checked_against_dns_rebinding() {
    let harness = Harness::start(InspectLimits::default());
    let body = serde_json::to_vec(&json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" })).unwrap();

    let foreign_host = harness.request_custom(
        "POST",
        "/mcp",
        Some("evil.example:9229"),
        None,
        Some(&harness.token),
        None,
        &body,
        &[],
        false,
    );
    assert_eq!(foreign_host.status, 403);
    assert_eq!(foreign_host.json()["code"], "RUI9003");

    let localhost_host = format!("localhost:{}", harness.addr.port());
    let allowed_host = harness.request_custom(
        "POST",
        "/mcp",
        Some(&localhost_host),
        None,
        Some(&harness.token),
        None,
        &body,
        &[],
        false,
    );
    assert_eq!(allowed_host.status, 200);

    let missing_host = harness.request_custom(
        "POST",
        "/mcp",
        None,
        None,
        Some(&harness.token),
        None,
        &body,
        &[],
        false,
    );
    assert_eq!(missing_host.status, 403);

    let foreign_origin = harness.request_custom(
        "POST",
        "/mcp",
        Some(&harness.host()),
        Some("https://evil.example"),
        Some(&harness.token),
        None,
        &body,
        &[],
        false,
    );
    assert_eq!(foreign_origin.status, 403);
    assert_eq!(foreign_origin.json()["code"], "RUI9003");

    let allowed_origin = format!("http://127.0.0.1:{}", harness.addr.port());
    let allowed = harness.request_custom(
        "POST",
        "/mcp",
        Some(&harness.host()),
        Some(&allowed_origin),
        Some(&harness.token),
        None,
        &body,
        &[],
        false,
    );
    assert_eq!(allowed.status, 200);
}

#[test]
fn malformed_and_limited_requests_are_rejected() {
    let harness = Harness::start(InspectLimits {
        max_header_bytes: 512,
        max_body_bytes: 1024,
        max_connections: 8,
        read_timeout_ms: 2_000,
        request_timeout_ms: 2_000,
        max_wait_timeout_ms: 60_000,
    });

    let malformed = exchange(harness.addr, b"NOT-HTTP\r\n\r\n", true);
    assert_eq!(malformed.status, 400);
    assert_eq!(malformed.json()["code"], "RUI9007");

    let huge_header = "a".repeat(1024);
    let body = serde_json::to_vec(&json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" })).unwrap();
    let oversized_header = harness.request_custom(
        "POST",
        "/mcp",
        Some(&harness.host()),
        None,
        Some(&harness.token),
        None,
        &body,
        &[("X-Large", &huge_header)],
        true,
    );
    assert_eq!(oversized_header.status, 431);
    assert_eq!(oversized_header.json()["code"], "RUI9004");

    let oversized_body = harness.request_custom(
        "POST",
        "/mcp",
        Some(&harness.host()),
        None,
        Some(&harness.token),
        None,
        &vec![b'{'; 2048],
        &[],
        true,
    );
    assert_eq!(oversized_body.status, 413);
    assert_eq!(oversized_body.json()["code"], "RUI9004");

    let malformed_json = harness.request_custom(
        "POST",
        "/mcp",
        Some(&harness.host()),
        None,
        Some(&harness.token),
        None,
        b"{not json",
        &[],
        false,
    );
    assert_eq!(malformed_json.status, 400);
    assert_eq!(malformed_json.json()["error"]["code"], -32700);

    let invalid_rpc = harness.request_custom(
        "POST",
        "/mcp",
        Some(&harness.host()),
        None,
        Some(&harness.token),
        None,
        &serde_json::to_vec(&json!({ "jsonrpc": "1.0", "id": 7, "method": "ping" })).unwrap(),
        &[],
        false,
    );
    assert_eq!(invalid_rpc.status, 400);
    assert_eq!(invalid_rpc.json()["id"], 7);
    assert_eq!(invalid_rpc.json()["error"]["code"], -32600);

    let unknown_method = harness.rpc("nope", None).json();
    assert_eq!(unknown_method["error"]["code"], -32601);

    let invalid_tool = harness.rpc(
        "tools/call",
        Some(json!({ "name": "query", "arguments": { "role": "not_a_role" } })),
    );
    assert_eq!(invalid_tool.status, 200);
    assert_eq!(invalid_tool.json()["error"]["code"], -32602);

    let unknown_tool = harness.rpc(
        "tools/call",
        Some(json!({ "name": "missing", "arguments": {} })),
    );
    assert_eq!(unknown_tool.status, 200);
    assert_eq!(unknown_tool.json()["error"]["code"], -32602);

    let missing_name = harness.rpc("tools/call", Some(json!({ "arguments": {} })));
    assert_eq!(missing_name.json()["error"]["code"], -32602);

    let bad_version = harness.rpc_with_version("ping", "1999-01-01");
    assert_eq!(bad_version.status, 400);
    assert_eq!(bad_version.json()["error"]["code"], -32600);

    let get = harness.request("GET", "/mcp", &json!({}));
    assert_eq!(get.status, 405);
    assert_eq!(get.header("allow"), Some("POST"));

    let delete = harness.request("DELETE", "/mcp", &json!({}));
    assert_eq!(delete.status, 405);

    let wrong_path = harness.request("POST", "/other", &json!({}));
    assert_eq!(wrong_path.status, 404);
}

impl Harness {
    fn rpc_with_version(&self, method: &str, version: &str) -> HttpResponse {
        let body = serde_json::to_vec(&rpc_body(1, method, None)).unwrap();
        self.request_custom(
            "POST",
            "/mcp",
            Some(&self.host()),
            None,
            Some(&self.token),
            Some(version),
            &body,
            &[],
            false,
        )
    }
}

#[test]
fn slow_client_read_times_out() {
    let harness = Harness::start(InspectLimits {
        max_header_bytes: 16 * 1024,
        max_body_bytes: 1024,
        max_connections: 8,
        read_timeout_ms: 100,
        request_timeout_ms: 2_000,
        max_wait_timeout_ms: 60_000,
    });
    let mut stream = TcpStream::connect(harness.addr).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("read timeout");
    stream
        .write_all(format!("POST /mcp HTTP/1.1\r\nHost: {}", harness.host()).as_bytes())
        .expect("write partial headers");
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .expect("read timeout response");
    let response = parse_response(&response);
    assert_eq!(response.status, 408);
    assert_eq!(response.json()["code"], "RUI9005");
}

#[test]
fn concurrent_connection_limit_is_rejected() {
    let harness = Harness::start(InspectLimits {
        max_header_bytes: 16 * 1024,
        max_body_bytes: 1024,
        max_connections: 2,
        read_timeout_ms: 5_000,
        request_timeout_ms: 2_000,
        max_wait_timeout_ms: 60_000,
    });
    let mut slow = Vec::new();
    for _ in 0..2 {
        let mut stream = TcpStream::connect(harness.addr).expect("connect slow client");
        stream
            .write_all(format!("POST /mcp HTTP/1.1\r\nHost: {}", harness.host()).as_bytes())
            .expect("write partial headers");
        slow.push(stream);
    }
    let body = serde_json::to_vec(&rpc_body(1, "ping", None)).unwrap();
    let rejected = harness.request_custom(
        "POST",
        "/mcp",
        Some(&harness.host()),
        None,
        Some(&harness.token),
        None,
        &body,
        &[],
        true,
    );
    assert_eq!(rejected.status, 503);
    assert_eq!(rejected.json()["code"], "RUI9006");
    drop(slow);
}

#[test]
fn hung_ui_thread_yields_json_rpc_error_not_hang() {
    let token = generate_token();
    let config = InspectConfig::new(0, token.clone());
    let limits = InspectLimits {
        request_timeout_ms: 100,
        ..InspectLimits::default()
    };
    let server = InspectServer::start_with_limits(config, limits, || {}).expect("start");
    let addr = server.local_addr();
    let body = rpc_body(
        3,
        "tools/call",
        Some(json!({ "name": "query", "arguments": {} })),
    );
    let bytes = serde_json::to_vec(&body).unwrap();
    let request = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        addr.port(),
        token,
        bytes.len()
    );
    let mut request = request.into_bytes();
    request.extend_from_slice(&bytes);
    let started = Instant::now();
    let response = exchange(addr, &request, false);
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(response.status, 200);
    let json = response.json();
    assert_eq!(json["id"], 3);
    assert_eq!(json["error"]["code"], -32603);
    assert!(
        json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("RUI9008")
    );
    drop(server);
}

#[test]
fn parallel_clients_receive_independent_responses() {
    let harness = Harness::start(InspectLimits::default());
    let addr = harness.addr;
    let token = harness.token.clone();
    let barrier = Arc::new(std::sync::Barrier::new(6));
    let mut threads = Vec::new();
    for index in 0..6u64 {
        let token = token.clone();
        let barrier = Arc::clone(&barrier);
        threads.push(thread::spawn(move || {
            barrier.wait();
            let body = rpc_body(
                100 + index,
                "tools/call",
                Some(json!({ "name": "query", "arguments": { "test_id": "increment" } })),
            );
            let bytes = serde_json::to_vec(&body).unwrap();
            let request = format!(
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
                addr.port(),
                token,
                bytes.len()
            );
            let mut request = request.into_bytes();
            request.extend_from_slice(&bytes);
            let response = exchange(addr, &request, false);
            assert_eq!(response.status, 200);
            let json = response.json();
            assert_eq!(json["id"], 100 + index);
            let text = json["result"]["content"][0]["text"].as_str().unwrap();
            let parsed: Value = serde_json::from_str(text).unwrap();
            assert_eq!(parsed["elements"].as_array().unwrap().len(), 1);
        }));
    }
    for thread in threads {
        thread.join().expect("parallel client thread");
    }
    assert!(harness.shared.lock().calls.len() >= 6);
}

#[test]
fn shutdown_and_drop_join_thread_and_free_port() {
    let harness = Harness::start(InspectLimits::default());
    let addr = harness.addr;
    drop(harness);
    let listener = TcpListener::bind(addr).expect("port freed after drop");
    drop(listener);

    let token = generate_token();
    let mut server =
        InspectServer::start(InspectConfig::new(0, token.clone()), || {}).expect("start");
    let addr = server.local_addr();
    assert_ne!(addr.port(), 0);
    server.shutdown();
    let listener = TcpListener::bind(addr).expect("port freed after shutdown");
    drop(listener);
    drop(server);
}

fn fake_backend() -> (Arc<SharedFake>, FakeBackend) {
    let logs = Arc::new(LogBuffer::new(4));
    let shared = Arc::new(SharedFake {
        state: Mutex::new(FakeState::new(logs)),
        cv: Condvar::new(),
    });
    let backend = FakeBackend {
        shared: Arc::clone(&shared),
    };
    (shared, backend)
}

#[test]
fn timed_out_requests_are_skipped_by_poll() {
    let token = generate_token();
    let limits = InspectLimits {
        request_timeout_ms: 100,
        ..InspectLimits::default()
    };
    let mut server =
        InspectServer::start_with_limits(InspectConfig::new(0, token.clone()), limits, || {})
            .expect("start");
    let addr = server.local_addr();
    let body = rpc_body(
        5,
        "tools/call",
        Some(json!({
            "name": "click",
            "arguments": { "target": { "kind": "point", "x": 1.0, "y": 2.0 } }
        })),
    );
    let response = exchange(addr, &post_bytes(addr, &token, &body), false);
    assert_eq!(response.status, 200);
    let json = response.json();
    assert_eq!(json["error"]["code"], -32603);
    assert!(
        json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("RUI9008")
    );

    let (shared, mut backend) = fake_backend();
    assert_eq!(server.poll(&mut backend), 0);
    assert!(
        shared.lock().calls.is_empty(),
        "timed-out request was executed later: {:?}",
        shared.lock().calls
    );
    server.shutdown();
}

#[test]
fn shutdown_skips_queued_requests() {
    let token = generate_token();
    let (wake_tx, wake_rx) = mpsc::channel::<()>();
    let mut server = InspectServer::start_with_limits(
        InspectConfig::new(0, token.clone()),
        InspectLimits::default(),
        move || {
            let _ = wake_tx.send(());
        },
    )
    .expect("start");
    let addr = server.local_addr();
    let body = rpc_body(
        6,
        "tools/call",
        Some(json!({
            "name": "click",
            "arguments": { "target": { "kind": "point", "x": 3.0, "y": 4.0 } }
        })),
    );
    let request = post_bytes(addr, &token, &body);
    let client = thread::spawn(move || {
        let mut stream = TcpStream::connect(addr).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("read timeout");
        stream.write_all(&request).expect("write request");
        let mut response = Vec::new();
        let _ = stream.read_to_end(&mut response);
    });
    wake_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("request queued");

    server.shutdown();
    client.join().expect("client thread");

    let (shared, mut backend) = fake_backend();
    assert_eq!(server.poll(&mut backend), 0);
    assert!(
        shared.lock().calls.is_empty(),
        "queued request ran after shutdown: {:?}",
        shared.lock().calls
    );
}

#[test]
fn wait_for_timeout_is_bounded_by_limits_and_schema() {
    let limits = InspectLimits {
        max_wait_timeout_ms: 50,
        ..InspectLimits::default()
    };
    let harness = Harness::start(limits);
    let list = harness.rpc("tools/list", None).json();
    let tools = list["result"]["tools"].as_array().expect("tools array");
    let wait_tool = tools
        .iter()
        .find(|tool| tool["name"] == "wait_for")
        .expect("wait_for tool");
    assert_eq!(
        wait_tool["inputSchema"]["properties"]["timeout_ms"]["maximum"],
        50
    );

    let rejected = harness.rpc(
        "tools/call",
        Some(json!({
            "name": "wait_for",
            "arguments": { "query": { "test_id": "never" }, "timeout_ms": 51 }
        })),
    );
    assert_eq!(rejected.status, 200);
    let rejected = rejected.json();
    assert_eq!(rejected["error"]["code"], -32602);
    let message = rejected["error"]["message"]
        .as_str()
        .expect("error message");
    assert!(message.contains("maximum"), "message was {message}");
    assert!(message.contains("50"), "message was {message}");
    assert_eq!(harness.shared.lock().wait_calls, 0);

    let zero = harness.call_tool(
        "wait_for",
        json!({ "query": { "test_id": "never" }, "timeout_ms": 0 }),
    );
    assert_eq!(zero["isError"], true);
}

#[test]
fn wait_for_stops_when_client_disconnects() {
    let limits = InspectLimits {
        max_connections: 1,
        request_timeout_ms: 2_000,
        ..InspectLimits::default()
    };
    let harness = Harness::start(limits);
    let body = rpc_body(
        8,
        "tools/call",
        Some(json!({
            "name": "wait_for",
            "arguments": { "query": { "test_id": "never" }, "timeout_ms": 60_000 }
        })),
    );
    let mut stream = TcpStream::connect(harness.addr).expect("connect wait_for client");
    stream
        .write_all(&post_bytes(harness.addr, &harness.token, &body))
        .expect("write wait_for request");
    harness.shared.wait_until(|state| state.wait_calls >= 1);
    drop(stream);

    let deadline = Instant::now() + Duration::from_secs(2);
    let mut released = false;
    while Instant::now() < deadline {
        let response = harness.rpc("ping", None);
        if response.status == 200 {
            released = true;
            break;
        }
        assert_eq!(response.status, 503, "unexpected status while slot is busy");
    }
    assert!(
        released,
        "wait_for kept its connection slot after the client disconnected"
    );
}

#[test]
fn constant_time_eq_compares_lengths_without_truncation() {
    assert!(constant_time_eq(&[0u8; 256], &[0u8; 256]));
    assert!(!constant_time_eq(&[], &[0u8; 256]));
    assert!(!constant_time_eq(&[0u8; 1], &[0u8; 257]));
    assert!(!constant_time_eq(&[0u8; 64], &[0u8; 320]));
    assert!(constant_time_eq(b"token", b"token"));
    assert!(!constant_time_eq(b"token", b"tokeN"));
}

#[test]
fn start_rejects_empty_or_short_tokens() {
    for token in ["", "short", "0123456789abcde"] {
        match InspectServer::start(InspectConfig::new(0, token), || {}) {
            Err(InspectError::InvalidToken(message)) => {
                assert!(message.contains("token"), "message was {message}");
                assert!(message.contains("16"), "message was {message}");
            }
            Ok(mut server) => {
                server.shutdown();
                panic!("token of length {} was accepted", token.len());
            }
            Err(other) => panic!("unexpected error: {other:?}"),
        }
    }
    let mut server = InspectServer::start(InspectConfig::new(0, "0123456789abcdef"), || {})
        .expect("16-byte token accepted");
    server.shutdown();
}

fn spawn_paced_rejected_client(addr: SocketAddr, host: String) -> JoinHandle<Option<HttpResponse>> {
    thread::spawn(move || {
        let mut stream = TcpStream::connect(addr).expect("connect rejected client");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("read timeout");
        let mut writer = stream.try_clone().expect("clone rejected client");
        // The paced bytes reproduce a slow client that tries to keep the
        // rejection drain busy; the sleep paces the attack, it is not used to
        // synchronise threads.
        if writer
            .write_all(format!("POST /mcp HTTP/1.1\r\nHost: {host}\r\n").as_bytes())
            .is_err()
        {
            return None;
        }
        let writer_thread = thread::spawn(move || {
            for _ in 0..50 {
                if writer.write_all(b"X").is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
        });
        let mut response = Vec::new();
        let result = stream.read_to_end(&mut response);
        let _ = writer_thread.join();
        // The server closes while the client still sends, so the peer may
        // reset the connection after the answer arrived; the bytes read
        // before the reset are the answer.
        let ended = match result {
            Ok(_) => true,
            Err(error) => error.kind() == std::io::ErrorKind::ConnectionReset,
        };
        if ended && !response.is_empty() {
            Some(parse_response(&response))
        } else {
            None
        }
    })
}

#[test]
fn rejection_has_a_total_deadline_for_paced_clients() {
    let harness = Harness::start(InspectLimits {
        max_connections: 0,
        read_timeout_ms: 5_000,
        request_timeout_ms: 2_000,
        ..InspectLimits::default()
    });
    let started = Instant::now();
    let client = spawn_paced_rejected_client(harness.addr, harness.host());
    let response = client
        .join()
        .expect("rejected client thread")
        .expect("503 response");
    let elapsed = started.elapsed();
    assert_eq!(response.status, 503);
    assert_eq!(response.json()["code"], "RUI9006");
    assert!(
        elapsed < Duration::from_millis(900),
        "rejection drain took {elapsed:?}"
    );
}

#[test]
fn concurrent_rejections_are_bounded() {
    let harness = Harness::start(InspectLimits {
        max_connections: 0,
        read_timeout_ms: 5_000,
        request_timeout_ms: 2_000,
        ..InspectLimits::default()
    });
    let clients: Vec<_> = (0..12)
        .map(|_| spawn_paced_rejected_client(harness.addr, harness.host()))
        .collect();
    let mut served = 0;
    for client in clients {
        if let Some(response) = client.join().expect("rejected client thread") {
            assert_eq!(response.status, 503);
            assert_eq!(response.json()["code"], "RUI9006");
            served += 1;
        }
    }
    assert!(served > 0, "expected at least one rejection response");
    assert!(
        served < 12,
        "all {served} concurrent rejections were served; rejection threads must be bounded"
    );
}
