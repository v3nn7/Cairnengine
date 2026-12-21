//! Bounded lock-free SPSC ring queue using Acquire/Release atomics.

use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Wait-free single-producer, single-consumer bounded ring buffer.
pub struct LockFreeQueue<T> {
    buffer: Box<[UnsafeCell<MaybeUninit<T>>]>,
    capacity: usize,
    head: AtomicUsize,
    tail: AtomicUsize,
}

unsafe impl<T: Send> Sync for LockFreeQueue<T> {}
unsafe impl<T: Send> Send for LockFreeQueue<T> {}

impl<T> LockFreeQueue<T> {
    /// Creates a queue able to hold up to `capacity` elements (rounded up to power of two).
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(2).next_power_of_two();
        let mut vec = Vec::with_capacity(cap);
        for _ in 0..cap {
            vec.push(UnsafeCell::new(MaybeUninit::uninit()));
        }
        Self {
            buffer: vec.into_boxed_slice(),
            capacity: cap,
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    /// Pushes `value` if space is available; returns `Err(value)` when full.
    pub fn push(&self, value: T) -> Result<(), T> {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        if tail.wrapping_sub(head) >= self.capacity {
            return Err(value);
        }
        let slot = tail & (self.capacity - 1);
        unsafe {
            (*self.buffer[slot].get()).write(value);
        }
        self.tail.store(tail.wrapping_add(1), Ordering::Release);
        Ok(())
    }

    /// Pops the oldest element if available.
    pub fn pop(&self) -> Option<T> {
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        if head == tail {
            return None;
        }
        let slot = head & (self.capacity - 1);
        let value = unsafe { (*self.buffer[slot].get()).assume_init_read() };
        self.head.store(head.wrapping_add(1), Ordering::Release);
        Some(value)
    }

    pub fn len(&self) -> usize {
        let tail = self.tail.load(Ordering::Acquire);
        let head = self.head.load(Ordering::Acquire);
        tail.wrapping_sub(head)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }
}

impl<T> Drop for LockFreeQueue<T> {
    fn drop(&mut self) {
        while self.pop().is_some() {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn push_pop_respects_capacity_and_order() {
        let q = LockFreeQueue::with_capacity(4);
        assert!(q.is_empty());
        assert!(q.push(1).is_ok());
        assert!(q.push(2).is_ok());
        assert!(q.push(3).is_ok());
        assert!(q.push(4).is_ok());
        assert_eq!(q.push(5), Err(5));
        assert_eq!(q.pop(), Some(1));
        assert_eq!(q.pop(), Some(2));
        assert!(q.push(5).is_ok());
        assert_eq!(q.pop(), Some(3));
        assert_eq!(q.pop(), Some(4));
        assert_eq!(q.pop(), Some(5));
        assert_eq!(q.pop(), None);
    }

    #[test]
    fn spsc_transfers_all_items_across_threads() {
        let q = Arc::new(LockFreeQueue::with_capacity(64));
        let q_prod = Arc::clone(&q);
        let total = 2000usize;
        let producer = thread::spawn(move || {
            for i in 0..total {
                let mut val = i;
                while let Err(v) = q_prod.push(val) {
                    val = v;
                    thread::yield_now();
                }
            }
        });
        let mut received = 0usize;
        while received < total {
            if let Some(v) = q.pop() {
                assert_eq!(v, received);
                received += 1;
            } else {
                thread::yield_now();
            }
        }
        producer.join().unwrap();
        assert!(q.is_empty());
    }
}
