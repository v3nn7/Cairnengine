use super::{GRID_SEGMENTS, WATER_WGSL, WaterUniform};
use wgpu::util::DeviceExt;

/// The scene mode snapshots the color attachment before drawing.
/// Both modes depth-test against the opaque pass without modifying its depth.
pub enum WaterInput<'a> {
    /// No texture sampling. Useful for a render-attachment-only swapchain.
    Deep { format: wgpu::TextureFormat },
    /// Single-sample, sampleable Depth32Float plus a copyable color target.
    Scene {
        color: &'a wgpu::Texture,
        /// Optional clipped, mirrored scene, in the same color space as color.
        planar: Option<&'a wgpu::TextureView>,
    },
}

/// Persistent inputs from the woodland pass. No extra shadow render or copy.
pub(crate) struct RiverLighting<'a> {
    pub shadow: &'a wgpu::TextureView,
    pub comparison: &'a wgpu::Sampler,
    pub cascades: &'a wgpu::Buffer,
    pub frame: &'a wgpu::Buffer,
    pub sunlight: &'a wgpu::TextureView,
    pub air: &'a wgpu::TextureView,
    pub contacts: &'a wgpu::Buffer,
    pub current: &'a crate::forest::RiverCurrent,
}

struct RiverBindings {
    group: wgpu::BindGroup,
    contacts: wgpu::Buffer,
    flow: wgpu::TextureView,
    slopes: wgpu::TextureView,
}

impl RiverLighting<'_> {
    fn bind(self, device: &wgpu::Device, pipeline: &wgpu::RenderPipeline) -> RiverBindings {
        use wgpu::{BindGroupEntry as Entry, BindingResource as Resource};
        let filter = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("River cloud and mist filter"),
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let repeat = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("River slope filtering"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("River illumination"),
            layout: &pipeline.get_bind_group_layout(1),
            entries: &[
                Entry {
                    binding: 0,
                    resource: Resource::TextureView(self.shadow),
                },
                Entry {
                    binding: 1,
                    resource: Resource::Sampler(self.comparison),
                },
                Entry {
                    binding: 3,
                    resource: self.cascades.as_entire_binding(),
                },
                Entry {
                    binding: 4,
                    resource: Resource::Sampler(&filter),
                },
                Entry {
                    binding: 5,
                    resource: Resource::TextureView(self.air),
                },
                Entry {
                    binding: 6,
                    resource: self.frame.as_entire_binding(),
                },
                Entry {
                    binding: 7,
                    resource: Resource::TextureView(self.sunlight),
                },
                Entry {
                    binding: 8,
                    resource: self.contacts.as_entire_binding(),
                },
                Entry {
                    binding: 9,
                    resource: Resource::TextureView(&self.current.flow),
                },
                Entry {
                    binding: 10,
                    resource: Resource::TextureView(&self.current.slopes),
                },
                Entry {
                    binding: 11,
                    resource: Resource::Sampler(&repeat),
                },
            ],
        });
        RiverBindings {
            group,
            contacts: self.contacts.clone(),
            flow: self.current.flow.clone(),
            slopes: self.current.slopes.clone(),
        }
    }
}

struct Snapshot {
    source: wgpu::Texture,
    copy: wgpu::Texture,
}

/// Reuse across frames. Recreate on attachment, camera buffer or mode changes.
pub struct WaterPass {
    pipeline: wgpu::RenderPipeline,
    bindings: wgpu::BindGroup,
    lighting: Option<RiverBindings>,
    uniform: wgpu::Buffer,
    indices: wgpu::Buffer,
    depth: wgpu::TextureView,
    snapshot: Option<Snapshot>,
}

