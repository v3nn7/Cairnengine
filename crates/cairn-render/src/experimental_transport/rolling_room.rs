//! Deterministic radiometric and upload tests for the cache called by the renderer.
use super::*;
use glam::UVec3;

fn grid() -> StaticSceneTransport {
    let grid = Grid::new(Vec3::new(-0.25, 0.1, -0.25), 0.5, UVec3::splat(2), 4096).unwrap();
    StaticSceneTransport::new(grid, Quality::Preview)
}

fn room() -> Option<Vec<Triangle>> {
    let mut walls = Vec::new();
    let mut quad = |o, u, v, color| {
        for vertices in [[o, o + u, o + u + v], [o, o + u + v, o + v]] {
            walls.push(Triangle::new(vertices, color, Vec3::ZERO).unwrap());
        }
    };
    // Opaque inward-facing red and green walls with an open top. The black
    // floor reflects no light, so nonzero probe radiance is actual wall bounce.
    let red = Vec3::new(0.9, 0.03, 0.01);
    let green = Vec3::new(0.01, 0.8, 0.02);
    quad(Vec3::new(-1., -0.5, -2.), Vec3::Y * 2., Vec3::Z * 4., red);
    quad(Vec3::new(1., -0.5, -2.), Vec3::Z * 4., Vec3::Y * 2., green);
    quad(
        Vec3::new(-1., -0.5, -2.),
        Vec3::Z * 4.,
        Vec3::X * 2.,
        Vec3::ZERO,
    );
    Some(walls)
}

fn sun(x: f32, flux: f32) -> Option<Sun> {
    Some(Sun {
        direction: Vec3::new(x, 1., 0.).normalize(),
        irradiance: Vec3::splat(flux),
        radius: 0.,
    })
}

fn no_rebuild() -> Option<Vec<Triangle>> {
    panic!("animating a light rebuilt room geometry")
}

#[test]
fn moving_sun_reaches_every_probe_and_matches_fresh_colored_room() {
    let mut c = grid();
    c.sync(1, Vec3::ZERO, sun(0.4, 3.0), room).unwrap();
    // Start from a cold cache with the live renderer's two-probe budget.
    // Previously all four frames returned 0..2; the other six stayed invalid.
    for frame in 0..4 {
        c.sync(1, Vec3::ZERO, sun(0.4, 3.0 + frame as f32), no_rebuild)
            .unwrap();
        assert_eq!(c.tick(2).unwrap(), frame * 2..frame * 2 + 2);
    }
    for p in &c.grid.probes {
        assert_eq!(p.faces[0][3], 1.);
        let left = Vec3::from_slice(&p.faces[1]);
        assert!(left.x > 0.01 && left.x > 8. * left.y, "{left:?}");
    }
    // Rotate the sun toward the green wall. Keep the last estimate until each
    // slice has been replaced; a settled sweep must match a fresh solve exactly.
    c.sync(1, Vec3::ZERO, sun(-0.4, 4.), no_rebuild).unwrap();
    for frame in 0..4 {
        assert_eq!(c.tick(2).unwrap(), frame * 2..frame * 2 + 2);
        let right = Vec3::from_slice(&c.grid.probes[frame * 2].faces[0]);
        assert!(right.y > 0.01 && right.y > 8. * right.x, "{right:?}");
    }
    let mut fresh = grid();
    fresh.sync(1, Vec3::ZERO, sun(-0.4, 4.), room).unwrap();
    fresh.tick(8).unwrap();
    assert_eq!(c.remaining(), 0);
    assert_eq!(c.grid.probe_bytes(0..8), fresh.grid.probe_bytes(0..8));
}

#[test]
fn full_capture_settles_a_wrapped_refresh_in_one_call() {
    let mut c = grid();
    c.sync(1, Vec3::ZERO, sun(0.4, 3.), room).unwrap();
    c.tick(6).unwrap();
    c.sync(1, Vec3::ZERO, sun(-0.4, 5.), no_rebuild).unwrap();
    assert_eq!(c.tick(1).unwrap(), 6..7);
    assert_eq!(c.remaining(), 7);
    assert_eq!(c.tick(8).unwrap(), 0..8);
    assert_eq!(c.remaining(), 0);
    let mut reference = grid();
    reference.sync(1, Vec3::ZERO, sun(-0.4, 5.), room).unwrap();
    reference.tick(8).unwrap();
    assert_eq!(c.grid.probe_bytes(0..8), reference.grid.probe_bytes(0..8));
}

