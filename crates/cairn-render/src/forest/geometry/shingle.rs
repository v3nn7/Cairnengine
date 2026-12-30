//! Coarse river deposits and small fragments in their lee. Resolve
//! neighbours once, before partitioning the accepted stones into cells.
use super::*;
use cairn_scene::forest::RIVER_LEVEL;

#[derive(Clone, Copy)]
struct Stone {
    position: Vec3,
    radius: f32,
    stretch: Vec3,
    key: [i32; 2],
    seed: u32,
}

impl Stone {
    fn candidate(
        f: ForestSettings,
        x: f32,
        z: f32,
        key: [i32; 2],
        piece: u32,
        parent: f32,
    ) -> Option<Self> {
        let seed = f.seed ^ piece.wrapping_mul(0x9e3779b9);
        let rand = |s| noise(key[0], key[1], seed ^ s);
        let deposit = f.bank_gravel(x, z);
        let large = piece == 0;
        if large && rand(453) > 0.012 + 0.45 * deposit * deposit {
            return None;
        }
        let y = f.ground(x, z);
        let rise = y - RIVER_LEVEL;
        let mut radius = if large {
            0.061 + rand(82).powi(1 + i32::from(rand(77) > 0.23)) * (0.154 + 0.16 * deposit)
        } else {
            parent * (0.16 + 0.32 * rand(82)).min(0.39)
        };
        // Fine gravel continues up the dry slope. Larger, exposed stones
        // settle near the waterline and give way to the clear channel.
        if !(-0.26..0.54).contains(&rise) {
            return None;
        }
        radius *= 1. - 0.57 * ((rise - 0.18) * 3.).clamp(0., 1.);
        if radius < 0.033 {
            return None;
        }
        let stretch = Vec3::new(1., 0.41 + rand(79) * 0.46, 0.65 + rand(76) * 0.63);
        let y = y - radius * stretch.y * (0.28 * rand(73) - 0.07);
        if y + radius * stretch.y < RIVER_LEVEL - 0.037 {
            return None;
        }
        Some(Self {
            position: Vec3::new(x, y, z),
            radius,
            stretch,
            key,
            seed,
        })
    }

    fn excludes(self, other: Self) -> bool {
        let delta = self.position - other.position;
        let rx = self.radius + other.radius;
        let rz = self.radius * self.stretch.z + other.radius * other.stretch.z;
        (delta.x / rx).powi(2) + (delta.z / rz).powi(2) < 1.02
    }

    fn footprint(self) -> StoneFootprint {
        StoneFootprint {
            x: self.position.x,
            z: self.position.z,
            radius: self.radius,
            stretch: self.stretch.z,
        }
    }
}

#[derive(Default)]
pub(super) struct Shingle(Vec<Stone>);

impl Shingle {
    pub(super) fn generate(f: ForestSettings) -> Self {
        if !f.river {
            return Self::default();
        }
        let mut candidates = Vec::new();
        // Sample both banks in global half-metre cells. Fragments can
        // land across a render tile boundary or the negative z axis.
        for iz in -320..320 {
            for ix in 60..152 {
                let rand = |s| noise(ix, iz, f.seed ^ s);
                let x = (ix as f32 + rand(92)) * 0.5;
                let z = (iz as f32 + rand(675)) * 0.5;
                if (bank(x, z) - 5.35).abs() > 2.56 {
                    continue;
                }
                let Some(rock) = Stone::candidate(f, x, z, [ix, iz], 0, 0.) else {
                    continue;
                };
                candidates.push(rock);
                if rock.radius < 0.123 {
                    continue;
                }
                let count = 2 + (rand(107) * 3.) as u32;
                for piece in 1..=count {
                    let a = rand(201 + piece) * TAU;
                    let span = rock.radius * (1.16 + 1.54 * rand(270 + piece));
                    let u = x + span * a.sin() * 0.8;
                    let v = z + span * (a.cos() + 0.28);
                    if let Some(pebble) = Stone::candidate(f, u, v, [ix, iz], piece, rock.radius) {
                        candidates.push(pebble);
                    }
                }
            }
        }
        // Larger stones take priority, with the original sampling order
        // breaking ties. Even the widest pair spans less than one metre.
        candidates.sort_by(|a, b| b.radius.total_cmp(&a.radius));
        let mut stones: Vec<Stone> = Vec::new();
        let mut bins = vec![Vec::<usize>::new(); wake::WIDTH * wake::DEPTH];
        for rock in candidates {
            let p = glam::vec2(rock.position.x, rock.position.z) - wake::ORIGIN;
            let id = p.y.floor() as usize * wake::WIDTH + p.x.floor() as usize;
            if [id - wake::WIDTH, id, id + wake::WIDTH]
                .into_iter()
                .any(|row| {
                    bins[row - 1..=row + 1]
                        .iter()
                        .flatten()
                        .any(|&i| rock.excludes(stones[i]))
                })
            {
                continue;
            }
            bins[id].push(stones.len());
            stones.push(rock);
        }
        Self(stones)
    }
}

