//! Queueing validated URLs from event handlers and tree handles.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use rui::events::{Event, InputEvent, PointerEvent, PointerPhase};
use rui::layout::TaffyLayoutEngine;
use rui::style::{Theme, parse_class};
use rui::text_backend::ParleyTextSystem;
use rui::traits::{UrlError, WindowCommand};
use rui::{FrameServices, NodeRef, Point, Size, UiTree, div};

fn class(source: &str) -> rui::Class {
    parse_class(source, &Theme::default())
        .unwrap_or_else(|diagnostics| panic!("parse failed for `{source}`: {diagnostics:?}"))
}

fn click_with_url(url: &'static str) -> (Result<(), UrlError>, Vec<WindowCommand>) {
    let result = Rc::new(RefCell::new(None));
    let captured = Rc::clone(&result);
    let target = NodeRef::new();
    let mut tree = UiTree::new();
    tree.mount_view(
        div()
            .class(class("w-[100px] h-[100px]"))
            .node_ref(target.clone())
            .on(Event::Click, move |cx| {
                *captured.borrow_mut() = Some(cx.open_url(url));
            }),
    );
    let mut layout = TaffyLayoutEngine::new();
    let mut text_system = ParleyTextSystem::without_system_fonts();
    let mut services = FrameServices::new(&mut layout, &mut text_system);
    tree.frame(&mut services, Size::new(100.0, 100.0), 1.0, Instant::now());
    let bounds = tree
        .node(target.id().expect("node bound"))
        .expect("node")
        .bounds();
    let point = Point::new(bounds.origin.x + 10.0, bounds.origin.y + 10.0);
    let now = Instant::now();
    let down = PointerEvent::new(PointerPhase::Down, point);
    tree.handle_event_at(InputEvent::Pointer(down), now);
    let up = PointerEvent::new(PointerPhase::Up, point);
    tree.handle_event_at(InputEvent::Pointer(up), now);
    let result = result.borrow_mut().take().expect("click handler ran");
    (result, tree.take_window_commands())
}

#[test]
fn click_handler_queues_valid_url_and_rejects_invalid_url() {
    let (result, commands) = click_with_url("https://example.com/docs?q=1");
    assert_eq!(result, Ok(()));
    assert_eq!(
        commands,
        vec![WindowCommand::OpenUrl(String::from(
            "https://example.com/docs?q=1"
        ))]
    );

    let (result, commands) = click_with_url("file:///etc/passwd");
    assert_eq!(
        result,
        Err(UrlError::UnsupportedScheme(String::from("file")))
    );
    assert!(commands.is_empty(), "rejected URL queues nothing");

    let (result, commands) = click_with_url(" https://example.com");
    assert_eq!(result, Err(UrlError::LeadingWhitespace));
    assert!(commands.is_empty(), "leading whitespace queues nothing");
}

#[test]
fn tree_handle_open_url_validates_and_queues_outside_events() {
    let mut tree = UiTree::new();
    let handle = tree.handle();
    assert_eq!(
        handle.open_url(" https://example.com"),
        Err(UrlError::LeadingWhitespace)
    );
    assert!(!tree.needs_frame(), "rejected URL does not wake the runner");
    assert!(tree.take_window_commands().is_empty());

    handle.open_url("https://example.com/a").unwrap();
    assert!(tree.needs_frame(), "queued URL wakes the runner");
    assert_eq!(
        tree.take_window_commands(),
        vec![WindowCommand::OpenUrl(String::from(
            "https://example.com/a"
        ))]
    );

    assert_eq!(
        handle.open_url("javascript:alert(1)"),
        Err(UrlError::UnsupportedScheme(String::from("javascript")))
    );
    assert!(tree.take_window_commands().is_empty());
}
