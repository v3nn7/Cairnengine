//! Authoritative multiplayer over TCP for trusted local sessions.
//!
//! Call [`MultiplayerHost::poll`] and [`MultiplayerClient::poll`] regularly.
//! The game samples the latest input per player once per simulation step,
//! decides movement and ownership, then calls [`MultiplayerHost::publish`].
//! Clients cannot send entity IDs or snapshots. TCP preserves frame order.
//! After a connection or protocol error drop the client and reconnect for a
//! new identity and a full baseline. The session name is not authentication.
//!
//! Run `cargo run -p cairn-collab -j 1 --example multiplayer_loopback` for a
//! complete, headless two-client session on an ephemeral loopback port.

pub mod embedded;
mod replication;
#[cfg(test)]
mod tests;
mod transport;

use crate::collab_server::DEFAULT_MAX_PEERS;
use crate::network_sync::{ClientId, WorldSnapshot};
use glam::Vec3;
use replication::{Published, reconstruct};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{self, ErrorKind};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::{Duration, Instant};
use transport::{CLIENT_LIMIT, Channel, SERVER_LIMIT, encode};

const VERSION: u32 = 1;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const MESSAGES_PER_POLL: usize = 32;

/// Optional v2 extensions use private, bounded per-socket messages. V1 never receives them.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum SessionAction {
    InventoryTransfer(crate::next_39_inventory_replication::TransferCommand),
    InventoryResync,
    ChunkResync(crate::next_34_chunk_replication::ResyncRequest),
    VoxelEdit {
        cell: [i32; 3],
        material: u16,
    },
    ChunkInstalled {
        key: crate::next_34_chunk_replication::ChunkKey,
        revision: u64,
    },
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SessionNotice {
    InventoryJoin(crate::next_39_inventory_replication::SessionId),
    InventoryReceipt(crate::next_39_inventory_replication::Receipt),
    Inventory(crate::next_39_inventory_replication::InventoryUpdate<serde_json::Value>),
    /// JSON payload is size checked before decoding its voxel changes.
    Chunk(String),
}
impl SessionNotice {
    pub fn chunk(packet: &crate::next_34_chunk_replication::ChunkUpdate) -> io::Result<Self> {
        let bytes = serde_json::to_string(packet)?;
        if bytes.len() > crate::next_34_chunk_replication::UPDATE_LIMIT {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(Self::Chunk(bytes))
    }
    pub fn decode_chunk(&self) -> io::Result<crate::next_34_chunk_replication::ChunkUpdate> {
        match self {
            Self::Chunk(raw) if raw.len() <= crate::next_34_chunk_replication::UPDATE_LIMIT => {
                Ok(serde_json::from_str(raw)?)
            }
            _ => Err(ErrorKind::InvalidData.into()),
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NoticeFrame {
    notice: SessionNotice,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Request {
    Join { version: u32, session: String },
    Input(PlayerInput),
    Action(SessionAction),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Welcome {
    version: u32,
    client_id: ClientId,
}

/// Latest accepted movement intent. Sequence zero means no input yet.
/// Send a zero direction to stop. Speed and time step belong to the host.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PlayerInput {
    pub seq: u64,
    pub direction: Vec3,
}

impl PlayerInput {
    fn accept(&mut self, next: Self) -> io::Result<()> {
        if !valid_direction(next.direction) {
            return Err(ErrorKind::InvalidData.into());
        }
        if next.seq > self.seq {
            *self = next;
        }
        Ok(())
    }
}

fn valid_direction(direction: Vec3) -> bool {
    // Permit the rounding error of a normalized f32 vector.
    direction.is_finite() && direction.length_squared() <= 1.0 + 4.0 * f32::EPSILON
}

fn check_session(session: &str) -> io::Result<()> {
    if session.trim().is_empty() || session.len() > 128 {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "invalid session name",
        ));
    }
    Ok(())
}

struct Peer {
    player_id: ClientId,
    channel: Channel,
    connected: Instant,
    input: Option<PlayerInput>,
    sent_tick: Option<u64>,
    local_socket: bool,
    extended: bool,
    actions: std::collections::VecDeque<SessionAction>,
}

impl Peer {
    fn poll(
        &mut self,
        id: ClientId,
        room: &str,
        state: &Published,
        global: bool,
    ) -> io::Result<()> {
        if self.input.is_none() && self.connected.elapsed() >= HANDSHAKE_TIMEOUT {
            return Err(ErrorKind::TimedOut.into());
        }
        for _ in 0..MESSAGES_PER_POLL {
            let Some(request) = self.channel.receive(CLIENT_LIMIT)? else {
                break;
            };
            match (request, &mut self.input) {
                (Request::Join { version, session }, None)
                    if session == room
                        && (version == VERSION || (version == 2 && self.local_socket)) =>
                {
                    self.extended = version == 2;
                    let welcome = Welcome {
                        version,
                        client_id: id,
                    };
                    self.channel.send(encode(&welcome, CLIENT_LIMIT)?)?;
                    self.input = Some(PlayerInput::default());
                }
                (Request::Input(next), Some(latest)) => latest.accept(next)?,
                (Request::Action(action), Some(_)) if self.extended && self.actions.len() < 32 => {
                    self.actions.push_back(action)
                }
                _ => return Err(ErrorKind::InvalidData.into()),
            }
        }
        if self.input.is_some()
            && self.channel.flush()?
            && global
            && self.sent_tick != Some(state.world.tick)
        {
            self.channel.send(state.frame(self.sent_tick))?;
            self.sent_tick = Some(state.world.tick);
        }
        Ok(())
    }
}

/// Nonblocking listener and authoritative world. No background threads.
/// At most [`DEFAULT_MAX_PEERS`] sockets can be connected, including pending joins.
pub struct MultiplayerHost {
    listener: TcpListener,
    session: String,
    last_id: ClientId,
    peers: BTreeMap<ClientId, Peer>,
    state: Published,
    enable_extensions: bool,
    embedded_only: bool,
    interest: Option<crate::next_35_interest_grid::InterestGrid>,
}

impl MultiplayerHost {
    /// Start an empty world at tick zero. Use `127.0.0.1:0` for a local session.
    pub fn bind(addr: SocketAddr, session: impl Into<String>) -> io::Result<Self> {
        let session = session.into();
        check_session(&session)?;
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            session,
            last_id: 0,
            peers: BTreeMap::new(),
            state: Published::new(None, WorldSnapshot::new(0))?,
            interest: None,
            enable_extensions: false,
            embedded_only: false,
        })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Admit optional v2 sessions only on a host explicitly bound to loopback.
    pub fn enable_local_extensions(&mut self) -> io::Result<()> {
        if !self.peers.is_empty() || !self.local_addr()?.ip().is_loopback() {
            return Err(ErrorKind::InvalidInput.into());
        }
        self.enable_extensions = true;
        Ok(())
    }

    /// Select bounded per-client visibility before accepting connections.
    /// Full-world replication remains the default. Centers follow authoritative players.
    pub fn enable_interest(&mut self) -> io::Result<()> {
        if !self.peers.is_empty() {
            return Err(io::Error::new(
                ErrorKind::AlreadyExists,
                "cannot change replication mode during a session",
            ));
        }
        let mut grid = crate::next_35_interest_grid::InterestGrid::new(32.).map_err(grid_error)?;
        for (&id, state) in &self.state.world.entities {
            grid.upsert_entity(id, state).map_err(grid_error)?;
        }
        self.interest = Some(grid);
        Ok(())
    }

    fn install_peer(
        &mut self,
        stream: TcpStream,
        local_socket: bool,
        stable: Option<ClientId>,
    ) -> io::Result<ClientId> {
        let next = self
            .last_id
            .checked_add(1)
            .ok_or_else(|| io::Error::other("client IDs exhausted"))?;
        let channel = Channel::new(stream)?;
        self.peers.insert(
            next,
            Peer {
                player_id: stable.unwrap_or(next),
                channel,
                connected: Instant::now(),
                input: None,
                sent_tick: None,
                local_socket: local_socket && self.enable_extensions,
                extended: false,
                actions: Default::default(),
            },
        );
        self.last_id = next;
        Ok(next)
    }
    /// Accept connections, collect input and send the latest published state.
    /// An invalid frame or disconnect removes only the affected peer.
    pub fn poll(&mut self) -> io::Result<()> {
        for _ in 0..DEFAULT_MAX_PEERS {
            if self.embedded_only {
                break;
            }
            let stream = match self.listener.accept() {
                Ok((stream, addr)) => (stream, addr.ip().is_loopback()),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::Interrupted | ErrorKind::ConnectionAborted
                    ) =>
                {
                    continue;
                }
                Err(e) => return Err(e),
            };
            if self.peers.len() >= DEFAULT_MAX_PEERS {
                continue;
            }
            let (stream, local_socket) = stream;
            self.install_peer(stream, local_socket, None)?;
        }
        let global = self.interest.is_none();
        let grid = &mut self.interest;
        self.peers.retain(|&id, peer| {
            let keep = peer
                .poll(peer.player_id, &self.session, &self.state, global)
                .is_ok();
            if !keep {
                if let Some(g) = grid.as_mut() {
                    g.remove_client(id);
                }
            }
            keep
        });
        if let Some(grid) = self.interest.as_mut() {
            for (&id, peer) in self.peers.iter().filter(|(_, peer)| peer.input.is_some()) {
                let mine = self.state.world.entities.get(&id);
                grid.set_client_interest(
                    id,
                    mine.map_or(Vec3::ZERO, |e| e.position_vec3()),
                    64.,
                    80.,
                )
                .map_err(grid_error)?;
                if mine.is_some() {
                    grid.subscribe(id, id).map_err(grid_error)?;
                }
                let _ = peer;
            }
            let mut lost = Vec::new();
            grid.pump(self.state.world.tick, Default::default(), |id, delta| {
                let Some(peer) = self.peers.get_mut(&id) else {
                    return false;
                };
                let sent = encode(delta, SERVER_LIMIT).and_then(|frame| peer.channel.send(frame));
                match sent {
                    Ok(()) => true,
                    Err(e) if e.kind() == ErrorKind::WouldBlock => false,
                    Err(_) => {
                        lost.push(id);
                        false
                    }
                }
            });
            for id in lost {
                self.peers.remove(&id);
                grid.remove_client(id);
            }
        }
        Ok(())
    }

    /// Only clients with a valid handshake appear here. IDs are assigned by
    /// the host and never reused during its lifetime.
    pub fn players(&self) -> impl Iterator<Item = (ClientId, PlayerInput)> + '_ {
        self.peers
            .iter()
            .filter_map(|(_, peer)| peer.input.map(|input| (peer.player_id, input)))
    }

