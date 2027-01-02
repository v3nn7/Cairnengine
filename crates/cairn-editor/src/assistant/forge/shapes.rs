//! Geometry of model parts. Every shape is centered on the origin and measured in meters.
use glam::{Vec2, Vec3};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

/// Corners of one triangle as position and normal.
pub type Tri = [(Vec3, Vec3); 3];

fn flat(out: &mut Vec<Tri>, [a, b, c]: [Vec3; 3]) {
    let n = (b - a).cross(c - a);
    if n.length_squared() > 1e-16 {
        let n = n.normalize();
        out.push([(a, n), (b, n), (c, n)]);
    }
}

/// Two triangles, wound so that they face along their normals.
fn quad(out: &mut Vec<Tri>, q: [(Vec3, Vec3); 4]) {
    let normal = q[0].1 + q[1].1 + q[2].1 + q[3].1;
    for [a, b, c] in [[0, 1, 2], [0, 2, 3]] {
        let face = (q[b].0 - q[a].0).cross(q[c].0 - q[a].0);
        if face.length_squared() < 1e-16 {
            continue;
        }
        out.push(if face.dot(normal) >= 0.0 {
            [q[a], q[b], q[c]]
        } else {
            [q[a], q[c], q[b]]
        });
    }
}

/// A box whose edges are rounded with the radius `bevel`.
pub fn cuboid(size: Vec3, bevel: f32) -> Vec<Tri> {
    let half = size * 0.5;
    let r = bevel.clamp(0.0, half.min_element() * 0.98);
    let core = half - Vec3::splat(r);
    let steps = if r > 0.0 { 3 } else { 0 };
    let mut out = Vec::new();
    for axis in 0..3 {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        for sign in [-1.0, 1.0] {
            // Lines across the face: the rounded rim on both sides of the flat middle.
            let line = |i: usize| {
                let side = if i <= steps { -1.0 } else { 1.0 };
                let k = if i <= steps { steps - i } else { i - steps - 1 };
                (
                    side,
                    side * (k as f32 / steps.max(1) as f32 * PI / 4.0).tan(),
                )
            };
            let point = |i: usize, j: usize| {
                let ((su, tu), (sv, tv)) = (line(i), line(j));
                let mut center = Vec3::ZERO;
                center[axis] = sign * core[axis];
                center[u] = su * core[u];
                center[v] = sv * core[v];
                let mut n = Vec3::ZERO;
                n[axis] = sign;
                n[u] = tu;
                n[v] = tv;
                let n = n.normalize();
                (center + n * r, n)
            };
            let count = 2 * steps + 1;
            for i in 0..count {
                for j in 0..count {
                    quad(
                        &mut out,
                        [
                            point(i, j),
                            point(i + 1, j),
                            point(i + 1, j + 1),
                            point(i, j + 1),
                        ],
                    );
                }
            }
        }
    }
    out
}

/// Turns an outline of (radius, height) around the vertical axis. Corners sharper than about
/// 40 degrees stay hard.
pub fn lathe(outline: &[Vec2], sides: usize) -> Vec<Tri> {
    let mut out = Vec::new();
    let segments: Vec<(Vec2, Vec2)> = outline
        .windows(2)
        .map(|w| (w[0], w[1]))
        .filter(|(a, b)| a.distance_squared(*b) > 1e-12)
        .collect();
    let normal = |(a, b): (Vec2, Vec2)| {
        let d = (b - a).normalize();
        Vec2::new(d.y, -d.x)
    };
    let blend = |own: Vec2, other: Option<&(Vec2, Vec2)>| match other.map(|s| normal(*s)) {
        Some(n) if n.dot(own) > 0.76 => (n + own).normalize(),
        _ => own,
    };
    for (i, &(a, b)) in segments.iter().enumerate() {
        let own = normal((a, b));
        let na = blend(own, i.checked_sub(1).and_then(|k| segments.get(k)));
        let nb = blend(own, segments.get(i + 1));
        for k in 0..sides {
            let spin = |p: Vec2, n: Vec2, k: usize| {
                let (s, c) = (k as f32 / sides as f32 * TAU).sin_cos();
                let turn = |v: Vec2| Vec3::new(v.x * c, v.y, v.x * s);
                (turn(p), turn(n))
            };
            quad(
                &mut out,
                [
                    spin(a, na, k),
                    spin(b, nb, k),
                    spin(b, nb, k + 1),
                    spin(a, na, k + 1),
                ],
            );
        }
    }
    out
}

