//! End-to-end tests of the dev-server transport over real loopback TCP: a
//! client that speaks the `cargo rui dev` wire protocol, the listener of
//! `rui::hot_reload::dev`, and a real `UiTree` with a compiled `view!`
//! template. No window and no GPU are involved; the test thread plays the UI
//! thread and calls `DevListener::poll` between "frames".

#![cfg(feature = "hot-reload")]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::task::Waker;
use std::time::Duration;

use rui::hot_reload::dev::DevListener;
use rui::reactive::signal;
use rui::tree::UiTree;

mod fixture {
    include!("fixtures/hot_reload_baseline.rs");
}

const BASELINE: &str = include_str!("fixtures/hot_reload_baseline.rs");
const CLASS_EDIT: &str = include_str!("fixtures/hot_reload_current.rs");
const STRUCTURAL_EDIT: &str = include_str!("fixtures/hot_reload_structural.rs");

const TOKEN: &str = "0123456789abcdef0123456789abcdef";
const AUTH_OK: u8 = 0;
const AUTH_DENIED: u8 = 1;
const STATUS_UNCHANGED: u8 = 0;
const STATUS_PATCHED: u8 = 1;
const STATUS_REBUILD: u8 = 2;

/// Reserves a free loopback port and releases it for the listener.
fn free_addr() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let addr = listener.local_addr().expect("local addr");
    drop(listener);
    format!("127.0.0.1:{}", addr.port())
}

fn write_frame(stream: &mut TcpStream, payload: &[u8]) {
    stream
        .write_all(&(payload.len() as u32).to_be_bytes())
        .expect("frame header");
    stream.write_all(payload).expect("frame payload");
}

fn read_frame(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut header = [0_u8; 4];
    stream.read_exact(&mut header)?;
    let len = u32::from_be_bytes(header) as usize;
    let mut payload = vec![0_u8; len];
    stream.read_exact(&mut payload)?;
    Ok(payload)
}

fn update_payload(file: &str, baseline: &str, current: &str) -> Vec<u8> {
    let mut payload = vec![1_u8];
    for part in [file, baseline, current] {
        payload.extend_from_slice(&(part.len() as u32).to_be_bytes());
        payload.extend_from_slice(part.as_bytes());
    }
    payload
}

/// A mounted tree plus the file name `file!()` reported for the fixture.
struct App {
    tree: UiTree,
    file: String,
}

impl App {
    fn mounted() -> Self {
        let mut tree = UiTree::new();
        let open = signal(true);
        tree.mount_view(fixture::panel(open));
        let file = tree
            .nodes()
            .filter_map(|node| node.source_location())
            .map(|location| location.file.to_string())
            .next()
            .expect("the fixture carries source locations");
        Self { tree, file }
    }

    fn class_sources(&self) -> Vec<String> {
        let root = self.tree.root().expect("root");
        self.tree
            .node(root)
            .expect("root node")
            .classes()
            .iter()
            .map(|class| class.source().to_string())
            .collect()
    }

    fn container_class(&self) -> Vec<String> {
        self.tree
            .nodes()
            .find(|node| {
                node.source_location()
                    .is_some_and(|location| location.file == self.file)
            })
            .map(|node| {
                self.tree
                    .node(node.id())
                    .expect("node")
                    .classes()
                    .iter()
                    .map(|class| class.source().to_string())
                    .collect()
            })
            .expect("a node from the fixture file")
    }
}

/// Connects, authenticates, and returns the stream.
fn connect(addr: &str, token: &str) -> TcpStream {
    let mut stream = TcpStream::connect(addr).expect("connect dev listener");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("read timeout");
    write_frame(&mut stream, token.as_bytes());
    stream
}

#[test]
fn file_change_patches_the_tree_over_loopback() {
    let addr = free_addr();
    let listener = DevListener::new(&addr, TOKEN);
    listener
        .start(Waker::noop().clone())
        .expect("start dev listener");
    let mut app = App::mounted();
    assert_eq!(
        app.container_class(),
        vec![String::from("flex items-center gap-2 p-2")]
    );

    let mut stream = connect(&addr, TOKEN);
    assert_eq!(read_frame(&mut stream).expect("auth answer"), vec![AUTH_OK]);

    write_frame(
        &mut stream,
        &update_payload(&app.file, BASELINE, CLASS_EDIT),
    );
    let status = read_frame(&mut stream).expect("update answer");
    assert_eq!(status[0], STATUS_PATCHED, "status frame: {status:?}");
    let count = u32::from_be_bytes(status[1..5].try_into().expect("count bytes"));
    assert_eq!(count, 5, "the class edit produces five patches");

    // The UI thread drains the queue between frames.
    let reports = listener.poll(&mut app.tree);
    assert_eq!(reports.len(), 1);
    assert!(reports[0].is_complete(), "{:?}", reports[0]);
    assert_eq!(app.container_class(), vec![String::from("grid gap-6 p-6")]);
    assert_eq!(
        app.class_sources(),
        vec![String::from("flex flex-col gap-4")]
    );

    listener.shutdown();
}

