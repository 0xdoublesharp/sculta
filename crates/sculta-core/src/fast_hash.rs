//! Deterministic multiply-rotate hasher for the integer-keyed maps on hot paths (edge keys,
//! weld cells, local vertex ids). `std`'s default SipHash defends against hostile keys; these maps
//! only ever hold indices and quantized coordinates the kernel computed itself, where SipHash is
//! several times slower per lookup. A fixed seed also makes iteration order the same in every
//! process, so nothing downstream can pick up run-to-run variation from a map walk.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

/// Word-at-a-time hasher (the `rustc-hash` 2.x scheme): add, multiply, rotate on finish.
#[derive(Default, Clone, Copy)]
pub struct FastHasher(u64);

const K: u64 = 0xF135_7AEA_2E62_A9C5;

impl FastHasher {
    #[inline]
    fn add(&mut self, word: u64) {
        self.0 = self.0.wrapping_add(word).wrapping_mul(K);
    }
}

impl Hasher for FastHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.add(u64::from_le_bytes(word));
        }
    }

    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.add(u64::from(i));
    }

    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.add(u64::from(i));
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.add(u64::from(i));
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }

    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.add(i as u32 as u64);
    }

    #[inline]
    fn write_i64(&mut self, i: i64) {
        self.add(i as u64);
    }

    /// The multiply leaves the entropy in the high bits; the table index reads the low ones.
    #[inline]
    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }
}

pub type FastBuildHasher = BuildHasherDefault<FastHasher>;
pub type FastMap<K, V> = HashMap<K, V, FastBuildHasher>;
pub type FastSet<K> = HashSet<K, FastBuildHasher>;

/// `FastMap` sized for `n` entries up front (no rehash while filling).
#[inline]
pub fn map_with_capacity<K, V>(n: usize) -> FastMap<K, V> {
    HashMap::with_capacity_and_hasher(n, FastBuildHasher::default())
}

/// `FastSet` sized for `n` entries up front.
#[inline]
pub fn set_with_capacity<K>(n: usize) -> FastSet<K> {
    HashSet::with_capacity_and_hasher(n, FastBuildHasher::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_keys_spread_over_low_and_high_bits() {
        // hashbrown indexes buckets with the low bits and tags slots with the top seven.
        let mut low = HashSet::new();
        let mut high = HashSet::new();
        for u in 0..64usize {
            for v in 0..64usize {
                let mut h = FastHasher::default();
                h.write_usize(u);
                h.write_usize(v);
                low.insert(h.finish() & 0xFFF);
                high.insert(h.finish() >> 57);
            }
        }
        assert!(low.len() > 2400, "low bits collide: {}", low.len());
        assert_eq!(high.len(), 128);
    }

    #[test]
    fn map_round_trips_tuple_keys() {
        let mut m: FastMap<(i64, i64, i64), usize> = map_with_capacity(8);
        for i in -50i64..50 {
            m.insert((i, -i, i * 7), i as usize);
        }
        assert_eq!(m.len(), 100);
        assert_eq!(m[&(-3, 3, -21)], -3i64 as usize);
    }
}
