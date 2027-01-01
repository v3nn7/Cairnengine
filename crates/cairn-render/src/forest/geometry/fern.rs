//! Shared fronds and shaded colonies. Only the nearest plants carry
//! the folded blade surface. Detail collapses onto the four coarse spans.
use super::*;

const FRONDS: usize = 10;
const COARSE: usize = 4;
const FINE: usize = 32;

struct Frond {
    radial: Vec3,
    across: Vec3,
    reach: f32,
    lift: f32,
    sag: f32,
    roll: f32,
    half: f32,
    short: bool,
}

impl Frond {
    fn new(index: usize) -> Self {
        let r = |salt| noise(index as i32, 71, salt);
        let spread = (index as f32 + 0.7) / FRONDS as f32;
        let angle = index as f32 * 2.39996 + r(365) * 0.46;
        let radial = Vec3::new(angle.sin(), 0., angle.cos());
        let short = index % 3 == 1;
        let length = if short { 0.72 } else { 1. };
        Self {
            radial,
            across: radial.cross(Vec3::Y),
            reach: length * (0.21 + spread * 0.68),
            lift: length * (1.34 - spread * 0.35 + r(81) * 0.21),
            sag: length * (0.41 + 0.55 * spread + r(915) * 0.11),
            roll: r(351) - 0.5,
            half: (0.078 + 0.038 * r(9)) * if short { 1.19 } else { 1. },
            short,
        }
    }

    fn point(&self, t: f32, x: f32, fine: bool) -> (Vec3, Vec3) {
        let dir = self.radial;
        let side = self.across;
        let a = self.reach;
        let offset = self.roll * 0.24;
        let center = Vec3::Y * (self.lift * t - self.sag * t * t - 0.052)
            + dir * (0.014 + a * t * t)
            + side * (offset * t * t);
        let tangent = (Vec3::Y * (self.lift - 2. * self.sag * t)
            + dir * (2. * a * t)
            + side * (2. * offset * t))
            .normalize();
        let up = side.cross(tangent).normalize();
        let (s, c) = (self.roll * (2.3 * t - 0.68)).sin_cos();
        let width = (side * c + up * s).normalize();
        let n = width.cross(tangent).normalize();
        let mut p = center + width * (x * self.half);
        if fine {
            // Alternating folds curl along both sides of the central rib.
            let ripples = (t * 81. + self.roll * 6. + x * 1.35).sin();
            let fold = (0.31 + 0.15 * ripples) * (1. - 0.5 * t);
            p -= n * (self.half * x.abs() * fold);
        }
        (p, n)
    }

    // Match Mesh::quad's diagonal exactly at each additional vertex.
    fn coarse(&self, t: f32, x: f32, normal: bool) -> Vec3 {
        let span = t * COARSE as f32;
        let row = (span.floor() as usize).min(COARSE - 1);
        let a = row as f32 / COARSE as f32;
        let b = (row + 1) as f32 / COARSE as f32;
        let v = span - row as f32;
        let u = 0.5 * (x + 1.);
        let at = |t, x| {
            let (p, n) = self.point(t, x, false);
            if normal { n } else { p }
        };
        if u + v <= 1. {
            at(a, -1.) * (1. - u - v) + at(a, 1.) * u + at(b, -1.) * v
        } else {
            at(b, 1.) * (u + v - 1.) + at(b, -1.) * (1. - u) + at(a, 1.) * (1. - v)
        }
    }

