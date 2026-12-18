//! Test harness and snapshot comparison for rust-ui.
//!
//! The harness drives a [`rui_core::tree::UiTree`] without a window; the GPU-free
//! [`Harness`] works with trait stubs, and [`HeadlessApp`] wires the real layout,
//! bundled-font text, and wgpu renderer for deterministic screenshots and
//! interaction tests. Tests and the inspect server share the same serializable
//! [`Command`] API, so a test can be replayed by an agent.
//!
//! Snapshot goldens live under `tests/snapshots` (or `RUI_SNAPSHOT_DIR`).
//! Set `RUI_UPDATE_SNAPSHOTS=1` to create or update goldens. On failure the
//! harness writes `<name>.actual.png`, `<name>.diff.png`, and
//! `<name>.diff.txt`.
//!
//! # Example
//!
//! ```rust
//! use rui_core::scene::Image;
//! use rui_test::{Tolerance, compare_images, diff_image};
//!
//! let expected = Image::new(2, 2, vec![0; 16]);
//! let actual = Image::new(2, 2, vec![0; 16]);
//! assert!(compare_images(&expected, &actual, Tolerance::default()).is_match());
//! assert_eq!(diff_image(&expected, &actual, Tolerance::default()).width, 2);
//! ```

mod command;
mod headless;
mod snapshot;
mod story;
mod story_section;

use std::time::Instant;

use rui_core::geom::Size;
use rui_core::scene::Image;
use rui_core::tree::{NodeId, UiTree};
use rui_core::view::View;
use rui_core::{FrameOutput, FrameServices, InputEvent};

pub use command::{
    Command, CommandResult, Element, ModifierState, Query, SNAPSHOT_DIR_ENV, Target,
    UPDATE_SNAPSHOTS_ENV, parse_key_name, parse_role_name, role_name,
};
pub use headless::{HeadlessApp, TestError};
pub use snapshot::{
    SnapshotError, SnapshotOptions, SnapshotReport, assert_snapshot, assert_snapshot_with,
    assert_snapshot_with_options, check_snapshot, diff_image, snapshot_directory,
    snapshots_updating,
};
pub use story::{
    Story, StoryImage, StoryRenderError, StoryRenderOptions, default_story_size, render_story,
    stories,
};

/// Tolerance used when comparing a captured image against a snapshot.
///
/// # Example
///
/// ```rust
/// use rui_test::Tolerance;
///
/// let tolerance = Tolerance::default();
/// assert_eq!(tolerance.max_channel_delta, 2);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
    /// Largest per-channel difference (0–255) that still counts as matching.
    pub max_channel_delta: u8,
    /// Largest fraction of differing pixels (from `0.0` to `1.0`) that still counts as a match.
    pub max_different_fraction: f32,
}

impl Default for Tolerance {
    fn default() -> Self {
        Self {
            max_channel_delta: 2,
            max_different_fraction: 0.001,
        }
    }
}

/// Result of comparing a captured image against a snapshot.
///
/// # Example
///
/// ```rust
/// use rui_core::scene::Image;
/// use rui_test::{Tolerance, compare_images};
///
/// let image = Image::new(2, 2, vec![255; 16]);
/// let diff = compare_images(&image, &image, Tolerance::default());
/// assert!(diff.is_match());
/// assert_eq!(diff.fraction(), 0.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SnapshotDiff {
    /// Whether both images have the same width and height.
    pub same_size: bool,
    /// Whether the difference stays within the tolerance passed to [`compare_images`].
    pub within_tolerance: bool,
    /// Number of pixels whose largest channel difference exceeds the tolerance.
    pub different_pixels: usize,
    /// Total number of pixels compared (the overlapping area when sizes differ).
    pub total_pixels: usize,
    /// Largest per-channel difference found between any compared pixel.
    pub max_channel_delta: u8,
}

impl SnapshotDiff {
    /// Returns the fraction of differing pixels, from `0.0` to `1.0`.
    ///
    /// ```rust
    /// use rui_core::scene::Image;
    /// use rui_test::{Tolerance, compare_images};
    ///
    /// let a = Image::new(1, 1, vec![0, 0, 0, 255]);
    /// let b = Image::new(1, 1, vec![255, 0, 0, 255]);
    /// let diff = compare_images(&a, &b, Tolerance::default());
    /// assert_eq!(diff.fraction(), 1.0);
    /// ```
    pub fn fraction(&self) -> f32 {
        if self.total_pixels == 0 {
            0.0
        } else {
            self.different_pixels as f32 / self.total_pixels as f32
        }
    }

