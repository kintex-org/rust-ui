//! Tests for `VirtualList::follow_end`.
//!
//! Each [`Chat::frame`] renders exactly one frame, so a correction that arrives
//! one frame late fails the position checks. The tests are skipped when no GPU
//! adapter is available unless `CI` or `RUI_REQUIRE_GPU` is set.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use rui_core::events::{InputEvent, ScrollEvent, ScrollPhase};
use rui_core::geom::{Point, Rect, Size};
use rui_core::reactive::{IntoProp, Signal, effect, signal};
use rui_core::tree::NodeId;
use rui_core::view::{div, text};
use rui_primitives::virtual_list::{
    FOLLOW_END_THRESHOLD, RowHeightMode, RowState, ScrollAlign, VirtualList, VirtualListHandle,
};
use rui_style::{Class, InlineStyle, Length, Prop as StyleProp};
use rui_test::HeadlessApp;

const FIXED: RowHeightMode = RowHeightMode::Fixed(40.0);
const MEASURED: RowHeightMode = RowHeightMode::Measured { estimated: 50.0 };

#[derive(Clone, Debug, PartialEq)]
struct Message {
    id: usize,
    height: f32,
}

fn message(id: usize, height: f32) -> Message {
    Message { id, height }
}

/// Messages whose heights fit `mode`: equal in fixed mode, mixed otherwise.
fn messages(mode: RowHeightMode, ids: std::ops::Range<usize>) -> Vec<Message> {
    ids.map(|id| message(id, row_height(mode, id))).collect()
}

fn row_height(mode: RowHeightMode, id: usize) -> f32 {
    match mode {
        RowHeightMode::Fixed(height) => height,
        RowHeightMode::Measured { .. } => 30.0 + (id % 7) as f32 * 17.0,
    }
}

fn style(width: f32, height: f32) -> Class {
    InlineStyle::new()
        .prop(StyleProp::Width(Length::Px(width)))
        .prop(StyleProp::Height(Length::Px(height)))
        .into_class()
}

struct Chat {
    app: HeadlessApp,
    items: Signal<Vec<Message>>,
    viewport: Signal<Size>,
    handle: VirtualListHandle,
}

struct Options {
    mode: RowHeightMode,
    scale: f32,
    container: Option<Class>,
}

impl Chat {
    fn new(mode: RowHeightMode, initial: Vec<Message>) -> Option<Self> {
        Self::with(mode, initial, true)
    }

    fn with<M>(
        mode: RowHeightMode,
        initial: Vec<Message>,
        follow: impl IntoProp<bool, M>,
    ) -> Option<Self> {
        let options = Options {
            mode,
            scale: 1.0,
            container: None,
        };
        Self::with_options(options, initial, follow)
    }

    fn with_options<M>(
        options: Options,
        initial: Vec<Message>,
        follow: impl IntoProp<bool, M>,
    ) -> Option<Self> {
        let items = signal(initial);
        let viewport = signal(Size::new(400.0, 300.0));
        let slot = Rc::new(RefCell::new(None));
        let list = VirtualList::reactive(
            items,
            |message: &Message| message.id,
            |row: RowState<Message>| {
                let item = row.item();
                div()
                    .class(move || {
                        InlineStyle::new()
                            .prop(StyleProp::Height(Length::Px(item.get().height)))
                            .into_class()
                    })
                    .child(text(format!("Message {}", item.get_untracked().id)))
            },
        )
        .row_height_mode(options.mode)
        .overscan(3)
        .follow_end(follow)
        .handle(Rc::clone(&slot))
        .class(
            options.container.unwrap_or(
                InlineStyle::new()
                    .prop(StyleProp::Width(Length::Percent(100.0)))
                    .prop(StyleProp::Height(Length::Percent(100.0)))
                    .into_class(),
            ),
        );
        let root = div()
            .class(move || {
                let size = viewport.get();
                style(size.width, size.height)
            })
            .child(list);
        let app = match HeadlessApp::new(Size::new(600.0, 600.0), options.scale, root) {
            Ok(app) => app,
            Err(error) => {
                if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some()
                {
                    panic!("headless test requires a wgpu adapter: {error}");
                }
                eprintln!("skipping headless test: {error}");
                return None;
            }
        };
        let handle = slot.borrow().clone().expect("handle is set on mount");
        Some(Self {
            app,
            items,
            viewport,
            handle,
        })
    }

