//! Half-resolution horizon AO and opt-in independent direct-sun contact visibility.
use super::{DepthTexture, InstanceRaw, Vertex};
use std::ops::Range;

const NORMAL: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const SIGNAL: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
const SIGNAL_DIRECT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const CONTACT_SOURCE: &str = concat!(
    include_str!("contact_visibility.wgsl"),
    "\n",
    include_str!("contact_direct.wgsl")
);

fn texture_view(
    device: &wgpu::Device,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    label: &str,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}
fn entry(binding: u32, ty: wgpu::TextureSampleType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: ty,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}
struct Targets {
    size: [u32; 2],
    direct: bool,
    /// Unfiltered network output and its binding for the blur.
    raw: Option<(wgpu::TextureView, wgpu::BindGroup)>,
    depth: DepthTexture,
    normal: wgpu::TextureView,
    signal: wgpu::TextureView,
    inputs: wgpu::BindGroup,
    output: wgpu::BindGroup,
}
impl Targets {
    fn new(
        device: &wgpu::Device,
        size: [u32; 2],
        inputs: &wgpu::BindGroupLayout,
        output: &wgpu::BindGroupLayout,
        direct: bool,
        neural: bool,
    ) -> Self {
        let depth = DepthTexture::new(device, size[0], size[1], "Contact depth");
        let normal = texture_view(device, size, NORMAL, "Contact normal");
        let format = if direct { SIGNAL_DIRECT } else { SIGNAL };
        let signal = texture_view(
            device,
            size,
            format,
            "Contact visibility + receiver distance",
        );
        let inputs = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Contact geometry"),
            layout: inputs,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&depth.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&normal),
                },
            ],
        });
        let bind = |view: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Contact visibility"),
                layout: output,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                }],
            })
        };
        let raw = neural.then(|| {
            let view = texture_view(device, size, format, "Unfiltered neural occlusion");
            let group = bind(&view);
            (view, group)
        });
        let output = bind(&signal);
        Self {
            size,
            direct,
            raw,
            depth,
            normal,
            signal,
            inputs,
            output,
        }
    }
}
pub(super) struct ContactPass {
    geometry: wgpu::RenderPipeline,
    cutout: wgpu::RenderPipeline,
    visibility: wgpu::RenderPipeline,
    direct_visibility: Option<wgpu::RenderPipeline>,
    shader: wgpu::ShaderModule,
    visibility_layout: wgpu::PipelineLayout,
    inputs: wgpu::BindGroupLayout,
    pub(super) output: wgpu::BindGroupLayout,
    targets: Targets,
    camera: wgpu::BindGroupLayout,
    neural: Option<crate::nnao::NeuralOcclusion>,
}
impl ContactPass {
    pub(super) fn new(
        device: &wgpu::Device,
        camera: &wgpu::BindGroupLayout,
        materials: &wgpu::BindGroupLayout,
    ) -> Self {
        let inputs = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Contact inputs"),
            entries: &[
                entry(0, wgpu::TextureSampleType::Depth),
                entry(1, wgpu::TextureSampleType::Float { filterable: false }),
            ],
        });
        let output = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Contact result"),
            entries: &[entry(
                0,
                wgpu::TextureSampleType::Float { filterable: false },
            )],
        });
        let geo_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Contact geometry layout"),
            bind_group_layouts: &[Some(camera)],
            immediate_size: 0,
        });
        let light_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Contact visibility layout"),
            bind_group_layouts: &[Some(camera), Some(&inputs)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Contact visibility shader"),
            source: wgpu::ShaderSource::Wgsl(CONTACT_SOURCE.into()),
        });
        let cutout_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Contact cutout layout"),
            bind_group_layouts: &[Some(camera), None, Some(materials)],
            immediate_size: 0,
        });
        let cutout_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Contact cutout shader"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("contact_visibility.wgsl"),
                    "\n",
                    include_str!("contact_cutout.wgsl")
                )
                .into(),
            ),
        });
        let make = |label,
                    module: &wgpu::ShaderModule,
                    layout: &wgpu::PipelineLayout,
                    vs,
                    fs,
                    formats: &[Option<wgpu::VertexBufferLayout>],
                    target,
                    depth: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some(vs),
                    buffers: formats,
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some(fs),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: target,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: if depth { Some(wgpu::Face::Back) } else { None },
                    ..Default::default()
                },
                depth_stencil: depth.then_some(wgpu::DepthStencilState {
                    format: DepthTexture::FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let geometry = make(
            "Contact geometry",
            &module,
            &geo_layout,
            "geom_vs",
            "geom_fs",
            &[Some(Vertex::layout()), Some(InstanceRaw::layout())],
            NORMAL,
            true,
        );
        let cutout = make(
            "Contact cutouts",
            &cutout_module,
            &cutout_layout,
            "cutout_vs",
            "cutout_fs",
            &[
                Some(Vertex::layout()),
                Some(InstanceRaw::layout()),
                Some(super::uv_layout()),
            ],
            NORMAL,
            true,
        );
        let visibility = make(
            "Horizon contact occlusion",
            &module,
            &light_layout,
            "full_vs",
            "visibility_fs",
            &[],
            SIGNAL,
            false,
        );
        let targets = Targets::new(device, [1, 1], &inputs, &output, false, false);
        Self {
            geometry,
            cutout,
            visibility,
            direct_visibility: None,
            shader: module,
            visibility_layout: light_layout,
            inputs,
            output,
            targets,
            camera: camera.clone(),
            neural: None,
        }
    }
    /// Evaluate the network instead of the horizon search from the next `resize` on.
    pub(super) fn set_neural(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, on: bool) {
        if !on {
            self.neural = None;
        } else if self.neural.is_none() {
            self.neural = Some(crate::nnao::NeuralOcclusion::new(
                device,
                queue,
                &self.camera,
                &self.inputs,
                &self.output,
                CONTACT_SOURCE,
                [SIGNAL, SIGNAL_DIRECT],
            ));
        }
    }
    pub(super) fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32, direct: bool) {
        if direct && self.direct_visibility.is_none() {
            self.direct_visibility = Some(device.create_render_pipeline(
                &wgpu::RenderPipelineDescriptor {
                    label: Some("Horizon AO and direct sun contact visibility"),
                    layout: Some(&self.visibility_layout),
                    vertex: wgpu::VertexState {
                        module: &self.shader,
                        entry_point: Some("full_vs"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &self.shader,
                        entry_point: Some("visibility_direct_fs"),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: SIGNAL_DIRECT,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    multiview_mask: None,
                    cache: None,
                },
            ));
        }
        let size = [width.max(1).div_ceil(2), height.max(1).div_ceil(2)];
        let neural = self.neural.is_some();
        if self.targets.size != size
            || self.targets.direct != direct
            || self.targets.raw.is_some() != neural
        {
            self.targets = Targets::new(device, size, &self.inputs, &self.output, direct, neural);
        }
    }
    // Release the wider target when both effects are disabled, while preserving
    // the existing baseline allocation behavior for ordinary horizon AO.
    pub(super) fn release_direct(&mut self, device: &wgpu::Device) {
        if self.targets.direct {
            self.targets = Targets::new(device, [1, 1], &self.inputs, &self.output, false, false);
        }
    }
    pub(super) fn signal(&self) -> &wgpu::TextureView {
        &self.targets.signal
    }
    pub(super) fn binding(&self) -> &wgpu::BindGroup {
        &self.targets.output
    }
    pub(super) fn record_with<'a>(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        camera: &wgpu::BindGroup,
        instances: &wgpu::Buffer,
        draws: impl Iterator<
            Item = (
                &'a wgpu::Buffer,
                &'a wgpu::Buffer,
                wgpu::IndexFormat,
                Range<u32>,
                Range<u32>,
                // Texture coordinates and material of an alpha cutout.
                Option<(&'a wgpu::Buffer, &'a wgpu::BindGroup)>,
            ),
        >,
        extra: impl FnOnce(&mut wgpu::RenderPass<'_>),
    ) {
        let t = &self.targets;
        {
            let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Contact surface geometry"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.normal,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            p.set_pipeline(&self.geometry);
            p.set_bind_group(0, camera, &[]);
            p.set_vertex_buffer(1, instances.slice(..));
            let mut cutouts = false;
            for (v, i, fmt, range, instances, cutout) in draws {
                if cutouts != cutout.is_some() {
                    cutouts = !cutouts;
                    p.set_pipeline(if cutouts {
                        &self.cutout
                    } else {
                        &self.geometry
                    });
                }
                if let Some((uv, material)) = cutout {
                    p.set_vertex_buffer(2, uv.slice(..));
                    p.set_bind_group(2, material, &[]);
                }
                p.set_vertex_buffer(0, v.slice(..));
                p.set_index_buffer(i.slice(..), fmt);
                p.draw_indexed(range, 0, instances);
            }
            extra(&mut p);
        }
        if let (Some(neural), Some((raw, group))) = (&self.neural, &t.raw) {
            let mut fullscreen = |label, view, pipeline, groups: &[&wgpu::BindGroup]| {
                let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(label),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                p.set_pipeline(pipeline);
                for (i, group) in groups.iter().enumerate() {
                    p.set_bind_group(i as u32, *group, &[]);
                }
                p.draw(0..3, 0..1);
            };
            fullscreen(
                "Neural contact occlusion",
                raw,
                neural.evaluate(t.direct),
                &[camera, &t.inputs, &neural.filters],
            );
            fullscreen(
                "Neural occlusion filter",
                &t.signal,
                neural.blur(t.direct),
                &[group],
            );
            return;
        }
        let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Contact horizon evaluation"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &t.signal,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        p.set_pipeline(if t.direct {
            self.direct_visibility
                .as_ref()
                .expect("direct contact pipeline initialized by resize")
        } else {
            &self.visibility
        });
        p.set_bind_group(0, camera, &[]);
        p.set_bind_group(1, &t.inputs, &[]);
        p.draw(0..3, 0..1);
    }
}

#[cfg(test)]
#[path = "contact_direct_tests.rs"]
mod direct_tests;
