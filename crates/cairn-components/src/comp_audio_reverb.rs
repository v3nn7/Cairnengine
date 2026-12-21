//! Spatial audio reverb zone component.
//!
//! Defines spherical reverb volumes with configurable inner/outer radii,
//! acoustic presets, decay/mix parameters, falloff curves, and distance-based
//! attenuation weighting.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Minimum allowed reverb decay time (RT60) in seconds.
pub const MIN_DECAY_TIME: f32 = 0.05;
/// Maximum allowed reverb decay time (RT60) in seconds.
pub const MAX_DECAY_TIME: f32 = 20.0;
/// Maximum allowed pre-delay in seconds.
pub const MAX_PRE_DELAY: f32 = 0.5;

/// Built-in acoustic room presets for [`AudioReverbZoneComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ReverbPreset {
    /// Balanced medium indoor room.
    #[default]
    Room,
    /// Tight, low-decay small interior.
    SmallRoom,
    /// Large concert hall with warm tail.
    Hall,
    /// Massive resonant stone cathedral.
    Cathedral,
    /// Deep rocky cavern with long echo decay.
    Cave,
    /// Metallic cylindrical tunnel or sewer pipe.
    SewerPipe,
    /// Subtle open-air early reflections.
    Outdoor,
    /// Heavily damped submerged environment.
    Underwater,
    /// User-customized parameters not tied to a built-in preset.
    Custom,
}

impl ReverbPreset {
    /// Returns all built-in (non-[`ReverbPreset::Custom`]) presets.
    pub const fn built_in() -> &'static [ReverbPreset] {
        &[
            Self::Room,
            Self::SmallRoom,
            Self::Hall,
            Self::Cathedral,
            Self::Cave,
            Self::SewerPipe,
            Self::Outdoor,
            Self::Underwater,
        ]
    }

    /// Returns the default acoustic parameters for this preset, or `None` for
    /// [`ReverbPreset::Custom`].
    pub const fn params(self) -> Option<ReverbParameters> {
        match self {
            Self::Room => Some(ReverbParameters {
                decay_time: 1.2,
                pre_delay: 0.02,
                wet_mix: 0.35,
                dry_mix: 0.90,
                room_size: 0.45,
                damping: 0.50,
                diffusion: 0.70,
            }),
            Self::SmallRoom => Some(ReverbParameters {
                decay_time: 0.55,
                pre_delay: 0.008,
                wet_mix: 0.28,
                dry_mix: 0.95,
                room_size: 0.20,
                damping: 0.60,
                diffusion: 0.65,
            }),
            Self::Hall => Some(ReverbParameters {
                decay_time: 2.8,
                pre_delay: 0.04,
                wet_mix: 0.48,
                dry_mix: 0.85,
                room_size: 0.75,
                damping: 0.42,
                diffusion: 0.85,
            }),
            Self::Cathedral => Some(ReverbParameters {
                decay_time: 6.5,
                pre_delay: 0.08,
                wet_mix: 0.68,
                dry_mix: 0.70,
                room_size: 0.95,
                damping: 0.30,
                diffusion: 0.92,
            }),
            Self::Cave => Some(ReverbParameters {
                decay_time: 4.2,
                pre_delay: 0.06,
                wet_mix: 0.62,
                dry_mix: 0.78,
                room_size: 0.85,
                damping: 0.35,
                diffusion: 0.80,
            }),
            Self::SewerPipe => Some(ReverbParameters {
                decay_time: 2.4,
                pre_delay: 0.035,
                wet_mix: 0.72,
                dry_mix: 0.72,
                room_size: 0.55,
                damping: 0.22,
                diffusion: 0.90,
            }),
            Self::Outdoor => Some(ReverbParameters {
                decay_time: 0.35,
                pre_delay: 0.015,
                wet_mix: 0.12,
                dry_mix: 1.00,
                room_size: 0.90,
                damping: 0.78,
                diffusion: 0.40,
            }),
            Self::Underwater => Some(ReverbParameters {
                decay_time: 1.8,
                pre_delay: 0.01,
                wet_mix: 0.82,
                dry_mix: 0.40,
                room_size: 0.60,
                damping: 0.95,
                diffusion: 0.75,
            }),
            Self::Custom => None,
        }
    }
}

