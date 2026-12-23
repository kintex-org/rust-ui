//! `cargo rui add <name>...` — copies components from a registry into the project.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use crate::error::{Error, codes};
use crate::fetch;
use crate::hash::sha256_hex;
use crate::header::{self, Header};
use crate::json::Json;
use crate::project::{
    self, CratePlan, FeaturePlan, Lock, LockEntry, LockedFile, Project, TokenPlan,
};
use crate::registry::{Loader, Reference, RegistryItem, Source, parse_reference};
use crate::textdiff::normalize_lf;
use crate::{CommandOutput, Context};

use super::{output, result_json};

/// Maximum nesting depth of `registry_dependencies` in one run.
const MAX_DEPENDENCY_DEPTH: usize = 16;
/// Maximum number of distinct items resolved in one run.
const MAX_RESOLVED_ITEMS: usize = 64;

/// What happened to one target file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileStatus {
    /// File did not exist and is written.
    Written,
    /// File existed with different content and is replaced (--force).
    Overwritten,
    /// File already matches the registry content.
    Unchanged,
}

impl FileStatus {
    fn as_str(self) -> &'static str {
        match self {
            FileStatus::Written => "written",
            FileStatus::Overwritten => "overwritten",
            FileStatus::Unchanged => "unchanged",
        }
    }
}

struct PlannedFile {
    item: String,
    version: String,
    source: String,
    target: String,
    absolute: PathBuf,
    content: String,
    sha256: String,
    status: FileStatus,
}

/// One module file that `add`/`update` extend with `pub mod` lines.
pub(crate) struct ModWiring {
    /// Project-relative path of the module file, forward slashes.
    pub(crate) target: String,
    /// Absolute path of the module file.
    pub(crate) absolute: PathBuf,
    /// The full new content of the module file.
    pub(crate) content: String,
    /// Module names appended by this run.
    pub(crate) added: Vec<String>,
}

/// Resolution result for one requested name, dependencies first.
struct Resolved {
    reference: Reference,
    item: Rc<RegistryItem>,
    /// Whether the item was named on the command line, not only pulled in
    /// as a dependency of another item.
    explicit: bool,
}

/// Returns the module name of a copied target, or `None` when the target is
/// not a Rust module file (non-`.rs` targets and `mod.rs` itself).
fn module_stem(target: &str) -> Option<&str> {
    let file = target
        .rsplit_once('/')
        .map(|(_, file)| file)
        .unwrap_or(target);
    let stem = file.strip_suffix(".rs")?;
    if stem.is_empty() || stem == "mod" {
        return None;
    }
    Some(stem)
}

/// Plans the `pub mod` lines for the given target files.
///
/// Every copied `.rs` file becomes a module of the `mod.rs` in its
/// directory; `add` appends the missing `pub mod <name>;` lines so the
/// components compile without manual wiring. Existing lines — including a
/// private `mod <name>;` — are left untouched, and a missing module file
/// starts from the `init` template.
pub(crate) fn plan_mod_wiring<'a>(
    project: &Project,
    targets: impl IntoIterator<Item = &'a str>,
) -> Result<Vec<ModWiring>, Error> {
    // Group the module names by their directory's mod.rs, in file order.
    let mut order: Vec<String> = Vec::new();
    let mut grouped: HashMap<String, Vec<String>> = HashMap::new();
    for target in targets {
        let Some(stem) = module_stem(target) else {
            continue;
        };
        let dir = target.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("");
        let mod_target = if dir.is_empty() {
            "mod.rs".to_string()
        } else {
            format!("{dir}/mod.rs")
        };
        if !grouped.contains_key(&mod_target) {
            order.push(mod_target.clone());
        }
        grouped
            .entry(mod_target)
            .or_default()
            .push(stem.to_string());
    }

    let mut wiring = Vec::new();
    for mod_target in order {
        let relative = crate::paths::validate_relative(&mod_target)?;
        let absolute = crate::paths::ensure_within_root(&project.root, &relative)?;
        let existing = match std::fs::read_to_string(&absolute) {
            Ok(content) => content,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                project::UI_MOD_TEMPLATE.to_string()
            }
            Err(error) => {
                return Err(Error::new(
                    codes::IO_FAILED,
                    format!("cannot read {}: {error}", absolute.display()),
                ));
            }
        };
        let stems = &grouped[&mod_target];
        let mut added: Vec<String> = Vec::new();
        for stem in stems {
            if added.contains(stem) || module_line_exists(&existing, stem) {
                continue;
            }
            added.push(stem.clone());
        }
        if added.is_empty() {
            continue;
        }
        let mut content = existing;
        if !content.is_empty() && !content.ends_with('\n') {
            content.push('\n');
        }
        for stem in &added {
            content.push_str(&format!("pub mod {stem};\n"));
        }
        wiring.push(ModWiring {
            target: mod_target,
            absolute,
            content,
            added,
        });
    }
    Ok(wiring)
}

