//! Collaborative editing protocol types and idempotent scene patch synchronization.

use cairn_scene::prefab::ScenePatch;
use cairn_scene::scene::Scene;
use serde::{Deserialize, Serialize};

/// Current wire protocol version for collaborative editing messages.
pub const COLLAB_PROTOCOL_VERSION: u32 = 1;

/// Role of a participant in a collaborative editing session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PeerRole {
    Host,
    #[default]
    Editor,
    Viewer,
}

/// Identifies a host or peer participating in a collaborative session.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HostIdentity {
    pub peer_id: u64,
    pub display_name: String,
    pub session_id: String,
    pub role: PeerRole,
}

impl HostIdentity {
    /// Creates a new peer identity with [`PeerRole::Editor`] as the default role.
    pub fn new(
        peer_id: u64,
        display_name: impl Into<String>,
        session_id: impl Into<String>,
    ) -> Self {
        Self {
            peer_id,
            display_name: display_name.into(),
            session_id: session_id.into(),
            role: PeerRole::Editor,
        }
    }

    /// Creates a new host identity with [`PeerRole::Host`].
    pub fn host(
        peer_id: u64,
        display_name: impl Into<String>,
        session_id: impl Into<String>,
    ) -> Self {
        Self::new(peer_id, display_name, session_id).with_role(PeerRole::Host)
    }

    /// Returns a copy of this identity with the specified role.
    pub fn with_role(mut self, role: PeerRole) -> Self {
        self.role = role;
        self
    }
}

/// Serializable protocol message exchanged between collaborative editing peers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CollabMessage {
    Hello {
        sender: HostIdentity,
        protocol_version: u32,
    },
    Welcome {
        host: HostIdentity,
        current_seq: u64,
        protocol_version: u32,
    },
    Patch {
        sender: HostIdentity,
        seq: u64,
        patch: ScenePatch,
    },
    Ack {
        sender: HostIdentity,
        seq: u64,
    },
    Heartbeat {
        sender: HostIdentity,
        last_seq: u64,
    },
    Leave {
        sender: HostIdentity,
    },
}

impl CollabMessage {
    /// Returns the identity of the peer that originated this message.
    pub fn sender(&self) -> &HostIdentity {
        match self {
            Self::Hello { sender, .. }
            | Self::Patch { sender, .. }
            | Self::Ack { sender, .. }
            | Self::Heartbeat { sender, .. }
            | Self::Leave { sender } => sender,
            Self::Welcome { host, .. } => host,
        }
    }

    /// Serializes this message to JSON for transport or logging.
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }

    /// Deserializes a message from JSON.
    pub fn from_json(raw: &str) -> serde_json::Result<Self> {
        serde_json::from_str(raw)
    }
}

/// Outcome of attempting to apply a sequenced [`ScenePatch`] through [`SceneSync`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncApplyResult {
    /// Patch was strictly next in sequence and was applied to the scene.
    Applied { seq: u64, ops_applied: usize },
    /// Patch sequence was `0` or already applied (`seq <= last_applied_seq`); ignored idempotently.
    Duplicate { seq: u64, current_seq: u64 },
    /// Patch sequence skipped ahead of `last_applied_seq + 1` and was not applied.
    OutOfOrder { seq: u64, expected_seq: u64 },
}

/// Tracks monotonic scene patch sequence numbers and enforces idempotent, ordered application.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneSync {
    session_id: String,
    last_applied_seq: u64,
    next_local_seq: u64,
}

