use super::{Matrix, RigidScene};
use crate::depth::DepthTexture;
use crate::experimental_postfx::SCENE_FORMAT;
use crate::mesh::{InstanceRaw, Vertex};
use wgpu::util::DeviceExt;

pub(super) const SHADER: &str = include_str!("temporal.wgsl");
const DATA_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

pub(super) struct Targets {
    pub size: [u32; 2],
    pub scene: wgpu::TextureView,
    pub motion: wgpu::TextureView,
    history: [wgpu::TextureView; 2],
}

impl Targets {
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let make = |label, format, extra| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::RENDER_ATTACHMENT
                        | extra,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        Self {
            size: [width, height],
            scene: make(
                "TAA current HDR",
                SCENE_FORMAT,
                wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            ),
            motion: make(
                "TAA rigid motion",
                DATA_FORMAT,
                wgpu::TextureUsages::empty(),
            ),
            history: [
                make("TAA history A", DATA_FORMAT, wgpu::TextureUsages::empty()),
                make("TAA history B", DATA_FORMAT, wgpu::TextureUsages::empty()),
            ],
        }
    }
}

// Immutable per-encoding data keeps two frames in one submission independent.
pub(super) fn upload(
    device: &wgpu::Device,
    label: &str,
    contents: &[u8],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents,
        usage,
    })
}

fn color(format: wgpu::TextureFormat) -> Option<wgpu::ColorTargetState> {
    Some(wgpu::ColorTargetState {
        format,
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
    })
}

fn attachment(view: &wgpu::TextureView) -> Option<wgpu::RenderPassColorAttachment<'_>> {
    Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            store: wgpu::StoreOp::Store,
        },
    })
}

fn texture(binding: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    }
}

fn parameters(uniform: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding: 0,
        resource: uniform.as_entire_binding(),
    }
}

pub(super) struct Pipelines {
    motion: wgpu::RenderPipeline,
    resolve: wgpu::RenderPipeline,
}

impl Pipelines {
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn temporal AA"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = |label,
                        vs,
                        fs,
                        buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
                        targets: &[Option<wgpu::ColorTargetState>],
                        rigid: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    buffers,
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    targets,
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: rigid.then_some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: rigid.then_some(wgpu::DepthStencilState {
                    format: DepthTexture::FORMAT,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::Equal),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            motion: pipeline(
                "Cairn TAA rigid motion",
                "rigid_vs",
                "rigid_fs",
                &[
                    Some(Vertex::layout()),
                    Some(InstanceRaw::layout()),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Matrix>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![
                            8 => Float32x4, 9 => Float32x4, 10 => Float32x4, 11 => Float32x4
                        ],
                    }),
                ],
                &[color(DATA_FORMAT)],
                true,
            ),
            resolve: pipeline(
                "Cairn TAA resolve",
                "fullscreen",
                "resolve",
                &[],
                &[color(SCENE_FORMAT), color(DATA_FORMAT)],
                false,
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn encode_motion(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        uniform: &wgpu::Buffer,
        motion: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        scene: &RigidScene<'_>,
        previous: &[Matrix],
    ) {
        let models = upload(
            device,
            "TAA previous models",
            bytemuck::cast_slice(previous),
            wgpu::BufferUsages::VERTEX,
        );
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("TAA motion parameters"),
            layout: &self.motion.get_bind_group_layout(0),
            entries: &[parameters(uniform)],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("TAA motion vectors"),
            color_attachments: &[attachment(motion)],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: None,
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.motion);
        pass.set_bind_group(0, &group, &[]);
        pass.set_vertex_buffer(1, scene.instance_buffer.slice(..));
        pass.set_vertex_buffer(2, models.slice(..));
        for draw in scene.draws {
            pass.set_vertex_buffer(0, draw.vertices.slice(..));
            pass.set_index_buffer(draw.indices.slice(..), draw.format);
            pass.draw_indexed(draw.range.clone(), 0, draw.instances.clone());
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn encode_resolve(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        uniform: &wgpu::Buffer,
        targets: &Targets,
        read: usize,
        depth: &wgpu::TextureView,
        destination: &wgpu::TextureView,
    ) {
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("TAA reprojection inputs"),
            layout: &self.resolve.get_bind_group_layout(0),
            entries: &[
                parameters(uniform),
                texture(1, &targets.scene),
                texture(2, depth),
                texture(3, &targets.motion),
                texture(4, &targets.history[read]),
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("TAA HDR resolve and history"),
            color_attachments: &[
                attachment(destination),
                attachment(&targets.history[read ^ 1]),
            ],
            ..Default::default()
        });
        pass.set_pipeline(&self.resolve);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}
