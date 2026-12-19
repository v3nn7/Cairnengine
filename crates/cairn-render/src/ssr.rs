//! Screen-space reflection (SSR) configuration, ray-march scheduling, fade curves,
//! and confidence-weighted blending.
//!
//! All vector helpers follow right-handed view-space conventions:
//! - `normal`: unit surface normal pointing outward from the surface.
//! - `view_dir`: unit vector pointing from the surface point **toward** the camera.
//! - `reflect_dir`: unit vector pointing **along** the outgoing reflected ray.

use std::fmt;

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Preset quality tiers for screen-space reflections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SsrQuality {
    /// Low step count suitable for integrated GPUs or fast previews.
    Low,
    /// Balanced step count and refinement for general real-time rendering.
    #[default]
    Medium,
    /// High step count with tighter thickness tolerance and finer refinement.
    High,
    /// Maximum quality preset with long march distance and tight depth bias.
    Ultra,
}

impl SsrQuality {
    /// Returns the default [`SsrSettings`] tuned for this quality tier.
    #[must_use]
    pub fn preset(self) -> SsrSettings {
        SsrSettings::from_quality(self)
    }
}

/// Validation errors returned by [`SsrSettings::validate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SsrConfigError {
    /// `max_distance` must be finite and strictly greater than zero.
    InvalidMaxDistance,
    /// `stride` must be finite and strictly greater than zero.
    InvalidStride,
    /// `stride_growth` must be finite and at least `1.0`.
    InvalidStrideGrowth,
    /// `thickness` must be finite and strictly greater than zero.
    InvalidThickness,
    /// `depth_bias` must be finite and non-negative.
    InvalidDepthBias,
    /// `max_roughness` must be finite and in `[0.0, 1.0]`.
    InvalidMaxRoughness,
    /// `roughness_fade_start` must be finite and in `[0.0, max_roughness]`.
    InvalidRoughnessFadeStart,
    /// `edge_fade_margin` must be finite and in `(0.0, 0.5]`.
    InvalidEdgeFadeMargin,
    /// `grazing_fade_start` must be finite and in `[0.0, 1.0]`.
    InvalidGrazingFadeStart,
    /// `facing_camera_fade_start` / `facing_camera_fade_end` are invalid or inverted.
    InvalidFacingCameraFade,
    /// `intensity` must be finite and non-negative.
    InvalidIntensity,
    /// `jitter` must be finite and in `[0.0, 1.0]`.
    InvalidJitter,
    /// `temporal_stability` must be finite and in `[0.0, 1.0]`.
    InvalidTemporalStability,
}

impl fmt::Display for SsrConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            Self::InvalidMaxDistance => "max_distance must be finite and > 0",
            Self::InvalidStride => "stride must be finite and > 0",
            Self::InvalidStrideGrowth => "stride_growth must be finite and >= 1.0",
            Self::InvalidThickness => "thickness must be finite and > 0",
            Self::InvalidDepthBias => "depth_bias must be finite and >= 0",
            Self::InvalidMaxRoughness => "max_roughness must be finite and in [0, 1]",
            Self::InvalidRoughnessFadeStart => {
                "roughness_fade_start must be finite and in [0, max_roughness]"
            }
            Self::InvalidEdgeFadeMargin => "edge_fade_margin must be finite and in (0, 0.5]",
            Self::InvalidGrazingFadeStart => "grazing_fade_start must be finite and in [0, 1]",
            Self::InvalidFacingCameraFade => {
                "facing_camera fade thresholds must be finite, in [-1, 1], and start <= end"
            }
            Self::InvalidIntensity => "intensity must be finite and >= 0",
            Self::InvalidJitter => "jitter must be finite and in [0, 1]",
            Self::InvalidTemporalStability => "temporal_stability must be finite and in [0, 1]",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for SsrConfigError {}

/// Runtime configuration for the screen-space reflection pass.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SsrSettings {
    /// Enables or disables the SSR pass.
    pub enabled: bool,
    /// Quality tier label associated with these settings.
    pub quality: SsrQuality,
    /// Maximum number of coarse march steps along the reflected ray.
    pub max_steps: u32,
    /// Number of binary-search refinement iterations performed after a coarse hit.
    pub binary_search_steps: u32,
    /// Maximum ray travel distance in view/world units.
    pub max_distance: f32,
    /// Base step distance for step `0` before exponential growth is applied.
    pub stride: f32,
    /// Per-step multiplicative stride growth factor (`1.0` for uniform marching).
    pub stride_growth: f32,
    /// Maximum depth-buffer thickness considered a valid surface intersection.
    pub thickness: f32,
    /// Small offset along the ray/normal to prevent self-intersection.
    pub depth_bias: f32,
    /// Roughness value at which SSR confidence reaches `0.0`.
    pub max_roughness: f32,
    /// Roughness value at which SSR begins fading toward the fallback reflection.
    pub roughness_fade_start: f32,
    /// Normalized UV margin width (`(0, 0.5]`) over which screen-border fading occurs.
    pub edge_fade_margin: f32,
    /// Minimum `dot(N, V)` below which grazing reflections smoothly attenuate.
    pub grazing_fade_start: f32,
    /// `dot(V, R)` threshold where reflections directed toward the camera start fading.
    pub facing_camera_fade_start: f32,
    /// `dot(V, R)` threshold where reflections directed toward the camera fully vanish.
    pub facing_camera_fade_end: f32,
    /// Overall SSR blend multiplier (`>= 0.0`).
    pub intensity: f32,
    /// Dithered initial step jitter scale in `[0.0, 1.0]`.
    pub jitter: f32,
    /// History blend weight for temporal stabilization in `[0.0, 1.0]`.
    pub temporal_stability: f32,
}

