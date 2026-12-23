//! Line-based diff and three-way merge.
//!
//! `diff` renders unified diffs between the stored original and the current
//! registry version; `update` merges original (base), the project file
//! (local), and the new registry version (remote). The merge works on
//! change hunks in base coordinates: non-overlapping hunks apply cleanly,
//! identical changes collapse, and overlapping different changes become
//! conflict markers.

use std::borrow::Cow;
use std::collections::HashMap;

/// One changed region in base coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hunk {
    /// First base line index of the region (0-based, inclusive).
    pub(crate) base_start: usize,
    /// Base line index after the region (exclusive); equal to `base_start`
    /// for pure insertions.
    pub(crate) base_end: usize,
    /// Replacement lines.
    pub(crate) lines: Vec<String>,
}

/// Result of a three-way merge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Merge {
    /// Merged content, with conflict markers where needed.
    pub(crate) text: String,
    /// Number of conflict regions.
    pub(crate) conflicts: usize,
}

/// Maximum cells of the LCS table before falling back to a whole-file hunk.
const MAX_LCS_CELLS: usize = 4_000_000;

/// Splits content into lines; joining with `"\n"` restores the input exactly.
pub(crate) fn split_lines(content: &str) -> Vec<&str> {
    content.split('\n').collect()
}

/// Returns `text` with CRLF line endings normalized to LF.
///
/// Comparing and merging happen on normalized text so a file's line
/// ending style never turns into a whole-file change; writers convert
/// the result back to the local file's line ending.
pub(crate) fn normalize_lf(text: &str) -> Cow<'_, str> {
    if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

/// Computes the changed regions that turn `base` into `new`.
///
/// The common prefix and suffix are stripped first, so the quadratic LCS
/// table only covers the changed middle. A middle above [`MAX_LCS_CELLS`]
/// cells is diffed in linear space ([`large_diff_hunks`]) instead of
/// falling back to one whole-file hunk.
pub(crate) fn diff_hunks(base: &[&str], new: &[&str]) -> Vec<Hunk> {
    if base == new {
        return Vec::new();
    }
    let (prefix, suffix) = common_prefix_suffix(base, new);
    let middle_base = &base[prefix..base.len() - suffix];
    let middle_new = &new[prefix..new.len() - suffix];
    let mut hunks = if middle_base.len().saturating_mul(middle_new.len()) > MAX_LCS_CELLS {
        large_diff_hunks(middle_base, middle_new)
    } else {
        hunks_from_ops(&diff_ops(middle_base, middle_new))
    };
    for hunk in &mut hunks {
        hunk.base_start += prefix;
        hunk.base_end += prefix;
    }
    hunks
}