/// Core acoustic parameters defining a reverb response.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReverbParameters {
    /// Reverb tail decay time (RT60) in seconds.
    pub decay_time: f32,
    /// Delay before the diffuse reverb tail begins, in seconds.
    pub pre_delay: f32,
    /// Wet (reverberated) signal level in `0.0..=1.0`.
    pub wet_mix: f32,
    /// Dry (direct) signal level in `0.0..=1.0`.
    pub dry_mix: f32,
    /// Normalized perceived room size in `0.0..=1.0`.
    pub room_size: f32,
    /// High-frequency absorption factor in `0.0..=1.0`.
    pub damping: f32,
    /// Echo density / diffusion factor in `0.0..=1.0`.
    pub diffusion: f32,
}

impl Default for ReverbParameters {
    fn default() -> Self {
        ReverbPreset::Room
            .params()
            .expect("built-in Room preset must define parameters")
    }
}

impl ReverbParameters {
    /// Returns a copy with all fields replaced by finite, clamped values.
    pub fn sanitized(self) -> Self {
        Self {
            decay_time: clamp_finite(self.decay_time, MIN_DECAY_TIME, MAX_DECAY_TIME, 1.2),
            pre_delay: clamp_finite(self.pre_delay, 0.0, MAX_PRE_DELAY, 0.02),
            wet_mix: clamp_unit(self.wet_mix, 0.35),
            dry_mix: clamp_unit(self.dry_mix, 0.90),
            room_size: clamp_unit(self.room_size, 0.45),
            damping: clamp_unit(self.damping, 0.50),
            diffusion: clamp_unit(self.diffusion, 0.70),
        }
    }

    /// Linearly interpolates between `self` and `other` using `t` clamped to `0.0..=1.0`.
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let a = self.sanitized();
        let b = other.sanitized();
        let k = clamp_unit(t, 0.0);
        Self {
            decay_time: lerp_f32(a.decay_time, b.decay_time, k),
            pre_delay: lerp_f32(a.pre_delay, b.pre_delay, k),
            wet_mix: lerp_f32(a.wet_mix, b.wet_mix, k),
            dry_mix: lerp_f32(a.dry_mix, b.dry_mix, k),
            room_size: lerp_f32(a.room_size, b.room_size, k),
            damping: lerp_f32(a.damping, b.damping, k),
            diffusion: lerp_f32(a.diffusion, b.diffusion, k),
        }
    }
}

/// Falloff curve used between a reverb zone's inner and outer radii.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ReverbFalloffCurve {
    /// Cubic Hermite smoothstep (`1 - (3t^2 - 2t^3)`).
    #[default]
    SmoothStep,
    /// Straight linear ramp (`1 - t`).
    Linear,
    /// Quadratic ease-out drop (`(1 - t)^2`).
    Quadratic,
    /// Constant full weight (`1.0`) up to the outer radius.
    Constant,
}

impl ReverbFalloffCurve {
    /// Evaluates the attenuation weight for a normalized distance `t` in `0.0..=1.0`,
    /// where `0.0` is the inner radius boundary and `1.0` is the outer radius boundary.
    pub fn evaluate(self, normalized_t: f32) -> f32 {
        if !normalized_t.is_finite() {
            return 0.0;
        }
        let t = normalized_t.clamp(0.0, 1.0);
        match self {
            Self::SmoothStep => {
                let s = t * t * (3.0 - 2.0 * t);
                1.0 - s
            }
            Self::Linear => 1.0 - t,
            Self::Quadratic => {
                let inv = 1.0 - t;
                inv * inv
            }
            Self::Constant => {
                if t >= 1.0 {
                    0.0
                } else {
                    1.0
                }
            }
        }
    }
}

