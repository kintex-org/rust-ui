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

/// Outcome of adding features to a dependency in Cargo.toml.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FeatureChange {
    /// The dependency was editable and the returned text contains the features.
    Updated {
        /// Updated manifest text.
        text: String,
        /// Requested features that were newly added.
        added: Vec<String>,
        /// Requested features that were already present.
        kept: Vec<String>,
    },
    /// Every requested feature was already present; the text is unchanged.
    Unchanged {
        /// Requested features that were already present.
        kept: Vec<String>,
    },
    /// The dependency form cannot be edited safely; the text is unchanged.
    Manual {
        /// Requested features still missing from the dependency.
        missing: Vec<String>,
        /// Requested features that were already present.
        kept: Vec<String>,
        /// Exact Cargo.toml line for the missing features.
        line: String,
    },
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

/// Adds missing feature names to an existing dependency in Cargo.toml while
/// preserving everything else in the file.
///
/// Handles a version string (`rui = "x"`), an inline table
/// (`rui = { git = "…", features = [...] }`) and a dependency sub-table
/// (`[dependencies.rui]`). Requested features already present are kept and
/// never duplicated. When the dependency form cannot be edited safely (for
/// example `workspace = true`, dotted keys, multi-line values, a missing
/// dependency or an ambiguous edit), the text is returned unchanged in
/// [`FeatureChange::Manual`] together with the exact line the user needs.
/// Invalid TOML fails with RUI0022 before any edit is attempted.
pub(crate) fn add_dependency_features(
    text: &str,
    dependency: &str,
    features: &[String],
) -> Result<FeatureChange, Error> {
    if !valid_key(dependency) {
        return Err(invalid_toml(format!(
            "dependency name `{dependency}` cannot be written to TOML; use only letters, digits, `-` and `_`"
        )));
    }
    let original = parse(text)?;
    let mut requested: Vec<String> = Vec::new();
    for feature in features {
        if !requested.contains(feature) {
            requested.push(feature.clone());
        }
    }
    if requested.is_empty() {
        return Ok(FeatureChange::Unchanged { kept: Vec::new() });
    }
    let dependencies = table_at(&original, "dependencies");
    let Some(dep_value) = dependencies.and_then(|table| table.get(dependency)) else {
        let line = manual_line(dependency, None, &requested, false);
        return Ok(FeatureChange::Manual {
            missing: requested,
            kept: Vec::new(),
            line,
        });
    };
    let existing = dependency_features(dependency, dep_value)?;
    let kept: Vec<String> = requested
        .iter()
        .filter(|feature| existing.contains(feature))
        .cloned()
        .collect();
    let missing: Vec<String> = requested
        .iter()
        .filter(|feature| !existing.contains(feature))
        .cloned()
        .collect();
    if missing.is_empty() {
        return Ok(FeatureChange::Unchanged { kept });
    }
    let mut merged = existing;
    merged.extend(missing.iter().cloned());

    let crlf = text.contains("\r\n");
    let normalized = if crlf {
        text.replace("\r\n", "\n")
    } else {
        text.to_string()
    };
    let subtable = find_table(&normalized, &format!("dependencies.{dependency}")).is_some();
    let edited = match dep_value {
        toml::Value::String(_) => {
            edit_string_dependency(&normalized, dependency, &merged, &original, crlf)
        }
        toml::Value::Table(table) if table.contains_key("workspace") => None,
        toml::Value::Table(_) if subtable => {
            edit_subtable_features(&normalized, dependency, &missing, &merged, &original, crlf)
        }
        toml::Value::Table(_) => {
            edit_inline_features(&normalized, dependency, &missing, &merged, &original, crlf)
        }
        _ => {
            return Err(invalid_toml(format!(
                "dependency `{dependency}` in Cargo.toml must be a version string or a table"
            )));
        }
    };
    if let Some(text) = edited {
        return Ok(FeatureChange::Updated {
            text,
            added: missing,
            kept,
        });
    }
    let line = manual_line(dependency, Some(dep_value), &merged, subtable);
    Ok(FeatureChange::Manual {
        missing,
        kept,
        line,
    })
}

