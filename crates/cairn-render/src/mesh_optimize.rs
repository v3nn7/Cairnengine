use std::collections::{HashMap, HashSet, VecDeque};

/// Default simulated GPU post-transform vertex cache size (in vertices).
pub const DEFAULT_CACHE_SIZE: usize = 32;

/// Metrics returned by post-transform vertex cache ACMR estimation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CacheStats {
    pub cache_size: usize,
    pub triangle_count: usize,
    pub unique_vertices: usize,
    pub cache_hits: usize,
    pub cache_misses: usize,
    /// Average Cache Miss Ratio: vertex transforms per triangle (`misses / triangles`).
    /// Ideal lower bound on large regular meshes is ~0.5; worst case is 3.0.
    pub acmr: f32,
    /// Average Transform to Vertex Ratio: vertex transforms per unique vertex (`misses / unique_vertices`).
    /// Ideal lower bound is 1.0 (each unique vertex transformed once).
    pub atvr: f32,
}

impl CacheStats {
    fn from_counts(
        cache_size: usize,
        triangle_count: usize,
        unique_vertices: usize,
        cache_hits: usize,
        cache_misses: usize,
    ) -> Self {
        let acmr = if triangle_count > 0 {
            cache_misses as f32 / triangle_count as f32
        } else {
            0.0
        };
        let atvr = if unique_vertices > 0 {
            cache_misses as f32 / unique_vertices as f32
        } else {
            0.0
        };
        Self {
            cache_size,
            triangle_count,
            unique_vertices,
            cache_hits,
            cache_misses,
            acmr,
            atvr,
        }
    }

    /// Fraction of vertex lookups served from the post-transform cache (`[0.0, 1.0]`).
    pub fn hit_rate(&self) -> f32 {
        let total = self.cache_hits + self.cache_misses;
        if total == 0 {
            0.0
        } else {
            self.cache_hits as f32 / total as f32
        }
    }
}

/// Output of [`optimize_fifo_cache`], including reordered indices and before/after metrics.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshOptimizeResult {
    pub indices: Vec<u16>,
    pub before: CacheStats,
    pub after: CacheStats,
}

impl MeshOptimizeResult {
    /// Positive value indicates ACMR reduction achieved by reordering.
    pub fn acmr_improvement(&self) -> f32 {
        self.before.acmr - self.after.acmr
    }
}

struct FifoCache {
    capacity: usize,
    entries: VecDeque<u16>,
}

impl FifoCache {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            entries: VecDeque::with_capacity(capacity),
        }
    }

    fn contains(&self, vertex: u16) -> bool {
        self.entries.contains(&vertex)
    }

    /// Looks up `vertex` in the FIFO cache. Returns `true` on hit, `false` on miss.
    /// On a miss with `capacity > 0`, evicts the oldest entry if full and pushes `vertex`.
    fn access(&mut self, vertex: u16) -> bool {
        if self.capacity == 0 {
            return false;
        }
        if self.contains(vertex) {
            return true;
        }
        if self.entries.len() == self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back(vertex);
        false
    }

    /// Returns the distance from the back of the FIFO (0 = most recently added),
    /// or `None` if `vertex` is not currently cached.
    fn recency(&self, vertex: u16) -> Option<usize> {
        self.entries.iter().rev().position(|&entry| entry == vertex)
    }
}

/// Estimates post-transform vertex cache ACMR and ATVR for a `u16` triangle list
/// using a FIFO replacement policy.
///
/// Trailing indices that do not form a complete triangle (`indices.len() % 3`) are ignored.
pub fn estimate_acmr(indices: &[u16], cache_size: usize) -> CacheStats {
    let mut cache = FifoCache::new(cache_size);
    let mut unique = HashSet::new();
    let mut triangle_count = 0usize;
    let mut hits = 0usize;
    let mut misses = 0usize;

    for tri in indices.chunks_exact(3) {
        triangle_count += 1;
        for &v in tri {
            unique.insert(v);
            if cache.access(v) {
                hits += 1;
            } else {
                misses += 1;
            }
        }
    }

    CacheStats::from_counts(cache_size, triangle_count, unique.len(), hits, misses)
}