/// Component describing a spherical spatial audio reverb zone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioReverbZoneComponent {
    /// Whether this reverb zone contributes to audio processing.
    pub enabled: bool,
    /// Active acoustic preset (`Custom` when parameters are manually overridden).
    pub preset: ReverbPreset,
    /// Radius inside which the reverb weight is at full strength (`1.0`).
    pub inner_radius: f32,
    /// Radius beyond which the reverb weight drops to `0.0`.
    pub outer_radius: f32,
    /// Transition curve between `inner_radius` and `outer_radius`.
    pub falloff: ReverbFalloffCurve,
    /// Reverb tail decay time (RT60) in seconds.
    pub decay_time: f32,
    /// Pre-delay before the reverb tail starts, in seconds.
    pub pre_delay: f32,
    /// Target wet signal mix inside the inner radius (`0.0..=1.0`).
    pub wet_mix: f32,
    /// Target dry signal mix inside the inner radius (`0.0..=1.0`).
    pub dry_mix: f32,
    /// Normalized perceived room size (`0.0..=1.0`).
    pub room_size: f32,
    /// High-frequency absorption factor (`0.0..=1.0`).
    pub damping: f32,
    /// Echo density / diffusion (`0.0..=1.0`).
    pub diffusion: f32,
    /// Priority used when multiple reverb zones overlap (higher wins).
    pub priority: i32,
    /// Additional multiplier applied to the zone's computed attenuation weight (`0.0..=1.0`).
    pub blend_weight: f32,
}

impl Default for AudioReverbZoneComponent {
    fn default() -> Self {
        let p = ReverbParameters::default();
        Self {
            enabled: true,
            preset: ReverbPreset::Room,
            inner_radius: 5.0,
            outer_radius: 15.0,
            falloff: ReverbFalloffCurve::SmoothStep,
            decay_time: p.decay_time,
            pre_delay: p.pre_delay,
            wet_mix: p.wet_mix,
            dry_mix: p.dry_mix,
            room_size: p.room_size,
            damping: p.damping,
            diffusion: p.diffusion,
            priority: 0,
            blend_weight: 1.0,
        }
    }
}

impl AudioReverbZoneComponent {
    /// Creates a new reverb zone with the given preset and inner/outer radii.
    ///
    /// Invalid or inverted radii are sanitized so `0.0 <= inner_radius <= outer_radius`.
    pub fn new(preset: ReverbPreset, inner_radius: f32, outer_radius: f32) -> Self {
        let mut zone = Self::from_preset(preset);
        zone.set_radii(inner_radius, outer_radius);
        zone
    }

    /// Creates a new reverb zone initialized from a [`ReverbPreset`].
    pub fn from_preset(preset: ReverbPreset) -> Self {
        let mut zone = Self::default();
        zone.apply_preset(preset);
        zone
    }

    /// Applies a room preset. If `preset` is [`ReverbPreset::Custom`], current
    /// parameter values are preserved and only the preset tag is updated.
    pub fn apply_preset(&mut self, preset: ReverbPreset) {
        self.preset = preset;
        if let Some(p) = preset.params() {
            self.decay_time = p.decay_time;
            self.pre_delay = p.pre_delay;
            self.wet_mix = p.wet_mix;
            self.dry_mix = p.dry_mix;
            self.room_size = p.room_size;
            self.damping = p.damping;
            self.diffusion = p.diffusion;
        }
    }

    /// Sets inner and outer radii, clamping non-finite or negative values and
    /// ensuring `outer_radius >= inner_radius`.
    pub fn set_radii(&mut self, inner_radius: f32, outer_radius: f32) {
        let inner = if inner_radius.is_finite() {
            inner_radius.max(0.0)
        } else {
            0.0
        };
        let outer = if outer_radius.is_finite() {
            outer_radius.max(inner)
        } else {
            inner
        };
        self.inner_radius = inner;
        self.outer_radius = outer;
    }

