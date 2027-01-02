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

/// Captures of one scene. Each costs six views of all static objects once.
const MAX_PROBES: usize = 8;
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
        if marker && probes.len() < MAX_PROBES {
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
    pub depth: wgpu::TextureView,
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
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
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
    pub queue: &'a wgpu::Queue,
    pub forest: Option<&'a crate::forest::Forest>,
    pub layout: &'a wgpu::BindGroupLayout,
    pub sky: &'a wgpu::RenderPipeline,
    pub native_sky: bool,
    pub mesh: &'a wgpu::RenderPipeline,
    pub world: &'a wgpu::BindGroup,
    pub contact: &'a wgpu::BindGroup,
    pub instance_buffer: &'a wgpu::Buffer,
    pub main: &'a CameraUniform,
}
// Reserve five percent per edge for perturbed river rays. Keep the
// existing target size and depth mapping. Shared mirrors and authored
// water use the original projection without a guard band.
fn river_projection(vp: Mat4) -> Mat4 {
    Mat4::from_scale(Vec3::new(0.90, 0.90, 1.)) * vp
}

/// Bound the projected water slab over the full width and depth interval.
/// The depth-aware shader clamps the perturbed lookup to these rows.
/// The fallback lookup stays in the slab by offsetting only XZ.
fn river_rows(vp: Mat4, level: f32, height: u32) -> std::ops::Range<u32> {
    let inv = vp.as_dmat4().inverse();
    let (mut bottom, mut top) = (-1_f64, 1_f64);
    let half = 0.5;
    for plane in [
        inv.row(1) - inv.row(3) * (level as f64 - half),
        inv.row(3) * (level as f64 + half) - inv.row(1),
    ] {
        if !plane.is_finite() {
            return 0..height;
        }
        // For some x in [-1,1], z in [0,1], dot(plane, (x,y,z,1))
        // must be non-negative. Maximize its x,z terms independently.
        let margin = plane.x.abs() + plane.z.max(0.) + plane.w;
        if plane.y < -1e-10 {
            top = top.min(-margin / plane.y);
        } else if plane.y > 1e-10 {
            bottom = bottom.max(-margin / plane.y);
        }
    }
    if bottom >= top {
        return 0..height;
    }
    // Protect both sides of the bilinear footprint and quad derivatives.
    let row = |y: f64| (0.5 - 0.5 * y) * height as f64;
    let first = (row(top).floor() as u32).saturating_sub(3);
    let end = (row(bottom).ceil() as u32).saturating_add(3).min(height);
    first..end
}

