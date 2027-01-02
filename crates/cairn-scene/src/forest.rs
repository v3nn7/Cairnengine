//! A reproducible landscape shared by rendering and the walking controller.
use serde::{Deserialize, Serialize};

pub mod highland;

pub const HALF_SIZE: i32 = 384;
pub const STEP: i32 = 2;
/// Subdivisions per metre only at the wet edge. All coordinates passed
/// to shore_vertex are integer multiples of this grid, including for z < 0.
pub const SHORE_DIVISIONS: i32 = 4;
pub const RIVER_LEVEL: f32 = -10.;
pub const RIVER_AXIS_X: f32 = 52.;
/// Amplitude (m) and spatial frequency (rad/m) of the sine and cosine bends.
pub const RIVER_BENDS: [[f32; 2]; 2] = [[9., 0.044], [3.2, 0.092]];
pub fn river_center(z: f32) -> f32 {
    let [[a, k], [b, l]] = RIVER_BENDS;
    RIVER_AXIS_X + a * (z * k).sin() + b * (z * l).cos()
}
pub fn bank(x: f32, z: f32) -> f32 {
    (x - river_center(z)).abs() + ((z.abs() - 145.).max(0.) * 0.65)
}

/// Overall shape of the landscape.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Landform {
    /// Woodland around a clearing, optionally with a river.
    #[default]
    Woodland,
    /// Hillside meadow above a gorge with a rock wall and distant hills.
    Highland,
}
impl Landform {
    fn is_woodland(&self) -> bool {
        *self == Self::Woodland
    }
}

