//! Frame-recycled `wgpu::Texture` pool (`TransientImagePool`) to avoid per-frame allocations.

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TransientImageDesc {
    pub width: u32,
    pub height: u32,
    pub format: wgpu::TextureFormat,
    pub usage: wgpu::TextureUsages,
}

struct PooledTexture {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    in_use: bool,
}

/// Manages reusable GPU render targets keyed by `(width, height, format, usage)`.
pub struct TransientImagePool {
    buckets: HashMap<TransientImageDesc, Vec<PooledTexture>>,
    frame_acquires: usize,
    frame_allocations: usize,
}

impl Default for TransientImagePool {
    fn default() -> Self {
        Self::new()
    }
}

impl TransientImagePool {
    pub fn new() -> Self {
        Self {
            buckets: HashMap::new(),
            frame_acquires: 0,
            frame_allocations: 0,
        }
    }

    /// Marks all pooled textures as available for reuse in the new frame.
    pub fn begin_frame(&mut self) {
        self.frame_acquires = 0;
        self.frame_allocations = 0;
        for list in self.buckets.values_mut() {
            for item in list {
                item.in_use = false;
            }
        }
    }

    /// Acquires an existing unused texture matching `desc`, or allocates a new one.
    pub fn acquire(
        &mut self,
        device: &wgpu::Device,
        desc: TransientImageDesc,
        label: &str,
    ) -> (&wgpu::Texture, &wgpu::TextureView) {
        self.frame_acquires += 1;
        let bucket = self.buckets.entry(desc).or_default();
        if let Some(pos) = bucket.iter().position(|t| !t.in_use) {
            bucket[pos].in_use = true;
            let item = &bucket[pos];
            return (&item.texture, &item.view);
        }
        self.frame_allocations += 1;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: desc.width.max(1),
                height: desc.height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: desc.format,
            usage: desc.usage,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        bucket.push(PooledTexture {
            texture,
            view,
            in_use: true,
        });
        let item = bucket.last().unwrap();
        (&item.texture, &item.view)
    }

    pub fn total_textures(&self) -> usize {
        self.buckets.values().map(|v| v.len()).sum()
    }

    pub fn frame_acquires(&self) -> usize {
        self.frame_acquires
    }

    pub fn frame_allocations(&self) -> usize {
        self.frame_allocations
    }

    pub fn clear(&mut self) {
        self.buckets.clear();
        self.frame_acquires = 0;
        self.frame_allocations = 0;
    }
}
