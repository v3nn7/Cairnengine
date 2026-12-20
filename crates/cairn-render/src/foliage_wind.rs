//! Hierarchical vertex wind sway, branch flutter, and traveling gust wave evaluator.
//!
//! This module implements a deterministic CPU-side foliage wind model suitable for
//! animation previews, collision/culling bounds estimation, baking, and staying
//! mathematically aligned with a vertex-shader uniform block.
//!
//! The deformation hierarchy has three layers:
//! 1. **Primary trunk/canopy sway** — low-frequency bending driven by steady wind
//!    plus a traveling directional gust wave, anchored at the root (`height_weight == 0`).
//! 2. **Secondary branch sway** — medium-frequency phase-offset oscillation scaled by
//!    `branch_weight` and modulated by local gust intensity.
//! 3. **Leaf flutter** — high-frequency normal-oriented oscillation scaled by
//!    `flutter_weight` for organic shimmering along canopy edges.

use std::f32::consts::TAU;

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Minimum spatial wavelength accepted for gust wave evaluation (meters).
const MIN_WAVELENGTH: f32 = 0.001;
/// Squared length threshold below which a vector is treated as degenerate.
const EPSILON_SQ: f32 = 1.0e-12;

/// Configuration parameters for hierarchical foliage wind animation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FoliageWindConfig {
    /// Horizontal wind travel direction in the XZ plane.
    ///
    /// Normalized internally during evaluation; a zero vector disables directional bending.
    pub direction: Vec2,
    /// Steady baseline wind force (world units of tip displacement at weight 1.0).
    pub base_strength: f32,
    /// Additional peak wind force contributed by traveling gust crests.
    pub gust_strength: f32,
    /// Traveling speed of the primary gust wave (meters/second).
    pub gust_speed: f32,
    /// Spatial wavelength of the primary gust wave (meters).
    pub gust_wavelength: f32,
    /// Exponent controlling how sharply gust crests peak (`>= 0.5`).
    pub gust_sharpness: f32,
    /// Contribution ratio `[0.0, 1.0]` of the secondary angled harmonic wave.
    pub gust_turbulence: f32,
    /// Frequency multiplier for primary trunk/canopy sway (cycles/second).
    pub trunk_frequency: f32,
    /// Frequency multiplier for secondary branch sway (cycles/second).
    pub branch_frequency: f32,
    /// Frequency multiplier for high-frequency leaf edge flutter (cycles/second).
    pub flutter_frequency: f32,
    /// Peak amplitude scale for secondary branch oscillation.
    pub branch_amplitude: f32,
    /// Peak amplitude scale for leaf edge flutter along vertex normals.
    pub flutter_amplitude: f32,
    /// Scales downward droop proportional to squared horizontal sway.
    pub vertical_bend_factor: f32,
    /// Safety clamp on total per-vertex displacement magnitude (world units).
    pub max_displacement: f32,
}

impl Default for FoliageWindConfig {
    fn default() -> Self {
        Self::breeze()
    }
}

impl FoliageWindConfig {
    /// Calm air with zero wind displacement.
    pub fn calm() -> Self {
        Self {
            direction: Vec2::X,
            base_strength: 0.0,
            gust_strength: 0.0,
            gust_speed: 1.5,
            gust_wavelength: 18.0,
            gust_sharpness: 2.0,
            gust_turbulence: 0.25,
            trunk_frequency: 0.35,
            branch_frequency: 1.15,
            flutter_frequency: 3.8,
            branch_amplitude: 0.0,
            flutter_amplitude: 0.0,
            vertical_bend_factor: 0.15,
            max_displacement: 0.0,
        }
    }

    /// Light natural breeze suitable as a default outdoor preset.
    pub fn breeze() -> Self {
        Self {
            direction: Vec2::new(0.85, 0.52).normalize(),
            base_strength: 0.18,
            gust_strength: 0.24,
            gust_speed: 4.5,
            gust_wavelength: 16.0,
            gust_sharpness: 2.0,
            gust_turbulence: 0.3,
            trunk_frequency: 0.45,
            branch_frequency: 1.35,
            flutter_frequency: 4.2,
            branch_amplitude: 0.12,
            flutter_amplitude: 0.05,
            vertical_bend_factor: 0.18,
            max_displacement: 1.5,
        }
    }

    /// Brisk wind with pronounced traveling gusts.
    pub fn strong_wind() -> Self {
        Self {
            direction: Vec2::new(0.92, 0.39).normalize(),
            base_strength: 0.45,
            gust_strength: 0.55,
            gust_speed: 8.5,
            gust_wavelength: 14.0,
            gust_sharpness: 2.5,
            gust_turbulence: 0.38,
            trunk_frequency: 0.65,
            branch_frequency: 1.9,
            flutter_frequency: 5.8,
            branch_amplitude: 0.24,
            flutter_amplitude: 0.1,
            vertical_bend_factor: 0.25,
            max_displacement: 2.5,
        }
    }

