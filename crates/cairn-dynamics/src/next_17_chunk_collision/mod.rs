//! Incremental staging of TerrainFrame solid volumes for the scene physics solver.
//! One adapter per ordered TerrainRuntime stream. See README.md for the host binding.

mod scene;

use cairn_scene::scene::Entity;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

pub type ChunkPos = [i32; 3];
/// Local occupied cells, lower corner inclusive and upper corner exclusive.
pub type LocalBounds = ([u8; 3], [u8; 3]);

/// The cheap part of ChunkPayload. The adapter never reads surface indices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkInfo {
    pub coord: ChunkPos,
    pub origin: [i32; 3],
    pub version: u64,
    pub boxes: usize,
}

/// Per call. Unloads and empty replacements bypass all three limits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CollisionBudget {
    /// Maximum distinct nonempty chunks to visit, including blocked publications.
    pub chunks: usize,
    /// Maximum number of local boxes to read, including invalid ones.
    pub boxes: usize,
    /// Maximum number of detached proxy entities to destroy.
    pub retire: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidChunk {
    Header(ChunkInfo),
    Bounds { chunk: ChunkInfo, index: usize },
}

/// Consume these deltas before issuing draws or stepping physics. The payloads
/// are the original Arcs, so the renderer can bind the exact version published.
#[must_use]
#[derive(Debug)]
pub struct CollisionFrame<P> {
    pub removed: Vec<ChunkPos>,
    pub replaced: Vec<Arc<P>>,
    /// Previously published versions detached by an unload or replacement.
    pub retired: Vec<ChunkInfo>,
    /// Unpublished versions superseded or unloaded during staging.
    pub cancelled: Vec<ChunkInfo>,
    pub rejected: Vec<InvalidChunk>,
    pub chunks_visited: usize,
    pub boxes_read: usize,
    pub boxes_reused: usize,
    pub boxes_freed: usize,
    pub pending_chunks: usize,
    pub retired_boxes: usize,
}

struct Batch {
    info: ChunkInfo,
    proxies: Vec<Entity>,
}

struct Job<P> {
    payload: Arc<P>,
    batch: Batch,
}

/// The accessors keep cairn-dynamics independent of a second engine dylib.
/// Both must describe the same immutable payload. Bounds are local [min, max).
pub struct ChunkCollision<P> {
    edge: u8,
    inspect: fn(&P) -> ChunkInfo,
    bounds: fn(&P, usize) -> LocalBounds,
    last_version: Option<u64>,
    live: BTreeMap<ChunkPos, Batch>,
    live_boxes: usize,
    jobs: BTreeMap<ChunkPos, Job<P>>,
    order: VecDeque<ChunkPos>,
    retired: VecDeque<Vec<Entity>>,
    retired_boxes: usize,
}

impl<P> ChunkCollision<P> {
    /// Pass CHUNK_SIZE as edge. One voxel is one scene unit.
    pub fn new(
        edge: u8,
        inspect: fn(&P) -> ChunkInfo,
        bounds: fn(&P, usize) -> LocalBounds,
    ) -> Self {
        assert!(edge > 0, "a chunk must have positive size");
        Self {
            edge,
            inspect,
            bounds,
            last_version: None,
            live: BTreeMap::new(),
            live_boxes: 0,
            jobs: BTreeMap::new(),
            order: VecDeque::new(),
            retired: VecDeque::new(),
            retired_boxes: 0,
        }
    }

    #[must_use]
    pub fn active(&self, coord: ChunkPos) -> Option<ChunkInfo> {
        self.live.get(&coord).map(|batch| batch.info)
    }

    #[must_use]
    pub fn active_boxes(&self) -> usize {
        self.live_boxes
    }

    /// Synchronous teardown when replacing a world or restoring a snapshot.
    /// The next TerrainRuntime starts its own version sequence.
    pub fn reset(&mut self) {
        *self = Self::new(self.edge, self.inspect, self.bounds);
    }

    /// Feed each ordered TerrainFrame once. To continue working call this with
    /// empty slices. A later removal also cancels a fully built waiting job.
    ///
    /// `ready` is a read-only readiness check on a complete, nonempty payload.
    /// Returning false keeps the old batch active and retries on a later visit.
    /// Empty replacements and unloads require no upload and clear immediately.
    pub fn update(
        &mut self,
        removed: &[ChunkPos],
        replaced: &[Arc<P>],
        budget: CollisionBudget,
        mut ready: impl FnMut(&P) -> bool,
    ) -> CollisionFrame<P> {
        let mut frame = self.ingest(removed, replaced);
        let visits = self.order.len().min(budget.chunks);
        'visits: for _ in 0..visits {
            if frame.boxes_read == budget.boxes {
                break;
            }
            let coord = self.order.pop_front().expect("unique queued job");
            let mut job = self.jobs.remove(&coord).expect("queued job exists");
            frame.chunks_visited += 1;
            let info = job.batch.info;
            while job.batch.proxies.len() < info.boxes && frame.boxes_read < budget.boxes {
                let index = job.batch.proxies.len();
                let (min, max) = (self.bounds)(&job.payload, index);
                frame.boxes_read += 1;
                if (0..3).any(|i| min[i] >= max[i] || max[i] > self.edge) {
                    frame
                        .rejected
                        .push(InvalidChunk::Bounds { chunk: info, index });
                    self.retire(job.batch);
                    continue 'visits;
                }
                let recycled = self.recycle();
                frame.boxes_reused += usize::from(recycled.is_some());
                job.batch.proxies.push(scene::proxy(recycled, min, max));
            }
            if job.batch.proxies.len() == info.boxes && ready(&job.payload) {
                // Exclusive access, one map swap. No partial batch is visible
                // to the solver, and no retired batch can re-enter the scene.
                self.live_boxes += info.boxes;
                if let Some(old) = self.live.insert(coord, job.batch) {
                    frame.retired.push(old.info);
                    self.live_boxes -= old.info.boxes;
                    self.retire(old);
                }
                frame.replaced.push(job.payload);
            } else {
                self.jobs.insert(coord, job);
                self.order.push_back(coord);
            }
        }

