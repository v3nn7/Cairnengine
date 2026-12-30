//! Check the production lookup against a ramp in a real filtered 3D texture.
use super::*;
use wgpu::util::DeviceExt;

#[test]
#[ignore = "requires a wgpu adapter"]
fn sample_near_and_distant_mist_without_a_seam() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let g = near_grid();
    let depth = g.depth + DISTANT_STEPS + 1;
    let field = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: depth,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::R8Unorm,
        view_formats: &[],
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
    });
    let ramp: Vec<u8> = (0..depth).map(|i| (4 * i).try_into().unwrap()).collect();
    queue.write_texture(
        field.as_image_copy(),
        &ramp,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(1),
            rows_per_image: Some(1),
        },
        field.size(),
    );
    let view = field.create_view(&Default::default());
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        min_filter: wgpu::FilterMode::Linear,
        mag_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        usage: wgpu::BufferUsages::UNIFORM,
        contents: bytemuck::cast_slice(&frame_values(g, 1, 1, 1., false)),
    });
    let shader = super::super::source(false)
        + r#"
@group(0) @binding(18) var<storage,read_write> checks:array<f32>;
@compute @workgroup_size(1)
fn check_valley(@builtin(global_invocation_id) id:vec3u) {
    checks[id.x]=canopy_transfer(vec2f(0.5),checks[id.x]).r*255.;
}
"#;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(shader.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("check_valley"),
        compilation_options: Default::default(),
        cache: None,
    });
    // Include quarter-texel positions on either side of every boundary,
    // a two-millimetre crossing and a sample past the outermost layer.
    let mut cases: Vec<_> = (0..=4 * (depth - 1))
        .map(|k| {
            let i = k as f32 / 4.;
            let d = if i <= g.depth as f32 {
                g.near * ((g.far / g.near).powf(i / g.depth as f32) - 1.)
            } else {
                (g.far - g.near) * 2_f32.powf((i - g.depth as f32) / 2.)
            };
            (d, k as f32)
        })
        .collect();
    assert!(cases.last().unwrap().0 > 3200.);
    cases.extend([
        (95.999, 160.),
        (96.001, 160.),
        (10000., *ramp.last().unwrap() as f32),
    ]);
    let distances: Vec<_> = cases.iter().map(|x| x.0).collect();
    let results = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        contents: bytemuck::cast_slice(&distances),
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            Entry {
                binding: 4,
                resource: Resource::Sampler(&sampler),
            },
            Entry {
                binding: 5,
                resource: Resource::TextureView(&view),
            },
            Entry {
                binding: 6,
                resource: params.as_entire_binding(),
            },
            Entry {
                binding: 18,
                resource: results.as_entire_binding(),
            },
        ],
    });
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: results.size(),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(cases.len() as u32, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&results, 0, &output, 0, results.size());
    queue.submit(Some(encoder.finish()));
    let (tx, rx) = std::sync::mpsc::channel();
    output
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    rx.recv().unwrap().unwrap();
    let bytes = output.slice(..).get_mapped_range().unwrap();
    let values: &[f32] = bytemuck::cast_slice(&bytes);
    assert_eq!(cases.len(), values.len());
    for ((d, want), got) in cases.iter().zip(values) {
        assert!(
            (want - got).abs() < 0.08,
            "at {d} m expected {want}, sampled {got}"
        );
    }
}
