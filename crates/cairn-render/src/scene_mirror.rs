//! A single tagged, level metallic reflector. This is a real camera capture, not SSR.
use cairn_scene::Scene;
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;
pub(crate) struct Patch {
    pub y: f32,
    rect: [f32; 4],
    tint: [f32; 4],
    /// Wet ground with puddles instead of one polished plate.
    pub wet: bool,
}
pub(crate) fn authored(scene: &Scene, eye: Vec3) -> Option<Patch> {
    scene.entities.iter().find_map(|e| {
        if e.has_mesh_renderer
            || !e.tag.eq_ignore_ascii_case("PlanarMirror")
            || !scene.is_effectively_visible(e.id)
        {
            return None;
        }
        let m = scene.world_matrix(e.id);
        let ctr = m.w_axis.truncate();
        let x = m.x_axis.truncate();
        let z = m.z_axis.truncate();
        if !m.is_finite()
            || eye.y <= ctr.y + 0.02
            || x.y.abs() > 0.001
            || z.y.abs() > 0.001
            || x.z.abs() > 0.001
            || z.x.abs() > 0.001
        {
            return None;
        }
        let c = e.color;
        let wet = e
            .extra_components
            .iter()
            .any(|c| c.eq_ignore_ascii_case("Wet Surface"));
        Some(Patch {
            wet,
            y: ctr.y,
            rect: [ctr.x, ctr.z, x.x.abs() * 0.5, z.z.abs() * 0.5],
            tint: [
                c[0].clamp(0., 1.),
                c[1].clamp(0., 1.),
                c[2].clamp(0., 1.),
                e.roughness.clamp(0., 1.),
            ],
        })
    })
}
pub(crate) struct Mirror {
    pipe: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    group: Option<(wgpu::TextureView, wgpu::TextureView, wgpu::BindGroup)>,
    ub: wgpu::Buffer,
}
impl Mirror {
    pub fn new(d: &wgpu::Device) -> Self {
        let s = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn authored planar mirror"),
            source: wgpu::ShaderSource::Wgsl(include_str!("scene_mirror.wgsl").into()),
        });
        let pipe = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Cairn geometry-tested mirror"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &s,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &s,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: crate::experimental_postfx::SCENE_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::RED
                        | wgpu::ColorWrites::GREEN
                        | wgpu::ColorWrites::BLUE,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Cairn planar mirror bilinear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let ub = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Cairn planar mirror constants"),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            contents: &[0u8; 192],
        });
        Self {
            pipe,
            sampler,
            group: None,
            ub,
        }
    }
    pub fn record(
        &mut self,
        (d, q): (&wgpu::Device, &wgpu::Queue),
        enc: &mut wgpu::CommandEncoder,
        [dst, z, src]: [&wgpu::TextureView; 3],
        cam: &crate::CameraUniform,
        mirrored: Mat4,
        patch: &Patch,
    ) {
        let mut params = [[0.; 4]; 12];
        params[..4].copy_from_slice(&cam.inv_view_proj);
        params[4..8].copy_from_slice(&mirrored.to_cols_array_2d());
        params[8] = patch.rect;
        params[9] = [
            cam.camera_pos[0],
            cam.camera_pos[1],
            cam.camera_pos[2],
            patch.y,
        ];
        params[10] = patch.tint;
        let [time, _, rain, _] = cam.weather;
        params[11] = [f32::from(u8::from(patch.wet)), time, rain, 0.];
        q.write_buffer(&self.ub, 0, bytemuck::cast_slice(&params));
        if self
            .group
            .as_ref()
            .is_none_or(|(a, b, _)| a != z || b != src)
        {
            let b = d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Cairn mirror bindings"),
                layout: &self.pipe.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.ub.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(z),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(src),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            self.group = Some((z.clone(), src.clone(), b));
        }
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Cairn planar mirror composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipe);
        pass.set_bind_group(0, &self.group.as_ref().unwrap().2, &[]);
        pass.draw(0..3, 0..1);
    }
}