        frame.boxes_freed = self.collect(budget.retire);
        frame.pending_chunks = self.jobs.len();
        frame.retired_boxes = self.retired_boxes;
        frame
    }

    fn ingest(&mut self, removed: &[ChunkPos], replaced: &[Arc<P>]) -> CollisionFrame<P> {
        let unloaded: BTreeSet<_> = removed.iter().copied().collect();
        let mut frame = CollisionFrame {
            removed: unloaded.iter().copied().collect(),
            replaced: Vec::new(),
            retired: Vec::new(),
            cancelled: Vec::new(),
            rejected: Vec::new(),
            chunks_visited: 0,
            boxes_read: 0,
            boxes_reused: 0,
            boxes_freed: 0,
            pending_chunks: 0,
            retired_boxes: 0,
        };

        for coord in &unloaded {
            self.cancel(*coord, &mut frame);
            self.detach(*coord, &mut frame);
        }

        // TerrainRuntime has a global monotonic serial. Compare against the
        // previous frame only, so an unsorted input batch cannot hide a sibling.
        // This also rejects replays after unload without accumulating tombstones.
        let floor = self.last_version;
        let mut newest = BTreeMap::<ChunkPos, (ChunkInfo, &Arc<P>)>::new();
        for payload in replaced {
            let info = (self.inspect)(payload);
            if floor.is_some_and(|v| info.version <= v) {
                continue;
            }
            self.last_version = Some(self.last_version.unwrap_or(0).max(info.version));
            if unloaded.contains(&info.coord)
                || newest
                    .get(&info.coord)
                    .is_some_and(|(prev, _)| prev.version >= info.version)
            {
                continue;
            }
            newest.insert(info.coord, (info, payload));
        }

        let mut incoming: Vec<_> = newest.into_values().collect();
        incoming.sort_unstable_by_key(|(info, _)| (info.version, info.coord));
        for (info, payload) in incoming {
            let queued = self.cancel(info.coord, &mut frame);
            if info.boxes > usize::from(self.edge).pow(3)
                || (0..3).any(|i| {
                    info.coord[i].checked_mul(i32::from(self.edge)) != Some(info.origin[i])
                })
            {
                frame.rejected.push(InvalidChunk::Header(info));
                continue;
            }
            if info.boxes == 0 {
                self.detach(info.coord, &mut frame);
                frame.replaced.push(Arc::clone(payload));
                continue;
            }
            if !queued {
                self.order.push_back(info.coord);
            }
            self.jobs.insert(
                info.coord,
                Job {
                    payload: Arc::clone(payload),
                    batch: Batch {
                        info,
                        proxies: Vec::new(),
                    },
                },
            );
        }
        if self.jobs.len() != self.order.len() {
            self.order.retain(|key| self.jobs.contains_key(key));
        }
        frame
    }

    fn cancel(&mut self, coord: ChunkPos, frame: &mut CollisionFrame<P>) -> bool {
        if let Some(job) = self.jobs.remove(&coord) {
            frame.cancelled.push(job.batch.info);
            self.retire(job.batch);
            true
        } else {
            false
        }
    }

    fn detach(&mut self, coord: ChunkPos, frame: &mut CollisionFrame<P>) {
        if let Some(old) = self.live.remove(&coord) {
            frame.retired.push(old.info);
            self.live_boxes -= old.info.boxes;
            self.retire(old);
        }
    }

    fn retire(&mut self, batch: Batch) {
        if !batch.proxies.is_empty() {
            self.retired_boxes += batch.proxies.len();
            self.retired.push_back(batch.proxies);
        }
    }

    // Only detached entities are reusable. Their IDs and translations are
    // assigned afresh on each step. Reuse is charged to the box build budget.
    fn recycle(&mut self) -> Option<Entity> {
        let batch = self.retired.front_mut()?;
        let proxy = batch.pop().expect("retired batches are nonempty");
        if batch.is_empty() {
            self.retired.pop_front();
        }
        self.retired_boxes -= 1;
        Some(proxy)
    }

    /// Reclaim detached memory without visiting pending jobs or touching physics.
    pub fn collect(&mut self, limit: usize) -> usize {
        let mut freed = 0;
        while freed < limit {
            let Some(batch) = self.retired.front_mut() else {
                break;
            };
            let n = batch.len().min(limit - freed);
            batch.truncate(batch.len() - n);
            freed += n;
            if batch.is_empty() {
                self.retired.pop_front();
            }
        }
        self.retired_boxes -= freed;
        freed
    }
}

#[cfg(test)]
mod tests;
