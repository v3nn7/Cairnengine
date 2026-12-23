//! Listener-side reverb for authored rooms and doors. Keep the layout on the
//! game thread, and one ListenerBlend per listener. Source paths stay with
//! crate::environment::EnvironmentProbe.

mod geometry;
pub use geometry::{Portal, RoomBox};

use crate::acoustics::{AcousticsWorld, ReverbParams, ReverbZone};
use glam::Vec3;
use std::collections::BTreeMap;

/// Shape overrides use existing ReverbZone IDs. Portals have independent IDs.
/// Edits to the world's profiles and enabled flags take effect at the next sample.
#[derive(Clone, Debug, Default)]
pub struct ZoneLayout {
    pub rooms: BTreeMap<u64, RoomBox>,
    pub portals: BTreeMap<u64, Portal>,
}

impl ZoneLayout {
    /// Unsmoothed control value, also useful for editor previews.
    pub fn target_at(&self, world: &AcousticsWorld, position: Vec3) -> ReverbParams {
        let outside = checked(world.default_reverb).unwrap_or_default();
        if !position.is_finite() {
            return outside;
        }

        let local = if self.rooms.is_empty() {
            // Keep the native sphere-only path, including its ambient remainder.
            checked(world.blend_at(position)).unwrap_or(outside)
        } else {
            let mut rooms = Mix::default();
            for zone in world.zones().filter(|zone| zone.enabled) {
                // A box replaces the sphere. Counting both leaks across walls.
                let weight = match self.rooms.get(&zone.id) {
                    Some(bounds) => bounds.weight_at(position),
                    None => zone.weight_at(position),
                };
                if weight > 0.0
                    && let Some(params) = checked(zone.params())
                {
                    rooms.add(params, weight);
                }
            }
            rooms.over(outside)
        };

        let mut doors = Mix::default();
        for portal in self.portals.values() {
            let Some((t, weight)) = portal.blend_at(position) else {
                continue;
            };
            // Resolve IDs live. A removed or disabled room disconnects the door.
            let [Some(a), Some(b)] = portal.zones.map(|id| world.zone(id).and_then(profile)) else {
                continue;
            };
            doors.add(a.lerp(b, t), weight);
        }
        doors.over(local)
    }
}

fn profile(zone: &ReverbZone) -> Option<ReverbParams> {
    if !zone.enabled {
        return None;
    }
    checked(zone.params())
}

// ReverbParams::new clamps finite values, but NaNs survive f32::clamp.
fn checked(p: ReverbParams) -> Option<ReverbParams> {
    if [p.room_size, p.decay_sec, p.wet_mix, p.dry_mix]
        .into_iter()
        .all(f32::is_finite)
    {
        Some(ReverbParams::new(
            p.room_size,
            p.decay_sec,
            p.wet_mix,
            p.dry_mix,
        ))
    } else {
        None
    }
}

/// Running weighted mean. Below unit coverage the uncovered part retains the
/// previous layer. Overlapping doors cannot amplify the wet or dry controls.
#[derive(Default)]
struct Mix {
    mean: ReverbParams,
    total: f32,
}

impl Mix {
    fn add(&mut self, params: ReverbParams, weight: f32) {
        if weight > 0.0 && weight.is_finite() {
            self.total += weight;
            self.mean = self.mean.lerp(params, weight / self.total);
        }
    }

    fn over(self, base: ReverbParams) -> ReverbParams {
        base.lerp(self.mean, self.total.min(1.0))
    }
}

/// Per-listener exponential smoothing. The internal world intentionally has
/// no zones: its default is the resolved room, ready for EnvironmentProbe.
#[derive(Clone, Debug)]
pub struct ListenerBlend {
    probe_world: AcousticsWorld,
    half_life_sec: f32,
    initialized: bool,
}

impl ListenerBlend {
    /// Time to halve the remaining difference, in seconds. Zero disables the
    /// control-rate smoothing. AudioMixer still performs its own sample ramps.
    pub fn new(half_life_sec: f32) -> Self {
        Self {
            probe_world: AcousticsWorld::new(),
            half_life_sec: if half_life_sec.is_finite() {
                half_life_sec.max(0.0)
            } else {
                0.0
            },
            initialized: false,
        }
    }

    /// Snap to the next valid sample after a teleport or scene replacement.
    pub fn reset(&mut self) {
        self.initialized = false;
        self.probe_world.default_reverb = ReverbParams::default();
    }

    /// Supply the result as `Some(...)` to EnvironmentProbe::sample on this tick.
    /// Use elapsed time since the last probe, not the render-frame delta.
    /// No scene queries, per-source processing or heap allocations occur here.
    pub fn update(
        &mut self,
        world: &AcousticsWorld,
        layout: &ZoneLayout,
        position: Vec3,
        dt_sec: f32,
    ) -> &AcousticsWorld {
        let output = &mut self.probe_world;
        output.min_cutoff_hz = world.min_cutoff_hz;
        output.max_cutoff_hz = world.max_cutoff_hz;
        if !position.is_finite() {
            return output;
        }
        let target = layout.target_at(world, position);
        if !self.initialized || self.half_life_sec == 0.0 {
            output.default_reverb = target;
            self.initialized = true;
        } else if dt_sec > 0.0 && dt_sec.is_finite() {
            // exp_m1 keeps small steps accurate, including high refresh rates.
            let alpha = -(-std::f32::consts::LN_2 * dt_sec / self.half_life_sec).exp_m1();
            output.default_reverb = output.default_reverb.lerp(target, alpha);
            // RoomBus tests for an exact zero when it lets the final tail ring.
            if target.wet_mix == 0.0 && output.default_reverb.wet_mix < 1e-5 {
                output.default_reverb.wet_mix = 0.0;
            }
        }
        output
    }
}

#[cfg(test)]
mod tests;