impl Default for SsrSettings {
    fn default() -> Self {
        Self::from_quality(SsrQuality::Medium)
    }
}

impl SsrSettings {
    /// Builds a preset configuration for the given [`SsrQuality`] tier.
    #[must_use]
    pub fn from_quality(quality: SsrQuality) -> Self {
        match quality {
            SsrQuality::Low => Self {
                enabled: true,
                quality,
                max_steps: 24,
                binary_search_steps: 4,
                max_distance: 24.0,
                stride: 0.45,
                stride_growth: 1.08,
                thickness: 0.35,
                depth_bias: 0.02,
                max_roughness: 0.55,
                roughness_fade_start: 0.25,
                edge_fade_margin: 0.12,
                grazing_fade_start: 0.18,
                facing_camera_fade_start: 0.5,
                facing_camera_fade_end: 0.85,
                intensity: 1.0,
                jitter: 0.75,
                temporal_stability: 0.85,
            },
            SsrQuality::Medium => Self {
                enabled: true,
                quality,
                max_steps: 48,
                binary_search_steps: 6,
                max_distance: 40.0,
                stride: 0.28,
                stride_growth: 1.05,
                thickness: 0.22,
                depth_bias: 0.015,
                max_roughness: 0.70,
                roughness_fade_start: 0.35,
                edge_fade_margin: 0.10,
                grazing_fade_start: 0.12,
                facing_camera_fade_start: 0.55,
                facing_camera_fade_end: 0.90,
                intensity: 1.0,
                jitter: 0.50,
                temporal_stability: 0.90,
            },
            SsrQuality::High => Self {
                enabled: true,
                quality,
                max_steps: 80,
                binary_search_steps: 8,
                max_distance: 64.0,
                stride: 0.18,
                stride_growth: 1.035,
                thickness: 0.14,
                depth_bias: 0.01,
                max_roughness: 0.82,
                roughness_fade_start: 0.45,
                edge_fade_margin: 0.08,
                grazing_fade_start: 0.08,
                facing_camera_fade_start: 0.60,
                facing_camera_fade_end: 0.92,
                intensity: 1.0,
                jitter: 0.35,
                temporal_stability: 0.92,
            },
            SsrQuality::Ultra => Self {
                enabled: true,
                quality,
                max_steps: 128,
                binary_search_steps: 10,
                max_distance: 100.0,
                stride: 0.12,
                stride_growth: 1.025,
                thickness: 0.09,
                depth_bias: 0.006,
                max_roughness: 0.92,
                roughness_fade_start: 0.55,
                edge_fade_margin: 0.06,
                grazing_fade_start: 0.05,
                facing_camera_fade_start: 0.65,
                facing_camera_fade_end: 0.95,
                intensity: 1.0,
                jitter: 0.25,
                temporal_stability: 0.94,
            },
        }
    }