/// Estimates post-transform vertex cache ACMR and ATVR for a `u16` triangle strip
/// using a FIFO replacement policy.
///
/// When `restart_index` is `Some(marker)`, encountering `marker` resets the active strip
/// segment without flushing the vertex cache. Degenerate triangles (repeated indices) are
/// excluded from `triangle_count` while their vertex fetches still affect cache state.
pub fn estimate_strip_acmr(
    strip: &[u16],
    restart_index: Option<u16>,
    cache_size: usize,
) -> CacheStats {
    let mut cache = FifoCache::new(cache_size);
    let mut unique = HashSet::new();
    let mut triangle_count = 0usize;
    let mut hits = 0usize;
    let mut misses = 0usize;

    let mut prev0: Option<u16> = None;
    let mut prev1: Option<u16> = None;

    for &v in strip {
        if restart_index == Some(v) {
            prev0 = None;
            prev1 = None;
            continue;
        }

        unique.insert(v);
        if cache.access(v) {
            hits += 1;
        } else {
            misses += 1;
        }

        if let (Some(a), Some(b)) = (prev0, prev1)
            && a != b
            && b != v
            && a != v
        {
            triangle_count += 1;
        }

        prev0 = prev1;
        prev1 = Some(v);
    }

    CacheStats::from_counts(cache_size, triangle_count, unique.len(), hits, misses)
}

