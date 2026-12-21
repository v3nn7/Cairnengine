//! In-memory collaborative editing room manager.
//!
//! Manages peer lifecycle (join, leave, heartbeat timeout), deterministic host
//! promotion on disconnect, and an outbound FIFO broadcast queue of
//! [`CollabMessage`] frames.

use crate::collab::{COLLAB_PROTOCOL_VERSION, CollabMessage, HostIdentity, PeerRole};
use std::collections::{BTreeMap, VecDeque};
use std::fmt;

/// Default maximum number of peers allowed in a single [`CollabSession`].
pub const DEFAULT_MAX_PEERS: usize = 32;

/// Default heartbeat timeout in milliseconds.
pub const DEFAULT_HEARTBEAT_TIMEOUT_MS: u64 = 10_000;

/// Errors returned by [`CollabSession`] operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionError {
    /// A peer with this ID is already connected to the session.
    DuplicatePeer(u64),
    /// No peer with this ID is currently connected to the session.
    UnknownPeer(u64),
    /// The session has reached its configured maximum peer count.
    SessionFull { max_peers: usize },
    /// The peer's `session_id` does not match this room's `session_id`.
    SessionIdMismatch { expected: String, got: String },
    /// The client protocol version does not match [`COLLAB_PROTOCOL_VERSION`].
    ProtocolVersionMismatch { expected: u32, got: u32 },
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicatePeer(id) => write!(f, "peer {id} is already in the session"),
            Self::UnknownPeer(id) => write!(f, "peer {id} is not in the session"),
            Self::SessionFull { max_peers } => {
                write!(f, "session is full (max_peers = {max_peers})")
            }
            Self::SessionIdMismatch { expected, got } => {
                write!(f, "session id mismatch: expected '{expected}', got '{got}'")
            }
            Self::ProtocolVersionMismatch { expected, got } => write!(
                f,
                "protocol version mismatch: expected {expected}, got {got}"
            ),
        }
    }
}

impl std::error::Error for SessionError {}

/// Reason a peer was removed from a [`CollabSession`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaveReason {
    /// The peer explicitly left the session.
    Voluntary,
    /// The peer exceeded the configured heartbeat timeout.
    TimedOut,
}

/// Lifecycle events emitted by [`CollabSession::prune_timed_out`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    PeerLeft {
        peer_id: u64,
        reason: LeaveReason,
    },
    HostPromoted {
        previous_host_id: u64,
        new_host_id: u64,
    },
}

/// Per-peer state tracked inside a [`CollabSession`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerEntry {
    pub identity: HostIdentity,
    pub joined_at_ms: u64,
    pub last_heartbeat_ms: u64,
    pub last_seq: u64,
}

/// In-memory room manager for a single collaborative editing session.
///
/// Timestamps are supplied by the caller in milliseconds (`now_ms`) so timeout
/// evaluation is deterministic and decoupled from wall-clock sleeps.
#[derive(Debug, Clone)]
pub struct CollabSession {
    session_id: String,
    heartbeat_timeout_ms: u64,
    max_peers: usize,
    current_seq: u64,
    host_id: Option<u64>,
    peers: BTreeMap<u64, PeerEntry>,
    broadcast_queue: VecDeque<CollabMessage>,
}

impl CollabSession {
    /// Creates a new empty session room with the given ID and heartbeat timeout.
    pub fn new(session_id: impl Into<String>, heartbeat_timeout_ms: u64) -> Self {
        Self {
            session_id: session_id.into(),
            heartbeat_timeout_ms,
            max_peers: DEFAULT_MAX_PEERS,
            current_seq: 0,
            host_id: None,
            peers: BTreeMap::new(),
            broadcast_queue: VecDeque::new(),
        }
    }

    /// Creates a new session room using [`DEFAULT_HEARTBEAT_TIMEOUT_MS`].
    pub fn with_defaults(session_id: impl Into<String>) -> Self {
        Self::new(session_id, DEFAULT_HEARTBEAT_TIMEOUT_MS)
    }

    /// Sets the maximum number of concurrent peers allowed in this session.
    pub fn with_max_peers(mut self, max_peers: usize) -> Self {
        self.max_peers = max_peers;
        self
    }

    /// Returns the room's session ID.
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// Returns the heartbeat timeout in milliseconds.
    pub fn heartbeat_timeout_ms(&self) -> u64 {
        self.heartbeat_timeout_ms
    }

    /// Returns the maximum number of peers allowed in this room.
    pub fn max_peers(&self) -> usize {
        self.max_peers
    }

