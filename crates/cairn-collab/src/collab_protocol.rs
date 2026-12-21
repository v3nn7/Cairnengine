//! Live collaborative editing wire protocol messages, JSON framing,
//! sequence ordering, and peer timeout tracking.
//!
//! This module is intentionally standalone (depending only on `std`, `glam`,
//! `serde`, and `serde_json`) so it can be reused by clients, relay servers,
//! and tooling without pulling in heavier runtime subsystems.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::error::Error;
use std::fmt;

/// Current version of the live collab wire protocol.
pub const WIRE_PROTOCOL_VERSION: u32 = 1;

/// Unique identifier for a connected collaborator.
pub type PeerId = u64;

/// Unique identifier for a scene entity referenced on the wire.
pub type EntityId = u64;

/// Monotonically increasing per-sender message sequence number.
pub type SequenceNumber = u64;

/// Role assigned to a participant in a live collaboration session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ParticipantRole {
    /// Session host with authority to accept or evict peers.
    Host,
    /// Full editing privileges.
    #[default]
    Editor,
    /// Read-only observer.
    Viewer,
}

/// Reason a peer left a live collaboration session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LeaveReason {
    /// Peer disconnected cleanly.
    Voluntary,
    /// Peer stopped sending heartbeats or messages before the timeout elapsed.
    Timeout,
    /// Peer was removed by the host.
    Kicked,
    /// Peer disconnected due to a transport or protocol error.
    Error,
}

/// Action performed on a cooperative entity lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LockAction {
    /// Request exclusive editing ownership of the entity.
    Acquire,
    /// Extend an existing lock lease held by the sender.
    Renew,
    /// Release ownership so other peers may lock the entity.
    Release,
}

/// Payload sent when a peer joins a live collaboration session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeerJoinPayload {
    pub peer_id: PeerId,
    pub display_name: String,
    pub role: ParticipantRole,
    pub color_rgba: [f32; 4],
    pub protocol_version: u32,
}

impl PeerJoinPayload {
    /// Creates a join payload stamped with [`WIRE_PROTOCOL_VERSION`].
    pub fn new(
        peer_id: PeerId,
        display_name: impl Into<String>,
        role: ParticipantRole,
        color_rgba: [f32; 4],
    ) -> Self {
        Self {
            peer_id,
            display_name: display_name.into(),
            role,
            color_rgba,
            protocol_version: WIRE_PROTOCOL_VERSION,
        }
    }
}

/// Payload sent when a peer leaves or is evicted from a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerLeavePayload {
    pub peer_id: PeerId,
    pub reason: LeaveReason,
}

/// Remote collaborator viewport camera pose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraPosePayload {
    pub peer_id: PeerId,
    pub position: Vec3,
    pub rotation: Quat,
    pub fov_degrees: f32,
}

/// Cooperative entity lock request, renewal, or release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityLockPayload {
    pub entity_id: EntityId,
    pub peer_id: PeerId,
    pub action: LockAction,
    /// Requested lease lifetime in milliseconds (ignored for [`LockAction::Release`]).
    pub lease_duration_ms: u64,
}

/// Atomic mutation inside a [`SceneDeltaPayload`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SceneDeltaOp {
    /// Creates a new entity with an optional parent.
    CreateEntity {
        entity_id: EntityId,
        name: String,
        parent_id: Option<EntityId>,
    },
    /// Deletes an existing entity.
    DeleteEntity { entity_id: EntityId },
    /// Updates an entity's local transform.
    SetTransform {
        entity_id: EntityId,
        position: Vec3,
        rotation: Quat,
        scale: Vec3,
    },
    /// Sets a named component field to a JSON value.
    SetProperty {
        entity_id: EntityId,
        component: String,
        field: String,
        value: serde_json::Value,
    },
    /// Removes a component from an entity.
    RemoveComponent {
        entity_id: EntityId,
        component: String,
    },
}

/// Ordered batch of scene mutations anchored to a base sequence number.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneDeltaPayload {
    pub base_seq: SequenceNumber,
    pub ops: Vec<SceneDeltaOp>,
}

/// Top-level message carried inside a [`WireEnvelope`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload")]
pub enum WireMessage {
    PeerJoin(PeerJoinPayload),
    PeerLeave(PeerLeavePayload),
    CameraPose(CameraPosePayload),
    EntityLock(EntityLockPayload),
    SceneDelta(SceneDeltaPayload),
    Heartbeat { peer_id: PeerId },
    Ack { ack_seq: SequenceNumber },
}