fn dependency_features(dependency: &str, value: &toml::Value) -> Result<Vec<String>, Error> {
    let features = match value {
        toml::Value::String(_) => return Ok(Vec::new()),
        toml::Value::Table(table) => table.get("features"),
        _ => {
            return Err(invalid_toml(format!(
                "dependency `{dependency}` in Cargo.toml must be a version string or a table"
            )));
        }
    };
    let Some(features) = features else {
        return Ok(Vec::new());
    };
    let Some(items) = features.as_array() else {
        return Err(invalid_toml(format!(
            "dependency `{dependency}` field `features` must be an array of strings"
        )));
    };
    let mut result = Vec::with_capacity(items.len());
    for item in items {
        let Some(feature) = item.as_str() else {
            return Err(invalid_toml(format!(
                "dependency `{dependency}` field `features` must be an array of strings"
            )));
        };
        result.push(feature.to_string());
    }
    Ok(result)
}

fn feature_value(features: &[String]) -> toml::Value {
    toml::Value::Array(
        features
            .iter()
            .map(|feature| toml::Value::String(feature.clone()))
            .collect(),
    )
}

fn feature_array(features: &[String]) -> String {
    let items: Vec<String> = features.iter().map(|feature| quote(feature)).collect();
    format!("[{}]", items.join(", "))
}

fn expected_with_features(
    original: &toml::Value,
    dependency: &str,
    features: &[String],
) -> toml::Value {
    let mut expected = original.clone();
    if let Some(dependencies) = expected
        .get_mut("dependencies")
        .and_then(toml::Value::as_table_mut)
        && let Some(dep) = dependencies.get_mut(dependency)
    {
        match dep {
            toml::Value::String(version) => {
                let mut table = toml::Table::new();
                table.insert("version".to_string(), toml::Value::String(version.clone()));
                table.insert("features".to_string(), feature_value(features));
                *dep = toml::Value::Table(table);
            }
            toml::Value::Table(table) => {
                table.insert("features".to_string(), feature_value(features));
            }
            _ => {}
        }
    }
    expected
}

fn verify_edit(
    original: &toml::Value,
    dependency: &str,
    features: &[String],
    updated: &str,
    crlf: bool,
) -> Option<String> {
    let mut updated = updated.to_string();
    if crlf {
        updated = updated.replace('\n', "\r\n");
    }
    let expected = expected_with_features(original, dependency, features);
    match parse(&updated) {
        Ok(parsed) if parsed == expected => Some(updated),
        _ => None,
    }
}

fn split_comment(line: &str) -> (&str, &str) {
    let bytes = line.as_bytes();
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    for (index, &byte) in bytes.iter().enumerate() {
        match quote {
            Some(b'"') => {
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'"' {
                    quote = None;
                }
            }
            Some(q) => {
                if byte == q {
                    quote = None;
                }
            }
            None => match byte {
                b'"' | b'\'' => quote = Some(byte),
                b'#' => return (&line[..index], &line[index..]),
                _ => {}
            },
        }
    }
    (line, "")
}

fn matching_delim(text: &str, open: usize, open_ch: u8, close_ch: u8) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.get(open) != Some(&open_ch) {
        return None;
    }
    let mut depth = 0_i32;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    for (index, &byte) in bytes.iter().enumerate().skip(open) {
        match quote {
            Some(b'"') => {
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'"' {
                    quote = None;
                }
            }
            Some(q) => {
                if byte == q {
                    quote = None;
                }
            }
            None => match byte {
                b'"' | b'\'' => quote = Some(byte),
                _ if byte == open_ch => depth += 1,
                _ if byte == close_ch => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(index);
                    }
                }
                _ => {}
            },
        }
    }
    None
}

fn key_assignment(lines: &[&str], start: usize, end: usize, key: &str) -> Option<(usize, bool)> {
    for (index, line) in lines.iter().enumerate().take(end).skip(start + 1) {
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') {
            continue;
        }
        let Some(rest) = trimmed.strip_prefix(key) else {
            continue;
        };
        let rest_trimmed = rest.trim_start();
        if rest_trimmed.starts_with('=') {
            return Some((index, false));
        }
        if rest_trimmed.starts_with('.') {
            return Some((index, true));
        }
    }
    None
}

