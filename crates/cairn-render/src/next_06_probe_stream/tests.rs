use super::*;
use crate::experimental_transport::{self as transport, Hit, Quality};

fn config() -> Config {
    Config {
        radius: 1,
        side: 2,
        layers: 2,
        first_y: -0.5,
        warm_pages: 3,
    }
}

fn setup(config: Config) -> (WorldStreaming, ProbeStream, Baker) {
    let mut world = WorldStreaming::new(2.0, 1);
    world.update(Vec3::ZERO);
    let mut stream = ProbeStream::new(config, &world, u64::MAX).unwrap();
    stream.sync(&world, 1, |_| Some(1)).unwrap();
    let baker = Baker::new(Quality::Preview, None).unwrap();
    (world, stream, baker)
}

// The two planes split the world into known constant irradiance regions.
// Their intersection at X=Z=0 is also a physical page wrap on both axes.
struct Regions;

impl Scene for Regions {
    fn trace(&self, origin: Vec3, dir: Vec3) -> Option<Hit> {
        let emission = if origin.x < 0.0 {
            Vec3::X
        } else if origin.z < 0.0 {
            Vec3::Y
        } else {
            Vec3::Z
        };
        Some(Hit {
            distance: 10.0,
            normal: -dir,
            diffuse: Vec3::ZERO,
            emission,
        })
    }
    fn sky(&self, _: Vec3) -> Vec3 {
        Vec3::ZERO
    }
}

fn flush(stream: &mut ProbeStream, budget: u64) -> Upload {
    let len = stream.byte_len();
    stream
        .flush(budget, |offset, bytes| {
            assert_eq!(offset % 4, 0);
            assert_eq!(bytes.len() % 4, 0);
            assert!(offset + bytes.len() as u64 <= len);
        })
        .unwrap()
}

#[test]
fn geometry_binding_and_world_checks_are_transactional() {
    let (mut world, mut stream, baker) = setup(config());
    for bad in [
        Config {
            radius: u32::MAX,
            ..config()
        },
        Config {
            layers: u32::MAX,
            ..config()
        },
        Config {
            side: 1,
            ..config()
        },
        Config {
            first_y: f32::NAN,
            ..config()
        },
    ] {
        assert!(ProbeStream::new(bad, &world, u64::MAX).is_err());
    }
    assert_eq!(stream.metadata_bytes(), 32 + 10 * 8);
    assert_eq!(stream.byte_len(), 112 + 72 * PROBE_BYTES);
    assert!(ProbeStream::new(config(), &world, stream.byte_len()).is_ok());
    assert!(matches!(
        ProbeStream::new(config(), &world, stream.byte_len() - 1),
        Err(GridError::BindingTooLarge)
    ));
    stream.bake(3, &baker, &Regions).unwrap();
    let before = stream.progress();
    world.update(Vec3::splat(f32::MAX));
    assert_eq!(
        stream.sync(&world, 9, |_| Some(2)),
        Err(GridError::InvalidGeometry)
    );
    let wrong = WorldStreaming::new(4.0, 0);
    assert_eq!(
        stream.sync(&wrong, 9, |_| Some(2)),
        Err(GridError::InvalidGeometry)
    );
    assert_eq!(stream.progress(), before);
}

#[test]
fn budgeted_prefix_is_byte_exact_and_idle_frames_write_nothing() {
    let (world, mut stream, baker) = setup(config());
    let mut bytes = vec![0xcd; stream.byte_len() as usize];
    assert_eq!(stream.bake(0, &baker, &Regions).unwrap(), 0);
    assert_eq!(stream.bake(10, &baker, &Regions).unwrap(), 10);
    assert_eq!(stream.progress().pending_bake, 62);
    let write = |offset: u64, data: &[u8]| {
        let i = offset as usize;
        bytes[i..i + data.len()].copy_from_slice(data);
    };
    let result = stream.flush(4 * PROBE_BYTES - 1, write).unwrap();
    assert_eq!(
        result,
        Upload {
            probe_bytes: 3 * PROBE_BYTES,
            metadata_bytes: 112,
            writes: 2
        }
    );
    assert_eq!(stream.progress().pending_upload, 7);
    let table: &[[u32; 2]] = bytemuck::cast_slice(&bytes[..112]);
    assert_eq!(table[4 + 4], [0, 3]); // center is first despite negative neighbors
    let mut dense = Grid::new(Vec3::new(0.5, -0.5, 0.5), 1.0, UVec3::splat(2), 4096).unwrap();
    dense.update(0..3, &baker, &Regions).unwrap();
    let end = 112 + 3 * PROBE_BYTES as usize;
    assert_eq!(&bytes[112..end], dense.probe_bytes(0..3).unwrap().1);
    assert!(bytes[end..].iter().all(|&byte| byte == 0xcd));
    assert_eq!(flush(&mut stream, 0), Upload::default());
    assert_eq!(flush(&mut stream, u64::MAX).probe_bytes, 7 * PROBE_BYTES);
    stream.sync(&world, 1, |_| Some(1)).unwrap();
    assert_eq!(flush(&mut stream, u64::MAX), Upload::default());
    stream.reset_uploads();
    assert_eq!(stream.progress().pending_upload, 10);
    assert_eq!(flush(&mut stream, u64::MAX).probe_bytes, 10 * PROBE_BYTES);
}