    /// Sets the decay time (clamped to [`MIN_DECAY_TIME`]..=[`MAX_DECAY_TIME`])
    /// and marks the preset as [`ReverbPreset::Custom`] if the value changes.
    pub fn set_decay_time(&mut self, decay_time: f32) {
        let clamped = clamp_finite(decay_time, MIN_DECAY_TIME, MAX_DECAY_TIME, self.decay_time);
        if (clamped - self.decay_time).abs() > f32::EPSILON {
            self.decay_time = clamped;
            self.preset = ReverbPreset::Custom;
        }
    }

    /// Sets wet and dry mix levels (clamped to `0.0..=1.0`) and marks the preset
    /// as [`ReverbPreset::Custom`] if either value changes.
    pub fn set_mix(&mut self, wet_mix: f32, dry_mix: f32) {
        let wet = clamp_unit(wet_mix, self.wet_mix);
        let dry = clamp_unit(dry_mix, self.dry_mix);
        if (wet - self.wet_mix).abs() > f32::EPSILON || (dry - self.dry_mix).abs() > f32::EPSILON {
            self.wet_mix = wet;
            self.dry_mix = dry;
            self.preset = ReverbPreset::Custom;
        }
    }

    /// Returns the zone's acoustic parameters as a [`ReverbParameters`] struct.
    pub const fn parameters(&self) -> ReverbParameters {
        ReverbParameters {
            decay_time: self.decay_time,
            pre_delay: self.pre_delay,
            wet_mix: self.wet_mix,
            dry_mix: self.dry_mix,
            room_size: self.room_size,
            damping: self.damping,
            diffusion: self.diffusion,
        }
    }

    /// Replaces the zone's acoustic parameters with sanitized values and marks
    /// the preset as [`ReverbPreset::Custom`].
    pub fn set_parameters(&mut self, params: ReverbParameters) {
        let p = params.sanitized();
        self.preset = ReverbPreset::Custom;
        self.decay_time = p.decay_time;
        self.pre_delay = p.pre_delay;
        self.wet_mix = p.wet_mix;
        self.dry_mix = p.dry_mix;
        self.room_size = p.room_size;
        self.damping = p.damping;
        self.diffusion = p.diffusion;
    }

    /// Clamps every numeric field into a valid finite range.
    pub fn sanitize(&mut self) {
        self.set_radii(self.inner_radius, self.outer_radius);
        let p = self.parameters().sanitized();
        self.decay_time = p.decay_time;
        self.pre_delay = p.pre_delay;
        self.wet_mix = p.wet_mix;
        self.dry_mix = p.dry_mix;
        self.room_size = p.room_size;
        self.damping = p.damping;
        self.diffusion = p.diffusion;
        self.blend_weight = clamp_unit(self.blend_weight, 1.0);
    }

    /// Returns `true` if all numeric fields are finite and within valid bounds.
    pub fn is_valid(&self) -> bool {
        self.inner_radius.is_finite()
            && self.outer_radius.is_finite()
            && self.inner_radius >= 0.0
            && self.outer_radius >= self.inner_radius
            && self.decay_time.is_finite()
            && (MIN_DECAY_TIME..=MAX_DECAY_TIME).contains(&self.decay_time)
            && self.pre_delay.is_finite()
            && (0.0..=MAX_PRE_DELAY).contains(&self.pre_delay)
            && is_unit(self.wet_mix)
            && is_unit(self.dry_mix)
            && is_unit(self.room_size)
            && is_unit(self.damping)
            && is_unit(self.diffusion)
            && is_unit(self.blend_weight)
    }

