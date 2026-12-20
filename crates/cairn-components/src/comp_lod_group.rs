//! Level-of-detail (LOD) group component with screen-height thresholds,
//! hysteresis, crossfade transitions, and active LOD selection.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Transition mode used when switching between LOD levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LodFadeMode {
    /// Switch immediately with no blending.
    None,
    /// Crossfade smoothly between outgoing and incoming LOD levels.
    #[default]
    CrossFade,
}

/// Configuration for a single LOD level within a [`LodGroupComponent`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LodLevel {
    /// Minimum normalized screen height in `[0.0, 1.0]` for this level.
    pub screen_height_threshold: f32,
    /// Optional logical mesh or asset identifier for this level.
    pub mesh_id: Option<String>,
    /// Whether this level casts shadows when active.
    pub shadow_casting: bool,
    /// Optional triangle budget hint for tooling or streaming.
    pub triangle_budget: u32,
}

impl LodLevel {
    /// Creates a new LOD level with the given normalized screen-height threshold.
    pub fn new(screen_height_threshold: f32) -> Self {
        Self {
            screen_height_threshold: sanitize_unit(screen_height_threshold),
            mesh_id: None,
            shadow_casting: true,
            triangle_budget: 0,
        }
    }

    /// Assigns an optional mesh or asset identifier.
    pub fn with_mesh_id(mut self, mesh_id: impl Into<String>) -> Self {
        self.mesh_id = Some(mesh_id.into());
        self
    }

    /// Sets whether this level casts shadows.
    pub fn with_shadow_casting(mut self, enabled: bool) -> Self {
        self.shadow_casting = enabled;
        self
    }

    /// Sets an informative triangle budget hint.
    pub fn with_triangle_budget(mut self, triangles: u32) -> Self {
        self.triangle_budget = triangles;
        self
    }
}

/// Snapshot returned after evaluating a [`LodGroupComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LodSelection {
    /// Currently active LOD index, or `None` when culled.
    pub active_lod: Option<usize>,
    /// Outgoing LOD index during an active crossfade, or `None`.
    pub previous_lod: Option<usize>,
    /// Blend weight in `[0.0, 1.0]` for `active_lod`.
    ///
    /// `1.0` means the group has settled on `active_lod`; values below `1.0`
    /// indicate an in-progress transition from `previous_lod`.
    pub crossfade_factor: f32,
    /// `true` when `active_lod` is `None`.
    pub culled: bool,
    /// Effective normalized screen height (with `lod_bias` applied).
    pub screen_height: f32,
}

/// Component managing LOD selection, hysteresis, and crossfade state for an entity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LodGroupComponent {
    /// Enables or disables LOD evaluation.
    pub enabled: bool,
    /// Ordered LOD levels (kept sorted descending by `screen_height_threshold`).
    pub levels: Vec<LodLevel>,
    /// Transition mode between levels.
    pub fade_mode: LodFadeMode,
    /// Normalized screen-height hysteresis band preventing rapid popping near thresholds.
    pub hysteresis: f32,
    /// Crossfade duration in seconds when `fade_mode` is [`LodFadeMode::CrossFade`].
    pub transition_duration: f32,
    /// Multiplier applied to computed screen height (`> 1.0` favors higher detail).
    pub lod_bias: f32,
    /// World-space bounding sphere radius (before entity scale).
    pub reference_radius: f32,
    /// Local-space offset from the entity origin to the bounding sphere center.
    pub reference_offset: Vec3,
    /// Optional forced LOD index for debugging or editor preview.
    pub force_lod: Option<usize>,

    active_lod: Option<usize>,
    previous_lod: Option<usize>,
    crossfade_progress: f32,
    last_screen_height: f32,
    initialized: bool,
}

impl Default for LodGroupComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            levels: vec![LodLevel::new(0.5), LodLevel::new(0.25), LodLevel::new(0.1)],
            fade_mode: LodFadeMode::CrossFade,
            hysteresis: 0.02,
            transition_duration: 0.25,
            lod_bias: 1.0,
            reference_radius: 1.0,
            reference_offset: Vec3::ZERO,
            force_lod: None,
            active_lod: None,
            previous_lod: None,
            crossfade_progress: 1.0,
            last_screen_height: 0.0,
            initialized: false,
        }
    }
}

impl LodGroupComponent {
    /// Creates a new LOD group from the provided levels, sorted descending by threshold.
    pub fn new(levels: Vec<LodLevel>) -> Self {
        let mut component = Self {
            levels,
            ..Self::default()
        };
        component.sort_levels();
        component
    }

