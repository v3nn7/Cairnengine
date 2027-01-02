use super::*;

fn body(id: u64, at: Vec3, size: Vec3) -> Body {
    Body {
        id,
        world: Mat4::from_translation(at) * Mat4::from_scale(size),
        bounds: (Vec3::splat(-0.5), Vec3::splat(0.5)),
        eyes: false,
    }
}

#[test]
fn only_what_moves_presses_and_walkers_leave_single_steps() {
    let mut tracks = Tracks::default();
    let now = Instant::now();
    let dt = 1.0 / 60.0;
    let crate_at = |x: f32| body(1, Vec3::new(x, 0.3, 0.0), Vec3::splat(0.6));
    assert!(
        tracks.follow(&[crate_at(0.0)], dt, now).is_empty(),
        "it stood there before"
    );
    assert!(
        tracks
            .follow(&[crate_at(0.0)], dt, now + Duration::from_secs(1))
            .is_empty()
    );
    let pushed = tracks.follow(&[crate_at(0.02)], dt, now + Duration::from_secs(2));
    assert_eq!(pushed.len(), 1);
    assert!((pushed[0].0.speed - 1.2).abs() < 0.01);
    // Something new falls into the snow.
    let both = [crate_at(0.02), body(2, Vec3::ONE, Vec3::ONE)];
    assert_eq!(
        tracks.follow(&both, dt, now + Duration::from_secs(3)).len(),
        1
    );

    let mut tracks = Tracks::default();
    let mut steps: Vec<(Press, Vec3)> = Vec::new();
    for i in 0..600 {
        let eyes = Body {
            eyes: true,
            ..body(9, Vec3::new(0.0, 1.7, i as f32 * 0.02), Vec3::ONE)
        };
        steps.extend(tracks.follow(&[eyes], dt, now));
    }
    assert_eq!(steps.len(), (599.0f32 * 0.02 / STRIDE) as usize);
    // Left and right take turns, on the ground.
    assert!(steps.windows(2).all(|s| s[0].1.x * s[1].1.x < 0.0));
    assert!(steps.iter().all(|s| (s.1.y - 0.055).abs() < 1e-4));
    let jump = Body {
        eyes: true,
        ..body(9, Vec3::new(50.0, 1.7, 0.0), Vec3::ONE)
    };
    assert!(tracks.follow(&[jump], dt, now).is_empty());
}

#[test]
fn windows_follow_in_steps_of_the_grid() {
    let mut low = None;
    assert!(settle(&mut low, Vec2::new(3.0, -7.0), SIDE, 12, 3.0));
    let first = low.unwrap();
    assert_eq!(first % 12, IVec2::ZERO);
    assert!(!settle(&mut low, Vec2::new(5.0, -8.0), SIDE, 12, 3.0));
    assert!(settle(&mut low, Vec2::new(7.0, -7.0), SIDE, 12, 3.0));
    assert_eq!((low.unwrap() - first) % 12, IVec2::ZERO);
}

#[test]
fn the_shader_is_valid_and_matches_the_host() {
    crate::shader_check::validate_wgsl_source(WGSL, "cairn_physics.wgsl").unwrap();
    assert!(WGSL.contains(&format!("const SIDE:i32={SIDE};")));
    assert_eq!((size_of::<Params>(), size_of::<Press>()), (80, 96));
}

fn flat(depth: f32) -> Arc<Ground> {
    let size = [160, 160];
    Arc::new(Ground {
        low: Vec2::splat(-20.0),
        cell: 0.25,
        size,
        base: vec![0.0; 160 * 160],
        top: vec![depth; 160 * 160],
        vertices: Vec::new(),
        lying: 0,
        origin: Vec3::ZERO,
    })
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn a_dragged_crate_leaves_a_trench_with_raised_sides_and_no_steep_walls() {
    let instance = wgpu::Instance::default();
    let adapter =
        pollster::block_on(instance.request_adapter(&Default::default())).expect("adapter");
    let (device, queue) =
        pollster::block_on(adapter.request_device(&Default::default())).expect("device");
    let bytes = (POINTS * POINTS * 24) as u64;
    let store = || {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        })
    };
    let meshes: [[wgpu::Buffer; 2]; 2] = std::array::from_fn(|_| std::array::from_fn(|_| store()));
    let depth = 0.3;
    let ground = flat(depth);
    let mut snow = CairnPhysics::default();
    let mut frame = |x: f32| {
        // The simulation uses real time.
        std::thread::sleep(Duration::from_millis(8));
        let mut encoder = device.create_command_encoder(&Default::default());
        let outcome = snow.step(
            &device,
            &queue,
            &mut encoder,
            [(7, &ground)].into_iter(),
            &[body(1, Vec3::new(x, 0.35, 0.0), Vec3::new(0.6, 0.6, 0.6))],
            Vec3::new(0.0, 1.7, 0.0),
            Vec3::ZERO,
            |_, _| meshes.clone(),
        );
        queue.submit([encoder.finish()]);
        outcome.active
    };
    assert!(!frame(-1.5), "nothing happens before the first touch");
    for i in 0..=120 {
        frame(-1.5 + i as f32 * 0.025);
    }
    for _ in 0..90 {
        assert!(frame(1.5));
    }
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: bytes,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(&meshes[0][0], 0, &read, 0, bytes);
    queue.submit([encoder.finish()]);
    read.slice(..)
        .map_async(wgpu::MapMode::Read, |r| r.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let data = read.slice(..).get_mapped_range().unwrap();
    let points: &[[f32; 6]] = bytemuck::cast_slice(&data);
    let n = POINTS as usize;
    let near = |x: f32, z: f32| {
        let d = |p: &&[f32; 6]| (p[0] - x).hypot(p[2] - z);
        points.iter().min_by(|a, b| d(a).total_cmp(&d(b))).unwrap()
    };
    // The crate reaches down to 5 cm above the ground.
    let trench = near(0.0, 0.0)[1];
    assert!((0.03..0.12).contains(&trench), "trench at {trench}");
    let highest = (28..50)
        .map(|i| near(0.0, i as f32 * 0.01)[1])
        .fold(0.0, f32::max);
    assert!(highest > depth + 0.02, "side at {highest}");
    assert!(
        (near(0.0, 2.5)[1] - depth).abs() < 0.01,
        "far away nothing moved"
    );
    for z in 8..n - 8 {
        for x in 8..n - 8 {
            let (a, b) = (points[z * n + x], points[z * n + x + 1]);
            assert!(a.iter().all(|v| v.is_finite()));
            let steep = (a[1] - b[1]).abs() / CELL;
            assert!(steep < 4.5, "a wall of {steep} at {} {}", a[0], a[2]);
        }
    }
}
