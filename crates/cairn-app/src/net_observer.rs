//! Typed client-side replicas used by the local headless observer.
//! Source data comes exclusively from negotiated host frames, not scene files.
use super::*;
use cairn_collab::{
    multiplayer::MultiplayerClient,
    next_34_chunk_replication::{ChunkReplica, Delivery},
    next_39_inventory_replication::{InventoryReplica, InventoryUpdate, ReplicaError},
};

pub(super) struct Observer {
    pub(super) wire: MultiplayerClient,
    pub(super) inventory: Option<InventoryReplica<Inventory>>,
    pub(super) terrain: Option<TerrainRuntime>,
    registry: ItemRegistry,
    focus: Option<(ChunkKey, ChunkReplica)>,
    pending: Vec<SessionAction>,
}
impl Observer {
    pub(super) fn connect(addr: SocketAddr, session: &str) -> Result<Self> {
        let wire = MultiplayerClient::connect_extended_local(addr, session)?;
        let mut registry = ItemRegistry::new();
        registry.register(ItemDef::new("ration", "Ration", 8))?;
        Ok(Self {
            wire,
            inventory: None,
            terrain: None,
            registry,
            focus: None,
            pending: Vec::new(),
        })
    }
    pub(super) fn poll(&mut self) -> Result<()> {
        self.wire.poll()?;
        while let Some(notice) = self.wire.pop_notice() {
            match notice {
                SessionNotice::InventoryJoin(s) => {
                    ensure!(self.inventory.is_none(), "unexpected inventory rejoin");
                    self.inventory = Some(InventoryReplica::new(s));
                }
                SessionNotice::InventoryReceipt(r) => {
                    let i = self
                        .inventory
                        .as_mut()
                        .context("missing inventory session")?;
                    i.acknowledge(r);
                }
                SessionNotice::Inventory(update) => {
                    let i = self
                        .inventory
                        .as_mut()
                        .context("missing inventory session")?;
                    let update: InventoryUpdate<Inventory> =
                        serde_json::from_value(serde_json::to_value(update)?)?;
                    match i.apply(update, |bag| bag.total_weight(&self.registry).is_ok()) {
                        Ok(()) | Err(ReplicaError::Stale) => {}
                        Err(ReplicaError::NeedBaseline) => {
                            self.pending.push(SessionAction::InventoryResync)
                        }
                        Err(other) => return Err(mapped(other)),
                    }
                }
                chunk @ SessionNotice::Chunk(_) => {
                    let pkt = chunk.decode_chunk()?;
                    let key = pkt.key();
                    ensure!(
                        key.generator_version == GENERATOR_VERSION,
                        "unsupported chunk generator"
                    );
                    if self.terrain.is_none() {
                        self.terrain = Some(TerrainRuntime::new(key.seed));
                    }
                    let terrain = self.terrain.as_mut().unwrap();
                    ensure!(terrain.world().seed() == key.seed, "world seed changed");
                    if self.focus.as_ref().is_none_or(|(k, _)| *k != key) {
                        if let Some((old, _)) = &self.focus {
                            ensure!(old.epoch == key.epoch, "world changed without rejoin");
                        }
                        let edits = terrain
                            .snapshot()
                            .edits
                            .into_iter()
                            .filter(|e| split_cell(e.position).0 == key.coord)
                            .map(|e| (e.position, e.value));
                        self.focus = Some((key, ChunkReplica::new(key, edits)?));
                    }
                    let replica = &mut self.focus.as_mut().unwrap().1;
                    let result = replica.receive(pkt, |cell, id| {
                        terrain.set_voxel(cell, id.unwrap_or_else(|| base_voxel(key.seed, cell)));
                    })?;
                    match result {
                        Delivery::Applied(revision) => self
                            .pending
                            .push(SessionAction::ChunkInstalled { key, revision }),
                        Delivery::Waiting => {
                            if let Some(req) =
                                replica.poll_resync(Instant::now(), Duration::from_millis(100))
                            {
                                self.pending.push(SessionAction::ChunkResync(req));
                            }
                        }
                        Delivery::Ignored => {
                            if let Some(revision) = replica.revision() {
                                self.pending
                                    .push(SessionAction::ChunkInstalled { key, revision });
                            }
                        }
                    }
                }
            }
        }
        ensure!(self.pending.len() <= 32, "observer reply backlog");
        if self.wire.snapshot().is_some() {
            while !self.pending.is_empty() {
                match self.wire.send_action(self.pending[0].clone()) {
                    Ok(()) => {
                        self.pending.remove(0);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(e) => return Err(e.into()),
                }
            }
        }
        Ok(())
    }
    pub(super) fn ready(&self) -> bool {
        self.wire.render_sample().is_some()
            && self
                .wire
                .client_id()
                .zip(self.wire.snapshot())
                .is_some_and(|(id, w)| w.entities.contains_key(&id))
            && self
                .inventory
                .as_ref()
                .is_some_and(|i| i.revision().is_some())
            && self
                .focus
                .as_ref()
                .is_some_and(|(_, c)| c.revision().is_some())
    }
}
pub(super) fn observe(addr: SocketAddr, session: &str) -> Result<()> {
    let mut observer = Observer::connect(addr, session)?;
    let start = Instant::now();
    loop {
        observer.poll()?;
        if observer.ready() {
            let (key, chunk) = observer.focus.as_ref().unwrap();
            println!(
                "session={} id={} tick={} visible={} containers={} voxel_chunk={:?} revision={} seed={}",
                session,
                observer.wire.client_id().unwrap(),
                observer.wire.snapshot().unwrap().tick,
                observer.wire.snapshot().unwrap().entities.len(),
                observer.inventory.as_ref().unwrap().containers().count(),
                key.coord,
                chunk.revision().unwrap(),
                key.seed
            );
            return Ok(());
        }
        ensure!(
            start.elapsed() < Duration::from_secs(8),
            "observer timed out waiting for baseline"
        );
        std::thread::sleep(Duration::from_millis(3));
    }
}