/// Versioned, sequenced transport envelope for live collab messages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WireEnvelope {
    pub protocol_version: u32,
    pub seq: SequenceNumber,
    pub sender_id: PeerId,
    pub timestamp_ms: u64,
    pub message: WireMessage,
}

impl WireEnvelope {
    /// Creates a new envelope stamped with [`WIRE_PROTOCOL_VERSION`].
    pub fn new(
        seq: SequenceNumber,
        sender_id: PeerId,
        timestamp_ms: u64,
        message: WireMessage,
    ) -> Self {
        Self {
            protocol_version: WIRE_PROTOCOL_VERSION,
            seq,
            sender_id,
            timestamp_ms,
            message,
        }
    }

    /// Encodes this envelope as a UTF-8 JSON string.
    pub fn encode_json(&self) -> Result<String, ProtocolError> {
        serde_json::to_string(self).map_err(ProtocolError::Json)
    }

    /// Encodes this envelope as UTF-8 JSON bytes.
    pub fn encode_json_bytes(&self) -> Result<Vec<u8>, ProtocolError> {
        serde_json::to_vec(self).map_err(ProtocolError::Json)
    }

    /// Decodes a JSON string into a [`WireEnvelope`] and validates its protocol version.
    pub fn decode_json(raw: &str) -> Result<Self, ProtocolError> {
        if raw.trim().is_empty() {
            return Err(ProtocolError::EmptyPayload);
        }
        let envelope: Self = serde_json::from_str(raw).map_err(ProtocolError::Json)?;
        envelope.validate_version()?;
        Ok(envelope)
    }

    /// Decodes UTF-8 JSON bytes into a [`WireEnvelope`] and validates its protocol version.
    pub fn decode_json_bytes(bytes: &[u8]) -> Result<Self, ProtocolError> {
        if bytes.is_empty() {
            return Err(ProtocolError::EmptyPayload);
        }
        let envelope: Self = serde_json::from_slice(bytes).map_err(ProtocolError::Json)?;
        envelope.validate_version()?;
        Ok(envelope)
    }

    /// Returns `true` if this envelope has a strictly greater sequence number than `other_seq`.
    pub fn is_newer_than(&self, other_seq: SequenceNumber) -> bool {
        self.seq > other_seq
    }

    fn validate_version(&self) -> Result<(), ProtocolError> {
        if self.protocol_version != WIRE_PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion {
                expected: WIRE_PROTOCOL_VERSION,
                found: self.protocol_version,
            });
        }
        Ok(())
    }
}

/// Errors produced while encoding, decoding, or validating wire messages.
#[derive(Debug)]
pub enum ProtocolError {
    /// Serialization or deserialization failed.
    Json(serde_json::Error),
    /// The envelope declared a protocol version incompatible with [`WIRE_PROTOCOL_VERSION`].
    UnsupportedVersion { expected: u32, found: u32 },
    /// Input buffer was empty or whitespace-only.
    EmptyPayload,
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(err) => write!(f, "wire protocol JSON error: {err}"),
            Self::UnsupportedVersion { expected, found } => {
                write!(
                    f,
                    "unsupported wire protocol version: expected {expected}, found {found}"
                )
            }
            Self::EmptyPayload => f.write_str("wire protocol payload is empty"),
        }
    }
}

impl Error for ProtocolError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Json(err) => Some(err),
            Self::UnsupportedVersion { .. } | Self::EmptyPayload => None,
        }
    }
}

/// Monotonic generator for outbound message sequence numbers.
#[derive(Debug, Clone)]
pub struct SequenceGenerator {
    last_seq: SequenceNumber,
}

impl Default for SequenceGenerator {
    fn default() -> Self {
        Self::new(0)
    }
}

impl SequenceGenerator {
    /// Creates a generator whose next sequence number will be `last_seq + 1`.
    pub fn new(last_seq: SequenceNumber) -> Self {
        Self { last_seq }
    }

    /// Allocates and returns the next sequence number.
    pub fn next_seq(&mut self) -> SequenceNumber {
        self.last_seq = self.last_seq.saturating_add(1);
        self.last_seq
    }

