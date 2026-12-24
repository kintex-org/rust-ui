//! Cache for values that frames draw, bounded by a byte budget.
//!
//! Values are only evicted between frames, least recently drawn first. What the
//! current frame draws always stays, even when it exceeds the budget: evicting
//! it would mean to compute it again in every frame.

use std::collections::HashMap;
use std::hash::Hash;

struct Entry<V> {
    value: V,
    bytes: usize,
    last_used: u64,
}

/// Values by key with the frame that drew them last.
pub(crate) struct FrameCache<K, V> {
    entries: HashMap<K, Entry<V>>,
    bytes: usize,
    budget: usize,
}

impl<K: Copy + Eq + Hash, V> FrameCache<K, V> {
    pub(crate) fn new(budget: usize) -> Self {
        Self {
            entries: HashMap::new(),
            bytes: 0,
            budget,
        }
    }

    /// Sets the byte budget; eviction runs at the next frame boundary.
    pub(crate) fn set_budget(&mut self, budget: usize) {
        self.budget = budget;
    }

    /// Returns a value and marks it as drawn in `frame`.
    pub(crate) fn get(&mut self, key: &K, frame: u64) -> Option<&V> {
        let entry = self.entries.get_mut(key)?;
        entry.last_used = frame;
        Some(&entry.value)
    }

    /// Returns a value without marking it.
    pub(crate) fn peek(&self, key: &K) -> Option<&V> {
        self.entries.get(key).map(|entry| &entry.value)
    }

    /// Stores a value drawn in `frame` that takes `bytes` of the budget.
    pub(crate) fn insert(&mut self, key: K, value: V, bytes: usize, frame: u64) {
        self.remove(&key);
        self.bytes += bytes;
        self.entries.insert(
            key,
            Entry {
                value,
                bytes,
                last_used: frame,
            },
        );
    }

    pub(crate) fn remove(&mut self, key: &K) {
        if let Some(entry) = self.entries.remove(key) {
            self.bytes -= entry.bytes;
        }
    }

    /// Removes values not drawn since `frame` for which `keep` is false.
    pub(crate) fn retain_since(&mut self, frame: u64, mut keep: impl FnMut(&V) -> bool) {
        let bytes = &mut self.bytes;
        self.entries.retain(|_, entry| {
            let kept = entry.last_used >= frame || keep(&entry.value);
            if !kept {
                *bytes -= entry.bytes;
            }
            kept
        });
    }

    /// Evicts the least recently drawn values until the budget holds, except
    /// those drawn since `frame`.
    pub(crate) fn evict_before(&mut self, frame: u64) {
        if self.bytes <= self.budget {
            return;
        }
        let mut stale: Vec<(u64, K)> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.last_used < frame)
            .map(|(key, entry)| (entry.last_used, *key))
            .collect();
        stale.sort_unstable_by_key(|(last_used, _)| *last_used);
        for (_, key) in stale {
            if self.bytes <= self.budget {
                break;
            }
            self.remove(&key);
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub(crate) fn values(&self) -> impl Iterator<Item = &V> {
        self.entries.values().map(|entry| &entry.value)
    }

    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws `keys` in `frame` and returns how many had to be computed.
    fn draw(
        cache: &mut FrameCache<usize, usize>,
        keys: std::ops::Range<usize>,
        frame: u64,
    ) -> usize {
        let mut computed = 0;
        for key in keys {
            if cache.get(&key, frame).is_none() {
                cache.insert(key, key, 10, frame);
                computed += 1;
            }
        }
        cache.evict_before(frame);
        computed
    }

    #[test]
    fn what_a_frame_draws_stays_even_over_the_budget() {
        let mut cache = FrameCache::new(1000);
        assert_eq!(draw(&mut cache, 0..200, 1), 200);
        assert_eq!(draw(&mut cache, 0..200, 2), 0);
        for step in 1..6 {
            assert_eq!(draw(&mut cache, step..step + 200, 2 + step as u64), 1);
        }
        assert_eq!(cache.bytes(), 2000, "only the drawn values are left");
    }

    #[test]
    fn the_budget_holds_after_a_frame_and_the_oldest_values_go_first() {
        let mut cache = FrameCache::new(100);
        for frame in 0..15 {
            draw(&mut cache, frame..frame + 1, frame as u64 + 1);
        }
        assert_eq!((cache.len(), cache.bytes()), (10, 100));
        assert!(cache.peek(&4).is_none());
        assert_eq!(cache.peek(&5), Some(&5));
        // Drawing the oldest value again keeps it.
        draw(&mut cache, 5..6, 16);
        draw(&mut cache, 20..21, 17);
        assert_eq!(cache.peek(&5), Some(&5));
        assert!(cache.peek(&6).is_none());
    }

    #[test]
    fn replaced_and_removed_values_give_their_bytes_back() {
        let mut cache = FrameCache::new(100);
        cache.insert(1, 1, 60, 1);
        cache.insert(1, 2, 30, 1);
        assert_eq!(cache.bytes(), 30);
        cache.insert(2, 3, 10, 2);
        cache.retain_since(2, |_| false);
        assert_eq!((cache.len(), cache.bytes()), (1, 10));
        cache.remove(&2);
        assert_eq!((cache.len(), cache.bytes()), (0, 0));
    }
}