impl Mesh {
    pub(super) fn stones(
        &mut self,
        f: ForestSettings,
        x0: i32,
        z0: i32,
        bed: &Shingle,
    ) -> Vec<StoneFootprint> {
        let mut rocks = Vec::new();
        if bed.0.is_empty() || !(0..96).contains(&x0) || !(-160..160).contains(&z0) {
            return rocks;
        }
        for &rock in &bed.0 {
            let Stone {
                position: p,
                radius,
                stretch,
                key: [ix, iz],
                seed,
            } = rock;
            let dx = p.x - x0 as f32;
            let dz = p.z - z0 as f32;
            // Keep a metre of ghosts for plant exclusion and baked soil
            // contact. Only the half-open owner emits geometry and wakes.
            if !(-1.0..CELL as f32 + 1.).contains(&dx) || !(-1.0..CELL as f32 + 1.).contains(&dz) {
                continue;
            }
            rocks.push(rock.footprint());
            if !(0.0..CELL as f32).contains(&dx) || !(0.0..CELL as f32).contains(&dz) {
                continue;
            }
            self.stone_shade
                .push([p.x, p.z, radius, radius * stretch.z]);
            let rand = |s| noise(ix, iz, seed ^ s);
            let color = rand(749);
            let tint = Vec3::new(0.54 + color * 0.89, rand(701), rand(702));
            // Closed, water-worn stones. Tilt the strata across the
            // whole stone so that neighbouring faces meet at the rim.
            let lean = Vec3::new(rand(491) - 0.5, 0., rand(492) - 0.5) * 0.48;
            // Project the sphere radially onto five fracture planes.
            // Retain one closed surface for both wake intersections and
            // shading, with the same seams at every level of the stone.
            let slab = rand(93);
            let planes: [Vec3; 5] = std::array::from_fn(|i| {
                let j = i as u32;
                if i == 0 {
                    return Vec3::new(0.55 * (rand(60) - 0.5), 1., 0.55 * (rand(61) - 0.5))
                        / (1.05 - 0.47 * slab);
                }
                let angle = TAU * (rand(95) + 0.25 * j as f32 + 0.086 * rand(310 + j));
                let (s, c) = angle.sin_cos();
                Vec3::new(s, rand(330 + j) * 0.63 - 0.24, c).normalize()
                    / (0.61 + 0.45 * rand(350 + j))
            });
            let base = self.vertices.len() as u32;
            let mut vertex = |local: Vec3, h: f32| {
                let mut cut = Vec3::ZERO;
                let mut extent = 0.;
                for plane in &planes {
                    let distance = local.dot(*plane);
                    if distance > extent {
                        extent = distance;
                        cut = *plane;
                    }
                }
                let q = local * stretch / extent.max(1.);
                let point = p + (q + Vec3::Y * lean.dot(q)) * radius;
                let blend = 0.72 * ((extent - 0.92) * 5.).clamp(0., 1.);
                let n = local.lerp(cut.normalize_or_zero(), blend) / stretch;
                let normal = (n - lean * n.y).normalize();
                self.vert(point, normal, [h, color, -3.], tint);
            };
            for h in [-1., 1.] {
                vertex(Vec3::Y * h, h);
            }
            // Large stones need rounder shoulders at eye level. Keep
            // the same seven seeded lobes and insert intermediate
            // directions, leaving the much more numerous pebbles cheap.
            let large = radius >= 0.18;
            let sides = if large { 14 } else { 7 };
            let profile: &[(f32, f32)] = if large {
                &[(-0.65, 0.84), (0.14, 1.), (0.54, 0.89), (0.84, 0.56)]
            } else {
                &[(-0.65, 0.84), (0.14, 1.), (0.73, 0.73)]
            };
            let rows = profile.len() as u32;
            for i in 0..sides {
                let (s, c) = (TAU * (i as f32 / sides as f32 + rand(94))).sin_cos();
                let radial = Vec3::new(s, 0., c);
                let j = if large { i / 2 } else { i };
                let shape = if large && i % 2 != 0 {
                    (rand(20 + j) + rand(20 + (j + 1) % 7)) * 0.5
                } else {
                    rand(20 + j)
                };
                let width = 0.81 + 0.34 * shape;
                let shoulder = 0.12 * (shape - 0.5);
                for &(h, w) in profile {
                    // Abraded flat faces vary around the same tilted bedding plane.
                    let w = w + slab * 0.17 * h.max(0.);
                    let h = h + (shoulder + slab * 0.065) * h.max(0.);
                    vertex(radial * w * width + Vec3::Y * h, h);
                }
            }
            let first = self.indices.len();
            for i in 0..sides {
                let a = base + 2 + i * rows;
                let b = base + 2 + ((i + 1) % sides) * rows;
                self.indices
                    .extend([base, b, a, base + 1, a + rows - 1, b + rows - 1]);
                for row in 0..rows - 1 {
                    self.quad(a + row, a + row + 1, b + row, b + row + 1);
                }
            }
            if let Some(hit) = wake::Contact::from_stone(f, &self.vertices, &self.indices[first..])
            {
                self.contacts.push(hit);
            }
        }
        rocks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cairn_scene::forest::river_center;

    #[test]
    fn stones_gather_on_bars_with_clear_gaps_and_consistent_cell_edges() {
        assert!(
            Shingle::generate(ForestSettings {
                river: false,
                ..Default::default()
            })
            .0
            .is_empty()
        );
        for seed in [0, 31415, u32::MAX] {
            let f = ForestSettings {
                seed,
                relief: 0.65,
                ..Default::default()
            };
            let bed = Shingle::generate(f);
            let mut bands = [[0u32; 58]; 2];
            let mut on_gravel = 0;
            let mut pieces = 0;
            for (i, &stone) in bed.0.iter().enumerate() {
                let p = stone.position;
                assert!((f.ground(p.x, p.z) - p.y).abs() <= stone.radius * 0.18);
                assert!(!bed.0[..i].iter().any(|&a| a.excludes(stone)));
                assert!(stone.radius * stone.stretch.z < 0.49);
                if (-145. ..145.).contains(&p.z) {
                    let side = usize::from(p.x > river_center(p.z));
                    let index = ((p.z + 145.) / 5.) as usize;
                    bands[side][index] += 1;
                }
                on_gravel += usize::from(f.bank_gravel(p.x, p.z) > 0.5);
                pieces += usize::from(stone.seed != seed);
            }
            let n = bed.0.len();
            let dry = bands.iter().flatten().filter(|&&count| count == 0).count();
            let clusters = bands.iter().flatten().filter(|&&count| count >= 10).count();
            println!(
                "seed {seed}: {n} stones, {pieces} small fragments, {on_gravel} on gravel, {dry} clear stretches, {clusters} clusters"
            );
            assert!(dry >= 10 && clusters >= 10 && on_gravel > n * 2 / 3 && pieces > n / 5);
            let mut mesh = Mesh::default();
            let mut ghosts = 0;
            for x in (0..96).step_by(CELL as usize) {
                for z in (-160..160).step_by(CELL as usize) {
                    let start = mesh.vertices.len();
                    let footprints = mesh.stones(f, x, z, &bed);
                    let mut owners = 0;
                    for rock in &bed.0 {
                        let p = rock.position;
                        let dx = (p.x - (x + CELL / 2) as f32).abs() - CELL as f32 * 0.5;
                        let dz = (p.z - (z + CELL / 2) as f32).abs() - CELL as f32 * 0.5;
                        if dx.max(dz) > 0.89 {
                            continue;
                        }
                        assert!(
                            footprints
                                .iter()
                                .any(|a| a.x == p.x && a.z == p.z && a.radius == rock.radius)
                        );
                        if (x as f32..(x + CELL) as f32).contains(&p.x)
                            && (z as f32..(z + CELL) as f32).contains(&p.z)
                        {
                            owners += 1;
                        } else {
                            ghosts += 1;
                        }
                    }
                    assert_eq!(
                        owners,
                        mesh.vertices[start..]
                            .iter()
                            .filter(|v| v.uv_kind[0] == -1.)
                            .count()
                    );
                }
            }
            assert!(ghosts > 0);
            assert_eq!(mesh.stone_shade.len(), n);
            assert_eq!(
                n,
                mesh.vertices.iter().filter(|v| v.uv_kind[0] == -1.).count()
            );
            println!(
                "{} exposed rocks, {} stone triangles",
                mesh.contacts.len(),
                mesh.indices.len() / 3
            );
        }
    }
}
