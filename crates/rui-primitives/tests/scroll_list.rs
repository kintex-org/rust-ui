//! Tests for ScrollArea and VirtualList primitives.

use rui_core::geom::{Point, Size};
use rui_core::scroll::ScrollMetrics;
use rui_primitives::scroll_area::{ScrollbarOrientation, thumb_geometry};
use rui_primitives::virtual_list::{
    RowHeightIndex, RowHeightMode, anchor_scroll_offset, scroll_offset_for_index,
};

// --- ScrollMetrics / Scrollbar geometry ---

#[test]
fn scroll_metrics_max_offset() {
    let metrics = ScrollMetrics {
        offset: Point::ZERO,
        viewport: Size::new(200.0, 100.0),
        content: Size::new(500.0, 400.0),
    };
    assert_eq!(metrics.max_offset(), Point::new(300.0, 300.0));
}

#[test]
fn scroll_metrics_max_offset_clamps_at_zero() {
    let metrics = ScrollMetrics {
        offset: Point::ZERO,
        viewport: Size::new(200.0, 100.0),
        content: Size::new(100.0, 50.0),
    };
    assert_eq!(metrics.max_offset(), Point::ZERO);
}

#[test]
fn thumb_geometry_proportional_to_viewport_ratio() {
    let metrics = ScrollMetrics {
        offset: Point::ZERO,
        viewport: Size::new(100.0, 100.0),
        content: Size::new(100.0, 400.0),
    };
    // Viewport is 1/4 of content, so thumb is 1/4 of track.
    let (pos, size) = thumb_geometry(&metrics, ScrollbarOrientation::Vertical, 200.0);
    assert_eq!(size, 50.0);
    assert_eq!(pos, 0.0);
}

#[test]
fn thumb_geometry_position_tracks_scroll_offset() {
    let metrics = ScrollMetrics {
        offset: Point::new(0.0, 150.0),
        viewport: Size::new(100.0, 100.0),
        content: Size::new(100.0, 400.0),
    };
    // Max scroll = 300, offset = 150 (halfway).
    // Thumb size = 50, scrollable track = 150, pos = 150 * 150/300 = 75.
    let (pos, size) = thumb_geometry(&metrics, ScrollbarOrientation::Vertical, 200.0);
    assert_eq!(size, 50.0);
    assert_eq!(pos, 75.0);
}

#[test]
fn thumb_geometry_at_max_scroll() {
    let metrics = ScrollMetrics {
        offset: Point::new(0.0, 300.0),
        viewport: Size::new(100.0, 100.0),
        content: Size::new(100.0, 400.0),
    };
    let (pos, size) = thumb_geometry(&metrics, ScrollbarOrientation::Vertical, 200.0);
    assert_eq!(size, 50.0);
    assert_eq!(pos, 150.0); // scrollable_track = 200 - 50 = 150
}

#[test]
fn thumb_geometry_hidden_when_content_fits() {
    let metrics = ScrollMetrics {
        offset: Point::ZERO,
        viewport: Size::new(100.0, 100.0),
        content: Size::new(100.0, 80.0),
    };
    let (pos, size) = thumb_geometry(&metrics, ScrollbarOrientation::Vertical, 200.0);
    assert_eq!(pos, 0.0);
    assert_eq!(size, 200.0); // full track
}

#[test]
fn thumb_geometry_minimum_size() {
    let metrics = ScrollMetrics {
        offset: Point::ZERO,
        viewport: Size::new(100.0, 10.0),
        content: Size::new(100.0, 10000.0),
    };
    let (_pos, size) = thumb_geometry(&metrics, ScrollbarOrientation::Vertical, 200.0);
    // 200 * 10/10000 = 0.2, clamped to minimum 20.
    assert_eq!(size, 20.0);
}

#[test]
fn thumb_geometry_horizontal() {
    let metrics = ScrollMetrics {
        offset: Point::new(50.0, 0.0),
        viewport: Size::new(100.0, 100.0),
        content: Size::new(300.0, 100.0),
    };
    let (pos, size) = thumb_geometry(&metrics, ScrollbarOrientation::Horizontal, 200.0);
    // Thumb = 200 * 100/300 = 66.67, scrollable = 133.33, max = 200
    // pos = 133.33 * 50/200 = 33.33
    assert!((size - 66.67).abs() < 0.1);
    assert!((pos - 33.33).abs() < 0.1);
}

// --- RowHeightIndex ---