    /// Renders one frame if the tree needs one.
    fn frame(&mut self) {
        let frames = self
            .app
            .advance_time(Duration::from_millis(16))
            .expect("frame");
        assert!(frames <= 1);
    }

    fn settle(&mut self) {
        for _ in 0..20 {
            if !self.app.needs_frame() {
                return;
            }
            self.frame();
        }
        panic!("list did not settle");
    }

    fn nodes(&self, attribute: &str) -> Vec<NodeId> {
        self.app
            .tree()
            .nodes()
            .filter(|node| node.attributes().iter().any(|(name, _)| name == attribute))
            .map(|node| node.id())
            .collect()
    }

    fn container(&self) -> NodeId {
        self.nodes("data-virtual-list")[0]
    }

    fn bounds(&self, node: NodeId) -> Rect {
        self.app.tree().handle().bounds(node).unwrap_or(Rect::ZERO)
    }

    fn offset(&self) -> f32 {
        self.app.tree().scroll_offset(self.container()).y
    }

    fn max_offset(&self) -> f32 {
        let metrics = self.app.tree().handle().scroll_metrics(self.container());
        metrics.get_untracked().max_offset().y
    }

    /// Top and bottom of every visible row relative to the viewport, by id.
    fn visible(&self) -> BTreeMap<usize, (f32, f32)> {
        let items = self.items.get_untracked();
        let container = self.bounds(self.container());
        self.nodes("data-virtual-list-row")
            .into_iter()
            .filter_map(|node| {
                let index: usize = self
                    .app
                    .tree()
                    .node(node)?
                    .attributes()
                    .iter()
                    .find(|(name, _)| name == "data-index")?
                    .1
                    .parse()
                    .ok()?;
                let bounds = self.bounds(node);
                let top = bounds.origin.y - container.origin.y;
                let bottom = top + bounds.size.height;
                (bottom > 0.0 && top < container.size.height)
                    .then(|| (items[index].id, (top, bottom)))
            })
            .collect()
    }

    /// The last row ends exactly at the viewport bottom.
    #[track_caller]
    fn assert_at_end(&self) {
        self.assert_at_end_within(0.01);
    }

    #[track_caller]
    fn assert_at_end_within(&self, tolerance: f32) {
        let last = self.items.get_untracked().last().expect("rows").id;
        let visible = self.visible();
        let (_, bottom) = visible
            .get(&last)
            .unwrap_or_else(|| panic!("last row {last} is not visible: {visible:?}"));
        let height = self.bounds(self.container()).size.height;
        assert!(
            (bottom - height).abs() < tolerance,
            "last row ends at {bottom}, viewport at {height}"
        );
        assert!(self.handle.at_end().get_untracked());
    }

    /// Every row of `before` that is still visible kept its top.
    #[track_caller]
    fn assert_unmoved(&self, before: &BTreeMap<usize, (f32, f32)>) {
        let now = self.visible();
        let mut compared = 0;
        for (id, (top, _)) in before {
            if let Some((new_top, _)) = now.get(id) {
                compared += 1;
                assert!(
                    (new_top - top).abs() < 0.01,
                    "row {id} moved from {top} to {new_top}"
                );
            }
        }
        assert!(compared > 0, "no common row: {before:?} -> {now:?}");
    }

    fn following(&self) -> bool {
        self.handle.following().get_untracked()
    }

    fn append(&self, height: f32) {
        self.items.update(|items| {
            let id = items.iter().map(|item| item.id + 1).max().unwrap_or(0);
            items.push(message(id, height));
        });
    }

    fn grow_last(&self, by: f32) {
        self.items
            .update(|items| items.last_mut().expect("rows").height += by);
    }

    /// Delivers a wheel event without rendering.
    fn wheel(&mut self, delta: f32, phase: ScrollPhase) {
        let bounds = self.bounds(self.container());
        let center = Point::new(
            bounds.origin.x + bounds.size.width / 2.0,
            bounds.origin.y + bounds.size.height / 2.0,
        );
        self.app.tree_mut().handle_event(InputEvent::Scroll(
            ScrollEvent::new(center, Point::new(0.0, delta)).with_phase(phase),
        ));
    }

    fn scroll(&mut self, delta: f32) {
        self.wheel(delta, ScrollPhase::Moved);
        self.frame();
    }
}

