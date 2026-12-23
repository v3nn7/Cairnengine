//! Numerical regression against the Rust wgpu path, opt in on a headless adapter.
use super::*;
use crate::mesh::{InstanceRaw, unit_cube_geometry};
use glam::Vec3;
use wgpu::util::DeviceExt;

const PROBE: &str = r#"
@group(0) @binding(0) var<storage, read_write> result: array<vec4<f32>, 128>;
@group(1) @binding(1) var comparison: sampler_comparison;

@compute @workgroup_size(64)
fn probe(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = vec3<f32>(0, 0, 1);
    let p = vec3<f32>(f32(id.x) * (2.5 / 127.0), 0, -4);
    result[id.x] = vec4<f32>(
        local_shadow_factor(0u, p, n, comparison),
        local_shadow_factor(1u, p, n, comparison),
        max(local_shadow_factor(0u, vec3<f32>(0, 0, -10), n, comparison),
            local_shadow_factor(1u, vec3<f32>(5, 0, -4), n, comparison)),
        local_shadow_factor(0u, p * 0.3825, n, comparison)
    );
}
"#;

#[test]
#[ignore = "requires a headless wgpu adapter"]
fn cube_and_spot_contact_filter_and_partial_clear() {
    let gpu = crate::HeadlessGpu::new().unwrap();
    let (device, queue) = (&gpu.device, &gpu.queue);
    let mut shadows = LocalShadows::new(
        device,
        crate::shadow_atlas::ShadowAtlasConfig {
            atlas_size: 512,
            max_tile_size: 128,
            ..atlas_config()
        },
    )
    .unwrap();
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(format!("{RECEIVER_WGSL}\n{PROBE}").into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("probe"),
        compilation_options: Default::default(),
        cache: None,
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        compare: Some(wgpu::CompareFunction::LessEqual),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let [atlas, table] = shadows.entries();
    let inputs = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(1),
        entries: &[
            atlas,
            table,
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    });
    const BYTES: u64 = 128 * 16;
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: BYTES,
            usage,
            mapped_at_creation: false,
        })
    };
    let output = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let staging = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
    let results = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: output.as_entire_binding(),
        }],
    });
    let (vertices, indices) = unit_cube_geometry();
    let instance = InstanceRaw {
        // Front at 1.50, back at 1.52. Channel w samples the contact
        // receiver at 1.53 with the same angular coverage as z = -4.
        model: glam::Mat4::from_scale_rotation_translation(
            Vec3::new(1.0, 1.0, 0.02),
            glam::Quat::IDENTITY,
            Vec3::NEG_Z * 1.51,
        )
        .to_cols_array_2d(),
        color: [1.0; 4],
        pbr: [0.0; 4],
    };
    let upload = |contents: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    };
    let vertex = upload(bytemuck::cast_slice(&vertices), wgpu::BufferUsages::VERTEX);
    let index = upload(bytemuck::cast_slice(&indices), wgpu::BufferUsages::INDEX);
    let instances = upload(bytemuck::bytes_of(&instance), wgpu::BufferUsages::VERTEX);

    let mut sample = |filter, clear: bool| {
        let mut lights = [
            Light::new(1, Vec3::ZERO, 10.0, Shape::Point),
            Light::new(
                2,
                Vec3::ZERO,
                10.0,
                Shape::Spot {
                    direction: Vec3::NEG_Z,
                    inner_radians: 0.62,
                    outer_radians: 0.76,
                },
            ),
        ];
        for light in &mut lights {
            light.filter = filter;
            light.radius = 0.28;
        }
        lights[0].caster_revisions[5] = u64::from(clear);
        let mut encoder = device.create_command_encoder(&Default::default());
        let budget = Budget {
            max_tiles: 7,
            ..Budget::default()
        };
        let report = shadows.record(queue, &mut encoder, &lights, budget, |pass, _, _| {
            if !clear {
                pass.set_vertex_buffer(0, vertex.slice(..));
                pass.set_vertex_buffer(1, instances.slice(..));
                pass.set_index_buffer(index.slice(..), wgpu::IndexFormat::Uint16);
                pass.draw_indexed(0..indices.len() as u32, 0, 0..1);
            }
        });
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &results, &[]);
            pass.set_bind_group(1, &inputs, &[]);
            pass.dispatch_workgroups(2, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &staging, 0, BYTES);
        queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        let slice = staging.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        rx.recv().unwrap().unwrap();
        let values =
            bytemuck::cast_slice::<u8, [f32; 4]>(&slice.get_mapped_range().unwrap()).to_vec();
        staging.unmap();
        (report, values)
    };

    let (cold, hard) = sample(Filter::Hard, false);
    let (warm, soft) = sample(Filter::High, false);
    assert_eq!(cold.rendered_tiles, 7);
    assert_eq!(warm.reused_tiles, 7);
    let transition =
        |data: &[[f32; 4]], i: usize| data.iter().filter(|p| (0.05..0.95).contains(&p[i])).count();
    for i in 0..2 {
        assert!(soft[0][i] < 0.01 && soft[127][i] > 0.99);
        assert!(transition(&soft, i) > transition(&hard, i) + 3);
    }
    assert!(soft.iter().all(|p| p[2] == 0.0));
    assert!(soft[0][3] < 0.01 && soft[127][3] > 0.99);
    assert!(transition(&soft, 3) + 3 < transition(&soft, 0));
    assert!(transition(&soft, 3) <= transition(&hard, 3) + 3);
    let (partial, after) = sample(Filter::High, true);
    assert_eq!(partial.rendered_tiles, 1);
    assert!(after[0][0] > 0.99 && after[0][1] < 0.01);
}
