//! Optional offscreen before/after fixture. The only difference between the
//! two readbacks is enabling VolumePass after opaque depth and before PostFx.
use super::*;
use wgpu::util::DeviceExt;

#[test]
#[ignore = "needs a wgpu adapter"]
fn gallery() {
    const W: u32 = 960;
    const H: u32 = 540;
    let (device, queue) = device();
    let eye = Vec3::new(0.0, 2.1, 8.0);
    let mut camera = view(eye, eye + Vec3::NEG_Z, W as f32 / H as f32);
    camera.debug_flags[1] = 3.0;
    camera.point_light_pos = [
        [-2.7, 4.7, 0.0, 8.2],
        [2.65, 4.75, -1.0, 8.4],
        [-0.55, 2.9, -6.4, 6.3],
        [0.0; 4],
    ];
    camera.point_light_color = [
        [1.0, 0.47, 0.13, 220.0],
        [0.15, 0.60, 1.0, 245.0],
        [1.0, 0.32, 0.095, 22.0],
        [0.0; 4],
    ];
    let spot = |x| Shape::Spot {
        axis: Vec3::new(x, -4.7, 1.4),
        inner: 0.17,
        outer: 0.31,
    };
    let frame = Frame::plan(
        &camera,
        [spot(1.45), spot(-1.25), Shape::Point, Shape::Off],
        [W, H],
        Budget {
            max_steps: 16,
            ..Budget::default()
        },
    )
    .unwrap();
    eprintln!("gallery {:?}", frame.report());
    let mist = Mist {
        base_m: 0.0,
        height_m: 14.0,
        extinction_per_m: 0.065,
        range_m: 64.0,
    };
    let mut pass = VolumePass::new(&device, Some(mist)).unwrap();
    let source = [VOLUME_WGSL, include_str!("fixture.wgsl")].join("\n");
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Volume test fixture"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Volume test gallery"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_volume"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("test_scene"),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &mist.overrides().unwrap(),
                ..Default::default()
            },
            targets: &[Some(SCENE_FORMAT.into())],
        }),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DepthTexture::FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        primitive: Default::default(),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::bytes_of(&frame.uniform),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    });
    let z = DepthTexture::new(&device, W, H, "Volume test gallery depth");
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut post = PostFx::new(&device, format);
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: z.texture.size(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let mut render = |enabled| {
        let scene = post.prepare(&device, W, H, Settings::filmic(0.0));
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut opaque = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: scene,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &z.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            opaque.set_pipeline(&pipeline);
            opaque.set_bind_group(0, &group, &[]);
            opaque.draw(0..3, 0..1);
        }
        if enabled {
            assert!(pass.record(&device, &queue, &mut encoder, scene, &z.view, &frame));
        }
        post.encode(&mut encoder, &output.create_view(&Default::default()));
        read(&device, &queue, encoder, &output, 4)
    };
    let before = render(false);
    let after = render(true);
    let changed = before
        .as_chunks::<4>()
        .0
        .iter()
        .zip(after.as_chunks::<4>().0)
        .filter(|(a, b)| (0..3).any(|i| b[i].saturating_sub(a[i]) > 12))
        .count();
    eprintln!("{changed} of {} pixels brighter by >12/255", W * H);
    assert!(changed > 5000 && changed < (W * H) as usize);
    if let Some(path) = std::env::var_os("CAIRN_53_PREVIEW") {
        image::save_buffer(path, &after, W, H, image::ColorType::Rgba8).unwrap();
    }
}
