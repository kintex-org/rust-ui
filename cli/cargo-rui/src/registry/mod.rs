//! Registry format, sources, and loading.
//!
//! A registry is a folder (or URL) with an `index.json` listing items; each
//! item is a `registry-item.json` document in the shadcn style,
//! extended by an optional `version` and inline `content`.
//! Sources are the embedded reference registry, `@namespace` entries from
//! `rui.toml`, direct URLs, and local paths. All content is untrusted: every
//! document is schema-checked, size-capped, and path-checked before use.

pub(crate) mod embedded;

use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use crate::error::{Error, codes};
use crate::fetch;
use crate::json::Json;
use crate::paths;

/// Maximum bytes read for one local registry file.
pub(crate) const MAX_LOCAL_BYTES: u64 = 4 * 1024 * 1024;
/// Maximum bytes of one inlined file content.
pub(crate) const MAX_FILE_BYTES: u64 = 1024 * 1024;

/// One file of a registry item, with resolved content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ItemFile {
    /// Path inside the registry, relative to the item document.
    pub(crate) path: String,
    /// Project-relative target path.
    pub(crate) target: String,
    /// File content.
    pub(crate) content: String,
}

/// A Cargo dependency requested by a registry item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CrateDep {
    /// Crate name.
    pub(crate) name: String,
    /// Requested version requirement, if any.
    pub(crate) version: Option<String>,
}

/// A validated registry item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RegistryItem {
    /// Item name.
    pub(crate) name: String,
    /// Item type: `component` or `block`.
    pub(crate) kind: String,
    /// Human-readable description.
    pub(crate) description: String,
    /// Item version.
    pub(crate) version: String,
    /// Cargo dependencies to add to the project.
    pub(crate) crates: Vec<CrateDep>,
    /// Facade features the item needs on the `rui` dependency.
    pub(crate) features: Vec<String>,
    /// Names of items this item depends on.
    pub(crate) registry_dependencies: Vec<String>,
    /// Files to copy into the project.
    pub(crate) files: Vec<ItemFile>,
    /// Light-mode color tokens.
    pub(crate) tokens_light: BTreeMap<String, String>,
    /// Dark-mode color tokens.
    pub(crate) tokens_dark: BTreeMap<String, String>,
    /// Categories for search.
    pub(crate) categories: Vec<String>,
}

/// One entry of a registry `index.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IndexEntry {
    /// Item name.
    pub(crate) name: String,
    /// Item type.
    pub(crate) kind: String,
    /// Human-readable description.
    pub(crate) description: String,
    /// Item version.
    pub(crate) version: String,
    /// Categories for search.
    pub(crate) categories: Vec<String>,
    /// Path of the item document, relative to the index.
    pub(crate) item: String,
}

/// A parsed registry index.
#[derive(Clone, Debug)]
pub(crate) struct Index {
    /// Listed items.
    pub(crate) entries: Vec<IndexEntry>,
    /// Where item documents are resolved from.
    base: IndexBase,
}

#[derive(Clone, Debug)]
enum IndexBase {
    Embedded,
    Dir(PathBuf),
    Url(String),
}

/// A registry source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// The reference registry embedded into the binary.
    Embedded,
    /// A `@namespace` from `rui.toml`; the location is an index URL or a
    /// local directory.
    Namespace { name: String, location: String },
    /// A direct URL of an item document.
    Url(String),
    /// A direct local path of an item document.
    Path(PathBuf),
}

impl Source {
    /// Stable identifier used in lock files and header comments.
    pub(crate) fn display(&self) -> String {
        match self {
            Source::Embedded => "registry".to_string(),
            Source::Namespace { name, .. } => format!("@{name}"),
            Source::Url(url) => url.clone(),
            Source::Path(path) => path.display().to_string(),
        }
    }
}
/// A parsed component reference: a source plus an optional item name.
///
/// Direct URL and path references point at an item document and carry no
/// name; embedded and namespace references name an item in the index.
#[derive(Clone, Debug)]
pub(crate) struct Reference {
    /// Where to load from.
    pub(crate) source: Source,
    /// Item name within the source's index, if any.
    pub(crate) name: Option<String>,
    /// The reference as the user wrote it (stored in the lock file).
    pub(crate) raw: String,
}

impl Reference {
    /// The fully qualified reference, safe to store in the lock file and to
    /// re-parse later: `@namespace/name` for namespace items, the plain name
    /// for embedded items, and the URL for direct URL references. A
    /// dependency resolved against its parent's source stores the parent's
    /// namespace here, so `diff`/`update` reload from the same registry
    /// instead of falling back to the embedded one.
    ///
    /// Path references are stored project-relative (`./items/card.json`)
    /// when they point inside `root`, so the versioned lock file does not
    /// leak absolute paths and keeps working after the project folder
    /// moves; equivalent spellings (`./x`, `x`, the absolute path) yield
    /// the same value. A relatively specified reference outside the root
    /// keeps a relative form (`../shared/x`); only an absolutely specified
    /// reference outside the root stays absolute.
    pub(crate) fn qualified(&self, root: &Path) -> String {
        match (&self.source, &self.name) {
            (Source::Embedded, Some(name)) => name.clone(),
            (
                Source::Namespace {
                    name: namespace, ..
                },
                Some(name),
            ) => {
                format!("@{namespace}/{name}")
            }
            (Source::Url(url), _) => url.clone(),
            (Source::Path(path), _) => qualified_path(path, root, &self.raw),
            _ => self.raw.clone(),
        }
    }
}

