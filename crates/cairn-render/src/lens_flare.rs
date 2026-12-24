//! Opt-in directional lens flare using scene depth and pre-bloom HDR radiance.
//! The visibility pass costs one pixel and five or thirteen paired samples;
//! the optical pass adds finite, bounded scene-linear color before tone mapping.
use crate::{CameraUniform, DepthTexture, experimental_postfx::SCENE_FORMAT};
use cairn_scene::FlyCamera;
use glam::{Mat4, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use wgpu::util::DeviceExt;

const SHADER: &str = include_str!("lens_flare.wgsl");
const UNIFORM_BYTES: u64 = size_of::<Frame>() as u64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quality {
    Low,
    #[default]
    High,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// Linear optical strength; zero disables all work. Clamped to [0, 2].
    pub intensity: f32,
    pub quality: Quality,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            intensity: 0.6,
            quality: Quality::High,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Frame {
    screen: [f32; 4],
    source: [f32; 4],
    color: [f32; 4],
}

fn smoothstep(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn project_direction(vp: Mat4, direction: Vec3) -> Option<Vec2> {
    // At infinity translation cancels, including a moved camera.
    let clip = vp * direction.extend(0.0);
    if !clip.is_finite() || clip.w <= 1e-5 {
        return None;
    }
    let ndc = clip.truncate().truncate() / clip.w;
    let uv = Vec2::new(0.5 + ndc.x * 0.5, 0.5 - ndc.y * 0.5);
    uv.is_finite().then_some(uv)
}

impl Frame {
    /// Plan only for a valid perspective view and visible above-horizon sun.
    /// The stable projection locates optical ghosts; depth uses the actual
    /// (possibly TAA-jittered) raster projection.
    pub fn plan(
        camera: &FlyCamera,
        cam: &CameraUniform,
        size: [u32; 2],
        settings: Settings,
    ) -> Option<Self> {
        if camera.is_2d
            || size.contains(&0)
            || !settings.intensity.is_finite()
            || settings.intensity <= 0.0
            || !camera.fov_y_radians.is_finite()
            || !(0.05..3.0).contains(&camera.fov_y_radians)
        {
            return None;
        }
        let to_sun =
            -Vec3::from_array([cam.sun_dir[0], cam.sun_dir[1], cam.sun_dir[2]]).normalize_or_zero();
        let rgb = Vec3::from_array([cam.sun_color[0], cam.sun_color[1], cam.sun_color[2]]);
        if !rgb.is_finite() || !to_sun.is_finite() || to_sun.y <= 0.0 {
            return None;
        }
        let rgb = rgb.clamp(Vec3::ZERO, Vec3::splat(4.0));
        let peak = rgb.max_element();
        if peak <= 1e-5 {
            return None;
        }
        let aspect = size[0] as f32 / size[1] as f32;
        let stable = project_direction(camera.view_projection_matrix(aspect), to_sun)?;
        let jittered = project_direction(Mat4::from_cols_array_2d(&cam.view_proj), to_sun)?;
        let edge = stable.min(Vec2::ONE - stable).min_element();
        let strength = settings.intensity.min(2.0)
            * peak
            * smoothstep(0.0, 0.05, edge)
            * smoothstep(0.0, 0.08, to_sun.y);
        if strength <= 0.0 {
            return None;
        }
        // Match the solar disk radius in the atmosphere shader. Projection
        // expands the disk off-axis; cap the footprint to keep tiny views safe.
        let radius = (size[1] as f32 * 0.5 * 0.00465
            / ((camera.fov_y_radians * 0.5).tan() * to_sun.dot(camera.forward()).max(0.2)))
        .clamp(0.8, 24.0);
        Some(Self {
            screen: [stable.x, stable.y, aspect, strength],
            source: [
                jittered.x,
                jittered.y,
                radius,
                if settings.quality == Quality::High {
                    1.0
                } else {
                    0.0
                },
            ],
            color: (rgb / peak).extend(0.0).to_array(),
        })
    }
}

/// Lazy optional fixed-format pass. Resources never depend on viewport size.
pub struct LensFlarePass {
    measure: wgpu::RenderPipeline,
    optical: wgpu::RenderPipeline,
    mask: wgpu::TextureView,
}
pub struct Prepared {
    measure_group: wgpu::BindGroup,
    optical_group: wgpu::BindGroup,
}
fn supported(l: &wgpu::Limits) -> bool {
    l.max_bind_groups >= 1
        && l.max_bindings_per_bind_group >= 4
        && l.max_sampled_textures_per_shader_stage >= 2
        && l.max_uniform_buffers_per_shader_stage >= 1
        && l.max_uniform_buffer_binding_size >= UNIFORM_BYTES
        && l.max_buffer_size >= UNIFORM_BYTES
        && l.max_color_attachments >= 1
        && l.max_color_attachment_bytes_per_sample >= 8
}
impl LensFlarePass {
    pub fn new(device: &wgpu::Device) -> Option<Self> {
        if !supported(&device.limits()) {
            return None;
        }
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn directional lens optics"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let mask = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Cairn 1px lens visibility"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: SCENE_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let build = |name, vs, fs, add: bool| {
            let blend = add.then_some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::REPLACE,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(name),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: SCENE_FORMAT,
                        blend,
                        write_mask: if add {
                            wgpu::ColorWrites::COLOR
                        } else {
                            wgpu::ColorWrites::ALL
                        },
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let measure = build("Cairn lens visibility", "fullscreen", "measure", false);
        let optical = build("Cairn HDR lens flare", "optical_vertex", "optical", true);
        Some(Self {
            measure,
            optical,
            mask,
        })
    }

    /// Read the actual stored depth and scene-linear color, before bloom or
    /// lens optics. Return None for unsupported, mismatched views.
    pub fn measure(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        hdr: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        frame: Frame,
    ) -> Option<Prepared> {
        let c = hdr.texture();
        let z = depth.texture();
        if c.size() != z.size()
            || c.sample_count() != 1
            || z.sample_count() != 1
            || c.format() != SCENE_FORMAT
            || z.format() != DepthTexture::FORMAT
            || c.dimension() != wgpu::TextureDimension::D2
            || z.dimension() != wgpu::TextureDimension::D2
            || c.size().depth_or_array_layers != 1
            || !c.usage().contains(
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            )
            || !z.usage().contains(wgpu::TextureUsages::TEXTURE_BINDING)
        {
            return None;
        }
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Cairn lens view"),
            contents: bytemuck::bytes_of(&frame),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cairn lens source"),
            layout: &self.measure.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(hdr),
                },
            ],
        });
        let optical_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cairn lens optics"),
            layout: &self.optical.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&self.mask),
                },
            ],
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Cairn lens visibility"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.mask,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.measure);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        Some(Prepared {
            measure_group: group,
            optical_group,
        })
    }

    /// Blend the optical response into the same HDR view, after bloom and
    /// exposure metering and before the filmic resolve. No alpha write.
    pub fn composite(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        hdr: &wgpu::TextureView,
        frame: Prepared,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Cairn HDR lens flare"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: hdr,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.optical);
        pass.set_bind_group(0, &frame.optical_group, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        // Keep both bind groups alive through command recording.
        drop(frame.measure_group);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cairn_scene::Scene;

    #[test]
    fn lens_shader_validates() {
        crate::validate_wgsl_source(SHADER, "lens_flare").unwrap();
    }
    #[test]
    fn controls_project_visible_sun_and_reject_invalid_views() {
        let mut camera = FlyCamera {
            pitch: 0.2,
            ..Default::default()
        };
        let mut scene = Scene::default_demo();
        scene.sun_direction = -camera.forward();
        let settings = Settings::default();
        let plan = |c: &FlyCamera, s: &Scene, settings| {
            Frame::plan(
                c,
                &CameraUniform::from_camera_and_scene(c, s, 2.0),
                [200, 100],
                settings,
            )
        };
        let f = plan(&camera, &scene, settings).unwrap();
        assert!((f.screen[0] - 0.5).abs() < 1e-5 && (f.screen[1] - 0.5).abs() < 1e-5);
        camera.position = Vec3::new(100., 30., -40.);
        let moved = plan(&camera, &scene, settings).unwrap();
        assert!(
            (f.screen[0] - moved.screen[0]).abs() < 1e-5
                && (f.screen[1] - moved.screen[1]).abs() < 1e-5
        );
        assert!(
            plan(
                &camera,
                &scene,
                Settings {
                    intensity: 0.,
                    ..settings
                }
            )
            .is_none()
        );
        assert!(
            plan(
                &camera,
                &scene,
                Settings {
                    intensity: f32::NAN,
                    ..settings
                }
            )
            .is_none()
        );
        camera.is_2d = true;
        assert!(plan(&camera, &scene, settings).is_none());
        camera.is_2d = false;
        scene.sun_color = [0.; 3];
        assert!(plan(&camera, &scene, settings).is_none());
        scene.sun_color = [1.; 3];
        scene.sun_direction = camera.forward();
        assert!(plan(&camera, &scene, settings).is_none());
        scene.sun_direction = -Vec3::new(0., 0.1, 1.).normalize();
        assert!(plan(&camera, &scene, settings).is_none());
    }
}

#[cfg(test)]
#[path = "lens_flare_gpu_test.rs"]
mod gpu_test;
