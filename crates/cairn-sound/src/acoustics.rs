//! Acoustic reverb zones, listener-position blending, and occlusion filtering for Cairn Engine.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Default low-pass cutoff frequency (Hz) for an unobstructed sound source.
pub const DEFAULT_MAX_CUTOFF_HZ: f32 = 20_000.0;
/// Default low-pass cutoff frequency (Hz) for a fully occluded sound source.
pub const DEFAULT_MIN_CUTOFF_HZ: f32 = 400.0;

/// Evaluated reverb parameters produced by a single zone or a blend of active zones.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReverbParams {
    /// Normalized room size factor in `[0.0, 1.0]`.
    pub room_size: f32,
    /// Decay time (RT60-like) in seconds (`>= 0.0`).
    pub decay_sec: f32,
    /// Wet (reverberated) signal mix in `[0.0, 1.0]`.
    pub wet_mix: f32,
    /// Dry (direct) signal mix in `[0.0, 1.0]`.
    pub dry_mix: f32,
}

impl Default for ReverbParams {
    fn default() -> Self {
        Self {
            room_size: 0.0,
            decay_sec: 0.0,
            wet_mix: 0.0,
            dry_mix: 1.0,
        }
    }
}

impl ReverbParams {
    /// Creates sanitized reverb parameters with clamped room size, mixes, and non-negative decay.
    pub fn new(room_size: f32, decay_sec: f32, wet_mix: f32, dry_mix: f32) -> Self {
        Self {
            room_size: room_size.clamp(0.0, 1.0),
            decay_sec: decay_sec.max(0.0),
            wet_mix: wet_mix.clamp(0.0, 1.0),
            dry_mix: dry_mix.clamp(0.0, 1.0),
        }
    }

    /// Linearly interpolates between `self` and `other` by factor `t` clamped to `[0.0, 1.0]`.
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let inv = 1.0 - t;
        Self {
            room_size: self.room_size * inv + other.room_size * t,
            decay_sec: self.decay_sec * inv + other.decay_sec * t,
            wet_mix: self.wet_mix * inv + other.wet_mix * t,
            dry_mix: self.dry_mix * inv + other.dry_mix * t,
        }
    }
}

/// Spherical reverb zone with full weight inside `inner_radius` and linear falloff to `outer_radius`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReverbZone {
    pub id: u64,
    pub name: String,
    pub center: Vec3,
    /// Distance from `center` within which this zone contributes full weight (`1.0`).
    pub inner_radius: f32,
    /// Distance from `center` beyond which this zone contributes zero weight (`0.0`).
    pub outer_radius: f32,
    /// Normalized room size factor in `[0.0, 1.0]`.
    pub room_size: f32,
    /// Decay time in seconds (`>= 0.0`).
    pub decay_sec: f32,
    /// Wet (reverberated) signal mix in `[0.0, 1.0]`.
    pub wet_mix: f32,
    /// Dry (direct) signal mix in `[0.0, 1.0]`.
    pub dry_mix: f32,
    pub enabled: bool,
}

impl ReverbZone {
    /// Creates a new enabled reverb zone with sanitized radii and acoustic parameters.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: u64,
        name: impl Into<String>,
        center: Vec3,
        inner_radius: f32,
        outer_radius: f32,
        room_size: f32,
        decay_sec: f32,
        wet_mix: f32,
        dry_mix: f32,
    ) -> Self {
        let inner_radius = inner_radius.max(0.0);
        let outer_radius = outer_radius.max(inner_radius);
        Self {
            id,
            name: name.into(),
            center,
            inner_radius,
            outer_radius,
            room_size: room_size.clamp(0.0, 1.0),
            decay_sec: decay_sec.max(0.0),
            wet_mix: wet_mix.clamp(0.0, 1.0),
            dry_mix: dry_mix.clamp(0.0, 1.0),
            enabled: true,
        }
    }

    /// Returns this zone's reverb parameters.
    pub fn params(&self) -> ReverbParams {
        ReverbParams::new(self.room_size, self.decay_sec, self.wet_mix, self.dry_mix)
    }

    /// Computes this zone's blend weight in `[0.0, 1.0]` at `position`.
    pub fn weight_at(&self, position: Vec3) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        let inner = self.inner_radius.max(0.0);
        let outer = self.outer_radius.max(inner);
        let dist = (position - self.center).length();
        if dist <= inner {
            return 1.0;
        }
        let span = outer - inner;
        if span <= f32::EPSILON || dist >= outer {
            return 0.0;
        }
        (1.0 - (dist - inner) / span).clamp(0.0, 1.0)
    }
}

