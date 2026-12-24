use super::*;
use crate::experimental_postfx::{PostFx, Settings};
use crate::mesh::Vertex;
use crate::{HeadlessGpu, OffscreenTarget};
use glam::Vec3;

#[test]
fn shader_and_uniform_layout() {
    crate::validate_wgsl_source(gpu::SHADER, "temporal.wgsl").unwrap();
    // Equal-depth motion requires invariant raster positions in both passes.
    let forward = crate::forward_source::source(false);
    for (source, name) in [(forward.as_str(), "vs_main"), (gpu::SHADER, "rigid_vs")] {
        let module = naga::front::wgsl::parse_str(source).unwrap();
        let entry = module.entry_points.iter().find(|e| e.name == name).unwrap();
        let result = entry.function.result.as_ref().unwrap();
        let naga::TypeInner::Struct { members, .. } = &module.types[result.ty].inner else {
            panic!("expected a vertex output structure");
        };
        assert!(members.iter().any(|m| matches!(
            m.binding,
            Some(naga::Binding::BuiltIn(naga::BuiltIn::Position {
                invariant: true
            }))
        )));
    }
    assert_eq!(std::mem::size_of::<Params>(), 320);
    assert_eq!(std::mem::offset_of!(Params, flags), 304);
}

#[test]
fn both_projection_modes_use_stable_motion_and_linear_previous_distance() {
    let viewport = Vec2::new(1920.0, 1080.0);
    let jitter = Vec2::new(0.25, -0.375);
    let point = Vec3::new(0.4, 0.2, -6.0);
    let view = Mat4::from_translation(Vec3::new(0.15, -0.3, 1.0));
    let old = Mat4::from_rotation_y(0.05);
    for projection in [
        Mat4::perspective_rh(1.1, 16.0 / 9.0, 0.1, 500.0),
        Mat4::orthographic_rh(-8.0, 8.0, -4.5, 4.5, 0.1, 500.0),
    ] {
        let params = Params::new(
            view,
            projection,
            Some(old.to_cols_array_2d()),
            viewport,
            jitter,
            [0.0; 4],
        );
        let raster = Mat4::from_cols_array_2d(&params.raster_vp).project_point3(point);
        let stable = raster
            - Vec3::new(
                2.0 * params.raster[2] / viewport.x,
                -2.0 * params.raster[3] / viewport.y,
                0.0,
            );
        assert!(stable.abs_diff_eq((projection * view).project_point3(point), 1e-6));
        let previous = Mat4::from_cols_array_2d(&params.previous_from_clip).project_point3(stable);
        assert!(previous.abs_diff_eq((projection * old).project_point3(point), 1e-5));
        let [a, b, c, d] = params.depth_terms;
        let distance = (previous.z * d - c) / (previous.z * b - a);
        assert!((distance + old.transform_point3(point).z).abs() < 0.001);
    }
}

#[test]
fn settings_keep_history_weights_finite_and_ordered() {
    let filter = filter_params(TaaConfig {
        base_blend: 0.9,
        max_blend: 0.1,
        velocity_scale: f32::NAN,
        variance_gamma: -0.5,
        ..Default::default()
    });
    assert_eq!(filter, [0.0, 0.9, 0.9, 0.125]);
    assert!(!invertible(Mat4::ZERO));
}

// PostFx bypass on an sRGB attachment lets us read back linear TAA results
// without a second AA filter or a second tone curve. Inputs are IEEE binary16.
const ONE: u16 = 0x3c00;
const HALF: u16 = 0x3800;
const EDGE: [u16; 5] = [0, ONE, 0, ONE, 0];
const SEED: [u16; 5] = [0, ONE, HALF, 0, 0];
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

struct Fixture {
    gpu: HeadlessGpu,
    taa: TemporalAa,
    post: PostFx,
}

