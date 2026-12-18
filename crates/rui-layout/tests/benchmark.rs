//! Benchmark-style test for large layout trees.

use std::time::Instant;

use rui_core::geom::{Rect, Size};
use rui_core::traits::{LayoutEngine, LayoutId};
use rui_layout::TaffyLayoutEngine;
use rui_style::{ComputedStyle, Display, Length};

const NODE_COUNT: usize = 10_000;

#[test]
fn benchmark_ten_thousand_nodes() {
    let mut engine = TaffyLayoutEngine::new();
    let root_style = ComputedStyle {
        display: Display::Flex,
        flex_wrap: rui_style::FlexWrap::Wrap,
        width: Length::px(1000.0),
        ..ComputedStyle::default()
    };
    let root = engine.create_node(&root_style);

    let leaf_style = ComputedStyle {
        width: Length::px(10.0),
        height: Length::px(10.0),
        ..ComputedStyle::default()
    };
    let children: Vec<LayoutId> = (0..NODE_COUNT)
        .map(|_| engine.create_node(&leaf_style))
        .collect();
    engine.set_children(root, &children);

    let started = Instant::now();
    let output = engine.compute(root, Size::new(1000.0, 1000.0), 1.0, &mut |_| Size::ZERO);
    let elapsed = started.elapsed();

    assert_eq!(output.nodes.len(), NODE_COUNT + 1);
    assert_eq!(output.root_size, Size::new(1000.0, 1000.0));
    let last = output.get(children[NODE_COUNT - 1]).expect("last leaf");
    assert_eq!(last.rect, Rect::new(990.0, 990.0, 10.0, 10.0));
    eprintln!(
        "layout of {} nodes took {:?} ({:.2} ms)",
        NODE_COUNT + 1,
        elapsed,
        elapsed.as_secs_f64() * 1000.0
    );
    assert!(
        elapsed.as_secs_f64() < 10.0,
        "layout of {NODE_COUNT} nodes took {elapsed:?}, expected under 10 s in a debug build"
    );

    // A second compute with no changes should hit the taffy cache.
    let started = Instant::now();
    let cached = engine.compute(root, Size::new(1000.0, 1000.0), 1.0, &mut |_| {
        panic!("unchanged tree should not be remeasured")
    });
    let cached_elapsed = started.elapsed();
    assert_eq!(cached.nodes.len(), NODE_COUNT + 1);
    eprintln!("cached recompute took {:?}", cached_elapsed);

    // Relayout after changing a single leaf.
    let updated_leaf_style = ComputedStyle {
        height: Length::px(20.0),
        ..leaf_style
    };
    let started = Instant::now();
    engine.update_node(children[NODE_COUNT - 1], &updated_leaf_style);
    let relayout = engine.compute(root, Size::new(1000.0, 1000.0), 1.0, &mut |_| {
        panic!("layout of plain leaves should not call measure")
    });
    let relayout_elapsed = started.elapsed();
    assert_eq!(relayout.nodes.len(), NODE_COUNT + 1);
    let last = relayout
        .get(children[NODE_COUNT - 1])
        .expect("last leaf after relayout");
    assert_eq!(last.rect, Rect::new(990.0, 990.0, 10.0, 20.0));
    eprintln!(
        "relayout of {} nodes after changing one leaf took {:?} ({:.2} ms)",
        NODE_COUNT + 1,
        relayout_elapsed,
        relayout_elapsed.as_secs_f64() * 1000.0
    );
    assert!(
        relayout_elapsed.as_secs_f64() < 10.0,
        "relayout of {NODE_COUNT} nodes took {relayout_elapsed:?}, expected under 10 s in a debug build"
    );
}
