//! Secondary HDR cameras: box-projected static reflection captures and a clipped
//! planar camera for authored water. These render actual scene meshes, never a
//! copy of the main camera image. Static probes exclude animated/non-static draws.
use crate::{
    CameraUniform, DepthTexture, next_52_reflection_probes as rp, probes::ReflectionProbe,
};
use cairn_scene::Scene;
use glam::{Mat4, Vec3};
use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};
use wgpu::util::DeviceExt;

const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
fn tex(
    device: &wgpu::Device,
    w: u32,
    h: u32,
    layers: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Cairn secondary camera"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}
pub(crate) fn dummy(device: &wgpu::Device) -> Option<rp::ProbeAtlas> {
    if device.limits().max_texture_array_layers < 6
        || device.limits().max_sampled_textures_per_shader_stage < 8
    {
        return None;
    }
    let set = rp::ProbeSet::new(&[ReflectionProbe::new(Vec3::ZERO, 1.).with_intensity(0.)]).ok()?;
    let t = tex(device, 1, 1, 6, HDR, wgpu::TextureUsages::TEXTURE_BINDING);
    rp::ProbeAtlas::from_prefiltered(device, &set, &t).ok()
}
pub(crate) struct Authored {
    pub set: rp::ProbeSet,
    pub revision: u64,
    pub static_ids: BTreeSet<u64>,
}
pub(crate) fn authored(scene: &Scene, epoch: u64) -> Option<Authored> {
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    epoch.hash(&mut hash);
    for a in [
        scene.sun_direction.to_array(),
        scene.sun_color,
        scene.sky_color,
        scene.ambient_color,
    ] {
        a.map(f32::to_bits).hash(&mut hash);
    }
    let mut probes = Vec::new();
    let mut static_ids = BTreeSet::new();
    for e in &scene.entities {
        if !scene.is_effectively_visible(e.id) {
            continue;
        }
        let marker = e.tag.eq_ignore_ascii_case("ReflectionProbe") && !e.has_mesh_renderer;
        if !marker
            && !((e.is_static
                && e.has_mesh_renderer
                && !e.tag.eq_ignore_ascii_case("Skinned")
                && !e.tag.eq_ignore_ascii_case("water"))
                || e.light.is_some())
        {
            continue;
        }
        let wm = scene.world_matrix(e.id);
        e.id.hash(&mut hash);
        wm.to_cols_array().map(f32::to_bits).hash(&mut hash);
        if marker && probes.len() < 2 {
            let center = wm.w_axis.truncate();
            let half = 0.5
                * (wm.x_axis.truncate().abs()
                    + wm.y_axis.truncate().abs()
                    + wm.z_axis.truncate().abs());
            if !half.is_finite() || half.min_element() < 0.1 {
                continue;
            }
            probes.push(
                ReflectionProbe::new(center, half.length() + 0.1)
                    .with_box_bounds(center - half, center + half)
                    .with_blend_distance((half.min_element() * 0.16).clamp(0.1, 2.0))
                    .with_mip_count(8),
            );
        } else if e.is_static && e.has_mesh_renderer && !e.tag.eq_ignore_ascii_case("Skinned") {
            static_ids.insert(e.id);
            e.mesh_path.hash(&mut hash);
            e.color.map(f32::to_bits).hash(&mut hash);
            e.metallic.to_bits().hash(&mut hash);
            e.roughness.to_bits().hash(&mut hash);
        }
        if let Some(light) = &e.light {
            light.color.map(f32::to_bits).hash(&mut hash);
            light.range.to_bits().hash(&mut hash);
            light.intensity.to_bits().hash(&mut hash);
        }
    }
    if probes.is_empty() {
        return None;
    }
    Some(Authored {
        set: rp::ProbeSet::new(&probes).ok()?,
        revision: hash.finish(),
        static_ids,
    })
}
pub(crate) struct Surface {
    pub color: wgpu::TextureView,
    depth: wgpu::TextureView,
    pub size: (u32, u32),
}
impl Surface {
    pub fn new(device: &wgpu::Device, w: u32, h: u32) -> Self {
        let color = tex(
            device,
            w,
            h,
            1,
            HDR,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let depth = tex(
            device,
            w,
            h,
            1,
            DepthTexture::FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        Self {
            color: color.create_view(&Default::default()),
            depth: depth.create_view(&Default::default()),
            size: (w, h),
        }
    }
}
pub(crate) struct MirroredDraw<'a> {
    pub vertices: &'a wgpu::Buffer,
    pub uv: &'a wgpu::Buffer,
    pub indices: &'a wgpu::Buffer,
    pub format: wgpu::IndexFormat,
    pub range: std::ops::Range<u32>,
    pub instances: std::ops::Range<u32>,
    pub material: &'a wgpu::BindGroup,
}
pub(crate) struct View<'a> {
    pub device: &'a wgpu::Device,
    pub layout: &'a wgpu::BindGroupLayout,
    pub sky: &'a wgpu::RenderPipeline,
    pub mesh: &'a wgpu::RenderPipeline,
    pub world: &'a wgpu::BindGroup,
    pub contact: &'a wgpu::BindGroup,
    pub instance_buffer: &'a wgpu::Buffer,
    pub main: &'a CameraUniform,
}
impl View<'_> {
    fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        [color, depth]: [&wgpu::TextureView; 2],
        vp: Mat4,
        eye: Vec3,
        plane: f32,
        draws: &[MirroredDraw],
    ) {
        let mut c = *self.main;
        c.view_proj = vp.to_cols_array_2d();
        c.inv_view_proj = vp.inverse().to_cols_array_2d();
        c.camera_pos = [eye.x, eye.y, eye.z, plane];
        // Contacts come from the main camera. Do not imprint them on secondary views.
        c.ambient_color[3] = 0.;
        c.sun_color[3] = 1.; // main-view direct contact visibility is invalid in auxiliary views
        c.debug_flags[0] = 0.;
        c.debug_flags[2] = 0.;
        c.debug_flags[3] = 0.;
        let cam = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Cairn auxiliary camera"),
                contents: bytemuck::bytes_of(&c),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cairn auxiliary camera"),
            layout: self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: cam.as_entire_binding(),
            }],
        });
        let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Cairn reflected geometry"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        p.set_pipeline(self.sky);
        p.set_bind_group(0, &group, &[]);
        p.draw(0..3, 0..1);
        p.set_pipeline(self.mesh);
        p.set_bind_group(0, &group, &[]);
        p.set_bind_group(1, self.world, &[]);
        p.set_bind_group(3, self.contact, &[]);
        p.set_vertex_buffer(1, self.instance_buffer.slice(..));
        for d in draws {
            p.set_bind_group(2, d.material, &[]);
            p.set_vertex_buffer(0, d.vertices.slice(..));
            p.set_vertex_buffer(2, d.uv.slice(..));
            p.set_index_buffer(d.indices.slice(..), d.format);
            p.draw_indexed(d.range.clone(), 0, d.instances.clone());
        }
    }
    pub fn bake(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        set: &rp::ProbeSet,
        draws: &[MirroredDraw],
    ) -> Option<rp::ProbeAtlas> {
        let c = tex(
            self.device,
            128,
            128,
            6 * set.len() as u32,
            HDR,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let depth = tex(
            self.device,
            128,
            128,
            1,
            DepthTexture::FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        )
        .create_view(&Default::default());
        for f in set.capture_faces(0.08, 300.).ok()? {
            let color = c.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: f.layer,
                array_layer_count: Some(1),
                ..Default::default()
            });
            self.record(
                encoder,
                [&color, &depth],
                f.view_proj,
                f.eye,
                -1.0e20,
                draws,
            );
        }
        rp::ProbeAtlas::bake(self.device, encoder, set, &c)
            .map_err(|e| log::warn!("Probe capture fallback: {e}"))
            .ok()
    }
    pub fn planar(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        surface: &Surface,
        height: f32,
        draws: &[MirroredDraw],
    ) -> Mat4 {
        let m = Mat4::from_translation(Vec3::Y * (2. * height))
            * Mat4::from_scale(Vec3::new(1., -1., 1.));
        let vp = Mat4::from_cols_array_2d(&self.main.view_proj) * m;
        let eye = m.transform_point3(Vec3::from_slice(&self.main.camera_pos));
        self.record(
            encoder,
            [&surface.color, &surface.depth],
            vp,
            eye,
            height - 0.015,
            draws,
        );
        vp
    }
}