    /// Returns the highest patch sequence number observed by the room.
    pub fn current_seq(&self) -> u64 {
        self.current_seq
    }

    /// Returns the peer ID of the current host, if the session is non-empty.
    pub fn host_id(&self) -> Option<u64> {
        self.host_id
    }

    /// Returns the identity of the current host, if the session is non-empty.
    pub fn host(&self) -> Option<&HostIdentity> {
        self.host_id
            .and_then(|id| self.peers.get(&id))
            .map(|entry| &entry.identity)
    }

    /// Returns the number of currently connected peers.
    pub fn peer_count(&self) -> usize {
        self.peers.len()
    }

    /// Returns `true` if no peers are currently in the session.
    pub fn is_empty(&self) -> bool {
        self.peers.is_empty()
    }

    /// Looks up a connected peer by ID.
    pub fn peer(&self, peer_id: u64) -> Option<&PeerEntry> {
        self.peers.get(&peer_id)
    }

    /// Iterates over all connected peers in ascending `peer_id` order.
    pub fn peers(&self) -> impl Iterator<Item = &PeerEntry> {
        self.peers.values()
    }

    /// Adds a peer to the session, broadcasts [`CollabMessage::Hello`], and
    /// returns the [`CollabMessage::Welcome`] reply for the joining peer.
    ///
    /// The first peer to join is promoted to [`PeerRole::Host`] automatically.
    /// If a host already exists and a joining peer claims [`PeerRole::Host`],
    /// the joining peer is demoted to [`PeerRole::Editor`] so the room has at
    /// most one host.
    pub fn join(
        &mut self,
        mut identity: HostIdentity,
        now_ms: u64,
    ) -> Result<CollabMessage, SessionError> {
        if identity.session_id != self.session_id {
            return Err(SessionError::SessionIdMismatch {
                expected: self.session_id.clone(),
                got: identity.session_id,
            });
        }
        if self.peers.contains_key(&identity.peer_id) {
            return Err(SessionError::DuplicatePeer(identity.peer_id));
        }
        if self.peers.len() >= self.max_peers {
            return Err(SessionError::SessionFull {
                max_peers: self.max_peers,
            });
        }

        if self.host_id.is_none() {
            identity.role = PeerRole::Host;
            self.host_id = Some(identity.peer_id);
        } else if identity.role == PeerRole::Host {
            identity.role = PeerRole::Editor;
        }

        let peer_id = identity.peer_id;
        let entry = PeerEntry {
            identity: identity.clone(),
            joined_at_ms: now_ms,
            last_heartbeat_ms: now_ms,
            last_seq: self.current_seq,
        };
        self.peers.insert(peer_id, entry);

        self.broadcast_queue.push_back(CollabMessage::Hello {
            sender: identity,
            protocol_version: COLLAB_PROTOCOL_VERSION,
        });

        let host = self
            .host()
            .cloned()
            .expect("host must exist after peer joins");
        Ok(CollabMessage::Welcome {
            host,
            current_seq: self.current_seq,
            protocol_version: COLLAB_PROTOCOL_VERSION,
        })
    }

    /// Removes a peer from the session and broadcasts [`CollabMessage::Leave`].
    ///
    /// If the leaving peer was the host, the next eligible peer is promoted
    /// and its ID is returned as `Ok(Some(new_host_id))`. Otherwise returns
    /// `Ok(None)`.
    pub fn leave(&mut self, peer_id: u64) -> Result<Option<u64>, SessionError> {
        let removed = self
            .peers
            .remove(&peer_id)
            .ok_or(SessionError::UnknownPeer(peer_id))?;

        self.broadcast_queue.push_back(CollabMessage::Leave {
            sender: removed.identity,
        });

        if self.host_id == Some(peer_id) {
            self.host_id = None;
            return Ok(self.promote_next_host());
        }

        Ok(None)
    }

    /// Records a heartbeat for `peer_id` at `now_ms` and enqueues a
    /// [`CollabMessage::Heartbeat`] broadcast.
    pub fn heartbeat(
        &mut self,
        peer_id: u64,
        last_seq: u64,
        now_ms: u64,
    ) -> Result<(), SessionError> {
        let entry = self
            .peers
            .get_mut(&peer_id)
            .ok_or(SessionError::UnknownPeer(peer_id))?;

        entry.last_heartbeat_ms = entry.last_heartbeat_ms.max(now_ms);
        entry.last_seq = entry.last_seq.max(last_seq);

        self.broadcast_queue.push_back(CollabMessage::Heartbeat {
            sender: entry.identity.clone(),
            last_seq: entry.last_seq,
        });
        Ok(())
    }

