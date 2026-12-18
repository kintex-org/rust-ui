//! View construction for the perf measurement app, shared by the native
//! binary and the headless tests so both exercise exactly the same UI.
//!
//! The view is a header bar plus a virtualized list of [`ROW_COUNT`] rows.
//! Each row shows a text label and a badge. The list fills the remaining
//! window height through `flex-1` and scrolls inside its own container.

use std::cell::RefCell;
use std::rc::Rc;

use rui::prelude::*;
use rui::primitives::virtual_list::{RowHeightMode, VirtualList, VirtualListHandle};

/// Number of rows in the measurement list.
///
/// # Example
///
/// ```rust
/// assert_eq!(perf::ROW_COUNT, 10_000);
/// ```
pub const ROW_COUNT: usize = 10_000;

/// Fixed row height in logical pixels.
///
/// # Example
///
/// ```rust
/// assert_eq!(perf::ROW_HEIGHT, 32.0);
/// ```
pub const ROW_HEIGHT: f32 = 32.0;

/// Extra rows mounted above and below the visible window.
///
/// # Example
///
/// ```rust
/// assert_eq!(perf::OVERSCAN, 3);
/// ```
pub const OVERSCAN: usize = 3;

/// Builds the measurement view with [`ROW_COUNT`] rows.
///
/// The handle slot receives the [`VirtualListHandle`] once the list mounts,
/// so the binary can scroll programmatically.
///
/// # Example
///
/// ```rust
/// use std::cell::RefCell;
/// use std::rc::Rc;
/// use perf::app_view;
/// use rui::primitives::virtual_list::VirtualListHandle;
///
/// let slot = Rc::new(RefCell::new(None::<VirtualListHandle>));
/// let _view = app_view(slot);
/// ```
pub fn app_view(handle_slot: Rc<RefCell<Option<VirtualListHandle>>>) -> impl View {
    app_view_with_rows(ROW_COUNT, handle_slot)
}

/// Builds the same view with a custom row count.
///
/// Tests use this to compare the frame work of short and long lists; the
/// structure is identical to [`app_view`].
///
/// # Example
///
/// ```rust
/// use std::cell::RefCell;
/// use std::rc::Rc;
/// use perf::app_view_with_rows;
/// use rui::primitives::virtual_list::VirtualListHandle;
///
/// let slot = Rc::new(RefCell::new(None::<VirtualListHandle>));
/// let _view = app_view_with_rows(100, slot);
/// ```
pub fn app_view_with_rows(
    count: usize,
    handle_slot: Rc<RefCell<Option<VirtualListHandle>>>,
) -> impl View {
    let items: Vec<usize> = (0..count).collect();
    let list = VirtualList::new(items, |item| *item, |item, index| row_view(*item, index))
        .row_height_mode(RowHeightMode::Fixed(ROW_HEIGHT))
        .overscan(OVERSCAN)
        .handle(handle_slot)
        .class(tw!("min-h-0 w-full flex-1"));
    div()
        .class(tw!("flex h-screen w-screen flex-col bg-white"))
        .child(
            div()
                .class(tw!(
                    "flex items-center justify-between border-b border-zinc-200 px-4 py-2 text-sm font-medium text-zinc-900"
                ))
                .child(text("rust-ui perf"))
                .child(text(format!("{count} rows"))),
        )
        .child(list)
}

/// Builds one row: a text label on the left, a badge on the right.
fn row_view(item: usize, index: usize) -> impl View {
    div()
        .class(tw!(
            "flex h-8 items-center justify-between border-b border-zinc-200 px-4 text-sm text-zinc-900"
        ))
        .child(text(format!("Row {index}")))
        .child(
            div()
                .class(tw!("rounded bg-zinc-900 px-2 py-1 text-xs text-zinc-50"))
                .child(text(format!("#{item}"))),
        )
}
