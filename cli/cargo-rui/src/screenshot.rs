//! Story listing and headless screenshots for rust-ui projects.
//!
//! "cargo rui screenshot" discovers stories registered by `#[story]` and renders
//! them through the project's own library crate. cargo-rui never links wgpu or
//! user code itself: it generates a small Cargo package under the Cargo target
//! directory in a per-project folder (`<target_directory>/rui-runner/<folder>`),
//! builds it with cargo, and runs the resulting binary with argument lists
//! (never through a shell). The generated runner
//! links the user's library crate (forcing its `#[story]` statics into the final
//! binary) and calls rui::test::story functions, which use the same
//! HeadlessApp and Command::Screenshot path as tests.
//!
//! [StoryInfo], [RenderOptions], [StoryImage], [list_stories],
//! [render_stories] and [render_story] are the reusable library API; the
//! inspect and hot-reload tasks can use them without going through the CLI
//! argument parser.

mod runner;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::{Error, codes};
use crate::json::Json;
use crate::{CommandOutput, Context};
use runner::{RawRenderResult, RawStory};

const USAGE: &str = "usage: cargo rui screenshot [component] [--story <name> | --all | --list] [--size WxH] [--scale <f>] [--dark] [--out <dir>] [--locked] [--offline] [--json] [--dry-run]";
const MAX_DIMENSION: u32 = 16_384;
const MAX_FILE_STEM_CHARS: usize = 80;
const DEFAULT_OUT_DIR: &str = "rui-screenshots";

static WRITE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Metadata for one story registered by `#[story]`.
///
/// The component is the file stem of the story's source file, so a story in
/// src/ui/button.rs has component button. IDs come from the macro as
/// file:line:column and identify a story even when names repeat.
///
/// # Example
///
/// ```
/// use cargo_rui::screenshot::StoryInfo;
///
/// let story = StoryInfo {
///     name: String::from("outline"),
///     id: String::from("src/ui/button.rs:4:8"),
///     source_file: String::from("src/ui/button.rs"),
///     component: String::from("button"),
/// };
/// assert_eq!(story.component, "button");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoryInfo {
    /// Story name from `#[story]` (the function name unless renamed).
    pub name: String,
    /// Stable story ID file:line:column emitted by the macro.
    pub id: String,
    /// Source file portion of the ID, normalized to forward slashes.
    pub source_file: String,
    /// File stem of source_file, for example button.
    pub component: String,
}

/// Options for rendering stories headless.
///
/// # Example
///
/// ```
/// use cargo_rui::screenshot::RenderOptions;
///
/// let options = RenderOptions {
///     width: 640,
///     height: 480,
///     scale: 2.0,
///     dark: true,
/// };
/// assert!(options.dark);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderOptions {
    /// Logical width in pixels.
    pub width: u32,
    /// Logical height in pixels.
    pub height: u32,
    /// Device scale factor; physical pixels are width*scale by height*scale,
    /// rounded up and limited to 16384 by 16384.
    pub scale: f32,
    /// Whether to switch the tree to dark mode before capturing.
    pub dark: bool,
}