    fn emit(&self, mesh: &mut Mesh, detail: bool, frond: usize) {
        let rows = if detail { FINE } else { COARSE };
        let cols = if detail { 3 } else { 2 };
        // Split the long frond at the midpoint. Both halves share the
        // physical row but use different texel windows in the atlas.
        for half in 0..2 {
            for j in 0..=rows / 2 {
                let t = 0.5 * half as f32 + j as f32 / rows as f32;
                let start = mesh.vertices.len() as u32;
                for i in 0..cols {
                    let x = 2. * i as f32 / (cols - 1) as f32 - 1.;
                    let (p, n) = self.point(t, x, detail);
                    // The shader adds the fine geometric normal only while the
                    // folds are visible. Keep the interpolated coarse normal
                    // unnormalized until the fragment stage at both levels.
                    let (delta, n) = if detail {
                        (p - self.coarse(t, x, false), self.coarse(t, x, true))
                    } else {
                        (Vec3::ZERO, n)
                    };
                    let u = if self.short {
                        422. + x * 74.
                    } else {
                        82. + 172. * half as f32 + x * 79.
                    };
                    mesh.vert(p, n, [frond as f32 + u / 512., t, 3.], delta);
                    if j > 0 && i > 0 {
                        let k = start + i;
                        mesh.quad(k - cols - 1, k - cols, k - 1, k);
                    }
                }
            }
        }
    }
}

impl Mesh {
    pub(super) fn fern_template(&mut self) {
        for detail in [false, true] {
            let first = self.indices.len() as u32;
            for i in 0..FRONDS {
                Frond::new(i).emit(self, detail, i);
            }
            let range = first..self.indices.len() as u32;
            if detail {
                self.fern_fine = range;
            } else {
                self.fern = range;
            }
        }
    }