/// Renders a path reference for the lock file (see [`Reference::qualified`]).
fn qualified_path(path: &Path, root: &Path, raw: &str) -> String {
    let root_abs = absolutize(root);
    let path_abs = absolutize(path);
    if let Ok(relative) = path_abs.strip_prefix(&root_abs) {
        let relative = crate::project::slash_path(relative);
        if !relative.is_empty() {
            // The `./` prefix keeps parse_reference recognizing the stored
            // value as a path reference.
            return format!("./{relative}");
        }
    }
    if Path::new(raw).is_absolute() {
        return path_abs.display().to_string();
    }
    relative_path(&root_abs, &path_abs)
        .map(|relative| crate::project::slash_path(&relative))
        .unwrap_or_else(|| path_abs.display().to_string())
}

/// Lexically normalizes a path to an absolute form: relative paths are
/// resolved against the current directory, and `.`/`..` components are
/// resolved without touching the filesystem.
fn absolutize(path: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let mut normalized = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

/// Computes the relative path from `root` to `target` (both normalized and
/// absolute), or `None` when they share no prefix (e.g. different drives).
fn relative_path(root: &Path, target: &Path) -> Option<PathBuf> {
    let root_components: Vec<Component<'_>> = root.components().collect();
    let target_components: Vec<Component<'_>> = target.components().collect();
    let mut common = 0;
    while common < root_components.len()
        && common < target_components.len()
        && root_components[common] == target_components[common]
    {
        common += 1;
    }
    if common == 0 {
        return None;
    }
    let mut relative = PathBuf::new();
    for _ in common..root_components.len() {
        relative.push("..");
    }
    for component in &target_components[common..] {
        relative.push(component.as_os_str());
    }
    Some(relative)
}

/// Parses a component reference from the command line.
///
/// Forms: `name` (embedded registry), `@namespace/name` (rui.toml
/// `[registries]`), `https://…` (direct item URL), and paths (`./…`,
/// `../…`, absolute, or anything ending in `.json`).
pub(crate) fn parse_reference(
    registries: &BTreeMap<String, String>,
    root: &Path,
    raw: &str,
) -> Result<Reference, Error> {
    if let Some(rest) = raw.strip_prefix('@') {
        let Some((namespace, name)) = rest.split_once('/') else {
            return Err(Error::new(
                codes::UNKNOWN_NAMESPACE,
                format!("`{raw}` is missing the item name; use @namespace/name"),
            ));
        };
        if namespace.is_empty() || name.is_empty() {
            return Err(Error::new(
                codes::UNKNOWN_NAMESPACE,
                format!("`{raw}` is not a valid @namespace/name reference"),
            ));
        }
        let Some(location) = registries.get(namespace) else {
            return Err(Error::new(
                codes::UNKNOWN_NAMESPACE,
                format!(
                    "namespace `@{namespace}` is not configured; add it to [registries] in rui.toml"
                ),
            ));
        };
        return Ok(Reference {
            source: Source::Namespace {
                name: namespace.to_string(),
                location: location.clone(),
            },
            name: Some(name.to_string()),
            raw: raw.to_string(),
        });
    }
    if raw.starts_with("https://") || raw.starts_with("http://") {
        fetch::validate_registry_url(raw)?;
        return Ok(Reference {
            source: Source::Url(raw.to_string()),
            name: None,
            raw: raw.to_string(),
        });
    }
    let looks_like_path = raw.starts_with('.')
        || raw.starts_with('/')
        || raw.contains('/')
        || raw.contains('\\')
        || raw.ends_with(".json");
    if looks_like_path {
        let path = Path::new(raw);
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join(path)
        };
        return Ok(Reference {
            source: Source::Path(absolute),
            name: None,
            raw: raw.to_string(),
        });
    }
    Ok(Reference {
        source: Source::Embedded,
        name: Some(raw.to_string()),
        raw: raw.to_string(),
    })
}

/// Loads indexes and items, caching repeat lookups within one command.
pub(crate) struct Loader<'a> {
    root: &'a Path,
    registries: &'a BTreeMap<String, String>,
    indexes: HashMap<String, Rc<Index>>,
    items: HashMap<String, Rc<RegistryItem>>,
}

impl<'a> Loader<'a> {
    /// Creates a loader for a project root and its configured registries.
    pub(crate) fn new(root: &'a Path, registries: &'a BTreeMap<String, String>) -> Self {
        Self {
            root,
            registries,
            indexes: HashMap::new(),
            items: HashMap::new(),
        }
    }