/// A round body with the top radius scaled by `taper`: cylinder, cone or anything between.
pub fn cylinder(size: Vec3, taper: f32, bevel: f32, sides: usize) -> Vec<Tri> {
    let (r0, r1, h) = (0.5, 0.5 * taper.clamp(0.0, 4.0), size.y * 0.5);
    let wide = size.x.max(size.z);
    // The profile has unit width, so the bevel scales with it horizontally.
    let limit = (size.y * 0.45).min(wide * 0.45);
    let b = bevel.clamp(0.0, limit);
    let mut outline = vec![Vec2::new(0.0, -h)];
    let corner = |r: f32, sign: f32, outline: &mut Vec<Vec2>| {
        let bx = (b / wide).min(r * 0.9);
        if b <= 0.0 || r <= 0.0 {
            outline.push(Vec2::new(r, sign * h));
            return;
        }
        for i in 0..=4 {
            let a = i as f32 / 4.0 * PI / 2.0;
            let a = if sign < 0.0 { PI / 2.0 - a } else { a };
            outline.push(Vec2::new(
                r - bx + bx * a.cos(),
                sign * (h - b + b * a.sin()),
            ));
        }
    };
    corner(r0, -1.0, &mut outline);
    corner(r1, 1.0, &mut outline);
    outline.push(Vec2::new(0.0, h));
    stretch(lathe(&outline, sides), Vec3::new(size.x, 1.0, size.z))
}

pub fn sphere(size: Vec3) -> Vec<Tri> {
    let outline: Vec<Vec2> = (0..=16)
        .map(|i| {
            let (s, c) = (i as f32 / 16.0 * PI).sin_cos();
            Vec2::new(0.5 * s, -0.5 * c)
        })
        .collect();
    stretch(lathe(&outline, 28), size)
}

pub fn capsule(size: Vec3) -> Vec<Tri> {
    let r = (size.x.max(size.z) * 0.5).min(size.y * 0.5);
    let h = size.y * 0.5 - r;
    let outline: Vec<Vec2> = (0..=16)
        .map(|i| {
            let (s, c) = (i as f32 / 16.0 * PI).sin_cos();
            Vec2::new(r * s, -r * c + if i < 8 { -h } else { h })
        })
        .collect();
    let wide = (2.0 * r).max(1e-6);
    stretch(
        lathe(&outline, 24),
        Vec3::new(size.x / wide, 1.0, size.z / wide),
    )
}

/// A ring that lies flat. `size.y` is the thickness of the tube.
pub fn torus(size: Vec3) -> Vec<Tri> {
    let tube = (size.y * 0.5).min(size.x.min(size.z) * 0.25);
    let ring = size.x * 0.5 - tube;
    let outline: Vec<Vec2> = (0..=14)
        .map(|i| {
            let (s, c) = (i as f32 / 14.0 * TAU).sin_cos();
            Vec2::new(ring + tube * c, tube * s)
        })
        .collect();
    stretch(
        lathe(&outline, 36),
        Vec3::new(1.0, 1.0, size.z / size.x.max(1e-6)),
    )
}

/// Pushes a flat outline along Z. The edges of both ends are chamfered by `bevel`.
pub fn extrude(outline: &[Vec2], depth: f32, bevel: f32) -> Vec<Tri> {
    let mut ring: Vec<Vec2> = Vec::new();
    for &p in outline {
        if ring.last().is_none_or(|q| q.distance_squared(p) > 1e-10) {
            ring.push(p);
        }
    }
    if ring.len() > 2 && ring[0].distance_squared(ring[ring.len() - 1]) < 1e-10 {
        ring.pop();
    }
    if ring.len() < 3 {
        return Vec::new();
    }
    let n = ring.len();
    let area: f32 = (0..n).map(|i| ring[i].perp_dot(ring[(i + 1) % n])).sum();
    if area < 0.0 {
        ring.reverse();
    }
    let shortest = (0..n)
        .map(|i| ring[i].distance(ring[(i + 1) % n]))
        .fold(f32::MAX, f32::min);
    let b = bevel.clamp(0.0, (depth * 0.45).min(shortest * 0.3));
    let inset: Vec<Vec2> = (0..n)
        .map(|i| {
            let (a, p, c) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
            let inward = |d: Vec2| Vec2::new(-d.y, d.x);
            let (u, v) = (inward((p - a).normalize()), inward((c - p).normalize()));
            let miter = (u + v).normalize_or(u);
            p + miter * (b / miter.dot(u).max(0.35))
        })
        .collect();
    let h = depth * 0.5;
    let at = |p: Vec2, z: f32| Vec3::new(p.x, p.y, z);
    let mut out = Vec::new();
    for [i, j, k] in triangulate(&inset) {
        flat(
            &mut out,
            [at(inset[i], h), at(inset[j], h), at(inset[k], h)],
        );
        flat(
            &mut out,
            [at(inset[i], -h), at(inset[k], -h), at(inset[j], -h)],
        );
    }
    let strip = |out: &mut Vec<Tri>, lo: &[Vec2], zl: f32, hi: &[Vec2], zh: f32| {
        for i in 0..n {
            let j = (i + 1) % n;
            flat(out, [at(lo[i], zl), at(lo[j], zl), at(hi[j], zh)]);
            flat(out, [at(lo[i], zl), at(hi[j], zh), at(hi[i], zh)]);
        }
    };
    strip(&mut out, &ring, -h + b, &ring, h - b);
    if b > 0.0 {
        strip(&mut out, &ring, h - b, &inset, h);
        strip(&mut out, &inset, -h, &ring, -h + b);
    }
    out
}

