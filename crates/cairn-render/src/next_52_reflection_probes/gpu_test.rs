//! Explicit opt-in tests of the real GPU prefilter, receiver and group 1 ABI.
use super::*;

fn device() -> (wgpu::Device, wgpu::Queue) {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    eprintln!("Reflection probe adapter: {:?}", adapter.get_info().name);
    pollster::block_on(adapter.request_device(&Default::default())).unwrap()
}

fn captures(
    device: &wgpu::Device,
    side: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Two test cubes"),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 12,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | usage,
        view_formats: &[],
    })
}

fn fixture(device: &wgpu::Device) -> wgpu::ShaderModule {
    let source = format!(
        "{PREFILTER_WGSL}\n{}\n{}",
        include_str!("receiver.wgsl"),
        include_str!("fixture.wgsl")
    );
    crate::validate_wgsl_source(&source, "local probe test fixture").unwrap();
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Local reflection fixture"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    })
}

fn draw(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mut encoder: wgpu::CommandEncoder,
    shader: &wgpu::ShaderModule,
    atlases: &[ProbeAtlas],
    entry: &str,
    size: [u32; 2],
) -> Vec<u8> {
    let [width, height] = size;
    assert_eq!(width % 64, 0);
    let format = if entry == "checks" {
        wgpu::TextureFormat::Rgba8Unorm
    } else {
        wgpu::TextureFormat::Rgba8UnormSrgb
    };
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Offscreen probe verification"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = output.create_view(&Default::default());
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &layout_entries(),
    });
    let scene = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[None, Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Probe test"),
        layout: Some(&scene),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("fullscreen"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entry),
            targets: &[Some(format.into())],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        let w = width as f32 / atlases.len() as f32;
        for (index, atlas) in atlases.iter().enumerate() {
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &layout,
                entries: &atlas.entries(),
            });
            pass.set_bind_group(1, &group, &[]);
            pass.set_viewport(index as f32 * w, 0.0, w, height as f32, 0.0, 1.0);
            pass.draw(0..3, 0..1);
        }
    }
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (width * height * 4) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        output.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
        },
        output.size(),
    );
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    rx.recv().unwrap().unwrap();
    let pixels = readback.slice(..).get_mapped_range().unwrap().to_vec();
    readback.unmap();
    pixels
}

#[test]
#[ignore = "requires a headless wgpu adapter"]
fn verify_probe_atlas() {
    let (device, queue) = device();
    let texture = captures(
        &device,
        16,
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::COPY_DST,
    );
    let mut colors = vec![];
    for face in 0..12 {
        let rgb = match face {
            0 => [255u8, 0, 0, 255],
            2 => [0, 0, 255, 255],
            6.. => [0, 255, 0, 255],
            _ => [0, 0, 0, 255],
        };
        colors.extend(std::iter::repeat_n(rgb, 16 * 16));
    }
    // A small panel centred on the +Z wall, behind a camera facing -Z.
    for y in 6..10 {
        for x in 6..10 {
            colors[4 * 16 * 16 + y * 16 + x] = [255, 0, 255, 255];
        }
    }
    queue.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(&colors),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(64),
            rows_per_image: Some(16),
        },
        texture.size(),
    );
    let first = ReflectionProbe::new(Vec3::NEG_X, 3.0)
        .with_mip_count(5)
        .with_box_bounds(Vec3::splat(-5.0), Vec3::new(1.0, 0.75, 5.0))
        .with_blend_distance(0.5);
    let second = ReflectionProbe::new(Vec3::X * 2.5, 2.5).with_blend_distance(0.5);
    let set = ProbeSet::new(&[first, second]).unwrap();
    assert!(ProbeAtlas::from_prefiltered(&device, &set, &texture).is_err());
    let one = ProbeSet::new(&[second]).unwrap();
    assert!(ProbeAtlas::from_prefiltered(&device, &one, &texture).is_err());
    let mut encoder = device.create_command_encoder(&Default::default());
    let atlas = ProbeAtlas::bake(&device, &mut encoder, &set, &texture).unwrap();
    let image = draw(
        &device,
        &queue,
        encoder,
        &fixture(&device),
        &[atlas],
        "checks",
        [64, 1],
    );
    eprintln!("GPU checks RGBA8 {:?}", &image[..44]);
    assert_eq!(&image[32..36], &[255, 0, 255, 255]);
    // The second ray reaches u=0.35 on the 16-wide +Z face.
    // Texel 5.1 gives a 10% contribution from the first lit texel at 6.
    assert!(image[36].abs_diff(26) <= 2 && image[38].abs_diff(26) <= 2);
    assert_eq!(&image[40..44], &[0, 0, 0, 255]);
    for (i, expected) in [
        [0u8, 0, 255],
        [255, 0, 0],
        [128, 128, 0],
        [0, 255, 0],
        [64, 128, 191],
        [32, 191, 96],
    ]
    .iter()
    .enumerate()
    {
        for channel in 0..3 {
            assert!(
                image[i * 4 + channel].abs_diff(expected[channel]) <= 2,
                "sample {i}, channel {channel}"
            );
        }
    }
    // The roughest +Y lookup must collect some red from +X and attenuate blue.
    assert!(image[24] > 5 && image[26] < 240 && image[26] > 40);
    assert!(image[30] > image[26] && image[30] < 255);
}