    /// Socket-issued IDs only; callers must check server-side permissions for each intent.
    pub fn feature_clients(&self) -> Vec<ClientId> {
        self.peers
            .iter()
            .filter(|(_, p)| p.extended && p.input.is_some())
            .map(|(&id, _)| id)
            .collect()
    }
    pub fn pop_action(&mut self, id: ClientId) -> Option<SessionAction> {
        self.peers.get_mut(&id)?.actions.pop_front()
    }
    pub fn send_notice(&mut self, id: ClientId, notice: SessionNotice) -> io::Result<()> {
        let p = self
            .peers
            .get_mut(&id)
            .filter(|p| p.extended && p.input.is_some())
            .ok_or(ErrorKind::NotConnected)?;
        p.channel
            .send(encode(&NoticeFrame { notice }, SERVER_LIMIT)?)
    }
    pub fn drop_feature_peer(&mut self, id: ClientId) {
        self.peers.remove(&id);
        if let Some(g) = self.interest.as_mut() {
            g.remove_client(id);
        }
    }
    /// Last successfully published state at full simulation precision.
    pub fn snapshot(&self) -> &WorldSnapshot {
        &self.state.world
    }

    /// Stage a newer tick for delivery on the next poll. Reject invalid states
    /// atomically. The default quantization ranges, unit quaternions, 4096
    /// entities and a 1 MiB encoded full snapshot are the wire limits.
    pub fn publish(&mut self, next: WorldSnapshot) -> io::Result<()> {
        let next = Published::new(Some(&self.state.world), next)?;
        if let Some(grid) = self.interest.as_mut() {
            for id in self
                .state
                .world
                .entities
                .keys()
                .filter(|id| !next.world.entities.contains_key(id))
            {
                grid.remove_entity(*id);
            }
            for (&id, e) in &next.world.entities {
                if self.state.world.entities.get(&id) != Some(e) {
                    grid.upsert_entity(id, e).map_err(grid_error)?;
                }
            }
        }
        self.state = next;
        Ok(())
    }
}

