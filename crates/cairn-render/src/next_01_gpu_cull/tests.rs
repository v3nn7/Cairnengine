use super::*;
use crate::gpu_culling::Aabb;
use glam::{Mat4, Quat, Vec3};
use std::ops::Range;

fn draw(instances: Range<u32>) -> Draw {
    Draw {
        instances,
        indices: 3..39,
        base_vertex: -2,
        local_bounds: Some(Aabb::new(Vec3::ZERO, Vec3::splat(0.5))),
    }
}

#[test]
fn validates_shader_and_host_layout() {
    crate::shader_check::validate_wgsl_source(SHADER, "cull.wgsl").unwrap();
    assert_eq!(InstanceRaw::layout().array_stride, INSTANCE_SIZE);
    assert_eq!(std::mem::offset_of!(InstanceRaw, color), 64);
    assert_eq!(std::mem::offset_of!(InstanceRaw, pbr), 80);
    let mut plan = Plan::new(66, 2).unwrap();
    let view = plan
        .prepare(
            &Frustum::from_view_proj(Mat4::IDENTITY),
            66,
            [draw(0..65), draw(65..66)],
        )
        .unwrap();
    assert_eq!(bytemuck::bytes_of(&view)[96..100], 2u32.to_ne_bytes());
    let words: &[u32] = bytemuck::cast_slice(&plan.batches);
    assert_eq!(&words[7..12], &[65, 3, 36, (-2i32) as u32, 0]);
    assert_eq!(&words[19..24], &[1, 3, 36, (-2i32) as u32, 2]);
    let tiles: &[u32] = bytemuck::cast_slice(&plan.tiles);
    assert_eq!(tiles, &[0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0]);
}

#[test]
fn rejects_invalid_ranges_budgets_and_planes_before_upload() {
    let f = Frustum::from_view_proj(Mat4::IDENTITY);
    assert!(Plan::new(0, 1).is_err());
    assert!(Plan::new(MAX_INSTANCES + 1, 1).is_err());
    assert!(Plan::new(1, MAX_DRAWS + 1).is_err());
    let mut p = Plan::new(4, 2).unwrap();
    assert!(p.prepare(&f, 5, [draw(0..5)]).is_err());
    assert!(
        p.prepare(&f, 3, [draw(0..1), draw(1..2), draw(2..3)])
            .is_err()
    );
    assert!(p.prepare(&f, 4, [draw(0..2), draw(1..4)]).is_err());
    assert!(p.prepare(&f, 4, [draw(0..2), draw(3..4)]).is_err());
    assert!(p.prepare(&f, 4, [draw(0..3)]).is_err());
    assert!(p.prepare(&f, 3, [draw(0..4)]).is_err());
    assert!(p.prepare(&f, 0, [draw(0..0)]).is_err());
    let mut bad = draw(0..1);
    bad.indices.end = 1;
    assert!(p.prepare(&f, 1, [bad]).is_err());
    let mut invalid = f;
    invalid.planes[2].d = f32::NAN;
    assert!(p.prepare(&invalid, 1, [draw(0..1)]).is_err());
    p.prepare(&f, 0, []).unwrap();
    assert!(p.tiles.is_empty() && p.batches.is_empty());
}

#[test]
fn exact_worst_case_fits_preallocated_storage_and_reuse_is_stable() {
    let f = Frustum::from_view_proj(Mat4::IDENTITY);
    let mut p = Plan::new(195, 3).unwrap();
    let allocation = (p.tiles.as_ptr(), p.batches.as_ptr());
    p.prepare(&f, 195, [draw(0..65), draw(65..130), draw(130..195)])
        .unwrap();
    assert_eq!(p.tiles.len(), 6);
    let before = bytemuck::cast_slice::<_, u8>(&p.batches).to_vec();
    p.prepare(&f, 1, [draw(0..1)]).unwrap();
    p.prepare(&f, 195, [draw(0..65), draw(65..130), draw(130..195)])
        .unwrap();
    assert_eq!(before, bytemuck::cast_slice::<_, u8>(&p.batches));
    assert_eq!(allocation, (p.tiles.as_ptr(), p.batches.as_ptr()));
}

#[test]
fn checks_device_support_before_creating_resources() {
    use wgpu::DownlevelFlags as Flags;
    let mut limits = wgpu::Limits::default();
    let flags = Flags::COMPUTE_SHADERS | Flags::INDIRECT_EXECUTION;
    assert!(check_limits(&limits, flags, [1024; 5], 64).is_ok());
    assert!(check_limits(&limits, Flags::COMPUTE_SHADERS, [1024; 5], 64).is_err());
    assert!(check_limits(&limits, flags, [u64::MAX; 5], 64).is_err());
    limits.max_compute_workgroups_per_dimension = 63;
    assert!(check_limits(&limits, flags, [1024; 5], 64).is_err());
}