impl SceneSync {
    /// Creates a new tracker for `session_id` starting at sequence `0` (next expected is `1`).
    pub fn new(session_id: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            last_applied_seq: 0,
            next_local_seq: 1,
        }
    }

    /// Returns the session ID associated with this tracker.
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// Returns the highest contiguous sequence number applied so far.
    pub fn last_applied_seq(&self) -> u64 {
        self.last_applied_seq
    }

    /// Returns the next contiguous sequence number expected from remote patches.
    pub fn expected_seq(&self) -> u64 {
        self.last_applied_seq + 1
    }

    /// Resets sequence tracking to `baseline_seq` (e.g. after receiving a full snapshot).
    pub fn reset(&mut self, baseline_seq: u64) {
        self.last_applied_seq = baseline_seq;
        self.next_local_seq = baseline_seq + 1;
    }

    /// Reserves and returns the next outbound sequence number for a locally generated patch.
    pub fn next_outbound_seq(&mut self) -> u64 {
        let min_next = self.last_applied_seq + 1;
        if self.next_local_seq < min_next {
            self.next_local_seq = min_next;
        }
        let seq = self.next_local_seq;
        self.next_local_seq += 1;
        seq
    }

    /// Builds a [`CollabMessage::Patch`] with the next outbound sequence number.
    pub fn wrap_outbound_patch(
        &mut self,
        sender: HostIdentity,
        patch: ScenePatch,
    ) -> CollabMessage {
        let seq = self.next_outbound_seq();
        CollabMessage::Patch { sender, seq, patch }
    }

    /// Applies `patch` to `scene` iff `seq == self.last_applied_seq + 1`.
    ///
    /// Duplicate or older sequence numbers return [`SyncApplyResult::Duplicate`] without mutating
    /// `scene`. Future sequence numbers return [`SyncApplyResult::OutOfOrder`].
    pub fn apply_patch(
        &mut self,
        scene: &mut Scene,
        seq: u64,
        patch: &ScenePatch,
    ) -> SyncApplyResult {
        if seq == 0 || seq <= self.last_applied_seq {
            return SyncApplyResult::Duplicate {
                seq,
                current_seq: self.last_applied_seq,
            };
        }
        let expected = self.last_applied_seq + 1;
        if seq != expected {
            return SyncApplyResult::OutOfOrder {
                seq,
                expected_seq: expected,
            };
        }

        let ops_applied = patch.apply(scene);
        self.last_applied_seq = seq;
        if self.next_local_seq <= seq {
            self.next_local_seq = seq + 1;
        }
        SyncApplyResult::Applied { seq, ops_applied }
    }

    /// Applies a [`CollabMessage::Patch`] if it matches, returning `None` for non-patch messages.
    pub fn apply_message(
        &mut self,
        scene: &mut Scene,
        message: &CollabMessage,
    ) -> Option<SyncApplyResult> {
        match message {
            CollabMessage::Patch { seq, patch, .. } => Some(self.apply_patch(scene, *seq, patch)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cairn_scene::prefab::ScenePatchOp;
    use glam::Vec3;

    #[test]
    fn host_identity_constructors_and_role() {
        let host = HostIdentity::host(1, "Alice", "room-42");
        assert_eq!(host.peer_id, 1);
        assert_eq!(host.display_name, "Alice");
        assert_eq!(host.session_id, "room-42");
        assert_eq!(host.role, PeerRole::Host);

        let viewer = HostIdentity::new(2, "Bob", "room-42").with_role(PeerRole::Viewer);
        assert_eq!(viewer.role, PeerRole::Viewer);
    }

    #[test]
    fn collab_message_patch_roundtrips_through_json() {
        let sender = HostIdentity::host(7, "Host", "sess-1");
        let msg = CollabMessage::Patch {
            sender: sender.clone(),
            seq: 3,
            patch: ScenePatch {
                ops: vec![ScenePatchOp::SetPosition {
                    id: 2,
                    position: Vec3::new(1.0, 2.0, 3.0),
                }],
            },
        };

        let json = msg.to_json().expect("serialize collab message");
        let decoded = CollabMessage::from_json(&json).expect("deserialize collab message");

        assert_eq!(decoded.sender(), &sender);
        match decoded {
            CollabMessage::Patch { seq, patch, .. } => {
                assert_eq!(seq, 3);
                assert_eq!(patch.ops.len(), 1);
            }
            other => panic!("expected Patch message, got {other:?}"),
        }
    }

    #[test]
    fn scene_sync_applies_in_order_and_rejects_duplicates_idempotently() {
        let mut scene = Scene::default_demo();
        let target_id = scene.entities[1].id;
        let mut sync = SceneSync::new("sess-alpha");

        let p1 = ScenePatch {
            ops: vec![ScenePatchOp::SetPosition {
                id: target_id,
                position: Vec3::new(4.0, 5.0, 6.0),
            }],
        };
        let p2 = ScenePatch {
            ops: vec![ScenePatchOp::Rename {
                id: target_id,
                name: "SyncedNode".to_string(),
            }],
        };

        // Sequence 0 is treated as duplicate/invalid baseline
        assert_eq!(
            sync.apply_patch(&mut scene, 0, &p1),
            SyncApplyResult::Duplicate {
                seq: 0,
                current_seq: 0,
            }
        );

        // Apply seq 1
        assert_eq!(
            sync.apply_patch(&mut scene, 1, &p1),
            SyncApplyResult::Applied {
                seq: 1,
                ops_applied: 1,
            }
        );
        assert_eq!(sync.last_applied_seq(), 1);
        assert_eq!(sync.expected_seq(), 2);

        // Re-applying seq 1 with a different op must be ignored idempotently
        let overwrite = ScenePatch {
            ops: vec![ScenePatchOp::SetPosition {
                id: target_id,
                position: Vec3::new(99.0, 99.0, 99.0),
            }],
        };
        assert_eq!(
            sync.apply_patch(&mut scene, 1, &overwrite),
            SyncApplyResult::Duplicate {
                seq: 1,
                current_seq: 1,
            }
        );

        let ent = scene.entities.iter().find(|e| e.id == target_id).unwrap();
        assert_eq!(ent.position, Vec3::new(4.0, 5.0, 6.0));

        // Apply seq 2
        assert_eq!(
            sync.apply_patch(&mut scene, 2, &p2),
            SyncApplyResult::Applied {
                seq: 2,
                ops_applied: 1,
            }
        );
        let ent = scene.entities.iter().find(|e| e.id == target_id).unwrap();
        assert_eq!(ent.name, "SyncedNode");
    }

    #[test]
    fn scene_sync_detects_out_of_order_patches() {
        let mut scene = Scene::default_demo();
        let target_id = scene.entities[1].id;
        let original_name = scene.entities[1].name.clone();
        let mut sync = SceneSync::new("sess-gap");

        let future_patch = ScenePatch {
            ops: vec![ScenePatchOp::Rename {
                id: target_id,
                name: "TooEarly".to_string(),
            }],
        };

        assert_eq!(
            sync.apply_patch(&mut scene, 3, &future_patch),
            SyncApplyResult::OutOfOrder {
                seq: 3,
                expected_seq: 1,
            }
        );
        assert_eq!(sync.last_applied_seq(), 0);
        assert_eq!(scene.entities[1].name, original_name);
    }

    #[test]
    fn scene_sync_wraps_outbound_and_applies_message() {
        let host = HostIdentity::host(1, "Host", "sess-net");
        let mut sender_sync = SceneSync::new("sess-net");
        let mut receiver_sync = SceneSync::new("sess-net");
        let mut receiver_scene = Scene::default_demo();
        let target_id = receiver_scene.entities[1].id;

        let msg = sender_sync.wrap_outbound_patch(
            host.clone(),
            ScenePatch {
                ops: vec![ScenePatchOp::SetVisible {
                    id: target_id,
                    visible: false,
                }],
            },
        );
        let hello = CollabMessage::Hello {
            sender: host,
            protocol_version: COLLAB_PROTOCOL_VERSION,
        };

        assert_eq!(
            receiver_sync.apply_message(&mut receiver_scene, &hello),
            None
        );
        assert_eq!(
            receiver_sync.apply_message(&mut receiver_scene, &msg),
            Some(SyncApplyResult::Applied {
                seq: 1,
                ops_applied: 1,
            })
        );
        assert!(!receiver_scene.entities[1].visible);

        // Reset moves baseline forward cleanly
        receiver_sync.reset(10);
        assert_eq!(receiver_sync.last_applied_seq(), 10);
        assert_eq!(receiver_sync.expected_seq(), 11);
        assert_eq!(receiver_sync.next_outbound_seq(), 11);
    }
}