    /// Loads the item a reference points to, resolving file contents.
    pub(crate) fn load_item(&mut self, reference: &Reference) -> Result<Rc<RegistryItem>, Error> {
        let key = format!("{}::{}", reference.source.display(), reference.raw);
        if let Some(item) = self.items.get(&key) {
            return Ok(item.clone());
        }
        let item = match (&reference.source, &reference.name) {
            (Source::Embedded, Some(name)) => {
                let index = self.load_index(&reference.source)?;
                let entry = find_entry(&index, name)?;
                self.load_index_item(&index, entry)?
            }
            (Source::Namespace { .. }, Some(name)) => {
                let index = self.load_index(&reference.source)?;
                let entry = find_entry(&index, name)?;
                self.load_index_item(&index, entry)?
            }
            (Source::Url(url), None) => {
                let text = fetch::fetch_url(url, fetch::MAX_FETCH_BYTES)?;
                self.parse_item(&text, ItemBase::Url)?
            }
            (Source::Path(path), None) => {
                let text = read_capped(path, MAX_LOCAL_BYTES)?;
                let base = path
                    .parent()
                    .ok_or_else(|| {
                        Error::new(
                            codes::INVALID_ITEM,
                            format!("`{}` has no parent directory", path.display()),
                        )
                    })?
                    .to_path_buf();
                self.parse_item(&text, ItemBase::Dir(base))?
            }
            _ => {
                return Err(Error::new(
                    codes::UNKNOWN_COMPONENT,
                    format!("`{}` does not name a registry item", reference.raw),
                ));
            }
        };
        let item = Rc::new(item);
        self.items.insert(key, item.clone());
        Ok(item)
    }

    /// Loads the index of a source.
    pub(crate) fn load_index(&mut self, source: &Source) -> Result<Rc<Index>, Error> {
        let key = source.display();
        if let Some(index) = self.indexes.get(&key) {
            return Ok(index.clone());
        }
        let index = match source {
            Source::Embedded => Rc::new(Index {
                entries: parse_index(embedded::INDEX_JSON)?,
                base: IndexBase::Embedded,
            }),
            Source::Namespace { location, .. } => {
                if location.starts_with("https://") || location.starts_with("http://") {
                    fetch::validate_registry_url(location)?;
                    let text = fetch::fetch_url(location, fetch::MAX_FETCH_BYTES)?;
                    Rc::new(Index {
                        entries: parse_index(&text)?,
                        base: IndexBase::Url(url_base(location)),
                    })
                } else {
                    let dir = if Path::new(location).is_absolute() {
                        PathBuf::from(location)
                    } else {
                        self.root.join(location)
                    };
                    let index_path = dir.join("index.json");
                    let text = read_capped(&index_path, MAX_LOCAL_BYTES)?;
                    Rc::new(Index {
                        entries: parse_index(&text)?,
                        base: IndexBase::Dir(dir),
                    })
                }
            }
            Source::Url(_) | Source::Path(_) => {
                return Err(Error::new(
                    codes::INVALID_INDEX,
                    "direct URL and path references name items, not indexes",
                ));
            }
        };
        self.indexes.insert(key, index.clone());
        Ok(index)
    }

    /// Loads every configured index for `search`; failures become warnings.
    pub(crate) fn load_all_indexes(&mut self) -> (Vec<(String, Rc<Index>)>, Vec<String>) {
        let mut indexes = Vec::new();
        let mut warnings = Vec::new();
        match self.load_index(&Source::Embedded) {
            Ok(index) => indexes.push(("registry".to_string(), index)),
            Err(error) => warnings.push(format!("embedded registry: {error}")),
        }
        let namespaces: Vec<(String, String)> = self
            .registries
            .iter()
            .map(|(name, location)| (name.clone(), location.clone()))
            .collect();
        for (name, location) in namespaces {
            let source = Source::Namespace {
                name: name.clone(),
                location,
            };
            match self.load_index(&source) {
                Ok(index) => indexes.push((format!("@{name}"), index)),
                Err(error) => warnings.push(format!("@{name}: {error}")),
            }
        }
        (indexes, warnings)
    }

    fn load_index_item(
        &mut self,
        index: &Index,
        entry: &IndexEntry,
    ) -> Result<RegistryItem, Error> {
        let item = match &index.base {
            IndexBase::Embedded => {
                let Some(embedded_item) = embedded::item(&entry.item) else {
                    return Err(Error::new(
                        codes::UNKNOWN_COMPONENT,
                        format!("embedded registry has no item document `{}`", entry.item),
                    ));
                };
                self.parse_item(embedded_item.json, ItemBase::Embedded(embedded_item.files))?
            }
            IndexBase::Dir(dir) => {
                let item_path = dir.join(&entry.item);
                let text = read_capped(&item_path, MAX_LOCAL_BYTES)?;
                let base = item_path.parent().unwrap_or(dir).to_path_buf();
                self.parse_item(&text, ItemBase::Dir(base))?
            }
            IndexBase::Url(base) => {
                let url = format!("{base}{}", entry.item);
                fetch::validate_registry_url(&url)?;
                let text = fetch::fetch_url(&url, fetch::MAX_FETCH_BYTES)?;
                self.parse_item(&text, ItemBase::Url)?
            }
        };
        if item.name != entry.name {
            return Err(Error::new(
                codes::INVALID_ITEM,
                format!(
                    "index entry `{}` points to an item document named `{}`",
                    entry.name, item.name
                ),
            ));
        }
        Ok(item)
    }

