//! Optional headless numerical checks on the same WGSL functions shipped to the scene.
const PROBES: &str = r#"
@group(0) @binding(0) var<storage, read_write> result: array<vec4f>;

@compute @workgroup_size(1)
fn check_atmosphere() {
    let air = ca_air(2.0, vec3f(-1.0, -0.34, 0.0), vec3f(1.0, 0.96, 0.90),
                     vec3f(0.06, 0.075, 0.095), vec3f(0.14, 0.17, 0.22));
    let flat = vec3f(1.0, 0.0, 0.0);
    let up = vec3f(0.0, 1.0, 0.0);
    let surface = vec3f(0.08, 0.19, 0.32);
    result[0] = vec4f(ca_composite(ca_transport(air, flat, 0.0, 1.0, false), surface), 0.0);
    result[1] = vec4f(ca_mean_mist(13.0, 13.0), ca_mean_mist(13.0, 13.0001),
                      ca_mean_mist(-13.0, 13.0), ca_mean_mist(13.0, -13.0));
    let near = ca_transport(air, flat, 5.0, 1.0, false);
    let far = ca_transport(air, flat, 250.0, 1.0, false);
    let shade = ca_transport(air, flat, 250.0, 0.0, false);
    result[2] = vec4f(near.transmittance.r, far.transmittance.r,
                      ca_transport(air, up, 250.0, 1.0, false).transmittance.r,
                      shade.transmittance.r);
    result[3] = vec4f(far.inscatter.r, shade.inscatter.r,
                      ca_transport(air, -flat, 250.0, 1.0, false).inscatter.r,
                      ca_transport(air, flat, CA_MIST_RANGE_M, 1.0, false).inscatter.r);
    result[4] = vec4f(ca_sky(air, up, 0.001), ca_sky(air, air.to_sun, 0.001).r);
    var high = air;
    high.eye_y = 50.0;
    let lo = ca_sky(high, ca_unit(flat - up * 1e-6), 0.001);
    let hi = ca_sky(high, ca_unit(flat + up * 1e-6), 0.001);
    result[5] = vec4f(abs(hi - lo), ca_mean_mist(4e3, -4e3));
    let dark = ca_air(2.0, vec3f(0.0), vec3f(1.0), vec3f(0.0), vec3f(0.0));
    result[6] = vec4f(ca_sky(dark, up, 0.001), ca_sky(air, flat, 0.001).r);
}
"#;

#[test]
#[ignore = "requires a wgpu adapter"]
fn headless_atmosphere() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let source = [include_str!("atmosphere.wgsl"), PROBES].join("\n");
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Atmosphere probes"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("check_atmosphere"),
        compilation_options: Default::default(),
        cache: None,
    });
    let size = 7 * 16;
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
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: output.as_entire_binding(),
        }],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, size);
    queue.submit(Some(encoder.finish()));
    let slice = readback.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    rx.recv().unwrap().unwrap();
    let bytes = slice.get_mapped_range().unwrap();
    let f: Vec<_> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_ne_bytes(*b))
        .collect();
    let data = f.as_chunks::<4>().0;
    eprintln!("Atmosphere samples {data:?}");
    assert!(f.iter().all(|x| x.is_finite() && *x >= 0.0));
    assert_eq!(data[0], [0.08, 0.19, 0.32, 0.0], "zero-distance identity");
    let [level, almost, crossing, reverse] = data[1];
    assert!((level - (-1.0_f32).exp()).abs() < 1e-5);
    assert!((almost - level).abs() < 1e-5);
    assert!((crossing - (1.0 - 0.5 * level)).abs() < 1e-5);
    assert!((crossing - reverse).abs() < 1e-6);
    let [near, far, above, shadow] = data[2];
    assert!(near <= 1.0 && near > far && above > far && far == shadow);
    let [sunward, shaded, away, distant] = data[3];
    assert!(sunward > away && sunward > shaded && shaded > 0.0);
    let [red, green, blue, sun] = data[4];
    assert!(sun > 1.0 && blue > green && green > red);
    assert!(
        data[5][..3].iter().all(|d| *d < 0.001),
        "horizon discontinuity"
    );
    assert!((data[5][3] - 0.5).abs() < 0.01);
    assert_eq!(data[6][..3], [0.0; 3], "zero sun direction");
    assert!(
        (data[6][3] - distant).abs() < 0.035,
        "distant haze near the horizon"
    );
}