impl Default for RenderOptions {
    /// Returns 320x200, scale 1, light mode.
    ///
    /// # Example
    ///
    /// ```
    /// use cargo_rui::screenshot::RenderOptions;
    ///
    /// let options = RenderOptions::default();
    /// assert_eq!((options.width, options.height), (320, 200));
    /// assert_eq!(options.scale, 1.0);
    /// assert!(!options.dark);
    /// ```
    fn default() -> Self {
        Self {
            width: 320,
            height: 200,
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
/// use cargo_rui::screenshot::StoryImage;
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

/// Result of rendering one story inside a batch.
///
/// A failing or panicking story produces [StoryRenderOutcome::Failed] while
/// the other stories of the same batch keep their results.
///
/// # Example
///
/// ```
/// use cargo_rui::screenshot::{StoryImage, StoryInfo, StoryRenderOutcome};
///
/// let story = StoryInfo {
///     name: String::from("outline"),
///     id: String::from("src/ui/button.rs:4:8"),
///     source_file: String::from("src/ui/button.rs"),
///     component: String::from("button"),
/// };
/// let outcome = StoryRenderOutcome::Rendered {
///     story,
///     image: StoryImage { width: 1, height: 1, png: vec![1, 2, 3] },
/// };
/// assert!(matches!(outcome, StoryRenderOutcome::Rendered { .. }));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoryRenderOutcome {
    /// The story rendered to a PNG.
    Rendered {
        /// Story metadata.
        story: StoryInfo,
        /// Rendered image.
        image: StoryImage,
    },
    /// The story failed or panicked; other stories in the batch are unaffected.
    Failed {
        /// Story metadata.
        story: StoryInfo,
        /// Stable RUI error code.
        code: String,
        /// Human-readable failure message with a remedy where possible.
        message: String,
    },
}

/// Lists the stories registered by `#[story]` in a project's library crate.
///
/// Builds and runs the generated story runner under
/// `<target_directory>/rui-runner/<project-folder>`, where the target
/// directory comes from `cargo metadata --no-deps --format-version 1`. The
/// stories are sorted by source file, ID, and name. No GPU is needed for
/// listing.
///
/// # Example
///
/// ```no_run
/// use std::path::Path;
///
/// let stories = cargo_rui::screenshot::list_stories(Path::new(".")).unwrap();
/// for story in stories {
///     println!("{}: {}", story.component, story.name);
/// }
/// ```
pub fn list_stories(project_root: &Path) -> Result<Vec<StoryInfo>, Error> {
    let raw: Vec<RawStory> = runner::list_raw_stories(project_root)?;
    Ok(raw
        .into_iter()
        .map(|story| StoryInfo {
            name: story.name,
            id: story.id,
            source_file: story.source_file,
            component: story.component,
        })
        .collect())
}

/// Renders a batch of stories headless in one runner invocation.
///
/// The returned vector has one outcome per input story in the same order. A
/// story that panics or fails rendering yields [StoryRenderOutcome::Failed]
/// with RUI0028 (panicked), RUI0027 (no GPU adapter or render failure),
/// RUI0030 (per-story time limit exceeded), RUI0031 (process aborted/exited or
/// stack overflow), RUI0016 (write failure), or RUI0024 (missing story); the
/// remaining stories still render, in a fresh runner process when a story
/// terminated the previous one. An error is returned when the options are
/// invalid (RUI0029) or when the runner cannot be built or started, or
/// produces an invalid result document.
///
/// # Example
///
/// ```no_run
/// use std::path::Path;
///
/// use cargo_rui::screenshot::{RenderOptions, list_stories, render_stories};
///
/// let root = Path::new(".");
/// let stories = list_stories(root).unwrap();
/// let outcomes = render_stories(root, &stories, &RenderOptions::default()).unwrap();
/// assert_eq!(outcomes.len(), stories.len());
/// ```
pub fn render_stories(
    project_root: &Path,
    stories: &[StoryInfo],
    options: &RenderOptions,
) -> Result<Vec<StoryRenderOutcome>, Error> {
    validate_render_options(options)?;
    if stories.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<String> = stories.iter().map(|story| story.id.clone()).collect();
    let raw = runner::render_raw(
        project_root,
        &ids,
        options.width,
        options.height,
        options.scale,
        options.dark,
    )?;
    outcomes_from_raw(stories, raw)
}

fn outcomes_from_raw(
    stories: &[StoryInfo],
    raw: Vec<RawRenderResult>,
) -> Result<Vec<StoryRenderOutcome>, Error> {
    if raw.len() != stories.len() {
        return Err(Error::new(
            codes::STORY_RUN_FAILED,
            format!(
                "story runner returned {} results for {} requested stories",
                raw.len(),
                stories.len()
            ),
        ));
    }
    let mut outcomes = Vec::with_capacity(stories.len());
    for (story, raw) in stories.iter().zip(raw) {
        if raw.id != story.id {
            return Err(Error::new(
                codes::STORY_RUN_FAILED,
                format!(
                    "story runner answered for {} instead of {}; rebuild the project and retry",
                    raw.id, story.id
                ),
            ));
        }
        outcomes.push(outcome_from_raw(story, raw)?);
    }
    Ok(outcomes)
}

/// Renders one story headless.
///
/// Equivalent to [render_stories] with a single-element slice; a failure of
/// that story is returned as an [Error] carrying the same RUI code.
///
/// # Example
///
/// ```no_run
/// use std::path::Path;
///
/// use cargo_rui::screenshot::{RenderOptions, list_stories, render_story};
///
/// let root = Path::new(".");
/// let stories = list_stories(root).unwrap();
/// let image = render_story(root, &stories[0], &RenderOptions::default()).unwrap();
/// assert!(!image.png.is_empty());
/// ```
pub fn render_story(
    project_root: &Path,
    story: &StoryInfo,
    options: &RenderOptions,
) -> Result<StoryImage, Error> {
    let single = std::slice::from_ref(story);
    let mut outcomes = render_stories(project_root, single, options)?;
    match outcomes.pop() {
        Some(StoryRenderOutcome::Rendered { image, .. }) => Ok(image),
        Some(StoryRenderOutcome::Failed { code, message, .. }) => Err(Error::new(code, message)),
        None => Err(Error::new(
            codes::STORY_RUN_FAILED,
            "story runner returned no result for the requested story",
        )),
    }
}

fn validate_render_options(options: &RenderOptions) -> Result<(), Error> {
    if options.width == 0
        || options.height == 0
        || options.width > MAX_DIMENSION
        || options.height > MAX_DIMENSION
    {
        return Err(Error::new(
            codes::STORY_INVALID_OPTIONS,
            format!(
                "invalid story render size {}x{}; width and height must be between 1 and {MAX_DIMENSION}",
                options.width, options.height
            ),
        ));
    }
    if !options.scale.is_finite() || options.scale <= 0.0 {
        return Err(Error::new(
            codes::STORY_INVALID_OPTIONS,
            format!(
                "invalid story render scale {}; scale must be positive and finite",
                options.scale
            ),
        ));
    }
    let physical_width = f64::from(options.width) * f64::from(options.scale);
    let physical_height = f64::from(options.height) * f64::from(options.scale);
    let limit = f64::from(MAX_DIMENSION);
    if !physical_width.is_finite()
        || !physical_height.is_finite()
        || physical_width.ceil() > limit
        || physical_height.ceil() > limit
    {
        let scaled_width = if physical_width.is_finite() {
            physical_width.ceil() as u64
        } else {
            u64::MAX
        };
        let scaled_height = if physical_height.is_finite() {
            physical_height.ceil() as u64
        } else {
            u64::MAX
        };
        return Err(Error::new(
            codes::STORY_INVALID_OPTIONS,
            format!(
                "story render size {}x{} at scale {} gives {}x{} physical pixels, exceeding the limit of {MAX_DIMENSION}x{MAX_DIMENSION}; reduce --size or --scale",
                options.width, options.height, options.scale, scaled_width, scaled_height
            ),
        ));
    }
    Ok(())
}

fn outcome_from_raw(story: &StoryInfo, raw: RawRenderResult) -> Result<StoryRenderOutcome, Error> {
    match raw.status.as_str() {
        "ok" => {
            let (Some(width), Some(height), Some(png)) = (raw.width, raw.height, raw.png) else {
                return Err(Error::new(
                    codes::STORY_RUN_FAILED,
                    format!(
                        "story runner reported success for {} without image data",
                        story.id
                    ),
                ));
            };
            Ok(StoryRenderOutcome::Rendered {
                story: story.clone(),
                image: StoryImage { width, height, png },
            })
        }
        "panicked" => Ok(StoryRenderOutcome::Failed {
            story: story.clone(),
            code: String::from(codes::STORY_PANICKED),
            message: raw
                .message
                .unwrap_or_else(|| String::from("story panicked while rendering")),
        }),
        "error" => {
            let code = match raw.kind.as_deref() {
                Some("missing") => codes::STORY_SELECTION,
                Some("io") => codes::IO_FAILED,
                Some("gpu") => codes::STORY_GPU_UNAVAILABLE,
                Some("invalid") => codes::STORY_INVALID_OPTIONS,
                Some("timeout") => codes::STORY_TIMEOUT,
                Some("aborted") => codes::STORY_ABORTED,
                _ => codes::STORY_RUN_FAILED,
            };
            let default_message = match code {
                codes::STORY_GPU_UNAVAILABLE => {
                    "no GPU adapter was available or headless rendering failed"
                }
                codes::IO_FAILED => "writing the rendered story failed",
                codes::STORY_SELECTION => "the story is not registered by the running binary",
                codes::STORY_INVALID_OPTIONS => "the story render options are invalid",
                codes::STORY_TIMEOUT => "the story did not finish within the time limit",
                codes::STORY_ABORTED => "the story terminated the story runner process",
                _ => "story runner failed to render the story",
            };
            Ok(StoryRenderOutcome::Failed {
                story: story.clone(),
                code: String::from(code),
                message: raw.message.unwrap_or_else(|| default_message.to_string()),
            })
        }
        other => Err(Error::new(
            codes::STORY_RUN_FAILED,
            format!(
                "story runner returned unknown status {} for {}",
                other, story.id
            ),
        )),
    }
}

struct Parsed {
    component: Option<String>,
    story: Option<String>,
    all: bool,
    list: bool,
    width: u32,
    height: u32,
    scale: f32,
    dark: bool,
    out: Option<String>,
    dry_run: bool,
    locked: bool,
    offline: bool,
}

impl Default for Parsed {
    fn default() -> Self {
        let options = RenderOptions::default();
        Self {
            component: None,
            story: None,
            all: false,
            list: false,
            width: options.width,
            height: options.height,
            scale: options.scale,
            dark: options.dark,
            out: None,
            dry_run: false,
            locked: false,
            offline: false,
        }
    }
}

fn next_value(args: &[String], index: &mut usize, option: &str) -> Result<String, String> {
    *index += 1;
    let Some(value) = args.get(*index) else {
        return Err(format!("{option} needs a value; {USAGE}"));
    };
    Ok(value.clone())
}

fn parse_size(value: &str) -> Result<(u32, u32), String> {
    let Some((width, height)) = value.split_once('x') else {
        return Err(format!(
            "--size expects WxH such as 320x200, got {value:?}; {USAGE}"
        ));
    };
    let parse = |part: &str| -> Result<u32, String> {
        let number = part.parse::<u32>().map_err(|_| {
            format!("--size expects positive integers in WxH, got {value:?}; {USAGE}")
        })?;
        if number == 0 || number > MAX_DIMENSION {
            return Err(format!(
                "--size values must be between 1 and {MAX_DIMENSION}, got {value:?}; {USAGE}"
            ));
        }
        Ok(number)
    };
    Ok((parse(width)?, parse(height)?))
}

fn parse_scale(value: &str) -> Result<f32, String> {
    let scale = value.parse::<f32>().map_err(|_| {
        format!("--scale expects a positive number such as 1.5, got {value:?}; {USAGE}")
    })?;
    if !scale.is_finite() || scale <= 0.0 {
        return Err(format!(
            "--scale must be positive and finite, got {value:?}; {USAGE}"
        ));
    }
    Ok(scale)
}

fn parse_args(args: &[String]) -> Result<Parsed, String> {
    let mut parsed = Parsed::default();
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "--all" => parsed.all = true,
            "--list" => parsed.list = true,
            "--dark" => parsed.dark = true,
            "--dry-run" => parsed.dry_run = true,
            "--locked" => parsed.locked = true,
            "--offline" => parsed.offline = true,
            "--json" => {}
            "--story" => {
                if parsed.story.is_some() {
                    return Err(format!("--story given more than once; {USAGE}"));
                }
                parsed.story = Some(next_value(args, &mut index, "--story")?);
            }
            "--size" => {
                let value = next_value(args, &mut index, "--size")?;
                let (width, height) = parse_size(&value)?;
                parsed.width = width;
                parsed.height = height;
            }
            "--scale" => {
                let value = next_value(args, &mut index, "--scale")?;
                parsed.scale = parse_scale(&value)?;
            }
            "--out" => {
                if parsed.out.is_some() {
                    return Err(format!("--out given more than once; {USAGE}"));
                }
                let value = next_value(args, &mut index, "--out")?;
                if value.is_empty() {
                    return Err(format!("--out needs a non-empty directory; {USAGE}"));
                }
                parsed.out = Some(value);
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown option {other:?}; {USAGE}"));
            }
            other => {
                if parsed.component.is_some() {
                    return Err(format!(
                        "unexpected argument {other:?}; only one component can be selected; {USAGE}"
                    ));
                }
                parsed.component = Some(other.to_string());
            }
        }
        index += 1;
    }
    if parsed.component.is_some() && parsed.all {
        return Err(format!(
            "a component name cannot be combined with --all; {USAGE}"
        ));
    }
    if parsed.story.is_some() && parsed.all {
        return Err(format!("--story cannot be combined with --all; {USAGE}"));
    }
    if !parsed.list && !parsed.all && parsed.component.is_none() && parsed.story.is_none() {
        return Err(format!(
            "nothing selected: name a component, --story, or --all; {USAGE}"
        ));
    }
    Ok(parsed)
}

