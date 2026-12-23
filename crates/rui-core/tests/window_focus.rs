//! The window focus state that apps read to reload or save.

use std::cell::RefCell;
use std::rc::Rc;

use rui_core::events::{InputEvent, WindowEvent};
use rui_core::reactive::effect;
use rui_core::tree::UiTree;

#[test]
fn readers_follow_the_window_focus() {
    let mut tree = UiTree::new();
    let focused = tree.handle().window_focused();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&seen);
    let _watch = effect(move || log.borrow_mut().push(focused.get()));

    for state in [false, false, true] {
        tree.handle_event(InputEvent::Window(WindowEvent::Focused(state)));
    }

    assert_eq!(*seen.borrow(), [true, false, true]);
    assert!(tree.window_focused().get());
}

#[test]
fn a_signal_requested_while_unfocused_starts_false() {
    let mut tree = UiTree::new();
    tree.handle_event(InputEvent::Window(WindowEvent::Focused(false)));
    assert!(!tree.window_focused().get());
}