pub(super) fn grid_indices() -> Vec<u16> {
    let n = GRID_SEGMENTS;
    let mut indices = Vec::with_capacity(6 * usize::from(n).pow(2));
    for z in 0..n {
        for x in 0..n {
            let a = z * (n + 1) + x;
            let b = a + n + 1;
            // +Z cross +X points toward +Y.
            indices.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    indices
}

// A renderer is tied to one device. Keep compiled code for the five
// entry points, never their snapshots, attachment views or bind groups.
#[derive(Clone, Copy)]
enum Variant {
    Deep,
    Scene,
    Planar,
    River,
    RiverPlanar,
}
impl Variant {
    fn scene(river: bool, planar: bool) -> Self {
        match (river, planar) {
            (false, false) => Self::Scene,
            (false, true) => Self::Planar,
            (true, false) => Self::River,
            (true, true) => Self::RiverPlanar,
        }
    }
    fn compile(self, device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        let entry_point = match self {
            Self::Deep => "fs_deep",
            Self::Scene => "fs_scene",
            Self::Planar => "fs_planar",
            Self::River => "fs_river",
            Self::RiverPlanar => "fs_river_planar",
        };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn water surface"),
            source: wgpu::ShaderSource::Wgsl(if matches!(self, Self::River | Self::RiverPlanar) {
                super::river_source().into()
            } else {
                WATER_WGSL.into()
            }),
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Cairn water surface"),
            // Infer only the resources statically used by this entry point.
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_water"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(entry_point),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        })
    }
}

#[derive(Default)]
pub(crate) struct WaterPipelines {
    variants: [Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>; 5],
    #[cfg(test)]
    pub(super) builds: usize,
}

impl WaterPipelines {
    fn get(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        variant: Variant,
    ) -> &wgpu::RenderPipeline {
        let slot = &mut self.variants[variant as usize];
        if slot.as_ref().is_none_or(|(old, _)| *old != format) {
            *slot = Some((format, variant.compile(device, format)));
            #[cfg(test)]
            {
                self.builds += 1;
            }
        }
        &slot.as_ref().unwrap().1
    }
    pub(crate) fn prepare_river(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        planar: bool,
    ) {
        self.get(device, format, Variant::scene(true, planar));
    }
}

impl WaterPass {
    /// Camera is the renderer's existing CameraUniform buffer. The opaque depth
    /// view is read-only and must have TEXTURE_BINDING in Scene mode.
    pub fn new(
        device: &wgpu::Device,
        camera: &wgpu::Buffer,
        depth: &wgpu::TextureView,
        input: WaterInput<'_>,
    ) -> Self {
        Self::with_lighting(
            device,
            camera,
            depth,
            input,
            None,
            None,
            &mut WaterPipelines::default(),
        )
    }

    pub(crate) fn is_river(&self) -> bool {
        self.lighting.is_some()
    }

    // A changed landscape can replace the contact buffer without a
    // resize. Keep the existing pipeline and opaque scene snapshot.
    pub(crate) fn refresh_river(&mut self, device: &wgpu::Device, light: RiverLighting<'_>) {
        if self.lighting.as_ref().is_some_and(|old| {
            &old.contacts != light.contacts
                || old.flow != light.current.flow
                || old.slopes != light.current.slopes
        }) {
            self.lighting = Some(light.bind(device, &self.pipeline));
        }
    }

    pub(crate) fn with_lighting(
        device: &wgpu::Device,
        camera: &wgpu::Buffer,
        depth: &wgpu::TextureView,
        input: WaterInput<'_>,
        lighting: Option<RiverLighting<'_>>,
        mirror_depth: Option<&wgpu::TextureView>,
        pipelines: &mut WaterPipelines,
    ) -> Self {
        let (format, variant, snapshot, planar) = match input {
            WaterInput::Deep { format } => {
                assert!(lighting.is_none());
                (format, Variant::Deep, None, None)
            }
            WaterInput::Scene { color, planar } => {
                let copy = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("Water opaque color snapshot"),
                    size: color.size(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: color.format(),
                    usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                (
                    color.format(),
                    Variant::scene(lighting.is_some(), planar.is_some()),
                    Some(Snapshot {
                        source: color.clone(),
                        copy,
                    }),
                    planar,
                )
            }
        };
        let pipeline = pipelines.get(device, format, variant).clone();
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Water parameters"),
            size: size_of::<WaterUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Water grid"),
            usage: wgpu::BufferUsages::INDEX,
            contents: bytemuck::cast_slice(&grid_indices()),
        });

        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: uniform.as_entire_binding(),
            },
        ];
        let scene_view;
        let sampler;
        if let Some(scene) = &snapshot {
            scene_view = scene.copy.create_view(&Default::default());
            entries.push(wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(depth),
            });
            entries.push(wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&scene_view),
            });
            if let Some(mirror) = planar {
                sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                    label: Some("Water reflection filter"),
                    mag_filter: wgpu::FilterMode::Linear,
                    min_filter: wgpu::FilterMode::Linear,
                    mipmap_filter: wgpu::MipmapFilterMode::Linear,
                    ..Default::default()
                });
                entries.push(wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(mirror),
                });
                entries.push(wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                });
                if lighting.is_some() {
                    let z = mirror_depth.expect("generated river mirror needs its paired depth");
                    debug_assert_eq!(mirror.texture().size(), z.texture().size());
                    entries.push(wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::TextureView(z),
                    });
                }
            }
        }
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Water frame"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        Self {
            lighting: lighting.map(|light| light.bind(device, &pipeline)),
            pipeline,
            bindings,
            uniform,
            indices,
            depth: depth.clone(),
            snapshot,
        }
    }

    /// Call once per frame before submitting the encoder that draws this patch.
    pub fn update(&self, queue: &wgpu::Queue, data: &WaterUniform) {
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(data));
    }

    /// Run after ending the opaque render pass. In Scene mode, color must be
    /// the view of the exact color texture supplied to new().
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, color: &wgpu::TextureView) {
        if let Some(scene) = &self.snapshot {
            encoder.copy_texture_to_texture(
                scene.source.as_image_copy(),
                scene.copy.as_image_copy(),
                scene.source.size(),
            );
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Water surface"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: None, // Read-only: also valid as a sampled texture.
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        if let Some(light) = &self.lighting {
            pass.set_bind_group(1, &light.group, &[]);
        }
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint16);
        pass.draw_indexed(0..6 * u32::from(GRID_SEGMENTS).pow(2), 0, 0..1);
    }
}