fn usage_output(message: String) -> CommandOutput {
    CommandOutput {
        exit_code: 2,
        text: format!("error: {message}\n"),
        json: Json::object(vec![
            ("ok".to_string(), Json::Bool(false)),
            ("command".to_string(), Json::string("screenshot")),
            ("code".to_string(), Json::string("USAGE")),
            ("message".to_string(), Json::string(message)),
        ]),
        is_error: true,
        stderr: String::new(),
    }
}

fn selection_error(message: impl Into<String>) -> Error {
    Error::new(codes::STORY_SELECTION, message)
}

fn normalize_slashes(path: &str) -> String {
    let mut value = path.replace('\\', "/");
    while let Some(rest) = value.strip_prefix("./") {
        value = rest.to_string();
    }
    value
}

fn normalize_ui_dir(dir: &str) -> String {
    normalize_slashes(dir).trim_matches('/').to_string()
}

fn valid_component_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
}

fn edit_distance(left: &str, right: &str) -> usize {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut current = vec![0; right.len() + 1];
    for (i, left_char) in left.iter().enumerate() {
        current[0] = i + 1;
        for (j, right_char) in right.iter().enumerate() {
            let cost = usize::from(left_char != right_char);
            current[j + 1] = (previous[j] + cost)
                .min(previous[j + 1] + 1)
                .min(current[j] + 1);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[right.len()]
}

fn nearest(query: &str, candidates: &[String]) -> Vec<String> {
    let lowered = query.to_ascii_lowercase();
    let limit = (query.chars().count() / 2).max(2);
    let mut scored: Vec<(usize, &String)> = candidates
        .iter()
        .filter_map(|candidate| {
            let target = candidate.to_ascii_lowercase();
            let distance = edit_distance(&lowered, &target);
            let score = if target.contains(&lowered) || lowered.contains(&target) {
                distance.min(1)
            } else {
                distance
            };
            (score <= limit).then_some((score, candidate))
        })
        .collect();
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    scored
        .into_iter()
        .take(3)
        .map(|(_, candidate)| candidate.clone())
        .collect()
}

fn sorted_unique<I: IntoIterator<Item = String>>(items: I) -> Vec<String> {
    let set: BTreeSet<String> = items.into_iter().collect();
    set.into_iter().collect()
}

fn source_groups(stories: &[StoryInfo]) -> Vec<String> {
    sorted_unique(
        stories
            .iter()
            .map(|story| normalize_slashes(&story.source_file)),
    )
}

fn quoted_list(items: &[String]) -> String {
    items
        .iter()
        .map(|item| format!("`{item}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn resolve_component(
    stories: &[StoryInfo],
    ui_dir: &str,
    component: &str,
) -> Result<Vec<StoryInfo>, Error> {
    if !valid_component_name(component) {
        let available = sorted_unique(stories.iter().map(|story| story.component.clone()));
        let hint = if available.is_empty() {
            String::from("no stories are registered; add `#[story]` functions to the library crate")
        } else {
            format!(
                "component names are file stems such as {}; run cargo rui screenshot --list to see every story",
                quoted_list(
                    available
                        .iter()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .as_slice()
                )
            )
        };
        return Err(selection_error(format!(
            "invalid component name {component:?}: component names must be ASCII letters, digits, `-`, or `_`; {hint}"
        )));
    }
    let ui_dir = normalize_ui_dir(ui_dir);
    let target = if ui_dir.is_empty() {
        format!("{component}.rs")
    } else {
        format!("{ui_dir}/{component}.rs")
    };
    let normalized: Vec<(String, &StoryInfo)> = stories
        .iter()
        .map(|story| (normalize_slashes(&story.source_file), story))
        .collect();
    let mut matching_sources = sorted_unique(
        normalized
            .iter()
            .filter(|(source, _)| source == &target)
            .map(|(source, _)| source.clone()),
    );
    if matching_sources.is_empty() {
        let suffix = format!("/{target}");
        matching_sources = sorted_unique(
            normalized
                .iter()
                .filter(|(source, _)| source.ends_with(&suffix))
                .map(|(source, _)| source.clone()),
        );
    }
    if matching_sources.is_empty() {
        matching_sources = sorted_unique(
            normalized
                .iter()
                .filter(|(_, story)| story.component == component)
                .map(|(source, _)| source.clone()),
        );
    }
    match matching_sources.len() {
        1 => {
            let source = &matching_sources[0];
            Ok(stories
                .iter()
                .filter(|story| normalize_slashes(&story.source_file) == *source)
                .cloned()
                .collect())
        }
        0 => {
            let available = sorted_unique(stories.iter().map(|story| story.component.clone()));
            if available.is_empty() {
                return Err(selection_error(format!(
                    "unknown component `{component}` (no stories in {target}); no stories are registered; add `#[story]` functions to the library crate and retry"
                )));
            }
            let suggestions = nearest(component, &available);
            let hint = if suggestions.is_empty() {
                String::new()
            } else {
                format!("did you mean {}? ", quoted_list(&suggestions))
            };
            Err(selection_error(format!(
                "unknown component `{component}` (no stories in {target}); {hint}available components: {}; run cargo rui screenshot --list to see every story",
                available.join(", ")
            )))
        }
        _ => Err(selection_error(format!(
            "component `{component}` is ambiguous: stories with this file name exist in {}; rename one file or run cargo rui screenshot --story <name> for a unique story name",
            quoted_list(&matching_sources)
        ))),
    }
}

fn resolve_story_filter(
    stories: &[StoryInfo],
    component: Option<&str>,
    story_name: &str,
) -> Result<Vec<StoryInfo>, Error> {
    let in_scope =
        |story: &&StoryInfo| component.is_none_or(|component| story.component == component);
    let matches: Vec<StoryInfo> = stories
        .iter()
        .filter(in_scope)
        .filter(|story| story.name == story_name)
        .cloned()
        .collect();
    if matches.is_empty() {
        let names = sorted_unique(
            stories
                .iter()
                .filter(in_scope)
                .map(|story| story.name.clone()),
        );
        let scope = match component {
            Some(component) => format!(" in component `{component}`"),
            None => String::new(),
        };
        if names.is_empty() {
            return Err(selection_error(format!(
                "unknown story `{story_name}`{scope}; no stories are registered by `#[story]` in this crate"
            )));
        }
        let suggestions = nearest(story_name, &names);
        let hint = if suggestions.is_empty() {
            String::new()
        } else {
            format!("did you mean {}? ", quoted_list(&suggestions))
        };
        return Err(selection_error(format!(
            "unknown story `{story_name}`{scope}; {hint}available stories{scope}: {}; run cargo rui screenshot --list to see every story",
            names.join(", ")
        )));
    }
    let sources = source_groups(&matches);
    if sources.len() > 1 {
        let suggestions: Vec<String> = matches
            .iter()
            .map(|story| {
                format!(
                    "`cargo rui screenshot {} --story {story_name}`",
                    story.component
                )
            })
            .collect();
        return Err(selection_error(format!(
            "story `{story_name}` is ambiguous: it is registered in {}; qualify it with its component, for example {}",
            quoted_list(&sources),
            suggestions.join(" or ")
        )));
    }
    if matches.len() > 1 {
        let ids: Vec<String> = matches.iter().map(|story| story.id.clone()).collect();
        return Err(selection_error(format!(
            "story `{story_name}` is registered more than once in {}: ids {}; give one `#[story]` an explicit name with #[story(name = \"…\")]",
            sources[0],
            quoted_list(&ids)
        )));
    }
    Ok(matches)
}

fn select_stories(
    stories: Vec<StoryInfo>,
    ui_dir: &str,
    parsed: &Parsed,
) -> Result<Vec<StoryInfo>, Error> {
    let mut selected = stories;
    if let Some(component) = parsed.component.as_deref() {
        selected = resolve_component(&selected, ui_dir, component)?;
    }
    if let Some(story) = parsed.story.as_deref() {
        selected = resolve_story_filter(&selected, parsed.component.as_deref(), story)?;
    }
    Ok(selected)
}

fn is_reserved_windows_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    let base = upper.split('.').next().unwrap_or(&upper);
    matches!(base, "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base.as_bytes()[3].is_ascii_digit()
            && base.as_bytes()[3] != b'0')
}

fn sanitize_file_stem(raw: &str, fallback: &str) -> String {
    let mapped: String = raw
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let base = if mapped.is_empty() {
        fallback.to_string()
    } else {
        mapped
    };
    let mut truncated = if base.chars().count() <= MAX_FILE_STEM_CHARS {
        base
    } else {
        let digest = crate::hash::sha256_hex(raw.as_bytes());
        let suffix = &digest[..8];
        let keep = MAX_FILE_STEM_CHARS - suffix.len() - 1;
        let prefix: String = base.chars().take(keep).collect();
        format!("{prefix}-{suffix}")
    };
    if is_reserved_windows_name(&truncated) {
        truncated.push('_');
    }
    truncated
}

fn plan_outputs(stories: &[StoryInfo], out_dir: &Path) -> Vec<PathBuf> {
    let mut used = BTreeSet::new();
    let mut paths = Vec::with_capacity(stories.len());
    for story in stories {
        let component = sanitize_file_stem(&story.component, "stories");
        let base = sanitize_file_stem(&story.name, "story");
        let mut attempt = 1_usize;
        let file = loop {
            let candidate = if attempt == 1 {
                format!("{base}.png")
            } else {
                format!("{base}-{attempt}.png")
            };
            let key = format!("{component}/{candidate}");
            if used.insert(key) {
                break candidate;
            }
            attempt += 1;
        };
        paths.push(out_dir.join(component).join(file));
    }
    paths
}

fn resolve_out_dir(ctx: &Context, parsed: &Parsed, target_directory: &Path) -> PathBuf {
    match parsed.out.as_deref() {
        Some(raw) => {
            let path = Path::new(raw);
            if path.is_absolute() {
                path.to_path_buf()
            } else {
                ctx.root().join(path)
            }
        }
        None => target_directory.join(DEFAULT_OUT_DIR),
    }
}

fn write_png(path: &Path, png: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let counter = WRITE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| String::from("story.png"));
    let temp = path.with_file_name(format!(".{file_name}.tmp-{}-{counter}", std::process::id()));
    std::fs::write(&temp, png)?;
    match std::fs::rename(&temp, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&temp);
            Err(error)
        }
    }
}

