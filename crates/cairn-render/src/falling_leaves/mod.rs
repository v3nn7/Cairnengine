//! Draws [`FallingLeavesComponent`]: one instanced draw per box, moved by the vertex shader.
//!
//! Pieces settle on a height map of the box, rasterized on the CPU from the terrain and from the
//! upward faces of the meshes inside. It is rebuilt only when one of them moves.
use cairn_components::comp_falling_leaves::{FallingLeavesComponent, LeafShape};
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

const SHADER: &str = include_str!("leaves.wgsl");
const SIDE: u32 = 192;
/// Two halves of two rows, two triangles each.
const VERTICES: u32 = 24;
const MAX_BOXES: usize = 8;

/// A triangle mesh that pieces can land on, in world space.
pub(crate) struct Surface<'a> {
    pub model: Mat4,
    pub positions: &'a [Vec3],
    pub indices: &'a [u32],
}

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
    revision: u64,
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

/// Highest upward surface below the release height for every texel of the box.
pub(crate) fn height_map(
    center: Vec3,
    size: Vec3,
    ground: impl Fn(f32, f32) -> f32,
    surfaces: &[Surface],
) -> Vec<f32> {
    let n = SIDE as usize;
    let world = |i: usize, c: f32, s: f32| c + ((i as f32 + 0.5) / SIDE as f32 - 0.5) * s;
    let mut map: Vec<f32> = (0..n * n)
        .map(|i| {
            ground(
                world(i % n, center.x, size.x),
                world(i / n, center.z, size.z),
            )
        })
        .collect();
    let top = center.y + size.y;
    let texel = |v: f32, c: f32, s: f32| ((v - c) / s + 0.5) * SIDE as f32 - 0.5;
    for s in surfaces {
        let points: Vec<Vec3> = s
            .positions
            .iter()
            .map(|&p| s.model.transform_point3(p))
            .collect();
        for t in s.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| points[i as usize]);
            let normal = (b - a).cross(c - a);
            // Steep and downward faces hold no leaves.
            if normal.y.abs() < 0.35 * normal.length() || normal.y == 0. {
                continue;
            }
            let (lo, hi) = (a.min(b).min(c), a.max(b).max(c));
            let range = |lo: f32, hi: f32, c: f32, s: f32| {
                let from = texel(lo, c, s).ceil().max(0.) as usize;
                let to = (texel(hi, c, s).floor() + 1.).clamp(0., SIDE as f32) as usize;
                from..to
            };
            for z in range(lo.z, hi.z, center.z, size.z) {
                for x in range(lo.x, hi.x, center.x, size.x) {
                    let p = Vec3::new(world(x, center.x, size.x), 0., world(z, center.z, size.z));
                    let side =
                        |u: Vec3, v: Vec3| (v.x - u.x) * (p.z - u.z) - (v.z - u.z) * (p.x - u.x);
                    let e = [side(a, b), side(b, c), side(c, a)];
                    if e.iter().any(|&v| v < 0.) && e.iter().any(|&v| v > 0.) {
                        continue;
                    }
                    let y = a.y - ((p.x - a.x) * normal.x + (p.z - a.z) * normal.z) / normal.y;
                    if y < top {
                        let h = &mut map[z * n + x];
                        *h = h.max(y);
                    }
                }
            }
        }
    }
    map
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

    /// Whether the height map of this box must be rebuilt with [`Self::place`].
    pub fn is_stale(&self, id: u64, revision: u64) -> bool {
        !self
            .boxes
            .iter()
            .any(|b| b.id == id && b.revision == revision)
    }

    pub fn place(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        id: u64,
        revision: u64,
        map: &[f32],
    ) {
        let texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("Falling leaves ground"),
                size: wgpu::Extent3d {
                    width: SIDE,
                    height: SIDE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R32Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(map),
        );
        let uniform = <Uniform as bytemuck::Zeroable>::zeroed();
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Falling leaves"),
            contents: bytemuck::bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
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
                    resource: wgpu::BindingResource::TextureView(
                        &texture.create_view(&Default::default()),
                    ),
                },
            ],
        });
        self.boxes.retain(|b| b.id != id);
        self.boxes.push(Box {
            id,
            revision,
            uniform: (uniform, buffer),
            group,
            count: 0,
        });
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