#[test]
fn row_height_index_uniform() {
    let index = RowHeightIndex::uniform(100, 20.0);
    assert_eq!(index.len(), 100);
    assert_eq!(index.total_height(), 2000.0);
    assert_eq!(index.offset_of(0), 0.0);
    assert_eq!(index.offset_of(50), 1000.0);
    assert_eq!(index.height_of(50), 20.0);
}

#[test]
fn row_height_index_from_heights() {
    let index = RowHeightIndex::from_heights(&[10.0, 20.0, 30.0, 40.0]);
    assert_eq!(index.len(), 4);
    assert_eq!(index.total_height(), 100.0);
    assert_eq!(index.offset_of(0), 0.0);
    assert_eq!(index.offset_of(1), 10.0);
    assert_eq!(index.offset_of(2), 30.0);
    assert_eq!(index.offset_of(3), 60.0);
    assert_eq!(index.height_of(0), 10.0);
    assert_eq!(index.height_of(3), 40.0);
}

#[test]
fn row_height_index_index_at_offset() {
    let index = RowHeightIndex::from_heights(&[10.0, 20.0, 30.0]);
    assert_eq!(index.index_at_offset(0.0), 0);
    assert_eq!(index.index_at_offset(5.0), 0);
    assert_eq!(index.index_at_offset(10.0), 1);
    assert_eq!(index.index_at_offset(15.0), 1);
    assert_eq!(index.index_at_offset(30.0), 2);
    assert_eq!(index.index_at_offset(59.0), 2);
    assert_eq!(index.index_at_offset(60.0), 2); // clamped to last
    assert_eq!(index.index_at_offset(100.0), 2); // clamped to last
}

#[test]
fn row_height_index_visible_range_with_overscan() {
    let index = RowHeightIndex::uniform(100, 20.0);
    // Viewport shows rows 5-10 (offset 100, height 100; row 10 starts at 200).
    // With overscan 2: rows 3-12 inclusive, so end-exclusive is 13.
    let (start, end) = index.visible_range(100.0, 100.0, 2);
    assert_eq!(start, 3);
    assert_eq!(end, 13);
}

#[test]
fn row_height_index_visible_range_at_boundaries() {
    let index = RowHeightIndex::uniform(100, 20.0);
    // At the top: overscan clamps to 0.
    let (start, end) = index.visible_range(0.0, 100.0, 5);
    assert_eq!(start, 0);
    assert!(end > 0);

    // At the bottom: end clamps to len.
    let (start, end) = index.visible_range(1900.0, 100.0, 5);
    assert_eq!(end, 100);
    assert!(start < 100);
}

#[test]
fn row_height_index_empty() {
    let index = RowHeightIndex::default();
    assert!(index.is_empty());
    assert_eq!(index.len(), 0);
    assert_eq!(index.total_height(), 0.0);
    let (start, end) = index.visible_range(0.0, 100.0, 3);
    assert_eq!((start, end), (0, 0));
}

#[test]
fn row_height_index_binary_search_correctness() {
    // Verify binary search matches linear search for random-ish heights.
    let heights: Vec<f32> = (0..50).map(|i| 10.0 + (i % 7) as f32 * 3.0).collect();
    let index = RowHeightIndex::from_heights(&heights);
    for offset in (0..500).step_by(7) {
        let offset = offset as f32;
        let binary = index.index_at_offset(offset);
        // Linear reference.
        let mut cumulative = 0.0_f32;
        let mut linear = 0_usize;
        for (i, &h) in heights.iter().enumerate() {
            if cumulative + h > offset {
                linear = i;
                break;
            }
            cumulative += h;
            linear = i;
        }
        assert_eq!(binary, linear, "mismatch at offset {offset}");
    }
}

// --- RowHeightMode ---

#[test]
fn row_height_mode_variants() {
    let fixed = RowHeightMode::Fixed(32.0);
    let measured = RowHeightMode::Measured { estimated: 32.0 };
    assert_ne!(fixed, measured);
    assert_eq!(fixed, RowHeightMode::Fixed(32.0));
}

// --- scroll_offset_for_index ---

#[test]
fn scroll_offset_for_index_centers_row() {
    let index = RowHeightIndex::uniform(100, 20.0);
    // Row 50 starts at 1000, height 20. Viewport 100.
    // Centered: 1000 - (100 - 20)/2 = 1000 - 40 = 960.
    let offset = scroll_offset_for_index(&index, 50, 100.0);
    assert_eq!(offset, 960.0);
}