macro_rules! chat {
    ($($args:expr),*) => {
        match Chat::new($($args),*) {
            Some(chat) => chat,
            None => return,
        }
    };
}

#[test]
fn starts_at_the_end_in_the_first_frame() {
    for mode in [FIXED, MEASURED] {
        let mut chat = chat!(mode, messages(mode, 0..500));
        chat.assert_at_end();
        assert!(chat.following());
        chat.settle();
        chat.assert_at_end();
    }
}

#[test]
fn default_mode_does_not_follow() {
    let Some(mut chat) = Chat::with(MEASURED, messages(MEASURED, 0..50), false) else {
        return;
    };
    chat.settle();
    assert_eq!(chat.offset(), 0.0);
    assert!(!chat.following());
    assert!(!chat.handle.at_end().get_untracked());
    for _ in 0..4 {
        // Measuring the rows there moves the end, and nothing follows it.
        chat.scroll(100_000.0);
        chat.settle();
    }
    chat.assert_at_end();
    let before = chat.visible();
    chat.append(60.0);
    chat.frame();
    assert!(!chat.following());
    assert!(!chat.handle.at_end().get_untracked());
    chat.assert_unmoved(&before);
}

#[test]
fn appended_rows_stay_at_the_end_in_every_frame() {
    for mode in [FIXED, MEASURED] {
        let mut chat = chat!(mode, messages(mode, 0..100));
        chat.settle();
        for step in 0..30 {
            chat.append(row_height(mode, step * 3));
            chat.frame();
            chat.assert_at_end();
        }
        // Several rows at once, taller together than the viewport.
        chat.items
            .update(|items| items.extend(messages(mode, 1000..1020)));
        chat.frame();
        chat.assert_at_end();
        chat.settle();
        chat.assert_at_end();
        assert!(chat.following());
    }
}

#[test]
fn growing_last_row_stays_at_the_end_in_every_frame() {
    let mut chat = chat!(MEASURED, messages(MEASURED, 0..100));
    chat.settle();
    for by in [20.0, 1.0, 0.0, 140.0, 400.0, -300.0, -17.0, 20.0] {
        chat.grow_last(by);
        chat.frame();
        chat.assert_at_end();
        assert!(chat.following());
    }
    chat.settle();
    chat.assert_at_end();
}

#[test]
fn remeasured_rows_above_stay_at_the_end() {
    let mut chat = chat!(MEASURED, messages(MEASURED, 0..100));
    chat.settle();
    for by in [35.0, -20.0] {
        chat.items.update(|items| items[98].height += by);
        chat.frame();
        chat.assert_at_end();
    }
}

#[test]
fn fractional_heights_keep_the_last_pixel_visible() {
    for scale in [1.0, 1.5, 2.0, 3.0] {
        for mode in [
            RowHeightMode::Fixed(33.3),
            RowHeightMode::Measured { estimated: 24.7 },
        ] {
            let options = Options {
                mode,
                scale,
                container: None,
            };
            let initial = (0..200).map(|id| message(id, 33.3)).collect();
            let Some(mut chat) = Chat::with_options(options, initial, true) else {
                return;
            };
            // Fixed rows keep their fractional height, so the row and the total
            // can round to neighboring device pixels.
            let tolerance = match mode {
                RowHeightMode::Fixed(_) => 1.0 / scale + 0.01,
                RowHeightMode::Measured { .. } => 0.01,
            };
            chat.settle();
            chat.assert_at_end_within(tolerance);
            for _ in 0..12 {
                chat.append(33.3);
                chat.frame();
                chat.assert_at_end_within(tolerance);
            }
            if matches!(mode, RowHeightMode::Measured { .. }) {
                for _ in 0..12 {
                    chat.grow_last(0.35);
                    chat.frame();
                    chat.assert_at_end_within(tolerance);
                }
            }
            chat.settle();
            assert!(chat.following());
        }
    }
}

#[test]
fn padded_container_follows_to_the_end_of_its_padding() {
    let container = InlineStyle::new()
        .prop(StyleProp::Width(Length::Px(400.0)))
        .prop(StyleProp::Height(Length::Px(300.0)))
        .prop(StyleProp::PaddingTop(Length::Px(16.0)))
        .prop(StyleProp::PaddingBottom(Length::Px(16.0)))
        .into_class();
    let options = Options {
        mode: MEASURED,
        scale: 1.0,
        container: Some(container),
    };
    let Some(mut chat) = Chat::with_options(options, messages(MEASURED, 0..50), true) else {
        return;
    };
    chat.settle();
    for _ in 0..5 {
        chat.append(90.0);
        chat.frame();
        assert_eq!(chat.offset(), chat.max_offset());
        assert!(chat.following());
    }
    chat.settle();
    assert!(!chat.app.needs_frame());
}

