//! Line-based diff and three-way merge.
//!
//! `diff` renders unified diffs between the stored original and the current
//! registry version; `update` merges original (base), the project file
//! (local), and the new registry version (remote). The merge works on
//! change hunks in base coordinates: non-overlapping hunks apply cleanly,
//! identical changes collapse, and overlapping different changes become
//! conflict markers.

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

/// Computes the changed regions that turn `base` into `new`.
pub(crate) fn diff_hunks(base: &[&str], new: &[&str]) -> Vec<Hunk> {
    if base == new {
        return Vec::new();
    }
    if base.len().saturating_mul(new.len()) > MAX_LCS_CELLS {
        return vec![Hunk {
            base_start: 0,
            base_end: base.len(),
            lines: new.iter().map(|line| (*line).to_string()).collect(),
        }];
    }
    let ops = diff_ops(base, new);
    hunks_from_ops(&ops)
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

/// Renders a unified diff (context 3) between `base` and `new`.
///
/// Returns an empty string when the inputs are equal. Like [`diff_hunks`],
/// the LCS table is capped at [`MAX_LCS_CELLS`] cells (overflow-safe); above
/// the cap a single whole-file hunk is rendered instead of computing a
/// line-level diff, so a near-limit input cannot allocate hundreds of
/// megabytes.
pub(crate) fn unified_diff(base: &str, new: &str, from_label: &str, to_label: &str) -> String {
    let base_lines = split_lines(base);
    let new_lines = split_lines(new);
    if base_lines == new_lines {
        return String::new();
    }
    if base_lines.len().saturating_mul(new_lines.len()) > MAX_LCS_CELLS {
        return whole_file_diff(&base_lines, &new_lines, from_label, to_label);
    }
    let ops = diff_ops(&base_lines, &new_lines);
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

/// Renders a whole-file replacement diff, used when the LCS table would
/// exceed [`MAX_LCS_CELLS`].
fn whole_file_diff(base: &[&str], new: &[&str], from_label: &str, to_label: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!("--- {from_label}\n+++ {to_label}\n"));
    out.push_str(&format!(
        "@@ -{} +{} @@\n",
        format_range(0, base.len()),
        format_range(0, new.len())
    ));
    for line in base {
        out.push_str(&format!("-{line}\n"));
    }
    for line in new {
        out.push_str(&format!("+{line}\n"));
    }
    out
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
/// Clean regions from either side are applied; overlapping different
/// changes produce conflict markers framed by `local_label` and
/// `remote_label`, and are counted in the result.
pub(crate) fn merge3(
    base: &str,
    local: &str,
    remote: &str,
    local_label: &str,
    remote_label: &str,
) -> Merge {
    if local == remote {
        return Merge {
            text: local.to_string(),
            conflicts: 0,
        };
    }
    if local == base {
        return Merge {
            text: remote.to_string(),
            conflicts: 0,
        };
    }
    if remote == base {
        return Merge {
            text: local.to_string(),
            conflicts: 0,
        };
    }
    let base_lines = split_lines(base);
    let local_hunks = diff_hunks(&base_lines, &split_lines(local));
    let remote_hunks = diff_hunks(&base_lines, &split_lines(remote));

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
                // Occasionally exercise the whole-file fallback path.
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
