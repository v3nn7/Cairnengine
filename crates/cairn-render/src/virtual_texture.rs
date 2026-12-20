//! Virtual texturing page table, LRU physical tile allocator, and feedback deduplicator.
//!
//! This module implements the CPU-side residency management core for sparse virtual
//! textures (SVT / megatextures):
//! - [`PageTable`]: sparse mapping from [`VirtualPageId`] to physical atlas tiles with
//!   hierarchical mip-chain fallback resolution.
//! - [`LruTileAllocator`]: fixed-capacity physical tile pool using an intrusive
//!   index-based LRU doubly-linked list (O(1) allocate, touch, free, pin).
//! - [`FeedbackDeduplicator`]: per-frame feedback sample deduplication with coverage
//!   weighting, in-flight suppression, and deterministic priority sorting.
//! - [`VirtualTextureSystem`]: coordinates all three components across frames.

use glam::{UVec2, Vec2};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fmt;

/// Identifies a single virtual texture page at a given mip level.
///
/// Mip `0` is the finest (highest-resolution) level; larger values are coarser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct VirtualPageId {
    /// Mip level index (`0` = finest).
    pub mip: u8,
    /// Horizontal page coordinate at this mip level.
    pub x: u32,
    /// Vertical page coordinate at this mip level.
    pub y: u32,
}

impl VirtualPageId {
    /// Constructs a new virtual page identifier.
    #[must_use]
    pub const fn new(mip: u8, x: u32, y: u32) -> Self {
        Self { mip, x, y }
    }

    /// Returns the parent page at the next coarser mip level (`mip + 1`),
    /// or `None` if `mip == u8::MAX`.
    #[must_use]
    pub const fn parent(self) -> Option<Self> {
        match self.mip.checked_add(1) {
            Some(next_mip) => Some(Self {
                mip: next_mip,
                x: self.x / 2,
                y: self.y / 2,
            }),
            None => None,
        }
    }
}

/// Strongly-typed index of a tile slot inside the physical cache texture atlas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PhysicalTileId(pub u32);

impl PhysicalTileId {
    /// Converts this linear tile index to 2D atlas tile coordinates `(col, row)`.
    #[must_use]
    pub const fn tile_coords(self, tiles_per_row: u32) -> UVec2 {
        if tiles_per_row == 0 {
            return UVec2::ZERO;
        }
        UVec2::new(self.0 % tiles_per_row, self.0 / tiles_per_row)
    }

    /// Computes the pixel origin of the usable interior of this tile in the physical atlas,
    /// accounting for per-side border padding.
    #[must_use]
    pub const fn atlas_pixel_origin(
        self,
        tiles_per_row: u32,
        tile_size: u32,
        tile_border: u32,
    ) -> UVec2 {
        let coords = self.tile_coords(tiles_per_row);
        let padded = tile_size.saturating_add(tile_border.saturating_mul(2));
        UVec2::new(
            coords.x.saturating_mul(padded).saturating_add(tile_border),
            coords.y.saturating_mul(padded).saturating_add(tile_border),
        )
    }
}

/// Configuration describing a virtual texture and its physical cache atlas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualTextureConfig {
    /// Virtual texture width in texels at mip 0.
    pub virtual_width: u32,
    /// Virtual texture height in texels at mip 0.
    pub virtual_height: u32,
    /// Usable interior size of each square tile in texels (excluding borders).
    pub tile_size: u32,
    /// Gutter/border padding on each side of a physical tile in texels.
    pub tile_border: u32,
    /// Number of tiles horizontally in the physical cache atlas.
    pub physical_tiles_x: u32,
    /// Number of tiles vertically in the physical cache atlas.
    pub physical_tiles_y: u32,
    /// Maximum valid mip level (inclusive). Mip `0` is finest.
    pub max_mip: u8,
}

impl VirtualTextureConfig {
    /// Validates configuration invariants.
    pub fn validate(&self) -> Result<(), VirtualTextureError> {
        if self.virtual_width == 0 || self.virtual_height == 0 {
            return Err(VirtualTextureError::InvalidConfig(
                "virtual texture dimensions must be non-zero",
            ));
        }
        if self.tile_size == 0 {
            return Err(VirtualTextureError::InvalidConfig(
                "tile_size must be non-zero",
            ));
        }
        if self.total_physical_tiles() == 0 {
            return Err(VirtualTextureError::InvalidConfig(
                "physical tile pool capacity must be non-zero",
            ));
        }
        if self.max_mip >= 32 {
            return Err(VirtualTextureError::InvalidConfig(
                "max_mip must be less than 32",
            ));
        }
        Ok(())
    }

    /// Total number of tile slots in the physical cache atlas.
    #[must_use]
    pub const fn total_physical_tiles(&self) -> u32 {
        self.physical_tiles_x.saturating_mul(self.physical_tiles_y)
    }

    /// Physical tile edge length in texels including borders on both sides.
    #[must_use]
    pub const fn padded_tile_size(&self) -> u32 {
        self.tile_size
            .saturating_add(self.tile_border.saturating_mul(2))
    }

    /// Returns `(pages_x, pages_y)` covering the virtual texture at the given mip level.
    ///
    /// Returns `(0, 0)` if `mip > self.max_mip`.
    #[must_use]
    pub const fn pages_at_mip(&self, mip: u8) -> (u32, u32) {
        if mip > self.max_mip || mip >= 32 {
            return (0, 0);
        }
        let raw_w = self.virtual_width >> mip;
        let raw_h = self.virtual_height >> mip;
        let mip_w = if raw_w > 0 { raw_w } else { 1 };
        let mip_h = if raw_h > 0 { raw_h } else { 1 };
        let pages_x = mip_w.div_ceil(self.tile_size);
        let pages_y = mip_h.div_ceil(self.tile_size);
        (pages_x, pages_y)
    }

