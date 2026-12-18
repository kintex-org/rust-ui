//! Story discovery and headless story rendering.
//!
//! Stories are registered by `#[story]` in a linker section; this module
//! reads that section without allocating inside the scanner and renders a story
//! through the same `HeadlessApp` path as tests and the inspect server.

use std::fmt;
use std::time::Duration;

use rui_core::geom::Size;
use rui_core::view::AnyView;

use crate::command::{Command, CommandResult};
use crate::headless::{HeadlessApp, TestError};
use crate::story_section;

/// Metadata for one registered `#[story]` function.
///
/// The component is the file stem of the story's source file, so a story in
/// `src/ui/button.rs` has component `button`.
///
/// # Example
///
/// ```
/// use rui_test::Story;
///
/// let story = Story {
///     name: String::from("outline"),
///     id: String::from("src/ui/button.rs:4:8"),
///     source_file: String::from("src/ui/button.rs"),
///     component: String::from("button"),
/// };
/// assert_eq!(story.component, "button");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Story {
    /// Story name from `#[story]` (the function name unless renamed).
    pub name: String,
    /// Stable story ID `file:line:column` emitted by the macro.
    pub id: String,
    /// Source file portion of the ID, normalized to forward slashes.
    pub source_file: String,
    /// File stem of `source_file`, for example `button`.
    pub component: String,
}

/// Options for rendering one story headless.
///
/// # Example
///
/// ```
/// use rui_core::geom::Size;
/// use rui_test::StoryRenderOptions;
///
/// let options = StoryRenderOptions {
///     size: Size::new(640.0, 480.0),
///     scale: 2.0,
///     dark: true,
/// };
/// assert!(options.dark);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StoryRenderOptions {
    /// Logical window size in pixels.
    pub size: Size,
    /// Device scale factor.
    pub scale: f32,
    /// Whether to switch the tree to dark mode before capturing.
    pub dark: bool,
}

impl Default for StoryRenderOptions {
    /// Returns the default story render options: 320x200, scale 1, light mode.
    ///
    /// # Example
    ///
    /// ```
    /// use rui_core::geom::Size;
    /// use rui_test::StoryRenderOptions;
    ///
    /// let options = StoryRenderOptions::default();
    /// assert_eq!(options.size, Size::new(320.0, 200.0));
    /// assert_eq!(options.scale, 1.0);
    /// assert!(!options.dark);
    /// ```
    fn default() -> Self {
        Self {
            size: Size::new(320.0, 200.0),
            scale: 1.0,
            dark: false,
        }
    }
}

/// A rendered story as encoded PNG bytes.
///
/// # Example
///
/// ```
/// use rui_test::StoryImage;
///
/// let image = StoryImage {
///     width: 2,
///     height: 1,
///     png: vec![0x89, b'P', b'N', b'G'],
/// };
/// assert_eq!((image.width, image.height), (2, 1));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoryImage {
    /// Physical image width in pixels.
    pub width: u32,
    /// Physical image height in pixels.
    pub height: u32,
    /// Encoded PNG bytes.
    pub png: Vec<u8>,
}

/// Failure while rendering a registered story.
///
/// # Example
///
/// ```
/// use rui_test::StoryRenderError;
///
/// let error = StoryRenderError::NotFound(String::from("story-id"));
/// assert!(error.to_string().contains("story-id"));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum StoryRenderError {
    /// No registered story has the requested ID.
    NotFound(String),
    /// The story render options were invalid.
    InvalidArgument(String),
    /// The GPU renderer could not be initialized or failed to capture.
    Render(String),
}

impl fmt::Display for StoryRenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(id) => write!(f, "no story is registered with id {id:?}"),
            Self::InvalidArgument(message) => write!(f, "invalid story render options: {message}"),
            Self::Render(message) => write!(f, "headless story rendering failed: {message}"),
        }
    }
}

impl std::error::Error for StoryRenderError {}

fn story_source_file(id: &str) -> &str {
    // IDs have the shape `file:line:column`; splitting from the right keeps
    // Windows drive letters and colons inside file names intact.
    let mut parts = id.rsplitn(3, ':');
    let column = parts.next();
    let line = parts.next();
    let file = parts.next();
    match (file, line, column) {
        (Some(file), Some(line), Some(column))
            if !file.is_empty() && line.parse::<u32>().is_ok() && column.parse::<u32>().is_ok() =>
        {
            file
        }
        _ => id,
    }
}

fn component_from_file(file: &str) -> String {
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    let stem = name.strip_suffix(".rs").unwrap_or(name);
    stem.to_string()
}

/// Returns metadata for every `#[story]` linked into the current binary.
///
/// The entries are sorted by source file, ID, and name so tools see a stable
/// order. Guard sentinels and an empty section yield an empty list.
///
/// # Example
///
/// ```
/// let stories = rui_test::stories();
/// assert!(stories.len() < usize::MAX);
/// ```
pub fn stories() -> Vec<Story> {
    let mut stories: Vec<Story> = story_section::entries()
        .into_iter()
        .filter(|entry| !entry.id.is_empty())
        .map(|entry| {
            let source_file = story_source_file(entry.id).replace('\\', "/");
            let component = component_from_file(&source_file);
            Story {
                name: entry.name.to_string(),
                id: entry.id.to_string(),
                source_file,
                component,
            }
        })
        .collect();
    stories.sort_by(|left, right| {
        (
            left.source_file.as_str(),
            left.id.as_str(),
            left.name.as_str(),
        )
            .cmp(&(
                right.source_file.as_str(),
                right.id.as_str(),
                right.name.as_str(),
            ))
    });
    stories
}