/// Ear clipping for a counterclockwise outline without holes.
fn triangulate(points: &[Vec2]) -> Vec<[usize; 3]> {
    let mut left: Vec<usize> = (0..points.len()).collect();
    let mut out = Vec::new();
    while left.len() > 3 {
        let n = left.len();
        let ear = (0..n).find(|&i| {
            let t = [left[(i + n - 1) % n], left[i], left[(i + 1) % n]];
            let [a, b, c] = t.map(|k| points[k]);
            (b - a).perp_dot(c - b) > 1e-12
                && left.iter().all(|k| {
                    let p = points[*k];
                    t.contains(k)
                        || [(a, b), (b, c), (c, a)]
                            .iter()
                            .any(|(s, e)| (*e - *s).perp_dot(p - *s) < 0.0)
                })
        });
        // A self-crossing outline has no ear. Take any corner rather than nothing.
        let i = ear.unwrap_or(0);
        out.push([left[(i + n - 1) % n], left[i], left[(i + 1) % n]]);
        left.remove(i);
    }
    out.push([left[0], left[1], left[2]]);
    out
}

fn stretch(mut tris: Vec<Tri>, scale: Vec3) -> Vec<Tri> {
    let inverse = scale.max(Vec3::splat(1e-6)).recip();
    for (p, n) in tris.iter_mut().flatten() {
        *p *= scale;
        *n = (*n * inverse).normalize_or(Vec3::Y);
    }
    tris
}

/// Splits long edges, then moves the surface in and out by up to `amount` meters. This turns
/// plain shapes into rocks, snow and hand-made walls.
pub fn lumpy(mut tris: Vec<Tri>, amount: f32, feature: f32, seed: f32) -> Vec<Tri> {
    let target = (feature * 0.45).max(0.01);
    for _ in 0..5 {
        if tris.len() > 24_000 {
            break;
        }
        let long =
            |t: &Tri| (0..3).any(|i| t[i].0.distance_squared(t[(i + 1) % 3].0) > target * target);
        if !tris.iter().any(long) {
            break;
        }
        tris = tris
            .iter()
            .flat_map(|t| {
                let mid = |i: usize, j: usize| {
                    (
                        (t[i].0 + t[j].0) * 0.5,
                        (t[i].1 + t[j].1).normalize_or(t[i].1),
                    )
                };
                let (ab, bc, ca) = (mid(0, 1), mid(1, 2), mid(2, 0));
                [[t[0], ab, ca], [ab, t[1], bc], [ca, bc, t[2]], [ab, bc, ca]]
            })
            .collect();
    }
    // Corners at the same place move together, or the surface would tear at hard edges.
    let key = |p: Vec3| (p * 4096.0).round().as_ivec3();
    let mut normals: HashMap<glam::IVec3, Vec3> = HashMap::new();
    for (p, n) in tris.iter().flatten() {
        *normals.entry(key(*p)).or_default() += *n;
    }
    for (p, _) in tris.iter_mut().flatten() {
        let n = normals[&key(*p)].normalize_or(Vec3::Y);
        let q = *p / feature.max(0.01) + Vec3::splat(seed);
        let wave = noise(q) * 0.65 + noise(q * 2.3 + Vec3::splat(9.2)) * 0.35;
        *p += n * (wave * 2.0 - 1.0) * amount;
    }
    let mut smooth: HashMap<glam::IVec3, Vec3> = HashMap::new();
    for t in &tris {
        let face = (t[1].0 - t[0].0).cross(t[2].0 - t[0].0);
        for (p, _) in t {
            *smooth.entry(key(*p)).or_default() += face;
        }
    }
    for (p, n) in tris.iter_mut().flatten() {
        *n = smooth[&key(*p)].normalize_or(*n);
    }
    tris
}