    /// Validates that all numeric fields are finite and within safe bounds.
    pub fn validate(&self) -> Result<(), SsrConfigError> {
        if !self.max_distance.is_finite() || self.max_distance <= 0.0 {
            return Err(SsrConfigError::InvalidMaxDistance);
        }
        if !self.stride.is_finite() || self.stride <= 0.0 {
            return Err(SsrConfigError::InvalidStride);
        }
        if !self.stride_growth.is_finite() || self.stride_growth < 1.0 {
            return Err(SsrConfigError::InvalidStrideGrowth);
        }
        if !self.thickness.is_finite() || self.thickness <= 0.0 {
            return Err(SsrConfigError::InvalidThickness);
        }
        if !self.depth_bias.is_finite() || self.depth_bias < 0.0 {
            return Err(SsrConfigError::InvalidDepthBias);
        }
        if !self.max_roughness.is_finite() || !(0.0..=1.0).contains(&self.max_roughness) {
            return Err(SsrConfigError::InvalidMaxRoughness);
        }
        if !self.roughness_fade_start.is_finite()
            || self.roughness_fade_start < 0.0
            || self.roughness_fade_start > self.max_roughness
        {
            return Err(SsrConfigError::InvalidRoughnessFadeStart);
        }
        if !self.edge_fade_margin.is_finite()
            || self.edge_fade_margin <= 0.0
            || self.edge_fade_margin > 0.5
        {
            return Err(SsrConfigError::InvalidEdgeFadeMargin);
        }
        if !self.grazing_fade_start.is_finite()
            || !(0.0..=1.0).contains(&self.grazing_fade_start)
        {
            return Err(SsrConfigError::InvalidGrazingFadeStart);
        }
        if !self.facing_camera_fade_start.is_finite()
            || !self.facing_camera_fade_end.is_finite()
            || !(-1.0..=1.0).contains(&self.facing_camera_fade_start)
            || !(-1.0..=1.0).contains(&self.facing_camera_fade_end)
            || self.facing_camera_fade_start > self.facing_camera_fade_end
        {
            return Err(SsrConfigError::InvalidFacingCameraFade);
        }
        if !self.intensity.is_finite() || self.intensity < 0.0 {
            return Err(SsrConfigError::InvalidIntensity);
        }
        if !self.jitter.is_finite() || !(0.0..=1.0).contains(&self.jitter) {
            return Err(SsrConfigError::InvalidJitter);
        }
        if !self.temporal_stability.is_finite()
            || !(0.0..=1.0).contains(&self.temporal_stability)
        {
            return Err(SsrConfigError::InvalidTemporalStability);
        }
        Ok(())
    }

    /// Returns a copy with all numeric fields clamped into valid, finite ranges.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let max_distance = if self.max_distance.is_finite() && self.max_distance > 0.0 {
            self.max_distance
        } else {
            Self::default().max_distance
        };
        let stride = if self.stride.is_finite() && self.stride > 0.0 {
            self.stride
        } else {
            Self::default().stride
        };
        let stride_growth = if self.stride_growth.is_finite() {
            self.stride_growth.max(1.0)
        } else {
            1.0
        };
        let thickness = if self.thickness.is_finite() && self.thickness > 0.0 {
            self.thickness
        } else {
            Self::default().thickness
        };
        let depth_bias = finite_non_negative(self.depth_bias, 0.0);
        let max_roughness = finite_clamp01(self.max_roughness, 0.0);
        let roughness_fade_start =
            finite_clamp01(self.roughness_fade_start, 0.0).min(max_roughness);
        let edge_fade_margin = if self.edge_fade_margin.is_finite() {
            self.edge_fade_margin.clamp(1.0e-4, 0.5)
        } else {
            0.10
        };
        let grazing_fade_start = finite_clamp01(self.grazing_fade_start, 0.0);
        let facing_start = if self.facing_camera_fade_start.is_finite() {
            self.facing_camera_fade_start.clamp(-1.0, 1.0)
        } else {
            0.55
        };
        let facing_end = if self.facing_camera_fade_end.is_finite() {
            self.facing_camera_fade_end.clamp(facing_start, 1.0)
        } else {
            facing_start.max(0.90)
        };
        let intensity = finite_non_negative(self.intensity, 0.0);
        let jitter = finite_clamp01(self.jitter, 0.0);
        let temporal_stability = finite_clamp01(self.temporal_stability, 0.0);

        Self {
            enabled: self.enabled,
            quality: self.quality,
            max_steps: self.max_steps,
            binary_search_steps: self.binary_search_steps,
            max_distance,
            stride,
            stride_growth,
            thickness,
            depth_bias,
            max_roughness,
            roughness_fade_start,
            edge_fade_margin,
            grazing_fade_start,
            facing_camera_fade_start: facing_start,
            facing_camera_fade_end: facing_end,
            intensity,
            jitter,
            temporal_stability,
        }
    }

    /// Generates the ray-march step schedule with zero initial jitter.
    #[must_use]
    pub fn step_schedule(&self) -> Vec<SsrStep> {
        self.step_schedule_jittered(0.0)
    }

    /// Generates the ray-march step schedule using a normalized jitter value in `[0.0, 1.0]`.
    ///
    /// Steps are strictly monotonically ordered in `distance` and stop once `max_steps`
    /// is reached or the cumulative distance reaches `max_distance`.
    #[must_use]
    pub fn step_schedule_jittered(&self, jitter_sample: f32) -> Vec<SsrStep> {
        let cfg = self.sanitized();
        if cfg.max_steps == 0 {
            return Vec::new();
        }

        let jitter_fraction = finite_clamp01(jitter_sample, 0.0) * cfg.jitter;
        let mut steps = Vec::with_capacity(cfg.max_steps as usize);
        let mut distance = cfg.depth_bias + cfg.stride * jitter_fraction;
        let mut current_step = cfg.stride;

        for index in 0..cfg.max_steps {
            if distance >= cfg.max_distance {
                break;
            }
            let remaining = cfg.max_distance - distance;
            let step_size = current_step.min(remaining);
            let next_distance = (distance + step_size).min(cfg.max_distance);
            let mip_level = (step_size / cfg.stride).max(1.0).log2().max(0.0);

            steps.push(SsrStep {
                index,
                distance: next_distance,
                step_size,
                mip_level,
            });

            distance = next_distance;
            if distance >= cfg.max_distance {
                break;
            }
            current_step *= cfg.stride_growth;
        }

        steps
    }

    /// Serializes these settings to pretty-printed JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes settings from JSON.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