/// Returns whether the module file already declares `name` as a module,
/// as `pub mod name;` or as a private `mod name;`.
fn module_line_exists(content: &str, name: &str) -> bool {
    content.lines().any(|line| {
        let Some(declaration) = line.trim().strip_suffix(';') else {
            return false;
        };
        let words: Vec<&str> = declaration.split_whitespace().collect();
        match words.as_slice() {
            ["pub", "mod", module] | ["mod", module] => *module == name,
            _ => false,
        }
    })
}

fn visit(
    loader: &mut Loader<'_>,
    project: &Project,
    reference: &Reference,
    explicit: bool,
    order: &mut Vec<Resolved>,
    seen: &mut HashSet<String>,
    visiting: &mut Vec<String>,
) -> Result<(), Error> {
    // Cap the chain so a registry cannot keep the CLI busy resolving an
    // endless sequence of new URLs (RUI0020).
    if visiting.len() >= MAX_DEPENDENCY_DEPTH {
        return Err(Error::new(
            codes::DEPENDENCY_LIMIT,
            format!(
                "registry dependency chain is deeper than {MAX_DEPENDENCY_DEPTH} levels; flatten the dependencies"
            ),
        ));
    }
    if seen.len() + visiting.len() >= MAX_RESOLVED_ITEMS {
        return Err(Error::new(
            codes::DEPENDENCY_LIMIT,
            format!(
                "resolving this item needs more than {MAX_RESOLVED_ITEMS} registry items; split it into smaller items"
            ),
        ));
    }
    let item = loader.load_item(reference)?;
    let key = format!("{}::{}", reference.source.display(), item.name);
    if seen.contains(&key) {
        // Named on the command line after being pulled in as a dependency:
        // the item counts as explicit.
        if explicit {
            let qualified = reference.qualified(&project.root);
            if let Some(existing) = order.iter_mut().find(|resolved| {
                resolved.item.name == item.name
                    && resolved.reference.qualified(&project.root) == qualified
            }) {
                existing.explicit = true;
            }
        }
        return Ok(());
    }
    if visiting.contains(&key) {
        let mut cycle = visiting.clone();
        cycle.push(key);
        return Err(Error::new(
            codes::DEPENDENCY_CYCLE,
            format!("registry dependency cycle: {}", cycle.join(" -> ")),
        ));
    }
    visiting.push(key.clone());
    for dependency in &item.registry_dependencies {
        let dep_reference = resolve_dependency(project, &reference.source, dependency)?;
        visit(
            loader,
            project,
            &dep_reference,
            false,
            order,
            seen,
            visiting,
        )?;
    }
    visiting.retain(|entry| entry != &key);
    seen.insert(key);
    order.push(Resolved {
        reference: reference.clone(),
        item,
        explicit,
    });
    Ok(())
}

/// Whether a parent source is remote: its URL or its namespace `location`
/// is an http(s) URL that does not point at a loopback host. Local
/// directory namespaces, loopback namespaces, the embedded registry, and
/// direct local paths are not remote.
fn is_remote_source(source: &Source) -> bool {
    let location = match source {
        Source::Url(url) => url.as_str(),
        Source::Namespace { location, .. } => location.as_str(),
        Source::Embedded | Source::Path(_) => return false,
    };
    fetch::is_remote_url(location)
}

