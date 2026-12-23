use crate::shadow_atlas::{
    AtlasRect, ShadowAtlas, ShadowAtlasConfig, ShadowAtlasError, ShadowRequest, ShadowTileKey,
};
use glam::{Mat4, Vec3};
use std::collections::HashMap;

pub(super) const SLOTS: usize = 4;
pub(super) const MAX_JOBS: usize = SLOTS * 6;

/// One projection vector, one filter vector and four vec4s per face.
/// Uniform array strides are multiples of 16 even when glam uses scalar math.
pub(super) type Table = [[[f32; 4]; 2 + 4 * 6]; SLOTS];

/// 16 MiB of Depth32Float. The default four camera slots fit in any mix.
pub fn atlas_config() -> ShadowAtlasConfig {
    ShadowAtlasConfig {
        atlas_size: 2048,
        max_tile_size: 512,
        tile_gutter: 1,
        ..ShadowAtlasConfig::default()
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Shape {
    Point,
    /// Unit is radians from the axis (half angles). The direction points out.
    Spot {
        direction: Vec3,
        inner_radians: f32,
        outer_radians: f32,
    },
}

#[derive(Clone, Copy, Debug)]
pub enum Filter {
    Hard,
    Balanced,
    High,
}

impl Filter {
    fn taps(self) -> f32 {
        match self {
            Self::Hard => 0.0,
            Self::Balanced => 8.0,
            Self::High => 16.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Light {
    pub id: u64,
    pub position: Vec3,
    pub range: f32,
    pub shape: Shape,
    /// World-space emitter radius. Zero selects a single comparison.
    pub radius: f32,
    /// Requested square tile edge including the gutter. Zero disables the map.
    pub resolution: u32,
    pub priority: f32,
    pub filter: Filter,
    /// +X, -X, +Y, -Y, +Z, -Z. A spot uses index zero.
    pub caster_revisions: [u64; 6],
}

impl Light {
    pub fn new(id: u64, position: Vec3, range: f32, shape: Shape) -> Self {
        Self {
            id,
            position,
            range,
            shape,
            radius: 0.08,
            resolution: if matches!(shape, Shape::Point) {
                256
            } else {
                512
            },
            priority: 1.0,
            filter: Filter::Balanced,
            caster_revisions: [0; 6],
        }
    }

    fn validated(mut self) -> Option<Self> {
        if !self.position.is_finite() || !self.range.is_finite() || self.range < 0.001 {
            return None;
        }
        self.radius = self.radius.max(0.0).min(self.range);
        if !self.priority.is_finite() {
            self.priority = 0.0;
        }
        if let Shape::Spot {
            direction,
            inner_radians,
            outer_radians,
        } = &mut self.shape
        {
            *direction = direction.try_normalize()?;
            if !inner_radians.is_finite() || !outer_radians.is_finite() {
                return None;
            }
            *outer_radians = outer_radians.clamp(0.017453293, 1.5358897); // 1..88 degrees
            *inner_radians = inner_radians.clamp(0.0, *outer_radians - 0.001);
        }
        Some(self)
    }

    fn faces(self) -> usize {
        if matches!(self.shape, Shape::Point) {
            6
        } else {
            1
        }
    }

    fn key(self, face: usize) -> ShadowTileKey {
        match self.shape {
            Shape::Point => ShadowTileKey::point_face(self.id, face as u8),
            Shape::Spot { .. } => ShadowTileKey::spot(self.id),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Budget {
    /// Both limits apply to newly recorded tiles, including tiles with no casters.
    pub max_tiles: usize,
    pub max_texels: u64,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            max_tiles: 6,
            max_texels: 1024 * 1024,
        }
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    pub reused_tiles: usize,
    pub rendered_tiles: usize,
    pub rendered_texels: u64,
    pub deferred_tiles: usize,
    pub allocation_failures: usize,
    /// Bit i is set only if camera slot i can sample every required face.
    pub ready_mask: u8,
}

/// Only inputs to depth rasterization belong here. In particular, changing
/// emitter radius, photometry, priority or inner cone keeps the depth map.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stamp {
    position: Vec3,
    range: f32,
    axis: Vec3,
    tan_half_fov: f32,
    casters: u64,
}

impl Stamp {
    fn new(light: Light, face: usize) -> Self {
        const AXES: [Vec3; 6] = [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ];
        let (axis, tan_half_fov) = match light.shape {
            Shape::Point => (AXES[face], 1.0),
            Shape::Spot {
                direction,
                outer_radians,
                ..
            } => (direction, outer_radians.tan()),
        };
        Self {
            position: light.position,
            range: light.range,
            axis,
            tan_half_fov,
            casters: light.caster_revisions[face],
        }
    }

    fn basis(self) -> (Vec3, Vec3) {
        let seed = if self.axis.y.abs() > 0.99 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let right = self.axis.cross(seed).normalize();
        (right, right.cross(self.axis))
    }

    fn clip(self, near: f32) -> Mat4 {
        let (_, up) = self.basis();
        Mat4::perspective_rh(2.0 * self.tan_half_fov.atan(), 1.0, near, self.range)
            * Mat4::look_to_rh(self.position, self.axis, up)
    }
}

pub(super) struct Job {
    pub key: ShadowTileKey,
    stamp: Stamp,
    pub rect: AtlasRect,
    pub clip: [[f32; 4]; 4],
}

pub(super) struct Plan {
    pub table: Table,
    pub jobs: Vec<Job>,
    pub report: Report,
}

pub(super) struct Cache {
    atlas: ShadowAtlas,
    rendered: HashMap<ShadowTileKey, Stamp>,
}

impl Cache {
    pub fn new(config: ShadowAtlasConfig) -> Result<Self, ShadowAtlasError> {
        Ok(Self {
            atlas: ShadowAtlas::new(config)?,
            rendered: HashMap::new(),
        })
    }

    pub fn invalidate(&mut self) {
        self.rendered.clear();
        self.atlas.mark_all_dirty();
    }

    fn reserve(&mut self, light: Light) -> bool {
        let size = self.atlas.quantize_tile_size(light.resolution);
        let resident = (0..light.faces()).all(|face| {
            self.atlas
                .get(light.key(face))
                .is_some_and(|tile| tile.rect.size == size)
        });
        // A failed multi-face resize may have evicted existing tiles. Stage
        // changes only on misses so a failed request cannot discard good maps.
        let mut staged = (!resident).then(|| self.atlas.clone());
        let atlas = staged.as_mut().unwrap_or(&mut self.atlas);
        let ok = if light.faces() == 6 {
            atlas
                .allocate_point_cubemap(light.id, size, light.priority, false)
                .is_ok()
        } else {
            atlas
                .allocate(ShadowRequest::new(
                    light.key(0),
                    size,
                    light.priority,
                    false,
                ))
                .is_ok()
        };
        if ok && let Some(next) = staged {
            self.atlas = next;
        }
        ok
    }

    pub fn plan(&mut self, lights: &[Light], budget: Budget) -> Plan {
        self.atlas.begin_frame();
        let config = self.atlas.config();
        let mut plan = Plan {
            jobs: Vec::new(),
            table: [[[0.0; 4]; 26]; SLOTS],
            report: Report::default(),
        };
        let mut requests = Vec::with_capacity(SLOTS);
        for (slot, light) in lights.iter().take(SLOTS).enumerate() {
            let Some(light) = light.validated() else {
                continue;
            };
            let entry = &mut plan.table[slot];
            let near = (light.range * 0.001).min(0.05);
            entry[0] = [
                near,
                light.range,
                light.radius,
                1.0 / config.atlas_size as f32,
            ];
            let (outer, inner) = match light.shape {
                Shape::Point => (-1.0, -1.0),
                Shape::Spot {
                    direction,
                    inner_radians,
                    outer_radians,
                } => {
                    // Keep the cone even when no tile is ready.
                    entry[4] = direction.extend(0.0).to_array();
                    (outer_radians.cos(), inner_radians.cos())
                }
            };
            entry[1] = [outer, inner, -1.0, Stamp::new(light, 0).tan_half_fov];
            if light.resolution != 0 && !lights[..slot].iter().any(|other| other.id == light.id) {
                requests.push((slot, light));
            }
        }
        requests.sort_by(|a, b| b.1.priority.total_cmp(&a.1.priority));
        // Repacking can move *earlier* allocations. Resolve final rectangles
        // only after every allocator operation has completed.
        requests.retain(|&(_, light)| {
            let ok = self.reserve(light);
            plan.report.allocation_failures += usize::from(!ok);
            ok
        });
        self.rendered
            .retain(|key, _| self.atlas.get(*key).is_some_and(|tile| !tile.dirty));

        for (slot, light) in requests {
            let entry = &mut plan.table[slot];
            let mut complete = true;
            for face in 0..light.faces() {
                let key = light.key(face);
                let Some(tile) = self.atlas.get(key) else {
                    complete = false;
                    plan.report.allocation_failures += 1;
                    break;
                };
                let stamp = Stamp::new(light, face);
                let edge = tile.rect.size - config.tile_gutter * 2;
                let (right, up) = stamp.basis();
                let base = 2 + face * 4;
                entry[base] = (right / stamp.tan_half_fov).extend(0.0).to_array();
                entry[base + 1] = (-up / stamp.tan_half_fov).extend(0.0).to_array();
                entry[base + 2] = stamp
                    .axis
                    .extend(2.0 * stamp.tan_half_fov / edge as f32)
                    .to_array();
                entry[base + 3] = tile.uv_rect.to_array();

                if self.rendered.get(&key) == Some(&stamp) {
                    plan.report.reused_tiles += 1;
                    continue;
                }
                let cost = u64::from(edge).pow(2);
                if plan.jobs.len() >= budget.max_tiles
                    || cost > budget.max_texels - plan.report.rendered_texels
                {
                    plan.report.deferred_tiles += 1;
                    complete = false;
                    continue;
                }
                plan.report.rendered_texels += cost;
                plan.jobs.push(Job {
                    key,
                    stamp,
                    rect: AtlasRect {
                        x: tile.rect.x + config.tile_gutter,
                        y: tile.rect.y + config.tile_gutter,
                        size: edge,
                    },
                    clip: stamp.clip(entry[0][0]).to_cols_array_2d(),
                });
            }
            if complete {
                plan.report.ready_mask |= 1 << slot;
                entry[1][2] = light.filter.taps();
            }
        }
        plan.report.rendered_tiles = plan.jobs.len();
        plan
    }

    /// Called only after every job has been encoded, including clear-only jobs.
    pub fn recorded(&mut self, plan: &Plan) {
        for job in &plan.jobs {
            self.atlas.mark_clean(job.key);
            self.rendered.insert(job.key, job.stamp);
        }
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