    /// Evicts all peers whose elapsed time since last heartbeat is at least
    /// `heartbeat_timeout_ms`.
    ///
    /// Host promotion runs once after all timed-out peers are removed so a
    /// peer that also timed out is never promoted.
    pub fn prune_timed_out(&mut self, now_ms: u64) -> Vec<SessionEvent> {
        let timed_out: Vec<u64> = self
            .peers
            .iter()
            .filter(|(_, entry)| {
                now_ms.saturating_sub(entry.last_heartbeat_ms) >= self.heartbeat_timeout_ms
            })
            .map(|(id, _)| *id)
            .collect();

        if timed_out.is_empty() {
            return Vec::new();
        }

        let previous_host = self.host_id;
        let mut host_removed = false;
        let mut events = Vec::with_capacity(timed_out.len() + 1);

        for peer_id in timed_out {
            if let Some(removed) = self.peers.remove(&peer_id) {
                if previous_host == Some(peer_id) {
                    host_removed = true;
                }
                self.broadcast_queue.push_back(CollabMessage::Leave {
                    sender: removed.identity,
                });
                events.push(SessionEvent::PeerLeft {
                    peer_id,
                    reason: LeaveReason::TimedOut,
                });
            }
        }

        if host_removed {
            self.host_id = None;
            if let Some(new_host_id) = self.promote_next_host()
                && let Some(previous_host_id) = previous_host
            {
                events.push(SessionEvent::HostPromoted {
                    previous_host_id,
                    new_host_id,
                });
            }
        }

        events
    }

    /// Enqueues a [`CollabMessage`] into the broadcast queue, advancing
    /// [`Self::current_seq`] if the message is a [`CollabMessage::Patch`].
    pub fn broadcast(&mut self, message: CollabMessage) {
        if let CollabMessage::Patch { seq, .. } = &message {
            self.current_seq = self.current_seq.max(*seq);
        }
        self.broadcast_queue.push_back(message);
    }

    /// Processes an incoming [`CollabMessage`] from a client.
    ///
    /// Returns `Ok(Some(Welcome))` for [`CollabMessage::Hello`], and
    /// `Ok(None)` for all other valid messages.
    pub fn handle_message(
        &mut self,
        message: CollabMessage,
        now_ms: u64,
    ) -> Result<Option<CollabMessage>, SessionError> {
        match message {
            CollabMessage::Hello {
                sender,
                protocol_version,
            } => {
                if protocol_version != COLLAB_PROTOCOL_VERSION {
                    return Err(SessionError::ProtocolVersionMismatch {
                        expected: COLLAB_PROTOCOL_VERSION,
                        got: protocol_version,
                    });
                }
                let welcome = self.join(sender, now_ms)?;
                Ok(Some(welcome))
            }
            CollabMessage::Heartbeat { sender, last_seq } => {
                self.heartbeat(sender.peer_id, last_seq, now_ms)?;
                Ok(None)
            }
            CollabMessage::Leave { sender } => {
                self.leave(sender.peer_id)?;
                Ok(None)
            }
            CollabMessage::Patch { sender, seq, patch } => {
                let entry = self
                    .peers
                    .get_mut(&sender.peer_id)
                    .ok_or(SessionError::UnknownPeer(sender.peer_id))?;
                entry.last_heartbeat_ms = entry.last_heartbeat_ms.max(now_ms);
                entry.last_seq = entry.last_seq.max(seq);
                self.current_seq = self.current_seq.max(seq);
                self.broadcast_queue
                    .push_back(CollabMessage::Patch { sender, seq, patch });
                Ok(None)
            }
            CollabMessage::Ack { sender, seq } => {
                let entry = self
                    .peers
                    .get_mut(&sender.peer_id)
                    .ok_or(SessionError::UnknownPeer(sender.peer_id))?;
                entry.last_heartbeat_ms = entry.last_heartbeat_ms.max(now_ms);
                entry.last_seq = entry.last_seq.max(seq);
                self.broadcast_queue
                    .push_back(CollabMessage::Ack { sender, seq });
                Ok(None)
            }
            welcome @ CollabMessage::Welcome { .. } => {
                self.broadcast_queue.push_back(welcome);
                Ok(None)
            }
        }
    }

    /// Returns the number of queued outbound broadcast messages.
    pub fn pending_broadcasts(&self) -> usize {
        self.broadcast_queue.len()
    }

    /// Pops the oldest queued broadcast message in FIFO order.
    pub fn pop_broadcast(&mut self) -> Option<CollabMessage> {
        self.broadcast_queue.pop_front()
    }