    pub(super) fn ferns(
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
                    if shade < 0.043 || f.refined_patch(x, z) {
                        continue;
                    }
                    let r = |k| noise(x, z, f.seed ^ k);
                    let u = x as f32 + 0.18 + 1.64 * r(830);
                    let v = z as f32 + 0.18 + 1.64 * r(831);
                    let pocket = (0.55
                        + 0.33 * (u * 0.53 + v * 0.31).sin()
                        + 0.21 * (u * 0.73 - v * 0.57).cos()
                        + 0.16 * (v * 1.57 - u * 0.45).sin())
                    .clamp(0., 1.);
                    let chance = f.understory * (shade * 3.4).min(1.) * (0.21 + 0.92 * pocket);
                    if f.is_cleared(u, v, 0.7) {
                        continue;
                    }
                    if r(834) > chance || (f.river && bank(u, v) < 7.5) {
                        continue;
                    }
                    let ix = x.div_euclid(4);
                    let iz = z.div_euclid(4);
                    if (-1..=1).any(|a| {
                        (-1..=1).any(|b| {
                            tree(ix + a, iz + b).is_some_and(|[tx, _, tz, h]| {
                                (tx - u).powi(2) + (tz - v).powi(2) < (0.031 * h + 0.14).powi(2)
                            })
                        })
                    }) {
                        continue;
                    }
                    let h = (0.48 + 0.69 * r(836))
                        * (0.74 + 0.42 * pocket)
                        * (0.58 + 0.42 * f.understory);
                    self.place(
                        Vec3::new(u, f.ground(u, v), v),
                        h,
                        r(838),
                        0.83 + 0.33 * r(842),
                    );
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
    fn folds_rejoin_the_coarse_frond_and_preserve_the_atlas_seam() {
        let mut mesh = Mesh::default();
        mesh.fern_template();
        assert_eq!(mesh.fern.len(), FRONDS * COARSE * 6);
        assert_eq!(mesh.fern_fine.len(), FRONDS * FINE * 12);
        for (detail, rows, cols) in [(false, COARSE, 2), (true, FINE, 3)] {
            let range = if detail { &mesh.fern_fine } else { &mesh.fern };
            let mut first = mesh.indices[range.start as usize] as usize;
            let half = (rows / 2 + 1) * cols;
            for i in 0..FRONDS {
                let face = Frond::new(i);
                let vertices = &mesh.vertices[first..first + half * 2];
                for j in 0..cols {
                    let a = vertices[half - cols + j];
                    let b = vertices[half + j];
                    assert_eq!(
                        (a.position, a.normal, a.tint),
                        (b.position, b.normal, b.tint)
                    );
                    assert_eq!(a.uv_kind[1], 0.5);
                    assert_eq!(b.uv_kind[1], 0.5);
                }
                for (j, v) in vertices.iter().enumerate() {
                    let x = 2. * (j % cols) as f32 / (cols - 1) as f32 - 1.;
                    let delta = Vec3::from(v.tint);
                    let p = Vec3::from(v.position);
                    let normal = Vec3::from(v.normal);
                    assert!(p.is_finite() && (0.7..=1.001).contains(&normal.length()));
                    assert!(normal.distance(face.coarse(v.uv_kind[1], x, true)) < 1e-5);
                    assert_eq!(v.uv_kind[0].floor(), i as f32);
                    assert!(delta.length() < 0.16);
                    assert!((p - delta).distance(face.coarse(v.uv_kind[1], x, false)) < 1e-5);
                }
                first += 2 * half;
            }
        }
    }

    #[test]
    fn colonies_use_bare_ground_between_trunks_and_obey_detail_limits() {
        let f = ForestSettings {
            relief: 0.65,
            ..Default::default()
        };
        let mut mesh = Mesh::build(f);
        let mut count = 0;
        let mut near = Vec::new();
        for cell in &mesh.cells {
            let instances = &mesh.instances[cell.ferns.start as usize..cell.ferns.end as usize];
            assert_eq!(instances.len(), cell.fern_bounds.len());
            for (p, b) in instances.iter().zip(&cell.fern_bounds) {
                let [x, y, z, h] = p.base;
                assert_eq!(y, f.ground(x, z));
                assert!(bank(x, z) >= 7.5 && b.w > h);
                if (-31. ..-21.).contains(&x) && (-22. ..-13.).contains(&z) && h > 0.72 {
                    near.push(p.base);
                }
                let (ix, iz) = (x.floor() as i32 / 4, z.floor() as i32 / 4);
                for i in ix - 2..=ix + 2 {
                    for j in iz - 2..=iz + 2 {
                        if let Some([a, _, b, h]) = f.tree(i, j) {
                            assert!(
                                (a - x).powi(2) + (b - z).powi(2) >= (0.031 * h + 0.14).powi(2)
                            );
                        }
                    }
                }
                count += 1;
            }
        }
        assert!(count > 1000 && !near.is_empty());
        let eye = Vec3::new(-31., f.ground(-31., -19.) + 1.58, -19.);
        let vp =
            Mat4::perspective_rh(1.3, 1.8, 0.1, 500.) * Mat4::look_to_rh(eye, Vec3::X, Vec3::Y);
        mesh.release_upload_data();
        for (aux, pitch) in [(false, 0.), (true, 0.), (true, 0.041), (true, 0.05)] {
            let mut ids = std::collections::BTreeSet::new();
            let mut fine = 0;
            let stats = plan(&mesh, eye, vp, 430., aux, pitch, |idx, r| {
                if idx == mesh.fern_fine {
                    assert!(!aux);
                    fine += r.len();
                }
                if idx == mesh.fern || idx == mesh.fern_fine {
                    for id in r {
                        assert!(ids.insert(id));
                    }
                }
            });
            assert_eq!(ids.len(), stats.visible_ferns as usize);
            assert_eq!(ids.is_empty(), pitch >= 0.046);
            assert_eq!(fine, stats.detailed_ferns as usize);
            assert_eq!(fine > 0, !aux);
        }
        // Height alone should remove the folded geometry, but leave
        // coarse silhouettes over their imprints when viewed from above.
        let [x, y, z, _] = near[0];
        let high = Vec3::new(x, y + 60., z);
        let overhead =
            Mat4::perspective_rh(0.7, 1.8, 0.1, 500.) * Mat4::look_to_rh(high, -Vec3::Y, Vec3::Z);
        let stats = plan(&mesh, high, overhead, 430., false, 0., |_, _| {});
        assert!(stats.visible_ferns > 0);
        assert_eq!(stats.detailed_ferns, 0);
    }

    #[test]
    fn no_ferns_on_unshaded_meadow_or_with_ground_cover_disabled() {
        let mut mesh = Mesh::default();
        let f = ForestSettings::default();
        for (amount, shade) in [(0., 0.74), (1., 0.)] {
            let f = ForestSettings {
                understory: amount,
                ..f
            };
            assert!(mesh.ferns(f, 0, 0, |_, _, _| shade, |_, _| None).is_empty());
        }
    }
}