fn extend_feature_array(inner: &str, missing: &[String]) -> Option<String> {
    let additions: Vec<String> = missing.iter().map(|feature| quote(feature)).collect();
    let additions = additions.join(", ");
    if inner.trim().is_empty() {
        return Some(additions);
    }
    let end = inner.trim_end().len();
    let content = &inner[..end];
    let trailing = &inner[end..];
    let separator = if content.trim_end().ends_with(',') {
        " "
    } else {
        ", "
    };
    Some(format!("{content}{separator}{additions}{trailing}"))
}

fn find_top_level_key(inner: &str, key: &str) -> Option<usize> {
    let bytes = inner.as_bytes();
    let key_bytes = key.as_bytes();
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    let mut braces = 0_i32;
    let mut brackets = 0_i32;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        match quote {
            Some(b'"') => {
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'"' {
                    quote = None;
                }
            }
            Some(q) => {
                if byte == q {
                    quote = None;
                }
            }
            None => match byte {
                b'"' | b'\'' => quote = Some(byte),
                b'{' => braces += 1,
                b'}' => braces -= 1,
                b'[' => brackets += 1,
                b']' => brackets -= 1,
                _ => {}
            },
        }
        if quote.is_none() && braces == 0 && brackets == 0 && bytes[index..].starts_with(key_bytes)
        {
            let before_ok = index == 0 || matches!(bytes[index - 1], b' ' | b'\t' | b',');
            let after = index + key_bytes.len();
            let after_ok = after < bytes.len()
                && (bytes[after] == b'=' || bytes[after] == b' ' || bytes[after] == b'\t');
            if before_ok
                && after_ok
                && inner.is_char_boundary(after)
                && inner[after..].trim_start().starts_with('=')
            {
                return Some(index);
            }
        }
        index += 1;
    }
    None
}

fn edit_string_dependency(
    text: &str,
    dependency: &str,
    features: &[String],
    original: &toml::Value,
    crlf: bool,
) -> Option<String> {
    let lines: Vec<&str> = text.split('\n').collect();
    let (start, end) = find_table(text, "dependencies")?;
    let (index, dotted) = key_assignment(&lines, start, end, dependency)?;
    if dotted {
        return None;
    }
    let line = lines[index];
    let (code, comment) = split_comment(line);
    let equals = code.find('=')?;
    let after = &code[equals + 1..];
    let leading = after.len() - after.trim_start().len();
    let value_start = equals + 1 + leading;
    let value_and_trailing = &code[value_start..];
    let value = value_and_trailing.trim_end();
    let trailing = &value_and_trailing[value.len()..];
    if !value.starts_with('"') && !value.starts_with('\'') {
        return None;
    }
    let replacement = format!(
        "{}{{ version = {value}, features = {} }}{trailing}{comment}",
        &line[..value_start],
        feature_array(features)
    );
    let mut updated: Vec<String> = lines.iter().map(|line| (*line).to_string()).collect();
    updated[index] = replacement;
    verify_edit(original, dependency, features, &updated.join("\n"), crlf)
}