    /// Replaces the level list and re-sorts thresholds in descending order.
    pub fn set_levels(&mut self, levels: Vec<LodLevel>) {
        self.levels = levels;
        self.sort_levels();
        self.reset_state();
    }

    /// Adds a LOD level and keeps thresholds sorted in descending order.
    pub fn add_level(&mut self, level: LodLevel) {
        self.levels.push(level);
        self.sort_levels();
    }

    /// Sanitizes thresholds to `[0.0, 1.0]` and sorts levels descending.
    pub fn sort_levels(&mut self) {
        for level in &mut self.levels {
            level.screen_height_threshold = sanitize_unit(level.screen_height_threshold);
        }
        self.levels.sort_by(|a, b| {
            b.screen_height_threshold
                .total_cmp(&a.screen_height_threshold)
        });
    }

    /// Clears runtime selection and crossfade state.
    pub fn reset_state(&mut self) {
        self.active_lod = None;
        self.previous_lod = None;
        self.crossfade_progress = 1.0;
        self.last_screen_height = 0.0;
        self.initialized = false;
    }

    /// Returns the currently active LOD index, or `None` if culled or uninitialized.
    pub fn active_lod(&self) -> Option<usize> {
        self.active_lod
    }

    /// Returns a reference to the currently active [`LodLevel`], if any.
    pub fn active_level(&self) -> Option<&LodLevel> {
        self.active_lod.and_then(|idx| self.levels.get(idx))
    }

    /// Returns the outgoing LOD index during an active crossfade, if any.
    pub fn previous_lod(&self) -> Option<usize> {
        self.previous_lod
    }

    /// Returns the linear crossfade factor in `[0.0, 1.0]` for the active LOD.
    pub fn crossfade_factor(&self) -> f32 {
        self.crossfade_progress
    }

    /// Returns a smoothstepped crossfade factor in `[0.0, 1.0]` for the active LOD.
    pub fn smoothstep_crossfade_factor(&self) -> f32 {
        let t = self.crossfade_progress;
        t * t * (3.0 - 2.0 * t)
    }

    /// Returns `(active_weight, previous_weight)` for blending.
    pub fn crossfade_weights(&self) -> (f32, f32) {
        if self.previous_lod.is_some() && self.crossfade_progress < 1.0 {
            (self.crossfade_progress, 1.0 - self.crossfade_progress)
        } else {
            (1.0, 0.0)
        }
    }

    /// Returns `true` if a crossfade transition is currently in progress.
    pub fn is_crossfading(&self) -> bool {
        self.previous_lod.is_some() && self.crossfade_progress < 1.0
    }

    /// Returns the last effective normalized screen height evaluated.
    pub fn last_screen_height(&self) -> f32 {
        self.last_screen_height
    }

    /// Returns a [`LodSelection`] snapshot reflecting the current state.
    pub fn current_selection(&self) -> LodSelection {
        LodSelection {
            active_lod: self.active_lod,
            previous_lod: self.previous_lod,
            crossfade_factor: self.crossfade_progress,
            culled: self.active_lod.is_none(),
            screen_height: self.last_screen_height,
        }
    }

    /// Computes normalized screen height for a bounding sphere using perspective projection.
    ///
    /// Returns a value in `[0.0, 1.0]` with `lod_bias` applied.
    pub fn compute_screen_height(
        &self,
        camera_pos: Vec3,
        object_pos: Vec3,
        vertical_fov_radians: f32,
        scale: f32,
    ) -> f32 {
        if !vertical_fov_radians.is_finite()
            || vertical_fov_radians <= 0.0
            || vertical_fov_radians >= std::f32::consts::PI
            || !scale.is_finite()
        {
            return 0.0;
        }

        let effective_radius = (self.reference_radius * scale.abs()).max(0.0);
        if !effective_radius.is_finite() || effective_radius == 0.0 {
            return 0.0;
        }

        let world_center = object_pos + self.reference_offset * scale;
        let distance = (world_center - camera_pos).length();
        let raw_height = if !distance.is_finite() || distance <= effective_radius {
            1.0
        } else {
            let half_tan = (vertical_fov_radians * 0.5).tan();
            if !half_tan.is_finite() || half_tan <= 0.0 {
                return 0.0;
            }
            (effective_radius / (distance * half_tan)).clamp(0.0, 1.0)
        };

        self.apply_bias(raw_height)
    }