    fn parse_item(&self, text: &str, base: ItemBase) -> Result<RegistryItem, Error> {
        let json = Json::parse(text).map_err(|error| {
            Error::new(codes::INVALID_ITEM, format!("invalid item json: {error}"))
        })?;
        let item = validate_item(&json)?;
        let mut files = Vec::new();
        for file in &item.files {
            let content = match &file.content {
                Some(content) => content.clone(),
                None => match &base {
                    ItemBase::Embedded(embedded_files) => embedded_files
                        .iter()
                        .find(|candidate| candidate.path == file.path)
                        .map(|candidate| candidate.content.to_string())
                        .ok_or_else(|| {
                            Error::new(
                                codes::INVALID_ITEM,
                                format!(
                                    "item `{}` file `{}` has no content and is not embedded",
                                    item.name, file.path
                                ),
                            )
                        })?,
                    ItemBase::Dir(dir) => {
                        let relative = paths::validate_relative(&file.path)?;
                        let full = paths::ensure_within_root(dir, &relative)?;
                        read_capped(&full, MAX_FILE_BYTES)?
                    }
                    ItemBase::Url => {
                        return Err(Error::new(
                            codes::INVALID_ITEM,
                            format!(
                                "item `{}` file `{}` has no inline content; URL registries must inline file content",
                                item.name, file.path
                            ),
                        ));
                    }
                },
            };
            if content.len() as u64 > MAX_FILE_BYTES {
                return Err(Error::new(
                    codes::TOO_LARGE,
                    format!(
                        "file `{}` of item `{}` is {} bytes; the limit is {MAX_FILE_BYTES}",
                        file.path,
                        item.name,
                        content.len()
                    ),
                ));
            }
            files.push(ItemFile {
                path: file.path.clone(),
                target: file.target.clone(),
                content,
            });
        }
        Ok(RegistryItem {
            name: item.name,
            kind: item.kind,
            description: item.description,
            version: item.version,
            crates: item.crates,
            features: item.features,
            registry_dependencies: item.registry_dependencies,
            files,
            tokens_light: item.tokens_light,
            tokens_dark: item.tokens_dark,
            categories: item.categories,
        })
    }
}

/// Where file contents of an item are resolved from.
enum ItemBase {
    Embedded(&'static [embedded::EmbeddedFile]),
    Dir(PathBuf),
    Url,
}

pub(crate) struct RawItemFile {
    pub(crate) path: String,
    pub(crate) target: String,
    pub(crate) content: Option<String>,
}

pub(crate) struct RawItem {
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) description: String,
    pub(crate) version: String,
    pub(crate) crates: Vec<CrateDep>,
    pub(crate) features: Vec<String>,
    pub(crate) registry_dependencies: Vec<String>,
    pub(crate) files: Vec<RawItemFile>,
    pub(crate) tokens_light: BTreeMap<String, String>,
    pub(crate) tokens_dark: BTreeMap<String, String>,
    pub(crate) categories: Vec<String>,
}

fn invalid(message: impl Into<String>) -> Error {
    Error::new(codes::INVALID_ITEM, message)
}

fn expect_string<'a>(json: &'a Json, field: &str, context: &str) -> Result<&'a str, Error> {
    json.get(field)
        .and_then(Json::as_str)
        .ok_or_else(|| invalid(format!("{context}: field `{field}` must be a string")))
}

fn optional_string(json: &Json, field: &str, context: &str) -> Result<Option<String>, Error> {
    match json.get(field) {
        None | Some(Json::Null) => Ok(None),
        Some(value) => value
            .as_str()
            .map(|text| Some(text.to_string()))
            .ok_or_else(|| invalid(format!("{context}: field `{field}` must be a string"))),
    }
}