// Independent reference: enclose the eight transformed corners, then use the
// engine's existing CPU plane test. Only the test reads back the GPU buffers.
fn visible(frustum: &Frustum, bounds: Option<Aabb>, instance: &InstanceRaw) -> bool {
    let Some(bounds) = bounds else { return true };
    let model = Mat4::from_cols_array_2d(&instance.model);
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = -min;
    for x in [-1.0, 1.0] {
        for y in [-1.0, 1.0] {
            for z in [-1.0, 1.0] {
                let corner = bounds.center + Vec3::new(x, y, z) * bounds.extents;
                let world = model.transform_point3(corner);
                min = min.min(world);
                max = max.max(world);
            }
        }
    }
    frustum.intersects_aabb(&Aabb::from_min_max(min, max))
}

fn submit_and_read(
    gpu: &crate::HeadlessGpu,
    encoder: wgpu::CommandEncoder,
    readback: &wgpu::Buffer,
) -> Vec<u8> {
    use std::time::Duration;
    let device = &gpu.device;
    let queue = &gpu.queue;
    let submission = queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    let slice = readback.slice(..);
    slice.map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
    let timeout = Duration::from_secs(20);
    device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(timeout),
        })
        .unwrap();
    rx.recv_timeout(timeout).unwrap().unwrap();
    let data = slice.get_mapped_range().unwrap().to_vec();
    readback.unmap();
    data
}

#[test]
#[ignore = "requires a native compute and indexed indirect adapter"]
fn headless_matches_cpu_and_resets_every_active_slot() {
    use wgpu::util::DeviceExt;

    let gpu = crate::HeadlessGpu::new().unwrap();
    let info = gpu.adapter.get_info();
    eprintln!("{} ({:?})", info.name, info.backend);
    let device = &gpu.device;
    let queue = &gpu.queue;
    let flags = gpu.adapter.get_downlevel_capabilities().flags;
    let instances: Vec<_> = (0..200)
        .map(|i| {
            let offset = match i {
                130 => Vec3::X * 1.5, // tangent to right plane
                131.. => Vec3::X * 10.0,
                _ => match i % 11 {
                    0 => Vec3::X * 10.0,
                    1 => Vec3::NEG_X * 10.0,
                    2 => Vec3::Y * 10.0,
                    3 => Vec3::NEG_Y * 10.0,
                    4 => Vec3::Z * 3.0,
                    5 => Vec3::NEG_Z * 3.0,
                    6 => Vec3::X * 1.2, // straddling after the affine transform
                    _ => Vec3::ZERO,
                },
            };
            let mut model = Mat4::from_translation(offset + Vec3::Z * 0.5);
            if i < 130 {
                model *= Mat4::from_scale_rotation_translation(
                    Vec3::new(-1.5, 0.5, 1.0),
                    Quat::from_rotation_y(0.3),
                    Vec3::ZERO,
                );
                model.y_axis.x += 0.3;
            }
            InstanceRaw {
                model: model.to_cols_array_2d(),
                color: [i as f32, 0.0, 0.5, 1.0],
                pbr: [0.4, 0.2, 1.0, 0.0],
            }
        })
        .collect();
    let source = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Cull test instances"),
        contents: bytemuck::cast_slice(&instances),
        usage: Usage::STORAGE | Usage::VERTEX,
    });
    let mut cull = GpuCull::new(device, flags, &source, 70).unwrap();
    let mut draws = vec![draw(0..130), draw(130..131), draw(131..132), draw(132..134)];
    draws[0].local_bounds = Some(Aabb::new(Vec3::splat(0.1), Vec3::new(0.1, 0.2, 0.3)));
    draws[1].indices = 6..12;
    draws[1].base_vertex = 7;
    draws[3].local_bounds = None;
    draws.extend((134..200).map(|i| draw(i..i + 1)));

    let mut run = |vp, draws: &[Draw]| {
        let frustum = Frustum::from_view_proj(vp);
        let n = draws.last().unwrap().instances.end as usize;
        let instance_bytes = n as u64 * INSTANCE_SIZE;
        let command_bytes = draws.len() as u64 * COMMAND_SIZE;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Cull test readback"),
            size: instance_bytes + command_bytes,
            usage: Usage::COPY_DST | Usage::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        cull.record(queue, &mut encoder, &frustum, n, draws.iter().cloned())
            .unwrap();
        encoder.copy_buffer_to_buffer(&cull.visible, 0, &readback, 0, instance_bytes);
        encoder.copy_buffer_to_buffer(&cull.commands, 0, &readback, instance_bytes, command_bytes);
        let data = submit_and_read(&gpu, encoder, &readback);
        let (vertices, args) = data.split_at(instance_bytes as usize);
        for (draw, command) in draws
            .iter()
            .zip(args.as_chunks::<{ COMMAND_SIZE as usize }>().0)
        {
            let start = draw.instances.start as usize;
            let end = draw.instances.end as usize;
            let expected: Vec<_> = instances[start..end]
                .iter()
                .copied()
                .filter(|i| visible(&frustum, draw.local_bounds, i))
                .collect();
            assert_eq!(
                command,
                DrawIndexedIndirectArgs {
                    index_count: draw.indices.end - draw.indices.start,
                    instance_count: expected.len() as u32,
                    first_index: draw.indices.start,
                    base_vertex: draw.base_vertex,
                    first_instance: 0,
                }
                .as_bytes()
            );
            let batch = &vertices[start * INSTANCE_SIZE as usize..end * INSTANCE_SIZE as usize];
            let bytes: &[u8] = bytemuck::cast_slice(&expected);
            assert_eq!(&batch[..bytes.len()], bytes);
            assert!(batch[bytes.len()..].iter().all(|&b| b == 0));
        }
        data
    };
    let first = run(Mat4::IDENTITY, &draws);
    run(
        Mat4::orthographic_rh(-25.0, 25.0, -25.0, 25.0, 0.1, 100.0)
            * Mat4::look_at_rh(Vec3::Z * 15.0, Vec3::ZERO, Vec3::Y),
        &draws,
    ); // all visible, including two complete 64-bit masks
    run(Mat4::from_translation(Vec3::X * 30.0), &draws[..1]);
    run(
        Mat4::perspective_rh(1.0, 1.0, 0.1, 50.0)
            * Mat4::look_at_rh(Vec3::Z * 5.0, Vec3::ZERO, Vec3::Y),
        &draws,
    );
    assert_eq!(first, run(Mat4::IDENTITY, &draws));
}