/// Smooth value noise from 0 to 1.
pub fn noise(p: Vec3) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let w = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let corner = |x: f32, y: f32, z: f32| {
        let q = (cell + Vec3::new(x, y, z)).as_ivec3();
        let h = (q.x as u32).wrapping_mul(0x8da6_b343)
            ^ (q.y as u32).wrapping_mul(0xd816_3841)
            ^ (q.z as u32).wrapping_mul(0xcb1a_b31f);
        let h = (h ^ (h >> 13)).wrapping_mul(0x5bd1_e995);
        (h ^ (h >> 15)) as f32 / u32::MAX as f32
    };
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let plane = |z: f32| {
        mix(
            mix(corner(0., 0., z), corner(1., 0., z), w.x),
            mix(corner(0., 1., z), corner(1., 1., z), w.x),
            w.y,
        )
    };
    mix(plane(0.0), plane(1.0), w.z)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Volume by the divergence theorem. Positive only if the faces point outwards.
    fn volume(tris: &[Tri]) -> f32 {
        tris.iter()
            .map(|t| t[0].0.dot(t[1].0.cross(t[2].0)) / 6.0)
            .sum()
    }

    fn closed(tris: &[Tri]) {
        let key = |p: Vec3| (p * 2048.0).round().as_ivec3();
        let mut edges: HashMap<_, i32> = HashMap::new();
        for t in tris {
            for i in 0..3 {
                let (a, b) = (key(t[i].0), key(t[(i + 1) % 3].0));
                if a != b {
                    *edges.entry((a, b)).or_default() += 1;
                    *edges.entry((b, a)).or_default() -= 1;
                }
            }
        }
        assert!(edges.values().all(|n| *n == 0), "open edges");
        for (_, n) in tris.iter().flatten() {
            assert!((n.length() - 1.0).abs() < 1e-3);
        }
    }

    #[test]
    fn shapes_are_closed_face_outwards_and_have_the_requested_size() {
        let size = Vec3::new(2.0, 1.0, 1.5);
        let square = [[-1., -0.5], [1., -0.5], [1., 0.5], [-1., 0.5]].map(Vec2::from);
        for (name, tris, expected) in [
            ("box", cuboid(size, 0.0), 3.0),
            ("rounded box", cuboid(size, 0.1), 2.95),
            ("cylinder", cylinder(size, 1.0, 0.0, 48), 3.0 * PI / 4.0),
            (
                "rounded cylinder",
                cylinder(size, 1.0, 0.05, 48),
                3.0 * PI / 4.0,
            ),
            ("cone", cylinder(size, 0.0, 0.0, 48), PI / 4.0),
            ("sphere", sphere(size), PI / 2.0),
            ("plate", extrude(&square, 1.5, 0.0), 3.0),
            ("chamfered plate", extrude(&square, 1.5, 0.05), 2.98),
        ] {
            closed(&tris);
            let v = volume(&tris);
            assert!(
                (v / expected - 1.0).abs() < 0.04,
                "{name}: {v} instead of {expected}"
            );
            let (lo, hi) = tris
                .iter()
                .flatten()
                .fold((Vec3::MAX, Vec3::MIN), |(a, b), (p, _)| {
                    (a.min(*p), b.max(*p))
                });
            assert!(
                (hi - lo - size).abs().max_element() < 0.02,
                "{name}: {}",
                hi - lo
            );
        }
        for tris in [
            capsule(Vec3::new(0.5, 2.0, 0.5)),
            torus(Vec3::new(2.0, 0.3, 2.0)),
        ] {
            closed(&tris);
            assert!(volume(&tris) > 0.0);
        }
    }

    #[test]
    fn concave_outlines_keep_their_area_in_both_directions() {
        let mut star = [[0., 0.], [3., 0.], [3., 1.], [1., 1.], [1., 3.], [0., 3.]].map(Vec2::from);
        for _ in 0..2 {
            let tris = extrude(&star, 2.0, 0.0);
            closed(&tris);
            assert!((volume(&tris) - 10.0).abs() < 1e-3);
            star.reverse();
        }
        assert!(extrude(&star[..2], 1.0, 0.0).is_empty());
    }

    #[test]
    fn lumps_do_not_tear_hard_edges() {
        let tris = lumpy(cuboid(Vec3::ONE, 0.0), 0.05, 0.3, 1.0);
        closed(&tris);
        assert!(tris.len() > 200);
        assert!((volume(&tris) - 1.0).abs() < 0.25);
    }
}