    /// Computes the distance attenuation weight in `0.0..=1.0` for a given scalar
    /// distance from the zone center.
    ///
    /// Returns `0.0` when disabled, when `distance` is non-finite, or when
    /// `distance` is outside `outer_radius`. Negative distances are treated as
    /// `0.0` (inside the inner radius).
    pub fn attenuation_weight_at_distance(&self, distance: f32) -> f32 {
        if !self.enabled || !distance.is_finite() {
            return 0.0;
        }
        let blend = clamp_unit(self.blend_weight, 0.0);
        if blend <= 0.0 {
            return 0.0;
        }

        let inner = if self.inner_radius.is_finite() {
            self.inner_radius.max(0.0)
        } else {
            return 0.0;
        };
        let outer = if self.outer_radius.is_finite() {
            self.outer_radius.max(inner)
        } else {
            return 0.0;
        };

        let d = distance.max(0.0);
        if d <= inner {
            return blend;
        }
        if d >= outer {
            return 0.0;
        }

        let span = outer - inner;
        if span <= f32::EPSILON {
            return 0.0;
        }

        let t = (d - inner) / span;
        self.falloff.evaluate(t) * blend
    }

    /// Computes the distance attenuation weight between `zone_center` and `listener_pos`.
    pub fn attenuation_weight(&self, zone_center: Vec3, listener_pos: Vec3) -> f32 {
        if !zone_center.is_finite() || !listener_pos.is_finite() {
            return 0.0;
        }
        let distance = zone_center.distance(listener_pos);
        self.attenuation_weight_at_distance(distance)
    }

    /// Returns `true` if `point` lies inside (or on the boundary of) the outer radius.
    pub fn contains_point(&self, zone_center: Vec3, point: Vec3) -> bool {
        if !zone_center.is_finite() || !point.is_finite() || !self.outer_radius.is_finite() {
            return false;
        }
        let r = self.outer_radius.max(0.0);
        zone_center.distance_squared(point) <= r * r
    }

    /// Computes the attenuated `(wet_mix, dry_mix)` pair at `listener_pos`.
    ///
    /// At weight `0.0` (outside the zone), returns `(0.0, 1.0)`. At weight `1.0`
    /// (inside the inner radius), returns `(self.wet_mix, self.dry_mix)`.
    pub fn effective_wet_dry(&self, zone_center: Vec3, listener_pos: Vec3) -> (f32, f32) {
        let w = self.attenuation_weight(zone_center, listener_pos);
        let wet = clamp_unit(self.wet_mix, 0.0) * w;
        let dry = lerp_f32(1.0, clamp_unit(self.dry_mix, 1.0), w);
        (wet, dry)
    }

    /// Linearly blends acoustic parameters from `self` toward `other` by `t`.
    pub fn blend_parameters(&self, other: &Self, t: f32) -> ReverbParameters {
        self.parameters().lerp(other.parameters(), t)
    }

    /// Returns `true` if `self` takes precedence over `other` when overlapping.
    ///
    /// Higher `priority` wins; ties break by higher `blend_weight`, then smaller
    /// `outer_radius` (more localized zone).
    pub fn is_dominant_over(&self, other: &Self) -> bool {
        if self.priority != other.priority {
            return self.priority > other.priority;
        }
        let bw_self = clamp_unit(self.blend_weight, 0.0);
        let bw_other = clamp_unit(other.blend_weight, 0.0);
        if (bw_self - bw_other).abs() > f32::EPSILON {
            return bw_self > bw_other;
        }
        self.outer_radius < other.outer_radius
    }
}

#[inline]
fn is_unit(v: f32) -> bool {
    v.is_finite() && (0.0..=1.0).contains(&v)
}

#[inline]
fn clamp_unit(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        fallback.clamp(0.0, 1.0)
    }
}

#[inline]
fn clamp_finite(v: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        fallback.clamp(min, max)
    }
}