#[test]
#[ignore = "requires a native compute and indexed indirect adapter"]
fn indirect_draw_binds_the_visible_slice_and_skips_empty_draws() {
    // Draw blue, then green from slot 2, then a fully culled red batch.
    // The shader ignores transforms so accidental rendering of red is observable.
    use crate::mesh::Vertex;
    use wgpu::util::DeviceExt;
    let gpu = crate::HeadlessGpu::new().unwrap();
    let device = &gpu.device;
    let queue = &gpu.queue;
    let make = |x, color| InstanceRaw {
        model: Mat4::from_translation(Vec3::new(x, 0.0, 0.5)).to_cols_array_2d(),
        color,
        pbr: [0.0; 4],
    };
    let source = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Cull pixel input"),
        contents: bytemuck::cast_slice(&[
            make(0., [0., 0., 1., 1.]),
            make(5., [1., 0., 0., 1.]),
            make(0., [0., 1., 0., 1.]),
            make(-5., [1., 0., 0., 1.]),
        ]),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
    });
    let vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&[[-1., -1., 0.], [3., -1., 0.], [-1., 3., 0.]].map(
            |position| Vertex {
                position,
                normal: [0.; 3],
            },
        )),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&[0u16, 0, 0, 0, 1, 2]),
        usage: wgpu::BufferUsages::INDEX,
    });
    let mut cull = GpuCull::new(
        device,
        gpu.adapter.get_downlevel_capabilities().flags,
        &source,
        3,
    )
    .unwrap();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Indirect draw test"),
        source: wgpu::ShaderSource::Wgsl(
            r#"
            struct V { @builtin(position) p: vec4f, @location(0) color: vec4f, }
            @vertex fn vs(@location(0) p: vec3f, @location(6) color: vec4f) -> V {
                return V(vec4f(p, 1.), color);
            }
            @fragment fn fs(in: V) -> @location(0) vec4f { return in.color; }
        "#
            .into(),
        ),
    });
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            buffers: &[Some(Vertex::layout()), Some(InstanceRaw::layout())],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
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
        width: 1,
        height: 1,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let target = texture.create_view(&Default::default());
    let pixel = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 4,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    let make_draw = |instances| Draw {
        instances,
        indices: 3..6,
        base_vertex: 0,
        local_bounds: Some(Aabb::new(Vec3::ZERO, Vec3::splat(0.25))),
    };
    let frame = cull
        .record(
            queue,
            &mut encoder,
            &Frustum::from_view_proj(Mat4::IDENTITY),
            4,
            [make_draw(0..1), make_draw(1..3), make_draw(3..4)],
        )
        .unwrap();
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            occlusion_query_set: None,
            timestamp_writes: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_vertex_buffer(0, vertex.slice(..));
        pass.set_index_buffer(index.slice(..), wgpu::IndexFormat::Uint16);
        for i in 0..3 {
            frame.draw_indexed(&mut pass, i);
        }
    }
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &pixel,
            layout: Default::default(),
        },
        size,
    );
    let rgba = submit_and_read(&gpu, encoder, &pixel);
    eprintln!("Indirect three-draw readback {rgba:?}");
    assert_eq!(rgba, [0, 255, 0, 255]);
}
