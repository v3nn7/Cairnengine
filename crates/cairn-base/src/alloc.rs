//! Lightweight engine memory allocators: Arena, Frame (reset-per-tick), and fixed-slot Pool.

/// Bump-pointer byte arena for short-lived allocations with O(1) reset.
#[derive(Debug)]
pub struct ArenaAllocator {
    storage: Vec<u8>,
    offset: usize,
}

impl ArenaAllocator {
    pub fn with_capacity(bytes: usize) -> Self {
        Self {
            storage: vec![0; bytes.max(64)],
            offset: 0,
        }
    }

    /// Allocates `size` bytes aligned to `align` (must be a power of two).
    /// Returns the starting byte offset into the backing buffer, or `None` if full.
    pub fn alloc_range(&mut self, size: usize, align: usize) -> Option<usize> {
        let align = align.max(1);
        debug_assert!(align.is_power_of_two());
        let mask = align - 1;
        let aligned = (self.offset + mask) & !mask;
        let end = aligned.checked_add(size)?;
        if end > self.storage.len() {
            return None;
        }
        self.offset = end;
        Some(aligned)
    }

    pub fn alloc_slice(&mut self, bytes: &[u8], align: usize) -> Option<&mut [u8]> {
        let start = self.alloc_range(bytes.len(), align)?;
        let end = start + bytes.len();
        self.storage[start..end].copy_from_slice(bytes);
        Some(&mut self.storage[start..end])
    }

    pub fn used(&self) -> usize {
        self.offset
    }

    pub fn capacity(&self) -> usize {
        self.storage.len()
    }

    pub fn reset(&mut self) {
        self.offset = 0;
    }
}

/// Per-frame transient bump allocator wrapping `ArenaAllocator` with frame counter tracking.
#[derive(Debug)]
pub struct FrameAllocator {
    arena: ArenaAllocator,
    frame_index: u64,
}

impl FrameAllocator {
    pub fn with_capacity(bytes: usize) -> Self {
        Self {
            arena: ArenaAllocator::with_capacity(bytes),
            frame_index: 0,
        }
    }

    pub fn begin_frame(&mut self) {
        self.arena.reset();
        self.frame_index = self.frame_index.wrapping_add(1);
    }

    pub fn alloc_slice(&mut self, bytes: &[u8], align: usize) -> Option<&mut [u8]> {
        self.arena.alloc_slice(bytes, align)
    }

    pub fn frame_index(&self) -> u64 {
        self.frame_index
    }

    pub fn used(&self) -> usize {
        self.arena.used()
    }
}

/// Fixed-slot generational-index pool allocator for homogeneous objects.
#[derive(Debug)]
pub struct PoolAllocator<T> {
    slots: Vec<Option<T>>,
    generations: Vec<u32>,
    free_list: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PoolHandle {
    pub index: usize,
    pub generation: u32,
}

impl<T> Default for PoolAllocator<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> PoolAllocator<T> {
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            generations: Vec::new(),
            free_list: Vec::new(),
        }
    }

    pub fn insert(&mut self, value: T) -> PoolHandle {
        if let Some(index) = self.free_list.pop() {
            self.slots[index] = Some(value);
            PoolHandle {
                index,
                generation: self.generations[index],
            }
        } else {
            let index = self.slots.len();
            self.slots.push(Some(value));
            self.generations.push(0);
            PoolHandle {
                index,
                generation: 0,
            }
        }
    }

    pub fn get(&self, handle: PoolHandle) -> Option<&T> {
        if self.generations.get(handle.index) == Some(&handle.generation) {
            self.slots.get(handle.index).and_then(|s| s.as_ref())
        } else {
            None
        }
    }

    pub fn get_mut(&mut self, handle: PoolHandle) -> Option<&mut T> {
        if self.generations.get(handle.index) == Some(&handle.generation) {
            self.slots.get_mut(handle.index).and_then(|s| s.as_mut())
        } else {
            None
        }
    }

    pub fn remove(&mut self, handle: PoolHandle) -> Option<T> {
        if self.generations.get(handle.index) != Some(&handle.generation) {
            return None;
        }
        let val = self.slots.get_mut(handle.index)?.take()?;
        self.generations[handle.index] = self.generations[handle.index].wrapping_add(1);
        self.free_list.push(handle.index);
        Some(val)
    }

    pub fn len(&self) -> usize {
        self.slots.len() - self.free_list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arena_aligns_and_resets() {
        let mut arena = ArenaAllocator::with_capacity(64);
        assert_eq!(arena.alloc_range(3, 1), Some(0));
        assert_eq!(arena.alloc_range(8, 8), Some(8));
        assert_eq!(arena.used(), 16);
        arena.reset();
        assert_eq!(arena.used(), 0);
        let data = arena.alloc_slice(b"cairn", 4).unwrap();
        assert_eq!(data, b"cairn");
    }

    #[test]
    fn frame_allocator_advances_and_reclaims() {
        let mut fa = FrameAllocator::with_capacity(128);
        fa.begin_frame();
        assert_eq!(fa.frame_index(), 1);
        assert!(fa.alloc_slice(&[1, 2, 3, 4], 4).is_some());
        assert!(fa.used() >= 4);
        fa.begin_frame();
        assert_eq!(fa.frame_index(), 2);
        assert_eq!(fa.used(), 0);
    }

    #[test]
    fn pool_allocator_invalidates_stale_handles() {
        let mut pool = PoolAllocator::new();
        let h1 = pool.insert("first");
        assert_eq!(pool.get(h1), Some(&"first"));
        assert_eq!(pool.remove(h1), Some("first"));
        let h2 = pool.insert("second");
        assert_eq!(h1.index, h2.index);
        assert_ne!(h1.generation, h2.generation);
        assert_eq!(pool.get(h1), None);
        assert_eq!(pool.get(h2), Some(&"second"));
    }
}