#[test]
#[ignore = "creates an offscreen GPU comparison when CAIRN_PROBE_PREVIEW is set"]
fn render_comparison() {
    let (device, queue) = device();
    let shader = fixture(&device);
    let captures = captures(
        &device,
        128,
        wgpu::TextureFormat::Rgba16Float,
        wgpu::TextureUsages::STORAGE_BINDING,
    );
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Capture fixture room"),
            layout: None,
            module: &shader,
            entry_point: Some("capture_room"),
            compilation_options: Default::default(),
            cache: None,
        });
        let view = captures.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            usage: Some(wgpu::TextureUsages::STORAGE_BINDING),
            ..Default::default()
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(16, 16, 12);
    }
    let probes = [-1.0, 1.0].map(|sign| {
        let tint = if sign < 0.0 {
            Vec3::new(1.15, 0.83, 0.69)
        } else {
            Vec3::new(0.69, 0.93, 1.15)
        };
        ReflectionProbe::new(Vec3::new(sign * 2.3, 1.45, 0.0), 5.5)
            .with_blend_distance(3.0)
            .with_mip_count(8)
            .with_tint(tint)
    });
    let boxed =
        probes.map(|p| p.with_box_bounds(Vec3::new(-6.8, -3.1, -6.0), Vec3::new(6.8, 5.0, 7.0)));
    let atlases = [probes, boxed].map(|probes| {
        let set = ProbeSet::new(&probes).unwrap();
        ProbeAtlas::bake(&device, &mut encoder, &set, &captures).unwrap()
    });
    let pixels = draw(
        &device,
        &queue,
        encoder,
        &shader,
        &atlases,
        "preview",
        [1408, 448],
    );
    let changed = pixels
        .as_chunks::<{ 1408 * 4 }>()
        .0
        .iter()
        .map(|row| {
            let (a, b) = row.split_at(704 * 4);
            a.as_chunks::<4>()
                .0
                .iter()
                .zip(b.as_chunks::<4>().0)
                .filter(|(x, y)| (0..3).any(|c| x[c].abs_diff(y[c]) > 12))
                .count()
        })
        .sum::<usize>();
    eprintln!(
        "Pixels changed by >12/255 in at least one channel: {changed} / {}",
        704 * 448
    );
    assert!(changed > 10000);
    if let Some(path) = std::env::var_os("CAIRN_PROBE_PREVIEW") {
        image::save_buffer(path, &pixels, 1408, 448, image::ColorType::Rgba8).unwrap();
    }
}
