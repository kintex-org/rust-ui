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

/// Number of static cards beside the spinner in the default spinner view.
///
/// # Example
///
/// ```rust
/// assert_eq!(perf::CARD_COUNT, 64);
/// ```
pub const CARD_COUNT: usize = 64;

/// Builds one turning ring beside `cards` static cards.
///
/// The cards carry what a real window draws around a loader: shadows,
/// gradients, borders, rounded clips, translucent badges, and text. Nothing
/// but the ring changes, so everything a frame costs beyond the ring is
/// overhead. With `cards` set to zero only the ring is left.
///
/// # Example
///
/// ```rust
/// let _view = perf::spinner_view(perf::CARD_COUNT);
/// ```
pub fn spinner_view(cards: usize) -> impl View {
    let mut grid = div().class(tw!("flex flex-1 flex-wrap content-start gap-3 p-3"));
    for index in 0..cards {
        grid = grid.child(card_view(index));
    }
    div()
        .class(tw!("flex h-screen w-screen flex-col bg-zinc-100"))
        .child(
            div()
                .class(tw!(
                    "flex items-center gap-3 border-b border-zinc-200 bg-white px-4 py-2 text-sm text-zinc-900"
                ))
                .child(
                    div()
                        .class(tw!(
                            "size-6 shrink-0 animate-spin rounded-full border-2 border-zinc-900"
                        ))
                        .child(div().class(tw!("size-2 rounded-full bg-red-500"))),
                )
                .child(text("Loading")),
        )
        .child(grid)
}

/// Builds one static card of [`spinner_view`].
fn card_view(index: usize) -> impl View {
    let mut badges = div().class(tw!("flex gap-1 overflow-hidden rounded"));
    for badge in 0..3 {
        badges = badges.child(
            div()
                .class(tw!("rounded bg-zinc-900/75 px-1 text-xs text-zinc-50"))
                .child(text(format!("b{badge}"))),
        );
    }
    div()
        .class(tw!(
            "flex w-32 flex-col gap-1 rounded-lg border border-zinc-200 bg-white p-2 text-xs text-zinc-900 shadow-md"
        ))
        .child(
            div().class(tw!(
                "h-3 w-full rounded bg-linear-to-r from-sky-500 to-indigo-500"
            )),
        )
        .child(text(format!("Card {index}")))
        .child(text("Static text line"))
        .child(badges)
}