    /// Heavy storm preset with aggressive sway and rapid leaf flutter.
    pub fn storm() -> Self {
        Self {
            direction: Vec2::new(1.0, -0.2).normalize(),
            base_strength: 0.85,
            gust_strength: 1.0,
            gust_speed: 14.0,
            gust_wavelength: 11.0,
            gust_sharpness: 3.0,
            gust_turbulence: 0.45,
            trunk_frequency: 0.9,
            branch_frequency: 2.6,
            flutter_frequency: 7.5,
            branch_amplitude: 0.38,
            flutter_amplitude: 0.16,
            vertical_bend_factor: 0.32,
            max_displacement: 4.0,
        }
    }

    /// Returns a copy with all fields clamped to finite, physically valid ranges.
    pub fn sanitized(&self) -> Self {
        let direction = sanitize_dir2(self.direction);
        Self {
            direction,
            base_strength: finite_non_neg(self.base_strength),
            gust_strength: finite_non_neg(self.gust_strength),
            gust_speed: finite_or_zero(self.gust_speed),
            gust_wavelength: finite_or(self.gust_wavelength, 16.0).max(MIN_WAVELENGTH),
            gust_sharpness: finite_or(self.gust_sharpness, 2.0).clamp(0.5, 16.0),
            gust_turbulence: finite_or_zero(self.gust_turbulence).clamp(0.0, 1.0),
            trunk_frequency: finite_non_neg(self.trunk_frequency),
            branch_frequency: finite_non_neg(self.branch_frequency),
            flutter_frequency: finite_non_neg(self.flutter_frequency),
            branch_amplitude: finite_non_neg(self.branch_amplitude),
            flutter_amplitude: finite_non_neg(self.flutter_amplitude),
            vertical_bend_factor: finite_non_neg(self.vertical_bend_factor),
            max_displacement: finite_non_neg(self.max_displacement),
        }
    }

    /// Extracts the standalone traveling gust wave parameters from this config.
    pub fn gust_wave(&self) -> GustWave {
        let s = self.sanitized();
        GustWave {
            direction: s.direction,
            speed: s.gust_speed,
            wavelength: s.gust_wavelength,
            sharpness: s.gust_sharpness,
            turbulence: s.gust_turbulence,
        }
    }

    /// Packs this config and current simulation time into a GPU-friendly uniform block.
    pub fn to_gpu_uniform(&self, time: f32) -> FoliageWindGpuUniform {
        let s = self.sanitized();
        let t = finite_or_zero(time);
        FoliageWindGpuUniform {
            wind_dir_strength: [
                s.direction.x,
                s.direction.y,
                s.base_strength,
                s.gust_strength,
            ],
            gust_params: [
                s.gust_speed,
                s.gust_wavelength,
                s.gust_sharpness,
                s.gust_turbulence,
            ],
            freq_amp: [
                s.trunk_frequency,
                s.branch_frequency,
                s.flutter_frequency,
                s.branch_amplitude,
            ],
            misc: [
                s.flutter_amplitude,
                s.vertical_bend_factor,
                s.max_displacement,
                t,
            ],
        }
    }
}

/// GPU-ready packed uniform representation matching a 64-byte WGSL struct.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FoliageWindGpuUniform {
    /// `[dir.x, dir.z, base_strength, gust_strength]`
    pub wind_dir_strength: [f32; 4],
    /// `[gust_speed, gust_wavelength, gust_sharpness, gust_turbulence]`
    pub gust_params: [f32; 4],
    /// `[trunk_frequency, branch_frequency, flutter_frequency, branch_amplitude]`
    pub freq_amp: [f32; 4],
    /// `[flutter_amplitude, vertical_bend_factor, max_displacement, time]`
    pub misc: [f32; 4],
}

/// Traveling directional gust wave field evaluated over world XZ coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GustWave {
    /// Horizontal travel direction in the XZ plane.
    pub direction: Vec2,
    /// Wave propagation speed in meters/second.
    pub speed: f32,
    /// Wavelength of the primary gust front in meters.
    pub wavelength: f32,
    /// Crest shaping exponent (`>= 0.5`).
    pub sharpness: f32,
    /// Secondary cross-wave blend ratio in `[0.0, 1.0]`.
    pub turbulence: f32,
}

impl Default for GustWave {
    fn default() -> Self {
        FoliageWindConfig::default().gust_wave()
    }
}

/// Result of evaluating a traveling gust wave at a point in space and time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GustSample {
    /// Normalized gust intensity in `[0.0, 1.0]`.
    pub factor: f32,
    /// Approximate horizontal spatial derivative `d(factor)/d(x, z)`.
    pub gradient: Vec2,
    /// Normalized propagation direction of the primary gust front.
    pub direction: Vec2,
}

