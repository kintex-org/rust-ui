//! Keyed list reconciliation types and helpers.

use std::borrow::Cow;

/// Key identifying an item in a keyed list.
///
/// # Example
///
/// ```rust
/// use std::borrow::Cow;
///
/// use rui_core::list::ListKey;
///
/// let key = ListKey::Str(Cow::Borrowed("row-1"));
/// assert_eq!(key, ListKey::from("row-1"));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ListKey {
    /// Unsigned integer key.
    U64(u64),
    /// Signed integer key.
    I64(i64),
    /// String key.
    Str(Cow<'static, str>),
}

impl From<u64> for ListKey {
    fn from(value: u64) -> Self {
        Self::U64(value)
    }
}

impl From<i64> for ListKey {
    fn from(value: i64) -> Self {
        Self::I64(value)
    }
}

impl From<&'static str> for ListKey {
    fn from(value: &'static str) -> Self {
        Self::Str(Cow::Borrowed(value))
    }
}

impl From<String> for ListKey {
    fn from(value: String) -> Self {
        Self::Str(Cow::Owned(value))
    }
}

/// Keyed diff between two consecutive lists.
///
/// # Example
///
/// ```rust
/// use rui_core::list::{reconcile_keys, ListKey};
///
/// let diff = reconcile_keys(&[ListKey::from(1_u64)], &[ListKey::from(1_u64), ListKey::from(2_u64)]);
/// assert_eq!(diff.kept, vec![(0, 0)]);
/// assert_eq!(diff.inserted, vec![1]);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyedDiff {
    /// Pairs of `(old_index, new_index)` for keys present in both lists.
    pub kept: Vec<(usize, usize)>,
    /// Pairs `(old_index, new_index)` where a kept key changed position.
    pub moved: Vec<(usize, usize)>,
    /// New indices without a matching key in the previous list.
    pub inserted: Vec<usize>,
    /// Old indices whose keys are absent from the new list.
    pub removed: Vec<usize>,
}

/// Computes a keyed diff between `prev` and `next`.
///
/// The M0 reconciler uses a stable matching pass by key, which is sufficient for
/// correctness tests; the list primitive task may swap in a faster heuristic.
///
/// ```rust
/// use rui_core::list::{reconcile_keys, ListKey};
///
/// let prev = vec![ListKey::from("a"), ListKey::from("b")];
/// let next = vec![ListKey::from("b"), ListKey::from("c")];
/// let diff = reconcile_keys(&prev, &next);
/// assert_eq!(diff.kept, vec![(1, 0)]);
/// assert_eq!(diff.removed, vec![0]);
/// assert_eq!(diff.inserted, vec![1]);
/// ```
pub fn reconcile_keys(prev: &[ListKey], next: &[ListKey]) -> KeyedDiff {
    let mut diff = KeyedDiff::default();
    let mut used = vec![false; prev.len()];
    for (new_index, key) in next.iter().enumerate() {
        if let Some((old_index, _)) = prev
            .iter()
            .enumerate()
            .find(|(old_index, old_key)| !used[*old_index] && *old_key == key)
        {
            used[old_index] = true;
            diff.kept.push((old_index, new_index));
            if old_index != new_index {
                diff.moved.push((old_index, new_index));
            }
        } else {
            diff.inserted.push(new_index);
        }
    }
    for (old_index, was_used) in used.iter().enumerate() {
        if !was_used {
            diff.removed.push(old_index);
        }
    }
    diff
}
