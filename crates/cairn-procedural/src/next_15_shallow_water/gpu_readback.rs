//! Optional standalone readback check. Link with the workspace's existing
//! wgpu, pollster and bytemuck rlibs. Not part of cairn-procedural's module tree.

#[allow(dead_code)]
#[path = "mod.rs"]
mod water;

use wgpu::{BufferUsages as Usage, util::DeviceExt};

fn main() {
    const W: usize = 17;
    const H: usize = 9;
    const DX: f32 = 0.5;
    const DT: f32 = 1.0 / 64.0;
    const STEPS: usize = 128;

    let mut grid = water::ShallowWater::new(W, H, DX, &[1.5; W * H]).unwrap();
    for z in 0..H {
        for x in 0..7 {
            grid.set_bed(x, z, 0.0).unwrap();
            grid.set_water(x, z, 0.8, [0.0; 2]).unwrap();
        }
        grid.set_solid(7, z, z != 4).unwrap();
    }
    for x in 7..11 {
        grid.set_bed(x, 4, -0.25).unwrap();
    }
    for z in 3..6 {
        for x in 11..16 {
            grid.set_bed(x, z, -0.75).unwrap();
        }
    }
    let initial: Vec<_> = grid.cells().iter().map(water::Cell::gpu_state).collect();
    let volume = grid.volume_m3();
    for _ in 0..STEPS {
        let advanced = grid.advance(f64::from(DT), 1).unwrap();
        assert_eq!(advanced.remaining_seconds, 0.0, "fixed test dt exceeds CFL");
    }

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    println!("Adapter: {}", adapter.get_info().name);
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Shallow water"),
        source: wgpu::ShaderSource::Wgsl(water::SHALLOW_WATER_WGSL.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("advance_water"),
        compilation_options: Default::default(),
        cache: None,
    });
    let init = |contents: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    };
    let params = [W as u32, H as u32, (DT / DX).to_bits(), 0];
    let uniform = init(bytemuck::cast_slice(&params), Usage::UNIFORM);
    let state = [0, 1].map(|_| {
        init(
            bytemuck::cast_slice(&initial),
            Usage::STORAGE | Usage::COPY_SRC,
        )
    });
    let groups = [0, 1].map(|i| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: state[i].as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: state[1 - i].as_entire_binding(),
                },
            ],
        })
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: state[0].size(),
        usage: Usage::COPY_DST | Usage::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        for i in 0..STEPS {
            pass.set_bind_group(0, &groups[i % 2], &[]);
            pass.dispatch_workgroups(W.div_ceil(8) as u32, H.div_ceil(8) as u32, 1);
        }
    }
    encoder.copy_buffer_to_buffer(&state[STEPS % 2], 0, &readback, 0, readback.size());
    queue.submit(Some(encoder.finish()));
    let slice = readback.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    rx.recv().unwrap().unwrap();
    let bytes = slice.get_mapped_range().unwrap();
    let cells: &[[f32; 4]] = bytemuck::cast_slice(&bytes);
    assert_eq!(cells.len(), W * H);
    let mut max_error = 0.0_f32;
    let mut gpu_volume = 0.0;
    let mut pit = 0.0;
    for (gpu, cpu) in cells.iter().zip(grid.cells()) {
        let reference = cpu.gpu_state();
        assert_eq!(gpu[3], reference[3]);
        if cpu.solid {
            assert_eq!(*gpu, reference);
            continue;
        }
        assert!(gpu[0] >= 0.0 && gpu.iter().all(|x| x.is_finite()));
        let v = f64::from(gpu[0]) * f64::from(DX * DX);
        gpu_volume += v;
        if cpu.bed == -0.75 {
            pit += v;
        }
        for k in 0..3 {
            max_error = max_error.max((gpu[k] - reference[k]).abs());
        }
    }
    let drift = (volume - gpu_volume).abs();
    println!(
        "{STEPS} substeps, GPU pit {pit:.7} m3, volume drift {drift:e} m3, max CPU/GPU difference {max_error:e}"
    );
    assert!(pit > 0.05 && drift < 1.0e-4 && max_error < 1.0e-4);
}
