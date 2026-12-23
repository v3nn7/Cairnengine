//! GPU contract for the material functions actually compiled into the runtime and editor.
use cairn_render::GpuContext;

const PROBE: &str = r#"
@group(0) @binding(1) var<storage, read_write> probe: array<f32>;
@compute @workgroup_size(1)
fn check_light() {
    let n=vec3<f32>(0.0,0.0,1.0);
    let v=normalize(vec3<f32>(0.4,0.1,1.0));
    let l=normalize(vec3<f32>(-0.1,0.3,1.0));
    let base=vec3<f32>(0.5);
    probe[0]=punctual_attenuation(1.0,1000.0);
    probe[1]=punctual_attenuation(4.0,1000.0);
    probe[2]=punctual_attenuation(100.0,10.0);
    probe[3]=punctual_attenuation(400.0,10.0);
    probe[4]=punctual_attenuation(0.0,10.0);
    probe[5]=direct_ggx(n,n,n,base,0.0,1.0).x;
    probe[6]=direct_ggx(n,n,n,base,1.0,1.0).x;
    probe[7]=direct_ggx(n,v,l,base,0.6,0.4).x/dot(n,l);
    probe[8]=direct_ggx(n,l,v,base,0.6,0.4).x/dot(n,v);
    probe[9]=direct_ggx(n,n,-n,base,0.0,0.04).x;
    probe[10]=direct_ggx(n,n,n,base,0.0,0.04).x;
}
"#;

#[test]
#[ignore = "requires a wgpu adapter; run explicitly on renderer hardware"]
fn direct_lighting_gpu_contract() {
    let gpu = GpuContext::new_headless(1, 1).unwrap();
    let shader = gpu
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("photometry-probe"),
            source: wgpu::ShaderSource::Wgsl(
                format!("{}\n{}", cairn_render::forward_source::source(false), PROBE).into(),
            ),
        });
    let pipe = gpu
        .device
        .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("actual-direct-light-response"),
            layout: None,
            module: &shader,
            entry_point: Some("check_light"),
            compilation_options: Default::default(),
            cache: None,
        });
    let size = 11 * 4;
    let buf = |usage| {
        gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("photometry"),
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let result = buf(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let staging = buf(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
    let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipe.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 1,
            resource: result.as_entire_binding(),
        }],
    });
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipe);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    enc.copy_buffer_to_buffer(&result, 0, &staging, 0, size);
    gpu.queue.submit(Some(enc.finish()));
    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    rx.recv().unwrap().unwrap();
    let bytes = slice.get_mapped_range().unwrap();
    let v: Vec<_> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| f32::from_ne_bytes(*p))
        .collect();
    drop(bytes);
    staging.unmap();
    assert!(v.iter().all(|n| n.is_finite() && *n >= 0.0), "{v:?}");
    assert!(
        (v[0] / v[1] - 4.0).abs() < 0.005,
        "double the distance must quarter the irradiance: {v:?}"
    );
    assert_eq!((v[2], v[3]), (0.0, 0.0), "the finite range is a cutoff");
    assert!((v[4] - 100.0).abs() < 0.01, "finite emitter core");
    let pi = std::f32::consts::PI;
    assert!((v[5] - (0.96 * 0.5 + 0.04 * 0.25) / pi).abs() < 1e-4);
    assert!(
        (v[6] - 0.5 / (4.0 * pi)).abs() < 1e-4,
        "a conductor must not receive Lambert diffuse"
    );
    assert!((v[7] - v[8]).abs() < 1e-4, "BRDF reciprocity");
    assert_eq!(v[9], 0.0, "backfacing light");
    assert!(
        v[10] > v[5],
        "polished normal-incidence highlight should remain finite and sharp"
    );
}
