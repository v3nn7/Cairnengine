//! Multi-light shadow map atlas shelf allocator.
//!
//! Packs square power-of-two shadow tiles for:
//! - Directional light Cascaded Shadow Maps (CSM)
//! - Spot lights
//! - Point light cubemap faces (6 faces per light)
//!
//! Tiles are arranged into exact-height horizontal shelves so freed slots can
//! be reused immediately with zero vertical waste. When the atlas runs out of
//! space, stale tiles are evicted first, followed by lower-priority tiles (with
//! optional shelf repacking when evicting smaller tiles frees enough room).

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fmt;

use glam::Vec4;
use serde::{Deserialize, Serialize};

/// Unique identifier for a light source in the renderer.
pub type LightId = u64;

/// Number of faces in a point-light shadow cubemap.
pub const CUBE_FACE_COUNT: u8 = 6;

/// Kind of shadow tile stored in the atlas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ShadowKind {
    /// A single cascade of a directional light's Cascaded Shadow Map.
    DirectionalCascade {
        /// Zero-based cascade index (0 = closest to camera).
        cascade_index: u8,
    },
    /// A perspective shadow map for a spot light.
    Spot,
    /// One face (`0..6`) of a point light's omnidirectional cubemap shadow.
    PointFace {
        /// Face index in order: `+X`, `-X`, `+Y`, `-Y`, `+Z`, `-Z`.
        face_index: u8,
    },
}

/// Unique key identifying a shadow tile inside [`ShadowAtlas`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ShadowTileKey {
    /// Owning light identifier.
    pub light_id: LightId,
    /// Shadow tile kind (directional cascade, spot, or point cubemap face).
    pub kind: ShadowKind,
}

impl ShadowTileKey {
    /// Creates a key for a directional light cascade.
    #[must_use]
    pub const fn directional(light_id: LightId, cascade_index: u8) -> Self {
        Self {
            light_id,
            kind: ShadowKind::DirectionalCascade { cascade_index },
        }
    }

    /// Creates a key for a spot light shadow map.
    #[must_use]
    pub const fn spot(light_id: LightId) -> Self {
        Self {
            light_id,
            kind: ShadowKind::Spot,
        }
    }

    /// Creates a key for one face of a point light cubemap shadow.
    #[must_use]
    pub const fn point_face(light_id: LightId, face_index: u8) -> Self {
        Self {
            light_id,
            kind: ShadowKind::PointFace { face_index },
        }
    }

    /// Returns all 6 cubemap face keys for a point light.
    #[must_use]
    pub const fn point_face_keys(light_id: LightId) -> [Self; 6] {
        [
            Self::point_face(light_id, 0),
            Self::point_face(light_id, 1),
            Self::point_face(light_id, 2),
            Self::point_face(light_id, 3),
            Self::point_face(light_id, 4),
            Self::point_face(light_id, 5),
        ]
    }

    /// Returns keys for `cascade_count` directional cascades.
    #[must_use]
    pub fn directional_cascade_keys(light_id: LightId, cascade_count: u8) -> Vec<Self> {
        (0..cascade_count)
            .map(|cascade_index| Self::directional(light_id, cascade_index))
            .collect()
    }
}

/// Square pixel rectangle inside the shadow atlas texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtlasRect {
    /// Left pixel coordinate.
    pub x: u32,
    /// Top pixel coordinate.
    pub y: u32,
    /// Width and height in texels (power of two).
    pub size: u32,
}

impl AtlasRect {
    /// Exclusive right edge in texels.
    #[must_use]
    pub const fn end_x(self) -> u32 {
        self.x + self.size
    }

    /// Exclusive bottom edge in texels.
    #[must_use]
    pub const fn end_y(self) -> u32 {
        self.y + self.size
    }

    /// Returns `true` if `self` and `other` overlap in texel space.
    #[must_use]
    pub const fn intersects(self, other: Self) -> bool {
        self.x < other.end_x()
            && self.end_x() > other.x
            && self.y < other.end_y()
            && self.end_y() > other.y
    }

    /// Converts this rectangle to normalized `[u_min, v_min, u_scale, v_scale]`.
    #[must_use]
    pub fn uv_rect(self, atlas_size: u32) -> Vec4 {
        self.uv_rect_with_gutter(atlas_size, 0)
    }

    /// Converts this rectangle to normalized `[u_min, v_min, u_scale, v_scale]`
    /// inset by `gutter` texels on every side to prevent PCF bleed across tiles.
    #[must_use]
    pub fn uv_rect_with_gutter(self, atlas_size: u32, gutter: u32) -> Vec4 {
        let inv = 1.0 / (atlas_size.max(1) as f32);
        let inset = gutter.min(self.size / 2);
        let u_min = (self.x + inset) as f32 * inv;
        let v_min = (self.y + inset) as f32 * inv;
        let span = self.size.saturating_sub(inset * 2) as f32 * inv;
        Vec4::new(u_min, v_min, span, span)
    }
}

/// Request to allocate or refresh a tile in [`ShadowAtlas`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShadowRequest {
    /// Tile key to allocate or reuse.
    pub key: ShadowTileKey,
    /// Desired resolution in texels (quantized up to a power of two and clamped
    /// to `[min_tile_size, max_tile_size]`).
    pub desired_size: u32,
    /// Higher values are kept over lower values during priority eviction.
    /// Non-finite values are treated as `0.0`.
    pub priority: f32,
    /// Whether the shadow caster / light moved and needs re-rendering this frame.
    pub is_dynamic: bool,
}

