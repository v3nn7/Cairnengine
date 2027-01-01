//! Young bramble colonies. All the daughter shoots on one cane use a
//! single affine wind transform, so petioles stay attached on a slope.
use super::*;

const CANES: i32 = 6;
const LEAF: f32 = 11.25;
const STEM: f32 = -0.375;
const PEDICEL: f32 = -0.34375;
const PETAL: f32 = -0.3125;

struct Cane {
    id: i32,
    radial: Vec3,
    across: Vec3,
    spread: f32,
    lift: f32,
    curl: f32,
}

impl Cane {
    fn new(id: i32) -> Self {
        let r = |s| noise(id, 491, s);
        let angle = 2.39996 * id as f32 + 0.37 * r(501);
        let radial = Vec3::new(angle.sin(), 0., angle.cos());
        let rank = id as f32 / (CANES - 1) as f32;
        Self {
            id,
            radial,
            across: radial.cross(Vec3::Y),
            spread: 0.18 + 0.43 * rank + 0.09 * r(502),
            lift: 0.64 - 0.24 * rank + 0.13 * r(503),
            curl: (r(505) - 0.5) * 0.43,
        }
    }

    fn axis(&self, t: f32) -> Vec3 {
        self.radial * (0.024 + self.spread * t * t)
            + self.across * (self.curl * t * t)
            + Vec3::Y * (self.lift * t * (1.59 - 0.59 * t) - 0.039)
    }

    // One two-sided strip in the distance. Near the eye, unfold the
    // other three sides and curve the centre line between leaf joints.
    fn branch(
        &self,
        mesh: &mut Mesh,
        ends: [Vec3; 2],
        width: f32,
        bow: Vec3,
        fine: bool,
        flower: bool,
    ) {
        let [a, b] = ends;
        let kind = if flower { PEDICEL } else { STEM };
        let dir = (b - a).normalize();
        let u = dir.any_orthonormal_vector();
        let v = dir.cross(u);
        let rows = if fine && bow != Vec3::ZERO { 3 } else { 1 };
        let cols = if fine { 4 } else { 2 };
        for j in 0..=rows {
            let t = j as f32 / rows as f32;
            let base = a.lerp(b, t);
            let r = width * (1. - 0.25 * t);
            let k = mesh.vertices.len() as u32;
            for i in 0..cols {
                let n = if fine {
                    [u, v, -u, -v][i as usize]
                } else {
                    [u, -u][i as usize]
                };
                let pos = base + n * r + bow * (4. * t * (1. - t));
                let flat = base + u * (n.dot(u) * r);
                mesh.vert(
                    pos,
                    n,
                    [self.id as f32 + 0.5, t, kind],
                    if flower { pos - a } else { pos - flat },
                );
                if j > 0 && (fine || i == 0) {
                    let l = k + i;
                    let next = k + (i + 1) % cols;
                    mesh.quad(l - cols, next - cols, l, next);
                }
            }
        }
    }

    fn leaflet(&self, mesh: &mut Mesh, joint: Vec3, dir: Vec3, length: f32, key: i32, fine: bool) {
        let r = |s| noise(self.id, key, s);
        let along = (dir + Vec3::Y * (0.48 * r(31) - 0.16)).normalize();
        let across = along.cross(Vec3::Y).normalize();
        let up = across.cross(along);
        let (s, c) = ((r(32) - 0.5) * 1.48).sin_cos();
        let side = across * c + up * s;
        let normal = side.cross(along);
        let half = length * (0.38 + 0.09 * r(33));
        let cup = length * (0.11 + 0.07 * r(34));
        let arch = length * (0.11 + 0.10 * r(35));
        let (rows, cols) = if fine { (3, 2) } else { (1, 1) };
        for j in 0..=rows {
            let t = j as f32 / rows as f32;
            for i in 0..=cols {
                let x = 2. * i as f32 / cols as f32 - 1.;
                let flat = joint + along * (t * length) + side * (half * x);
                // Fold and curl around an unmodified petiole. The shader
                // removes this displacement as it approaches the flat LOD.
                let bend = if fine {
                    t * (arch * 4. * (1. - t) - cup * x.abs())
                } else {
                    0.
                };
                let k = mesh.vertices.len() as u32;
                mesh.vert(
                    flat + normal * bend,
                    normal,
                    [self.id as f32 + 0.5 + 0.48 * x, t, LEAF],
                    Vec3::new(bend, r(36), r(37)),
                );
                if i > 0 && j > 0 {
                    mesh.quad(k - cols - 2, k - cols - 1, k - 1, k);
                }
            }
        }
    }

