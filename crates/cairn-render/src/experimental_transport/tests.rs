use super::*;
use std::f32::consts::PI;

fn grid() -> Grid {
    Grid::new(Vec3::new(-1.5, -1.0, -1.0), 1.0, UVec3::new(4, 3, 3), 65536).unwrap()
}

fn close(a: Vec3, b: Vec3) {
    assert!((a - b).abs().max_element() < 0.0001, "{a:?} != {b:?}");
}

struct Sky(Vec3);

impl Scene for Sky {
    fn trace(&self, _: Vec3, _: Vec3) -> Option<Hit> {
        None
    }
    fn sky(&self, _: Vec3) -> Vec3 {
        self.0
    }
}

#[test]
fn grid_validates_layout_ranges_and_partial_updates() {
    let dims = UVec3::splat(2);
    for (step, size) in [
        (0.0, dims),
        (f32::NAN, dims),
        (1.0, UVec3::ONE),
        (1.0, UVec3::MAX),
    ] {
        assert!(Grid::new(Vec3::ZERO, step, size, u64::MAX).is_err());
    }
    let bytes = HEADER_BYTES + PROBE_BYTES * 8;
    assert!(matches!(
        Grid::new(Vec3::ZERO, 1.0, dims, bytes - 1),
        Err(GridError::BindingTooLarge)
    ));
    let mut grid = Grid::new(Vec3::ZERO, 1.0, dims, bytes).unwrap();
    assert_eq!(grid.byte_len(), bytes);
    assert_eq!(grid.header_bytes().len(), 32);
    let baker = Baker::new(Quality::Preview, None).unwrap();
    grid.update(2..4, &baker, &Sky(Vec3::ONE)).unwrap();
    assert_eq!(grid.probes[1].faces[0][3], 0.0);
    assert_eq!(grid.probes[2].faces[0][3], 1.0);
    assert_eq!(grid.probes[4].faces[0][3], 0.0);
    let (offset, data) = grid.probe_bytes(2..4).unwrap();
    assert_eq!((offset, data.len()), (32 + 2 * 352, 2 * 352));
    assert_eq!(grid.probe_bytes(0..9), Err(GridError::RangeOutOfBounds));
    assert_eq!(
        grid.update(1..9, &baker, &Sky(Vec3::ZERO)),
        Err(GridError::RangeOutOfBounds)
    );
    assert_eq!(grid.probes[2].faces[0][3], 1.0);
    grid.update(2..3, &baker, &Sky(Vec3::NAN)).unwrap();
    assert!(grid.probe_bytes(2..3).unwrap().1.iter().all(|&x| x == 0));
}

#[test]
fn constant_hdr_sky_preserves_radiance_and_finite_misses() {
    let hdr = Vec3::new(0.375, 12.0, 2.0);
    for quality in [Quality::Preview, Quality::Fine] {
        let baker = Baker::new(quality, None).unwrap();
        let probe = baker.capture(&Sky(hdr), Vec3::ZERO, 0.75).unwrap();
        for face in probe.faces {
            close(Vec3::from_slice(&face), hdr);
        }
        assert_eq!(probe.depth, [0xffff; SIDE * SIDE]);
    }
}

// A diffuse plane under the probe. The mask clips the solar disk in
// projected coordinates without changing the probe-to-plane ray.
struct Floor(f32);
impl Scene for Floor {
    fn trace(&self, p: Vec3, d: Vec3) -> Option<Hit> {
        (d.y < 0.0).then(|| Hit {
            distance: -p.y / d.y,
            normal: Vec3::Y,
            diffuse: Vec3::new(1.0, 0.5, 0.25),
            emission: Vec3::ZERO,
        })
    }
    fn sky(&self, _: Vec3) -> Vec3 {
        Vec3::ZERO
    }
    fn occluded(&self, p: Vec3, d: Vec3) -> bool {
        assert!(p.y > 0.0);
        d.x > self.0
    }
}

