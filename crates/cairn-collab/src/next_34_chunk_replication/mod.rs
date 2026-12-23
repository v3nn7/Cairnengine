//! Versioned, per-chunk replication of VoxelWorld's sparse terrain overrides.
//! The transport and the authoritative game loop stay outside this module.
//! See INTEGRATION.md for the TerrainRuntime contract.

use crate::asset_transfer::fnv1a_64;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

pub const PROTOCOL_VERSION: u16 = 1;
/// Maximum JSON payload sizes for the transport, excluding framing.
pub const UPDATE_LIMIT: usize = 64 * 1024;
pub const REQUEST_LIMIT: usize = 512;
pub const REORDER_CAPACITY: usize = 4;
const EDGE: i32 = 16;
const VOLUME: u16 = (EDGE * EDGE * EDGE) as u16;

type Overrides = BTreeMap<u16, u16>;
type Change = (u16, Option<u16>);

/// Match this against a locally subscribed world and chunk before accepting data.
/// Change epoch whenever resetting the authoritative revision counters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChunkKey {
    pub epoch: u64,
    pub seed: u64,
    pub generator_version: u16,
    pub coord: [i32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplicationError {
    InvalidChunk,
    CellOutsideChunk,
    DuplicateOverride,
    RevisionExhausted,
    WrongProtocol,
    WrongChunk,
    InvalidUpdate,
    ChecksumMismatch,
    FutureRevision,
}

impl std::fmt::Display for ReplicationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "chunk replication error: {self:?}")
    }
}

impl std::error::Error for ReplicationError {}

impl ChunkKey {
    fn overrides(
        self,
        edits: impl IntoIterator<Item = ([i32; 3], u16)>,
    ) -> Result<Overrides, ReplicationError> {
        if self.coord.iter().any(|v| v.checked_mul(EDGE).is_none()) {
            return Err(ReplicationError::InvalidChunk);
        }
        let mut cells = Overrides::new();
        for (position, id) in edits {
            if cells.insert(self.index(position)?, id).is_some() {
                return Err(ReplicationError::DuplicateOverride);
            }
        }
        Ok(cells)
    }

    // VoxelChunk::as_slice order. Use a wider difference for out-of-chunk input.
    fn index(self, position: [i32; 3]) -> Result<u16, ReplicationError> {
        let local: [i64; 3] =
            std::array::from_fn(|i| i64::from(position[i]) - i64::from(self.coord[i] * EDGE));
        if local.iter().any(|v| !(0..i64::from(EDGE)).contains(v)) {
            return Err(ReplicationError::CellOutsideChunk);
        }
        let [x, y, z] = local;
        let edge = i64::from(EDGE);
        Ok((x + edge * (z + edge * y)) as u16)
    }

    fn position(self, index: u16) -> [i32; 3] {
        let i = i32::from(index);
        let local = [i % EDGE, i / (EDGE * EDGE), (i / EDGE) % EDGE];
        std::array::from_fn(|a| self.coord[a] * EDGE + local[a])
    }