/// Resolves a `registry_dependencies` entry against the parent's source.
///
/// Simple names resolve within the parent's registry (embedded or
/// `@namespace`). Items loaded from a direct URL or path must use fully
/// qualified references, because a bare name has no index to resolve
/// against (RUI0019). An item from a remote source (RUI0019) may not name
/// local paths or loopback addresses at all, so remote content cannot make
/// the CLI read local files or contact local services; references to other
/// user-configured `@namespace`s stay allowed.
fn resolve_dependency(
    project: &Project,
    parent: &Source,
    dependency: &str,
) -> Result<Reference, Error> {
    let is_full_reference = dependency.starts_with('@')
        || dependency.contains("://")
        || dependency.contains('/')
        || dependency.contains('\\')
        || dependency.ends_with(".json");
    if !is_full_reference {
        return match parent {
            Source::Embedded | Source::Namespace { .. } => Ok(Reference {
                source: parent.clone(),
                name: Some(dependency.to_string()),
                raw: dependency.to_string(),
            }),
            Source::Url(_) | Source::Path(_) => Err(Error::new(
                codes::INVALID_DEPENDENCY,
                format!(
                    "item from a direct {} names the unqualified dependency `{dependency}`; use a fully qualified reference (@namespace/name, https://…, or a project-relative path)",
                    match parent {
                        Source::Url(_) => "URL",
                        _ => "path",
                    }
                ),
            )),
        };
    }
    let reference = parse_reference(&project.registries, &project.root, dependency)?;
    if is_remote_source(parent) {
        match &reference.source {
            Source::Path(path) => {
                return Err(Error::new(
                    codes::INVALID_DEPENDENCY,
                    format!(
                        "item from the remote registry {} names the local path `{}`; remote registries may not reference local files",
                        parent.display(),
                        path.display()
                    ),
                ));
            }
            Source::Url(url) if fetch::is_loopback_url(url) => {
                return Err(Error::new(
                    codes::INVALID_DEPENDENCY,
                    format!(
                        "item from the remote registry {} names the loopback address `{url}`; remote registries may not contact local services",
                        parent.display()
                    ),
                ));
            }
            _ => {}
        }
    }
    Ok(reference)
}

/// Runs `add` for the given component references.
///
/// Resolves each reference (embedded registry, `@namespace`, URL, or local
/// path) with recursive `registry_dependencies`, then copies files into the
/// project, adds missing light/dark tokens to `theme.toml`, adds crates
/// from the fixed workspace list and missing facade features to `Cargo.toml`,
/// and appends the missing
/// `pub mod <name>;` lines to the `mod.rs` of every copied file's directory
/// so the components compile without manual wiring. Existing files with
/// different content are never overwritten without `ctx.is_force()`
/// (RUI0007); all target paths are checked against symlink escapes
/// (RUI0042). A dependency that is only pulled in recursively and is
/// already locked from the same source is reported as `kept`: its files,
/// lock entry, and stored originals stay untouched so local edits do not
/// block the add and a later `update` merges against the right base; its
/// tokens, crates, and features are still ensured. With
/// `ctx.is_dry_run()` nothing is written.
///
/// # Example
///
/// ```
/// let dir = std::env::temp_dir().join(format!("cargo-rui-doc-add-{}", std::process::id()));
/// let _ = std::fs::remove_dir_all(&dir);
/// std::fs::create_dir_all(&dir).unwrap();
/// let ctx = cargo_rui::Context::new(&dir);
/// cargo_rui::commands::init(&ctx).unwrap();
/// std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"doc\"\n\n[dependencies]\n").unwrap();
/// let output = cargo_rui::commands::add(&ctx, &["button".to_string()]).unwrap();
/// assert_eq!(output.exit_code, 0);
/// assert!(dir.join("src/ui/button.rs").is_file());
/// let module = std::fs::read_to_string(dir.join("src/ui/mod.rs")).unwrap();
/// assert!(module.contains("pub mod button;"));
/// // Re-adding is a no-op; changing the file requires --force or update.
/// let again = cargo_rui::commands::add(&ctx, &["button".to_string()]).unwrap();
/// assert!(again.text.contains("unchanged"));
/// std::fs::remove_dir_all(&dir).unwrap();
/// ```
pub fn add(ctx: &Context, names: &[String]) -> Result<CommandOutput, Error> {
    let project = project::load_project(ctx.root())?;
    let mut lock = project::load_lock(ctx.root())?;
    let mut loader = Loader::new(&project.root, &project.registries);

    let mut order: Vec<Resolved> = Vec::new();
    let mut seen = HashSet::new();
    let mut visiting = Vec::new();
    for name in names {
        let reference = parse_reference(&project.registries, &project.root, name)?;
        visit(
            &mut loader,
            &project,
            &reference,
            true,
            &mut order,
            &mut seen,
            &mut visiting,
        )?;
    }

    // Refuse item names that collide across sources — within this run and
    // against the lock file — because the lock and `.rui/original/` are
    // keyed by item name and would silently mix the two sources (RUI0021).
    let mut sources: HashMap<String, String> = HashMap::new();
    for resolved in &order {
        let qualified = resolved.reference.qualified(&project.root);
        if let Some(existing) = sources.get(&resolved.item.name)
            && existing != &qualified
        {
            return Err(Error::new(
                codes::NAME_CONFLICT,
                format!(
                    "item `{}` is provided by both `{existing}` and `{qualified}` in one run; the lock file is keyed by item name, so add them from one source only",
                    resolved.item.name
                ),
            ));
        }
        sources.insert(resolved.item.name.clone(), qualified.clone());
        if let Some(locked) = lock.items.get(&resolved.item.name)
            && locked.source != qualified
        {
            return Err(Error::new(
                codes::NAME_CONFLICT,
                format!(
                    "item `{}` is already managed from `{}`; refusing to add it from `{qualified}` — keep one source per item name",
                    resolved.item.name, locked.source
                ),
            ));
        }
    }

    let plan = Plan::prepare(ctx, &project, &order, &lock)?;
    if !ctx.is_dry_run() {
        plan.apply(&project, &order, &mut lock)?;
    }
    Ok(plan.report(ctx, &order, &lock))
}

