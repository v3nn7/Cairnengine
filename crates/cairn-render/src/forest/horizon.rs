//! Visual terrain outside the playable square. Nested contours share the
//! last depth sample before sky. Submit the nearest covering surface first.
use super::*;
use cairn_scene::forest::{HALF_SIZE, Landform, highland, noise};
use glam::{Vec2, vec2};

#[cfg(test)]
mod crowns;
pub(super) mod shade;

const SIDE: usize = 192;
const RING: usize = SIDE * 4;
const ROWS: usize = 64;
const EDGE: f32 = HALF_SIZE as f32;
// All nine captures put the foot 6.2–6.9% above the lower edge.
// The sampled trunk extends below the soil. Clip it at the planted
// surface in ridge_color, independent of the canopy floor height.
const ROOT_UV: f32 = 0.066;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Sample {
    p: [f32; 3],
    cover: f32,
    normal: [f32; 3],
    hue: f32,
}

// Snap horizontal positions to 1/12 m. This fits ±2580 m in two
// signed shorts and preserves the exact integer rim. With relief capped
// at 1.6 even the highest crown fits ±585 m. Resolve its half-width
// (or terrain hue) separately. Keep the shader decode in ridge_vs in sync.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Packed {
    xz: [i16; 2],
    height: i16,
    hue: i16,
    data: [u8; 4],
}
impl From<Sample> for Packed {
    fn from(s: Sample) -> Self {
        let [x, y, z] = s.normal;
        Self {
            xz: [s.p[0], s.p[2]].map(|x| (x * 12.).round() as i16),
            height: (s.p[1] * 56.).round() as i16,
            hue: (s.hue * 2048.).round() as i16,
            data: [0.5 + 0.5 * x, y, 0.5 + 0.5 * z, 0.2 * s.cover]
                .map(|v| (v.clamp(0., 1.) * 255.).round() as u8),
        }
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn field(p: Vec2, scale: f32, seed: u32) -> f32 {
    let g = p / scale;
    let a = g.floor().as_ivec2();
    let f = g - g.floor();
    let blend = |j| {
        let v = noise(a.x, a.y + j, seed);
        v + (noise(a.x + 1, a.y + j, seed) - v) * smooth(f.x)
    };
    let v = blend(0);
    v + (blend(1) - v) * smooth(f.y)
}

/// Rows up to the foot of the far slope, then across it.
const FOOT_ROW: usize = 7;
const TOP_ROW: usize = FOOT_ROW + 12;

/// The rows follow both edges of the rock wall. Every other landform bends a regular grid.
fn highland_sample(f: ForestSettings, rim: Vec2, row: usize) -> Sample {
    let dir = rim.normalize();
    let scarp = highland::scarp(f.seed, rim.x, rim.y);
    // Start below the edge of the playable terrain, which always covers the overlap.
    let start = rim.length() - 5.;
    let t = |from: usize, to: usize| (row - from) as f32 / (to - from) as f32;
    let (r, y) = if row < FOOT_ROW {
        let r = start + (scarp.foot - start) * t(0, FOOT_ROW);
        let p = dir * r;
        (
            r,
            highland::lowland(f.seed, p.x, p.y) - if row == 0 { 0.6 } else { 0. },
        )
    } else if row < TOP_ROW {
        let t = t(FOOT_ROW, TOP_ROW);
        let p = dir * (scarp.foot + (scarp.top - scarp.foot) * t);
        // Chip the face, but keep its rows in order.
        let chip = 0.55 * (field(dir * 520. + vec2(t * 61., t * 37.), 9., f.seed ^ 905) - 0.5);
        let r = p.length() + chip * scarp.rock * (scarp.top - scarp.foot) / 12.;
        (r, highland::climb(f.seed, dir.x, dir.y, scarp, t))
    } else {
        let u = t(TOP_ROW, ROWS);
        let base = scarp.top + (2580. - scarp.top) * u * (0.24 + 0.76 * u);
        let p = dir * base;
        let wiggle = field(p, 84., f.seed ^ 811) - 0.5;
        let step = (2580. - scarp.top) * (0.24 + 1.52 * u) / (ROWS - TOP_ROW) as f32;
        let edge = smooth(u * 12.) * smooth((1. - u) * 12.);
        let r = base + 0.7 * wiggle * step * edge;
        let p = dir * r;
        (r, highland::upland(f.seed, p.x, p.y))
    };
    let p = dir * r;
    let n = |scale, salt| field(p, scale, f.seed ^ salt);
    let cover = f.density * highland::cover(f.seed, p.x, p.y);
    let canopy = cover * (2.8 + 1.8 * n(53., 82) + 1.9 * n(13., 54)) * smooth(row as f32 / 2.);
    Sample {
        p: [p.x, y * f.relief.min(1.1) + canopy, p.y],
        cover,
        normal: Vec3::Y.to_array(),
        hue: n(53., 82),
    }
}

fn sample(f: ForestSettings, col: usize, row: usize) -> Sample {
    let t = (col % SIDE) as f32 * (2. * EDGE / SIDE as f32) - EDGE;
    let rim = match col / SIDE {
        0 => vec2(EDGE, t),
        1 => vec2(-t, EDGE),
        2 => vec2(-EDGE, -t),
        _ => vec2(t, -EDGE),
    };
    if f.landform == Landform::Highland {
        return highland_sample(f, rim, row);
    }
    // Small steps beside the playable square, increasing with distance.
    // The last contour is round so diagonal views have equal atmospheric depth.
    let u = row as f32 / ROWS as f32;
    let s = u * (0.29 + 0.71 * u);
    let outer = rim.normalize() * 2580.;
    let base = rim.lerp(outer, s);
    // Keep every column on its original ray. The offset is bounded
    // inside half a radial step so neighbouring contours cannot cross.
    // The same jitter moves the tree roots and their supporting surface.
    let p = if row == 0 || row == ROWS {
        base
    } else {
        let wiggle = 0.63 * field(base, 84., f.seed ^ 811) + 0.37 * field(base, 32., f.seed ^ 314);
        let step = (0.29 + 1.42 * u) / ROWS as f32;
        rim.lerp(outer, s + 0.78 * (wiggle - 0.5) * step)
    };
    let distance = p.length();
    let ramp = smooth((p - rim).length() / 180.);
    let n = |scale, salt| field(p, scale, f.seed ^ salt);
    let mass = n(177., 31) * 0.63 + n(57., 48) * 0.37;
    let cover = smooth((mass + f.density * 0.76 - 0.79 + 0.21 * (n(27., 912) - 0.5)) * 3.)
        * smooth(f.density * 6.);
    let w = distance + 196. * (n(418., 81) - 0.5) + 101. * (n(168., 612) - 0.5);
    // Let wavelengths grow with range. Constant-width ridges would become
    // steeper with every successive crest as their height increases.
    let swell = 0.5 + 0.5 * (12. * (w / 740.).ln() + 4.3).sin();
    let height = distance * (0.041 + 0.051 * swell + 0.081 * (n(391., 13) - 0.38))
        + (n(93., 38) - 0.5) * 27.
        + (n(40., 226) - 0.5) * 10.;
    // Dense hills carry the raised canopy surface continuously between
    // contours. Sparse ground stays exposed. Preserve the playable seam.
    let canopy =
        smooth((p - rim).length() / 52.) * cover * (2.8 + 1.8 * n(53., 82) + 1.9 * n(13., 54));
    let y = ramp * height * f.relief.sqrt() + canopy;
    Sample {
        p: [p.x, y, p.y],
        cover,
        normal: Vec3::Y.to_array(),
        hue: n(53., 82),
    }
}

fn contours(f: ForestSettings) -> (Vec<Sample>, Vec<u32>) {
    let mut vertices: Vec<_> = (0..(ROWS + 1) * RING)
        .map(|i| sample(f, i % RING, i / RING))
        .collect();
    for row in 0..=ROWS {
        for col in 0..RING {
            let at = |r: usize, c: usize| Vec3::from(vertices[r * RING + c % RING].p);
            let across = at(row, col + 1) - at(row, col + RING - 1);
            let out = at((row + 1).min(ROWS), col) - at(row.saturating_sub(1), col);
            vertices[row * RING + col].normal = across.cross(out).normalize_or(Vec3::Y).to_array();
        }
    }
    let mut indices = Vec::with_capacity(ROWS * RING * 6);
    for row in (0..ROWS).rev() {
        for i in 0..RING {
            let a = (row * RING + i) as u32;
            let b = (row * RING + (i + 1) % RING) as u32;
            let c = a + RING as u32;
            let d = b + RING as u32;
            indices.extend([c, d, b, c, b, a]);
        }
    }
    (vertices, indices)
}

// Estimate the exposed height to the next contour for a high view over
// the valley. Insert intermediate rows on rising slopes. Every other
// row continues through less steep terrain before ending at a gap.
fn levels(a: Sample, b: Sample) -> u8 {
    if a.cover.max(b.cover) < 0.09 {
        return 0;
    }
    let p = Vec3::from(a.p);
    let delta = Vec3::from(b.p) - p;
    let rise = delta.y + (110. / p.length()).clamp(0.055, 0.27) * delta.x.hypot(delta.z);
    if rise > 34. {
        8
    } else if rise > 16. {
        4
    } else if rise > 6.8 {
        2
    } else {
        1
    }
}

// The closest row on a convex ridge can be the entire skyline. Spend
// the extra trees there, where the crown behind it falls below the
// horizon. The two sight lines bracket ground and high valley views.
// Use scene geometry only, so the population is stable during a flight.
fn crest(before: Vec3, p: Vec3, after: Vec3) -> bool {
    let gradient = |delta: Vec3| delta.y / delta.x.hypot(delta.z).max(0.01);
    let incoming = gradient(p - before);
    let outgoing = gradient(after - p);
    let distance = p.x.hypot(p.z).max(EDGE);
    incoming > outgoing && incoming >= (p.y - 115.) / distance && outgoing <= (p.y + 12.) / distance
}

fn spacing(out: f32, skyline: bool) -> f32 {
    if skyline {
        5.85 - 1.5 * smooth(out / 500.) + 0.00042 * out
    } else {
        5.85 + 0.009 * out
    }
}

// Build in layering order, ground then its crown rows. The upload
// reverses this order, preserving the topmost cutout at each sample.
fn mesh(f: ForestSettings) -> (Vec<Sample>, Vec<u32>) {
    let (mut v, ground) = contours(f);
    if f.density == 0. {
        return (v, ground);
    }
    let mut indices = Vec::with_capacity(ground.len() * 3);
    for (row, strip) in ground.as_chunks::<{ RING * 6 }>().0.iter().enumerate() {
        indices.extend_from_slice(strip);
        let r = ROWS - 1 - row;
        if r < 2 {
            continue;
        }
        let counts: [u8; RING] =
            std::array::from_fn(|i| levels(v[r * RING + i], v[(r + 1) * RING + i]));
        let max = *counts.iter().max().unwrap();
        // Stagger a second row just in front of exposed crests. It
        // breaks up the straight edge between the crowns and hillside.
        let shoulder: [bool; RING] = std::array::from_fn(|col| {
            let i = r * RING + col;
            r + 1 < ROWS
                && counts[col] > 0
                && crest(
                    Vec3::from(v[i].p),
                    Vec3::from(v[i + RING].p),
                    Vec3::from(v[i + 2 * RING].p),
                )
        });
        for step in (0u8..8).rev() {
            let needed = 8 >> step.trailing_zeros().min(3);
            if max < needed && step != 7 {
                continue;
            }
            let key = (r * 8 + step as usize) as i32;
            // Keep individual stems upright on slopes. Each billboard
            // has one anchor on the actual triangle, even on a diagonal.
            // Separate the trees in the packed stream so they never share
            // a base height or a texture coordinate with their neighbour.
            for col in 0..RING {
                let next = (col + 1) % RING;
                let second = step == 7 && shoulder[col];
                if !second && counts[col].max(counts[next]) < needed {
                    continue;
                }
                let i = r * RING + col;
                let j = r * RING + next;
                let vertices = [v[i], v[j], v[i + RING], v[j + RING]];
                let [a, b, c, d] = vertices.map(|s| Vec3::from(s.p));
                let span = (b.x - a.x).hypot(b.z - a.z);
                // At the outer ridges a sample covers a group of trees.
                // Thin by distance from the playable square, retaining
                // the finest spacing at the forest boundary on all sides.
                let out = (a.x.abs().max(a.z.abs()) - EDGE).max(0.);
                let skyline = second || (step == 0 && crest(Vec3::from(v[i - RING].p), a, c));
                let count =
                    (span / spacing(out, skyline) + noise(col as i32, key, f.seed ^ 222)) as usize;
                for k in 0..count {
                    let rand = |salt| noise(col as i32, key, f.seed ^ salt ^ (k as u32 * 127));
                    let u = (k as f32 + 0.15 + 0.7 * rand(417)) / count as f32;
                    let t = (step as f32 + 0.1 + 0.76 * rand(751)) / 8.;
                    let w = (u + t - 1.).max(0.);
                    let weights = [1. - u - t + w, u - w, t - w, w];
                    let cover = (0..4).map(|q| vertices[q].cover * weights[q]).sum::<f32>();
                    if rand(319) >= smooth((cover - 0.065) / 0.55) {
                        continue;
                    }
                    let mut p = a + (b - a) * u + (c - a) * t + (d - c - b + a) * w;
                    let mut normal = (0..4)
                        .map(|q| Vec3::from(vertices[q].normal) * weights[q])
                        .sum::<Vec3>()
                        .normalize_or(Vec3::Y);
                    normal.y = rand(169);
                    // Narrow aspens stay slender even after density thinning.
                    // Give open-grown trees more lateral spread, and vary
                    // the age independently of the species and width.
                    let family = (normal.y * 255.).round() / 255.;
                    let habit = if family >= 2. / 3. {
                        0.79
                    } else if family >= 1. / 3. {
                        0.98
                    } else {
                        1.
                    };
                    let height = (9.1 + 7.5 * rand(413) + 1.6 * v[i].hue) * (0.94 + 0.06 * cover);
                    let half = height
                        * (0.334 + 0.174 * rand(91))
                        * (1. + 0.28 * smooth(out / 1400.))
                        * (habit + (1. - habit) * 0.24 * (1. - cover));
                    // Keep the previous skyline. Fit the trunk to this
                    // triangle rather than extending it across the slope.
                    let height = (0.905 * height - 1.9 * cover) / (1. - ROOT_UV);
                    p.y -= ROOT_UV * height;
                    let index = v.len() as u32;
                    for hue in [-half, half] {
                        for tip in [0., 1.] {
                            v.push(Sample {
                                p: (p + Vec3::Y * (tip * height)).to_array(),
                                normal: normal.to_array(),
                                hue,
                                cover: cover + 2. + tip * 2.,
                            });
                        }
                    }
                    indices.extend([index, index + 2, index + 1, index + 1, index + 2, index + 3]);
                }
            }
        }
    }
    (v, indices)
}

const SECTORS: usize = 16;
// Invert the angular parameter used for the four sides of a contour.
// All contours share the same radial sector boundaries.
fn phase(x: f32, z: f32) -> f32 {
    let m = x.abs().max(z.abs());
    if m == 0. {
        return 0.;
    }
    let (side, t) = if x == m {
        (0., z)
    } else if z == m {
        (1., -x)
    } else if x == -m {
        (2., -z)
    } else {
        (3., x)
    };
    (side + 0.5 + 0.5 * t / m) * (SECTORS / 4) as f32
}

struct Bounds {
    lo: Vec3,
    hi: Vec3,
}

impl Bounds {
    fn empty() -> Self {
        Self {
            lo: Vec3::splat(f32::INFINITY),
            hi: Vec3::splat(f32::NEG_INFINITY),
        }
    }
    fn intersects(&self, frustum: &CullingFrustum) -> bool {
        frustum.intersects_aabb(self.lo, self.hi)
    }
}

// One wedge can span two kilometres in depth. Its enclosing box may
// overlap a narrow lens even when the entire wedge lies outside it.
// Split the ordered stream on whole quads, keeping one draw per wedge.
const BAND_INDICES: usize = 6 * 192;

struct Sector {
    bounds: Bounds,
    bands: Vec<Bounds>,
    start: u32,
    end: u32,
    base: i32,
}

impl Sector {
    fn visible_range(&self, frustum: &CullingFrustum) -> Option<Range<u32>> {
        if !self.bounds.intersects(frustum) {
            return None;
        }
        let mut bands = self
            .bands
            .iter()
            .enumerate()
            .filter(|(_, b)| b.intersects(frustum));
        let (first, _) = bands.next()?;
        let last = bands.next_back().map_or(first, |(k, _)| k);
        let at = |i| self.start + (i * BAND_INDICES) as u32;
        Some(at(first)..at(last + 1).min(self.end))
    }
}

fn partition(v: &[Sample], i: &mut [u32]) -> [Sector; SECTORS] {
    let mut list: [Vec<u32>; SECTORS] = std::array::from_fn(|_| Vec::new());
    // Reverse the order of whole quads within each sector, including
    // individual trees at the same contour. Preserve triangle winding
    // and the shared diagonal. Bounds refer to the final stream.
    for q in i.as_chunks::<6>().0.iter().rev() {
        let a = v[q[0] as usize].p;
        let b = v[q[1] as usize].p;
        let bin = phase(a[0] + b[0], a[2] + b[2]) as usize % SECTORS;
        list[bin].extend_from_slice(q);
    }
    let mut start = 0;
    std::array::from_fn(|bin| {
        let end = start + list[bin].len();
        i[start..end].copy_from_slice(&list[bin]);
        // The vertex shader rotates whole crowns around their planted
        // centre. Include the most asymmetric planted silhouette (0.674
        // of a full span) and coordinate quantisation.
        let margin = glam::vec3(16.2, 0.01, 16.2);
        let mut bounds = Bounds::empty();
        let bands = list[bin]
            .chunks(BAND_INDICES)
            .map(|indices| {
                let mut band = Bounds::empty();
                for &idx in indices {
                    let p = Vec3::from(v[idx as usize].p);
                    band.lo = band.lo.min(p);
                    band.hi = band.hi.max(p);
                }
                band.lo -= margin;
                band.hi += margin;
                bounds.lo = bounds.lo.min(band.lo);
                bounds.hi = bounds.hi.max(band.hi);
                band
            })
            .collect();
        let s = Sector {
            bounds,
            bands,
            base: 0,
            start: start as u32,
            end: end as u32,
        };
        start = end;
        s
    })
}

// Use local 16-bit indices when all wedges fit. Four unique vertices
// per crown and at most one terrain grid per sector bound the count.
fn pack(v: &[Sample], indices: &[u32], sectors: &mut [Sector; SECTORS]) -> (Vec<Packed>, Vec<u16>) {
    let mut vertices = Vec::with_capacity(v.len());
    let mut local = Vec::with_capacity(indices.len());
    let mut seen = vec![usize::MAX; v.len()];
    for s in sectors {
        let base = vertices.len();
        s.base = base as i32;
        for &idx in &indices[s.start as usize..s.end as usize] {
            let id = idx as usize;
            if seen[id] == usize::MAX || seen[id] < base {
                seen[id] = vertices.len();
                vertices.push(Packed::from(v[id]));
            }
            local.push(u16::try_from(seen[id] - base).expect("distant forest sector overflow"));
        }
    }
    (vertices, local)
}

fn visible(
    sectors: &[Sector; SECTORS],
    eye: Vec3,
    vp: Mat4,
    mut emit: impl FnMut(Range<u32>, i32),
) {
    if eye.x.abs().max(eye.z.abs()) >= EDGE || vp.row(3).truncate().length_squared() < 0.5 {
        return;
    }
    let mut frustum = CullingFrustum::from_view_proj(vp);
    // Clip the backdrop against all view planes except the foreground far plane.
    frustum.planes[5] = frustum.planes[4];
    let origin = phase(eye.x, eye.z);
    // The azimuth along a ray from the eye moves monotonically away from
    // the eye's own azimuth. Reverse the original painter order including
    // ties, so a ray crossing a radial boundary sees the same winner.
    let mut order: [(f32, usize); SECTORS] = std::array::from_fn(|i| {
        let d = (origin - i as f32 - 0.5).abs();
        (d.min(SECTORS as f32 - d), i)
    });
    order.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    for (_, i) in order.into_iter().rev() {
        let s = &sectors[i];
        if let Some(range) = s.visible_range(&frustum) {
            emit(range, s.base);
        }
    }
}

pub(super) struct Horizon {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    format: wgpu::IndexFormat,
    sectors: [Sector; SECTORS],
}
impl Horizon {
    pub fn new(
        device: &wgpu::Device,
        q: &wgpu::Queue,
        shade_map: &wgpu::Texture,
        f: ForestSettings,
    ) -> Self {
        let (v, mut i) = mesh(f);
        shade::upload(q, shade_map, &v);
        let mut sectors = partition(&v, &mut i);

        let upload = |contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Distant forest ridges"),
                contents,
                usage,
            })
        };
        let compact = sectors.iter().all(|s| (s.end - s.start) / 6 * 4 <= 65536);
        let (vertices, indices, format) = if compact {
            let (v, i) = pack(&v, &i, &mut sectors);
            (
                v,
                upload(bytemuck::cast_slice(&i), wgpu::BufferUsages::INDEX),
                wgpu::IndexFormat::Uint16,
            )
        } else {
            // Dense, steep settings may exceed a single 16-bit sector.
            // Use the unmodified global indices, retaining every tree.
            (
                v.into_iter().map(Packed::from).collect(),
                upload(bytemuck::cast_slice(&i), wgpu::BufferUsages::INDEX),
                wgpu::IndexFormat::Uint32,
            )
        };
        Self {
            vertices: upload(bytemuck::cast_slice(&vertices), wgpu::BufferUsages::VERTEX),
            indices,
            format,
            sectors,
        }
    }
    pub fn size(&self) -> u64 {
        self.vertices.size() + self.indices.size()
    }
    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        pipeline: &wgpu::RenderPipeline,
        eye: Vec3,
        vp: Mat4,
        stats: &mut ForestStats,
    ) {
        pass.set_pipeline(pipeline);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), self.format);
        visible(&self.sectors, eye, vp, |range, base| {
            let triangles = (range.len() / 3) as u64;
            pass.draw_indexed(range, base, 0..1);
            stats.draws += 1;
            stats.triangles += triangles;
            stats.full_detail_triangles += triangles;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn horizon_matches_rim_and_orders_complete_strips_back_to_front() {
        let f = ForestSettings::default();
        let (v, i) = contours(f);
        assert_eq!(v.len(), RING * (ROWS + 1));
        assert_eq!(i.len(), ROWS * RING * 6);
        for col in 0..RING {
            let [x, y, z] = v[col].p;
            assert_eq!(x.abs().max(z.abs()), EDGE);
            assert!((y - f.ground(x, z)).abs() < 1e-4);
            let mut last = 0.;
            for row in 0..=ROWS {
                let s = v[row * RING + col];
                let p = Vec3::from(s.p);
                let r = vec2(p.x, p.z).length();
                assert!(p.is_finite() && r > last);
                assert!(s.normal[1] > 0. && Vec3::from(s.normal).is_normalized());
                assert!((0.0..=1.0).contains(&s.cover));
                last = r;
            }
            assert!((last - 2580.).abs() < 0.001);
        }
        let mut edges = std::collections::BTreeMap::new();
        for (row, strip) in i.as_chunks::<{ RING * 6 }>().0.iter().rev().enumerate() {
            for tri in strip.as_chunks::<3>().0 {
                for j in 0..3 {
                    let a = tri[j] as usize;
                    let b = tri[(j + 1) % 3] as usize;
                    assert!((row..=row + 1).contains(&(a / RING)));
                    *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
                }
            }
        }
        for ((a, b), count) in edges {
            let rim = b < RING || a >= ROWS * RING;
            assert_eq!(count, if rim { 1 } else { 2 });
        }
    }

    #[test]
    fn sector_culling_preserves_the_mesh_and_ignores_only_the_far_plane() {
        let (v, mut i) = mesh(ForestSettings::default());
        let mut sectors = partition(&v, &mut i);
        let (packed, local) = pack(&v, &i, &mut sectors);
        let bytes = packed.len() * std::mem::size_of::<Packed>() + local.len() * 2;
        println!(
            "Horizon: {} vertices, {} indices, {bytes} bytes",
            packed.len(),
            local.len()
        );
        assert_eq!(local.len(), i.len());
        assert!(bytes < 7 * 1024 * 1024, "{bytes} bytes");
        assert_eq!(sectors[0].start, 0);
        assert_eq!(sectors.last().unwrap().end as usize, i.len());
        for (bin, s) in sectors.iter().enumerate() {
            if bin > 0 {
                assert_eq!(s.start, sectors[bin - 1].end);
            }
            for j in s.start as usize..s.end as usize {
                let src = v[i[j] as usize];
                let dst = &packed[s.base as usize + local[j] as usize];
                assert_eq!(
                    bytemuck::bytes_of(dst),
                    bytemuck::bytes_of(&Packed::from(src))
                );
                let p = Vec3::from(src.p);
                let band = &s.bands[(j - s.start as usize) / BAND_INDICES];
                assert!(s.bounds.lo.cmple(p).all() && s.bounds.hi.cmpge(p).all());
                assert!(band.lo.cmple(p).all() && band.hi.cmpge(p).all());
                let a = phase(p.x, p.z);
                let d = (a - bin as f32 - 0.5).abs();
                assert!(d.min(SECTORS as f32 - d) < 0.5001);
            }
        }
        // A narrow lens can intersect disjoint bands. Keep every
        // intersecting band and never trim a triangle or switch bases.
        let mut clipped = 0;
        for yaw in [0., 0.63, 1.4, 2.8, 4.2] {
            let vp = Mat4::perspective_rh(0.17, 1.77, 0.1, 100.) * Mat4::from_rotation_y(yaw);
            let mut frustum = CullingFrustum::from_view_proj(vp);
            frustum.planes[5] = frustum.planes[4];
            for s in &sectors {
                let range = s.visible_range(&frustum);
                for (j, b) in s.bands.iter().enumerate() {
                    if b.intersects(&frustum) {
                        let a = s.start + (j * BAND_INDICES) as u32;
                        let z = (a + BAND_INDICES as u32).min(s.end);
                        let r = range.as_ref().unwrap();
                        assert!(r.start <= a && r.end >= z);
                        assert_eq!((r.start % 6, r.end % 6), (0, 0));
                    }
                }
                if s.bounds.intersects(&frustum) && range != Some(s.start..s.end) {
                    clipped += 1;
                }
            }
        }
        assert!(clipped > 0);
        let count = |eye, vp| {
            let mut n = 0;
            visible(&sectors, eye, vp, |r, _| n += r.len());
            n
        };
        let vp = |far| Mat4::perspective_rh(0.7, 1.77, 0.1, far);
        let n = count(Vec3::ZERO, vp(100.));
        assert!(n > 0 && n < i.len() / 2);
        assert_eq!(n, count(Vec3::ZERO, vp(4000.)));
        assert_eq!(0, count(Vec3::X * EDGE, vp(500.)));
        assert_eq!(
            0,
            count(
                Vec3::ZERO,
                Mat4::orthographic_rh(-600., 600., -600., 600., 0.1, 4000.)
            )
        );
    }

    #[test]
    fn foreground_cutouts_precede_their_supporting_ground_in_every_sector() {
        let (v, mut indices) = mesh(ForestSettings::default());
        let original = indices.clone();
        let sectors = partition(&v, &mut indices);
        // Consume each bin backwards as the original generator walks
        // the layers, including cross-sector crowns near the four seams.
        let mut next = sectors.each_ref().map(|s| s.end as usize);
        for quad in original.as_chunks::<6>().0 {
            let a = Vec3::from(v[quad[0] as usize].p);
            let b = Vec3::from(v[quad[1] as usize].p);
            let center = (a + b) * 0.5;
            let k = phase(center.x, center.z) as usize % SECTORS;
            next[k] -= 6;
            assert_eq!(&indices[next[k]..next[k] + 6], quad);
        }
        for (start, s) in next.into_iter().zip(&sectors) {
            assert_eq!(start, s.start as usize);
        }
        for eye in [Vec3::ZERO, Vec3::new(-238., 70., 119.), Vec3::X * 330.] {
            let origin = phase(eye.x, eye.z);
            let mut last = 0.;
            let mut count = 0;
            let vp = Mat4::perspective_rh(1.3, 1.77, 0.1, 200.) * Mat4::from_translation(-eye);
            visible(&sectors, eye, vp, |r, _| {
                let i = sectors.partition_point(|s| s.end <= r.start);
                let d = (origin - i as f32 - 0.5).abs();
                let distance = d.min(SECTORS as f32 - d);
                assert!(distance >= last);
                last = distance;
                count += 1;
            });
            assert!(count > 1);
        }
    }

    #[test]
    fn skyline_uses_the_crown_span_instead_of_the_thinned_row_spacing() {
        let p = |d: f32, y: f32| Vec3::new(d, y, 0.);
        let mid = p(2000., 160.);
        assert!(crest(p(1950., 150.), mid, p(2050., 151.)));
        assert!(crest(p(1950., 156.), mid, p(2050., 162.)));
        assert!(!crest(p(1950., 164.), mid, p(2050., 164.)));
        assert!(!crest(p(1950., 140.), mid, p(2050., 175.)));
        assert!(!crest(p(1950., 168.), mid, p(2050., 148.)));
        assert_eq!(spacing(0., true), spacing(0., false));
        assert!(spacing(2200., true) < 7.1);
        assert!(spacing(2200., false) > 4. * spacing(2200., true));
    }

    #[test]
    fn adaptive_spacing_adds_detail_only_where_exposed() {
        let a = Sample {
            p: [0., 0., 500.],
            normal: [0., 1., 0.],
            cover: 1.,
            hue: 0.,
        };
        for (h, n) in [(-14., 1), (8., 2), (16., 4), (35., 8)] {
            let b = Sample {
                p: [0., h, 520.],
                ..a
            };
            assert_eq!(levels(a, b), n);
            assert_eq!(
                levels(Sample { cover: 0., ..a }, Sample { cover: 0., ..b }),
                0
            );
        }
    }

    #[test]
    fn packed_vertices_preserve_the_rim_and_material_flags() {
        assert_eq!(std::mem::size_of::<Packed>(), 12);
        let (vertices, _) = mesh(ForestSettings::default());
        for (i, s) in vertices.into_iter().enumerate() {
            let packed = Packed::from(s);
            let unpacked = packed.xz.map(|x| x as f32 / 12.);
            assert!((packed.height as f32 / 56. - s.p[1]).abs() < 0.009);
            assert!((packed.hue as f32 / 2048. - s.hue).abs() < 0.00025);
            let cover = packed.data[3] as f32 / 51.;
            assert_eq!(cover > 1.5, s.cover >= 2.);
            assert_eq!(cover > 3.5, s.cover >= 4.);
            assert!((cover - s.cover).abs() <= 0.01);
            for (p, q) in [(s.p[0], unpacked[0]), (s.p[2], unpacked[1])] {
                if i < RING {
                    assert_eq!(p, q);
                }
                assert!((p - q).abs() < 0.042);
            }
        }
    }

    #[test]
    fn ridge_packing_covers_the_maximum_authored_relief() {
        // Upper bounds from sample() plus the raised canopy and full tree.
        let hill = (2580. * (0.041 + 0.051 + 0.081 * 0.62) + 18.5)
            * ForestSettings {
                relief: 2.,
                ..Default::default()
            }
            .bounded()
            .relief
            .sqrt();
        let top = hill + 6.5 + 18.2;
        for height in [-top, top] {
            let packed = Packed::from(Sample {
                p: [0., height, 0.],
                ..Sample::zeroed()
            });
            assert!((packed.height as f32 / 56. - height).abs() < 0.009);
        }
    }

    #[test]
    fn horizon_feet_match_the_supporting_triangles_even_on_steep_slopes() {
        let (v, indices) = mesh(ForestSettings {
            relief: 1.6,
            ..Default::default()
        });
        let mut row = 0;
        let mut count = 0;
        let mut upper = 0;
        for q in indices.as_chunks::<6>().0 {
            let i = q[0] as usize;
            if i < RING * (ROWS + 1) {
                row = i / RING - 1;
                continue;
            }
            let bottom = Vec3::from(v[i].p);
            let top = Vec3::from(v[i + 1].p);
            let foot = bottom.lerp(top, ROOT_UV);
            let col = (phase(foot.x, foot.z) * RING as f32 / SECTORS as f32) as usize % RING;
            let a = row * RING + col;
            let b = row * RING + (col + 1) % RING;
            let [a, b, c, d] = [a, b, a + RING, b + RING].map(|index| Vec3::from(v[index].p));
            let xz = |p: Vec3| vec2(p.x, p.z);
            let side = |p| xz(b - c).perp_dot(xz(p - c));
            let tip = if side(foot) * side(a) >= 0. {
                a
            } else {
                upper += 1;
                d
            };
            let n = (b - c).cross(tip - c);
            let error = (foot - c).dot(n) / n.y;
            assert!(error.abs() < 0.002, "floating foot at {foot:?}: {error}");
            count += 1;
        }
        assert_eq!(count * 4, v.len() - RING * (ROWS + 1));
        assert!(upper > 100 && count - upper > 100);
    }

    #[test]
    fn distant_crowns_follow_the_terrain_and_do_not_mix_materials() {
        let (samples, indices) = mesh(ForestSettings::default());
        let limit = (ROWS + 1) * RING;
        assert!(samples.len() > limit);
        assert!(indices.len() <= 6 * ROWS * RING + (samples.len() - limit) * 3);
        for pair in samples[limit..].as_chunks::<2>().0 {
            let [a, b] = *pair;
            assert!((2.0..=3.0).contains(&a.cover));
            assert!((4.0..=5.0).contains(&b.cover));
            assert_eq!(a.p[0], b.p[0]);
            assert_eq!(a.p[2], b.p[2]);
            assert!(b.p[1] >= a.p[1] && b.p[1] - a.p[1] <= 18.21);
            assert_eq!(a.hue, b.hue);
        }
        for quad in samples[limit..].as_chunks::<4>().0 {
            assert_eq!(quad[0].p, quad[2].p);
            assert_eq!(quad[1].p, quad[3].p);
            assert_eq!(quad[0].hue, -quad[2].hue);
            assert!(quad[0].hue < 0. && quad[2].hue < 11.95);
            let cover = quad[0].cover - 2.;
            let span = quad[1].p[1] - quad[0].p[1];
            let height = (span * (1. - ROOT_UV) + 1.9 * cover) / 0.905;
            assert!((8.5..=18.21).contains(&height));
            assert!(quad.iter().all(|v| v.normal == quad[0].normal));
        }
        for tri in indices.as_chunks::<3>().0 {
            assert!(tri.iter().all(|&id| (id as usize) < samples.len()));
            let crown = tri[0] as usize >= limit;
            assert!(tri.iter().all(|&id| ((id as usize) >= limit) == crown));
        }
        let (bare, i) = mesh(ForestSettings {
            density: 0.,
            ..Default::default()
        });
        assert_eq!(bare.len(), limit);
        assert_eq!(i.len(), ROWS * RING * 6);
    }

    #[test]
    fn relief_and_canopy_respect_authored_density_and_seed() {
        let f = ForestSettings {
            density: 0.,
            relief: 0.,
            ..Default::default()
        };
        for col in 0..RING {
            let s = sample(f, col, 32);
            assert_eq!(s.cover, 0.);
            assert_eq!(s.p[1], 0.);
        }
        let a = ForestSettings::default();
        let b = ForestSettings {
            seed: a.seed + 1,
            ..a
        };
        assert_ne!(sample(a, 0, 32).p, sample(b, 0, 32).p);
        assert_eq!(
            sample(a, 10, 32).p,
            sample(
                ForestSettings {
                    wind: 0.,
                    rain: 1.,
                    ..a
                },
                10,
                32
            )
            .p
        );
    }
}
