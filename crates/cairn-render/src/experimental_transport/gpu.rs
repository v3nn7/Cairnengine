use super::{BINDING, Grid, GridError, HEADER_BYTES, PROBE_BYTES};
use std::ops::Range;

/// Include this entry with the shadow bindings in the forward pipeline only.
pub fn layout_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: BINDING,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new(HEADER_BYTES + PROBE_BYTES),
        },
        count: None,
    }
}

impl Grid {
    /// Use both limits so the entire buffer is valid as a single binding.
    pub fn for_device(
        device: &wgpu::Device,
        origin: glam::Vec3,
        step: f32,
        dimensions: glam::UVec3,
    ) -> Result<Self, GridError> {
        let limits = device.limits();
        Self::new(
            origin,
            step,
            dimensions,
            limits
                .max_buffer_size
                .min(u64::from(limits.max_storage_buffer_binding_size)),
        )
    }

    /// Allocates and initializes one buffer. Recreate when the grid geometry changes.
    pub fn create_buffer(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::Buffer {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Diffuse transport probes"),
            size: self.byte_len(),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&buffer, 0, self.header_bytes());
        queue.write_buffer(&buffer, HEADER_BYTES, bytemuck::cast_slice(&self.probes));
        buffer
    }

    /// Upload a changed range to the buffer produced by this grid.
    pub fn upload(
        &self,
        queue: &wgpu::Queue,
        buffer: &wgpu::Buffer,
        range: Range<usize>,
    ) -> Result<(), GridError> {
        let (offset, bytes) = self.probe_bytes(range)?;
        if !bytes.is_empty() {
            queue.write_buffer(buffer, offset, bytes);
        }
        Ok(())
    }
}