/// Length of the common prefix and suffix of `base` and `new`; the two
/// regions never overlap.
fn common_prefix_suffix(base: &[&str], new: &[&str]) -> (usize, usize) {
    let mut prefix = 0;
    while prefix < base.len() && prefix < new.len() && base[prefix] == new[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < base.len() - prefix
        && suffix < new.len() - prefix
        && base[base.len() - 1 - suffix] == new[new.len() - 1 - suffix]
    {
        suffix += 1;
    }
    (prefix, suffix)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Op {
    Equal,
    Delete,
    Insert(String),
}

fn diff_ops(base: &[&str], new: &[&str]) -> Vec<Op> {
    let n = base.len();
    let m = new.len();
    let width = m + 1;
    let mut dp = vec![0_u32; (n + 1) * width];
    for i in 1..=n {
        for j in 1..=m {
            dp[i * width + j] = if base[i - 1] == new[j - 1] {
                dp[(i - 1) * width + (j - 1)] + 1
            } else {
                dp[(i - 1) * width + j].max(dp[i * width + (j - 1)])
            };
        }
    }
    let mut ops = Vec::new();
    let (mut i, mut j) = (n, m);
    while i > 0 && j > 0 {
        if base[i - 1] == new[j - 1] {
            ops.push(Op::Equal);
            i -= 1;
            j -= 1;
        } else if dp[i * width + (j - 1)] >= dp[(i - 1) * width + j] {
            ops.push(Op::Insert(new[j - 1].to_string()));
            j -= 1;
        } else {
            ops.push(Op::Delete);
            i -= 1;
        }
    }
    while i > 0 {
        ops.push(Op::Delete);
        i -= 1;
    }
    while j > 0 {
        ops.push(Op::Insert(new[j - 1].to_string()));
        j -= 1;
    }
    ops.reverse();
    ops
}

fn hunks_from_ops(ops: &[Op]) -> Vec<Hunk> {
    let mut hunks = Vec::new();
    let mut base_pos = 0_usize;
    let mut index = 0_usize;
    while index < ops.len() {
        match &ops[index] {
            Op::Equal => {
                base_pos += 1;
                index += 1;
            }
            _ => {
                let start = base_pos;
                let mut lines = Vec::new();
                while index < ops.len() {
                    match &ops[index] {
                        Op::Equal => break,
                        Op::Delete => base_pos += 1,
                        Op::Insert(line) => lines.push(line.clone()),
                    }
                    index += 1;
                }
                hunks.push(Hunk {
                    base_start: start,
                    base_end: base_pos,
                    lines,
                });
            }
        }
    }
    hunks
}

/// Ops turning `base` into `new` with bounded memory: the common prefix
/// and suffix become `Equal` runs, and a middle too large for the LCS
/// table is diffed in linear space.
fn diff_ops_bounded(base: &[&str], new: &[&str]) -> Vec<Op> {
    let (prefix, suffix) = common_prefix_suffix(base, new);
    let middle_base = &base[prefix..base.len() - suffix];
    let middle_new = &new[prefix..new.len() - suffix];
    let mut ops: Vec<Op> = Vec::with_capacity(base.len() + new.len());
    ops.extend(std::iter::repeat_n(Op::Equal, prefix));
    if middle_base.len().saturating_mul(middle_new.len()) > MAX_LCS_CELLS {
        let hunks = large_diff_hunks(middle_base, middle_new);
        ops.extend(ops_from_hunks(middle_base, &hunks));
    } else {
        ops.extend(diff_ops(middle_base, middle_new));
    }
    ops.extend(std::iter::repeat_n(Op::Equal, suffix));
    ops
}

/// Rebuilds the op sequence that applies `hunks` (sorted, in `base`
/// coordinates) to `base`.
fn ops_from_hunks(base: &[&str], hunks: &[Hunk]) -> Vec<Op> {
    let mut ops = Vec::new();
    let mut pos = 0_usize;
    for hunk in hunks {
        ops.extend(std::iter::repeat_n(Op::Equal, hunk.base_start - pos));
        ops.extend(std::iter::repeat_n(
            Op::Delete,
            hunk.base_end - hunk.base_start,
        ));
        ops.extend(hunk.lines.iter().map(|line| Op::Insert(line.clone())));
        pos = hunk.base_end;
    }
    ops.extend(std::iter::repeat_n(Op::Equal, base.len() - pos));
    ops
}

/// Computes hunks for a middle too large for the LCS table, in linear
/// space.
///
/// Lines that occur exactly once in both inputs anchor the diff; the
/// segments between the anchors are processed the same way, and a segment
/// without anchors becomes one replacement hunk. Memory stays O(n + m)
/// where the quadratic table would not fit.
fn large_diff_hunks(base: &[&str], new: &[&str]) -> Vec<Hunk> {
    let mut hunks: Vec<Hunk> = Vec::new();
    // Pending segments as (base start, base end, new start, new end).
    let mut stack: Vec<(usize, usize, usize, usize)> = vec![(0, base.len(), 0, new.len())];
    while let Some((b_start, b_end, n_start, n_end)) = stack.pop() {
        let b = &base[b_start..b_end];
        let n = &new[n_start..n_end];
        if b == n {
            continue;
        }
        if b.is_empty() || n.is_empty() {
            hunks.push(Hunk {
                base_start: b_start,
                base_end: b_end,
                lines: n.iter().map(|line| (*line).to_string()).collect(),
            });
            continue;
        }
        if b.len().saturating_mul(n.len()) <= MAX_LCS_CELLS {
            let mut segment = hunks_from_ops(&diff_ops(b, n));
            for hunk in &mut segment {
                hunk.base_start += b_start;
                hunk.base_end += b_start;
            }
            hunks.append(&mut segment);
            continue;
        }
        // Count line occurrences to find the lines unique in both inputs.
        let mut b_counts: HashMap<&str, usize> = HashMap::new();
        for &line in b {
            *b_counts.entry(line).or_default() += 1;
        }
        let mut n_counts: HashMap<&str, usize> = HashMap::new();
        for &line in n {
            *n_counts.entry(line).or_default() += 1;
        }
        let mut n_positions: HashMap<&str, usize> = HashMap::new();
        for (index, &line) in n.iter().enumerate() {
            n_positions.entry(line).or_insert(index);
        }
        // Anchor candidates in base order as (base index, new index).
        let mut candidates: Vec<(usize, usize)> = Vec::new();
        for (index, &line) in b.iter().enumerate() {
            if b_counts.get(line) == Some(&1) && n_counts.get(line) == Some(&1) {
                candidates.push((index, n_positions[line]));
            }
        }
        // The longest increasing subsequence of the new indices keeps the
        // anchors consistent in both orders.
        let anchors = increasing_subsequence(&candidates);
        if anchors.is_empty() {
            hunks.push(Hunk {
                base_start: b_start,
                base_end: b_end,
                lines: n.iter().map(|line| (*line).to_string()).collect(),
            });
            continue;
        }
        // Queue the segments around the anchors, last first so the stack
        // processes them in file order.
        let mut segments = Vec::with_capacity(anchors.len() + 1);
        let (mut prev_b, mut prev_n) = (b_start, n_start);
        for &(b_index, n_index) in &anchors {
            segments.push((prev_b, b_start + b_index, prev_n, n_start + n_index));
            prev_b = b_start + b_index + 1;
            prev_n = n_start + n_index + 1;
        }
        segments.push((prev_b, b_end, prev_n, n_end));
        stack.extend(segments.into_iter().rev());
    }
    hunks.sort_by_key(|hunk| (hunk.base_start, hunk.base_end));
    hunks
}

/// Returns the longest subsequence of `candidates` whose second components
/// are strictly increasing (patience sorting); the first components are
/// already in increasing order.
fn increasing_subsequence(candidates: &[(usize, usize)]) -> Vec<(usize, usize)> {
    // tails[len - 1] = (smallest tail value, candidate index) of an
    // increasing subsequence of that length.
    let mut tails: Vec<(usize, usize)> = Vec::new();
    let mut prev: Vec<Option<usize>> = vec![None; candidates.len()];
    for (index, &(_, value)) in candidates.iter().enumerate() {
        let pos = tails.partition_point(|&(tail, _)| tail < value);
        if pos > 0 {
            prev[index] = Some(tails[pos - 1].1);
        }
        if pos == tails.len() {
            tails.push((value, index));
        } else {
            tails[pos] = (value, index);
        }
    }
    let mut result = Vec::new();
    let mut current = tails.last().map(|&(_, index)| index);
    while let Some(index) = current {
        result.push(candidates[index]);
        current = prev[index];
    }
    result.reverse();
    result
}

/// Renders a unified diff (context 3) between `base` and `new`.
///
/// Returns an empty string when the inputs are equal. Both inputs are
/// LF-normalized first ([`normalize_lf`]), so CRLF files diff cleanly.
/// Like [`diff_hunks`], the common prefix and suffix are stripped first,
/// and a middle above [`MAX_LCS_CELLS`] cells is diffed in linear space,
/// so a near-limit input cannot allocate hundreds of megabytes.
pub(crate) fn unified_diff(base: &str, new: &str, from_label: &str, to_label: &str) -> String {
    let base = normalize_lf(base);
    let new = normalize_lf(new);
    let base_lines = split_lines(&base);
    let new_lines = split_lines(&new);
    if base_lines == new_lines {
        return String::new();
    }
    let ops = diff_ops_bounded(&base_lines, &new_lines);
    const CONTEXT: usize = 3;

    // Each op produces exactly one output line, so op indices are line
    // indices in the emitted diff body.
    let changes: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter(|(_, op)| **op != Op::Equal)
        .map(|(index, _)| index)
        .collect();
    if changes.is_empty() {
        return String::new();
    }

    let mut groups: Vec<(usize, usize)> = Vec::new();
    let mut start = changes[0];
    let mut last = changes[0];
    for &change in &changes[1..] {
        if change <= last + 2 * CONTEXT + 1 {
            last = change;
        } else {
            groups.push((start, last));
            start = change;
            last = change;
        }
    }
    groups.push((start, last));

    let mut base_index = vec![0_usize; ops.len()];
    let mut new_index = vec![0_usize; ops.len()];
    let (mut b, mut n) = (0_usize, 0_usize);
    for (i, op) in ops.iter().enumerate() {
        base_index[i] = b;
        new_index[i] = n;
        match op {
            Op::Equal => {
                b += 1;
                n += 1;
            }
            Op::Delete => b += 1,
            Op::Insert(_) => n += 1,
        }
    }

    let mut out = String::new();
    out.push_str(&format!("--- {from_label}\n+++ {to_label}\n"));
    for (first_change, last_change) in groups {
        let from = first_change.saturating_sub(CONTEXT);
        let to = (last_change + CONTEXT + 1).min(ops.len());
        let base_start = base_index[from];
        let new_start = new_index[from];
        let mut base_count = 0_usize;
        let mut new_count = 0_usize;
        for op in &ops[from..to] {
            match op {
                Op::Equal => {
                    base_count += 1;
                    new_count += 1;
                }
                Op::Delete => base_count += 1,
                Op::Insert(_) => new_count += 1,
            }
        }
        out.push_str(&format!(
            "@@ -{} +{} @@\n",
            format_range(base_start, base_count),
            format_range(new_start, new_count)
        ));
        for (i, op) in ops.iter().enumerate().take(to).skip(from) {
            match op {
                Op::Equal => out.push_str(&format!(" {}\n", base_lines[base_index[i]])),
                Op::Delete => out.push_str(&format!("-{}\n", base_lines[base_index[i]])),
                Op::Insert(_) => out.push_str(&format!("+{}\n", new_lines[new_index[i]])),
            }
        }
    }
    out
}

fn format_range(start: usize, count: usize) -> String {
    let start = if count == 0 { start } else { start + 1 };
    if count == 1 {
        format!("{start}")
    } else {
        format!("{start},{count}")
    }
}

/// Whether `text` still contains merge conflict markers (`<<<<<<<`,
/// `=======`, `>>>>>>>` at a line start), as written by [`merge3`].
pub(crate) fn has_conflict_markers(text: &str) -> bool {
    text.lines().any(|line| {
        line.starts_with("<<<<<<<") || line.starts_with(">>>>>>>") || line.trim_end() == "======="
    })
}

/// Whether two hunks touch the same base region.
///
/// Insertions exactly at the start or end boundary of another hunk are
/// compatible; insertions strictly inside, or two insertions at the same
/// point, overlap.
fn overlaps(a: &Hunk, b: &Hunk) -> bool {
    let a_insert = a.base_start == a.base_end;
    let b_insert = b.base_start == b.base_end;
    match (a_insert, b_insert) {
        (true, true) => a.base_start == b.base_start,
        (true, false) => b.base_start < a.base_start && a.base_start < b.base_end,
        (false, true) => a.base_start < b.base_start && b.base_start < a.base_end,
        (false, false) => a.base_start < b.base_end && b.base_start < a.base_end,
    }
}

/// Applies `hunks` (sorted, non-overlapping) to `base[from..to]`.
fn apply_region(base: &[&str], from: usize, to: usize, hunks: &[Hunk]) -> Vec<String> {
    let mut out = Vec::new();
    let mut pos = from;
    for hunk in hunks {
        out.extend(
            base[pos..hunk.base_start]
                .iter()
                .map(|line| (*line).to_string()),
        );
        out.extend(hunk.lines.iter().cloned());
        pos = hunk.base_end;
    }
    out.extend(base[pos..to].iter().map(|line| (*line).to_string()));
    out
}

/// Three-way merge of `local` and `remote` against their common `base`.
///
/// All three inputs are LF-normalized first ([`normalize_lf`]), so files
/// with CRLF line endings merge on their content; the returned text uses
/// LF and callers write it back with the local file's line ending. Clean
/// regions from either side are applied; overlapping different changes
/// produce conflict markers framed by `local_label` and `remote_label`,
/// and are counted in the result.
pub(crate) fn merge3(
    base: &str,
    local: &str,
    remote: &str,
    local_label: &str,
    remote_label: &str,
) -> Merge {
    let base = normalize_lf(base);
    let local = normalize_lf(local);
    let remote = normalize_lf(remote);
    if local == remote {
        return Merge {
            text: local.into_owned(),
            conflicts: 0,
        };
    }
    if local == base {
        return Merge {
            text: remote.into_owned(),
            conflicts: 0,
        };
    }
    if remote == base {
        return Merge {
            text: local.into_owned(),
            conflicts: 0,
        };
    }
    let base_lines = split_lines(&base);
    let local_hunks = diff_hunks(&base_lines, &split_lines(&local));
    let remote_hunks = diff_hunks(&base_lines, &split_lines(&remote));

    let mut out: Vec<String> = Vec::new();
    let mut conflicts = 0_usize;
    let mut pos = 0_usize;
    let (mut li, mut ri) = (0_usize, 0_usize);

    while pos < base_lines.len() || li < local_hunks.len() || ri < remote_hunks.len() {
        let lh = local_hunks.get(li);
        let rh = remote_hunks.get(ri);
        match (lh, rh) {
            (None, None) => {
                out.extend(base_lines[pos..].iter().map(|line| (*line).to_string()));
                break;
            }
            (Some(l), None) => {
                out.extend(
                    base_lines[pos..l.base_start]
                        .iter()
                        .map(|line| (*line).to_string()),
                );
                out.extend(l.lines.iter().cloned());
                pos = l.base_end;
                li += 1;
            }
            (None, Some(r)) => {
                out.extend(
                    base_lines[pos..r.base_start]
                        .iter()
                        .map(|line| (*line).to_string()),
                );
                out.extend(r.lines.iter().cloned());
                pos = r.base_end;
                ri += 1;
            }
            (Some(l), Some(r)) => {
                if !overlaps(l, r) {
                    // Apply whichever hunk starts first; insertions at the
                    // same point as another hunk's start go first.
                    let local_first = l.base_start < r.base_start
                        || (l.base_start == r.base_start
                            && l.base_start == l.base_end
                            && r.base_start != r.base_end);
                    let hunk = if local_first { l } else { r };
                    out.extend(
                        base_lines[pos..hunk.base_start]
                            .iter()
                            .map(|line| (*line).to_string()),
                    );
                    out.extend(hunk.lines.iter().cloned());
                    pos = hunk.base_end;
                    if local_first {
                        li += 1;
                    } else {
                        ri += 1;
                    }
                    continue;
                }
                // Conflict region: absorb every hunk overlapping the region.
                let mut region_start = l.base_start.min(r.base_start);
                let mut region_end = l.base_end.max(r.base_end);
                let mut local_region: Vec<Hunk> = Vec::new();
                let mut remote_region: Vec<Hunk> = Vec::new();
                loop {
                    let mut grew = false;
                    while let Some(hunk) = local_hunks.get(li) {
                        let region = Hunk {
                            base_start: region_start,
                            base_end: region_end,
                            lines: Vec::new(),
                        };
                        if !overlaps(hunk, &region) {
                            break;
                        }
                        region_start = region_start.min(hunk.base_start);
                        region_end = region_end.max(hunk.base_end);
                        local_region.push(hunk.clone());
                        li += 1;
                        grew = true;
                    }
                    while let Some(hunk) = remote_hunks.get(ri) {
                        let region = Hunk {
                            base_start: region_start,
                            base_end: region_end,
                            lines: Vec::new(),
                        };
                        if !overlaps(hunk, &region) {
                            break;
                        }
                        region_start = region_start.min(hunk.base_start);
                        region_end = region_end.max(hunk.base_end);
                        remote_region.push(hunk.clone());
                        ri += 1;
                        grew = true;
                    }
                    if !grew {
                        break;
                    }
                }
                out.extend(
                    base_lines[pos..region_start]
                        .iter()
                        .map(|line| (*line).to_string()),
                );
                let local_repl = apply_region(&base_lines, region_start, region_end, &local_region);
                let remote_repl =
                    apply_region(&base_lines, region_start, region_end, &remote_region);
                if local_repl == remote_repl {
                    out.extend(local_repl);
                } else {
                    conflicts += 1;
                    out.push(format!("<<<<<<< {local_label}"));
                    out.extend(local_repl);
                    out.push("=======".to_string());
                    out.extend(remote_repl);
                    out.push(format!(">>>>>>> {remote_label}"));
                }
                pos = region_end;
            }
        }
    }
    Merge {
        text: out.join("\n"),
        conflicts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_and_join_is_identity() {
        for content in ["", "a", "a\n", "a\nb\n", "a\n\nb", "\n"] {
            assert_eq!(split_lines(content).join("\n"), content);
        }
    }

    #[test]
    fn hunks_capture_changes() {
        let base = split_lines("a\nb\nc\n");
        let new = split_lines("a\nx\nc\nd\n");
        let hunks = diff_hunks(&base, &new);
        assert_eq!(
            hunks,
            vec![
                Hunk {
                    base_start: 1,
                    base_end: 2,
                    lines: vec!["x".to_string()],
                },
                Hunk {
                    base_start: 3,
                    base_end: 3,
                    lines: vec!["d".to_string()],
                },
            ]
        );
    }

    #[test]
    fn unified_diff_shows_changes_with_context() {
        let diff = unified_diff("a\nb\nc\n", "a\nx\nc\n", "old", "new");
        assert!(diff.contains("--- old\n+++ new\n"), "{diff}");
        assert!(diff.contains("-b\n+x\n"), "{diff}");
        assert!(diff.contains(" a\n"), "{diff}");
        assert_eq!(unified_diff("same\n", "same\n", "a", "b"), "");
    }

    #[test]
    fn merge_takes_remote_when_local_is_unchanged() {
        let merge = merge3("a\nb\n", "a\nb\n", "a\nremote\n", "local", "registry");
        assert_eq!(merge.text, "a\nremote\n");
        assert_eq!(merge.conflicts, 0);
    }

    #[test]
    fn merge_keeps_local_when_remote_is_unchanged() {
        let merge = merge3("a\nb\n", "a\nlocal\n", "a\nb\n", "local", "registry");
        assert_eq!(merge.text, "a\nlocal\n");
        assert_eq!(merge.conflicts, 0);
    }

    #[test]
    fn merge_combines_disjoint_changes() {
        let merge = merge3(
            "one\ntwo\nthree\nfour\nfive\n",
            "one\nTWO\nthree\nfour\nfive\n",
            "one\ntwo\nthree\nfour\nFIVE\n",
            "local",
            "registry",
        );
        assert_eq!(merge.text, "one\nTWO\nthree\nfour\nFIVE\n");
        assert_eq!(merge.conflicts, 0);
    }

    #[test]
    fn merge_collapses_identical_changes() {
        let merge = merge3("a\nb\n", "a\nx\n", "a\nx\n", "local", "registry");
        assert_eq!(merge.text, "a\nx\n");
        assert_eq!(merge.conflicts, 0);
    }

    #[test]
    fn merge_marks_conflicting_changes() {
        let merge = merge3(
            "a\nb\nc\n",
            "a\nlocal\nc\n",
            "a\nremote\nc\n",
            "local",
            "registry",
        );
        assert_eq!(merge.conflicts, 1);
        assert_eq!(
            merge.text,
            "a\n<<<<<<< local\nlocal\n=======\nremote\n>>>>>>> registry\nc\n"
        );
    }

    #[test]
    fn merge_handles_insertions_at_same_point() {
        let merge = merge3("a\nb\n", "a\nX\nb\n", "a\nY\nb\n", "local", "registry");
        assert_eq!(merge.conflicts, 1);
        assert!(
            merge
                .text
                .contains("<<<<<<< local\nX\n=======\nY\n>>>>>>> registry")
        );
        // Same insertion on both sides is clean.
        let clean = merge3("a\nb\n", "a\nX\nb\n", "a\nX\nb\n", "local", "registry");
        assert_eq!(clean.conflicts, 0);
        assert_eq!(clean.text, "a\nX\nb\n");
    }

    /// Deterministic pseudo-random generator (LCG, fixed seed) so fuzz
    /// failures are reproducible.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) as u32
        }

        fn below(&mut self, limit: u32) -> u32 {
            self.next() % limit.max(1)
        }
    }

    /// Builds a random mutation of `base`: random line replacements,
    /// insertions, and deletions.
    fn mutate(base: &str, rng: &mut Lcg) -> String {
        let mut lines: Vec<String> = split_lines(base)
            .iter()
            .map(|line| (*line).to_string())
            .collect();
        for _ in 0..rng.below(6) {
            match rng.below(3) {
                0 if !lines.is_empty() => {
                    let at = rng.below(lines.len() as u32) as usize;
                    lines[at] = format!("line-{}", rng.below(4));
                }
                1 => {
                    let at = rng.below(lines.len() as u32 + 1) as usize;
                    lines.insert(at, format!("new-{}", rng.below(4)));
                }
                _ if !lines.is_empty() => {
                    let at = rng.below(lines.len() as u32) as usize;
                    lines.remove(at);
                }
                _ => {}
            }
        }
        lines.join("\n")
    }

    #[test]
    fn fuzz_merge_and_diff_never_panic() {
        let mut rng = Lcg(0x1234_5678_9abc_def0);
        for round in 0..3000 {
            let base_lines: Vec<String> = (0..rng.below(10))
                .map(|index| format!("base-{index}-{}", rng.below(3)))
                .collect();
            let mut base = base_lines.join("\n");
            if rng.below(2) == 0 {
                base.push('\n');
            }
            let local = mutate(&base, &mut rng);
            let remote = mutate(&base, &mut rng);
            // Any panic here fails the test: user input must never panic.
            let merged = merge3(&base, &local, &remote, "local", "registry");
            let _ = unified_diff(&base, &local, "a", "b");
            let _ = unified_diff(&local, &remote, "a", "b");
            let _ = diff_hunks(&split_lines(&base), &split_lines(&local));
            // The merge result must be stable when fed back in.
            let _ = merge3(&base, &merged.text, &remote, "local", "registry");
            if round % 500 == 0 {
                // Occasionally exercise the large-input path.
                let big = "x\n".repeat(3000);
                let _ = diff_hunks(&split_lines(&big), &split_lines(&local));
            }
        }
    }

    #[test]
    fn merge_handles_boundary_insertion_next_to_change() {
        // Local changes line 2, remote appends after line 2: compatible.
        let merge = merge3(
            "a\nb\nc\n",
            "a\nB\nc\n",
            "a\nb\nNEW\nc\n",
            "local",
            "registry",
        );
        assert_eq!(merge.conflicts, 0, "{}", merge.text);
        assert_eq!(merge.text, "a\nB\nNEW\nc\n");
    }

    #[test]
    fn unified_diff_caps_the_lcs_table() {
        // 3000 x 3000 lines = 9M cells, above MAX_LCS_CELLS: the diff must
        // fall back to one whole-file hunk instead of allocating the table.
        let base = (0..3000)
            .map(|i| format!("base-{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let new = (0..3000)
            .map(|i| format!("new-{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let diff = unified_diff(&base, &new, "a", "b");
        assert!(diff.contains("@@ -1,3000 +1,3000 @@"), "{diff:.200}");
        assert!(diff.contains("-base-0\n"));
        assert!(diff.contains("+new-2999\n"));

        // Just under the cap a normal contextual diff is produced.
        let small_base = (0..100)
            .map(|i| format!("line-{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let small_new = small_base.replacen("line-50", "changed", 1);
        let diff = unified_diff(&small_base, &small_new, "a", "b");
        assert!(diff.contains("-line-50\n+changed\n"), "{diff}");
        assert!(diff.contains(" line-49\n"), "context missing: {diff}");
    }

    #[test]
    fn crlf_inputs_merge_on_normalized_lines() {
        // A CRLF local file with one edit merges cleanly against an LF
        // base and remote; the result is LF and callers convert it back.
        let merged = merge3(
            "a\nb\nc\n",
            "a\r\nB\r\nc\r\n",
            "a\nb\nC\n",
            "local",
            "registry",
        );
        assert_eq!(merged.conflicts, 0);
        assert_eq!(merged.text, "a\nB\nC\n");

        // Line-ending-only differences are not changes.
        let same = merge3("a\nb\n", "a\r\nb\r\n", "a\nb\n", "local", "registry");
        assert_eq!(same.conflicts, 0);
        assert_eq!(same.text, "a\nb\n");
    }

    #[test]
    fn unified_diff_normalizes_crlf() {
        let diff = unified_diff("a\r\nb\r\n", "a\nx\n", "old", "new");
        assert!(diff.contains("-b\n+x\n"), "{diff}");
        assert!(!diff.contains('\r'), "{diff}");
        assert_eq!(unified_diff("a\r\nb\r\n", "a\nb\n", "old", "new"), "");
    }

    #[test]
    fn conflict_markers_are_detected_in_crlf_text() {
        assert!(has_conflict_markers(
            "a\r\n<<<<<<< local\r\nx\r\n=======\r\ny\r\n>>>>>>> registry\r\nb\r\n"
        ));
    }

    #[test]
    fn large_merge_strips_common_regions_and_stays_clean() {
        // 1900 base lines with 220 local lines added at the top exceed
        // MAX_LCS_CELLS (1900 * 2120 > 4_000_000). The merge must strip the
        // common suffix and diff the rest in linear space instead of
        // falling back to one whole-file hunk, which would conflict with
        // the remote change at the bottom.
        let base_lines: Vec<String> = (0..1900).map(|i| format!("line-{i}")).collect();
        let base = base_lines.join("\n");
        let mut local_lines: Vec<String> = (0..220).map(|i| format!("added-{i}")).collect();
        local_lines.extend(base_lines.iter().cloned());
        let local = local_lines.join("\n");
        let mut remote_lines = base_lines.clone();
        remote_lines[1899] = "line-1899-changed".to_string();
        let remote = remote_lines.join("\n");

        let merged = merge3(&base, &local, &remote, "local", "registry");
        assert_eq!(merged.conflicts, 0);
        let mut expected = local_lines.clone();
        expected[2119] = "line-1899-changed".to_string();
        assert_eq!(merged.text, expected.join("\n"));

        // The unified diff shows the addition, not a whole-file swap.
        let diff = unified_diff(&base, &local, "a", "b");
        assert!(diff.contains("+added-0\n"), "{diff:.200}");
        assert!(!diff.contains("-line-0\n"), "{diff:.200}");
    }

    #[test]
    fn conflict_markers_are_detected() {
        assert!(has_conflict_markers(
            "a\n<<<<<<< local\nx\n=======\ny\n>>>>>>> registry\nb\n"
        ));
        assert!(has_conflict_markers("=======\n"));
        assert!(!has_conflict_markers("a\nb\n"));
        assert!(!has_conflict_markers("a == b\n"));
        assert!(!has_conflict_markers("no markers here\n"));
    }
}
