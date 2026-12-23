//! Snapshot assertions, diff images, and golden-file updates.
//!
//! Snapshots are PNG files under `tests/snapshots` by default. Set
//! `RUI_SNAPSHOT_DIR` to use another directory, and set
//! `RUI_UPDATE_SNAPSHOTS=1` to create or overwrite goldens. On mismatch the
//! harness writes `<name>.actual.png`, `<name>.diff.png`, and
//! `<name>.diff.txt` next to the golden so CI can upload them as artifacts.

use std::env;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use rui_core::scene::Image;
use rui_render::{image_to_png, png_to_image};

use crate::command::{SNAPSHOT_DIR_ENV, UPDATE_SNAPSHOTS_ENV};
use crate::{
    CLUSTER_TILE, SnapshotDiff, Tolerance, compare_images, max_strong_per_tile,
    strong_channel_delta,
};

/// Returns whether snapshot assertions currently update goldens instead of
/// comparing against them.
///
/// The value of [`UPDATE_SNAPSHOTS_ENV`] (`RUI_UPDATE_SNAPSHOTS`) enables update
/// mode unless it is empty, `0`, `false`, `no`, or `off`.
///
/// # Example
///
/// ```rust
/// use rui_test::snapshots_updating;
///
/// let updating = snapshots_updating();
/// assert_eq!(updating, updating);
/// ```
pub fn snapshots_updating() -> bool {
    match env::var(UPDATE_SNAPSHOTS_ENV) {
        Ok(value) => !matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "" | "0" | "false" | "no" | "off"
        ),
        Err(_) => false,
    }
}

/// Returns the directory used for golden snapshots.
///
/// Defaults to `tests/snapshots` relative to the current package directory and
/// can be overridden with [`SNAPSHOT_DIR_ENV`] (`RUI_SNAPSHOT_DIR`).
///
/// # Example
///
/// ```rust
/// use rui_test::snapshot_directory;
///
/// let directory = snapshot_directory();
/// assert!(!directory.as_os_str().is_empty());
/// ```
pub fn snapshot_directory() -> PathBuf {
    match env::var_os(SNAPSHOT_DIR_ENV) {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => PathBuf::from("tests/snapshots"),
    }
}

/// Options controlling one snapshot comparison.
///
/// [`SnapshotOptions::default`] reads `RUI_UPDATE_SNAPSHOTS` and
/// `RUI_SNAPSHOT_DIR` from the environment.
///
/// # Example
///
/// ```rust
/// use std::path::PathBuf;
/// use rui_test::{SnapshotOptions, Tolerance};
///
/// let options = SnapshotOptions {
///     tolerance: Tolerance::default(),
///     directory: PathBuf::from("tests/snapshots"),
///     update: true,
/// };
/// assert!(options.update);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotOptions {
    /// Pixel tolerance applied to the comparison.
    pub tolerance: Tolerance,
    /// Directory containing `<name>.png` golden files.
    pub directory: PathBuf,
    /// Whether to write the actual image as the new golden.
    pub update: bool,
}

impl Default for SnapshotOptions {
    fn default() -> Self {
        Self {
            tolerance: Tolerance::default(),
            directory: snapshot_directory(),
            update: snapshots_updating(),
        }
    }
}

impl SnapshotOptions {
    /// Creates default options from the environment.
    ///
    /// ```rust
    /// use rui_test::SnapshotOptions;
    ///
    /// let options = SnapshotOptions::new();
    /// assert_eq!(options.tolerance, rui_test::Tolerance::default());
    /// ```
    pub fn new() -> Self {
        Self::default()
    }

    /// Overrides the comparison tolerance.
    ///
    /// ```rust
    /// use rui_test::{SnapshotOptions, Tolerance};
    ///
    /// let options = SnapshotOptions::new().with_tolerance(Tolerance {
    ///     max_channel_delta: 4,
    ///     max_different_fraction: 0.01,
    /// });
    /// assert_eq!(options.tolerance.max_channel_delta, 4);
    /// ```
    pub fn with_tolerance(mut self, tolerance: Tolerance) -> Self {
        self.tolerance = tolerance;
        self
    }

    /// Overrides the snapshot directory.
    ///
    /// ```rust
    /// use std::path::PathBuf;
    /// use rui_test::SnapshotOptions;
    ///
    /// let options = SnapshotOptions::new().with_directory(PathBuf::from("goldens"));
    /// assert_eq!(options.directory, PathBuf::from("goldens"));
    /// ```
    pub fn with_directory(mut self, directory: impl Into<PathBuf>) -> Self {
        self.directory = directory.into();
        self
    }

