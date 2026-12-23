use super::replication::SentView;
use super::{
    Access, ContainerId, ContainerRef, Denial, Execution, HostError, MAX_INVENTORY_BYTES,
    MAX_VISIBLE, ProtocolError, RECEIPT_WINDOW, Receipt, SessionId, TransferCommand,
};
use crate::collab_server::DEFAULT_MAX_PEERS;
use crate::network_sync::ClientId;
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};
use std::num::NonZeroU64;

pub(super) struct Entry<I> {
    pub reference: ContainerRef,
    pub inventory: I,
}

pub(super) struct Peer {
    pub session: SessionId,
    pub grants: BTreeMap<ContainerId, Access>,
    pub sent: Option<SentView>,
    last: u64,
    receipts: VecDeque<(TransferCommand, Receipt)>,
}

impl Peer {
    fn lookup(&self, command: &TransferCommand) -> Result<Option<Receipt>, ProtocolError> {
        let tx = command.transaction;
        if tx.session != self.session {
            return Err(ProtocolError::WrongSession);
        }
        if tx.sequence == 0 {
            return Err(ProtocolError::InvalidSequence);
        }
        if tx.sequence > self.last {
            // Strictly ordered TCP. No jump, wraparound or client-selected reset.
            return if self.last.checked_add(1) == Some(tx.sequence) {
                Ok(None)
            } else {
                Err(ProtocolError::SequenceGap)
            };
        }
        match self
            .receipts
            .iter()
            .rev()
            .find(|(old, _)| old.transaction == tx)
        {
            Some((old, receipt)) if old == command => Ok(Some(*receipt)),
            Some(_) => Err(ProtocolError::IdConflict),
            None => Err(ProtocolError::Expired),
        }
    }

    fn record(&mut self, command: TransferCommand, receipt: Receipt) {
        self.last = command.transaction.sequence;
        if self.receipts.len() == RECEIPT_WINDOW {
            self.receipts.pop_front();
        }
        self.receipts.push_back((command, receipt));
    }
}

/// One per multiplayer host. Keep inventories private and serialize mutations
/// through this object on the simulation thread. The epoch must be fresh for
/// every new host, including after loading a save.
pub struct InventoryHost<I> {
    epoch: NonZeroU64,
    pub(super) revision: u64,
    pub(super) containers: BTreeMap<ContainerId, Entry<I>>,
    pub(super) peers: BTreeMap<ClientId, Peer>,
}

impl<I> InventoryHost<I> {
    pub fn new(epoch: NonZeroU64) -> Self {
        Self {
            epoch,
            revision: 0,
            containers: BTreeMap::new(),
            peers: BTreeMap::new(),
        }
    }

    fn advance(&mut self) -> Result<u64, HostError> {
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or(HostError::RevisionExhausted)?;
        Ok(self.revision)
    }

    /// Call once on a successful server-side handshake and return the session
    /// in the welcome. A second join cannot reset a connected peer's guard.
    pub fn join(&mut self, client: ClientId) -> Result<SessionId, HostError> {
        if client == 0 {
            return Err(HostError::InvalidPeer);
        }
        if self.peers.contains_key(&client) {
            return Err(HostError::AlreadyJoined);
        }
        if self.peers.len() >= DEFAULT_MAX_PEERS {
            return Err(HostError::PeerLimit);
        }
        let session = SessionId {
            epoch: self.epoch.get(),
            join: self.advance()?,
        };
        self.peers.insert(
            client,
            Peer {
                session,
                grants: BTreeMap::new(),
                sent: None,
                last: 0,
                receipts: VecDeque::new(),
            },
        );
        Ok(session)
    }

    pub fn disconnect(&mut self, client: ClientId) -> bool {
        self.peers.remove(&client).is_some()
    }

    /// Read-only host access. External mutations should use `put` to invalidate
    /// commands targeting an earlier version.
    pub fn get(&self, id: ContainerId) -> Option<(ContainerRef, &I)> {
        self.containers
            .get(&id)
            .map(|entry| (entry.reference, &entry.inventory))
    }

    /// A new incarnation of the same ID must acquire new grants.
    pub fn remove(&mut self, id: ContainerId) -> Result<I, HostError> {
        if !self.containers.contains_key(&id) {
            return Err(HostError::UnknownContainer);
        }
        self.advance()?;
        for peer in self.peers.values_mut() {
            peer.grants.remove(&id);
        }
        Ok(self
            .containers
            .remove(&id)
            .expect("checked above")
            .inventory)
    }