    /// Returns the most recently allocated sequence number.
    pub fn current(&self) -> SequenceNumber {
        self.last_seq
    }
}

/// Classification of an incoming envelope's sequence number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SequenceStatus {
    /// Envelope matched the next expected sequence number and was delivered.
    InOrder,
    /// Envelope sequence was already delivered or already buffered.
    Duplicate,
    /// Envelope arrived ahead of schedule and was buffered awaiting earlier sequences.
    OutOfOrder {
        expected: SequenceNumber,
        received: SequenceNumber,
    },
}

/// Reorders incoming [`WireEnvelope`]s into strict ascending sequence order.
#[derive(Debug, Clone)]
pub struct SequenceTracker {
    next_expected: SequenceNumber,
    buffered: BTreeMap<SequenceNumber, WireEnvelope>,
}

impl Default for SequenceTracker {
    fn default() -> Self {
        Self::new(0)
    }
}

impl SequenceTracker {
    /// Creates a tracker that has already delivered all sequences up to `initial_seq`.
    ///
    /// Pass `0` for a fresh stream so the first expected message is sequence `1`.
    pub fn new(initial_seq: SequenceNumber) -> Self {
        Self {
            next_expected: initial_seq.saturating_add(1),
            buffered: BTreeMap::new(),
        }
    }

    /// Returns the next sequence number needed for immediate delivery.
    pub fn next_expected(&self) -> SequenceNumber {
        self.next_expected
    }

    /// Returns the highest contiguous sequence number delivered so far.
    pub fn last_delivered(&self) -> SequenceNumber {
        self.next_expected.saturating_sub(1)
    }

    /// Returns the number of out-of-order envelopes currently buffered.
    pub fn buffered_count(&self) -> usize {
        self.buffered.len()
    }

    /// Feeds an incoming envelope into the tracker.
    ///
    /// When the envelope is [`SequenceStatus::InOrder`], the returned `Vec`
    /// contains that envelope followed by any contiguous buffered envelopes.
    pub fn push(&mut self, envelope: WireEnvelope) -> (SequenceStatus, Vec<WireEnvelope>) {
        let seq = envelope.seq;

        if seq < self.next_expected {
            return (SequenceStatus::Duplicate, Vec::new());
        }

        if seq > self.next_expected {
            if self.buffered.contains_key(&seq) {
                return (SequenceStatus::Duplicate, Vec::new());
            }
            let expected = self.next_expected;
            self.buffered.insert(seq, envelope);
            return (
                SequenceStatus::OutOfOrder {
                    expected,
                    received: seq,
                },
                Vec::new(),
            );
        }

        let mut ready = vec![envelope];
        self.next_expected = self.next_expected.saturating_add(1);

        while let Some(next_env) = self.buffered.remove(&self.next_expected) {
            ready.push(next_env);
            self.next_expected = self.next_expected.saturating_add(1);
        }

        (SequenceStatus::InOrder, ready)
    }

    /// Drops all buffered out-of-order envelopes and resets the expected sequence.
    pub fn reset(&mut self, initial_seq: SequenceNumber) {
        self.next_expected = initial_seq.saturating_add(1);
        self.buffered.clear();
    }
}

/// Tracked state for an active remote peer.
#[derive(Debug, Clone, PartialEq)]
pub struct PeerRecord {
    pub peer_id: PeerId,
    pub display_name: String,
    pub role: ParticipantRole,
    pub color_rgba: [f32; 4],
    pub last_seen_ms: u64,
    pub last_seq: SequenceNumber,
    pub camera_pose: Option<CameraPosePayload>,
}

/// Tracks active collaboration peers and evicts peers that stop heartbeating.
#[derive(Debug, Clone)]
pub struct PeerTimeoutTracker {
    timeout_ms: u64,
    peers: HashMap<PeerId, PeerRecord>,
}

impl PeerTimeoutTracker {
    /// Creates a new tracker that evicts peers idle for longer than `timeout_ms`.
    pub fn new(timeout_ms: u64) -> Self {
        Self {
            timeout_ms,
            peers: HashMap::new(),
        }
    }

    /// Returns the configured inactivity timeout in milliseconds.
    pub fn timeout_ms(&self) -> u64 {
        self.timeout_ms
    }

