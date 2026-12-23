use super::{
    Access, ContainerId, ContainerRef, HostError, InventoryHost, MAX_VISIBLE, Receipt, SessionId,
    TransactionId, TransferCommand,
};
use crate::network_sync::ClientId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContainerState<I> {
    pub reference: ContainerRef,
    pub access: Access,
    /// The entire gameplay inventory, including empty slots, weight and metadata.
    pub inventory: I,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpdateBase {
    Full,
    Delta(u64),
}

/// One ordered, per-peer frame. A transfer affecting two visible containers
/// puts both replacements in a single atomic update.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InventoryUpdate<I> {
    pub session: SessionId,
    pub base: UpdateBase,
    pub revision: u64,
    pub changed: Vec<ContainerState<I>>,
    pub removed: Vec<ContainerId>,
}

pub(super) struct SentView {
    revision: u64,
    visible: BTreeMap<ContainerId, (u64, Access)>,
}

impl<I> InventoryHost<I> {
    /// Force the next publication to be a full, permission-filtered baseline.
    pub fn resync(&mut self, client: ClientId) -> Result<(), HostError> {
        self.peers
            .get_mut(&client)
            .ok_or(HostError::UnknownPeer)?
            .sent = None;
        Ok(())
    }

    /// Enqueue a frame on the ordered channel. Advance the base only when the
    /// channel takes ownership. On WouldBlock the next poll can coalesce changes.
    pub fn replicate(
        &mut self,
        client: ClientId,
        enqueue: impl FnOnce(&InventoryUpdate<&I>) -> io::Result<()>,
    ) -> io::Result<bool> {
        let peer = self
            .peers
            .get_mut(&client)
            .ok_or(io::ErrorKind::NotConnected)?;
        let previous = peer.sent.as_ref();
        if previous.is_some_and(|view| view.revision == self.revision) {
            return Ok(false);
        }
        let mut visible = BTreeMap::new();
        let mut changed = Vec::new();
        for (&id, &access) in &peer.grants {
            let entry = &self.containers[&id];
            let version = (entry.reference.revision, access);
            visible.insert(id, version);
            if previous.and_then(|view| view.visible.get(&id)) != Some(&version) {
                changed.push(ContainerState {
                    reference: entry.reference,
                    access,
                    inventory: &entry.inventory,
                });
            }
        }
        let mut removed = Vec::new();
        let base = if let Some(view) = previous {
            removed.extend(
                view.visible
                    .keys()
                    .copied()
                    .filter(|id| !visible.contains_key(id)),
            );
            if removed.is_empty() && changed.is_empty() {
                return Ok(false);
            }
            UpdateBase::Delta(view.revision)
        } else {
            UpdateBase::Full
        };
        enqueue(&InventoryUpdate {
            session: peer.session,
            base,
            revision: self.revision,
            changed,
            removed,
        })?;
        peer.sent = Some(SentView {
            revision: self.revision,
            visible,
        });
        Ok(true)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplicaError {
    WrongSession,
    Stale,
    NeedBaseline,
    InvalidUpdate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandError {
    AwaitingReceipt,
    UnknownContainer,
    InvalidRequest,
    SequenceExhausted,
}

/// Create a new empty replica for the session from each welcome.
pub struct InventoryReplica<I> {
    session: SessionId,
    revision: Option<u64>,
    visible: BTreeMap<ContainerId, ContainerState<I>>,
    last_sequence: u64,
    pending: Option<TransferCommand>,
}

impl<I> InventoryReplica<I> {
    pub fn new(session: SessionId) -> Self {
        Self {
            session,
            revision: None,
            visible: BTreeMap::new(),
            last_sequence: 0,
            pending: None,
        }
    }

    /// Prepare one intent from the displayed versions. A blocked send or a
    /// timeout must retry the same pending command, even after a newer frame.
    pub fn prepare_transfer(
        &mut self,
        source: ContainerId,
        destination: ContainerId,
        source_slot: u32,
        quantity: u32,
    ) -> Result<TransferCommand, CommandError> {
        if self.pending.is_some() {
            return Err(CommandError::AwaitingReceipt);
        }
        if source == destination || quantity == 0 {
            return Err(CommandError::InvalidRequest);
        }
        let reference = |id| {
            self.get(id)
                .map(|state| state.reference)
                .ok_or(CommandError::UnknownContainer)
        };
        let command = TransferCommand {
            transaction: TransactionId {
                session: self.session,
                sequence: self
                    .last_sequence
                    .checked_add(1)
                    .ok_or(CommandError::SequenceExhausted)?,
            },
            source: reference(source)?,
            destination: reference(destination)?,
            source_slot,
            quantity,
        };
        self.pending = Some(command);
        Ok(command)
    }

    pub fn pending(&self) -> Option<TransferCommand> {
        self.pending
    }

    /// A final denial consumes its sequence, too. Only replication changes
    /// client inventories. Ignore stale or unrelated receipts.
    pub fn acknowledge(&mut self, receipt: Receipt) -> bool {
        if self.pending.map(|cmd| cmd.transaction) != Some(receipt.transaction) {
            return false;
        }
        self.last_sequence = receipt.transaction.sequence;
        self.pending = None;
        true
    }

    pub fn get(&self, id: ContainerId) -> Option<&ContainerState<I>> {
        self.visible.get(&id)
    }

    pub fn containers(&self) -> impl Iterator<Item = &ContainerState<I>> {
        self.visible.values()
    }

    pub fn revision(&self) -> Option<u64> {
        self.revision
    }
}

impl<I: PartialEq> InventoryReplica<I> {
    /// Apply a complete server frame after bounded decoding. Validate all new
    /// gameplay values against local rules before mutating even one slot.
    pub fn apply(
        &mut self,
        update: InventoryUpdate<I>,
        validate: impl Fn(&I) -> bool,
    ) -> Result<(), ReplicaError> {
        use ReplicaError::*;
        if update.session != self.session {
            return Err(WrongSession);
        }
        if self.revision.is_some_and(|r| update.revision <= r) {
            return Err(Stale);
        }
        if update.revision == 0
            || update.changed.len() > MAX_VISIBLE
            || update.removed.len() > MAX_VISIBLE
            || !update
                .changed
                .windows(2)
                .all(|p| p[0].reference.id < p[1].reference.id)
            || !update.removed.windows(2).all(|p| p[0] < p[1])
        {
            return Err(InvalidUpdate);
        }

        let mut count = match update.base {
            UpdateBase::Full if !update.removed.is_empty() => return Err(InvalidUpdate),
            UpdateBase::Full => 0,
            UpdateBase::Delta(base) if Some(base) != self.revision => return Err(NeedBaseline),
            UpdateBase::Delta(_) => {
                if update
                    .removed
                    .iter()
                    .any(|id| !self.visible.contains_key(id))
                    || (update.removed.is_empty() && update.changed.is_empty())
                {
                    return Err(InvalidUpdate);
                }
                self.visible.len() - update.removed.len()
            }
        };
        for state in &update.changed {
            let ContainerRef { id, revision } = state.reference;
            if revision == 0
                || revision > update.revision
                || update.removed.binary_search(&id).is_ok()
                || !validate(&state.inventory)
            {
                return Err(InvalidUpdate);
            }
            let previous = self.get(id);
            if let Some(old) = previous {
                // A grant change can resend an unchanged container. Reusing
                // that revision with different inventory data is invalid.
                if revision < old.reference.revision
                    || (revision == old.reference.revision && state.inventory != old.inventory)
                    || (revision > old.reference.revision
                        && self.revision.is_some_and(|r| revision <= r))
                {
                    return Err(InvalidUpdate);
                }
            }
            if update.base == UpdateBase::Full || previous.is_none() {
                count += 1;
            }
        }
        if count > MAX_VISIBLE {
            return Err(InvalidUpdate);
        }

        if update.base == UpdateBase::Full {
            self.visible.clear();
        }
        for id in update.removed {
            self.visible.remove(&id);
        }
        for state in update.changed {
            self.visible.insert(state.reference.id, state);
        }
        self.revision = Some(update.revision);
        Ok(())
    }
}