    /// Returns `true` when the images have the same size and match within tolerance.
    ///
    /// ```rust
    /// use rui_core::scene::Image;
    /// use rui_test::{Tolerance, compare_images};
    ///
    /// let a = Image::new(2, 2, vec![10; 16]);
    /// let b = Image::new(2, 2, vec![11; 16]);
    /// assert!(compare_images(&a, &b, Tolerance::default()).is_match());
    /// ```
    pub fn is_match(&self) -> bool {
        self.within_tolerance
    }
}

fn pixel_at(image: &Image, x: usize, y: usize) -> [u8; 4] {
    let stride = image.width as usize * 4;
    let offset = y * stride + x * 4;
    match image.data.get(offset..offset + 4) {
        Some(bytes) => [bytes[0], bytes[1], bytes[2], bytes[3]],
        None => [0, 0, 0, 0],
    }
}

/// Compares two RGBA8 images using `tolerance`.
///
/// Images of different sizes never match; their overlapping area is still
/// compared so the report shows where they diverge. Pixels whose channel data
/// lies beyond `image.data` are treated as zero.
///
/// # Example
///
/// ```rust
/// use rui_core::scene::Image;
/// use rui_test::{Tolerance, compare_images};
///
/// let expected = Image::new(2, 2, vec![0; 16]);
/// let mut data = vec![0; 16];
/// data[0] = 255;
/// let actual = Image::new(2, 2, data);
/// let diff = compare_images(&expected, &actual, Tolerance::default());
/// assert!(!diff.is_match());
/// assert_eq!(diff.different_pixels, 1);
/// assert_eq!(diff.max_channel_delta, 255);
/// ```
pub fn compare_images(expected: &Image, actual: &Image, tolerance: Tolerance) -> SnapshotDiff {
    let same_size = expected.width == actual.width && expected.height == actual.height;
    let width = expected.width.min(actual.width) as usize;
    let height = expected.height.min(actual.height) as usize;
    let total_pixels = width * height;
    let mut different_pixels = 0usize;
    let mut max_channel_delta = 0u8;
    for y in 0..height {
        for x in 0..width {
            let expected_pixel = pixel_at(expected, x, y);
            let actual_pixel = pixel_at(actual, x, y);
            let mut pixel_delta = 0u8;
            for channel in 0..4 {
                pixel_delta =
                    pixel_delta.max(expected_pixel[channel].abs_diff(actual_pixel[channel]));
            }
            max_channel_delta = max_channel_delta.max(pixel_delta);
            if pixel_delta > tolerance.max_channel_delta {
                different_pixels += 1;
            }
        }
    }
    let fraction = if total_pixels == 0 {
        0.0
    } else {
        different_pixels as f32 / total_pixels as f32
    };
    SnapshotDiff {
        same_size,
        within_tolerance: same_size && fraction <= tolerance.max_different_fraction,
        different_pixels,
        total_pixels,
        max_channel_delta,
    }
}

/// Windowless and GPU-free test harness around a [`UiTree`].
///
/// # Example
///
/// ```rust
/// use rui_core::view::{div, text};
/// use rui_test::Harness;
///
/// let mut harness = Harness::new();
/// let root = harness.mount(div().child(text("Hello")));
/// assert!(harness.tree().node(root).is_some());
/// ```
pub struct Harness {
    tree: UiTree,
}

impl Harness {
    /// Creates a harness with an empty tree.
    ///
    /// ```rust
    /// use rui_test::Harness;
    ///
    /// let harness = Harness::new();
    /// assert!(harness.tree().root().is_none());
    /// ```
    pub fn new() -> Self {
        Self {
            tree: UiTree::new(),
        }
    }

    /// Mounts a view as the tree root and returns the created node.
    ///
    /// ```rust
    /// use rui_core::view::div;
    /// use rui_test::Harness;
    ///
    /// let mut harness = Harness::new();
    /// let root = harness.mount(div());
    /// assert_eq!(harness.tree().root(), Some(root));
    /// ```
    pub fn mount(&mut self, view: impl View) -> NodeId {
        self.tree.mount_view(view)
    }

    /// Returns the wrapped UI tree.
    ///
    /// ```rust
    /// use rui_test::Harness;
    ///
    /// let harness = Harness::new();
    /// assert!(harness.tree().nodes().next().is_none());
    /// ```
    pub fn tree(&self) -> &UiTree {
        &self.tree
    }