    /// Updates LOD selection from camera and object transform parameters.
    pub fn update_from_camera(
        &mut self,
        camera_pos: Vec3,
        object_pos: Vec3,
        vertical_fov_radians: f32,
        scale: f32,
        dt: f32,
    ) -> LodSelection {
        let screen_height =
            self.compute_screen_height(camera_pos, object_pos, vertical_fov_radians, scale);
        self.update_screen_height(screen_height, dt)
    }

    /// Updates LOD selection from an already-computed normalized screen height and delta time.
    ///
    /// Note: `screen_height` is clamped to `[0.0, 1.0]`. Use [`Self::compute_screen_height`]
    /// if you also want `lod_bias` applied from camera geometry.
    pub fn update_screen_height(&mut self, screen_height: f32, dt: f32) -> LodSelection {
        let h = sanitize_unit(screen_height);
        self.last_screen_height = h;

        let target = self.select_target_lod(h);
        let duration = if self.transition_duration.is_finite() {
            self.transition_duration.max(0.0)
        } else {
            0.0
        };

        if target != self.active_lod {
            if self.initialized && self.fade_mode == LodFadeMode::CrossFade && duration > 0.0 {
                self.previous_lod = self.active_lod;
                self.active_lod = target;
                self.crossfade_progress = 0.0;
            } else {
                self.previous_lod = None;
                self.active_lod = target;
                self.crossfade_progress = 1.0;
            }
        }

        self.initialized = true;
        self.advance_crossfade(dt, duration);
        self.current_selection()
    }

    /// Advances an in-progress crossfade by `dt` seconds without changing the target LOD.
    pub fn step_crossfade(&mut self, dt: f32) {
        let duration = if self.transition_duration.is_finite() {
            self.transition_duration.max(0.0)
        } else {
            0.0
        };
        self.advance_crossfade(dt, duration);
    }

    /// Selects the raw LOD index for `screen_height` without applying hysteresis.
    pub fn select_raw_lod(&self, screen_height: f32) -> Option<usize> {
        if !self.enabled || self.levels.is_empty() {
            return None;
        }
        if let Some(forced) = self.force_lod {
            return Some(forced.min(self.levels.len() - 1));
        }

        let h = sanitize_unit(screen_height);
        self.levels
            .iter()
            .position(|level| h >= sanitize_unit(level.screen_height_threshold))
    }

    fn select_target_lod(&self, screen_height: f32) -> Option<usize> {
        if !self.enabled || self.levels.is_empty() {
            return None;
        }
        if let Some(forced) = self.force_lod {
            return Some(forced.min(self.levels.len() - 1));
        }

        if !self.initialized {
            return self.select_raw_lod(screen_height);
        }

        let hyst = sanitize_unit(self.hysteresis);
        if hyst == 0.0 {
            return self.select_raw_lod(screen_height);
        }

        match self.active_lod {
            Some(current) if current < self.levels.len() => {
                // Upgrade check: must exceed higher-detail threshold + hysteresis.
                for (idx, level) in self.levels.iter().enumerate().take(current) {
                    let threshold = sanitize_unit(level.screen_height_threshold);
                    let upgrade_at = (threshold + hyst).min(1.0);
                    if screen_height >= upgrade_at {
                        return Some(idx);
                    }
                }

                // Hold check: stay at current level until below threshold - hysteresis.
                let cur_threshold = sanitize_unit(self.levels[current].screen_height_threshold);
                let downgrade_below = (cur_threshold - hyst).max(0.0);
                if screen_height >= downgrade_below {
                    return Some(current);
                }

                // Downgrade check: pick highest-detail lower level meeting its threshold.
                self.levels
                    .iter()
                    .enumerate()
                    .skip(current + 1)
                    .find(|(_, level)| {
                        screen_height >= sanitize_unit(level.screen_height_threshold)
                    })
                    .map(|(idx, _)| idx)
            }
            _ => {
                // Currently culled: require threshold + hysteresis to pop back in.
                self.levels.iter().position(|level| {
                    let threshold = sanitize_unit(level.screen_height_threshold);
                    let enter_at = (threshold + hyst).min(1.0);
                    screen_height >= enter_at
                })
            }
        }
    }

    fn advance_crossfade(&mut self, dt: f32, duration: f32) {
        if self.crossfade_progress >= 1.0 {
            self.previous_lod = None;
            return;
        }
        if duration <= 0.0 {
            self.crossfade_progress = 1.0;
            self.previous_lod = None;
            return;
        }
        if dt.is_finite() && dt > 0.0 {
            self.crossfade_progress = (self.crossfade_progress + dt / duration).clamp(0.0, 1.0);
            if self.crossfade_progress >= 1.0 {
                self.previous_lod = None;
            }
        }
    }