    fn flower(&self, mesh: &mut Mesh, joint: Vec3) {
        let n = (Vec3::Y + self.radial * 0.72).normalize();
        let tangent = self.across.cross(n);
        // Keep the entire blossom relative to the cane tip so all parts
        // close towards the same node before the coarse mesh takes over.
        let emit = |mesh: &mut Mesh, delta: Vec3, normal: Vec3, x: f32, y: f32| {
            mesh.vert(
                joint + delta,
                normal.normalize(),
                [self.id as f32 + 0.5 + 0.48 * x, y, PETAL],
                delta + Vec3::Y * 0.084,
            );
        };
        for i in 0..5 {
            let r = |salt| noise(self.id, i, salt);
            let (s, c) = (i as f32 * TAU / 5. + 0.17 * r(703)).sin_cos();
            let axis = self.across * c + tangent * s;
            let side = n.cross(axis);
            let radius = 0.024 + 0.009 * r(704);
            let lift = 0.17 + 0.24 * r(705);
            let start = mesh.vertices.len() as u32;
            for (t, w) in [(0., 0.055), (0.44, 0.31), (0.77, 0.42), (0.96, 0.30)] {
                for j in -1..=1 {
                    let x = j as f32;
                    let tip = t + (1. - x.abs()) * t * t * 0.09;
                    let y = lift * t * t + 0.11 * t * x.abs() + t * x * (r(706) - 0.5) * 0.14;
                    let delta = (axis * tip + side * (w * x) + n * y) * radius;
                    emit(
                        mesh,
                        delta,
                        n - axis * (2. * lift * t) - side * (0.32 * x),
                        x,
                        t,
                    );
                }
            }
            for j in 0..3 {
                for k in 0..2 {
                    let a = start + 3 * j + k;
                    mesh.quad(a, a + 1, a + 3, a + 4);
                }
            }
        }
        // Short golden stamens spiral out from the centre.
        for i in 0..14 {
            let (s, c) = (2.39996 * i as f32).sin_cos();
            let axis = self.across * c + tangent * s;
            let side = n.cross(axis);
            let reach = 0.004 + 0.006 * noise(self.id, i, 707);
            let tip = axis * reach + n * (0.003 + 0.004 * noise(self.id, i, 708));
            let start = mesh.vertices.len() as u32;
            for (p, w, t) in [
                (axis * 0.001, 0.00026, 2.),
                (tip * 0.79, 0.00029, 2.59),
                (tip, 0.00114, 2.78),
            ] {
                for x in [-1., 1.] {
                    emit(mesh, p + side * (w * x), n + axis * 0.52, x, t);
                }
            }
            emit(mesh, tip + n * 0.0013 + axis * 0.00085, n, 0., 3.);
            mesh.quad(start, start + 1, start + 2, start + 3);
            mesh.quad(start + 2, start + 3, start + 4, start + 5);
            mesh.indices.extend([start + 4, start + 5, start + 6]);
        }
    }

    fn emit(&self, mesh: &mut Mesh, fine: bool) {
        let mut last = self.axis(0.);
        for (i, t) in [0.40, 0.72, 1.].into_iter().enumerate() {
            let node = self.axis(t);
            let mid = self.axis(([0., 0.4, 0.72][i] + t) * 0.5);
            self.branch(
                mesh,
                [last, node],
                0.0075 - 0.003 * t,
                mid - 0.5 * (last + node),
                fine,
                false,
            );
            last = node;
            let sign = if (self.id + i as i32) % 2 == 0 {
                1.
            } else {
                -1.
            };
            let dir =
                (self.radial * (0.29 + t * 0.64) + self.across * sign * (1.21 - t)).normalize();
            let joint = node + dir * 0.085 + Vec3::Y * 0.032;
            self.branch(mesh, [node, joint], 0.0035, Vec3::ZERO, fine, false);
            let span = 0.155 + noise(self.id, i as i32, 487) * 0.089;
            for j in -1..=1 {
                let angle = j as f32 * 1.117;
                let axis = dir * angle.cos() + dir.cross(Vec3::Y) * angle.sin();
                let length = if j == 0 { span } else { span * 0.78 };
                self.leaflet(mesh, joint, axis, length, 3 * i as i32 + j + 1, fine);
            }
        }
        if fine && self.id < 3 {
            let top = last + Vec3::Y * 0.084;
            self.branch(mesh, [last, top], 0.0028, Vec3::ZERO, true, true);
            self.flower(mesh, top);
        }
    }
}