impl GustWave {
    /// Evaluates the traveling gust wave at `world_pos` and `time` (seconds).
    pub fn evaluate(&self, world_pos: Vec3, time: f32) -> GustSample {
        let dir = sanitize_dir2(self.direction);
        if dir == Vec2::ZERO {
            return GustSample {
                factor: 0.0,
                gradient: Vec2::ZERO,
                direction: Vec2::ZERO,
            };
        }

        let pos_xz = Vec2::new(finite_or_zero(world_pos.x), finite_or_zero(world_pos.z));
        let t = finite_or_zero(time);
        let speed = finite_or_zero(self.speed);
        let wavelength = finite_or(self.wavelength, 16.0).max(MIN_WAVELENGTH);
        let sharpness = finite_or(self.sharpness, 2.0).clamp(0.5, 16.0);
        let turbulence = finite_or_zero(self.turbulence).clamp(0.0, 1.0);

        let factor = self.sample_factor(pos_xz, t, dir, speed, wavelength, sharpness, turbulence);

        // Central finite difference for a smooth, exact-enough spatial gradient.
        let eps = (wavelength * 0.01).clamp(0.01, 0.5);
        let fx_pos = self.sample_factor(
            pos_xz + Vec2::new(eps, 0.0),
            t,
            dir,
            speed,
            wavelength,
            sharpness,
            turbulence,
        );
        let fx_neg = self.sample_factor(
            pos_xz - Vec2::new(eps, 0.0),
            t,
            dir,
            speed,
            wavelength,
            sharpness,
            turbulence,
        );
        let fz_pos = self.sample_factor(
            pos_xz + Vec2::new(0.0, eps),
            t,
            dir,
            speed,
            wavelength,
            sharpness,
            turbulence,
        );
        let fz_neg = self.sample_factor(
            pos_xz - Vec2::new(0.0, eps),
            t,
            dir,
            speed,
            wavelength,
            sharpness,
            turbulence,
        );

        let inv_2eps = 0.5 / eps;
        let gradient = Vec2::new((fx_pos - fx_neg) * inv_2eps, (fz_pos - fz_neg) * inv_2eps);

        GustSample {
            factor,
            gradient,
            direction: dir,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn sample_factor(
        &self,
        pos_xz: Vec2,
        time: f32,
        dir: Vec2,
        speed: f32,
        wavelength: f32,
        sharpness: f32,
        turbulence: f32,
    ) -> f32 {
        // Primary traveling wave along wind direction.
        let primary_phase = (pos_xz.dot(dir) - speed * time) / wavelength;
        let primary_wave = smooth_triangle_wave(primary_phase);

        // Secondary angled harmonic wave breaks up uniform rolling walls of wind.
        let cross_dir = Vec2::new(dir.x * 0.8 - dir.y * 0.6, dir.x * 0.6 + dir.y * 0.8);
        let secondary_wavelength = wavelength * 0.53;
        let secondary_phase = (pos_xz.dot(cross_dir) - speed * 1.27 * time) / secondary_wavelength;
        let secondary_wave = smooth_triangle_wave(secondary_phase);

        let combined =
            primary_wave * (1.0 - turbulence * 0.5) + secondary_wave * (turbulence * 0.5);
        combined.clamp(0.0, 1.0).powf(sharpness)
    }
}

/// Hierarchical per-vertex foliage wind weights.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FoliageVertexWeights {
    /// Normalized height / flexibility from root anchor `[0.0, 1.0]`.
    pub height_weight: f32,
    /// Secondary branch displacement weight `[0.0, 1.0]`.
    pub branch_weight: f32,
    /// High-frequency leaf edge flutter weight `[0.0, 1.0]`.
    pub flutter_weight: f32,
    /// Per-branch phase offset in `[0.0, 1.0]` (mapped to `0..TAU`).
    pub branch_phase: f32,
    /// Local structural stiffness `[0.0, 1.0]` (`1.0` completely rigid).
    pub stiffness: f32,
}

impl Default for FoliageVertexWeights {
    fn default() -> Self {
        Self::pinned()
    }
}

impl FoliageVertexWeights {
    /// Completely anchored vertex (e.g., trunk base rooted in terrain).
    pub const fn pinned() -> Self {
        Self {
            height_weight: 0.0,
            branch_weight: 0.0,
            flutter_weight: 0.0,
            branch_phase: 0.0,
            stiffness: 0.0,
        }
    }

    /// Trunk vertex with only primary height sway.
    pub fn trunk(height_weight: f32) -> Self {
        Self {
            height_weight: height_weight.clamp(0.0, 1.0),
            branch_weight: 0.0,
            flutter_weight: 0.0,
            branch_phase: 0.0,
            stiffness: 0.0,
        }
    }

    /// Branch vertex with primary sway plus phase-offset branch oscillation.
    pub fn branch(height_weight: f32, branch_weight: f32, branch_phase: f32) -> Self {
        Self {
            height_weight: height_weight.clamp(0.0, 1.0),
            branch_weight: branch_weight.clamp(0.0, 1.0),
            flutter_weight: 0.0,
            branch_phase: fract_euclid(branch_phase),
            stiffness: 0.0,
        }
    }

    /// Canopy leaf vertex with all three wind layers active.
    pub fn leaf(
        height_weight: f32,
        branch_weight: f32,
        flutter_weight: f32,
        branch_phase: f32,
    ) -> Self {
        Self {
            height_weight: height_weight.clamp(0.0, 1.0),
            branch_weight: branch_weight.clamp(0.0, 1.0),
            flutter_weight: flutter_weight.clamp(0.0, 1.0),
            branch_phase: fract_euclid(branch_phase),
            stiffness: 0.0,
        }
    }