#[test]
fn viewport_resize_stays_at_the_end() {
    for mode in [FIXED, MEASURED] {
        let mut chat = chat!(mode, messages(mode, 0..100));
        chat.settle();
        for (width, height) in [
            (400.0, 180.0),
            (400.0, 420.0),
            (250.0, 420.0),
            (500.0, 301.0),
        ] {
            chat.viewport.set(Size::new(width, height));
            chat.frame();
            chat.assert_at_end();
            assert!(chat.following());
        }
        chat.settle();
        chat.assert_at_end();
    }
}

#[test]
fn width_change_near_the_end_keeps_released_rows_in_place() {
    let mut chat = chat!(MEASURED, messages(MEASURED, 0..100));
    chat.settle();
    chat.scroll(-90.0);
    chat.settle();
    let before = chat.visible();
    for width in [250.0, 500.0] {
        chat.viewport.set(Size::new(width, 300.0));
        chat.frame();
        chat.assert_unmoved(&before);
        chat.settle();
        chat.assert_unmoved(&before);
        assert!(!chat.following());
    }
}

#[test]
fn scrolling_up_during_streaming_never_moves_visible_rows() {
    for mode in [FIXED, MEASURED] {
        let mut chat = chat!(mode, messages(mode, 0..300));
        chat.settle();
        chat.grow_last(0.0);
        // The chunk lands between the wheel event and the frame, where a list
        // that still believes it follows would swallow the scroll.
        for step in 0..60 {
            let before = chat.visible();
            let delta = if step % 4 == 3 { 0.0 } else { -23.0 };
            chat.wheel(delta, ScrollPhase::Moved);
            if mode == FIXED || step % 5 == 0 {
                chat.append(row_height(mode, step));
            } else {
                chat.grow_last(12.0);
            }
            chat.frame();
            assert!(!chat.following(), "step {step}");
            let expected = before
                .into_iter()
                .map(|(id, (top, bottom))| (id, (top - delta, bottom - delta)))
                .collect();
            chat.assert_unmoved(&expected);
        }
    }
}

#[test]
fn smallest_scroll_up_releases() {
    let mut chat = chat!(MEASURED, messages(MEASURED, 0..100));
    chat.settle();
    chat.scroll(-1.0);
    assert!(!chat.following());
    assert!(
        chat.handle.at_end().get_untracked(),
        "still within threshold"
    );
    let before = chat.visible();
    for _ in 0..5 {
        chat.grow_last(30.0);
        chat.frame();
        chat.assert_unmoved(&before);
    }
    assert!(!chat.handle.at_end().get_untracked());
}

#[test]
fn large_scroll_up_over_unmeasured_rows_keeps_seen_rows() {
    let mut chat = chat!(MEASURED, messages(MEASURED, 0..300));
    chat.settle();
    for _ in 0..12 {
        let before = chat.visible();
        chat.scroll(-270.0);
        let expected = before
            .into_iter()
            .map(|(id, (top, bottom))| (id, (top + 270.0, bottom + 270.0)))
            .collect();
        chat.assert_unmoved(&expected);
        chat.settle();
        chat.assert_unmoved(&expected);
    }
}

#[test]
fn returning_within_the_threshold_follows_again() {
    for mode in [FIXED, MEASURED] {
        let mut chat = chat!(mode, messages(mode, 0..100));
        chat.settle();
        chat.scroll(-200.0);
        chat.settle();
        chat.scroll(200.0 - FOLLOW_END_THRESHOLD - 1.0);
        chat.settle();
        assert!(!chat.following(), "just outside the threshold");
        chat.scroll(1.0);
        assert!(chat.following());
        chat.assert_at_end();
        chat.append(row_height(mode, 5));
        chat.frame();
        chat.assert_at_end();
    }
}

