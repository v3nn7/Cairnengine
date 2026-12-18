//! Deterministic chunk-based world streaming planner around a moving world position.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Integer XZ grid coordinate identifying a streamable world chunk.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct ChunkCoord {
    pub x: i32,
    pub z: i32,
}

impl ChunkCoord {
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }

    /// Maps a world-space position to its enclosing chunk coordinate on the XZ plane.
    pub fn from_world_pos(pos: Vec3, chunk_size: f32) -> Self {
        let size = chunk_size.max(0.01);
        Self {
            x: (pos.x / size).floor() as i32,
            z: (pos.z / size).floor() as i32,
        }
    }

    /// Returns the world-space minimum corner `(x, 0, z)` of this chunk.
    pub fn world_origin(self, chunk_size: f32) -> Vec3 {
        let size = chunk_size.max(0.01);
        Vec3::new(self.x as f32 * size, 0.0, self.z as f32 * size)
    }

    /// Returns the world-space center of this chunk on the XZ plane (`y = 0.0`).
    pub fn world_center(self, chunk_size: f32) -> Vec3 {
        let size = chunk_size.max(0.01);
        Vec3::new(
            (self.x as f32 + 0.5) * size,
            0.0,
            (self.z as f32 + 0.5) * size,
        )
    }

    /// Returns the Chebyshev (grid square) distance between two chunk coordinates.
    pub fn chebyshev_distance(self, other: Self) -> u32 {
        let dx = self.x.abs_diff(other.x);
        let dz = self.z.abs_diff(other.z);
        dx.max(dz)
    }

    /// Canonical deterministic identifier string for this chunk (e.g. `chunk_-2_3`).
    pub fn id(self) -> String {
        format!("chunk_{}_{}", self.x, self.z)
    }
}

/// Result of planning or applying a streaming update around a world position.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StreamingDelta {
    pub center: ChunkCoord,
    /// Chunks that entered the load radius (sorted deterministically).
    pub loaded: Vec<ChunkCoord>,
    /// Chunks that exited the load radius (sorted deterministically).
    pub unloaded: Vec<ChunkCoord>,
}

impl StreamingDelta {
    /// Returns `true` if no chunks were loaded or unloaded.
    pub fn is_empty(&self) -> bool {
        self.loaded.is_empty() && self.unloaded.is_empty()
    }

    /// Canonical string IDs for newly loaded chunks in deterministic order.
    pub fn loaded_ids(&self) -> Vec<String> {
        self.loaded.iter().map(|c| c.id()).collect()
    }

    /// Canonical string IDs for newly unloaded chunks in deterministic order.
    pub fn unloaded_ids(&self) -> Vec<String> {
        self.unloaded.iter().map(|c| c.id()).collect()
    }
}

/// Tracks loaded world chunks and computes deterministic load/unload deltas
/// for a square (Chebyshev) chunk radius around a world position.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldStreaming {
    chunk_size: f32,
    load_radius: i32,
    loaded_chunks: BTreeSet<ChunkCoord>,
    current_center: Option<ChunkCoord>,
}

impl WorldStreaming {
    /// Creates a new streaming planner with chunk edge length `chunk_size` (clamped to `>= 0.01`)
    /// and Chebyshev `load_radius` in chunks (clamped to `>= 0`).
    pub fn new(chunk_size: f32, load_radius: i32) -> Self {
        Self {
            chunk_size: chunk_size.max(0.01),
            load_radius: load_radius.max(0),
            loaded_chunks: BTreeSet::new(),
            current_center: None,
        }
    }

    pub fn chunk_size(&self) -> f32 {
        self.chunk_size
    }

    pub fn load_radius(&self) -> i32 {
        self.load_radius
    }

    /// Updates the chunk load radius (clamped to `>= 0`). Call [`Self::update`] to apply.
    pub fn set_load_radius(&mut self, load_radius: i32) {
        self.load_radius = load_radius.max(0);
    }

    pub fn current_center(&self) -> Option<ChunkCoord> {
        self.current_center
    }

    pub fn coord_for_position(&self, world_pos: Vec3) -> ChunkCoord {
        ChunkCoord::from_world_pos(world_pos, self.chunk_size)
    }