    /// Returns a copy with all weights clamped into `[0.0, 1.0]` and finite.
    pub fn clamped(&self) -> Self {
        Self {
            height_weight: finite_or_zero(self.height_weight).clamp(0.0, 1.0),
            branch_weight: finite_or_zero(self.branch_weight).clamp(0.0, 1.0),
            flutter_weight: finite_or_zero(self.flutter_weight).clamp(0.0, 1.0),
            branch_phase: fract_euclid(finite_or_zero(self.branch_phase)),
            stiffness: finite_or_zero(self.stiffness).clamp(0.0, 1.0),
        }
    }

    /// Packs `(height, branch, flutter, phase)` into an RGBA8 vertex color attribute.
    pub fn pack_rgba8(&self) -> [u8; 4] {
        let c = self.clamped();
        [
            to_unorm8(c.height_weight),
            to_unorm8(c.branch_weight),
            to_unorm8(c.flutter_weight),
            to_unorm8(c.branch_phase),
        ]
    }

    /// Unpacks `(height, branch, flutter, phase)` from an RGBA8 vertex color attribute.
    pub fn unpack_rgba8(bytes: [u8; 4]) -> Self {
        Self {
            height_weight: f32::from(bytes[0]) / 255.0,
            branch_weight: f32::from(bytes[1]) / 255.0,
            flutter_weight: f32::from(bytes[2]) / 255.0,
            branch_phase: f32::from(bytes[3]) / 255.0,
            stiffness: 0.0,
        }
    }

    /// Effective flexibility multiplier derived from stiffness (`1.0 - stiffness`).
    pub fn flexibility(&self) -> f32 {
        1.0 - finite_or_zero(self.stiffness).clamp(0.0, 1.0)
    }
}

/// Lightweight branch skeleton segment used to derive hierarchical vertex weights.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BranchSegment {
    /// Local-space start position (closer to trunk/parent).
    pub start: Vec3,
    /// Local-space end position (branch tip).
    pub end: Vec3,
    /// Optional parent segment index in the hierarchy.
    pub parent: Option<usize>,
    /// Normalized phase offset `[0.0, 1.0]` assigned to this branch.
    pub phase: f32,
    /// Branch hierarchy depth (`0` = trunk, `1` = primary limb, `2+` = twig).
    pub level: u8,
}

impl BranchSegment {
    /// Computes the closest point parameter `t in [0.0, 1.0]` along this segment.
    pub fn project_param(&self, point: Vec3) -> f32 {
        let ab = self.end - self.start;
        let len_sq = ab.length_squared();
        if !len_sq.is_finite() || len_sq <= EPSILON_SQ {
            return 0.0;
        }
        ((point - self.start).dot(ab) / len_sq).clamp(0.0, 1.0)
    }

    /// Distance from `point` to the closest point on this branch segment.
    pub fn distance_to(&self, point: Vec3) -> (f32, f32) {
        let t = self.project_param(point);
        let closest = self.start.lerp(self.end, t);
        (point.distance(closest), t)
    }
}

/// Computes hierarchical [`FoliageVertexWeights`] for a vertex relative to a branch skeleton.
///
/// If `branches` is empty, falls back to height-only trunk sway.
pub fn compute_vertex_weights(
    position: Vec3,
    root: Vec3,
    canopy_height: f32,
    branches: &[BranchSegment],
    leaf_shell_radius: f32,
) -> FoliageVertexWeights {
    let safe_height = finite_or_zero(canopy_height);
    let height_weight = if safe_height > 1.0e-5 {
        ((position.y - root.y) / safe_height).clamp(0.0, 1.0)
    } else {
        0.0
    };

    if branches.is_empty() {
        return FoliageVertexWeights::trunk(height_weight);
    }

    let mut best_dist = f32::INFINITY;
    let mut best_t = 0.0;
    let mut best_seg: Option<&BranchSegment> = None;

    for seg in branches {
        let (dist, t) = seg.distance_to(position);
        if dist < best_dist {
            best_dist = dist;
            best_t = t;
            best_seg = Some(seg);
        }
    }

    let Some(seg) = best_seg else {
        return FoliageVertexWeights::trunk(height_weight);
    };

    let level_factor = if seg.level == 0 {
        0.0
    } else {
        (f32::from(seg.level) * 0.5).clamp(0.0, 1.0)
    };
    let branch_weight = (best_t * level_factor).clamp(0.0, 1.0);

    let radius = finite_or_zero(leaf_shell_radius);
    let flutter_weight = if radius > 1.0e-5 && seg.level > 0 {
        (best_dist / radius).clamp(0.0, 1.0) * (0.35 + 0.65 * best_t)
    } else {
        0.0
    };

    FoliageVertexWeights::leaf(height_weight, branch_weight, flutter_weight, seg.phase)
}

/// Breakdown of hierarchical displacement components for a single vertex.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FoliageWindSample {
    /// Final clamped displacement to add to the rest-pose position.
    pub displacement: Vec3,
    /// Primary trunk/canopy sway offset including vertical bend droop.
    pub trunk_sway: Vec3,
    /// Secondary branch oscillation offset.
    pub branch_sway: Vec3,
    /// High-frequency leaf edge flutter offset.
    pub flutter: Vec3,
    /// Local traveling gust wave intensity in `[0.0, 1.0]`.
    pub gust_factor: f32,
}

