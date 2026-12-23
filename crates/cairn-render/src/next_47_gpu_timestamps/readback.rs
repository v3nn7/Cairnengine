//! A query set and two buffers per in-flight frame. Only the staging buffer is mapped.
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// The only other owner of this flag is the one-shot wgpu callback. Once it has
/// gone away, a false result also covers a dropped, unsubmitted command buffer.
#[derive(Default)]
struct Completion(Arc<AtomicBool>);

impl Completion {
    fn arm(&mut self) -> impl FnOnce(Result<(), wgpu::BufferAsyncError>) + 'static + use<> {
        self.0.store(false, Ordering::Relaxed);
        let done = Arc::clone(&self.0);
        move |result| done.store(result.is_ok(), Ordering::Release)
    }

    fn result(&mut self) -> Option<bool> {
        Arc::get_mut(&mut self.0).map(|flag| *flag.get_mut())
    }
}

pub(super) struct Slot {
    pub(super) queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    staging: wgpu::Buffer,
    completion: Completion,
    bytes: u64,
}

impl Slot {
    pub(super) fn new(device: &wgpu::Device, count: u32) -> Self {
        let size = u64::from(count) * u64::from(wgpu::QUERY_SIZE);
        let queries = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("Cairn pass timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count,
        });
        let resolve = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Cairn timestamp resolve"),
            size,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        Self {
            queries,
            resolve,
            staging: Self::staging_buffer(device, size),
            completion: Completion::default(),
            bytes: 0,
        }
    }

    fn staging_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Cairn timestamp readback"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        })
    }

    pub(super) fn encode(&mut self, encoder: &mut wgpu::CommandEncoder, count: u32) {
        debug_assert!(count > 0 && self.bytes == 0);
        self.bytes = u64::from(count) * u64::from(wgpu::QUERY_SIZE);
        encoder.resolve_query_set(&self.queries, 0..count, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.staging, 0, self.bytes);
        encoder.map_buffer_on_submit(
            &self.staging,
            wgpu::MapMode::Read,
            0..self.bytes,
            self.completion.arm(),
        );
    }

    /// None means still in flight. Always release the mapped view before unmapping.
    pub(super) fn read(&mut self, device: &wgpu::Device, ticks: &mut [u64]) -> Option<bool> {
        let mapped = self.completion.result()?;
        let bytes = std::mem::take(&mut self.bytes);
        if !mapped {
            // An asynchronous mapping error can leave wgpu's map context reserved.
            // Replace just this staging buffer without unmapping an unmapped one.
            self.staging = Self::staging_buffer(device, self.staging.size());
            return Some(false);
        }
        let valid = self
            .staging
            .get_mapped_range(0..bytes)
            .is_ok_and(|view| decode_pairs(&view, &mut ticks[..bytes as usize / 8]));
        self.staging.unmap();
        Some(valid)
    }
}

fn decode_pairs(bytes: &[u8], ticks: &mut [u64]) -> bool {
    let (words, tail) = bytes.as_chunks::<8>();
    if !tail.is_empty()
        || words.is_empty()
        || !words.len().is_multiple_of(2)
        || words.len() != ticks.len()
    {
        return false;
    }
    for (dst, src) in ticks.iter_mut().zip(words) {
        *dst = u64::from_le_bytes(*src);
    }
    // A counter reset or wrap must not contribute a zero-duration EMA sample.
    // Equal ticks are legal on devices with coarse timestamp precision.
    ticks
        .as_chunks::<2>()
        .0
        .iter()
        .all(|[begin, end]| begin <= end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callback_is_one_shot_and_a_dropped_encoder_is_detected() {
        let mut completion = Completion::default();
        let done = completion.arm();
        assert_eq!(completion.result(), None);
        done(Ok(()));
        assert_eq!(completion.result(), Some(true));
        let never_submitted = completion.arm();
        assert_eq!(completion.result(), None);
        drop(never_submitted);
        assert_eq!(completion.result(), Some(false));
        completion.arm()(Err(wgpu::BufferAsyncError));
        assert_eq!(completion.result(), Some(false));
    }

    #[test]
    fn decode_preserves_u64_precision_and_rejects_broken_pairs() {
        let values = [u64::MAX - 1, u64::MAX, 42, 42];
        let bytes: Vec<u8> = values.into_iter().flat_map(u64::to_le_bytes).collect();
        let mut ticks = [0; 4];
        assert!(decode_pairs(&bytes, &mut ticks));
        assert_eq!(ticks, values);
        assert!(!decode_pairs(&[], &mut []));
        assert!(!decode_pairs(&bytes[..24], &mut ticks[..3]));
        assert!(!decode_pairs(&bytes[..16], &mut ticks));
        assert!(!decode_pairs(&bytes[8..24], &mut ticks[..2]));
    }
}