    /// Returns `true` if `page` lies within the bounds of this virtual texture.
    #[must_use]
    pub const fn is_valid_page(&self, page: VirtualPageId) -> bool {
        let (pages_x, pages_y) = self.pages_at_mip(page.mip);
        page.x < pages_x && page.y < pages_y
    }

    /// Maps normalized UV coordinates in `[0, 1]` to a virtual page at `mip`.
    ///
    /// Coordinates are clamped to `[0, 1)` before page quantization.
    #[must_use]
    pub fn page_for_uv(&self, uv: Vec2, mip: u8) -> Option<VirtualPageId> {
        let (pages_x, pages_y) = self.pages_at_mip(mip);
        if pages_x == 0 || pages_y == 0 {
            return None;
        }
        let u = uv.x.clamp(0.0, 1.0 - f32::EPSILON);
        let v = uv.y.clamp(0.0, 1.0 - f32::EPSILON);
        let x = ((u * pages_x as f32).floor() as u32).min(pages_x - 1);
        let y = ((v * pages_y as f32).floor() as u32).min(pages_y - 1);
        Some(VirtualPageId::new(mip, x, y))
    }
}

/// Errors produced by virtual texture configuration or page operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VirtualTextureError {
    /// Configuration failed validation.
    InvalidConfig(&'static str),
    /// A virtual page lies outside the configured texture bounds.
    PageOutOfBounds(VirtualPageId),
    /// The physical tile pool has no free or evictable (unpinned) tiles.
    PoolExhausted,
}

impl fmt::Display for VirtualTextureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(msg) => write!(f, "invalid virtual texture config: {msg}"),
            Self::PageOutOfBounds(page) => write!(
                f,
                "virtual page out of bounds: mip={} ({}, {})",
                page.mip, page.x, page.y
            ),
            Self::PoolExhausted => {
                write!(f, "physical tile pool exhausted (all tiles pinned)")
            }
        }
    }
}

impl std::error::Error for VirtualTextureError {}

/// Metadata for a resident virtual page in [`PageTable`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageEntry {
    /// Physical tile holding this page's texel data.
    pub tile: PhysicalTileId,
    /// Last frame index on which this page was mapped or touched.
    pub last_used_frame: u64,
    /// Whether this page is pinned against eviction.
    pub pinned: bool,
}

/// Result of resolving a virtual page through the mip-chain fallback table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedPage {
    /// The resident page actually used (may be a coarser ancestor of the query).
    pub resident_page: VirtualPageId,
    /// Physical tile mapped to `resident_page`.
    pub tile: PhysicalTileId,
    /// Difference in mip levels (`resident_page.mip - requested.mip`). `0` is an exact hit.
    pub fallback_delta: u8,
}

impl ResolvedPage {
    /// Returns `true` if the requested page itself was resident (no fallback).
    #[must_use]
    pub const fn is_exact(self) -> bool {
        self.fallback_delta == 0
    }
}

/// Compact indirection entry suitable for uploading to a GPU page table texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct IndirectionTexel {
    /// Tile column index in the physical atlas.
    pub tile_x: u16,
    /// Tile row index in the physical atlas.
    pub tile_y: u16,
    /// Mip level of the resident page referenced by this entry.
    pub mip: u8,
    /// Whether a valid resident page (exact or fallback) was found.
    pub resident: bool,
}

/// Sparse virtual texture page table mapping [`VirtualPageId`] to physical atlas tiles.
#[derive(Debug, Clone, Default)]
pub struct PageTable {
    entries: HashMap<VirtualPageId, PageEntry>,
    max_mip: u8,
}

impl PageTable {
    /// Creates an empty sparse page table bounded by `max_mip`.
    #[must_use]
    pub fn new(max_mip: u8) -> Self {
        Self {
            entries: HashMap::new(),
            max_mip,
        }
    }

    /// Maps `page` to `tile`, recording `frame` as its last-used frame.
    ///
    /// Returns the previously mapped tile if `page` was already resident.
    pub fn map(
        &mut self,
        page: VirtualPageId,
        tile: PhysicalTileId,
        frame: u64,
    ) -> Option<PhysicalTileId> {
        let prev = self.entries.insert(
            page,
            PageEntry {
                tile,
                last_used_frame: frame,
                pinned: false,
            },
        );
        prev.map(|e| e.tile)
    }

    /// Unmaps `page`, returning its previously mapped physical tile if resident.
    pub fn unmap(&mut self, page: VirtualPageId) -> Option<PhysicalTileId> {
        self.entries.remove(&page).map(|e| e.tile)
    }

    /// Updates `last_used_frame` for a resident page and returns its tile.
    pub fn touch(&mut self, page: VirtualPageId, frame: u64) -> Option<PhysicalTileId> {
        let entry = self.entries.get_mut(&page)?;
        entry.last_used_frame = frame;
        Some(entry.tile)
    }

    /// Sets the pinned flag on a resident page. Returns `false` if the page is not resident.
    pub fn set_pinned(&mut self, page: VirtualPageId, pinned: bool) -> bool {
        if let Some(entry) = self.entries.get_mut(&page) {
            entry.pinned = pinned;
            true
        } else {
            false
        }
    }

    /// Looks up the residency entry for `page` without fallback.
    #[must_use]
    pub fn get(&self, page: VirtualPageId) -> Option<&PageEntry> {
        self.entries.get(&page)
    }