fn story_json(story: &StoryInfo) -> Json {
    Json::object(vec![
        ("name".to_string(), Json::string(&story.name)),
        ("id".to_string(), Json::string(&story.id)),
        ("source_file".to_string(), Json::string(&story.source_file)),
        ("component".to_string(), Json::string(&story.component)),
    ])
}

fn list_json(stories: &[StoryInfo]) -> Json {
    Json::object(vec![
        ("ok".to_string(), Json::Bool(true)),
        ("command".to_string(), Json::string("screenshot")),
        ("mode".to_string(), Json::string("list")),
        (
            "stories".to_string(),
            Json::array(stories.iter().map(story_json).collect()),
        ),
    ])
}

fn list_text(stories: &[StoryInfo]) -> String {
    if stories.is_empty() {
        return String::from("no stories registered\n");
    }
    let mut text = String::new();
    for story in stories {
        let _ = writeln!(text, "{}  {}  {}", story.component, story.name, story.id);
    }
    text
}

struct RenderRow {
    story: StoryInfo,
    status: &'static str,
    path: PathBuf,
    width: Option<u32>,
    height: Option<u32>,
    code: Option<String>,
    message: Option<String>,
}

fn render_json(rows: &[RenderRow], parsed: &Parsed, dry_run: bool, out_dir: &Path) -> Json {
    let failed: Vec<&RenderRow> = rows.iter().filter(|row| row.code.is_some()).collect();
    let ok = failed.is_empty();
    let results: Vec<Json> = rows
        .iter()
        .map(|row| {
            let mut entries = vec![
                ("name".to_string(), Json::string(&row.story.name)),
                ("id".to_string(), Json::string(&row.story.id)),
                (
                    "source_file".to_string(),
                    Json::string(&row.story.source_file),
                ),
                ("component".to_string(), Json::string(&row.story.component)),
                ("status".to_string(), Json::string(row.status)),
                (
                    "path".to_string(),
                    Json::string(row.path.display().to_string()),
                ),
            ];
            if let Some(width) = row.width {
                entries.push(("width".to_string(), Json::from(u64::from(width))));
            }
            if let Some(height) = row.height {
                entries.push(("height".to_string(), Json::from(u64::from(height))));
            }
            if let Some(code) = &row.code {
                entries.push(("code".to_string(), Json::string(code)));
            }
            if let Some(message) = &row.message {
                entries.push(("message".to_string(), Json::string(message)));
            }
            Json::object(entries)
        })
        .collect();
    let mut entries = vec![
        ("ok".to_string(), Json::Bool(ok)),
        ("command".to_string(), Json::string("screenshot")),
        ("mode".to_string(), Json::string("render")),
        ("dry_run".to_string(), Json::Bool(dry_run)),
        ("dark".to_string(), Json::Bool(parsed.dark)),
        (
            "scale".to_string(),
            Json::Number(format!("{}", parsed.scale)),
        ),
        (
            "size".to_string(),
            Json::object(vec![
                ("width".to_string(), Json::from(u64::from(parsed.width))),
                ("height".to_string(), Json::from(u64::from(parsed.height))),
            ]),
        ),
        (
            "out".to_string(),
            Json::string(out_dir.display().to_string()),
        ),
        ("results".to_string(), Json::array(results)),
    ];
    if !ok {
        let first = failed[0];
        entries.push((
            "code".to_string(),
            Json::string(
                first
                    .code
                    .clone()
                    .unwrap_or_else(|| String::from(codes::STORY_RUN_FAILED)),
            ),
        ));
        entries.push((
            "message".to_string(),
            Json::string(format!(
                "{} of {} stories failed (first: {})",
                failed.len(),
                rows.len(),
                first
                    .message
                    .clone()
                    .unwrap_or_else(|| String::from("story failed"))
            )),
        ));
    }
    Json::object(entries)
}

