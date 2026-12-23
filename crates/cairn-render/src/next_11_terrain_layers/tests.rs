use super::*;

#[path = "gpu_test.rs"]
mod headless;

const ELEVATION: [f32; 4] = [0.25, 2.25, 4.25, 6.25];
const ROUGHNESS: [f32; 4] = [0.4, 0.6, 0.8, 1.0];
const HEIGHTS: [f32; 4] = [0.0, 1.0, 1.0, 0.0];

fn params() -> TerrainParams {
    TerrainParams::new(ELEVATION, [0.0, 90.0], [1.0; 4], ROUGHNESS, 2.0).unwrap()
}

fn near(actual: [f32; 4], expected: [f32; 4]) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() < 2e-5, "{actual:?} vs {expected:?}");
    }
}

#[test]
fn checked_uniform_matches_wgsl() {
    let p = params().with_paint([-1.0, 3.0], 0.5, 0.7).unwrap();
    assert_eq!(size_of::<TerrainParams>(), 80);
    assert_eq!(align_of::<TerrainParams>(), 16);
    assert_eq!(
        *p.uniform(),
        [
            ELEVATION,
            [0.0, 1.0, 2.0, 0.0],
            [1.0; 4],
            ROUGHNESS,
            [-1.0, 3.0, 2.0, 0.7]
        ]
    );
    let make = |e, s, f, r, h| TerrainParams::new(e, s, [f; 4], [r; 4], h);
    let slope = [30.0, 55.0];
    for e in [
        [1.0, 1.0, 2.0, 3.0],
        [0.0, 2.0, 1.0, 3.0],
        [0.0, 1.0, 3.0, 2.0],
    ] {
        assert!(make(e, slope, 1.0, 1.0, 1.0).is_err());
    }
    for s in [[-1.0, 1.0], [0.0, 91.0], [40.0, 40.0], [0.0, 0.0001]] {
        assert!(make(ELEVATION, s, 1.0, 1.0, 1.0).is_err());
    }
    for x in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.1] {
        assert!(make(ELEVATION, slope, x, 1.0, 1.0).is_err());
        assert!(make(ELEVATION, slope, 1.0, x, 1.0).is_err());
        assert!(make(ELEVATION, slope, 1.0, 1.0, x).is_err());
        assert!(p.with_paint([0.0; 2], x, 1.0).is_err());
        assert!(p.with_paint([0.0; 2], 1.0, x).is_err());
        assert!(p.weights(1.0, 1.0, [x; 4], HEIGHTS).is_err());
    }
    assert!(make(ELEVATION, slope, 0.0, 1.0, 1.0).is_err());
    assert!(make(ELEVATION, slope, 1.0, 0.039, 1.0).is_err());
    assert!(make(ELEVATION, slope, 1.0, 1.0, 8.1).is_err());
    assert!(p.with_paint([f32::NAN, 0.0], 1.0, 0.0).is_err());
}

#[test]
fn cliffs_win_at_every_elevation_and_heights_preserve_exclusions() {
    let sample = |y, up| params().weights(y, up, [1.0; 4], HEIGHTS).unwrap();
    for y in [-100.0, 0.25, 1.25, 3.0, 5.25, 6.25, 100.0] {
        near(sample(y, 0.0), [0.0, 1.0, 0.0, 0.0]);
        near(sample(y, -1.0), [0.0, 1.0, 0.0, 0.0]);
    }
    near(sample(0.25, 1.0), [0.0, 0.0, 1.0, 0.0]);
    near(sample(2.25, 1.0), [1.0, 0.0, 0.0, 0.0]);
    near(sample(6.25, 1.0), [0.0, 0.0, 0.0, 1.0]);
    near(sample(1.25, 1.0), [0.2, 0.0, 0.8, 0.0]);
    near(sample(5.25, 1.0), [0.5, 0.0, 0.0, 0.5]);
    near(sample(2.25, 0.5), [0.2, 0.8, 0.0, 0.0]);
}

#[test]
fn all_transition_weights_are_finite_nonnegative_and_normalized() {
    let p = TerrainParams::default()
        .with_paint([0.0; 2], 0.5, 0.65)
        .unwrap();
    for y in -16..160 {
        for up in -1..=20 {
            for paint in [[0.0; 4], [0.25, 0.25, 0.0, 0.0], [0.95; 4]] {
                let w = p
                    .weights(y as f32 * 0.25, up as f32 * 0.05, paint, HEIGHTS)
                    .unwrap();
                assert!(w.iter().all(|x| (0.0..=1.0).contains(x)));
                assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-6);
            }
        }
    }
}

#[test]
fn row_major_paint_can_override_or_leave_automatic_coverage() {
    let cells = [0.25, 0.0, 0.0, 1.0];
    let packed = pack_splat(2, 2, [&cells, &[0.25, 1.0, 0.0, 0.0], &cells, &cells]).unwrap();
    assert_eq!(
        packed,
        [[64, 64, 63, 64], [0, 255, 0, 0], [0; 4], [85, 0, 85, 85]]
    );
    assert!(pack_splat(3, 2, [&cells; 4]).is_err());
    assert!(pack_splat(1, 1, [&[f32::NAN]; 4]).is_err());
    assert!(pack_splat(0, 1, [&[]; 4]).is_err());
    let p = params().with_paint([0.0; 2], 1.0, 1.0).unwrap();
    let sample = |paint| p.weights(3.0, 1.0, paint, [0.5; 4]).unwrap();
    near(sample([0.0; 4]), [1.0, 0.0, 0.0, 0.0]);
    near(sample([0.0, 0.0, 0.0, 0.25]), [0.75, 0.0, 0.0, 0.25]);
    near(sample([0.0, 1.0, 0.0, 1.0]), [0.0, 0.5, 0.0, 0.5]);
}

// Use the live shader interfaces. No copies of Cairn lighting or wet-rock math.
fn source() -> String {
    [
        include_str!("../shader.wgsl"),
        include_str!("../experimental_materials/natural.wgsl"),
        WGSL,
        include_str!("probe.wgsl"),
    ]
    .join("\n")
}

#[test]
fn scene_and_natural_materials_validate_with_terrain() {
    let src = source();
    let module = naga::front::wgsl::parse_str(&src)
        .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&src)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&src)));
}