#[test]
fn momentum_scroll_releases_and_engages_once() {
    let mut chat = chat!(MEASURED, messages(MEASURED, 0..300));
    chat.settle();
    let changes = Rc::new(Cell::new(0));
    let (following, counter) = (chat.handle.following(), Rc::clone(&changes));
    let _watch = effect(move || {
        following.get();
        counter.set(counter.get() + 1);
    });
    let gesture = |chat: &mut Chat, sign: f32| {
        chat.wheel(0.0, ScrollPhase::Started);
        chat.frame();
        // Finger movement, then the decaying momentum after the finger lifts.
        for delta in [2.0, 18.0, 45.0] {
            chat.wheel(sign * delta, ScrollPhase::Moved);
            chat.grow_last(6.0);
            chat.frame();
        }
        chat.wheel(0.0, ScrollPhase::Ended);
        for delta in [40.0, 22.0, 9.0, 3.0, 0.5] {
            chat.wheel(sign * delta, ScrollPhase::Moved);
            chat.grow_last(6.0);
            chat.frame();
        }
        chat.wheel(0.0, ScrollPhase::Ended);
        chat.frame();
    };
    // Rows above are measured on the way and correct the offset, so the
    // distance shows in the visible rows.
    let before = chat.visible();
    gesture(&mut chat, -1.0);
    assert!(!chat.following());
    let after = chat.visible();
    let moved: Vec<f32> = before
        .iter()
        .filter_map(|(id, (top, _))| Some(after.get(id)?.0 - top))
        .collect();
    assert!(!moved.is_empty(), "no common row: {before:?} -> {after:?}");
    assert!(
        moved.iter().all(|distance| (distance - 139.5).abs() < 0.01),
        "rows moved by {moved:?}"
    );
    assert_eq!(changes.get(), 2, "released exactly once");
    for _ in 0..3 {
        gesture(&mut chat, 1.0);
    }
    assert!(chat.following());
    chat.assert_at_end();
    assert_eq!(changes.get(), 3, "engaged exactly once");
}

#[test]
fn keyboard_and_scrollbar_release_and_engage() {
    let mut chat = chat!(MEASURED, messages(MEASURED, 0..100));
    chat.settle();
    for (up, down) in [("PageUp", "End"), ("ArrowUp", "ArrowDown"), ("Home", "End")] {
        chat.app.key(up).expect("key");
        chat.settle();
        assert!(!chat.following(), "{up} releases");
        // Rows measured on the way can move the end, so press until there.
        for _ in 0..4 {
            chat.app.key(down).expect("key");
            chat.settle();
        }
        assert!(chat.following(), "{down} engages");
        chat.assert_at_end();
    }
    // Scrollbars move the container through `TreeHandle::scroll_to`.
    let container = chat.container();
    let end = chat.offset();
    let drag = |chat: &mut Chat, y: f32| {
        let handle = chat.app.tree().handle();
        handle.scroll_to(container, Point::new(0.0, y));
        chat.grow_last(10.0);
        chat.settle();
    };
    drag(&mut chat, end - 500.0);
    assert!(!chat.following());
    let end = chat.max_offset();
    drag(&mut chat, end);
    assert!(chat.following());
    chat.assert_at_end();
}

#[test]
fn scroll_to_index_releases_away_from_the_end_only() {
    for mode in [FIXED, MEASURED] {
        let mut chat = chat!(mode, messages(mode, 0..200));
        chat.settle();
        chat.handle.scroll_to_index(199, ScrollAlign::End);
        chat.settle();
        assert!(chat.following());

        chat.handle.scroll_to_index(40, ScrollAlign::Start);
        assert!(!chat.following());
        chat.append(row_height(mode, 1));
        chat.frame();
        chat.settle();
        assert!(!chat.following());
        assert!(
            chat.visible()[&40].0.abs() < 0.01,
            "row 40 is at the top: {:?}",
            chat.visible()
        );

        chat.handle.scroll_to_index(200, ScrollAlign::End);
        chat.settle();
        assert!(chat.following());
        chat.assert_at_end();
    }
}

#[test]
fn scroll_to_end_engages_through_unmeasured_rows() {
    let mut chat = chat!(MEASURED, messages(MEASURED, 0..300));
    chat.settle();
    chat.app.key("Home").expect("key");
    chat.settle();
    chat.items
        .update(|items| items.extend(messages(MEASURED, 300..340)));
    chat.settle();
    assert!(!chat.following() && !chat.handle.at_end().get_untracked());
    chat.handle.scroll_to_end();
    assert!(chat.following());
    chat.frame();
    chat.settle();
    chat.assert_at_end();
    chat.append(120.0);
    chat.frame();
    chat.assert_at_end();
}