impl Fixture {
    fn render(
        &mut self,
        gray: &[u16],
        view_offset: Vec3,
        z: f32,
        object: Option<(u64, f32)>,
    ) -> u8 {
        let device = &self.gpu.device;
        let queue = &self.gpu.queue;
        let width = gray.len() as u32;
        let output = OffscreenTarget::new(device, width, 1, FORMAT);
        let projection = Mat4::orthographic_rh(-2.5, 2.5, -0.5, 0.5, 0.0, 1.0);
        let view = Mat4::from_translation(view_offset);
        let frame = self.taa.begin(device, width, 1, view, projection).unwrap();
        let scene = frame.scene_view().texture();
        let pixels: Vec<_> = gray.iter().map(|&v| [v, v, v, HALF]).collect();
        queue.write_texture(
            scene.as_image_copy(),
            bytemuck::cast_slice(&pixels),
            wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(width * 8),
                ..Default::default()
            },
            scene.size(),
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("TAA fixture depth"),
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &output.depth.view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(z),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        }));
        let hdr = self.post.prepare(device, width, 1, Settings::BYPASS);
        if let Some((id, x)) = object {
            // A real indexed triangle covering the row at exactly the fixture depth.
            let vertices = [
                [-10.0, -10.0, -0.5],
                [20.0, -10.0, -0.5],
                [-10.0, 20.0, -0.5],
            ]
            .map(|position| Vertex {
                position,
                normal: [0.0, 0.0, 1.0],
            });
            let raw = InstanceRaw {
                model: Mat4::from_translation(Vec3::X * x).to_cols_array_2d(),
                color: [1.0; 4],
                pbr: [0.0; 4],
            };
            let vertex = gpu::upload(
                device,
                "triangle",
                bytemuck::cast_slice(&vertices),
                wgpu::BufferUsages::VERTEX,
            );
            let index = gpu::upload(
                device,
                "indices",
                bytemuck::cast_slice(&[0u16, 1, 2]),
                wgpu::BufferUsages::INDEX,
            );
            let instance = gpu::upload(
                device,
                "model",
                bytemuck::bytes_of(&raw),
                wgpu::BufferUsages::VERTEX,
            );
            let draw = MotionDraw {
                vertices: &vertex,
                indices: &index,
                format: wgpu::IndexFormat::Uint16,
                range: 0..3,
                instances: 0..1,
            };
            frame.resolve(
                &mut encoder,
                hdr,
                &output.depth.view,
                Some(RigidScene {
                    instance_buffer: &instance,
                    instances: &[raw],
                    ids: &[id],
                    draws: &[draw],
                }),
            );
        } else {
            frame.resolve(&mut encoder, hdr, &output.depth.view, None);
        }
        self.post.encode(&mut encoder, &output.view);
        queue.submit([encoder.finish()]);
        let bytes = output.readback_bytes(device, queue);
        let center = (width as usize / 2) * 4;
        assert!(bytes[center + 3].abs_diff(128) <= 1);
        bytes[center]
    }
}