    fn apply_bias(&self, raw_height: f32) -> f32 {
        if self.lod_bias.is_finite() && self.lod_bias > 0.0 {
            (raw_height * self.lod_bias).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

#[inline]
fn sanitize_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn default_component_is_sane() {
        let comp = LodGroupComponent::default();
        assert!(comp.enabled);
        assert_eq!(comp.levels.len(), 3);
        assert_eq!(comp.fade_mode, LodFadeMode::CrossFade);
        assert_eq!(comp.active_lod(), None);
        assert_eq!(comp.previous_lod(), None);
        assert_eq!(comp.crossfade_factor(), 1.0);
        assert!(!comp.is_crossfading());
    }

    #[test]
    fn sorts_and_clamps_thresholds_descending() {
        let comp = LodGroupComponent::new(vec![
            LodLevel::new(0.1),
            LodLevel::new(1.5),
            LodLevel::new(f32::NAN),
            LodLevel::new(0.4),
        ]);
        let thresholds: Vec<f32> = comp
            .levels
            .iter()
            .map(|l| l.screen_height_threshold)
            .collect();
        assert_eq!(thresholds, vec![1.0, 0.4, 0.1, 0.0]);
    }

    #[test]
    fn initial_selection_uses_exact_thresholds_without_hysteresis() {
        let mut comp = LodGroupComponent::new(vec![
            LodLevel::new(0.6),
            LodLevel::new(0.3),
            LodLevel::new(0.1),
        ]);
        comp.hysteresis = 0.05;

        let sel = comp.update_screen_height(0.3, 0.0);
        assert_eq!(sel.active_lod, Some(1));
        assert_eq!(sel.previous_lod, None);
        assert_eq!(sel.crossfade_factor, 1.0);
        assert!(!sel.culled);
    }

    #[test]
    fn hysteresis_prevents_oscillation_on_upgrade_and_downgrade() {
        let mut comp = LodGroupComponent::new(vec![
            LodLevel::new(0.6),
            LodLevel::new(0.3),
            LodLevel::new(0.1),
        ]);
        comp.hysteresis = 0.05;
        comp.fade_mode = LodFadeMode::None;

        // Start at LOD 1 (0.3 <= h < 0.6)
        assert_eq!(comp.update_screen_height(0.4, 0.0).active_lod, Some(1));

        // Just above 0.6 but below 0.65 -> stay at LOD 1
        assert_eq!(comp.update_screen_height(0.62, 0.0).active_lod, Some(1));

        // Cross upgrade band -> LOD 0
        assert_eq!(comp.update_screen_height(0.66, 0.0).active_lod, Some(0));

        // Slightly below 0.6 but above 0.55 -> stay at LOD 0
        assert_eq!(comp.update_screen_height(0.56, 0.0).active_lod, Some(0));

        // Drop below downgrade band -> LOD 1
        assert_eq!(comp.update_screen_height(0.54, 0.0).active_lod, Some(1));
    }

    #[test]
    fn hysteresis_applies_when_unculling() {
        let mut comp = LodGroupComponent::new(vec![LodLevel::new(0.5), LodLevel::new(0.2)]);
        comp.hysteresis = 0.05;
        comp.fade_mode = LodFadeMode::None;

        let culled = comp.update_screen_height(0.05, 0.0);
        assert!(culled.culled);
        assert_eq!(culled.active_lod, None);

        // Inside entry band [0.2, 0.25) -> remain culled
        assert!(comp.update_screen_height(0.23, 0.0).culled);

        // At or above 0.25 -> un-cull to LOD 1
        assert_eq!(comp.update_screen_height(0.25, 0.0).active_lod, Some(1));
    }

    #[test]
    fn crossfade_progresses_and_clears_previous_lod() {
        let mut comp = LodGroupComponent::new(vec![LodLevel::new(0.5), LodLevel::new(0.2)]);
        comp.hysteresis = 0.0;
        comp.fade_mode = LodFadeMode::CrossFade;
        comp.transition_duration = 0.5;

        // First evaluation settles immediately
        let first = comp.update_screen_height(0.8, 0.1);
        assert_eq!(first.active_lod, Some(0));
        assert_eq!(first.crossfade_factor, 1.0);
        assert!(!comp.is_crossfading());

        // Trigger switch to LOD 1 with partial dt
        let mid = comp.update_screen_height(0.3, 0.25);
        assert_eq!(mid.active_lod, Some(1));
        assert_eq!(mid.previous_lod, Some(0));
        assert!(approx_eq(mid.crossfade_factor, 0.5, 1e-5));
        assert!(comp.is_crossfading());
        let (active_w, prev_w) = comp.crossfade_weights();
        assert!(approx_eq(active_w, 0.5, 1e-5));
        assert!(approx_eq(prev_w, 0.5, 1e-5));
        assert!(approx_eq(comp.smoothstep_crossfade_factor(), 0.5, 1e-5));

        // Finish transition
        let done = comp.update_screen_height(0.3, 0.3);
        assert_eq!(done.active_lod, Some(1));
        assert_eq!(done.previous_lod, None);
        assert_eq!(done.crossfade_factor, 1.0);
        assert!(!comp.is_crossfading());
    }

    #[test]
    fn hard_switch_mode_skips_crossfade() {
        let mut comp = LodGroupComponent::new(vec![LodLevel::new(0.5), LodLevel::new(0.2)]);
        comp.fade_mode = LodFadeMode::None;
        comp.hysteresis = 0.0;

        comp.update_screen_height(0.8, 0.0);
        let switched = comp.update_screen_height(0.3, 0.0);
        assert_eq!(switched.active_lod, Some(1));
        assert_eq!(switched.previous_lod, None);
        assert_eq!(switched.crossfade_factor, 1.0);
    }

    #[test]
    fn screen_height_from_camera_respects_fov_distance_and_bias() {
        let mut comp = LodGroupComponent {
            reference_radius: 1.0,
            lod_bias: 1.0,
            ..LodGroupComponent::default()
        };

        let fov = std::f32::consts::FRAC_PI_2; // tan(fov/2) == 1.0
        let h_at_2 = comp.compute_screen_height(Vec3::new(0.0, 0.0, 2.0), Vec3::ZERO, fov, 1.0);
        assert!(approx_eq(h_at_2, 0.5, 1e-5));

        // Inside bounding sphere clamps to 1.0
        let h_inside = comp.compute_screen_height(Vec3::new(0.0, 0.0, 0.5), Vec3::ZERO, fov, 1.0);
        assert_eq!(h_inside, 1.0);

        // Bias scales effective height
        comp.lod_bias = 1.5;
        let h_biased = comp.compute_screen_height(Vec3::new(0.0, 0.0, 2.0), Vec3::ZERO, fov, 1.0);
        assert!(approx_eq(h_biased, 0.75, 1e-5));

        // Invalid FOV returns 0.0
        assert_eq!(
            comp.compute_screen_height(Vec3::Z * 5.0, Vec3::ZERO, 0.0, 1.0),
            0.0
        );
        assert_eq!(
            comp.compute_screen_height(Vec3::Z * 5.0, Vec3::ZERO, std::f32::consts::PI, 1.0),
            0.0
        );
    }

    #[test]
    fn disabled_empty_and_forced_override_behave_cleanly() {
        let mut comp = LodGroupComponent::new(vec![LodLevel::new(0.5), LodLevel::new(0.2)]);
        comp.force_lod = Some(99);
        assert_eq!(comp.update_screen_height(1.0, 0.0).active_lod, Some(1));

        comp.enabled = false;
        assert!(comp.update_screen_height(1.0, 0.0).culled);

        let mut empty = LodGroupComponent::new(vec![]);
        assert!(empty.update_screen_height(1.0, 0.0).culled);
    }

    #[test]
    fn serde_json_round_trip_preserves_state() {
        let mut comp = LodGroupComponent::new(vec![
            LodLevel::new(0.6)
                .with_mesh_id("hero_lod0")
                .with_triangle_budget(10_000),
            LodLevel::new(0.2)
                .with_mesh_id("hero_lod1")
                .with_shadow_casting(false),
        ]);
        comp.update_screen_height(0.7, 0.0);
        comp.update_screen_height(0.3, 0.1);

        let json = serde_json::to_string(&comp).expect("serialize");
        let restored: LodGroupComponent = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(restored.levels, comp.levels);
        assert_eq!(restored.active_lod(), comp.active_lod());
        assert_eq!(restored.previous_lod(), comp.previous_lod());
        assert!(approx_eq(
            restored.crossfade_factor(),
            comp.crossfade_factor(),
            1e-6
        ));
    }
}