/// A single scheduled step along an SSR ray march.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SsrStep {
    /// Zero-based step index.
    pub index: u32,
    /// Cumulative ray distance at the end of this step.
    pub distance: f32,
    /// Length of this step interval.
    pub step_size: f32,
    /// Suggested hierarchical-Z / color-pyramid mip level for sampling at this step.
    pub mip_level: f32,
}

/// Binary-search refinement over a bracketed intersection interval `[t_near, t_far]`.
///
/// The predicate `is_behind_depth(t)` should return `true` when the ray sample at `t`
/// is behind (deeper than) the depth buffer surface.
#[must_use]
pub fn refine_hit_distance<F>(
    t_near: f32,
    t_far: f32,
    iterations: u32,
    mut is_behind_depth: F,
) -> f32
where
    F: FnMut(f32) -> bool,
{
    let mut lo = if t_near.is_finite() { t_near } else { 0.0 };
    let mut hi = if t_far.is_finite() { t_far } else { lo };
    if hi < lo {
        std::mem::swap(&mut lo, &mut hi);
    }

    for _ in 0..iterations {
        let mid = 0.5 * (lo + hi);
        if is_behind_depth(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }

    0.5 * (lo + hi)
}

/// Geometric hit and surface parameters used to evaluate SSR confidence.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SsrHit {
    /// Normalized screen-space UV coordinate of the hit in `[0.0, 1.0]^2`.
    pub uv: Vec2,
    /// Traveled distance along the reflected ray from origin to hit point.
    pub hit_distance: f32,
    /// Depth difference between the ray sample and the scene depth buffer (`ray - scene`).
    pub depth_delta: f32,
    /// Unit surface normal at the reflection origin.
    pub normal: Vec3,
    /// Unit direction from the reflection origin toward the camera.
    pub view_dir: Vec3,
    /// Unit direction of the outgoing reflected ray.
    pub reflect_dir: Vec3,
    /// Surface GGX roughness in `[0.0, 1.0]`.
    pub roughness: f32,
    /// True if the hit sample struck the back side of a surface.
    pub hit_backface: bool,
}

/// Per-factor breakdown of SSR confidence for tuning and debug visualization.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct SsrConfidence {
    /// Screen-edge vignette fade in `[0.0, 1.0]`.
    pub edge: f32,
    /// Surface roughness fade in `[0.0, 1.0]`.
    pub roughness: f32,
    /// Combined grazing angle and camera-facing fade in `[0.0, 1.0]`.
    pub grazing: f32,
    /// Ray-distance attenuation in `[0.0, 1.0]`.
    pub distance: f32,
    /// Depth-thickness acceptance factor in `[0.0, 1.0]`.
    pub thickness: f32,
    /// Final combined blend weight in `[0.0, 1.0]`.
    pub total: f32,
}

/// Smooth Hermite interpolation clamped to `[0.0, 1.0]`.
#[inline]
#[must_use]
pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if !edge0.is_finite() || !edge1.is_finite() || !x.is_finite() {
        return 0.0;
    }
    let span = edge1 - edge0;
    if span.abs() <= f32::EPSILON {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / span).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Computes the screen-edge fade factor for a hit UV in `[0.0, 1.0]^2`.
///
/// Returns `1.0` inside the interior `[margin, 1.0 - margin]^2`, smoothly fades to `0.0`
/// along the border, and returns `0.0` outside `[0.0, 1.0]^2` or for non-finite inputs.
#[must_use]
pub fn screen_edge_fade(uv: Vec2, margin: f32) -> f32 {
    if !uv.is_finite() || !margin.is_finite() {
        return 0.0;
    }
    if uv.x <= 0.0 || uv.x >= 1.0 || uv.y <= 0.0 || uv.y >= 1.0 {
        return 0.0;
    }
    let m = margin.clamp(1.0e-4, 0.5);
    let fade_x = smoothstep(0.0, m, uv.x) * smoothstep(0.0, m, 1.0 - uv.x);
    let fade_y = smoothstep(0.0, m, uv.y) * smoothstep(0.0, m, 1.0 - uv.y);
    (fade_x * fade_y).clamp(0.0, 1.0)
}