impl ShadowRequest {
    /// Creates a new shadow tile allocation request.
    #[must_use]
    pub const fn new(
        key: ShadowTileKey,
        desired_size: u32,
        priority: f32,
        is_dynamic: bool,
    ) -> Self {
        Self {
            key,
            desired_size,
            priority,
            is_dynamic,
        }
    }
}

/// Metadata describing an allocated tile inside [`ShadowAtlas`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShadowTileAllocation {
    /// Tile key.
    pub key: ShadowTileKey,
    /// Pixel rectangle inside the atlas.
    pub rect: AtlasRect,
    /// Normalized `[u_min, v_min, u_scale, v_scale]` inset by the configured gutter.
    pub uv_rect: Vec4,
    /// Current priority score.
    pub priority: f32,
    /// Frame number on which this tile was allocated (or resized).
    pub allocated_frame: u64,
    /// Most recent frame number on which this tile was requested.
    pub last_used_frame: u64,
    /// True when the tile contents must be re-rendered before sampling.
    pub dirty: bool,
}

/// Configuration for [`ShadowAtlas`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShadowAtlasConfig {
    /// Width and height of the square shadow atlas texture in texels.
    pub atlas_size: u32,
    /// Smallest allowed tile edge length in texels.
    pub min_tile_size: u32,
    /// Largest allowed tile edge length in texels.
    pub max_tile_size: u32,
    /// Border gutter (in texels) inset on each side of a tile's UV rect.
    pub tile_gutter: u32,
    /// Tiles unused for strictly more than this many frames are eligible for
    /// stale eviction in [`ShadowAtlas::begin_frame`] and [`ShadowAtlas::evict_stale`].
    pub stale_frame_limit: u64,
    /// Whether lower-priority tiles may be evicted to satisfy higher-priority requests.
    pub allow_priority_eviction: bool,
}

impl Default for ShadowAtlasConfig {
    fn default() -> Self {
        Self {
            atlas_size: 4096,
            min_tile_size: 128,
            max_tile_size: 2048,
            tile_gutter: 2,
            stale_frame_limit: 8,
            allow_priority_eviction: true,
        }
    }
}

impl ShadowAtlasConfig {
    /// Validates atlas dimensions and tile constraints.
    pub fn validate(&self) -> Result<(), ShadowAtlasError> {
        if self.atlas_size == 0 || !self.atlas_size.is_power_of_two() {
            return Err(ShadowAtlasError::InvalidConfig(
                "atlas_size must be a non-zero power of two",
            ));
        }
        if self.min_tile_size == 0 || !self.min_tile_size.is_power_of_two() {
            return Err(ShadowAtlasError::InvalidConfig(
                "min_tile_size must be a non-zero power of two",
            ));
        }
        if self.max_tile_size == 0 || !self.max_tile_size.is_power_of_two() {
            return Err(ShadowAtlasError::InvalidConfig(
                "max_tile_size must be a non-zero power of two",
            ));
        }
        if self.min_tile_size > self.max_tile_size {
            return Err(ShadowAtlasError::InvalidConfig(
                "min_tile_size must be <= max_tile_size",
            ));
        }
        if self.max_tile_size > self.atlas_size {
            return Err(ShadowAtlasError::InvalidConfig(
                "max_tile_size must be <= atlas_size",
            ));
        }
        if self.tile_gutter.saturating_mul(2) >= self.min_tile_size {
            return Err(ShadowAtlasError::InvalidConfig(
                "tile_gutter * 2 must be < min_tile_size",
            ));
        }
        Ok(())
    }
}

/// Errors produced by [`ShadowAtlas`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShadowAtlasError {
    /// Invalid [`ShadowAtlasConfig`].
    InvalidConfig(&'static str),
    /// Point light face index was outside `0..6`.
    InvalidFaceIndex(u8),
    /// Atlas has insufficient space even after eligible evictions and repacking.
    OutOfSpace {
        /// Key that could not be placed.
        key: ShadowTileKey,
        /// Quantized tile edge length in texels.
        size: u32,
    },
}

impl fmt::Display for ShadowAtlasError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(msg) => write!(f, "invalid shadow atlas config: {msg}"),
            Self::InvalidFaceIndex(idx) => {
                write!(
                    f,
                    "invalid point cubemap face index {idx}; expected 0..{CUBE_FACE_COUNT}"
                )
            }
            Self::OutOfSpace { key, size } => {
                write!(
                    f,
                    "shadow atlas out of space for {key:?} (tile size {size})"
                )
            }
        }
    }
}

impl Error for ShadowAtlasError {}

/// How an allocation request was satisfied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AllocationStatus {
    /// Existing allocation of the same size was reused.
    Reused,
    /// Placed directly without evicting or repacking any other tile.
    Allocated,
    /// Placed after evicting one or more stale or lower-priority tiles.
    AllocatedAfterEviction,
    /// Placed after evicting tiles and repacking existing shelves.
    AllocatedAfterRepack,
}

/// Result returned from [`ShadowAtlas::allocate`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AllocationResult {
    /// Resulting tile allocation metadata.
    pub allocation: ShadowTileAllocation,
    /// Whether the tile was reused, freshly allocated, or required eviction/repack.
    pub status: AllocationStatus,
    /// Keys evicted in order to fulfill this request.
    pub evicted: Vec<ShadowTileKey>,
}