    pub fn loaded_chunks(&self) -> &BTreeSet<ChunkCoord> {
        &self.loaded_chunks
    }

    /// Canonical string IDs of all currently loaded chunks in deterministic order.
    pub fn loaded_chunk_ids(&self) -> Vec<String> {
        self.loaded_chunks.iter().map(|c| c.id()).collect()
    }

    pub fn is_loaded(&self, coord: ChunkCoord) -> bool {
        self.loaded_chunks.contains(&coord)
    }

    pub fn loaded_count(&self) -> usize {
        self.loaded_chunks.len()
    }

    fn desired_chunks_for_center(&self, center: ChunkCoord) -> BTreeSet<ChunkCoord> {
        let mut desired = BTreeSet::new();
        for dx in -self.load_radius..=self.load_radius {
            for dz in -self.load_radius..=self.load_radius {
                desired.insert(ChunkCoord::new(
                    center.x.saturating_add(dx),
                    center.z.saturating_add(dz),
                ));
            }
        }
        desired
    }

    /// Computes the load/unload delta for `world_pos` without mutating internal state.
    pub fn plan(&self, world_pos: Vec3) -> StreamingDelta {
        let center = self.coord_for_position(world_pos);
        let desired = self.desired_chunks_for_center(center);
        let loaded = desired.difference(&self.loaded_chunks).copied().collect();
        let unloaded = self.loaded_chunks.difference(&desired).copied().collect();
        StreamingDelta {
            center,
            loaded,
            unloaded,
        }
    }

    /// Updates internal loaded chunk state around `world_pos` and returns the deterministic delta.
    pub fn update(&mut self, world_pos: Vec3) -> StreamingDelta {
        let center = self.coord_for_position(world_pos);
        let desired = self.desired_chunks_for_center(center);
        let loaded = desired.difference(&self.loaded_chunks).copied().collect();
        let unloaded = self.loaded_chunks.difference(&desired).copied().collect();
        self.loaded_chunks = desired;
        self.current_center = Some(center);
        StreamingDelta {
            center,
            loaded,
            unloaded,
        }
    }

