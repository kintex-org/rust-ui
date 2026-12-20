//! Integration tests for the headless app command API.
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use rui_core::events::{Event, InputEvent};
use rui_core::geom::Size;
use rui_core::reactive::{resource, signal};
use rui_core::view::{View, div, text};
use rui_test::{Command, CommandResult, HeadlessApp, Query, TestError};

fn app() -> Option<HeadlessApp> {
    let app = match HeadlessApp::new(Size::new(240.0, 160.0), 1.0, view()) {
        Ok(app) => app,
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless test: {error}");
            return None;
        }
    };
    Some(app)
}

fn app_with(root: impl View) -> Option<HeadlessApp> {
    match HeadlessApp::new(Size::new(240.0, 160.0), 1.0, root) {
        Ok(app) => Some(app),
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless test: {error}");
            None
        }
    }
}

fn view() -> impl rui_core::view::View {
    let typed = TYPED.with(|slot| *slot.get_or_init(|| signal(String::new())));
    let clicks = CLICKS.with(|slot| *slot.get_or_init(|| signal(0_u32)));
    let log = LOG.with(Clone::clone);
    let on_click = move |_cx: &mut rui_core::EventCtx<'_>| {
        clicks.update(|value| *value += 1);
    };
    let on_text = move |cx: &mut rui_core::EventCtx<'_>| {
        if let InputEvent::Key(key) = cx.input()
            && let Some(text) = &key.text
        {
            let value = typed.get() + text;
            typed.set(value);
        }
    };
    let on_scroll = {
        let log = log.clone();
        move |_cx: &mut rui_core::EventCtx<'_>| {
            log.borrow_mut().push(String::from("scroll"));
        }
    };
    let on_drag = {
        let log = log.clone();
        move |_cx: &mut rui_core::EventCtx<'_>| {
            log.borrow_mut().push(String::from("drag"));
        }
    };
    let on_drag_start = {
        let log = log.clone();
        move |_cx: &mut rui_core::EventCtx<'_>| {
            log.borrow_mut().push(String::from("drag-start"));
        }
    };
    let on_drag_end = move |_cx: &mut rui_core::EventCtx<'_>| {
        log.borrow_mut().push(String::from("drag-end"));
    };
    div()
        .test_id("root")
        .attr("tabindex", "0")
        .on(Event::Click, on_click)
        .on(Event::TextInput, on_text)
        .on(Event::Scroll, on_scroll)
        .on(Event::DragStart, on_drag_start)
        .on(Event::Drag, on_drag)
        .on(Event::DragEnd, on_drag_end)
}

thread_local! {
    static TYPED: std::cell::OnceCell<rui_core::Signal<String>> = const { std::cell::OnceCell::new() };
    static CLICKS: std::cell::OnceCell<rui_core::Signal<u32>> = const { std::cell::OnceCell::new() };
    static LOG: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
}

#[test]
fn click_type_text_scroll_and_drag_commands_drive_the_tree() {
    let Some(mut app) = app() else {
        return;
    };
    let root = app.query_one(&Query::by_test_id("root")).unwrap();
    let _ = root;

    app.click(Query::by_test_id("root")).unwrap();
    assert_eq!(CLICKS.with(|slot| slot.get().unwrap().get()), 1);
    assert!(app.query_one(&Query::by_test_id("root")).unwrap().focused);

    app.type_text("hi").unwrap();
    assert_eq!(
        TYPED.with(|slot| slot.get().unwrap().get()),
        String::from("hi")
    );

    app.scroll(Query::by_test_id("root"), 0.0, -40.0).unwrap();
    app.drag(
        rui_core::geom::Point::new(20.0, 20.0),
        rui_core::geom::Point::new(120.0, 20.0),
    )
    .unwrap();
    let log = LOG.with(Clone::clone);
    let entries = log.borrow().clone();
    assert!(entries.iter().any(|entry| entry == "scroll"), "{entries:?}");
    assert!(
        entries.iter().any(|entry| entry == "drag-start"),
        "{entries:?}"
    );
    assert!(entries.iter().any(|entry| entry == "drag"), "{entries:?}");
    assert!(
        entries.iter().any(|entry| entry == "drag-end"),
        "{entries:?}"
    );
}

