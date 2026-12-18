//! Command implementations, shared by the binary and the MCP server.
//!
//! Every command takes a [`Context`](crate::Context) and returns a
//! [`CommandOutput`] with a human-readable text, a
//! stable JSON document, and an exit code. Errors carry RUI codes.

mod add;
mod diff;
mod explain;
mod init;
mod registry_build;
mod search;
mod theme;
mod update;

pub use add::add;
pub use diff::diff;
pub use explain::explain;
pub use init::init;
pub use registry_build::registry_build;
pub use search::search;
pub use theme::theme_import;
pub use update::update;

use std::rc::Rc;

use crate::CommandOutput;
use crate::error::{Error, codes};
use crate::json::Json;
use crate::project::{Lock, LockEntry, Project};
use crate::registry::{Loader, Reference, RegistryItem, parse_reference};

/// A lock entry re-resolved against its registry source.
pub(crate) struct LockedItem {
    /// The stored lock entry.
    pub(crate) entry: LockEntry,
    /// The re-parsed reference.
    #[allow(dead_code)]
    pub(crate) reference: Reference,
    /// The current registry item.
    pub(crate) item: Rc<RegistryItem>,
}

/// Loads the current registry version of a locked component.
///
/// The argument is resolved to an item name first (the lock file is keyed by
/// item name, so `diff @test/widget` and `diff widget` both find an item
/// added as `@test/widget`); the lock entry's stored source is then
/// authoritative for where the current version is loaded from. Fails with
/// RUI0008 when the name is not in the lock file.
pub(crate) fn load_locked(
    project: &Project,
    lock: &Lock,
    loader: &mut Loader<'_>,
    name: &str,
) -> Result<LockedItem, Error> {
    let reference = parse_reference(&project.registries, &project.root, name)?;
    let candidate = match &reference.name {
        Some(name) => name.clone(),
        None => loader.load_item(&reference)?.name.clone(),
    };
    let Some(entry) = lock.items.get(&candidate) else {
        return Err(Error::new(
            codes::NOT_MANAGED,
            format!("`{name}` was not added with cargo rui; run `cargo rui add {name}` first"),
        ));
    };
    let source_reference = parse_reference(&project.registries, &project.root, &entry.source)?;
    let item = loader.load_item(&source_reference)?;
    Ok(LockedItem {
        entry: entry.clone(),
        reference: source_reference,
        item,
    })
}

/// Names to operate on: the given ones, or all locked items when empty.
pub(crate) fn target_names(lock: &Lock, names: &[String]) -> Vec<String> {
    if names.is_empty() {
        lock.items.keys().cloned().collect()
    } else {
        names.to_vec()
    }
}

/// Builds a successful command output.
///
/// Exit codes 3 (`diff` found changes) and 4 (`update` had conflicts) are
/// findings, not errors, so `is_error` stays false and output goes to stdout.
pub(crate) fn output(exit_code: u8, text: String, json: Json) -> CommandOutput {
    CommandOutput {
        exit_code,
        text,
        json,
        is_error: false,
        stderr: String::new(),
    }
}

/// Builds a command output that carries non-fatal warnings for stderr.
pub(crate) fn output_with_warnings(
    exit_code: u8,
    text: String,
    json: Json,
    warnings: String,
) -> CommandOutput {
    CommandOutput {
        exit_code,
        text,
        json,
        is_error: false,
        stderr: warnings,
    }
}

/// Wraps a command result document with the common fields.
pub(crate) fn result_json(command: &str, fields: Vec<(String, Json)>) -> Json {
    let mut entries = vec![
        ("ok".to_string(), Json::Bool(true)),
        ("command".to_string(), Json::string(command)),
    ];
    entries.extend(fields);
    Json::object(entries)
}

/// Reads a project file as UTF-8 text with an RUI0001-flavored error.
pub(crate) fn read_project_file(path: &std::path::Path, hint: &str) -> Result<String, Error> {
    std::fs::read_to_string(path).map_err(|error| {
        Error::new(
            crate::error::codes::IO_FAILED,
            format!("cannot read {}: {error}; {hint}", path.display()),
        )
    })
}