/// Computes the roughness fade factor in `[0.0, 1.0]`.
///
/// Surfaces with `roughness <= fade_start` return `1.0`; surfaces with
/// `roughness >= max_roughness` return `0.0`.
#[must_use]
pub fn roughness_fade(roughness: f32, fade_start: f32, max_roughness: f32) -> f32 {
    if !roughness.is_finite() || !fade_start.is_finite() || !max_roughness.is_finite() {
        return 0.0;
    }
    let max_r = max_roughness.clamp(0.0, 1.0);
    let start_r = fade_start.clamp(0.0, max_r);
    if max_r <= 0.0 || roughness >= max_r {
        return 0.0;
    }
    if roughness <= start_r {
        return 1.0;
    }
    (1.0 - smoothstep(start_r, max_r, roughness)).clamp(0.0, 1.0)
}

/// Attenuates reflections at extreme grazing angles (`dot(N, V) -> 0`).
#[must_use]
pub fn grazing_angle_fade(n_dot_v: f32, fade_start: f32) -> f32 {
    if !n_dot_v.is_finite() || !fade_start.is_finite() || n_dot_v <= 0.0 {
        return 0.0;
    }
    let start = fade_start.clamp(0.0, 1.0);
    if start <= f32::EPSILON {
        return 1.0;
    }
    smoothstep(0.0, start, n_dot_v.clamp(0.0, 1.0))
}

/// Attenuates reflected rays that travel back toward the camera (`dot(V, R) -> 1`).
#[must_use]
pub fn facing_camera_fade(
    view_dir: Vec3,
    reflect_dir: Vec3,
    fade_start: f32,
    fade_end: f32,
) -> f32 {
    if !view_dir.is_finite()
        || !reflect_dir.is_finite()
        || !fade_start.is_finite()
        || !fade_end.is_finite()
    {
        return 0.0;
    }
    let v = view_dir.normalize_or_zero();
    let r = reflect_dir.normalize_or_zero();
    if v == Vec3::ZERO || r == Vec3::ZERO {
        return 0.0;
    }
    let start = fade_start.clamp(-1.0, 1.0);
    let end = fade_end.clamp(start, 1.0);
    let cos_theta = v.dot(r).clamp(-1.0, 1.0);
    if cos_theta <= start {
        return 1.0;
    }
    if cos_theta >= end {
        return 0.0;
    }
    (1.0 - smoothstep(start, end, cos_theta)).clamp(0.0, 1.0)
}

/// Combined grazing and camera-facing fade curve in `[0.0, 1.0]`.
#[must_use]
pub fn grazing_fade(
    normal: Vec3,
    view_dir: Vec3,
    reflect_dir: Vec3,
    grazing_start: f32,
    facing_start: f32,
    facing_end: f32,
) -> f32 {
    let n = normal.normalize_or_zero();
    let v = view_dir.normalize_or_zero();
    if n == Vec3::ZERO || v == Vec3::ZERO {
        return 0.0;
    }
    let n_dot_v = n.dot(v);
    let angle = grazing_angle_fade(n_dot_v, grazing_start);
    let facing = facing_camera_fade(v, reflect_dir, facing_start, facing_end);
    (angle * facing).clamp(0.0, 1.0)
}

/// Smoothly fades hits approaching `max_distance` over the final 25% of the range.
#[must_use]
pub fn distance_fade(hit_distance: f32, max_distance: f32) -> f32 {
    if !hit_distance.is_finite() || !max_distance.is_finite() || max_distance <= 0.0 {
        return 0.0;
    }
    if hit_distance < 0.0 || hit_distance >= max_distance {
        return 0.0;
    }
    let fade_start = max_distance * 0.75;
    if hit_distance <= fade_start {
        return 1.0;
    }
    (1.0 - smoothstep(fade_start, max_distance, hit_distance)).clamp(0.0, 1.0)
}

/// Evaluates depth-thickness acceptance in `[0.0, 1.0]`.
///
/// Negative deltas (in front of the surface) or deltas exceeding `thickness` return `0.0`.
#[must_use]
pub fn thickness_fade(depth_delta: f32, thickness: f32) -> f32 {
    if !depth_delta.is_finite() || !thickness.is_finite() || thickness <= 0.0 {
        return 0.0;
    }
    if depth_delta < 0.0 || depth_delta >= thickness {
        return 0.0;
    }
    (1.0 - smoothstep(thickness * 0.5, thickness, depth_delta)).clamp(0.0, 1.0)
}

/// Evaluates the full confidence breakdown for a candidate SSR hit.
#[must_use]
pub fn compute_confidence(settings: &SsrSettings, hit: &SsrHit) -> SsrConfidence {
    if !settings.enabled || hit.hit_backface {
        return SsrConfidence::default();
    }

    let cfg = settings.sanitized();
    let edge = screen_edge_fade(hit.uv, cfg.edge_fade_margin);
    let roughness = roughness_fade(hit.roughness, cfg.roughness_fade_start, cfg.max_roughness);
    let grazing = grazing_fade(
        hit.normal,
        hit.view_dir,
        hit.reflect_dir,
        cfg.grazing_fade_start,
        cfg.facing_camera_fade_start,
        cfg.facing_camera_fade_end,
    );
    let distance = distance_fade(hit.hit_distance, cfg.max_distance);
    let thickness = thickness_fade(hit.depth_delta, cfg.thickness);

    let total = (edge * roughness * grazing * distance * thickness * cfg.intensity).clamp(0.0, 1.0);

    SsrConfidence {
        edge,
        roughness,
        grazing,
        distance,
        thickness,
        total,
    }
}

