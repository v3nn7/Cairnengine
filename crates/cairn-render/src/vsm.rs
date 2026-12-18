//! Virtual Shadow Map (`VirtualShadowMap`) page table with mip levels, residency tracking, and LRU eviction.

use std::collections::{HashMap, VecDeque};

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
        self.current_frame += 1;
    }

    /// Returns the number of virtual pages along each axis at `mip`, or `0` if out of range.
    pub fn pages_per_axis(&self, mip: u8) -> u32 {
        if mip >= self.config.mip_levels || self.config.virtual_pages_per_axis == 0 {
            return 0;
        }
        (self.config.virtual_pages_per_axis >> mip).max(1)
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

    /// Looks up a resident page, refreshing its LRU position on a hit.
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

        Ok(AllocationResult {
            physical_page,
            newly_allocated: true,
            evicted,
        })
    }

    /// Evicts a specific resident page and returns its physical slot to the free list.
    pub fn evict(&mut self, coord: VsmPageCoord) -> bool {
        let Some(entry) = self.page_table.remove(&coord) else {
            return false;
        };
        if let Some(pos) = self.lru_order.iter().position(|&c| c == coord) {
            self.lru_order.remove(pos);
        }
        self.free_list.push(entry.physical_page);
        self.evictions += 1;
        true
    }

    /// Evicts the least recently used resident page and returns its physical slot to the free list.
    pub fn evict_lru(&mut self) -> Option<(VsmPageCoord, PhysicalPage)> {
        let coord = self.lru_order.pop_front()?;
        let entry = self.page_table.remove(&coord)?;
        self.free_list.push(entry.physical_page);
        self.evictions += 1;
        Some((coord, entry.physical_page))
    }

    pub fn mark_clean(&mut self, coord: VsmPageCoord) -> bool {
        if let Some(entry) = self.page_table.get_mut(&coord) {
            entry.dirty = false;
            true
        } else {
            false
        }
    }

    pub fn mark_dirty(&mut self, coord: VsmPageCoord) -> bool {
        if let Some(entry) = self.page_table.get_mut(&coord) {
            entry.dirty = true;
            true
        } else {
            false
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
        self.free_list = (0..self.config.physical_pool_capacity)
            .rev()
            .map(|index| PhysicalPage { index })
            .collect();
        self.current_frame = 0;
        self.hits = 0;
        self.misses = 0;
        self.evictions = 0;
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
}
