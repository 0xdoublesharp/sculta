//! Cache-aligned 4-wide SoA AABB Bounding Volume Hierarchy (`Bvh4` / `BvhNode4`).
//!
//! Each [`BvhNode4`] packs 4 child AABBs in `[f32; 4]` Structure-of-Arrays layout (`128 B` = two
//! 64-byte cache lines) with IEEE-754 outward rounding (`min` rounded toward `-inf`, `max` toward
//! `+inf`). All 4 children are tested simultaneously in 128-bit [`F32x4`] registers (`aarch64`
//! NEON, `wasm32` `simd128`, `x86_64` SSE2, or scalar fallback) while leaf geometry continues to
//! evaluate in full `f64` precision.

use crate::math::{Aabb, Vec3};
use crate::simd::{F32x4, Mask32x4};

/// Sentinel packed descriptor marking an unused lane in [`BvhNode4`].
pub const EMPTY_CHILD: u32 = u32::MAX;

/// Low 3 bits of `child_count` encode leaf primitive count `1..=4` (`0` = internal child node).
const COUNT_BITS: u32 = 3;
const COUNT_MASK: u32 = (1 << COUNT_BITS) - 1;
const MAX_PACKED_INDEX: usize = (1 << (32 - COUNT_BITS)) - 1;

/// Maximum leaf size stored inline in a parent [`BvhNode4`] lane.
const MAX_LEAF_SIZE: usize = 4;

/// Threshold above which [`Bvh4::build`] parallelizes the 4 depth-1 subtrees on native targets.
#[cfg(not(target_arch = "wasm32"))]
const PARALLEL_BUILD_THRESHOLD: usize = 16_384;

/// Safe coordinate magnitude for `f32` squared-distance and slab arithmetic (`(2e18)^2 * 3 < f32::MAX`).
const F32_DIST_SAFE_LIMIT: f64 = 1.0e18;

/// 128-byte (2-cache-line) 4-wide Structure-of-Arrays BVH node.
#[repr(C, align(64))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BvhNode4 {
    pub min_x: [f32; 4],
    pub max_x: [f32; 4],
    pub min_y: [f32; 4],
    pub max_y: [f32; 4],
    pub min_z: [f32; 4],
    pub max_z: [f32; 4],
    /// Packed `(child_index << 3) | count` descriptor per lane:
    /// - `EMPTY_CHILD` (`u32::MAX`): empty lane.
    /// - `(p & 7) > 0`: leaf slice `indices[(p >> 3) .. (p >> 3) + (p & 7)]`.
    /// - `(p & 7) == 0`: internal child node `nodes[p >> 3]`.
    pub child_count: [u32; 4],
    /// Maximum primitive index stored in lane `k`'s leaf or subtree (`0` for empty lanes).
    pub max_idx: [u32; 4],
}

const _: () = assert!(std::mem::size_of::<BvhNode4>() == 128);

impl BvhNode4 {
    pub const EMPTY: Self = Self {
        min_x: [f32::INFINITY; 4],
        max_x: [f32::NEG_INFINITY; 4],
        min_y: [f32::INFINITY; 4],
        max_y: [f32::NEG_INFINITY; 4],
        min_z: [f32::INFINITY; 4],
        max_z: [f32::NEG_INFINITY; 4],
        child_count: [EMPTY_CHILD; 4],
        max_idx: [0; 4],
    };

    #[inline]
    const fn pack_internal(node_idx: u32) -> u32 {
        debug_assert!((node_idx as usize) <= MAX_PACKED_INDEX);
        node_idx << COUNT_BITS
    }

    #[inline]
    const fn pack_leaf(start: u32, count: u32) -> u32 {
        debug_assert!(
            (start as usize) <= MAX_PACKED_INDEX && count >= 1 && count <= MAX_LEAF_SIZE as u32
        );
        (start << COUNT_BITS) | count
    }

    #[inline]
    pub const fn is_empty_lane(&self, lane: usize) -> bool {
        self.child_count[lane] == EMPTY_CHILD
    }

    #[inline]
    pub const fn is_leaf_lane(&self, lane: usize) -> bool {
        let p = self.child_count[lane];
        p != EMPTY_CHILD && (p & COUNT_MASK) != 0
    }

    #[inline]
    pub const fn lane_child(&self, lane: usize) -> u32 {
        let p = self.child_count[lane];
        if p == EMPTY_CHILD {
            EMPTY_CHILD
        } else {
            p >> COUNT_BITS
        }
    }

    #[inline]
    pub const fn lane_count(&self, lane: usize) -> u32 {
        let p = self.child_count[lane];
        if p == EMPTY_CHILD {
            0
        } else {
            p & COUNT_MASK
        }
    }

    #[inline]
    fn set_bounds(&mut self, lane: usize, bb: &Aabb) {
        self.min_x[lane] = f64_to_f32_down(bb.min.x);
        self.max_x[lane] = f64_to_f32_up(bb.max.x);
        self.min_y[lane] = f64_to_f32_down(bb.min.y);
        self.max_y[lane] = f64_to_f32_up(bb.max.y);
        self.min_z[lane] = f64_to_f32_down(bb.min.z);
        self.max_z[lane] = f64_to_f32_up(bb.max.z);
    }
}

/// Outward-round `v` toward `-infinity` in `f32`: `(f64_to_f32_down(v) as f64) <= v` for all finite `v`.
///
/// Branchless IEEE-754 bit adjustment: `v as f32` preserves the sign bit (so `f == +0.0` can never
/// satisfy `(f as f64) > v`, while `f == -0.0` with `v < 0` adjusts to `-f32::MIN_POSITIVE_SUBNORMAL`
/// and `+inf` with finite `v` adjusts to `f32::MAX`).
#[inline]
pub fn f64_to_f32_down(v: f64) -> f32 {
    let f = v as f32;
    let bits = f.to_bits();
    let dec = u32::from((f as f64) > v);
    let adj = if (bits as i32) >= 0 {
        bits.wrapping_sub(dec)
    } else {
        bits.wrapping_add(dec)
    };
    f32::from_bits(adj)
}