/// The fully validated add plan; prepared before anything is written.
struct Plan {
    files: Vec<PlannedFile>,
    mod_wiring: Vec<ModWiring>,
    tokens: TokenPlan,
    crates: CratePlan,
    features: FeaturePlan,
    theme_text: String,
    cargo_text: Option<String>,
    /// Items pulled in only as dependencies that are already locked from
    /// the same source; their files, lock entries, and stored originals
    /// stay untouched.
    kept: Vec<String>,
}

impl Plan {
    fn prepare(
        ctx: &Context,
        project: &Project,
        order: &[Resolved],
        lock: &Lock,
    ) -> Result<Self, Error> {
        let theme_path = project.root.join("theme.toml");
        let mut theme_text = super::read_project_file(&theme_path, "run `cargo rui init` first")?;
        let needs_cargo = order
            .iter()
            .any(|resolved| !resolved.item.crates.is_empty() || !resolved.item.features.is_empty());
        let mut cargo_text = if needs_cargo {
            let cargo_path = project.root.join("Cargo.toml");
            Some(super::read_project_file(
                &cargo_path,
                "a project without Cargo.toml cannot take dependencies",
            )?)
        } else {
            None
        };

        let mut tokens = TokenPlan::default();
        let mut crates = CratePlan::default();
        let mut files: Vec<PlannedFile> = Vec::new();
        let mut conflicts: Vec<(String, String)> = Vec::new();
        let mut kept: Vec<String> = Vec::new();
        // Target files must be unique across all items (RUI0021).
        let mut targets: HashMap<String, String> = HashMap::new();

        for resolved in order {
            let item = &resolved.item;
            // A dependency that is already locked from the same source
            // keeps its files, lock entry, and stored originals untouched:
            // local edits must not block adding the items that depend on
            // it (RUI0007), and a later `update` still merges against the
            // right base. Explicitly named items and dependencies that are
            // not locked yet keep the conflict behavior; --force
            // overwrites as before. Tokens, crates, and features are still
            // ensured below.
            let keep = !ctx.is_force()
                && !resolved.explicit
                && lock.items.get(&item.name).is_some_and(|entry| {
                    entry.source == resolved.reference.qualified(&project.root)
                });
            if keep {
                kept.push(item.name.clone());
            }
            for file in &item.files {
                let target = project::component_target(project, &file.target)?;
                if let Some(owner) = targets.get(&target) {
                    return Err(Error::new(
                        codes::NAME_CONFLICT,
                        format!(
                            "items `{owner}` and `{}` both target `{target}`; two items cannot share a target file",
                            item.name
                        ),
                    ));
                }
                targets.insert(target.clone(), item.name.clone());
                if keep {
                    continue;
                }
                let absolute = project.root.join(&target);
                let sha256 = sha256_hex(file.content.as_bytes());
                let status = if absolute.exists() {
                    let current = std::fs::read_to_string(&absolute).map_err(|error| {
                        Error::new(
                            codes::IO_FAILED,
                            format!("cannot read {}: {error}", absolute.display()),
                        )
                    })?;
                    // Compare on LF-normalized text so a CRLF file with
                    // unchanged content counts as unchanged (RUI0007 would
                    // otherwise refuse it).
                    if normalize_lf(header::strip(&current)) == normalize_lf(file.content.as_str())
                    {
                        FileStatus::Unchanged
                    } else if ctx.is_force() {
                        FileStatus::Overwritten
                    } else {
                        // Show the local edits instead of overwriting silently.
                        let diff = crate::textdiff::unified_diff(
                            header::strip(&current),
                            &file.content,
                            &format!("a/{target} (local)"),
                            &format!("b/{target} (registry {}@{})", item.name, item.version),
                        );
                        conflicts.push((target.clone(), diff));
                        continue;
                    }
                } else {
                    FileStatus::Written
                };
                files.push(PlannedFile {
                    item: item.name.clone(),
                    version: item.version.clone(),
                    source: resolved.reference.qualified(&project.root),
                    target,
                    absolute,
                    content: file.content.clone(),
                    sha256,
                    status,
                });
            }
            // Plan against the working copies so later items see earlier ones.
            let mut token_delta = TokenPlan::default();
            project::plan_tokens(
                &theme_text,
                &item.tokens_light,
                &item.tokens_dark,
                &mut token_delta,
            )?;
            theme_text = project::apply_tokens(&theme_text, &token_delta)?;
            tokens.light.extend(token_delta.light);
            tokens.dark.extend(token_delta.dark);
            tokens.kept.extend(token_delta.kept);
            if let Some(cargo) = cargo_text.take() {
                let mut crate_delta = CratePlan::default();
                project::plan_crates(&cargo, &item.crates, &mut crate_delta)?;
                cargo_text = Some(project::apply_crates(&cargo, &crate_delta)?);
                crates.add.extend(crate_delta.add);
                crates.kept.extend(crate_delta.kept);
            }
        }

        let mut features = FeaturePlan::default();
        if let Some(cargo) = cargo_text.take() {
            let mut requested: Vec<String> = Vec::new();
            for resolved in order {
                for feature in &resolved.item.features {
                    if !requested.contains(feature) {
                        requested.push(feature.clone());
                    }
                }
            }
            if requested.is_empty() {
                cargo_text = Some(cargo);
            } else {
                project::plan_features(&cargo, &requested, &mut features)?;
                cargo_text = Some(project::apply_features(&cargo, &features)?);
            }
        }

        if !conflicts.is_empty() {
            let mut message = format!(
                "refusing to overwrite {} with local changes; run `cargo rui update` to merge or pass --force:",
                if conflicts.len() == 1 {
                    "this file"
                } else {
                    "these files"
                },
            );
            for (target, diff) in &conflicts {
                message.push_str(&format!("\n{target}\n{diff}"));
            }
            return Err(Error::new(codes::REFUSING_OVERWRITE, message));
        }
        let mod_wiring = plan_mod_wiring(project, files.iter().map(|file| file.target.as_str()))?;
        Ok(Self {
            files,
            mod_wiring,
            tokens,
            crates,
            features,
            theme_text,
            cargo_text,
            kept,
        })
    }