#[test]
fn commands_return_serializable_results_and_errors() {
    let Some(mut app) = app() else {
        return;
    };
    let result = app
        .execute(Command::Query {
            query: Query::by_test_id("root"),
        })
        .unwrap();
    match result {
        CommandResult::Query { elements } => assert_eq!(elements.len(), 1),
        other => panic!("unexpected result: {other:?}"),
    }

    let result = app.execute(Command::Screenshot).unwrap();
    match result {
        CommandResult::Screenshot { width, height, png } => {
            assert_eq!((width, height), (240, 160));
            assert_eq!(&png[..4], &[0x89, b'P', b'N', b'G']);
        }
        other => panic!("unexpected result: {other:?}"),
    }

    let error = app
        .wait_for(&Query::by_test_id("missing"), Duration::from_millis(0))
        .unwrap_err();
    assert!(matches!(error, TestError::Timeout { .. }));

    let error = app.query_one(&Query::by_text("nope")).unwrap_err();
    assert!(matches!(error, TestError::NotFound(_)));

    let error = app.key("not-a-key").unwrap_err();
    assert!(matches!(error, TestError::UnknownKey(_)));

    let result = app.execute(Command::AdvanceTime { ms: 500 }).unwrap();
    match result {
        CommandResult::TimeAdvanced { elapsed_ms, frames } => {
            assert_eq!(elapsed_ms, 500);
            assert_eq!(frames, 0);
        }
        other => panic!("unexpected result: {other:?}"),
    }
}

#[test]
fn advance_time_is_idle_when_nothing_is_pending() {
    let Some(mut app) = app() else {
        return;
    };
    let before = app.frames();
    assert!(!app.needs_frame());
    assert_eq!(app.advance_time(Duration::from_millis(2000)).unwrap(), 0);
    assert_eq!(app.frames(), before);
}

#[test]
fn signal_sender_updates_are_applied_on_the_next_step() {
    let label = signal(String::from("before"));
    let sender = label.sender();
    let Some(mut app) = app_with(div().test_id("root").child(text(move || label.get()))) else {
        return;
    };
    app.query_one(&Query::by_text("before"))
        .expect("initial text");
    let frames_before = app.frames();
    sender.set(String::from("after"));
    app.query_one(&Query::by_text("after"))
        .expect("sender update was applied");
    assert!(app.frames() > frames_before);
}

struct PendingGate {
    ready: Rc<Cell<bool>>,
    waker: Rc<RefCell<Option<Waker>>>,
}

impl Future for PendingGate {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.ready.get() {
            Poll::Ready(())
        } else {
            *self.waker.borrow_mut() = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

#[test]
fn async_resources_resolve_through_headless_frames() {
    let ready = Rc::new(Cell::new(false));
    let waker = Rc::new(RefCell::new(None::<Waker>));
    let resource = {
        let ready = Rc::clone(&ready);
        let waker = Rc::clone(&waker);
        resource(move || {
            let gate = PendingGate {
                ready: Rc::clone(&ready),
                waker: Rc::clone(&waker),
            };
            async move {
                gate.await;
                String::from("loaded")
            }
        })
    };
    let Some(mut app) = app_with(div().test_id("root").child(text(move || {
        resource.get().unwrap_or_else(|| String::from("loading"))
    }))) else {
        return;
    };
    app.query_one(&Query::by_text("loading"))
        .expect("resource starts pending");
    ready.set(true);
    let waker = waker.borrow_mut().take().expect("task registered a waker");
    waker.wake();
    app.query_one(&Query::by_text("loaded"))
        .expect("resource resolved through the executor");
}

#[test]
fn obscured_editor_marks_access_without_exposing_text_or_selection() {
    use rui_core::FrameServices;
    use rui_core::access::AccessRole;
    use rui_core::traits::TextSystem as _;
    use rui_core::tree::UiTree;
    use rui_layout::TaffyLayoutEngine;
    use rui_text::ParleyTextSystem;

    let mut tree = UiTree::new();
    let root = tree.mount_view(div().role(AccessRole::TextInput));
    let mut text = ParleyTextSystem::without_system_fonts();
    let mut editor = text.create_editor();
    editor.set_text("secret");
    editor.set_obscured(true);
    editor.set_selection(rui_core::traits::TextSelection::new(0, 6));
    tree.set_editor(root, Some(Rc::new(RefCell::new(editor))));
    let mut layout = TaffyLayoutEngine::new();
    let output = {
        let mut services = FrameServices::new(&mut layout, &mut text);
        tree.frame(
            &mut services,
            Size::new(240.0, 160.0),
            1.0,
            std::time::Instant::now(),
        )
    };
    let access = output
        .a11y
        .nodes
        .iter()
        .find(|node| node.id == root)
        .expect("editor access node");
    assert!(access.obscured);
    assert_eq!(access.value, None);
    assert_eq!(access.editor_selection, None);
    assert_eq!(access.text_selection, None);
    assert!(access.character_lengths.is_empty());
}

#[test]
fn waiting_fires_timers_of_an_idle_tree() {
    let label = signal(String::from("waiting"));
    let Some(mut app) = app_with(
        div()
            .test_id("start")
            .on(Event::Click, move |cx| {
                let due = cx.now() + Duration::from_millis(200);
                cx.schedule_at(due, move || label.set(String::from("done")));
            })
            .child(text(move || label.get())),
    ) else {
        return;
    };
    app.click(Query::by_test_id("start")).unwrap();
    assert!(!app.needs_frame(), "only the timer is pending");
    app.wait_for(&Query::by_text("done"), Duration::from_secs(1))
        .unwrap();
}