/// Outward-round `v` toward `+infinity` in `f32`: `(f64_to_f32_up(v) as f64) >= v` for all finite `v`.
///
/// Branchless IEEE-754 bit adjustment: `v as f32` preserves the sign bit (so `f == -0.0` can never
/// satisfy `(f as f64) < v`, while `f == +0.0` with `v > 0` adjusts to `+f32::MIN_POSITIVE_SUBNORMAL`
/// and `-inf` with finite `v` adjusts to `f32::MIN`).
#[inline]
pub fn f64_to_f32_up(v: f64) -> f32 {
    let f = v as f32;
    let bits = f.to_bits();
    let inc = u32::from((f as f64) < v);
    let adj = if (bits as i32) >= 0 {
        bits.wrapping_add(inc)
    } else {
        bits.wrapping_sub(inc)
    };
    f32::from_bits(adj)
}

#[inline]
fn coords_fit_f32(v: Vec3) -> bool {
    v.x.abs() <= F32_DIST_SAFE_LIMIT
        && v.y.abs() <= F32_DIST_SAFE_LIMIT
        && v.z.abs() <= F32_DIST_SAFE_LIMIT
}

#[inline]
fn aabb_fits_f32(bb: &Aabb) -> bool {
    bb.is_valid() && coords_fit_f32(bb.min) && coords_fit_f32(bb.max)
}

/// Fixed 64-entry LIFO traversal stack with a cold heap spill guard for pathological depths.
struct TraversalStack<T: Copy> {
    buf: [T; 64],
    sp: usize,
    overflow: Vec<T>,
}

impl<T: Copy + Default> TraversalStack<T> {
    #[inline]
    fn new() -> Self {
        Self {
            buf: [T::default(); 64],
            sp: 0,
            overflow: Vec::new(),
        }
    }

    #[inline]
    fn push(&mut self, val: T) {
        if self.sp < 64 {
            self.buf[self.sp] = val;
            self.sp += 1;
        } else {
            self.push_overflow(val);
        }
    }

    #[cold]
    #[inline(never)]
    fn push_overflow(&mut self, val: T) {
        self.overflow.push(val);
    }

    #[inline]
    fn pop(&mut self) -> Option<T> {
        if !self.overflow.is_empty() {
            return self.overflow.pop();
        }
        if self.sp == 0 {
            return None;
        }
        self.sp -= 1;
        Some(self.buf[self.sp])
    }
}

/// Contiguous 32-byte build entry `(center_key, prim_idx)` eliminating indirect center lookups
/// during recursive median partitioning.
#[derive(Clone, Copy)]
struct BuildEntry {
    center: Vec3,
    idx: u32,
}

/// Flat 4-wide SoA Bounding Volume Hierarchy over indexed primitives.
#[derive(Clone, Debug)]
pub struct Bvh4 {
    pub nodes: Vec<BvhNode4>,
    pub indices: Vec<u32>,
    pub root_aabb: Aabb,
    root_max_idx: u32,
    f32_dist_safe: bool,
}