    fn check(self, protocol: u16, key: Self) -> Result<(), ReplicationError> {
        if protocol != PROTOCOL_VERSION {
            Err(ReplicationError::WrongProtocol)
        } else if key != self {
            Err(ReplicationError::WrongChunk)
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Payload {
    Snapshot(Vec<(u16, u16)>),
    Delta { base: u64, changes: Vec<Change> },
}

/// Server to replica. Both variants are ordered by flat voxel index.
/// A snapshot completely replaces overrides, including when the list is empty.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChunkUpdate {
    protocol: u16,
    key: ChunkKey,
    revision: u64,
    payload: Payload,
    checksum: u64,
}

fn canonical<T>(items: &[(u16, T)]) -> bool {
    items.len() <= usize::from(VOLUME)
        && items.last().is_none_or(|(index, _)| *index < VOLUME)
        && items.windows(2).all(|pair| pair[0].0 < pair[1].0)
}

impl ChunkUpdate {
    pub fn key(&self) -> ChunkKey {
        self.key
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn base_revision(&self) -> Option<u64> {
        match self.payload {
            Payload::Snapshot(_) => None,
            Payload::Delta { base, .. } => Some(base),
        }
    }

    // Compact JSON of these typed fields is deterministic, with no object maps.
    // Reuse the asset-transfer checksum for accidental corruption detection.
    fn digest(&self) -> (u64, usize) {
        let bytes = serde_json::to_vec(&(self.protocol, self.key, self.revision, &self.payload))
            .expect("integer fields and tuples are serializable");
        (fnv1a_64(&bytes), bytes.len())
    }

    fn prepare(key: ChunkKey, revision: u64, payload: Payload) -> (Self, usize) {
        let mut packet = Self {
            protocol: PROTOCOL_VERSION,
            key,
            revision,
            payload,
            checksum: 0,
        };
        let (checksum, size) = packet.digest();
        packet.checksum = checksum;
        // Relative JSON size. Both forms have the same envelope and at
        // least one checksum digit, so omit those constant costs.
        (
            packet,
            size + checksum.checked_ilog10().unwrap_or(0) as usize,
        )
    }

    fn validate(&self) -> Result<(), ReplicationError> {
        let ok = match &self.payload {
            Payload::Snapshot(edits) => canonical(edits),
            Payload::Delta { base, changes } => {
                base.checked_add(1) == Some(self.revision)
                    && !changes.is_empty()
                    && canonical(changes)
            }
        };
        if !ok {
            return Err(ReplicationError::InvalidUpdate);
        }
        if self.digest().0 != self.checksum {
            return Err(ReplicationError::ChecksumMismatch);
        }
        Ok(())
    }
}

/// Client to authority. This message can only request a complete baseline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResyncRequest {
    protocol: u16,
    pub key: ChunkKey,
    pub installed: Option<u64>,
    pub wanted: u64,
}

/// One authority per chunk. Retains at most two packets for all subscribers.
pub struct ChunkPublisher {
    full: ChunkUpdate,
    delta: Option<ChunkUpdate>,
}

impl ChunkPublisher {
    /// Seed with the persisted revision and this chunk's absolute VoxelEdit pairs.
    pub fn new(
        key: ChunkKey,
        revision: u64,
        edits: impl IntoIterator<Item = ([i32; 3], u16)>,
    ) -> Result<Self, ReplicationError> {
        let entries = key.overrides(edits)?.into_iter().collect();
        let (full, _) = ChunkUpdate::prepare(key, revision, Payload::Snapshot(entries));
        Ok(Self { full, delta: None })
    }

    pub fn snapshot(&self) -> &ChunkUpdate {
        &self.full
    }

    /// Commit one authoritative batch. Last write wins within the batch.
    /// None restores generator terrain. Some(0) explicitly digs out a voxel.
    /// Invalid batches and net no-ops leave both cached packets untouched.
    pub fn publish(
        &mut self,
        writes: impl IntoIterator<Item = ([i32; 3], Option<u16>)>,
    ) -> Result<bool, ReplicationError> {
        let key = self.full.key;
        let mut batch = BTreeMap::new();
        for (position, value) in writes {
            batch.insert(key.index(position)?, value);
        }
        if batch.is_empty() {
            return Ok(false);
        }
        let Payload::Snapshot(entries) = &self.full.payload else {
            unreachable!("publisher always retains a complete snapshot");
        };
        let mut cells: Overrides = entries.iter().copied().collect();
        batch.retain(|&index, value| set_override(&mut cells, index, *value));
        if batch.is_empty() {
            return Ok(false);
        }
        let base = self.full.revision;
        let next = base
            .checked_add(1)
            .ok_or(ReplicationError::RevisionExhausted)?;
        let changes: Vec<_> = batch.into_iter().collect();
        let (full, full_size) =
            ChunkUpdate::prepare(key, next, Payload::Snapshot(cells.into_iter().collect()));
        let (delta, delta_size) = ChunkUpdate::prepare(key, next, Payload::Delta { base, changes });
        self.full = full;
        self.delta = (delta_size < full_size).then_some(delta);
        Ok(true)
    }

    /// Pass the subscriber's installed revision, or None for a new subscription.
    pub fn for_peer(&self, installed: Option<u64>) -> Option<&ChunkUpdate> {
        if installed.is_some_and(|rev| rev >= self.full.revision) {
            return None;
        }
        self.delta
            .as_ref()
            .filter(|d| d.base_revision() == installed)
            .or(Some(&self.full))
    }

    /// Always send a full snapshot for an explicit repair, even on a matching base.
    pub fn resync(&self, request: &ResyncRequest) -> Result<&ChunkUpdate, ReplicationError> {
        self.full.key.check(request.protocol, request.key)?;
        if request.wanted > self.full.revision
            || request.installed.is_some_and(|r| r > self.full.revision)
        {
            return Err(ReplicationError::FutureRevision);
        }
        Ok(&self.full)
    }
}

fn set_override(cells: &mut Overrides, index: u16, value: Option<u16>) -> bool {
    match value {
        Some(id) => cells.insert(index, id) != Some(id),
        None => cells.remove(&index).is_some(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// Final installed revision, including any contiguous buffered successors.
    Applied(u64),
    /// A missing baseline or predecessor prevents applying this packet.
    Waiting,
    /// Stale or already received.
    Ignored,
}

/// One subscription. Buffer only validated deltas, never a chain of full snapshots.
pub struct ChunkReplica {
    key: ChunkKey,
    revision: Option<u64>,
    cells: Overrides,
    buffered: BTreeMap<u64, Vec<Change>>,
    highest_seen: u64,
    repair: bool,
    last_request: Option<Instant>,
}

impl ChunkReplica {
    /// Supply the local chunk's existing overrides so an initial snapshot can also
    /// remove stale edits after a re-subscription. Pass [] for a fresh world.
    pub fn new(
        key: ChunkKey,
        local: impl IntoIterator<Item = ([i32; 3], u16)>,
    ) -> Result<Self, ReplicationError> {
        Ok(Self {
            key,
            revision: None,
            cells: key.overrides(local)?,
            buffered: BTreeMap::new(),
            highest_seen: 0,
            repair: false,
            last_request: None,
        })
    }

    pub fn revision(&self) -> Option<u64> {
        self.revision
    }

    pub fn needs_resync(&self) -> bool {
        self.repair || self.revision.is_none_or(|r| r < self.highest_seen)
    }

    /// The transport can flag a dropped or undecodable frame for this subscription.
    /// Keep retrying until a valid full baseline at least as new as our state arrives.
    pub fn request_resync(&mut self) {
        self.repair = true;
    }

    /// Poll after processing incoming packets. Retry if a request or reply is lost.
    pub fn poll_resync(&mut self, now: Instant, retry: Duration) -> Option<ResyncRequest> {
        if !self.needs_resync()
            || self
                .last_request
                .is_some_and(|t| now.saturating_duration_since(t) < retry)
        {
            return None;
        }
        self.last_request = Some(now);
        Some(ResyncRequest {
            protocol: PROTOCOL_VERSION,
            key: self.key,
            installed: self.revision,
            wanted: self.highest_seen,
        })
    }

    /// Validate the entire packet before emitting any writes. The infallible sink
    /// receives only net changes in world coordinates. None restores base_voxel.
    pub fn receive(
        &mut self,
        packet: ChunkUpdate,
        mut write: impl FnMut([i32; 3], Option<u16>),
    ) -> Result<Delivery, ReplicationError> {
        self.key.check(packet.protocol, packet.key)?;
        let mut revision = packet.revision;
        let snapshot = packet.base_revision().is_none();
        let repair_baseline = self.repair && snapshot;
        if self
            .revision
            .is_some_and(|r| revision < r || (revision == r && !repair_baseline))
        {
            return Ok(Delivery::Ignored);
        }
        if let Err(error) = packet.validate() {
            self.request_resync();
            return Err(error);
        }
        self.highest_seen = self.highest_seen.max(revision);
        // Coalesce a contiguous chain before touching the runtime. An ordinary
        // delta only visits changed indices, even for a densely edited chunk.
        let mut writes: BTreeMap<u16, Option<u16>> = match packet.payload {
            Payload::Snapshot(edits) => {
                let mut reset: BTreeMap<_, _> = self.cells.keys().map(|&i| (i, None)).collect();
                reset.extend(edits.into_iter().map(|(i, id)| (i, Some(id))));
                reset
            }
            Payload::Delta { base, changes } if self.revision == Some(base) => {
                changes.into_iter().collect()
            }
            Payload::Delta { base, changes } => {
                let std::collections::btree_map::Entry::Vacant(slot) = self.buffered.entry(base)
                else {
                    return Ok(Delivery::Ignored);
                };
                slot.insert(changes);
                if self.buffered.len() > REORDER_CAPACITY {
                    // Preserve the nearest predecessors. highest_seen still covers
                    // evicted packets, so a partial catch-up cannot cancel repair.
                    self.buffered.pop_last();
                }
                return Ok(Delivery::Waiting);
            }
        };
        self.buffered.retain(|&base, _| base >= revision);
        while let Some(changes) = self.buffered.remove(&revision) {
            writes.extend(changes);
            // Every queued base passed checked_add(1) in validate().
            revision += 1;
        }

        for (index, value) in writes {
            if set_override(&mut self.cells, index, value) {
                write(self.key.position(index), value);
            }
        }
        self.revision = Some(revision);
        if snapshot {
            self.repair = false;
        }
        if !self.needs_resync() {
            self.last_request = None;
        }
        Ok(Delivery::Applied(revision))
    }
}
