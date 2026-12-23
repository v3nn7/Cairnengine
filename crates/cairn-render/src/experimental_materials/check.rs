//! Standalone harness, compiled against cached libraries without a Cargo build.
#[path = "mod.rs"]
mod materials;

use materials::NaturalParams;

const PROBE: &str = include_str!("probe.wgsl");
const SCENE: &str = include_str!("../shader.wgsl");

fn source() -> String {
    format!("{SCENE}\n{}\n{PROBE}", materials::WGSL)
}

#[test]
fn scene_with_natural_materials_validates() {
    let source = source();
    let module = naga::front::wgsl::parse_str(&source)
        .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
}

#[test]
#[ignore = "requires a headless wgpu adapter"]
fn gpu_response() {
    let cases = [
        NaturalParams::rock(0.0, 0.8, 0.12).unwrap(),
        NaturalParams::rock(0.5, 0.8, 0.12).unwrap(),
        NaturalParams::rock(0.5, 0.0, 0.12).unwrap(),
        NaturalParams::rock(1.0, 0.8, 0.12).unwrap(),
        NaturalParams::leaf(0.5, 0.0, [0.5, 1.0, 0.25]).unwrap(),
        NaturalParams::leaf(0.5, 1.0, [0.5, 1.0, 0.25]).unwrap(),
        NaturalParams::leaf(0.5, 0.0, [0.5, 1.0, 0.25])
            .unwrap()
            .with_inverted_green(true),
        NaturalParams::leaf(0.0, 0.0, [1.0; 3]).unwrap(),
    ];
    let rows = run_probe(&cases);
    assert!(rows.iter().flatten().all(|x| x.is_finite()), "{rows:?}");
    let near = |i: usize, expected: [f32; 4]| {
        let actual = rows[i];
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 2e-5),
            "row {i}: {actual:?} vs {expected:?}"
        );
    };
    // The half-wet porous rock has a film fraction of 0.3 vs 0.5 for sealed stone.
    near(0, [0.5, 0.6, 0.4, 0.8]);
    near(
        1,
        [0.41, 0.492, 0.328, (0.7_f32 * 0.64 + 0.3 * 0.0144).sqrt()],
    );
    near(2, [0.5, 0.6, 0.4, (0.5_f32 * (0.64 + 0.0144)).sqrt()]);
    near(3, [0.32, 0.384, 0.256, 0.12]);
    near(4, [0.0, 0.6, 0.8, 0.0]);
    for [x, y, z, back] in &rows[4..8] {
        assert!((x * x + y * y + z * z - 1.0).abs() < 2e-5 && *back == 0.0);
    }
    assert!(rows[4][1] > rows[5][1] && rows[5][1] > rows[6][1] && rows[6][1] > rows[7][1]);

    let k = 0.96 / std::f32::consts::PI;
    near(8, [0.125 * k, 0.3 * k, 0.05 * k, rows[11][3] - 0.3 * k]);
    near(9, [0.0625 * k, 0.15 * k, 0.025 * k, rows[8][3]]);
    near(10, rows[8]);
    near(11, [0.0, 0.0, 0.0, rows[11][3]]);
    assert!(rows[11][3] > 0.6 * k);
    for i in 12..=14 {
        near(i, [0.0, -0.6, 0.8, 0.0]);
    }
    let len = 0.73_f32.sqrt();
    near(15, [0.0, 0.3 / len, 0.8 / len, 0.0]);
    for i in 16..=19 {
        near(i, [0.0, 0.0, 1.0, 0.0]);
    }
    for i in 20..=22 {
        near(i, [0.0; 4]);
    }
    near(23, [0.0, -0.6, -0.8, -1.0]);
    near(24, [0.8, -1.0, 0.0, 1.0]);
    near(25, [0.12, 0.288, 0.048, 0.0]);
    let [red, green, blue, reference] = rows[26];
    assert!(0.0 < blue && blue < red && red < green && green <= 1.0);
    assert!(
        (green - reference).abs() < 0.001,
        "lossless green channel vs opaque: {:?}",
        rows[26]
    );
    near(27, [0.0, 0.0, 1.0, 0.0]);
    near(28, [0.0, 0.0, 1.0, 0.05]);
    println!("rock [linear RGB, roughness] {:?}", &rows[0..4]);
    println!("leaf [back RGB, front G] {:?}", &rows[8..10]);
    println!("hemisphere integral [leaf RGB, opaque G] {:?}", rows[26]);
}

fn run_probe(cases: &[NaturalParams; 8]) -> Vec<[f32; 4]> {
    use wgpu::util::DeviceExt;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let info = adapter.get_info();
    println!("adapter {} {:?}", info.name, info.backend);
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Cairn natural materials"),
        source: wgpu::ShaderSource::Wgsl(source().into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("check_natural"),
        compilation_options: Default::default(),
        cache: None,
    });
    let bytes: Vec<_> = cases
        .iter()
        .flat_map(|p| p.uniform().iter().flatten())
        .flat_map(|x| x.to_ne_bytes())
        .collect();
    let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: &bytes,
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let size = 29 * 16;
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let out = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let read = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
    let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 1,
                resource: params.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: out.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&out, 0, &read, 0, size);
    queue.submit(Some(encoder.finish()));
    let slice = read.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    rx.recv().unwrap().unwrap();
    let data = slice.get_mapped_range().unwrap();
    data.chunks_exact(16)
        .map(|row| {
            std::array::from_fn(|i| f32::from_ne_bytes(row[4 * i..4 * i + 4].try_into().unwrap()))
        })
        .collect()
}