fn edit_inline_features(
    text: &str,
    dependency: &str,
    missing: &[String],
    merged: &[String],
    original: &toml::Value,
    crlf: bool,
) -> Option<String> {
    let lines: Vec<&str> = text.split('\n').collect();
    let (start, end) = find_table(text, "dependencies")?;
    let (index, dotted) = key_assignment(&lines, start, end, dependency)?;
    if dotted {
        return None;
    }
    let line = lines[index];
    let (code, comment) = split_comment(line);
    let equals = code.find('=')?;
    let after = &code[equals + 1..];
    let value_start = equals + 1 + (after.len() - after.trim_start().len());
    let value = code[value_start..].trim_end();
    if !value.starts_with('{') || !value.ends_with('}') {
        return None;
    }
    let open = value_start;
    let close = matching_delim(code, open, b'{', b'}')?;
    if !code[close + 1..].trim().is_empty() {
        return None;
    }
    let inner = &code[open + 1..close];
    let new_inner = if let Some(key_rel) = find_top_level_key(inner, "features") {
        let after_key = &inner[key_rel + "features".len()..];
        let equals_rel = after_key.find('=')?;
        if !after_key[..equals_rel].trim().is_empty() {
            return None;
        }
        let equals_rel = key_rel + "features".len() + equals_rel;
        let after_equals = &inner[equals_rel + 1..];
        let bracket_offset = after_equals.find('[')?;
        if !after_equals[..bracket_offset].trim().is_empty() {
            return None;
        }
        let bracket_rel = equals_rel + 1 + bracket_offset;
        let bracket_close = matching_delim(inner, bracket_rel, b'[', b']')?;
        let array_inner = &inner[bracket_rel + 1..bracket_close];
        let new_array = extend_feature_array(array_inner, missing)?;
        format!(
            "{}{}{}",
            &inner[..bracket_rel + 1],
            new_array,
            &inner[bracket_close..]
        )
    } else {
        let trimmed = inner.trim();
        if trimmed.is_empty() {
            format!(" features = {} ", feature_array(missing))
        } else {
            let content_end = inner.trim_end().len();
            let content = &inner[..content_end];
            let trailing = &inner[content_end..];
            let separator = if content.ends_with(',') { " " } else { ", " };
            format!(
                "{content}{separator}features = {}{trailing}",
                feature_array(missing)
            )
        }
    };
    let new_code = format!("{}{}{}", &code[..open + 1], new_inner, &code[close..]);
    let mut updated: Vec<String> = lines.iter().map(|line| (*line).to_string()).collect();
    updated[index] = format!("{new_code}{comment}");
    verify_edit(original, dependency, merged, &updated.join("\n"), crlf)
}

fn edit_subtable_features(
    text: &str,
    dependency: &str,
    missing: &[String],
    merged: &[String],
    original: &toml::Value,
    crlf: bool,
) -> Option<String> {
    let lines: Vec<&str> = text.split('\n').collect();
    let (start, end) = find_table(text, &format!("dependencies.{dependency}"))?;
    let mut updated: Vec<String> = lines.iter().map(|line| (*line).to_string()).collect();
    if let Some((index, dotted)) = key_assignment(&lines, start, end, "features") {
        if dotted {
            return None;
        }
        let line = lines[index];
        let (code, comment) = split_comment(line);
        let equals = code.find('=')?;
        let after = &code[equals + 1..];
        let bracket_offset = after.find('[')?;
        if !after[..bracket_offset].trim().is_empty() {
            return None;
        }
        let bracket = equals + 1 + bracket_offset;
        let bracket_close = matching_delim(code, bracket, b'[', b']')?;
        if !code[bracket_close + 1..].trim().is_empty() {
            return None;
        }
        let array_inner = &code[bracket + 1..bracket_close];
        let new_array = extend_feature_array(array_inner, missing)?;
        let new_code = format!(
            "{}{}{}",
            &code[..bracket + 1],
            new_array,
            &code[bracket_close..]
        );
        updated[index] = format!("{new_code}{comment}");
    } else {
        let mut at = end;
        while at > start + 1 && updated[at - 1].trim().is_empty() {
            at -= 1;
        }
        updated.insert(at, format!("features = {}", feature_array(missing)));
    }
    verify_edit(original, dependency, merged, &updated.join("\n"), crlf)
}