fn render_text(rows: &[RenderRow]) -> String {
    if rows.is_empty() {
        return String::from("no stories registered\n");
    }
    let mut text = String::new();
    for row in rows {
        match row.status {
            "rendered" => {
                let _ = writeln!(
                    text,
                    "rendered {}/{} -> {} ({}x{})",
                    row.story.component,
                    row.story.name,
                    row.path.display(),
                    row.width.unwrap_or(0),
                    row.height.unwrap_or(0)
                );
            }
            "planned" => {
                let _ = writeln!(
                    text,
                    "would render {}/{} -> {}",
                    row.story.component,
                    row.story.name,
                    row.path.display()
                );
            }
            "panicked" => {
                let _ = writeln!(
                    text,
                    "panicked {}/{}: {}: {}",
                    row.story.component,
                    row.story.name,
                    row.code.as_deref().unwrap_or(codes::STORY_PANICKED),
                    row.message.as_deref().unwrap_or("story panicked")
                );
            }
            _ => {
                let _ = writeln!(
                    text,
                    "failed {}/{}: {}: {}",
                    row.story.component,
                    row.story.name,
                    row.code.as_deref().unwrap_or(codes::STORY_RUN_FAILED),
                    row.message.as_deref().unwrap_or("story failed")
                );
            }
        }
    }
    text
}

