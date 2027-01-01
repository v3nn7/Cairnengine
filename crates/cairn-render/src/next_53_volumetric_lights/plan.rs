use crate::CameraUniform;
use bytemuck::{Pod, Zeroable};
use cairn_scene::{LightKind, Scene};
use glam::{Mat4, Vec2, Vec3, Vec4};

pub const SLOTS: usize = 4;
const MIN_STEPS: u32 = 2;
const MAX_STEPS: u32 = 32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Off,
    Point,
    /// World-space emission direction and half-angles in radians.
    Spot {
        axis: Vec3,
        inner: f32,
        outer: f32,
    },
}

/// The same first four visible non-directional entities as CameraUniform.
/// Zero-intensity lights occupy slots. Override the returned shapes as needed.
pub fn scene_shapes(scene: &Scene) -> [Shape; SLOTS] {
    let mut out = [Shape::Off; SLOTS];
    let sources = scene.entities.iter().filter_map(|e| {
        let kind = e.light.as_ref()?.kind;
        (kind != LightKind::Directional && scene.is_effectively_visible(e.id))
            .then_some((e.id, kind))
    });
    for (shape, (id, kind)) in out.iter_mut().zip(sources) {
        *shape = if kind == LightKind::Spot {
            Shape::Spot {
                axis: scene
                    .world_matrix(id)
                    .transform_vector3(Vec3::NEG_Z)
                    .normalize_or_zero(),
                inner: 25_f32.to_radians(),
                outer: 35_f32.to_radians(),
            }
        } else {
            Shape::Point
        };
    }
    out
}

#[derive(Clone, Copy, Debug)]
pub struct Budget {
    pub max_lights: u32,
    /// Per light and pixel. Below two disables the pass, above 32 is clamped.
    pub max_steps: u32,
    /// Hard ceiling on sum of scissor area times steps, per view.
    pub max_samples: u64,
    pub max_distance_m: f32,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            max_lights: 4,
            max_steps: 12,
            max_samples: 24_000_000,
            max_distance_m: 64.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub draws: u32,
    /// Indexed by original camera slot, including skipped slots.
    pub steps: [u32; SLOTS],
    pub sample_bound: u64,
    pub budget_drops: u32,
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Zeroable, Pod)]
pub(super) struct Lamp {
    position_range: [f32; 4],
    power_inner: [f32; 4],
    axis_outer: [f32; 4],
    steps: [u32; 4],
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Zeroable, Pod)]
pub(super) struct Uniform {
    inverse: [[f32; 4]; 4],
    eye_end: [f32; 4],
    lamps: [Lamp; SLOTS],
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Draw {
    pub slot: u32,
    pub rect: [u32; 4],
    priority: f32,
}

impl Draw {
    fn pixels(self) -> u64 {
        u64::from(self.rect[2]) * u64::from(self.rect[3])
    }
}

#[derive(Debug)]
pub struct Frame {
    pub(super) uniform: Uniform,
    pub(super) draws: [Draw; SLOTS],
    pub(super) size: [u32; 2],
    report: Report,
}

impl Frame {
    pub fn report(&self) -> Report {
        self.report
    }

