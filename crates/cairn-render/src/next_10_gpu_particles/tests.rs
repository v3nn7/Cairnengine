use super::emitter::{Clock, PackedEmitter};
use super::*;
use glam::{Vec3, Vec4};

#[test]
fn validate_shaders_and_storage_strides() {
    crate::shader_check::validate_wgsl_source(SIMULATION_WGSL, "particle simulation").unwrap();
    crate::shader_check::validate_wgsl_source(BILLBOARD_WGSL, "particle billboard").unwrap();
    let module = naga::front::wgsl::parse_str(SIMULATION_WGSL).unwrap();
    for (name, expected) in [
        ("Emitter", size_of::<PackedEmitter>()),
        ("Particle", 64),
        ("Slot", 8),
    ] {
        let ty = module
            .types
            .iter()
            .find(|(_, ty)| ty.name.as_deref() == Some(name))
            .unwrap()
            .1;
        let naga::TypeInner::Struct { span, .. } = &ty.inner else {
            panic!("{name}")
        };
        assert_eq!(*span as usize, expected, "{name}");
    }
    assert_eq!(size_of::<Counters>(), 32);
}

#[test]
fn budget_rejects_unavailable_resources() {
    let mut limits = wgpu::Limits::default();
    let mut budget = Budget::default();
    assert!(budget.validate(0, &limits).is_err());
    assert!(budget.validate(MAX_EMITTERS + 1, &limits).is_err());
    assert!(budget.validate(MAX_EMITTERS, &limits).is_ok());
    budget.capacity = 0;
    assert!(budget.validate(1, &limits).is_err());
    budget.capacity = MAX_PARTICLES + 1;
    assert!(budget.validate(1, &limits).is_err());
    budget.capacity = 65;
    limits.max_compute_workgroups_per_dimension = 1;
    assert!(budget.validate(1, &limits).is_err());
    limits.max_compute_workgroups_per_dimension = 2;
    limits.max_storage_buffers_per_shader_stage = 4;
    assert!(budget.validate(1, &limits).is_err());
}

#[test]
fn emission_fraction_pause_burst_clear_and_overflow() {
    let mut clock = Clock::default();
    let mut e = Emitter {
        emitting: true,
        emission_rate: 2.5,
        ..Default::default()
    };
    assert_eq!(clock.pack(&e, 0.2).limits[1], 0);
    e.emitting = false;
    e.burst = 3;
    assert_eq!(clock.pack(&e, 2.0).limits[1], 3);
    e.burst = 0;
    e.emitting = true;
    assert_eq!(clock.pack(&e, 0.2).limits[1], 1);
    assert_eq!(clock.pack(&e, 0.2).limits[1], 0);
    e.restart = Restart::Clear;
    let packed = clock.pack(&e, 0.2);
    assert_eq!(packed.limits[1], 0);
    assert_eq!(packed.random[2], 4);
    e.restart = Restart::Reset;
    assert_eq!(clock.pack(&e, 0.2).random[2], 0);
    e.restart = Restart::Continue;
    e.emission_rate = f32::MAX;
    assert_eq!(clock.pack(&e, 2.0).limits[1], u32::MAX);
    assert_eq!(clock.fraction, 0.0);
    e.emission_rate = 1.0;
    assert_eq!(clock.pack(&e, 0.1).limits[1], 0);
}

#[test]
fn pack_matches_cpu_environment_and_gradient_rules() {
    let mut clock = Clock::default();
    let mut e = Emitter {
        ground: Some((2.0, 1.5)),
        spawn_half_extents: Vec3::new(2.0, -1.0, 5.0),
        wind_velocity: Vec3::NAN,
        gradient: Gradient::new([(0.3, Vec4::ONE), (0.6, Vec4::ZERO)]).unwrap(),
        ..Default::default()
    };
    let packed = clock.pack(&e, 0.1);
    assert_eq!(packed.extents_life, [2.0, 0.0, 5.0, 1e-4]);
    assert_eq!(packed.plane[1], 1.0);
    assert_eq!(packed.forward_cos, [0.0, 1.0, 0.0, 1.0]);
    assert_eq!(packed.wind_speed, [0.0; 4]);
    assert_eq!(&packed.times[..2], &[0.3, 0.6]);
    e.ground = Some((f32::INFINITY, 0.5));
    e.spawn_half_extents = Vec3::NAN;
    let packed = clock.pack(&e, 0.1);
    assert!(packed.plane[1] < 0.0);
    assert_eq!(&packed.extents_life[..3], &[0.0; 3]);
    assert!(Gradient::new([(0.2, Vec4::ONE), (0.1, Vec4::ZERO)]).is_err());
    assert!(Gradient::new([(0.1, Vec4::ZERO); MAX_STOPS + 1]).is_err());
}

