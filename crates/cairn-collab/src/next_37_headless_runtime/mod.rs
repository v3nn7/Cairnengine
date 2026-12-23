//! Fixed-rate simulation on top of the existing trusted-session TCP host.
//!
//! A pump polls the network once and publishes at most one world, even during
//! catch-up. Player entities use their server-assigned client IDs. The game
//! owns movement, collision and all other entities. See INTEGRATION.md.

use crate::collab_server::DEFAULT_MAX_PEERS;
use crate::multiplayer::{MultiplayerHost, PlayerInput};
use crate::network_sync::{ClientId, EntityState, NetworkEntityId};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, ErrorKind};
use std::time::Duration;

#[cfg(test)]
mod tests;

/// The frequency and step limits follow the engine's fixed physics settings.
#[derive(Clone, Copy, Debug)]
pub struct TickBudget {
    /// Simulation rate in Hz (1..=1000).
    pub tick_hz: u32,
    /// Maximum simulation calls per advance (1..=64).
    pub max_steps: u32,
    /// Active player slots. Other joined peers receive snapshots while waiting.
    pub max_players: usize,
}

impl Default for TickBudget {
    fn default() -> Self {
        Self {
            tick_hz: 60,
            max_steps: 8,
            max_players: DEFAULT_MAX_PEERS,
        }
    }
}

impl TickBudget {
    fn validate(self) -> io::Result<()> {
        for (valid, message) in [
            ((1..=1000).contains(&self.tick_hz), "invalid tick rate"),
            ((1..=64).contains(&self.max_steps), "invalid step budget"),
            (
                (1..=DEFAULT_MAX_PEERS).contains(&self.max_players),
                "invalid player budget",
            ),
        ] {
            if !valid {
                return Err(io::Error::new(ErrorKind::InvalidInput, message));
            }
        }
        Ok(())
    }

    // One whole step costs 10^9 scaled nanoseconds. Multiplying before division
    // avoids the drift of a rounded 16,666,667 ns step. Duration::MAX * 1000
    // still fits u128. Discard whole excess steps, keeping the substep phase.
    fn schedule(self, elapsed: Duration, phase: u128) -> (u32, u128, u128) {
        const UNIT: u128 = 1_000_000_000;
        let total = elapsed.as_nanos() * u128::from(self.tick_hz) + phase;
        let due = total / UNIT;
        let steps = due.min(u128::from(self.max_steps));
        (steps as u32, due - steps, total % UNIT)
    }
}

/// One authoritative game step. Membership changes appear only on the first
/// step of a batch. Inputs are the latest validated intents in client ID order.
pub struct Tick<'a> {
    pub number: u64,
    pub dt_seconds: f32,
    pub players: &'a BTreeMap<ClientId, PlayerInput>,
    pub joined: &'a [ClientId],
    pub left: &'a [ClientId],
    /// Joined players already have a default entity and departed ones are gone.
    pub entities: &'a mut BTreeMap<NetworkEntityId, EntityState>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct TickReport {
    /// Last published simulation tick. Dropped time never advances this number.
    pub tick: u64,
    pub steps: u32,
    pub dropped_steps: u128,
    /// Completed handshakes observed at the start of this call.
    pub connected: usize,
    /// Players in the published world. Changes take effect on simulation ticks.
    pub active: usize,
    pub joined: Vec<ClientId>,
    pub left: Vec<ClientId>,
}

/// Single-threaded owner of a host. No window, renderer, timer thread or
/// implicit listener. Drop it to close the listener and all peer connections.
pub struct HeadlessRuntime {
    host: MultiplayerHost,
    budget: TickBudget,
    phase: u128,
    active: BTreeSet<ClientId>,
}

impl HeadlessRuntime {
    /// Wrap a host before spawning any player entities.
    pub fn new(host: MultiplayerHost, budget: TickBudget) -> io::Result<Self> {
        budget.validate()?;
        Ok(Self {
            host,
            budget,
            phase: 0,
            active: BTreeSet::new(),
        })
    }

    /// Inspect the socket address, connected peers and last full-precision world.
    pub fn host(&self) -> &MultiplayerHost {
        &self.host
    }
    /// Per-peer extension deliveries share the same socket and backpressure as world replication.
    pub fn host_mut(&mut self) -> &mut MultiplayerHost {
        &mut self.host
    }

    /// Poll once, run bounded fixed steps and stage the final world for the
    /// next poll. Pass zero elapsed to service I/O without stepping.
    ///
    /// On failure the published world, active roster and clock are unchanged.
    /// TCP progress cannot be undone. Keep game changes in the supplied
    /// candidate entities or stage external side effects until success.
    pub fn advance(
        &mut self,
        elapsed: Duration,
        mut simulate: impl FnMut(Tick<'_>) -> io::Result<()>,
    ) -> io::Result<TickReport> {
        self.host.poll()?;
        let (steps, dropped_steps, phase) = self.budget.schedule(elapsed, self.phase);
        let previous = self.host.snapshot();
        let mut report = TickReport {
            tick: previous.tick,
            steps,
            dropped_steps,
            connected: self.host.players().count(),
            active: self.active.len(),
            ..Default::default()
        };
        if steps == 0 {
            self.phase = phase;
            return Ok(report);
        }
        report.tick = previous
            .tick
            .checked_add(u64::from(steps))
            .ok_or_else(|| io::Error::other("simulation tick exhausted"))?;

        // Delayed handshakes can have lower IDs than incumbents. Keep existing
        // slots first, then admit waiting peers in increasing ID order.
        let mut candidates: Vec<_> = self.host.players().collect();
        candidates.sort_unstable_by_key(|(id, _)| (!self.active.contains(id), *id));
        candidates.truncate(self.budget.max_players);
        let players: BTreeMap<_, _> = candidates.into_iter().collect();
        let active: BTreeSet<_> = players.keys().copied().collect();
        report.active = active.len();
        report.joined.extend(active.difference(&self.active));
        report.left.extend(self.active.difference(&active));

        let mut next = previous.clone();
        for &id in &report.left {
            next.remove(id);
        }
        for &id in &report.joined {
            if next.insert(id, EntityState::default()).is_some() {
                return Err(io::Error::new(
                    ErrorKind::AlreadyExists,
                    "player ID collides with a world entity",
                ));
            }
        }

        for step in 0..steps {
            next.tick += 1;
            simulate(Tick {
                number: next.tick,
                dt_seconds: 1.0 / self.budget.tick_hz as f32,
                players: &players,
                joined: if step == 0 { &report.joined } else { &[] },
                left: if step == 0 { &report.left } else { &[] },
                entities: &mut next.entities,
            })?;
            if active.iter().any(|id| !next.entities.contains_key(id))
                || report.left.iter().any(|id| next.entities.contains_key(id))
            {
                return Err(io::Error::new(
                    ErrorKind::InvalidInput,
                    "game changed the player roster",
                ));
            }
        }
        self.host.publish(next)?;
        self.active = active;
        self.phase = phase;
        Ok(report)
    }
}
