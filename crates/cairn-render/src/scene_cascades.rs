//! Directional shadow atlas host. Each cascade has its own vertex uniform;
//! queue writes cannot accidentally give every tile the final cascade matrix.
use crate::{
    CameraUniform, next_05_cascade_shadow as csm,
    shadow_atlas::{AtlasRect, ShadowAtlas, ShadowAtlasConfig, ShadowTileKey},
};
use cairn_scene::FlyCamera;
use glam::Vec3;
#[path = "csm_static_cache.rs"]
mod static_cache;
pub(crate) use static_cache::DrawStamp as StaticDrawStamp;
pub use static_cache::SunShadowSubmission;
use static_cache::{AtlasStamp, Cache};
pub(crate) struct SceneCascades {
    pub receiver: wgpu::Buffer,
    tiles: Vec<AtlasRect>,
    frame_matrices: Vec<glam::Mat4>,
    pub texel_size_world: [f32; csm::MAX_CASCADES],
    views: Vec<(wgpu::Buffer, wgpu::BindGroup)>,
    pub settings: csm::Settings,
    pub enabled: bool,
    atlas_cache: Cache<AtlasStamp<wgpu::Buffer>>,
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
        }) && atlas
            .allocate_directional_csm(1, &[1024; 4], 1.0, false)
            .is_ok()
        {
            for i in 0..4 {
                if let Some(tile) = atlas.get(ShadowTileKey::directional(1, i)) {
                    tiles.push(tile.rect);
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
            texel_size_world: [0.; csm::MAX_CASCADES],
            tiles,
            views,
            receiver: buffer("Cairn cascade receiver", csm::UNIFORM_BYTES),
            settings: Default::default(),
            enabled: true,
            atlas_cache: Default::default(),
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
        self.texel_size_world.fill(0.);
        if let Some(frame) = frame {
            for ((b, _), slice) in self.views.iter().zip(frame.cascades()) {
                self.texel_size_world[slice.index] = slice.texel_size_world;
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
    /// Reuse only a confirmed previous static depth pass with exact inputs.
    pub fn reuse_static_atlas(
        &mut self,
        camera: &FlyCamera,
        aspect: f32,
        sun: Vec3,
        asset_epoch: u64,
        instances: &[crate::mesh::InstanceRaw],
        draws: impl IntoIterator<Item = StaticDrawStamp<wgpu::Buffer>>,
    ) -> bool {
        let view = camera.view_matrix();
        let projection = camera.projection_matrix(aspect);
        if self.frame_matrices.is_empty()
            || !view.is_finite()
            || !projection.is_finite()
            || !sun.is_finite()
            || instances
                .iter()
                .any(|raw| raw.model.iter().flatten().any(|f| !f.is_finite()))
        {
            self.atlas_cache.invalidate();
            return false;
        }
        let bits = |m: glam::Mat4| m.to_cols_array().map(f32::to_bits);
        self.atlas_cache.plan(AtlasStamp {
            cascades: self.frame_matrices.iter().copied().map(bits).collect(),
            tiles: self.tiles.iter().map(|t| [t.x, t.y, t.size]).collect(),
            camera_view: bits(view),
            camera_projection: bits(projection),
            sun: sun.to_array().map(f32::to_bits),
            asset_epoch,
            instance_models: instances
                .iter()
                .map(|raw| bits(glam::Mat4::from_cols_array_2d(&raw.model)))
                .collect(),
            draws: draws.into_iter().collect(),
        })
    }

    pub fn invalidate_cache(&mut self) {
        self.atlas_cache.invalidate();
    }

    pub fn pending_ticket(&self) -> Option<SunShadowSubmission> {
        self.atlas_cache.ticket()
    }

    pub fn confirm_submission(&mut self, ticket: Option<SunShadowSubmission>) {
        self.atlas_cache.confirm(ticket);
    }

    pub fn reused(&self) -> bool {
        self.atlas_cache.reused()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        HeadlessGpu, ShadingMode,
        renderer::{OffscreenTarget, SceneRenderer},
    };
    use cairn_scene::Scene;

    #[test]
    #[ignore = "explicit headless GPU smoke; readback of cached and fresh CSM"]
    fn stationary_atlas_reuse_is_bit_identical_and_moved_caster_refreshes() {
        let gpu = HeadlessGpu::new().unwrap();
        let fmt = wgpu::TextureFormat::Rgba8UnormSrgb;
        let target = OffscreenTarget::new(&gpu.device, 64, 64, fmt);
        let mut r = SceneRenderer::new(&gpu.device, fmt);
        r.set_temporal_aa(false);
        r.set_auto_exposure(false);
        r.set_local_diffuse_strength(0.);
        r.set_show_grid(false);
        r.set_spatial_aa(0.);
        r.set_local_light_shadows(false);
        r.set_volumetric_lights(false);
        r.set_lens_flare(None);
        r.set_hdr_bloom(None);
        r.set_pose_time(Some(0.));
        assert!(r.set_screen_reflections(crate::ssr::SsrSettings {
            enabled: false,
            ..Default::default()
        }));
        let mut scene = Scene::default_demo();
        for e in &mut scene.entities {
            e.is_static = true;
        }
        let camera = FlyCamera::default();
        let frame = |r: &mut SceneRenderer, scene: &Scene| {
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            r.render_to_view_with_mode(
                &gpu.device,
                &gpu.queue,
                &mut encoder,
                &target.view,
                &target.depth.view,
                64,
                64,
                &camera,
                scene,
                ShadingMode::Shaded,
            );
            let reuse = r.last_sun_shadow_reused();
            let ticket = r.sun_shadow_submission_ticket();
            gpu.queue.submit(Some(encoder.finish()));
            r.confirm_sun_shadow_submission(ticket);
            (target.readback_bytes(&gpu.device, &gpu.queue), reuse)
        };
        let (first, hit) = frame(&mut r, &scene);
        assert!(!hit);
        let (same, hit) = frame(&mut r, &scene);
        assert!(hit, "stationary static CSM should reuse");
        assert!(first == same, "cached CSM changes stationary pixels");
        scene.entities[1].position.x += 1.2;
        let (moved, hit) = frame(&mut r, &scene);
        assert!(!hit, "moved caster must redraw");
        // Force a cold draw of the same view by toggling the cache's mode.
        // No frame is rendered between these calls.
        r.set_cascade_shadows(false);
        r.set_cascade_shadows(true);
        let (fresh, hit) = frame(&mut r, &scene);
        assert!(!hit);
        assert!(
            moved == fresh,
            "invalidated CSM differs from forced fresh CSM"
        );
    }
}
