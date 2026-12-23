use super::{ClientId, ResumeTicket, SessionError, SessionGrant};
use std::time::{Duration, Instant};

#[derive(PartialEq)]
enum Phase {
    Ready,
    WaitingForOffer,
    WaitingForWelcome,
}

/// Poll-driven recovery for one trusted host and room. No sockets, worker
/// threads or sleeps. Only one attempt may be in flight. On any error drop
/// this recovery and its connection. A fresh join is an explicit user action.
pub struct Reconnect {
    current: SessionGrant,
    previous: Option<ResumeTicket>,
    phase: Phase,
    lost: Instant,
    grace: Duration,
    next_attempt: Duration,
    delay: Duration,
}

impl Reconnect {
    /// Begin with the last private grant, retained outside the failed socket.
    pub fn new(last: SessionGrant, grace: Duration, lost: Instant) -> Self {
        Self {
            current: last,
            previous: None,
            phase: Phase::Ready,
            lost,
            grace,
            next_attempt: Duration::ZERO,
            delay: Duration::from_millis(100),
        }
    }

    /// The first attempt is immediate. Only present the returned ticket to
    /// the original trusted host. A pending attempt still observes the cutoff.
    pub fn poll(&mut self, now: Instant) -> Result<Option<&ResumeTicket>, SessionError> {
        let elapsed = self.elapsed(now)?;
        if self.phase != Phase::Ready || elapsed < self.next_attempt {
            return Ok(None);
        }
        self.phase = Phase::WaitingForOffer;
        Ok(Some(&self.current.ticket))
    }

    /// Echo the replacement ticket on this socket. Retain both possibilities
    /// until the host confirms that it committed the exchange.
    pub fn acknowledge(
        &mut self,
        offer: SessionGrant,
        now: Instant,
    ) -> Result<&ResumeTicket, SessionError> {
        self.elapsed(now)?;
        if self.phase != Phase::WaitingForOffer
            || offer.client_id != self.current.client_id
            || offer.client_id == 0
            || offer.ticket.matches(&self.current.ticket)
        {
            return Err(SessionError::Denied);
        }
        self.previous = Some(std::mem::replace(&mut self.current.ticket, offer.ticket));
        self.phase = Phase::WaitingForWelcome;
        Ok(&self.current.ticket)
    }

    /// After a dropped transport, try the replacement first if an ACK might
    /// have reached the host. Alternate on a silent close before an offer.
    pub fn disconnected(&mut self, now: Instant) -> Result<(), SessionError> {
        if self.phase == Phase::Ready {
            return Err(SessionError::Denied);
        }
        if self.phase == Phase::WaitingForOffer
            && let Some(old) = &mut self.previous
        {
            std::mem::swap(old, &mut self.current.ticket);
        }
        self.schedule(now)
    }

    /// An explicit denial permanently discards that ticket. The only fallback
    /// is the known alternative from an interrupted ticket rotation.
    pub fn rejected(&mut self, now: Instant) -> Result<(), SessionError> {
        if self.phase != Phase::WaitingForOffer {
            return Err(SessionError::Denied);
        }
        self.current.ticket = self.previous.take().ok_or(SessionError::Denied)?;
        self.schedule(now)
    }

    /// Accept only a final welcome for the original player on this attempt.
    pub fn finish(self, client_id: ClientId, now: Instant) -> Result<SessionGrant, SessionError> {
        self.elapsed(now)?;
        if self.phase != Phase::WaitingForWelcome || client_id != self.current.client_id {
            return Err(SessionError::Denied);
        }
        Ok(self.current)
    }

    fn elapsed(&self, now: Instant) -> Result<Duration, SessionError> {
        now.checked_duration_since(self.lost)
            .filter(|elapsed| *elapsed < self.grace)
            .ok_or(SessionError::Denied)
    }

    fn schedule(&mut self, now: Instant) -> Result<(), SessionError> {
        self.next_attempt = self.elapsed(now)?.saturating_add(self.delay);
        self.delay = (self.delay * 2).min(Duration::from_secs(2));
        self.phase = Phase::Ready;
        Ok(())
    }
}
