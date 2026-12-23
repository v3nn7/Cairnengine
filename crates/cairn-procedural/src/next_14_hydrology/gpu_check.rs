//! Standalone GPU readback against already-built libraries. See INTEGRATION.md.
//! Exercise the same WGSL helpers with a compute entry point and compare each
//! corner's stage and depth against CPU columns, including a drop at a chunk boundary.

pub use cairn_procedural::{voxel_chunk, voxel_terrain};
#[path = "mod.rs"]
pub mod next_14_hydrology;
use next_14_hydrology::{HYDROLOGY_WGSL, Hydrology, Settings, TILE_EDGE as T};
use voxel_chunk::CHUNK_SIZE as N;
use wgpu::{BufferUsages as Usage, util::DeviceExt};

fn main() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    println!("Adapter: {}", adapter.get_info().name);
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let src = format!(
        "{}\n{}",
        HYDROLOGY_WGSL,
        r#"
        @group(0) @binding(0) var tile: texture_2d<f32>;
        @group(0) @binding(1) var<storage, read_write> output: array<vec4<f32>>;
        @compute @workgroup_size(32)
        fn test_main(@builtin(global_invocation_id) id: vec3<u32>) {
            let column = id.x / 20u;
            let cell = vec2<i32>(i32(column%16u),i32(column/16u));
            let c = cairn_hydro_load(tile,cell);
            let pos = cairn_hydro_vertex(tile,cell,(id.x/4u)%5u,id.x%4u);
            output[id.x] = vec4<f32>(pos,cairn_hydro_above(c,c.surface_y-c.depth));
        }"#
    );
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Hydro check"),
        source: wgpu::ShaderSource::Wgsl(src.into()),
    });
    let pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("test_main"),
        compilation_options: Default::default(),
        cache: None,
    });
    // The shader addresses four corners on each of five faces per column.
    const {
        assert!(N == 16);
    }
    const COUNT: u32 = (N * N * 5 * 4) as u32;
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: COUNT as u64 * 16,
            usage,
            mapped_at_creation: false,
        })
    };
    let result = buffer(Usage::STORAGE | Usage::COPY_SRC);
    let read = buffer(Usage::MAP_READ | Usage::COPY_DST);
    let mut world = Hydrology::new(42, Settings::default());
    let mut falls = 0;
    let mut edge_falls = 0;
    let mut comparisons = 0;
    let mut wet = 0;
    // Seed 42 includes both a deep lake and a channel turning west.
    for coord in [[0, -6], [-1, -6], [7, -6], [0, -5], [-1, -5]] {
        let tile = world.chunk(coord).unwrap();
        let data = tile.texels(13);
        let tex = device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: Some("Hydro field"),
                size: wgpu::Extent3d {
                    width: T as u32,
                    height: T as u32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba32Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(&data),
        );
        let view = tex.create_view(&Default::default());
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipe.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: result.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipe);
            pass.set_bind_group(0, &bg, &[]);
            pass.dispatch_workgroups(COUNT / 32, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&result, 0, &read, 0, read.size());
        queue.submit(Some(encoder.finish()));
        let slice = read.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |v| tx.send(v).unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        rx.recv().unwrap().unwrap();
        let bytes = slice.get_mapped_range().unwrap();
        let output: &[[f32; 4]] = bytemuck::cast_slice(&bytes);
        for (i, v) in output.iter().enumerate() {
            let x = (i / 20 % N) as i32;
            let z = (i / 20 / N) as i32;
            let p = [x, z];
            let c = *tile.get(p).unwrap();
            let face = i / 4 % 5;
            let corner = i % 4;
            let mut y = c.surface_y(13);
            if c.depth() > 0. && face > 0 && corner < 2 {
                let [dx, dz] = [[-1, 0], [1, 0], [0, -1], [0, 1]][face - 1];
                let n = *tile.get([x + dx, z + dz]).unwrap();
                let [ox, oz] = tile.origin();
                let connects = c.downstream == Some([ox + x + dx, oz + z + dz]) && n.depth() > 0.;
                if connects && n.surface_y(13) < (c.bed_y - 13) as f32 {
                    if corner == 0 {
                        falls += 1;
                        if !(0..16).contains(&(x + dx)) || !(0..16).contains(&(z + dz)) {
                            edge_falls += 1;
                        }
                    }
                    y = n.surface_y(13);
                } else {
                    y = y.min(n.surface_y(13).max((c.bed_y - 13) as f32));
                }
            }
            assert_eq!(v[1], y, "at {coord:?} {p:?} {face} {corner}");
            assert_eq!(v[3], c.depth());
            assert!(
                v[0] >= x as f32
                    && v[0] <= (x + 1) as f32
                    && v[2] >= z as f32
                    && v[2] <= (z + 1) as f32
            );
            comparisons += 1;
            if c.depth() > 0. && i.is_multiple_of(20) {
                wet += 1;
            }
        }
        drop(bytes);
        read.unmap();
    }
    println!(
        "{comparisons} matching GPU vertices, {wet} wet columns, {falls} drops including {edge_falls} on tile boundaries"
    );
    assert!(falls > 0 && edge_falls > 0);
}