/// Nonblocking replica after the initial TCP connect.
pub struct MultiplayerClient {
    channel: Channel,
    connected: Instant,
    id: Option<ClientId>,
    seq: u64,
    world: Option<WorldSnapshot>,
    playback: crate::next_33_snapshot_interp::SnapshotBuffer,
    anchor: Option<(u64, Instant)>,
    version: u32,
    notices: std::collections::VecDeque<SessionNotice>,
}

impl MultiplayerClient {
    /// Open a TCP connection (up to five seconds) and start the handshake.
    pub fn connect(addr: SocketAddr, session: impl Into<String>) -> io::Result<Self> {
        Self::connect_version(addr, session.into(), VERSION)
    }
    /// Explicit local v2 session with negotiated private inventory/terrain frames.
    pub fn connect_extended_local(
        addr: SocketAddr,
        session: impl Into<String>,
    ) -> io::Result<Self> {
        if !addr.ip().is_loopback() {
            return Err(ErrorKind::InvalidInput.into());
        }
        Self::connect_version(addr, session.into(), 2)
    }
    fn connect_version(addr: SocketAddr, session: String, version: u32) -> io::Result<Self> {
        check_session(&session)?;
        Self::from_stream(
            TcpStream::connect_timeout(&addr, HANDSHAKE_TIMEOUT)?,
            session,
            version,
        )
    }
    fn from_stream(stream: TcpStream, session: String, version: u32) -> io::Result<Self> {
        let join = Request::Join { version, session };
        let mut channel = Channel::new(stream)?;
        channel.send(encode(&join, CLIENT_LIMIT)?)?;
        Ok(Self {
            channel,
            connected: Instant::now(),
            id: None,
            seq: 0,
            world: None,
            playback: crate::next_33_snapshot_interp::SnapshotBuffer::new(Default::default()),
            anchor: None,
            version,
            notices: Default::default(),
        })
    }