    /// Returns `true` if `page` is currently resident.
    #[must_use]
    pub fn is_resident(&self, page: VirtualPageId) -> bool {
        self.entries.contains_key(&page)
    }

    /// Returns the number of currently resident pages.
    #[must_use]
    pub fn resident_count(&self) -> usize {
        self.entries.len()
    }

    /// Iterates over all resident `(page, entry)` pairs.
    pub fn resident_pages(&self) -> impl Iterator<Item = (&VirtualPageId, &PageEntry)> {
        self.entries.iter()
    }

    /// Resolves `page` to the finest resident page along its ancestor mip chain.
    ///
    /// Returns `None` if neither `page` nor any coarser ancestor up to `max_mip` is resident.
    #[must_use]
    pub fn resolve_with_fallback(&self, page: VirtualPageId) -> Option<ResolvedPage> {
        let mut current = page;
        let mut delta = 0u8;
        while current.mip <= self.max_mip {
            if let Some(entry) = self.entries.get(&current) {
                return Some(ResolvedPage {
                    resident_page: current,
                    tile: entry.tile,
                    fallback_delta: delta,
                });
            }
            if current.mip == self.max_mip {
                break;
            }
            current = current.parent()?;
            delta = delta.saturating_add(1);
        }
        None
    }

    /// Builds a compact [`IndirectionTexel`] for `page` using mip-chain fallback.
    #[must_use]
    pub fn indirection_texel(&self, page: VirtualPageId, tiles_per_row: u32) -> IndirectionTexel {
        match self.resolve_with_fallback(page) {
            Some(resolved) => {
                let coords = resolved.tile.tile_coords(tiles_per_row);
                IndirectionTexel {
                    tile_x: coords.x as u16,
                    tile_y: coords.y as u16,
                    mip: resolved.resident_page.mip,
                    resident: true,
                }
            }
            None => IndirectionTexel::default(),
        }
    }