#[test]
fn negative_crossing_retains_six_pages_and_backtracking_uses_warm_cache() {
    let (mut world, mut stream, baker) = setup(config());
    assert_eq!(stream.bake(usize::MAX, &baker, &Regions).unwrap(), 72);
    flush(&mut stream, u64::MAX);
    let old = stream.metadata.clone();
    world.update(Vec3::new(-0.1, 0.0, 0.0));
    stream.sync(&world, 1, |_| Some(1)).unwrap();
    assert_eq!(
        stream.progress(),
        Progress {
            active_pages: 9,
            warm_pages: 3,
            pending_bake: 24,
            pending_upload: 0,
            published: 48,
        }
    );
    assert_eq!(flush(&mut stream, u64::MAX).writes, 1);
    for row in 0..3 {
        let i = 4 + row * 3;
        assert_eq!(stream.metadata[i][1], 0);
        assert_eq!(stream.metadata[i + 1..i + 3], old[i..i + 2]);
    }
    assert_eq!(stream.bake(usize::MAX, &baker, &Regions).unwrap(), 24);
    assert_eq!(flush(&mut stream, u64::MAX).probe_bytes, 24 * PROBE_BYTES);
    world.update(Vec3::ZERO);
    stream.sync(&world, 1, |_| Some(1)).unwrap();
    assert_eq!(stream.bake(usize::MAX, &baker, &Regions).unwrap(), 0);
    assert_eq!(flush(&mut stream, u64::MAX).probe_bytes, 24 * PROBE_BYTES);
    assert_eq!(stream.metadata, old);
}

#[test]
fn partial_warm_pages_resume_and_oldest_inactive_page_is_evicted() {
    let (mut world, mut stream, baker) = setup(Config {
        radius: 0,
        warm_pages: 1,
        ..config()
    });
    stream.bake(5, &baker, &Regions).unwrap();
    flush(&mut stream, u64::MAX);
    let mut move_to = |stream: &mut ProbeStream, x| {
        world.update(Vec3::new(x, 0.0, 0.0));
        stream.sync(&world, 1, |_| Some(1)).unwrap();
        assert!(stream.progress().warm_pages <= 1);
    };
    move_to(&mut stream, 2.5);
    stream.bake(8, &baker, &Regions).unwrap();
    move_to(&mut stream, 0.0);
    assert_eq!(stream.progress().pending_upload, 5);
    assert_eq!(stream.bake(8, &baker, &Regions).unwrap(), 3);
    move_to(&mut stream, 4.5);
    stream.bake(8, &baker, &Regions).unwrap();
    move_to(&mut stream, 2.5);
    assert_eq!(stream.progress().pending_bake, 8);
}

#[test]
fn edits_missing_snapshots_and_force_unload_mask_stale_slots_at_zero_budget() {
    let (mut world, mut stream, baker) = setup(config());
    stream.bake(72, &baker, &Regions).unwrap();
    flush(&mut stream, u64::MAX);
    stream
        .sync(&world, 1, |c| match (c.x, c.z) {
            (0, 0) => Some(2),
            (1, 0) => None,
            _ => Some(1),
        })
        .unwrap();
    assert_eq!(stream.progress().pending_bake, 8);
    assert_eq!(stream.progress().published, 56);
    assert_eq!(flush(&mut stream, 0).writes, 1);
    assert_eq!(stream.metadata[8][1], 0);
    assert_eq!(stream.metadata[9][1], 0);
    stream.sync(&world, 2, |_| Some(1)).unwrap();
    assert_eq!(stream.progress().warm_pages, 0);
    assert_eq!(stream.progress().pending_bake, 72);
    assert_eq!(flush(&mut stream, 0).writes, 1);
    assert!(stream.metadata[4..].iter().all(|entry| entry[1] == 0));
    stream.bake(8, &baker, &Regions).unwrap();
    flush(&mut stream, u64::MAX);
    world.force_unload_all();
    stream
        .sync(&world, 2, |_| panic!("no chunk loaded"))
        .unwrap();
    assert_eq!(stream.progress().active_pages, 0);
    assert_eq!(flush(&mut stream, 0).writes, 1);
    assert!(stream.metadata[4..].iter().all(|entry| entry[1] == 0));
}

