use super::ProbeStream;
use crate::experimental_transport::{self as transport, GridError, PROBE_BYTES};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Upload {
    pub probe_bytes: u64,
    pub metadata_bytes: u64,
    pub writes: usize,
}

impl ProbeStream {
    pub fn metadata_bytes(&self) -> u64 {
        (self.metadata.len() * size_of::<[u32; 2]>()) as u64
    }

    pub fn byte_len(&self) -> u64 {
        self.metadata_bytes() + PROBE_BYTES * u64::from(self.records)
    }

    /// Same group, binding and visibility as the dense transport path. The
    /// minimum binding size includes the table preceding the runtime array.
    pub fn layout_entry(&self) -> wgpu::BindGroupLayoutEntry {
        let mut entry = transport::layout_entry();
        if let wgpu::BindingType::Buffer {
            min_binding_size, ..
        } = &mut entry.ty
        {
            *min_binding_size = wgpu::BufferSize::new(self.metadata_bytes() + PROBE_BYTES);
        }
        entry
    }

    /// Build once per window width. Keep the original lighting, visibility,
    /// support and border logic by specializing only storage and addressing.
    pub fn wgsl(&self) -> Result<String, &'static str> {
        specialize(transport::WGSL, self.width)
    }

    /// Start a new publication cycle after device loss or buffer replacement.
    /// The entire buffer must be bound. Flush before the first draw.
    pub fn create_buffer(&mut self, device: &wgpu::Device) -> Result<wgpu::Buffer, GridError> {
        let limits = device.limits();
        let size = self.byte_len();
        if size > limits.max_buffer_size || size > u64::from(limits.max_storage_buffer_binding_size)
        {
            return Err(GridError::BindingTooLarge);
        }
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Streamed diffuse transport"),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.reset_uploads();
        Ok(buffer)
    }

    pub(super) fn reset_uploads(&mut self) {
        for page in self.pages.values_mut() {
            page.published = 0;
        }
        self.dirty = true;
    }

    /// Submit all writes to the same queue before drawing. The probe budget
    /// excludes one small metadata write, mandatory even at zero on eviction.
    pub fn upload(
        &mut self,
        queue: &wgpu::Queue,
        buffer: &wgpu::Buffer,
        max_probe_bytes: u64,
    ) -> Result<Upload, GridError> {
        if buffer.size() != self.byte_len() {
            return Err(GridError::RangeOutOfBounds);
        }
        self.flush(max_probe_bytes, |offset, bytes| {
            queue.write_buffer(buffer, offset, bytes)
        })
    }

    pub(super) fn flush(
        &mut self,
        max_probe_bytes: u64,
        mut write: impl FnMut(u64, &[u8]),
    ) -> Result<Upload, GridError> {
        let mut report = Upload::default();
        let start = self.metadata_bytes();
        let mut budget = (max_probe_bytes / PROBE_BYTES).min(u64::from(self.records)) as usize;
        if !self.dirty && (!self.pending_upload || budget == 0) {
            return Ok(report);
        }
        let mut pending = false;
        if self.dirty {
            self.metadata[4..].fill([0; 2]);
        }
        for target in &self.targets {
            let Some(page) = self.pages.get_mut(&target.coord) else {
                continue;
            };
            let count = budget.min(page.ready - page.published);
            if count > 0 {
                let end = page.published + count;
                let (_, bytes) = page.grid.probe_bytes(page.published..end)?;
                let index = u64::from(target.base) + page.published as u64;
                write(start + index * PROBE_BYTES, bytes);
                page.published = end;
                budget -= count;
                report.writes += 1;
                report.probe_bytes += bytes.len() as u64;
            }
            pending |= page.ready > page.published;
            self.metadata[4 + target.logical] = [target.base, page.published as u32];
        }
        self.pending_upload = pending;
        // Publish after payload writes. Masked records need no clearing and
        // disjoint camera jumps never force a full-volume upload.
        if self.dirty || report.writes > 0 {
            write(0, bytemuck::cast_slice(&self.metadata));
            report.writes += 1;
            report.metadata_bytes = start;
            self.dirty = false;
        }
        Ok(report)
    }
}

fn specialize(source: &str, width: u32) -> Result<String, &'static str> {
    const ARRAY: &str = "probes: array<TransportProbe>,";
    const ADDRESS: &str = "let id = p.x + dims.x * (p.y + dims.y * p.z);";
    if source.matches(ARRAY).count() != 1 || source.matches(ADDRESS).count() != 1 {
        return Err("experimental_transport WGSL changed its storage or addressing contract");
    }
    let storage = format!(
        "stream_pages: array<vec2<u32>, {}>,\n    {ARRAY}",
        width * width
    );
    let address = "let id = stream_probe_index(p, dims);
        if (id >= transport_grid.dimensions_count.w) { continue; }";
    let body = source
        .replacen(ARRAY, &storage, 1)
        .replacen(ADDRESS, address, 1);
    let lookup = include_str!("stream.wgsl");
    Ok(format!(
        "const STREAM_WIDTH: u32 = {width}u;\n{body}\n{lookup}"
    ))
}

#[test]
fn refuses_missing_or_ambiguous_transport_anchors() {
    assert!(specialize("", 3).is_err());
    assert!(specialize(&transport::WGSL.repeat(2), 3).is_err());
}