    /// Enables or disables update mode explicitly.
    ///
    /// ```rust
    /// use rui_test::SnapshotOptions;
    ///
    /// assert!(SnapshotOptions::new().with_update(true).update);
    /// ```
    pub fn with_update(mut self, update: bool) -> Self {
        self.update = update;
        self
    }
}

/// Result of comparing a captured image with its golden snapshot.
///
/// # Example
///
/// ```rust
/// use rui_test::{SnapshotReport, SnapshotDiff};
/// use std::path::PathBuf;
///
/// let report = SnapshotReport {
///     name: String::from("card"),
///     golden: PathBuf::from("tests/snapshots/card.png"),
///     diff: SnapshotDiff {
///         same_size: true,
///         within_tolerance: true,
///         different_pixels: 0,
///         total_pixels: 4,
///         max_channel_delta: 0,
///     },
///     updated: false,
///     actual_path: None,
///     diff_path: None,
///     report_path: None,
/// };
/// assert!(report.diff.is_match());
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotReport {
    /// Snapshot name passed to [`check_snapshot`].
    pub name: String,
    /// Path of the golden PNG.
    pub golden: PathBuf,
    /// Comparison result.
    pub diff: SnapshotDiff,
    /// Whether the golden was overwritten in update mode.
    pub updated: bool,
    /// Path of the written actual image on failure.
    pub actual_path: Option<PathBuf>,
    /// Path of the written diff image on failure.
    pub diff_path: Option<PathBuf>,
    /// Path of the written text report on failure.
    pub report_path: Option<PathBuf>,
}

/// Failure while checking a snapshot.
///
/// # Example
///
/// ```rust
/// use rui_test::SnapshotError;
///
/// let error = SnapshotError::Png {
///     path: "card.png".into(),
///     message: String::from("corrupt"),
/// };
/// assert!(error.to_string().contains("card.png"));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum SnapshotError {
    /// Reading or writing a snapshot artifact failed.
    Io {
        /// Path involved in the operation.
        path: PathBuf,
        /// Operating-system error message.
        message: String,
    },
    /// A golden snapshot could not be decoded as PNG.
    Png {
        /// Path of the invalid PNG.
        path: PathBuf,
        /// Decoder error message.
        message: String,
    },
    /// The golden snapshot does not exist yet and update mode is off.
    MissingGolden {
        /// Expected golden path.
        golden: PathBuf,
        /// Written actual image path.
        actual_path: PathBuf,
        /// Written text report path.
        report_path: PathBuf,
    },
    /// The actual image does not match the golden within tolerance.
    Mismatch(Box<SnapshotReport>),
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, message } => {
                write!(f, "snapshot I/O error at {}: {message}", path.display())
            }
            Self::Png { path, message } => {
                write!(f, "invalid snapshot PNG at {}: {message}", path.display())
            }
            Self::MissingGolden {
                golden,
                actual_path,
                report_path,
            } => write!(
                f,
                "missing snapshot {}; wrote actual image to {} and report to {} (set {UPDATE_SNAPSHOTS_ENV}=1 to create it)",
                golden.display(),
                actual_path.display(),
                report_path.display()
            ),
            Self::Mismatch(report) => {
                let diff = &report.diff;
                write!(
                    f,
                    "snapshot {} does not match {}: {} of {} pixels differ ({:.3}%), max channel delta {}",
                    report.name,
                    report.golden.display(),
                    diff.different_pixels,
                    diff.total_pixels,
                    diff.fraction() * 100.0,
                    diff.max_channel_delta
                )?;
                if let Some(actual) = &report.actual_path {
                    write!(f, "; actual={}", actual.display())?;
                }
                if let Some(diff_path) = &report.diff_path {
                    write!(f, "; diff={}", diff_path.display())?;
                }
                if let Some(report_path) = &report.report_path {
                    write!(f, "; report={}", report_path.display())?;
                }
                write!(f, " (set {UPDATE_SNAPSHOTS_ENV}=1 to update)")
            }
        }
    }
}

impl std::error::Error for SnapshotError {}