impl FoliageWindSample {
    /// Zero-displacement sample (pinned or calm air).
    pub const ZERO: Self = Self {
        displacement: Vec3::ZERO,
        trunk_sway: Vec3::ZERO,
        branch_sway: Vec3::ZERO,
        flutter: Vec3::ZERO,
        gust_factor: 0.0,
    };
}

/// Evaluator combining steady wind, traveling gust waves, branch sway, and leaf flutter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FoliageWindEvaluator {
    config: FoliageWindConfig,
}

impl Default for FoliageWindEvaluator {
    fn default() -> Self {
        Self::new(FoliageWindConfig::default())
    }
}

impl FoliageWindEvaluator {
    /// Creates a new evaluator with a sanitized copy of `config`.
    pub fn new(config: FoliageWindConfig) -> Self {
        Self {
            config: config.sanitized(),
        }
    }

    /// Returns the active sanitized wind configuration.
    pub fn config(&self) -> &FoliageWindConfig {
        &self.config
    }

    /// Updates the wind configuration, sanitizing invalid values.
    pub fn set_config(&mut self, config: FoliageWindConfig) {
        self.config = config.sanitized();
    }

    /// Evaluates the traveling gust wave at `world_pos` and `time`.
    pub fn evaluate_gust(&self, world_pos: Vec3, time: f32) -> GustSample {
        self.config.gust_wave().evaluate(world_pos, time)
    }

    /// Evaluates hierarchical wind displacement for a single vertex.
    pub fn evaluate_vertex(
        &self,
        local_pos: Vec3,
        normal: Vec3,
        weights: FoliageVertexWeights,
        instance_origin: Vec3,
        instance_seed: f32,
        time: f32,
    ) -> FoliageWindSample {
        let cfg = &self.config;
        let w = weights.clamped();
        let flexibility = w.flexibility();

        let dir = cfg.direction;
        let calm = (cfg.base_strength == 0.0 && cfg.gust_strength == 0.0)
            || dir == Vec2::ZERO
            || cfg.max_displacement == 0.0;
        let pinned = w.height_weight == 0.0 && w.branch_weight == 0.0 && w.flutter_weight == 0.0;

        if calm || pinned || flexibility == 0.0 {
            return FoliageWindSample::ZERO;
        }

        let t = finite_or_zero(time);
        let seed = finite_or_zero(instance_seed);
        let origin = sanitize_vec3(instance_origin);
        let lpos = sanitize_vec3(local_pos);
        let world_pos = origin + lpos;

        // Evaluate traveling gust wave at the instance origin for coherent trunk sway
        // blended slightly with local world position for broad canopies.
        let gust_sample_pos = origin.lerp(world_pos, 0.35);
        let gust = self.evaluate_gust(gust_sample_pos, t);
        let wind_force = cfg.base_strength + cfg.gust_strength * gust.factor;

        let wind_xz = Vec3::new(dir.x, 0.0, dir.y);
        let cross_xz = Vec3::new(-dir.y, 0.0, dir.x);

        // 1. Primary trunk/canopy sway with smooth quadratic height bending.
        let height_bend = w.height_weight * w.height_weight;
        let trunk_phase = t * cfg.trunk_frequency + seed * 1.73;
        let trunk_osc = smooth_triangle_wave(trunk_phase) * 2.0 - 1.0;
        let cross_osc = smooth_triangle_wave(trunk_phase * 0.67 + 0.31) * 2.0 - 1.0;

        let primary_mag = wind_force * (0.72 + 0.28 * trunk_osc) * height_bend * flexibility;
        let cross_mag = wind_force * 0.14 * cross_osc * height_bend * flexibility;
        let mut trunk_sway = wind_xz * primary_mag + cross_xz * cross_mag;

        // Approximate arc-length droop when the upper canopy bends far laterally.
        let horiz_sq = trunk_sway.x * trunk_sway.x + trunk_sway.z * trunk_sway.z;
        trunk_sway.y = -cfg.vertical_bend_factor * horiz_sq * flexibility;

        // 2. Secondary branch oscillation offset by per-branch phase and gust intensity.
        let branch_sway = if w.branch_weight > 0.0 && cfg.branch_amplitude > 0.0 {
            let phase_base = t * cfg.branch_frequency + w.branch_phase + seed * 3.17;
            let b_main = (phase_base * TAU).sin();
            let b_side = (phase_base * TAU * 0.73 + 1.1).cos();
            let b_vert = (phase_base * TAU * 1.19 + 2.3).sin() * 0.35;
            let branch_gain =
                cfg.branch_amplitude * (0.35 + 0.65 * gust.factor) * w.branch_weight * flexibility;
            (wind_xz * b_main + cross_xz * (b_side * 0.55) + Vec3::Y * b_vert) * branch_gain
        } else {
            Vec3::ZERO
        };

        // 3. High-frequency leaf edge flutter along vertex normal.
        let flutter = if w.flutter_weight > 0.0 && cfg.flutter_amplitude > 0.0 {
            let n = safe_normalize_or(normal, Vec3::Y);
            let spatial_phase = lpos.x * 1.7 + lpos.y * 2.3 + lpos.z * 1.9;
            let f_phase = t * cfg.flutter_frequency + w.branch_phase * 2.0 + spatial_phase * 0.15;
            let f_wave = smooth_triangle_wave(f_phase) * 2.0 - 1.0;
            let f_gain = cfg.flutter_amplitude
                * (0.25 + 0.75 * gust.factor)
                * w.flutter_weight
                * flexibility;
            n * (f_wave * f_gain)
        } else {
            Vec3::ZERO
        };

        let mut displacement = trunk_sway + branch_sway + flutter;
        let max_d = cfg.max_displacement;
        let disp_sq = displacement.length_squared();
        if disp_sq > max_d * max_d && disp_sq.is_finite() {
            displacement *= max_d / disp_sq.sqrt();
        } else if !disp_sq.is_finite() {
            displacement = Vec3::ZERO;
        }

        FoliageWindSample {
            displacement,
            trunk_sway,
            branch_sway,
            flutter,
            gust_factor: gust.factor,
        }
    }

