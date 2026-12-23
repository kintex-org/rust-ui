//! The rows of a diff view, built and highlighted on a worker thread.

use std::sync::Arc;

use rui::code::{Language, TokenKind};
use rui::code_view::{CodeModel, CodeSpan};

use crate::git::{DiffBody, DiffLine, DiffTarget, FileDiff, LineKind};

/// Longest line shown, in characters; the rest is cut off.
pub(crate) const MAX_COLUMNS: usize = 600;
const TAB_WIDTH: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowKind {
    Hunk,
    Line(LineKind),
}

#[derive(Debug)]
pub(crate) struct Row {
    pub kind: RowKind,
    pub hunk: usize,
    pub old_no: Option<u32>,
    pub new_no: Option<u32>,
    pub text: String,
    pub spans: Vec<CodeSpan>,
}

/// One loaded diff with its display rows.
#[derive(Debug)]
pub(crate) struct DiffDoc {
    pub target: DiffTarget,
    pub diff: FileDiff,
    pub rows: Vec<Arc<Row>>,
    /// Longest row in characters.
    pub columns: usize,
    /// Row index of every hunk header.
    pub hunk_rows: Vec<usize>,
}

impl PartialEq for DiffDoc {
    fn eq(&self, other: &Self) -> bool {
        self.target == other.target && self.diff == other.diff
    }
}

impl DiffDoc {
    pub(crate) fn build(target: DiffTarget, diff: FileDiff) -> Self {
        let language = Language::from_name(&target.file().path.extension());
        let mut rows = Vec::new();
        let mut hunk_rows = Vec::new();
        let mut columns = 0;
        if let DiffBody::Text(hunks) = &diff.body {
            for (index, hunk) in hunks.iter().enumerate() {
                hunk_rows.push(rows.len());
                let header = hunk.header();
                rows.push(Arc::new(Row {
                    kind: RowKind::Hunk,
                    hunk: index,
                    old_no: None,
                    new_no: None,
                    text: header,
                    spans: Vec::new(),
                }));
                let texts: Vec<String> = hunk.lines.iter().map(display).collect();
                // Highlighting reads each version of the hunk as a whole, so
                // constructs spanning lines keep their color.
                let old = highlight(language, &hunk.lines, &texts, LineKind::Removed);
                let new = highlight(language, &hunk.lines, &texts, LineKind::Added);
                let (mut old, mut new) = (old.into_iter(), new.into_iter());
                for (line, text) in hunk.lines.iter().zip(texts) {
                    let spans = match line.kind {
                        LineKind::Removed => old.next(),
                        LineKind::Added => new.next(),
                        LineKind::Context => {
                            old.next();
                            new.next()
                        }
                        LineKind::NoNewline => None,
                    };
                    columns = columns.max(text.chars().count());
                    rows.push(Arc::new(Row {
                        kind: RowKind::Line(line.kind),
                        hunk: index,
                        old_no: line.old_no,
                        new_no: line.new_no,
                        text,
                        spans: colored(spans.unwrap_or_default()),
                    }));
                }
            }
        }
        Self {
            target,
            diff,
            rows,
            columns,
            hunk_rows,
        }
    }
}

/// Keeps the spans that stand out. Every span is a text node of its own, and
/// punctuation in a shade of the text color is not worth that while scrolling.
fn colored(mut spans: Vec<CodeSpan>) -> Vec<CodeSpan> {
    spans.retain(|span| {
        !matches!(
            span.kind,
            TokenKind::Plain | TokenKind::Punctuation | TokenKind::Operator
        )
    });
    spans
}

/// The text of a line as shown: tabs expanded, control characters visible and
/// very long lines cut.
fn display(line: &DiffLine) -> String {
    if line.kind == LineKind::NoNewline {
        return String::from("No newline at end of file");
    }
    let mut text = String::new();
    let mut column = 0;
    for character in String::from_utf8_lossy(line.content()).chars() {
        if column >= MAX_COLUMNS {
            text.push('…');
            break;
        }
        if character == '\t' {
            let width = TAB_WIDTH - column % TAB_WIDTH;
            text.extend(std::iter::repeat_n(' ', width));
            column += width;
        } else {
            text.push(if character.is_control() {
                '·'
            } else {
                character
            });
            column += 1;
        }
    }
    text
}

/// Highlights one side of a hunk and returns the spans of its lines in order.
fn highlight(
    language: Option<Language>,
    lines: &[DiffLine],
    texts: &[String],
    side: LineKind,
) -> Vec<Vec<CodeSpan>> {
    if language.is_none() {
        return Vec::new();
    }
    let mut source = String::new();
    for (line, text) in lines.iter().zip(texts) {
        if line.kind == side || line.kind == LineKind::Context {
            source.push_str(text);
            source.push('\n');
        }
    }
    let mut model = CodeModel::new(language);
    model.set_source(&source);
    model
        .lines()
        .iter()
        .map(|line| line.spans.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::{ChangeKind, FileChange, parse_diff};

    fn doc(name: &str, diff: &str) -> DiffDoc {
        DiffDoc::build(
            DiffTarget::Unstaged(FileChange::new(name, ChangeKind::Modified)),
            parse_diff(diff.as_bytes()),
        )
    }

    #[test]
    fn rows_carry_numbers_and_spans_of_their_own_side() {
        let doc = doc(
            "a.rs",
            "@@ -1,2 +1,2 @@\n fn f() {}\n-let a = 1;\n+let a = \"x\";\n",
        );
        assert_eq!(doc.hunk_rows, [0]);
        assert_eq!(doc.rows.len(), 4);
        assert_eq!((doc.rows[2].old_no, doc.rows[2].new_no), (Some(2), None));
        assert_eq!((doc.rows[3].old_no, doc.rows[3].new_no), (None, Some(2)));
        for row in &doc.rows[1..] {
            assert!(!row.spans.is_empty());
            assert!(
                row.spans
                    .iter()
                    .all(|span| span.range.end <= row.text.len())
            );
        }
        assert_ne!(doc.rows[2].spans, doc.rows[3].spans);
    }

    #[test]
    fn tabs_and_long_lines_are_made_displayable() {
        let long = "x".repeat(MAX_COLUMNS + 50);
        let doc = doc("a.txt", &format!("@@ -0,0 +1,2 @@\n+a\tb\n+{long}\n"));
        assert_eq!(doc.rows[1].text, "a   b");
        assert_eq!(doc.rows[2].text.chars().count(), MAX_COLUMNS + 1);
        assert!(doc.rows[2].spans.is_empty());
    }
}