#[test]
fn shader_composes_with_forward_and_matches_host_storage() {
    use naga::valid::{Capabilities, ValidationFlags, Validator};
    for radius in [0, 1, 2] {
        let (_, stream, _) = setup(Config { radius, ..config() });
        let forward = include_str!("../shader.wgsl");
        let source = format!(
            "{forward}\n{}\n{}",
            stream.wgsl().unwrap(),
            transport::SUN_WGSL
        );
        let module = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        Validator::new(ValidationFlags::all(), Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        let (_, global) = module
            .global_variables
            .iter()
            .find(|(_, g)| g.name.as_deref() == Some("transport_grid"))
            .unwrap();
        let binding = global.binding.as_ref().unwrap();
        assert_eq!(
            (binding.group, binding.binding),
            (transport::BIND_GROUP, transport::BINDING)
        );
        let naga::TypeInner::Struct { members, .. } = &module.types[global.ty].inner else {
            panic!()
        };
        assert_eq!(members[2].offset as u64, transport::HEADER_BYTES);
        assert_eq!(members[3].offset as u64, stream.metadata_bytes());
        let naga::TypeInner::Array { stride, .. } = module.types[members[3].ty].inner else {
            panic!()
        };
        assert_eq!(stride as u64, PROBE_BYTES);
        let wgpu::BindingType::Buffer {
            min_binding_size, ..
        } = stream.layout_entry().ty
        else {
            panic!()
        };
        assert_eq!(
            min_binding_size.unwrap().get(),
            stream.metadata_bytes() + PROBE_BYTES
        );
    }
}

#[test]
#[ignore = "requires a headless wgpu adapter"]
fn gpu_interpolates_across_ring_wrap_and_masks_teleported_pages() {
    let (mut world, mut stream, baker) = setup(config());
    let gpu = crate::context::HeadlessGpu::new().unwrap();
    let (device, queue) = (&gpu.device, &gpu.queue);
    let probes = stream.create_buffer(device).unwrap();
    let source = stream.wgsl().unwrap()
        + r#"
        @group(0) @binding(0) var<storage, read_write> result: array<vec4<f32>, 5>;
        @compute @workgroup_size(1)
        fn read_probes(@builtin(global_invocation_id) gid: vec3<u32>) {
            let points = array<vec3<f32>, 5>(
                vec3<f32>(0.0), vec3<f32>(0.5, 0.0, 0.5), vec3<f32>(-0.5, 0.0, -0.5),
                vec3<f32>(-5.5, 0.0, 0.5), vec3<f32>(-4.5, 0.0, 1.5));
            let up = vec3<f32>(0.0, 1.0, 0.0);
            let rgb = transport_diffuse(points[gid.x], up, up, vec3<f32>(0.125));
            result[gid.x] = vec4<f32>(rgb, 1.0);
        }
    "#;
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("read_probes"),
        compilation_options: Default::default(),
        cache: None,
    });
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 5 * 16,
        mapped_at_creation: false,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    });
    let bind = |group, binding, buffer: &wgpu::Buffer| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(group),
            entries: &[wgpu::BindGroupEntry {
                binding,
                resource: buffer.as_entire_binding(),
            }],
        })
    };
    let inputs = bind(transport::BIND_GROUP, transport::BINDING, &probes);
    let outputs = bind(0, 0, &output);
    let sample = || {
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &outputs, &[]);
            pass.set_bind_group(transport::BIND_GROUP, &inputs, &[]);
            pass.dispatch_workgroups(5, 1, 1);
        }
        queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        wgpu::util::DownloadBuffer::read_buffer(device, queue, &output.slice(..), move |r| {
            let samples = bytemuck::pod_read_unaligned::<[[f32; 4]; 5]>(&r.unwrap());
            tx.send(samples).unwrap();
        });
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        rx.recv().unwrap().map(|v| Vec3::from_slice(&v))
    };
    let close = |got: Vec3, want| assert!(got.abs_diff_eq(want, 0.0001), "{got:?} != {want:?}");
    stream.bake(72, &baker, &Regions).unwrap();
    stream.upload(queue, &probes, u64::MAX).unwrap();
    let colors = sample();
    close(colors[0], Vec3::new(0.5, 0.25, 0.25));
    close(colors[1], Vec3::Z);
    close(colors[2], Vec3::X);
    // A jump by one entire window recycles the same physical slot.
    world.update(Vec3::new(-5.5, 0.0, 0.5));
    stream.sync(&world, 1, |_| Some(1)).unwrap();
    stream.upload(queue, &probes, 0).unwrap();
    let fallback = Vec3::splat(0.125);
    for color in sample() {
        close(color, fallback);
    }
    stream.bake(8, &baker, &Regions).unwrap();
    stream.upload(queue, &probes, PROBE_BYTES).unwrap();
    let partial = sample();
    close(partial[3], Vec3::X);
    close(partial[4], fallback);
    stream.upload(queue, &probes, u64::MAX).unwrap();
    close(sample()[4], Vec3::X);
    eprintln!(
        "Seam {:?}, first upload {:?}, masked suffix {:?}",
        colors[0], partial[3], partial[4]
    );
}
