//! Optional, headless compute test for the isolated test crate.

use crate::next_28_angular_body::AngularBody;
use glam::{Quat, Vec3, Vec4};
use std::time::Duration;
use wgpu::util::DeviceExt;

#[test]
fn angular_gpu_matches_cpu() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let info = adapter.get_info();
    println!("{} / {:?}", info.name, info.backend);
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Angular contact row"),
        source: wgpu::ShaderSource::Wgsl(crate::row_shader().into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("sample_row"),
        compilation_options: Default::default(),
        cache: None,
    });

    let mut spins = [
        AngularBody::new(Quat::IDENTITY, Vec3::ONE),
        AngularBody::new(
            Quat::from_rotation_z(0.7) * Quat::from_rotation_x(-0.4),
            Vec3::new(0.8, 2.0, 3.5),
        ),
        AngularBody::new(Quat::from_rotation_y(1.1), Vec3::ZERO),
    ];
    assert!(spins[0].apply_angular_impulse(Vec3::Z * 2.0));
    assert!(spins[1].apply_impulse_at_offset(Vec3::new(1.0, -0.2, 0.4), Vec3::new(0.7, 0.3, 1.5)));
    let records = spins.map(|s| s.gpu_lanes());
    let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&records),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let size = 16 * records.len() as u64;
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let output = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let readback = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: input.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: output.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(spins.len() as u32, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, size);
    let submission = queue.submit([encoder.finish()]);
    let slice = readback.slice(..);
    let (send, receive) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |status| {
        send.send(status).unwrap()
    });
    let timeout = Duration::from_secs(15);
    device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(timeout),
        })
        .unwrap();
    receive.recv_timeout(timeout).unwrap().unwrap();
    let data = slice.get_mapped_range().unwrap();
    let rows: &[[f32; 4]] = bytemuck::cast_slice(&data);
    assert_eq!(rows.len(), spins.len());
    for (spin, row) in spins.iter().zip(rows) {
        let r = spin.rotation() * (0.5 * Vec3::Y);
        let cpu = spin
            .velocity_at_offset(r)
            .extend(spin.angular_inverse_mass(r, Vec3::X));
        let gpu = Vec4::from_array(*row);
        assert!(cpu.abs_diff_eq(gpu, 2.0e-5), "CPU {cpu:?}, GPU {gpu:?}");
    }
    drop(data);
    readback.unmap();
}