    /// Returns the wrapped UI tree mutably.
    ///
    /// ```rust
    /// use rui_test::Harness;
    ///
    /// let mut harness = Harness::new();
    /// assert!(harness.tree_mut().root().is_none());
    /// ```
    pub fn tree_mut(&mut self) -> &mut UiTree {
        &mut self.tree
    }

    /// Dispatches an input event through the normal event pipeline.
    ///
    /// ```rust
    /// use rui_core::events::InputEvent;
    /// use rui_test::Harness;
    ///
    /// fn dispatch(harness: &mut Harness, event: InputEvent) -> bool {
    ///     harness.handle_event(event)
    /// }
    /// ```
    pub fn handle_event(&mut self, event: InputEvent) -> bool {
        self.tree.handle_event(event)
    }

    /// Runs one frame with the given services and returns its output.
    ///
    /// ```rust
    /// use std::time::Instant;
    ///
    /// use rui_core::geom::Size;
    /// use rui_core::traits::{LayoutEngine, TextSystem};
    /// use rui_core::{FrameOutput, FrameServices};
    /// use rui_test::Harness;
    ///
    /// fn frame(
    ///     harness: &mut Harness,
    ///     layout: &mut dyn LayoutEngine,
    ///     text: &mut dyn TextSystem,
    /// ) -> FrameOutput {
    ///     let mut services = FrameServices::new(layout, text);
    ///     harness.frame(&mut services, Size::new(100.0, 100.0), 1.0, Instant::now())
    /// }
    /// ```
    pub fn frame(
        &mut self,
        services: &mut FrameServices<'_>,
        size: Size,
        scale: f32,
        now: Instant,
    ) -> FrameOutput {
        self.tree.frame(services, size, scale, now)
    }
}

impl Default for Harness {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rui_core::view::div;

    fn solid(width: u32, height: u32, color: [u8; 4]) -> Image {
        let pixels = (width * height) as usize;
        let data = color.iter().copied().cycle().take(pixels * 4).collect();
        Image::new(width, height, data)
    }

    #[test]
    fn identical_images_match() {
        let image = solid(4, 4, [10, 20, 30, 255]);
        let diff = compare_images(&image, &image, Tolerance::default());
        assert!(diff.is_match());
        assert_eq!(diff.different_pixels, 0);
        assert_eq!(diff.max_channel_delta, 0);
        assert_eq!(diff.total_pixels, 16);
        assert_eq!(diff.fraction(), 0.0);
    }

    #[test]
    fn channel_delta_within_tolerance_is_ignored() {
        let a = solid(2, 2, [10, 10, 10, 255]);
        let b = solid(2, 2, [12, 10, 10, 255]);
        let diff = compare_images(&a, &b, Tolerance::default());
        assert!(diff.is_match());
        assert_eq!(diff.different_pixels, 0);
        assert_eq!(diff.max_channel_delta, 2);
    }

    #[test]
    fn fraction_above_tolerance_fails() {
        let expected = Image::new(4, 4, vec![0; 64]);
        let mut data = vec![0; 64];
        data[0] = 255;
        let actual = Image::new(4, 4, data);
        let diff = compare_images(&expected, &actual, Tolerance::default());
        assert!(!diff.is_match());
        assert_eq!(diff.different_pixels, 1);
        assert_eq!(diff.max_channel_delta, 255);
        assert_eq!(diff.fraction(), 1.0 / 16.0);

        let loose = Tolerance {
            max_channel_delta: 0,
            max_different_fraction: 0.1,
        };
        assert!(compare_images(&expected, &actual, loose).is_match());
    }

    #[test]
    fn different_sizes_never_match() {
        let a = solid(2, 2, [0, 0, 0, 255]);
        let b = solid(2, 3, [0, 0, 0, 255]);
        let diff = compare_images(&a, &b, Tolerance::default());
        assert!(!diff.same_size);
        assert!(!diff.is_match());
        assert_eq!(diff.different_pixels, 0);
        assert_eq!(diff.total_pixels, 4);
    }

    #[test]
    fn missing_pixel_data_is_treated_as_zero() {
        let a = Image::new(1, 1, vec![0, 0, 0, 0]);
        let b = Image::new(1, 1, Vec::new());
        let diff = compare_images(&a, &b, Tolerance::default());
        assert!(diff.is_match());
    }

    #[test]
    fn harness_mounts_and_exposes_tree() {
        let mut harness = Harness::new();
        assert!(harness.tree().root().is_none());
        let root = harness.mount(div());
        assert_eq!(harness.tree().root(), Some(root));
        assert!(harness.tree().node(root).is_some());
        assert!(harness.tree_mut().node(root).is_some());
    }
}
