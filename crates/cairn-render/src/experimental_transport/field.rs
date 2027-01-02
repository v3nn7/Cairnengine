//! Lookup in a finished probe grid on the CPU, so that the next sweep can add one more bounce.
//! This is the same interpolation as `transport_diffuse` in `transport.wgsl`.
use super::{Grid, Header, Probe, SIDE};
use glam::{IVec2, UVec3, Vec2, Vec3};

pub(super) struct Field {
    header: Header,
    probes: Vec<Probe>,
}

impl Field {
    pub fn new(grid: &Grid) -> Self {
        Self {
            header: grid.header,
            probes: grid.probes.clone(),
        }
    }

    /// Diffuse irradiance divided by pi on a surface. Black outside the grid and behind walls.
    pub fn diffuse(&self, position: Vec3, normal: Vec3) -> Vec3 {
        let [x, y, z, step] = self.header.origin_step;
        let dims = UVec3::from_slice(&self.header.dimensions_count[..3]);
        let pos = (position - Vec3::new(x, y, z)) / step;
        let last = (dims - UVec3::ONE).as_vec3();
        if pos.cmplt(Vec3::ZERO).any() || pos.cmpgt(last).any() {
            return Vec3::ZERO;
        }
        let cell = pos.floor().as_uvec3().min(dims - UVec3::splat(2));
        let t = pos - cell.as_vec3();
        let squares = normal * normal;
        let (mut sum, mut possible, mut visible) = (Vec3::ZERO, 0.0, 0.0);
        for corner in 0..8u32 {
            let bits = UVec3::new(corner, corner >> 1, corner >> 2) & UVec3::ONE;
            let p = cell + bits;
            let probe = &self.probes[(p.x + dims.x * (p.y + dims.y * p.z)) as usize];
            let w = Vec3::select(bits.cmpeq(UVec3::ZERO), 1.0 - t, t);
            let spatial = w.element_product();
            if spatial <= 0.0 || probe.faces[0][3] < 0.5 {
                continue;
            }
            let delta = pos - p.as_vec3();
            let facing = 0.5 - 0.5 * normal.dot(delta) / delta.length_squared().max(0.01).sqrt();
            let open = 2.0 * probe.faces[0][3] - 1.0;
            let base = spatial * open * (0.05 + 0.95 * facing * facing);
            let weight = base * visibility(probe, delta + 0.04 * normal);
            possible += base;
            visible += weight;
            for axis in 0..3 {
                let face = probe.faces[2 * axis + usize::from(normal[axis] < 0.0)];
                sum += Vec3::from_slice(&face[..3]) * (weight * squares[axis]);
            }
        }
        if possible <= 0.0 {
            return Vec3::ZERO;
        }
        sum / f32::max(visible, 0.05 * possible)
    }
}

fn visibility(probe: &Probe, to_receiver: Vec3) -> f32 {
    let d = to_receiver.length();
    if d < 0.0001 {
        return 1.0;
    }
    let oct = to_receiver / to_receiver.abs().element_sum();
    let mut xy = oct.truncate();
    if oct.z < 0.0 {
        let sign = Vec2::select(xy.cmpge(Vec2::ZERO), Vec2::ONE, Vec2::NEG_ONE);
        xy = (1.0 - Vec2::new(xy.y, xy.x).abs()) * sign;
    }
    let texel = xy * 4.0 + 3.5;
    let base = texel.floor();
    let f = texel - base;
    let tap = |x: i32, y: i32| tap(probe, base.as_ivec2() + IVec2::new(x, y), 0.5 * d);
    let top = tap(0, 0) * (1.0 - f.x) + tap(1, 0) * f.x;
    let bottom = tap(0, 1) * (1.0 - f.x) + tap(1, 1) * f.x;
    top * (1.0 - f.y) + bottom * f.y
}

fn tap(probe: &Probe, mut p: IVec2, distance: f32) -> f32 {
    let end = SIDE as i32 - 1;
    if p.x < 0 || p.x > end {
        p = IVec2::new(p.x.clamp(0, end), end - p.y);
    }
    if p.y < 0 || p.y > end {
        p = IVec2::new(end - p.x, p.y.clamp(0, end));
    }
    let bits = probe.depth[p.x as usize + SIDE * p.y as usize];
    let mean = (bits & 0xffff) as f32 / 65535.0;
    let sigma = (bits >> 16) as f32 / 65535.0;
    let behind = (distance - mean - 0.005).max(0.0);
    let variance = (sigma * sigma).max(0.000025);
    let v = variance / (variance + behind * behind);
    v * v * v
}
