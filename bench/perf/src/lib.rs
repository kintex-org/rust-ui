//! View construction for the perf measurement app, shared by the native
//! binary and the headless tests so both exercise exactly the same UI.
//!
//! The view is a header bar plus a virtualized list of [`ROW_COUNT`] rows.
//! Each row shows a text label and a badge. The list fills the remaining
//! window height through `flex-1` and scrolls inside its own container.

use std::cell::RefCell;
use std::rc::Rc;

use rui::Children;
use rui::prelude::*;
use rui::primitives::menu;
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

/// Number of static cards in the default [`busy_app_view`].
///
/// # Example
///
/// ```rust
/// assert_eq!(perf::BUSY_CARDS, 420);
/// ```
pub const BUSY_CARDS: usize = 420;

/// Number of menu rows in the default [`busy_app_view`].
///
/// # Example
///
/// ```rust
/// assert_eq!(perf::BUSY_MENUS, 40);
/// ```
pub const BUSY_MENUS: usize = 40;

/// Number of items each dropdown menu of [`busy_app_view`] holds.
///
/// # Example
///
/// ```rust
/// assert_eq!(perf::BUSY_MENU_ITEMS, 6);
/// ```
pub const BUSY_MENU_ITEMS: usize = 6;

/// What [`busy_app_view`] builds.
///
/// # Example
///
/// ```rust
/// let options = perf::BusyOptions {
///     cards: perf::BUSY_CARDS,
///     menus: perf::BUSY_MENUS,
///     open_first_menu: false,
///     spinner_in_menu: false,
///     surface: false,
/// };
/// let _view = perf::busy_app_view(options);
/// ```
#[derive(Clone, Copy)]
pub struct BusyOptions {
    /// Static cards in the main tree.
    pub cards: usize,
    /// Rows that each carry one dropdown menu.
    pub menus: usize,
    /// Opens the first menu on mount.
    pub open_first_menu: bool,
    /// Puts a turning ring inside the first menu instead of the header.
    pub spinner_in_menu: bool,
    /// Adds a painted surface element with [`BUSY_SURFACE_ID`].
    pub surface: bool,
}

/// Surface id of the optional surface element in [`busy_app_view`].
///
/// # Example
///
/// ```rust
/// assert_eq!(perf::BUSY_SURFACE_ID.0, 9001);
/// ```
pub const BUSY_SURFACE_ID: rui::core::scene::SurfaceId = rui::core::scene::SurfaceId(9001);

/// Builds a large app view: a header with a turning ring, `cards` static
/// cards, and `menus` rows that each carry a dropdown menu.
///
/// The menus stay closed unless `open_first_menu` is set. A closed menu keeps
/// its content mounted in the overlay root, so the view fills both roots: the
/// main tree with several thousand nodes and the overlay root with the menu
/// contents. Only the ring changes between frames.
///
/// # Example
///
/// ```rust
/// let _view = perf::busy_app_view(perf::BusyOptions {
///     cards: perf::BUSY_CARDS,
///     menus: perf::BUSY_MENUS,
///     open_first_menu: false,
///     spinner_in_menu: false,
///     surface: false,
/// });
/// ```
pub fn busy_app_view(options: BusyOptions) -> impl View {
    let mut grid = div().class(tw!("flex flex-1 flex-wrap content-start gap-3 p-3"));
    for index in 0..options.cards {
        grid = grid.child(card_view(index));
    }
    let mut rows = div().class(tw!("flex flex-col gap-1 border-t border-zinc-200 p-2"));
    for index in 0..options.menus {
        rows = rows.child(menu_row(
            index,
            options.open_first_menu && index == 0,
            options.spinner_in_menu && index == 0,
        ));
    }
    let spinner = div()
        .class(tw!(
            "size-6 shrink-0 animate-spin rounded-full border-2 border-zinc-900"
        ))
        .child(div().class(tw!("size-2 rounded-full bg-red-500")));
    let placeholder = div().class(tw!("size-6 shrink-0"));
    let header = div()
        .class(tw!(
            "flex items-center gap-3 border-b border-zinc-200 bg-white px-4 py-2 text-sm text-zinc-900"
        ))
        .child(if options.spinner_in_menu {
            placeholder
        } else {
            spinner
        })
        .child(text("Loading"));
    let root = div()
        .class(tw!("flex h-screen w-screen flex-col bg-zinc-100"))
        .child(header)
        .child(grid)
        .child(rows);
    if options.surface {
        root.child(rui::core::view::surface(BUSY_SURFACE_ID).class(tw!("size-10 shrink-0")))
    } else {
        root
    }
}

/// Builds one row with a dropdown menu of [`BUSY_MENU_ITEMS`] entries.
///
/// The content stays mounted while the menu is closed; `open` opens it on
/// mount and `spinner` adds a turning ring to the content.
fn menu_row(index: usize, open: bool, spinner: bool) -> impl View {
    let mut items = Children::new();
    for item in 0..BUSY_MENU_ITEMS {
        items = items.child(menu::Item(
            menu::ItemProps::builder()
                .value(format!("entry-{item}"))
                .label(format!("Entry {item}"))
                .child(text(format!("Entry {item}")))
                .build(),
        ));
    }
    if spinner {
        items = items.child(div().class(tw!(
            "size-4 animate-spin rounded-full border-2 border-zinc-900"
        )));
    }
    let mut root = menu::RootProps::builder()
        .child(menu::Trigger(
            menu::TriggerProps::builder()
                .label(format!("Menu {index}"))
                .build(),
        ))
        .child(menu::Content(
            menu::ContentProps::builder().children(items).build(),
        ));
    if open {
        root = root.default_open(true);
    }
    div()
        .class(tw!("flex items-center gap-2 text-sm text-zinc-900"))
        .child(text(format!("Row {index}")))
        .child(menu::Root(root.build()))
}
