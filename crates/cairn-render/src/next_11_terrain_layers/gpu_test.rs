//! A 16 x 4 offscreen draw using the production layout, bindings and WGSL.
use super::*;
use wgpu::util::{DeviceExt, TextureDataOrder};

#[test]
#[ignore = "requires a headless wgpu adapter"]
fn read_back_terrain_material() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let info = adapter.get_info();
    println!("{} {:?}", info.name, info.backend);
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let upload = |format, count, mip_level_count, data: &[[u8; 4]]| {
        device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: 2,
                    height: 2,
                    depth_or_array_layers: count,
                },
                mip_level_count,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(data),
        )
    };
    let mut texels = vec![[255, 0, 0, 0]; 5];
    // Rock has four distinguishable corners and a magenta mip sentinel.
    texels.extend([
        [0, 255, 0, 255],
        [255, 255, 0, 255],
        [0, 255, 255, 255],
        [255; 4],
        [255, 0, 255, 255],
    ]);
    texels.extend([[0, 0, 255, 255]; 5]);
    texels.extend([[128, 128, 128, 0]; 5]);
    let array = upload(wgpu::TextureFormat::Rgba8UnormSrgb, 4, 2, &texels);
    let mask = upload(
        wgpu::TextureFormat::Rgba8Unorm,
        1,
        1,
        &[[0, 0, 0, 255], [0, 255, 0, 0], [0, 0, 255, 0], [0; 4]],
    );
    let group = layout(&device);
    let automatic = params();
    let painted = automatic.with_paint([0.25, 0.25], 0.5, 1.0).unwrap();
    assert!(bind(&device, &group, &painted, &array, None).is_err());
    assert!(bind(&device, &group, &automatic, &mask, None).is_err());
    assert!(bind(&device, &group, &painted, &array, Some(&array)).is_err());
    let groups = [
        bind(&device, &group, &automatic, &array, None).unwrap(),
        bind(&device, &group, &painted, &array, Some(&mask)).unwrap(),
    ];
    let pixels = render(&device, &queue, &group, &groups);
    assert!(pixels.iter().flatten().all(|x| x.is_finite()));

    let elevations = [
        0.25, 2.25, 6.25, 1.25, 5.25, 2.25, 6.25, 2.75, 2.25, 6.25, -0.75, 2.25, 2.25, 2.25, 2.25,
        2.25,
    ];
    let up = [
        1.0, 1.0, 1.0, 1.0, 1.0, 0.5, 0.0, 0.0, -1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0, -1.0,
    ];
    for (j, p) in [automatic, painted].into_iter().enumerate() {
        for i in 0..16 {
            let paint = match i {
                6 | 14 => [0.0, 0.0, 1.0, 0.0],
                7 | 8 | 11 | 13 => [0.0, 1.0, 0.0, 0.0],
                9 => [0.0; 4],
                12 => [0.0, 0.25, 0.25, 0.25],
                _ => [0.0, 0.0, 0.0, 1.0],
            };
            let w = p.weights(elevations[i], up[i], paint, HEIGHTS).unwrap();
            let k = j * 32 + i;
            near(pixels[k], w);
            let alpha: f32 = (0..4).map(|s| w[s] * ROUGHNESS[s].powi(2)).sum();
            assert!((pixels[k + 16][3] - alpha.sqrt()).abs() < 2e-5);
        }
    }
    // Linear color, ZY/XY/XZ projections, negative wrap, mixed axes, mip 1.
    let color = |i: usize| pixels[16 + i];
    near(color(3), [0.2, 0.0, 0.8, 0.544_f32.sqrt()]);
    near(color(5), [0.2, 0.8, 0.0, 0.32_f32.sqrt()]);
    assert!((color(2)[0] - 0.21586).abs() < 0.002);
    near(color(6), [1.0, 1.0, 0.0, 0.6]);
    near(color(7), [1.0, 1.0, 1.0, 0.6]);
    near(color(8), [1.0, 1.0, 0.0, 0.6]);
    near(color(10), [0.0, 1.0, 0.0, 0.6]);
    near(color(11), [0.5, 1.0, 0.0, 0.6]);
    near(color(15), [1.0, 0.0, 1.0, 0.6]);
    println!(
        "grass/sand {:?}, grass/rock {:?}, painted center {:?}",
        pixels[3], pixels[5], pixels[44]
    );
}

fn render(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    group: &wgpu::BindGroupLayout,
    groups: &[wgpu::BindGroup; 2],
) -> Vec<[f32; 4]> {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Cairn terrain probe"),
        source: wgpu::ShaderSource::Wgsl(source().into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[None, None, Some(group)],
        immediate_size: 0,
    });
    let format = wgpu::TextureFormat::Rgba32Float;
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("probe_quad"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("probe_terrain"),
            targets: &[Some(format.into())],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let size = wgpu::Extent3d {
        width: 16,
        height: 4,
        depth_or_array_layers: 1,
    };
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = output.create_view(&Default::default());
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 1024,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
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
        for (i, g) in groups.iter().enumerate() {
            pass.set_scissor_rect(0, 2 * i as u32, 16, 2);
            pass.set_bind_group(2, g, &[]);
            pass.draw(0..3, 0..1);
        }
    }
    encoder.copy_texture_to_buffer(
        output.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &read,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256),
                rows_per_image: Some(4),
            },
        },
        size,
    );
    queue.submit(Some(encoder.finish()));
    let (tx, rx) = std::sync::mpsc::channel();
    read.slice(..)
        .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    rx.recv().unwrap().unwrap();
    let data = read.slice(..).get_mapped_range().unwrap();
    bytemuck::cast_slice(&data).to_vec()
}