    /// Convenience helper returning the deformed local-space vertex position.
    pub fn evaluate_vertex_position(
        &self,
        local_pos: Vec3,
        normal: Vec3,
        weights: FoliageVertexWeights,
        instance_origin: Vec3,
        instance_seed: f32,
        time: f32,
    ) -> Vec3 {
        let sample = self.evaluate_vertex(
            local_pos,
            normal,
            weights,
            instance_origin,
            instance_seed,
            time,
        );
        sanitize_vec3(local_pos) + sample.displacement
    }

    /// Evaluates wind deformation for a batch of vertices into `out_positions`.
    ///
    /// Processes `min(positions.len(), normals.len(), weights.len(), out_positions.len())` items.
    // Parallel-slice batch API: each attribute is a distinct buffer; a params
    // struct would add ceremony without clarifying the signature.
    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_batch(
        &self,
        positions: &[Vec3],
        normals: &[Vec3],
        weights: &[FoliageVertexWeights],
        instance_origin: Vec3,
        instance_seed: f32,
        time: f32,
        out_positions: &mut [Vec3],
    ) -> usize {
        let count = positions
            .len()
            .min(normals.len())
            .min(weights.len())
            .min(out_positions.len());
        for i in 0..count {
            out_positions[i] = self.evaluate_vertex_position(
                positions[i],
                normals[i],
                weights[i],
                instance_origin,
                instance_seed,
                time,
            );
        }
        count
    }
}

