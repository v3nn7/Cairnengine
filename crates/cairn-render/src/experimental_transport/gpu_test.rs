//! Opt-in numerical check of the actual shader. No window or swap chain.
use super::*;

#[test]
#[ignore = "requires a headless wgpu adapter"]
fn headless_transport_readback() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let source = format!(
        "{WGSL}\n{}",
        r#"
        @group(0) @binding(0) var<storage, read_write> results: array<vec4<f32>, 10>;
        @compute @workgroup_size(1)
        fn check(@builtin(global_invocation_id) gid: vec3<u32>) {
            let xs = array<f32, 10>(-2.0, -1.5, -1.25, -0.5, -0.35, 0.1, 0.35, 0.5, 1.0, 1.5);
            let yz = select(0.0, 0.5, gid.x == 8u);
            let p = vec3<f32>(xs[gid.x], yz, yz);
            let geo = vec3<f32>(0.0, 1.0, 0.0);
            let n = vec3<f32>(1.0, -2.0, 3.0);
            let ambient = vec3<f32>(0.125, 0.25, 0.5);
            let light = transport_diffuse(p, geo, n, ambient);
            results[gid.x] = vec4<f32>(light, 1.0);
        }
    "#
    );
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Transport readback"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("check"),
        compilation_options: Default::default(),
        cache: None,
    });
    let mut g = Grid::for_device(
        &device,
        Vec3::new(-1.5, -1.0, -1.0),
        1.0,
        UVec3::new(4, 3, 3),
    )
    .unwrap();
    let probes = g.create_buffer(&device, &queue);
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 160,
            usage,
            mapped_at_creation: false,
        })
    };
    let results = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let staging = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
    let group = |index, binding, buffer: &wgpu::Buffer| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(index),
            entries: &[wgpu::BindGroupEntry {
                binding,
                resource: buffer.as_entire_binding(),
            }],
        })
    };
    let output = group(0, 0, &results);
    let input = group(BIND_GROUP, BINDING, &probes);
    let sample = || {
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &output, &[]);
            pass.set_bind_group(BIND_GROUP, &input, &[]);
            pass.dispatch_workgroups(10, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&results, 0, &staging, 0, 160);
        queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        let slice = staging.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        rx.recv().unwrap().unwrap();
        let data = slice.get_mapped_range().unwrap();
        let rgb = bytemuck::cast_slice::<u8, [f32; 4]>(&data)
            .iter()
            .map(|v| Vec3::from_slice(v))
            .collect::<Vec<_>>();
        drop(data);
        staging.unmap();
        rgb
    };
    let fallback = Vec3::new(0.125, 0.25, 0.5);
    for color in sample() {
        close(color, fallback);
    }
    let baker = Baker::new(Quality::Preview, None).unwrap();
    let all = 0..g.probe_count();
    let hdr = Vec3::new(0.375, 12.0, 2.0);
    g.update(all.clone(), &baker, &Sky(hdr)).unwrap();
    g.upload(&queue, &probes, all.clone()).unwrap();
    let values = sample();
    for i in [0, 1, 9] {
        close(values[i], fallback);
    }
    close(values[2], (hdr + fallback) * 0.5);
    for &color in &values[3..9] {
        close(color, hdr);
    }

    g.update(all.clone(), &baker, &Rooms).unwrap();
    g.upload(&queue, &probes, all.clone()).unwrap();
    let values = sample();
    eprintln!(
        "Two-room red channel at x = -0.35, 0.10, 0.35: {:?}",
        &values[4..7].iter().map(|v| v.x).collect::<Vec<_>>()
    );
    close(values[4], Vec3::X * 8.0);
    assert!(values[5].x < 0.001);
    close(values[6], Vec3::ZERO);
    close(values[7], Vec3::ZERO);

    for p in &mut g.probes {
        p.depth.fill(0xffff);
        p.faces = [[0.0; 4]; 6];
        p.faces[0] = [1.0, 0.0, 0.0, 1.0];
        p.faces[3][1] = 1.0;
        p.faces[4][2] = 1.0;
    }
    g.upload(&queue, &probes, all.clone()).unwrap();
    close(sample()[6], Vec3::new(1.0, 4.0, 9.0) / 14.0);
    // At (1, 0.5, 0.5) all eight corners contribute. The geometric normal
    // is perpendicular to Z, so the two depth layers have equal weight.
    for (i, p) in g.probes.iter_mut().enumerate() {
        let red = if i / 12 == 2 { 1.0 } else { 0.0 };
        p.faces = [[red, 0.0, 0.0, 1.0]; 6];
    }
    g.upload(&queue, &probes, all.clone()).unwrap();
    close(sample()[8], Vec3::X * 0.5);

    // No available lines of sight. Never restore brightness by dividing
    // by the sum of tiny nonzero visibility weights.
    for p in &mut g.probes {
        p.faces = [[1.0; 4]; 6];
        p.depth.fill(0);
    }
    g.upload(&queue, &probes, all).unwrap();
    close(sample()[5], Vec3::ZERO);
}
