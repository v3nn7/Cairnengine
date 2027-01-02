//! A scrolling XZ window over the existing diffuse transport baker.
//! See README.md for the snapshot, upload and shader composition contract.

mod gpu;
pub use gpu::Upload;

use crate::experimental_transport::{Baker, Grid, GridError, PROBE_BYTES, Scene};
use cairn_scene::world_streaming::{ChunkCoord, WorldStreaming};
use glam::{UVec3, Vec3};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Half-width of the GPU window in world chunks.
    pub radius: u32,
    /// Samples per chunk along X and Z. Spacing is chunk_size / side.
    pub side: u32,
    /// Vertical samples, using the same spacing as X and Z.
    pub layers: u32,
    /// World height at the lowest probe center.
    pub first_y: f32,
    /// Extra CPU pages retained outside the active window, including partial bakes.
    pub warm_pages: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub active_pages: usize,
    pub warm_pages: usize,
    pub pending_bake: usize,
    /// Captured records still awaiting upload.
    pub pending_upload: usize,
    /// Records addressable by the next draw after flush, including invalid captures.
    pub published: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    coord: ChunkCoord,
    revision: u64,
    logical: usize,
    base: u32,
}

struct Page {
    grid: Grid,
    revision: u64,
    // Grid::update writes the contiguous prefix [0, ready). The shader may
    // access only [0, published), which can lag by an arbitrary number of ticks.
    ready: usize,
    published: usize,
    last_used: u64,
}

pub struct ProbeStream {
    config: Config,
    chunk_size: f32,
    step: f32,
    width: u32,
    per_page: u32,
    records: u32,
    center: Option<ChunkCoord>,
    revision: Option<u64>,
    epoch: u64,
    targets: Vec<Target>,
    next_bake: usize,
    pending_upload: bool,
    pages: BTreeMap<ChunkCoord, Page>,
    // Transport header, logical page table and padding to the probe alignment.
    metadata: Vec<[u32; 2]>,
    dirty: bool,
}

impl ProbeStream {
    /// max_binding_bytes is the smaller of the buffer and storage binding limits.
    pub fn new(
        config: Config,
        world: &WorldStreaming,
        max_binding_bytes: u64,
    ) -> Result<Self, GridError> {
        let chunk_size = world.chunk_size();
        let step = chunk_size / config.side as f32;
        if config.side < 2 || config.layers < 2 || !step.is_finite() || step <= 0.0 {
            return Err(GridError::InvalidGeometry);
        }
        let width = config
            .radius
            .checked_mul(2)
            .and_then(|n| n.checked_add(1))
            .ok_or(GridError::BindingTooLarge)?;
        let slots = width.checked_mul(width).ok_or(GridError::BindingTooLarge)?;
        let per_page = config
            .side
            .checked_mul(config.side)
            .and_then(|n| n.checked_mul(config.layers))
            .ok_or(GridError::BindingTooLarge)?;
        let records = slots
            .checked_mul(per_page)
            .ok_or(GridError::BindingTooLarge)?;
        let pairs = 4 + (slots as usize).next_multiple_of(2);
        let bytes = pairs as u64 * 8 + u64::from(records) * PROBE_BYTES;
        if bytes > max_binding_bytes || bytes > usize::MAX as u64 {
            return Err(GridError::BindingTooLarge);
        }
        let mut metadata = Vec::new();
        metadata
            .try_reserve_exact(pairs)
            .map_err(|_| GridError::AllocationFailed)?;
        metadata.resize(pairs, [0; 2]);
        let stream = Self {
            config,
            chunk_size,
            step,
            width,
            per_page,
            records,
            center: None,
            revision: None,
            epoch: 0,
            targets: Vec::new(),
            next_bake: 0,
            pending_upload: false,
            pages: BTreeMap::new(),
            metadata,
            dirty: true,
        };
        stream.window(ChunkCoord::new(0, 0))?;
        Ok(stream)
    }

    fn origin(&self, coord: ChunkCoord) -> Vec3 {
        coord.world_origin(self.chunk_size)
            + Vec3::new(0.5 * self.step, self.config.first_y, 0.5 * self.step)
    }

    // Reject a window crossing the i32 domain or beyond f32 probe resolution
    // before modifying any resident data.
    fn window(&self, center: ChunkCoord) -> Result<(ChunkCoord, Vec3), GridError> {
        let radius = self.config.radius as i32;
        let corner = |delta| -> Result<_, GridError> {
            Ok(ChunkCoord::new(
                center
                    .x
                    .checked_add(delta)
                    .ok_or(GridError::InvalidGeometry)?,
                center
                    .z
                    .checked_add(delta)
                    .ok_or(GridError::InvalidGeometry)?,
            ))
        };
        let min = corner(-radius)?;
        let first = self.origin(min);
        let side = self.config.side;
        let extent = UVec3::new(side - 1, self.config.layers - 1, side - 1);
        let last = self.origin(corner(radius)?) + extent.as_vec3() * self.step;
        if !first.is_finite()
            || !last.is_finite()
            || (first + self.step).cmple(first).any()
            || (last - self.step).cmpge(last).any()
        {
            return Err(GridError::InvalidGeometry);
        }
        Ok((min, first))
    }