#[test]
fn scroll_offset_for_index_clamps_at_boundaries() {
    let index = RowHeightIndex::uniform(100, 20.0);
    // Row 0: centered would be negative, clamps to 0.
    let offset = scroll_offset_for_index(&index, 0, 100.0);
    assert_eq!(offset, 0.0);

    // Row 99: centered would exceed max, clamps to max (2000 - 100 = 1900).
    let offset = scroll_offset_for_index(&index, 99, 100.0);
    assert_eq!(offset, 1900.0);
}

#[test]
fn scroll_offset_for_index_out_of_range() {
    let index = RowHeightIndex::uniform(10, 20.0);
    assert_eq!(scroll_offset_for_index(&index, 100, 100.0), 0.0);
}

#[test]
fn scroll_offset_for_index_empty() {
    let index = RowHeightIndex::default();
    assert_eq!(scroll_offset_for_index(&index, 0, 100.0), 0.0);
}

#[test]
fn scroll_offset_for_index_measured_heights() {
    let index = RowHeightIndex::from_heights(&[10.0, 20.0, 30.0, 40.0]);
    // Row 2 starts at 30, height 30. Viewport 50.
    // Centered: 30 - (50 - 30)/2 = 30 - 10 = 20.
    let offset = scroll_offset_for_index(&index, 2, 50.0);
    assert_eq!(offset, 20.0);
}

#[test]
fn benchmark_row_height_index_scales_to_ten_thousand() {
    use std::time::Instant;

    const ROW_COUNT: usize = 10_000;
    const ROW_HEIGHT: f32 = 24.0;
    const VIEWPORT_HEIGHT: f32 = 600.0;
    const OVERSCAN: usize = 5;

    let index = RowHeightIndex::uniform(ROW_COUNT, ROW_HEIGHT);
    assert_eq!(index.len(), ROW_COUNT);
    assert_eq!(index.total_height(), ROW_COUNT as f32 * ROW_HEIGHT);

    // Binary search must be O(log n): 10,000 rows = ~14 comparisons.
    let started = Instant::now();
    for i in 0..1000 {
        let offset = (i as f32 / 1000.0) * index.total_height();
        let idx = index.index_at_offset(offset);
        assert!(idx < ROW_COUNT);
    }
    let elapsed = started.elapsed();
    let per_lookup_us = elapsed.as_secs_f64() * 1_000_000.0 / 1000.0;
    eprintln!(
        "RowHeightIndex: 1000 lookups over {} rows: {:.2} us/lookup",
        ROW_COUNT, per_lookup_us
    );
    assert!(
        per_lookup_us < 10.0,
        "index lookup took {:.2} us, expected under 10 us",
        per_lookup_us
    );

    // visible_range must also be fast.
    let started = Instant::now();
    for i in 0..1000 {
        let offset = (i as f32 / 1000.0) * index.total_height();
        let (start, end) = index.visible_range(offset, VIEWPORT_HEIGHT, OVERSCAN);
        assert!(start <= end);
        assert!(end <= ROW_COUNT);
    }
    let elapsed = started.elapsed();
    let per_call_us = elapsed.as_secs_f64() * 1_000_000.0 / 1000.0;
    eprintln!(
        "RowHeightIndex: 1000 visible_range calls: {:.2} us/call",
        per_call_us
    );
    assert!(
        per_call_us < 10.0,
        "visible_range took {:.2} us, expected under 10 us",
        per_call_us
    );
}

