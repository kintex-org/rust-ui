//! Checks that relative Markdown links in the guides, skills, and `llms.txt`
//! resolve to existing files.

use std::fs;
use std::path::{Path, PathBuf};

fn collect_markdown(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_markdown(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("md") {
            out.push(path);
        }
    }
}

/// Replaces inline code spans with spaces so backticked link examples are ignored.
fn mask_inline_code(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars().peekable();
    let mut in_code = false;
    while let Some(ch) = chars.next() {
        if ch == '`' {
            let mut run = 1;
            while chars.peek() == Some(&'`') {
                chars.next();
                run += 1;
            }
            in_code = !in_code;
            for _ in 0..run {
                out.push(' ');
            }
        } else if in_code {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out
}

/// Extracts inline Markdown link targets with their 1-based line number.
fn extract_links(text: &str) -> Vec<(usize, String)> {
    let mut links = Vec::new();
    let mut fence: Option<char> = None;
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        let marker = if trimmed.starts_with("```") {
            Some('`')
        } else if trimmed.starts_with("~~~") {
            Some('~')
        } else {
            None
        };
        if let Some(active) = fence {
            if marker == Some(active) {
                fence = None;
            }
            continue;
        }
        if let Some(active) = marker {
            fence = Some(active);
            continue;
        }

        let masked = mask_inline_code(line);
        let bytes = masked.as_bytes();
        let mut cursor = 0;
        while cursor + 1 < bytes.len() {
            if bytes[cursor] != b']' || bytes[cursor + 1] != b'(' {
                cursor += 1;
                continue;
            }
            let start = cursor + 2;
            let mut end = start;
            let mut depth = 1usize;
            while end < bytes.len() {
                match bytes[end] {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                end += 1;
            }
            if end >= bytes.len() {
                break;
            }
            let raw = masked[start..end].trim();
            let target = if let Some(rest) = raw.strip_prefix('<') {
                rest.split('>').next().unwrap_or("").trim().to_string()
            } else {
                raw.split_whitespace().next().unwrap_or("").to_string()
            };
            if !target.is_empty() {
                links.push((index + 1, target));
            }
            cursor = end + 1;
        }
    }
    links
}

fn is_external(target: &str) -> bool {
    target.starts_with('#')
        || target.starts_with("//")
        || target.starts_with("http://")
        || target.starts_with("https://")
        || target.starts_with("mailto:")
        || target.starts_with("tel:")
}

#[test]
fn relative_links_resolve() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let root = root.canonicalize().unwrap_or(root);

    let mut files = Vec::new();
    collect_markdown(&root.join("docs").join("guide"), &mut files);
    collect_markdown(&root.join(".agents").join("skills"), &mut files);
    let llms = root.join("llms.txt");
    assert!(llms.is_file(), "llms.txt is missing");
    files.push(llms.clone());

    let mut failures = Vec::new();
    let mut checked = 0usize;
    for file in &files {
        let Ok(text) = fs::read_to_string(file) else {
            failures.push(format!("cannot read {}", file.display()));
            continue;
        };
        let base = if file == &llms {
            root.as_path()
        } else {
            file.parent().unwrap_or(root.as_path())
        };
        for (line, target) in extract_links(&text) {
            if is_external(&target) {
                continue;
            }
            let path_part = target
                .split('#')
                .next()
                .unwrap_or("")
                .split('?')
                .next()
                .unwrap_or("");
            if path_part.is_empty() {
                continue;
            }
            checked += 1;
            let relative = path_part.strip_prefix('/').unwrap_or(path_part);
            let resolved = if path_part.starts_with('/') {
                root.join(relative)
            } else {
                base.join(relative)
            };
            if !resolved.exists() {
                let shown = file.strip_prefix(&root).unwrap_or(file);
                failures.push(format!(
                    "{}:{}: missing target `{}`",
                    shown.display(),
                    line,
                    target
                ));
            }
        }
    }

    assert!(checked > 0, "no relative links were checked");
    assert!(
        failures.is_empty(),
        "unresolved relative links:\n{}",
        failures.join("\n")
    );
}