fn string_list(json: &Json, field: &str, context: &str) -> Result<Vec<String>, Error> {
    match json.get(field) {
        None | Some(Json::Null) => Ok(Vec::new()),
        Some(Json::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str().map(str::to_string).ok_or_else(|| {
                    invalid(format!(
                        "{context}: field `{field}` must be an array of strings"
                    ))
                })
            })
            .collect(),
        Some(_) => Err(invalid(format!(
            "{context}: field `{field}` must be an array of strings"
        ))),
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains("..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && name.as_bytes()[0].is_ascii_alphanumeric()
}

/// Whether `raw` is a strict Cargo version requirement: an optional
/// operator (`^`, `~`, `=`, `>`, `>=`, `<`, `<=`), one to three numeric
/// components, and optional `-pre`/`+build` suffixes. Anything else —
/// quotes, whitespace, commas, control characters — is refused so a
/// registry cannot smuggle TOML syntax into Cargo.toml through the version.
fn valid_version_req(raw: &str) -> bool {
    if raw.is_empty() || raw.len() > 64 {
        return false;
    }
    let rest = [">=", "<=", "^", "~", "=", ">", "<"]
        .iter()
        .find_map(|prefix| raw.strip_prefix(prefix))
        .unwrap_or(raw);
    if rest == "*" {
        return true;
    }
    let (core, suffix) = match rest.find(['-', '+']) {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, ""),
    };
    if core.is_empty() {
        return false;
    }
    if !suffix.is_empty()
        && !suffix[1..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
    {
        return false;
    }
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() <= 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether `name` is a valid theme token name: the bare TOML key charset,
/// so the name can be written into theme.toml without quoting and cannot
/// carry line breaks or control characters.
fn valid_token_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// Removes control characters from untrusted registry text before it is
/// rendered to a terminal (escape sequences, NUL, line breaks inside
/// descriptions). JSON output escapes them already; this protects the
/// human-readable text.
pub(crate) fn clean_text(raw: &str) -> String {
    raw.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Validates an item document against the registry-item schema.
pub(crate) fn validate_item(json: &Json) -> Result<RawItem, Error> {
    if json.as_object().is_none() {
        return Err(invalid("registry item must be a json object"));
    }
    let context = "registry item";
    let name = expect_string(json, "name", context)?.to_string();
    if !valid_name(&name) {
        return Err(invalid(format!("invalid item name `{name}`")));
    }
    let context = format!("item `{name}`");
    let kind = expect_string(json, "type", &context)?.to_string();
    if kind != "component" && kind != "block" {
        return Err(invalid(format!(
            "{context}: field `type` must be `component` or `block`"
        )));
    }
    let description = optional_string(json, "description", &context)?.unwrap_or_default();
    let version =
        optional_string(json, "version", &context)?.unwrap_or_else(|| "0.1.0".to_string());
    if version.is_empty()
        || !version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+' | b'_'))
    {
        return Err(invalid(format!("{context}: invalid version `{version}`")));
    }

    let mut crates = Vec::new();
    for raw in string_list(json, "crates", &context)? {
        let (crate_name, version) = match raw.split_once('@') {
            Some((name, version)) => (name, Some(version.to_string())),
            None => (raw.as_str(), None),
        };
        if crate_name.is_empty()
            || !crate_name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(invalid(format!("{context}: invalid crate name `{raw}`")));
        }
        if let Some(version) = &version
            && !valid_version_req(version)
        {
            return Err(invalid(format!(
                "{context}: invalid version requirement `{version}` for crate `{crate_name}`"
            )));
        }
        crates.push(CrateDep {
            name: crate_name.to_string(),
            version,
        });
    }

    let features = string_list(json, "features", &context)?;
    for feature in &features {
        crate::project::validate_feature(feature, &context)?;
    }

    let registry_dependencies = string_list(json, "registry_dependencies", &context)?;
    for dependency in &registry_dependencies {
        if dependency.is_empty() || dependency.chars().any(char::is_whitespace) {
            return Err(invalid(format!(
                "{context}: invalid registry dependency `{dependency}`"
            )));
        }
    }

    let Some(files_json) = json.get("files") else {
        return Err(invalid(format!("{context}: missing field `files`")));
    };
    let Some(files_array) = files_json.as_array() else {
        return Err(invalid(format!(
            "{context}: field `files` must be an array"
        )));
    };
    if files_array.is_empty() {
        return Err(invalid(format!(
            "{context}: field `files` must not be empty"
        )));
    }
    let mut files = Vec::new();
    for file in files_array {
        let file_context = format!("{context} file");
        let path = expect_string(file, "path", &file_context)?.to_string();
        paths::validate_relative(&path).map_err(|_| {
            invalid(format!(
                "{context}: file path `{path}` must be relative without `..`"
            ))
        })?;
        let target = expect_string(file, "target", &file_context)?.to_string();
        if target.is_empty() {
            return Err(invalid(format!("{context}: file target must not be empty")));
        }
        let content = optional_string(file, "content", &file_context)?;
        files.push(RawItemFile {
            path,
            target,
            content,
        });
    }

    let mut tokens_light = BTreeMap::new();
    let mut tokens_dark = BTreeMap::new();
    if let Some(tokens) = json.get("tokens") {
        if tokens.as_object().is_none() {
            return Err(invalid(format!(
                "{context}: field `tokens` must be an object"
            )));
        }
        for (field, target) in [("light", &mut tokens_light), ("dark", &mut tokens_dark)] {
            if let Some(mode) = tokens.get(field) {
                let Some(entries) = mode.as_object() else {
                    return Err(invalid(format!(
                        "{context}: field `tokens.{field}` must be an object"
                    )));
                };
                for (key, value) in entries {
                    let Some(value) = value.as_str() else {
                        return Err(invalid(format!(
                            "{context}: token `{key}` must be a string"
                        )));
                    };
                    if !valid_token_name(key) {
                        return Err(Error::new(
                            codes::INVALID_TOKEN,
                            format!(
                                "{context}: invalid token name `{key}`; use only letters, digits, `-` and `_`"
                            ),
                        ));
                    }
                    target.insert(key.clone(), value.to_string());
                }
            }
        }
    }

    let categories = string_list(json, "categories", &context)?;

    Ok(RawItem {
        name,
        kind,
        description,
        version,
        crates,
        features,
        registry_dependencies,
        files,
        tokens_light,
        tokens_dark,
        categories,
    })
}

/// Parses and validates a registry `index.json` document.
pub(crate) fn parse_index(text: &str) -> Result<Vec<IndexEntry>, Error> {
    let invalid_index = |message: String| Error::new(codes::INVALID_INDEX, message);
    let json =
        Json::parse(text).map_err(|error| invalid_index(format!("invalid index json: {error}")))?;
    if json.as_object().is_none() {
        return Err(invalid_index(
            "registry index must be a json object".to_string(),
        ));
    }
    match json.get("schema").and_then(Json::as_i64) {
        Some(1) => {}
        _ => {
            return Err(invalid_index(
                "registry index needs `\"schema\": 1`".to_string(),
            ));
        }
    }
    let Some(items) = json.get("items").and_then(Json::as_array) else {
        return Err(invalid_index(
            "registry index needs an `items` array".to_string(),
        ));
    };
    let mut entries = Vec::new();
    for item in items {
        let context = "index entry";
        let name = item
            .get("name")
            .and_then(Json::as_str)
            .ok_or_else(|| invalid_index(format!("{context}: missing `name`")))?;
        if !valid_name(name) {
            return Err(invalid_index(format!("{context}: invalid name `{name}`")));
        }
        let kind = item
            .get("type")
            .and_then(Json::as_str)
            .unwrap_or("component")
            .to_string();
        let description = item
            .get("description")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        let version = item
            .get("version")
            .and_then(Json::as_str)
            .unwrap_or("0.1.0")
            .to_string();
        let item_path = item
            .get("item")
            .and_then(Json::as_str)
            .ok_or_else(|| invalid_index(format!("{context} `{name}`: missing `item`")))?;
        paths::validate_relative(item_path).map_err(|_| {
            invalid_index(format!(
                "{context} `{name}`: `item` must be a relative path"
            ))
        })?;
        let categories = match item.get("categories") {
            None | Some(Json::Null) => Vec::new(),
            Some(Json::Array(values)) => values
                .iter()
                .filter_map(|value| value.as_str().map(str::to_string))
                .collect(),
            Some(_) => {
                return Err(invalid_index(format!(
                    "{context} `{name}`: `categories` must be an array"
                )));
            }
        };
        entries.push(IndexEntry {
            name: name.to_string(),
            kind,
            description,
            version,
            categories,
            item: item_path.to_string(),
        });
    }
    Ok(entries)
}

/// Serializes an item as a self-contained registry-item.json document.
///
/// Field order is stable; empty optional fields are omitted. Used by
/// `cargo rui registry build` to inline file contents for hosting.
pub(crate) fn item_to_json(item: &RegistryItem) -> Json {
    let files = item
        .files
        .iter()
        .map(|file| {
            Json::object(vec![
                ("path".to_string(), Json::string(&file.path)),
                ("target".to_string(), Json::string(&file.target)),
                ("content".to_string(), Json::string(&file.content)),
            ])
        })
        .collect();
    let mut fields = vec![
        ("name".to_string(), Json::string(&item.name)),
        ("type".to_string(), Json::string(&item.kind)),
    ];
    if !item.description.is_empty() {
        fields.push(("description".to_string(), Json::string(&item.description)));
    }
    fields.push(("version".to_string(), Json::string(&item.version)));
    if !item.crates.is_empty() {
        fields.push((
            "crates".to_string(),
            Json::array(
                item.crates
                    .iter()
                    .map(|dep| match &dep.version {
                        Some(version) => Json::string(format!("{}@{}", dep.name, version)),
                        None => Json::string(&dep.name),
                    })
                    .collect(),
            ),
        ));
    }
    if !item.features.is_empty() {
        fields.push((
            "features".to_string(),
            Json::array(item.features.iter().map(Json::string).collect()),
        ));
    }
    if !item.registry_dependencies.is_empty() {
        fields.push((
            "registry_dependencies".to_string(),
            Json::array(
                item.registry_dependencies
                    .iter()
                    .map(Json::string)
                    .collect(),
            ),
        ));
    }
    fields.push(("files".to_string(), Json::array(files)));
    if !item.tokens_light.is_empty() || !item.tokens_dark.is_empty() {
        let map = |tokens: &BTreeMap<String, String>| {
            Json::object(
                tokens
                    .iter()
                    .map(|(key, value)| (key.clone(), Json::string(value)))
                    .collect(),
            )
        };
        fields.push((
            "tokens".to_string(),
            Json::object(vec![
                ("light".to_string(), map(&item.tokens_light)),
                ("dark".to_string(), map(&item.tokens_dark)),
            ]),
        ));
    }
    if !item.categories.is_empty() {
        fields.push((
            "categories".to_string(),
            Json::array(item.categories.iter().map(Json::string).collect()),
        ));
    }
    Json::object(fields)
}

fn find_entry<'i>(index: &'i Index, name: &str) -> Result<&'i IndexEntry, Error> {
    index
        .entries
        .iter()
        .find(|entry| entry.name == name)
        .ok_or_else(|| {
            Error::new(
                codes::UNKNOWN_COMPONENT,
                format!("unknown component `{name}`; run `cargo rui search {name}` to look for it"),
            )
        })
}