/// Summary statistics for a [`ShadowAtlas`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShadowAtlasStats {
    /// Configured atlas edge length in texels.
    pub atlas_size: u32,
    /// Number of currently allocated tiles.
    pub allocated_tiles: usize,
    /// Number of horizontal shelves currently created.
    pub shelf_count: usize,
    /// Total texels covered by allocated tiles.
    pub used_texels: u64,
    /// Total texels in the atlas (`atlas_size * atlas_size`).
    pub total_texels: u64,
    /// Fraction of atlas texels occupied (`0.0..=1.0`).
    pub occupancy: f32,
    /// Cumulative number of evicted tiles.
    pub evictions: u64,
    /// Cumulative number of reused tile hits.
    pub hits: u64,
    /// Cumulative number of fresh allocations (misses).
    pub misses: u64,
    /// Cumulative number of shelf repacks performed.
    pub repacks: u64,
    /// Allocated directional cascade tiles.
    pub directional_tiles: usize,
    /// Allocated spot light tiles.
    pub spot_tiles: usize,
    /// Allocated point light cubemap face tiles.
    pub point_face_tiles: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct AtlasCounters {
    evictions: u64,
    hits: u64,
    misses: u64,
    repacks: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Shelf {
    y: u32,
    height: u32,
    cursor_x: u32,
    free_x: Vec<u32>,
}

impl Shelf {
    const fn new(y: u32, height: u32) -> Self {
        Self {
            y,
            height,
            cursor_x: 0,
            free_x: Vec::new(),
        }
    }

    fn alloc_slot(&mut self, atlas_size: u32) -> Option<AtlasRect> {
        if let Some(x) = self.free_x.pop() {
            return Some(AtlasRect {
                x,
                y: self.y,
                size: self.height,
            });
        }
        if self.cursor_x.checked_add(self.height)? <= atlas_size {
            let x = self.cursor_x;
            self.cursor_x += self.height;
            return Some(AtlasRect {
                x,
                y: self.y,
                size: self.height,
            });
        }
        None
    }

    fn free_slot(&mut self, x: u32) {
        self.free_x.push(x);
    }

    fn is_empty(&self) -> bool {
        let slots_used = self.cursor_x / self.height;
        self.free_x.len() as u32 == slots_used
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ShadowAtlasRaw {
    config: ShadowAtlasConfig,
    current_frame: u64,
    shelf_cursor_y: u32,
    shelves: Vec<Shelf>,
    tiles: Vec<ShadowTileAllocation>,
    counters: AtlasCounters,
}

/// Multi-light shadow map atlas shelf allocator with priority eviction.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "ShadowAtlasRaw", into = "ShadowAtlasRaw")]
pub struct ShadowAtlas {
    config: ShadowAtlasConfig,
    current_frame: u64,
    shelf_cursor_y: u32,
    shelves: Vec<Shelf>,
    tiles: Vec<ShadowTileAllocation>,
    index: HashMap<ShadowTileKey, usize>,
    counters: AtlasCounters,
}

impl From<ShadowAtlasRaw> for ShadowAtlas {
    fn from(raw: ShadowAtlasRaw) -> Self {
        let mut index = HashMap::with_capacity(raw.tiles.len());
        for (i, tile) in raw.tiles.iter().enumerate() {
            index.insert(tile.key, i);
        }
        Self {
            config: raw.config,
            current_frame: raw.current_frame,
            shelf_cursor_y: raw.shelf_cursor_y,
            shelves: raw.shelves,
            tiles: raw.tiles,
            index,
            counters: raw.counters,
        }
    }
}

impl From<ShadowAtlas> for ShadowAtlasRaw {
    fn from(atlas: ShadowAtlas) -> Self {
        Self {
            config: atlas.config,
            current_frame: atlas.current_frame,
            shelf_cursor_y: atlas.shelf_cursor_y,
            shelves: atlas.shelves,
            tiles: atlas.tiles,
            counters: atlas.counters,
        }
    }
}

impl ShadowAtlas {
    /// Creates a new [`ShadowAtlas`] after validating `config`.
    pub fn new(config: ShadowAtlasConfig) -> Result<Self, ShadowAtlasError> {
        config.validate()?;
        Ok(Self {
            config,
            current_frame: 0,
            shelf_cursor_y: 0,
            shelves: Vec::new(),
            tiles: Vec::new(),
            index: HashMap::new(),
            counters: AtlasCounters::default(),
        })
    }

    /// Returns the atlas configuration.
    #[must_use]
    pub const fn config(&self) -> ShadowAtlasConfig {
        self.config
    }

    /// Returns the current logical frame index.
    #[must_use]
    pub const fn current_frame(&self) -> u64 {
        self.current_frame
    }

    /// Advances the frame counter by one and evicts tiles unused for strictly
    /// more than `config.stale_frame_limit` frames.
    ///
    /// Returns the keys of evicted stale tiles.
    pub fn begin_frame(&mut self) -> Vec<ShadowTileKey> {
        self.current_frame = self.current_frame.saturating_add(1);
        self.evict_stale()
    }

    /// Evicts all tiles unused for strictly more than `config.stale_frame_limit` frames.
    pub fn evict_stale(&mut self) -> Vec<ShadowTileKey> {
        let limit = self.config.stale_frame_limit;
        let current = self.current_frame;
        let stale: Vec<ShadowTileKey> = self
            .tiles
            .iter()
            .filter(|t| current.saturating_sub(t.last_used_frame) > limit)
            .map(|t| t.key)
            .collect();

        for &key in &stale {
            self.remove_internal(key);
            self.counters.evictions += 1;
        }
        stale
    }

    /// Rounds `desired` up to the next power of two and clamps it to
    /// `[min_tile_size, max_tile_size]`.
    #[must_use]
    pub fn quantize_tile_size(&self, desired: u32) -> u32 {
        let clamped_input = desired.max(1);
        let pow2 = clamped_input
            .checked_next_power_of_two()
            .unwrap_or(self.config.max_tile_size);
        pow2.clamp(self.config.min_tile_size, self.config.max_tile_size)
    }

    /// Allocates or refreshes a shadow tile in the atlas.
    pub fn allocate(
        &mut self,
        request: ShadowRequest,
    ) -> Result<AllocationResult, ShadowAtlasError> {
        if let ShadowKind::PointFace { face_index } = request.key.kind
            && face_index >= CUBE_FACE_COUNT
        {
            return Err(ShadowAtlasError::InvalidFaceIndex(face_index));
        }

        let priority = sanitize_priority(request.priority);
        let size = self.quantize_tile_size(request.desired_size);

        // Check for existing allocation.
        if let Some(&idx) = self.index.get(&request.key) {
            if self.tiles[idx].rect.size == size {
                let tile = &mut self.tiles[idx];
                tile.priority = priority;
                tile.last_used_frame = self.current_frame;
                if request.is_dynamic {
                    tile.dirty = true;
                }
                self.counters.hits += 1;
                return Ok(AllocationResult {
                    allocation: *tile,
                    status: AllocationStatus::Reused,
                    evicted: Vec::new(),
                });
            }
            // Different size requested: release old slot before re-allocating.
            self.remove_internal(request.key);
        }

        // 1. Direct placement (free slot, existing shelf cursor, or new shelf).
        if let Some(rect) = self.try_place_direct(size) {
            let allocation = self.insert_tile(request.key, rect, priority);
            self.counters.misses += 1;
            return Ok(AllocationResult {
                allocation,
                status: AllocationStatus::Allocated,
                evicted: Vec::new(),
            });
        }

        // 2. Evict stale tiles and retry direct placement.
        let mut evicted = self.evict_stale();
        if let Some(rect) = self.try_place_direct(size) {
            let allocation = self.insert_tile(request.key, rect, priority);
            self.counters.misses += 1;
            return Ok(AllocationResult {
                allocation,
                status: AllocationStatus::AllocatedAfterEviction,
                evicted,
            });
        }

        // 3. Try compacting existing shelves without further eviction.
        if self.can_pack_sizes(
            self.tiles
                .iter()
                .map(|t| t.rect.size)
                .chain(std::iter::once(size)),
        ) {
            self.repack();
            if let Some(rect) = self.try_place_direct(size) {
                let allocation = self.insert_tile(request.key, rect, priority);
                self.counters.misses += 1;
                let status = if evicted.is_empty() {
                    AllocationStatus::AllocatedAfterRepack
                } else {
                    AllocationStatus::AllocatedAfterEviction
                };
                return Ok(AllocationResult {
                    allocation,
                    status,
                    evicted,
                });
            }
        }

        if !self.config.allow_priority_eviction {
            return Err(ShadowAtlasError::OutOfSpace {
                key: request.key,
                size,
            });
        }

        // 4a. Fast path: evict the single lowest-priority tile of exact same size.
        if let Some(victim_key) = self.find_same_size_victim(size, priority) {
            self.remove_internal(victim_key);
            self.counters.evictions += 1;
            evicted.push(victim_key);
            if let Some(rect) = self.try_place_direct(size) {
                let allocation = self.insert_tile(request.key, rect, priority);
                self.counters.misses += 1;
                return Ok(AllocationResult {
                    allocation,
                    status: AllocationStatus::AllocatedAfterEviction,
                    evicted,
                });
            }
        }

        // 4b. General path: plan minimal eviction set (lowest priority first) that
        // allows packing after a repack, so we never evict tiles if the request
        // still cannot fit.
        let mut candidates: Vec<(ShadowTileKey, f32, u64, u32)> = self
            .tiles
            .iter()
            .filter(|t| t.priority < priority)
            .map(|t| (t.key, t.priority, t.last_used_frame, t.rect.size))
            .collect();
        candidates.sort_by(|a, b| {
            a.1.total_cmp(&b.1)
                .then_with(|| a.2.cmp(&b.2))
                .then_with(|| b.3.cmp(&a.3))
        });

        let mut victims_to_evict = Vec::new();
        let mut excluded: HashSet<ShadowTileKey> = HashSet::new();
        let mut fits = false;

        for (cand_key, _, _, _) in candidates {
            excluded.insert(cand_key);
            victims_to_evict.push(cand_key);
            let remaining_sizes = self
                .tiles
                .iter()
                .filter(|t| !excluded.contains(&t.key))
                .map(|t| t.rect.size)
                .chain(std::iter::once(size));
            if self.can_pack_sizes(remaining_sizes) {
                fits = true;
                break;
            }
        }

        if !fits {
            return Err(ShadowAtlasError::OutOfSpace {
                key: request.key,
                size,
            });
        }

        for victim_key in victims_to_evict {
            self.remove_internal(victim_key);
            self.counters.evictions += 1;
            evicted.push(victim_key);
        }

        self.repack();
        let rect = self
            .try_place_direct(size)
            .ok_or(ShadowAtlasError::OutOfSpace {
                key: request.key,
                size,
            })?;
        let allocation = self.insert_tile(request.key, rect, priority);
        self.counters.misses += 1;

        Ok(AllocationResult {
            allocation,
            status: AllocationStatus::AllocatedAfterRepack,
            evicted,
        })
    }

    /// Allocates all 6 faces of a point-light cubemap shadow.
    ///
    /// If any face fails to allocate, all faces newly created by this call are
    /// removed before returning the error.
    pub fn allocate_point_cubemap(
        &mut self,
        light_id: LightId,
        face_size: u32,
        priority: f32,
        is_dynamic: bool,
    ) -> Result<[AllocationResult; 6], ShadowAtlasError> {
        let keys = ShadowTileKey::point_face_keys(light_id);
        let mut results: Vec<AllocationResult> = Vec::with_capacity(CUBE_FACE_COUNT as usize);
        let mut newly_added: Vec<ShadowTileKey> = Vec::with_capacity(CUBE_FACE_COUNT as usize);

        for key in keys {
            let existed = self.index.contains_key(&key);
            match self.allocate(ShadowRequest::new(key, face_size, priority, is_dynamic)) {
                Ok(res) => {
                    if !existed {
                        newly_added.push(key);
                    }
                    results.push(res);
                }
                Err(err) => {
                    for added in newly_added {
                        self.remove_internal(added);
                    }
                    return Err(err);
                }
            }
        }

        let arr: [AllocationResult; 6] = results
            .try_into()
            .expect("point cubemap always allocates exactly 6 faces");
        Ok(arr)
    }

    /// Allocates all cascades for a directional light CSM.
    ///
    /// Nearer cascades receive slightly higher priority (`base_priority - idx * 0.01`).
    pub fn allocate_directional_csm(
        &mut self,
        light_id: LightId,
        cascade_sizes: &[u32],
        base_priority: f32,
        is_dynamic: bool,
    ) -> Result<Vec<AllocationResult>, ShadowAtlasError> {
        let mut results = Vec::with_capacity(cascade_sizes.len());
        let mut newly_added = Vec::with_capacity(cascade_sizes.len());
        let base = sanitize_priority(base_priority);

        for (idx, &size) in cascade_sizes.iter().enumerate() {
            let cascade_index = u8::try_from(idx).unwrap_or(u8::MAX);
            let key = ShadowTileKey::directional(light_id, cascade_index);
            let priority = base - (idx as f32) * 0.01;
            let existed = self.index.contains_key(&key);
            match self.allocate(ShadowRequest::new(key, size, priority, is_dynamic)) {
                Ok(res) => {
                    if !existed {
                        newly_added.push(key);
                    }
                    results.push(res);
                }
                Err(err) => {
                    for added in newly_added {
                        self.remove_internal(added);
                    }
                    return Err(err);
                }
            }
        }

        Ok(results)
    }

    /// Returns the allocation metadata for `key`, if present.
    #[must_use]
    pub fn get(&self, key: ShadowTileKey) -> Option<&ShadowTileAllocation> {
        self.index.get(&key).map(|&idx| &self.tiles[idx])
    }

    /// Iterates over all currently allocated tiles.
    pub fn allocations(&self) -> impl Iterator<Item = &ShadowTileAllocation> {
        self.tiles.iter()
    }

    /// Removes a single tile from the atlas, returning its metadata if present.
    pub fn remove(&mut self, key: ShadowTileKey) -> Option<ShadowTileAllocation> {
        self.remove_internal(key)
    }

    /// Removes all tiles belonging to `light_id` (e.g., all 6 cubemap faces or all CSM cascades).
    pub fn remove_light(&mut self, light_id: LightId) -> Vec<ShadowTileKey> {
        let keys: Vec<ShadowTileKey> = self
            .tiles
            .iter()
            .filter(|t| t.key.light_id == light_id)
            .map(|t| t.key)
            .collect();
        for &key in &keys {
            self.remove_internal(key);
        }
        keys
    }

    /// Marks every allocated tile as dirty (needing re-render).
    pub fn mark_all_dirty(&mut self) {
        for tile in &mut self.tiles {
            tile.dirty = true;
        }
    }

    /// Clears the dirty flag for `key`. Returns `true` if the tile exists.
    pub fn mark_clean(&mut self, key: ShadowTileKey) -> bool {
        if let Some(&idx) = self.index.get(&key) {
            self.tiles[idx].dirty = false;
            return true;
        }
        false
    }

    /// Repacks all existing tiles tightly into shelves ordered by descending
    /// tile size and descending priority.
    ///
    /// Repacked tiles are marked `dirty` because their texel coordinates change.
    pub fn repack(&mut self) {
        let mut snapshot = self.tiles.clone();
        snapshot.sort_by(|a, b| {
            b.rect
                .size
                .cmp(&a.rect.size)
                .then_with(|| b.priority.total_cmp(&a.priority))
                .then_with(|| a.key.cmp(&b.key))
        });

        self.shelves.clear();
        self.shelf_cursor_y = 0;
        self.tiles.clear();
        self.index.clear();

        for mut tile in snapshot {
            if let Some(rect) = self.try_place_direct(tile.rect.size) {
                tile.rect = rect;
                tile.uv_rect =
                    rect.uv_rect_with_gutter(self.config.atlas_size, self.config.tile_gutter);
                tile.dirty = true;
                let idx = self.tiles.len();
                self.index.insert(tile.key, idx);
                self.tiles.push(tile);
            }
        }

        self.counters.repacks += 1;
    }

    /// Removes all tiles and resets shelf state while preserving `current_frame`.
    pub fn clear(&mut self) {
        self.shelves.clear();
        self.shelf_cursor_y = 0;
        self.tiles.clear();
        self.index.clear();
    }

    /// Returns occupancy and counter statistics for the atlas.
    #[must_use]
    pub fn stats(&self) -> ShadowAtlasStats {
        let atlas_size = self.config.atlas_size;
        let total_texels = u64::from(atlas_size) * u64::from(atlas_size);
        let mut used_texels = 0u64;
        let mut directional_tiles = 0usize;
        let mut spot_tiles = 0usize;
        let mut point_face_tiles = 0usize;

        for tile in &self.tiles {
            let s = u64::from(tile.rect.size);
            used_texels += s * s;
            match tile.key.kind {
                ShadowKind::DirectionalCascade { .. } => directional_tiles += 1,
                ShadowKind::Spot => spot_tiles += 1,
                ShadowKind::PointFace { .. } => point_face_tiles += 1,
            }
        }

        let occupancy = if total_texels == 0 {
            0.0
        } else {
            (used_texels as f64 / total_texels as f64) as f32
        };

        ShadowAtlasStats {
            atlas_size,
            allocated_tiles: self.tiles.len(),
            shelf_count: self.shelves.len(),
            used_texels,
            total_texels,
            occupancy,
            evictions: self.counters.evictions,
            hits: self.counters.hits,
            misses: self.counters.misses,
            repacks: self.counters.repacks,
            directional_tiles,
            spot_tiles,
            point_face_tiles,
        }
    }

    /// Serializes the atlas state to JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Deserializes an atlas state from JSON.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    fn try_place_direct(&mut self, size: u32) -> Option<AtlasRect> {
        let atlas_size = self.config.atlas_size;

        // 1. Try existing shelves with exact matching height.
        for shelf in &mut self.shelves {
            if shelf.height == size
                && let Some(rect) = shelf.alloc_slot(atlas_size)
            {
                return Some(rect);
            }
        }

        // 2. Try opening a new shelf at `shelf_cursor_y`.
        if self.shelf_cursor_y.checked_add(size)? <= atlas_size {
            let mut shelf = Shelf::new(self.shelf_cursor_y, size);
            self.shelf_cursor_y += size;
            let rect = shelf.alloc_slot(atlas_size)?;
            self.shelves.push(shelf);
            return Some(rect);
        }

        None
    }

    fn can_pack_sizes(&self, sizes: impl Iterator<Item = u32>) -> bool {
        let atlas_size = self.config.atlas_size;
        let mut sorted: Vec<u32> = sizes.collect();
        sorted.sort_unstable_by(|a, b| b.cmp(a));

        let mut cursor_y = 0u32;
        let mut row_x = 0u32;
        let mut row_h = 0u32;

        for size in sorted {
            if size > atlas_size {
                return false;
            }
            if row_h == size && row_x.checked_add(size).is_some_and(|end| end <= atlas_size) {
                row_x += size;
            } else {
                let Some(next_y) = cursor_y.checked_add(size) else {
                    return false;
                };
                if next_y > atlas_size {
                    return false;
                }
                row_h = size;
                row_x = size;
                cursor_y = next_y;
            }
        }

        true
    }

    fn find_same_size_victim(&self, size: u32, min_priority: f32) -> Option<ShadowTileKey> {
        self.tiles
            .iter()
            .filter(|t| t.rect.size == size && t.priority < min_priority)
            .min_by(|a, b| {
                a.priority
                    .total_cmp(&b.priority)
                    .then_with(|| a.last_used_frame.cmp(&b.last_used_frame))
            })
            .map(|t| t.key)
    }

    fn insert_tile(
        &mut self,
        key: ShadowTileKey,
        rect: AtlasRect,
        priority: f32,
    ) -> ShadowTileAllocation {
        let allocation = ShadowTileAllocation {
            key,
            rect,
            uv_rect: rect.uv_rect_with_gutter(self.config.atlas_size, self.config.tile_gutter),
            priority,
            allocated_frame: self.current_frame,
            last_used_frame: self.current_frame,
            dirty: true,
        };
        let idx = self.tiles.len();
        self.index.insert(key, idx);
        self.tiles.push(allocation);
        allocation
    }

    fn remove_internal(&mut self, key: ShadowTileKey) -> Option<ShadowTileAllocation> {
        let idx = self.index.remove(&key)?;
        let removed = self.tiles.swap_remove(idx);

        if idx < self.tiles.len() {
            let moved_key = self.tiles[idx].key;
            self.index.insert(moved_key, idx);
        }

        if let Some(shelf) = self.shelves.iter_mut().find(|s| s.y == removed.rect.y) {
            shelf.free_slot(removed.rect.x);
            // Collapse completely empty trailing shelves to reclaim vertical space.
            while self.shelves.last().is_some_and(Shelf::is_empty) {
                if let Some(empty) = self.shelves.pop() {
                    self.shelf_cursor_y = empty.y;
                }
            }
        }

        Some(removed)
    }
}

fn sanitize_priority(priority: f32) -> f32 {
    if priority.is_finite() { priority } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_no_overlaps(atlas: &ShadowAtlas) {
        let tiles: Vec<&ShadowTileAllocation> = atlas.allocations().collect();
        for i in 0..tiles.len() {
            let a = tiles[i].rect;
            assert!(
                a.end_x() <= atlas.config().atlas_size && a.end_y() <= atlas.config().atlas_size,
                "tile out of bounds: {a:?}"
            );
            for tile_b in &tiles[(i + 1)..] {
                assert!(
                    !a.intersects(tile_b.rect),
                    "overlapping tiles: {a:?} vs {:?}",
                    tile_b.rect
                );
            }
        }
    }

    #[test]
    fn config_validation() {
        assert!(ShadowAtlasConfig::default().validate().is_ok());

        let bad_size = ShadowAtlasConfig {
            atlas_size: 3000,
            ..Default::default()
        };
        assert!(matches!(
            bad_size.validate(),
            Err(ShadowAtlasError::InvalidConfig(_))
        ));

        let bad_range = ShadowAtlasConfig {
            min_tile_size: 512,
            max_tile_size: 256,
            ..Default::default()
        };
        assert!(matches!(
            bad_range.validate(),
            Err(ShadowAtlasError::InvalidConfig(_))
        ));

        let bad_gutter = ShadowAtlasConfig {
            min_tile_size: 64,
            tile_gutter: 32,
            ..Default::default()
        };
        assert!(matches!(
            bad_gutter.validate(),
            Err(ShadowAtlasError::InvalidConfig(_))
        ));
    }

    #[test]
    fn quantizes_tile_sizes() {
        let atlas = ShadowAtlas::new(ShadowAtlasConfig {
            atlas_size: 2048,
            min_tile_size: 128,
            max_tile_size: 1024,
            tile_gutter: 2,
            stale_frame_limit: 4,
            allow_priority_eviction: true,
        })
        .unwrap();

        assert_eq!(atlas.quantize_tile_size(0), 128);
        assert_eq!(atlas.quantize_tile_size(64), 128);
        assert_eq!(atlas.quantize_tile_size(128), 128);
        assert_eq!(atlas.quantize_tile_size(300), 512);
        assert_eq!(atlas.quantize_tile_size(1024), 1024);
        assert_eq!(atlas.quantize_tile_size(4096), 1024);
    }

    #[test]
    fn allocates_directional_spot_and_point_without_overlap() {
        let mut atlas = ShadowAtlas::new(ShadowAtlasConfig {
            atlas_size: 1024,
            min_tile_size: 128,
            max_tile_size: 512,
            tile_gutter: 2,
            stale_frame_limit: 4,
            allow_priority_eviction: true,
        })
        .unwrap();

        let csm = atlas
            .allocate_directional_csm(1, &[512, 256, 256], 10.0, true)
            .unwrap();
        assert_eq!(csm.len(), 3);

        let spot = atlas
            .allocate(ShadowRequest::new(ShadowTileKey::spot(2), 256, 5.0, false))
            .unwrap();
        assert_eq!(spot.status, AllocationStatus::Allocated);

        let faces = atlas.allocate_point_cubemap(3, 128, 3.0, true).unwrap();
        assert_eq!(faces.len(), 6);

        assert_no_overlaps(&atlas);

        let stats = atlas.stats();
        assert_eq!(stats.directional_tiles, 3);
        assert_eq!(stats.spot_tiles, 1);
        assert_eq!(stats.point_face_tiles, 6);
        assert_eq!(stats.allocated_tiles, 10);
    }

    #[test]
    fn uv_rect_applies_gutter_inset() {
        let rect = AtlasRect {
            x: 0,
            y: 0,
            size: 256,
        };
        let uv = rect.uv_rect_with_gutter(1024, 4);
        assert!((uv.x - 4.0 / 1024.0).abs() < 1e-6);
        assert!((uv.y - 4.0 / 1024.0).abs() < 1e-6);
        assert!((uv.z - 248.0 / 1024.0).abs() < 1e-6);
        assert!((uv.w - 248.0 / 1024.0).abs() < 1e-6);
    }

    #[test]
    fn reuses_and_resizes_existing_tile() {
        let mut atlas = ShadowAtlas::new(ShadowAtlasConfig {
            atlas_size: 1024,
            min_tile_size: 128,
            max_tile_size: 512,
            tile_gutter: 2,
            stale_frame_limit: 8,
            allow_priority_eviction: true,
        })
        .unwrap();

        let key = ShadowTileKey::spot(42);
        let first = atlas
            .allocate(ShadowRequest::new(key, 256, 1.0, false))
            .unwrap();
        assert_eq!(first.status, AllocationStatus::Allocated);
        assert!(atlas.mark_clean(key));
        assert!(!atlas.get(key).unwrap().dirty);

        atlas.begin_frame();
        let reused = atlas
            .allocate(ShadowRequest::new(key, 256, 2.0, false))
            .unwrap();
        assert_eq!(reused.status, AllocationStatus::Reused);
        assert_eq!(reused.allocation.rect, first.allocation.rect);
        assert!(!reused.allocation.dirty);
        assert_eq!(reused.allocation.last_used_frame, 1);
        assert_eq!(atlas.stats().hits, 1);

        let resized = atlas
            .allocate(ShadowRequest::new(key, 512, 2.0, true))
            .unwrap();
        assert_eq!(resized.allocation.rect.size, 512);
        assert!(resized.allocation.dirty);
        assert_eq!(atlas.stats().allocated_tiles, 1);
    }

    #[test]
    fn rejects_invalid_point_face_index() {
        let mut atlas = ShadowAtlas::new(ShadowAtlasConfig::default()).unwrap();
        let err = atlas.allocate(ShadowRequest::new(
            ShadowTileKey::point_face(7, 6),
            256,
            1.0,
            true,
        ));
        assert_eq!(err, Err(ShadowAtlasError::InvalidFaceIndex(6)));
    }

    #[test]
    fn stale_eviction_cleans_old_tiles() {
        let mut atlas = ShadowAtlas::new(ShadowAtlasConfig {
            atlas_size: 512,
            min_tile_size: 128,
            max_tile_size: 256,
            tile_gutter: 1,
            stale_frame_limit: 2,
            allow_priority_eviction: true,
        })
        .unwrap();

        let key = ShadowTileKey::spot(1);
        atlas
            .allocate(ShadowRequest::new(key, 256, 5.0, false))
            .unwrap();

        assert!(atlas.begin_frame().is_empty()); // frame 1
        assert!(atlas.begin_frame().is_empty()); // frame 2
        let evicted = atlas.begin_frame(); // frame 3 (diff 3 > 2)
        assert_eq!(evicted, vec![key]);
        assert!(atlas.get(key).is_none());
        assert_eq!(atlas.stats().evictions, 1);
    }

    #[test]
    fn priority_evicts_lowest_same_size_tile() {
        let mut atlas = ShadowAtlas::new(ShadowAtlasConfig {
            atlas_size: 512,
            min_tile_size: 256,
            max_tile_size: 256,
            tile_gutter: 2,
            stale_frame_limit: 10,
            allow_priority_eviction: true,
        })
        .unwrap();

        // Fill all 4 256x256 slots in a 512x512 atlas.
        for id in 0..4 {
            atlas
                .allocate(ShadowRequest::new(
                    ShadowTileKey::spot(id),
                    256,
                    (id + 1) as f32,
                    false,
                ))
                .unwrap();
        }

        // Request with priority 10 should evict light 0 (priority 1).
        let res = atlas
            .allocate(ShadowRequest::new(ShadowTileKey::spot(99), 256, 10.0, true))
            .unwrap();
        assert_eq!(res.status, AllocationStatus::AllocatedAfterEviction);
        assert_eq!(res.evicted, vec![ShadowTileKey::spot(0)]);
        assert!(atlas.get(ShadowTileKey::spot(0)).is_none());
        assert!(atlas.get(ShadowTileKey::spot(99)).is_some());
        assert_no_overlaps(&atlas);
    }

    #[test]
    fn lower_priority_request_fails_without_evicting() {
        let mut atlas = ShadowAtlas::new(ShadowAtlasConfig {
            atlas_size: 512,
            min_tile_size: 256,
            max_tile_size: 512,
            tile_gutter: 2,
            stale_frame_limit: 10,
            allow_priority_eviction: true,
        })
        .unwrap();

        atlas
            .allocate(ShadowRequest::new(ShadowTileKey::spot(1), 512, 10.0, false))
            .unwrap();

        let err = atlas.allocate(ShadowRequest::new(ShadowTileKey::spot(2), 256, 5.0, true));
        assert!(matches!(err, Err(ShadowAtlasError::OutOfSpace { .. })));
        assert!(atlas.get(ShadowTileKey::spot(1)).is_some());
        assert_eq!(atlas.stats().evictions, 0);
    }

    #[test]
    fn priority_eviction_repacks_multiple_smaller_tiles() {
        let mut atlas = ShadowAtlas::new(ShadowAtlasConfig {
            atlas_size: 512,
            min_tile_size: 256,
            max_tile_size: 512,
            tile_gutter: 2,
            stale_frame_limit: 10,
            allow_priority_eviction: true,
        })
        .unwrap();

        for id in 0..4 {
            atlas
                .allocate(ShadowRequest::new(ShadowTileKey::spot(id), 256, 1.0, false))
                .unwrap();
        }

        let res = atlas
            .allocate(ShadowRequest::new(
                ShadowTileKey::directional(100, 0),
                512,
                50.0,
                true,
            ))
            .unwrap();
        assert_eq!(res.status, AllocationStatus::AllocatedAfterRepack);
        assert_eq!(res.evicted.len(), 4);
        assert_eq!(atlas.stats().allocated_tiles, 1);
        assert_eq!(atlas.stats().repacks, 1);
        assert_no_overlaps(&atlas);
    }

    #[test]
    fn point_cubemap_rolls_back_on_failure() {
        let mut atlas = ShadowAtlas::new(ShadowAtlasConfig {
            atlas_size: 512,
            min_tile_size: 256,
            max_tile_size: 256,
            tile_gutter: 2,
            stale_frame_limit: 10,
            allow_priority_eviction: false,
        })
        .unwrap();

        // Only 4 slots exist, so 6 cubemap faces cannot fit.
        let err = atlas.allocate_point_cubemap(5, 256, 1.0, true);
        assert!(matches!(err, Err(ShadowAtlasError::OutOfSpace { .. })));
        assert_eq!(atlas.stats().allocated_tiles, 0);
    }

    #[test]
    fn json_roundtrip_preserves_state() {
        let mut atlas = ShadowAtlas::new(ShadowAtlasConfig {
            atlas_size: 1024,
            min_tile_size: 128,
            max_tile_size: 512,
            tile_gutter: 2,
            stale_frame_limit: 8,
            allow_priority_eviction: true,
        })
        .unwrap();

        atlas
            .allocate_directional_csm(1, &[512, 256], 8.0, true)
            .unwrap();
        atlas.allocate_point_cubemap(2, 128, 4.0, false).unwrap();
        atlas.begin_frame();

        let json = atlas.to_json().unwrap();
        let restored = ShadowAtlas::from_json(&json).unwrap();

        assert_eq!(restored.current_frame(), atlas.current_frame());
        assert_eq!(
            restored.stats().allocated_tiles,
            atlas.stats().allocated_tiles
        );
        assert_eq!(
            restored.get(ShadowTileKey::directional(1, 0)),
            atlas.get(ShadowTileKey::directional(1, 0))
        );
        assert_eq!(
            restored.get(ShadowTileKey::point_face(2, 5)),
            atlas.get(ShadowTileKey::point_face(2, 5))
        );
        assert_no_overlaps(&restored);
    }
}
