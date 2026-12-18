//! Line-based TOML editing that preserves comments and formatting.
//!
//! The `toml` crate round-trips values but not source text, so the CLI edits
//! TOML files as text: a new key is inserted as one line into an existing
//! table (or a new table is appended), and every other byte — comments,
//! blank lines, key order, quoting — stays untouched.
//!
//! Because registry content is untrusted, every edit is verified with the
//! `toml` parser before it is returned: existing keys are determined from
//! the parsed document (so `[dependencies] # comment`, `[dependencies.rui]`
//! and `rui.workspace = true` all count as present), and the edited text
//! must parse and equal the original document plus exactly the planned key.
//! A edit that would land inside a multi-line string or otherwise corrupt
//! the document fails with RUI0022 and nothing is written.

use crate::error::{Error, codes};

/// Outcome of [`insert_value`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Insert {
    /// The key was not present and a line was added.
    Added,
    /// The key already existed; the text is unchanged.
    AlreadyPresent,
}

/// Renders `value` as a TOML basic string, escaping everything that could
/// break out of the string (quotes, backslashes, control characters).
pub(crate) fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                out.push_str(&format!("\\u{:04X}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Whether `key` can be written as a bare TOML key. Keys outside this set
/// are refused instead of quoted, because quoted keys could smuggle line
/// breaks or other control characters into the document.
fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn invalid_toml(message: impl Into<String>) -> Error {
    Error::new(codes::INVALID_TOML, message)
}

/// Parses `text` as a TOML document; invalid input is refused with RUI0022
/// because editing a broken file could destroy user data.
fn parse(text: &str) -> Result<toml::Value, Error> {
    toml::from_str(text)
        .map_err(|error| invalid_toml(format!("invalid TOML, refusing to edit: {error}")))
}

/// Navigates to the table at `path` (`"color.dark"` → `color` → `dark`).
fn table_at<'a>(root: &'a toml::Value, path: &str) -> Option<&'a toml::Table> {
    let mut value = root;
    for segment in path.split('.') {
        value = value.get(segment)?;
    }
    value.as_table()
}

/// Navigates to the table at `path`, creating missing intermediate tables.
/// Returns `None` when a segment exists but is not a table.
fn table_at_mut<'a>(root: &'a mut toml::Value, path: &str) -> Option<&'a mut toml::Table> {
    let mut value = root;
    for segment in path.split('.') {
        let table = value.as_table_mut()?;
        if !table.contains_key(segment) {
            table.insert(segment.to_string(), toml::Value::Table(toml::Table::new()));
        }
        value = table.get_mut(segment)?;
    }
    value.as_table_mut()
}

/// Lists the keys defined directly in `[table]`, in document order, as
/// determined by the TOML parser. Sub-tables (`[dependencies.rui]`) and
/// dotted keys (`rui.workspace = true`) count as their top-level key.
pub(crate) fn list_keys(text: &str, table: &str) -> Result<Vec<String>, Error> {
    let document = parse(text)?;
    Ok(match table_at(&document, table) {
        Some(table) => table.iter().map(|(key, _)| key.clone()).collect(),
        None => Vec::new(),
    })
}