impl View<'_> {
    #[allow(clippy::too_many_arguments)]
    fn record(
        &self,
        encoder: &mut crate::next_47_gpu_timestamps::ProfiledFrame<'_>,
        [color, depth]: [&wgpu::TextureView; 2],
        vp: Mat4,
        eye: Vec3,
        plane: f32,
        draws: &[MirroredDraw],
        rows: std::ops::Range<u32>,
    ) {
        let mut c = *self.main;
        c.view_proj = vp.to_cols_array_2d();
        c.inv_view_proj = vp.inverse().to_cols_array_2d();
        c.camera_pos = [eye.x, eye.y, eye.z, plane];
        // Contacts come from the main camera. Do not imprint them on secondary views.
        c.ambient_color[3] = 0.;
        c.sun_color[3] = 1.; // main-view direct contact visibility is invalid in auxiliary views
        c.debug_flags[0] = 0.;
        // Additional light masks belong to the main camera's frustum.
        c.debug_flags[1] = c.debug_flags[1].min(4.);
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
        let descriptor = wgpu::RenderPassDescriptor {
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
                    store: if plane > -1.0e19 && self.forest.is_some() {
                        wgpu::StoreOp::Store
                    } else {
                        wgpu::StoreOp::Discard
                    },
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        };
        // One timing per planar pass. A probe bake can have hundreds of faces
        // and must not consume the main frame's timestamp query budget.
        let (mut measured, mut probe);
        let p: &mut wgpu::RenderPass<'_> = if plane > -1.0e19 {
            measured = encoder.begin_render_pass(&descriptor);
            &mut measured
        } else {
            probe = encoder.encoder().begin_render_pass(&descriptor);
            &mut probe
        };
        let extent = color.texture().size();
        p.set_scissor_rect(0, rows.start, extent.width, rows.end - rows.start);
        let sky_last = self.native_sky && plane > -1.0e19 && self.forest.is_some();
        if !sky_last {
            p.set_pipeline(self.sky);
            p.set_bind_group(0, &group, &[]);
            p.draw(0..3, 0..1);
        }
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
        if plane > -1.0e19
            && let Some(forest) = self.forest
        {
            // Tighten the CPU frustum as well. Keep the actual projection
            // and texture coordinates unchanged in the shader.
            let low = 1. - 2. * rows.end as f32 / extent.height as f32;
            let high = 1. - 2. * rows.start as f32 / extent.height as f32;
            let mut crop = Mat4::IDENTITY;
            crop.y_axis.y = 2. / (high - low);
            crop.w_axis.y = -(high + low) / (high - low);
            forest.reflect(self.queue, p, &c, self.world, crop * vp);
        }
        if sky_last {
            p.set_pipeline(self.sky);
            p.set_bind_group(0, &group, &[]);
            p.draw(0..3, 0..1);
        }
    }
    pub fn bake(
        &self,
        encoder: &mut crate::next_47_gpu_timestamps::ProfiledFrame<'_>,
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
                0..128,
            );
        }
        rp::ProbeAtlas::bake(self.device, encoder.encoder(), set, &c)
            .map_err(|e| log::warn!("Probe capture fallback: {e}"))
            .ok()
    }
    pub fn planar(
        &self,
        encoder: &mut crate::next_47_gpu_timestamps::ProfiledFrame<'_>,
        surface: &Surface,
        height: f32,
        draws: &[MirroredDraw],
        generated_river: bool,
    ) -> (Mat4, std::ops::Range<u32>) {
        let m = Mat4::from_translation(Vec3::Y * (2. * height))
            * Mat4::from_scale(Vec3::new(1., -1., 1.));
        let vp = Mat4::from_cols_array_2d(&self.main.view_proj) * m;
        let eye = m.transform_point3(Vec3::from_slice(&self.main.camera_pos));
        let vp = if generated_river {
            river_projection(vp)
        } else {
            vp
        };
        let rows = if generated_river {
            river_rows(vp, height, surface.size.1)
        } else {
            0..surface.size.1
        };
        self.record(
            encoder,
            [&surface.color, &surface.depth],
            vp,
            eye,
            height - 0.015,
            draws,
            rows.clone(),
        );
        (vp, rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn river_guard_band_keeps_depth_and_five_percent_margin() {
        let vp = Mat4::perspective_rh(1.05, 1.78, 0.05, 500.);
        for x in [-1., 1.] {
            for y in [-1., 1.] {
                let p = vp.inverse() * glam::Vec4::new(x, y, 0.75, 1.);
                let normal = vp * p;
                let padded = river_projection(vp) * p;
                assert_eq!(normal.z, padded.z);
                assert_eq!(normal.w, padded.w);
                assert!((padded.x / padded.w - x * 0.9).abs() < 1e-5);
                assert!((padded.y / padded.w - y * 0.9).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn reflected_rows_include_displaced_water_and_bilinear_neighbours() {
        let level = cairn_scene::forest::RIVER_LEVEL;
        let mirror = Mat4::from_translation(Vec3::Y * (2. * level))
            * Mat4::from_scale(Vec3::new(1., -1., 1.));
        let (surface, _) = crate::experimental_water::authored_patch(level, [52., 0.], [54., 326.]);
        let amplitude = surface
            .waves
            .iter()
            .map(|w| w.amplitude.abs() * 0.26)
            .sum::<f32>();
        assert!(amplitude < 0.5);
        let mut visible = 0;
        for dy in [-3., -0.02, 0.1, 1.65, 5.2, 45.] {
            for pitch in [-1.4_f32, -0.1, 0.0, 0.43] {
                for roll in [0., 0.27] {
                    let eye = Vec3::new(52., level + dy, 36.);
                    let dir = Vec3::new(0., pitch.sin(), -pitch.cos());
                    let vp = Mat4::perspective_rh(1.05, 1.78, 0.05, 500.)
                        * Mat4::from_rotation_z(roll)
                        * Mat4::look_to_rh(eye, dir, Vec3::Y)
                        * mirror;
                    let vp = river_projection(vp);
                    let rows = river_rows(vp, level, 432);
                    assert!(rows.start < rows.end && rows.end <= 432);
                    if dy == 5.2 && pitch == 0. && roll == 0. {
                        assert!(rows.len() < 230);
                    }
                    for x in (22..=82).step_by(2) {
                        for z in (-165..=165).step_by(2) {
                            for y in [-0.5, -amplitude, 0., amplitude, 0.5] {
                                let clip = vp * glam::vec4(x as f32, level + y, z as f32, 1.);
                                if clip.w <= 0.
                                    || clip.z < 0.
                                    || clip.z > clip.w
                                    || clip.x.abs() > clip.w
                                    || clip.y.abs() > clip.w
                                {
                                    continue;
                                }
                                let texel = (0.5 - 0.5 * clip.y / clip.w) * 432. - 0.5;
                                for tap in [texel.floor(), texel.ceil()] {
                                    assert!(rows.contains(&(tap.clamp(0., 431.) as u32)));
                                }
                                visible += 1;
                            }
                        }
                    }
                }
            }
        }
        assert!(visible > 10_000);
    }

    #[test]
    fn degenerate_reflection_uses_full_target() {
        assert_eq!(river_rows(Mat4::ZERO, 0., 99), 0..99);
    }
}
