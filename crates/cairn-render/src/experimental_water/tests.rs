use super::*;

#[test]
fn current_follows_the_generated_river_and_does_not_replace_authored_waves() {
    let (pool, settings) = authored_patch(-10., [52., 0.], [54., 326.]);
    let mut authored = WaterUniform::new(&pool, &settings, 1.);
    authored.set_rain(0.7, 1.);
    assert_eq!(authored.waves[1].amplitude[2..], [0.; 2]);
    let mut channel = authored;
    channel.set_river(1., true);
    assert_eq!(channel.waves[4].amplitude[2], 1.);
    assert_eq!(channel.waves[1].amplitude[2], 1.);
    assert_eq!(channel.waves[0].amplitude, authored.waves[0].amplitude);
    for (a, b) in channel.waves.iter().zip(&authored.waves) {
        assert_eq!(a.amplitude[..2], b.amplitude[..2]);
        assert_eq!(a.phase, b.phase);
    }
    let a = channel.waves[2].amplitude;
    let b = channel.waves[3].amplitude;
    for z in [-145_f32, -80., 0., 24., 67., 145.] {
        let x = channel.patch_xz[0] + a[2] * (z * a[3]).sin() + b[2] * (z * b[3]).cos();
        assert!(cairn_scene::forest::bank(x, z) < 0.0001);
    }
    let initial = channel.waves[1].amplitude[3];
    channel.set_river(1.05, false);
    assert_eq!(channel.waves[4].amplitude[2], 0.);
    assert_ne!(initial, channel.waves[1].amplitude[3]);
    channel.set_river(f64::NAN, true);
    assert_eq!(channel.waves[1].amplitude[3], 0.);
}

#[test]
fn mirror_strip_shares_the_rain_clock_without_changing_it() {
    let (pool, settings) = authored_patch(-10., [52., 0.], [54., 326.]);
    let mut u = WaterUniform::new(&pool, &settings, 1.);
    u.set_rain(0.99, 1234.);
    u.set_river(1., true);
    let before = u;
    for rows in [0..1, 0..432, 43..383, 700..1280, 4094..4095] {
        u.set_mirror_rows(rows.clone());
        let n = u.waves[5].amplitude[3] as u32;
        assert_eq!((n & 4095)..(n >> 12), rows);
        u.waves[5].amplitude[3] = 0.;
        assert_eq!(bytemuck::bytes_of(&u), bytemuck::bytes_of(&before));
    }
}

#[test]
fn transport_clocks_preserve_displacement_wakes_and_rain() {
    let (pool, settings) = authored_patch(-10., [52., 0.], [54., 326.]);
    let mut before = WaterUniform::new(&pool, &settings, 1.);
    before.set_rain(0.7, 1.);
    before.set_river(1., true);
    for time in [-0.35, 0., 1.7, 2.8, 1e9 + 0.003, f64::NAN, f64::INFINITY] {
        let mut u = before;
        u.set_current(time);
        let t = if time.is_finite() { time } else { 0. };
        assert_eq!(u.waves[6].amplitude[2], 1.);
        assert!((u.waves[6].amplitude[3] as f64 - t.rem_euclid(2.8) / 2.8).abs() < 1e-6);
        assert!((u.waves[7].amplitude[2] as f64 - t.rem_euclid(1.7) / 1.7).abs() < 1e-6);
        assert!(u.waves[7].amplitude[3].is_finite());
        for (i, (a, b)) in before.waves.iter().zip(&u.waves).enumerate() {
            let count = if i < 6 { 4 } else { 2 };
            assert_eq!(a.amplitude[..count], b.amplitude[..count]);
            assert_eq!(a.phase, b.phase);
        }
    }
}

#[test]
fn rain_preserves_the_wave_displacements_and_dry_default() {
    let (pool, settings) = authored_patch(0., [0.; 2], [12., 100.]);
    let dry = WaterUniform::new(&pool, &settings, 4.);
    assert_eq!(dry.waves[0].amplitude[2], 0.);
    let mut wet = dry;
    wet.set_rain(1.7, 4.);
    assert_eq!(wet.waves[0].amplitude[2], 1.);
    assert!((wet.waves[0].amplitude[3] - 0.4).abs() < 1e-5);
    for (a, b) in wet.waves.iter().zip(&dry.waves) {
        assert_eq!(&a.amplitude[..2], &b.amplitude[..2]);
        assert_eq!(a.phase, b.phase);
    }
}

#[test]
fn rain_events_keep_their_centres_across_clock_wraps() {
    let (pool, settings) = authored_patch(0., [0.; 2], [12., 100.]);
    let clock = |time| {
        let mut wet = WaterUniform::new(&pool, &settings, 0.);
        wet.set_rain(1., time);
        (wet.waves[0].amplitude[3], wet.waves[5].amplitude[2])
    };
    assert_eq!(clock(0.), (0., 0.));
    assert_eq!(clock(0.625), (0., 1.));
    assert_eq!(clock(640.), clock(0.));
    assert_eq!(clock(f64::NAN), clock(0.));
    // At a global reset, any site already partway through its own
    // cycle must stay on the same hit until its individual reset.
    let site = |time: f64| {
        let (phase, cycle) = clock(time);
        (cycle + (phase + 0.37).floor()) % 1024.
    };
    for boundary in [0., 0.625, 640., 32000.] {
        assert_eq!(site(boundary - 0.0001), site(boundary + 0.0001));
        assert_ne!(site(boundary), site(boundary + 0.625));
    }
}