#[test]
#[ignore = "requires a native compute + indirect GPU adapter"]
fn headless_dispatch_recycles_and_draws_with_depth() -> anyhow::Result<()> {
    use wgpu::util::DeviceExt;
    let gpu = crate::HeadlessGpu::new()?;
    let device = &gpu.device;
    let camera = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Test CameraUniform prefix"),
        contents: bytemuck::cast_slice(&[glam::Mat4::IDENTITY; 2]),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let mut system = GpuParticles::new(
        &gpu.adapter,
        device,
        &camera,
        3,
        Budget {
            capacity: 67,
            max_spawns_per_step: 65,
        },
    )?;
    let mut encoder = device.create_command_encoder(&Default::default());
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Particle test snapshots"),
        size: 1088,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let snapshot = |encoder: &mut wgpu::CommandEncoder, system: &GpuParticles, offset| {
        encoder.copy_buffer_to_buffer(system.counters(), 0, &readback, offset, 56);
        encoder.copy_buffer_to_buffer(system.instances(), 0, &readback, offset + 64, 64);
    };
    let base = Emitter {
        max_particles: 1,
        min_lifetime: 1.0,
        start_size: 1.0,
        origin: Vec3::new(0.0, 0.0, 0.5),
        ..Default::default()
    };
    let mut slots = [
        Emitter {
            max_particles: 66,
            burst: 200,
            min_lifetime: 0.5,
            origin: Vec3::new(0.0, -1.0, 0.5),
            direction: -Vec3::Y,
            min_speed: 2.0,
            ground: Some((0.0, 0.5)),
            gravity: -2.0 * Vec3::Y,
            wind_velocity: 2.0 * Vec3::X,
            drag: 2.0,
            fade_out: true,
            gradient: Gradient::new([
                (0.0, Vec4::ONE),
                (0.5, Vec4::new(0.25, 0.25, 0.75, 0.8)),
                (1.0, Vec4::ZERO),
            ])?,
            ..base
        },
        Emitter { burst: 4, ..base },
        Emitter {
            max_particles: 2,
            ..base
        },
    ];
    assert!(system.step(&mut encoder, 0.1, &mut slots[..2]).is_err());
    assert!(!system.step(&mut encoder, f32::NAN, &mut slots)?);
    assert_eq!(slots[0].burst, 200);
    system.step(&mut encoder, 0.25, &mut slots)?;
    assert_eq!(slots[0].burst, 0);
    snapshot(&mut encoder, &system, 0);

    // 65 survivors across two workgroups. Only two slots left in the global pool.
    slots[1].burst = 4;
    slots[2].burst = 8;
    system.step(&mut encoder, 0.25, &mut slots)?;
    snapshot(&mut encoder, &system, 128);

    // All 65 expire together. Slot 2 has priority, then slot 0 gets the remaining 63.
    slots[2].restart = Restart::Reset;
    slots[2].burst = 2;
    slots[0].burst = 100;
    system.step(&mut encoder, 0.25, &mut slots)?;
    snapshot(&mut encoder, &system, 256);

    // Reassign every slot, then draw just one instance at z=0.5.
    slots = [Emitter {
        restart: Restart::Reset,
        ..base
    }; 3];
    slots[1].burst = 1;
    system.step(&mut encoder, 0.1, &mut slots)?;
    encoder.copy_buffer_to_buffer(system.counters(), 0, &readback, 384, 56);

    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Particle test HDR"),
        size: wgpu::Extent3d {
            width: 8,
            height: 8,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: crate::experimental_postfx::SCENE_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let depth = crate::DepthTexture::new(device, 8, 8, "Particle test depth");
    for (z, offset) in [(1.0, 448), (0.1, 456)] {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth.view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(z),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        system.draw(&mut pass);
        drop(pass);
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 4, y: 4, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset,
                    ..Default::default()
                },
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
    }
    // Lower the live cap to one and then zero. Restarting from the empty
    // indirect dispatch must still run allocation, replay and spawn.
    let replay = Emitter {
        seed: 0,
        restart: Restart::Reset,
        burst: 3,
        max_particles: 3,
        spawn_half_extents: Vec3::new(1.0, 2.0, 3.0),
        ..base
    };
    slots[0] = replay;
    slots[1].restart = Restart::Clear;
    system.step(&mut encoder, 0.1, &mut slots)?;
    snapshot(&mut encoder, &system, 512);
    encoder.copy_buffer_to_buffer(system.instances(), 64, &readback, 640, 64);
    slots[0].max_particles = 1;
    slots[0].burst = 10;
    system.step(&mut encoder, 0.1, &mut slots)?;
    encoder.copy_buffer_to_buffer(system.counters(), 0, &readback, 704, 56);
    slots[0].max_particles = 0;
    system.step(&mut encoder, 0.1, &mut slots)?;
    encoder.copy_buffer_to_buffer(system.counters(), 0, &readback, 768, 56);
    for (seed, offset) in [(0, 832), (1, 960)] {
        slots[0] = Emitter { seed, ..replay };
        system.step(&mut encoder, 0.1, &mut slots)?;
        snapshot(&mut encoder, &system, offset);
    }
    gpu.queue.submit([encoder.finish()]);
    let slice = readback.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        tx.send(r).unwrap();
    });
    device.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv()??;
    let bytes = slice.get_mapped_range()?;
    let words: &[u32] = bytemuck::cast_slice(&bytes);
    for (start, expected, live) in [
        (0, [65, 0, 65, 139], [65, 0, 0]),
        (32, [67, 65, 2, 10], [65, 1, 1]),
        (64, [66, 1, 65, 37], [63, 1, 2]),
        (96, [1, 0, 1, 0], [0, 1, 0]),
        (128, [3, 0, 3, 0], [3, 0, 0]),
        (176, [1, 1, 0, 10], [1, 0, 0]),
        (192, [0, 0, 0, 0], [0, 0, 0]),
        (208, [3, 0, 3, 0], [3, 0, 0]),
        (240, [3, 0, 3, 0], [3, 0, 0]),
    ] {
        let w = &words[start..];
        assert_eq!([w[0], w[2], w[3]], [6, 0, 0]);
        assert_eq!([w[1], w[4], w[5], w[6]], expected);
        assert_eq!([w[8], w[10], w[12]], live);
    }
    let f: &[f32] = bytemuck::cast_slice(&bytes);
    assert_eq!(&f[16..20], &[0.0, 0.0, 0.5, 1.0]);
    assert_eq!(f[25], 1.0); // ground rebound on birth
    for (&actual, expected) in f[48..61].iter().zip([
        0.25, 0.0625, 0.5, 0.5, 0.25, 0.25, 0.75, 0.4, 1.0, 0.25, 0.0, 0.5, 0.25,
    ]) {
        assert!((actual - expected).abs() < 1e-5, "{actual} vs {expected}");
    }
    assert_ne!(&bytes[448..454], &[0; 6], "visible HDR center");
    assert_eq!(&bytes[456..462], &[0; 6], "occluded HDR center");
    assert_eq!(&bytes[576..640], &bytes[896..960], "seed reset");
    assert_ne!(&bytes[576..588], &bytes[1024..1036], "different seeds");
    assert_ne!(&bytes[640..652], &bytes[1024..1036], "no seed permutation");
    assert!(
        Vec3::from_slice(&f[144..147])
            .abs()
            .cmple(replay.spawn_half_extents)
            .all()
    );
    Ok(())
}
