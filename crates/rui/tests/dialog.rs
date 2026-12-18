//! Integration tests for the dialog free functions re-exported by the facade.
use std::cell::RefCell;
use std::rc::Rc;

use rui::{OpenDialogOptions, PlatformError, SaveDialogOptions};

#[test]
fn free_functions_report_unsupported_without_a_running_app() {
    let open = Rc::new(RefCell::new(None));
    let slot = Rc::clone(&open);
    rui::open_file_dialog(
        OpenDialogOptions::default(),
        Box::new(move |result| *slot.borrow_mut() = Some(result)),
    );
    assert!(matches!(
        open.borrow().as_ref(),
        Some(Err(PlatformError::Unsupported(message))) if message.contains("running app")
    ));

    let save = Rc::new(RefCell::new(None));
    let slot = Rc::clone(&save);
    rui::save_file_dialog(
        SaveDialogOptions::default(),
        Box::new(move |result| *slot.borrow_mut() = Some(result)),
    );
    assert!(matches!(
        save.borrow().as_ref(),
        Some(Err(PlatformError::Unsupported(_)))
    ));
}

#[test]
fn prelude_reexports_the_dialog_functions() {
    use rui::prelude::*;

    let result = Rc::new(RefCell::new(None));
    let slot = Rc::clone(&result);
    open_file_dialog(
        rui::OpenDialogOptions::default(),
        Box::new(move |r| *slot.borrow_mut() = Some(r)),
    );
    assert!(matches!(
        result.borrow().as_ref(),
        Some(Err(PlatformError::Unsupported(_)))
    ));
}