#[test]
fn river_shader_uses_existing_cascade_and_mist_uniforms() {
    let source = river_source();
    let module = naga::front::wgsl::parse_str(&source)
        .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
    for (name, bytes) in [
        ("CsmUniform", crate::next_05_cascade_shadow::UNIFORM_BYTES),
        ("MistFrame", 32),
    ] {
        let (_, ty) = module
            .types
            .iter()
            .find(|(_, t)| t.name.as_deref() == Some(name))
            .unwrap();
        let naga::TypeInner::Struct { span, .. } = &ty.inner else {
            panic!("missing {name}")
        };
        assert_eq!(u64::from(*span), bytes);
    }
    for name in ["fs_river", "fs_river_planar"] {
        assert!(module.entry_points.iter().any(|entry| entry.name == name));
    }
}

#[test]
fn shader_and_uniform_layout_match() {
    let module = naga::front::wgsl::parse_str(WATER_WGSL)
        .unwrap_or_else(|err| panic!("{}", err.emit_to_string(WATER_WGSL)));
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    );
    validator
        .validate(&module)
        .unwrap_or_else(|err| panic!("{}", err.emit_to_string(WATER_WGSL)));

    let (_, ty) = module
        .types
        .iter()
        .find(|(_, t)| t.name.as_deref() == Some("Water"))
        .unwrap();
    let naga::TypeInner::Struct { members, span } = &ty.inner else {
        panic!("Water struct missing")
    };
    assert_eq!(*span as usize, size_of::<WaterUniform>());
    assert_eq!(size_of::<WaterUniform>(), 448);
    assert_eq!(align_of::<WaterUniform>(), 16);
    assert_eq!(
        members[8].offset as usize,
        std::mem::offset_of!(WaterUniform, reflection_view_proj)
    );
    assert_eq!(
        members[9].offset as usize,
        std::mem::offset_of!(WaterUniform, waves)
    );
    assert_eq!(module.entry_points.len(), 4);
}

#[test]
fn authored_basin_limits_wind_fetch_without_changing_ocean_waves() {
    let (pool, sheltered) = authored_patch(0.0, [0.0; 2], [16.0, 19.5]);
    let (sea, open) = authored_patch(0.0, [0.0; 2], [400.0, 250.0]);
    let amplitude = |w: &WaterSurface| w.waves.iter().map(|x| x.amplitude).sum::<f32>();
    assert!(amplitude(&pool) < 0.075);
    assert_eq!(sea.waves, WaterSurface::calm_ocean(0.0).waves);
    assert!(sheltered.shore_foam < 0.2 && open.shore_foam > 0.6);
}

#[test]
fn grid_has_upward_faces_and_valid_indices() {
    let indices = pass::grid_indices();
    let stride = GRID_SEGMENTS + 1;
    assert_eq!(indices.len(), 6 * usize::from(GRID_SEGMENTS).pow(2));
    let point = |i: u16| {
        assert!(i < stride * stride);
        glam::Vec3::new(f32::from(i % stride), 0.0, f32::from(i / stride))
    };
    for tri in indices.as_chunks::<3>().0 {
        let a = point(tri[0]);
        assert_eq!((point(tri[1]) - a).cross(point(tri[2]) - a), glam::Vec3::Y);
    }
}

#[test]
fn uniforms_match_calm_ocean_displacement() {
    let surface = WaterSurface::calm_ocean(1.25);
    let params = WaterUniform::new(&surface, &WaterSettings::default(), 3.5);
    assert!((params.optics[0] - 0.02037).abs() < 1.0e-5);
    assert!((params.geometry[3] - 1.0 / 1.333).abs() < 1.0e-6);
    let p = glam::Vec2::new(-4.0, 1.0);
    let mut world = glam::Vec3::new(p.x, params.geometry[0], p.y);
    for wave in &params.waves[..params.geometry[1] as usize] {
        let [x, z, k, phase] = wave.phase;
        let (sin, cos) = (k * p.dot(glam::Vec2::new(x, z)) + phase).sin_cos();
        let [a, h, ..] = wave.amplitude;
        world += glam::Vec3::new(x * h * cos, a * sin, z * h * cos);
    }
    assert!(world.distance(surface.sample(p, 3.5).position) < 1.0e-5);
}

#[test]
fn invalid_waves_are_skipped_and_compression_is_bounded() {
    let mut surface = WaterSurface::stormy_ocean(f32::NAN);
    surface.waves[0].direction = glam::Vec2::ZERO;
    surface.waves[1].amplitude = f32::NAN;
    surface.waves[2].steepness = 1000.0;
    let params = WaterUniform::new(&surface, &WaterSettings::default(), f64::NAN);
    assert_eq!(params.geometry[1], 2.0);
    let total = params
        .waves
        .iter()
        .map(|wave| wave.phase[2] * wave.amplitude[1])
        .sum::<f32>();
    assert!((total - 0.98).abs() < 1e-5);
    assert!(
        bytemuck::cast_slice::<_, f32>(&[params])
            .iter()
            .all(|v| v.is_finite())
    );
}