/// Runs cargo rui screenshot against ctx.root().
///
/// Validates arguments and the project manifest, discovers stories through
/// the generated runner, resolves the component/story selection, and either
/// lists, plans (--dry-run), or renders the selected stories. Usage errors
/// return exit code 2 with JSON code USAGE; operational errors carry RUI
/// codes. Per-story render failures are kept in the JSON results and exit
/// with code 1 so the remaining results stay available.
///
/// # Example
///
/// ```
/// use cargo_rui::Context;
///
/// let root = std::env::temp_dir();
/// let ctx = Context::new(&root);
/// let output = cargo_rui::screenshot::screenshot(&ctx, &[]).unwrap();
/// assert_eq!(output.exit_code, 2);
/// assert_eq!(output.json.get("code").and_then(|v| v.as_str()), Some("USAGE"));
/// ```
pub fn screenshot(ctx: &Context, args: &[String]) -> Result<CommandOutput, Error> {
    let parsed = match parse_args(args) {
        Ok(parsed) => parsed,
        Err(message) => return Ok(usage_output(message)),
    };
    let dry_run = ctx.is_dry_run() || parsed.dry_run;
    let project = crate::project::load_project(ctx.root())?;
    let options = RenderOptions {
        width: parsed.width,
        height: parsed.height,
        scale: parsed.scale,
        dark: parsed.dark,
    };
    if !parsed.list {
        validate_render_options(&options)?;
    }
    let runner = runner::build_runner(ctx.root(), parsed.locked, parsed.offline)?;
    let stories: Vec<StoryInfo> = runner
        .list_stories()?
        .into_iter()
        .map(|story| StoryInfo {
            name: story.name,
            id: story.id,
            source_file: story.source_file,
            component: story.component,
        })
        .collect();
    let selected = select_stories(stories, &project.ui_dir, &parsed)?;
    if parsed.list {
        let json = list_json(&selected);
        return Ok(CommandOutput {
            exit_code: 0,
            text: list_text(&selected),
            json,
            is_error: false,
            stderr: String::new(),
        });
    }
    let out_dir = resolve_out_dir(ctx, &parsed, runner.target_directory());
    let planned = plan_outputs(&selected, &out_dir);
    let mut rows = Vec::with_capacity(selected.len());
    if dry_run {
        for (story, path) in selected.into_iter().zip(planned) {
            rows.push(RenderRow {
                story,
                status: "planned",
                path,
                width: None,
                height: None,
                code: None,
                message: None,
            });
        }
    } else {
        let ids: Vec<String> = selected.iter().map(|story| story.id.clone()).collect();
        let raw = runner.render(
            &ids,
            options.width,
            options.height,
            options.scale,
            options.dark,
        )?;
        let outcomes = outcomes_from_raw(&selected, raw)?;
        for ((story, path), outcome) in selected.into_iter().zip(planned).zip(outcomes) {
            match outcome {
                StoryRenderOutcome::Rendered { image, .. } => match write_png(&path, &image.png) {
                    Ok(()) => rows.push(RenderRow {
                        story,
                        status: "rendered",
                        path,
                        width: Some(image.width),
                        height: Some(image.height),
                        code: None,
                        message: None,
                    }),
                    Err(error) => rows.push(RenderRow {
                        story,
                        status: "failed",
                        path: path.clone(),
                        width: None,
                        height: None,
                        code: Some(String::from(codes::IO_FAILED)),
                        message: Some(format!(
                            "cannot write {}: {error}; check directory permissions and disk space",
                            path.display()
                        )),
                    }),
                },
                StoryRenderOutcome::Failed { code, message, .. } => {
                    let status = if code == codes::STORY_PANICKED {
                        "panicked"
                    } else {
                        "failed"
                    };
                    rows.push(RenderRow {
                        story,
                        status,
                        path,
                        width: None,
                        height: None,
                        code: Some(code),
                        message: Some(message),
                    });
                }
            }
        }
    }
    let json = render_json(&rows, &parsed, dry_run, &out_dir);
    let text = render_text(&rows);
    let failed = rows.iter().any(|row| row.code.is_some());
    Ok(CommandOutput {
        exit_code: if failed { 1 } else { 0 },
        text,
        json,
        is_error: failed,
        stderr: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn story(component: &str, source: &str, name: &str) -> StoryInfo {
        StoryInfo {
            name: name.to_string(),
            id: format!("{source}:1:1"),
            source_file: source.to_string(),
            component: component.to_string(),
        }
    }

    fn sample_stories() -> Vec<StoryInfo> {
        vec![
            story("button", "src/ui/button.rs", "outline"),
            story("button", "src/ui/button.rs", "filled"),
            story("card", "src/ui/card.rs", "outline"),
            story("legacy", "crates/app/src/ui/button.rs", "edge"),
        ]
    }

    #[test]
    fn parses_size_and_scale_and_rejects_bad_values() {
        assert_eq!(parse_size("640x480").unwrap(), (640, 480));
        for bad in [
            "", "640", "0x10", "10x0", "10x20000", "axb", "-1x2", "1x2x3",
        ] {
            assert!(parse_size(bad).is_err(), "accepted {bad:?}");
        }
        assert_eq!(parse_scale("1.5").unwrap(), 1.5);
        for bad in ["", "0", "-1", "NaN", "inf", "abc"] {
            assert!(parse_scale(bad).is_err(), "accepted {bad:?}");
        }
    }

    #[test]
    fn parses_options_and_usage_constraints() {
        let args = |items: &[&str]| -> Vec<String> {
            items.iter().map(|item| (*item).to_string()).collect()
        };
        let parsed = parse_args(&args(&[
            "button",
            "--story",
            "outline",
            "--size",
            "640x480",
            "--scale",
            "2",
            "--dark",
            "--out",
            "shots",
            "--dry-run",
        ]))
        .unwrap();
        assert_eq!(parsed.component.as_deref(), Some("button"));
        assert_eq!(parsed.story.as_deref(), Some("outline"));
        assert_eq!((parsed.width, parsed.height), (640, 480));
        assert_eq!(parsed.scale, 2.0);
        assert!(parsed.dark);
        assert_eq!(parsed.out.as_deref(), Some("shots"));
        assert!(parsed.dry_run);

        for bad in [
            vec![],
            vec!["button", "--all"],
            vec!["--story", "outline", "--all"],
            vec!["button", "card"],
            vec!["--story"],
            vec!["--size"],
            vec!["--size", "wide"],
            vec!["--scale", "0"],
            vec!["--out"],
            vec!["--unknown"],
            vec!["--story", "a", "--story", "b"],
        ] {
            assert!(parse_args(&args(&bad)).is_err(), "accepted {bad:?}");
        }
    }

    #[test]
    fn resolves_component_exact_suffix_and_stem() {
        let stories = sample_stories();
        let exact = resolve_component(&stories, "src/ui", "button").unwrap();
        assert_eq!(exact.len(), 2, "exact path wins over suffix match");
        assert!(exact.iter().all(|s| s.source_file == "src/ui/button.rs"));

        let nested = vec![story("legacy", "crates/app/src/ui/button.rs", "edge")];
        let suffix = resolve_component(&nested, "src/ui", "button").unwrap();
        assert_eq!(suffix.len(), 1);
        assert_eq!(suffix[0].name, "edge");

        let elsewhere = vec![story("card", "elsewhere/card.rs", "outline")];
        let stem = resolve_component(&elsewhere, "src/ui", "card").unwrap();
        assert_eq!(stem.len(), 1);
        assert_eq!(stem[0].name, "outline");
    }

    #[test]
    fn rejects_unknown_ambiguous_and_hostile_component_names() {
        let stories = sample_stories();
        let unknown =
            resolve_component(&stories, "src/ui", "buton").expect_err("unknown component");
        assert_eq!(unknown.code, codes::STORY_SELECTION);
        assert!(unknown.message.contains("did you mean"));
        assert!(unknown.message.contains("button"), "{}", unknown.message);

        let ambiguous = vec![
            story("widget", "src/ui/widget.rs", "a"),
            story("widget", "src/old/widget.rs", "b"),
        ];
        let error = resolve_component(&ambiguous, "elsewhere", "widget").unwrap_err();
        assert_eq!(error.code, codes::STORY_SELECTION);
        assert!(error.message.contains("ambiguous"), "{}", error.message);
        assert!(error.message.contains("src/old/widget.rs"));

        for hostile in ["../secret", "a/b", "a\\b", "..", "", ".", "a\0b", "name.rs"] {
            let error = resolve_component(&stories, "src/ui", hostile).unwrap_err();
            assert_eq!(error.code, codes::STORY_SELECTION, "hostile {hostile:?}");
        }
    }

    #[test]
    fn resolves_story_filter_and_reports_suggestions() {
        let stories = sample_stories();
        let filtered = resolve_story_filter(&stories, None, "filled").unwrap();
        assert_eq!(filtered.len(), 1);

        let ambiguous = resolve_story_filter(&stories, None, "outline").unwrap_err();
        assert_eq!(ambiguous.code, codes::STORY_SELECTION);
        assert!(ambiguous.message.contains("ambiguous"));
        assert!(ambiguous.message.contains("button --story outline"));

        let scoped = resolve_story_filter(&stories, Some("button"), "outline").unwrap();
        assert_eq!(scoped.len(), 1);

        let missing = resolve_story_filter(&stories, Some("button"), "outlin").unwrap_err();
        assert_eq!(missing.code, codes::STORY_SELECTION);
        assert!(missing.message.contains("did you mean"));
        assert!(missing.message.contains("outline"));
    }

    #[test]
    fn sanitizes_hostile_story_names_and_plans_safe_unique_paths() {
        let out = Path::new("/tmp/out");
        let long = "x".repeat(200);
        let stories = vec![
            story("../../evil", "../../etc/passwd", "../../etc/passwd"),
            story("button", "src/ui/button.rs", "same"),
            story("button", "src/ui/button.rs", "same"),
            story("button", "src/ui/button.rs", "CON"),
            story("button", "src/ui/button.rs", &long),
        ];
        let paths = plan_outputs(&stories, out);
        assert_eq!(paths.len(), 5);
        for path in &paths {
            assert!(path.starts_with(out), "{path:?}");
            let relative = path.strip_prefix(out).unwrap();
            for part in relative.components() {
                let text = part.as_os_str().to_string_lossy();
                assert!(!text.contains(".."), "{path:?}");
                assert!(!text.contains('/'), "{path:?}");
                assert!(!text.contains('\\'), "{path:?}");
                assert!(!text.is_empty());
            }
        }
        assert!(paths[1].ends_with("button/same.png"));
        assert!(paths[2].ends_with("button/same-2.png"));
        assert!(paths[3].ends_with("button/CON_.png"));
        let long_name = paths[4].file_name().unwrap().to_string_lossy().into_owned();
        assert!(long_name.chars().count() <= MAX_FILE_STEM_CHARS + 4);
        assert!(long_name.ends_with(".png"));
    }

    #[test]
    fn json_schemas_are_stable() {
        let stories = vec![story("button", "src/ui/button.rs", "outline")];
        let list = list_json(&stories);
        assert_eq!(list.get("ok").and_then(Json::as_bool), Some(true));
        assert_eq!(
            list.get("command").and_then(Json::as_str),
            Some("screenshot")
        );
        assert_eq!(list.get("mode").and_then(Json::as_str), Some("list"));
        let entries = list.get("stories").and_then(Json::as_array).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].get("component").and_then(Json::as_str),
            Some("button")
        );
        let parsed = Parsed {
            dark: true,
            width: 640,
            height: 480,
            ..Parsed::default()
        };
        let rows = vec![RenderRow {
            story: stories[0].clone(),
            status: "planned",
            path: PathBuf::from("/tmp/out/button/outline.png"),
            width: None,
            height: None,
            code: None,
            message: None,
        }];
        let render = render_json(&rows, &parsed, true, Path::new("/tmp/out"));
        assert_eq!(render.get("ok").and_then(Json::as_bool), Some(true));
        assert_eq!(
            render.get("command").and_then(Json::as_str),
            Some("screenshot")
        );
        assert_eq!(render.get("mode").and_then(Json::as_str), Some("render"));
        assert_eq!(render.get("dry_run").and_then(Json::as_bool), Some(true));
        assert_eq!(render.get("dark").and_then(Json::as_bool), Some(true));
        assert_eq!(render.get("scale").and_then(Json::as_f64), Some(1.0));
        let size = render.get("size").unwrap();
        assert_eq!(size.get("width").and_then(Json::as_i64), Some(640));
        assert_eq!(size.get("height").and_then(Json::as_i64), Some(480));
        let results = render.get("results").and_then(Json::as_array).unwrap();
        assert_eq!(
            results[0].get("status").and_then(Json::as_str),
            Some("planned")
        );
        assert_eq!(
            results[0].get("path").and_then(Json::as_str),
            Some("/tmp/out/button/outline.png")
        );
    }

    #[test]
    fn no_args_is_a_usage_error_with_json_code() {
        let output = screenshot(&Context::new(Path::new("/nonexistent")), &[]).unwrap();
        assert_eq!(output.exit_code, 2);
        assert!(output.is_error);
        assert_eq!(
            output.json.get("code").and_then(Json::as_str),
            Some("USAGE")
        );
    }

    #[test]
    fn reserved_windows_names_get_a_suffix() {
        assert_eq!(sanitize_file_stem("CON", "story"), "CON_");
        assert_eq!(sanitize_file_stem("nul.txt", "story"), "nul_txt");
        assert_eq!(sanitize_file_stem("COM1", "story"), "COM1_");
        assert_eq!(sanitize_file_stem("button", "story"), "button");
    }

    #[test]
    fn render_options_validate_scaled_limit_with_own_code() {
        let valid = RenderOptions {
            width: 4096,
            height: 4096,
            scale: 4.0,
            dark: false,
        };
        assert!(validate_render_options(&valid).is_ok());
        let edge = RenderOptions {
            width: MAX_DIMENSION,
            height: MAX_DIMENSION,
            scale: 1.0,
            dark: false,
        };
        assert!(validate_render_options(&edge).is_ok());
        for options in [
            RenderOptions {
                width: 0,
                ..RenderOptions::default()
            },
            RenderOptions {
                width: MAX_DIMENSION,
                height: MAX_DIMENSION,
                scale: 4.0,
                dark: false,
            },
            RenderOptions {
                width: 4096,
                height: 4096,
                scale: 4.01,
                dark: false,
            },
            RenderOptions {
                scale: 0.0,
                ..RenderOptions::default()
            },
            RenderOptions {
                scale: f32::NAN,
                ..RenderOptions::default()
            },
        ] {
            let error = validate_render_options(&options).expect_err("invalid options");
            assert_eq!(error.code, codes::STORY_INVALID_OPTIONS);
        }
        let error = validate_render_options(&RenderOptions {
            width: MAX_DIMENSION,
            height: MAX_DIMENSION,
            scale: 4.0,
            dark: false,
        })
        .expect_err("scaled limit");
        assert!(error.message.contains("65536x65536"), "{}", error.message);
        assert!(error.message.contains("16384x16384"), "{}", error.message);
    }
}