    /// Removes all entries from the page table.
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Result of attempting to allocate a physical tile from [`LruTileAllocator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllocationResult {
    /// A previously free tile was allocated.
    Allocated(PhysicalTileId),
    /// The least-recently-used unpinned tile was evicted and reassigned.
    Evicted {
        /// Reassigned physical tile slot.
        tile: PhysicalTileId,
        /// Virtual page that was evicted from `tile`.
        evicted_page: VirtualPageId,
    },
    /// No free or evictable tiles remain (capacity is zero or all tiles are pinned).
    PoolExhausted,
}

#[derive(Debug, Clone, Copy)]
struct LruNode {
    owner: Option<VirtualPageId>,
    prev: Option<u32>,
    next: Option<u32>,
    last_used_frame: u64,
    pinned: bool,
    in_lru: bool,
}

/// Fixed-capacity physical tile allocator with O(1) intrusive LRU eviction.
///
/// Uses an index-based doubly-linked list stored inside a contiguous `Vec` with no `unsafe`
/// code. Pinned tiles are detached from the eviction list until unpinned.
#[derive(Debug, Clone)]
pub struct LruTileAllocator {
    nodes: Vec<LruNode>,
    free_list: Vec<u32>,
    head: Option<u32>, // least recently used
    tail: Option<u32>, // most recently used
    allocated_count: usize,
    pinned_count: usize,
}

impl LruTileAllocator {
    /// Creates a new physical tile allocator with `capacity` tile slots (`0..capacity`).
    #[must_use]
    pub fn new(capacity: u32) -> Self {
        let cap = capacity as usize;
        let nodes = vec![
            LruNode {
                owner: None,
                prev: None,
                next: None,
                last_used_frame: 0,
                pinned: false,
                in_lru: false,
            };
            cap
        ];
        // Pop order yields tile 0, 1, 2, ... first.
        let free_list = (0..capacity).rev().collect();
        Self {
            nodes,
            free_list,
            head: None,
            tail: None,
            allocated_count: 0,
            pinned_count: 0,
        }
    }

    /// Total tile capacity of this allocator.
    #[must_use]
    pub fn capacity(&self) -> u32 {
        self.nodes.len() as u32
    }

    /// Number of currently unallocated free tiles.
    #[must_use]
    pub fn free_count(&self) -> usize {
        self.free_list.len()
    }

    /// Number of currently allocated tiles (including pinned tiles).
    #[must_use]
    pub fn allocated_count(&self) -> usize {
        self.allocated_count
    }

    /// Number of currently pinned tiles.
    #[must_use]
    pub fn pinned_count(&self) -> usize {
        self.pinned_count
    }

    /// Returns the virtual page currently owning `tile`, if allocated.
    #[must_use]
    pub fn owner(&self, tile: PhysicalTileId) -> Option<VirtualPageId> {
        self.nodes.get(tile.0 as usize).and_then(|n| n.owner)
    }

    /// Returns the least-recently-used evictable `(tile, page)` without modifying state.
    #[must_use]
    pub fn peek_lru(&self) -> Option<(PhysicalTileId, VirtualPageId)> {
        let idx = self.head?;
        let owner = self.nodes[idx as usize].owner?;
        Some((PhysicalTileId(idx), owner))
    }

    /// Allocates a physical tile for `owner`, evicting the LRU unpinned tile if full.
    pub fn allocate(&mut self, owner: VirtualPageId, frame: u64) -> AllocationResult {
        if let Some(idx) = self.free_list.pop() {
            let node = &mut self.nodes[idx as usize];
            node.owner = Some(owner);
            node.last_used_frame = frame;
            node.pinned = false;
            self.allocated_count += 1;
            self.push_tail(idx);
            return AllocationResult::Allocated(PhysicalTileId(idx));
        }

        let Some(idx) = self.head else {
            return AllocationResult::PoolExhausted;
        };

        let evicted_page = match self.nodes[idx as usize].owner {
            Some(page) => page,
            None => return AllocationResult::PoolExhausted,
        };

        self.remove_from_lru(idx);
        let node = &mut self.nodes[idx as usize];
        node.owner = Some(owner);
        node.last_used_frame = frame;
        node.pinned = false;
        self.push_tail(idx);

        AllocationResult::Evicted {
            tile: PhysicalTileId(idx),
            evicted_page,
        }
    }

    /// Marks an allocated `tile` as most recently used on `frame`.
    ///
    /// Returns `false` if `tile` is out of bounds or not currently allocated.
    pub fn touch(&mut self, tile: PhysicalTileId, frame: u64) -> bool {
        let idx = tile.0;
        let Some(node) = self.nodes.get_mut(idx as usize) else {
            return false;
        };
        if node.owner.is_none() {
            return false;
        }
        node.last_used_frame = frame;
        if node.in_lru {
            if self.tail != Some(idx) {
                self.remove_from_lru(idx);
                self.push_tail(idx);
            }
        }
        true
    }

    /// Pins or unpins an allocated tile.
    ///
    /// Pinned tiles cannot be evicted and are excluded from the LRU list until unpinned.
    /// Returns `false` if `tile` is out of bounds or not currently allocated.
    pub fn pin(&mut self, tile: PhysicalTileId, pinned: bool) -> bool {
        let idx = tile.0;
        let Some(node) = self.nodes.get(idx as usize) else {
            return false;
        };
        if node.owner.is_none() {
            return false;
        }
        if node.pinned == pinned {
            return true;
        }

        if pinned {
            self.remove_from_lru(idx);
            self.nodes[idx as usize].pinned = true;
            self.pinned_count += 1;
        } else {
            self.nodes[idx as usize].pinned = false;
            self.pinned_count -= 1;
            self.push_tail(idx);
        }
        true
    }

    /// Frees an allocated `tile`, returning its former owner if it was allocated.
    pub fn free(&mut self, tile: PhysicalTileId) -> Option<VirtualPageId> {
        let idx = tile.0;
        let node = self.nodes.get(idx as usize)?;
        let owner = node.owner?;
        let was_pinned = node.pinned;

        if node.in_lru {
            self.remove_from_lru(idx);
        }
        let node = &mut self.nodes[idx as usize];
        node.owner = None;
        node.last_used_frame = 0;
        node.pinned = false;
        self.allocated_count -= 1;
        if was_pinned {
            self.pinned_count -= 1;
        }
        self.free_list.push(idx);
        Some(owner)
    }

    /// Checks internal LRU doubly-linked list and counter invariants.
    #[cfg(test)]
    pub(crate) fn check_invariants(&self) -> bool {
        if self.allocated_count + self.free_list.len() != self.nodes.len() {
            return false;
        }
        let mut seen = HashSet::new();
        let mut cur = self.head;
        let mut prev = None;
        while let Some(idx) = cur {
            if !seen.insert(idx) {
                return false;
            }
            let node = &self.nodes[idx as usize];
            if !node.in_lru || node.pinned || node.owner.is_none() || node.prev != prev {
                return false;
            }
            prev = Some(idx);
            cur = node.next;
        }
        if prev != self.tail {
            return false;
        }
        seen.len() + self.pinned_count == self.allocated_count
    }

    fn push_tail(&mut self, idx: u32) {
        debug_assert!(!self.nodes[idx as usize].in_lru);
        let old_tail = self.tail;
        let node = &mut self.nodes[idx as usize];
        node.prev = old_tail;
        node.next = None;
        node.in_lru = true;

        if let Some(t) = old_tail {
            self.nodes[t as usize].next = Some(idx);
        } else {
            self.head = Some(idx);
        }
        self.tail = Some(idx);
    }

    fn remove_from_lru(&mut self, idx: u32) {
        if !self.nodes[idx as usize].in_lru {
            return;
        }
        let prev = self.nodes[idx as usize].prev;
        let next = self.nodes[idx as usize].next;

        if let Some(p) = prev {
            self.nodes[p as usize].next = next;
        } else {
            self.head = next;
        }

        if let Some(n) = next {
            self.nodes[n as usize].prev = prev;
        } else {
            self.tail = prev;
        }

        let node = &mut self.nodes[idx as usize];
        node.prev = None;
        node.next = None;
        node.in_lru = false;
    }
}

/// Deduplicated virtual page streaming request emitted for a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedbackRequest {
    /// Virtual page requested to be streamed into physical memory.
    pub page: VirtualPageId,
    /// Accumulated feedback sample weight for this page during the frame.
    pub sample_count: u32,
    /// Frame index on which this request was emitted.
    pub frame: u64,
}

/// Per-frame feedback request deduplicator with in-flight suppression.
///
/// Accumulates raw GPU feedback samples, collapses duplicates into coverage-weighted
/// counts, skips pages already in flight or resident, and emits a deterministically
/// prioritized batch capped to a streaming budget.
#[derive(Debug, Clone, Default)]
pub struct FeedbackDeduplicator {
    pending: HashMap<VirtualPageId, u32>,
    in_flight: HashSet<VirtualPageId>,
    total_recorded: u64,
    total_deduplicated: u64,
}

impl FeedbackDeduplicator {
    /// Creates an empty feedback deduplicator.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a single feedback sample for `page`.
    pub fn record(&mut self, page: VirtualPageId) {
        self.record_with_weight(page, 1);
    }

    /// Records a feedback sample for `page` with an explicit weight (e.g. pixel coverage).
    pub fn record_with_weight(&mut self, page: VirtualPageId, weight: u32) {
        if weight == 0 {
            return;
        }
        self.total_recorded = self.total_recorded.saturating_add(1);
        if self.in_flight.contains(&page) {
            self.total_deduplicated = self.total_deduplicated.saturating_add(1);
            return;
        }
        match self.pending.get_mut(&page) {
            Some(count) => {
                *count = count.saturating_add(weight);
                self.total_deduplicated = self.total_deduplicated.saturating_add(1);
            }
            None => {
                self.pending.insert(page, weight);
            }
        }
    }

    /// Records a slice of raw feedback samples.
    pub fn record_batch(&mut self, pages: &[VirtualPageId]) {
        for &page in pages {
            self.record(page);
        }
    }

    /// Marks `page` as currently streaming so duplicate requests are suppressed.
    pub fn mark_in_flight(&mut self, page: VirtualPageId) {
        self.in_flight.insert(page);
        self.pending.remove(&page);
    }

    /// Clears the in-flight marker for `page` after load completion or cancellation.
    pub fn complete_in_flight(&mut self, page: VirtualPageId) -> bool {
        self.in_flight.remove(&page)
    }

    /// Returns `true` if `page` is currently marked in-flight.
    #[must_use]
    pub fn is_in_flight(&self, page: VirtualPageId) -> bool {
        self.in_flight.contains(&page)
    }

    /// Number of unique pages currently awaiting flush.
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    /// Number of pages currently marked in-flight.
    #[must_use]
    pub fn in_flight_count(&self) -> usize {
        self.in_flight.len()
    }

    /// Total raw feedback samples recorded since creation.
    #[must_use]
    pub fn total_recorded(&self) -> u64 {
        self.total_recorded
    }

    /// Total feedback samples collapsed as duplicates or suppressed as in-flight.
    #[must_use]
    pub fn total_deduplicated(&self) -> u64 {
        self.total_deduplicated
    }

    /// Drains and clears pending feedback requests, returning up to `max_requests`
    /// non-resident, non-in-flight entries sorted by priority.
    ///
    /// Ordering priority:
    /// 1. Highest `sample_count` first (greatest screen coverage).
    /// 2. Coarser `mip` first (so fallback ancestors populate earlier).
    /// 3. Ascending `(x, y)` for deterministic tie-breaking.
    pub fn drain_sorted(
        &mut self,
        max_requests: usize,
        frame: u64,
        is_resident: impl Fn(VirtualPageId) -> bool,
    ) -> Vec<FeedbackRequest> {
        let mut requests: Vec<FeedbackRequest> = self
            .pending
            .drain()
            .filter(|(page, _)| !self.in_flight.contains(page) && !is_resident(*page))
            .map(|(page, sample_count)| FeedbackRequest {
                page,
                sample_count,
                frame,
            })
            .collect();

        requests.sort_by(|a, b| {
            b.sample_count
                .cmp(&a.sample_count)
                .then_with(|| b.page.mip.cmp(&a.page.mip))
                .then_with(|| a.page.x.cmp(&b.page.x))
                .then_with(|| a.page.y.cmp(&b.page.y))
        });

        requests.truncate(max_requests);
        requests
    }

    /// Discards all pending (unflushed) feedback requests without touching in-flight state.
    pub fn clear_pending(&mut self) {
        self.pending.clear();
    }
}

/// Cumulative runtime counters for [`VirtualTextureSystem`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualTextureStats {
    /// Exact page table hits.
    pub hits: u64,
    /// Page table lookups that fell back to a coarser ancestor mip.
    pub fallbacks: u64,
    /// Page table lookups where no ancestor was resident.
    pub misses: u64,
    /// Physical tiles allocated from the free list.
    pub allocations: u64,
    /// Physical tiles evicted via LRU to satisfy new allocations.
    pub evictions: u64,
    /// Streaming requests emitted by [`VirtualTextureSystem::flush_requests`].
    pub requests_emitted: u64,
}

/// Coordinated virtual texture residency manager combining [`PageTable`],
/// [`LruTileAllocator`], and [`FeedbackDeduplicator`].
#[derive(Debug, Clone)]
pub struct VirtualTextureSystem {
    config: VirtualTextureConfig,
    page_table: PageTable,
    allocator: LruTileAllocator,
    deduplicator: FeedbackDeduplicator,
    frame: u64,
    stats: VirtualTextureStats,
}

impl VirtualTextureSystem {
    /// Constructs a new virtual texture system from a validated configuration.
    pub fn new(config: VirtualTextureConfig) -> Result<Self, VirtualTextureError> {
        config.validate()?;
        let page_table = PageTable::new(config.max_mip);
        let allocator = LruTileAllocator::new(config.total_physical_tiles());
        Ok(Self {
            config,
            page_table,
            allocator,
            deduplicator: FeedbackDeduplicator::new(),
            frame: 0,
            stats: VirtualTextureStats::default(),
        })
    }

    /// Advances the internal frame counter.
    pub fn begin_frame(&mut self) {
        self.frame = self.frame.saturating_add(1);
    }

    /// Current frame index.
    #[must_use]
    pub fn current_frame(&self) -> u64 {
        self.frame
    }

    /// Returns the immutable system configuration.
    #[must_use]
    pub fn config(&self) -> &VirtualTextureConfig {
        &self.config
    }

    /// Returns cumulative residency statistics.
    #[must_use]
    pub fn stats(&self) -> &VirtualTextureStats {
        &self.stats
    }

    /// Returns a shared reference to the sparse page table.
    #[must_use]
    pub fn page_table(&self) -> &PageTable {
        &self.page_table
    }

    /// Returns a shared reference to the LRU physical tile allocator.
    #[must_use]
    pub fn allocator(&self) -> &LruTileAllocator {
        &self.allocator
    }

    /// Returns a shared reference to the feedback deduplicator.
    #[must_use]
    pub fn deduplicator(&self) -> &FeedbackDeduplicator {
        &self.deduplicator
    }

    /// Ingests raw feedback page samples for the current frame.
    ///
    /// - Out-of-bounds pages are ignored.
    /// - Resident pages are touched in both the page table and LRU allocator.
    /// - Non-resident pages are queued into the deduplicator for streaming.
    pub fn submit_feedback(&mut self, pages: &[VirtualPageId]) {
        for &page in pages {
            if !self.config.is_valid_page(page) {
                continue;
            }
            if let Some(tile) = self.page_table.touch(page, self.frame) {
                self.allocator.touch(tile, self.frame);
            } else {
                self.deduplicator.record(page);
            }
        }
    }

    /// Drains up to `max_requests` deduplicated streaming requests and marks them in-flight.
    pub fn flush_requests(&mut self, max_requests: usize) -> Vec<FeedbackRequest> {
        let table = &self.page_table;
        let requests = self
            .deduplicator
            .drain_sorted(max_requests, self.frame, |page| table.is_resident(page));
        for req in &requests {
            self.deduplicator.mark_in_flight(req.page);
        }
        self.stats.requests_emitted = self
            .stats
            .requests_emitted
            .saturating_add(requests.len() as u64);
        requests
    }

    /// Commits a finished page load into the physical atlas and updates the page table.
    ///
    /// If the page is already resident, touches it and returns [`AllocationResult::Allocated`]
    /// with its existing tile. If the pool is full, evicts the LRU unpinned tile and unmaps
    /// the evicted page from the page table.
    pub fn complete_page_load(
        &mut self,
        page: VirtualPageId,
    ) -> Result<AllocationResult, VirtualTextureError> {
        if !self.config.is_valid_page(page) {
            return Err(VirtualTextureError::PageOutOfBounds(page));
        }
        self.deduplicator.complete_in_flight(page);

        if let Some(existing) = self.page_table.touch(page, self.frame) {
            self.allocator.touch(existing, self.frame);
            return Ok(AllocationResult::Allocated(existing));
        }

        let result = self.allocator.allocate(page, self.frame);
        match result {
            AllocationResult::Allocated(tile) => {
                self.page_table.map(page, tile, self.frame);
                self.stats.allocations = self.stats.allocations.saturating_add(1);
                Ok(result)
            }
            AllocationResult::Evicted { tile, evicted_page } => {
                self.page_table.unmap(evicted_page);
                self.page_table.map(page, tile, self.frame);
                self.stats.evictions = self.stats.evictions.saturating_add(1);
                Ok(result)
            }
            AllocationResult::PoolExhausted => Err(VirtualTextureError::PoolExhausted),
        }
    }

    /// Cancels an in-flight load for `page` so it may be requested again later.
    pub fn cancel_page_load(&mut self, page: VirtualPageId) {
        self.deduplicator.complete_in_flight(page);
    }

    /// Explicitly evicts a resident page, returning its physical tile to the free list.
    pub fn evict_page(&mut self, page: VirtualPageId) -> bool {
        if let Some(tile) = self.page_table.unmap(page) {
            self.allocator.free(tile);
            true
        } else {
            false
        }
    }

    /// Pins or unpins a resident page against LRU eviction.
    pub fn set_pinned(&mut self, page: VirtualPageId, pinned: bool) -> bool {
        if let Some(entry) = self.page_table.get(page) {
            let tile = entry.tile;
            self.page_table.set_pinned(page, pinned);
            self.allocator.pin(tile, pinned)
        } else {
            false
        }
    }

    /// Resolves `page` with mip-chain fallback and updates hit/fallback/miss counters.
    pub fn resolve(&mut self, page: VirtualPageId) -> Option<ResolvedPage> {
        let resolved = self.page_table.resolve_with_fallback(page);
        match resolved {
            Some(r) if r.is_exact() => {
                self.stats.hits = self.stats.hits.saturating_add(1);
            }
            Some(_) => {
                self.stats.fallbacks = self.stats.fallbacks.saturating_add(1);
            }
            None => {
                self.stats.misses = self.stats.misses.saturating_add(1);
            }
        }
        resolved
    }

    /// Returns the GPU-ready [`IndirectionTexel`] for `page`.
    #[must_use]
    pub fn indirection_for(&self, page: VirtualPageId) -> IndirectionTexel {
        self.page_table
            .indirection_texel(page, self.config.physical_tiles_x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config(phys_x: u32, phys_y: u32) -> VirtualTextureConfig {
        VirtualTextureConfig {
            virtual_width: 1024,
            virtual_height: 1024,
            tile_size: 128,
            tile_border: 4,
            physical_tiles_x: phys_x,
            physical_tiles_y: phys_y,
            max_mip: 3,
        }
    }

    #[test]
    fn config_validation_rejects_invalid_inputs() {
        let mut cfg = test_config(4, 4);
        assert!(cfg.validate().is_ok());

        cfg.virtual_width = 0;
        assert!(matches!(
            cfg.validate(),
            Err(VirtualTextureError::InvalidConfig(_))
        ));

        cfg = test_config(4, 4);
        cfg.tile_size = 0;
        assert!(cfg.validate().is_err());

        cfg = test_config(0, 4);
        assert!(cfg.validate().is_err());

        cfg = test_config(4, 4);
        cfg.max_mip = 32;
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn config_pages_and_uv_mapping() {
        let cfg = test_config(4, 4);
        assert_eq!(cfg.pages_at_mip(0), (8, 8));
        assert_eq!(cfg.pages_at_mip(1), (4, 4));
        assert_eq!(cfg.pages_at_mip(2), (2, 2));
        assert_eq!(cfg.pages_at_mip(3), (1, 1));
        assert_eq!(cfg.pages_at_mip(4), (0, 0));

        assert!(cfg.is_valid_page(VirtualPageId::new(0, 7, 7)));
        assert!(!cfg.is_valid_page(VirtualPageId::new(0, 8, 0)));
        assert!(!cfg.is_valid_page(VirtualPageId::new(4, 0, 0)));

        assert_eq!(
            cfg.page_for_uv(Vec2::new(0.0, 0.0), 0),
            Some(VirtualPageId::new(0, 0, 0))
        );
        assert_eq!(
            cfg.page_for_uv(Vec2::new(1.0, 1.0), 0),
            Some(VirtualPageId::new(0, 7, 7))
        );
        assert_eq!(
            cfg.page_for_uv(Vec2::new(-0.5, 0.5), 1),
            Some(VirtualPageId::new(1, 0, 2))
        );
        assert_eq!(cfg.page_for_uv(Vec2::new(0.5, 0.5), 4), None);
    }

    #[test]
    fn physical_tile_atlas_coordinates_include_border() {
        let tile = PhysicalTileId(5);
        assert_eq!(tile.tile_coords(4), UVec2::new(1, 1));
        // padded = 128 + 2*4 = 136; origin = (1*136 + 4, 1*136 + 4) = (140, 140)
        assert_eq!(tile.atlas_pixel_origin(4, 128, 4), UVec2::new(140, 140));
        assert_eq!(PhysicalTileId(3).tile_coords(0), UVec2::ZERO);
    }

    #[test]
    fn page_table_fallback_resolution_and_indirection() {
        let mut table = PageTable::new(3);
        let root = VirtualPageId::new(3, 0, 0);
        let mid = VirtualPageId::new(1, 1, 2);
        let leaf = VirtualPageId::new(0, 3, 5);

        assert_eq!(table.resolve_with_fallback(leaf), None);
        assert!(!table.indirection_texel(leaf, 4).resident);

        table.map(root, PhysicalTileId(0), 1);
        let resolved = table.resolve_with_fallback(leaf).unwrap();
        assert_eq!(resolved.resident_page, root);
        assert_eq!(resolved.tile, PhysicalTileId(0));
        assert_eq!(resolved.fallback_delta, 3);
        assert!(!resolved.is_exact());

        // Mid ancestor (1, 1, 2) is parent of (0, 3, 5)
        table.map(mid, PhysicalTileId(6), 2);
        let resolved_mid = table.resolve_with_fallback(leaf).unwrap();
        assert_eq!(resolved_mid.resident_page, mid);
        assert_eq!(resolved_mid.fallback_delta, 1);

        let ind = table.indirection_texel(leaf, 4);
        assert!(ind.resident);
        assert_eq!(ind.tile_x, 2);
        assert_eq!(ind.tile_y, 1);
        assert_eq!(ind.mip, 1);

        table.map(leaf, PhysicalTileId(2), 3);
        let exact = table.resolve_with_fallback(leaf).unwrap();
        assert!(exact.is_exact());
        assert_eq!(exact.tile, PhysicalTileId(2));
    }

    #[test]
    fn lru_allocator_evicts_oldest_unpinned_and_respects_touch() {
        let mut alloc = LruTileAllocator::new(3);
        let p0 = VirtualPageId::new(0, 0, 0);
        let p1 = VirtualPageId::new(0, 1, 0);
        let p2 = VirtualPageId::new(0, 2, 0);
        let p3 = VirtualPageId::new(0, 3, 0);

        let t0 = match alloc.allocate(p0, 1) {
            AllocationResult::Allocated(t) => t,
            other => panic!("expected Allocated, got {other:?}"),
        };
        let t1 = match alloc.allocate(p1, 1) {
            AllocationResult::Allocated(t) => t,
            other => panic!("expected Allocated, got {other:?}"),
        };
        let _t2 = match alloc.allocate(p2, 1) {
            AllocationResult::Allocated(t) => t,
            other => panic!("expected Allocated, got {other:?}"),
        };
        assert!(alloc.check_invariants());
        assert_eq!(alloc.peek_lru(), Some((t0, p0)));

        // Touch p0 so p1 becomes least recently used.
        assert!(alloc.touch(t0, 2));
        assert!(alloc.check_invariants());
        assert_eq!(alloc.peek_lru(), Some((t1, p1)));

        // Next allocation must evict p1.
        assert_eq!(
            alloc.allocate(p3, 3),
            AllocationResult::Evicted {
                tile: t1,
                evicted_page: p1
            }
        );
        assert_eq!(alloc.owner(t1), Some(p3));
        assert!(alloc.check_invariants());
    }

    #[test]
    fn lru_allocator_pin_exhaustion_and_free() {
        let mut alloc = LruTileAllocator::new(2);
        let p0 = VirtualPageId::new(0, 0, 0);
        let p1 = VirtualPageId::new(0, 1, 0);
        let p2 = VirtualPageId::new(0, 2, 0);

        let AllocationResult::Allocated(t0) = alloc.allocate(p0, 1) else {
            panic!("expected allocation");
        };
        let AllocationResult::Allocated(t1) = alloc.allocate(p1, 1) else {
            panic!("expected allocation");
        };

        assert!(alloc.pin(t0, true));
        assert!(alloc.pin(t1, true));
        assert_eq!(alloc.pinned_count(), 2);
        assert!(alloc.check_invariants());

        // All tiles pinned => pool exhausted.
        assert_eq!(alloc.allocate(p2, 2), AllocationResult::PoolExhausted);

        // Unpin t0 so it becomes evictable.
        assert!(alloc.pin(t0, false));
        assert_eq!(alloc.pinned_count(), 1);
        assert_eq!(alloc.peek_lru(), Some((t0, p0)));
        assert!(alloc.check_invariants());

        // Freeing a pinned tile updates pinned_count and free_list.
        assert_eq!(alloc.free(t1), Some(p1));
        assert_eq!(alloc.pinned_count(), 0);
        assert_eq!(alloc.free_count(), 1);
        assert!(alloc.check_invariants());

        // Freeing an already-free tile returns None.
        assert_eq!(alloc.free(t1), None);
        assert!(!alloc.touch(t1, 3));
        assert!(!alloc.pin(t1, true));
    }

    #[test]
    fn feedback_deduplicator_weights_sorts_and_suppresses_in_flight() {
        let mut dedup = FeedbackDeduplicator::new();
        let fine_a = VirtualPageId::new(0, 1, 0);
        let fine_b = VirtualPageId::new(0, 0, 0);
        let coarse = VirtualPageId::new(2, 0, 0);
        let resident = VirtualPageId::new(1, 1, 1);

        dedup.record_batch(&[fine_a, fine_a, fine_a, coarse, fine_b, resident]);
        assert_eq!(dedup.pending_count(), 4);
        assert_eq!(dedup.total_recorded(), 6);
        assert_eq!(dedup.total_deduplicated(), 2);

        // Mark fine_b in-flight; future samples should be suppressed.
        dedup.mark_in_flight(fine_b);
        assert!(dedup.is_in_flight(fine_b));
        dedup.record(fine_b);
        assert_eq!(dedup.total_deduplicated(), 3);

        // Drain with budget=2, filtering out resident.
        let reqs = dedup.drain_sorted(2, 7, |p| p == resident);
        assert_eq!(reqs.len(), 2);
        // fine_a has highest sample_count (3)
        assert_eq!(reqs[0].page, fine_a);
        assert_eq!(reqs[0].sample_count, 3);
        assert_eq!(reqs[0].frame, 7);
        // coarse (mip 2) beats any equal-count finer page
        assert_eq!(reqs[1].page, coarse);
        assert_eq!(reqs[1].sample_count, 1);

        assert_eq!(dedup.pending_count(), 0);
        assert!(dedup.complete_in_flight(fine_b));
        assert!(!dedup.is_in_flight(fine_b));
    }

    #[test]
    fn system_end_to_end_feedback_streaming_and_eviction() {
        let cfg = test_config(2, 1); // 2 physical tiles total
        let mut sys = VirtualTextureSystem::new(cfg).unwrap();

        let root = VirtualPageId::new(3, 0, 0);
        let p0 = VirtualPageId::new(0, 0, 0);
        let p1 = VirtualPageId::new(0, 1, 0);
        let oob = VirtualPageId::new(0, 99, 0);

        sys.begin_frame();
        sys.submit_feedback(&[root, root, p0, oob]);
        let batch = sys.flush_requests(4);
        assert_eq!(batch.len(), 2);
        assert_eq!(batch[0].page, root);
        assert_eq!(batch[1].page, p0);

        // Duplicate feedback while in-flight emits nothing new.
        sys.submit_feedback(&[root, p0]);
        assert!(sys.flush_requests(4).is_empty());

        // Complete loads for root and p0.
        assert!(matches!(
            sys.complete_page_load(root).unwrap(),
            AllocationResult::Allocated(_)
        ));
        assert!(matches!(
            sys.complete_page_load(p0).unwrap(),
            AllocationResult::Allocated(_)
        ));

        // Pin root so it survives eviction.
        assert!(sys.set_pinned(root, true));

        // Resolving p1 falls back to pinned root.
        sys.begin_frame();
        let fallback = sys.resolve(p1).unwrap();
        assert_eq!(fallback.resident_page, root);
        assert_eq!(fallback.fallback_delta, 3);

        // Loading p1 must evict p0 (root is pinned).
        let res = sys.complete_page_load(p1).unwrap();
        assert!(matches!(
            res,
            AllocationResult::Evicted { evicted_page, .. } if evicted_page == p0
        ));
        assert!(!sys.page_table().is_resident(p0));
        assert!(sys.page_table().is_resident(p1));
        assert!(sys.page_table().is_resident(root));

        // Out-of-bounds load returns error.
        assert_eq!(
            sys.complete_page_load(oob),
            Err(VirtualTextureError::PageOutOfBounds(oob))
        );

        // Pin p1 too -> both tiles pinned -> p0 fails with PoolExhausted.
        assert!(sys.set_pinned(p1, true));
        assert_eq!(
            sys.complete_page_load(p0),
            Err(VirtualTextureError::PoolExhausted)
        );

        // Explicitly evicting p1 frees a slot.
        assert!(sys.evict_page(p1));
        assert!(matches!(
            sys.complete_page_load(p0).unwrap(),
            AllocationResult::Allocated(_)
        ));
    }
}