    /// Registers or refreshes a peer from a [`PeerJoinPayload`].
    pub fn register_peer(&mut self, join: &PeerJoinPayload, now_ms: u64) {
        let record = PeerRecord {
            peer_id: join.peer_id,
            display_name: join.display_name.clone(),
            role: join.role,
            color_rgba: join.color_rgba,
            last_seen_ms: now_ms,
            last_seq: 0,
            camera_pose: None,
        };
        self.peers.insert(join.peer_id, record);
    }

    /// Updates a peer's last-seen timestamp (and optionally its latest sequence number).
    ///
    /// Returns `false` if the peer is not currently registered.
    pub fn touch_peer(
        &mut self,
        peer_id: PeerId,
        now_ms: u64,
        seq: Option<SequenceNumber>,
    ) -> bool {
        let Some(record) = self.peers.get_mut(&peer_id) else {
            return false;
        };
        record.last_seen_ms = record.last_seen_ms.max(now_ms);
        if let Some(seq) = seq {
            record.last_seq = record.last_seq.max(seq);
        }
        true
    }

    /// Updates a peer's cached camera pose and refreshes its last-seen timestamp.
    ///
    /// Returns `false` if the peer is not currently registered.
    pub fn update_camera(&mut self, pose: CameraPosePayload, now_ms: u64) -> bool {
        let Some(record) = self.peers.get_mut(&pose.peer_id) else {
            return false;
        };
        record.last_seen_ms = record.last_seen_ms.max(now_ms);
        record.camera_pose = Some(pose);
        true
    }

    /// Removes a peer explicitly (e.g., on voluntary leave or kick).
    pub fn remove_peer(&mut self, peer_id: PeerId) -> Option<PeerRecord> {
        self.peers.remove(&peer_id)
    }

    /// Looks up an active peer record by ID.
    pub fn get(&self, peer_id: PeerId) -> Option<&PeerRecord> {
        self.peers.get(&peer_id)
    }

    /// Iterates over all currently active peers.
    pub fn active_peers(&self) -> impl Iterator<Item = &PeerRecord> {
        self.peers.values()
    }

    /// Returns the number of active peers.
    pub fn len(&self) -> usize {
        self.peers.len()
    }

    /// Returns `true` if no peers are currently tracked.
    pub fn is_empty(&self) -> bool {
        self.peers.is_empty()
    }

    /// Checks whether a tracked peer has exceeded the inactivity timeout at `now_ms`.
    ///
    /// Returns `None` if the peer is not registered.
    pub fn is_timed_out(&self, peer_id: PeerId, now_ms: u64) -> Option<bool> {
        self.peers
            .get(&peer_id)
            .map(|record| now_ms.saturating_sub(record.last_seen_ms) > self.timeout_ms)
    }