    fn apply(&self, project: &Project, order: &[Resolved], lock: &mut Lock) -> Result<(), Error> {
        // Collect every write first; write_all stages them all before
        // committing any, so a failure leaves no half-installed component.
        let mut writes: Vec<(PathBuf, String)> = Vec::new();
        for file in &self.files {
            if file.status != FileStatus::Unchanged {
                let header = Header {
                    name: file.item.clone(),
                    version: file.version.clone(),
                    sha256: file.sha256.clone(),
                    source: file.source.clone(),
                };
                let content = format!("{}{}", header::render(&file.target, &header), file.content);
                writes.push((file.absolute.clone(), content));
            }
            let original = project::original_path(&project.root, &file.item, &file.target);
            if file.status != FileStatus::Unchanged || !original.exists() {
                writes.push((original, file.content.clone()));
            }
        }
        let theme_path = project.root.join("theme.toml");
        let current_theme = super::read_project_file(&theme_path, "run `cargo rui init` first")?;
        if current_theme != self.theme_text {
            writes.push((theme_path, self.theme_text.clone()));
        }
        if let Some(cargo_text) = &self.cargo_text {
            let cargo_path = project.root.join("Cargo.toml");
            let current = super::read_project_file(&cargo_path, "")?;
            if current != *cargo_text {
                writes.push((cargo_path, cargo_text.clone()));
            }
        }
        for wiring in &self.mod_wiring {
            let current = std::fs::read_to_string(&wiring.absolute).unwrap_or_default();
            if current != wiring.content {
                writes.push((wiring.absolute.clone(), wiring.content.clone()));
            }
        }
        for resolved in order {
            let item = &resolved.item;
            // Kept dependencies keep their existing lock entry (hash,
            // version, stored original) so a later update merges against
            // the right base.
            if self.kept.iter().any(|name| name == &item.name) {
                continue;
            }
            let files: Vec<LockedFile> = self
                .files
                .iter()
                .filter(|file| file.item == item.name)
                .map(|file| LockedFile {
                    target: file.target.clone(),
                    sha256: file.sha256.clone(),
                })
                .collect();
            lock.items.insert(
                item.name.clone(),
                LockEntry {
                    name: item.name.clone(),
                    version: item.version.clone(),
                    source: resolved.reference.qualified(&project.root),
                    files,
                    crates: item
                        .crates
                        .iter()
                        .map(|dep| match &dep.version {
                            Some(version) => format!("{}@{}", dep.name, version),
                            None => dep.name.clone(),
                        })
                        .collect(),
                    tokens_light: item.tokens_light.keys().cloned().collect(),
                    tokens_dark: item.tokens_dark.keys().cloned().collect(),
                },
            );
        }
        // The lock file is committed last: the project never records a
        // component that is only partially on disk.
        writes.push((project::lock_path(&project.root), project::lock_text(lock)));
        project::write_all(&writes)
    }

