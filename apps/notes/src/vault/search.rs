//! Full-text search over the index and the ranking behind quick open.

use std::cmp::Reverse;
use std::ops::Range;

use super::index::{Index, Note};
use super::path::NotePath;
use super::text::{find_folded, fold};

/// Characters shown before a match in a preview line.
const BEFORE_MATCH: usize = 32;
/// Longest preview line.
const SNIPPET: usize = 120;

/// A note matching a search, with a preview of the first match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hit {
    pub path: NotePath,
    /// Line of the preview, starting at 1; 0 when only the name matches.
    pub line: usize,
    pub snippet: String,
    /// The matched bytes within `snippet`.
    pub highlight: Option<Range<usize>>,
    /// Occurrences of the query words in the note.
    pub count: usize,
}

/// The notes containing every word of `query` in their name or text, best
/// first. Returns at most `limit` hits and the number of matching notes.
pub(crate) fn search(index: &Index, query: &str, limit: usize) -> (Vec<Hit>, usize) {
    let folded = fold(query);
    let words: Vec<&str> = folded.split_whitespace().collect();
    if words.is_empty() {
        return (Vec::new(), 0);
    }
    let mut ranked = Vec::new();
    for note in index.notes.values() {
        let path = fold(note.path.as_str());
        if !words
            .iter()
            .all(|word| note.folded.contains(word) || path.contains(word))
        {
            continue;
        }
        let stem = fold(note.path.stem());
        let in_name = words.iter().filter(|word| stem.contains(**word)).count();
        let count: usize = words
            .iter()
            .map(|word| note.folded.matches(word).count())
            .sum();
        ranked.push((Reverse(in_name), Reverse(count), note.path.clone(), note));
    }
    ranked.sort_by(|left, right| (&left.0, &left.1, &left.2).cmp(&(&right.0, &right.1, &right.2)));
    let total = ranked.len();
    let hits = ranked
        .into_iter()
        .take(limit)
        .map(|(_, Reverse(count), path, note)| preview(path, note, &words, count))
        .collect();
    (hits, total)
}

fn preview(path: NotePath, note: &Note, words: &[&str], count: usize) -> Hit {
    let first = words
        .iter()
        .filter_map(|word| note.folded.find(word).map(|at| (at, *word)));
    if let Some((at, word)) = first.min_by_key(|(at, _)| *at) {
        // Folding keeps line breaks, so the line number is the same in both.
        let number = note.folded[..at].matches('\n').count();
        if let Some(line) = note.text.split('\n').nth(number)
            && let Some(found) = find_folded(line, word)
        {
            let (snippet, highlight) = window(line, found);
            return Hit {
                path,
                line: number + 1,
                snippet,
                highlight: Some(highlight),
                count,
            };
        }
    }
    let snippet = note
        .text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| line.chars().take(SNIPPET).collect())
        .unwrap_or_default();
    Hit {
        path,
        line: 0,
        snippet,
        highlight: None,
        count,
    }
}

/// A short part of `line` around the match, and where the match is in it.
fn window(line: &str, found: Range<usize>) -> (String, Range<usize>) {
    let start = line[..found.start]
        .char_indices()
        .rev()
        .nth(BEFORE_MATCH - 1)
        .map_or(0, |(index, _)| index);
    let start = if start == 0 {
        line.len() - line.trim_start().len()
    } else {
        start
    };
    let start = start.min(found.start);
    let end = line[start..]
        .char_indices()
        .nth(SNIPPET)
        .map_or(line.len(), |(index, _)| start + index)
        .max(found.end);
    let lead = if line[..start].trim().is_empty() {
        ""
    } else {
        "…"
    };
    let tail = if end < line.len() { "…" } else { "" };
    let snippet = format!("{lead}{}{tail}", &line[start..end]);
    let offset = lead.len() + found.start - start;
    let highlight = offset..offset + found.len();
    (snippet, highlight)
}