/// Inserts `key = raw_value` into `[table]`, preserving all other text.
///
/// `raw_value` is the right-hand side exactly as it should appear, for
/// example `"oklch(0 0 0 / 0.5)"` including quotes. When the table is
/// missing it is appended at the end of the file. When the key already
/// exists the text is returned unchanged with [`Insert::AlreadyPresent`].
///
/// The result is verified with the TOML parser: it must be valid and equal
/// the original document plus exactly this key; otherwise RUI0022 is
/// returned and the caller must not write anything. CRLF line endings are
/// preserved.
pub(crate) fn insert_value(
    text: &str,
    table: &str,
    key: &str,
    raw_value: &str,
) -> Result<(String, Insert), Error> {
    if !valid_key(key) {
        return Err(invalid_toml(format!(
            "key `{key}` cannot be written to TOML; use only letters, digits, `-` and `_`"
        )));
    }
    let document = parse(text)?;
    if table_at(&document, table).is_some_and(|existing| existing.contains_key(key)) {
        return Ok((text.to_string(), Insert::AlreadyPresent));
    }
    let expected_value = parse(&format!("value = {raw_value}"))
        .map_err(|_| invalid_toml(format!("value `{raw_value}` is not valid TOML")))?
        .get("value")
        .expect("synthetic document has the value key")
        .clone();

    // Work on normalized LF lines and restore the original line ending.
    let crlf = text.contains("\r\n");
    let normalized = if crlf {
        text.replace("\r\n", "\n")
    } else {
        text.to_string()
    };
    let mut lines: Vec<String> = normalized.split('\n').map(str::to_string).collect();
    let line = format!("{key} = {raw_value}");
    match find_table(&normalized, table) {
        Some((start, end)) => {
            let mut at = end;
            while at > start + 1 && lines[at - 1].trim().is_empty() {
                at -= 1;
            }
            lines.insert(at, line);
        }
        None => {
            if lines.last().is_some_and(|last| !last.is_empty()) {
                lines.push(String::new());
            }
            lines.push(format!("[{table}]"));
            lines.push(line);
            lines.push(String::new());
        }
    }
    let mut updated = lines.join("\n");
    if crlf {
        updated = updated.replace('\n', "\r\n");
    }

    // Verify with the parser: the result must equal the original document
    // plus exactly the planned key, otherwise nothing may be written.
    let mut expected = document;
    let Some(target) = table_at_mut(&mut expected, table) else {
        return Err(invalid_toml(format!(
            "[{table}] is blocked by a value that is not a table; nothing was written"
        )));
    };
    target.insert(key.to_string(), expected_value);
    let parsed_updated = parse(&updated)?;
    if parsed_updated != expected {
        return Err(invalid_toml(format!(
            "editing [{table}] would produce unexpected TOML (the insertion point is ambiguous, e.g. inside a multi-line string); nothing was written"
        )));
    }
    Ok((updated, Insert::Added))
}

/// Finds the line range of `[table]`: the header line index and the index of
/// the next table header (or end of file). A header may carry a trailing
/// comment (`[dependencies] # comment`); array-of-table headers (`[[x]]`)
/// also end the range. Multi-line strings can fool this scan, which is why
/// [`insert_value`] verifies every result with the parser.
fn find_table(text: &str, table: &str) -> Option<(usize, usize)> {
    let lines: Vec<&str> = text.split('\n').collect();
    let start = lines
        .iter()
        .position(|line| header_name(line).as_deref() == Some(table))?;
    let mut end = lines.len();
    for (index, line) in lines.iter().enumerate().skip(start + 1) {
        if header_name(line).is_some() {
            end = index;
            break;
        }
    }
    Some((start, end))
}

