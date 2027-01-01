use super::*;
use cairn_scene::forest::{HALF_SIZE, SHORE_DIVISIONS as SUB, STEP, bank, noise};
use std::f32::consts::TAU;

mod bramble;
mod exposure;
mod fern;
mod scaffold;
mod shingle;
use shingle::Shingle;
#[cfg(test)]
mod impostor;

const CELL: i32 = 32;
const SIDE: usize = (CELL * SUB + 1) as usize;

// Shared between adjacent cells while constructing the bank.
struct StoneFootprint {
    x: f32,
    z: f32,
    radius: f32,
    stretch: f32,
}
impl StoneFootprint {
    fn distance_squared(&self, x: f32, z: f32) -> f32 {
        (self.x - x).powi(2) + ((self.z - z) / self.stretch).powi(2)
    }

    fn blocks(&self, x: f32, z: f32) -> bool {
        self.distance_squared(x, z) < (self.radius * 1.15 + 0.045).powi(2)
    }
}
fn terrain_normal(f: ForestSettings, x: f32, z: f32) -> Vec3 {
    // Smooth slopes without losing the turn of a narrow shelf at the water.
    let radius = if f.river && (bank(x, z) - 5.).abs() < 3. {
        0.34
    } else {
        1.
    };
    Vec3::new(
        f.elevation(x - radius, z) - f.elevation(x + radius, z),
        radius * 2.,
        f.elevation(x, z - radius) - f.elevation(x, z + radius),
    )
    .normalize()
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub(super) struct Vertex {
    pub(super) position: [f32; 3],
    normal: [f32; 3],
    uv_kind: [f32; 3],
    tint: [f32; 3],
}
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub(super) struct Instance {
    pub(super) base: [f32; 4],
    pub(super) variation: [f32; 4],
}
// Retained after the CPU upload buffers are released.
#[derive(Clone, Copy)]
pub(super) struct PlantBounds {
    pub root: glam::Vec2,
    center_y: f32,
    radius: f32,
}
impl PlantBounds {
    pub fn visible(self, frustum: &CullingFrustum) -> bool {
        frustum.intersects_sphere(
            Vec3::new(self.root.x, self.center_y, self.root.y),
            self.radius,
        )
    }
}
// On trees the integer part of variation.z carries the family. For short
// woody plants it distinguishes thickets (2) from older shrubs (0).
// The fractional part remains the seed. See forest_vertex in forest.wgsl.
pub(super) const BROAD: usize = 0;
pub(super) const SILVER: usize = 1;
pub(super) const ASPEN: usize = 2;
const FAMILIES: usize = 3;
// A 5 x 5 neighbourhood covers all roots within eight metres, including
// neighbours in adjacent draw cells. Estimate how much of the upper
// crown is contested and which way the surrounding space opens up.
fn crown_space(
    ix: i32,
    iz: i32,
    [x, y, z, h]: [f32; 4],
    tree: impl Fn(i32, i32) -> Option<[f32; 4]>,
) -> (glam::Vec2, f32) {
    let mut pressure = 0.;
    let mut opening = glam::Vec2::ZERO;
    for j in iz - 2..=iz + 2 {
        for i in ix - 2..=ix + 2 {
            if (i, j) == (ix, iz) {
                continue;
            }
            if let Some([a, b, c, k]) = tree(i, j) {
                let away = glam::vec2(x - a, z - c);
                let d2 = away.length_squared();
                if d2 >= 64. {
                    continue;
                }
                let overlap = ((b + k - y - 0.42 * h) / (0.52 * h)).clamp(0., 1.);
                let weight = overlap * (1. - d2 / 64.).powi(3);
                pressure += weight;
                opening += away.normalize_or_zero() * weight;
            }
        }
    }
    (
        (opening * 1.14).clamp_length_max(1.),
        (pressure * 0.34).clamp(0., 1.),
    )
}

// Store two signed components in one exactly representable f32. For
// trees only, yaw is already recoverable from the fractional seed.
fn encode_opening(dir: glam::Vec2) -> f32 {
    let code = |x: f32| ((1. + x) * 1023.).round() as u32;
    (code(dir.x) | (code(dir.y) << 11)) as f32
}

impl Instance {
    pub(super) fn opening(&self) -> glam::Vec2 {
        let q = self.variation[0] as u32;
        glam::vec2((q & 2047) as f32, (q >> 11) as f32) / 1023. - glam::Vec2::ONE
    }
    pub(super) fn spread(&self) -> f32 {
        1.08 - 0.30 * self.variation[1]
    }
    pub(super) fn family(&self) -> usize {
        self.variation[2] as usize
    }
    // Includes the full wind envelope, twist and width variation. The distant
    // cutouts are already culled in bulk against padded cell bounds.
    fn plant_bounds(&self) -> PlantBounds {
        let [x, y, z, h] = self.base;
        let extent = if h <= 2.6 {
            1.95
        } else if self.family() == ASPEN {
            0.83
        } else if self.family() == SILVER {
            0.93
        } else {
            1.28
        };
        // Trees sway in proportion to their height, short plants by a fixed amount.
        let sway = if h > 2.6 { 0.085 * h } else { 0. };
        PlantBounds {
            root: glam::vec2(x, z),
            center_y: y + 0.55 * h,
            radius: extent * h + 0.5 + sway,
        }
    }
}
pub(super) struct Cell {
    pub min: Vec3,
    pub max: Vec3,
    pub land: Range<u32>,
    pub land_min: Vec3,
    pub land_max: Vec3,
    pub trees: Range<u32>,
    pub tree_ends: [u32; FAMILIES],
    pub tree_bounds: Vec<PlantBounds>,
    pub tree_pose: Vec<TreePose>,
    pub thickets: Range<u32>,
    pub thicket_bounds: Vec<PlantBounds>,
    pub shrubs: Range<u32>,
    pub shrub_bounds: Vec<PlantBounds>,
    pub sedges: Range<u32>,
    pub sedge_bounds: Vec<glam::Vec4>,
    pub ferns: Range<u32>,
    pub fern_bounds: Vec<glam::Vec4>,
    pub brambles: Range<u32>,
    pub bramble_bounds: Vec<glam::Vec4>,
    pub herbs: Range<u32>,
    pub small_start: u32,
    pub shore_start: u32,
    pub herb_bounds: Vec<glam::Vec4>,
}
impl Cell {
    pub fn batches(&self, r: Range<u32>) -> [Range<u32>; FAMILIES] {
        let mut start = r.start;
        self.tree_ends.map(|id| {
            let end = id.clamp(r.start, r.end);
            let batch = start..end;
            start = end;
            batch
        })
    }
}
// Retain the dimensions needed to cull close shoots after upload.
pub(super) struct TreePose {
    pub yaw: f32,
    h: f32,
    span: f32,
    lift: f32,
    opening: f32,
}

struct CrownBand {
    end: u32,
    bottom: f32,
    top: f32,
    radius: f32,
}

/// See `bend_profile` in forest.wgsl.
fn bend_profile(h: f32) -> f32 {
    let b = (1. + 0.42 * h.max(0.)).powi(2);
    (b * b - b) * 0.48788
}

impl CrownBand {
    fn bounds(&self, tree: &TreePose, plant: PlantBounds) -> (Vec3, Vec3) {
        // The fork displacement in forest_vertex is monotonic even for
        // maximum lean (its slope changes by at most 0.118 * 1.5 / 0.30).
        // Bending along an arc lowers the tip, and branches bob.
        let drop = tree.h * 1.5 * (0.0075 + 0.03 * bend_profile(self.top));
        let height = |y: f32| {
            let s = |t: f32| {
                let a = t.clamp(0., 1.);
                a * a * (3. - 2. * a)
            };
            let arch = s((y - 0.06) / 0.30) * (1. - s((y - 0.36) / 0.57));
            plant.center_y + tree.h * (y - 0.55 + tree.lift * arch)
        };
        // Rotation leaves XZ length unchanged. Add the maximum per-axis
        // lean, the whole 1.5 wind envelope and independent tip flutter.
        let h = self.top.max(0.);
        // A seed-dependent rake raises or lowers the two sides of the crown.
        let rake = tree.h * (self.radius * 0.26).min(0.082);
        let slide = tree.opening * (0.117 * h * h + (0.27 * self.radius).min(0.07));
        let reach = self.radius * tree.span
            + tree.h * (h * 0.021 + slide)
            + 1.5 * (tree.h * (0.03 * bend_profile(h) + 0.0075) + 0.024)
            + 0.002;
        (
            Vec3::new(
                plant.root.x - reach,
                height(self.bottom) - rake - drop - 0.002,
                plant.root.y - reach,
            ),
            Vec3::new(
                plant.root.x + reach,
                height(self.top) + rake + tree.h * 0.012 + 0.002,
                plant.root.y + reach,
            ),
        )
    }
}

#[derive(Default)]
pub(super) struct TreeTemplate {
    pub near: Range<u32>,
    pub mid: Range<u32>,
    pub sprigs: Range<u32>,
    collar_end: u32,
    bands: Vec<CrownBand>,
    // Eight orders of the same triangles. All share the vertex buffer.
    pub ordered: [Range<u32>; 8],
    // Each viewing order has the same solid prefix length.
    bark_count: u32,
}
impl TreeTemplate {
    pub fn visible_sprigs(
        &self,
        tree: &TreePose,
        plant: PlantBounds,
        frustum: &CullingFrustum,
    ) -> Range<u32> {
        // Keep one draw with the roots and broken limbs at its front.
        // Only discard the suffix when every remaining band is invisible.
        let end = self
            .bands
            .iter()
            .rev()
            .find(|band| {
                let (min, max) = band.bounds(tree, plant);
                frustum.intersects_aabb(min, max)
            })
            .map_or(self.collar_end, |band| band.end);
        self.sprigs.start..end
    }
    // Only the eight camera-ordered ranges use the partition. Shadows,
    // shoots and overlapping mid-tier draws keep their original layout.
    pub fn bough_start(&self, draw: &Range<u32>) -> Option<u32> {
        (self.ordered[0].start <= draw.start
            && draw.start < self.ordered[7].end
            && self.ordered.contains(draw))
        .then(|| draw.start + self.bark_count)
    }
    pub fn facing(&self, view: glam::Vec2, yaw: f32) -> &Range<u32> {
        let sector = ((view.y.atan2(view.x) - yaw) * (8. / TAU)).round() as i32;
        &self.ordered[sector.rem_euclid(8) as usize]
    }
}
#[derive(Default)]
pub(super) struct Mesh {
    pub ground: bounce::Ground,
    pub occluders: Option<occlusion::Terrain>,
    pub contacts: Vec<wake::Contact>,
    pub stone_shade: Vec<[f32; 4]>,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub instances: Vec<Instance>,
    pub cells: Vec<Cell>,
    pub families: [TreeTemplate; FAMILIES],
    pub outline: Range<u32>,
    pub far: Range<u32>,
    pub fern: Range<u32>,
    pub fern_fine: Range<u32>,
    pub bramble: Range<u32>,
    pub bramble_fine: Range<u32>,
    pub grass: Range<u32>,
    pub swath: Range<u32>,
    pub herb: Range<u32>,
    pub blades: Range<u32>,
    pub litter: Range<u32>,
    pub small_grass: Range<u32>,
    pub small_herb: Range<u32>,
    pub small_blades: Range<u32>,
    pub small_litter: Range<u32>,
    pub thin_end: u32,
    pub small_thin_end: u32,
    pub meadow_lod: [Range<u32>; 2],
    pub shore_grass: [Range<u32>; 5],
    pub sedge_mid: Range<u32>,
    pub sedge: Range<u32>,
    pub thicket: Range<u32>,
    pub canes: Range<u32>,
    pub shrub: Range<u32>,
    pub shoots: Range<u32>,
}
// The terrain's diagonal connects B to C. Encode the first plane and
// the slope change beyond the diagonal in three spare instance lanes.
// This uses the same triangle interpolation as ForestSettings::ground.
fn ground_patch(f: ForestSettings, x: i32, z: i32, h: f32, seed: f32, refined: bool) -> Instance {
    let delta = if refined { 1 } else { STEP };
    let a = f.terrain_vertex(x, z);
    let b = f.terrain_vertex(x + delta, z);
    let c = f.terrain_vertex(x, z + delta);
    let d = f.terrain_vertex(x + delta, z + delta);
    let (x, z, step) = (x as f32, z as f32, delta as f32);
    // Negative seeds identify patches that touch the river corridor.
    // Keep the dry landscape independent of absolute elevation.
    let seed = if refined {
        -3. - seed
    } else if f.river && bank(x + step * 0.5, z + step * 0.5) < 11. {
        -1. - seed
    } else {
        seed
    };
    grass_planes(x, z, step, [a, b, c, d], h, seed)
}
fn grass_planes(x: f32, z: f32, step: f32, [a, b, c, d]: [f32; 4], h: f32, seed: f32) -> Instance {
    Instance {
        base: [x + step * 0.5, (b + c) * 0.5, z + step * 0.5, h],
        variation: [(b - a) / step, (c - a) / step, seed, (a + d - b - c) / step],
    }
}
// Include the full patch diagonal, blade bend, wind and both slope planes.
fn patch_bounds(patch: &Instance) -> glam::Vec4 {
    let [x, y, z, _] = patch.base;
    let [sx, sz, seed, k] = patch.variation;
    let rise = (sx.abs() + sz.abs()).max((sx + k).abs() + (sz + k).abs());
    if seed < -4.5 {
        // Bank fans and blades grow from a shared point within 0.125 m
        // of the centre along each axis. Allow room for their moving tips.
        return glam::vec4(x, y, z, 1.65 + 0.125 * rise);
    }
    glam::vec4(x, y, z, 2.50 + 1.6 * rise + (patch.base[3] - 1.2).max(0.))
}
// Mud flats alternate with damp pockets over multiple terrain patches.
// Keep the field continuous over cell boundaries and break up the 1 m
// parent height shared by the sixteen smaller samples.
fn bank_vigour(qx: i32, qz: i32, seed: f32) -> f32 {
    let x = (qx as f32 + 0.5) * 0.25;
    let z = (qz as f32 + 0.5) * 0.25;
    let wet = 0.51
        + 0.31 * (z * 2.37 - x * 1.24).sin()
        + 0.24 * (z * 0.87 + x * 3.1).cos()
        + 0.21 * (x * 5.42 + z * 4.77).sin();
    (0.50 + 0.72 * wet.clamp(0., 1.)) * (0.76 + 0.48 * (seed * 13.39).fract())
}
pub(super) fn grass_root(slot: i32) -> Vec3 {
    let i = slot * 41 % 96;
    Vec3::new(
        (i % 12) as f32 + 0.13 + 0.74 * noise(i, 5, 39),
        0.,
        (i / 12) as f32 + 0.13 + 0.74 * noise(i, 9, 83),
    ) * Vec3::new(1. / 6., 0., 0.25)
        - Vec3::new(1., 0.022, 1.)
}
fn closest_branch(points: &[Vec3], p: Vec3) -> Vec3 {
    points
        .iter()
        .copied()
        .min_by(|a, b| a.distance_squared(p).total_cmp(&b.distance_squared(p)))
        .unwrap()
}
impl Mesh {
    pub fn release_upload_data(&mut self) {
        self.ground = Default::default();
        self.contacts = Vec::new();
        self.stone_shade = Vec::new();
        self.vertices = Vec::new();
        self.indices = Vec::new();
        self.instances = Vec::new();
    }
    fn vert(&mut self, p: Vec3, n: Vec3, uv: [f32; 3], tint: Vec3) {
        self.vertices.push(Vertex {
            position: p.to_array(),
            normal: n.to_array(),
            uv_kind: uv,
            tint: tint.to_array(),
        });
    }
    // Split only the edges facing a refined neighbour, preserving the
    // original triangle plane and the B-C diagonal used for collisions.
    fn stitch(&mut self, a: u32, b: u32, c: u32, ab: &[u32], ac: &[u32]) {
        // The two edges can have 0, 1 or 3 intermediate points. Walk
        // outwards from their common corner, triangulating each strip.
        let mut left = ab.iter().copied().chain([b]);
        let mut right = ac.iter().copied().chain([c]);
        let (mut l, mut r) = (left.next().unwrap(), right.next().unwrap());
        self.indices.extend([a, l, r]);
        loop {
            let pair = (left.next(), right.next());
            if pair == (None, None) {
                break;
            }
            if let Some(next) = pair.0 {
                self.indices.extend([l, next, r]);
                l = next;
            }
            if let Some(next) = pair.1 {
                self.indices.extend([l, next, r]);
                r = next;
            }
        }
    }

    // Only the narrow wet band needs the sub-metre grid. Share all
    // intermediate samples within a cell, including the stitched edges.
    fn shoreline(
        &mut self,
        f: ForestSettings,
        x: i32,
        z: i32,
        corners: [u32; 4],
        ids: &mut Vec<u32>,
    ) {
        const N: usize = SUB as usize;
        let [a, b, c, d] = corners;
        let colors = corners.map(|id| Vec3::from(self.vertices[id as usize].tint));
        let sample = |mesh: &mut Mesh, i: usize, j: usize, ids: &mut Vec<u32>| {
            if ids.is_empty() {
                ids.resize(SIDE * SIDE, u32::MAX);
            }
            let index =
                (z.rem_euclid(CELL) as usize * N + j) * SIDE + x.rem_euclid(CELL) as usize * N + i;
            if ids[index] != u32::MAX {
                return ids[index];
            }
            if i.is_multiple_of(N) && j.is_multiple_of(N) {
                ids[index] = corners[i / N + 2 * (j / N)];
                return ids[index];
            }
            let u = i as f32 / SUB as f32;
            let v = j as f32 / SUB as f32;
            let tint = colors[0]
                .lerp(colors[1], u)
                .lerp(colors[2].lerp(colors[3], u), v);
            let y = f.shore_vertex(x * SUB + i as i32, z * SUB + j as i32);
            let p = Vec3::new(x as f32 + u, y, z as f32 + v);
            let id = mesh.vertices.len() as u32;
            mesh.vert(
                p,
                terrain_normal(f, p.x, p.z),
                [f.understory, 0., -2.],
                tint,
            );
            ids[index] = id;
            id
        };
        if f.shore_patch(x, z) {
            let mut last = [0; N + 1];
            for j in 0..=N {
                let row = std::array::from_fn(|i| sample(self, i, j, ids));
                if j > 0 {
                    for i in 0..N {
                        self.quad(last[i], last[i + 1], row[i], row[i + 1]);
                    }
                }
                last = row;
            }
        } else {
            let mut edge = |dx: i32, dz: i32| {
                f.shore_patch(x + dx, z + dz).then(|| {
                    std::array::from_fn::<_, { N - 1 }, _>(|k| {
                        let t = if dx + dz < 0 { k + 1 } else { N - k - 1 };
                        let i = if dx == 0 { t } else { dx.max(0) as usize * N };
                        let j = if dz == 0 { t } else { dz.max(0) as usize * N };
                        sample(self, i, j, ids)
                    })
                })
            };
            let (left, top, right, bottom) = (edge(-1, 0), edge(0, -1), edge(1, 0), edge(0, 1));
            fn points(edge: &Option<[u32; N - 1]>) -> &[u32] {
                edge.as_slice().as_flattened()
            }
            self.stitch(a, c, b, points(&left), points(&top));
            self.stitch(d, b, c, points(&right), points(&bottom));
        }
    }
    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.indices.extend([a, c, b, b, c, d]);
    }
    fn card(&mut self, p: Vec3, across: Vec3, up: Vec3, layer: f32, tint: f32) {
        let start = self.vertices.len() as u32;
        if layer == 0. || layer == 7. {
            // Twist opposite corners. Every cluster retains depth with just
            // two triangles, including the hundreds inside the near crown.
            let arch = up.cross(across).normalize_or_zero() * across.length() * 0.10;
            for (u, v) in [(0., 0.), (1., 0.), (0., 1.), (1., 1.)] {
                let offset = across * (u - 0.5) + up * (v - 0.5);
                let point = p + up * 0.5 + offset + arch * (if u == v { 1. } else { -1. });
                let center = if layer == 7. && p.y < 0.24 {
                    Vec3::Y * 0.35
                } else {
                    Vec3::new(0.03, 0.63, 0.14)
                };
                let n = (point - center + offset * 0.43).normalize_or_zero();
                self.vert(point, n, [u, 1. - v, layer], Vec3::splat(tint));
            }
            self.quad(start, start + 1, start + 2, start + 3);
            return;
        }
        // Skip empty sky above the silhouettes on the ground-cover sheets.
        let top = if layer == 10. {
            0.30
        } else if layer == 14. {
            0.45
        } else {
            0.
        };
        for (u, v) in [(0., 1.), (1., 1.), (0., top), (1., top)] {
            let point = p + across * (u - 0.5) + up * (1. - v);
            let n = (point - Vec3::Y * 0.45).normalize_or_zero();
            self.vert(point, n, [u, v, layer], Vec3::splat(tint));
        }
        self.quad(start, start + 1, start + 2, start + 3);
    }
    fn limb(&mut self, a: Vec3, b: Vec3, r: f32, sides: u32) {
        let axis = (b - a).normalize();
        let u = axis.any_orthonormal_vector();
        let v = axis.cross(u);
        let start = self.vertices.len() as u32;
        for j in 0..=sides {
            let (s, c) = (j as f32 * TAU / sides as f32).sin_cos();
            let n = u * s + v * c;
            let x = j as f32 / sides as f32;
            self.vert(a + n * r, n, [x, 0., -1.], Vec3::ONE);
            self.vert(b + n * r * 0.26, n, [x, (b - a).length(), -1.], Vec3::ONE);
            if j > 0 {
                let i = start + 2 * j;
                self.quad(i - 2, i, i - 1, i + 1);
            }
        }
    }
    // Each coarse card and all the geometry grown from its bud must switch
    // together. The green channel is redundant on these materials (grey
    // multiplier, or 1 - UV.y for a spray). Negative values mark ranked buds.
    fn tag_bud(&mut self, start: usize, bud: usize) {
        let rank = noise(bud as i32, 327, 67);
        for vertex in &mut self.vertices[start..] {
            vertex.tint[1] = -1. - rank;
        }
    }

    // Place the hinge through the bud, not behind its supporting stem.
    // Fan out along the actual branch with a different roll on each fork.
    fn bough(&mut self, bud: Vec3, stem: Vec3, span: f32, seed: i32, family: usize, shade: f32) {
        let r = |salt| noise(seed, 311, salt);
        let (s, c) = (TAU * r(812)).sin_cos();
        let outward = Vec3::new(s, 0., c);
        let lift = match family {
            ASPEN => 0.81,
            SILVER if stem.y < 0. => -0.31,
            SILVER => 0.35,
            _ => 0.5,
        };
        let axis = (stem.normalize_or(Vec3::Y) * 0.84
            + outward * 0.49
            + Vec3::Y * (lift + 0.58 * (r(413) - 0.5)))
            .normalize_or(Vec3::Y);
        let lateral = axis
            .cross(outward)
            .normalize_or(axis.any_orthonormal_vector());
        let (tilt, flat) = ((r(376) - 0.5) * 2.38).sin_cos();
        let width = (lateral * flat + axis.cross(lateral) * tilt) * (span * (0.78 + 0.30 * r(784)));
        let up = axis * (span * (0.98 + 0.18 * r(837)));
        let arch = up.cross(width).normalize_or_zero() * width.length() * 0.10;
        let first = self.vertices.len();
        self.card(
            bud - up * 0.5 + arch,
            width,
            up,
            if r(621) < 0.5 { 7. } else { 0. },
            shade,
        );
        debug_assert!(
            ((Vec3::from(self.vertices[first + 1].position)
                + Vec3::from(self.vertices[first + 2].position))
                * 0.5)
                .distance(bud)
                < 1e-6
        );
    }

    // Two samples of the same CC0 tree. Coordinates are normalized by
    // tree height so the planted root, forks and leaf clusters stay aligned.
    fn crown(&mut self, near: bool) -> Range<u32> {
        let start = self.indices.len() as u32;
        let wood: &[u8] = if near {
            include_bytes!("materials/bole.bin")
        } else {
            include_bytes!("materials/bole_mid.bin")
        };
        let mut anchors = Vec::new();
        let (triangles, trailing) = wood.as_chunks::<36>();
        assert!(trailing.is_empty(), "partial trunk triangle");
        for tri in triangles {
            let first = self.vertices.len() as u32;
            for v in tri.as_chunks::<12>().0 {
                let read = |i: usize| i16::from_le_bytes([v[i], v[i + 1]]) as f32;
                let mut p = Vec3::new(read(0), read(2) * 2., read(4)) / 45326.;
                // Bury the base below sloped ground, without changing its girth.
                p.y -= (0.022 - p.y).max(0.) * 1.3;
                let n = Vec3::new(read(6), read(8), read(10)) / 30000.;
                let uv = n.x.atan2(n.z) / TAU;
                anchors.push(p);
                let kind = if near { -1.015625 } else { -1. };
                self.vert(p, n, [uv, p.y, kind], Vec3::ONE);
            }
            // Unwrap the bark seam locally, never across the whole triangle.
            let verts = &mut self.vertices[first as usize..];
            let u = verts[0].uv_kind[0];
            for v in verts {
                v.uv_kind[0] += (u - v.uv_kind[0]).round();
            }
            self.indices.extend([first, first + 1, first + 2]);
        }

        let buds = |bytes: &'static [u8]| {
            let (clusters, trailing) = bytes.as_chunks::<8>();
            assert!(trailing.is_empty(), "partial leaf cluster");
            clusters.iter().map(|b| {
                let read = |i: usize| i16::from_le_bytes([b[i], b[i + 1]]) as f32;
                (
                    Vec3::new(read(0), read(2), read(4)) / 22663.,
                    read(6) / 10000.,
                )
            })
        };
        let coarse = buds(include_bytes!("materials/buds_mid.bin"));
        if near {
            for (p, _) in coarse.clone() {
                let a = closest_branch(&anchors, p);
                self.limb(a, p, 0.0026, 3);
                anchors.push(p);
            }
        }
        let clusters = if near {
            buds(include_bytes!("materials/buds.bin"))
        } else {
            coarse
        };
        let mut tips = Vec::new();
        for (i, (center, density)) in clusters.enumerate() {
            let seed = i as i32;
            let a = closest_branch(&anchors, center);
            let width = if near { 0.131 } else { 0.304 } * (0.61 + 0.39 * density);
            let shade = (0.61 + center.y * 0.55) * (0.86 + noise(seed, 6, 9) * 0.31);
            let first = self.vertices.len();
            self.bough(center, center - a, width, seed, BROAD, shade);
            if near {
                self.tag_bud(first, tips.len());
                tips.push((a, center, width, shade));
            }
        }
        let lower = near.then(|| self.scaffolds(BROAD));
        let end = self.indices.len() as u32;
        if let Some(lower) = lower {
            let mut buds = Vec::with_capacity(tips.len());
            for (i, (a, center, width, shade)) in tips.into_iter().enumerate() {
                let begin = self.indices.len() as u32;
                let first = self.vertices.len();
                if a.distance_squared(center) > 1e-10 {
                    self.twig(a, center, 0.00094, -1.0625);
                }
                self.leader(center, center - a, width, shade, i as i32, BROAD);
                self.tag_bud(first, i);
                buds.push((center.y, begin..self.indices.len() as u32));
            }
            self.scaffold_shoots(BROAD, lower, &mut buds);
            self.order_shoots(BROAD, end, &mut buds);
        }
        start..end
    }
    // Indexed, seam-split source bark. V follows the original UV islands
    // along the branch, while uv_kind.y remains height for moss and roots.
    fn close_bole(&mut self) {
        let bytes = include_bytes!("materials/bole_close.bin");
        let count = u16::from_le_bytes([bytes[0], bytes[1]]) as usize;
        let (vertices, indices) = bytes[2..].split_at(count * 17);
        let first = self.vertices.len() as u32;
        for v in vertices.as_chunks::<17>().0 {
            let read = |i: usize| i16::from_le_bytes([v[i], v[i + 1]]) as f32;
            let uv = |i: usize| u16::from_le_bytes([v[i], v[i + 1]]) as f32 / 65535.;
            let mut p = Vec3::new(read(0), read(2) * 2., read(4)) / 45326.;
            p.y -= (0.022 - p.y).max(0.) * 1.3;
            let normal = Vec3::new(read(6), read(8), read(10)).normalize();
            let tint = Vec3::new(v[16] as f32 / 255., 1., uv(14));
            self.vert(p, normal, [uv(12), p.y, -1.03125], tint);
        }
        let (triangles, trailing) = indices.as_chunks::<6>();
        assert!(trailing.is_empty(), "partial close trunk triangle");
        for tri in triangles {
            for idx in tri.as_chunks::<2>().0 {
                let id = u16::from_le_bytes(*idx);
                assert!((id as usize) < count);
                self.indices.push(first + u32::from(id));
            }
        }
    }

    // Keep each bud intact, including its little stems and folded leaves.
    // Order the shared index buffer once so a ground-level camera can
    // skip the hidden top without an extra draw or dynamic index upload.
    fn order_shoots(&mut self, family: usize, start: u32, buds: &mut [(f32, Range<u32>)]) {
        buds.sort_by(|a, b| a.0.total_cmp(&b.0));
        let original = self.indices.split_off(start as usize);
        if family == BROAD {
            self.close_bole();
        }
        self.lower_wood(family);
        let tree = &mut self.families[family];
        tree.collar_end = self.indices.len() as u32;
        for group in buds.chunks(16) {
            let mut bottom = f32::INFINITY;
            let mut top = f32::NEG_INFINITY;
            let mut radius = 0_f32;
            for (_, range) in group {
                let part = &original[(range.start - start) as usize..(range.end - start) as usize];
                for &index in part {
                    let [x, y, z] = self.vertices[index as usize].position;
                    bottom = bottom.min(y);
                    top = top.max(y);
                    radius = radius.max(x * x + z * z);
                }
                self.indices.extend_from_slice(part);
            }
            tree.bands.push(CrownBand {
                end: self.indices.len() as u32,
                bottom,
                top,
                radius: radius.sqrt(),
            });
        }
        tree.sprigs = start..self.indices.len() as u32;
    }

    // Two perpendicular tapered triangles keep secondary twigs connected
    // when a viewer walks around the tree, without full cylinders per node.
    fn twig(&mut self, a: Vec3, b: Vec3, radius: f32, kind: f32) {
        let axis = (b - a).normalize();
        let side = axis.any_orthonormal_vector();
        for dir in [side, axis.cross(side)] {
            let first = self.vertices.len() as u32;
            let n = dir.cross(axis);
            // Opposing tapers keep a finite width at both joints.
            let (base, tip, width) = if dir == side {
                (a, b, radius * 1.14)
            } else {
                (b, a, radius * 0.86)
            };
            self.vert(base - dir * width, n, [0., base.y, kind], Vec3::ONE);
            self.vert(base + dir * width, n, [1., base.y, kind], Vec3::ONE);
            self.vert(tip, n, [0.5, tip.y, kind], Vec3::ONE);
            self.indices.extend([first, first + 1, first + 2]);
        }
    }

    // Transport the first cross-section through the elbow. Both segments
    // share one ring there, with no exposed, wider base on the second limb.
    fn fork(&mut self, root: Vec3, joint: Vec3, tip: Vec3, radius: f32) {
        let a = (joint - root).normalize();
        let b = (tip - joint).normalize();
        let side = a.cross(b).normalize_or(a.any_orthonormal_vector());
        let mut previous = 0;
        for (center, direction, width, collar) in [
            (root, a, 1.0, 1.0),
            (joint, (a + b).normalize_or(a), 0.62, 0.23),
            (tip, b, 0.18, 0.0),
        ] {
            let ring = self.vertices.len() as u32;
            let up = direction.cross(side);
            for j in 0..=3 {
                let u = j as f32 / 3.;
                let (s, c) = (TAU * u).sin_cos();
                let n = side * c + up * s;
                self.vert(
                    center + n * (radius * width),
                    n,
                    [u, (center - root).length(), -1.125],
                    Vec3::new(1., collar, 1.),
                );
                if width < 1. && j > 0 {
                    self.quad(previous + j - 1, previous + j, ring + j - 1, ring + j);
                }
            }
            previous = ring;
        }
    }

    // Silver and aspen have separate branching skeletons. Every shoot
    // names its parent, with a chain of thirteen rings down to ground level.
    fn slender(&mut self, near: bool, family: usize) -> Range<u32> {
        let aspen = family == ASPEN;
        let joints: &[u8] = if aspen {
            include_bytes!("materials/aspen_tree.bin")
        } else {
            include_bytes!("materials/silver_tree.bin")
        };
        let (records, tail) = joints.as_chunks::<12>();
        assert!(tail.is_empty() && records.len() >= 13);
        let start = self.indices.len() as u32;
        let mut points = Vec::with_capacity(records.len());
        let mut tips = Vec::new();
        let sides = if near { 8 } else { 3 };
        let mut previous = 0u32;
        for (i, b) in records.iter().enumerate() {
            let read = |k: usize| u16::from_le_bytes([b[k], b[k + 1]]);
            let p = Vec3::new(
                read(0) as i16 as f32,
                read(2) as i16 as f32,
                read(4) as i16 as f32,
            ) / 30000.;
            let radius = read(6) as f32 / 1e6;
            let parent = read(8) as usize;
            let size = read(10) as f32 / 30000.;
            assert!(i == 0 || parent < i);
            points.push(p);
            let a = points[parent];
            if i < 13 {
                if aspen && !near && i % 2 != 0 {
                    continue;
                }
                let ring = self.vertices.len() as u32;
                for j in 0..=sides {
                    let u = j as f32 / sides as f32;
                    let (s, c) = (u * TAU).sin_cos();
                    let n = Vec3::new(s, 0., c);
                    let k = self.vertices.len() as u32;
                    self.vert(
                        p + n * radius,
                        n,
                        [u, p.y, if aspen { -1.375 } else { -1.25 }],
                        Vec3::ONE,
                    );
                    if i > 0 && j > 0 {
                        self.quad(previous + j - 1, previous + j, k - 1, k);
                    }
                }
                previous = ring;
            } else if (i - 13) % 14 < 2 {
                if !near {
                    self.twig(a, p, radius * 1.65, -1.);
                } else if (i - 13) % 14 == 1 {
                    let elbow = &records[parent];
                    let trunk = u16::from_le_bytes([elbow[8], elbow[9]]) as usize;
                    let width = u16::from_le_bytes([elbow[6], elbow[7]]) as f32 / 1e6;
                    self.fork(points[trunk], a, p, width * 1.63);
                }
            } else if near {
                self.twig(a, p, radius * 1.84, -1.);
            }
            if size == 0. {
                continue;
            }
            if !near && i >= 13 && !matches!((i - 13) % 14, 1 | 3) {
                continue;
            }
            let key = i as i32;
            let dir = (p - a).normalize();
            let span = if near {
                size * 1.04
            } else if aspen {
                0.142 + size * 0.40
            } else {
                0.225 + size * 0.36
            };
            let shade = (0.79 + 0.32 * noise(key, 31, 43)) * (0.68 + 0.59 * p.y);
            let first = self.vertices.len();
            self.bough(p, dir, span, key, family, shade);
            if near {
                self.tag_bud(first, tips.len());
                // Secondary limbs end in a narrow edge on the base mesh. Retain
                // their actual parent for the close bud collar.
                let stem = (i >= 13 && (i - 13) % 14 >= 2).then_some((a, radius));
                tips.push((p, dir, span, shade, stem));
            }
        }
        let lower = near.then(|| self.scaffolds(family));
        let end = self.indices.len() as u32;
        if let Some(lower) = lower {
            let mut buds = Vec::with_capacity(tips.len());
            for (i, (p, dir, span, shade, stem)) in tips.into_iter().enumerate() {
                let begin = self.indices.len() as u32;
                let first = self.vertices.len();
                if let Some((parent, radius)) = stem {
                    // Opposing tapers overlap along the centreline. Rotate
                    // by 45 degrees to keep the faces out of the same plane.
                    let u = dir.any_orthonormal_vector();
                    let v = dir.cross(u);
                    let width = (radius * 1.14).max(0.00072);
                    for side in [
                        (u + v) * std::f32::consts::FRAC_1_SQRT_2,
                        (u - v) * std::f32::consts::FRAC_1_SQRT_2,
                    ] {
                        let k = self.vertices.len() as u32;
                        let n = dir.cross(side);
                        self.vert(p - side * width, n, [0., p.y, -1.0625], Vec3::ONE);
                        self.vert(p + side * width, n, [1., p.y, -1.0625], Vec3::ONE);
                        self.vert(parent, n, [0.5, parent.y, -1.0625], Vec3::ONE);
                        self.indices.extend([k, k + 1, k + 2]);
                    }
                }
                self.leader(p, dir, span, shade, i as i32, family);
                self.tag_bud(first, i);
                buds.push((p.y, begin..self.indices.len() as u32));
            }
            self.scaffold_shoots(family, lower, &mut buds);
            self.order_shoots(family, end, &mut buds);
        }
        start..end
    }
    // A continuous tube with one shared ring at each bend. The final
    // ring closes over a recessed core on broken limbs. Roots end buried.
    fn bark_tube(&mut self, rings: &[(Vec3, f32)], side: Vec3, seed: usize, root: bool) {
        const SIDES: u32 = 8;
        let first = self.vertices.len();
        let kind = if root { -1.1875 } else { -1.3125 };
        let mut length = 0.;
        let mut previous = 0;
        for (i, &(center, radius)) in rings.iter().enumerate() {
            let from = rings[i.saturating_sub(1)].0;
            let to = rings[(i + 1).min(rings.len() - 1)].0;
            let tangent = (to - from).normalize();
            let top = side.cross(tangent).normalize();
            let across = tangent.cross(top);
            let start = self.vertices.len() as u32;
            length += center.distance(from);
            for j in 0..=SIDES {
                let key = (j % SIDES) as i32;
                let (s, c) = (TAU * key as f32 / SIDES as f32).sin_cos();
                let n = top * c + across * s;
                let w = radius * (0.78 + 0.33 * noise(seed as i32, key, 201));
                let tip = if !root && i + 1 == rings.len() {
                    radius * (noise(seed as i32, key, 454) - 0.5) * 2.45
                } else {
                    0.
                };
                let point = center + n * w + tangent * tip;
                self.vert(
                    point,
                    n,
                    [j as f32 / SIDES as f32, point.y, kind],
                    Vec3::new(1., 1., length + tip),
                );
                if i > 0 && j > 0 {
                    self.quad(previous + j - 1, start + j - 1, previous + j, start + j);
                }
            }
            if !root && i + 1 == rings.len() {
                let hub = self.vertices.len() as u32;
                self.vert(
                    center - tangent * radius * 0.49,
                    tangent,
                    [0.5, center.y, kind],
                    Vec3::new(1., 1., 1.),
                );
                for j in 0..=SIDES {
                    let p = Vec3::from(self.vertices[(start + j) as usize].position);
                    self.vert(
                        p,
                        tangent,
                        [j as f32 / SIDES as f32, p.y, kind],
                        Vec3::new(1., 1., 2.),
                    );
                    if j > 0 {
                        self.indices.extend([hub, hub + j, hub + j + 1]);
                    }
                }
            }
            previous = start;
        }
        // A whole root or snag uses the same staggered fade as one shoot.
        self.tag_bud(first, seed);
    }

    fn lower_wood(&mut self, family: usize) {
        let radius = [0.016, 0.013, 0.010][family];
        for i in 0..5 {
            let r = |salt| noise(family as i32, i, salt);
            let (s, c) = (TAU * (i as f32 + 0.41 * r(591)) / 5.).sin_cos();
            let dir = Vec3::new(c, 0., s);
            let side = dir.cross(Vec3::Y);
            let reach = radius * (3.15 + 1.65 * r(116));
            let sway = side * radius * (r(821) - 0.5);
            let root = [
                (
                    dir * radius * 0.44 + Vec3::Y * radius * (2.5 + r(41)),
                    0.34 * radius,
                ),
                (dir * radius * 0.92 + Vec3::Y * radius * 1.84, 0.42 * radius),
                (
                    dir * radius * 1.36 + Vec3::Y * radius * 0.51 + sway * 0.36,
                    0.51 * radius,
                ),
                (
                    dir * reach * 0.65 - Vec3::Y * radius * 0.06 + sway,
                    0.36 * radius,
                ),
                (
                    dir * reach * 0.91 - Vec3::Y * radius * 0.24 - sway * 0.6,
                    0.27 * radius,
                ),
                (dir * reach - Vec3::Y * 0.028 - sway * 0.8, 0.11 * radius),
            ];
            self.bark_tube(&root, side, 700 + i as usize, true);
        }
        // Centreline samples through the lower trunk of each template,
        // in units of tree height. Keep the wide collar inside the bark.
        let centers = [
            [
                [0.012, 0.132, -0.003],
                [0.019, 0.203, 0.011],
                [0.029, 0.267, 0.030],
            ],
            [
                [0.004, 0.132, 0.007],
                [0.008, 0.203, 0.010],
                [0.011, 0.267, 0.011],
            ],
            [
                [0.001, 0.132, 0.001],
                [0.002, 0.203, -0.001],
                [0.003, 0.267, -0.002],
            ],
        ];
        for (i, &center) in centers[family].iter().enumerate() {
            let r = |salt| noise(family as i32, i as i32, salt);
            let (s, c) = (2.4 * i as f32 + 2.14 + 0.78 * r(501)).sin_cos();
            let axis = Vec3::new(c, 0., s);
            let side = axis.cross(Vec3::Y);
            let p = Vec3::from(center);
            let rise = Vec3::Y * (0.27 + 0.76 * r(61));
            let tip = radius * (1.81 + 1.21 * r(98));
            let width = radius * (0.23 + 0.17 * r(127));
            let snag = [
                (p + axis * radius * 0.42, width * 1.81),
                (p + (axis + rise * 0.26) * radius * 0.96, width * 1.24),
                (p + (axis + rise * 0.49) * radius * 1.32, width * 0.78),
                (
                    p + (axis + rise * 0.72) * tip + side * width * 0.58,
                    width * 0.48,
                ),
            ];
            self.bark_tube(&snag, side, 800 + i, false);
        }
    }

    // Round the elbow with two shared rings and sample the same three
    // segments when attaching lateral twigs to the parent stem.
    fn cane(&mut self, root: Vec3, knee: Vec3, end: Vec3, radius: f32) -> [Vec3; 4] {
        let lower = (knee - root).normalize();
        let upper = (end - knee).normalize();
        let side = (end - root).cross(Vec3::Y).normalize_or(Vec3::X);
        let first = self.vertices.len() as u32;
        let path = [root, root.lerp(knee, 0.74), end.lerp(knee, 0.26), end];
        let bridge = (path[2] - path[1]).normalize();
        let axes = [
            lower,
            (lower + bridge).normalize(),
            (bridge + upper).normalize(),
            upper,
        ];
        for (i, p) in path.into_iter().enumerate() {
            let axis = axes[i];
            let scale = [1., 0.78, 0.55, 0.19][i];
            let other = axis.cross(side).normalize();
            let right = other.cross(axis);
            for j in 0..3 {
                let (s, c) = (j as f32 * TAU / 3.).sin_cos();
                let n = right * c + other * s;
                self.vert(
                    p + n * radius * scale,
                    n,
                    [0.25 + 0.07 * c, i as f32 / 3., -1.0625],
                    Vec3::new(1., 1., if i == 0 { 0.31 } else { 1. }),
                );
            }
            if i > 0 {
                let a = first + (i as u32 - 1) * 3;
                for j in 0..3 {
                    let k = (j + 1) % 3;
                    self.quad(a + j, a + j + 3, a + k, a + k + 3);
                }
            }
        }
        // Tall bushes branch above a narrow, buried collar. Without it
        // outward-leaning canes meet a slope as widely separated sticks.
        if root.y > 0. {
            let bottom = self.vertices.len() as u32;
            for j in 0..3 {
                let mut v = self.vertices[(first + j) as usize];
                v.position[0] *= 0.76;
                v.position[1] = -0.084;
                v.position[2] *= 0.76;
                v.tint[2] = 0.17;
                self.vertices.push(v);
            }
            for j in 0..3 {
                let k = (j + 1) % 3;
                self.quad(bottom + j, first + j, bottom + k, first + k);
            }
        }
        path
    }

    fn cane_point([a, b, c, d]: [Vec3; 4], t: f32) -> Vec3 {
        if t < 0.37 {
            a.lerp(b, t / 0.37)
        } else if t < 0.63 {
            b.lerp(c, (t - 0.37) / 0.26)
        } else {
            c.lerp(d, (t - 0.63) / 0.37)
        }
    }

    // Young woodland growth. The centre cane stands upright, the outer
    // ones arch into the gaps between neighbouring clumps. Both tiers
    // share woody stems. Only the near tier grows individual side shoots.
    fn thicket_template(&mut self) {
        let start = self.indices.len() as u32;
        let mut tips = Vec::new();
        for i in 0..6 {
            let (s, c) = (2.39996 * i as f32).sin_cos();
            let dir = Vec3::new(s, 0., c);
            let across = dir.cross(Vec3::Y);
            let spread = i as f32 * 0.092;
            let root = dir * 0.045 - Vec3::Y * 0.075;
            let knee = dir * (0.046 + 0.29 * spread) + Vec3::Y * (0.34 - 0.36 * spread);
            let end = dir * (0.09 + spread) + Vec3::Y * (0.78 - spread + 0.12 * noise(i, 4, 782));
            let path = self.cane(root, knee, end, 0.013);
            for j in 0..3 {
                let r = |k| noise(i, j, k);
                let side = [1., -1., 0.][j as usize];
                let base = Self::cane_point(path, 0.54 + j as f32 * 0.21);
                let span = 0.36 + 0.21 * r(812);
                let axis = (across * side * 0.61
                    + dir * (0.35 + spread)
                    + Vec3::Y * (0.76 - spread + 0.21 * r(728)))
                .normalize();
                let bud = base + axis * span * 0.34;
                let shade = (0.65 + 0.48 * base.y) * (0.86 + 0.35 * r(315));
                self.twig(base, bud, 0.005, -1.0625);
                tips.push((base, bud, span, shade));
            }
        }
        let fine = self.indices.len();
        let mut leaders = Vec::new();
        for (i, (a, b, span, shade)) in tips.into_iter().enumerate() {
            let first = self.vertices.len();
            leaders.extend(self.leader(b, b - a, span * 1.12, shade, i as i32, BROAD));
            if i % 3 == 2 {
                self.sprig(b, (b - a) * 1.95, i as i32, 6.8);
            }
            self.tag_bud(first, i);
        }
        self.canes = self.simplify_sprays(fine, &leaders);
        self.thicket = start..self.canes.start;
    }

    fn bush(&mut self) -> Range<u32> {
        let start = self.indices.len() as u32;
        let mut tips = Vec::new();
        // Multiple shoots from the root crown. Vary their length and pitch
        // independently so the bush is irregular even at eye height.
        for i in 0..11 {
            let (s, c) = (i as f32 * 2.39996).sin_cos();
            let dir = Vec3::new(s, 0., c);
            let reach = 0.07 + 0.29 * noise(i, 5, 121);
            let p = Vec3::Y * 0.048 + dir * 0.028;
            let q = dir * reach + Vec3::Y * (0.47 + noise(i, 3, 121) * 0.43 - reach * 0.72);
            let fork = (Vec3::NEG_Y * 0.08 + dir * 0.042).lerp(q, 0.34 + 0.29 * noise(i, 5, 749))
                + dir * 0.045
                + dir.cross(Vec3::Y) * (noise(i, 7, 812) - 0.5) * 0.096;
            let fork = fork.max(Vec3::new(-1., 0.125, -1.));
            let path = self.cane(p, fork, q, 0.0065 + 0.003 * noise(i, 8, 882));
            for j in 0..5 {
                let k = i * 17 + j;
                let (sn, cs) = (j as f32 * 2.4 + i as f32).sin_cos();
                let off = dir * cs + dir.cross(Vec3::Y) * sn;
                let base = if j == 0 {
                    Self::cane_point(path, 0.325 + 0.165 * noise(k, 5, 670))
                } else {
                    Self::cane_point(path, 0.5 + 0.5 * noise(k, 5, 670))
                };
                let width = 0.25 + 0.17 * noise(k, 2, 68);
                let tangent =
                    (off * 0.38 + dir * 0.11 + Vec3::Y * (0.41 + 0.62 * noise(k, 1, 876))) * width;
                let bud = base + tangent * 0.51;
                self.twig(base, bud, 0.0032, -1.0625);
                tips.push((bud, tangent));
            }
        }
        let fine = self.indices.len();
        let mut leaders = Vec::new();
        for (i, (bud, branch)) in tips.into_iter().enumerate() {
            let first = self.vertices.len();
            leaders.extend(self.leader(bud, branch, branch.length() * 1.14, 0.97, i as i32, BROAD));
            self.tag_bud(first, i);
        }
        self.shoots = self.simplify_sprays(fine, &leaders);
        start..self.shoots.start
    }

    // Keep both ends of each leader, its exact variation and its bud's fade
    // rank. Drop the fold and lateral spurs at distance. The permanent twigs
    // precede these quads and stay in the same instanced draw at every LOD.
    fn simplify_sprays(&mut self, fine: usize, leaders: &[u32]) -> Range<u32> {
        exposure::shade_sprays(&mut self.vertices, leaders);
        let start = self.indices.len();
        for &face in leaders {
            let first = self.vertices.len() as u32;
            for corner in [0, 1, 4, 5] {
                let mut v = self.vertices[(face + corner) as usize];
                debug_assert!(matches!(v.uv_kind[2], 18. | 19.));
                // Half a layer marks the flat leader. The integer part still
                // selects the exact same pigment, blade arrangement and flip.
                v.uv_kind[2] += 0.5;
                self.vertices.push(v);
            }
            self.quad(first, first + 2, first + 1, first + 3);
        }
        let coarse = self.indices.len() - start;
        self.indices[fine..].rotate_right(coarse);
        (fine + coarse) as u32..self.indices.len() as u32
    }
    // The thin stems must fade with their leaves, independently of the
    // permanent scaffolding of larger branches.
    fn shoot_stem(&mut self, a: Vec3, b: Vec3, radius: f32) {
        let start = self.vertices.len();
        self.limb(a, b, radius, 3);
        for vertex in &mut self.vertices[start..] {
            vertex.uv_kind[2] = -1.0625;
        }
    }

    // Four shoots radiate from a branch joint. Each leader carries a
    // second pair of smaller shoots growing out of its plane.
    fn leader(
        &mut self,
        p: Vec3,
        branch: Vec3,
        span: f32,
        shade: f32,
        seed: i32,
        family: usize,
    ) -> [u32; 4] {
        let mut leaders = [0; 4];
        let growth = branch.normalize_or(Vec3::Y);
        let phase = noise(seed, 52, 382) * TAU;
        let lift = match family {
            ASPEN => 0.33,
            SILVER => -0.37,
            _ => 0.04,
        };
        for j in 0..4 {
            let r = |s| noise(seed, j, s);
            let theta = phase + 2.39996 * j as f32 + 0.38 * r(130);
            let lateral = Vec3::new(theta.cos(), 0., theta.sin());
            let axis = (lateral * 0.72
                + growth * 0.42
                + Vec3::Y * (lift + 0.52 * (j as f32 - 1.5) + r(59) * 0.36))
                .normalize();
            let size = span * (0.37 + r(37) * 0.25);
            let roll = (r(77) - 0.5) * 2.1;
            let side = axis.cross(Vec3::Y).normalize_or(Vec3::X);
            let across = side * roll.cos() + axis.cross(side) * roll.sin();
            let n = across.cross(axis);
            let face = self.vertices.len() as u32;
            leaders[j as usize] = face;
            let layer = if r(74) < 0.49 { 18. } else { 19. };
            // The main stem and both lateral spurs meet at the centre of
            // the middle edge. Its UV height also drives gusts in forest.wgsl.
            let value = shade * (0.78 + 0.38 * r(93));
            let twist = (r(12) - 0.5) * 0.86;
            let arc = n * (0.093 + r(97) * 0.12) - Vec3::Y * 0.095;
            let fork = p + axis * (0.362 * size);
            let fresh = r(43);
            for t in [0_f32, 0.375, 1.] {
                let curl = ((t - 0.375) * 1.6).max(0.);
                let center = p + (axis * (t - 0.013) + arc * curl) * size;
                let width = (across + n * (twist * (t - 0.375))).normalize();
                let normal = width.cross(axis + arc * curl).normalize();
                for u in [-1_f32, 1.] {
                    self.vert(
                        center + width * (size * u * 0.445),
                        normal,
                        [0.5 + 0.5 * u, 1. - t, layer],
                        Vec3::new(value, t, fresh),
                    );
                }
            }
            self.quad(face, face + 2, face + 1, face + 3);
            self.quad(face + 2, face + 4, face + 3, face + 5);
            // Grow in opposite half spaces, at different elevations. A
            // grazing view of the leader sees the two off-axis shoots.
            for k in 0..2 {
                let sign = if k == 0 { -1. } else { 1. };
                let tangent = (axis * (0.38 + 0.7 * r(621 + k))
                    + n * sign
                    + across * (r(631 + k) - 0.5) * 1.36)
                    .normalize();
                let lateral = tangent
                    .cross(across + axis * (0.71 * r(641 + k) - 0.35))
                    .normalize();
                let lateral = (lateral + tangent.cross(lateral) * (r(651 + k) - 0.5)).normalize();
                let normal = lateral.cross(tangent);
                let length = size * (0.46 + 0.14 * r(661 + k));
                let base = self.vertices.len() as u32;
                for u in [-1_f32, 1.] {
                    for t in [0_f32, 1.] {
                        let offset =
                            tangent * (t - 0.013) + lateral * u * 0.351 + normal * (t * u * 0.091);
                        self.vert(
                            fork + offset * length,
                            (normal - lateral * (t * 0.26)).normalize(),
                            [0.5 + 0.5 * u, 1. - t, 27.],
                            Vec3::new(value * (0.89 + 0.25 * r(692 + k)), t, fresh),
                        );
                    }
                }
                self.quad(base, base + 1, base + 2, base + 3);
            }
            if j == 2 && seed % 4 == 0 {
                self.sprig(p, axis * size * 1.14, seed, span * 6.4);
            }
        }
        leaders
    }

    // Alternate folded leaves along two connected segments. Keep signed
    // width and distance from the petiole independent of the scanned blade.
    fn sprig(&mut self, a: Vec3, branch: Vec3, seed: i32, scale: f32) {
        let dir = branch.normalize();
        let side = dir.cross(Vec3::Y).normalize_or(Vec3::X);
        let stem = branch * 1.07;
        let joint =
            a + stem * 0.51 + (Vec3::Y + side * (noise(seed, 8, 90) - 0.5)) * stem.length() * 0.088;
        self.shoot_stem(a, joint, 0.00075 * scale);
        self.shoot_stem(joint, a + stem, 0.00045 * scale);
        for i in 0..8 {
            let rand = |k| noise(seed, i, k);
            let t = 0.24 + i as f32 * 0.099 + rand(21) * 0.046;
            let sign = if i % 2 == 0 { 1. } else { -1. };
            let len = (0.009 + rand(75) * 0.009) * scale;
            let v =
                (side * sign + dir * (0.47 + rand(651)) + Vec3::Y * (rand(72) - 0.66)).normalize();
            let u = (v.cross(Vec3::Y) + Vec3::Y * (rand(431) - 0.5)).normalize_or_zero();
            let normal = u.cross(v).normalize_or_zero();
            let root = if t < 0.5 {
                a.lerp(joint, t * 2.)
            } else {
                joint.lerp(a + stem, t * 2. - 1.)
            };
            let start = self.vertices.len() as u32;
            let tint = Vec3::splat(0.61 + rand(267) * 0.46);
            for j in -1_i32..=1 {
                let offset = u * j as f32 * len * 0.35;
                let fold = normal * j.abs() as f32 * 0.17;
                for k in [0., 1.] {
                    let p = root + (v + fold) * len * k + offset;
                    let n = (normal - u * j as f32 * 0.39).normalize_or_zero();
                    self.vert(p, n, [j as f32, k, 11.], tint);
                }
            }
            self.quad(start, start + 1, start + 2, start + 3);
            self.quad(start + 2, start + 3, start + 4, start + 5);
        }
    }
    fn templates(&mut self) {
        self.families[BROAD].near = self.crown(true);
        for family in [SILVER, ASPEN] {
            self.families[family].near = self.slender(true, family);
        }
        let mid_start = self.vertices.len();
        self.families[BROAD].mid = self.crown(false);
        for family in [SILVER, ASPEN] {
            self.families[family].mid = self.slender(false, family);
        }
        // Pack the tier into the sign of the positive tree tint, sparing
        // a vertex attribute and keeping a shared instance buffer.
        for vertex in &mut self.vertices[mid_start..] {
            debug_assert!(vertex.tint[0] > 0.);
            vertex.tint[0] *= -1.;
        }
        // Reorder only the near meshes. Fixed bins avoid a dynamic
        // index upload on every frame. Order never changes coverage.
        for (slot, tree) in self.families.iter_mut().enumerate() {
            exposure::bake(
                &mut self.vertices,
                &self.indices,
                slot,
                tree.near.clone(),
                tree.mid.clone(),
                tree.sprigs.clone(),
            );
            let triangles: Vec<_> = self.indices[tree.near.start as usize..tree.near.end as usize]
                .as_chunks::<3>()
                .0
                .iter()
                .map(|&ids| {
                    let center = ids
                        .map(|id| Vec3::from(self.vertices[id as usize].position))
                        .into_iter()
                        .sum::<Vec3>();
                    (ids, center)
                })
                .collect();
            // Depth-test leaves against the corresponding bark first.
            // Keep the front-to-back order within each material group.
            let leaves = |ids: [u32; 3]| self.vertices[ids[0] as usize].uv_kind[2] >= 0.;
            tree.bark_count =
                (triangles.iter().filter(|(ids, _)| !leaves(*ids)).count() * 3) as u32;
            for (i, range) in tree.ordered.iter_mut().enumerate() {
                let (s, c) = (TAU * i as f32 / 8.).sin_cos();
                let direction = Vec3::new(c, 0., s);
                let mut ordered = triangles.clone();
                ordered.sort_by(|a, b| {
                    leaves(a.0)
                        .cmp(&leaves(b.0))
                        .then_with(|| b.1.dot(direction).total_cmp(&a.1.dot(direction)))
                });
                let start = self.indices.len() as u32;
                self.indices
                    .extend(ordered.into_iter().flat_map(|(ids, _)| ids));
                *range = start..self.indices.len() as u32;
            }
        }
        self.shrub = self.bush();
        self.thicket_template();

        self.sedge_template();
        // Reuse the four outer vertices of the full stand. Once its
        // bends converge to an affine plane the inner edges are redundant.
        let corner = self.vertices.len() as u32;
        let outline = self.indices.len() as u32;
        self.quad(corner, corner + 2, corner + 9, corner + 11);
        let start = self.indices.len() as u32;
        self.outline = outline..start;
        // The first row fixes the foot, the other three follow the
        // variable fork height and lean. Give the crown a shallow ridge
        // in depth so an elevated camera can see over the trunk.
        for (row, t) in [0., 0.27, 0.64, 1.].into_iter().enumerate() {
            for col in 0..3 {
                let u = col as f32 * 0.5;
                let k = self.vertices.len() as u32;
                self.vert(
                    Vec3::new(u - 0.5, t, 0.),
                    Vec3::Y,
                    [u, 1. - t, 1.],
                    Vec3::ONE,
                );
                if col > 0 && row > 0 {
                    self.quad(k - 4, k - 3, k - 1, k);
                }
            }
        }
        self.far = start..self.indices.len() as u32;
        self.fern_template();
        self.bramble_template();
        let start = self.indices.len() as u32;
        self.panicles(0..4);
        self.tussocks();
        self.grass = start..self.indices.len() as u32;
        self.panicles(4..24);
        self.card(
            Vec3::new(0., -0.23, 0.),
            Vec3::X * 0.86,
            Vec3::Y * 1.35,
            10.,
            2.15,
        );
        // Short flowering grasses add fine seed spikes among the larger
        // blades. Vertical edges keep both feet flush with the terrain.
        for i in 0..9 {
            let angle = TAU * noise(i, 5, 50);
            let dir = Vec3::new(angle.cos(), 0., angle.sin());
            let center = Vec3::new((i % 3) as f32 - 1., 0., (i / 3) as f32 - 1.) * 0.57;
            let width = 0.62 + noise(i, 17, 142) * 0.23;
            let root = center + dir * 0.061 - Vec3::Y * width * 0.248;
            self.card(
                root,
                dir * width,
                Vec3::Y * width * 1.25,
                14.,
                1.95 + 1.35 * noise(i, 11, 45),
            );
        }
        // Keep the taller group of the strips after the individual
        // near blades have shrunk into the terrain.
        let tall = self.indices.len();
        self.sward_strips(56..72);
        self.herb = self.grass.end..self.indices.len() as u32;
        // Tufts share a small root area. Wide lower leaves bend outward,
        // while narrow new growth in the middle stays nearly vertical.
        let start = self.indices.len() as u32;
        for slot in 0..96 {
            // Interleave both distance bands across the grid. A stride
            // coprime to 96 visits each root once, also in the 1 m subset.
            let i = slot * 41 % 96;
            let root = grass_root(slot);
            let height = 0.25 + noise(i, 4, 375) * 0.46;
            for j in 0..5 {
                let rand = |key| noise(i, j, key);
                let (s, c) = (j as f32 * 2.39996 + TAU * noise(i, 3, 270)).sin_cos();
                let dir = Vec3::new(s, 0., c);
                let spread = (j as f32 + rand(77)) * 0.2;
                let side = dir.cross(Vec3::Y);
                // Arch from a shared crown. Older outer leaves turn down and
                // twist along the centreline. The young blade stays upright.
                let width = 0.0026 + rand(43) * 0.0054;
                // The integer selects the fade band. Its fraction controls age.
                let band = if slot < 48 { 0. } else { 1. };
                let age = band + rand(557).min(0.99999);
                let base = root + dir * spread * 0.034;
                let rise = height * (0.89 + 0.29 * rand(79) - 0.58 * spread);
                let reach = height * (0.045 + spread * 0.71);
                let sag = height * (0.12 + spread * spread * 0.67);
                let twist = (rand(67) - 0.5) * 2.45;
                let shade = 0.64 + rand(789) * 0.47;
                let rows = if j >= 3 { 5 } else { 4 };
                let point =
                    |t: f32| base + Vec3::Y * (rise * t + sag * t * (1. - t)) + dir * reach * t * t;
                for row in 0..rows {
                    let t = row as f32 / rows as f32;
                    let up = Vec3::Y * (rise + sag * (1. - 2. * t)) + dir * (2. * reach * t);
                    let n = side.cross(up).normalize();
                    let (sn, cs) = (twist * t).sin_cos();
                    let lateral = side * cs + n * sn;
                    let normal = n * cs - side * sn;
                    let half = width * (1. - 0.74 * t * t);
                    let k = self.vertices.len() as u32;
                    for sign in [-1., 1.] {
                        self.vert(
                            point(t) + lateral * sign * half,
                            (normal + lateral * sign * 0.54).normalize(),
                            [root.x, 1. - t, -0.25],
                            Vec3::new(sign * shade, root.z, age),
                        );
                    }
                    if row > 0 {
                        self.quad(k - 2, k - 1, k, k + 1);
                    }
                }
                let k = self.vertices.len() as u32;
                self.vert(
                    point(1.),
                    side.cross(Vec3::Y * (rise - sag) + dir * (2. * reach))
                        .normalize(),
                    [root.x, 0., -0.25],
                    Vec3::new(shade, root.z, age),
                );
                self.indices.extend([k - 2, k - 1, k]);
            }
        }
        let rosettes = self.indices.len();
        for i in 0..4 {
            self.rosette(i);
        }
        let one_rosette = (self.indices.len() - rosettes) / 4;
        // A short sward beneath the individual, taller blades. Each
        // strip follows the terrain under both ends, including slopes.
        let short = self.indices.len();
        self.sward_strips(0..56);
        self.blades = start..self.indices.len() as u32;
        let start = self.indices.len() as u32;
        for i in 0..96 {
            self.fallen_leaf(i);
        }
        self.litter = start..self.indices.len() as u32;
        // A one-metre shoreline square has a quarter of the area. Reuse
        // the vertices and retain every fourth tuft to preserve coverage.
        let small = self.indices.len() as u32;
        let stems = self.grass.start as usize;
        self.indices.extend_from_within(stems..stems + 12);
        let rows = stems + 4 * 12;
        self.indices.extend_from_within(rows..rows + 2 * 12);
        self.small_grass = small..self.indices.len() as u32;
        for i in 0..5 {
            let first = self.herb.start as usize + i * 4 * 12;
            self.indices.extend_from_within(first..first + 12);
        }
        self.indices.extend_from_within(tall..tall + 4 * 6);
        self.small_herb = self.small_grass.end..self.indices.len() as u32;
        let tuft = (rosettes - self.blades.start as usize) / 96;
        for i in (self.blades.start as usize..rosettes).step_by(tuft * 4) {
            self.indices.extend_from_within(i..i + tuft);
        }
        self.indices
            .extend_from_within(rosettes..rosettes + one_rosette);
        self.indices.extend_from_within(short..short + 14 * 6);
        self.small_blades = self.small_herb.end..self.indices.len() as u32;
        let start = self.litter.start as usize;
        self.indices
            .extend_from_within(start..start + self.litter.len() / 4);
        self.small_litter = self.small_blades.end..self.indices.len() as u32;
        // Beyond 8 m the lateral twist of each blade is subpixel.
        // Reuse the roots, intermediate cross sections and exact tips,
        // keeping all the flower heads, leaf rosettes and sward strips.
        // This extra index prefix needs no additional vertex storage.
        let coarse = self.indices.len() as u32;
        self.indices
            .extend_from_within(stems..self.herb.end as usize);
        for half in 0..2 {
            for slot in 0..48 {
                let mut blade = self.blades.start as usize + (half * 48 + slot) * tuft;
                for leaf in 0..5 {
                    let k = self.indices[blade];
                    self.quad(k, k + 1, k + 4, k + 5);
                    let end = if leaf < 3 {
                        blade += 7 * 3;
                        k + 4
                    } else {
                        self.quad(k + 4, k + 5, k + 8, k + 9);
                        blade += 9 * 3;
                        k + 8
                    };
                    self.indices.extend([end, end + 1, self.indices[blade - 1]]);
                }
            }
            if half == 0 {
                self.indices
                    .extend_from_within(rosettes..self.blades.end as usize);
            }
            self.meadow_lod[half] = coarse..self.indices.len() as u32;
        }
        // Each 25 cm square has one clump rooted at the first near tuft.
        // Narrow leaves and the second fold disappear in successive tiers.
        let first = self.indices.len() as u32;
        self.bank_fan(false);
        self.shore_grass[0] = first..self.indices.len() as u32;
        self.bank_fan(true);
        self.shore_grass[1] = first..self.indices.len() as u32;
        let close = self.blades.start as usize;
        self.indices.extend_from_within(close..close + tuft);
        self.indices.extend_from_within(short..short + 6);
        self.shore_grass[2] = first..self.indices.len() as u32;
        let extra = close + 48 * tuft;
        self.indices.extend_from_within(extra..extra + 3 * 7 * 3);
        self.shore_grass[3] = first..self.indices.len() as u32;
        self.indices
            .extend_from_within(start..start + self.litter.len() / 96);
        self.shore_grass[4] = first..self.indices.len() as u32;
        // Move only the short-lived half behind the rosettes and sward.
        // Every tier is still one contiguous indexed draw per run.
        for (range, end, count) in [
            (&self.blades, &mut self.thin_end, 48),
            (&self.small_blades, &mut self.small_thin_end, 12),
        ] {
            let n = count * tuft;
            self.indices[range.start as usize + n..range.end as usize].rotate_left(n);
            *end = range.end - n as u32;
        }
    }
    // Two panels twist around a shared middle edge. Each of the three
    // feet follows the terrain at its own position in the vertex shader.
    fn tussocks(&mut self) {
        self.swath.start = self.indices.len() as u32;
        for i in 0..8 {
            if i == 4 {
                self.swath.end = self.indices.len() as u32;
            }
            let r = |s| noise(i, 325, s);
            let angle = (i as f32) * 2.39996 + r(567) * 0.9;
            let axis = Vec3::new(angle.cos(), 0., angle.sin());
            let side = axis.cross(Vec3::Y);
            let half = 0.29 + 0.20 * r(328);
            let height = 0.35 + 0.18 * r(111);
            let start = self.vertices.len() as u32;
            // Share the half axis across all six vertices. After rotation
            // the shader can fit both wings as a unit into a 1 m patch.
            // The first four folds stay visible beyond 56 m on full-size patches.
            let seed = r(44).min(0.99999) + f32::from(i < 4);
            let root = Vec3::new(axis.x * half, axis.z * half, seed);
            let kind = 24. + (i % 2) as f32;
            let lane = (i / 2 % 2) as f32;
            for x in [-1_f32, 0., 1.] {
                let foot = axis * (x * half) + side * (x.abs() * half * 0.58);
                let n = (Vec3::Y + side * 0.48 - axis * (0.37 * x)).normalize();
                for h in [0., 1.] {
                    let p = foot + Vec3::Y * (height * h * (1. - 0.18 * x.abs()) - 0.045);
                    self.vert(p, n, [0.5 + 0.5 * x, (lane + 1. - h) * 0.5, kind], root);
                }
            }
            self.quad(start, start + 2, start + 1, start + 3);
            self.quad(start + 2, start + 4, start + 3, start + 5);
        }
    }

    // Each half of the fan folds away from a shared midline. Pack the
    // normalized root exactly as for panicles, and the tier in tint.z.
    fn bank_fan(&mut self, inner: bool) {
        let start = self.vertices.len() as u32;
        let root = grass_root(0);
        let tint = Vec3::new(0.5 + root.x * 0.5, 0.5 + root.z * 0.5, f32::from(inner));
        for x in [-1_f32, 0., 1.] {
            for tip in [0., 1.] {
                let wing = x.abs();
                let p = Vec3::new(
                    x * 0.214,
                    tip * (0.47 - 0.045 * wing) - 0.055,
                    wing * 0.099 + tip * (x * 0.052 - 0.036),
                );
                let n = Vec3::new(x * 0.67, 0.93, 0.58 - tip * 0.33).normalize();
                self.vert(p, n, [0.5 + 0.5 * x, 1. - tip, 35.], tint);
            }
        }
        self.quad(start, start + 2, start + 1, start + 3);
        self.quad(start + 2, start + 4, start + 3, start + 5);
    }
    // The centre travels with the same wrapped root as a group of
    // individual foreground blades. Two panels share an edge at the
    // first node. The spike bends out of the plane of the basal leaves.
    fn panicles(&mut self, range: Range<i32>) {
        for slot in range {
            let r = |s| noise(slot, 331, s);
            let root = grass_root(slot);
            let tint = Vec3::new(
                root.x * 0.5 + 0.5,
                root.z * 0.5 + 0.5,
                r(347).min(0.99999) + if slot < 4 { 1. } else { 0. },
            );
            let angle = slot as f32 * 2.39996 + r(365) * 1.78;
            let axis = Vec3::new(angle.cos(), 0., angle.sin());
            let side = axis.cross(Vec3::Y);
            let height = 0.39 + 0.34 * r(412);
            let width = height * (0.35 + 0.14 * r(752));
            let lean = height * (r(662) - 0.5) * 0.43;
            // Stagger the atlas selection so the one-metre patches
            // (stride four) still see all four silhouettes.
            let variant = (slot + slot / 4) % 4;
            let kind = 29. + (variant % 2) as f32;
            let lane = (variant / 2) as f32;
            let k = self.vertices.len() as u32;
            for t in [0_f32, 0.44, 1.] {
                let twist = (r(114) - 0.5) * 1.36 * t;
                let lateral = axis * twist.cos() + side * twist.sin();
                let center = Vec3::Y * (height * (t - 0.058)) + side * (lean * t * t);
                for sign in [-1_f32, 1.] {
                    let p = center + lateral * (sign * width * 0.5);
                    let n =
                        (Vec3::Y + side * (0.54 - t * lean) + lateral * (sign * 0.5)).normalize();
                    let u = 0.5 * (lane + 0.5 + 0.5 * sign);
                    self.vert(p, n, [u, 1. - t, kind], tint);
                }
            }
            self.quad(k, k + 1, k + 2, k + 3);
            self.quad(k + 2, k + 3, k + 4, k + 5);
        }
    }

    fn sward_strips(&mut self, range: Range<i32>) {
        for i in range {
            let r = |s| noise(i, 162, s);
            let (s, c) = (TAU * r(86)).sin_cos();
            let axis = Vec3::new(s, 0., c);
            let bend = axis.cross(Vec3::Y);
            let meadow = i >= 56;
            let age = r(333).min(0.99999);
            let root = Vec3::new(r(7), r(19), age + if meadow { 1. } else { 0. });
            let width = if meadow {
                0.42 + 0.19 * r(42)
            } else {
                0.27 + 0.24 * r(42)
            };
            let k = self.vertices.len() as u32;
            for h in [0., 1.] {
                for u in [-1., 1.] {
                    let p = axis * u * width * 0.5
                        + Vec3::Y * (h * width * (0.34 + 0.27 * r(55)) - 0.021)
                        + bend * (h * (0.012 + 0.084 * r(67)) * (1.0 + 0.53 * u));
                    let n = (Vec3::Y * 0.95 + bend * 0.63 + axis * u * 0.46).normalize();
                    let [s, t] = super::atlas::tuft_uv(i as usize, u, h);
                    self.vert(p, n, [s, t, 17.], root);
                }
            }
            self.quad(k, k + 1, k + 2, k + 3);
        }
    }

    // Fallen leaves use the brown and green scans on layer 11. Coordinates
    // are relative to one leaf centre so the GPU can wrap each leaf as
    // a unit, then lay the individual vertices over both terrain planes.
    fn fallen_leaf(&mut self, i: i32) {
        let rand = |salt| noise(i, 351, salt);
        let (s, c) = (rand(19) * TAU).sin_cos();
        let dir = Vec3::new(s, 0., c);
        let side = dir.cross(Vec3::Y);
        let size = 0.063 + rand(113) * 0.124;
        let axis = 0.24 + rand(82) * 0.14;
        let fold = 0.04 + rand(431) * 0.14;
        let bend = 0.025 + rand(76) * 0.079;
        let tint = Vec3::new(rand(11), rand(137), rand(61));
        let (u, w, top, bottom) = if i % 4 == 0 {
            (344., 147., 414., 821.)
        } else {
            (139., 128., 601., 951.)
        };
        for row in 0..=2 {
            let t = row as f32 * 0.5;
            let k = self.vertices.len() as u32;
            for across in [-1_f32, 0., 1.] {
                let curl = fold * across.abs() + bend * (2. * t - 1.).powi(2);
                let p = (dir * (t - 0.5) + side * axis * across + Vec3::Y * curl) * size;
                let n =
                    (Vec3::Y - side * (fold / axis) * across - dir * (4. * bend * (2. * t - 1.)))
                        .normalize();
                self.vert(
                    p,
                    n,
                    [
                        (u + w * across) / 1024.,
                        (bottom + (top - bottom) * t) / 1024.,
                        11.5,
                    ],
                    tint,
                );
            }
            if row > 0 {
                self.quad(k - 3, k - 2, k, k + 1);
                self.quad(k - 2, k - 1, k + 1, k + 2);
            }
        }
    }
    // Each leaf has a shaded midrib and two folded halves. All its
    // vertices retain the same root for the two terrain slope planes.
    fn rosette(&mut self, i: i32) {
        let root = Vec3::new(
            noise(i, 19, 541) * 1.8 - 0.9,
            -0.032,
            noise(i, 7, 533) * 1.8 - 0.9,
        );
        let size = 0.76 + 0.57 * noise(i, 15, 614);
        for j in 0..8 {
            let r = |salt| noise(i, j, salt);
            let (s, c) = (j as f32 * 2.39996 + TAU * noise(i, 10, 357) + r(10) * 0.35).sin_cos();
            let dir = Vec3::new(s, 0., c);
            let side = dir.cross(Vec3::Y);
            let outer = j as f32 / 7.;
            let reach = size * (0.092 + outer * 0.244 + r(79) * 0.075);
            let height = size * (0.46 - outer * 0.19 + r(129) * 0.13);
            let sag = size * (0.07 + outer * 0.16);
            let width = size * (0.029 + r(101) * 0.044);
            let twist = r(105) - 0.5;
            for (row, (t, span)) in [
                (0., 0.044),
                (0.23, 0.93),
                (0.42, 1.19),
                (0.74, 0.93),
                (1., 0.22),
            ]
            .into_iter()
            .enumerate()
            {
                let center = root
                    + dir * reach * t * t
                    + Vec3::Y * (height * t + sag * t * (1. - 1.63 * t))
                    + side * twist * 0.079 * t * t;
                let n = (Vec3::Y * (2. * reach * t) - dir * (height + sag * (1. - 3.26 * t)))
                    .normalize();
                let k = self.vertices.len() as u32;
                for u in [-1_f32, 0., 1.] {
                    let curl = twist * u * t + u.abs() * 0.32;
                    let p = center + (side * u + n * curl) * span * width;
                    let normal = (n - side * (twist * t + u * 0.53)).normalize();
                    self.vert(
                        p,
                        normal,
                        [root.x, 1. - t, -0.4375],
                        Vec3::new(u * span, root.z, r(443)),
                    );
                }
                if row > 0 {
                    self.quad(k - 3, k - 2, k, k + 1);
                    self.quad(k - 2, k - 1, k + 1, k + 2);
                }
            }
        }
    }

    // Each sedge blade is a curved, tapered strip with a rotational twist.
    // The index prefix keeps the tallest blades and seed stalks in the mirror.
    fn sedge_template(&mut self) {
        let start = self.indices.len() as u32;
        for i in 0..36 {
            let kind = if i < 13 { -0.625 } else { -0.875 };
            let rand = |salt| noise(i, 39, salt);
            let (s, c) = (i as f32 * 2.39996 + rand(63) * 0.46).sin_cos();
            let dir = Vec3::new(s, 0., c);
            let side = dir.cross(Vec3::Y);
            let spread = rand(427).sqrt() * if i < 13 { 0.73 } else { 1. };
            let root = dir * (0.13 * spread) - Vec3::Y * 0.095;
            let length = 0.6 + rand(94) * 0.49;
            let droop = spread * spread * (0.29 + rand(13) * 0.56);
            let width = 0.006 + 0.0105 * rand(256);
            let twist = rand(23) * 1.6 - 0.8;
            let tint = Vec3::new(0.7 + rand(17) * 0.59, 0., rand(283));
            let (mut prev_l, mut prev_r) = (0, 0);
            // The tall inner leaves keep their cheap silhouette. Spend
            // the extra joints only on drooping leaves within 14.5 m.
            let rows = if i < 13 { 3 } else { 6 };
            for j in 0..=rows {
                let t = j as f32 / rows as f32;
                let outward = spread * length * (0.12 * t + 0.58 * t * t);
                let center = root
                    + Vec3::Y * length * (t - droop * t * t * t)
                    + dir * outward
                    + side * twist * t * t * 0.18;
                let tangent = (Vec3::Y * length * (1. - 3. * droop * t * t)
                    + dir * spread * length * (0.12 + 1.16 * t)
                    + side * twist * t * 0.36)
                    .normalize();
                let up = tangent.cross(side).normalize();
                let (sn, cs) = (twist * t * 1.65).sin_cos();
                let axis = side * cs + up * sn;
                let n = up * cs - side * sn;
                let k = self.vertices.len() as u32;
                if j == rows {
                    self.vert(center, n, [0.5, 0., kind], tint);
                    self.indices.extend([prev_l, prev_r, k]);
                } else {
                    for sign in [-1., 1.] {
                        let p = center + axis * width * sign * (1. - 0.67 * t * t);
                        self.vert(
                            p,
                            (n + axis * 0.31 * sign).normalize(),
                            [0.5 + 0.5 * sign, 1. - t, kind],
                            tint,
                        );
                    }
                    if j > 0 {
                        self.quad(prev_l, prev_r, k, k + 1);
                    }
                    (prev_l, prev_r) = (k, k + 1);
                }
            }
            if i < 2 {
                let stem = Vec3::Y * (0.82 + rand(166) * 0.43) + dir * rand(527) * 0.22;
                let axis = stem.normalize();
                let tangent = axis.cross(side);
                let spike = Vec3::new(tint.x, i as f32, tint.z);
                // One closed stalk. Wind varies quadratically with height, so
                // intersecting a straight strip with a separate head would
                // let the two drift apart. Share the neck ring instead.
                let start = self.vertices.len() as u32;
                let head = 0.78 + 0.066 * rand(735);
                let radius = 0.011 + 0.007 * rand(10);
                self.vert(root - axis * 0.002, -axis, [0.5, 1., -0.75], spike);
                self.vert(root + stem, axis, [0.5, 0., -0.75], spike);
                // Map each seed head to the same material interval despite
                // the varying length of the supporting stem.
                let rings = [
                    (0., 0.005, 0., 0.),
                    (0.44, 0.0043, 0., 0.44),
                    (head, 0.0036, -0.22, 0.78),
                    (head + 0.009, radius, -0.42, 0.802),
                    (0.992, radius * 0.87, 0.48, 0.992),
                ];
                for (i, (t, w, tilt, tip)) in rings.into_iter().enumerate() {
                    let k = self.vertices.len() as u32;
                    for j in 0..6 {
                        let (sn, cs) = (TAU * j as f32 / 6.).sin_cos();
                        let n = side * cs + tangent * sn;
                        // Fold U over two half turns. Projecting the sine
                        // would give adjacent sides at 60 and 120 degrees
                        // the same U, stretching a single fibre into a band.
                        let u = j.min(6 - j) as f32 / 3.;
                        self.vert(
                            root + stem * t + n * w,
                            (n + axis * tilt).normalize(),
                            [u, 1. - tip, -0.75],
                            spike,
                        );
                    }
                    for j in 0..6 {
                        let a = k + j;
                        let b = k + (j + 1) % 6;
                        if i == 0 {
                            self.indices.extend([start, b, a]);
                        } else {
                            self.quad(a - 6, a, b - 6, b);
                        }
                        if i + 1 == rings.len() {
                            self.indices.extend([start + 1, a, b]);
                        }
                    }
                }
            }
            if i == 12 {
                self.sedge_mid = start..self.indices.len() as u32;
            }
        }
        self.sedge = start..self.indices.len() as u32;
    }

    fn bank_plants(
        &mut self,
        f: ForestSettings,
        x0: i32,
        z0: i32,
        rocks: &[StoneFootprint],
    ) -> Range<u32> {
        let start = self.instances.len() as u32;
        if f.river && f.understory > 0. && (0..96).contains(&x0) && (-160..160).contains(&z0) {
            for iz in z0 * 2..z0 * 2 + 64 {
                for ix in x0 * 2..x0 * 2 + 64 {
                    let rand = |key| noise(ix, iz, f.seed ^ key);
                    let x = (ix as f32 + rand(742)) * 0.5;
                    let z = (iz as f32 + rand(225)) * 0.5;
                    if !(2.5..8.5).contains(&bank(x, z)) {
                        continue;
                    }
                    let y = f.ground(x, z);
                    let rise = y - cairn_scene::forest::RIVER_LEVEL;
                    if !(-0.15..0.74).contains(&rise) {
                        continue;
                    }
                    // Damp patches and exposed gravel alternate, even along
                    // a level contour. The field is continuous across cells.
                    let patch = (z * 0.69 + x * 0.43).sin()
                        + 0.62 * (z * 1.21 - x * 0.75).cos()
                        + 0.54 * (x * 0.29 - z * 0.23).sin();
                    let damp = (1. - (rise - 0.16).abs() * 1.62).clamp(0., 1.);
                    let deposit = f.bank_gravel(x, z);
                    let cover = (0.58 + patch * 0.57).clamp(0.04, 1.) * (1. - 0.82 * deposit);
                    if rand(223) >= f.understory * cover * damp
                        || rocks.iter().any(|r| r.blocks(x, z))
                    {
                        continue;
                    }
                    let size = (0.46 + rand(824) * 0.48) * (0.6 + 0.35 * cover) * damp.sqrt();
                    self.place(Vec3::new(x, y, z), size, rand(367), 0.78 + 0.51 * rand(882));
                }
            }
        }
        start..self.instances.len() as u32
    }
    fn place(&mut self, p: Vec3, height: f32, rand: f32, scale: f32) {
        // The rotation uses the fractional seed only.
        let (s, c) = (rand.fract() * TAU).sin_cos();
        self.instances.push(Instance {
            base: p.extend(height).to_array(),
            variation: [s, c, rand, scale],
        });
    }
    pub fn build(f: ForestSettings) -> Self {
        let mut m = Self {
            ground: bounce::Ground::new(),
            occluders: f.river.then(occlusion::Terrain::new),
            ..Default::default()
        };
        m.templates();
        m.place(Vec3::ZERO, 1., 0., 1.);
        let shingle = Shingle::generate(f);
        const SIZE: i32 = CELL;
        let highland = f.landform == cairn_scene::Landform::Highland;
        // Terrain shading and instance placement use the exact same candidates.
        const N: i32 = HALF_SIZE / 4;
        let canopy: Vec<_> = (-N..N)
            .flat_map(|z| (-N..N).map(move |x| f.tree(x, z)))
            .collect();
        let tree = |x: i32, z: i32| {
            if (-N..N).contains(&x) && (-N..N).contains(&z) {
                canopy[((z + N) * 2 * N + x + N) as usize]
            } else {
                None
            }
        };
        for z0 in (-HALF_SIZE..HALF_SIZE).step_by(SIZE as usize) {
            for x0 in (-HALF_SIZE..HALF_SIZE).step_by(SIZE as usize) {
                let mut low = f32::INFINITY;
                let mut high = f32::NEG_INFINITY;
                let start = m.indices.len() as u32;
                let first_land_vertex = m.vertices.len();
                let mut ids = [[u32::MAX; 33]; 33];
                let mut shore_ids = Vec::new();
                let mut vertex = |mesh: &mut Mesh, x: i32, z: i32| {
                    let id = &mut ids[(z - z0) as usize][(x - x0) as usize];
                    if *id != u32::MAX {
                        return *id;
                    }
                    let i = mesh.vertices.len() as u32;
                    let (u, v) = (x as f32, z as f32);
                    let y = f.terrain_vertex(x, z);
                    low = low.min(y);
                    high = high.max(y);
                    let normal = terrain_normal(f, u, v);
                    let mut shade = 1.;
                    for a in -1..=1 {
                        for b in -1..=1 {
                            let ix = x.div_euclid(4) + a;
                            let iz = z.div_euclid(4) + b;
                            if let Some([tx, _, tz, h]) = tree(ix, iz) {
                                let r2 = ((tx - u).powi(2) + (tz - v).powi(2)) / (h * h * 0.19);
                                shade *= 1. - 0.56 * (1. - r2).max(0.);
                            }
                        }
                    }
                    let edge = if f.river {
                        ((11. - bank(u, v)) * 0.33).clamp(0., 1.)
                    } else {
                        0.
                    };
                    mesh.ground.record(x, z, y, shade, edge);
                    // Preserve [0,1] for the river edge blend, then use
                    // the excess over one for the local gravel fraction.
                    let edge = if edge == 1. {
                        edge + f.bank_gravel(u, v)
                    } else {
                        edge
                    };
                    mesh.vert(
                        Vec3::new(u, y, v),
                        normal,
                        [f.understory, 0., -2.],
                        Vec3::new(shade, noise(x, z, f.seed), edge),
                    );

                    *id = i;
                    i
                };
                for z in (z0..z0 + SIZE).step_by(STEP as usize) {
                    for x in (x0..x0 + SIZE).step_by(STEP as usize) {
                        let begin = m.indices.len();
                        if f.refined_patch(x, z) {
                            for v in z..z + STEP {
                                for u in x..x + STEP {
                                    let a = vertex(&mut m, u, v);
                                    let b = vertex(&mut m, u + 1, v);
                                    let c = vertex(&mut m, u, v + 1);
                                    let d = vertex(&mut m, u + 1, v + 1);
                                    m.shoreline(f, u, v, [a, b, c, d], &mut shore_ids);
                                }
                            }
                        } else {
                            let a = vertex(&mut m, x, z);
                            let b = vertex(&mut m, x + STEP, z);
                            let c = vertex(&mut m, x, z + STEP);
                            let d = vertex(&mut m, x + STEP, z + STEP);
                            if f.river && (28..=76).contains(&x) && (-162..=160).contains(&z) {
                                let left = f
                                    .refined_patch(x - STEP, z)
                                    .then(|| vertex(&mut m, x, z + 1));
                                let top = f
                                    .refined_patch(x, z - STEP)
                                    .then(|| vertex(&mut m, x + 1, z));
                                let right = f
                                    .refined_patch(x + STEP, z)
                                    .then(|| vertex(&mut m, x + STEP, z + 1));
                                let bottom = f
                                    .refined_patch(x, z + STEP)
                                    .then(|| vertex(&mut m, x + 1, z + STEP));
                                m.stitch(a, c, b, left.as_slice(), top.as_slice());
                                m.stitch(d, b, c, right.as_slice(), bottom.as_slice());
                            } else {
                                m.quad(a, b, c, d);
                            }
                        }
                        if let Some(terrain) = &mut m.occluders {
                            terrain.record(
                                x,
                                z,
                                m.indices[begin..]
                                    .iter()
                                    .map(|&i| m.vertices[i as usize].position[1]),
                            );
                        }
                    }
                }
                let end_land_vertex = m.vertices.len();
                let rocks = m.stones(f, x0, z0, &shingle);
                if !rocks.is_empty() {
                    for v in &mut m.vertices[first_land_vertex..end_land_vertex] {
                        let [x, _, z] = v.position;
                        if v.tint[2] == 0. {
                            continue;
                        }
                        // Bake soft contact into the wet ground, independent
                        // of shadow resolution, including on the far bank.
                        for rock in &rocks {
                            let reach = 1.48 * rock.radius + 0.082;
                            let falloff = 1. - rock.distance_squared(x, z) / (reach * reach);
                            v.uv_kind[1] = v.uv_kind[1].max(falloff * (rock.radius * 5.).min(1.));
                        }
                    }
                }
                let land = start..m.indices.len() as u32;
                // Static terrain and stones use identity instance zero.
                // They need neither the height nor the wind margin of trees.
                let mut land_min = Vec3::splat(f32::INFINITY);
                let mut land_max = Vec3::splat(f32::NEG_INFINITY);
                for v in &m.vertices[first_land_vertex..] {
                    let p = Vec3::from(v.position);
                    land_min = land_min.min(p);
                    land_max = land_max.max(p);
                }
                let start = m.instances.len() as u32;
                for iz in z0 / 4..(z0 + SIZE) / 4 {
                    for ix in x0 / 4..(x0 + SIZE) / 4 {
                        if let Some([x, y, z, h]) = tree(ix, iz) {
                            // Aspen grows in pockets, particularly near the river. Keep
                            // the existing roots, heights and collision grid unchanged.
                            let pocket = (0.045 * x - 0.059 * z).sin() * 0.13
                                + (0.087 * z + 0.058 * x).cos() * 0.10;
                            let riparian = if f.river {
                                (1. - (bank(x, z) - 8.) / 25.).clamp(0., 1.)
                            } else {
                                0.
                            };
                            let aspen = noise(ix, iz, f.seed ^ 1855)
                                < (0.223 + pocket + 0.38 * riparian).clamp(0.025, 0.78);
                            let silver = noise(ix, iz, f.seed ^ 902)
                                < (0.33
                                    + 0.22 * (x * 0.064 + z * 0.078).sin()
                                    + 0.12 * (z * 0.12).cos())
                                .clamp(0.1, 0.74);
                            let breadth = noise(ix, iz, 41);
                            let (family, width) = if aspen {
                                (ASPEN, 0.81 + 0.43 * breadth)
                            } else if silver {
                                (SILVER, 0.74 + 0.29 * breadth)
                            } else {
                                (BROAD, 0.72 + 0.49 * breadth)
                            };
                            let seed = noise(ix, iz, f.seed ^ 98).min(0.99999);
                            let base = [x, y, z, h];
                            let (opening, closure) = crown_space(ix, iz, base, tree);
                            m.instances.push(Instance {
                                base,
                                variation: [
                                    encode_opening(opening),
                                    closure,
                                    seed + family as f32,
                                    width,
                                ],
                            });
                        }
                    }
                }
                let trees = start..m.instances.len() as u32;
                let stand = &mut m.instances[start as usize..];
                stand.sort_unstable_by_key(Instance::family);
                let tree_ends = std::array::from_fn(|family| {
                    start + stand.partition_point(|t| t.family() <= family) as u32
                });
                let tree_bounds: Vec<_> = stand.iter().map(Instance::plant_bounds).collect();
                // Include branches reaching across cell boundaries. Keep
                // the horizontal centre fixed for the distance fast path.
                let center = glam::vec2(x0 as f32 + 16., z0 as f32 + 16.);
                let mut half = 24_f32;
                for (tree, bound) in stand.iter().zip(&tree_bounds) {
                    half = half.max((bound.root - center).abs().max_element() + bound.radius);
                    let [_, y, _, h] = tree.base;
                    low = low.min(y - 0.18 * h);
                    high = high.max(y + 1.4 * h);
                }
                // Approximate forest_vertex's height-dependent twist at
                // the centre of the canopy (0.65 of total height).
                let tree_pose = stand
                    .iter()
                    .map(|tree| {
                        let [_, closure, seed, width] = tree.variation;
                        let h = tree.base[3];
                        TreePose {
                            yaw: seed.fract() * TAU + (seed.fract() - 0.5) * 0.88 * 0.65,
                            h,
                            span: width * h * tree.spread().max(1.),
                            lift: ((seed.fract() * 7.31).fract() - 0.5) * 0.096
                                + 0.124 * (closure - 0.44),
                            opening: tree.opening().abs().max_element(),
                        }
                    })
                    .collect();
                // Use the terrain shade along its shared diagonal. Open
                // meadow and dense woodland share placement and collision.
                let grass_height = |mesh: &Mesh, x: i32, z: i32, step: i32, height: f32| {
                    let shade = |u: i32, v: i32| {
                        let id = ids[(v - z0) as usize][(u - x0) as usize];
                        mesh.vertices[id as usize].tint[0]
                    };
                    let exposure = (shade(x + step, z) + shade(x, z + step)) * 0.5;
                    height * (0.32 + 0.68 * exposure)
                };
                // Use the same canopy field as the grass. Partial cover
                // favours young shoots. Dense stands and open meadows have
                // fewer. Reject trunks across cell boundaries as well.
                let start = m.instances.len() as u32;
                if f.understory > 0. && f.density > 0. {
                    for z in (z0..z0 + SIZE).step_by(2) {
                        for x in (x0..x0 + SIZE).step_by(2) {
                            if f.refined_patch(x, z) {
                                continue;
                            }
                            let cover = (1. - grass_height(&m, x, z, 2, 1.)) / 0.68;
                            if cover < 0.035 {
                                continue;
                            }
                            let r = |k| noise(x, z, f.seed ^ k);
                            let u = x as f32 + 0.21 + 1.58 * r(658);
                            let v = z as f32 + 0.21 + 1.58 * r(659);
                            let patch = (0.59
                                + 0.35 * (u * 0.51 + v * 0.22).sin()
                                + 0.26 * (v * 0.92 - u * 0.39).cos())
                            .clamp(0.08, 1.);
                            let chance =
                                patch * (cover * 3.4).min(1.) * (1. - 0.65 * cover * cover);
                            if f.is_cleared(u, v, 0.9) {
                                continue;
                            }
                            if r(971) >= chance * f.understory || (f.river && bank(u, v) < 7.) {
                                continue;
                            }
                            let ix = x.div_euclid(4);
                            let iz = z.div_euclid(4);
                            if (-1..=1).any(|a| {
                                (-1..=1).any(|b| {
                                    tree(ix + a, iz + b).is_some_and(|[tx, _, tz, h]| {
                                        (tx - u).powi(2) + (tz - v).powi(2)
                                            < (0.037 * h + 0.17).powi(2)
                                    })
                                })
                            }) {
                                continue;
                            }
                            let h = (0.44 + 0.89 * r(973)) * (0.70 + 0.40 * patch);
                            // The integral part marks low woody cover for the
                            // shorter wind and visibility envelopes in WGSL.
                            m.place(
                                Vec3::new(u, f.ground(u, v), v),
                                h,
                                2. + r(978).min(0.99999),
                                0.84 + 0.51 * r(979),
                            );
                        }
                    }
                }
                let thickets = start..m.instances.len() as u32;
                let thicket_bounds = m.instances[start as usize..]
                    .iter()
                    .map(Instance::plant_bounds)
                    .collect();
                let mut scatter = |step: i32, shrub: bool| {
                    let start = m.instances.len() as u32;
                    if f.understory > 0. {
                        for z in (z0..z0 + SIZE).step_by(step as usize) {
                            for x in (x0..x0 + SIZE).step_by(step as usize) {
                                if !shrub && f.refined_patch(x, z) {
                                    continue;
                                }
                                let rand = |s| noise(x, z, f.seed ^ s);
                                // Highland meadows stay open. Bushes gather at the woods.
                                let bushes = if highland {
                                    let wood = cairn_scene::forest::highland::cover(
                                        f.seed, x as f32, z as f32,
                                    );
                                    0.012 + 1.9 * wood * (1. - 0.7 * wood)
                                } else {
                                    0.31
                                };
                                if rand(125) > f.understory * if shrub { bushes } else { 1.6 } {
                                    continue;
                                }
                                let u = x as f32
                                    + if shrub {
                                        rand(650) * step as f32
                                    } else {
                                        step as f32 * 0.5
                                    };
                                let v = z as f32
                                    + if shrub {
                                        rand(361) * step as f32
                                    } else {
                                        step as f32 * 0.5
                                    };
                                if f.is_cleared(u, v, if shrub { 1.3 } else { 0.6 }) {
                                    continue;
                                }
                                if f.river && bank(u, v) < if shrub { 9.3 } else { 3.4 } {
                                    continue;
                                }
                                let h = if shrub {
                                    0.82 + rand(542) * 1.75
                                } else {
                                    let density = (f.understory * 1.6 - rand(125)).clamp(0., 1.);
                                    (0.66 + rand(84) * 0.43) * (0.29 + 0.71 * density)
                                };
                                if shrub {
                                    let spread = 1.28 + 0.48 * rand(359);
                                    m.place(Vec3::new(u, f.ground(u, v), v), h, rand(376), spread);
                                } else {
                                    let mut h = grass_height(&m, x, z, step, h);
                                    if highland {
                                        // Long grass in overlapping tufts of uneven height.
                                        h = (1.3 + 0.75 * rand(85)) * (0.35 + 0.65 * h.min(1.));
                                        let low = h * (0.55 + 0.3 * rand(86));
                                        let seed = rand(377);
                                        // Cover the seams of the two-metre grid.
                                        let (u, v) = (x as f32 + 1., z as f32 + 1.);
                                        let at = |a: f32, b: f32| f.ground(u + a, v + b);
                                        let corners =
                                            [at(0., 0.), at(2., 0.), at(0., 2.), at(2., 2.)];
                                        m.instances
                                            .push(grass_planes(u, v, 2., corners, low, seed));
                                    }
                                    m.instances.push(ground_patch(f, x, z, h, rand(376), false));
                                }
                            }
                        }
                    }
                    start..m.instances.len() as u32
                };
                let shrubs = scatter(4, true);
                let mut herbs = scatter(STEP, false);
                let small_start = herbs.end;
                let mut shore_plants = Vec::new();
                if f.river
                    && f.understory > 0.
                    && (0..96).contains(&x0)
                    && (-160..160).contains(&z0)
                {
                    for z in z0..z0 + SIZE {
                        for x in x0..x0 + SIZE {
                            if !f.refined_patch(x & !1, z & !1) {
                                continue;
                            }
                            let rand = |key| noise(x, z, f.seed ^ key);
                            let density = (f.understory * 1.6 - rand(125)).clamp(0., 1.);
                            if density <= 0. || bank(x as f32 + 0.5, z as f32 + 0.5) < 2.5 {
                                continue;
                            }
                            let h = (0.66 + rand(84) * 0.43) * (0.29 + 0.71 * density);
                            let h = grass_height(&m, x, z, 1, h);
                            if f.shore_patch(x, z) {
                                // Reuse the exact positions of the render vertices.
                                // Pack these smaller instances together for the
                                // same distance and frustum batches as the meadow.
                                let height = |u: i32, v: i32| {
                                    let i = ((z - z0) * SUB + v) as usize * SIDE
                                        + ((x - x0) * SUB + u) as usize;
                                    m.vertices[shore_ids[i] as usize].position[1]
                                };
                                for j in 0..SUB {
                                    for i in 0..SUB {
                                        let corners = [
                                            height(i, j),
                                            height(i + 1, j),
                                            height(i, j + 1),
                                            height(i + 1, j + 1),
                                        ];
                                        if corners
                                            .iter()
                                            .all(|&y| y <= cairn_scene::forest::RIVER_LEVEL + 0.015)
                                        {
                                            continue;
                                        }
                                        let (qx, qz) = (x * SUB + i, z * SUB + j);
                                        let pitch = 1. / SUB as f32;
                                        if rocks.iter().any(|r| {
                                            r.blocks(
                                                (qx as f32 + 0.5) * pitch,
                                                (qz as f32 + 0.5) * pitch,
                                            )
                                        }) {
                                            continue;
                                        }
                                        let seed = noise(qx, qz, f.seed ^ 0x3e76);
                                        shore_plants.push(grass_planes(
                                            qx as f32 * pitch,
                                            qz as f32 * pitch,
                                            pitch,
                                            corners,
                                            h * bank_vigour(qx, qz, seed)
                                                * (1.36
                                                    - 0.95
                                                        * f.bank_gravel(
                                                            (qx as f32 + 0.5) * pitch,
                                                            (qz as f32 + 0.5) * pitch,
                                                        )),
                                            -5. - seed,
                                        ));
                                    }
                                }
                                continue;
                            }
                            let patch = ground_patch(f, x, z, h, rand(376), true);
                            if patch.base[1]
                                + patch.variation[0].abs()
                                + patch.variation[1].abs()
                                + patch.variation[3].abs()
                                > cairn_scene::forest::RIVER_LEVEL
                            {
                                m.instances.push(patch);
                            }
                        }
                    }
                }
                let shore_start = m.instances.len() as u32;
                m.instances.extend(shore_plants);
                herbs.end = m.instances.len() as u32;
                let shrub_bounds = m.instances[shrubs.start as usize..shrubs.end as usize]
                    .iter()
                    .map(Instance::plant_bounds)
                    .collect();
                let herb_bounds = m.instances[herbs.start as usize..]
                    .iter()
                    .map(patch_bounds)
                    .collect();
                let ferns = m.ferns(
                    f,
                    x0,
                    z0,
                    |mesh, x, z| (1. - grass_height(mesh, x, z, 2, 1.)) / 0.68,
                    tree,
                );
                let fern_bounds = m.instances[ferns.start as usize..]
                    .iter()
                    .map(|t| {
                        let [x, y, z, h] = t.base;
                        glam::vec4(x, y, z, 1.55 * h + 0.12)
                    })
                    .collect();
                let brambles = m.brambles(
                    f,
                    x0,
                    z0,
                    |mesh, x, z| (1. - grass_height(mesh, x, z, 2, 1.)) / 0.68,
                    tree,
                );
                let bramble_bounds = m.instances[brambles.start as usize..]
                    .iter()
                    .map(|t| {
                        let [x, y, z, h] = t.base;
                        glam::vec4(x, y, z, 2.0 * h + 0.12)
                    })
                    .collect();
                let sedges = m.bank_plants(f, x0, z0, &rocks);
                let sedge_bounds = m.instances[sedges.start as usize..]
                    .iter()
                    .map(|t| {
                        let [x, y, z, h] = t.base;
                        glam::vec4(x, y + 0.45 * h, z, 1.3 * h + 0.55)
                    })
                    .collect();
                m.cells.push(Cell {
                    ferns,
                    fern_bounds,
                    brambles,
                    bramble_bounds,
                    sedges,
                    sedge_bounds,
                    min: Vec3::new(center.x - half, low - 2., center.y - half),
                    max: Vec3::new(center.x + half, high + 5., center.y + half),
                    land,
                    land_min: land_min - Vec3::splat(0.01),
                    land_max: land_max + Vec3::splat(0.01),
                    trees,
                    tree_ends,
                    tree_bounds,
                    tree_pose,
                    herbs,
                    small_start,
                    shore_start,
                    herb_bounds,
                    shrubs,
                    shrub_bounds,
                    thickets,
                    thicket_bounds,
                });
            }
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stitched_terrain_matches_collision_and_has_no_unpaired_interior_edges() {
        let f = ForestSettings {
            density: 0.,
            understory: 0.,
            ..Default::default()
        };
        let mesh = Mesh::build(f);
        let mut edges = std::collections::BTreeMap::new();
        let mut area = 0.;
        let mut fine = 0;
        let mut shore = 0;
        for cell in &mesh.cells {
            // Opaque pipelines skip all vegetation and cutout operations.
            assert!(cell.land.start >= mesh.shore_grass[4].end);
            let triangles = &mesh.indices[cell.land.start as usize..cell.land.end as usize];
            for &id in triangles {
                assert!(mesh.vertices[id as usize].uv_kind[2] < -1.5);
                let p = Vec3::from(mesh.vertices[id as usize].position);
                assert!(p.cmpge(cell.land_min).all() && p.cmple(cell.land_max).all());
            }
            for tri in triangles.as_chunks::<3>().0 {
                if mesh.vertices[tri[0] as usize].uv_kind[2] != -2. {
                    continue;
                }
                let [a, b, c] =
                    [0, 1, 2].map(|i| Vec3::from(mesh.vertices[tri[i] as usize].position));
                let twice = (b - a).cross(c - a).y;
                assert!(twice > 0.);
                area += 0.5 * twice;
                if a.x < 24. || a.x > 80. || a.z.abs() > 166. {
                    continue;
                }
                if twice == 1. {
                    fine += 1;
                } else if twice == 1. / (SUB * SUB) as f32 {
                    shore += 1;
                }
                let p = (a + b + c) / 3.;
                assert!((f.ground(p.x, p.z) - p.y).abs() < 0.00006, "{p:?}");
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    if !(26.0..78.).contains(&u.x)
                        || !(26.0..78.).contains(&v.x)
                        || u.z.abs() > 164.
                        || v.z.abs() > 164.
                    {
                        continue;
                    }
                    let mut key = [
                        u.to_array().map(f32::to_bits),
                        v.to_array().map(f32::to_bits),
                    ];
                    key.sort_unstable();
                    *edges.entry(key).or_insert(0) += 1;
                }
            }
        }
        assert!(fine > 5000);
        assert!((25_000..70_400).contains(&shore), "{shore} shore triangles");
        println!("{fine} metre triangles, {shore} quarter-metre triangles");
        assert_eq!(area, (2 * HALF_SIZE).pow(2) as f32);
        assert!(edges.values().all(|&n| n == 2));
    }

    #[test]
    fn wet_margin_grass_stays_on_the_rendered_triangles() {
        let f = ForestSettings {
            relief: 0.65,
            ..Default::default()
        };
        let m = Mesh::build(f);
        let mut roots = 0;
        for cell in &m.cells {
            assert!(
                cell.herbs.start <= cell.small_start
                    && cell.small_start <= cell.shore_start
                    && cell.shore_start <= cell.herbs.end
            );
            for id in cell.shore_start..cell.herbs.end {
                let t = m.instances[id as usize];
                let [x, y, z, _] = t.base;
                let [sx, sz, seed, k] = t.variation;
                assert!((-6. ..=-5.).contains(&seed));
                for (u, v) in [
                    (-0.125, -0.125),
                    (0.115, 0.07),
                    (0.12, -0.12),
                    (-0.042, 0.007),
                ] {
                    let p = y + u * sx + v * sz + (u + v).max(0.) * k;
                    assert!(
                        (f.ground(x + u, z + v) - p).abs() < 0.00005,
                        "incorrect plane at {x},{z}"
                    );
                }
                roots += 1;
            }
        }
        println!("{roots} occupied quarter-metre patches");
        assert!((6000..24_000).contains(&roots));
        for (tier, range) in m.shore_grass.iter().enumerate() {
            assert_eq!(range.start, m.shore_grass[0].start);
            assert!(tier == 0 || m.shore_grass[tier - 1].end < range.end);
            for &id in &m.indices[range.start as usize..range.end as usize] {
                assert!(matches!(
                    m.vertices[id as usize].uv_kind[2],
                    35. | -0.25 | 17. | 11.5
                ));
            }
        }
        assert!(m.shore_grass[4].len() * 16 <= (m.small_litter.end - m.small_grass.start) as usize);
    }

    #[test]
    fn stones_are_closed_with_outward_normals_and_no_collapsed_faces() {
        let mut mesh = Mesh::default();
        let f = ForestSettings::default();
        mesh.stones(f, 32, 0, &Shingle::generate(f));
        let mut edges = std::collections::BTreeMap::new();
        assert!(!mesh.indices.is_empty());
        let count = mesh.vertices.iter().filter(|v| v.uv_kind[0] == -1.).count();
        assert!(mesh.vertices.len() > 23 * count && mesh.vertices.len() < 58 * count);
        assert_eq!(mesh.indices.len() / 3, 2 * mesh.vertices.len() - 4 * count);
        for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
            let [p, q, r] = [a, b, c].map(|i| Vec3::from(mesh.vertices[i as usize].position));
            let outward = (q - p).cross(r - p);
            let normal = [a, b, c]
                .map(|i| Vec3::from(mesh.vertices[i as usize].normal))
                .into_iter()
                .sum::<Vec3>();
            assert!(outward.dot(normal) > 0.);
            for (i, j) in [(a, b), (b, c), (c, a)] {
                assert!(edges.insert((i, j), ()).is_none());
            }
        }
        assert!(edges.keys().all(|&(i, j)| edges.contains_key(&(j, i))));
    }

    #[test]
    fn seed_heads_and_stems_share_one_closed_surface_per_stalk() {
        let mut mesh = Mesh::default();
        mesh.sedge_template();
        for id in [0., 1.] {
            let mut edges = std::collections::BTreeSet::new();
            let mut points = std::collections::BTreeSet::new();
            for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
                let [v, w, u] = [a, b, c].map(|i| mesh.vertices[i as usize]);
                if v.uv_kind[2] != -0.75 || v.tint[1] != id {
                    continue;
                }
                for p in [v, w, u] {
                    assert_eq!((p.uv_kind[2], p.tint[1]), (-0.75, id));
                }
                let [p, q, r] = [v, w, u].map(|e| Vec3::from(e.position));
                assert!((q - p).cross(r - p).length_squared() > 1e-14);
                if v.uv_kind[1] < 0.23 {
                    let [s, t, h] = [v, w, u].map(|e| Vec3::from(e.uv_kind).truncate());
                    assert!((t - s).perp_dot(h - s).abs() > 0.0001);
                }
                for (i, j) in [(a, b), (b, c), (c, a)] {
                    points.insert(i);
                    assert!(edges.insert((i, j)));
                }
            }
            assert!(edges.iter().all(|&(i, j)| edges.contains(&(j, i))));
            // Euler characteristic of one capped tube, including its head.
            assert_eq!(points.len() + edges.len() / 3, edges.len() / 2 + 2);
            assert_eq!(points.len(), 32);
        }
    }

    #[test]
    fn sedges_track_shore_height_density_and_detail_limits() {
        let f = ForestSettings::default();
        let mut mesh = Mesh::default();
        mesh.templates();
        assert_eq!(mesh.sedge.start, mesh.sedge_mid.start);
        assert_eq!(mesh.sedge_mid.len(), (120 + 13 * 5) * 3);
        assert_eq!(mesh.sedge.len() - mesh.sedge_mid.len(), 23 * 11 * 3);
        for disabled in [
            ForestSettings { river: false, ..f },
            ForestSettings {
                understory: 0.,
                ..f
            },
        ] {
            assert!(mesh.bank_plants(disabled, 32, 0, &[]).is_empty());
        }
        let rocks = mesh.stones(f, 32, 0, &Shingle::generate(f));
        let all = mesh.bank_plants(f, 32, 0, &[]);
        let dense = mesh.bank_plants(f, 32, 0, &rocks);
        assert!(all.len() > dense.len());
        let sparse = mesh.bank_plants(
            ForestSettings {
                understory: 0.21,
                ..f
            },
            32,
            0,
            &rocks,
        );
        assert!(dense.len() > 40 && !sparse.is_empty() && sparse.len() < dense.len());
        let points = &mesh.instances[dense.start as usize..dense.end as usize];
        for t in points {
            let [x, y, z, h] = t.base;
            assert!(rocks.iter().all(|r| !r.blocks(x, z)));
            assert_eq!(y, f.ground(x, z));
            assert!((-0.15..0.74).contains(&(y - cairn_scene::forest::RIVER_LEVEL)));
            assert!((0.05..1.).contains(&h));
        }
        for i in sparse {
            let t = mesh.instances[i as usize];
            assert!(
                points
                    .iter()
                    .any(|other| other.base == t.base && other.variation == t.variation)
            );
        }
    }

    #[test]
    fn grass_uses_both_terrain_triangles_at_the_bank_and_on_slopes() {
        let settings = ForestSettings {
            relief: 1.6,
            ..Default::default()
        };
        let mut scales = [0; 3];
        for (x, z) in [(48, 0), (52, 0), (55, 0), (60, 14), (-62, -88), (174, 104)] {
            let refined = settings.refined_patch(x & !1, z & !1);
            let probe = |patch: Instance, half: f32| {
                let [sx, sz, _, change] = patch.variation;
                for dx in [-1., -0.8, -0.25, 0., 0.25, 0.9, 1.] {
                    for dz in [-1., -0.9, -0.25, 0., 0.25, 0.8, 1.] {
                        let (dx, dz) = (dx * half, dz * half);
                        let y = patch.base[1] + dx * sx + dz * sz + (dx + dz).max(0.) * change;
                        let ground = settings.ground(patch.base[0] + dx, patch.base[2] + dz);
                        assert!(
                            (y - ground).abs() < 0.00005,
                            "{x} {z} {dx} {dz} {y} {ground}"
                        );
                    }
                }
            };
            // A seed or a new shore profile can move the wet edge across
            // any fixed probe. Check every sub-tile of a split metre with
            // the same two-plane encoding used by Mesh::build.
            if settings.shore_patch(x, z) {
                let pitch = 1. / SUB as f32;
                for u in x * SUB..(x + 1) * SUB {
                    for v in z * SUB..(z + 1) * SUB {
                        let heights = [(u, v), (u + 1, v), (u, v + 1), (u + 1, v + 1)]
                            .map(|(i, j)| settings.shore_vertex(i, j));
                        probe(
                            grass_planes(
                                u as f32 * pitch,
                                v as f32 * pitch,
                                pitch,
                                heights,
                                0.87,
                                -5.45,
                            ),
                            pitch * 0.5,
                        );
                        scales[0] += 1;
                    }
                }
            } else {
                probe(
                    ground_patch(settings, x, z, 0.87, 0.45, refined),
                    if refined { 0.5 } else { 1. },
                );
                scales[if refined { 1 } else { 2 }] += 1;
            }
        }
        assert!(scales.iter().all(|&count| count > 0), "{scales:?}");
    }

    #[test]
    fn neighbouring_trees_steer_crowns_across_cell_boundaries() {
        let root = [31., 2., 0., 12.];
        let field = |other_y: f32, mirror: bool| {
            crown_space(7, 0, root, |i, j| match (i, j) {
                (7, 0) => Some(root),
                (8, 0) => Some([34., other_y, 0., 12.]),
                (6, 0) if mirror => Some([28., other_y, 0., 12.]),
                (7, 2) => Some([31., 2., 8., 12.]),
                _ => None,
            })
        };
        let (open, closure) = field(2., false);
        assert!(open.x < -0.5 && open.y == 0.);
        assert!(closure > 0. && closure < 0.5);
        let (both, crowded) = field(2., true);
        assert_eq!(both, glam::Vec2::ZERO);
        assert_eq!(crowded, 2. * closure);
        assert_eq!(field(-12., false), (glam::Vec2::ZERO, 0.));
        for i in 0..1024 {
            let dir = glam::Vec2::from_angle(TAU * i as f32 / 1024.);
            let tree = Instance {
                base: root,
                variation: [encode_opening(dir), closure, 1., 1.],
            };
            assert!(dir.distance(tree.opening()) < 0.0007);
            assert!(tree.opening().abs().max_element() <= 1.);
        }
    }

    #[test]
    fn tree_batches_match_species_roots_and_drawn_templates() {
        let mesh = Mesh::build(ForestSettings {
            understory: 0.,
            ..Default::default()
        });
        let mut totals = [0; FAMILIES];
        let mut riverbanks = [(0u32, 0f32); 2];
        for cell in &mesh.cells {
            assert!(cell.tree_ends.is_sorted());
            assert!(cell.tree_ends[0] >= cell.trees.start);
            assert_eq!(cell.tree_ends[FAMILIES - 1], cell.trees.end);
            assert!(
                cell.batches(cell.trees.clone())
                    .into_iter()
                    .flatten()
                    .eq(cell.trees.clone())
            );
            assert_eq!(cell.tree_bounds.len(), cell.trees.len());
            for (id, bound) in cell.trees.clone().zip(&cell.tree_bounds) {
                let t = mesh.instances[id as usize];
                let family = cell.tree_ends.partition_point(|end| *end <= id);
                assert_eq!(family, t.family());
                assert!(t.base[3] > 2.6 && t.variation[3] > 0.);
                assert_eq!(bound.root, glam::vec2(t.base[0], t.base[2]));
                let [x, _, z, _] = t.base;
                let axis = cairn_scene::forest::river_center(z) - x;
                if z.abs() < 140. && axis.abs() < 10. {
                    let (count, projection) = &mut riverbanks[usize::from(axis > 0.)];
                    *count += 1;
                    *projection += t.opening().x * axis.signum();
                }
                let radius = glam::Vec2::splat(bound.radius);
                assert!(
                    (bound.root - radius)
                        .cmpge(glam::vec2(cell.min.x, cell.min.z) - 0.0001)
                        .all()
                );
                assert!(
                    (bound.root + radius)
                        .cmple(glam::vec2(cell.max.x, cell.max.z) + 0.0001)
                        .all()
                );
                totals[family] += 1;
            }
        }
        assert!(totals.into_iter().all(|n| n > 1000));
        for (count, projection) in riverbanks {
            let mean = projection / count as f32;
            println!("River margin: {count} roots, mean opening toward the water {mean:.3}");
            assert!(count >= 10 && mean > 0.1);
        }
        let camera = cairn_scene::FlyCamera::default();
        for auxiliary in [false, true] {
            let mut reference = 0;
            let mut counts = [0; 3];
            let mut fades = [0; 2];
            let mut submitted = vec![0_u8; mesh.instances.len()];
            let mut shoots = vec![false; mesh.instances.len()];
            let stats = plan(
                &mesh,
                camera.position,
                camera.view_projection_matrix(1.78),
                430.,
                auxiliary,
                0.,
                |idx, inst| {
                    for id in inst {
                        if id == 0 {
                            reference += idx.len() / 3;
                            continue;
                        }
                        let instance = mesh.instances[id as usize];
                        let tree = &mesh.families[instance.family()];
                        let near = if auxiliary {
                            &tree.near
                        } else {
                            tree.ordered
                                .iter()
                                .find(|r| **r == idx)
                                .unwrap_or(&tree.near)
                        };
                        let family = [near, &tree.mid, &tree.sprigs];
                        if idx.start == tree.sprigs.start {
                            assert!(!auxiliary && !shoots[id as usize]);
                            assert!(
                                idx.end == tree.collar_end
                                    || tree.bands.iter().any(|b| b.end == idx.end)
                            );
                            shoots[id as usize] = true;
                            reference += tree.sprigs.len() / 3;
                        } else {
                            let tier = [family[0], family[1], &mesh.far]
                                .into_iter()
                                .position(|i| i == &idx)
                                .unwrap();
                            let mask = &mut submitted[id as usize];
                            assert_eq!(*mask & (1 << tier), 0);
                            *mask |= 1 << tier;
                            if !auxiliary {
                                let distance = (instance.base[0] - camera.position.x)
                                    .hypot(instance.base[2] - camera.position.z);
                                let expected = usize::from(distance >= TREE_FADE[0].1)
                                    + usize::from(distance >= TREE_FADE[1].1);
                                if tier != expected {
                                    assert_eq!(tier, expected + 1);
                                    assert!(distance >= TREE_FADE[expected].0);
                                    fades[expected] += 1;
                                    continue;
                                }
                            }
                            counts[tier] += 1;
                            reference += family[0].len() / 3;
                        }
                    }
                },
            );
            assert_eq!(reference as u64, stats.full_detail_triangles);
            assert_eq!(counts.iter().sum::<u32>(), stats.visible_trees);
            assert!(counts.into_iter().all(|n| n > 0));
            let mut expected = [0; 2];
            for ((mask, t), detail) in submitted.into_iter().zip(&mesh.instances).zip(shoots) {
                if mask == 0 {
                    assert!(!detail);
                    continue;
                }
                let d = (t.base[0] - camera.position.x).hypot(t.base[2] - camera.position.z);
                assert_eq!(detail, !auxiliary && d < SHOOT_FADE.1);
                if !auxiliary && (TREE_FADE[0].0..TREE_FADE[0].1).contains(&d) {
                    assert_eq!(mask, 0b011);
                    expected[0] += 1;
                } else if !auxiliary && (TREE_FADE[1].0..TREE_FADE[1].1).contains(&d) {
                    assert_eq!(mask, 0b110);
                    expected[1] += 1;
                } else {
                    assert_eq!(mask.count_ones(), 1);
                }
            }
            assert_eq!(fades, expected);
            assert!(auxiliary || fades.into_iter().all(|n| n > 0));
        }
    }

    #[test]
    fn frustum_bounds_cover_templates_with_wind_and_lean() {
        let mut mesh = Mesh::default();
        mesh.templates();
        let shrubs = (vec![mesh.shrub, mesh.shoots], 1.76_f32, 2.57_f32, 0);
        let trees = mesh.families.into_iter().enumerate().map(|(family, t)| {
            (
                vec![t.near, t.mid, t.sprigs],
                [1.21, 1.03, 1.24][family],
                17.4,
                family,
            )
        });
        let thickets = (vec![mesh.thicket, mesh.canes], 1.35, 1.47, 2);
        for (ranges, width, h, family) in [shrubs, thickets].into_iter().chain(trees) {
            let item = Instance {
                base: [0., 0., 0., h],
                variation: [0., 1., family as f32, width],
            };
            let mut radius = 0_f32;
            for r in ranges {
                for &index in &mesh.indices[r.start as usize..r.end as usize] {
                    let [x, y, z] = mesh.vertices[index as usize].position;
                    let top = y.max(0.);
                    let radial = x.hypot(z);
                    let crown = h > 2.6;
                    let shift = if crown {
                        h * (0.117 * top * top
                            + (0.27 * radial).min(0.07)
                            + 0.021 * top * 2_f32.sqrt())
                    } else {
                        0.
                    };
                    let bend = if crown {
                        1.5 * h * (0.03 * bend_profile(top) + 0.0075) + 0.04
                    } else {
                        0.33 * top.min(1.) * top + 0.04
                    };
                    let width_scale = if crown { 1.08 } else { 1. };
                    let reach = radial * width.abs() * width_scale * h + shift + bend;
                    let u = if y < 0.36 {
                        ((y - 0.06) / 0.30).max(0.)
                    } else {
                        ((0.93 - y) / 0.57).max(0.)
                    };
                    let arch = if crown { u * u * (3. - 2. * u) } else { 0. };
                    let rake = if crown {
                        (radial * 0.26).min(0.082)
                    } else {
                        0.
                    };
                    let high = y + arch * 0.118 + rake;
                    let low = y - arch * 0.103 - rake;
                    assert!(
                        if crown {
                            high <= 1.4 && low >= -0.18
                        } else {
                            reach <= 8. && high * h <= 5. && low * h >= -2.
                        },
                        "Cell {family}: {reach}, {low}..{high}"
                    );
                    radius =
                        radius.max(reach.hypot((high - 0.55).abs().max((low - 0.55).abs()) * h));
                }
            }
            // A plane just touching the maximum excursion must keep this instance.
            let mut plane = Mat4::IDENTITY;
            plane.w_axis.x = 1. + radius;
            plane.w_axis.y = -0.55 * h;
            assert!(
                item.plant_bounds()
                    .visible(&CullingFrustum::from_view_proj(plane)),
                "{width}, {radius}"
            );
            plane.w_axis.x += 50.;
            assert!(
                !item
                    .plant_bounds()
                    .visible(&CullingFrustum::from_view_proj(plane))
            );
        }
    }

    #[test]
    fn roots_and_broken_limbs_have_shared_rings_and_buried_ends() {
        for family in [BROAD, SILVER, ASPEN] {
            let mut mesh = Mesh::default();
            mesh.lower_wood(family);
            assert_eq!(mesh.indices.len() / 3, 5 * 80 + 3 * 56);
            for tri in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| mesh.vertices[i as usize]);
                let [p, q, r] = [a, b, c].map(|v| Vec3::from(v.position));
                let face = (q - p).cross(r - p);
                assert!(face.length_squared() > 1e-18);
                assert_eq!(a.tint[1], b.tint[1]);
                assert_eq!(a.tint[1], c.tint[1]);
                assert!(a.tint[1] <= -1.);
            }
            let mut remaining = mesh.vertices.as_slice();
            for i in 0..8 {
                let root = i < 5;
                let rings = if root { 6 } else { 4 };
                let (body, next) = remaining.split_at(rings * 9);
                remaining = next;
                let kind = if root { -1.1875 } else { -1.3125 };
                for ring in body.as_chunks::<9>().0 {
                    assert_eq!(ring[0].position, ring[8].position);
                    assert_eq!(ring[0].normal, ring[8].normal);
                    assert_eq!((ring[0].uv_kind[0], ring[8].uv_kind[0]), (0., 1.));
                    assert!(
                        ring.iter()
                            .all(|v| v.uv_kind[2] == kind && v.tint[1] == body[0].tint[1])
                    );
                }
                let end = &body[body.len() - 9..];
                if root {
                    assert!(body[..9].iter().all(|v| v.position[1] > 0.));
                    assert!(
                        end.iter()
                            .all(|v| v.position[1] < -0.02 && v.tint[2] > 0.032)
                    );
                } else {
                    let (cap, next) = remaining.split_at(10);
                    remaining = next;
                    assert_eq!(cap[0].tint[2], 1.);
                    for (edge, rim) in cap[1..].iter().zip(end) {
                        assert_eq!(edge.position, rim.position);
                        assert_eq!(edge.tint[1], rim.tint[1]);
                        assert_eq!(edge.tint[2], 2.);
                    }
                }
            }
            assert!(remaining.is_empty());
        }
    }

    #[test]
    fn near_tree_shader_prefix_only_contains_bark_and_leaves() {
        let mut mesh = Mesh::default();
        mesh.templates();
        assert!(mesh.sedge.start > 0);
        for &id in &mesh.indices[..mesh.sedge.start as usize] {
            let kind = mesh.vertices[id as usize].uv_kind[2];
            assert!(
                (-1.375..=-1.0).contains(&kind)
                    || matches!(kind, 0. | 7. | 11. | 18. | 18.5 | 19. | 19.5 | 27.),
                "unexpected material {kind} in near_tree_fs"
            );
        }
    }

    #[test]
    fn outlines_reuse_the_corners_of_the_full_stand() {
        let mut mesh = Mesh::default();
        mesh.templates();
        let indices = &mesh.indices[mesh.outline.start as usize..mesh.outline.end as usize];
        let full = &mesh.indices[mesh.far.start as usize..mesh.far.end as usize];
        assert_eq!(indices.len(), 6);
        assert_eq!(full.len(), 36);
        for (&idx, [u, v]) in
            indices
                .iter()
                .zip([[0., 1.], [0., 0.], [1., 1.], [1., 1.], [0., 0.], [1., 0.]])
        {
            assert!(full.contains(&idx));
            assert_eq!(mesh.vertices[idx as usize].uv_kind, [u, v, 1.]);
        }
    }

    #[test]
    fn horizon_preserves_each_far_root_once_after_upload() {
        let mut mesh = Mesh::build(ForestSettings {
            density: 0.83,
            relief: 0.65,
            river: false,
            understory: 0.,
            horizon: true,
            ..Default::default()
        });
        let mut submitted = vec![0u8; mesh.instances.len()];
        mesh.release_upload_data();
        for (x, z, angle) in [(0., 0., -1.6), (77., 112., -2.2), (-311., 319., -0.8)] {
            let camera = cairn_scene::FlyCamera {
                position: Vec3::new(x, 32., z),
                yaw: angle,
                pitch: -0.07,
                ..Default::default()
            };
            let vp = camera.view_projection_matrix(1.78);
            let frustum = CullingFrustum::from_view_proj(vp);
            for (distance, auxiliary) in [
                (48., false),
                (92., false),
                (180., true),
                (430., false),
                (500., true),
            ] {
                let range = TreeRange {
                    zoom: TreeRange::zoom(&camera),
                    distance,
                    horizon: true,
                    performance: false,
                };
                let (start, end) = range.transition();
                assert!(start >= TREE_FADE[0].1 && start < end && end <= distance);
                assert!(range.flat() * 0.72 >= end);
                submitted.fill(0);
                let stats = plan_view(
                    &mesh,
                    camera.position,
                    vp,
                    range,
                    auxiliary,
                    0.,
                    |idx, r| {
                        if idx == mesh.outline || idx == mesh.far {
                            for i in r {
                                let mark = &mut submitted[i as usize];
                                assert_eq!(*mark, 0);
                                *mark = if idx == mesh.outline { 2 } else { 1 };
                            }
                        }
                    },
                );
                let mut outlines = 0;
                let mut beyond = 0;
                for cell in &mesh.cells {
                    let inside = frustum.intersects_aabb(cell.min, cell.max);
                    for (id, bound) in cell.trees.clone().zip(&cell.tree_bounds) {
                        let d = bound.root.distance(glam::vec2(x, z));
                        let mark = submitted[id as usize];
                        if !inside {
                            assert_eq!(mark, 0);
                            continue;
                        }
                        if d >= end {
                            assert_ne!(mark, 0, "missing root {id} at {d} m");
                            beyond += usize::from(d > distance);
                        }
                        if mark == 2 {
                            outlines += 1;
                            assert!(d >= range.flat());
                        }
                        if !auxiliary && d >= start && d < end && bound.visible(&frustum) {
                            assert_eq!(mark, 1);
                        }
                    }
                }
                assert!(beyond > 0 && outlines > 0);
                assert_eq!(outlines, stats.outline_trees);
            }
        }
    }

    #[test]
    fn grass_shader_range_contains_only_ground_cover() {
        let mut mesh = Mesh::default();
        mesh.templates();
        assert!(mesh.sedge.end <= mesh.grass.start);
        assert_eq!(mesh.far.end, mesh.fern.start);
        assert_eq!(mesh.fern.end, mesh.fern_fine.start);
        assert_eq!(mesh.fern_fine.end, mesh.bramble.start);
        assert_eq!(mesh.bramble.end, mesh.bramble_fine.start);
        assert_eq!(mesh.bramble_fine.end, mesh.grass.start);
        assert_eq!(mesh.shore_grass[4].end as usize, mesh.indices.len());
        for &id in &mesh.indices[mesh.fern.start as usize..] {
            let v = &mesh.vertices[id as usize];
            let kind = v.uv_kind[2];
            assert!(
                matches!(
                    kind,
                    -0.125
                        | -0.25
                        | -0.4375
                        | -0.375
                        | -0.34375
                        | -0.3125
                        | 11.25
                        | 3.
                        | 10.
                        | 11.5
                        | 14.
                        | 17.
                        | 24.
                        | 25.
                        | 29.
                        | 30.
                        | 35.
                ),
                "unexpected material {kind} in sun_grass_fs"
            );
            assert!(v.tint[1] > -1., "woody fade tag on a herb vertex");
        }
    }

    #[test]
    fn distant_grass_folds_share_the_ridge_and_keep_each_foot_fixed() {
        let mut mesh = Mesh::default();
        mesh.templates();
        assert_eq!(mesh.swath.len(), 4 * 12);
        assert_eq!(mesh.swath.start, mesh.grass.start + 4 * 12);
        for (r, rows) in [(&mesh.grass, 8), (&mesh.small_grass, 2)] {
            let first = r.end as usize - rows * 12;
            let mut variants = std::collections::BTreeSet::new();
            for strip in mesh.indices[first..r.end as usize].as_chunks::<12>().0 {
                let id = strip[0] as usize;
                let v = &mesh.vertices[id..id + 6];
                let k = v[0].uv_kind[2];
                assert!(matches!(k, 24. | 25.));
                let [x, z, tag] = v[0].tint;
                assert_eq!(
                    tag >= 1.,
                    mesh.indices[mesh.swath.start as usize..mesh.swath.end as usize]
                        .contains(&strip[0])
                );
                let axis = Vec3::new(x, 0., z);
                let side = axis.cross(Vec3::Y) * 0.58;
                // Diameter bounds the projection on either axis for any
                // rotation. Both wings must fit the smaller river tiles.
                assert!(axis.length() * 2. < 1.);
                assert!((axis + side).length() < 1.);
                variants.insert((k as i32, (2. * v[1].uv_kind[1]) as i32));
                for (j, pair) in v.as_chunks::<2>().0.iter().enumerate() {
                    let [a, b] = [pair[0], pair[1]];
                    let offset = [side - axis, Vec3::ZERO, side + axis][j];
                    let foot = Vec3::from(a.position).with_y(0.);
                    assert!(foot.distance(offset) < 1e-6);
                    assert_eq!(a.tint, b.tint);
                    assert_eq!(a.tint, v[0].tint);
                    assert_eq!(a.position[0], b.position[0]);
                    assert_eq!(a.position[2], b.position[2]);
                    assert!(a.position[1] < 0. && b.position[1] > 0.);
                    assert_eq!(a.uv_kind[0], 0.5 * j as f32);
                    assert_eq!(a.uv_kind[1] - b.uv_kind[1], 0.5);
                }
                for shared in [strip[0] + 2, strip[0] + 3] {
                    assert!(strip[..6].contains(&shared) && strip[6..].contains(&shared));
                }
            }
            assert_eq!(variants.len(), rows.min(4));
        }
    }

    #[test]
    fn seed_heads_stay_rooted_to_the_close_blade_groups() {
        let mut m = Mesh::default();
        m.templates();
        for (outer, mid, blades, step) in [
            (&m.grass, &m.herb, &m.blades, 1),
            (&m.small_grass, &m.small_herb, &m.small_blades, 4),
        ] {
            let bands = |range: &Range<u32>, n| {
                m.indices[range.start as usize..][..n]
                    .as_chunks::<12>()
                    .0
                    .iter()
            };
            let mut variants = std::collections::BTreeSet::new();
            for (i, panel) in bands(outer, 4 * 12 / step)
                .chain(bands(mid, 20 * 12 / step))
                .enumerate()
            {
                let blade = m.vertices[m.indices[blades.start as usize + i * 39 * 3] as usize];
                let first = panel[0] as usize;
                let vertices = &m.vertices[first..first + 6];
                let [u, v, age] = vertices[0].tint;
                assert!((u * 2. - 1. - blade.uv_kind[0]).abs() < 1e-6);
                assert!((v * 2. - 1. - blade.tint[1]).abs() < 1e-6);
                assert_eq!(age >= 1., i * step < 4);
                for id in [panel[0] + 2, panel[0] + 3] {
                    assert!(panel[..6].contains(&id) && panel[6..].contains(&id));
                }
                let [left, _, layer] = vertices[0].uv_kind;
                assert!(matches!(layer, 29. | 30.));
                variants.insert((layer as u32, (left * 2.) as u32));
                for pair in vertices.as_chunks::<2>().0 {
                    assert!(
                        pair.iter()
                            .all(|p| p.tint == vertices[0].tint && p.uv_kind[2] == layer)
                    );
                    assert_eq!((pair[0].uv_kind[0], pair[1].uv_kind[0]), (left, left + 0.5));
                }
            }
            assert_eq!(variants.len(), 4);
        }
    }

    #[test]
    fn shore_folds_share_the_first_blade_root_without_extra_draws() {
        let mut m = Mesh::default();
        m.templates();
        let outer = m.shore_grass[0].clone();
        let inner = outer.end..m.shore_grass[1].end;
        let near = m.vertices[m.indices[inner.end as usize] as usize];
        assert_eq!(near.uv_kind[2], -0.25);
        for (i, range) in [outer, inner].into_iter().enumerate() {
            let ids = &m.indices[range.start as usize..range.end as usize];
            assert_eq!(ids.len(), 12);
            let first = ids[0];
            for index in [first + 2, first + 3] {
                assert!(ids[..6].contains(&index) && ids[6..].contains(&index));
            }
            for &id in ids {
                let v = m.vertices[id as usize];
                assert_eq!(v.uv_kind[2], 35.);
                assert_eq!(v.tint[2], i as f32);
                assert!((2. * v.tint[0] - 1. - near.uv_kind[0]).abs() < 1e-6);
                assert!((2. * v.tint[1] - 1. - near.tint[1]).abs() < 1e-6);
            }
        }
        for q in -512..512 {
            let h = bank_vigour(q, -q, noise(q, 12, 321));
            assert!((0.37..1.52).contains(&h));
        }
    }

    #[test]
    fn meadow_lod_preserves_each_blade_and_all_non_blade_geometry() {
        let mut m = Mesh::default();
        m.templates();
        let inspect = |range: Range<u32>| {
            let mut endpoints = std::collections::BTreeSet::new();
            let mut other = Vec::new();
            let mut count = 0;
            for tri in m.indices[range.start as usize..range.end as usize]
                .as_chunks::<3>()
                .0
            {
                let a = m.vertices[tri[0] as usize];
                if a.uv_kind[2] != -0.25 {
                    other.extend_from_slice(tri);
                    continue;
                }
                count += 1;
                for &index in tri {
                    let v = m.vertices[index as usize];
                    assert_eq!(a.tint[1..], v.tint[1..]);
                    assert_eq!(a.uv_kind[0], v.uv_kind[0]);
                    if v.uv_kind[1] == 1. || v.uv_kind[1] == 0. {
                        endpoints.insert(index);
                    }
                }
            }
            (endpoints, other, count)
        };
        for (i, end) in [m.thin_end, m.blades.end].into_iter().enumerate() {
            let groups = 48 * (i + 1);
            let (ends, other, count) = inspect(m.grass.start..end);
            assert_eq!(count, groups * 39);
            assert_eq!(ends.len(), groups * 5 * 3);
            assert_eq!(inspect(m.meadow_lod[i].clone()), (ends, other, groups * 19));
        }
    }

    #[test]
    fn grass_bands_keep_whole_blades_and_drop_only_the_faded_half() {
        let mut m = Mesh::default();
        m.templates();
        assert_eq!(m.grass.len(), 48 * 3);
        assert_eq!(m.small_grass.len(), 12 * 3);
        for (start, split, end, outer, inner) in [
            (m.blades.start, m.thin_end, m.blades.end, 48 * 39, 48 * 39),
            (
                m.small_blades.start,
                m.small_thin_end,
                m.small_blades.end,
                12 * 39,
                12 * 39,
            ),
            (
                m.shore_grass[1].end,
                m.shore_grass[2].end,
                m.shore_grass[3].end,
                39,
                21,
            ),
        ] {
            for (range, band, expected) in [(start..split, 0., outer), (split..end, 1., inner)] {
                let mut count = 0;
                for tri in m.indices[range.start as usize..range.end as usize]
                    .as_chunks::<3>()
                    .0
                {
                    let a = m.vertices[tri[0] as usize];
                    if a.uv_kind[2] != -0.25 {
                        assert_eq!(band, 0.);
                        continue;
                    }
                    assert_eq!(a.tint[2].floor(), band);
                    for &index in tri {
                        let b = m.vertices[index as usize];
                        assert_eq!(
                            (b.uv_kind[0], b.tint[1], b.tint[2]),
                            (a.uv_kind[0], a.tint[1], a.tint[2])
                        );
                    }
                    count += 1;
                }
                assert_eq!(count, expected);
            }
        }
    }

    #[test]
    fn near_ground_layers_stay_inside_their_budget_and_anchor_fallen_leaves() {
        let mut m = Mesh::default();
        m.templates();
        assert_eq!(m.blades.end, m.litter.start);
        assert_eq!(m.small_blades.end, m.small_litter.start);
        assert_eq!(m.litter.len(), 4 * m.small_litter.len());
        for (blades, litter, factor) in [
            (&m.blades, &m.litter, 1),
            (&m.small_blades, &m.small_litter, 4),
        ] {
            let count = |kind| {
                m.indices[blades.start as usize..blades.end as usize]
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .filter(|tri| m.vertices[tri[0] as usize].uv_kind[2] == kind)
                    .count()
                    * factor
            };
            assert_eq!(count(-0.25), 96 * (3 * 7 + 2 * 9));
            assert_eq!(count(17.), 112);
            assert_eq!(litter.len() * factor, 96 * 8 * 3);
            for leaf in m.indices[litter.start as usize..litter.end as usize]
                .as_chunks::<24>()
                .0
            {
                let center = m.vertices[leaf[0] as usize].tint;
                for &id in leaf {
                    let v = m.vertices[id as usize];
                    let [x, y, z] = v.position;
                    assert_eq!(v.tint, center);
                    assert_eq!(v.uv_kind[2], 11.5);
                    assert!(x.hypot(z) < 0.12 && (0.0..0.06).contains(&y));
                    assert!(v.normal[1] > 0.0);
                }
            }
        }
    }

    #[test]
    fn woodland_thickets_follow_the_canopy_and_keep_the_same_roots_at_lower_density() {
        let f = ForestSettings::default();
        let roots = |understory, density| {
            let m = Mesh::build(ForestSettings {
                understory,
                density,
                ..f
            });
            assert_eq!((m.thicket.len() / 3, m.canes.len() / 3), (288, 1060));
            let mut roots = std::collections::BTreeSet::new();
            for cell in &m.cells {
                assert_eq!(cell.thickets.len(), cell.thicket_bounds.len());
                for idx in cell.thickets.clone() {
                    let p = m.instances[idx as usize];
                    let [x, y, z, h] = p.base;
                    assert_eq!(y, f.ground(x, z));
                    assert!(bank(x, z) >= 7. && (0.30..1.47).contains(&h));
                    assert!((2.0..3.0).contains(&p.variation[2]));
                    let ix = (x / 4.).floor() as i32;
                    let iz = (z / 4.).floor() as i32;
                    for a in -1..=1 {
                        for b in -1..=1 {
                            if let Some([tx, _, tz, height]) = f.tree(ix + a, iz + b) {
                                assert!((tx - x).hypot(tz - z) >= 0.037 * height + 0.1699);
                            }
                        }
                    }
                    assert!(roots.insert((x.to_bits(), z.to_bits(), h.to_bits())));
                }
            }
            roots
        };
        let full = roots(1., f.density);
        let half = roots(0.5, f.density);
        assert!(half.is_subset(&full) && half.len() > 1000 && half.len() < full.len());
        assert!(roots(0., f.density).is_empty() && roots(1., 0.).is_empty());
    }

    #[test]
    fn mature_bushes_share_a_narrow_buried_collar() {
        let mut mesh = Mesh::default();
        let bush = mesh.bush();
        let mut joined = std::collections::BTreeSet::new();
        for tri in mesh.indices[bush.start as usize..bush.end as usize]
            .as_chunks::<3>()
            .0
        {
            let points = [0, 1, 2].map(|i| mesh.vertices[tri[i] as usize]);
            if points[0].uv_kind[2] != -1.0625 {
                continue;
            }
            if points.iter().any(|v| v.position[1] < 0.) {
                assert!(points.iter().any(|v| v.position[1] > 0.));
                for (&index, v) in tri.iter().zip(points) {
                    let [x, y, z] = v.position;
                    assert!(x.hypot(z) < 0.042);
                    if y < 0. {
                        assert!(y < -0.07);
                        joined.insert(index);
                    }
                }
            }
        }
        assert_eq!(joined.len(), 11 * 3);
    }

    #[test]
    fn shrub_sprays_keep_their_attachments_and_appearance_across_tiers() {
        let mut mesh = Mesh::default();
        mesh.shrub = mesh.bush();
        mesh.thicket_template();
        for (coarse, fine, canes, buds, collar) in [
            (&mesh.shrub, &mesh.shoots, 11, 5, 6),
            (&mesh.thicket, &mesh.canes, 6, 3, 0),
        ] {
            let triangles = &mesh.indices[coarse.start as usize..coarse.end as usize];
            let fine = &mesh.indices[fine.start as usize..fine.end as usize];
            let leaders: Vec<_> = fine
                .as_chunks::<3>()
                .0
                .iter()
                .filter_map(|t| {
                    let v = mesh.vertices[t[0] as usize];
                    (matches!(v.uv_kind[2], 18. | 19.) && v.uv_kind[0..2] == [0., 1.])
                        .then_some(t[0] as usize)
                })
                .collect();
            assert_eq!(leaders.len(), canes * buds * 4);
            let wood = (18 + collar + 2 * buds) * 3;
            assert_eq!(triangles.len(), wood * canes + leaders.len() * 6);
            let point = |i: usize| Vec3::from(mesh.vertices[i].position);
            for (i, &face) in leaders.iter().enumerate() {
                let base = triangles[canes * wood + i * 6] as usize;
                for (j, k) in [0, 1, 4, 5].into_iter().enumerate() {
                    let simplified = mesh.vertices[base + j];
                    let detailed = mesh.vertices[face + k];
                    assert_eq!(simplified.position, detailed.position);
                    assert_eq!(simplified.tint, detailed.tint);
                    assert_eq!(simplified.normal, detailed.normal);
                    assert_eq!(simplified.uv_kind[..2], detailed.uv_kind[..2]);
                    assert_eq!(simplified.uv_kind[2], detailed.uv_kind[2] + 0.5);
                }
                // Root of the scanned stem lies 1.3% up the spray. The
                // two tapered triangles must meet it, even after the
                // slightly curled upper section is reduced to one chord.
                let bud = i / 4;
                let branch = (bud / buds) * wood + (18 + collar) * 3 + (bud % buds) * 6;
                let tip = point(triangles[branch + 2] as usize);
                let centre = |k| (point(face + k) + point(face + k + 1)) * 0.5;
                let root = centre(0);
                assert!(root.lerp(centre(2), 0.013 / 0.375).distance(tip) < 1e-6);
                assert!(root.lerp(centre(4), 0.013).distance(tip) < 0.0025);
            }
        }
    }

    #[test]
    fn cane_segments_share_both_rings_at_the_bend() {
        let mut m = Mesh::default();
        m.cane(
            Vec3::ZERO,
            Vec3::new(0.1, 0.3, 0.),
            Vec3::new(0.3, 0.66, -0.1),
            0.013,
        );
        assert_eq!(m.indices.len(), 54);
        for j in 1..=2 {
            let (lo, hi) = m.indices.split_at(18 * j);
            for id in 3 * j as u32..3 * j as u32 + 3 {
                assert!(lo.contains(&id) && hi.contains(&id));
            }
        }
        for tri in m.indices.as_chunks::<3>().0 {
            let [a, b, c] = [0, 1, 2].map(|i| m.vertices[tri[i] as usize]);
            let p = Vec3::from(a.position);
            let n = (Vec3::from(b.position) - p).cross(Vec3::from(c.position) - p);
            assert!(n.dot(Vec3::from(a.normal) + Vec3::from(b.normal) + Vec3::from(c.normal)) > 0.);
        }
    }
    #[test]
    fn shrubs_and_young_growth_only_submit_visible_roots_once_per_tier() {
        let f = ForestSettings::default();
        let m = Mesh::build(f);
        let eye = Vec3::new(-31., f.ground(-31., -19.) + 1.58, -19.);
        let vp =
            Mat4::perspective_rh(1.3, 1.8, 0.1, 500.) * Mat4::look_to_rh(eye, Vec3::X, Vec3::Y);
        let frustum = CullingFrustum::from_view_proj(vp);
        let eye_xz = glam::vec2(eye.x, eye.z);
        for (aux, pitch, distance) in [
            (false, 0., 430.),
            (false, 0., 48.),
            (true, 0., 430.),
            (true, 0.045, 430.),
            (true, 0.08, 430.),
            (true, 0.17, 430.),
        ] {
            let mut ids = [
                std::collections::BTreeSet::new(),
                std::collections::BTreeSet::new(),
            ];
            let stats = plan(&m, eye, vp, distance, aux, pitch, |idx, r| {
                if idx == m.thicket || idx == m.shrub {
                    for id in r {
                        assert!(ids[usize::from(idx == m.shrub)].insert(id));
                    }
                }
                if aux {
                    assert_ne!(idx, m.canes);
                    assert_ne!(idx, m.shoots);
                }
            });
            for (i, (limit, pitch_limit, count)) in [
                (THICKET_END, 0.08, stats.visible_thickets),
                (SHRUB_END, 0.17, stats.visible_shrubs),
            ]
            .into_iter()
            .enumerate()
            {
                let end = limit.min(distance);
                let expected: std::collections::BTreeSet<_> = m
                    .cells
                    .iter()
                    .flat_map(|cell| {
                        if i == 0 {
                            cell.thickets.clone()
                        } else {
                            cell.shrubs.clone()
                        }
                    })
                    .filter(|&id| {
                        let bound = m.instances[id as usize].plant_bounds();
                        pitch < pitch_limit
                            && bound.root.distance_squared(eye_xz) < end * end
                            && bound.visible(&frustum)
                    })
                    .collect();
                assert_eq!(ids[i], expected);
                assert_eq!(count as usize, ids[i].len());
                assert_eq!(ids[i].is_empty(), pitch >= pitch_limit);
            }
        }
    }

    #[test]
    fn shoots_and_near_crowns_draw_front_to_back_across_cells() {
        let m = Mesh::build(ForestSettings::default());
        let mut counts = [0; 2];
        for (x, z) in [(31.8, 32.2), (-32.2, 0.1), (0.2, -64.1)] {
            let eye = Vec3::new(x, ForestSettings::default().ground(x, z) + 1.58, z);
            let vp = Mat4::perspective_rh(1.3, 1.8, 0.1, 500.)
                * Mat4::look_to_rh(eye, -Vec3::Z, Vec3::Y);
            let frustum = CullingFrustum::from_view_proj(vp);
            for aux in [false, true] {
                let mut last = 0.;
                let mut seen = std::collections::BTreeSet::new();
                let mut crowns = std::collections::BTreeSet::new();
                let mut other = false;
                plan(&m, eye, vp, 430., aux, 0., |idx, range| {
                    // The ordered near mesh can now be interleaved with
                    // the shoots. Its paired middle tier joins at 36 m.
                    if let Some(tree) = m.families.iter().find(|f| f.ordered.contains(&idx)) {
                        assert!(!aux && !other);
                        assert_eq!(range.len(), 1);
                        let id = range.start;
                        let plant = m.instances[id as usize];
                        let bound = plant.plant_bounds();
                        assert!(crowns.insert(id) && bound.visible(&frustum));
                        let view = glam::vec2(x, z) - bound.root;
                        let seed = plant.variation[2].fract();
                        assert_eq!(
                            &idx,
                            tree.facing(view, seed * TAU + (seed - 0.5) * 0.88 * 0.65)
                        );
                        let d = view.length_squared();
                        assert!(d >= last && d < TREE_FADE[0].1.powi(2));
                        last = d;
                        return;
                    }
                    if !aux
                        && range.len() == 1
                        && crowns.contains(&range.start)
                        && m.families.iter().any(|f| f.mid == idx)
                    {
                        let root = m.instances[range.start as usize].plant_bounds().root;
                        let d = root.distance_squared(glam::vec2(x, z));
                        assert_eq!(last, d);
                        assert!(d >= TREE_FADE[0].0.powi(2));
                        return;
                    }
                    if idx != m.shoots
                        && idx != m.canes
                        && !m
                            .families
                            .iter()
                            .any(|f| f.sprigs.start == idx.start && idx.end <= f.sprigs.end)
                    {
                        other = true;
                        return;
                    }
                    assert!(!aux && !other);
                    for id in range {
                        let plant = m.instances[id as usize];
                        let bound = plant.plant_bounds();
                        assert!(seen.insert(id) && bound.visible(&frustum));
                        let d = bound.root.distance_squared(glam::vec2(x, z));
                        let shrub = plant.base[3] <= 2.6;
                        assert_eq!(shrub, idx == m.shoots || idx == m.canes);
                        assert!(
                            d >= last
                                && d < if shrub { SHRUB_FADE.1 } else { SHOOT_FADE.1 }.powi(2)
                        );
                        last = d;
                        counts[usize::from(shrub)] += 1;
                    }
                });
                assert_eq!(crowns.is_empty(), aux);
                for id in crowns {
                    let root = m.instances[id as usize].plant_bounds().root;
                    assert_eq!(
                        seen.contains(&id),
                        root.distance_squared(glam::vec2(x, z)) < SHOOT_FADE.1.powi(2)
                    );
                }
            }
        }
        assert!(counts.into_iter().all(|n| n > 1));
    }

    #[test]
    fn canopy_access_matches_the_density_above_each_tier() {
        let mut mesh = Mesh::default();
        mesh.templates();
        for tree in &mesh.families {
            for range in [&tree.near, &tree.mid] {
                let mut samples = Vec::new();
                for &id in &mesh.indices[range.start as usize..range.end as usize] {
                    let v = mesh.vertices[id as usize];
                    if matches!(v.uv_kind[2], 0. | 7.) {
                        let value = v.tint[2];
                        assert!((0. ..=16_777_215.).contains(&value) && value.fract() == 0.);
                        samples.push((v.position[1], (value as u32 >> 4) & 15));
                    }
                }
                samples.sort_by(|a, b| a.0.total_cmp(&b.0));
                let count = samples.len() / 5;
                let average =
                    |s: &[(f32, u32)]| s.iter().map(|x| x.1).sum::<u32>() as f32 / count as f32;
                let top = average(&samples[samples.len() - count..]);
                let inside = average(&samples[count * 2..count * 3]);
                assert!(
                    top > inside + 1.0,
                    "sky access at the top {top} vs {inside} in the middle"
                );
            }
        }
    }

    #[test]
    fn cards_and_their_shoots_share_one_fade_rank_per_bud() {
        let mut mesh = Mesh::default();
        mesh.templates();
        let trees = mesh.families.iter().map(|t| (&t.near, &t.sprigs));
        for (cards, shoots) in
            trees.chain([(&mesh.shrub, &mesh.shoots), (&mesh.thicket, &mesh.canes)])
        {
            let ranks = |range: &Range<u32>, detailed: bool| {
                let mut keys = Vec::new();
                for tri in mesh.indices[range.start as usize..range.end as usize]
                    .as_chunks::<3>()
                    .0
                {
                    let v = mesh.vertices[tri[0] as usize];
                    let kind = v.uv_kind[2];
                    if kind == -1.03125 || (!detailed && !matches!(kind, 0. | 7. | 18.5 | 19.5)) {
                        assert!(v.tint[1] > -1.);
                        continue;
                    }
                    let rank = v.tint[1];
                    assert!(
                        [-1., -3., -5.]
                            .into_iter()
                            .any(|base| (base - 1. ..=base).contains(&rank))
                    );
                    assert!(
                        tri.iter()
                            .all(|&id| mesh.vertices[id as usize].tint[1] == rank)
                    );
                    if !detailed || matches!(kind, 18. | 19. | 27.) {
                        keys.push(rank);
                    }
                }
                keys
            };
            let coarse = ranks(cards, false);
            let fine = ranks(shoots, true);
            // Tree clusters use two triangles. Shrubs keep four two-triangle leaders.
            let coarse_size = if cards == &mesh.shrub || cards == &mesh.thicket {
                8
            } else {
                2
            };
            assert_eq!(fine.len() * coarse_size, 32 * coarse.len());
            assert!(coarse.iter().any(|&r| r < -1.85));
            assert!(coarse.iter().any(|&r| r > -1.15));
            // The close buds are ordered by height, the corresponding
            // coarse cards by branch. Check the bijection including repeats.
            let grouped = |ranks: &[f32], size: usize| {
                assert_eq!(ranks.len() % size, 0);
                let mut keys: Vec<_> = ranks
                    .chunks_exact(size)
                    .map(|group| {
                        assert!(group.iter().all(|&rank| rank == group[0]));
                        group[0].to_bits()
                    })
                    .collect();
                keys.sort_unstable();
                keys
            };
            assert_eq!(grouped(&coarse, coarse_size), grouped(&fine, 32));
        }
        // Ground-cover attributes must not alias the packed rank.
        for v in &mesh.vertices {
            if v.tint[1] <= -1. {
                assert!(matches!(
                    v.uv_kind[2],
                    0. | 7. | 11. | 18. | 18.5 | 19. | 19.5 | 27. | -1.0625 | -1.1875 | -1.3125
                ));
            }
        }
    }

    #[test]
    fn crown_bands_cover_all_shoots_with_maximum_wind_and_fork_variation() {
        let mut m = Mesh::default();
        m.templates();
        for tree in &m.families {
            let root = PlantBounds {
                root: glam::vec2(23., -8.),
                center_y: 11.,
                radius: 26.,
            };
            for lift in [-0.103, 0., 0.118] {
                let tree_pose = TreePose {
                    yaw: 0.,
                    h: 20.,
                    span: 24.8 * 1.08,
                    lift,
                    opening: 1.,
                };
                let mut start = tree.collar_end;
                for band in &tree.bands {
                    let (lo, hi) = band.bounds(&tree_pose, root);
                    for &index in &m.indices[start as usize..band.end as usize] {
                        let [x, y, z] = m.vertices[index as usize].position;
                        let u = if y < 0.36 {
                            ((y - 0.06) / 0.30).max(0.)
                        } else {
                            ((0.93 - y) / 0.57).max(0.)
                        };
                        let high = 20. * (y + lift * u * u * (3. - 2. * u));
                        let h = y.max(0.);
                        let reach = 24.8 * 1.08 * x.hypot(z)
                            + 20. * (h * 0.021 + 0.117 * h * h + (0.27 * x.hypot(z)).min(0.07))
                            + 1.5 * (0.024 + h.min(1.) * h * (0.14 + 0.045));
                        let rake = 20. * (0.26 * x.hypot(z)).min(0.082);
                        assert!(lo.y <= high - rake && high + rake <= hi.y);
                        assert!(
                            lo.x <= 23. - reach
                                && hi.x >= 23. + reach
                                && lo.z <= -8. - reach
                                && hi.z >= -8. + reach
                        );
                    }
                    start = band.end;
                }
                assert_eq!(start, tree.sprigs.end);
                let view = |target| {
                    CullingFrustum::from_view_proj(
                        Mat4::perspective_rh(0.7, 1.8, 0.05, 100.)
                            * Mat4::look_at_rh(Vec3::new(23., 1., -5.), target, Vec3::Y),
                    )
                };
                let ground = view(Vec3::new(23., 0., -8.));
                let sky = view(Vec3::new(23., 17., -8.));
                let short = tree.visible_sprigs(&tree_pose, root, &ground);
                let full = tree.visible_sprigs(&tree_pose, root, &sky);
                assert_eq!(full, tree.sprigs);
                assert_eq!(short.start, full.start);
                assert!(short.end >= tree.collar_end && short.end < full.end);
            }
        }
    }

    #[test]
    fn lateral_spurs_follow_the_leader_and_leave_its_plane() {
        let mut m = Mesh::default();
        for i in 0..96 {
            let first = m.vertices.len();
            m.leader(Vec3::Y, Vec3::Z, 0.21, 1., i * 4 + 1, i as usize % 3);
            let shoots = &m.vertices[first..];
            assert_eq!(shoots.len(), 4 * 14);
            for shoot in shoots.as_chunks::<14>().0 {
                let p = |i: usize| Vec3::from(shoot[i].position);
                let fork = (p(2) + p(3)) * 0.5;
                let n = Vec3::from(shoot[2].normal);
                for (i, sign) in [(6, -1.), (10, 1.)] {
                    let a = (p(i) + p(i + 2)) * 0.5;
                    let b = (p(i + 1) + p(i + 3)) * 0.5;
                    assert!(a.lerp(b, 0.013).distance(fork) < 1e-6);
                    assert!((b - a).normalize().dot(n) * sign > 0.5);
                    assert_eq!(shoot[i].tint[2], shoot[2].tint[2]);
                }
            }
        }
    }

    #[test]
    fn close_bole_seams_are_closed_above_ground_and_share_shading() {
        let mut mesh = Mesh::default();
        mesh.close_bole();
        assert!((4000..=4096).contains(&(mesh.indices.len() / 3)));
        assert!(mesh.vertices.len() < 3000);
        let mut edges = std::collections::HashMap::new();
        let mut shading = std::collections::HashMap::new();
        let mut shaded = 0;
        let mut open = 0;
        for ids in mesh.indices.as_chunks::<3>().0 {
            let corners = ids.map(|id| {
                let v = mesh.vertices[id as usize];
                assert_eq!(v.uv_kind[2], -1.03125);
                assert_eq!(v.uv_kind[1], v.position[1]);
                assert_eq!(v.tint[1], 1.);
                assert!(
                    [v.uv_kind[0], v.tint[0], v.tint[2]]
                        .iter()
                        .all(|c| (0. ..=1.).contains(c))
                );
                shaded += usize::from(v.tint[0] < 0.8);
                open += usize::from(v.tint[0] == 1.);
                let key = v.position.map(f32::to_bits);
                let sample = (v.normal, v.tint[0]);
                assert_eq!(*shading.entry(key).or_insert(sample), sample);
                key
            });
            for i in 0..3 {
                let mut pair = [corners[i], corners[(i + 1) % 3]];
                assert_ne!(pair[0], pair[1]);
                pair.sort_unstable();
                *edges.entry(pair).or_insert(0) += 1;
            }
        }
        assert!(shaded > 100 && open > 100);
        assert!(shading.len() < mesh.vertices.len(), "missing UV seams");
        for (pair, count) in edges {
            if count == 1 {
                assert!(pair.iter().all(|p| f32::from_bits(p[1]) < 0.));
            } else {
                assert_eq!(count, 2);
            }
        }
    }

    #[test]
    fn close_shoots_have_paired_folds_and_a_bounded_triangle_count() {
        let mut m = Mesh::default();
        m.templates();
        for (range, buds) in [
            (&m.families[BROAD].sprigs, 399usize + 8),
            (&m.families[SILVER].sprigs, 277 + 8),
            (&m.families[ASPEN].sprigs, 329 + 8),
            (&m.shoots, 55),
        ] {
            let mut bark_indices = 0;
            let mut sprays = [0; 2];
            let mut spurs = 0;
            let mut folded = 0;
            for &id in &m.indices[range.start as usize..range.end as usize] {
                let v = m.vertices[id as usize];
                let [u, t, kind] = v.uv_kind;
                assert!((Vec3::from(v.normal).length() - 1.).abs() < 1e-4);
                match kind {
                    18. | 19. => {
                        assert!(matches!(u, 0. | 1.));
                        assert!(matches!(t, 0. | 0.625 | 1.));
                        assert!(
                            [-1., -3., -5.]
                                .into_iter()
                                .any(|base| (base - 1. ..=base).contains(&v.tint[1]))
                        );
                        sprays[kind as usize - 18] += 1;
                    }
                    27. => spurs += 1,
                    11. => {
                        assert!(matches!(u, -1. | 0. | 1.));
                        assert!(matches!(t, 0. | 1.));
                        folded += 1;
                    }
                    -1.03125 => bark_indices += 1,
                    -1.0625 | -1.1875 | -1.3125 => (),
                    _ => panic!("unexpected material {kind} in detail range"),
                }
            }
            if range == &m.families[BROAD].sprigs {
                assert!((4000..=4096).contains(&(bark_indices / 3)));
            } else {
                assert_eq!(bark_indices, 0);
            }
            assert!((range.len() - bark_indices) / 3 <= 50 * buds);
            assert!(sprays.iter().all(|n| *n > 0));
            assert_eq!(sprays[0] + sprays[1], buds * 4 * 12);
            assert_eq!(spurs, buds * 4 * 12);
            assert_eq!(folded, buds.div_ceil(4) * 8 * 12);
        }
    }

    #[test]
    fn woodland_assets_are_valid_and_lod_cost_is_bounded() {
        let mut mesh = Mesh::default();
        mesh.templates();
        for tree in &mesh.families {
            assert!(tree.near.len() / 3 < 1800 && tree.mid.len() / 3 < 250);
            assert!(!tree.sprigs.is_empty());
            let triangles = |r: &Range<u32>| {
                let mut v = mesh.indices[r.start as usize..r.end as usize]
                    .as_chunks::<3>()
                    .0
                    .to_vec();
                v.sort_unstable();
                v
            };
            let original = triangles(&tree.near);
            for (i, range) in tree.ordered.iter().enumerate() {
                let axis = glam::Vec2::from_angle(i as f32 * TAU / 8.);
                assert_eq!(tree.facing(axis, 0.), range);
                assert_eq!(triangles(range), original);
                let split = tree.bough_start(range).unwrap();
                assert!(split > range.start && split < range.end);
                assert_eq!((split - range.start) % 3, 0);
                assert!(tree.bough_start(&(range.start..split)).is_none());
                for index in range.clone() {
                    let vertex = mesh.vertices[mesh.indices[index as usize] as usize];
                    let kind = vertex.uv_kind[2];
                    if index < split {
                        assert!(kind <= -1.);
                    } else {
                        assert!(matches!(kind, 0. | 7.));
                    }
                }
            }
            for r in [&tree.near, &tree.mid, &tree.sprigs] {
                assert!(tree.bough_start(r).is_none());
                for id in &mesh.indices[r.start as usize..r.end as usize] {
                    let tint = mesh.vertices[*id as usize].tint[0];
                    assert_ne!(tint, 0.);
                    assert_eq!(tint < 0., r == &tree.mid);
                }
            }
        }
        assert_eq!(mesh.blades.len(), 4 * mesh.small_blades.len());
        let rosettes = |range: Range<u32>| {
            mesh.indices[range.start as usize..range.end as usize]
                .as_chunks::<3>()
                .0
                .iter()
                .filter(|tri| mesh.vertices[tri[0] as usize].uv_kind[2] == -0.4375)
                .count()
        };
        assert_eq!(rosettes(mesh.blades.clone()), 512);
        assert_eq!(rosettes(mesh.small_blades.clone()), 128);
        assert_eq!(rosettes(mesh.herb.clone()), 0);
        assert!(!mesh.shoots.is_empty());
        for tri in mesh.indices.as_chunks::<3>().0 {
            let kind = mesh.vertices[tri[0] as usize].uv_kind[2];
            assert!(
                tri.iter()
                    .all(|&id| mesh.vertices[id as usize].uv_kind[2] == kind)
            );
        }
        for v in &mesh.vertices {
            assert!(Vec3::from(v.position).is_finite());
            assert!(Vec3::from(v.normal).is_finite());
            assert!(Vec3::from(v.uv_kind).is_finite());
        }
        for (family, tree) in mesh.families.into_iter().enumerate() {
            for range in [tree.near, tree.mid] {
                let points = mesh.indices[range.start as usize..range.end as usize]
                    .iter()
                    .map(|&i| Vec3::from(mesh.vertices[i as usize].position));
                let (lo, hi) = points.fold((Vec3::ONE, Vec3::NEG_ONE), |(lo, hi), p| {
                    (lo.min(p), hi.max(p))
                });
                assert!(lo.y < 0. && hi.y > 0.9 && hi.y < 1.4);
                assert!(
                    lo.x < -0.15
                        && hi.x > 0.15
                        && lo.z < -0.15
                        && hi.z > if family != BROAD { 0.15 } else { 0.45 }
                );
            }
        }
    }
}
