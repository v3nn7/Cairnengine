//! Standalone smoke test. No application window, files or Cargo dependencies
//! are needed by the production module. With --test this is the CPU test root.

#[path = "../next_15_shallow_water/mod.rs"]
pub mod next_15_shallow_water;
#[path = "mod.rs"]
pub mod next_16_water_lod;

#[cfg(not(test))]
fn main() {
    use next_15_shallow_water::{Cell, SHALLOW_WATER_WGSL, ShallowWater};
    use next_16_water_lod::{Dispatch, Step, WATER_LOD_WGSL, WaterLod};
    use wgpu::{BufferUsages as Use, util::DeviceExt};

    const W: usize = 512;
    const H: usize = 512;
    const DX: f32 = 0.5;
    const DT: f32 = 1.0 / 128.0;
    let cells = (0..W * H)
        .map(|i| {
            let (x, z) = (i % W, i / W);
            let bed = [0.0, 0.25, 0.5, 1.5][x % 2 + 2 * (z % 2)];
            let solid = x / 2 == W / 4 && z < H / 2;
            let depth = if x < W / 2 {
                (1.0 - f64::from(bed)).max(0.0)
            } else {
                0.0
            };
            Cell {
                bed,
                solid,
                depth,
                discharge: [0.0; 2],
            }
        })
        .collect();
    let mut cpu = WaterLod::new(W, H, DX, cells).unwrap();
    let fine: Vec<_> = cpu.cells().iter().map(Cell::gpu_state).collect();
    let volume = cpu.volume_m3();
    cpu.transition(Step::Coarsen).unwrap();
    let (w, h, dx) = cpu.dimensions();
    let bed: Vec<_> = cpu.cells().iter().map(|c| c.bed).collect();
    let mut solver = ShallowWater::new(w, h, dx, &bed).unwrap();
    for (i, c) in cpu.cells().iter().enumerate() {
        if c.solid {
            solver.set_solid(i % w, i / w, true).unwrap();
        } else {
            // The chosen seed consists of dyadic depths and zero discharge.
            solver
                .set_water(i % w, i / w, c.depth as f32, [0.0; 2])
                .unwrap();
        }
    }
    assert_eq!(solver.cells(), cpu.cells());
    assert_eq!(
        solver.advance(f64::from(DT), 1).unwrap().remaining_seconds,
        0.0
    );
    cpu.sync(solver.cells()).unwrap();
    cpu.transition(Step::Refine).unwrap();

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    println!("GPU {}", adapter.get_info().name);
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let pipeline = |source: &'static str, entry| {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            cache: None,
        })
    };
    let lod = pipeline(WATER_LOD_WGSL, "water_lod");
    let advance = pipeline(SHALLOW_WATER_WGSL, "advance_water");
    let init = |contents: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    };
    let alloc = |size, usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let storage = Use::STORAGE | Use::COPY_SRC;
    let history = init(bytemuck::cast_slice(&fine), Use::STORAGE);
    let restricted = alloc(history.size() / 4, storage);
    let stepped = alloc(history.size() / 4, storage);
    let restored = alloc(history.size(), storage);
    let status = init(&[0; 4], storage);
    let down = Dispatch::new(W as u32, H as u32, Step::Coarsen)
        .unwrap()
        .unwrap();
    let up = Dispatch::new(W as u32, H as u32, Step::Refine)
        .unwrap()
        .unwrap();
    let mut encoder = device.create_command_encoder(&Default::default());
    let mut run = |pipeline: &wgpu::ComputePipeline,
                   params: [u32; 4],
                   buffers: &[&wgpu::Buffer],
                   groups: [u32; 3]| {
        let uniform = init(bytemuck::cast_slice(&params), Use::UNIFORM);
        let entries: Vec<_> = std::iter::once(&uniform)
            .chain(buffers.iter().copied())
            .enumerate()
            .map(|(binding, b)| wgpu::BindGroupEntry {
                binding: binding as u32,
                resource: b.as_entire_binding(),
            })
            .collect();
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(groups[0], groups[1], groups[2]);
    };
    run(
        &lod,
        down.params,
        &[&history, &history, &restricted, &status],
        down.workgroups,
    );
    run(
        &advance,
        [w as u32, h as u32, (DT / dx).to_bits(), 0],
        &[&restricted, &stepped],
        down.workgroups,
    );
    run(
        &lod,
        up.params,
        &[&history, &stepped, &restored, &status],
        up.workgroups,
    );
    let flags_offset = restored.size() + restricted.size() + stepped.size();
    let read = alloc(flags_offset + 4, Use::MAP_READ | Use::COPY_DST);
    encoder.copy_buffer_to_buffer(&restored, 0, &read, 0, restored.size());
    encoder.copy_buffer_to_buffer(&restricted, 0, &read, restored.size(), restricted.size());
    encoder.copy_buffer_to_buffer(
        &stepped,
        0,
        &read,
        restored.size() + restricted.size(),
        stepped.size(),
    );
    encoder.copy_buffer_to_buffer(&status, 0, &read, flags_offset, 4);
    queue.submit([encoder.finish()]);
    let slice = read.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |v| tx.send(v).unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    rx.recv().unwrap().unwrap();
    let bytes = slice.get_mapped_range().unwrap();
    let (data, extra) = bytes.split_at(restored.size() as usize);
    let (down_data, extra) = extra.split_at(restricted.size() as usize);
    let (solver_data, flags) = extra.split_at(stepped.size() as usize);
    let coarse_volume = |raw: &[u8]| {
        let cells: &[[f32; 4]] = bytemuck::cast_slice(raw);
        cells
            .iter()
            .map(|v| f64::from(v[0].max(0.0)) * f64::from(dx * dx))
            .sum::<f64>()
    };
    let restricted_m3 = coarse_volume(down_data);
    let advanced_m3 = coarse_volume(solver_data);
    assert_eq!(u32::from_le_bytes(flags.try_into().unwrap()), 0);
    let gpu: &[[f32; 4]] = bytemuck::cast_slice(data);
    let mut measured = 0.0;
    let mut max_error = 0.0_f32;
    for (sample, expected) in gpu.iter().zip(cpu.cells()) {
        let reference = expected.gpu_state();
        assert_eq!(sample[3], reference[3]);
        assert!(sample.iter().all(|v| v.is_finite()));
        if expected.solid {
            assert_eq!(*sample, reference);
            continue;
        }
        assert!(sample[0] >= 0.0);
        measured += f64::from(sample[0]) * f64::from(DX * DX);
        for axis in 0..3 {
            max_error = max_error.max((sample[axis] - reference[axis]).abs());
        }
    }
    let drift = (measured - volume).abs();
    println!(
        "512 -> 256 -> solver -> 512, {volume} m3, drift {drift:e} m3, max CPU/GPU delta {max_error:e}"
    );
    println!(
        "dV restriction {:e}, solver {:e}, prolongation {:e} m3",
        restricted_m3 - volume,
        advanced_m3 - restricted_m3,
        measured - advanced_m3
    );
    assert_eq!(restricted_m3, volume);
    assert!((measured - advanced_m3).abs() < 1.0e-8);
    let low = (H - 2) * W + W / 2;
    assert!(gpu[low][0] > 0.0);
    assert_eq!(gpu[low + W][0], 0.0);
    assert!(drift <= 1.0e-7 * volume && max_error < 2.0e-6);
}