/// Computes the normalized outgoing reflection direction for a surface normal and view vector.
///
/// `view_dir` points from the surface **toward** the camera.
#[must_use]
pub fn compute_reflect_dir(view_dir: Vec3, normal: Vec3) -> Vec3 {
    let v = view_dir.normalize_or_zero();
    let n = normal.normalize_or_zero();
    if v == Vec3::ZERO || n == Vec3::ZERO {
        return Vec3::ZERO;
    }
    let incident = -v;
    incident.reflect(n).normalize_or_zero()
}

/// Computes the Schlick Fresnel approximation for `n_dot_v` and base reflectance `f0`.
#[must_use]
pub fn schlick_fresnel(n_dot_v: f32, f0: Vec3) -> Vec3 {
    let cos_theta = finite_clamp01(n_dot_v, 0.0);
    let f = (1.0 - cos_theta).powi(5);
    let base = if f0.is_finite() {
        f0.clamp(Vec3::ZERO, Vec3::ONE)
    } else {
        Vec3::ZERO
    };
    base + (Vec3::ONE - base) * f
}

/// Blends an SSR color against a fallback reflection (e.g., IBL probe or cubemap).
#[must_use]
pub fn blend_with_fallback(ssr_color: Vec3, fallback_color: Vec3, confidence: f32) -> Vec3 {
    let w = finite_clamp01(confidence, 0.0);
    let ssr = finite_vec3(ssr_color);
    let fallback = finite_vec3(fallback_color);
    fallback.lerp(ssr, w)
}

/// Composites the confidence-blended reflection over a base surface color using Fresnel weight.
#[must_use]
pub fn composite_reflection(
    base_color: Vec3,
    ssr_color: Vec3,
    fallback_color: Vec3,
    confidence: f32,
    fresnel: Vec3,
) -> Vec3 {
    let base = finite_vec3(base_color);
    let reflection = blend_with_fallback(ssr_color, fallback_color, confidence);
    let f = if fresnel.is_finite() {
        fresnel.clamp(Vec3::ZERO, Vec3::ONE)
    } else {
        Vec3::ZERO
    };
    base + (reflection - base) * f
}

#[inline]
fn finite_clamp01(value: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        fallback
    }
}

#[inline]
fn finite_non_negative(value: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        fallback
    }
}