fn inline_value(value: &toml::Value) -> Option<String> {
    match value {
        toml::Value::String(text) => Some(quote(text)),
        toml::Value::Integer(number) => Some(number.to_string()),
        toml::Value::Float(number) => {
            let text = number.to_string();
            if text.contains('.') || text.contains('e') || text.contains('E') {
                Some(text)
            } else {
                Some(format!("{text}.0"))
            }
        }
        toml::Value::Boolean(flag) => Some(flag.to_string()),
        toml::Value::Datetime(datetime) => Some(datetime.to_string()),
        toml::Value::Array(items) => {
            let rendered: Option<Vec<String>> = items.iter().map(inline_value).collect();
            rendered.map(|items| format!("[{}]", items.join(", ")))
        }
        toml::Value::Table(table) => {
            let mut fields = Vec::new();
            for (key, value) in table {
                let rendered = inline_value(value)?;
                let key_text = if valid_key(key) {
                    key.clone()
                } else {
                    quote(key)
                };
                fields.push(format!("{key_text} = {rendered}"));
            }
            Some(format!("{{ {} }}", fields.join(", ")))
        }
    }
}

fn manual_line(
    dependency: &str,
    value: Option<&toml::Value>,
    features: &[String],
    subtable: bool,
) -> String {
    if subtable {
        return format!("features = {}", feature_array(features));
    }
    match value {
        Some(toml::Value::String(version)) => format!(
            "{dependency} = {{ version = {}, features = {} }}",
            quote(version),
            feature_array(features)
        ),
        Some(toml::Value::Table(table)) => {
            let mut fields = Vec::new();
            for (key, value) in table {
                if key == "features" {
                    continue;
                }
                if let Some(rendered) = inline_value(value) {
                    let key_text = if valid_key(key) {
                        key.clone()
                    } else {
                        quote(key)
                    };
                    fields.push(format!("{key_text} = {rendered}"));
                }
            }
            fields.push(format!("features = {}", feature_array(features)));
            format!("{dependency} = {{ {} }}", fields.join(", "))
        }
        _ => format!("features = {}", feature_array(features)),
    }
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
    fn adds_dependency_features_in_every_editable_form() {
        let features = vec!["icons".to_string()];

        let text = "[dependencies]\nrui = \"0.1\" # note\n";
        let changed = add_dependency_features(text, "rui", &features).expect("edit");
        match changed {
            FeatureChange::Updated { text, added, kept } => {
                assert_eq!(
                    text,
                    "[dependencies]\nrui = { version = \"0.1\", features = [\"icons\"] } # note\n"
                );
                assert_eq!(added, ["icons"]);
                assert!(kept.is_empty());
            }
            other => panic!("expected an edit, got {other:?}"),
        }

        let text =
            "[dependencies]\nrui = {git = \"https://example.com\",features = [\"inspect\"]}\n";
        let changed = add_dependency_features(text, "rui", &features).expect("edit");
        match changed {
            FeatureChange::Updated { text, .. } => assert_eq!(
                text,
                "[dependencies]\nrui = {git = \"https://example.com\",features = [\"inspect\", \"icons\"]}\n"
            ),
            other => panic!("expected an edit, got {other:?}"),
        }

        let text = "[dependencies.rui]\ngit = \"https://example.com\"\n";
        let changed = add_dependency_features(text, "rui", &features).expect("edit");
        match changed {
            FeatureChange::Updated { text, .. } => assert_eq!(
                text,
                "[dependencies.rui]\ngit = \"https://example.com\"\nfeatures = [\"icons\"]\n"
            ),
            other => panic!("expected an edit, got {other:?}"),
        }

        let text = "[dependencies]\r\nrui = { git = \"x\", features = [\"inspect\"] }\r\n";
        let changed = add_dependency_features(text, "rui", &features).expect("edit");
        match changed {
            FeatureChange::Updated { text, .. } => {
                assert!(!text.replace("\r\n", "").contains('\n'));
                assert!(text.contains("features = [\"inspect\", \"icons\"]"));
            }
            other => panic!("expected an edit, got {other:?}"),
        }

        let text = "[dependencies]\nrui = { workspace = true }\n";
        let changed = add_dependency_features(text, "rui", &features).expect("manual");
        match changed {
            FeatureChange::Manual { missing, line, .. } => {
                assert_eq!(missing, ["icons"]);
                assert_eq!(line, "rui = { workspace = true, features = [\"icons\"] }");
            }
            other => panic!("expected manual guidance, got {other:?}"),
        }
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
