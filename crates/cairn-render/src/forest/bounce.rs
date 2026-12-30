//! Local diffuse lighting around the camera. One compute invocation gathers
//! ground and canopy samples for a vertical column. The main and reflected
//! views share the same world-space grid, including when fog is disabled.
use super::{Vec3, mist::CanopyMist};
use cairn_scene::forest::{HALF_SIZE, STEP};
use wgpu::{BindGroupEntry as Entry, BindingResource as Resource};

const SIDE: u32 = 80;
const LAYERS: u32 = 16;
const MAP: u32 = (HALF_SIZE * 2 / STEP + 1) as u32;

#[derive(Default)]
pub(super) struct Ground(Vec<[u8; 4]>);

impl Ground {
    pub fn new() -> Self {
        Self(vec![[0; 4]; (MAP * MAP) as usize])
    }

    pub fn record(&mut self, x: i32, z: i32, y: f32, sky: f32, bank: f32) {
        if x % STEP != 0 || z % STEP != 0 {
            return;
        }
        let index = ((z + HALF_SIZE) / STEP) as u32 * MAP + ((x + HALF_SIZE) / STEP) as u32;
        // Two unorm channels allow linear texture filtering before decode.
        let [hi, lo] = (((y + 96.) * (65535. / 320.)).round() as u16).to_be_bytes();
        self.0[index as usize] = [
            hi,
            lo,
            (255. * sky).round() as u8,
            (255. * bank).round() as u8,
        ];
    }
}
pub(super) struct Bounce {
    pub origin: wgpu::Buffer,
    pub view: wgpu::TextureView,
    pub ground_view: wgpu::TextureView,
    ground: wgpu::Texture,
    pipeline: wgpu::ComputePipeline,
    inputs: wgpu::BindGroup,
    sun: wgpu::BindGroup,
}
impl Bounce {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        d: &wgpu::Device,
        module: &wgpu::ShaderModule,
        camera: &wgpu::Buffer,
        receiver: &wgpu::Buffer,
        (atlas, comparison): (&wgpu::TextureView, &wgpu::Sampler),
        filter: &wgpu::Sampler,
        crowns: &wgpu::TextureView,
        materials: &wgpu::TextureView,
        mist: &CanopyMist,
    ) -> Self {
        let ground = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("Woodland elevation, ground cover and bank"),
            size: wgpu::Extent3d {
                width: MAP,
                height: MAP,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let ground_view = ground.create_view(&Default::default());
        let view = d
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Woodland diffuse irradiance and sky obstruction"),
                size: wgpu::Extent3d {
                    width: SIDE,
                    height: SIDE,
                    depth_or_array_layers: LAYERS,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D3,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let origin = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Woodland irradiance centre"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Forest diffuse bounce"),
            layout: None,
            module,
            entry_point: Some("forest_bounce"),
            compilation_options: Default::default(),
            cache: None,
        });
        let inputs = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Woodland bounce sources"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                Entry {
                    binding: 0,
                    resource: camera.as_entire_binding(),
                },
                Entry {
                    binding: 1,
                    resource: Resource::TextureView(materials),
                },
                Entry {
                    binding: 4,
                    resource: Resource::Sampler(filter),
                },
                Entry {
                    binding: 6,
                    resource: mist.frame.as_entire_binding(),
                },
                Entry {
                    binding: 8,
                    resource: Resource::TextureView(crowns),
                },
                Entry {
                    binding: 9,
                    resource: Resource::TextureView(&mist.sunlight),
                },
                Entry {
                    binding: 11,
                    resource: origin.as_entire_binding(),
                },
                Entry {
                    binding: 12,
                    resource: Resource::TextureView(&ground_view),
                },
                Entry {
                    binding: 13,
                    resource: Resource::TextureView(&view),
                },
            ],
        });
        let sun = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Ground and crown shadows"),
            layout: &pipeline.get_bind_group_layout(1),
            entries: &[
                Entry {
                    binding: 0,
                    resource: Resource::TextureView(atlas),
                },
                Entry {
                    binding: 1,
                    resource: Resource::Sampler(comparison),
                },
                Entry {
                    binding: 3,
                    resource: receiver.as_entire_binding(),
                },
            ],
        });
        Self {
            origin,
            view,
            ground_view,
            ground,
            pipeline,
            inputs,
            sun,
        }
    }

    pub fn upload(&self, q: &wgpu::Queue, ground: &Ground) {
        q.write_texture(
            self.ground.as_image_copy(),
            bytemuck::cast_slice(&ground.0),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * MAP),
                rows_per_image: None,
            },
            self.ground.size(),
        );
    }

    pub fn dispatch(
        &self,
        profile: &mut crate::next_47_gpu_timestamps::ProfiledFrame<'_>,
        q: &wgpu::Queue,
        eye: Vec3,
        enabled: bool,
        transmission: bool,
    ) {
        // Keep probes locked to the world when the camera or mirror moves.
        let step = Vec3::new(1., 1.5, 1.);
        let center = (eye / step).round() * step;
        q.write_buffer(
            &self.origin,
            0,
            bytemuck::cast_slice(&[
                center.extend(u32::from(enabled) as f32).to_array(),
                eye.extend(u32::from(transmission) as f32).to_array(),
            ]),
        );
        if !enabled {
            return;
        }
        let mut pass = profile.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Forest diffuse bounce"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.inputs, &[]);
        pass.set_bind_group(1, &self.sun, &[]);
        pass.dispatch_workgroups(SIDE.div_ceil(8), SIDE.div_ceil(8), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forest::geometry::Mesh;
    use cairn_scene::ForestSettings;

    #[test]
    fn bounce_lattice_contains_the_actual_terrain_including_seams_and_banks() {
        let settings = ForestSettings {
            relief: 1.6,
            ..Default::default()
        };
        let mut mesh = Mesh::build(settings);
        assert_eq!(mesh.ground.0.len(), (MAP * MAP) as usize);
        let mut wet = 0;
        let mut covered = 0;
        for (index, &[hi, lo, sky, bank]) in mesh.ground.0.iter().enumerate() {
            let x = (index as i32 % MAP as i32) * STEP - HALF_SIZE;
            let z = (index as i32 / MAP as i32) * STEP - HALF_SIZE;
            let decoded = (hi as f32 * 256. + lo as f32) * (320. / 65535.) - 96.;
            assert!(
                (decoded - settings.terrain_vertex(x, z)).abs() < 0.0025,
                "({x},{z})"
            );
            wet += usize::from(bank > 127);
            covered += usize::from(sky < 128);
        }
        assert!(wet > 100 && covered > 100);
        mesh.release_upload_data();
        assert!(mesh.ground.0.is_empty());
    }

    #[test]
    fn linear_height_encoding_interpolates_across_byte_boundaries() {
        let mut floor = Ground::new();
        floor.record(-HALF_SIZE, -HALF_SIZE, -10.07, 0.3, 1.);
        floor.record(-HALF_SIZE + STEP, -HALF_SIZE, -7.12, 0.7, 0.);
        // The extra 1 m and 25 cm samples do not overwrite the coarser map.
        floor.record(-HALF_SIZE + 1, -HALF_SIZE, 30., 0., 0.);
        let blend = |i: usize| (floor.0[0][i] as f32 * 0.75 + floor.0[1][i] as f32 * 0.25) / 255.;
        let h = (blend(0) * 256. + blend(1)) * (320. / 257.) - 96.;
        assert!((h - (-10.07 * 0.75 - 7.12 * 0.25)).abs() < 0.0025);
        assert!((blend(2) - 0.4).abs() < 0.002 && (blend(3) - 0.75).abs() < 0.001);
    }
}