/// Smoothstep polynomial `x^2 * (3 - 2x)` for `x in [0, 1]`.
#[inline]
pub fn smooth_curve(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Periodic Euclidean fractional part in `[0.0, 1.0)` that behaves continuously for negatives.
#[inline]
pub fn fract_euclid(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    x - x.floor()
}

/// Periodic triangle wave in `[0.0, 1.0]`.
#[inline]
pub fn triangle_wave(x: f32) -> f32 {
    (fract_euclid(x + 0.5) * 2.0 - 1.0).abs()
}

/// Smooth periodic triangle wave in `[0.0, 1.0]`, matching common GPU foliage shaders.
#[inline]
pub fn smooth_triangle_wave(x: f32) -> f32 {
    smooth_curve(triangle_wave(x))
}

#[inline]
fn to_unorm8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[inline]
fn finite_or_zero(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

#[inline]
fn finite_non_neg(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

#[inline]
fn sanitize_dir2(dir: Vec2) -> Vec2 {
    if !dir.is_finite() {
        return Vec2::ZERO;
    }
    let len_sq = dir.length_squared();
    if len_sq <= EPSILON_SQ {
        Vec2::ZERO
    } else {
        dir / len_sq.sqrt()
    }
}

#[inline]
fn sanitize_vec3(v: Vec3) -> Vec3 {
    Vec3::new(
        finite_or_zero(v.x),
        finite_or_zero(v.y),
        finite_or_zero(v.z),
    )
}

#[inline]
fn safe_normalize_or(v: Vec3, fallback: Vec3) -> Vec3 {
    let sv = sanitize_vec3(v);
    let len_sq = sv.length_squared();
    if len_sq <= EPSILON_SQ {
        fallback
    } else {
        sv / len_sq.sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1.0e-5;

    #[test]
    fn wave_helpers_are_bounded_and_periodic() {
        for i in -200..=200 {
            let x = i as f32 * 0.037;
            let tri = triangle_wave(x);
            let stri = smooth_triangle_wave(x);
            assert!((0.0..=1.0).contains(&tri), "triangle_wave({x}) = {tri}");
            assert!(
                (0.0..=1.0).contains(&stri),
                "smooth_triangle_wave({x}) = {stri}"
            );
            assert!((stri - smooth_triangle_wave(x + 1.0)).abs() < 1.0e-4);
            assert!((stri - smooth_triangle_wave(x - 3.0)).abs() < 1.0e-4);
        }
        assert!(fract_euclid(f32::NAN).abs() < EPS);
        assert!(fract_euclid(f32::INFINITY).abs() < EPS);
    }

    #[test]
    fn calm_wind_produces_zero_displacement() {
        let eval = FoliageWindEvaluator::new(FoliageWindConfig::calm());
        let sample = eval.evaluate_vertex(
            Vec3::new(0.5, 4.0, 0.2),
            Vec3::X,
            FoliageVertexWeights::leaf(1.0, 1.0, 1.0, 0.3),
            Vec3::new(10.0, 0.0, -5.0),
            1.2,
            2.5,
        );
        assert_eq!(sample, FoliageWindSample::ZERO);
    }

    #[test]
    fn pinned_root_and_rigid_vertices_never_move() {
        let eval = FoliageWindEvaluator::new(FoliageWindConfig::storm());

        let pinned = eval.evaluate_vertex(
            Vec3::ZERO,
            Vec3::Y,
            FoliageVertexWeights::pinned(),
            Vec3::new(3.0, 0.0, 4.0),
            0.7,
            1.5,
        );
        assert_eq!(pinned.displacement, Vec3::ZERO);

        let rigid = FoliageVertexWeights {
            height_weight: 1.0,
            branch_weight: 1.0,
            flutter_weight: 1.0,
            branch_phase: 0.4,
            stiffness: 1.0,
        };
        let rigid_sample = eval.evaluate_vertex(
            Vec3::new(1.0, 5.0, 0.0),
            Vec3::Z,
            rigid,
            Vec3::ZERO,
            0.0,
            3.0,
        );
        assert_eq!(rigid_sample.displacement, Vec3::ZERO);
    }

    #[test]
    fn zero_direction_disables_wind_and_gust() {
        let mut cfg = FoliageWindConfig::breeze();
        cfg.direction = Vec2::ZERO;
        let eval = FoliageWindEvaluator::new(cfg);

        let gust = eval.evaluate_gust(Vec3::new(4.0, 2.0, 8.0), 1.0);
        assert_eq!(gust.factor, 0.0);
        assert_eq!(gust.gradient, Vec2::ZERO);

        let sample = eval.evaluate_vertex(
            Vec3::new(0.0, 3.0, 0.0),
            Vec3::Y,
            FoliageVertexWeights::leaf(1.0, 0.8, 0.6, 0.2),
            Vec3::ZERO,
            0.0,
            1.0,
        );
        assert_eq!(sample, FoliageWindSample::ZERO);
    }

    #[test]
    fn higher_height_weight_sways_more_and_droops_down() {
        let eval = FoliageWindEvaluator::new(FoliageWindConfig::strong_wind());
        let low = eval.evaluate_vertex(
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::Y,
            FoliageVertexWeights::trunk(0.25),
            Vec3::ZERO,
            0.0,
            1.2,
        );
        let high = eval.evaluate_vertex(
            Vec3::new(0.0, 5.0, 0.0),
            Vec3::Y,
            FoliageVertexWeights::trunk(1.0),
            Vec3::ZERO,
            0.0,
            1.2,
        );

        assert!(high.trunk_sway.length() > low.trunk_sway.length());
        assert!(
            high.trunk_sway.y < 0.0,
            "expected downward droop from arc bend"
        );
        assert!(high.branch_sway == Vec3::ZERO);
        assert!(high.flutter == Vec3::ZERO);
    }

    #[test]
    fn branch_and_flutter_layers_isolate_cleanly() {
        let eval = FoliageWindEvaluator::new(FoliageWindConfig::breeze());

        let branch_only = eval.evaluate_vertex(
            Vec3::new(1.0, 2.0, 0.0),
            Vec3::X,
            FoliageVertexWeights::branch(0.0, 1.0, 0.15),
            Vec3::ZERO,
            0.0,
            0.7,
        );
        assert_eq!(branch_only.trunk_sway, Vec3::ZERO);
        assert_ne!(branch_only.branch_sway, Vec3::ZERO);
        assert_eq!(branch_only.flutter, Vec3::ZERO);

        let flutter_only = eval.evaluate_vertex(
            Vec3::new(1.0, 2.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            FoliageVertexWeights::leaf(0.0, 0.0, 1.0, 0.2),
            Vec3::ZERO,
            0.0,
            0.31,
        );
        assert_eq!(flutter_only.trunk_sway, Vec3::ZERO);
        assert_eq!(flutter_only.branch_sway, Vec3::ZERO);
        assert_eq!(flutter_only.flutter.x, 0.0);
        assert_eq!(flutter_only.flutter.y, 0.0);
    }

    #[test]
    fn gust_wave_travels_in_wind_direction() {
        let wave = GustWave {
            direction: Vec2::X,
            speed: 5.0,
            wavelength: 10.0,
            sharpness: 2.0,
            turbulence: 0.0,
        };
        let a = wave.evaluate(Vec3::new(2.0, 0.0, 0.0), 0.0);
        let b = wave.evaluate(Vec3::new(7.0, 0.0, 0.0), 1.0);
        assert!(
            (a.factor - b.factor).abs() < 1.0e-4,
            "wave should translate by speed * dt"
        );
        assert!((0.0..=1.0).contains(&a.factor));
        assert!(a.gradient.is_finite());
    }

    #[test]
    fn max_displacement_clamp_is_enforced() {
        let mut cfg = FoliageWindConfig::storm();
        cfg.base_strength = 50.0;
        cfg.gust_strength = 50.0;
        cfg.max_displacement = 0.75;
        let eval = FoliageWindEvaluator::new(cfg);

        let sample = eval.evaluate_vertex(
            Vec3::new(0.0, 6.0, 0.0),
            Vec3::Y,
            FoliageVertexWeights::leaf(1.0, 1.0, 1.0, 0.5),
            Vec3::ZERO,
            0.0,
            0.4,
        );
        assert!(sample.displacement.length() <= 0.75 + 1.0e-4);
    }

    #[test]
    fn nan_and_inf_inputs_do_not_poison_output() {
        let cfg = FoliageWindConfig {
            direction: Vec2::new(f32::NAN, 1.0),
            base_strength: f32::INFINITY,
            gust_strength: -5.0,
            gust_speed: f32::NAN,
            gust_wavelength: -10.0,
            gust_sharpness: f32::INFINITY,
            gust_turbulence: f32::NAN,
            trunk_frequency: -1.0,
            branch_frequency: f32::NAN,
            flutter_frequency: f32::INFINITY,
            branch_amplitude: -2.0,
            flutter_amplitude: f32::NAN,
            vertical_bend_factor: f32::INFINITY,
            max_displacement: f32::NAN,
        };
        let eval = FoliageWindEvaluator::new(cfg);
        let sample = eval.evaluate_vertex(
            Vec3::new(f32::NAN, 2.0, f32::INFINITY),
            Vec3::ZERO,
            FoliageVertexWeights {
                height_weight: f32::NAN,
                branch_weight: 2.0,
                flutter_weight: -1.0,
                branch_phase: f32::INFINITY,
                stiffness: f32::NAN,
            },
            Vec3::new(f32::NEG_INFINITY, 0.0, 0.0),
            f32::NAN,
            f32::INFINITY,
        );
        assert!(sample.displacement.is_finite());
        assert_eq!(sample.displacement, Vec3::ZERO);
    }

    #[test]
    fn weight_rgba8_packing_round_trips() {
        let original = FoliageVertexWeights::leaf(0.5, 0.25, 0.75, 0.8);
        let packed = original.pack_rgba8();
        let unpacked = FoliageVertexWeights::unpack_rgba8(packed);
        assert!((original.height_weight - unpacked.height_weight).abs() < 1.0 / 255.0);
        assert!((original.branch_weight - unpacked.branch_weight).abs() < 1.0 / 255.0);
        assert!((original.flutter_weight - unpacked.flutter_weight).abs() < 1.0 / 255.0);
        assert!((original.branch_phase - unpacked.branch_phase).abs() < 1.0 / 255.0);
    }

    #[test]
    fn compute_vertex_weights_handles_empty_and_branched_skeletons() {
        let trunk_only =
            compute_vertex_weights(Vec3::new(0.0, 2.0, 0.0), Vec3::ZERO, 4.0, &[], 1.0);
        assert!((trunk_only.height_weight - 0.5).abs() < EPS);
        assert_eq!(trunk_only.branch_weight, 0.0);
        assert_eq!(trunk_only.flutter_weight, 0.0);

        let branches = [
            BranchSegment {
                start: Vec3::ZERO,
                end: Vec3::new(0.0, 3.0, 0.0),
                parent: None,
                phase: 0.0,
                level: 0,
            },
            BranchSegment {
                start: Vec3::new(0.0, 2.0, 0.0),
                end: Vec3::new(2.0, 3.0, 0.0),
                parent: Some(0),
                phase: 0.42,
                level: 1,
            },
        ];
        let leaf =
            compute_vertex_weights(Vec3::new(2.2, 3.4, 0.0), Vec3::ZERO, 4.0, &branches, 1.0);
        assert!(leaf.height_weight > 0.7);
        assert!(leaf.branch_weight > 0.4);
        assert!(leaf.flutter_weight > 0.2);
        assert!((leaf.branch_phase - 0.42).abs() < EPS);
    }

    #[test]
    fn batch_evaluation_handles_mismatched_lengths() {
        let eval = FoliageWindEvaluator::new(FoliageWindConfig::breeze());
        let positions = [
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 3.0, 0.0),
            Vec3::new(0.0, 5.0, 0.0),
        ];
        let normals = [Vec3::Y, Vec3::X];
        let weights = [
            FoliageVertexWeights::trunk(0.2),
            FoliageVertexWeights::leaf(0.8, 0.5, 0.5, 0.1),
        ];
        let mut out = [Vec3::ZERO; 4];

        let processed = eval.evaluate_batch(
            &positions,
            &normals,
            &weights,
            Vec3::ZERO,
            0.5,
            1.0,
            &mut out,
        );
        assert_eq!(processed, 2);
        assert!(out[0].is_finite());
        assert!(out[1].is_finite());
        assert_eq!(out[2], Vec3::ZERO);
    }

    #[test]
    fn config_and_uniform_serialize_round_trip() {
        let cfg = FoliageWindConfig::strong_wind();
        let json = serde_json::to_string(&cfg).expect("serialize FoliageWindConfig");
        let back: FoliageWindConfig =
            serde_json::from_str(&json).expect("deserialize FoliageWindConfig");
        assert_eq!(cfg, back);

        let uniform = cfg.to_gpu_uniform(3.25);
        assert_eq!(uniform.misc[3], 3.25);
        let u_json = serde_json::to_string(&uniform).expect("serialize GPU uniform");
        let u_back: FoliageWindGpuUniform =
            serde_json::from_str(&u_json).expect("deserialize GPU uniform");
        assert_eq!(uniform, u_back);
    }
}