/// Builds a visual diff image.
///
/// Matching pixels are shown as a dimmed grayscale version of the actual image;
/// pixels whose largest channel delta exceeds the tolerance (and pixels outside
/// either image's bounds) are marked bright red. The diff image covers the
/// larger of both dimensions.
///
/// # Example
///
/// ```rust
/// use rui_core::scene::Image;
/// use rui_test::{Tolerance, diff_image};
///
/// let expected = Image::new(1, 1, vec![0, 0, 0, 255]);
/// let actual = Image::new(1, 1, vec![255, 0, 0, 255]);
/// let diff = diff_image(&expected, &actual, Tolerance::default());
/// assert_eq!(diff.data, vec![255, 0, 0, 255]);
/// ```
pub fn diff_image(expected: &Image, actual: &Image, tolerance: Tolerance) -> Image {
    let width = expected.width.max(actual.width);
    let height = expected.height.max(actual.height);
    let pixel_count = width as usize * height as usize;
    let mut data = Vec::with_capacity(pixel_count * 4);
    for y in 0..height {
        for x in 0..width {
            let expected_pixel = pixel_at(expected, x, y);
            let actual_pixel = pixel_at(actual, x, y);
            let outside = x >= expected.width
                || y >= expected.height
                || x >= actual.width
                || y >= actual.height;
            let delta = (0..4)
                .map(|channel| expected_pixel[channel].abs_diff(actual_pixel[channel]))
                .max()
                .unwrap_or(0);
            if outside || delta > tolerance.max_channel_delta {
                data.extend_from_slice(&[255, 0, 0, 255]);
            } else {
                let luma = 0.299 * f32::from(actual_pixel[0])
                    + 0.587 * f32::from(actual_pixel[1])
                    + 0.114 * f32::from(actual_pixel[2]);
                let dim = (luma * 0.4).round().clamp(0.0, 255.0) as u8;
                data.extend_from_slice(&[dim, dim, dim, 255]);
            }
        }
    }
    Image::new(width, height, data)
}

fn pixel_at(image: &Image, x: u32, y: u32) -> [u8; 4] {
    if x >= image.width || y >= image.height {
        return [0, 0, 0, 0];
    }
    let offset = (y as usize * image.width as usize + x as usize) * 4;
    match image.data.get(offset..offset + 4) {
        Some(bytes) => [bytes[0], bytes[1], bytes[2], bytes[3]],
        None => [0, 0, 0, 0],
    }
}

/// Checks `actual` against the golden snapshot `name` using `options`.
///
/// In update mode the golden is created or overwritten and reported as
/// `updated`. Otherwise a missing golden or a mismatch returns an error after
/// writing the actual image, diff image, and text report next to the golden.
///
/// # Example
///
/// ```rust
/// use rui_core::scene::Image;
/// use rui_test::{SnapshotOptions, Tolerance, check_snapshot};
///
/// let directory = std::env::temp_dir().join(format!("rui-test-snapshot-doc-{}", std::process::id()));
/// let options = SnapshotOptions {
///     tolerance: Tolerance::default(),
///     directory: directory.clone(),
///     update: true,
/// };
/// let image = Image::new(2, 2, vec![20; 16]);
/// let report = check_snapshot("doc-card", &image, &options).unwrap();
/// assert!(report.updated);
/// let _ = std::fs::remove_dir_all(&directory);
/// ```
pub fn check_snapshot(
    name: &str,
    actual: &Image,
    options: &SnapshotOptions,
) -> Result<SnapshotReport, SnapshotError> {
    let golden = options.directory.join(format!("{name}.png"));
    if options.update {
        write_png(&golden, actual)?;
        return Ok(SnapshotReport {
            name: name.to_string(),
            golden,
            diff: compare_images(actual, actual, options.tolerance),
            updated: true,
            actual_path: None,
            diff_path: None,
            report_path: None,
        });
    }
    let bytes = match fs::read(&golden) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let actual_path = options.directory.join(format!("{name}.actual.png"));
            let report_path = options.directory.join(format!("{name}.diff.txt"));
            write_png(&actual_path, actual)?;
            write_text(
                &report_path,
                &format!(
                    "snapshot {name}\nmissing golden: {}\nactual: {}\n",
                    golden.display(),
                    actual_path.display()
                ),
            )?;
            return Err(SnapshotError::MissingGolden {
                golden,
                actual_path,
                report_path,
            });
        }
        Err(error) => {
            return Err(SnapshotError::Io {
                path: golden,
                message: error.to_string(),
            });
        }
    };
    let expected = png_to_image(&bytes).map_err(|error| SnapshotError::Png {
        path: golden.clone(),
        message: error.to_string(),
    })?;
    let diff = compare_images(&expected, actual, options.tolerance);
    if diff.is_match() {
        return Ok(SnapshotReport {
            name: name.to_string(),
            golden,
            diff,
            updated: false,
            actual_path: None,
            diff_path: None,
            report_path: None,
        });
    }
    let actual_path = options.directory.join(format!("{name}.actual.png"));
    let diff_path = options.directory.join(format!("{name}.diff.png"));
    let report_path = options.directory.join(format!("{name}.diff.txt"));
    write_png(&actual_path, actual)?;
    write_png(
        &diff_path,
        &diff_image(&expected, actual, options.tolerance),
    )?;
    write_text(
        &report_path,
        &format!(
            "snapshot {name}\ngolden: {}\nexpected: {}x{}\nactual: {}x{}\ndifferent pixels: {} / {}\nfraction: {:.6}\nmax channel delta: {}\ntolerance: delta <= {}, fraction <= {}, strong pixels (delta > {}) limited to {} per {}x{} tile\nset {UPDATE_SNAPSHOTS_ENV}=1 to update the golden\n",
            golden.display(),
            expected.width,
            expected.height,
            actual.width,
            actual.height,
            diff.different_pixels,
            diff.total_pixels,
            diff.fraction(),
            diff.max_channel_delta,
            options.tolerance.max_channel_delta,
            options.tolerance.max_different_fraction,
            strong_channel_delta(options.tolerance),
            max_strong_per_tile(options.tolerance),
            CLUSTER_TILE,
            CLUSTER_TILE,
        ),
    )?;
    Err(SnapshotError::Mismatch(Box::new(SnapshotReport {
        name: name.to_string(),
        golden,
        diff,
        updated: false,
        actual_path: Some(actual_path),
        diff_path: Some(diff_path),
        report_path: Some(report_path),
    })))
}

