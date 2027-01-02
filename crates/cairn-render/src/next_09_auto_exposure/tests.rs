use super::*;

#[test]
fn validate_compute_shader() {
    let module = naga::front::wgsl::parse_str(SHADER)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(SHADER)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|error| panic!("{}", error.emit_to_string(SHADER)));
}

// Reuse the real resolve shader so a binding or Params layout change is visible.
fn post_pipeline(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("PostFx compatibility test"),
        source: wgpu::ShaderSource::Wgsl(
            include_str!("../experimental_postfx/resolve.wgsl").into(),
        ),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("fullscreen"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("resolve"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[test]
#[ignore = "Requires a headless wgpu adapter"]
fn headless_adaptation_and_postfx() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let pipeline = post_pipeline(&device);
    let mut meter = AutoExposure::new(&device, &pipeline);
    meter.settings.middle_gray = 0.25;
    // The resolve also takes color grading. Zeros switch it off.
    let grade = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 64,
        usage: wgpu::BufferUsages::UNIFORM,
        mapped_at_creation: false,
    });
    let grade = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(1),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: grade.as_entire_binding(),
        }],
    });
    let settings = meter.settings;
    let mut cpu = ExposureHistory::default();

    let texture = |width, height, format, usage| {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
            .create_view(&Default::default())
    };
    use wgpu::TextureUsages as Usage;
    let scene = |w, h| {
        texture(
            w,
            h,
            wgpu::TextureFormat::Rgba16Float,
            Usage::TEXTURE_BINDING | Usage::COPY_DST,
        )
    };
    let odd = scene(17, 19);
    let small = scene(1, 1);
    let single = wgpu::Extent3d {
        width: 1,
        height: 1,
        depth_or_array_layers: 1,
    };
    let mut run = |view: &wgpu::TextureView,
                   bits: &[u16],
                   reference: &[f32],
                   dt,
                   manual,
                   cut: bool| {
        let size = view.texture().size();
        let pixels: Vec<_> = bits.iter().map(|&y| [y, y, y, 0x3c00]).collect();
        queue.write_texture(
            view.texture().as_image_copy(),
            bytemuck::cast_slice(&pixels),
            wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(8 * size.width),
                ..Default::default()
            },
            size,
        );
        let output = texture(
            size.width,
            size.height,
            wgpu::TextureFormat::Rgba8Unorm,
            Usage::RENDER_ATTACHMENT | Usage::COPY_SRC,
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        if cut {
            meter.reset(&mut encoder);
            cpu = ExposureHistory::default();
        }
        assert!(
            meter
                .record(&device, &queue, &mut encoder, view, [0.0; 4], dt)
                .is_none()
        );
        let post = [manual, 0.25, 1.0, 0.0];
        let group = meter
            .record(&device, &queue, &mut encoder, view, post, dt)
            .unwrap();
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &output,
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
            pass.set_bind_group(0, group, &[]);
            pass.set_bind_group(1, &grade, &[]);
            pass.draw(0..3, 0..1);
        }
        // History + histogram + one display pixel. Map only in this test.
        let pixel_offset = HISTORY_BYTES + HISTOGRAM_BYTES;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: pixel_offset + 8,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_buffer_to_buffer(&meter.history, 0, &readback, 0, HISTORY_BYTES);
        encoder.copy_buffer_to_buffer(&meter.bins, 0, &readback, HISTORY_BYTES, HISTOGRAM_BYTES);
        encoder.copy_texture_to_buffer(
            output.texture().as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: pixel_offset,
                    ..Default::default()
                },
            },
            single,
        );
        queue.submit([encoder.finish()]);
        let slice = readback.slice(..);
        let (send, receive) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| send.send(r).unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        receive.recv().unwrap().unwrap();
        let data = slice.get_mapped_range().unwrap();
        let words: &[u32] = bytemuck::cast_slice(&data);
        let hdr: Vec<_> = reference.iter().map(|&y| [y, y, y, 1.0]).collect();
        let hist = Histogram::from_rgba(&hdr);
        let ev = cpu.update(&hist, settings, dt);
        let gain = (manual * ev.exp2()).clamp(1.0 / 65536.0, 65536.0);
        assert_eq!(&words[8..8 + BIN_COUNT], &hist.bins);
        assert_eq!(words[6], hist.bins.iter().sum::<u32>());
        assert!((f32::from_bits(words[4]) - ev).abs() < 1e-4);
        assert!((f32::from_bits(words[0]) - gain).abs() < gain * 1e-4);
        assert_eq!(&words[1..4], &post.map(f32::to_bits)[1..4]);
        let pixel = words[8 + BIN_COUNT].to_le_bytes();
        eprintln!(
            "{}x{} samples={} ev={} gain={} pixel={pixel:?}",
            size.width,
            size.height,
            words[6],
            f32::from_bits(words[4]),
            f32::from_bits(words[0])
        );
        pixel
    };

    // Exact half floats. A partial workgroup, black, infinity and two tails.
    let mut bits = [0x3400; 17 * 19];
    let mut reference = [0.25; 17 * 19];
    bits[319..].copy_from_slice(&[0, 0x7c00, 0x2c00, 0x7bff]);
    reference[319..].copy_from_slice(&[0.0, f32::INFINITY, 0.0625, 65504.0]);
    run(&small, &[0], &[0.0], 0.0, 2.0, false);
    let neutral = run(&odd, &bits, &reference, 0.0, 1.0, false);
    assert!(neutral[0] > 0 && neutral[0] < 255 && neutral[3] == 255);
    // One half-life closes half the 2 EV gap. Manual +1 EV restores the same pixel.
    let darker = run(
        &small,
        &[0x2c00],
        &[0.0625],
        settings.brighten_half_life,
        2.0,
        false,
    );
    assert_eq!(darker, neutral);
    let bright = run(
        &small,
        &[0x3c00],
        &[1.0],
        settings.darken_half_life,
        1.0,
        false,
    );
    assert!(bright[0] > neutral[0]);
    assert_eq!(run(&small, &[0], &[0.0], 1.0, 1.0, false), [0, 0, 0, 255]);
    assert_eq!(run(&small, &[0x3800], &[0.5], 0.0, 1.0, true), neutral);
    // A different view of the same size must replace both cached bindings.
    let other = scene(1, 1);
    run(&other, &[0x2c00], &[0.0625], 0.0, 65536.0, true);

    // Exercise every normal half-float stop, all eight sub-bins per stop,
    // fractional percentile edges and a nontrivial parallel reduction.
    let ramp = scene(16, 15);
    let mut bits = Vec::new();
    let mut reference = Vec::new();
    for exponent in 1..=30_u16 {
        for sub in 0..8 {
            let mantissa = ((sub as f32 / 8.0).exp2() * 1024.0).round() - 1024.0;
            bits.push((exponent << 10) | mantissa as u16);
            reference.push((1.0 + mantissa / 1024.0) * 2.0_f32.powi(i32::from(exponent) - 15));
        }
    }
    run(&ramp, &bits, &reference, 0.0, 1.0, true);
}
