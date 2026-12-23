use super::*;
use crate::foliage_wind::FoliageWindConfig;
use wgpu::util::DeviceExt;

#[test]
#[ignore = "requires a headless wgpu adapter"]
fn gpu_derivatives_and_handedness_match_displaced_positions() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let info = adapter.get_info();
    println!("foliage adapter {} {:?}", info.name, info.backend);
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let source = format!(
        "{}\n{WGSL}\n{}",
        include_str!("../shader.wgsl"),
        include_str!("probe.wgsl")
    );
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Foliage derivative probe"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("check_foliage"),
        compilation_options: Default::default(),
        cache: None,
    });
    let tilted = Mat4::from_scale_rotation_translation(
        Vec3::new(-1.75, 0.3, 0.9),
        Quat::from_rotation_z(0.55) * Quat::from_rotation_y(-0.7),
        Vec3::new(0.5, 0.1, -0.35),
    );
    let mut rigid = plant(2, tilted, 0.3);
    rigid.flexibility = 0.0;
    let cases = [
        plant(1, Mat4::IDENTITY, 0.4),
        plant(1, tilted, 0.3),
        plant(1, Mat4::from_scale(Vec3::new(0.5, 0.02, 0.5)), 0.8),
        rigid,
    ];
    let chunk = FoliageChunk::upload(&device, cases).unwrap().unwrap();
    assert_eq!(chunk.batches().len(), 2);
    let raw = cases.map(|p| p.pack().unwrap().0);
    let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&raw),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let size = cases.len() as u64 * 8 * 16;
    let buffer = |size, usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let wind = buffer(
        64,
        wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    );
    let output = buffer(
        size,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let read = buffer(
        size,
        wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
    );
    let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wind.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: input.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: output.as_entire_binding(),
            },
        ],
    });

    let mut capped = FoliageWindConfig::storm();
    capped.max_displacement = 0.15;
    let mut peak_error = 0.0_f32;
    let mut tips = Vec::new();
    for (config, time) in [
        (FoliageWindConfig::calm(), 0.0),
        (FoliageWindConfig::storm(), 0.5),
        (FoliageWindConfig::storm(), 1.3),
        (capped, -0.5),
    ] {
        let rows = gpu::wind_rows(&config, time);
        queue.write_buffer(&wind, 0, bytemuck::bytes_of(&rows));
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bindings, &[]);
            pass.dispatch_workgroups(cases.len() as u32, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &read, 0, size);
        queue.submit(Some(encoder.finish()));
        let slice = read.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        rx.recv().unwrap().unwrap();
        let data = slice.get_mapped_range().unwrap();
        let values: &[[f32; 4]] = bytemuck::cast_slice(&data);
        assert!(values.iter().flatten().all(|v| v.is_finite()));
        for (i, result) in values.as_chunks::<8>().0.iter().enumerate() {
            let xyz = |j: usize| Vec4::from_array(result[j]).truncate();
            assert_eq!(result[0], [0.0; 4], "root and derivative");
            assert_eq!(result[1][3], 0.0, "missing tangent");
            let model = Mat4::from_cols_array_2d(&cases[i].instance.model);
            let x = model.x_axis.truncate();
            let z = model.z_axis.truncate();
            let dy = xyz(3); // central difference of deformed positions
            let expected = x.cross(dy).normalize() * model.determinant().signum();
            let error = xyz(4).distance(expected);
            peak_error = peak_error.max(error);
            assert!(error < 0.001, "normal error {error} for case {i}");
            assert!(xyz(2).distance(dy) < 0.001);
            assert!(xyz(5).normalize().dot(dy.normalize()) > 0.9999);
            assert!(xyz(5).normalize().dot(xyz(4)).abs() < 1e-5);
            assert_eq!(result[5][3], -model.determinant().signum());
            assert!(
                x.cross(xyz(7)).dot(z) * model.determinant() > 0.0,
                "tip folded"
            );
            assert!(xyz(6).length() <= config.max_displacement + 1e-5);
            if cases[i].flexibility == 0.0 || config.max_displacement == 0.0 {
                assert_eq!(xyz(1), Vec3::ZERO);
                assert_eq!(xyz(6), Vec3::ZERO);
            }
            if i == 0 {
                tips.push(xyz(6));
            }
        }
        drop(data);
        read.unmap();
    }
    assert!(tips[1].distance(tips[2]) > 0.01, "static wind");
    assert!(tips[3].length() > 0.01, "clamp disabled wind");
    println!("16 foliage samples, maximum normal vector error {peak_error:.7}");
}