// Multiple scales of smooth seeded noise keep the edges continuous at
// cell boundaries. Gaps stay open even when the understory is dense.
fn runners(x: f32, z: f32, seed: u32) -> f32 {
    let patch = |u: f32, v: f32, salt: u32| {
        let (ix, iz) = (u.floor() as i32, v.floor() as i32);
        let ease = |t: f32| t * t * (3. - 2. * t);
        let (a, b) = (ease(u - u.floor()), ease(v - v.floor()));
        let row = |j| noise(ix, j, seed ^ salt) * (1. - a) + noise(ix + 1, j, seed ^ salt) * a;
        row(iz) * (1. - b) + row(iz + 1) * b
    };
    (2.41
        * (0.69 * patch(x * 0.16 + z * 0.07, z * 0.16 - x * 0.07, 0x5971)
            + 0.31 * patch(x * 0.53, z * 0.53, 0x5193)
            - 0.25))
        .clamp(0., 1.)
}

impl Mesh {
    pub(super) fn bramble_template(&mut self) {
        for fine in [false, true] {
            let first = self.indices.len() as u32;
            for cane in 0..CANES {
                Cane::new(cane).emit(self, fine);
            }
            let range = first..self.indices.len() as u32;
            if fine {
                self.bramble_fine = range;
            } else {
                self.bramble = range;
            }
        }
    }

