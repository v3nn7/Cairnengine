//! Virtual Shadow Map (`VirtualShadowMap`) page table with mip levels, residency tracking, and LRU eviction.

use std::collections::{HashMap, HashSet, VecDeque};

/// Virtual page address identified by tile coordinates and mip level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VsmPageCoord {
    pub x: u32,
    pub y: u32,
    pub mip: u8,
}

impl VsmPageCoord {
    pub const fn new(x: u32, y: u32, mip: u8) -> Self {
        Self { x, y, mip }
    }
}

/// Slot index inside the physical shadow atlas backing store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PhysicalPage {
    pub index: u32,
}

/// Metadata stored for a resident virtual page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageEntry {
    pub physical_page: PhysicalPage,
    pub last_used_frame: u64,
    pub dirty: bool,
}

/// Outcome of a [`VirtualShadowMap::allocate`] request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllocationResult {
    pub physical_page: PhysicalPage,
    pub newly_allocated: bool,
    pub evicted: Option<VsmPageCoord>,
}

/// Generation-specific permission to complete one page update. A previous
/// owner of the same physical slot cannot mark a reassigned or invalidated
/// page clean. Retain the ticket until the update has really been recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageUpdateTicket {
    pub coord: VsmPageCoord,
    pub physical_page: PhysicalPage,
    generation: u128,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReservedPage {
    pub coord: VsmPageCoord,
    pub physical_page: PhysicalPage,
    /// None means ready at planning time. Some means dirty and not sampleable.
    /// The caller can budget the supplied update tickets independently.
    pub update: Option<PageUpdateTicket>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct FrameReservation {
    /// Accepted unique pages in request priority order.
    pub pages: Vec<ReservedPage>,
    /// Capacity pressure, including pins from previous calls in this frame.
    pub deferred: Vec<VsmPageCoord>,
    /// Remove these mappings from any consumer-side page table before using
    /// the new slots. Their previous contents no longer belong to those pages.
    pub evicted: Vec<VsmPageCoord>,
}

/// Dimensions and pool capacity for a [`VirtualShadowMap`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VsmConfig {
    /// Virtual page grid width and height at mip level 0.
    pub virtual_pages_per_axis: u32,
    /// Number of mip levels in the virtual page hierarchy.
    pub mip_levels: u8,
    /// Maximum number of resident pages in the physical atlas.
    pub physical_pool_capacity: u32,
    /// Texel width/height of each square shadow page.
    pub page_size_texels: u32,
}

impl Default for VsmConfig {
    fn default() -> Self {
        Self {
            virtual_pages_per_axis: 128,
            mip_levels: 8,
            physical_pool_capacity: 256,
            page_size_texels: 128,
        }
    }
}

/// CPU-side page table managing virtual-to-physical shadow page residency and LRU eviction.
#[derive(Debug)]
pub struct VirtualShadowMap {
    config: VsmConfig,
    page_table: HashMap<VsmPageCoord, PageEntry>,
    free_list: Vec<PhysicalPage>,
    /// Front = least recently used, back = most recently used.
    lru_order: VecDeque<VsmPageCoord>,
    // Accepted pages cannot be recycled until begin_frame or explicit clear.
    pinned: HashSet<VsmPageCoord>,
    generations: HashMap<VsmPageCoord, u128>,
    generation_counter: u128,
    current_frame: u64,
    hits: u64,
    misses: u64,
    evictions: u64,
}

impl Default for VirtualShadowMap {
    fn default() -> Self {
        Self::new(VsmConfig::default())
    }
}