/// Level ground without plants, for a road, a house or a parked car.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Clearing {
    /// Middle on the X and Z axes in meters.
    pub center: [f32; 2],
    pub half_size: [f32; 2],
}
impl Clearing {
    /// Width of the slope back to the natural terrain.
    const MARGIN: f32 = 5.;
    /// Distance outside the rectangle, zero inside.
    pub fn distance(self, x: f32, z: f32) -> f32 {
        let d = |v: f32, i: usize| ((v - self.center[i]).abs() - self.half_size[i]).max(0.);
        d(x, 0).hypot(d(z, 1))
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ForestSettings {
    #[serde(skip_serializing_if = "Landform::is_woodland")]
    pub landform: Landform,
    pub seed: u32,
    pub density: f32,
    pub relief: f32,
    pub understory: f32,
    pub view_distance: f32,
    pub wind: f32,
    pub rain: f32,
    /// Relative strength of shadowed air in the woodland. Zero skips integration.
    pub mist: f32,
    /// None follows the scene's CloudLayer marker. Some(0) forces a clear sky.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cloud_cover: Option<f32>,
    pub river: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clearing: Option<Clearing>,
    /// Distant scenery beyond the simulated terrain. Legacy scenes opt in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub horizon: bool,
}
impl Default for ForestSettings {
    fn default() -> Self {
        Self {
            landform: Landform::Woodland,
            seed: 31415,
            density: 0.83,
            relief: 1.,
            understory: 0.92,
            view_distance: 430.,
            wind: 0.55,
            rain: 0.,
            mist: 1.,
            cloud_cover: None,
            river: true,
            clearing: None,
            horizon: false,
        }
    }
}
impl ForestSettings {
    pub fn bounded(self) -> Self {
        let safe = |v: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { lo };
        Self {
            density: safe(self.density, 0., 1.),
            relief: safe(self.relief, 0., 1.6),
            understory: safe(self.understory, 0., 1.),
            wind: safe(self.wind, 0., 1.5),
            rain: safe(self.rain, 0., 1.),
            mist: safe(self.mist, 0., 2.),
            cloud_cover: self.cloud_cover.map(|v| safe(v, 0., 1.)),
            view_distance: safe(self.view_distance, 48., 500.),
            river: self.has_river(),
            clearing: self.clearing.filter(|c| {
                c.center.iter().chain(&c.half_size).all(|v| v.is_finite())
                    && c.half_size.iter().all(|v| (0.5..=100.).contains(v))
            }),
            // The far side of the gorge belongs to the landform itself.
            horizon: self.horizon || self.landform == Landform::Highland,
            ..self
        }
    }
    /// The river is carved into the woodland only.
    pub fn has_river(self) -> bool {
        self.river && self.landform == Landform::Woodland
    }
    /// A ready-to-use open landscape.
    pub fn highland() -> Self {
        Self {
            landform: Landform::Highland,
            density: 1.,
            understory: 1.,
            view_distance: 430.,
            wind: 0.5,
            mist: 0.35,
            cloud_cover: Some(0.4),
            river: false,
            horizon: true,
            ..Self::default()
        }
    }
    pub fn rain_cloud_cover(self) -> f32 {
        0.435 + 0.078 * self.bounded().rain
    }
    /// Shingle bars favour the insides of bends. The two noise fields
    /// place a sequence of broad banks and break their edges into tongues
    /// aligned approximately with the river. Sample in world coordinates
    /// so independent terrain cells, plants and stones agree at seams.
    pub fn bank_gravel(self, x: f32, z: f32) -> f32 {
        if !self.river {
            return 0.;
        }
        let offset = x - river_center(z);
        let width = (offset.abs() * 0.5).clamp(0., 1.);
        self.deposit(x, z, Self::bend(offset.signum(), z) * width)
    }
    fn bend(side: f32, z: f32) -> f32 {
        let [[a, k], [b, l]] = RIVER_BENDS;
        let curvature = a * k * k * (z * k).sin() + b * l * l * (z * l).cos();
        (-side * curvature * 26.).clamp(-1., 1.)
    }
    fn deposit(self, x: f32, z: f32, inner: f32) -> f32 {
        let u = x - RIVER_AXIS_X;
        let broad = bank_noise(u * 0.117, z * 0.086, self.seed ^ 0x31a0);
        let narrow = bank_noise(
            u * 0.43 - z * 0.078,
            z * 0.254 + u * 0.147,
            self.seed ^ 0xa837,
        );
        let t = (0.5 + (0.69 * broad + 0.31 * narrow + 0.126 * inner - 0.537) * 3.65).clamp(0., 1.);
        t * t * (3. - 2. * t)
    }
    /// Whether plants with the given reach must stay away from here.
    pub fn is_cleared(self, x: f32, z: f32, reach: f32) -> bool {
        self.clearing.is_some_and(|c| c.distance(x, z) < reach)
    }
    /// Grid corner in metres. The central clearing is at elevation zero.
    pub fn elevation(self, x: f32, z: f32) -> f32 {
        let natural = self.natural_elevation(x, z);
        let Some(c) = self.clearing else {
            return natural;
        };
        let d = c.distance(x, z);
        if d >= Clearing::MARGIN {
            return natural;
        }
        let t = d / Clearing::MARGIN;
        let level = self.natural_elevation(c.center[0], c.center[1]);
        level + (natural - level) * t * t * (3. - 2. * t)
    }
    fn natural_elevation(self, x: f32, z: f32) -> f32 {
        if self.landform == Landform::Highland {
            return highland::height(self.seed, x, z) * self.relief.min(1.1);
        }
        let d = (x * x + z * z).sqrt();
        let k = (d / 92.).min(1.);
        let ridge = 15. * (x * 0.026 + z * 0.017).sin()
            + 10. * (z * 0.042 - x * 0.018).sin()
            + 6. * (x * 0.068 + z * 0.028).sin()
            + 3. * (z * 0.094 + x * 0.053).cos();
        let valley = -18. * (1. - (-d * 0.018).exp()) + 0.165 * (d - 105.).max(0.);
        let edge = ((HALF_SIZE as f32 - x.abs().max(z.abs())) / 24.).clamp(0., 1.);
        let natural = self.relief
            * edge
            * (ridge * k
                + valley
                + 0.38 * (x * 0.23 - z * 0.19).sin()
                + 0.16 * (x * 0.47 + z * 0.31).sin());
        if !self.river {
            return natural;
        }
        let b = bank(x, z);
        let w = ((b - 17.) / 34.).clamp(0., 1.);
        let mut bed =
            RIVER_LEVEL + ((b - 5.) * 0.36).clamp(-1.5, 4.) + 0.22 * (z * 0.39 + x * 0.22).sin();
        if (1.0..10.0).contains(&b) {
            // Expose a shallow shelf on the inside of a bend. On the outer
            // bank the current cuts into the slope. Both effects die out
            // before the channel centre and the surrounding meadow.
            let offset = x - river_center(z);
            let inner = Self::bend(offset.signum(), z);
            let weight = ((b - 1.) * 0.5).clamp(0., 1.) * ((10. - b) / 4.).clamp(0., 1.);
            // Preserve every metre anchor while resolving the bank between
            // them. Avoid turning the old integer noise into vertical steps.
            let roughness = bank_noise(x, z, self.seed ^ 10571) - 0.5;
            let bar = 0.13 * (z * 0.66 + x * 0.28).sin() + 0.09 * (z * 0.21 - x * 0.58).sin();
            let shelf = inner * (0.25 - 0.09 * (b - 5.));
            bed += weight * (shelf + bar + 0.29 * roughness);
            // Flatten the top of a bar just above the water and cut a
            // steeper turf lip elsewhere. Keep the centreline and dry
            // seven-metre tree boundary unchanged, including at the ends.
            if (2.1..7.).contains(&b) {
                let deposit = self.deposit(x, z, inner * (offset.abs() * 0.5).min(1.));
                let at_edge = ((b - 2.1) * 0.63).min(1.) * ((7. - b) * 0.77).min(1.);
                let rise = bed - RIVER_LEVEL;
                let notch =
                    bank_noise((x - RIVER_AXIS_X) * 0.37, z * 0.45, self.seed ^ 0x81d7) - 0.5;
                let scour = (rise * 0.69 - 0.074 + notch * 0.38).clamp(-0.23, 0.16);
                let fan = (0.116 - rise * 0.44 + notch * 0.23).clamp(-0.13, 0.24);
                bed += at_edge * (scour + (fan - scour) * deposit);
            }
        }
        let blend = w * w * (3. - 2. * w);
        bed + (natural.max(RIVER_LEVEL + 1.) - bed) * blend
            + (natural - RIVER_LEVEL - 1.).min(0.)
                * (((x - 52.).abs() - 30.).max(z.abs() - 165.) / 25.).clamp(0., 1.)
                * blend
    }
    /// Only split two-metre cells in the river corridor. The lower corner
    /// is aligned to the original grid, including at negative coordinates.
    pub fn refined_patch(self, x: i32, z: i32) -> bool {
        self.river
            && (30..76).contains(&x)
            && (-160..160).contains(&z)
            && bank(x as f32 + 1., z as f32 + 1.) < 8.5
    }
    /// Midpoints bordering a coarse cell must lie on its existing edge.
    /// Both neighbours derive this decision from global grid coordinates.
    pub fn terrain_vertex(self, x: i32, z: i32) -> f32 {
        if self.river && (x & 1) != (z & 1) {
            let (dx, dz) = (x & 1, z & 1);
            let u = x - dx;
            let v = z - dz;
            if !self.refined_patch(u, v) || !self.refined_patch(u - STEP * dz, v - STEP * dx) {
                return 0.5
                    * (self.elevation(u as f32, v as f32)
                        + self.elevation((x + dx) as f32, (z + dz) as f32));
            }
        }
        self.elevation(x as f32, z as f32)
    }
    /// One-metre tiles crossing the wet margin. Leave a ring of 1 m
    /// tiles next to the 2 m grid so a stitched edge has just two scales.
    pub fn shore_patch(self, x: i32, z: i32) -> bool {
        let refined = |u: i32, v: i32| self.refined_patch(u & !1, v & !1);
        if !refined(x, z) {
            return false;
        }
        let (u, v) = (x as f32 + 0.5, z as f32 + 0.5);
        (bank(u, v) - 5.).abs() <= 2.65
            && (self.elevation(u, v) - RIVER_LEVEL).abs() < 0.43
            && refined(x - 1, z)
            && refined(x + 1, z)
            && refined(x, z - 1)
            && refined(x, z + 1)
    }

    /// Quarter-metre grid. At the outer edge, all intermediate vertices
    /// must lie on the adjacent 1 m triangle. The same rule works when
    /// the two sides are generated in independent 32 m render cells.
    pub fn shore_vertex(self, qx: i32, qz: i32) -> f32 {
        const N: i32 = SHORE_DIVISIONS;
        let (x, z) = (qx.div_euclid(N), qz.div_euclid(N));
        let (dx, dz) = (qx.rem_euclid(N), qz.rem_euclid(N));
        if dx == 0 && dz == 0 {
            return self.terrain_vertex(x, z);
        }
        let horizontal = dz == 0;
        if (dx == 0 || horizontal)
            && (!self.shore_patch(x, z)
                || !self.shore_patch(x - i32::from(dx == 0), z - i32::from(horizontal)))
        {
            let a = self.terrain_vertex(x, z);
            let b = self.terrain_vertex(x + i32::from(horizontal), z + i32::from(dx == 0));
            return a + (b - a) * ((dx + dz) as f32 / N as f32);
        }
        let (u, v) = (qx as f32 / N as f32, qz as f32 / N as f32);
        let y = self.elevation(u, v);
        // Scallops from erosion and small deposits along the waterline.
        // Taper into the existing metre samples and the deeper channel.
        let envelope = (1. - (y - RIVER_LEVEL).abs() * 1.65).max(0.);
        let ripple = bank_noise(u * 2., v * 2., self.seed ^ 0x3e17) - 0.5;
        let grit = noise(qx, qz, self.seed ^ 0x149e) - 0.5;
        y + envelope * (ripple * 0.106 + grit * 0.045)
    }

    /// Same diagonal and interpolation as the terrain index buffer.
    pub fn ground(self, x: f32, z: f32) -> f32 {
        let f = self.bounded();
        if x.abs().max(z.abs()) >= HALF_SIZE as f32 {
            return if f.landform == Landform::Highland {
                f.elevation(x, z)
            } else {
                0.
            };
        }
        let (gx, gz) = (x.floor() as i32, z.floor() as i32);
        let (cx, cz) = (gx & !1, gz & !1);
        let refined = f.refined_patch(cx, cz);
        let shore = refined && f.shore_patch(gx, gz);
        let (x, z, ix, iz, step) = if shore {
            let (u, v) = (x * SHORE_DIVISIONS as f32, z * SHORE_DIVISIONS as f32);
            (u, v, u.floor() as i32, v.floor() as i32, 1)
        } else if refined {
            (x, z, gx, gz, 1)
        } else {
            (x, z, cx, cz, STEP)
        };
        let vertex = |u, v| {
            if shore {
                f.shore_vertex(u, v)
            } else {
                f.terrain_vertex(u, v)
            }
        };
        let (u, v) = ((x - ix as f32) / step as f32, (z - iz as f32) / step as f32);
        let b = vertex(ix + step, iz);
        let c = vertex(ix, iz + step);
        if u + v <= 1. {
            vertex(ix, iz) * (1. - u - v) + b * u + c * v
        } else {
            vertex(ix + step, iz + step) * (u + v - 1.) + b * (1. - v) + c * (1. - u)
        }
    }
    /// One candidate per jittered 4 m cell, with clumps, gaps and open glades.
    pub fn tree(self, ix: i32, iz: i32) -> Option<[f32; 4]> {
        let rand = |salt| noise(ix, iz, self.seed ^ salt);
        let x = 4. * (ix as f32 + 0.09 + 0.82 * rand(1));
        let z = 4. * (iz as f32 + 0.09 + 0.82 * rand(2));
        if self.is_cleared(x, z, 1.6) {
            return None;
        }
        if self.landform == Landform::Highland {
            if x.abs().max(z.abs()) >= HALF_SIZE as f32 || x.hypot(z) < 13. {
                return None;
            }
            let cover = highland::cover(self.seed, x, z);
            if rand(3) >= self.density * 0.93 * cover {
                return None;
            }
            // Young trees at the margin, tall ones in the closed stand.
            let height = (6.6 + 7.4 * rand(4)) * (0.48 + 0.52 * cover);
            return Some([x, self.ground(x, z), z, height]);
        }
        if x.abs().max(z.abs()) >= HALF_SIZE as f32
            || (x / 16.).powi(2) + ((z + 4.) / 23.).powi(2) < 1.
        {
            return None;
        }
        let mass = (x * 0.061 + z * 0.037).sin()
            + 0.77 * (z * 0.09 - x * 0.029).cos()
            + 0.42 * ((x + z) * 0.164).sin();
        if self.river && (bank(x, z) < 7. || (x > 52. && bank(x, z) < 22. && z.abs() < 34.)) {
            return None;
        }
        if rand(3) >= self.density * (0.78 + 0.54 * mass).clamp(0.025, 1.12) {
            return None;
        }
        Some([x, self.ground(x, z), z, 6.8 + 7.5 * rand(4) + 1.4 * mass])
    }
}
fn bank_noise(x: f32, z: f32, seed: u32) -> f32 {
    let (ix, iz) = (x.floor() as i32, z.floor() as i32);
    let smooth = |t: f32| t * t * (3. - 2. * t);
    let (u, v) = (smooth(x - ix as f32), smooth(z - iz as f32));
    let a = noise(ix, iz, seed);
    if u == 0. && v == 0. {
        return a;
    }
    let c = noise(ix, iz + 1, seed);
    let top = a + u * (noise(ix + 1, iz, seed) - a);
    let bottom = c + u * (noise(ix + 1, iz + 1, seed) - c);
    top + (bottom - top) * v
}
pub fn noise(ix: i32, iz: i32, seed: u32) -> f32 {
    let mut s = (ix as u32).wrapping_mul(0x9e3779b9) ^ (iz as u32).wrapping_mul(0x85ebca6b) ^ seed;
    s = (s ^ (s >> 16)).wrapping_mul(0x7feb352d);
    s = (s ^ (s >> 15)).wrapping_mul(0x846ca68b);
    ((s ^ (s >> 16)) >> 8) as f32 / 16777216.
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distant_hills_are_optional_and_do_not_change_playable_ground() {
        let legacy: ForestSettings = serde_json::from_str(r#"{"seed":31415}"#).unwrap();
        assert!(!legacy.horizon);
        assert!(
            serde_json::to_value(legacy)
                .unwrap()
                .get("horizon")
                .is_none()
        );
        let hills = ForestSettings {
            horizon: true,
            ..legacy
        };
        assert_eq!(
            serde_json::from_value::<ForestSettings>(serde_json::to_value(hills).unwrap()).unwrap(),
            hills
        );
        for x in [-420., -384., -12., 51., 370., 384., 620.] {
            assert_eq!(legacy.ground(x, 15.), hills.ground(x, 15.));
        }
    }

    #[test]
    fn clearings_are_level_free_of_trees_and_leave_the_rest_unchanged() {
        let natural = ForestSettings::default();
        let f = ForestSettings {
            clearing: Some(Clearing {
                center: [-60., 40.],
                half_size: [8., 5.],
            }),
            ..natural
        };
        let level = natural.ground(-60., 40.);
        for (x, z) in [(-67., 36.), (-60., 40.), (-53., 44.)] {
            assert!((f.ground(x, z) - level).abs() < 1e-4);
        }
        assert_eq!(f.ground(-40., 40.), natural.ground(-40., 40.));
        for z in -40..40 {
            for x in -40..40 {
                match f.tree(x, z) {
                    Some([x, _, z, _]) => assert!(!f.is_cleared(x, z, 1.6)),
                    None => continue,
                }
            }
        }
        assert!(
            serde_json::to_value(natural)
                .unwrap()
                .get("clearing")
                .is_none()
        );
    }

    #[test]
    fn highland_is_optional_continuous_and_stays_in_the_encoded_height_range() {
        let legacy: ForestSettings = serde_json::from_str("{}").unwrap();
        assert!(legacy.landform == Landform::Woodland && legacy.has_river());
        assert!(
            serde_json::to_value(legacy)
                .unwrap()
                .get("landform")
                .is_none()
        );
        let text = serde_json::to_string(&ForestSettings::highland()).unwrap();
        for seed in [31415, 7, u32::MAX] {
            let f = ForestSettings {
                seed,
                ..serde_json::from_str(&text).unwrap()
            }
            .bounded();
            assert!(f.horizon && !f.river);
            for i in 0..360 {
                let (s, c) = (i as f32).to_radians().sin_cos();
                let rim = HALF_SIZE as f32 / s.abs().max(c.abs());
                // No step at the edge of the playable square, and no wall inside it.
                let step = f.elevation(s * (rim - 0.5), c * (rim - 0.5))
                    - f.elevation(s * (rim + 0.5), c * (rim + 0.5));
                assert!(step.abs() < 1.5, "{seed} {i}: {step}");
                let scarp = highland::scarp(seed, s * rim, c * rim);
                assert!(scarp.foot > rim + 8. && scarp.top > scarp.foot + 4.);
                let at = |r: f32| highland::height(seed, s * r, c * r);
                for r in [scarp.foot, scarp.top] {
                    assert!((at(r - 0.01) - at(r + 0.01)).abs() < 0.3);
                }
            }
            for z in (-380..=380).step_by(20) {
                for x in (-380..=380).step_by(20) {
                    let y = f.ground(x as f32, z as f32);
                    assert!((-95.0..60.).contains(&y), "{x} {z}: {y}");
                    assert!((0.0..=1.).contains(&highland::cover(seed, x as f32, z as f32)));
                }
            }
            // The rock wall is high and steep in front of the meadow.
            let s = highland::scarp(seed, 0., -500.);
            let drop = highland::height(seed, 0., -s.top) - highland::height(seed, 0., -s.foot);
            assert!(
                s.rock == 1. && drop > 1.6 * (s.top - s.foot),
                "{drop} {s:?}"
            );
        }
    }

    #[test]
    fn bank_refinement_is_continuous_across_cell_boundaries() {
        let f = ForestSettings::default();
        let mut edges = 0;
        for z in (-160..160).step_by(2) {
            for x in (30..76).step_by(2) {
                if !f.refined_patch(x, z) {
                    continue;
                }
                assert_eq!(
                    f.ground((x + 1) as f32, (z + 1) as f32),
                    f.elevation((x + 1) as f32, (z + 1) as f32)
                );
                for (dx, dz) in [(-1, 0), (1, 0), (0, 1), (0, -1)] {
                    if f.refined_patch(x + 2 * dx, z + 2 * dz) {
                        continue;
                    }
                    edges += 1;
                    let u = (x + 1 + dx) as f32;
                    let v = (z + 1 + dz) as f32;
                    let a = f.ground(u - 0.0001 * dx as f32, v - 0.0001 * dz as f32);
                    let b = f.ground(u + 0.0001 * dx as f32, v + 0.0001 * dz as f32);
                    assert!((a - b).abs() < 0.0005);
                }
            }
        }
        assert!(edges > 200);
        assert!(!ForestSettings { river: false, ..f }.refined_patch(52, 0));
    }
    #[test]
    fn shore_preserves_metre_anchors_and_meets_coarser_triangles() {
        let f = ForestSettings::default();
        let mut tiles = 0;
        let mut edges = 0;
        let mut crossings = 0;
        let mut changed = 0;
        for z in -158..158 {
            for x in 30..76 {
                if !f.refined_patch(x & !1, z & !1) {
                    continue;
                }
                assert_eq!(f.ground(x as f32, z as f32), f.terrain_vertex(x, z));
                let heights =
                    [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| f.terrain_vertex(x + i, z + j));
                let crosses = heights.iter().any(|&y| y < RIVER_LEVEL)
                    && heights.iter().any(|&y| y > RIVER_LEVEL);
                if crosses {
                    crossings += 1;
                }
                if !f.shore_patch(x, z) {
                    continue;
                }
                tiles += 1;
                let center = f.ground(x as f32 + 0.5, z as f32 + 0.5);
                if crosses && (center - (heights[1] + heights[2]) * 0.5).abs() > 0.002 {
                    changed += 1;
                }
                for (i, j) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                    if f.shore_patch(x + i, z + j) {
                        continue;
                    }
                    assert!(f.refined_patch((x + i) & !1, (z + j) & !1));
                    for k in 1..SHORE_DIVISIONS {
                        let t = k as f32 / SHORE_DIVISIONS as f32;
                        let u = x as f32 + if i == 0 { t } else { i.max(0) as f32 };
                        let v = z as f32 + if j == 0 { t } else { j.max(0) as f32 };
                        let offset = (i as f32 * 0.0001, j as f32 * 0.0001);
                        let a = f.ground(u - offset.0, v - offset.1);
                        let b = f.ground(u + offset.0, v + offset.1);
                        assert!((a - b).abs() < 0.0006, "crack at {u} {v}");
                        edges += 1;
                    }
                }
            }
        }
        assert!(
            edges > 1000 && (800..2200).contains(&tiles),
            "{tiles} detailed tiles, {edges} edge probes"
        );
        assert!(
            changed * 10 > crossings * 9,
            "{changed} of {crossings} crossing tiles"
        );
        assert!(!ForestSettings { river: false, ..f }.shore_patch(55, 0));
    }

    #[test]
    fn shingle_bars_leave_open_turf_and_vary_along_each_bank() {
        for seed in [0, 31415, u32::MAX] {
            let f = ForestSettings {
                seed,
                ..Default::default()
            };
            for side in [-1., 1.] {
                let mut bare = 0;
                let mut bars = 0;
                for i in -560..=560 {
                    let z = i as f32 * 0.25;
                    let x = river_center(z) + 5. * side;
                    let g = f.bank_gravel(x, z);
                    assert!((0. ..=1.).contains(&g));
                    assert_eq!(ForestSettings { river: false, ..f }.bank_gravel(x, z), 0.);
                    assert!((g - f.bank_gravel(x + 0.0001, z - 0.0001)).abs() < 0.002);
                    bare += usize::from(g < 0.15);
                    bars += usize::from(g > 0.85);
                }
                assert!(bare > 110 && bars > 80, "{seed} {side} {bare} {bars}");
            }
        }
    }

    #[test]
    fn seeded_shore_leaves_an_open_channel_and_dry_tree_roots() {
        for seed in [0, 31415, u32::MAX] {
            let f = ForestSettings {
                seed,
                ..Default::default()
            };
            for i in -580..=580 {
                let z = i as f32 * 0.25;
                let x = river_center(z);
                assert!(f.ground(x, z) < RIVER_LEVEL - 0.54);
                for sign in [-1., 1.] {
                    assert!(
                        f.ground(x + sign * 7.0, z) > RIVER_LEVEL,
                        "seed {seed}, z {z}, side {sign}"
                    );
                }
            }
            for iz in -41..41 {
                for ix in 5..21 {
                    if let Some([_, y, _, _]) = f.tree(ix, iz) {
                        assert!(y > RIVER_LEVEL);
                    }
                }
            }
        }
        let a = ForestSettings::default();
        let b = ForestSettings { seed: 0, ..a };
        assert_ne!(a.ground(60., 0.), b.ground(60., 0.));
        assert_eq!(a.ground(80., 0.), b.ground(80., 0.));
    }

    #[test]
    fn explicit_cloud_cover_is_bounded_and_distinct_from_a_missing_marker_override() {
        let mut f: ForestSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(f.cloud_cover, None);
        assert!(
            serde_json::to_value(f)
                .unwrap()
                .get("cloud_cover")
                .is_none()
        );
        for v in [0., 0.4, 1.] {
            f.cloud_cover = Some(v);
            assert_eq!(
                serde_json::from_value::<ForestSettings>(serde_json::to_value(f).unwrap()).unwrap(),
                f
            );
        }
        f.cloud_cover = Some(1.7);
        assert_eq!(f.bounded().cloud_cover, Some(1.));
        f.cloud_cover = Some(f32::NAN);
        assert_eq!(f.bounded().cloud_cover, Some(0.));
    }
    #[test]
    fn legacy_woodland_has_bounded_mist_and_zero_is_preserved() {
        let mut f: ForestSettings = serde_json::from_str(r#"{"rain":0.5}"#).unwrap();
        assert_eq!(f.mist, 1.);
        for (setting, expected) in [(0., 0.), (3., 2.), (-1., 0.), (f32::NAN, 0.)] {
            f.mist = setting;
            assert_eq!(f.bounded().mist, expected);
        }
        f.mist = 0.;
        let bytes = serde_json::to_vec(&f).unwrap();
        assert_eq!(serde_json::from_slice::<ForestSettings>(&bytes).unwrap(), f);
    }
    #[test]
    fn terrain_interpolates_both_triangles_and_supports_legacy_scenes() {
        let mut scene = crate::Scene::default_demo();
        assert!(
            serde_json::to_value(&scene)
                .unwrap()
                .get("forest")
                .is_none()
        );
        let f = ForestSettings::default();
        for (x, z) in [(0., 0.), (-32., -16.), (22., -18.)] {
            assert_eq!(f.ground(x, z), f.elevation(x, z));
            assert!(
                (f.ground(x + 1., z + 1.)
                    - (f.elevation(x + 2., z) + f.elevation(x, z + 2.)) * 0.5)
                    .abs()
                    < 0.0001
            );
        }
        scene.forest = Some(f);
        let bytes = crate::next_38_save_migrations::encode(&scene).unwrap();
        assert_eq!(
            crate::next_38_save_migrations::decode(
                &bytes,
                crate::next_38_save_migrations::ReadPolicy::RequireChecksum
            )
            .unwrap()
            .scene
            .forest,
            Some(f)
        );
    }
}