impl Bvh4 {
    /// Construct an empty [`Bvh4`].
    pub fn empty() -> Self {
        Self {
            nodes: Vec::new(),
            indices: Vec::new(),
            root_aabb: Aabb::empty(),
            root_max_idx: 0,
            f32_dist_safe: true,
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Override `root_aabb` (used by partial classification BVHs whose root box spans the full solid).
    pub fn with_root_aabb(mut self, full_bounds: Aabb) -> Self {
        if !self.nodes.is_empty() {
            self.f32_dist_safe = self.f32_dist_safe && aabb_fits_f32(&full_bounds);
            self.root_aabb = full_bounds;
        }
        self
    }

    /// Build a 4-wide [`Bvh4`] over `len` primitives using `aabb_of(i)` and `center_key_of(i)`
    /// (which may be any positive scalar multiple of the centroid, e.g. `v0 + v1 + v2` or `min + max`).
    pub fn build(
        len: usize,
        aabb_of: impl Fn(usize) -> Aabb + Sync,
        center_key_of: impl Fn(usize) -> Vec3,
    ) -> Self {
        if len == 0 {
            return Self::empty();
        }
        assert!(
            len <= MAX_PACKED_INDEX,
            "Bvh4 primitive count {len} exceeds 29-bit packed index limit {MAX_PACKED_INDEX}"
        );
        // Pack each primitive's center key alongside its index into a contiguous 32-byte entry so
        // `select_nth_unstable_by` scans sequentially with zero indirect center-table lookups.
        let mut entries: Vec<BuildEntry> = (0..len)
            .map(|i| BuildEntry {
                center: center_key_of(i),
                idx: i as u32,
            })
            .collect();

        #[cfg(not(target_arch = "wasm32"))]
        let (nodes, root_aabb, root_max_idx) = if len >= PARALLEL_BUILD_THRESHOLD {
            Self::build_parallel_depth1(&mut entries, &aabb_of)
        } else {
            let mut nodes: Vec<BvhNode4> = Vec::with_capacity(len / 8 + 2);
            let (_, root_aabb, root_max_idx) =
                Self::build_rec(&mut nodes, &mut entries, 0, &aabb_of);
            (nodes, root_aabb, root_max_idx)
        };
        #[cfg(target_arch = "wasm32")]
        let (nodes, root_aabb, root_max_idx) = {
            let mut nodes: Vec<BvhNode4> = Vec::with_capacity(len / 8 + 2);
            let (_, root_aabb, root_max_idx) =
                Self::build_rec(&mut nodes, &mut entries, 0, &aabb_of);
            (nodes, root_aabb, root_max_idx)
        };

        let indices: Vec<u32> = entries.iter().map(|e| e.idx).collect();
        let f32_dist_safe = aabb_fits_f32(&root_aabb);
        Self {
            nodes,
            indices,
            root_aabb,
            root_max_idx,
            f32_dist_safe,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn build_parallel_depth1(
        entries: &mut [BuildEntry],
        aabb_of: &(impl Fn(usize) -> Aabb + Sync),
    ) -> (Vec<BvhNode4>, Aabb, u32) {
        let mid = Self::partition_2way(entries);
        let (left, right) = entries.split_at_mut(mid);
        let lm = Self::partition_2way(left);
        let (s0, s1) = left.split_at_mut(lm);
        let rm = Self::partition_2way(right);
        let (s2, s3) = right.split_at_mut(rm);

        let build_sub = |slice: &mut [BuildEntry], base_offset: usize| {
            let mut sub_nodes = Vec::with_capacity(slice.len() / 8 + 2);
            let (_, bb, max_i) = Self::build_rec(&mut sub_nodes, slice, base_offset, aabb_of);
            (sub_nodes, bb, max_i)
        };

        let (r0, r1, r2, r3) = std::thread::scope(|scope| {
            let h1 = scope.spawn(|| build_sub(s1, lm));
            let h2 = scope.spawn(|| build_sub(s2, mid));
            let h3 = scope.spawn(|| build_sub(s3, mid + rm));
            let r0 = build_sub(s0, 0);
            let r1 = h1.join().unwrap_or_else(|p| std::panic::resume_unwind(p));
            let r2 = h2.join().unwrap_or_else(|p| std::panic::resume_unwind(p));
            let r3 = h3.join().unwrap_or_else(|p| std::panic::resume_unwind(p));
            (r0, r1, r2, r3)
        });

        let total_nodes = 1 + r0.0.len() + r1.0.len() + r2.0.len() + r3.0.len();
        let mut nodes = Vec::with_capacity(total_nodes);
        nodes.push(BvhNode4::EMPTY);
        let mut root = BvhNode4::EMPTY;
        let mut root_aabb = Aabb::empty();
        let mut root_max = 0u32;

        for (lane, (mut sub_nodes, bb, max_i)) in [r0, r1, r2, r3].into_iter().enumerate() {
            let offset = nodes.len() as u32;
            root.child_count[lane] = BvhNode4::pack_internal(offset);
            root.max_idx[lane] = max_i;
            root.set_bounds(lane, &bb);
            root_aabb.min = root_aabb.min.min(bb.min);
            root_aabb.max = root_aabb.max.max(bb.max);
            root_max = root_max.max(max_i);
            for n in &mut sub_nodes {
                for cc in &mut n.child_count {
                    if *cc != EMPTY_CHILD && (*cc & COUNT_MASK) == 0 {
                        let relocated = (*cc >> COUNT_BITS) + offset;
                        *cc = BvhNode4::pack_internal(relocated);
                    }
                }
            }
            nodes.extend_from_slice(&sub_nodes);
        }
        nodes[0] = root;
        (nodes, root_aabb, root_max)
    }

    fn partition_2way(entries: &mut [BuildEntry]) -> usize {
        let mut cmin = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut cmax = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for e in entries.iter() {
            cmin = cmin.min(e.center);
            cmax = cmax.max(e.center);
        }
        let ext = cmax - cmin;
        let mid = entries.len() / 2;
        if ext.x >= ext.y && ext.x >= ext.z {
            entries.select_nth_unstable_by(mid, |a, b| {
                a.center.x.total_cmp(&b.center.x).then_with(|| a.idx.cmp(&b.idx))
            });
        } else if ext.y >= ext.z {
            entries.select_nth_unstable_by(mid, |a, b| {
                a.center.y.total_cmp(&b.center.y).then_with(|| a.idx.cmp(&b.idx))
            });
        } else {
            entries.select_nth_unstable_by(mid, |a, b| {
                a.center.z.total_cmp(&b.center.z).then_with(|| a.idx.cmp(&b.idx))
            });
        }
        mid
    }

    fn range_aabb_and_max(
        entries: &[BuildEntry],
        aabb_of: &impl Fn(usize) -> Aabb,
    ) -> (Aabb, u32) {
        let mut bb = Aabb::empty();
        let mut max_i = 0u32;
        for e in entries {
            let tbb = aabb_of(e.idx as usize);
            bb.min = bb.min.min(tbb.min);
            bb.max = bb.max.max(tbb.max);
            max_i = max_i.max(e.idx);
        }
        (bb, max_i)
    }

    fn build_rec(
        nodes: &mut Vec<BvhNode4>,
        entries: &mut [BuildEntry],
        base_offset: usize,
        aabb_of: &impl Fn(usize) -> Aabb,
    ) -> (u32, Aabb, u32) {
        let node_idx = nodes.len() as u32;
        nodes.push(BvhNode4::EMPTY);

        let count = entries.len();
        let mut ranges = [(0usize, 0usize); 4];
        let mut n_ranges = 0usize;
        if count <= 4 {
            for k in 0..count {
                ranges[n_ranges] = (k, k + 1);
                n_ranges += 1;
            }
        } else {
            let mid = Self::partition_2way(entries);
            if mid >= 2 {
                let lm = Self::partition_2way(&mut entries[..mid]);
                ranges[n_ranges] = (0, lm);
                n_ranges += 1;
                ranges[n_ranges] = (lm, mid);
                n_ranges += 1;
            } else {
                ranges[n_ranges] = (0, mid);
                n_ranges += 1;
            }
            if count - mid >= 2 {
                let rm = mid + Self::partition_2way(&mut entries[mid..]);
                ranges[n_ranges] = (mid, rm);
                n_ranges += 1;
                ranges[n_ranges] = (rm, count);
                n_ranges += 1;
            } else {
                ranges[n_ranges] = (mid, count);
                n_ranges += 1;
            }
        }

        let mut node = BvhNode4::EMPTY;
        let mut union_bb = Aabb::empty();
        let mut node_max = 0u32;
        for (lane, &(lo, hi)) in ranges[..n_ranges].iter().enumerate() {
            let len = hi - lo;
            let (child_bb, child_max) = if len <= MAX_LEAF_SIZE {
                node.child_count[lane] = BvhNode4::pack_leaf((base_offset + lo) as u32, len as u32);
                Self::range_aabb_and_max(&entries[lo..hi], aabb_of)
            } else {
                let (c_idx, c_bb, c_max) =
                    Self::build_rec(nodes, &mut entries[lo..hi], base_offset + lo, aabb_of);
                node.child_count[lane] = BvhNode4::pack_internal(c_idx);
                (c_bb, c_max)
            };
            node.max_idx[lane] = child_max;
            node.set_bounds(lane, &child_bb);
            union_bb.min = union_bb.min.min(child_bb.min);
            union_bb.max = union_bb.max.max(child_bb.max);
            node_max = node_max.max(child_max);
        }

        nodes[node_idx as usize] = node;
        (node_idx, union_bb, node_max)
    }

    /// Visit every leaf slice whose parent lane AABB overlaps `query` padded by `eps`.
    #[inline]
    pub fn for_each_aabb_overlap(
        &self,
        query: &Aabb,
        eps: f64,
        mut visit_leaf: impl FnMut(&[u32]),
    ) {
        if self.nodes.is_empty() || !query.is_valid() || eps.is_nan() {
            return;
        }
        let qmin = query.min - Vec3::splat(eps);
        let qmax = query.max + Vec3::splat(eps);
        if qmin.x > qmax.x || qmin.y > qmax.y || qmin.z > qmax.z {
            return;
        }
        let rb = &self.root_aabb;
        if rb.max.x < qmin.x
            || rb.min.x > qmax.x
            || rb.max.y < qmin.y
            || rb.min.y > qmax.y
            || rb.max.z < qmin.z
            || rb.min.z > qmax.z
        {
            return;
        }

        let qmin_x = F32x4::splat(f64_to_f32_down(qmin.x));
        let qmax_x = F32x4::splat(f64_to_f32_up(qmax.x));
        let qmin_y = F32x4::splat(f64_to_f32_down(qmin.y));
        let qmax_y = F32x4::splat(f64_to_f32_up(qmax.y));
        let qmin_z = F32x4::splat(f64_to_f32_down(qmin.z));
        let qmax_z = F32x4::splat(f64_to_f32_up(qmax.z));

        let mut stack: TraversalStack<u32> = TraversalStack::new();
        stack.push(0);
        while let Some(ni) = stack.pop() {
            let node = &self.nodes[ni as usize];
            let hit_mask = F32x4::load_slice(&node.max_x)
                .ge(qmin_x)
                .and(qmax_x.ge(F32x4::load_slice(&node.min_x)))
                .and(F32x4::load_slice(&node.max_y).ge(qmin_y))
                .and(qmax_y.ge(F32x4::load_slice(&node.min_y)))
                .and(F32x4::load_slice(&node.max_z).ge(qmin_z))
                .and(qmax_z.ge(F32x4::load_slice(&node.min_z)));
            let mut mask = hit_mask.bitmask();
            while mask != 0 {
                let lane = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                let packed = node.child_count[lane];
                if packed == EMPTY_CHILD {
                    continue;
                }
                let child = packed >> COUNT_BITS;
                let cnt = (packed & COUNT_MASK) as usize;
                if cnt != 0 {
                    let s = child as usize;
                    visit_leaf(&self.indices[s..s + cnt]);
                } else {
                    stack.push(child);
                }
            }
        }
    }

    /// Visit every leaf slice whose parent lane AABB overlaps `query` padded by `eps` AND whose
    /// subtree contains at least one primitive with index `> min_idx`, pruning subtrees with
    /// `max_idx[k] <= min_idx` in SIMD before pushing or visiting.
    #[inline]
    pub fn for_each_aabb_overlap_gt(
        &self,
        query: &Aabb,
        eps: f64,
        min_idx: u32,
        mut visit_leaf: impl FnMut(&[u32]),
    ) {
        self.try_for_each_aabb_overlap_gt(query, eps, min_idx, |leaf| {
            visit_leaf(leaf);
            true
        });
    }

    /// Early-exit variant of [`Self::for_each_aabb_overlap_gt`]: stops immediately and returns
    /// `false` if `visit_leaf` returns `false`, preserving the exact DFS leaf order of
    /// [`Self::for_each_aabb_overlap`].
    #[inline]
    pub fn try_for_each_aabb_overlap_gt(
        &self,
        query: &Aabb,
        eps: f64,
        min_idx: u32,
        mut visit_leaf: impl FnMut(&[u32]) -> bool,
    ) -> bool {
        if self.nodes.is_empty()
            || self.root_max_idx <= min_idx
            || !query.is_valid()
            || eps.is_nan()
        {
            return true;
        }
        let qmin = query.min - Vec3::splat(eps);
        let qmax = query.max + Vec3::splat(eps);
        if qmin.x > qmax.x || qmin.y > qmax.y || qmin.z > qmax.z {
            return true;
        }
        let rb = &self.root_aabb;
        if rb.max.x < qmin.x
            || rb.min.x > qmax.x
            || rb.max.y < qmin.y
            || rb.min.y > qmax.y
            || rb.max.z < qmin.z
            || rb.min.z > qmax.z
        {
            return true;
        }

        let qmin_x = F32x4::splat(f64_to_f32_down(qmin.x));
        let qmax_x = F32x4::splat(f64_to_f32_up(qmax.x));
        let qmin_y = F32x4::splat(f64_to_f32_down(qmin.y));
        let qmax_y = F32x4::splat(f64_to_f32_up(qmax.y));
        let qmin_z = F32x4::splat(f64_to_f32_down(qmin.z));
        let qmax_z = F32x4::splat(f64_to_f32_up(qmax.z));

        let mut stack: TraversalStack<u32> = TraversalStack::new();
        stack.push(0);
        while let Some(ni) = stack.pop() {
            let node = &self.nodes[ni as usize];
            let hit_mask = Mask32x4::u32_gt_splat(&node.max_idx, min_idx)
                .and(F32x4::load_slice(&node.max_x).ge(qmin_x))
                .and(qmax_x.ge(F32x4::load_slice(&node.min_x)))
                .and(F32x4::load_slice(&node.max_y).ge(qmin_y))
                .and(qmax_y.ge(F32x4::load_slice(&node.min_y)))
                .and(F32x4::load_slice(&node.max_z).ge(qmin_z))
                .and(qmax_z.ge(F32x4::load_slice(&node.min_z)));
            let mut mask = hit_mask.bitmask();
            while mask != 0 {
                let lane = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                let packed = node.child_count[lane];
                if packed == EMPTY_CHILD {
                    continue;
                }
                let child = packed >> COUNT_BITS;
                let cnt = (packed & COUNT_MASK) as usize;
                if cnt != 0 {
                    let s = child as usize;
                    if !visit_leaf(&self.indices[s..s + cnt]) {
                        return false;
                    }
                } else {
                    stack.push(child);
                }
            }
        }
        true
    }

    /// Collect candidate primitive indices whose leaf lane AABB overlaps `query` padded by `eps`.
    #[inline]
    pub fn query_aabb(&self, query: &Aabb, eps: f64, out: &mut Vec<u32>) {
        out.clear();
        self.for_each_aabb_overlap(query, eps, |leaf| {
            out.extend_from_slice(leaf);
        });
    }

    /// Traverse all leaf slices hit by a positive-octant ray (`inv_dir > 0` on all 3 axes) with
    /// pre-shifted origin bounds `p_lo = p + pad`, `p_hi = p - pad`.
    ///
    /// `visit_leaf` returns `true` to continue traversal or `false` to abort early (e.g. on a
    /// grazing ray hit). Returns `false` iff `visit_leaf` aborted early.
    #[inline]
    pub fn traverse_pos_ray(
        &self,
        p_lo: Vec3,
        p_hi: Vec3,
        inv_dir: Vec3,
        mut visit_leaf: impl FnMut(&[u32]) -> bool,
    ) -> bool {
        if self.nodes.is_empty() {
            return true;
        }
        let mut stack: TraversalStack<u32> = TraversalStack::new();
        if !self.f32_dist_safe || !coords_fit_f32(p_lo) || !coords_fit_f32(p_hi) {
            stack.push(0);
            while let Some(ni) = stack.pop() {
                let node = &self.nodes[ni as usize];
                for lane in 0..4 {
                    let packed = node.child_count[lane];
                    if packed == EMPTY_CHILD {
                        continue;
                    }
                    let child = packed >> COUNT_BITS;
                    let cnt = (packed & COUNT_MASK) as usize;
                    if cnt != 0 {
                        let s = child as usize;
                        if !visit_leaf(&self.indices[s..s + cnt]) {
                            return false;
                        }
                    } else {
                        stack.push(child);
                    }
                }
            }
            return true;
        }

        let zero = F32x4::splat(0.0);
        let p_lo_x = F32x4::splat(f64_to_f32_up(p_lo.x));
        let p_lo_y = F32x4::splat(f64_to_f32_up(p_lo.y));
        let p_lo_z = F32x4::splat(f64_to_f32_up(p_lo.z));
        let p_hi_x = F32x4::splat(f64_to_f32_down(p_hi.x));
        let p_hi_y = F32x4::splat(f64_to_f32_down(p_hi.y));
        let p_hi_z = F32x4::splat(f64_to_f32_down(p_hi.z));

        let inv_dx_lo = F32x4::splat(f64_to_f32_down(inv_dir.x * (1.0 - 2.0e-6)));
        let inv_dy_lo = F32x4::splat(f64_to_f32_down(inv_dir.y * (1.0 - 2.0e-6)));
        let inv_dz_lo = F32x4::splat(f64_to_f32_down(inv_dir.z * (1.0 - 2.0e-6)));
        let inv_dx_hi = F32x4::splat(f64_to_f32_up(inv_dir.x * (1.0 + 2.0e-6)));
        let inv_dy_hi = F32x4::splat(f64_to_f32_up(inv_dir.y * (1.0 + 2.0e-6)));
        let inv_dz_hi = F32x4::splat(f64_to_f32_up(inv_dir.z * (1.0 + 2.0e-6)));

        stack.push(0);
        while let Some(ni) = stack.pop() {
            let node = &self.nodes[ni as usize];
            let tx0 = (F32x4::load_slice(&node.min_x) - p_lo_x).max(zero) * inv_dx_lo;
            let ty0 = (F32x4::load_slice(&node.min_y) - p_lo_y).max(zero) * inv_dy_lo;
            let tz0 = (F32x4::load_slice(&node.min_z) - p_lo_z).max(zero) * inv_dz_lo;
            let tx1 = (F32x4::load_slice(&node.max_x) - p_hi_x) * inv_dx_hi;
            let ty1 = (F32x4::load_slice(&node.max_y) - p_hi_y) * inv_dy_hi;
            let tz1 = (F32x4::load_slice(&node.max_z) - p_hi_z) * inv_dz_hi;
            let tmin = tx0.max(ty0).max(tz0);
            let tmax = tx1.min(ty1).min(tz1);
            let mut mask = tmax.ge(tmin).bitmask();
            while mask != 0 {
                let lane = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                let packed = node.child_count[lane];
                if packed == EMPTY_CHILD {
                    continue;
                }
                let child = packed >> COUNT_BITS;
                let cnt = (packed & COUNT_MASK) as usize;
                if cnt != 0 {
                    let s = child as usize;
                    if !visit_leaf(&self.indices[s..s + cnt]) {
                        return false;
                    }
                } else {
                    stack.push(child);
                }
            }
        }
        true
    }

    /// Branch-and-bound closest-distance traversal against `query`, ordered nearest-child-first.
    ///
    /// When `allow_equal` is `false`, prunes subtrees with lower-bound `d2 >= *best_d2`; when `true`,
    /// prunes subtrees with `d2 > *best_d2`. `visit_leaf` may tighten `*best_d2` and return `true`
    /// to stop immediately (e.g. exact `d2 == 0.0` contact or threshold hit).
    pub fn traverse_closest(
        &self,
        query: &Aabb,
        best_d2: &mut f64,
        allow_equal: bool,
        mut visit_leaf: impl FnMut(&[u32], &mut f64) -> bool,
    ) -> bool {
        if self.nodes.is_empty() || !query.is_valid() {
            return false;
        }
        let root_d2 = aabb_dist_sq_f64(query, &self.root_aabb);
        if if allow_equal {
            root_d2 > *best_d2
        } else {
            root_d2 >= *best_d2
        } {
            return false;
        }

        let use_simd = self.f32_dist_safe && aabb_fits_f32(query);
        let zero = F32x4::splat(0.0);
        // Scale down by `1 - 8*eps_f32` so `(d2_f32 as f64)` is strictly a lower bound on exact `f64` squared distance.
        let lb_scale = F32x4::splat(1.0 - 8.0 * f32::EPSILON);
        let qmin_x = F32x4::splat(f64_to_f32_down(query.min.x));
        let qmax_x = F32x4::splat(f64_to_f32_up(query.max.x));
        let qmin_y = F32x4::splat(f64_to_f32_down(query.min.y));
        let qmax_y = F32x4::splat(f64_to_f32_up(query.max.y));
        let qmin_z = F32x4::splat(f64_to_f32_down(query.min.z));
        let qmax_z = F32x4::splat(f64_to_f32_up(query.max.z));

        let mut stack: TraversalStack<(u32, f64)> = TraversalStack::new();
        stack.push((0, root_d2));
        while let Some((ni, node_d2)) = stack.pop() {
            if if allow_equal {
                node_d2 > *best_d2
            } else {
                node_d2 >= *best_d2
            } {
                continue;
            }
            let node = &self.nodes[ni as usize];
            let d2_lanes: [f64; 4] = if use_simd {
                let dx = (F32x4::load_slice(&node.min_x) - qmax_x)
                    .max(qmin_x - F32x4::load_slice(&node.max_x))
                    .max(zero);
                let dy = (F32x4::load_slice(&node.min_y) - qmax_y)
                    .max(qmin_y - F32x4::load_slice(&node.max_y))
                    .max(zero);
                let dz = (F32x4::load_slice(&node.min_z) - qmax_z)
                    .max(qmin_z - F32x4::load_slice(&node.max_z))
                    .max(zero);
                let d2 = (dx * dx + dy * dy + dz * dz) * lb_scale;
                d2.to_array().map(f64::from)
            } else {
                [0.0; 4]
            };

            let mut internal = [(0u32, 0.0f64); 4];
            let mut n_internal = 0usize;
            for (lane, &lb) in d2_lanes.iter().enumerate() {
                let packed = node.child_count[lane];
                if packed == EMPTY_CHILD {
                    continue;
                }
                if if allow_equal {
                    lb > *best_d2
                } else {
                    lb >= *best_d2
                } {
                    continue;
                }
                let child = packed >> COUNT_BITS;
                let cnt = (packed & COUNT_MASK) as usize;
                if cnt != 0 {
                    let s = child as usize;
                    if visit_leaf(&self.indices[s..s + cnt], best_d2) {
                        return true;
                    }
                } else {
                    internal[n_internal] = (child, lb);
                    n_internal += 1;
                }
            }

            // Push farthest internal children first so the closest child pops next, re-filtering
            // against any `*best_d2` improvement discovered in sibling leaves above.
            let slice = &mut internal[..n_internal];
            slice.sort_by(|a, b| b.1.total_cmp(&a.1));
            for &(c, lb) in slice.iter() {
                if if allow_equal {
                    lb <= *best_d2
                } else {
                    lb < *best_d2
                } {
                    stack.push((c, lb));
                }
            }
        }
        false
    }

    /// Nearest-hit ordered ray traversal for arbitrary normalized `dir` (positive, negative, or
    /// zero components) and AABB padding `pad`. `visit_leaf` updates `*best_t` when closer hits are found.
    pub fn traverse_ray_ordered(
        &self,
        origin: Vec3,
        dir: Vec3,
        pad: f64,
        best_t: &mut f64,
        mut visit_leaf: impl FnMut(&[u32], &mut f64),
    ) {
        if self.nodes.is_empty() {
            return;
        }
        let Some(root_tmin) = ray_aabb_tmin_f64(origin, dir, &self.root_aabb, *best_t, pad) else {
            return;
        };

        let use_simd = self.f32_dist_safe
            && coords_fit_f32(origin)
            && pad.is_finite()
            && pad.abs() <= F32_DIST_SAFE_LIMIT;
        let zero = F32x4::splat(0.0);
        let all_true = zero.ge(zero);

        let axes = [
            RayAxisPrep::new(origin.x, dir.x, pad),
            RayAxisPrep::new(origin.y, dir.y, pad),
            RayAxisPrep::new(origin.z, dir.z, pad),
        ];

        let mut stack: TraversalStack<(u32, f64)> = TraversalStack::new();
        stack.push((0, root_tmin));
        while let Some((ni, node_tmin)) = stack.pop() {
            if node_tmin > *best_t {
                continue;
            }
            let node = &self.nodes[ni as usize];
            if !use_simd {
                for lane in 0..4 {
                    let packed = node.child_count[lane];
                    if packed == EMPTY_CHILD {
                        continue;
                    }
                    let child = packed >> COUNT_BITS;
                    let cnt = (packed & COUNT_MASK) as usize;
                    if cnt != 0 {
                        let s = child as usize;
                        visit_leaf(&self.indices[s..s + cnt], best_t);
                    } else {
                        stack.push((child, 0.0));
                    }
                }
                continue;
            }

            let best_f32 = if *best_t >= (f32::MAX as f64) {
                F32x4::splat(f32::INFINITY)
            } else {
                F32x4::splat(f64_to_f32_up(*best_t))
            };

            let mut tmin = zero;
            let mut tmax = best_f32;
            let mut ok_mask: Mask32x4 = all_true;

            for (axis_prep, (min_arr, max_arr)) in axes.iter().zip([
                (&node.min_x, &node.max_x),
                (&node.min_y, &node.max_y),
                (&node.min_z, &node.max_z),
            ]) {
                let bmin = F32x4::load_slice(min_arr);
                let bmax = F32x4::load_slice(max_arr);
                match *axis_prep {
                    RayAxisPrep::Planar { o_lo, o_hi } => {
                        ok_mask = ok_mask.and(bmax.ge(o_lo)).and(o_hi.ge(bmin));
                    }
                    RayAxisPrep::Pos {
                        o_near,
                        o_far,
                        inv_lo,
                        inv_hi,
                    } => {
                        let t0 = (bmin - o_near).max(zero) * inv_lo;
                        let t1 = (bmax - o_far) * inv_hi;
                        tmin = tmin.max(t0);
                        tmax = tmax.min(t1);
                    }
                    RayAxisPrep::Neg {
                        o_near,
                        o_far,
                        inv_lo,
                        inv_hi,
                    } => {
                        let t0 = (o_near - bmax).max(zero) * inv_lo;
                        let t1 = (o_far - bmin) * inv_hi;
                        tmin = tmin.max(t0);
                        tmax = tmax.min(t1);
                    }
                }
            }

            let hit_mask = ok_mask.and(tmax.ge(tmin)).and(best_f32.ge(tmin));
            let mut mask = hit_mask.bitmask();
            if mask == 0 {
                continue;
            }
            let tmin_lanes = tmin.to_array();
            let mut internal = [(0u32, 0.0f64); 4];
            let mut n_internal = 0usize;
            while mask != 0 {
                let lane = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                let packed = node.child_count[lane];
                if packed == EMPTY_CHILD {
                    continue;
                }
                let lb = tmin_lanes[lane] as f64;
                if lb > *best_t {
                    continue;
                }
                let child = packed >> COUNT_BITS;
                let cnt = (packed & COUNT_MASK) as usize;
                if cnt != 0 {
                    let s = child as usize;
                    visit_leaf(&self.indices[s..s + cnt], best_t);
                } else {
                    internal[n_internal] = (child, lb);
                    n_internal += 1;
                }
            }
            let slice = &mut internal[..n_internal];
            slice.sort_by(|a, b| b.1.total_cmp(&a.1));
            for &(c, lb) in slice.iter() {
                if lb <= *best_t {
                    stack.push((c, lb));
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
enum RayAxisPrep {
    Planar {
        o_lo: F32x4,
        o_hi: F32x4,
    },
    Pos {
        o_near: F32x4,
        o_far: F32x4,
        inv_lo: F32x4,
        inv_hi: F32x4,
    },
    Neg {
        o_near: F32x4,
        o_far: F32x4,
        inv_lo: F32x4,
        inv_hi: F32x4,
    },
}

impl RayAxisPrep {
    #[inline]
    fn new(o: f64, d: f64, pad: f64) -> Self {
        if d.abs() < 1e-15 {
            Self::Planar {
                o_lo: F32x4::splat(f64_to_f32_down(o - pad)),
                o_hi: F32x4::splat(f64_to_f32_up(o + pad)),
            }
        } else if d > 0.0 {
            let inv = 1.0 / d;
            Self::Pos {
                o_near: F32x4::splat(f64_to_f32_up(o + pad)),
                o_far: F32x4::splat(f64_to_f32_down(o - pad)),
                inv_lo: F32x4::splat(f64_to_f32_down(inv * (1.0 - 2.0e-6))),
                inv_hi: F32x4::splat(f64_to_f32_up(inv * (1.0 + 2.0e-6))),
            }
        } else {
            let neg_inv = 1.0 / (-d);
            Self::Neg {
                o_near: F32x4::splat(f64_to_f32_down(o - pad)),
                o_far: F32x4::splat(f64_to_f32_up(o + pad)),
                inv_lo: F32x4::splat(f64_to_f32_down(neg_inv * (1.0 - 2.0e-6))),
                inv_hi: F32x4::splat(f64_to_f32_up(neg_inv * (1.0 + 2.0e-6))),
            }
        }
    }
}

#[inline]
fn aabb_dist_sq_f64(a: &Aabb, b: &Aabb) -> f64 {
    let dx = (a.min.x - b.max.x).max(b.min.x - a.max.x).max(0.0);
    let dy = (a.min.y - b.max.y).max(b.min.y - a.max.y).max(0.0);
    let dz = (a.min.z - b.max.z).max(b.min.z - a.max.z).max(0.0);
    dx * dx + dy * dy + dz * dz
}

#[inline]
fn ray_aabb_tmin_f64(origin: Vec3, dir: Vec3, bb: &Aabb, best_t: f64, pad: f64) -> Option<f64> {
    let mut tmin = 0.0f64;
    let mut tmax = best_t;
    for (o, d, bmin, bmax) in [
        (origin.x, dir.x, bb.min.x, bb.max.x),
        (origin.y, dir.y, bb.min.y, bb.max.y),
        (origin.z, dir.z, bb.min.z, bb.max.z),
    ] {
        if d.abs() < 1e-15 {
            if o < bmin - pad || o > bmax + pad {
                return None;
            }
        } else {
            let inv = 1.0 / d;
            let mut t0 = (bmin - pad - o) * inv;
            let mut t1 = (bmax + pad - o) * inv;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            tmin = tmin.max(t0);
            tmax = tmax.min(t1);
            if tmin > tmax {
                return None;
            }
        }
    }
    (tmin <= best_t).then_some(tmin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outward_f32_rounding_encloses_exact_f64_across_scales() {
        let samples = [
            0.0,
            -0.0,
            1.0e-300,
            -1.0e-300,
            1.0e-45,
            -1.0e-45,
            f32::MIN_POSITIVE as f64,
            -(f32::MIN_POSITIVE as f64),
            1.0 / 3.0,
            -1.0 / 3.0,
            std::f64::consts::PI,
            -std::f64::consts::PI,
            1.0e20,
            -1.0e20,
            f32::MAX as f64,
            -(f32::MAX as f64),
            (f32::MAX as f64) * (1.0 + 1.0e-7),
            -(f32::MAX as f64) * (1.0 + 1.0e-7),
            1.0e60,
            -1.0e60,
        ];
        for v in samples {
            let lo = f64_to_f32_down(v) as f64;
            let hi = f64_to_f32_up(v) as f64;
            assert!(lo <= v, "down({v}) = {lo} > {v}");
            assert!(hi >= v, "up({v}) = {hi} < {v}");
        }
        assert_eq!(f64_to_f32_down(f64::INFINITY), f32::INFINITY);
        assert_eq!(f64_to_f32_up(f64::INFINITY), f32::INFINITY);
        assert_eq!(f64_to_f32_down(f64::NEG_INFINITY), f32::NEG_INFINITY);
        assert_eq!(f64_to_f32_up(f64::NEG_INFINITY), f32::NEG_INFINITY);
        assert!(f64_to_f32_down(f64::NAN).is_nan());
        assert!(f64_to_f32_up(f64::NAN).is_nan());
    }

    #[test]
    fn bvh4_overlap_and_closest_match_brute_force() {
        let boxes: Vec<Aabb> = (0..97)
            .map(|i| {
                let x = ((i * 37) % 29) as f64 * 0.5 - 7.0;
                let y = ((i * 53) % 31) as f64 * 0.5 - 7.5;
                let z = ((i * 71) % 23) as f64 * 0.5 - 5.5;
                Aabb {
                    min: Vec3::new(x, y, z),
                    max: Vec3::new(x + 0.45, y + 0.35, z + 0.55),
                }
            })
            .collect();
        let bvh = Bvh4::build(
            boxes.len(),
            |i| boxes[i],
            |i| boxes[i].min + boxes[i].max,
        );

        let q = Aabb {
            min: Vec3::new(-2.1, -1.8, -3.0),
            max: Vec3::new(3.2, 2.4, 1.7),
        };
        let mut cands = Vec::new();
        bvh.query_aabb(&q, 1e-4, &mut cands);
        for (i, bb) in boxes.iter().enumerate() {
            if bb.overlaps(&q, 1e-4) {
                assert!(
                    cands.contains(&(i as u32)),
                    "Bvh4 missed overlapping box {i}"
                );
            }
        }

        // Verify `for_each_aabb_overlap_gt` visits the exact same `j > min_idx` stream in order.
        for min_idx in [0u32, 1, 17, 48, 95, 96, 200] {
            let expected: Vec<u32> = cands.iter().copied().filter(|&j| j > min_idx).collect();
            let mut got = Vec::new();
            bvh.for_each_aabb_overlap_gt(&q, 1e-4, min_idx, |leaf| {
                for &j in leaf {
                    if j > min_idx {
                        got.push(j);
                    }
                }
            });
            assert_eq!(got, expected, "mismatch for min_idx={min_idx}");
        }

        let probe = Aabb {
            min: Vec3::new(4.123, -3.456, 2.789),
            max: Vec3::new(4.123, -3.456, 2.789),
        };
        let exact_best = boxes
            .iter()
            .map(|bb| aabb_dist_sq_f64(&probe, bb))
            .fold(f64::INFINITY, f64::min);
        let mut bvh_best = f64::INFINITY;
        bvh.traverse_closest(&probe, &mut bvh_best, false, |leaf, best| {
            for &idx in leaf {
                let d2 = aabb_dist_sq_f64(&probe, &boxes[idx as usize]);
                if d2 < *best {
                    *best = d2;
                }
            }
            false
        });
        assert!(
            (bvh_best - exact_best).abs() <= 1e-12,
            "bvh_best={bvh_best} exact_best={exact_best}"
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn bvh4_parallel_depth1_matches_sequential_bit_for_bit() {
        let boxes: Vec<Aabb> = (0..128)
            .map(|i| {
                let x = ((i * 37) % 29) as f64 * 0.5 - 7.0;
                let y = ((i * 53) % 31) as f64 * 0.5 - 7.5;
                let z = ((i * 71) % 23) as f64 * 0.5 - 5.5;
                Aabb {
                    min: Vec3::new(x, y, z),
                    max: Vec3::new(x + 0.45, y + 0.35, z + 0.55),
                }
            })
            .collect();
        let aabb_of = |i: usize| boxes[i];
        let mut seq_entries: Vec<BuildEntry> = (0..boxes.len())
            .map(|i| BuildEntry {
                center: boxes[i].min + boxes[i].max,
                idx: i as u32,
            })
            .collect();
        let mut par_entries = seq_entries.clone();

        let mut seq_nodes = Vec::new();
        let (_, seq_bb, seq_max) = Bvh4::build_rec(&mut seq_nodes, &mut seq_entries, 0, &aabb_of);
        let (par_nodes, par_bb, par_max) = Bvh4::build_parallel_depth1(&mut par_entries, &aabb_of);

        assert_eq!(seq_nodes, par_nodes);
        assert_eq!(seq_bb.min, par_bb.min);
        assert_eq!(seq_bb.max, par_bb.max);
        assert_eq!(seq_max, par_max);
        let seq_idx: Vec<u32> = seq_entries.iter().map(|e| e.idx).collect();
        let par_idx: Vec<u32> = par_entries.iter().map(|e| e.idx).collect();
        assert_eq!(seq_idx, par_idx);
    }
}
