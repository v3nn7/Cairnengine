//! One bounded table per local multiplayer host. The first host-assigned
//! connection ID becomes the stable player ID. Later sockets keep their own
//! unique IDs, so stale input and disconnects cannot reach a resumed player.
//!
//! Supply the host's monotonic poll time. Only move server-owned data into
//! this table. See INTEGRATION.md for the handshake and transport assumptions.

mod client;
mod ticket;

pub use client::Reconnect;
pub use ticket::ResumeTicket;

use crate::collab_server::DEFAULT_MAX_PEERS;
use crate::network_sync::ClientId;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionError {
    Full,
    InvalidConnection,
    /// Includes active, expired, revoked, foreign and invalid credentials.
    Denied,
    EntropyUnavailable,
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Full => "session capacity reached",
            Self::InvalidConnection => "invalid host connection",
            Self::Denied => "resume denied",
            Self::EntropyUnavailable => "cannot issue resume ticket",
        })
    }
}

impl std::error::Error for SessionError {}

/// Private handshake data for one player. Never broadcast this with the world.
#[derive(Clone, Debug)]
pub struct SessionGrant {
    pub client_id: ClientId,
    pub ticket: ResumeTicket,
}

/// Keep this on the new peer until it acknowledges the offer. Dropping an
/// unconfirmed offer leaves the original ticket and expiration untouched.
#[derive(Debug)]
#[must_use]
pub struct PendingResume {
    connection: ClientId,
    previous: ResumeTicket,
    grant: SessionGrant,
}

impl PendingResume {
    /// Only this part of the pending handshake goes to the client.
    pub fn grant(&self) -> &SessionGrant {
        &self.grant
    }
}

enum Binding {
    Live(ClientId),
    Offline(Instant),
}

struct Slot<S> {
    binding: Binding,
    ticket: ResumeTicket,
    state: S,
}

/// Live and reserved players share the existing host limit. A resume requires
/// no additional slot. Each room and each host lifetime get a separate table.
pub struct ReconnectSessions<S> {
    grace: Duration,
    slots: BTreeMap<ClientId, Slot<S>>,
}

impl<S> ReconnectSessions<S> {
    /// Zero grace discards the reservation immediately on disconnect.
    pub fn new(grace: Duration) -> Self {
        Self {
            grace,
            slots: BTreeMap::new(),
        }
    }

    /// Register an accepted fresh join using the socket's host-assigned ID.
    pub fn join(
        &mut self,
        connection: ClientId,
        state: S,
        now: Instant,
    ) -> Result<SessionGrant, SessionError> {
        self.expire(now);
        self.check_connection(connection)?;
        if self.slots.len() >= DEFAULT_MAX_PEERS {
            return Err(SessionError::Full);
        }
        let ticket = self.issue_ticket()?;
        self.slots.insert(
            connection,
            Slot {
                binding: Binding::Live(connection),
                ticket: ticket.clone(),
                state,
            },
        );
        Ok(SessionGrant {
            client_id: connection,
            ticket,
        })
    }

    /// Resolve only the current socket. This is the ID for players() and
    /// simulation ownership, independent of the physical connection ID.
    pub fn client_id(&self, connection: ClientId) -> Option<ClientId> {
        self.slots
            .iter()
            .find_map(|(&id, slot)| match slot.binding {
                Binding::Live(socket) if socket == connection => Some(id),
                _ => None,
            })
    }

    /// Read server-owned state by stable ID when the simulation admits a
    /// player, which may happen several ticks after the socket handshake.
    pub fn live_state(&self, client_id: ClientId) -> Option<&S> {
        let slot = self.slots.get(&client_id)?;
        matches!(slot.binding, Binding::Live(_)).then_some(&slot.state)
    }

    /// Detached state cannot be changed through a stale connection.
    pub fn state_mut(&mut self, connection: ClientId) -> Option<&mut S> {
        let id = self.client_id(connection)?;
        Some(&mut self.slots.get_mut(&id)?.state)
    }

    /// Use for transport loss only. Repeated notifications cannot extend grace.
    pub fn disconnect(&mut self, connection: ClientId, now: Instant) -> Option<ClientId> {
        let id = self.client_id(connection)?;
        if self.grace.is_zero() {
            self.slots.remove(&id);
        } else {
            self.slots.get_mut(&id)?.binding = Binding::Offline(now);
        }
        Some(id)
    }

    /// Forget a player immediately on explicit leave, kick or protocol failure.
    /// The argument is a trusted, stable player ID.
    pub fn revoke(&mut self, client_id: ClientId) -> Option<S> {
        self.slots.remove(&client_id).map(|slot| slot.state)
    }

    /// Call on idle polls as well. The upper bound is exclusive. Comparing
    /// elapsed durations avoids overflowing Instant for large grace periods.
    pub fn expire(&mut self, now: Instant) -> usize {
        let before = self.slots.len();
        self.slots.retain(|_, slot| match slot.binding {
            Binding::Live(_) => true,
            Binding::Offline(lost) => now
                .checked_duration_since(lost)
                .is_some_and(|elapsed| elapsed < self.grace),
        });
        before - self.slots.len()
    }

    /// Validate an opaque ticket without trusting a client-supplied player ID.
    /// The host sends the replacement ticket before retiring the original.
    pub fn prepare_resume(
        &mut self,
        connection: ClientId,
        ticket: &ResumeTicket,
        now: Instant,
    ) -> Result<PendingResume, SessionError> {
        self.expire(now);
        self.check_connection(connection)?;
        let (&id, _) = self
            .slots
            .iter()
            .find(|(_, slot)| {
                matches!(slot.binding, Binding::Offline(_)) && slot.ticket.matches(ticket)
            })
            .ok_or(SessionError::Denied)?;
        Ok(PendingResume {
            connection,
            previous: ticket.clone(),
            grant: SessionGrant {
                client_id: id,
                ticket: self.issue_ticket()?,
            },
        })
    }

    /// Consume one offer on its original socket. Check the deadline, old
    /// credential and new receipt again in the same exclusive operation.
    /// Even if several peers hold offers, at most one can claim this slot.
    pub fn confirm_resume(
        &mut self,
        connection: ClientId,
        pending: PendingResume,
        receipt: &ResumeTicket,
        now: Instant,
    ) -> Result<ClientId, SessionError> {
        self.expire(now);
        if pending.connection != connection || !pending.grant.ticket.matches(receipt) {
            return Err(SessionError::Denied);
        }
        self.check_connection(connection)?;
        let id = pending.grant.client_id;
        let slot = self.slots.get_mut(&id).ok_or(SessionError::Denied)?;
        if !matches!(slot.binding, Binding::Offline(_)) || !slot.ticket.matches(&pending.previous) {
            return Err(SessionError::Denied);
        }
        slot.ticket = pending.grant.ticket;
        slot.binding = Binding::Live(connection);
        Ok(id)
    }

    fn check_connection(&self, connection: ClientId) -> Result<(), SessionError> {
        if connection == 0
            || self.slots.contains_key(&connection)
            || self.client_id(connection).is_some()
        {
            return Err(SessionError::InvalidConnection);
        }
        Ok(())
    }

    fn issue_ticket(&self) -> Result<ResumeTicket, SessionError> {
        let ticket = ResumeTicket::issue()?;
        if self.slots.values().any(|slot| slot.ticket.matches(&ticket)) {
            return Err(SessionError::EntropyUnavailable);
        }
        Ok(ticket)
    }
}
