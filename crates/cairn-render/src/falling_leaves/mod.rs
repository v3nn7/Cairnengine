//! Draws [`FallingLeavesComponent`]: one instanced draw per box, moved by the vertex shader.
//!
//! Pieces settle on a height map of the box, made on the CPU from the terrain and the objects
//! inside. When an object moves, the map remembers what was there before: pieces on its roof
//! drop, pieces below it stay there, and those at its edges are swept along.
mod ground;

use cairn_components::comp_falling_leaves::{FallingLeavesComponent, LeafShape};
use glam::{Mat4, Vec3};
pub(crate) use ground::Ground;
use wgpu::util::DeviceExt;

const SHADER: &str = include_str!("leaves.wgsl");
pub(crate) const SIDE: u32 = 192;
/// Two halves of two rows, two triangles each.
const VERTICES: u32 = 24;
const MAX_BOXES: usize = 8;

pub(crate) struct Emitter {
    pub id: u64,
    pub leaves: FallingLeavesComponent,
    pub center: Vec3,
    pub size: Vec3,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    center: [f32; 4],
    size: [f32; 4],
    color_a: [f32; 4],
    color_b: [f32; 4],
    motion: [f32; 4],
}

struct Box {
    id: u64,
    maps: [wgpu::Texture; 2],
    uniform: (Uniform, wgpu::Buffer),
    group: wgpu::BindGroup,
    count: u32,
}

pub(crate) struct FallingLeaves {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    boxes: Vec<Box>,
}

pub(crate) fn source() -> String {
    format!("{}\n{SHADER}", crate::forward_source::source(false))
}

impl FallingLeaves {
    pub fn new(
        device: &wgpu::Device,
        camera: &wgpu::BindGroupLayout,
        world: &wgpu::BindGroupLayout,
    ) -> Self {
        let visibility = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Falling leaves"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let source = source();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Falling leaves"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Falling leaves"),
            bind_group_layouts: &[Some(camera), Some(world), Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Falling leaves"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("leaf_vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("leaf_fs"),
                compilation_options: Default::default(),
                targets: &[Some(crate::experimental_postfx::SCENE_FORMAT.into())],
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: crate::DepthTexture::FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            layout,
            boxes: Vec::new(),
        }
    }

    /// Uploads the ground below one box.
    pub fn place(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, id: u64, ground: &Ground) {
        let index = self.boxes.iter().position(|b| b.id == id);
        let index = index.unwrap_or_else(|| {
            self.boxes.push(self.new_box(device, id));
            self.boxes.len() - 1
        });
        let size = wgpu::Extent3d {
            width: SIDE,
            height: SIDE,
            depth_or_array_layers: 1,
        };
        for (map, cells) in self.boxes[index].maps.iter().zip(ground.maps()) {
            let layout = wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(16 * SIDE),
                ..Default::default()
            };
            let data = bytemuck::cast_slice(cells);
            queue.write_texture(map.as_image_copy(), data, layout, size);
        }
    }

    fn new_box(&self, device: &wgpu::Device, id: u64) -> Box {
        let maps = ["Falling leaves ground", "Falling leaves wake"].map(|label| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: SIDE,
                    height: SIDE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba32Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        });
        let uniform = <Uniform as bytemuck::Zeroable>::zeroed();
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Falling leaves"),
            contents: bytemuck::bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let views = [0, 1].map(|i: usize| maps[i].create_view(&Default::default()));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Falling leaves"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&views[0]),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&views[1]),
                },
            ],
        });
        Box {
            id,
            maps,
            uniform: (uniform, buffer),
            group,
            count: 0,
        }
    }

    /// Uploads changed settings and forgets boxes that left the scene.
    pub fn update(&mut self, queue: &wgpu::Queue, emitters: &[Emitter], forest_wind: f32) {
        self.boxes.retain(|b| emitters.iter().any(|e| e.id == b.id));
        for e in emitters {
            let Some(b) = self.boxes.iter_mut().find(|b| b.id == e.id) else {
                continue;
            };
            let l = e.leaves;
            let color = |i: usize, w| {
                let [r, g, b] = l.colors[i];
                [r, g, b, w]
            };
            let petal = f32::from(u8::from(l.shape == LeafShape::Petal));
            let uniform = Uniform {
                center: e.center.extend(l.wind + forest_wind).to_array(),
                size: e.size.extend(l.size).to_array(),
                color_a: color(0, petal),
                color_b: color(1, 0.),
                motion: [l.fall_speed, l.litter, l.count as f32, 0.],
            };
            if b.uniform.0 != uniform {
                queue.write_buffer(&b.uniform.1, 0, bytemuck::bytes_of(&uniform));
                b.uniform.0 = uniform;
            }
            b.count = l.count;
        }
    }

    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        camera: &wgpu::BindGroup,
        world: &wgpu::BindGroup,
    ) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, camera, &[]);
        pass.set_bind_group(1, world, &[]);
        for b in &self.boxes {
            pass.set_bind_group(2, &b.group, &[]);
            pass.draw(0..VERTICES, 0..b.count);
        }
    }
}

/// Visible boxes in entity order.
pub(crate) fn emitters(
    scene: &cairn_scene::Scene,
    visible: impl Fn(u64) -> bool,
    world: impl Fn(u64) -> Mat4,
) -> Vec<Emitter> {
    scene
        .entities
        .iter()
        .filter(|e| visible(e.id))
        .filter_map(|e| {
            let leaves = e.falling_leaves.as_ref().filter(|l| l.enabled)?.sanitized();
            let (scale, _, center) = world(e.id).to_scale_rotation_translation();
            (leaves.count > 0 && center.is_finite() && scale.is_finite()).then(|| Emitter {
                id: e.id,
                leaves,
                center,
                size: scale.abs().clamp(Vec3::splat(0.5), Vec3::splat(200.)),
            })
        })
        .take(MAX_BOXES)
        .collect()
}

#[cfg(test)]
mod tests;
