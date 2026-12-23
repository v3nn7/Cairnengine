//! Tiny rasterized fixtures exercise the real depth buffer and post-FX input.
use super::*;
use crate::{
    HeadlessGpu, OffscreenTarget,
    experimental_postfx::{PostFx, Settings},
    ssr::{self, SsrHit},
};
use glam::{Mat4, Vec3};

#[path = "preview.rs"]
mod preview;

const TEST_SHADER: &str = r#"
@group(0) @binding(0) var<uniform> vp: mat4x4<f32>;
struct Vertex {
    @builtin(position) clip: vec4f,
    @location(0) normal: vec4f,
    @location(1) color: vec4f,
    @location(2) env: vec4f,
    @location(3) gain: vec4f,
}
@vertex fn vs(@location(0) p: vec4f, @location(1) n: vec4f, @location(2) color: vec4f,
              @location(3) env: vec4f, @location(4) gain: vec4f) -> Vertex {
    return Vertex(vp * p, n, color, env, gain);
}
@fragment fn fs(v: Vertex) -> SsrSurface {
    return ssr_surface(v.color, v.normal.xyz, v.normal.w, v.env.rgb, v.gain.rgb);
}
@fragment fn sky(v: Vertex) -> @location(0) vec4f { return v.color; }
"#;
type Vertex = [[f32; 4]; 5];

fn quad(vertices: &mut Vec<Vertex>, corners: [Vec3; 4], material: [[f32; 4]; 4]) {
    let [n, color, env, gain] = material;
    for i in [0, 1, 2, 0, 2, 3] {
        vertices.push([corners[i].extend(1.0).to_array(), n, color, env, gain]);
    }
}

struct Fixture {
    gpu: HeadlessGpu,
    output: OffscreenTarget,
    post: PostFx,
    ssr: ScreenReflectPass,
    opaque: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
    camera: wgpu::Buffer,
}

impl Fixture {
    fn new(width: u32, height: u32) -> Self {
        let gpu = HeadlessGpu::new().unwrap();
        let d = &gpu.device;
        assert!(ScreenReflectPass::supported(d));
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("SSR test geometry"),
            source: wgpu::ShaderSource::Wgsl(format!("{FORWARD_WGSL}\n{TEST_SHADER}").into()),
        });
        let pipeline = |sky| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("SSR fixture"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4
                    ],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(if sky { "sky" } else { "fs" }),
                compilation_options: Default::default(),
                targets: &color_targets(sky),
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DepthTexture::FORMAT,
                depth_write_enabled: Some(!sky),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        })
        };
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        Self {
            output: OffscreenTarget::new(d, width, height, format),
            post: PostFx::new(d, format),
            ssr: ScreenReflectPass::new(d),
            opaque: pipeline(false),
            sky: pipeline(true),
            camera: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("SSR test camera"),
                size: 208,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            gpu,
        }
    }

    fn draw(
        &mut self,
        vp: Mat4,
        eye: Vec3,
        vertices: &[Vertex],
        settings: SsrSettings,
        fx: Settings,
        sky: bool,
    ) -> Vec<u8> {
        let (device, queue) = (&self.gpu.device, &self.gpu.queue);
        let mut camera = [[0.0f32; 4]; 13];
        camera[..4].copy_from_slice(&vp.to_cols_array_2d());
        camera[4..8].copy_from_slice(&vp.inverse().to_cols_array_2d());
        camera[12] = eye.extend(1.0).to_array();
        queue.write_buffer(&self.camera, 0, bytemuck::cast_slice(&camera));
        let vbo = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("SSR test vertices"),
            usage: wgpu::BufferUsages::VERTEX,
            contents: bytemuck::cast_slice(vertices),
        });
        let pipeline = if sky { &self.sky } else { &self.opaque };
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: self.camera.as_entire_binding(),
            }],
        });
        let out = &self.output;
        let hdr = self.post.prepare(device, out.width, out.height, fx);
        let frame = self
            .ssr
            .prepare(device, &self.camera, &out.depth.view, hdr, &settings)
            .unwrap();
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &frame.color_attachments(wgpu::Color::BLACK),
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &out.depth.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.set_vertex_buffer(0, vbo.slice(..));
            pass.draw(0..vertices.len() as u32, 0..1);
        }
        frame.encode(&mut encoder);
        self.post.encode(&mut encoder, &out.view);
        queue.submit([encoder.finish()]);
        out.readback_bytes(device, queue)
    }
}