fn build_for_id(id: &str) -> Option<fn() -> AnyView> {
    story_section::entries()
        .into_iter()
        .find(|entry| entry.id == id)
        .map(|entry| entry.build)
}

fn map_error(error: TestError) -> StoryRenderError {
    match error {
        TestError::Render(message) => StoryRenderError::Render(message),
        TestError::InvalidArgument(message) => StoryRenderError::InvalidArgument(message),
        other => StoryRenderError::Render(other.to_string()),
    }
}

/// Renders one registered story with the real headless pipeline.
///
/// The story function is invoked to build its view, mounted into a
/// `HeadlessApp` with the bundled fonts and Taffy layout, and captured as PNG
/// through `Command::Screenshot`. Dark mode is applied before the first frame
/// so transitions do not start from light colors. The virtual clock then
/// advances in 16 ms steps until all animations settle; infinite animations
/// such as `animate-spin` stop at a fixed virtual bound of 5000 ms and are
/// captured deterministically at that time. The captured image is composited
/// over opaque black, matching the default opaque window surface (cleared to
/// transparent pixels, which an opaque surface displays as black), so stories
/// without a background class produce an opaque black background. The caller
/// is responsible for catching panics when isolating many stories.
///
/// # Example
///
/// ```no_run
/// use rui_test::{StoryRenderOptions, render_story, stories};
///
/// if let Some(story) = stories().into_iter().find(|story| story.name == "outline") {
///     let image = render_story(&story, &StoryRenderOptions::default()).unwrap();
///     assert!(!image.png.is_empty());
/// }
/// ```
pub fn render_story(
    story: &Story,
    options: &StoryRenderOptions,
) -> Result<StoryImage, StoryRenderError> {
    let Some(build) = build_for_id(&story.id) else {
        return Err(StoryRenderError::NotFound(story.id.clone()));
    };
    let view = build();
    let mut app = HeadlessApp::new_with_dark_mode(options.size, options.scale, view, options.dark)
        .map_err(map_error)?;
    settle_animations(&mut app)?;
    match app.execute(Command::Screenshot).map_err(map_error)? {
        CommandResult::Screenshot { width, height, png } => {
            let png = composite_over_opaque_black(width, height, png)?;
            Ok(StoryImage { width, height, png })
        }
        other => Err(StoryRenderError::Render(format!(
            "screenshot command returned {other:?}"
        ))),
    }
}

const ANIMATION_SETTLE_STEP: Duration = Duration::from_millis(16);
const ANIMATION_SETTLE_LIMIT: Duration = Duration::from_secs(5);

fn settle_animations(app: &mut HeadlessApp) -> Result<(), StoryRenderError> {
    let mut elapsed = Duration::ZERO;
    while !app.animations_idle() && elapsed < ANIMATION_SETTLE_LIMIT {
        let step = ANIMATION_SETTLE_STEP.min(ANIMATION_SETTLE_LIMIT - elapsed);
        app.advance_time(step).map_err(map_error)?;
        elapsed += step;
    }
    Ok(())
}

fn composite_over_opaque_black(
    width: u32,
    height: u32,
    png: Vec<u8>,
) -> Result<Vec<u8>, StoryRenderError> {
    let render_error = |message: String| StoryRenderError::Render(message);
    let image = rui_render::png_to_image(&png)
        .map_err(|error| render_error(format!("decoding captured story PNG failed: {error}")))?;
    if image.width != width || image.height != height {
        return Err(render_error(format!(
            "captured story PNG is {}x{} but the screenshot reported {width}x{height}",
            image.width, image.height
        )));
    }
    let mut data = image.data;
    for pixel in data.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel[..3] {
            let scaled = u32::from(*channel) * alpha;
            *channel = ((scaled + 127) / 255) as u8;
        }
        pixel[3] = 255;
    }
    let opaque = rui_core::scene::Image::new(image.width, image.height, data);
    rui_render::image_to_png(&opaque)
        .map_err(|error| render_error(format!("encoding opaque story PNG failed: {error}")))
}

/// Returns the default logical story size used by the CLI and tools.
///
/// # Example
///
/// ```
/// let size = rui_test::default_story_size();
/// assert_eq!(size.width, 320.0);
/// assert_eq!(size.height, 200.0);
/// ```
pub fn default_story_size() -> Size {
    StoryRenderOptions::default().size
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_source_file_from_ids_including_windows_paths() {
        assert_eq!(
            story_source_file("src/ui/button.rs:10:3"),
            "src/ui/button.rs"
        );
        assert_eq!(
            story_source_file("C:\\work\\app\\src\\ui\\button.rs:10:3"),
            "C:\\work\\app\\src\\ui\\button.rs"
        );
        assert_eq!(story_source_file("not-an-id"), "not-an-id");
    }

    #[test]
    fn component_is_file_stem() {
        assert_eq!(component_from_file("src/ui/button.rs"), "button");
        assert_eq!(component_from_file("src\\ui\\button.rs"), "button");
        assert_eq!(component_from_file("README"), "README");
    }

    #[test]
    fn no_registered_story_matches_missing_id() {
        let story = Story {
            name: String::from("missing"),
            id: String::from("missing.rs:1:1"),
            source_file: String::from("missing.rs"),
            component: String::from("missing"),
        };
        assert_eq!(
            render_story(&story, &StoryRenderOptions::default()),
            Err(StoryRenderError::NotFound(story.id.clone()))
        );
    }
}