/// Returns the table name of a header line (`[color] # note` → `color`,
/// `[[items]]` → `items`), or `None` for any other line.
fn header_name(line: &str) -> Option<String> {
    let trimmed = line.trim();
    let rest = trimmed.strip_prefix('[')?;
    let rest = rest.strip_prefix('[').unwrap_or(rest);
    let end = rest.find(']')?;
    let name = rest[..end].trim();
    let after = rest[end + 1..].trim();
    let after = after.strip_prefix(']').unwrap_or(after).trim();
    if !after.is_empty() && !after.starts_with('#') {
        return None;
    }
    if name.is_empty() {
        return None;
    }
    Some(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# top comment\n\n[color]\n# keeps me\nbackground = \"#fff\"\n\n[color.dark]\nbackground = \"#000\"\n\n[spacing]\nbase = \"4px\"\n";

    #[test]
    fn inserts_into_existing_table_preserving_everything_else() {
        let (updated, outcome) =
            insert_value(SAMPLE, "color", "primary", "\"#123456\"").expect("insert");
        assert_eq!(outcome, Insert::Added);
        assert!(updated.contains("# top comment"));
        assert!(updated.contains("# keeps me"));
        assert!(
            updated.contains("[color]\n# keeps me\nbackground = \"#fff\"\nprimary = \"#123456\"\n")
        );
        assert!(updated.contains("[color.dark]\nbackground = \"#000\""));
        // Everything except the one inserted line is byte-identical.
        let removed = updated.replace("primary = \"#123456\"\n", "");
        assert_eq!(removed, SAMPLE);
    }

    #[test]
    fn appends_missing_table_at_end() {
        let (updated, outcome) =
            insert_value(SAMPLE, "radius", "card", "\"10px\"").expect("insert");
        assert_eq!(outcome, Insert::Added);
        assert!(updated.ends_with("[radius]\ncard = \"10px\"\n"));
        assert!(updated.starts_with("# top comment"));
    }

    #[test]
    fn reports_existing_keys_without_changes() {
        let (updated, outcome) =
            insert_value(SAMPLE, "color", "background", "\"#999\"").expect("insert");
        assert_eq!(outcome, Insert::AlreadyPresent);
        assert_eq!(updated, SAMPLE);
    }

    #[test]
    fn lists_keys_of_tables() {
        // `[color.dark]` nests under `color`, so `dark` counts as a key of
        // `color` — sub-tables count as present, like dotted keys do.
        assert_eq!(
            list_keys(SAMPLE, "color").expect("keys"),
            vec!["background", "dark"]
        );
        assert_eq!(list_keys(SAMPLE, "spacing").expect("keys"), vec!["base"]);
        assert_eq!(
            list_keys(SAMPLE, "color.dark").expect("keys"),
            vec!["background"]
        );
        assert!(list_keys(SAMPLE, "nope").expect("keys").is_empty());
    }

    #[test]
    fn recognizes_header_with_trailing_comment() {
        let text = "[dependencies] # keep this comment\nrui = \"0.1\"\n";
        let (updated, outcome) =
            insert_value(text, "dependencies", "rui-primitives", "\"0.1\"").expect("insert");
        assert_eq!(outcome, Insert::Added);
        // No second [dependencies] table was appended.
        assert_eq!(updated.matches("[dependencies]").count(), 1);
        assert!(updated.contains(
            "[dependencies] # keep this comment\nrui = \"0.1\"\nrui-primitives = \"0.1\"\n"
        ));
        assert!(updated.contains("# keep this comment"));
    }

    #[test]
    fn subtable_and_dotted_key_count_as_existing() {
        let subtable = "[dependencies.rui]\nversion = \"0.1\"\n";
        assert_eq!(
            list_keys(subtable, "dependencies").expect("keys"),
            vec!["rui"]
        );
        let (updated, outcome) =
            insert_value(subtable, "dependencies", "rui", "\"0.1\"").expect("insert");
        assert_eq!(outcome, Insert::AlreadyPresent);
        assert_eq!(updated, subtable);

        let dotted = "[dependencies]\nrui.workspace = true\n";
        assert_eq!(
            list_keys(dotted, "dependencies").expect("keys"),
            vec!["rui"]
        );
        let (updated, outcome) =
            insert_value(dotted, "dependencies", "rui", "\"0.1\"").expect("insert");
        assert_eq!(outcome, Insert::AlreadyPresent);
        assert_eq!(updated, dotted);
    }

    #[test]
    fn refuses_edit_that_would_land_inside_a_multiline_string() {
        let text = "[dependencies]\ndescription = \"\"\"\n[fake]\n\"\"\"\nrui = \"0.1\"\n";
        let result = insert_value(text, "dependencies", "serde", "\"1\"");
        assert!(result.is_err(), "ambiguous insertion must be refused");
        let error = result.expect_err("refused");
        assert_eq!(error.code, codes::INVALID_TOML);
    }

    #[test]
    fn refuses_invalid_original_and_invalid_keys() {
        assert!(insert_value("not = [valid", "color", "x", "\"1\"").is_err());
        for key in ["", "a b", "a\"b", "a\nb", "a.b"] {
            let error = insert_value(SAMPLE, "color", key, "\"1\"").expect_err("bad key");
            assert_eq!(error.code, codes::INVALID_TOML, "key {key:?}");
        }
    }

    #[test]
    fn preserves_crlf_line_endings() {
        let text = "[color]\r\nbackground = \"#fff\"\r\n";
        let (updated, outcome) =
            insert_value(text, "color", "brand", "\"#123456\"").expect("insert");
        assert_eq!(outcome, Insert::Added);
        assert!(
            !updated.replace("\r\n", "").contains('\n'),
            "bare LF leaked into CRLF file: {updated:?}"
        );
        assert!(updated.contains("brand = \"#123456\"\r\n"));
        // The result still parses and round-trips.
        let parsed = parse(&updated).expect("parses");
        assert_eq!(
            table_at(&parsed, "color")
                .and_then(|table| table.get("brand"))
                .and_then(toml::Value::as_str),
            Some("#123456")
        );
    }

    #[test]
    fn quote_escapes_toml_string_breakers() {
        assert_eq!(quote("plain"), "\"plain\"");
        assert_eq!(quote("a\"b\\c\nd"), "\"a\\\"b\\\\c\\nd\"");
        assert_eq!(quote("a\u{0001}b"), "\"a\\u0001b\"");
        // The quoted form parses back to the original value.
        let doc = parse(&format!("k = {}", quote("x\"y\nz"))).expect("parses");
        assert_eq!(doc.get("k").and_then(toml::Value::as_str), Some("x\"y\nz"));
    }
}
