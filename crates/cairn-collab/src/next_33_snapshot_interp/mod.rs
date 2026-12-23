//! Delayed presentation of remote entities from reconstructed network snapshots.
//!
//! Sampling borrows the history and never advances it. Keep the replica used by
//! the delta decoder and the authoritative simulation separate from these poses.
//! See INTEGRATION.md for clock and client ownership.

use crate::network_sync::{DeltaHistory, EntityState, NetworkEntityId, WorldSnapshot};
use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::ops::Bound::{Excluded, Unbounded};
use std::time::Duration;

#[cfg(test)]
mod tests;

/// Keep tick boundaries exact even when an absolute server tick exceeds 2^53.
/// A nanosecond spans `tick_hz` of these units. Even Duration::MAX at u32::MAX
/// Hz plus the largest u64 tick fits in u128.
const UNITS_PER_TICK: u128 = 1_000_000_000;

fn tick_units(tick: u64) -> u128 {
    u128::from(tick) * UNITS_PER_TICK
}

/// Settings for one stream. The simulation frequency may differ from the
/// publication frequency. Retain enough snapshots to cover delay and jitter.
#[derive(Debug, Clone, Copy)]
pub struct SnapshotConfig {
    /// Number of complete worlds retained. Zero is clamped to one by DeltaHistory.
    pub capacity: usize,
    /// Authoritative simulation ticks per second.
    pub tick_hz: NonZeroU32,
    /// Time subtracted from the caller's estimate of server time.
    pub delay: Duration,
    /// Maximum age for velocity prediction. Zero freezes at the latest pose.
    pub max_extrapolation: Duration,
}

impl Default for SnapshotConfig {
    fn default() -> Self {
        Self {
            capacity: 32,
            tick_hz: NonZeroU32::new(60).unwrap(),
            delay: Duration::from_millis(100),
            max_extrapolation: Duration::from_millis(50),
        }
    }
}

/// Bounded history for one session. Drop it on reconnect or tick reset.
#[derive(Debug)]
pub struct SnapshotBuffer {
    config: SnapshotConfig,
    history: DeltaHistory,
    // DeltaHistory owns the worlds and handles replacement and eviction. Its
    // public API only supports exact lookup, so index just the keys for ranges.
    ticks: BTreeSet<u64>,
}

impl SnapshotBuffer {
    #[must_use]
    pub fn new(config: SnapshotConfig) -> Self {
        Self {
            history: DeltaHistory::new(config.capacity),
            ticks: BTreeSet::new(),
            config,
        }
    }

    /// Insert a complete world, including late arrivals or a same-tick correction.
    /// Only the newest distinct ticks survive eviction. Invalid motion or a
    /// non-unit rotation rejects the entire update with the offending entity ID.
    pub fn push(&mut self, world: WorldSnapshot) -> Result<(), NetworkEntityId> {
        for (&id, state) in &world.entities {
            if !state.position_vec3().is_finite()
                || !state.velocity_vec3().is_finite()
                || !state.scale_vec3().is_finite()
                || !state.rotation_quat().is_normalized()
            {
                return Err(id);
            }
        }

        self.ticks.insert(world.tick);
        self.history.push(world);
        if self.ticks.len() > self.history.len() {
            self.ticks.pop_first();
        }
        Ok(())
    }

    /// Sample at `server_tick + elapsed * tick_hz - delay * tick_hz`.
    /// The caller supplies an advancing clock, even between packet arrivals.
    /// Returns None before the first snapshot. No world is copied or allocated.
    #[must_use]
    pub fn sample(&self, server_tick: u64, elapsed: Duration) -> Option<Sample<'_>> {
        let hz = u128::from(self.config.tick_hz.get());
        let now = tick_units(server_tick) + elapsed.as_nanos() * hz;
        let delay = self.config.delay.as_nanos() * hz;
        let oldest = *self.ticks.first()?;
        if now < tick_units(oldest) + delay {
            return Some(Sample::BeforeHistory(self.history.get(oldest)?));
        }

        let target = now - delay;
        let latest = self.history.latest()?;
        if target > tick_units(latest.tick) {
            let ahead = target - tick_units(latest.tick);
            let limit = self.config.max_extrapolation.as_nanos() * hz;
            let seconds = ahead.min(limit) as f64 / (UNITS_PER_TICK * hz) as f64;
            return Some(Sample::Extrapolated {
                latest,
                seconds: seconds as f32,
                capped: ahead > limit,
            });
        }

        // The target is within the retained u64 tick range. Subtract before
        // converting to floats so sub-tick precision survives long sessions.
        let floor = (target / UNITS_PER_TICK) as u64;
        let left = *self.ticks.range(..=floor).next_back()?;
        let from = self.history.get(left)?;
        let offset = target - tick_units(left);
        if offset == 0 {
            return Some(Sample::Exact(from));
        }

        let right = *self.ticks.range((Excluded(floor), Unbounded)).next()?;
        let span = tick_units(right - left);
        Some(Sample::Interpolated {
            from,
            to: self.history.get(right)?,
            alpha: (offset as f64 / span as f64) as f32,
        })
    }
}

/// A read-only view for one render time. Flags and membership change only on
/// a snapshot boundary. Newly spawned IDs never appear early between ticks.
#[derive(Debug, Clone, Copy)]
pub enum Sample<'a> {
    /// No earlier data exists. Display the oldest available world.
    BeforeHistory(&'a WorldSnapshot),
    /// The target coincides with this authoritative tick.
    Exact(&'a WorldSnapshot),
    /// Blend only IDs present in both worlds.
    Interpolated {
        from: &'a WorldSnapshot,
        to: &'a WorldSnapshot,
        alpha: f32,
    },
    /// Project from the latest pose for a bounded time. Once capped, hold the
    /// endpoint until newer data arrives. Velocity is still the reported value.
    Extrapolated {
        latest: &'a WorldSnapshot,
        seconds: f32,
        capped: bool,
    },
}

impl<'a> Sample<'a> {
    fn base(self) -> &'a WorldSnapshot {
        match self {
            Self::BeforeHistory(world) | Self::Exact(world) => world,
            Self::Interpolated { from, .. } => from,
            Self::Extrapolated { latest, .. } => latest,
        }
    }

    /// Sample just one remote entity, or None if absent at this time.
    #[must_use]
    pub fn entity(self, id: NetworkEntityId) -> Option<EntityState> {
        let state = self.base().entities.get(&id)?;
        Some(self.pose(id, *state))
    }

    /// Sample in network ID order, without allocating a second entity map.
    pub fn entities(self) -> impl Iterator<Item = (NetworkEntityId, EntityState)> + 'a {
        self.base()
            .entities
            .iter()
            .map(move |(&id, &state)| (id, self.pose(id, state)))
    }

    fn pose(self, id: NetworkEntityId, mut state: EntityState) -> EntityState {
        match self {
            Self::Interpolated { to, alpha, .. } => {
                let Some(next) = to.entities.get(&id) else {
                    return state;
                };
                EntityState::new(
                    state.position_vec3().lerp(next.position_vec3(), alpha),
                    state
                        .rotation_quat()
                        .slerp(next.rotation_quat(), alpha)
                        .normalize(),
                    state.velocity_vec3().lerp(next.velocity_vec3(), alpha),
                    state.scale_vec3().lerp(next.scale_vec3(), alpha),
                    state.flags,
                )
            }
            Self::Extrapolated { seconds, .. } => {
                let position = state.position_vec3() + state.velocity_vec3() * seconds;
                if position.is_finite() {
                    state.position = position.to_array();
                }
                state
            }
            _ => state,
        }
    }
}
