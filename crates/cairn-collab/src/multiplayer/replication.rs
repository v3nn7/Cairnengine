//! Prepare each update once for all peers. A peer that falls behind can skip
//! straight to the latest full snapshot instead of accumulating a send queue.

use super::transport::{Frame, SERVER_LIMIT, encode};
use crate::network_sync::{
    DELTA_FLAGS, DELTA_POSITION, DELTA_ROTATION, DELTA_SCALE, DELTA_VELOCITY, QuantizationConfig,
    SnapshotDelta, WorldSnapshot, apply_replica_delta, encode_delta, encode_full_snapshot,
};
use std::io::{self, ErrorKind};

const MAX_ENTITIES: usize = 4096;

pub(super) struct Published {
    pub world: WorldSnapshot,
    full: Frame,
    delta: Option<(u64, Frame)>,
}

impl Published {
    pub fn new(base: Option<&WorldSnapshot>, world: WorldSnapshot) -> io::Result<Self> {
        let config = QuantizationConfig::default();
        if base.is_some_and(|old| old.tick >= world.tick) {
            return Err(io::Error::new(ErrorKind::InvalidInput, "tick must advance"));
        }
        if world.entities.len() > MAX_ENTITIES {
            return Err(io::Error::new(ErrorKind::InvalidInput, "too many entities"));
        }
        // The general purpose codec clamps outliers. Reject them before they
        // can make the authoritative simulation and replicas disagree.
        for entity in world.entities.values() {
            let valid = [
                (entity.position_vec3(), config.position_range),
                (entity.velocity_vec3(), config.velocity_range),
                (entity.scale_vec3(), config.scale_range),
            ]
            .into_iter()
            .all(|(v, max)| v.is_finite() && v.abs().max_element() <= max);
            if !valid || !entity.rotation_quat().is_normalized() {
                return Err(io::Error::new(
                    ErrorKind::InvalidInput,
                    "invalid entity state",
                ));
            }
        }

        let invalid = |e| io::Error::new(ErrorKind::InvalidInput, e);
        let full = encode(
            &encode_full_snapshot(&world, &config).map_err(invalid)?,
            SERVER_LIMIT,
        )?;
        let delta = if let Some(old) = base {
            let diff = encode_delta(old, &world, &config).map_err(invalid)?;
            // Large spawn/despawn batches may cost more than a full snapshot.
            match encode(&diff, SERVER_LIMIT) {
                Ok(frame) if frame.len() < full.len() => Some((old.tick, frame)),
                Ok(_) => None,
                Err(e) if e.kind() == ErrorKind::InvalidInput => None,
                Err(e) => return Err(e),
            }
        } else {
            None
        };
        Ok(Self { world, full, delta })
    }

    pub fn frame(&self, last_tick: Option<u64>) -> Frame {
        if let Some((base, delta)) = &self.delta
            && last_tick == Some(*base)
        {
            return delta.clone();
        }
        self.full.clone()
    }
}

/// Check the identity and shape of changes before replacing the client's world.
/// A full snapshot can replace any older tick, including on a late join.
pub(super) fn reconstruct(
    previous: Option<&WorldSnapshot>,
    delta: SnapshotDelta,
) -> io::Result<WorldSnapshot> {
    let invalid = || io::Error::new(ErrorKind::InvalidData, "invalid snapshot transition");
    if delta.spawned.len() > MAX_ENTITIES || previous.is_some_and(|w| delta.target_tick <= w.tick) {
        return Err(invalid());
    }
    let baseline = if let Some(tick) = delta.base_tick {
        let base = previous.filter(|w| w.tick == tick).ok_or_else(invalid)?;
        if base.entities.len() + delta.spawned.len() > MAX_ENTITIES + delta.despawned.len()
            || delta
                .spawned
                .keys()
                .any(|id| base.entities.contains_key(id))
            || !delta.despawned.windows(2).all(|ids| ids[0] < ids[1])
            || delta
                .despawned
                .iter()
                .any(|id| !base.entities.contains_key(id))
        {
            return Err(invalid());
        }
        Some(base)
    } else {
        if !delta.updated.is_empty() || !delta.despawned.is_empty() {
            return Err(invalid());
        }
        None
    };

    for change in delta.updated.values() {
        let fields = [
            (DELTA_POSITION, change.position.is_some()),
            (DELTA_ROTATION, change.rotation.is_some()),
            (DELTA_VELOCITY, change.velocity.is_some()),
            (DELTA_SCALE, change.scale.is_some()),
            (DELTA_FLAGS, change.flags.is_some()),
        ];
        let mask = fields.into_iter().fold(
            0,
            |mask, (bit, present)| {
                if present { mask | bit } else { mask }
            },
        );
        if mask == 0 || mask != change.mask {
            return Err(invalid());
        }
    }
    if delta
        .spawned
        .values()
        .map(|s| s.rotation)
        .chain(delta.updated.values().filter_map(|s| s.rotation))
        .any(|q| q.largest_index > 3)
    {
        return Err(invalid());
    }
    let entities = baseline.map(|s| s.entities.clone()).unwrap_or_default();
    apply_replica_delta(entities, &delta, &QuantizationConfig::default())
        .map_err(|error| io::Error::new(ErrorKind::InvalidData, error))
}