/// Manages active reverb zones and computes blended reverb and occlusion low-pass cutoff.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcousticsWorld {
    /// Ambient/fallback reverb used when the listener is outside or partially inside zones.
    pub default_reverb: ReverbParams,
    /// Low-pass cutoff frequency (Hz) when occlusion is `1.0`.
    pub min_cutoff_hz: f32,
    /// Low-pass cutoff frequency (Hz) when occlusion is `0.0`.
    pub max_cutoff_hz: f32,
    zones: BTreeMap<u64, ReverbZone>,
}

impl Default for AcousticsWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl AcousticsWorld {
    pub fn new() -> Self {
        Self {
            default_reverb: ReverbParams::default(),
            min_cutoff_hz: DEFAULT_MIN_CUTOFF_HZ,
            max_cutoff_hz: DEFAULT_MAX_CUTOFF_HZ,
            zones: BTreeMap::new(),
        }
    }

    /// Inserts or replaces a reverb zone keyed by `zone.id`.
    pub fn add_zone(&mut self, zone: ReverbZone) {
        self.zones.insert(zone.id, zone);
    }

    /// Removes and returns the zone with `id`, if present.
    pub fn remove_zone(&mut self, id: u64) -> Option<ReverbZone> {
        self.zones.remove(&id)
    }

    pub fn zone(&self, id: u64) -> Option<&ReverbZone> {
        self.zones.get(&id)
    }

    pub fn zone_mut(&mut self, id: u64) -> Option<&mut ReverbZone> {
        self.zones.get_mut(&id)
    }

    pub fn zones(&self) -> impl Iterator<Item = &ReverbZone> {
        self.zones.values()
    }

    pub fn clear(&mut self) {
        self.zones.clear();
    }

    /// Returns all enabled zones with a positive weight at `listener_pos`.
    pub fn active_zones_at(&self, listener_pos: Vec3) -> Vec<(&ReverbZone, f32)> {
        self.zones
            .values()
            .filter_map(|zone| {
                let w = zone.weight_at(listener_pos);
                (w > 0.0).then_some((zone, w))
            })
            .collect()
    }

    /// Blends all active reverb zones at `listener_pos`, falling back to `default_reverb`
    /// when the combined weight is less than `1.0`.
    pub fn blend_at(&self, listener_pos: Vec3) -> ReverbParams {
        let mut total_weight = 0.0_f32;
        let mut room_size = 0.0_f32;
        let mut decay_sec = 0.0_f32;
        let mut wet_mix = 0.0_f32;
        let mut dry_mix = 0.0_f32;

        for zone in self.zones.values() {
            let w = zone.weight_at(listener_pos);
            if w <= 0.0 {
                continue;
            }
            let p = zone.params();
            room_size += p.room_size * w;
            decay_sec += p.decay_sec * w;
            wet_mix += p.wet_mix * w;
            dry_mix += p.dry_mix * w;
            total_weight += w;
        }

        if total_weight <= 0.0 {
            return self.default_reverb;
        }

        let norm = if total_weight < 1.0 {
            let remainder = 1.0 - total_weight;
            room_size += self.default_reverb.room_size * remainder;
            decay_sec += self.default_reverb.decay_sec * remainder;
            wet_mix += self.default_reverb.wet_mix * remainder;
            dry_mix += self.default_reverb.dry_mix * remainder;
            1.0
        } else {
            total_weight
        };

        ReverbParams::new(
            room_size / norm,
            decay_sec / norm,
            wet_mix / norm,
            dry_mix / norm,
        )
    }