    /// No allocation or GPU work for a disabled view, invalid input or empty budget.
    /// Denser air than the clear-weather default, for example fog during rain.
    pub fn with_density(mut self, factor: f32) -> Self {
        let factor = if factor.is_finite() {
            factor.clamp(0., 20.)
        } else {
            1.
        };
        for lamp in &mut self.uniform.lamps {
            for c in &mut lamp.power_inner[..3] {
                *c *= factor;
            }
        }
        self
    }
    pub fn plan(
        camera: &CameraUniform,
        shapes: [Shape; SLOTS],
        size: [u32; 2],
        budget: Budget,
    ) -> Option<Self> {
        let eye = Vec4::from_array(camera.camera_pos).truncate();
        let vp = Mat4::from_cols_array_2d(&camera.view_proj);
        let inv = Mat4::from_cols_array_2d(&camera.inv_view_proj);
        let far = budget.max_distance_m;
        let count = camera.debug_flags[1];
        let valid_matrix = |m: Mat4| {
            let det = m.determinant();
            m.is_finite() && det.is_finite() && det != 0.0
        };
        if camera.debug_flags[0] != 0.0
            || !count.is_finite()
            || count < 1.0
            || !eye.is_finite()
            || !valid_matrix(vp)
            || !valid_matrix(inv)
            || !far.is_finite()
            || far <= 0.0
            || size.iter().any(|&n| n == 0 || n > 65535)
            || budget.max_lights == 0
            || budget.max_steps < MIN_STEPS
            || budget.max_samples == 0
        {
            return None;
        }

        let mut frame = Self {
            uniform: Uniform {
                inverse: camera.inv_view_proj,
                eye_end: eye.extend(far).to_array(),
                lamps: [Lamp::zeroed(); SLOTS],
            },
            size,
            draws: [Draw::default(); SLOTS],
            report: Report::default(),
        };
        let mut candidates = [Draw::default(); SLOTS];
        let mut active = 0;
        for (i, shape) in shapes.into_iter().take(count as usize).enumerate() {
            let Some(lamp) = Lamp::new(
                camera.point_light_pos[i],
                camera.point_light_color[i],
                shape,
            ) else {
                continue;
            };
            let pos = Vec4::from_array(lamp.position_range).truncate();
            let range = lamp.position_range[3];
            let d2 = (pos - eye).length_squared();
            if !d2.is_finite() || d2.sqrt() >= far + range {
                continue;
            }
            let (lo, hi) = lamp.bounds(pos, range);
            let Some(rect) = scissor(vp, lo, hi, size) else {
                continue;
            };
            let rgb = Vec4::from_array(lamp.power_inner).truncate();
            let priority = rgb.dot(Vec3::new(0.2126, 0.7152, 0.0722)) / d2.max(0.01);
            frame.uniform.lamps[i] = lamp;
            candidates[active] = Draw {
                slot: i as u32,
                rect,
                priority,
            };
            active += 1;
        }
        let ranked = &mut candidates[..active];
        ranked.sort_unstable_by(|a, b| b.priority.total_cmp(&a.priority).then(a.slot.cmp(&b.slot)));
        let mut remaining = budget.max_samples;
        let mut n = 0;
        for draw in ranked.iter().copied() {
            let cost = draw.pixels() * u64::from(MIN_STEPS);
            if n >= budget.max_lights as usize || cost > remaining {
                continue;
            }
            frame.draws[n] = draw;
            n += 1;
            frame.report.steps[draw.slot as usize] = MIN_STEPS;
            remaining -= cost;
        }
        if n == 0 {
            return None;
        }
        // Reserve the minimum for every selected light first. Then top up
        // round-robin so one large bright light cannot take all extra samples.
        for _ in MIN_STEPS..budget.max_steps.min(MAX_STEPS) {
            for draw in &frame.draws[..n] {
                if draw.pixels() <= remaining {
                    remaining -= draw.pixels();
                    frame.report.steps[draw.slot as usize] += 1;
                }
            }
        }
        for (lamp, steps) in frame.uniform.lamps.iter_mut().zip(frame.report.steps) {
            lamp.steps[0] = steps;
        }
        frame.report.draws = n as u32;
        frame.report.sample_bound = budget.max_samples - remaining;
        frame.report.budget_drops = (active - n) as u32;
        Some(frame)
    }
}

impl Lamp {
    fn new(position_range: [f32; 4], color: [f32; 4], shape: Shape) -> Option<Self> {
        let p = Vec4::from_array(position_range);
        let c = Vec4::from_array(color);
        let power = c.truncate().max(Vec3::ZERO) * c.w;
        if !p.is_finite()
            || p.w <= 0.0
            || p.w > 100_000.0
            || !c.is_finite()
            || !power.is_finite()
            || power.max_element() <= 0.0
            || power.max_element() > 1.0e10
        {
            return None;
        }
        let (axis, inner, outer) = match shape {
            Shape::Off => return None,
            Shape::Point => (Vec3::ZERO, 1.0, -1.0),
            Shape::Spot { axis, inner, outer } => {
                if !(0.0 <= inner && inner < outer && outer < std::f32::consts::FRAC_PI_2)
                    || inner.cos() <= outer.cos()
                {
                    return None;
                }
                (axis.try_normalize()?, inner.cos(), outer.cos())
            }
        };
        Some(Self {
            position_range,
            power_inner: power.extend(inner).to_array(),
            axis_outer: axis.extend(outer).to_array(),
            steps: [0; 4],
        })
    }

    /// Axis-aligned support of the spherical sector, including its apex.
    fn bounds(self, pos: Vec3, range: f32) -> (Vec3, Vec3) {
        let cos = self.axis_outer[3];
        if cos < 0.0 {
            return (pos - Vec3::splat(range), pos + Vec3::splat(range));
        }
        let sin = (1.0 - cos * cos).sqrt();
        let extent = |u: f32| {
            if u >= cos {
                1.0
            } else {
                (u * cos + sin * (1.0 - u * u).max(0.0).sqrt()).max(0.0)
            }
        };
        let a = Vec4::from_array(self.axis_outer).truncate();
        let support = |v: Vec3| Vec3::new(extent(v.x), extent(v.y), extent(v.z)) * range;
        (pos - support(-a), pos + support(a))
    }
}

/// Project eight corners. A box crossing the eye plane requires a conservative
/// full viewport. No division by negative clip w and no truncated near cones.
fn scissor(vp: Mat4, lo: Vec3, hi: Vec3, [width, height]: [u32; 2]) -> Option<[u32; 4]> {
    let mut min = Vec2::ONE;
    let mut max = Vec2::NEG_ONE;
    let mut behind = false;
    let mut planes = 0x3fu8;
    for x in [lo.x, hi.x] {
        for y in [lo.y, hi.y] {
            for z in [lo.z, hi.z] {
                let p = vp * Vec4::new(x, y, z, 1.0);
                if !p.is_finite() {
                    return None;
                }
                let outside = [
                    p.x < -p.w,
                    p.x > p.w,
                    p.y < -p.w,
                    p.y > p.w,
                    p.z < 0.0,
                    p.z > p.w,
                ];
                for (i, flag) in outside.into_iter().enumerate() {
                    if !flag {
                        planes &= !(1 << i);
                    }
                }
                if p.w <= 1e-6 {
                    behind = true;
                    continue;
                }
                let ndc = Vec2::new(p.x, -p.y) / p.w;
                min = min.min(ndc);
                max = max.max(ndc);
            }
        }
    }
    if planes != 0 {
        return None;
    }
    if behind {
        return Some([0, 0, width, height]);
    }
    let scale = 0.5 * Vec2::new(width as f32, height as f32);
    let start = ((min.max(Vec2::NEG_ONE) + Vec2::ONE) * scale)
        .floor()
        .as_uvec2();
    let end = ((max.min(Vec2::ONE) + Vec2::ONE) * scale).ceil().as_uvec2();
    (start.x < end.x && start.y < end.y)
        .then(|| [start.x, start.y, end.x - start.x, end.y - start.y])
}