#[test]
#[ignore = "requires a headless wgpu adapter"]
fn thickness_edge_and_fallback() {
    let mut fixture = Fixture::new(65, 65);
    let perspective = Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 1.0, 0.1, 50.0);
    let ortho = Mat4::orthographic_rh(-3.0, 3.0, -3.0, 3.0, 0.1, 50.0);
    let s = SsrSettings {
        max_distance: 12.0,
        stride: 0.3,
        stride_growth: 1.0,
        jitter: 0.0,
        depth_bias: 0.0,
        edge_fade_margin: 0.12,
        binary_search_steps: 0,
        thickness: 0.2,
        ..Default::default()
    };
    let n = Vec3::new(3.0f32.sqrt() * 0.5, 0.0, 0.5);
    let mut center = |vp: Mat4, wall: f32, normal: f32, settings: SsrSettings, sky: bool| {
        let mut vertices = vec![];
        let plane = |z: f32, w: f32| {
            [
                Vec3::new(-w, -w, -z),
                Vec3::new(w, -w, -z),
                Vec3::new(w, w, -z),
                Vec3::new(-w, w, -z),
            ]
        };
        quad(
            &mut vertices,
            plane(2.0, 0.04),
            [
                n.extend(0.1).to_array(),
                [0.25, 0.25, 0.5, 0.5],
                [0.5; 4],
                [0.5, 0.25, 0.0, 0.0],
            ],
        );
        if !sky {
            quad(
                &mut vertices,
                plane(wall, 10.0),
                [
                    [0.0, 0.0, normal, 1.0],
                    [1.5, 0.0, 0.0, 1.0],
                    [0.0; 4],
                    [0.0; 4],
                ],
            );
        }
        let rgba = fixture.draw(vp, Vec3::ZERO, &vertices, settings, Settings::BYPASS, sky);
        let offset = (32 * 65 + 32) * 4;
        <[u8; 4]>::try_from(&rgba[offset..offset + 4]).unwrap()
    };
    let check = |rgba: [u8; 4], confidence: f32| {
        // The old radiance is 0.5. Only R and G have nonzero specular response.
        let linear = [0.25 + 0.5 * confidence, 0.25 - 0.125 * confidence, 0.5];
        let srgb = linear.map(|x| ((1.055 * x.powf(1.0 / 2.4) - 0.055) * 255.0).round() as u8);
        assert!(
            rgba[..3].iter().zip(srgb).all(|(a, b)| a.abs_diff(b) <= 2),
            "actual {rgba:?}, expected {srgb:?}"
        );
        assert!(rgba[3].abs_diff(128) <= 1);
    };
    for vp in [perspective, ortho] {
        // The exact intersection is at t=2. Coarse step 7 overshoots by 0.05 in view depth.
        let thin = SsrSettings {
            thickness: 0.03,
            ..s
        };
        check(center(vp, 3.0, 1.0, s, false), 1.0);
        check(center(vp, 3.0, 1.0, thin, false), 0.0);
        let refined = SsrSettings {
            binary_search_steps: 8,
            ..thin
        };
        check(center(vp, 3.0, 1.0, refined, false), 1.0);
        // Hit distance 0.2 is shorter than the very first 0.3 stride.
        check(center(vp, 2.1, 1.0, refined, false), 1.0);
        check(
            center(
                vp,
                3.0,
                1.0,
                SsrSettings {
                    roughness_fade_start: 0.0,
                    max_roughness: 0.08,
                    ..refined
                },
                false,
            ),
            0.0,
        );
        check(
            center(
                vp,
                3.0,
                1.0,
                SsrSettings {
                    intensity: 0.5,
                    ..refined
                },
                false,
            ),
            0.5,
        );
        check(center(vp, 3.0, -1.0, refined, false), 0.0);
        check(center(vp, 6.0, 1.0, refined, false), 0.0);
        check(center(vp, 3.0, 1.0, refined, true), 0.0);
        check(
            center(vp, 3.0, 1.0, SsrSettings { max_steps: 2, ..s }, false),
            0.0,
        );
    }

    let refined = SsrSettings {
        binary_search_steps: 10,
        ..s
    };
    let r = ssr::compute_reflect_dir(Vec3::Z, n);
    let hit = SsrHit {
        uv: glam::Vec2::new(0.5 + r.x * 0.5, 0.5),
        hit_distance: 4.0,
        depth_delta: 0.0,
        normal: n,
        view_dir: Vec3::Z,
        reflect_dir: r,
        roughness: 0.1,
        hit_backface: false,
    };
    let confidence = ssr::compute_confidence(&refined, &hit).total;
    assert!((0.4..0.7).contains(&confidence));
    check(center(perspective, 4.0, 1.0, refined, false), confidence);
}