    /// Computes a perceptually logarithmic low-pass cutoff frequency (Hz) for an
    /// `occlusion` factor in `[0.0, 1.0]` (`0.0` = clear line of sight, `1.0` = fully occluded).
    pub fn occlusion_lowpass_cutoff(&self, occlusion: f32) -> f32 {
        let occ = occlusion.clamp(0.0, 1.0);
        let min_hz = self.min_cutoff_hz.max(20.0);
        let max_hz = self.max_cutoff_hz.max(min_hz);
        max_hz * (min_hz / max_hz).powf(occ)
    }

    /// Estimates normalized occlusion in `[0.0, 1.0]` from the number of occluding surfaces
    /// hit between listener and source, each absorbing `absorption_per_hit` in `[0.0, 1.0]`.
    pub fn estimate_occlusion(occluder_hits: usize, absorption_per_hit: f32) -> f32 {
        if occluder_hits == 0 {
            return 0.0;
        }
        let abs = absorption_per_hit.clamp(0.0, 1.0);
        let hits = occluder_hits.min(i32::MAX as usize) as i32;
        (1.0 - (1.0 - abs).powi(hits)).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn reverb_zone_weight_handles_inner_falloff_outer_and_disabled() {
        let mut zone = ReverbZone::new(1, "Cave", Vec3::ZERO, 2.0, 10.0, 0.8, 2.5, 0.6, 0.4);

        assert!(approx(zone.weight_at(Vec3::ZERO), 1.0, 1e-5));
        assert!(approx(zone.weight_at(Vec3::new(2.0, 0.0, 0.0)), 1.0, 1e-5));
        assert!(approx(zone.weight_at(Vec3::new(6.0, 0.0, 0.0)), 0.5, 1e-5));
        assert!(approx(zone.weight_at(Vec3::new(10.0, 0.0, 0.0)), 0.0, 1e-5));
        assert!(approx(zone.weight_at(Vec3::new(20.0, 0.0, 0.0)), 0.0, 1e-5));

        zone.enabled = false;
        assert!(approx(zone.weight_at(Vec3::ZERO), 0.0, 1e-5));
    }

    #[test]
    fn reverb_zone_sanitizes_radii_and_params() {
        let zone = ReverbZone::new(2, "Clamped", Vec3::ZERO, 5.0, 2.0, 1.5, -1.0, 2.0, -0.5);
        assert!(approx(zone.inner_radius, 5.0, 1e-5));
        assert!(approx(zone.outer_radius, 5.0, 1e-5));
        assert!(approx(zone.room_size, 1.0, 1e-5));
        assert!(approx(zone.decay_sec, 0.0, 1e-5));
        assert!(approx(zone.wet_mix, 1.0, 1e-5));
        assert!(approx(zone.dry_mix, 0.0, 1e-5));
        // Outside radius returns 0.0 cleanly when inner == outer.
        assert!(approx(zone.weight_at(Vec3::new(5.1, 0.0, 0.0)), 0.0, 1e-5));
    }

    #[test]
    fn acoustics_world_blends_with_default_when_partial_or_outside() {
        let mut world = AcousticsWorld::new();
        world.default_reverb = ReverbParams::new(0.1, 0.2, 0.0, 1.0);
        world.add_zone(ReverbZone::new(
            1,
            "Hall",
            Vec3::ZERO,
            2.0,
            10.0,
            0.9,
            3.0,
            0.8,
            0.4,
        ));

        // Outside all zones -> default reverb.
        let outside = world.blend_at(Vec3::new(25.0, 0.0, 0.0));
        assert_eq!(outside, world.default_reverb);
        assert!(world.active_zones_at(Vec3::new(25.0, 0.0, 0.0)).is_empty());

        // Midpoint of falloff (weight 0.5) -> halfway between default and zone.
        let mid = world.blend_at(Vec3::new(6.0, 0.0, 0.0));
        assert!(approx(mid.room_size, 0.5, 1e-5));
        assert!(approx(mid.decay_sec, 1.6, 1e-5));
        assert!(approx(mid.wet_mix, 0.4, 1e-5));
        assert!(approx(mid.dry_mix, 0.7, 1e-5));
        assert_eq!(world.active_zones_at(Vec3::new(6.0, 0.0, 0.0)).len(), 1);
    }

    #[test]
    fn acoustics_world_normalizes_overlapping_zones() {
        let mut world = AcousticsWorld::new();
        world.add_zone(ReverbZone::new(
            1,
            "RoomA",
            Vec3::ZERO,
            5.0,
            10.0,
            0.2,
            1.0,
            0.2,
            0.8,
        ));
        world.add_zone(ReverbZone::new(
            2,
            "RoomB",
            Vec3::new(2.0, 0.0, 0.0),
            5.0,
            10.0,
            0.8,
            3.0,
            0.6,
            0.4,
        ));

        // Both zones have weight 1.0 at x = 1.0 -> exact average.
        let blended = world.blend_at(Vec3::new(1.0, 0.0, 0.0));
        assert!(approx(blended.room_size, 0.5, 1e-5));
        assert!(approx(blended.decay_sec, 2.0, 1e-5));
        assert!(approx(blended.wet_mix, 0.4, 1e-5));
        assert!(approx(blended.dry_mix, 0.6, 1e-5));
        assert_eq!(world.active_zones_at(Vec3::new(1.0, 0.0, 0.0)).len(), 2);

        // Removing one zone leaves only the other.
        assert!(world.remove_zone(1).is_some());
        let after = world.blend_at(Vec3::new(1.0, 0.0, 0.0));
        assert!(approx(after.room_size, 0.8, 1e-5));
        assert!(approx(after.decay_sec, 3.0, 1e-5));
    }

    #[test]
    fn occlusion_lowpass_cutoff_uses_logarithmic_curve_and_clamps() {
        let world = AcousticsWorld::new();
        assert!(approx(
            world.occlusion_lowpass_cutoff(0.0),
            DEFAULT_MAX_CUTOFF_HZ,
            1e-2
        ));
        assert!(approx(
            world.occlusion_lowpass_cutoff(1.0),
            DEFAULT_MIN_CUTOFF_HZ,
            1e-2
        ));
        assert!(approx(
            world.occlusion_lowpass_cutoff(-0.5),
            DEFAULT_MAX_CUTOFF_HZ,
            1e-2
        ));
        assert!(approx(
            world.occlusion_lowpass_cutoff(2.0),
            DEFAULT_MIN_CUTOFF_HZ,
            1e-2
        ));

        let expected_mid = (DEFAULT_MAX_CUTOFF_HZ * DEFAULT_MIN_CUTOFF_HZ).sqrt();
        assert!(approx(
            world.occlusion_lowpass_cutoff(0.5),
            expected_mid,
            1e-1
        ));
    }

    #[test]
    fn estimate_occlusion_accumulates_surface_hits() {
        assert!(approx(
            AcousticsWorld::estimate_occlusion(0, 0.5),
            0.0,
            1e-5
        ));
        assert!(approx(
            AcousticsWorld::estimate_occlusion(1, 0.5),
            0.5,
            1e-5
        ));
        assert!(approx(
            AcousticsWorld::estimate_occlusion(2, 0.5),
            0.75,
            1e-5
        ));
        assert!(approx(
            AcousticsWorld::estimate_occlusion(1, 1.0),
            1.0,
            1e-5
        ));
    }

    #[test]
    fn reverb_params_lerp_interpolates_linearly() {
        let a = ReverbParams::new(0.0, 0.0, 0.0, 1.0);
        let b = ReverbParams::new(1.0, 4.0, 0.8, 0.2);
        let mid = a.lerp(b, 0.25);
        assert!(approx(mid.room_size, 0.25, 1e-5));
        assert!(approx(mid.decay_sec, 1.0, 1e-5));
        assert!(approx(mid.wet_mix, 0.2, 1e-5));
        assert!(approx(mid.dry_mix, 0.8, 1e-5));
    }
}
