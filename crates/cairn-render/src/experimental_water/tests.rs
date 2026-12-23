use super::*;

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