/// How well `query` matches a path: lower is better, `None` does not match.
fn rank(path: &NotePath, query: &str) -> Option<(u8, usize)> {
    let stem = fold(path.stem());
    let full = fold(path.as_str());
    let tier = if stem == query {
        0
    } else if stem.starts_with(query) {
        1
    } else if stem.contains(query) {
        2
    } else if full.contains(query) {
        3
    } else {
        // Letters in order, as in "mtg" for "Meeting".
        let mut letters = full.chars();
        if !query
            .chars()
            .filter(|c| !c.is_whitespace())
            .all(|wanted| letters.any(|c| c == wanted))
        {
            return None;
        }
        4
    };
    Some((tier, path.as_str().len()))
}

/// Notes for the quick open list. Without a query the recently opened notes
/// come first, then the ones changed last.
pub(crate) fn quick_open(
    index: &Index,
    query: &str,
    recent: &[NotePath],
    limit: usize,
) -> Vec<NotePath> {
    let query = fold(query.trim());
    let age = |path: &NotePath| recent.iter().position(|seen| seen == path);
    if query.is_empty() {
        let mut paths: Vec<&NotePath> = index.notes.keys().collect();
        paths.sort_by_key(|path| {
            (
                age(path).unwrap_or(usize::MAX),
                Reverse(index.notes[*path].stamp.modified),
                (*path).clone(),
            )
        });
        return paths.into_iter().take(limit).cloned().collect();
    }
    let mut ranked: Vec<_> = index
        .notes
        .keys()
        .filter_map(|path| {
            rank(path, &query)
                .map(|(tier, length)| (tier, age(path).unwrap_or(usize::MAX), length, path))
        })
        .collect();
    ranked.sort();
    ranked
        .into_iter()
        .take(limit)
        .map(|(_, _, _, path)| path.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::MemoryFs;

    fn path(text: &str) -> NotePath {
        NotePath::parse(text).expect("valid path")
    }

    fn index() -> Index {
        let fs = MemoryFs::new("Notes")
            .with_file("Meeting notes.md", "Agenda\n\nBudget for Über uns page")
            .with_file("Budget.md", "Numbers\r\nbudget budget")
            .with_file("work/Ideas.md", "nothing here");
        Index::scan(&fs, &Index::default()).unwrap()
    }

    #[test]
    fn matches_every_word_and_shows_the_line() {
        let (hits, total) = search(&index(), "über budget", 10);
        assert_eq!(total, 1);
        assert_eq!(hits[0].path, path("Meeting notes.md"));
        assert_eq!(hits[0].line, 3);
        let highlight = hits[0].highlight.clone().unwrap();
        assert_eq!(&hits[0].snippet[highlight], "Budget");
    }

    #[test]
    fn a_name_match_ranks_first() {
        let (hits, total) = search(&index(), "budget", 1);
        assert_eq!(total, 2);
        assert_eq!(hits[0].path, path("Budget.md"));
    }

    #[test]
    fn long_lines_are_cut_around_the_match() {
        let line = format!("{}needle{}", "a ".repeat(100), " b".repeat(100));
        let (snippet, highlight) = window(&line, 200..206);
        assert_eq!(&snippet[highlight], "needle");
        assert!(snippet.starts_with('…') && snippet.ends_with('…'));
        assert!(snippet.chars().count() <= SNIPPET + 2);
    }

    #[test]
    fn quick_open_ranks_names_then_letters() {
        let index = index();
        assert_eq!(quick_open(&index, "bud", &[], 9), [path("Budget.md")]);
        assert_eq!(
            quick_open(&index, "mtg", &[], 9),
            [path("Meeting notes.md")]
        );
        assert_eq!(quick_open(&index, "work", &[], 9), [path("work/Ideas.md")]);
        let recent = [path("work/Ideas.md")];
        assert_eq!(quick_open(&index, "", &recent, 1), recent);
    }
}