/// Reorders triangles in `indices` to improve FIFO post-transform vertex cache locality.
///
/// This is a deterministic greedy optimizer that preserves every triangle and its exact
/// winding order. Trailing indices that do not form a complete triangle are ignored.
pub fn optimize_fifo_cache(indices: &[u16], cache_size: usize) -> MeshOptimizeResult {
    let before = estimate_acmr(indices, cache_size);
    let tri_count = indices.len() / 3;

    if tri_count <= 1 || cache_size == 0 {
        let truncated = indices[..tri_count * 3].to_vec();
        let after = before;
        return MeshOptimizeResult {
            indices: truncated,
            before,
            after,
        };
    }

    let mut triangles = Vec::with_capacity(tri_count);
    let mut adjacency: HashMap<u16, Vec<usize>> = HashMap::new();

    for (ti, chunk) in indices.chunks_exact(3).enumerate() {
        let tri = [chunk[0], chunk[1], chunk[2]];
        triangles.push(tri);
        for &v in &tri {
            let list = adjacency.entry(v).or_default();
            if list.last().copied() != Some(ti) {
                list.push(ti);
            }
        }
    }

    let mut emitted = vec![false; tri_count];
    let mut remaining_valence: HashMap<u16, usize> =
        adjacency.iter().map(|(&v, list)| (v, list.len())).collect();

    let mut cache = FifoCache::new(cache_size);
    let mut out = Vec::with_capacity(tri_count * 3);
    let mut next_scan = 0usize;
    let mut candidate_stamp = vec![0u32; tri_count];
    let mut stamp = 0u32;

    for _ in 0..tri_count {
        // Collect unemitted triangles incident to vertices currently in the FIFO cache.
        stamp = stamp.wrapping_add(1);
        if stamp == 0 {
            candidate_stamp.fill(0);
            stamp = 1;
        }

        let mut best_tri: Option<usize> = None;
        let mut best_score = (0usize, 0usize, usize::MAX);

        for &cached_vertex in &cache.entries {
            if let Some(incident) = adjacency.get(&cached_vertex) {
                for &ti in incident {
                    if emitted[ti] || candidate_stamp[ti] == stamp {
                        continue;
                    }
                    candidate_stamp[ti] = stamp;

                    let tri = triangles[ti];
                    let mut cache_hits = 0usize;
                    let mut recency_sum = 0usize;
                    for &v in &tri {
                        if let Some(r) = cache.recency(v) {
                            cache_hits += 1;
                            // Favor vertices closer to the back so they stay alive longer,
                            // while prioritizing hit count first.
                            recency_sum += cache_size.saturating_sub(r);
                        }
                    }

                    // Lower remaining valence helps finish local patches before moving on.
                    let valence_sum: usize = tri
                        .iter()
                        .map(|v| remaining_valence.get(v).copied().unwrap_or(0))
                        .sum();

                    let score = (cache_hits, recency_sum, usize::MAX - valence_sum);
                    if best_tri.is_none() || score > best_score {
                        best_tri = Some(ti);
                        best_score = score;
                    }
                }
            }
        }

        let chosen = match best_tri {
            Some(ti) => ti,
            None => {
                while next_scan < tri_count && emitted[next_scan] {
                    next_scan += 1;
                }
                debug_assert!(next_scan < tri_count);
                next_scan
            }
        };

        emitted[chosen] = true;
        let tri = triangles[chosen];
        out.extend_from_slice(&tri);

        for &v in &tri {
            cache.access(v);
            if let Some(val) = remaining_valence.get_mut(&v) {
                *val = val.saturating_sub(1);
            }
        }
    }

    let after = estimate_acmr(&out, cache_size);
    MeshOptimizeResult {
        indices: out,
        before,
        after,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_grid_indices(width: usize, height: usize) -> Vec<u16> {
        let mut indices = Vec::with_capacity((width - 1) * (height - 1) * 6);
        for y in 0..(height - 1) {
            for x in 0..(width - 1) {
                let v00 = (y * width + x) as u16;
                let v10 = (y * width + x + 1) as u16;
                let v01 = ((y + 1) * width + x) as u16;
                let v11 = ((y + 1) * width + x + 1) as u16;
                indices.extend_from_slice(&[v00, v10, v01]);
                indices.extend_from_slice(&[v10, v11, v01]);
            }
        }
        indices
    }

    fn scramble_triangles(indices: &[u16]) -> Vec<u16> {
        let tris: Vec<[u16; 3]> = indices
            .chunks_exact(3)
            .map(|c| [c[0], c[1], c[2]])
            .collect();
        let n = tris.len();
        // Deterministic coprime stride permutation over triangles.
        let mut order: Vec<usize> = (0..n).collect();
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        for i in (1..n).rev() {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let j = ((seed >> 33) as usize) % (i + 1);
            order.swap(i, j);
        }
        let mut out = Vec::with_capacity(indices.len());
        for idx in order {
            out.extend_from_slice(&tris[idx]);
        }
        out
    }

    fn sorted_triangles(indices: &[u16]) -> Vec<[u16; 3]> {
        let mut tris: Vec<[u16; 3]> = indices
            .chunks_exact(3)
            .map(|c| [c[0], c[1], c[2]])
            .collect();
        tris.sort_unstable();
        tris
    }

    #[test]
    fn estimate_empty_and_partial() {
        let stats = estimate_acmr(&[], DEFAULT_CACHE_SIZE);
        assert_eq!(stats.triangle_count, 0);
        assert_eq!(stats.unique_vertices, 0);
        assert_eq!(stats.cache_hits, 0);
        assert_eq!(stats.cache_misses, 0);
        assert_eq!(stats.acmr, 0.0);
        assert_eq!(stats.atvr, 0.0);
        assert_eq!(stats.hit_rate(), 0.0);

        let partial = estimate_acmr(&[0, 1], DEFAULT_CACHE_SIZE);
        assert_eq!(partial.triangle_count, 0);
        assert_eq!(partial.cache_misses, 0);
    }

    #[test]
    fn estimate_single_triangle_and_zero_cache() {
        let stats = estimate_acmr(&[0, 1, 2], 16);
        assert_eq!(stats.triangle_count, 1);
        assert_eq!(stats.unique_vertices, 3);
        assert_eq!(stats.cache_misses, 3);
        assert_eq!(stats.cache_hits, 0);
        assert!((stats.acmr - 3.0).abs() < 1e-6);
        assert!((stats.atvr - 1.0).abs() < 1e-6);

        let zero_cache = estimate_acmr(&[0, 1, 2, 0, 2, 3], 0);
        assert_eq!(zero_cache.cache_hits, 0);
        assert_eq!(zero_cache.cache_misses, 6);
        assert!((zero_cache.acmr - 3.0).abs() < 1e-6);
    }

    #[test]
    fn estimate_shared_quad_fifo_hits() {
        let quad = [0, 1, 2, 0, 2, 3];
        let stats = estimate_acmr(&quad, 4);
        assert_eq!(stats.triangle_count, 2);
        assert_eq!(stats.unique_vertices, 4);
        assert_eq!(stats.cache_hits, 2);
        assert_eq!(stats.cache_misses, 4);
        assert!((stats.acmr - 2.0).abs() < 1e-6);
        assert!((stats.atvr - 1.0).abs() < 1e-6);
        assert!((stats.hit_rate() - (2.0 / 6.0)).abs() < 1e-6);
    }

    #[test]
    fn estimate_strip_with_restart() {
        // Two separate quads joined with restart index 0xFFFF.
        let strip = [0, 1, 2, 3, u16::MAX, 4, 5, 6, 7];
        let stats = estimate_strip_acmr(&strip, Some(u16::MAX), 16);
        assert_eq!(stats.triangle_count, 4);
        assert_eq!(stats.unique_vertices, 8);
        assert_eq!(stats.cache_misses, 8);
        assert_eq!(stats.cache_hits, 0);
        assert!((stats.acmr - 2.0).abs() < 1e-6);
        assert!((stats.atvr - 1.0).abs() < 1e-6);
    }

    #[test]
    fn optimize_improves_scrambled_grid_acmr() {
        let grid = build_grid_indices(16, 16);
        let scrambled = scramble_triangles(&grid);
        let result = optimize_fifo_cache(&scrambled, DEFAULT_CACHE_SIZE);

        assert_eq!(result.indices.len(), scrambled.len());
        assert_eq!(
            sorted_triangles(&result.indices),
            sorted_triangles(&scrambled)
        );
        assert!(
            result.after.acmr < result.before.acmr,
            "expected ACMR improvement, got before={} after={}",
            result.before.acmr,
            result.after.acmr
        );
        assert!(result.acmr_improvement() > 0.5);
        assert!(
            result.after.acmr < 1.2,
            "unexpectedly high ACMR: {}",
            result.after.acmr
        );
    }

    #[test]
    fn optimize_handles_disconnected_degenerate_and_duplicates() {
        let indices = vec![
            0, 1, 2, // component A
            10, 11, 12, // component B
            5, 5, 5, // degenerate
            0, 1, 2, // duplicate of component A
            12, 13, 10, // shares edge with B
        ];
        let result = optimize_fifo_cache(&indices, 8);
        assert_eq!(
            sorted_triangles(&result.indices),
            sorted_triangles(&indices)
        );
        assert_eq!(result.after.triangle_count, 5);
    }

    #[test]
    fn optimize_edge_cases() {
        let empty = optimize_fifo_cache(&[], DEFAULT_CACHE_SIZE);
        assert!(empty.indices.is_empty());
        assert_eq!(empty.before.acmr, 0.0);
        assert_eq!(empty.after.acmr, 0.0);

        let single = optimize_fifo_cache(&[3, 1, 2], DEFAULT_CACHE_SIZE);
        assert_eq!(single.indices, vec![3, 1, 2]);

        let zero_cache = optimize_fifo_cache(&[0, 1, 2, 3, 4, 5], 0);
        assert_eq!(zero_cache.indices, vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(zero_cache.after.acmr, zero_cache.before.acmr);
    }
}