#[test]
fn scroll_to_end_without_follow_mode_scrolls_once() {
    for mode in [FIXED, MEASURED] {
        let Some(mut chat) = Chat::with(mode, messages(mode, 0..300), false) else {
            return;
        };
        chat.settle();
        // Also reaches a row appended in the same turn.
        chat.append(row_height(mode, 6));
        chat.handle.scroll_to_end();
        chat.settle();
        chat.assert_at_end();
        assert!(!chat.following());
        let before = chat.visible();
        chat.append(row_height(mode, 4));
        chat.frame();
        chat.assert_unmoved(&before);
    }
}

#[test]
fn prepending_keeps_visible_rows() {
    for mode in [FIXED, MEASURED] {
        let mut chat = chat!(mode, messages(mode, 1000..1100));
        chat.settle();
        let mut first = 1000;
        let mut prepend = |chat: &mut Chat, following: bool| {
            let before = chat.visible();
            first -= 25;
            let older = messages(mode, first..first + 25);
            chat.items.update(|items| {
                items.splice(0..0, older);
            });
            chat.frame();
            chat.assert_unmoved(&before);
            chat.settle();
            chat.assert_unmoved(&before);
            assert_eq!(chat.following(), following);
        };
        prepend(&mut chat, true);
        chat.assert_at_end();
        // Near the end the new offset lies beyond the old scroll range.
        chat.scroll(-30.0);
        prepend(&mut chat, false);
        chat.scroll(-900.0);
        chat.settle();
        prepend(&mut chat, false);
        // Loading older messages while resting at the top.
        for _ in 0..20 {
            chat.app.key("Home").expect("key");
            chat.settle();
        }
        assert_eq!(chat.offset(), 0.0);
        prepend(&mut chat, false);
    }
}

#[test]
fn prepend_does_not_swallow_a_scroll_of_the_same_frame() {
    for mode in [FIXED, MEASURED] {
        let mut chat = chat!(mode, messages(mode, 1000..1100));
        chat.settle();
        chat.scroll(-400.0);
        chat.settle();
        let before = chat.visible();
        chat.wheel(-20.0, ScrollPhase::Moved);
        chat.items.update(|items| {
            items.splice(0..0, messages(mode, 0..10));
        });
        chat.frame();
        let expected = before
            .into_iter()
            .map(|(id, (top, bottom))| (id, (top + 20.0, bottom + 20.0)))
            .collect();
        chat.assert_unmoved(&expected);
    }
}

#[test]
fn capped_history_keeps_both_states() {
    // One row leaves at the top for each appended row: equal total in fixed
    // mode, so no layout change announces the correction.
    for mode in [FIXED, MEASURED] {
        let mut chat = chat!(mode, messages(mode, 0..100));
        chat.settle();
        let step = |chat: &mut Chat| {
            chat.items.update(|items| {
                items.remove(0);
            });
            chat.append(row_height(mode, 3));
            chat.frame();
        };
        for _ in 0..10 {
            step(&mut chat);
            chat.assert_at_end();
        }
        chat.scroll(-500.0);
        chat.settle();
        for _ in 0..10 {
            let before = chat.visible();
            step(&mut chat);
            chat.assert_unmoved(&before);
            assert!(!chat.following());
        }
    }
}

#[test]
fn short_content_follows_once_it_overflows() {
    for mode in [FIXED, MEASURED] {
        let mut chat = chat!(mode, Vec::new());
        chat.settle();
        assert!(chat.following() && chat.handle.at_end().get_untracked());
        chat.append(row_height(mode, 0));
        chat.frame();
        assert_eq!(chat.offset(), 0.0);
        chat.scroll(-50.0);
        assert!(chat.following(), "nothing to scroll");
        for id in 1..20 {
            chat.append(row_height(mode, id));
            chat.frame();
            assert!(chat.following());
            assert_eq!(chat.offset(), chat.max_offset());
        }
        chat.assert_at_end();
        // Back to a short and an empty list.
        chat.scroll(-60.0);
        assert!(!chat.following());
        chat.items.update(|items| items.truncate(2));
        chat.settle();
        assert_eq!(chat.offset(), 0.0);
        assert!(chat.following(), "short content is at the end");
        chat.items.set(Vec::new());
        chat.settle();
        assert!(chat.following() && chat.handle.at_end().get_untracked());
    }
}

