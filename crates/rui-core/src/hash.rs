//! Fast hash collections for keys the toolkit generates itself.
//!
//! The standard library hashes with SipHash to resist collision attacks from
//! untrusted keys. Node, layout and glyph identifiers never come from outside
//! the process, and the frame pipeline looks them up thousands of times per
//! frame, so these maps trade that resistance for a multiply-and-rotate hash.
//! Do not use them for keys an attacker can choose.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

/// Hash map using [`FastHasher`].
///
/// # Example
///
/// ```rust
/// use rui_core::hash::FastMap;
///
/// let mut map: FastMap<u64, &str> = FastMap::default();
/// map.insert(7, "seven");
/// assert_eq!(map.get(&7), Some(&"seven"));
/// ```
pub type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHasher>>;

/// Hash set using [`FastHasher`].
///
/// # Example
///
/// ```rust
/// use rui_core::hash::FastSet;
///
/// let set: FastSet<u64> = [1, 2, 2].into_iter().collect();
/// assert_eq!(set.len(), 2);
/// ```
pub type FastSet<K> = HashSet<K, BuildHasherDefault<FastHasher>>;

/// Odd multiplier with well-distributed bits (the golden ratio in 64 bits).
const MULTIPLIER: u64 = 0x9E37_79B9_7F4A_7C15;

/// Non-cryptographic hasher for short, trusted keys.
///
/// # Example
///
/// ```rust
/// use std::hash::Hasher;
///
/// use rui_core::hash::FastHasher;
///
/// let hash = |value: u64| {
///     let mut hasher = FastHasher::default();
///     hasher.write_u64(value);
///     hasher.finish()
/// };
/// assert_eq!(hash(1), hash(1));
/// assert_ne!(hash(1), hash(2));
/// ```
#[derive(Clone, Copy, Debug, Default)]
pub struct FastHasher {
    state: u64,
}

impl FastHasher {
    fn add(&mut self, word: u64) {
        self.state = (self.state.rotate_left(5) ^ word).wrapping_mul(MULTIPLIER);
    }
}

impl Hasher for FastHasher {
    fn write(&mut self, bytes: &[u8]) {
        // The last chunk is zero-padded; the length keeps "a" and "a\0" apart.
        self.add(bytes.len() as u64);
        for chunk in bytes.chunks(8) {
            let mut word = [0_u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.add(u64::from_le_bytes(word));
        }
    }

    fn write_u8(&mut self, value: u8) {
        self.add(u64::from(value));
    }

    fn write_u16(&mut self, value: u16) {
        self.add(u64::from(value));
    }

    fn write_u32(&mut self, value: u32) {
        self.add(u64::from(value));
    }

    fn write_u64(&mut self, value: u64) {
        self.add(value);
    }

    fn write_usize(&mut self, value: usize) {
        self.add(value as u64);
    }

    fn finish(&self) -> u64 {
        // The multiplication pushes entropy into the high bits only, while the
        // map takes its bucket index from the low bits: fold them together.
        self.state ^ (self.state >> 32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(value: u64) -> u64 {
        let mut hasher = FastHasher::default();
        hasher.write_u64(value);
        hasher.finish()
    }

    #[test]
    fn sequential_and_generational_keys_spread_over_low_bits() {
        // Node identifiers differ in the slot (low half) or in the generation
        // (high half); both must reach the bits that select a bucket.
        for shift in [0_u32, 32] {
            let buckets: FastSet<u64> = (0..1024_u64).map(|n| hash(n << shift) & 1023).collect();
            assert!(
                buckets.len() > 512,
                "shift {shift} filled only {} of 1024 buckets",
                buckets.len()
            );
        }
    }

    #[test]
    fn byte_slices_of_different_length_do_not_collide_by_padding() {
        use std::hash::Hash;
        let digest = |text: &str| {
            let mut hasher = FastHasher::default();
            text.hash(&mut hasher);
            hasher.finish()
        };
        assert_ne!(digest("a"), digest("a\0"));
        assert_ne!(digest(""), digest("\0"));
    }
}