    pub(super) fn brambles(
        &mut self,
        f: ForestSettings,
        x0: i32,
        z0: i32,
        cover: impl Fn(&Mesh, i32, i32) -> f32,
        tree: impl Fn(i32, i32) -> Option<[f32; 4]>,
    ) -> Range<u32> {
        let start = self.instances.len() as u32;
        if f.understory > 0. && f.density > 0. {
            for z in (z0..z0 + CELL).step_by(2) {
                for x in (x0..x0 + CELL).step_by(2) {
                    let shade = cover(self, x, z);
                    if shade < 0.08 || f.refined_patch(x, z) {
                        continue;
                    }
                    let light = ((shade - 0.08) * 3.9).clamp(0., 1.) * (1. - 0.68 * shade.powi(5));
                    for i in 0..4 {
                        let ix = x + i % 2;
                        let iz = z + i / 2;
                        let r = |salt: u32| noise(ix, iz, f.seed ^ salt);
                        let u = ix as f32 + 0.08 + 0.84 * r(18891);
                        let v = iz as f32 + 0.08 + 0.84 * r(18892);
                        let patch = runners(u, v, f.seed);
                        if r(18893) > f.understory * light * (0.045 + 0.89 * patch * patch)
                            || f.is_cleared(u, v, 1.1)
                            || (f.river && bank(u, v) < 8.5)
                        {
                            continue;
                        }
                        let tx = ix.div_euclid(4);
                        let tz = iz.div_euclid(4);
                        if (-1..=1).any(|a| {
                            (-1..=1).any(|b| {
                                tree(tx + a, tz + b).is_some_and(|[px, _, pz, h]| {
                                    (px - u).powi(2) + (pz - v).powi(2) < (0.029 * h + 0.22).powi(2)
                                })
                            })
                        }) {
                            continue;
                        }
                        let dx = f.ground(u + 0.5, v) - f.ground(u - 0.5, v);
                        let dz = f.ground(u, v + 0.5) - f.ground(u, v - 0.5);
                        if dx * dx + dz * dz > 0.72 {
                            continue;
                        }
                        let size = (0.52 + 0.54 * r(18894))
                            * (0.67 + 0.51 * patch)
                            * (0.72 + 0.28 * f.understory);
                        self.instances.push(Instance {
                            base: [u, f.ground(u, v), v, size],
                            variation: [dx, dz, r(18895), shade],
                        });
                    }
                }
            }
        }
        start..self.instances.len() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blades_collapse_to_the_same_quad_and_flower_to_the_tip() {
        let mut m = Mesh::default();
        m.bramble_template();
        assert_eq!(m.bramble.len() / 3, 180);
        let mut count = 0;
        for id in 0..CANES {
            let c = Cane::new(id);
            let mut coarse = Mesh::default();
            let mut fine = Mesh::default();
            c.emit(&mut coarse, false);
            c.emit(&mut fine, true);
            let leaves = coarse
                .vertices
                .iter()
                .filter(|v| v.uv_kind[2] == LEAF)
                .collect::<Vec<_>>();
            let mut i = 0;
            for v in &fine.vertices {
                let p = Vec3::from(v.position);
                let n = Vec3::from(v.normal);
                assert!((n.length() - 1.).abs() < 1e-5);
                let [u, t, k] = v.uv_kind;
                assert_eq!(u.floor(), id as f32);
                if k == LEAF {
                    let idx = i / 12 * 4;
                    let [a, b, d] = [idx, idx + 1, idx + 2].map(|j| Vec3::from(leaves[j].position));
                    let flat = a + (b - a) * ((u.fract() - 0.02) / 0.96) + (d - a) * t;
                    assert!((p - n * v.tint[0]).distance(flat) < 1e-5);
                    i += 1;
                } else if k == PEDICEL || k == PETAL {
                    assert!((p - Vec3::from(v.tint)).distance(c.axis(1.)) < 1e-5);
                }
            }
            assert_eq!(i, 9 * 12);
            count += fine.indices.len();
        }
        assert_eq!(count, m.bramble_fine.len());
        assert_eq!(count / 3, 1638);
        let mut petals = 0;
        let mut tips = 0;
        for v in m.vertices.iter().filter(|v| v.uv_kind[2] == PETAL) {
            if v.uv_kind[1] == 3. {
                tips += 1;
            }
            if v.uv_kind[1] == 0. && v.uv_kind[0].fract() == 0.5 {
                petals += 1;
            }
        }
        assert_eq!((petals, tips), (3 * 5, 3 * 14));
    }
    #[test]
    fn brambles_follow_shaded_dry_slopes_and_keep_one_lod_per_root() {
        let f = ForestSettings {
            relief: 0.65,
            ..Default::default()
        };
        let mut m = Mesh::default();
        for (understory, shade) in [(0., 0.42), (1., 0.)] {
            assert!(
                m.brambles(
                    ForestSettings { understory, ..f },
                    0,
                    0,
                    |_, _, _| shade,
                    |_, _| None
                )
                .is_empty()
            );
        }
        let mut m = Mesh::build(f);
        let mut total = 0;
        for cell in &m.cells {
            assert_eq!(cell.brambles.len(), cell.bramble_bounds.len());
            for i in cell.brambles.clone() {
                let p = &m.instances[i as usize];
                let [x, y, z, h] = p.base;
                let [dx, dz, _, shade] = p.variation;
                assert!(shade >= 0.08 && dx * dx + dz * dz <= 0.72 && bank(x, z) >= 8.5);
                assert_eq!(y, f.ground(x, z));
                total += 1;
                assert!(h > 0.);
                let (tx, tz) = ((x / 4.).floor() as i32, (z / 4.).floor() as i32);
                for a in tx - 1..=tx + 1 {
                    for b in tz - 1..=tz + 1 {
                        if let Some([px, _, pz, height]) = f.tree(a, b) {
                            assert!(
                                (px - x).powi(2) + (pz - z).powi(2)
                                    >= (0.029 * height + 0.22).powi(2)
                            );
                        }
                    }
                }
            }
        }
        assert!(total > 1000);
        let eye = Vec3::new(-31., f.ground(-31., -19.) + 1.58, -19.);
        let vp =
            Mat4::perspective_rh(1.3, 1.8, 0.1, 500.) * Mat4::look_to_rh(eye, Vec3::X, Vec3::Y);
        m.release_upload_data();
        for (aux, pitch) in [(false, 0.), (true, 0.), (true, 0.041), (true, 0.05)] {
            let mut ids = std::collections::BTreeSet::new();
            let mut fine = 0;
            let stats = plan(&m, eye, vp, 430., aux, pitch, |idx, r| {
                if idx == m.bramble_fine {
                    fine += r.len();
                }
                if idx == m.bramble || idx == m.bramble_fine {
                    for id in r {
                        assert!(ids.insert(id));
                    }
                }
            });
            assert_eq!(ids.len(), stats.visible_brambles as usize);
            assert_eq!(ids.is_empty(), pitch >= 0.046);
            assert_eq!(fine, stats.detailed_brambles as usize);
            assert_eq!(fine > 0, !aux);
        }
    }
}