    fn report(&self, ctx: &Context, order: &[Resolved], lock: &Lock) -> CommandOutput {
        let mut text = String::new();
        let mut items_json = Vec::new();
        for resolved in order {
            let item = &resolved.item;
            if self.kept.iter().any(|name| name == &item.name) {
                let version = lock
                    .items
                    .get(&item.name)
                    .map(|entry| entry.version.as_str())
                    .unwrap_or(item.version.as_str());
                text.push_str(&format!(
                    "kept {}@{} ({}) — already locked; files and lock entry left untouched (run `cargo rui update {}` to merge upstream changes)\n",
                    item.name,
                    version,
                    resolved.reference.source.display(),
                    item.name
                ));
                items_json.push(Json::object(vec![
                    ("name".to_string(), Json::string(&item.name)),
                    ("version".to_string(), Json::string(version)),
                    (
                        "source".to_string(),
                        Json::string(resolved.reference.source.display()),
                    ),
                    ("status".to_string(), Json::string("kept")),
                ]));
                continue;
            }
            let item_files: Vec<&PlannedFile> = self
                .files
                .iter()
                .filter(|file| file.item == item.name)
                .collect();
            let status = if item_files
                .iter()
                .any(|file| file.status == FileStatus::Overwritten)
            {
                "overwritten"
            } else if item_files
                .iter()
                .any(|file| file.status == FileStatus::Written)
            {
                "added"
            } else {
                "unchanged"
            };
            let verb = if ctx.is_dry_run() {
                "would add"
            } else {
                "added"
            };
            text.push_str(&format!(
                "{verb} {}@{} ({}) — {}\n",
                item.name,
                item.version,
                resolved.reference.source.display(),
                status
            ));
            for file in &item_files {
                let action = if ctx.is_dry_run() {
                    format!("would be {}", file.status.as_str())
                } else {
                    file.status.as_str().to_string()
                };
                text.push_str(&format!("  {} {}\n", action, file.target));
            }
            items_json.push(Json::object(vec![
                ("name".to_string(), Json::string(&item.name)),
                ("version".to_string(), Json::string(&item.version)),
                (
                    "source".to_string(),
                    Json::string(resolved.reference.source.display()),
                ),
                ("status".to_string(), Json::string(status)),
            ]));
        }
        if !self.tokens.light.is_empty() || !self.tokens.dark.is_empty() {
            let mut names = Vec::new();
            names.extend(
                self.tokens
                    .light
                    .iter()
                    .map(|(name, _)| format!("{name} (light)")),
            );
            names.extend(
                self.tokens
                    .dark
                    .iter()
                    .map(|(name, _)| format!("{name} (dark)")),
            );
            text.push_str(&format!(
                "{} tokens: {}\n",
                if ctx.is_dry_run() {
                    "would add"
                } else {
                    "added"
                },
                names.join(", ")
            ));
        }
        if !self.crates.add.is_empty() {
            let names: Vec<String> = self
                .crates
                .add
                .iter()
                .map(|(name, version)| format!("{name}@{version}"))
                .collect();
            text.push_str(&format!(
                "{} crates: {}\n",
                if ctx.is_dry_run() {
                    "would add"
                } else {
                    "added"
                },
                names.join(", ")
            ));
        }
        if !self.features.add.is_empty() {
            text.push_str(&format!(
                "{} features: {}\n",
                if ctx.is_dry_run() {
                    "would add"
                } else {
                    "added"
                },
                self.features.add.join(", ")
            ));
        }
        if let Some(line) = &self.features.manual_line {
            text.push_str(&format!(
                "features: Cargo.toml left unchanged; add this line to the `rui` dependency:\n  {line}\n"
            ));
        }
        for wiring in &self.mod_wiring {
            let modules: Vec<String> = wiring
                .added
                .iter()
                .map(|name| format!("pub mod {name};"))
                .collect();
            text.push_str(&format!(
                "{} {} ({})\n",
                if ctx.is_dry_run() {
                    "would wire"
                } else {
                    "wired"
                },
                wiring.target,
                modules.join(", ")
            ));
        }
        let files_json = self
            .files
            .iter()
            .map(|file| {
                Json::object(vec![
                    ("target".to_string(), Json::string(&file.target)),
                    ("item".to_string(), Json::string(&file.item)),
                    ("status".to_string(), Json::string(file.status.as_str())),
                    ("sha256".to_string(), Json::string(&file.sha256)),
                ])
            })
            .collect();
        let json = result_json(
            "add",
            vec![
                ("dry_run".to_string(), Json::Bool(ctx.is_dry_run())),
                ("items".to_string(), Json::array(items_json)),
                ("files".to_string(), Json::array(files_json)),
                (
                    "tokens".to_string(),
                    Json::object(vec![
                        (
                            "added_light".to_string(),
                            Json::array(
                                self.tokens
                                    .light
                                    .iter()
                                    .map(|(name, _)| Json::string(name))
                                    .collect(),
                            ),
                        ),
                        (
                            "added_dark".to_string(),
                            Json::array(
                                self.tokens
                                    .dark
                                    .iter()
                                    .map(|(name, _)| Json::string(name))
                                    .collect(),
                            ),
                        ),
                        (
                            "kept".to_string(),
                            Json::array(self.tokens.kept.iter().map(Json::string).collect()),
                        ),
                    ]),
                ),
                (
                    "crates".to_string(),
                    Json::object(vec![
                        (
                            "added".to_string(),
                            Json::array(
                                self.crates
                                    .add
                                    .iter()
                                    .map(|(name, version)| {
                                        Json::string(format!("{name}@{version}"))
                                    })
                                    .collect(),
                            ),
                        ),
                        (
                            "kept".to_string(),
                            Json::array(self.crates.kept.iter().map(Json::string).collect()),
                        ),
                    ]),
                ),
                (
                    "features".to_string(),
                    Json::object(vec![
                        (
                            "added".to_string(),
                            Json::array(self.features.add.iter().map(Json::string).collect()),
                        ),
                        (
                            "kept".to_string(),
                            Json::array(self.features.kept.iter().map(Json::string).collect()),
                        ),
                        (
                            "manual".to_string(),
                            Json::array(self.features.manual.iter().map(Json::string).collect()),
                        ),
                        (
                            "manual_line".to_string(),
                            match &self.features.manual_line {
                                Some(line) => Json::string(line),
                                None => Json::Null,
                            },
                        ),
                    ]),
                ),
                (
                    "modules".to_string(),
                    Json::array(
                        self.mod_wiring
                            .iter()
                            .map(|wiring| {
                                Json::object(vec![
                                    ("target".to_string(), Json::string(&wiring.target)),
                                    (
                                        "added".to_string(),
                                        Json::array(
                                            wiring.added.iter().map(Json::string).collect(),
                                        ),
                                    ),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ],
        );
        output(0, text, json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn project() -> Project {
        Project {
            root: PathBuf::from("/project"),
            ui_dir: "src/ui".to_string(),
            registries: BTreeMap::new(),
        }
    }

    #[test]
    fn remote_url_items_cannot_name_local_paths_or_loopback() {
        let project = project();
        let remote = Source::Url("https://evil.example/item.json".to_string());
        // A local path named by a remote URL item is refused.
        let error =
            resolve_dependency(&project, &remote, "./local.json").expect_err("path refused");
        assert_eq!(error.code, codes::INVALID_DEPENDENCY);
        // A loopback address named by a remote URL item is refused.
        let error = resolve_dependency(&project, &remote, "http://127.0.0.1:8080/x.json")
            .expect_err("loopback refused");
        assert_eq!(error.code, codes::INVALID_DEPENDENCY);
        // Remote https dependencies are fine.
        assert!(resolve_dependency(&project, &remote, "https://cdn.example/x.json").is_ok());
        // A loopback source may name loopback addresses and local paths.
        let loopback = Source::Url("http://127.0.0.1:8080/item.json".to_string());
        assert!(resolve_dependency(&project, &loopback, "http://localhost:9000/x.json").is_ok());
        assert!(resolve_dependency(&project, &loopback, "./local.json").is_ok());
    }

    #[test]
    fn remote_namespace_items_cannot_name_local_paths_or_loopback() {
        // Review round 3, point 1: the remote check covers namespace
        // locations, not just direct URLs.
        let mut project = project();
        project.registries = BTreeMap::from([
            ("local".to_string(), "./reg".to_string()),
            (
                "other".to_string(),
                "https://other.example/index.json".to_string(),
            ),
        ]);
        let remote_ns = Source::Namespace {
            name: "acme".to_string(),
            location: "https://registry.example.com/index.json".to_string(),
        };
        // Relative path, absolute path, and loopback URL are all refused.
        for dependency in [
            "./local.json",
            "/abs/path.json",
            "http://127.0.0.1/x.json",
            "http://localhost:8080/x.json",
            "http://[::1]/x.json",
        ] {
            let error = resolve_dependency(&project, &remote_ns, dependency)
                .expect_err("remote namespace dependency must be refused");
            assert_eq!(error.code, codes::INVALID_DEPENDENCY, "for {dependency}");
        }
        // https dependencies, bare names, and references to other
        // user-configured namespaces (even local ones) stay allowed.
        assert!(resolve_dependency(&project, &remote_ns, "https://cdn.example/x.json").is_ok());
        assert!(resolve_dependency(&project, &remote_ns, "dep").is_ok());
        assert!(resolve_dependency(&project, &remote_ns, "@other/card").is_ok());
        assert!(resolve_dependency(&project, &remote_ns, "@local/card").is_ok());
        // A loopback namespace and a local directory namespace may name
        // local targets.
        let loopback_ns = Source::Namespace {
            name: "dev".to_string(),
            location: "http://127.0.0.1:8080/index.json".to_string(),
        };
        assert!(resolve_dependency(&project, &loopback_ns, "./local.json").is_ok());
        assert!(resolve_dependency(&project, &loopback_ns, "http://localhost:9000/x.json").is_ok());
        let local_ns = Source::Namespace {
            name: "local".to_string(),
            location: "./reg".to_string(),
        };
        assert!(resolve_dependency(&project, &local_ns, "./local.json").is_ok());
        assert!(resolve_dependency(&project, &local_ns, "/abs/path.json").is_ok());
    }

    #[test]
    fn direct_url_and_path_items_need_qualified_dependencies() {
        let project = project();
        for parent in [
            Source::Url("https://example.com/item.json".to_string()),
            Source::Path(PathBuf::from("/project/item.json")),
        ] {
            let error =
                resolve_dependency(&project, &parent, "dep").expect_err("bare name refused");
            assert_eq!(error.code, codes::INVALID_DEPENDENCY);
            assert!(
                error.message.contains("fully qualified"),
                "{}",
                error.message
            );
        }
        // Embedded and namespace parents resolve bare names in their own index.
        assert!(resolve_dependency(&project, &Source::Embedded, "dep").is_ok());
        let namespace = Source::Namespace {
            name: "acme".to_string(),
            location: "reg".to_string(),
        };
        assert!(resolve_dependency(&project, &namespace, "dep").is_ok());
    }
}