    /// Returns true when a new snapshot was installed. Errors are terminal.
    pub fn poll(&mut self) -> io::Result<bool> {
        self.channel.flush()?;
        if self.world.is_none() && self.connected.elapsed() >= HANDSHAKE_TIMEOUT {
            return Err(ErrorKind::TimedOut.into());
        }
        if self.id.is_none() {
            let Some(welcome) = self.channel.receive::<Welcome>(CLIENT_LIMIT)? else {
                return Ok(false);
            };
            if welcome.version != self.version || welcome.client_id == 0 {
                return Err(ErrorKind::InvalidData.into());
            }
            self.id = Some(welcome.client_id);
        }

        let mut changed = false;
        for _ in 0..MESSAGES_PER_POLL {
            let wire = match if self.version == VERSION {
                self.channel
                    .receive::<crate::network_sync::SnapshotDelta>(SERVER_LIMIT)
                    .map(|p| p.map(Ok))
            } else {
                self.channel
                    .receive::<serde_json::Value>(SERVER_LIMIT)
                    .map(|p| p.map(Err))
            } {
                Ok(Some(delta)) => delta,
                Ok(None) => break,
                // Report the final complete update before EOF on the next poll.
                Err(error) if changed && error.kind() == ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error),
            };
            let delta = match wire {
                Ok(delta) => delta,
                Err(wire) => {
                    if wire.get("notice").is_some() {
                        if self.version != 2 || self.notices.len() >= 64 {
                            return Err(ErrorKind::InvalidData.into());
                        }
                        let f: NoticeFrame = serde_json::from_value(wire)?;
                        if matches!(&f.notice,SessionNotice::Chunk(s) if s.len()>crate::next_34_chunk_replication::UPDATE_LIMIT)
                        {
                            return Err(ErrorKind::InvalidData.into());
                        }
                        self.notices.push_back(f.notice);
                        continue;
                    }
                    serde_json::from_value(wire)?
                }
            };
            let world = reconstruct(self.world.as_ref(), delta)?;
            self.playback.push(world.clone()).map_err(|id| {
                io::Error::new(
                    ErrorKind::InvalidData,
                    format!("invalid snapshot entity {id}"),
                )
            })?;
            self.anchor
                .get_or_insert_with(|| (world.tick, Instant::now()));
            self.world = Some(world);
            changed = true;
        }
        Ok(changed)
    }

    /// Optional smoothed presentation (60 Hz by default). Never used for authority or physics.
    pub fn render_sample(&self) -> Option<crate::next_33_snapshot_interp::Sample<'_>> {
        let (tick, anchor) = self.anchor?;
        self.playback.sample(tick, anchor.elapsed())
    }

    /// Set the server tick rate, delay and history before the first baseline.
    pub fn set_playback_config(
        &mut self,
        config: crate::next_33_snapshot_interp::SnapshotConfig,
    ) -> io::Result<()> {
        if self.world.is_some() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "playback already started",
            ));
        }
        self.playback = crate::next_33_snapshot_interp::SnapshotBuffer::new(config);
        Ok(())
    }

    pub fn send_action(&mut self, action: SessionAction) -> io::Result<()> {
        if self.version != 2 || self.world.is_none() {
            return Err(ErrorKind::NotConnected.into());
        }
        self.channel
            .send(encode(&Request::Action(action), CLIENT_LIMIT)?)
    }
    pub fn pop_notice(&mut self) -> Option<SessionNotice> {
        self.notices.pop_front()
    }
    /// Assigned after a valid welcome.
    pub fn client_id(&self) -> Option<ClientId> {
        self.id
    }

    /// Latest quantized replica, or None until the first baseline arrives.
    pub fn snapshot(&self) -> Option<&WorldSnapshot> {
        self.world.as_ref()
    }

    /// Queue a direction of length at most one. Returns the locally assigned
    /// sequence, or WouldBlock if the previous input is still being sent.
    pub fn send_input(&mut self, direction: Vec3) -> io::Result<u64> {
        if self.world.is_none() {
            return Err(ErrorKind::NotConnected.into());
        }
        if !valid_direction(direction) {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "invalid movement direction",
            ));
        }
        let seq = self
            .seq
            .checked_add(1)
            .ok_or_else(|| io::Error::other("input sequence exhausted"))?;
        let request = Request::Input(PlayerInput { seq, direction });
        self.channel.send(encode(&request, CLIENT_LIMIT)?)?;
        self.seq = seq;
        Ok(seq)
    }
}

fn grid_error(e: crate::next_35_interest_grid::GridError) -> io::Error {
    io::Error::other(format!("interest grid: {e:?}"))
}