    /// Drains all queued broadcast messages in FIFO order.
    pub fn drain_broadcasts(&mut self) -> Vec<CollabMessage> {
        self.broadcast_queue.drain(..).collect()
    }

    /// Selects and promotes the next host among remaining peers.
    ///
    /// Preference order:
    /// 1. [`PeerRole::Editor`] over [`PeerRole::Viewer`]
    /// 2. Earliest `joined_at_ms`
    /// 3. Lowest `peer_id`
    fn promote_next_host(&mut self) -> Option<u64> {
        let next_id = self
            .peers
            .values()
            .min_by_key(|entry| {
                let role_rank = match entry.identity.role {
                    PeerRole::Host => 0u8,
                    PeerRole::Editor => 1u8,
                    PeerRole::Viewer => 2u8,
                };
                (role_rank, entry.joined_at_ms, entry.identity.peer_id)
            })
            .map(|entry| entry.identity.peer_id)?;

        if let Some(entry) = self.peers.get_mut(&next_id) {
            entry.identity.role = PeerRole::Host;
        }
        self.host_id = Some(next_id);
        Some(next_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cairn_scene::prefab::{ScenePatch, ScenePatchOp};
    use glam::Vec3;

    #[test]
    fn first_peer_becomes_host_and_receives_welcome() {
        let mut room = CollabSession::new("room-1", 5_000);
        let alice = HostIdentity::new(1, "Alice", "room-1");
        let bob = HostIdentity::host(2, "Bob", "room-1");

        let welcome_a = room.join(alice, 100).expect("alice joins");
        assert_eq!(room.host_id(), Some(1));
        assert_eq!(room.peer(1).unwrap().identity.role, PeerRole::Host);
        match welcome_a {
            CollabMessage::Welcome {
                host,
                current_seq,
                protocol_version,
            } => {
                assert_eq!(host.peer_id, 1);
                assert_eq!(current_seq, 0);
                assert_eq!(protocol_version, COLLAB_PROTOCOL_VERSION);
            }
            other => panic!("expected Welcome, got {other:?}"),
        }

        // Second peer claiming Host is demoted to Editor
        let welcome_b = room.join(bob, 200).expect("bob joins");
        assert_eq!(room.host_id(), Some(1));
        assert_eq!(room.peer(2).unwrap().identity.role, PeerRole::Editor);
        assert_eq!(welcome_b.sender().peer_id, 1);

        let msgs = room.drain_broadcasts();
        assert_eq!(msgs.len(), 2);
        assert!(matches!(msgs[0], CollabMessage::Hello { .. }));
        assert!(matches!(msgs[1], CollabMessage::Hello { .. }));
    }

    #[test]
    fn join_rejects_duplicate_mismatch_and_full_room() {
        let mut room = CollabSession::new("alpha", 5_000).with_max_peers(1);

        let wrong_room = HostIdentity::new(1, "Eve", "beta");
        assert_eq!(
            room.join(wrong_room, 0).unwrap_err(),
            SessionError::SessionIdMismatch {
                expected: "alpha".to_string(),
                got: "beta".to_string(),
            }
        );

        let alice = HostIdentity::new(1, "Alice", "alpha");
        room.join(alice.clone(), 0).expect("alice joins");

        assert_eq!(
            room.join(alice, 10).unwrap_err(),
            SessionError::DuplicatePeer(1)
        );

        let bob = HostIdentity::new(2, "Bob", "alpha");
        assert_eq!(
            room.join(bob, 20).unwrap_err(),
            SessionError::SessionFull { max_peers: 1 }
        );
    }

    #[test]
    fn host_promotion_on_voluntary_leave_prefers_earliest_editor() {
        let mut room = CollabSession::new("room-promote", 5_000);
        room.join(HostIdentity::new(1, "Host", "room-promote"), 0)
            .unwrap();
        room.join(
            HostIdentity::new(2, "Viewer", "room-promote").with_role(PeerRole::Viewer),
            10,
        )
        .unwrap();
        room.join(HostIdentity::new(3, "EditorA", "room-promote"), 20)
            .unwrap();
        room.join(HostIdentity::new(4, "EditorB", "room-promote"), 30)
            .unwrap();
        room.drain_broadcasts();

        // Host leaves: EditorA (peer 3) should be promoted over earlier Viewer (peer 2)
        let promoted = room.leave(1).expect("host leaves");
        assert_eq!(promoted, Some(3));
        assert_eq!(room.host_id(), Some(3));
        assert_eq!(room.peer(3).unwrap().identity.role, PeerRole::Host);

        // EditorA leaves: EditorB (peer 4) should be promoted next
        assert_eq!(room.leave(3).unwrap(), Some(4));
        assert_eq!(room.host_id(), Some(4));

        // EditorB leaves: only Viewer (peer 2) remains and becomes host
        assert_eq!(room.leave(4).unwrap(), Some(2));
        assert_eq!(room.host_id(), Some(2));
        assert_eq!(room.peer(2).unwrap().identity.role, PeerRole::Host);

        // Last peer leaves: room is empty with no host
        assert_eq!(room.leave(2).unwrap(), None);
        assert!(room.is_empty());
        assert_eq!(room.host_id(), None);

        let leaves = room.drain_broadcasts();
        assert_eq!(leaves.len(), 4);
        assert!(
            leaves
                .iter()
                .all(|m| matches!(m, CollabMessage::Leave { .. }))
        );
    }

    #[test]
    fn heartbeat_timeout_evicts_stale_peers_and_promotes_live_host() {
        let mut room = CollabSession::new("room-hb", 1_000);
        room.join(HostIdentity::new(1, "Host", "room-hb"), 0)
            .unwrap();
        room.join(HostIdentity::new(2, "StaleEditor", "room-hb"), 100)
            .unwrap();
        room.join(HostIdentity::new(3, "LiveEditor", "room-hb"), 200)
            .unwrap();
        room.drain_broadcasts();

        // Only peer 3 sends a heartbeat at t=900
        room.heartbeat(3, 5, 900).expect("heartbeat succeeds");
        assert_eq!(room.peer(3).unwrap().last_seq, 5);
        assert_eq!(room.peer(3).unwrap().last_heartbeat_ms, 900);

        // At t=1_200, peers 1 and 2 have timed out; peer 3 must be promoted
        let events = room.prune_timed_out(1_200);
        assert_eq!(room.peer_count(), 1);
        assert_eq!(room.host_id(), Some(3));
        assert_eq!(
            events,
            vec![
                SessionEvent::PeerLeft {
                    peer_id: 1,
                    reason: LeaveReason::TimedOut,
                },
                SessionEvent::PeerLeft {
                    peer_id: 2,
                    reason: LeaveReason::TimedOut,
                },
                SessionEvent::HostPromoted {
                    previous_host_id: 1,
                    new_host_id: 3,
                },
            ]
        );

        let msgs = room.drain_broadcasts();
        assert_eq!(msgs.len(), 3);
        assert!(matches!(msgs[0], CollabMessage::Heartbeat { .. }));
        assert!(matches!(msgs[1], CollabMessage::Leave { .. }));
        assert!(matches!(msgs[2], CollabMessage::Leave { .. }));
    }

    #[test]
    fn handle_message_dispatches_protocol_and_tracks_seq() {
        let mut room = CollabSession::with_defaults("sess-msg");
        let alice = HostIdentity::new(10, "Alice", "sess-msg");

        // Wrong protocol version is rejected
        let bad_hello = CollabMessage::Hello {
            sender: alice.clone(),
            protocol_version: COLLAB_PROTOCOL_VERSION + 99,
        };
        assert_eq!(
            room.handle_message(bad_hello, 0).unwrap_err(),
            SessionError::ProtocolVersionMismatch {
                expected: COLLAB_PROTOCOL_VERSION,
                got: COLLAB_PROTOCOL_VERSION + 99,
            }
        );

        // Valid hello returns Welcome
        let hello = CollabMessage::Hello {
            sender: alice.clone(),
            protocol_version: COLLAB_PROTOCOL_VERSION,
        };
        let reply = room.handle_message(hello, 50).expect("hello accepted");
        assert!(matches!(reply, Some(CollabMessage::Welcome { .. })));

        // Patch advances current_seq and enters broadcast queue
        let patch = CollabMessage::Patch {
            sender: alice.clone(),
            seq: 7,
            patch: ScenePatch {
                ops: vec![ScenePatchOp::SetPosition {
                    id: 1,
                    position: Vec3::new(1.0, 2.0, 3.0),
                }],
            },
        };
        assert!(room.handle_message(patch, 100).unwrap().is_none());
        assert_eq!(room.current_seq(), 7);
        assert_eq!(room.pending_broadcasts(), 2);

        let first = room.pop_broadcast().unwrap();
        let second = room.pop_broadcast().unwrap();
        assert!(matches!(first, CollabMessage::Hello { .. }));
        assert!(matches!(second, CollabMessage::Patch { seq: 7, .. }));
        assert!(room.pop_broadcast().is_none());
    }
}