#[test]
fn sun_bounce_preserves_projected_flux_and_responds_to_blockers() {
    let sun = Sun {
        direction: Vec3::Y,
        irradiance: Vec3::splat(PI),
        radius: 0.01,
    };
    assert!(
        Baker::new(
            Quality::Preview,
            Some(Sun {
                direction: Vec3::ZERO,
                ..sun
            })
        )
        .is_none()
    );
    assert!(
        Baker::new(
            Quality::Preview,
            Some(Sun {
                radius: f32::NAN,
                ..sun
            })
        )
        .is_none()
    );
    let baker = Baker::new(Quality::Fine, Some(sun)).unwrap();
    let capture = |cut| baker.capture(&Floor(cut), Vec3::Y, 1.0).unwrap();
    let lit = capture(1.0);
    close(Vec3::from_slice(&lit.faces[3]), Vec3::new(1.0, 0.5, 0.25));
    close(Vec3::from_slice(&lit.faces[2]), Vec3::ZERO);
    close(Vec3::from_slice(&lit.faces[0]), Vec3::new(0.5, 0.25, 0.125));
    let partial = capture(0.0);
    assert!((0.25..0.75).contains(&partial.faces[3][0]));
    assert_eq!(partial.faces, capture(0.0).faces);
    close(Vec3::from_slice(&capture(-1.0).faces[3]), Vec3::ZERO);
    let hard = Baker::new(Quality::Preview, Some(Sun { radius: 0.0, ..sun })).unwrap();
    let hard_lit = hard.capture(&Floor(0.0), Vec3::Y, 1.0).unwrap();
    close(
        Vec3::from_slice(&hard_lit.faces[3]),
        Vec3::from_slice(&lit.faces[3]),
    );
}

#[test]
fn lamp_light_bounces_off_the_floor_within_its_range_and_cone() {
    let lamp = Lamp {
        position: Vec3::new(0.0, 3.0, 0.0),
        power: Vec3::splat(9.0 * PI),
        range: 1000.0,
        axis: Some(Vec3::NEG_Y),
    };
    let from_below = |lamp: Lamp, scene: &dyn Fn(&Baker) -> Option<Probe>| {
        let baker = Baker::new(Quality::Fine, None).unwrap();
        scene(&baker.with_lamps(&[lamp])).unwrap().faces[3][0]
    };
    let floor = |baker: &Baker| baker.capture(&Floor(f32::INFINITY), Vec3::Y * 0.01, 1.0);
    // Right below the lamp the irradiance is power / distance^2, so white ground glows with one.
    assert!((from_below(lamp, &floor) - 1.0).abs() < 0.01);
    let side = Lamp {
        axis: Some(Vec3::X),
        ..lamp
    };
    assert_eq!(from_below(side, &floor), 0.0);
    assert_eq!(from_below(Lamp { range: 2.5, ..lamp }, &floor), 0.0);
    let sheet = |y: f32| {
        let at = |x: f32, z: f32| Vec3::new(x, y, z) * Vec3::new(50.0, 1.0, 50.0);
        [[at(-1., -1.), at(0., 1.), at(1., -1.)]]
            .map(|p| Triangle::new(p, Vec3::ONE, Vec3::ZERO).unwrap())
    };
    let room = |roofs: &[f32]| {
        let roofs = roofs.iter().flat_map(|&y| sheet(y));
        TriangleScene::new(sheet(0.0).into_iter().chain(roofs).collect(), |_| {
            Vec3::ZERO
        })
    };
    let below = |roofs: &[f32]| {
        let scene = room(roofs);
        from_below(lamp, &|baker: &Baker| {
            baker.capture(&scene, Vec3::Y * 0.01, 1.0)
        })
    };
    assert!((below(&[4.0]) - 1.0).abs() < 0.01, "a roof above the lamp");
    assert_eq!(below(&[1.5]), 0.0, "a roof below the lamp");
}

// Two rooms separated at x = 0. The left room emits HDR red in all
// directions, including the left face of the shared opaque wall.
struct Rooms;
impl Scene for Rooms {
    fn trace(&self, p: Vec3, d: Vec3) -> Option<Hit> {
        let crosses = p.x * d.x < 0.0;
        Some(Hit {
            distance: if crosses { -p.x / d.x } else { 100.0 },
            normal: if crosses { Vec3::X * p.x.signum() } else { -d },
            diffuse: Vec3::ZERO,
            emission: if p.x < 0.0 { Vec3::X * 8.0 } else { Vec3::ZERO },
        })
    }
    fn sky(&self, _: Vec3) -> Vec3 {
        unreachable!()
    }
}

#[test]
fn octahedral_depth_resolves_wall_and_open_hemisphere() {
    let baker = Baker::new(Quality::Preview, None).unwrap();
    let mut g = grid();
    g.update(0..g.probe_count(), &baker, &Rooms).unwrap();
    // At (-0.5,0,0) the nearest wall is +X, encoded on the right edge.
    let p = g.probes[1 + 4 * (1 + 3)];
    let encoded = p.depth[7 + 3 * SIDE];
    let mean = (encoded & 65535) as f32 / 65535.0 * 2.0;
    assert!((0.5..0.6).contains(&mean));
    assert_eq!(p.depth[3 * SIDE], 0xffff);
    close(Vec3::from_slice(&p.faces[0]), Vec3::X * 8.0);
    let black = g.probes[2 + 4 * (1 + 3)];
    assert_eq!(black.faces[0], [0.0, 0.0, 0.0, 1.0]);
}