#[inline]
fn finite_vec3(v: Vec3) -> Vec3 {
    if v.is_finite() { v } else { Vec3::ZERO }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_hit() -> SsrHit {
        SsrHit {
            uv: Vec2::new(0.5, 0.5),
            hit_distance: 4.0,
            depth_delta: 0.02,
            normal: Vec3::Y,
            view_dir: Vec3::new(0.0, 0.6, 0.8).normalize(),
            reflect_dir: Vec3::new(0.0, 0.6, -0.8).normalize(),
            roughness: 0.1,
            hit_backface: false,
        }
    }

    #[test]
    fn quality_presets_are_valid_and_ordered() {
        let low = SsrQuality::Low.preset();
        let med = SsrQuality::Medium.preset();
        let high = SsrQuality::High.preset();
        let ultra = SsrQuality::Ultra.preset();

        for cfg in [low, med, high, ultra] {
            assert!(cfg.validate().is_ok());
        }

        assert!(low.max_steps < med.max_steps);
        assert!(med.max_steps < high.max_steps);
        assert!(high.max_steps < ultra.max_steps);

        assert!(low.max_distance < ultra.max_distance);
        assert!(low.thickness > ultra.thickness);
        assert!(low.binary_search_steps < ultra.binary_search_steps);
    }

    #[test]
    fn json_roundtrip_preserves_settings() {
        let original = SsrQuality::High.preset();
        let json = original.to_json().expect("serialize");
        let parsed = SsrSettings::from_json(&json).expect("deserialize");
        assert_eq!(original, parsed);
    }

    #[test]
    fn validation_catches_invalid_values() {
        let mut cfg = SsrSettings::default();
        cfg.max_distance = 0.0;
        assert_eq!(cfg.validate(), Err(SsrConfigError::InvalidMaxDistance));

        cfg = SsrSettings::default();
        cfg.stride = f32::NAN;
        assert_eq!(cfg.validate(), Err(SsrConfigError::InvalidStride));

        cfg = SsrSettings::default();
        cfg.stride_growth = 0.9;
        assert_eq!(cfg.validate(), Err(SsrConfigError::InvalidStrideGrowth));

        cfg = SsrSettings::default();
        cfg.thickness = -1.0;
        assert_eq!(cfg.validate(), Err(SsrConfigError::InvalidThickness));

        cfg = SsrSettings::default();
        cfg.depth_bias = -0.1;
        assert_eq!(cfg.validate(), Err(SsrConfigError::InvalidDepthBias));

        cfg = SsrSettings::default();
        cfg.max_roughness = 1.2;
        assert_eq!(cfg.validate(), Err(SsrConfigError::InvalidMaxRoughness));

        cfg = SsrSettings::default();
        cfg.roughness_fade_start = cfg.max_roughness + 0.05;
        assert_eq!(
            cfg.validate(),
            Err(SsrConfigError::InvalidRoughnessFadeStart)
        );

        cfg = SsrSettings::default();
        cfg.edge_fade_margin = 0.6;
        assert_eq!(cfg.validate(), Err(SsrConfigError::InvalidEdgeFadeMargin));

        cfg = SsrSettings::default();
        cfg.facing_camera_fade_start = 0.95;
        cfg.facing_camera_fade_end = 0.5;
        assert_eq!(cfg.validate(), Err(SsrConfigError::InvalidFacingCameraFade));

        cfg = SsrSettings::default();
        cfg.intensity = f32::INFINITY;
        assert_eq!(cfg.validate(), Err(SsrConfigError::InvalidIntensity));
    }

    #[test]
    fn sanitized_recovers_from_nan_and_out_of_range() {
        let broken = SsrSettings {
            enabled: true,
            quality: SsrQuality::Medium,
            max_steps: 10,
            binary_search_steps: 2,
            max_distance: f32::NAN,
            stride: -2.0,
            stride_growth: 0.5,
            thickness: f32::INFINITY,
            depth_bias: -5.0,
            max_roughness: 2.0,
            roughness_fade_start: 1.5,
            edge_fade_margin: -1.0,
            grazing_fade_start: f32::NAN,
            facing_camera_fade_start: 0.8,
            facing_camera_fade_end: 0.2,
            intensity: -1.0,
            jitter: 3.0,
            temporal_stability: -0.2,
        };
        let clean = broken.sanitized();
        assert!(clean.validate().is_ok());
    }

    #[test]
    fn step_schedule_uniform_and_exponential() {
        let uniform = SsrSettings {
            max_steps: 5,
            max_distance: 10.0,
            stride: 1.0,
            stride_growth: 1.0,
            depth_bias: 0.0,
            jitter: 0.0,
            ..SsrSettings::default()
        };
        let steps = uniform.step_schedule();
        assert_eq!(steps.len(), 5);
        for (i, s) in steps.iter().enumerate() {
            assert_eq!(s.index, i as u32);
            assert!((s.step_size - 1.0).abs() < 1.0e-5);
            assert!((s.distance - (i as f32 + 1.0)).abs() < 1.0e-5);
            assert!(s.mip_level.abs() < 1.0e-5);
        }

        let expo = SsrSettings {
            max_steps: 10,
            max_distance: 100.0,
            stride: 1.0,
            stride_growth: 2.0,
            depth_bias: 0.0,
            jitter: 0.0,
            ..SsrSettings::default()
        };
        let expo_steps = expo.step_schedule();
        assert!(!expo_steps.is_empty());
        assert!(expo_steps.last().unwrap().distance <= 100.0);
        assert!(expo_steps[1].step_size > expo_steps[0].step_size);
        assert!(expo_steps[1].mip_level > expo_steps[0].mip_level);
    }

    #[test]
    fn step_schedule_respects_jitter_and_zero_steps() {
        let mut cfg = SsrSettings {
            max_steps: 0,
            ..SsrSettings::default()
        };
        assert!(cfg.step_schedule().is_empty());

        cfg.max_steps = 4;
        cfg.stride = 1.0;
        cfg.stride_growth = 1.0;
        cfg.depth_bias = 0.0;
        cfg.jitter = 1.0;

        let base = cfg.step_schedule_jittered(0.0);
        let jittered = cfg.step_schedule_jittered(0.5);
        assert!((jittered[0].distance - base[0].distance - 0.5).abs() < 1.0e-5);
    }

    #[test]
    fn binary_refinement_converges_on_surface() {
        let true_depth = 3.75_f32;
        let refined = refine_hit_distance(2.0, 6.0, 20, |t| t >= true_depth);
        assert!((refined - true_depth).abs() < 1.0e-4);

        // Inverted bounds are handled safely.
        let swapped = refine_hit_distance(6.0, 2.0, 20, |t| t >= true_depth);
        assert!((swapped - true_depth).abs() < 1.0e-4);
    }

    #[test]
    fn screen_edge_fade_curves() {
        assert!((screen_edge_fade(Vec2::new(0.5, 0.5), 0.1) - 1.0).abs() < 1.0e-6);
        assert_eq!(screen_edge_fade(Vec2::new(0.0, 0.5), 0.1), 0.0);
        assert_eq!(screen_edge_fade(Vec2::new(1.0, 0.5), 0.1), 0.0);
        assert_eq!(screen_edge_fade(Vec2::new(-0.05, 0.5), 0.1), 0.0);
        assert_eq!(screen_edge_fade(Vec2::new(f32::NAN, 0.5), 0.1), 0.0);

        let mid_edge = screen_edge_fade(Vec2::new(0.05, 0.5), 0.1);
        assert!((mid_edge - 0.5).abs() < 1.0e-5);
    }

    #[test]
    fn roughness_fade_curves() {
        assert_eq!(roughness_fade(0.1, 0.3, 0.7), 1.0);
        assert_eq!(roughness_fade(0.7, 0.3, 0.7), 0.0);
        assert_eq!(roughness_fade(0.9, 0.3, 0.7), 0.0);
        assert!((roughness_fade(0.5, 0.3, 0.7) - 0.5).abs() < 1.0e-5);
        assert_eq!(roughness_fade(f32::NAN, 0.3, 0.7), 0.0);
    }

    #[test]
    fn grazing_and_facing_camera_fade_curves() {
        assert_eq!(grazing_angle_fade(0.0, 0.2), 0.0);
        assert_eq!(grazing_angle_fade(-0.1, 0.2), 0.0);
        assert_eq!(grazing_angle_fade(0.4, 0.2), 1.0);

        let v = Vec3::Z;
        // Reflecting straight back toward camera fades out.
        assert_eq!(facing_camera_fade(v, Vec3::Z, 0.5, 0.9), 0.0);
        // Reflecting away from camera keeps full weight.
        assert_eq!(facing_camera_fade(v, -Vec3::Z, 0.5, 0.9), 1.0);
        assert_eq!(facing_camera_fade(Vec3::ZERO, Vec3::Z, 0.5, 0.9), 0.0);
    }

    #[test]
    fn distance_and_thickness_fade_curves() {
        assert_eq!(distance_fade(5.0, 10.0), 1.0);
        assert!(distance_fade(8.75, 10.0) > 0.0 && distance_fade(8.75, 10.0) < 1.0);
        assert_eq!(distance_fade(10.0, 10.0), 0.0);
        assert_eq!(distance_fade(-0.1, 10.0), 0.0);

        assert_eq!(thickness_fade(0.05, 0.2), 1.0);
        assert_eq!(thickness_fade(-0.01, 0.2), 0.0);
        assert_eq!(thickness_fade(0.25, 0.2), 0.0);
        assert!((thickness_fade(0.15, 0.2) - 0.5).abs() < 1.0e-5);
    }

    #[test]
    fn confidence_and_blend_behavior() {
        let cfg = SsrSettings::default();
        let hit = sample_hit();

        let conf = compute_confidence(&cfg, &hit);
        assert!((conf.total - 1.0).abs() < 1.0e-5);

        let mut disabled = cfg;
        disabled.enabled = false;
        assert_eq!(compute_confidence(&disabled, &hit).total, 0.0);

        let mut backface = hit;
        backface.hit_backface = true;
        assert_eq!(compute_confidence(&cfg, &backface).total, 0.0);

        let mut near_edge = hit;
        near_edge.uv = Vec2::new(0.02, 0.5);
        assert!(compute_confidence(&cfg, &near_edge).total < conf.total);

        let ssr = Vec3::new(1.0, 0.0, 0.0);
        let fallback = Vec3::new(0.0, 0.0, 1.0);
        assert_eq!(blend_with_fallback(ssr, fallback, 0.0), fallback);
        assert_eq!(blend_with_fallback(ssr, fallback, 1.0), ssr);
        assert_eq!(
            blend_with_fallback(ssr, fallback, 0.5),
            Vec3::new(0.5, 0.0, 0.5)
        );

        let base = Vec3::splat(0.2);
        let comp = composite_reflection(base, ssr, fallback, 1.0, Vec3::splat(0.5));
        assert!((comp - Vec3::new(0.6, 0.1, 0.1)).length() < 1.0e-5);
    }

    #[test]
    fn reflect_dir_and_fresnel_helpers() {
        let v = Vec3::new(0.0, 1.0, 1.0).normalize();
        let r = compute_reflect_dir(v, Vec3::Y);
        let expected = Vec3::new(0.0, 1.0, -1.0).normalize();
        assert!((r - expected).length() < 1.0e-5);

        let f0 = Vec3::splat(0.04);
        assert!((schlick_fresnel(1.0, f0) - f0).length() < 1.0e-6);
        assert!((schlick_fresnel(0.0, f0) - Vec3::ONE).length() < 1.0e-6);
    }
}
