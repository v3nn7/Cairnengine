//! Per-view selection. The engine's LodGroupComponent owns both hysteresis
//! and the transition clock. Only the visible coverage at retarget is extra.
use std::collections::HashMap;

use cairn_components::comp_lod_group::{LodGroupComponent, LodLevel};
use cairn_scene::FlyCamera;
use glam::{Mat4, Vec2, Vec3};

use super::chain::{LEVELS, LodRanges};

const RANKS: u32 = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LodDraw {
    pub level: u8,
    /// Half-open interval in [0, 256], for COVERAGE_LAYOUT.
    pub coverage: [u32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LodChoice {
    target: u8,
    cuts: [u32; LEVELS - 1],
}

impl LodChoice {
    /// Also use for the existing cube / uncooked fallback.
    pub const FULL: Self = Self {
        target: 0,
        cuts: [RANKS; LEVELS - 1],
    };

    /// Hysteretic target, which can differ from the most visible level.
    pub fn target(self) -> u8 {
        self.target
    }

    /// Always emit a disjoint partition of the entire mask. A normal fade has
    /// two draws. A redirect to a third level can temporarily use all three.
    pub fn draws(self) -> impl Iterator<Item = LodDraw> {
        let ends = [0, self.cuts[0], self.cuts[1], RANKS];
        (0..LEVELS).filter_map(move |i| {
            let coverage = [ends[i], ends[i + 1]];
            (coverage[0] < coverage[1]).then_some(LodDraw {
                level: i as u8,
                coverage,
            })
        })
    }

    /// One opaque geometry choice for passes without the coverage shader.
    pub fn dominant(self) -> u8 {
        self.draws()
            .max_by_key(|draw| draw.coverage[1] - draw.coverage[0])
            .unwrap()
            .level
    }
}

struct History {
    mesh_revision: u64,
    group: LodGroupComponent,
    start: [u32; LEVELS - 1],
    visible: LodChoice,
    seen: bool,
}

impl History {
    fn new(mesh_revision: u64, levels: usize) -> Self {
        // Thresholds in viewport heights. The last existing level is a
        // fallback, not a distance cull (visibility is owned by the scene).
        let mut thresholds = [0.28, 0.09, 0.0];
        thresholds[levels - 1] = 0.0;
        let group = LodGroupComponent::new(
            thresholds[..levels]
                .iter()
                .copied()
                .map(LodLevel::new)
                .collect(),
        );
        Self {
            mesh_revision,
            group,
            start: LodChoice::FULL.cuts,
            visible: LodChoice::FULL,
            seen: false,
        }
    }

    fn update(&mut self, height: f32, dt: f32) -> LodChoice {
        if !self.seen {
            self.seen = true;
            let state = self.group.update_screen_height(height, dt);
            // The group is private, enabled and ends at zero.
            let target = state.active_lod.unwrap_or(0) as u8;
            if target != self.visible.target {
                // Restart from the pixels actually shown, including an
                // interrupted fade. Never restart from an invisible endpoint.
                self.start = self.visible.cuts;
            }
            let t = self.group.smoothstep_crossfade_factor();
            let cuts = std::array::from_fn(|i| {
                let end = if i >= target as usize { RANKS } else { 0 };
                let start = self.start[i] as f32;
                (start + t * (end as f32 - start)).round() as u32
            });
            self.visible = LodChoice { target, cuts };
        }
        self.visible
    }
}

/// Keep one per viewport. Entity id, not the mesh path or draw order, owns
/// hysteresis. A new camera identity or projection kind starts from scratch.
#[derive(Default)]
pub struct LodView {
    camera: Option<(u64, bool)>,
    entries: HashMap<u64, History>,
}

impl LodView {
    /// Call on explicit cuts, scene reload or teleport under the same camera ID.
    pub fn reset(&mut self) {
        self.entries.clear();
        self.camera = None;
    }

    pub fn begin_frame(
        &mut self,
        camera_id: u64,
        camera: &FlyCamera,
        viewport: [u32; 2],
        dt_seconds: f32,
    ) -> LodFrame<'_> {
        let key = Some((camera_id, camera.is_2d));
        if self.camera != key {
            self.entries.clear();
            self.camera = key;
        } else {
            self.entries.retain(|_, h| std::mem::take(&mut h.seen));
        }
        let [width, height] = viewport;
        let aspect = (width.max(1) as f32 / height.max(1) as f32).max(0.01);
        let valid_lens = if camera.is_2d {
            camera.ortho_half_height.is_finite()
        } else {
            camera.fov_y_radians > 0.0 && camera.fov_y_radians < std::f32::consts::PI
        };
        let valid = width != 0
            && height != 0
            && valid_lens
            && camera.position.is_finite()
            && camera.yaw.is_finite()
            && camera.pitch.is_finite()
            && camera.near > 0.0
            && camera.near < camera.far
            && camera.far.is_finite();
        let vp = valid
            .then(|| camera.view_projection_matrix(aspect))
            .filter(|vp| vp.is_finite());
        LodFrame {
            entries: &mut self.entries,
            vp,
            aspect,
            dt_seconds,
        }
    }
}

pub struct LodFrame<'a> {
    entries: &'a mut HashMap<u64, History>,
    vp: Option<Mat4>,
    aspect: f32,
    dt_seconds: f32,
}

impl LodFrame<'_> {
    /// mesh_revision must identify the asset *and* its upload generation.
    /// Repeated material/pass queries in this frame do not advance time again.
    pub fn select(
        &mut self,
        entity: u64,
        mesh_revision: u64,
        ranges: &LodRanges,
        model: Mat4,
        bounds: (Vec3, Vec3),
    ) -> LodChoice {
        let count = ranges.level_count();
        if count == 1 {
            self.entries.remove(&entity);
            return LodChoice::FULL;
        }
        let Some(height) = self
            .vp
            .and_then(|vp| projected_span(vp * model, self.aspect, bounds))
        else {
            self.entries.remove(&entity);
            return LodChoice::FULL;
        };
        let h = self
            .entries
            .entry(entity)
            .or_insert_with(|| History::new(mesh_revision, count));
        if h.mesh_revision != mesh_revision || h.group.levels.len() != count {
            *h = History::new(mesh_revision, count);
        }
        h.update(height, self.dt_seconds)
    }
}

// Project the actual model-space bounds. The longest screen dimension in
// viewport heights accounts for wide/flat models, shear and nonuniform scale.
// wgpu clips at z=0. A straddling box must not be divided by a near-zero w.
fn projected_span(mvp: Mat4, aspect: f32, (min, max): (Vec3, Vec3)) -> Option<f32> {
    if !min.is_finite() || !max.is_finite() || min.cmpgt(max).any() {
        return None;
    }
    let mut lo = Vec2::splat(f32::INFINITY);
    let mut hi = Vec2::splat(f32::NEG_INFINITY);
    let mut behind = 0;
    for x in [min.x, max.x] {
        for y in [min.y, max.y] {
            for z in [min.z, max.z] {
                let p = mvp * Vec3::new(x, y, z).extend(1.0);
                if !p.is_finite() {
                    return None;
                }
                if p.w <= 0.0 || p.z < 0.0 {
                    behind += 1;
                    continue;
                }
                let ndc = Vec2::new(p.x, p.y) / p.w;
                if !ndc.is_finite() {
                    return None;
                }
                lo = lo.min(ndc);
                hi = hi.max(ndc);
            }
        }
    }
    match behind {
        8 => Some(0.0),
        0 => {
            let size = (hi - lo) * 0.5;
            Some((size.x * aspect).max(size.y).min(1.0))
        }
        _ => Some(1.0),
    }
}