/// Returns the base URL (everything up to and including the last `/`).
fn url_base(url: &str) -> String {
    match url.rfind('/') {
        Some(index) => url[..=index].to_string(),
        None => url.to_string(),
    }
}

/// Reads a local file as UTF-8 text, capped at `max_bytes`.
pub(crate) fn read_capped(path: &Path, max_bytes: u64) -> Result<String, Error> {
    let metadata = std::fs::metadata(path).map_err(|error| {
        Error::new(
            codes::IO_FAILED,
            format!("cannot read {}: {error}", path.display()),
        )
    })?;
    if metadata.len() > max_bytes {
        return Err(Error::new(
            codes::TOO_LARGE,
            format!(
                "{} is {} bytes; the limit is {max_bytes}",
                path.display(),
                metadata.len()
            ),
        ));
    }
    let bytes = std::fs::read(path).map_err(|error| {
        Error::new(
            codes::IO_FAILED,
            format!("cannot read {}: {error}", path.display()),
        )
    })?;
    if bytes.len() as u64 > max_bytes {
        return Err(Error::new(
            codes::TOO_LARGE,
            format!("{} exceeds the limit of {max_bytes} bytes", path.display()),
        ));
    }
    String::from_utf8(bytes).map_err(|_| {
        Error::new(
            codes::INVALID_ITEM,
            format!("{} is not valid UTF-8", path.display()),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item_json(extra: &str) -> String {
        format!(
            r#"{{"name":"button","type":"component","files":[{{"path":"button.rs","target":"src/ui/button.rs"}}]}}{extra}"#
        )
    }

    #[test]
    fn validates_minimal_item() {
        let json = Json::parse(&item_json("")).expect("json");
        let item = validate_item(&json).expect("valid item");
        assert_eq!(item.name, "button");
        assert_eq!(item.version, "0.1.0");
        assert_eq!(item.files.len(), 1);
    }

    #[test]
    fn rejects_invalid_items() {
        for source in [
            r#"{"type":"component","files":[]}"#,
            r#"{"name":"../evil","type":"component","files":[{"path":"a.rs","target":"a.rs"}]}"#,
            r#"{"name":"x","type":"widget","files":[{"path":"a.rs","target":"a.rs"}]}"#,
            r#"{"name":"x","type":"component","files":[{"path":"../a.rs","target":"a.rs"}]}"#,
            r#"{"name":"x","type":"component","files":[{"path":"a.rs","target":""}]}"#,
            r#"{"name":"x","type":"component","files":[],"crates":["bad name"]}"#,
            // TOML injection through the crate version (review A.1).
            r#"{"name":"x","type":"component","files":[{"path":"a.rs","target":"a.rs"}],"crates":["rui-primitives@0.1\"\nevil = \"1"]}"#,
            r#"{"name":"x","type":"component","files":[{"path":"a.rs","target":"a.rs"}],"crates":["rui-primitives@1, <2"]}"#,
            // Control characters in token names (review A.3).
            r##"{"name":"x","type":"component","files":[{"path":"a.rs","target":"a.rs"}],"tokens":{"light":{"bad\nname":"#fff"}}}"##,
            r##"{"name":"x","type":"component","files":[{"path":"a.rs","target":"a.rs"}],"tokens":{"light":{"":"#fff"}}}"##,
        ] {
            let json = Json::parse(source).expect("json parses");
            assert!(validate_item(&json).is_err(), "accepted {source}");
        }
    }

    #[test]
    fn version_requirements_are_strict() {
        for valid in [
            "0.1",
            "1",
            "1.2.3",
            "^0.1.0",
            "~1.2",
            ">=1.2.3",
            "<2",
            "=1.0.0",
            "*",
            "1.0.0-alpha.1",
            "1.0.0+build.5",
            "0.1.0-rc.1+meta",
        ] {
            assert!(valid_version_req(valid), "rejected valid {valid:?}");
        }
        for invalid in [
            "",
            "0.1\"\nevil = \"1",
            "1, <2",
            "1.2.3.4",
            "abc",
            "1..2",
            "1.2 ",
            " 1.2",
            "1.2\u{0000}",
            "^",
            ">=1.2.3.4",
        ] {
            assert!(!valid_version_req(invalid), "accepted invalid {invalid:?}");
        }
        // Accepted versions round-trip through an item document.
        let json = Json::parse(
            r#"{"name":"x","type":"component","files":[{"path":"a.rs","target":"a.rs"}],"crates":["rui-primitives@^0.1.0"]}"#,
        )
        .expect("json");
        let item = validate_item(&json).expect("valid item");
        assert_eq!(item.crates[0].version.as_deref(), Some("^0.1.0"));
    }

    #[test]
    fn validates_features_against_the_allow_list() {
        let json = Json::parse(
            r#"{"name":"x","type":"component","files":[{"path":"a.rs","target":"a.rs"}],"features":["icons","code"]}"#,
        )
        .expect("json");
        let item = validate_item(&json).expect("allowed features");
        assert_eq!(item.features, ["icons", "code"]);

        let json = Json::parse(
            r#"{"name":"x","type":"component","files":[{"path":"a.rs","target":"a.rs"}],"features":["teleport"]}"#,
        )
        .expect("json");
        let error = match validate_item(&json) {
            Ok(_) => panic!("unknown feature must be refused"),
            Err(error) => error,
        };
        assert_eq!(error.code, codes::DEPENDENCY_REFUSED);

        let json = Json::parse(
            r#"{"name":"x","type":"component","files":[{"path":"a.rs","target":"a.rs"}],"features":"icons"}"#,
        )
        .expect("json");
        assert!(validate_item(&json).is_err());
    }

    #[test]
    fn token_names_use_the_bare_key_charset() {
        assert!(valid_token_name("brand"));
        assert!(valid_token_name("card-foreground"));
        assert!(valid_token_name("color_2"));
        for invalid in ["", "a b", "a.b", "a\nb", "a\u{1b}b", "\"quoted\""] {
            assert!(!valid_token_name(invalid), "accepted {invalid:?}");
        }
    }

    #[test]
    fn clean_text_removes_terminal_escapes() {
        assert_eq!(clean_text("plain text"), "plain text");
        assert_eq!(clean_text("a\u{1b}[31mred\u{1b}[0m"), "a [31mred [0m");
        assert_eq!(clean_text("line\nbreak"), "line break");
        assert!(!clean_text("x\u{0000}y").contains('\u{0000}'));
    }

    #[test]
    fn qualified_reference_names_the_full_source() {
        let registries = BTreeMap::from([(
            "acme".to_string(),
            "https://example.com/index.json".to_string(),
        )]);
        let root = Path::new("/project");
        let embedded = parse_reference(&registries, root, "button").expect("embedded");
        assert_eq!(embedded.qualified(root), "button");
        let namespace = parse_reference(&registries, root, "@acme/card").expect("namespace");
        assert_eq!(namespace.qualified(root), "@acme/card");
        let url = parse_reference(&registries, root, "https://example.com/card.json").expect("url");
        assert_eq!(url.qualified(root), "https://example.com/card.json");
        // A dependency resolved against its parent's source keeps the
        // parent's namespace (review B.8).
        let dependency = Reference {
            source: Source::Namespace {
                name: "acme".to_string(),
                location: "https://example.com/index.json".to_string(),
            },
            name: Some("button".to_string()),
            raw: "button".to_string(),
        };
        assert_eq!(dependency.qualified(root), "@acme/button");
    }

    #[test]
    fn qualified_path_is_project_relative_and_spelling_independent() {
        // Review round 3, point 3: equivalent spellings yield the same
        // project-relative value, and the project root never leaks.
        let registries = BTreeMap::new();
        // An absolute path starts with a drive on Windows.
        let drive = if cfg!(windows) { "C:" } else { "" };
        let root = PathBuf::from(format!("{drive}/project"));
        let root = root.as_path();
        for raw in [
            "./items/card.json".to_string(),
            "items/card.json".to_string(),
            format!("{drive}/project/items/card.json"),
            format!("{drive}/project/./items/card.json"),
            format!("{drive}/project/sub/../items/card.json"),
        ] {
            let reference = parse_reference(&registries, root, &raw).expect("path reference");
            assert_eq!(reference.qualified(root), "./items/card.json", "raw {raw}");
        }
        // A relatively specified reference outside the root keeps a
        // relative form.
        let outside = parse_reference(&registries, root, "../shared/card.json").expect("outside");
        assert_eq!(outside.qualified(root), "../shared/card.json");
        // Only an absolutely specified reference outside the root stays
        // absolute.
        let shared = format!("{drive}/shared/card.json");
        let absolute_outside =
            parse_reference(&registries, root, &shared).expect("absolute outside");
        assert_eq!(absolute_outside.qualified(root).replace('\\', "/"), shared);
    }

    #[test]
    fn parses_index_and_rejects_bad_schema() {
        let index = parse_index(
            r#"{"schema":1,"items":[{"name":"button","item":"items/button.json","categories":["form"]}]}"#,
        )
        .expect("valid index");
        assert_eq!(index.len(), 1);
        assert_eq!(index[0].name, "button");
        assert!(parse_index(r#"{"schema":2,"items":[]}"#).is_err());
        assert!(parse_index(r#"{"items":[]}"#).is_err());
        assert!(parse_index("not json").is_err());
    }

    #[test]
    fn parses_reference_forms() {
        let registries = BTreeMap::from([(
            "acme".to_string(),
            "https://example.com/index.json".to_string(),
        )]);
        let root = Path::new("/project");

        let embedded = parse_reference(&registries, root, "button").expect("embedded");
        assert_eq!(embedded.source, Source::Embedded);
        assert_eq!(embedded.name.as_deref(), Some("button"));

        let namespace = parse_reference(&registries, root, "@acme/card").expect("namespace");
        assert_eq!(
            namespace.source,
            Source::Namespace {
                name: "acme".to_string(),
                location: "https://example.com/index.json".to_string(),
            }
        );
        assert_eq!(namespace.name.as_deref(), Some("card"));

        let url = parse_reference(&registries, root, "https://example.com/card.json").expect("url");
        assert_eq!(
            url.source,
            Source::Url("https://example.com/card.json".to_string())
        );
        assert_eq!(url.name, None);

        let path = parse_reference(&registries, root, "./local/card.json").expect("path");
        assert_eq!(
            path.source,
            Source::Path(PathBuf::from("/project/./local/card.json"))
        );

        assert!(parse_reference(&registries, root, "@unknown/card").is_err());
        assert!(parse_reference(&registries, root, "http://evil.com/x.json").is_err());
    }
}