#[test]
#[ignore = "requires a headless wgpu adapter"]
fn headless_temporal_aa() {
    let gpu = HeadlessGpu::new().unwrap();
    eprintln!("TAA adapter {}", gpu.adapter.get_info().name);
    let config = TaaConfig {
        base_blend: 0.25,
        max_blend: 0.25,
        variance_gamma: 3.0,
        ..Default::default()
    };
    let mut f = Fixture {
        taa: TemporalAa::new(&gpu.device, config),
        post: PostFx::new(&gpu.device, FORMAT),
        gpu,
    };
    let still = Vec3::ZERO;
    let first = f.render(&SEED, still, 0.5, None);
    let accumulated = f.render(&EDGE, still, 0.5, None);
    let disoccluded = f.render(&EDGE, still, 0.8, None);
    assert!(first.abs_diff(188) <= 1);
    assert!(accumulated.abs_diff(165) <= 1); // sRGB(0.5 * 0.75)
    assert_eq!(disoccluded, 0);

    f.taa.reset();
    f.render(&SEED, still, 0.5, None);
    let camera = f.render(&EDGE, Vec3::new(1.0, 0.0, 0.25), 0.25, None);
    assert!(camera.abs_diff(225) <= 1); // previously one pixel left, at depth 0.5
    f.taa.reset();
    f.render(&SEED, still, 0.5, Some((7, 0.0)));
    let rigid = f.render(&EDGE, still, 0.5, Some((7, 1.0)));
    assert!(rigid.abs_diff(225) <= 1);
    assert_eq!(f.render(&EDGE, still, 0.5, Some((9, 1.0))), 0); // new ID

    f.taa.reset();
    f.render(&SEED, still, 0.5, None);
    assert_eq!(f.render(&EDGE, Vec3::X * 4.0, 0.5, None), 0); // off screen
    f.taa.reset();
    f.render(&SEED, still, 0.5, None);
    assert_eq!(f.render(&[0; 5], still, 0.5, None), 0); // clip stale highlights
    f.render(&[ONE; 5], still, 0.5, None);
    assert_eq!(f.render(&[ONE, 0, ONE], still, 0.5, None), 0); // resize
    f.taa.reset();
    assert!(f.render(&[0, HALF, 0], still, 0.5, None).abs_diff(188) <= 1);
    assert!(
        f.taa
            .begin(&f.gpu.device, 0, 1, Mat4::IDENTITY, Mat4::IDENTITY)
            .is_none()
    );
    assert!(f.taa.history.previous_view.is_none());
    eprintln!(
        "sRGB first={first}, accumulated={accumulated}, uncovered={disoccluded}, camera={camera}, rigid={rigid}"
    );
    rasterized_silhouette(&mut f);
}

// Project an actual stationary triangle over a clear sky. Its right edge at
// x = -0.1 px crosses the center only on the third of the first four samples.
fn rasterized_silhouette(f: &mut Fixture) {
    let device = &f.gpu.device;
    let queue = &f.gpu.queue;
    let target = OffscreenTarget::new(device, 5, 3, FORMAT);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("TAA silhouette fixture"),
        source: wgpu::ShaderSource::Wgsl(
            r#"
            @group(0) @binding(0) var<uniform> vp: mat4x4f;
            @vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
                let xy = array(vec2f(-10,-10), vec2f(-0.1,-10), vec2f(-0.1,10));
                return vp * vec4f(xy[i], -0.25, 1.0);
            }
            @fragment fn fragment() -> @location(0) vec4f { return vec4f(1.0); }
        "#
            .into(),
        ),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("TAA silhouette fixture"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: &[Some(crate::experimental_postfx::SCENE_FORMAT.into())],
        }),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: crate::DepthTexture::FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        primitive: Default::default(),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let mut results = [0; 4];
    f.taa.reset();
    for result in &mut results {
        let projection = Mat4::orthographic_rh(-2.5, 2.5, -1.5, 1.5, 0.0, 1.0);
        let frame = f
            .taa
            .begin(device, 5, 3, Mat4::IDENTITY, projection)
            .unwrap();
        let mut camera: crate::CameraUniform = bytemuck::Zeroable::zeroed();
        frame.apply_camera(&mut camera);
        let vp = gpu::upload(
            device,
            "raster VP",
            bytemuck::bytes_of(&camera.view_proj),
            wgpu::BufferUsages::UNIFORM,
        );
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: vp.as_entire_binding(),
            }],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: frame.scene_view(),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &target.depth.view,
                stencil_ops: None,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
            }),
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        let hdr = f.post.prepare(device, 5, 3, Settings::BYPASS);
        frame.resolve(&mut encoder, hdr, &target.depth.view, None);
        f.post.encode(&mut encoder, &target.view);
        queue.submit([encoder.finish()]);
        *result = target.readback_bytes(device, queue)[7 * 4];
    }
    eprintln!("silhouette {results:?}");
    assert_eq!(results[..2], [0, 0]);
    assert!(results[2].abs_diff(137) <= 1); // sRGB(0.25), not binary white
    assert!(results[3].abs_diff(120) <= 1); // sRGB(0.25 * 0.75)
}