    /// Unloads all currently loaded chunks and clears the tracked center.
    pub fn force_unload_all(&mut self) -> Vec<ChunkCoord> {
        let unloaded: Vec<ChunkCoord> = self.loaded_chunks.iter().copied().collect();
        self.loaded_chunks.clear();
        self.current_center = None;
        unloaded
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_coord_handles_positive_and_negative_world_positions() {
        assert_eq!(
            ChunkCoord::from_world_pos(Vec3::new(0.0, 5.0, 0.0), 16.0),
            ChunkCoord::new(0, 0)
        );
        assert_eq!(
            ChunkCoord::from_world_pos(Vec3::new(15.9, 0.0, 16.0), 16.0),
            ChunkCoord::new(0, 1)
        );
        assert_eq!(
            ChunkCoord::from_world_pos(Vec3::new(-0.1, 0.0, -16.1), 16.0),
            ChunkCoord::new(-1, -2)
        );
        let coord = ChunkCoord::new(-2, 3);
        assert_eq!(coord.world_origin(10.0), Vec3::new(-20.0, 0.0, 30.0));
        assert_eq!(coord.world_center(10.0), Vec3::new(-15.0, 0.0, 35.0));
        assert_eq!(coord.id(), "chunk_-2_3");
        assert_eq!(coord.chebyshev_distance(ChunkCoord::new(1, 2)), 3);
    }

    #[test]
    fn update_loads_square_radius_and_tracks_delta_deterministically() {
        let mut streaming = WorldStreaming::new(10.0, 1);
        assert_eq!(streaming.loaded_count(), 0);
        assert_eq!(streaming.current_center(), None);

        let initial = streaming.update(Vec3::new(2.0, 0.0, 3.0));
        assert_eq!(initial.center, ChunkCoord::new(0, 0));
        assert_eq!(initial.loaded.len(), 9);
        assert!(initial.unloaded.is_empty());
        assert_eq!(streaming.loaded_count(), 9);
        assert!(streaming.is_loaded(ChunkCoord::new(-1, -1)));
        assert!(streaming.is_loaded(ChunkCoord::new(1, 1)));
        assert!(!streaming.is_loaded(ChunkCoord::new(2, 0)));

        // Moving within the same chunk produces an empty delta.
        let stay = streaming.update(Vec3::new(9.5, 42.0, 0.5));
        assert!(stay.is_empty());
        assert_eq!(stay.center, ChunkCoord::new(0, 0));

        // Moving +1 chunk on X unloads x=-1 column and loads x=2 column in sorted order.
        let step = streaming.update(Vec3::new(11.0, 0.0, 5.0));
        assert_eq!(step.center, ChunkCoord::new(1, 0));
        assert_eq!(
            step.loaded,
            vec![
                ChunkCoord::new(2, -1),
                ChunkCoord::new(2, 0),
                ChunkCoord::new(2, 1),
            ]
        );
        assert_eq!(
            step.unloaded,
            vec![
                ChunkCoord::new(-1, -1),
                ChunkCoord::new(-1, 0),
                ChunkCoord::new(-1, 1),
            ]
        );
        assert_eq!(
            step.loaded_ids(),
            vec!["chunk_2_-1", "chunk_2_0", "chunk_2_1"]
        );
        assert_eq!(
            step.unloaded_ids(),
            vec!["chunk_-1_-1", "chunk_-1_0", "chunk_-1_1"]
        );
        assert_eq!(streaming.loaded_count(), 9);
        assert_eq!(streaming.current_center(), Some(ChunkCoord::new(1, 0)));
    }

    #[test]
    fn plan_is_pure_and_matches_subsequent_update() {
        let mut streaming = WorldStreaming::new(8.0, 1);
        streaming.update(Vec3::ZERO);

        let target = Vec3::new(24.0, 0.0, 24.0);
        let planned = streaming.plan(target);
        assert_eq!(streaming.current_center(), Some(ChunkCoord::new(0, 0)));
        assert_eq!(planned.loaded.len(), 9);
        assert_eq!(planned.unloaded.len(), 9);

        let applied = streaming.update(target);
        assert_eq!(applied, planned);
        assert_eq!(streaming.current_center(), Some(ChunkCoord::new(3, 3)));
    }

    #[test]
    fn radius_change_and_force_unload_work_cleanly() {
        let mut streaming = WorldStreaming::new(16.0, 0);
        let d0 = streaming.update(Vec3::ZERO);
        assert_eq!(d0.loaded, vec![ChunkCoord::new(0, 0)]);

        streaming.set_load_radius(1);
        let d1 = streaming.update(Vec3::ZERO);
        assert_eq!(d1.loaded.len(), 8);
        assert!(d1.unloaded.is_empty());
        assert_eq!(streaming.loaded_count(), 9);

        streaming.set_load_radius(-5);
        assert_eq!(streaming.load_radius(), 0);
        let d2 = streaming.update(Vec3::ZERO);
        assert!(d2.loaded.is_empty());
        assert_eq!(d2.unloaded.len(), 8);

        let cleared = streaming.force_unload_all();
        assert_eq!(cleared, vec![ChunkCoord::new(0, 0)]);
        assert_eq!(streaming.loaded_count(), 0);
        assert_eq!(streaming.current_center(), None);
        assert!(streaming.loaded_chunk_ids().is_empty());
    }

    #[test]
    fn state_is_serializable_and_deterministic() {
        let mut a = WorldStreaming::new(32.0, 2);
        let mut b = WorldStreaming::new(32.0, 2);
        let da = a.update(Vec3::new(-40.0, 0.0, 10.0));
        let db = b.update(Vec3::new(-40.0, 0.0, 10.0));
        assert_eq!(da, db);
        assert_eq!(a.loaded_chunk_ids(), b.loaded_chunk_ids());

        let json = serde_json::to_string(&a).unwrap();
        let restored: WorldStreaming = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.chunk_size(), 32.0);
        assert_eq!(restored.load_radius(), 2);
        assert_eq!(restored.current_center(), a.current_center());
        assert_eq!(restored.loaded_chunks(), a.loaded_chunks());
    }

    #[test]
    fn chunk_size_is_clamped_safely() {
        let streaming = WorldStreaming::new(0.0, 0);
        assert!(streaming.chunk_size() >= 0.01);
        let coord = streaming.coord_for_position(Vec3::ZERO);
        assert_eq!(coord, ChunkCoord::new(0, 0));
    }
}