impl VirtualShadowMap {
    pub fn new(config: VsmConfig) -> Self {
        let free_list = (0..config.physical_pool_capacity)
            .rev()
            .map(|index| PhysicalPage { index })
            .collect();
        Self {
            config,
            page_table: HashMap::new(),
            free_list,
            lru_order: VecDeque::new(),
            pinned: HashSet::new(),
            generations: HashMap::new(),
            generation_counter: 0,
            current_frame: 0,
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    pub fn config(&self) -> &VsmConfig {
        &self.config
    }

    pub fn current_frame(&self) -> u64 {
        self.current_frame
    }

    /// Advances the frame counter used to stamp page accesses.
    pub fn begin_frame(&mut self) {
        self.current_frame = self.current_frame.saturating_add(1);
        self.pinned.clear();
    }

    /// Returns the number of virtual pages along each axis at `mip`, or `0` if out of range.
    pub fn pages_per_axis(&self, mip: u8) -> u32 {
        if mip >= self.config.mip_levels || self.config.virtual_pages_per_axis == 0 {
            return 0;
        }
        self.config
            .virtual_pages_per_axis
            .checked_shr(u32::from(mip))
            .unwrap_or(0)
            .max(1)
    }

    /// Checks whether `coord` falls within the configured virtual page hierarchy.
    pub fn is_valid_coord(&self, coord: VsmPageCoord) -> bool {
        let extent = self.pages_per_axis(coord.mip);
        extent > 0 && coord.x < extent && coord.y < extent
    }

    pub fn is_resident(&self, coord: VsmPageCoord) -> bool {
        self.page_table.contains_key(&coord)
    }

    pub fn get(&self, coord: VsmPageCoord) -> Option<&PageEntry> {
        self.page_table.get(&coord)
    }

    /// Looks up backing storage, refreshing its LRU position on a hit.
    /// A dirty resident may not be sampleable; use lookup_clean for consumers.
    pub fn lookup(&mut self, coord: VsmPageCoord) -> Option<PhysicalPage> {
        if let Some(entry) = self.page_table.get_mut(&coord) {
            entry.last_used_frame = self.current_frame;
            let physical_page = entry.physical_page;
            self.hits += 1;
            self.touch_lru(coord);
            Some(physical_page)
        } else {
            self.misses += 1;
            None
        }
    }

    /// Look up a *sampleable* page. Dirty resident storage is deliberately
    /// rejected, unlike the legacy residency lookup.
    pub fn lookup_clean(&mut self, coord: VsmPageCoord) -> Option<PhysicalPage> {
        if self
            .page_table
            .get(&coord)
            .is_some_and(|entry| !entry.dirty)
        {
            self.lookup(coord)
        } else {
            self.misses = self.misses.saturating_add(1);
            None
        }
    }

    /// Requests are priority-ordered (earliest wins), with duplicates folded.
    /// Previously reserved pages stay pinned to the current frame. Select and
    /// protect *all* winners before any allocation so retained residents do not
    /// become victims of an incoming winner. Invalid input is rejected before
    /// changing residency. Valid requests over capacity are deferred explicitly.
    pub fn reserve_frame(
        &mut self,
        requests: impl IntoIterator<Item = VsmPageCoord>,
    ) -> Result<FrameReservation, String> {
        let mut seen = HashSet::new();
        let mut unique = Vec::new();
        for coord in requests {
            if !self.is_valid_coord(coord) {
                return Err(format!("invalid VSM page request {coord:?}"));
            }
            if seen.insert(coord) {
                unique.push(coord);
            }
        }
        let mut pins = self.pinned.clone();
        let mut accepted = Vec::new();
        let mut result = FrameReservation::default();
        for coord in unique {
            if pins.contains(&coord) || pins.len() < self.config.physical_pool_capacity as usize {
                pins.insert(coord);
                accepted.push(coord);
            } else {
                result.deferred.push(coord);
            }
        }
        self.pinned = pins;
        for coord in accepted {
            // The chosen set fits the physical pool; each missing winner has
            // either a free slot or an unpinned victim.
            let allocation = self.allocate(coord)?;
            if let Some(evicted) = allocation.evicted {
                result.evicted.push(evicted);
            }
            let update = self.page_table[&coord].dirty.then(|| PageUpdateTicket {
                coord,
                physical_page: allocation.physical_page,
                generation: self.generations[&coord],
            });
            result.pages.push(ReservedPage {
                coord,
                physical_page: allocation.physical_page,
                update,
            });
        }
        Ok(result)
    }

    /// Ensures `coord` has a backing physical page, evicting the LRU page if the pool is full.
    pub fn allocate(&mut self, coord: VsmPageCoord) -> Result<AllocationResult, String> {
        if !self.is_valid_coord(coord) {
            return Err(format!(
                "VSM page coord ({}, {}, mip {}) is out of bounds",
                coord.x, coord.y, coord.mip
            ));
        }
        if self.config.physical_pool_capacity == 0 {
            return Err("VSM physical pool capacity is zero".to_string());
        }

        if let Some(entry) = self.page_table.get_mut(&coord) {
            entry.last_used_frame = self.current_frame;
            let physical_page = entry.physical_page;
            self.hits += 1;
            self.touch_lru(coord);
            return Ok(AllocationResult {
                physical_page,
                newly_allocated: false,
                evicted: None,
            });
        }

        self.misses += 1;
        let mut evicted = None;
        let physical_page = if let Some(slot) = self.free_list.pop() {
            slot
        } else {
            let (evicted_coord, slot) = self
                .evict_lru()
                .ok_or_else(|| "VSM pool exhausted with no evictable page".to_string())?;
            evicted = Some(evicted_coord);
            // evict_lru pushed `slot` onto `free_list`; pop it immediately for reuse.
            self.free_list.pop().unwrap_or(slot)
        };

        self.page_table.insert(
            coord,
            PageEntry {
                physical_page,
                last_used_frame: self.current_frame,
                dirty: true,
            },
        );
        self.lru_order.push_back(coord);
        self.advance_generation(coord);

        Ok(AllocationResult {
            physical_page,
            newly_allocated: true,
            evicted,
        })
    }

    /// Evicts a specific unpinned resident page and returns its physical slot to the free list.
    pub fn evict(&mut self, coord: VsmPageCoord) -> bool {
        if self.pinned.contains(&coord) {
            return false;
        }
        let Some(entry) = self.page_table.remove(&coord) else {
            return false;
        };
        if let Some(pos) = self.lru_order.iter().position(|&c| c == coord) {
            self.lru_order.remove(pos);
        }
        self.generations.remove(&coord);
        self.free_list.push(entry.physical_page);
        self.evictions += 1;
        true
    }

    /// Evicts the least recently used unpinned resident page and returns its physical slot to the free list.
    pub fn evict_lru(&mut self) -> Option<(VsmPageCoord, PhysicalPage)> {
        let pos = self
            .lru_order
            .iter()
            .position(|c| !self.pinned.contains(c))?;
        let coord = self.lru_order.remove(pos)?;
        let entry = self.page_table.remove(&coord)?;
        self.generations.remove(&coord);
        self.free_list.push(entry.physical_page);
        self.evictions += 1;
        Some((coord, entry.physical_page))
    }

    /// Legacy synchronous completion for non-ticketed callers. For frame
    /// reservations use the generation-checked completion method below.
    pub fn mark_clean(&mut self, coord: VsmPageCoord) -> bool {
        if self.pinned.contains(&coord) {
            return false; // Frame reservations require a generation ticket.
        }
        if let Some(entry) = self.page_table.get_mut(&coord) {
            entry.dirty = false;
            true
        } else {
            false
        }
    }

    /// Complete only the exact pending generation. A slot may have been
    /// reused or its caster contents invalidated since the ticket was issued.
    pub fn complete_update(&mut self, ticket: PageUpdateTicket) -> bool {
        if self.generations.get(&ticket.coord) != Some(&ticket.generation) {
            return false;
        }
        let Some(entry) = self.page_table.get_mut(&ticket.coord) else {
            return false;
        };
        if entry.physical_page != ticket.physical_page || !entry.dirty {
            return false;
        }
        entry.dirty = false;
        true
    }

    pub fn mark_dirty(&mut self, coord: VsmPageCoord) -> bool {
        if let Some(entry) = self.page_table.get_mut(&coord) {
            entry.dirty = true;
            // Invalidates an already-recorded ticket even when already dirty.
            self.advance_generation(coord);
            true
        } else {
            false
        }
    }

    /// Invalidate all cached depths after a global caster/light change.
    /// Residency and current-frame pins remain intact.
    pub fn mark_all_dirty(&mut self) {
        let mut coords: Vec<_> = self.page_table.keys().copied().collect();
        coords.sort_unstable();
        for coord in coords {
            self.mark_dirty(coord);
        }
    }

    /// Returns all currently resident dirty pages in deterministic sorted order.
    pub fn dirty_pages(&self) -> Vec<VsmPageCoord> {
        let mut dirty: Vec<VsmPageCoord> = self
            .page_table
            .iter()
            .filter_map(|(&coord, entry)| entry.dirty.then_some(coord))
            .collect();
        dirty.sort();
        dirty
    }

    pub fn resident_count(&self) -> usize {
        self.page_table.len()
    }

    pub fn free_count(&self) -> usize {
        self.free_list.len()
    }

    pub fn hits(&self) -> u64 {
        self.hits
    }

    pub fn misses(&self) -> u64 {
        self.misses
    }

    pub fn evictions(&self) -> u64 {
        self.evictions
    }

    /// Clears all resident pages and resets frame and telemetry counters.
    pub fn clear(&mut self) {
        self.page_table.clear();
        self.lru_order.clear();
        self.pinned.clear();
        self.generations.clear();
        // Keep the generation counter monotonic across clears so old tickets
        // cannot become valid again after the same coordinates are reserved.
        self.free_list = (0..self.config.physical_pool_capacity)
            .rev()
            .map(|index| PhysicalPage { index })
            .collect();
        self.current_frame = 0;
        self.hits = 0;
        self.misses = 0;
        self.evictions = 0;
    }

    fn advance_generation(&mut self, coord: VsmPageCoord) {
        self.generation_counter = self.generation_counter.wrapping_add(1);
        self.generations.insert(coord, self.generation_counter);
    }

    fn touch_lru(&mut self, coord: VsmPageCoord) {
        if let Some(pos) = self.lru_order.iter().position(|&c| c == coord) {
            self.lru_order.remove(pos);
        }
        self.lru_order.push_back(coord);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config(capacity: u32) -> VsmConfig {
        VsmConfig {
            virtual_pages_per_axis: 8,
            mip_levels: 4,
            physical_pool_capacity: capacity,
            page_size_texels: 128,
        }
    }

    #[test]
    fn mip_extent_and_bounds_validation() {
        let vsm = VirtualShadowMap::new(test_config(4));
        assert_eq!(vsm.pages_per_axis(0), 8);
        assert_eq!(vsm.pages_per_axis(1), 4);
        assert_eq!(vsm.pages_per_axis(2), 2);
        assert_eq!(vsm.pages_per_axis(3), 1);
        assert_eq!(vsm.pages_per_axis(4), 0);

        assert!(vsm.is_valid_coord(VsmPageCoord::new(7, 7, 0)));
        assert!(!vsm.is_valid_coord(VsmPageCoord::new(8, 0, 0)));
        assert!(vsm.is_valid_coord(VsmPageCoord::new(0, 0, 3)));
        assert!(!vsm.is_valid_coord(VsmPageCoord::new(1, 0, 3)));
        assert!(!vsm.is_valid_coord(VsmPageCoord::new(0, 0, 4)));
    }

    #[test]
    fn allocate_lookup_and_dirty_tracking() {
        let mut vsm = VirtualShadowMap::new(test_config(4));
        let p0 = VsmPageCoord::new(1, 2, 0);

        assert!(!vsm.is_resident(p0));
        assert_eq!(vsm.lookup(p0), None);
        assert_eq!(vsm.misses(), 1);

        vsm.begin_frame();
        let alloc = vsm.allocate(p0).unwrap();
        assert!(alloc.newly_allocated);
        assert_eq!(alloc.evicted, None);
        assert_eq!(alloc.physical_page, PhysicalPage { index: 0 });
        assert_eq!(vsm.resident_count(), 1);
        assert_eq!(vsm.free_count(), 3);
        assert_eq!(vsm.dirty_pages(), vec![p0]);

        assert!(vsm.mark_clean(p0));
        assert!(vsm.dirty_pages().is_empty());
        assert!(vsm.mark_dirty(p0));
        assert_eq!(vsm.dirty_pages(), vec![p0]);

        vsm.begin_frame();
        let realloc = vsm.allocate(p0).unwrap();
        assert!(!realloc.newly_allocated);
        assert_eq!(realloc.physical_page, alloc.physical_page);
        assert_eq!(vsm.get(p0).unwrap().last_used_frame, 2);
        assert_eq!(vsm.hits(), 1);
    }

    #[test]
    fn lru_eviction_reuses_physical_slot() {
        let mut vsm = VirtualShadowMap::new(test_config(2));
        let p0 = VsmPageCoord::new(0, 0, 0);
        let p1 = VsmPageCoord::new(1, 0, 0);
        let p2 = VsmPageCoord::new(0, 0, 1);

        vsm.begin_frame();
        let a0 = vsm.allocate(p0).unwrap();
        let a1 = vsm.allocate(p1).unwrap();
        assert_eq!(vsm.free_count(), 0);

        // Touch p0 so p1 becomes the least recently used page.
        vsm.begin_frame();
        assert_eq!(vsm.lookup(p0), Some(a0.physical_page));

        vsm.begin_frame();
        let a2 = vsm.allocate(p2).unwrap();
        assert!(a2.newly_allocated);
        assert_eq!(a2.evicted, Some(p1));
        assert_eq!(a2.physical_page, a1.physical_page);
        assert!(vsm.is_resident(p0));
        assert!(!vsm.is_resident(p1));
        assert!(vsm.is_resident(p2));
        assert_eq!(vsm.evictions(), 1);
    }

    #[test]
    fn explicit_evict_and_clear_reset_pool() {
        let mut vsm = VirtualShadowMap::new(test_config(2));
        let p0 = VsmPageCoord::new(0, 0, 0);
        let p1 = VsmPageCoord::new(1, 1, 0);

        vsm.allocate(p0).unwrap();
        vsm.allocate(p1).unwrap();
        assert!(vsm.evict(p0));
        assert!(!vsm.evict(p0));
        assert_eq!(vsm.resident_count(), 1);
        assert_eq!(vsm.free_count(), 1);

        vsm.clear();
        assert_eq!(vsm.resident_count(), 0);
        assert_eq!(vsm.free_count(), 2);
        assert_eq!(vsm.hits(), 0);
        assert_eq!(vsm.misses(), 0);
        assert_eq!(vsm.evictions(), 0);
        assert_eq!(vsm.current_frame(), 0);
    }

    #[test]
    fn rejects_invalid_coords_and_zero_capacity() {
        let mut vsm = VirtualShadowMap::new(test_config(2));
        assert!(vsm.allocate(VsmPageCoord::new(9, 0, 0)).is_err());

        let mut empty = VirtualShadowMap::new(test_config(0));
        assert!(empty.allocate(VsmPageCoord::new(0, 0, 0)).is_err());
    }
    #[test]
    fn frame_reservation_protects_resident_winners_and_reports_capacity_pressure() {
        let mut vsm = VirtualShadowMap::new(test_config(2));
        let a = VsmPageCoord::new(0, 0, 0);
        let b = VsmPageCoord::new(1, 0, 0);
        let c = VsmPageCoord::new(2, 0, 0);
        vsm.begin_frame();
        let initial = vsm.reserve_frame([a, a, b, c]).unwrap();
        assert_eq!(
            initial.pages.iter().map(|p| p.coord).collect::<Vec<_>>(),
            vec![a, b]
        );
        assert_eq!(initial.deferred, vec![c]);
        assert!(initial.evicted.is_empty());
        assert_ne!(
            initial.pages[0].physical_page,
            initial.pages[1].physical_page
        );
        assert!(vsm.allocate(c).is_err());
        assert!(vsm.evict_lru().is_none());
        assert!(!vsm.evict(a));
        assert!(!vsm.mark_clean(a));
        assert!(vsm.complete_update(initial.pages[0].update.unwrap()));
        assert!(vsm.complete_update(initial.pages[1].update.unwrap()));
        // b becomes the *older* resident, yet should survive because it is
        // part of the next accepted frame; c must not evict b.
        assert!(vsm.lookup_clean(a).is_some());
        vsm.begin_frame();
        let frame = vsm.reserve_frame([c, b]).unwrap();
        assert_eq!(frame.evicted, vec![a]);
        assert_eq!(frame.pages[1].physical_page, initial.pages[1].physical_page);
        assert!(frame.pages[1].update.is_none());
        assert!(frame.pages[0].update.is_some());
        assert_eq!(vsm.lookup_clean(c), None);
        assert!(!vsm.is_resident(a));
        assert_eq!(vsm.resident_count(), 2);
    }

    #[test]
    fn old_update_tickets_cannot_publish_reassigned_or_invalidated_depth() {
        let mut vsm = VirtualShadowMap::new(test_config(1));
        let a = VsmPageCoord::new(0, 0, 0);
        let b = VsmPageCoord::new(1, 0, 0);
        vsm.begin_frame();
        let first = vsm.reserve_frame([a]).unwrap().pages[0].update.unwrap();
        assert!(vsm.mark_dirty(a)); // invalidate even when already dirty
        assert!(!vsm.complete_update(first));
        let next = vsm.reserve_frame([a]).unwrap().pages[0].update.unwrap();
        assert!(vsm.complete_update(next));
        assert!(vsm.lookup_clean(a).is_some());
        assert!(!vsm.complete_update(next));
        vsm.mark_all_dirty();
        assert_eq!(vsm.lookup_clean(a), None);
        assert!(!vsm.complete_update(next));
        let invalidated = vsm.reserve_frame([a]).unwrap().pages[0].update.unwrap();
        vsm.begin_frame();
        let replaced = vsm.reserve_frame([b]).unwrap();
        assert_eq!(replaced.evicted, vec![a]);
        vsm.begin_frame();
        let restored = vsm.reserve_frame([a]).unwrap().pages[0].update.unwrap();
        assert_eq!(restored.physical_page, invalidated.physical_page);
        assert!(!vsm.complete_update(invalidated));
        assert_eq!(vsm.lookup_clean(a), None);
        vsm.clear();
        let after_clear = vsm.reserve_frame([a]).unwrap().pages[0].update.unwrap();
        assert!(!vsm.complete_update(restored));
        assert!(vsm.complete_update(after_clear));
    }

    #[test]
    fn frame_reservation_preserves_existing_pins_and_validates_before_mutation() {
        let mut vsm = VirtualShadowMap::new(test_config(2));
        let a = VsmPageCoord::new(0, 0, 0);
        let b = VsmPageCoord::new(1, 0, 0);
        let c = VsmPageCoord::new(2, 0, 0);
        let bad = VsmPageCoord::new(99, 0, 0);
        assert!(vsm.reserve_frame([a, bad]).is_err());
        assert_eq!(vsm.resident_count(), 0);
        assert!(vsm.reserve_frame([a]).is_ok());
        let next = vsm.reserve_frame([c, b, b]).unwrap();
        assert_eq!(
            next.pages.iter().map(|p| p.coord).collect::<Vec<_>>(),
            vec![c]
        );
        assert_eq!(next.deferred, vec![b]);
        assert!(vsm.is_resident(a));
        let mut empty = VirtualShadowMap::new(test_config(0));
        assert_eq!(empty.reserve_frame([a, b, a]).unwrap().deferred, vec![a, b]);
    }

    #[test]
    fn high_configured_mips_do_not_panic_or_wrap() {
        let mut config = test_config(1);
        config.mip_levels = 64;
        let mut vsm = VirtualShadowMap::new(config);
        assert_eq!(vsm.pages_per_axis(31), 1);
        assert_eq!(vsm.pages_per_axis(32), 1);
        assert_eq!(vsm.pages_per_axis(63), 1);
        assert_eq!(vsm.pages_per_axis(64), 0);
        let deep = VsmPageCoord::new(0, 0, 63);
        assert!(vsm.reserve_frame([deep]).is_ok());
        assert!(!vsm.is_valid_coord(VsmPageCoord::new(1, 0, 63)));
    }
}