/// Panics when `actual` does not match the golden snapshot `name`.
///
/// Uses [`SnapshotOptions::default`], so the environment switches update mode
/// and directories. CI captures the diff artifacts written on failure.
///
/// # Example
///
/// ```no_run
/// use rui_core::scene::Image;
/// use rui_test::assert_snapshot;
///
/// fn check_card(image: &Image) {
///     assert_snapshot("hello/card", image);
/// }
/// ```
pub fn assert_snapshot(name: &str, actual: &Image) {
    assert_snapshot_with_options(name, actual, &SnapshotOptions::default());
}

/// Panics when `actual` does not match the golden snapshot `name` using
/// `tolerance`, with update mode and directory read from the environment.
///
/// # Example
///
/// ```no_run
/// use rui_core::scene::Image;
/// use rui_test::{Tolerance, assert_snapshot_with};
///
/// fn check_card(image: &Image) {
///     assert_snapshot_with(
///         "hello/card",
///         image,
///         Tolerance {
///             max_channel_delta: 4,
///             max_different_fraction: 0.005,
///         },
///     );
/// }
/// ```
pub fn assert_snapshot_with(name: &str, actual: &Image, tolerance: Tolerance) {
    let options = SnapshotOptions::default().with_tolerance(tolerance);
    assert_snapshot_with_options(name, actual, &options);
}

/// Panics when `actual` does not match the golden snapshot `name` using
/// explicit [`SnapshotOptions`].
///
/// # Example
///
/// ```rust
/// use rui_core::scene::Image;
/// use rui_test::{SnapshotOptions, Tolerance, assert_snapshot_with_options};
///
/// let directory = std::env::temp_dir().join(format!("rui-test-assert-doc-{}", std::process::id()));
/// let options = SnapshotOptions {
///     tolerance: Tolerance::default(),
///     directory: directory.clone(),
///     update: true,
/// };
/// let image = Image::new(1, 1, vec![10, 20, 30, 255]);
/// assert_snapshot_with_options("unit", &image, &options);
/// let _ = std::fs::remove_dir_all(&directory);
/// ```
pub fn assert_snapshot_with_options(name: &str, actual: &Image, options: &SnapshotOptions) {
    if let Err(error) = check_snapshot(name, actual, options) {
        panic!("{error}");
    }
}

