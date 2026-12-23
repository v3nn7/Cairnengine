//! Incremental, per-connection interest routing for the authoritative host.
//! Feed validated changed entities, drop disconnected observers and pump once
//! per simulation tick. See INTEGRATION.md for the transport commit boundary.

mod routing;

use crate::network_sync::{
    ClientId, EntityDelta, EntityState, InterestSphere, NetworkEntityId, QuantizationConfig,
    QuantizedEntityState, SnapshotDelta,
};
use glam::Vec3;
pub use routing::{Budget, Candidate, GridError, Report};

const _: () = assert!(crate::collab_server::DEFAULT_MAX_PEERS <= routing::SLOTS);

/// One grid per session. Its replica maps contain exactly the packed state
/// accepted by each connection, independent of the last global publication.
pub type InterestGrid = routing::Grid<QuantizedEntityState>;

/// Optional diagnostics kernel. Never use GPU readback as an authority check.
pub const CLASSIFY_WGSL: &str = include_str!("classify.wgsl");

impl Candidate {
    #[must_use]
    pub fn is_visible(self) -> bool {
        let [x, y, z, pin] = self.position_pin;
        let [cx, cy, cz, radius] = self.center_radius;
        let sphere = InterestSphere {
            center: [cx, cy, cz],
            radius,
        };
        pin != 0.0 || sphere.contains(Vec3::new(x, y, z))
    }
}

impl InterestGrid {
    /// Register a fresh connection or move its observer. Match InterestManager
    /// radius normalization. Invalid centers and oversized views fail atomically.
    pub fn set_client_interest(
        &mut self,
        client: ClientId,
        center: Vec3,
        enter_radius: f32,
        exit_radius: f32,
    ) -> Result<(), GridError> {
        let enter = InterestSphere::new(center, enter_radius).radius;
        let exit = InterestSphere::new(center, exit_radius).radius.max(enter);
        self.observe(client, center.to_array(), enter, exit)
    }

    /// Supply a validated host state from the current publication. Interest
    /// uses the full precision position, deltas use the existing wire codec.
    pub fn upsert_entity(
        &mut self,
        id: NetworkEntityId,
        state: &EntityState,
    ) -> Result<(), GridError> {
        self.put(
            id,
            state.position,
            state.quantize(&QuantizationConfig::default()),
        )
    }

    /// Attempt at most one ordered frame per connection per target tick.
    /// Return true only after the channel has accepted the entire frame for
    /// transmission. False retains the old baseline and requeues the IDs.
    pub fn pump(
        &mut self,
        tick: u64,
        budget: Budget,
        mut send: impl FnMut(ClientId, &SnapshotDelta) -> bool,
    ) -> Report {
        self.dispatch(
            tick,
            budget,
            Candidate::is_visible,
            |client, base_tick, batch| {
                let mut delta = SnapshotDelta {
                    base_tick,
                    target_tick: tick,
                    spawned: Default::default(),
                    updated: Default::default(),
                    despawned: Vec::new(),
                };
                for op in batch {
                    match (op.before, op.after) {
                        (None, Some(state)) => {
                            delta.spawned.insert(op.id, state);
                        }
                        (Some(before), Some(after)) => {
                            let diff =
                                EntityDelta::diff(&before, &after).expect("changed packed state");
                            delta.updated.insert(op.id, diff);
                        }
                        (Some(_), None) => delta.despawned.push(op.id),
                        (None, None) => unreachable!("empty changes are suppressed"),
                    }
                }
                // A round-robin cursor can wrap through zero within one frame.
                delta.despawned.sort_unstable();
                send(client, &delta)
            },
        )
    }
}

#[cfg(test)]
mod wire_tests;