// CPU reference for spatial reconstruction with exact segment visibility.
// This deliberately isolates probe spacing from errors in depth moments: the
// production GPU's Sun Visibility and Diffuse GI passes are separate diagnostics.
#[test]
fn scene_transport_runtime_fine_reduces_wall_error() {
    let (verts, indices) = crate::mesh::unit_cube_geometry();
    let mut triangles = Vec::new();
    for (pos, scale, color) in [
        ([0., -0.15, 0.], [6.4, 0.3, 6.4], [0.68; 3]),
        ([-3.1, 1.8, 0.], [0.2, 3.6, 6.4], [0.86, 0.035, 0.018]),
        ([3.1, 1.8, 0.], [0.2, 3.6, 6.4], [0.026, 0.58, 0.085]),
        ([0., 1.8, -3.1], [6.4, 3.6, 0.2], [0.64; 3]),
        ([-1.1, 1., -0.7], [0.95, 2., 1.2], [0.74; 3]),
        ([1.05, 0.53, 0.75], [1.45, 1.06, 1.4], [0.74; 3]),
    ] {
        let pos = Vec3::from_array(pos);
        let scale = Vec3::from_array(scale);
        let color = Vec3::from_array(color);
        for tri in indices.as_chunks::<3>().0 {
            let vertices = tri.map(|i| pos + Vec3::from_array(verts[i as usize].position) * scale);
            triangles.push(Triangle::new(vertices, color, Vec3::ZERO).unwrap());
        }
    }
    let room = TriangleScene::new(triangles, |_| Vec3::new(0.062, 0.067, 0.074));
    let baker = Baker::new(
        Quality::Preview,
        Some(Sun {
            direction: Vec3::new(0.72, 1., 0.31).normalize(),
            irradiance: Vec3::splat(3.3),
            radius: 0.,
        }),
    )
    .unwrap();
    // Same centered dimensions chosen by GridSpec for the example's marker.
    let baked = |origin, step, dims| {
        let mut g = Grid::new(origin, step, dims, 1 << 20).unwrap();
        g.update(0..g.probe_count(), &baker, &room).unwrap();
        g
    };
    let coarse = baked(Vec3::new(-4., -1.4, -4.), 2., UVec3::new(5, 4, 5));
    let fine = baked(Vec3::new(-3.5, -0.9, -3.5), 1., UVec3::new(8, 6, 8));
    let n = Vec3::NEG_X;
    let estimate = |g: &Grid, p: Vec3| {
        let [x, y, z, step] = g.header.origin_step;
        let [nx, ny, nz, _] = g.header.dimensions_count;
        let origin = Vec3::new(x, y, z);
        let pos = (p - origin) / step;
        let cell = pos
            .floor()
            .as_uvec3()
            .min(UVec3::new(nx - 2, ny - 2, nz - 2));
        let t = pos - cell.as_vec3();
        let (mut value, mut possible, mut visible) = (0., 0., 0.);
        for c in 0..8u32 {
            let bits = UVec3::new(c & 1, (c >> 1) & 1, (c >> 2) & 1);
            let p = cell + bits;
            let record = &g.probes[(p.x + nx * (p.y + ny * p.z)) as usize];
            if record.faces[0][3] < 0.5 {
                continue;
            }
            let w = Vec3::new(
                if bits.x == 0 { 1. - t.x } else { t.x },
                if bits.y == 0 { 1. - t.y } else { t.y },
                if bits.z == 0 { 1. - t.z } else { t.z },
            );
            let delta = pos - p.as_vec3();
            let facing = 0.5 - 0.5 * n.dot(delta) / delta.length_squared().max(0.01).sqrt();
            let weight = w.x * w.y * w.z * (0.05 + 0.95 * facing * facing);
            possible += weight;
            let segment = (delta + 0.04 * n) * step;
            let len = segment.length();
            let blocked = segment.try_normalize().is_some_and(|d| {
                room.trace(origin + p.as_vec3() * step, d)
                    .is_some_and(|h| h.distance < len - 0.0001)
            });
            if !blocked {
                visible += weight;
                value += record.faces[1][1] * weight;
            }
        }
        value / visible.max(0.05 * possible)
    };
    let (mut coarse_sum, mut fine_sum, mut samples) = (0., 0., 0.);
    for y in [0.1, 0.4, 0.7, 1., 1.3, 1.6] {
        for z in [-2., -1., 0., 1., 2.] {
            let p = Vec3::new(3., y, z);
            let reference = baker.capture(&room, p + 0.02 * n, 2.).unwrap().faces[1][1];
            coarse_sum += (estimate(&coarse, p) - reference).abs();
            fine_sum += (estimate(&fine, p) - reference).abs();
            samples += 1.;
        }
    }
    println!(
        "green-wall irradiance MAE over {samples} points: 2m={} 1m={}",
        coarse_sum / samples,
        fine_sum / samples
    );
    assert!(coarse_sum.is_finite() && fine_sum.is_finite());
    assert!(
        fine_sum < 0.75 * coarse_sum,
        "finer spacing should reduce spatial error"
    );
}