fn write_png(path: &Path, image: &Image) -> Result<(), SnapshotError> {
    let png = image_to_png(image).map_err(|error| SnapshotError::Png {
        path: path.to_path_buf(),
        message: error.to_string(),
    })?;
    write_bytes(path, &png)
}

fn write_text(path: &Path, text: &str) -> Result<(), SnapshotError> {
    write_bytes(path, text.as_bytes())
}

fn write_bytes(path: &Path, bytes: &[u8]) -> Result<(), SnapshotError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|error| SnapshotError::Io {
            path: parent.to_path_buf(),
            message: error.to_string(),
        })?;
    }
    fs::write(path, bytes).map_err(|error| SnapshotError::Io {
        path: path.to_path_buf(),
        message: error.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(color: [u8; 4]) -> Image {
        Image::new(2, 2, color.iter().copied().cycle().take(16).collect())
    }

    #[test]
    fn diff_image_marks_changed_pixels_red_and_dims_matches() {
        let expected = solid([0, 0, 0, 255]);
        let actual = solid([255, 0, 0, 255]);
        let diff = diff_image(&expected, &actual, Tolerance::default());
        assert_eq!(diff.data, [255, 0, 0, 255].repeat(4));

        let same = solid([200, 200, 200, 255]);
        let diff = diff_image(&same, &same, Tolerance::default());
        // 200 * 0.4 = 80 grayscale.
        assert_eq!(diff.data[..4], [80, 80, 80, 255]);
    }

    #[test]
    fn diff_image_covers_larger_dimensions() {
        let expected = Image::new(1, 1, vec![0, 0, 0, 255]);
        let actual = Image::new(2, 1, vec![0, 0, 0, 255, 255, 255, 255, 255]);
        let diff = diff_image(&expected, &actual, Tolerance::default());
        assert_eq!((diff.width, diff.height), (2, 1));
        assert_eq!(&diff.data[..4], &[0, 0, 0, 255]);
        assert_eq!(&diff.data[4..], &[255, 0, 0, 255]);
    }

    #[test]
    fn missing_golden_writes_actual_and_report() {
        let directory =
            std::env::temp_dir().join(format!("rui-test-snapshot-missing-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        let options = SnapshotOptions {
            tolerance: Tolerance::default(),
            directory: directory.clone(),
            update: false,
        };
        let image = solid([10, 20, 30, 255]);
        let error = check_snapshot("case", &image, &options).unwrap_err();
        match error {
            SnapshotError::MissingGolden {
                golden,
                actual_path,
                report_path,
            } => {
                assert!(!golden.exists());
                assert!(actual_path.exists());
                assert!(report_path.exists());
            }
            other => panic!("unexpected error: {other}"),
        }
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn update_mode_writes_and_matching_golden_passes() {
        let directory =
            std::env::temp_dir().join(format!("rui-test-snapshot-update-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        let image = solid([10, 20, 30, 255]);
        let update = SnapshotOptions {
            tolerance: Tolerance::default(),
            directory: directory.clone(),
            update: true,
        };
        let report = check_snapshot("nested/case", &image, &update).unwrap();
        assert!(report.updated);
        assert!(report.golden.exists());
        let check = update.clone().with_update(false);
        let report = check_snapshot("nested/case", &image, &check).unwrap();
        assert!(!report.updated);
        assert!(report.diff.is_match());
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn mismatch_writes_diff_artifacts() {
        let directory =
            std::env::temp_dir().join(format!("rui-test-snapshot-mismatch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        let expected = solid([0, 0, 0, 255]);
        let actual = solid([255, 0, 0, 255]);
        let options = SnapshotOptions {
            tolerance: Tolerance::default(),
            directory: directory.clone(),
            update: true,
        };
        check_snapshot("case", &expected, &options).unwrap();
        let check = options.clone().with_update(false);
        let error = check_snapshot("case", &actual, &check).unwrap_err();
        match error {
            SnapshotError::Mismatch(report) => {
                assert_eq!(report.diff.different_pixels, 4);
                assert!(report.actual_path.as_ref().unwrap().exists());
                assert!(report.diff_path.as_ref().unwrap().exists());
                assert!(report.report_path.as_ref().unwrap().exists());
                let diff = png_to_image(&fs::read(report.diff_path.unwrap()).unwrap()).unwrap();
                assert_eq!(diff.data, [255, 0, 0, 255].repeat(4));
            }
            other => panic!("unexpected error: {other}"),
        }
        let _ = std::fs::remove_dir_all(&directory);
    }
}
