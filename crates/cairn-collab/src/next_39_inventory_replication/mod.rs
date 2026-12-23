//! Peer-scoped, authoritative inventory transfers and container replication.
//!
//! A host owns the canonical inventories. Only the joined peer's identity and a
//! transfer intent cross the request boundary. Use the gameplay registry and
//! `Inventory::transfer_slot_to_exact` as the host-side operation. See README.md
//! for integration with the existing ordered multiplayer channel.

mod authority;
mod replication;
#[cfg(test)]
mod tests;

pub use authority::InventoryHost;
pub use replication::{
    CommandError, ContainerState, InventoryReplica, InventoryUpdate, ReplicaError, UpdateBase,
};

use crate::network_sync::NetworkEntityId;
use serde::{Deserialize, Serialize};

pub type ContainerId = NetworkEntityId;

/// Reserve space for references, removals and the envelope in a 1 MiB frame.
pub const MAX_VISIBLE: usize = 32;
pub const MAX_INVENTORY_BYTES: usize = 30 * 1024;
/// Older commands remain blocked by the high-water mark after eviction.
pub const RECEIPT_WINDOW: usize = 32;

/// Minted at join. The epoch changes across host lifetimes, the join across
/// connections. Neither field grants permission or selects the acting player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionId {
    epoch: u64,
    join: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransactionId {
    pub session: SessionId,
    /// Starts at one for each join. A retry must reuse the entire command.
    pub sequence: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContainerRef {
    pub id: ContainerId,
    pub revision: u64,
}

/// No player, item definition, metadata or replacement inventory in a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransferCommand {
    pub transaction: TransactionId,
    pub source: ContainerRef,
    pub destination: ContainerRef,
    pub source_slot: u32,
    pub quantity: u32,
}

/// All grants allow viewing the container. Absence of a grant hides it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Access {
    View,
    Withdraw,
    Deposit,
    Both,
}

/// Final decisions, including denials, consume one sequence number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Denial {
    InvalidRequest,
    AccessDenied,
    StaleRevision,
    InventoryRejected,
    TooLarge,
    RevisionExhausted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub transaction: TransactionId,
    /// On success both containers carry the same new revision.
    pub outcome: Result<u64, Denial>,
}

/// Only fresh successes may trigger gameplay effects. Send the same receipt
/// to the requester for a cached retry without republishing any transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Execution {
    pub receipt: Receipt,
    pub replayed: bool,
}

impl Execution {
    pub fn committed(&self) -> bool {
        !self.replayed && self.receipt.outcome.is_ok()
    }
}

/// Protocol errors never advance the sequence or invoke gameplay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolError {
    UnknownPeer,
    WrongSession,
    InvalidSequence,
    SequenceGap,
    IdConflict,
    Expired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostError {
    InvalidPeer,
    AlreadyJoined,
    PeerLimit,
    UnknownPeer,
    UnknownContainer,
    VisibilityLimit,
    TooLarge,
    RevisionExhausted,
}