#[test]
fn wgsl_matches_host_and_can_join_forward_shader() {
    use naga::valid::{Capabilities, ValidationFlags, Validator};
    let source = format!(
        "{}\n{WGSL}\n{SUN_WGSL}\n{}",
        include_str!("../shader.wgsl"),
        r#"
        @fragment fn transport_test(@location(0) p: vec3<f32>) -> @location(0) vec4<f32> {
            let n = vec3<f32>(0.0, 1.0, 0.0);
            let clip = camera.light_view_proj * vec4<f32>(p, 1.0);
            let sun = transport_sun_shadow(clip, camera.light_view_proj, n, 0.012);
            return vec4<f32>(transport_diffuse(p, n, n, vec3<f32>(0.0)), sun);
        }
    "#
    );
    let module = naga::front::wgsl::parse_str(&source)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    let (_, global) = module
        .global_variables
        .iter()
        .find(|(_, v)| v.name.as_deref() == Some("transport_grid"))
        .unwrap();
    let binding = global.binding.as_ref().unwrap();
    assert_eq!((binding.group, binding.binding), (BIND_GROUP, BINDING));
    let naga::TypeInner::Struct { members, .. } = &module.types[global.ty].inner else {
        panic!()
    };
    assert_eq!(
        members[1].offset as usize,
        std::mem::offset_of!(Header, dimensions_count)
    );
    assert_eq!(members[2].offset as u64, HEADER_BYTES);
    let naga::TypeInner::Array { base, stride, .. } = &module.types[members[2].ty].inner else {
        panic!()
    };
    assert_eq!(*stride as u64, PROBE_BYTES);
    let naga::TypeInner::Struct { members, .. } = &module.types[*base].inner else {
        panic!()
    };
    assert_eq!(
        members[1].offset as usize,
        std::mem::offset_of!(Probe, depth)
    );
}

#[path = "gpu_test.rs"]
mod gpu_test;

use crate::mesh as fixture_mesh;

#[test]
fn cairn_cube_blocks_sunlight_and_rejects_interior_probes() {
    let (vertices, indices) = fixture_mesh::unit_cube_geometry();
    let triangles = indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|tri| {
            let p = [0, 1, 2].map(|i| Vec3::from(vertices[tri[i] as usize].position));
            Triangle::new(p, Vec3::X, Vec3::ZERO).unwrap()
        })
        .collect();
    let scene = TriangleScene::new(triangles, |_| Vec3::ZERO);
    assert!(Triangle::new([Vec3::ZERO; 3], Vec3::ONE, Vec3::ZERO).is_none());
    assert!(scene.inside_solid(Vec3::ZERO));
    for d in [
        Vec3::X,
        Vec3::Y,
        Vec3::Z,
        Vec3::NEG_X,
        Vec3::NEG_Y,
        Vec3::NEG_Z,
    ] {
        let p = d * 1.5;
        assert!(!scene.inside_solid(p));
        assert!(!scene.occluded(p, d));
        assert!(scene.occluded(p, -d));
        let hit = scene.trace(p, -d).unwrap();
        assert_eq!(hit.distance, 1.0);
        close(hit.normal, d);
    }
    assert!(scene.occluded(Vec3::new(0.5, 1.5, 0.0), -Vec3::Y));
    assert!(!scene.occluded(Vec3::new(0.51, 1.5, 0.0), -Vec3::Y));
    let sun = Sun {
        direction: Vec3::Y,
        irradiance: Vec3::splat(PI),
        radius: 0.0,
    };
    let baker = Baker::new(Quality::Preview, Some(sun)).unwrap();
    assert!(baker.capture(&scene, Vec3::ZERO, 1.0).is_none());
    let lit = baker.capture(&scene, Vec3::Y, 1.0).unwrap();
    assert!(lit.faces[3][0] > 0.25 && lit.faces[3][0] < 1.0);
    assert_eq!(lit.faces[3][1], 0.0);
    let dark = baker.capture(&scene, -Vec3::Y, 1.0).unwrap();
    assert_eq!(dark.faces[2][0], 0.0);
}

#[path = "sun_render.rs"]
mod sun_render;