#[test]
fn benchmark_row_height_index_100k_rows() {
    use std::time::Instant;

    const ROW_COUNT: usize = 100_000;
    const ROW_HEIGHT: f32 = 24.0;
    const VIEWPORT_HEIGHT: f32 = 600.0;
    const OVERSCAN: usize = 5;

    let started = Instant::now();
    let index = RowHeightIndex::uniform(ROW_COUNT, ROW_HEIGHT);
    let build_time = started.elapsed();
    assert_eq!(index.len(), ROW_COUNT);
    assert_eq!(index.total_height(), ROW_COUNT as f32 * ROW_HEIGHT);
    eprintln!(
        "RowHeightIndex: built {} rows in {:.1} us",
        ROW_COUNT,
        build_time.as_secs_f64() * 1_000_000.0
    );

    // Binary search over 100k rows: ~17 comparisons per lookup.
    let started = Instant::now();
    for i in 0..10_000 {
        let offset = (i as f32 / 10_000.0) * index.total_height();
        let idx = index.index_at_offset(offset);
        assert!(idx < ROW_COUNT);
    }
    let elapsed = started.elapsed();
    let per_lookup_us = elapsed.as_secs_f64() * 1_000_000.0 / 10_000.0;
    eprintln!(
        "RowHeightIndex: 10000 lookups over {} rows: {:.3} us/lookup",
        ROW_COUNT, per_lookup_us
    );

    // visible_range over 100k rows.
    let started = Instant::now();
    for i in 0..10_000 {
        let offset = (i as f32 / 10_000.0) * index.total_height();
        let (start, end) = index.visible_range(offset, VIEWPORT_HEIGHT, OVERSCAN);
        assert!(start <= end);
        assert!(end <= ROW_COUNT);
        // Window size should be bounded: viewport rows + 2*overscan + 1.
        let expected_max = (VIEWPORT_HEIGHT / ROW_HEIGHT) as usize + 2 * OVERSCAN + 2;
        assert!(
            end - start <= expected_max,
            "window too large: {}",
            end - start
        );
    }
    let elapsed = started.elapsed();
    let per_call_us = elapsed.as_secs_f64() * 1_000_000.0 / 10_000.0;
    eprintln!(
        "RowHeightIndex: 10000 visible_range calls over {} rows: {:.3} us/call",
        ROW_COUNT, per_call_us
    );

    // scroll_offset_for_index over 100k rows.
    let started = Instant::now();
    for i in 0..1000 {
        let target = i * 100;
        let offset = scroll_offset_for_index(&index, target, VIEWPORT_HEIGHT);
        assert!(offset >= 0.0);
    }
    let elapsed = started.elapsed();
    let per_call_us = elapsed.as_secs_f64() * 1_000_000.0 / 1000.0;
    eprintln!(
        "RowHeightIndex: 1000 scroll_offset_for_index calls over {} rows: {:.3} us/call",
        ROW_COUNT, per_call_us
    );
}

#[test]
fn anchor_scroll_offset_keeps_content_stable() {
    // Old: all rows at 20px. Scrolled to 100 (row 5 at viewport top).
    let old_index = RowHeightIndex::uniform(100, 20.0);
    // New: rows 0-4 measured at 30px (taller than estimated).
    let mut heights = vec![20.0_f32; 100];
    for h in heights.iter_mut().take(5) {
        *h = 30.0;
    }
    let new_index = RowHeightIndex::from_heights(&heights);

    // Row 5 was at y=100 under old heights (5*20).
    // Under new heights, row 5 is at y=150 (5*30).
    // Anchor should adjust scroll from 100 to 150 to keep row 5 visible.
    let anchored = anchor_scroll_offset(&old_index, &new_index, 100.0, 100.0);
    assert_eq!(anchored, 150.0);
}

#[test]
fn anchor_scroll_offset_with_intra_row_offset() {
    let old_index = RowHeightIndex::uniform(100, 20.0);
    // Scrolled to 110: row 5 starts at 100, so 10px into row 5.
    let new_index = RowHeightIndex::uniform(100, 20.0);
    // Same heights: anchor should be identity.
    let anchored = anchor_scroll_offset(&old_index, &new_index, 110.0, 100.0);
    assert_eq!(anchored, 110.0);
}

#[test]
fn anchor_scroll_offset_clamps_at_boundaries() {
    let old_index = RowHeightIndex::uniform(100, 20.0);
    let new_index = RowHeightIndex::uniform(100, 20.0);

    // At the top: stays at 0.
    let anchored = anchor_scroll_offset(&old_index, &new_index, 0.0, 100.0);
    assert_eq!(anchored, 0.0);

    // At the bottom: clamps to max.
    let max_offset = 100.0 * 20.0 - 100.0; // 1900
    let anchored = anchor_scroll_offset(&old_index, &new_index, max_offset, 100.0);
    assert_eq!(anchored, max_offset);
}

#[test]
fn anchor_scroll_offset_empty_indices() {
    let empty = RowHeightIndex::default();
    let uniform = RowHeightIndex::uniform(10, 20.0);
    assert_eq!(anchor_scroll_offset(&empty, &uniform, 50.0, 100.0), 0.0);
    assert_eq!(anchor_scroll_offset(&uniform, &empty, 50.0, 100.0), 0.0);
}
