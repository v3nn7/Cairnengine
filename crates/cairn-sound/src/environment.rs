//! Game-thread acoustic snapshot. Query real solid scene boxes at a modest rate (e.g. 8 Hz),
//! then pass the result to `AudioMixer::apply_environment`. No scene traversal or physics
//! occurs in the device callback. Boxes are a proxy, not diffraction or a wave solver.
use crate::acoustics::{AcousticsWorld, ReverbParams};
use cairn_scene::scene::Scene;
use glam::{Mat4, Vec3};

#[derive(Debug, Clone, Copy)]
struct Solid {
    inverse: Mat4,
    center: Vec3,
    half: Vec3,
    min: Vec3,
    max: Vec3,
}
impl Solid {
    fn build(world: Mat4, center: Vec3, size: Vec3) -> Option<Self> {
        let half = size.abs() * 0.5;
        if !world.is_finite()
            || !center.is_finite()
            || !half.is_finite()
            || half.min_element() <= 0.0
        {
            return None;
        }
        let det = world.determinant();
        if !det.is_finite() || det.abs() < 1e-10 {
            return None;
        }
        let c = world.transform_point3(center);
        let extent = world.x_axis.truncate().abs() * half.x
            + world.y_axis.truncate().abs() * half.y
            + world.z_axis.truncate().abs() * half.z;
        let inverse = world.inverse();
        if !inverse.is_finite() || !extent.is_finite() || !c.is_finite() {
            return None;
        }
        Some(Self {
            inverse,
            center,
            half,
            min: c - extent,
            max: c + extent,
        })
    }
    fn crosses(&self, start: Vec3, end: Vec3, exclude_source: bool) -> bool {
        if start.min(end).cmpgt(self.max).any() || start.max(end).cmplt(self.min).any() {
            return false;
        }
        let a = self.inverse.transform_point3(start) - self.center;
        let b = self.inverse.transform_point3(end) - self.center;
        // A listener or a source often owns a collider: don't muffle its own voice.
        if a.abs().cmple(self.half).all() || (exclude_source && b.abs().cmple(self.half).all()) {
            return false;
        }
        let d = b - a;
        let (mut t0, mut t1) = (0f32, 1f32);
        for i in 0..3 {
            if d[i].abs() < 1e-7 {
                if a[i].abs() > self.half[i] {
                    return false;
                }
                continue;
            }
            let n = (-self.half[i] - a[i]) / d[i];
            let f = (self.half[i] - a[i]) / d[i];
            t0 = t0.max(n.min(f));
            t1 = t1.min(n.max(f));
            if t0 >= t1 {
                return false;
            }
        }
        true
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SourcePath {
    /// Mixer voice ID, not the scene entity ID.
    pub voice_id: u64,
    pub obstruction: f32,
    pub cutoff_hz: f32,
}

/// Control snapshot; immutable to the audio thread, with no asset references.
#[derive(Debug, Clone, Default)]
pub struct EnvironmentFrame {
    pub room: ReverbParams,
    /// Sorted by voice ID for bounded lookup. Built once per control update.
    paths: Vec<SourcePath>,
}
impl EnvironmentFrame {
    pub fn path(&self, id: u64) -> Option<SourcePath> {
        self.paths
            .binary_search_by_key(&id, |x| x.voice_id)
            .ok()
            .map(|n| self.paths[n])
    }
}
#[derive(Default)]
pub struct EnvironmentProbe {
    solids: Vec<Solid>,
    frame: EnvironmentFrame,
    defaults: AcousticsWorld,
}
impl EnvironmentProbe {
    /// `voices` pairs mixer handles with world-space source locations. Replace the inferred room
    /// with authored zone blending by passing a world in `zones`; obstruction still uses geometry.
    pub fn sample(
        &mut self,
        scene: &Scene,
        listener: Vec3,
        voices: &[(u64, Vec3)],
        zones: Option<&AcousticsWorld>,
    ) -> &EnvironmentFrame {
        self.solids.clear();
        self.frame.paths.clear();
        self.frame.room = ReverbParams::default();
        if !listener.is_finite() {
            return &self.frame;
        }
        for ent in &scene.entities {
            let Some(b) = &ent.box_collider else { continue };
            if b.is_trigger {
                continue;
            }
            let world = if ent.parent_id.is_some() {
                scene.world_matrix(ent.id)
            } else {
                ent.model_matrix()
            };
            if let Some(s) = Solid::build(world, b.center, b.size) {
                self.solids.push(s);
            }
        }
        if let Some(w) = zones {
            self.frame.room = w.blend_at(listener);
        } else {
            // A roof without surrounding walls is not a hall; sunlight can still reach a clearing.
            let blocked = |v: Vec3| {
                self.solids
                    .iter()
                    .any(|s| s.crosses(listener, listener + v, false))
            };
            let roof = if blocked(Vec3::Y * 10.0) { 1.0 } else { 0.0 };
            let sides = [Vec3::X, -Vec3::X, Vec3::Z, -Vec3::Z]
                .into_iter()
                .filter(|v| blocked(*v * 12.0))
                .count();
            let interior = roof * (sides as f32 / 3.0).clamp(0.0, 1.0);
            self.frame.room =
                ReverbParams::default().lerp(ReverbParams::new(0.55, 1.05, 0.42, 0.90), interior);
        }
        let w = zones.unwrap_or(&self.defaults);
        for &(voice_id, pos) in voices {
            if !pos.is_finite() {
                continue;
            }
            let hits = self
                .solids
                .iter()
                .filter(|s| s.crosses(listener, pos, true))
                .take(4)
                .count();
            let obstruction = AcousticsWorld::estimate_occlusion(hits, 0.66);
            self.frame.paths.push(SourcePath {
                voice_id,
                obstruction,
                cutoff_hz: w.occlusion_lowpass_cutoff(obstruction),
            });
        }
        self.frame.paths.sort_unstable_by_key(|s| s.voice_id);
        &self.frame
    }
}