#[inline]
fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-5;

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() <= EPS
    }

    #[test]
    fn default_zone_is_valid_room_preset() {
        let zone = AudioReverbZoneComponent::default();
        assert!(zone.enabled);
        assert_eq!(zone.preset, ReverbPreset::Room);
        assert!(zone.is_valid());
        assert_eq!(zone.parameters(), ReverbPreset::Room.params().unwrap());
        assert!(zone.inner_radius < zone.outer_radius);
    }

    #[test]
    fn all_built_in_presets_have_valid_parameters() {
        for &preset in ReverbPreset::built_in() {
            let zone = AudioReverbZoneComponent::from_preset(preset);
            assert_eq!(zone.preset, preset);
            assert!(zone.is_valid(), "preset {preset:?} should be valid");
        }
        assert!(ReverbPreset::Custom.params().is_none());
    }

    #[test]
    fn apply_custom_preset_preserves_parameters() {
        let mut zone = AudioReverbZoneComponent::from_preset(ReverbPreset::Cathedral);
        let before = zone.parameters();
        zone.apply_preset(ReverbPreset::Custom);
        assert_eq!(zone.preset, ReverbPreset::Custom);
        assert_eq!(zone.parameters(), before);
    }

    #[test]
    fn set_radii_sanitizes_negative_inverted_and_nan() {
        let mut zone = AudioReverbZoneComponent::default();
        zone.set_radii(20.0, 10.0);
        assert!(approx_eq(zone.inner_radius, 20.0));
        assert!(approx_eq(zone.outer_radius, 20.0));

        zone.set_radii(-5.0, 8.0);
        assert!(approx_eq(zone.inner_radius, 0.0));
        assert!(approx_eq(zone.outer_radius, 8.0));

        zone.set_radii(f32::NAN, f32::INFINITY);
        assert!(approx_eq(zone.inner_radius, 0.0));
        assert!(approx_eq(zone.outer_radius, 0.0));
    }

    #[test]
    fn setters_clamp_and_switch_to_custom() {
        let mut zone = AudioReverbZoneComponent::from_preset(ReverbPreset::Hall);
        zone.set_decay_time(999.0);
        assert_eq!(zone.preset, ReverbPreset::Custom);
        assert!(approx_eq(zone.decay_time, MAX_DECAY_TIME));

        zone.set_decay_time(-1.0);
        assert!(approx_eq(zone.decay_time, MIN_DECAY_TIME));

        zone.apply_preset(ReverbPreset::Cave);
        assert_eq!(zone.preset, ReverbPreset::Cave);
        zone.set_mix(1.5, -0.2);
        assert_eq!(zone.preset, ReverbPreset::Custom);
        assert!(approx_eq(zone.wet_mix, 1.0));
        assert!(approx_eq(zone.dry_mix, 0.0));
    }

    #[test]
    fn attenuation_curves_boundary_and_midpoint() {
        let curves = [
            (ReverbFalloffCurve::SmoothStep, 0.5),
            (ReverbFalloffCurve::Linear, 0.5),
            (ReverbFalloffCurve::Quadratic, 0.25),
            (ReverbFalloffCurve::Constant, 1.0),
        ];

        for (curve, expected_mid) in curves {
            let mut zone = AudioReverbZoneComponent::new(ReverbPreset::Room, 10.0, 20.0);
            zone.falloff = curve;

            assert!(approx_eq(zone.attenuation_weight_at_distance(-3.0), 1.0));
            assert!(approx_eq(zone.attenuation_weight_at_distance(0.0), 1.0));
            assert!(approx_eq(zone.attenuation_weight_at_distance(10.0), 1.0));
            assert!(approx_eq(
                zone.attenuation_weight_at_distance(15.0),
                expected_mid
            ));
            assert!(approx_eq(zone.attenuation_weight_at_distance(20.0), 0.0));
            assert!(approx_eq(zone.attenuation_weight_at_distance(25.0), 0.0));
            assert!(approx_eq(
                zone.attenuation_weight_at_distance(f32::NAN),
                0.0
            ));
        }
    }

    #[test]
    fn equal_radii_step_attenuation() {
        let zone = AudioReverbZoneComponent::new(ReverbPreset::SmallRoom, 5.0, 5.0);
        assert!(approx_eq(zone.attenuation_weight_at_distance(4.9), 1.0));
        assert!(approx_eq(zone.attenuation_weight_at_distance(5.0), 1.0));
        assert!(approx_eq(zone.attenuation_weight_at_distance(5.1), 0.0));
    }

    #[test]
    fn disabled_or_zero_blend_weight_returns_zero() {
        let mut zone = AudioReverbZoneComponent::new(ReverbPreset::Cave, 2.0, 10.0);
        zone.enabled = false;
        assert!(approx_eq(zone.attenuation_weight_at_distance(0.0), 0.0));

        zone.enabled = true;
        zone.blend_weight = 0.0;
        assert!(approx_eq(zone.attenuation_weight_at_distance(0.0), 0.0));

        zone.blend_weight = 0.4;
        assert!(approx_eq(zone.attenuation_weight_at_distance(1.0), 0.4));
    }

    #[test]
    fn vec3_weight_contains_and_effective_mix() {
        let zone = AudioReverbZoneComponent::new(ReverbPreset::Cathedral, 4.0, 12.0);
        let center = Vec3::new(1.0, 2.0, 3.0);

        assert!(zone.contains_point(center, center + Vec3::X * 12.0));
        assert!(!zone.contains_point(center, center + Vec3::X * 12.1));

        let (wet_in, dry_in) = zone.effective_wet_dry(center, center);
        assert!(approx_eq(wet_in, zone.wet_mix));
        assert!(approx_eq(dry_in, zone.dry_mix));

        let (wet_out, dry_out) = zone.effective_wet_dry(center, center + Vec3::Z * 50.0);
        assert!(approx_eq(wet_out, 0.0));
        assert!(approx_eq(dry_out, 1.0));

        assert!(approx_eq(
            zone.attenuation_weight(center, Vec3::splat(f32::NAN)),
            0.0
        ));
    }

    #[test]
    fn dominance_ordering_respects_priority_blend_and_radius() {
        let mut a = AudioReverbZoneComponent::new(ReverbPreset::Room, 2.0, 10.0);
        let mut b = AudioReverbZoneComponent::new(ReverbPreset::Hall, 2.0, 20.0);

        // Same priority and blend weight -> smaller outer radius wins.
        assert!(a.is_dominant_over(&b));
        assert!(!b.is_dominant_over(&a));

        // Higher blend weight wins on equal priority.
        a.blend_weight = 0.5;
        assert!(b.is_dominant_over(&a));

        // Higher priority always wins.
        a.priority = 5;
        b.priority = 1;
        assert!(a.is_dominant_over(&b));
    }

    #[test]
    fn parameter_blending_and_sanitize() {
        let a = AudioReverbZoneComponent::from_preset(ReverbPreset::SmallRoom);
        let b = AudioReverbZoneComponent::from_preset(ReverbPreset::Cathedral);
        let mid = a.blend_parameters(&b, 0.5);
        assert!(approx_eq(
            mid.decay_time,
            (a.decay_time + b.decay_time) * 0.5
        ));
        assert!(approx_eq(mid.wet_mix, (a.wet_mix + b.wet_mix) * 0.5));

        let mut broken = AudioReverbZoneComponent {
            inner_radius: -10.0,
            outer_radius: f32::NAN,
            decay_time: f32::INFINITY,
            pre_delay: -1.0,
            wet_mix: 2.0,
            dry_mix: -0.5,
            room_size: f32::NAN,
            damping: 3.0,
            diffusion: -4.0,
            blend_weight: f32::NEG_INFINITY,
            ..AudioReverbZoneComponent::default()
        };
        assert!(!broken.is_valid());
        broken.sanitize();
        assert!(broken.is_valid());
    }

    #[test]
    fn serde_json_round_trip() {
        let mut zone = AudioReverbZoneComponent::new(ReverbPreset::SewerPipe, 3.5, 18.25);
        zone.falloff = ReverbFalloffCurve::Quadratic;
        zone.priority = 4;
        zone.blend_weight = 0.75;

        let json = serde_json::to_string(&zone).expect("serialize AudioReverbZoneComponent");
        let decoded: AudioReverbZoneComponent =
            serde_json::from_str(&json).expect("deserialize AudioReverbZoneComponent");

        assert_eq!(zone, decoded);
        assert!(decoded.is_valid());
    }
}
