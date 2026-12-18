//! Integration tests for the headless file dialog request API.
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use rui_core::dialog::DialogRequest;
use rui_core::events::Event;
use rui_core::geom::Size;
use rui_core::traits::{OpenDialogOptions, PlatformError, SaveDialogOptions};
use rui_core::view::div;
use rui_test::{HeadlessApp, Query, TestError};

type OpenResult = Result<Option<Vec<PathBuf>>, PlatformError>;

fn app(root: impl rui_core::view::View) -> Option<HeadlessApp> {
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

/// A root div whose click handler queues an open dialog request and records
/// the callback result in `result`.
fn open_dialog_view(result: Rc<RefCell<Option<OpenResult>>>) -> impl rui_core::view::View {
    let on_click = move |_cx: &mut rui_core::EventCtx<'_>| {
        let slot = Rc::clone(&result);
        rui_core::dialog::open_file_dialog(
            OpenDialogOptions {
                title: String::from("Pick a file"),
                ..Default::default()
            },
            Box::new(move |r| *slot.borrow_mut() = Some(r)),
        );
    };
    div()
        .test_id("open")
        .attr("tabindex", "0")
        .on(Event::Click, on_click)
}

#[test]
fn open_dialog_request_is_dequeued_with_its_options() {
    let result = Rc::new(RefCell::new(None));
    let Some(mut app) = app(open_dialog_view(Rc::clone(&result))) else {
        return;
    };
    app.click(Query::by_test_id("open")).unwrap();

    match app.take_dialog_request() {
        Some(DialogRequest::Open(options, callback)) => {
            assert_eq!(options.title, "Pick a file");
            callback(Ok(Some(vec![PathBuf::from("/tmp/chosen.txt")])));
        }
        Some(DialogRequest::Save(..)) => panic!("expected an open dialog request"),
        None => panic!("expected a pending dialog request"),
    }
    assert!(matches!(
        result.borrow().as_ref(),
        Some(Ok(Some(paths))) if paths == &vec![PathBuf::from("/tmp/chosen.txt")]
    ));
    // The queue is drained:
    assert!(app.take_dialog_request().is_none());
}

#[test]
fn respond_answers_requests_and_reports_mismatch_and_empty() {
    let Some(mut app) = app(div()) else {
        return;
    };

    // Empty queue:
    assert!(matches!(
        app.respond_open_dialog(Ok(None)),
        Err(TestError::Protocol(_))
    ));

    // Queue one open and one save request directly; the app holds the guard:
    let open_result = Rc::new(RefCell::new(None));
    let open_slot = Rc::clone(&open_result);
    rui_core::dialog::open_file_dialog(
        OpenDialogOptions::default(),
        Box::new(move |r| *open_slot.borrow_mut() = Some(r)),
    );
    let save_result = Rc::new(RefCell::new(None));
    let save_slot = Rc::clone(&save_result);
    rui_core::dialog::save_file_dialog(
        SaveDialogOptions::default(),
        Box::new(move |r| *save_slot.borrow_mut() = Some(r)),
    );

    // Kind mismatch: the next request is an open dialog, not a save dialog:
    assert!(matches!(
        app.respond_save_dialog(Ok(None)),
        Err(TestError::Protocol(_))
    ));
    // The mismatched request stayed pending and is answered in order:
    app.respond_open_dialog(Ok(None)).unwrap();
    assert!(matches!(open_result.borrow().as_ref(), Some(Ok(None))));
    app.respond_save_dialog(Ok(Some(PathBuf::from("/tmp/out.txt"))))
        .unwrap();
    assert!(matches!(
        save_result.borrow().as_ref(),
        Some(Ok(Some(path))) if path == &PathBuf::from("/tmp/out.txt")
    ));
    // Drained again:
    assert!(matches!(
        app.respond_open_dialog(Ok(None)),
        Err(TestError::Protocol(_))
    ));
}

#[test]
fn dropping_the_app_fails_parked_dialog_requests() {
    let result = Rc::new(RefCell::new(None));
    let Some(mut app) = app(open_dialog_view(Rc::clone(&result))) else {
        return;
    };
    app.click(Query::by_test_id("open")).unwrap();
    assert!(result.borrow().is_none());

    drop(app);
    assert!(matches!(
        result.borrow().as_ref(),
        Some(Err(PlatformError::Dialog(message))) if message.contains("dropped")
    ));
}
