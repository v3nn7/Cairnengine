//! Resumable local play for an editor/game that owns both the host and client.
//! Gameplay frames use the real TCP transport; access and ticket rotation pass
//! through private Rust handles. Standalone TCP sessions do not support resume.
use super::*;
use crate::network_sync::EntityState;
use crate::next_36_reconnect_session::{Reconnect, ReconnectSessions, SessionGrant};
use crate::next_37_headless_runtime::{HeadlessRuntime, Tick, TickBudget, TickReport};
use std::sync::Arc;

pub struct EmbeddedPeer {
    owner: Arc<()>,
    transport_id: ClientId,
    session: SessionGrant,
    client: MultiplayerClient,
}
impl EmbeddedPeer {
    pub fn client(&self) -> &MultiplayerClient {
        &self.client
    }
    pub fn client_mut(&mut self) -> &mut MultiplayerClient {
        &mut self.client
    }
    pub fn player_id(&self) -> ClientId {
        self.session.client_id
    }
}
/// An opaque same-process handle. Not serializable and not transferable to another room.
pub struct ParkedPlayer {
    owner: Arc<()>,
    session: SessionGrant,
    lost: Instant,
}
pub struct EmbeddedRoom {
    owner: Arc<()>,
    grace: Duration,
    host: HeadlessRuntime,
    slots: ReconnectSessions<EntityState>,
    live: std::collections::BTreeSet<ClientId>,
    losses: BTreeMap<ClientId, (ClientId, Instant)>,
}
impl EmbeddedRoom {
    pub fn new(name: impl Into<String>, grace: Duration, budget: TickBudget) -> io::Result<Self> {
        let mut host = MultiplayerHost::bind(SocketAddr::from(([127, 0, 0, 1], 0)), name)?;
        // Only wire_pair can admit a client. Never process arbitrary incoming joins.
        host.embedded_only = true;
        Ok(Self {
            owner: Arc::new(()),
            grace,
            host: HeadlessRuntime::new(host, budget)?,
            slots: ReconnectSessions::new(grace),
            live: Default::default(),
            losses: Default::default(),
        })
    }
    /// Return the host-owned, full-precision state committed on the last successful tick.
    pub fn snapshot(&self) -> &WorldSnapshot {
        self.host.host().snapshot()
    }
    pub fn advance(
        &mut self,
        dt: Duration,
        mut game: impl FnMut(Tick<'_>) -> io::Result<()>,
    ) -> io::Result<TickReport> {
        let now = Instant::now();
        self.slots.expire(now);
        self.losses
            .retain(|_, (_, lost)| now.saturating_duration_since(*lost) < self.grace);
        let slots = &self.slots;
        let report = self.host.advance(dt, |tick| {
            for id in tick.joined {
                if let Some(old) = slots.live_state(*id) {
                    tick.entities.insert(*id, *old);
                }
            }
            game(tick)
        })?;
        self.live.retain(|socket| {
            if self.host.host().peers.contains_key(socket) {
                true
            } else {
                if let Some(id) = self.slots.disconnect(*socket, now) {
                    self.losses.insert(*socket, (id, now));
                }
                false
            }
        });
        for (&socket, peer) in &self.host.host().peers {
            if let (Some(saved), Some(state)) = (
                self.slots.state_mut(socket),
                self.host.host().snapshot().entities.get(&peer.player_id),
            ) {
                *saved = *state;
            }
        }
        Ok(report)
    }
    // The listener is held alive throughout; match the client endpoint while both
    // handles are live. Unrelated loopback clients never enter the game.
    fn wire_pair(&self) -> io::Result<(TcpStream, MultiplayerClient)> {
        let host = self.host.host();
        let client = TcpStream::connect_timeout(&host.local_addr()?, HANDSHAKE_TIMEOUT)?;
        let ours = client.local_addr()?;
        let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
        while Instant::now() < deadline {
            match host.listener.accept() {
                Ok((server, addr)) if addr == ours => {
                    return Ok((
                        server,
                        MultiplayerClient::from_stream(client, host.session.clone(), VERSION)?,
                    ));
                }
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::yield_now(),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Err(ErrorKind::TimedOut.into())
    }
    pub fn join(&mut self) -> io::Result<EmbeddedPeer> {
        let (stream, client) = self.wire_pair()?;
        let id = self.host.host_mut().install_peer(stream, true, None)?;
        match self.slots.join(id, EntityState::default(), Instant::now()) {
            Ok(session) => {
                self.live.insert(id);
                Ok(EmbeddedPeer {
                    owner: self.owner.clone(),
                    transport_id: id,
                    session,
                    client,
                })
            }
            Err(e) => {
                self.host.host_mut().peers.remove(&id);
                Err(io::Error::other(e))
            }
        }
    }
    /// Also use after a local transport error. Stale input cannot reach the new socket.
    pub fn park(&mut self, peer: EmbeddedPeer) -> io::Result<ParkedPlayer> {
        if !Arc::ptr_eq(&self.owner, &peer.owner) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let now = Instant::now();
        let stable = peer.session.client_id;
        if let Some(last) = self.snapshot().entities.get(&stable).copied() {
            if let Some(saved) = self.slots.state_mut(peer.transport_id) {
                *saved = last;
            }
        }
        let lost = if self.slots.disconnect(peer.transport_id, now) == Some(stable) {
            now
        } else if let Some((id, loss)) = self
            .losses
            .remove(&peer.transport_id)
            .filter(|(id, _)| *id == stable)
        {
            let _ = id;
            loss
        } else {
            return Err(ErrorKind::NotConnected.into());
        };
        self.host.host_mut().peers.remove(&peer.transport_id);
        self.live.remove(&peer.transport_id);
        Ok(ParkedPlayer {
            owner: peer.owner,
            session: peer.session,
            lost,
        })
    }
    /// Rotate and confirm the grant privately before permitting gameplay. The
    /// client performs a fresh wire handshake and receives a full baseline.
    pub fn resume(&mut self, parked: ParkedPlayer) -> io::Result<EmbeddedPeer> {
        if !Arc::ptr_eq(&self.owner, &parked.owner) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let now = Instant::now();
        let mut client_handshake = Reconnect::new(parked.session, self.grace, parked.lost);
        let presented = client_handshake
            .poll(now)
            .map_err(io::Error::other)?
            .ok_or(ErrorKind::TimedOut)?
            .clone();
        let (stream, client) = self.wire_pair()?;
        let id = self.host.host_mut().install_peer(stream, true, None)?;
        let result = (|| -> io::Result<_> {
            let now = Instant::now();
            let offer = self
                .slots
                .prepare_resume(id, &presented, now)
                .map_err(io::Error::other)?;
            let ack = client_handshake
                .acknowledge(offer.grant().clone(), now)
                .map_err(io::Error::other)?;
            let stable = self
                .slots
                .confirm_resume(id, offer, ack, now)
                .map_err(io::Error::other)?;
            let grant = client_handshake
                .finish(stable, now)
                .map_err(io::Error::other)?;
            Ok((stable, grant))
        })();
        match result {
            Ok((stable, session)) => {
                self.live.insert(id);
                self.host.host_mut().peers.get_mut(&id).unwrap().player_id = stable;
                Ok(EmbeddedPeer {
                    owner: self.owner.clone(),
                    transport_id: id,
                    session,
                    client,
                })
            }
            Err(e) => {
                self.host.host_mut().peers.remove(&id);
                Err(e)
            }
        }
    }
    pub fn leave(&mut self, peer: EmbeddedPeer) -> io::Result<()> {
        if !Arc::ptr_eq(&self.owner, &peer.owner) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        self.host.host_mut().peers.remove(&peer.transport_id);
        self.live.remove(&peer.transport_id);
        self.losses.remove(&peer.transport_id);
        self.slots.revoke(peer.session.client_id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lost_local_socket_recovers_previous_actor_with_new_input_sequence() -> io::Result<()> {
        let mut room = EmbeddedRoom::new("private", Duration::from_secs(5), TickBudget::default())?;
        let mut p = room.join()?;
        let id = p.player_id();
        let oldwire = p.transport_id;
        for _ in 0..2 {
            room.advance(Duration::from_millis(17), |t| {
                t.entities.get_mut(&id).unwrap().position = [3., 4., 5.];
                Ok(())
            })?;
            p.client_mut().poll()?;
        }
        assert_eq!(p.client().client_id(), Some(id));
        assert_eq!(p.client_mut().send_input(Vec3::Y)?, 1);
        let parked = room.park(p)?;
        room.advance(Duration::from_millis(17), |_| Ok(()))?;
        assert!(room.snapshot().entities.is_empty());
        let mut p = room.resume(parked)?;
        assert_ne!(p.transport_id, oldwire);
        for _ in 0..2 {
            room.advance(Duration::from_millis(17), |t| {
                assert_eq!(t.players[&id], PlayerInput::default());
                assert_eq!(t.entities[&id].position, [3., 4., 5.]);
                Ok(())
            })?;
            p.client_mut().poll()?;
        }
        assert_eq!(p.client().client_id(), Some(id));
        assert_eq!(p.client_mut().send_input(Vec3::X)?, 1);
        room.leave(p)?;
        Ok(())
    }
    #[test]
    fn private_handle_rejected_by_another_room() {
        let mut a = EmbeddedRoom::new("same", Duration::from_secs(5), Default::default()).unwrap();
        let mut b = EmbeddedRoom::new("same", Duration::from_secs(5), Default::default()).unwrap();
        let player = a.join().unwrap();
        let parked = a.park(player).unwrap();
        assert_eq!(
            b.resume(parked).err().unwrap().kind(),
            ErrorKind::PermissionDenied
        );
    }
}