#[test]
fn removing_and_replacing_rows_stays_at_the_end() {
    for mode in [FIXED, MEASURED] {
        let mut chat = chat!(mode, messages(mode, 0..100));
        chat.settle();
        for _ in 0..5 {
            chat.items.update(|items| {
                items.pop();
            });
            chat.frame();
            chat.assert_at_end();
        }
        for ids in [1000..1080, 2000..2300, 3000..3300] {
            chat.items.set(messages(mode, ids));
            chat.frame();
            chat.settle();
            chat.assert_at_end();
            assert!(chat.following());
        }
        // Released: a replaced list keeps its offset and stays released.
        chat.scroll(-3000.0);
        chat.settle();
        chat.items.set(messages(mode, 5000..5300));
        chat.settle();
        assert!(!chat.following());
    }
}

#[test]
fn toggling_the_mode_never_jumps() {
    let follow = signal(false);
    let Some(mut chat) = Chat::with(MEASURED, messages(MEASURED, 0..100), follow) else {
        return;
    };
    chat.settle();
    follow.set(true);
    chat.settle();
    assert!(!chat.following(), "away from the end");
    assert_eq!(chat.offset(), 0.0);
    chat.handle.scroll_to_end();
    chat.settle();
    assert!(chat.following());
    chat.assert_at_end();

    follow.set(false);
    assert!(!chat.following());
    let before = chat.visible();
    chat.append(80.0);
    chat.frame();
    chat.assert_unmoved(&before);

    chat.scroll(1000.0);
    chat.settle();
    assert!(!chat.following());
    follow.set(true);
    assert!(chat.following(), "already at the end");
    chat.append(80.0);
    chat.frame();
    chat.assert_at_end();
}

#[test]
fn at_end_does_not_flicker_while_streaming() {
    let mut chat = chat!(MEASURED, messages(MEASURED, 0..100));
    chat.settle();
    let runs = Rc::new(Cell::new(0));
    let (at_end, counter) = (chat.handle.at_end(), Rc::clone(&runs));
    let _watch = effect(move || {
        at_end.get();
        counter.set(counter.get() + 1);
    });
    for step in 0..20 {
        if step % 4 == 0 {
            chat.append(40.0);
        } else {
            chat.grow_last(25.0);
        }
        chat.frame();
    }
    assert_eq!(runs.get(), 1);
}

#[test]
fn hidden_list_follows_after_it_is_shown_again() {
    let mut chat = chat!(MEASURED, messages(MEASURED, 0..100));
    chat.settle();
    chat.viewport.set(Size::new(400.0, 0.0));
    chat.settle();
    chat.append(70.0);
    chat.settle();
    chat.viewport.set(Size::new(400.0, 300.0));
    chat.frame();
    chat.settle();
    assert!(chat.following());
    chat.assert_at_end();
}

/// Opening a list whose rows are much taller than the estimate mounts only the
/// rows it keeps. The end moves when the first rows are measured, and the
/// window must not fall back to the offset of the layout before that.
#[test]
fn opening_tall_rows_mounts_only_the_kept_window() {
    let built = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&built);
    let list = VirtualList::reactive(
        (0..40).collect::<Vec<usize>>(),
        |id| *id,
        move |row: RowState<usize>| {
            log.borrow_mut().push(row.index().get_untracked());
            div().class(style(400.0, 2_000.0))
        },
    )
    .row_height_mode(MEASURED)
    .overscan(2)
    .follow_end(true)
    .class(style(400.0, 600.0));
    let mut app = match HeadlessApp::new(Size::new(600.0, 600.0), 1.0, list) {
        Ok(app) => app,
        Err(error) => {
            if std::env::var_os("CI").is_some() || std::env::var_os("RUI_REQUIRE_GPU").is_some() {
                panic!("headless test requires a wgpu adapter: {error}");
            }
            eprintln!("skipping headless test: {error}");
            return;
        }
    };
    for _ in 0..4 {
        app.advance_time(Duration::from_millis(16)).expect("frame");
    }
    let mut built = built.borrow().clone();
    built.sort_unstable();
    assert_eq!(built, [37, 38, 39], "the visible row and two overscan rows");
}