    /// Apply the server's current ownership, reach and interaction policy.
    /// Revoke with None before processing requests when interaction ends.
    pub fn set_access(
        &mut self,
        client: ClientId,
        id: ContainerId,
        access: Option<Access>,
    ) -> Result<(), HostError> {
        let peer = self.peers.get(&client).ok_or(HostError::UnknownPeer)?;
        if !self.containers.contains_key(&id) {
            return Err(HostError::UnknownContainer);
        }
        let old = peer.grants.get(&id).copied();
        if old == access {
            return Ok(());
        }
        if access.is_some() && old.is_none() && peer.grants.len() >= MAX_VISIBLE {
            return Err(HostError::VisibilityLimit);
        }
        self.advance()?;
        let grants = &mut self.peers.get_mut(&client).expect("checked above").grants;
        match access {
            Some(grant) => grants.insert(id, grant),
            None => grants.remove(&id),
        };
        Ok(())
    }
}

fn fits(value: &impl Serialize) -> bool {
    serde_json::to_vec(value).is_ok_and(|bytes| bytes.len() <= MAX_INVENTORY_BYTES)
}

impl<I: Serialize> InventoryHost<I> {
    /// Insert or replace a validated gameplay inventory, preserving any grants.
    /// The shared revision counter also prevents stale references after ID reuse.
    pub fn put(&mut self, id: ContainerId, inventory: I) -> Result<ContainerRef, HostError> {
        if !fits(&inventory) {
            return Err(HostError::TooLarge);
        }
        let reference = ContainerRef {
            id,
            revision: self.advance()?,
        };
        self.containers.insert(
            id,
            Entry {
                reference,
                inventory,
            },
        );
        Ok(reference)
    }
}

impl<I: Clone + Serialize> InventoryHost<I> {
    /// Supply `&registry, Inventory::transfer_slot_to_exact` from the runtime.
    /// The function must move exactly the requested amount on success, with no
    /// external effects. Both copies must be independent (as for Inventory).
    pub fn execute<R, T, E>(
        &mut self,
        client: ClientId,
        command: TransferCommand,
        registry: &R,
        transfer_exact: impl FnOnce(&mut I, &R, &mut I, usize, u32) -> Result<T, E>,
    ) -> Result<Execution, ProtocolError> {
        let peer = self
            .peers
            .get_mut(&client)
            .ok_or(ProtocolError::UnknownPeer)?;
        if let Some(receipt) = peer.lookup(&command)? {
            return Ok(Execution {
                receipt,
                replayed: true,
            });
        }
        let source = command.source.id;
        let destination = command.destination.id;
        let outcome = (|| {
            if source == destination || command.quantity == 0 {
                return Err(Denial::InvalidRequest);
            }
            // Check both grants before revealing whether either container exists.
            if !matches!(
                peer.grants.get(&source),
                Some(Access::Withdraw | Access::Both)
            ) || !matches!(
                peer.grants.get(&destination),
                Some(Access::Deposit | Access::Both)
            ) {
                return Err(Denial::AccessDenied);
            }
            let from = self.containers.get(&source).ok_or(Denial::AccessDenied)?;
            let to = self
                .containers
                .get(&destination)
                .ok_or(Denial::AccessDenied)?;
            if from.reference != command.source || to.reference != command.destination {
                return Err(Denial::StaleRevision);
            }
            let revision = self
                .revision
                .checked_add(1)
                .ok_or(Denial::RevisionExhausted)?;
            let (mut left, mut right) = (from.inventory.clone(), to.inventory.clone());
            transfer_exact(
                &mut left,
                registry,
                &mut right,
                command.source_slot as usize,
                command.quantity,
            )
            .map_err(|_| Denial::InventoryRejected)?;
            // A transfer can duplicate metadata on a split. Ensure a baseline
            // can still encode both resulting inventories before committing.
            if !fits(&left) || !fits(&right) {
                return Err(Denial::TooLarge);
            }
            for (id, inventory) in [(source, left), (destination, right)] {
                let reference = ContainerRef { id, revision };
                self.containers.insert(
                    id,
                    Entry {
                        reference,
                        inventory,
                    },
                );
            }
            self.revision = revision;
            Ok(revision)
        })();
        let receipt = Receipt {
            transaction: command.transaction,
            outcome,
        };
        peer.record(command, receipt);
        Ok(Execution {
            receipt,
            replayed: false,
        })
    }
}