    /// Evicts all peers whose idle time strictly exceeds `timeout_ms`.
    ///
    /// Returns a deterministically sorted list of [`PeerLeavePayload`] entries
    /// with [`LeaveReason::Timeout`].
    pub fn evict_timed_out(&mut self, now_ms: u64) -> Vec<PeerLeavePayload> {
        let mut timed_out: Vec<PeerId> = self
            .peers
            .iter()
            .filter(|(_, record)| now_ms.saturating_sub(record.last_seen_ms) > self.timeout_ms)
            .map(|(&peer_id, _)| peer_id)
            .collect();
        timed_out.sort_unstable();

        timed_out
            .into_iter()
            .filter_map(|peer_id| {
                self.peers.remove(&peer_id).map(|_| PeerLeavePayload {
                    peer_id,
                    reason: LeaveReason::Timeout,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_envelope(seq: SequenceNumber, message: WireMessage) -> WireEnvelope {
        WireEnvelope::new(seq, 7, 1_000 + seq * 10, message)
    }

    #[test]
    fn json_round_trip_all_message_variants() {
        let messages = vec![
            WireMessage::PeerJoin(PeerJoinPayload::new(
                1,
                "Alice",
                ParticipantRole::Host,
                [0.2, 0.7, 1.0, 1.0],
            )),
            WireMessage::PeerLeave(PeerLeavePayload {
                peer_id: 2,
                reason: LeaveReason::Voluntary,
            }),
            WireMessage::CameraPose(CameraPosePayload {
                peer_id: 1,
                position: Vec3::new(1.5, 2.0, -3.25),
                rotation: Quat::from_rotation_y(0.5),
                fov_degrees: 60.0,
            }),
            WireMessage::EntityLock(EntityLockPayload {
                entity_id: 42,
                peer_id: 1,
                action: LockAction::Acquire,
                lease_duration_ms: 5_000,
            }),
            WireMessage::SceneDelta(SceneDeltaPayload {
                base_seq: 10,
                ops: vec![
                    SceneDeltaOp::CreateEntity {
                        entity_id: 100,
                        name: "Crate".to_owned(),
                        parent_id: Some(1),
                    },
                    SceneDeltaOp::SetTransform {
                        entity_id: 100,
                        position: Vec3::new(3.0, 4.0, 5.0),
                        rotation: Quat::IDENTITY,
                        scale: Vec3::splat(2.0),
                    },
                    SceneDeltaOp::SetProperty {
                        entity_id: 100,
                        component: "Light".to_owned(),
                        field: "intensity".to_owned(),
                        value: serde_json::json!(4.5),
                    },
                    SceneDeltaOp::RemoveComponent {
                        entity_id: 100,
                        component: "Script".to_owned(),
                    },
                    SceneDeltaOp::DeleteEntity { entity_id: 100 },
                ],
            }),
            WireMessage::Heartbeat { peer_id: 7 },
            WireMessage::Ack { ack_seq: 15 },
        ];

        for (idx, msg) in messages.into_iter().enumerate() {
            let env = sample_envelope((idx as u64) + 1, msg);
            let encoded = env.encode_json().expect("encode json string");
            let decoded = WireEnvelope::decode_json(&encoded).expect("decode json string");
            assert_eq!(decoded, env);

            let bytes = env.encode_json_bytes().expect("encode json bytes");
            let decoded_bytes = WireEnvelope::decode_json_bytes(&bytes).expect("decode json bytes");
            assert_eq!(decoded_bytes, env);
        }
    }

    #[test]
    fn decode_rejects_empty_malformed_and_wrong_version() {
        assert!(matches!(
            WireEnvelope::decode_json("   "),
            Err(ProtocolError::EmptyPayload)
        ));
        assert!(matches!(
            WireEnvelope::decode_json_bytes(&[]),
            Err(ProtocolError::EmptyPayload)
        ));
        assert!(matches!(
            WireEnvelope::decode_json("{not json"),
            Err(ProtocolError::Json(_))
        ));

        let mut env = sample_envelope(1, WireMessage::Heartbeat { peer_id: 1 });
        env.protocol_version = WIRE_PROTOCOL_VERSION + 1;
        let raw = env.encode_json().expect("encode wrong version");
        assert!(matches!(
            WireEnvelope::decode_json(&raw),
            Err(ProtocolError::UnsupportedVersion { expected, found })
                if expected == WIRE_PROTOCOL_VERSION && found == WIRE_PROTOCOL_VERSION + 1
        ));
    }

    #[test]
    fn sequence_generator_is_monotonic() {
        let mut seq_gen = SequenceGenerator::default();
        assert_eq!(seq_gen.current(), 0);
        assert_eq!(seq_gen.next_seq(), 1);
        assert_eq!(seq_gen.next_seq(), 2);
        assert_eq!(seq_gen.next_seq(), 3);
        assert_eq!(seq_gen.current(), 3);
    }

    #[test]
    fn sequence_tracker_orders_buffers_and_deduplicates() {
        let mut tracker = SequenceTracker::new(0);
        assert_eq!(tracker.next_expected(), 1);
        assert_eq!(tracker.last_delivered(), 0);

        let e1 = sample_envelope(1, WireMessage::Heartbeat { peer_id: 1 });
        let e2 = sample_envelope(2, WireMessage::Heartbeat { peer_id: 1 });
        let e3 = sample_envelope(3, WireMessage::Heartbeat { peer_id: 1 });
        let e4 = sample_envelope(4, WireMessage::Heartbeat { peer_id: 1 });

        // Arrive out of order: 3, 2, then duplicate 2.
        let (status, ready) = tracker.push(e3.clone());
        assert_eq!(
            status,
            SequenceStatus::OutOfOrder {
                expected: 1,
                received: 3
            }
        );
        assert!(ready.is_empty());
        assert_eq!(tracker.buffered_count(), 1);

        let (status, ready) = tracker.push(e2.clone());
        assert_eq!(
            status,
            SequenceStatus::OutOfOrder {
                expected: 1,
                received: 2
            }
        );
        assert!(ready.is_empty());
        assert_eq!(tracker.buffered_count(), 2);

        let (status, ready) = tracker.push(e2.clone());
        assert_eq!(status, SequenceStatus::Duplicate);
        assert!(ready.is_empty());
        assert_eq!(tracker.buffered_count(), 2);

        // Delivering 1 drains 1, 2, 3 in order.
        let (status, ready) = tracker.push(e1.clone());
        assert_eq!(status, SequenceStatus::InOrder);
        assert_eq!(ready, vec![e1.clone(), e2, e3]);
        assert_eq!(tracker.buffered_count(), 0);
        assert_eq!(tracker.last_delivered(), 3);
        assert_eq!(tracker.next_expected(), 4);

        // Old sequence is rejected as duplicate.
        let (status, ready) = tracker.push(e1);
        assert_eq!(status, SequenceStatus::Duplicate);
        assert!(ready.is_empty());

        // Next in-order envelope delivers immediately.
        let (status, ready) = tracker.push(e4.clone());
        assert_eq!(status, SequenceStatus::InOrder);
        assert_eq!(ready, vec![e4]);
        assert_eq!(tracker.last_delivered(), 4);
    }

    #[test]
    fn peer_timeout_tracker_registers_refreshes_and_evicts_deterministically() {
        let mut tracker = PeerTimeoutTracker::new(1_000);
        assert!(tracker.is_empty());

        let alice = PeerJoinPayload::new(10, "Alice", ParticipantRole::Host, [1.0, 0.0, 0.0, 1.0]);
        let bob = PeerJoinPayload::new(5, "Bob", ParticipantRole::Editor, [0.0, 1.0, 0.0, 1.0]);
        let carol =
            PeerJoinPayload::new(20, "Carol", ParticipantRole::Viewer, [0.0, 0.0, 1.0, 1.0]);

        tracker.register_peer(&alice, 100);
        tracker.register_peer(&bob, 100);
        tracker.register_peer(&carol, 500);
        assert_eq!(tracker.len(), 3);

        // Refresh Alice and update Carol's camera.
        assert!(tracker.touch_peer(10, 600, Some(3)));
        assert!(!tracker.touch_peer(999, 600, Some(1)));
        let pose = CameraPosePayload {
            peer_id: 20,
            position: Vec3::new(0.0, 5.0, 10.0),
            rotation: Quat::IDENTITY,
            fov_degrees: 70.0,
        };
        assert!(tracker.update_camera(pose.clone(), 800));
        assert_eq!(
            tracker.get(20).and_then(|p| p.camera_pose.as_ref()),
            Some(&pose)
        );

        // Exact timeout boundary (1100 - 100 == 1000) is NOT evicted yet.
        assert_eq!(tracker.is_timed_out(5, 1_100), Some(false));
        assert!(tracker.evict_timed_out(1_100).is_empty());

        // Past boundary: Bob (last seen 100) and Alice (last seen 600) time out at 1601;
        // Carol (last seen 800) remains active.
        let evicted = tracker.evict_timed_out(1_601);
        assert_eq!(
            evicted,
            vec![
                PeerLeavePayload {
                    peer_id: 5,
                    reason: LeaveReason::Timeout,
                },
                PeerLeavePayload {
                    peer_id: 10,
                    reason: LeaveReason::Timeout,
                },
            ]
        );
        assert_eq!(tracker.len(), 1);
        assert!(tracker.get(20).is_some());
        assert_eq!(tracker.is_timed_out(5, 1_601), None);

        // Explicit removal works.
        assert!(tracker.remove_peer(20).is_some());
        assert!(tracker.is_empty());
    }

    #[test]
    fn clock_skew_does_not_underflow_timeout_check() {
        let mut tracker = PeerTimeoutTracker::new(500);
        let peer = PeerJoinPayload::new(1, "Peer", ParticipantRole::Editor, [1.0; 4]);
        tracker.register_peer(&peer, 1_000);
        assert_eq!(tracker.is_timed_out(1, 200), Some(false));
        assert!(tracker.evict_timed_out(200).is_empty());
    }
}