#[test]
fn wrong_token_is_denied_and_queues_nothing() {
    let addr = free_addr();
    let listener = DevListener::new(&addr, TOKEN);
    listener
        .start(Waker::noop().clone())
        .expect("start dev listener");
    let mut app = App::mounted();

    let mut stream = connect(&addr, "ffffffffffffffffffffffffffffffff");
    assert_eq!(
        read_frame(&mut stream).expect("auth answer"),
        vec![AUTH_DENIED]
    );
    // The app closes the connection right after the denial.
    let mut byte = [0_u8; 1];
    assert_eq!(stream.read(&mut byte).expect("read after denial"), 0);

    // A denied connection never reaches the update queue.
    assert!(listener.poll(&mut app.tree).is_empty());
    assert_eq!(
        app.container_class(),
        vec![String::from("flex items-center gap-2 p-2")]
    );

    // The listener still serves correctly authenticated clients afterwards.
    let mut stream = connect(&addr, TOKEN);
    assert_eq!(read_frame(&mut stream).expect("auth answer"), vec![AUTH_OK]);
    write_frame(
        &mut stream,
        &update_payload(&app.file, BASELINE, CLASS_EDIT),
    );
    let status = read_frame(&mut stream).expect("update answer");
    assert_eq!(status[0], STATUS_PATCHED);
    assert_eq!(listener.poll(&mut app.tree).len(), 1);
    assert_eq!(app.container_class(), vec![String::from("grid gap-6 p-6")]);

    listener.shutdown();
}

#[test]
fn structural_edit_reports_rebuild_required_with_reason() {
    let addr = free_addr();
    let listener = DevListener::new(&addr, TOKEN);
    listener
        .start(Waker::noop().clone())
        .expect("start dev listener");
    let app = App::mounted();

    let mut stream = connect(&addr, TOKEN);
    assert_eq!(read_frame(&mut stream).expect("auth answer"), vec![AUTH_OK]);
    write_frame(
        &mut stream,
        &update_payload(&app.file, BASELINE, STRUCTURAL_EDIT),
    );
    let status = read_frame(&mut stream).expect("update answer");
    assert_eq!(status[0], STATUS_REBUILD, "status frame: {status:?}");
    let reason_len = u32::from_be_bytes(status[1..5].try_into().expect("length bytes")) as usize;
    let reason = String::from_utf8(status[5..5 + reason_len].to_vec()).expect("reason utf8");
    assert!(!reason.is_empty(), "the rebuild answer carries a reason");

    listener.shutdown();
}

#[test]
fn unchanged_source_reports_status_zero() {
    let addr = free_addr();
    let listener = DevListener::new(&addr, TOKEN);
    listener
        .start(Waker::noop().clone())
        .expect("start dev listener");
    let mut app = App::mounted();

    let mut stream = connect(&addr, TOKEN);
    assert_eq!(read_frame(&mut stream).expect("auth answer"), vec![AUTH_OK]);
    write_frame(&mut stream, &update_payload(&app.file, BASELINE, BASELINE));
    let status = read_frame(&mut stream).expect("update answer");
    assert_eq!(status, vec![STATUS_UNCHANGED]);
    assert!(listener.poll(&mut app.tree).is_empty());

    listener.shutdown();
}

#[test]
fn source_back_at_baseline_reverts_the_overrides() {
    let addr = free_addr();
    let listener = DevListener::new(&addr, TOKEN);
    listener
        .start(Waker::noop().clone())
        .expect("start dev listener");
    let mut app = App::mounted();

    let mut stream = connect(&addr, TOKEN);
    assert_eq!(read_frame(&mut stream).expect("auth answer"), vec![AUTH_OK]);

    // Edit: the class edit patches the tree.
    write_frame(
        &mut stream,
        &update_payload(&app.file, BASELINE, CLASS_EDIT),
    );
    let status = read_frame(&mut stream).expect("update answer");
    assert_eq!(status[0], STATUS_PATCHED);
    let reports = listener.poll(&mut app.tree);
    assert_eq!(reports.len(), 1);
    assert_eq!(app.container_class(), vec![String::from("grid gap-6 p-6")]);
    assert_eq!(
        app.class_sources(),
        vec![String::from("flex flex-col gap-4")]
    );

    // Revert: the source is back at the build baseline. The diff is empty, so
    // the answer is "unchanged", but the UI thread must still drop the file's
    // recorded overrides and restore the baseline state.
    write_frame(&mut stream, &update_payload(&app.file, BASELINE, BASELINE));
    let status = read_frame(&mut stream).expect("update answer");
    assert_eq!(status, vec![STATUS_UNCHANGED], "status frame: {status:?}");
    let reports = listener.poll(&mut app.tree);
    assert_eq!(reports.len(), 1, "the revert reports the undone patches");
    assert!(reports[0].is_complete(), "{:?}", reports[0]);
    assert_eq!(
        app.container_class(),
        vec![String::from("flex items-center gap-2 p-2")],
        "the container class is back at the baseline"
    );
    assert_eq!(
        app.class_sources(),
        vec![String::from("flex flex-col gap-2")],
        "the tw! literal is back at the baseline"
    );
    assert!(
        app.tree.hot_overrides().is_empty(),
        "the override table is empty again: {:?}",
        app.tree.hot_overrides().patches()
    );

    // A re-send of the same revert changes nothing and reports nothing.
    write_frame(&mut stream, &update_payload(&app.file, BASELINE, BASELINE));
    let status = read_frame(&mut stream).expect("update answer");
    assert_eq!(status, vec![STATUS_UNCHANGED]);
    assert!(listener.poll(&mut app.tree).is_empty());

    listener.shutdown();
}