    /// Call after WorldStreaming::update and whenever snapshot availability changes.
    /// Bump revision for global lighting, quality or world changes. The callback
    /// supplies a local dependency revision, or None until the scene is ready.
    pub fn sync(
        &mut self,
        world: &WorldStreaming,
        revision: u64,
        mut page_revision: impl FnMut(ChunkCoord) -> Option<u64>,
    ) -> Result<(), GridError> {
        if world.chunk_size() != self.chunk_size {
            return Err(GridError::InvalidGeometry);
        }
        let center = world.current_center();
        let mut targets = Vec::new();
        let mut origin = Vec3::ZERO;
        if let Some(center) = center {
            let (min, first) = self.window(center)?;
            origin = first;
            let w = self.width;
            for z in 0..w {
                for x in 0..w {
                    let coord = ChunkCoord::new(min.x + x as i32, min.z + z as i32);
                    if !world.is_loaded(coord) {
                        continue;
                    }
                    let Some(local) = page_revision(coord) else {
                        continue;
                    };
                    // Each coordinate in a square window has a unique
                    // residue pair, stable even when crossing world zero.
                    let wrap = |v: i32| v.rem_euclid(w as i32) as u32;
                    let slot = wrap(coord.x) + w * wrap(coord.z);
                    targets.push(Target {
                        coord,
                        revision: local,
                        logical: (x + w * z) as usize,
                        base: slot * self.per_page,
                    });
                }
            }
            targets.sort_unstable_by_key(|t| {
                let dx = t.coord.x.abs_diff(center.x);
                let dz = t.coord.z.abs_diff(center.z);
                (dx * dx + dz * dz, t.coord)
            });
        }
        if self.revision != Some(revision) {
            self.pages.clear();
        } else if self.center == center && self.targets == targets {
            return Ok(());
        }
        self.epoch = self.epoch.wrapping_add(1);
        for target in &targets {
            if let Some(page) = self.pages.get_mut(&target.coord) {
                if page.revision == target.revision {
                    page.last_used = self.epoch;
                } else {
                    self.pages.remove(&target.coord);
                }
            }
        }
        // Keep the most recently used inactive pages. Forget their publication
        // immediately because the physical slot is free to serve another chunk.
        let mut cold = Vec::new();
        for (&coord, page) in &mut self.pages {
            if page.last_used != self.epoch {
                page.published = 0;
                cold.push((page.last_used, coord));
            }
        }
        let evict = cold.len().saturating_sub(self.config.warm_pages);
        if evict > 0 {
            cold.sort_unstable();
            for &(_, coord) in &cold[..evict] {
                self.pages.remove(&coord);
            }
        }
        self.center = center;
        self.revision = Some(revision);
        self.targets = targets;
        self.next_bake = 0;
        let span = self.width * self.config.side;
        self.metadata[0] = [origin.x.to_bits(), origin.y.to_bits()];
        self.metadata[1] = [origin.z.to_bits(), self.step.to_bits()];
        self.metadata[2] = [span, self.config.layers];
        self.metadata[3] = [span, self.records];
        self.dirty = true;
        Ok(())
    }

    /// Allocate on first use and capture near pages first. All pages share the
    /// caller's Baker and Scene (including the BVH). No per-page scene copies.
    pub fn bake(
        &mut self,
        max_probes: usize,
        baker: &Baker,
        scene: &(impl Scene + Sync),
    ) -> Result<usize, GridError> {
        let mut remaining = max_probes;
        let side = self.config.side;
        let dims = UVec3::new(side, self.config.layers, side);
        let byte_limit = self.byte_len();
        while remaining > 0 && self.next_bake < self.targets.len() {
            let target = self.targets[self.next_bake];
            let origin = self.origin(target.coord);
            let page = match self.pages.entry(target.coord) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => entry.insert(Page {
                    grid: Grid::new(origin, self.step, dims, byte_limit)?,
                    revision: target.revision,
                    ready: 0,
                    published: 0,
                    last_used: self.epoch,
                }),
            };
            let count = remaining.min(page.grid.probe_count() - page.ready);
            if count > 0 {
                let end = page.ready + count;
                page.grid.update(page.ready..end, baker, scene)?;
                page.ready = end;
                remaining -= count;
                self.pending_upload = true;
            }
            if page.ready == page.grid.probe_count() {
                self.next_bake += 1;
            }
        }
        Ok(max_probes - remaining)
    }

    pub fn progress(&self) -> Progress {
        let mut result = Progress {
            active_pages: self.targets.len(),
            warm_pages: self.pages.len(),
            pending_bake: self.targets.len() * self.per_page as usize,
            ..Progress::default()
        };
        for target in &self.targets {
            if let Some(page) = self.pages.get(&target.coord) {
                result.warm_pages -= 1;
                result.pending_bake -= page.ready;
                result.pending_upload += page.ready - page.published;
                result.published += page.published;
            }
        }
        result
    }
}

#[cfg(test)]
mod tests;
