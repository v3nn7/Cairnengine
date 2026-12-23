//! Directional shadow atlas host. Each cascade has its own vertex uniform;
//! queue writes cannot accidentally give every tile the final cascade matrix.
use crate::{
    CameraUniform, next_05_cascade_shadow as csm,
    shadow_atlas::{AtlasRect, ShadowAtlas, ShadowAtlasConfig, ShadowTileKey},
};
use cairn_scene::FlyCamera;
use glam::Vec3;
pub(crate) struct SceneCascades {
    pub receiver: wgpu::Buffer,
    tiles: Vec<AtlasRect>,
    frame_matrices: Vec<glam::Mat4>,
    views: Vec<(wgpu::Buffer, wgpu::BindGroup)>,
    pub settings: csm::Settings,
    pub enabled: bool,
}
impl SceneCascades {
    pub fn new(device: &wgpu::Device, cam_layout: &wgpu::BindGroupLayout) -> Self {
        let buffer = |label, size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let mut tiles = Vec::new();
        if let Ok(mut atlas) = ShadowAtlas::new(ShadowAtlasConfig {
            atlas_size: 2048,
            min_tile_size: 512,
            max_tile_size: 1024,
            ..Default::default()
        }) {
            if atlas
                .allocate_directional_csm(1, &[1024; 4], 1.0, false)
                .is_ok()
            {
                for i in 0..4 {
                    if let Some(tile) = atlas.get(ShadowTileKey::directional(1, i)) {
                        tiles.push(tile.rect);
                    }
                }
            }
        }
        let views = tiles
            .iter()
            .map(|_| {
                let b = buffer(
                    "Cairn cascade camera",
                    std::mem::size_of::<CameraUniform>() as u64,
                );
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Cairn cascade camera"),
                    layout: cam_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: b.as_entire_binding(),
                    }],
                });
                (b, bind)
            })
            .collect();
        Self {
            frame_matrices: Vec::new(),
            tiles,
            views,
            receiver: buffer("Cairn cascade receiver", csm::UNIFORM_BYTES),
            settings: Default::default(),
            enabled: true,
        }
    }
    pub fn update(
        &mut self,
        queue: &wgpu::Queue,
        camera: &FlyCamera,
        aspect: f32,
        sun: Vec3,
        main: &CameraUniform,
    ) -> usize {
        let frame = self
            .enabled
            .then(|| {
                self.settings
                    .prepare(camera, aspect, sun, 2048, &self.tiles)
            })
            .flatten();
        self.frame_matrices.clear();
        if let Some(frame) = frame {
            for ((b, _), slice) in self.views.iter().zip(frame.cascades()) {
                self.frame_matrices.push(slice.light_view_proj);
                let mut c = *main;
                c.light_view_proj = slice.light_view_proj.to_cols_array_2d();
                queue.write_buffer(b, 0, bytemuck::bytes_of(&c));
            }
            queue.write_buffer(&self.receiver, 0, bytemuck::cast_slice(frame.uniform()));
            frame.cascades().len()
        } else {
            queue.write_buffer(&self.receiver, 0, &[0; csm::UNIFORM_BYTES as usize]);
            0
        }
    }
    pub fn cameras(&self) -> impl Iterator<Item = &wgpu::Buffer> {
        self.views.iter().map(|(b, _)| b)
    }
    pub fn view_proj(&self, i: usize) -> glam::Mat4 {
        self.frame_matrices[i]
    }
    pub fn tile(&self, i: usize) -> (AtlasRect, &wgpu::BindGroup) {
        (self.tiles[i], &self.views[i].1)
    }
}
