//! Source-file scanning for template and class macro invocations.

use crate::model::FileScan;
use crate::model::{flatten_scan, parse_source};
use crate::types::SyntaxError;

/// Scans one Rust source file for `view!`, `tw!`, and `variants!` calls.
///
/// All invocations are reported, including qualified calls such as
/// `rui::view!`, calls inside components, closures, macro arguments, and
/// nested inside expressions of another `view!` template. Positions use the
/// caller-provided file name and one-based character columns matching
/// `line!()` and `column!()`.
///
/// # Example
///
/// ```
/// use rui_template::scan_file;
/// let scan = scan_file("src/app.rs", "fn app() { let _ = view! { <div /> }; }").expect("scan");
/// assert_eq!(scan.file, "src/app.rs");
/// assert_eq!(scan.macros.len(), 1);
/// ```
pub fn scan_file(file: &str, source: &str) -> Result<FileScan, SyntaxError> {
    let parsed = parse_source(source)?;
    Ok(flatten_scan(file, &parsed))
}
