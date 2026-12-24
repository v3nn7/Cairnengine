//! Dedicated local host. No renderer or window is initialized in --serve mode.
#[path = "net_observer.rs"]
mod observer;
use anyhow::{Context, Result, bail, ensure};
use cairn_collab::{
    multiplayer::{MultiplayerHost, SessionAction, SessionNotice},
    network_sync::EntityState,
    next_34_chunk_replication::{ChunkKey, ChunkPublisher},
    next_37_headless_runtime::{HeadlessRuntime, Tick, TickBudget},
    next_39_inventory_replication::{Access, InventoryHost, SessionId},
};
use cairn_gameplay::{
    behavior_tree::{BehaviorTree, BtNode, BtStatus},
    inventory::{Inventory, ItemDef, ItemRegistry, ItemStack},
    next_32_npc_runtime as npc,
};
use cairn_procedural::{
    voxel_runtime::TerrainRuntime,
    voxel_terrain::{GENERATOR_VERSION, base_voxel},
    voxel_world::split_cell,
};
use cairn_scene::Scene;
use glam::Vec3;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    net::{Ipv4Addr, SocketAddr},
    num::NonZeroU64,
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
// Shared by the dedicated server and loopback integration tests. Only the server
// creates IDs, spawn poses, velocity, and final transforms; no client pose packets.
pub(super) fn step_players(tick: &mut Tick<'_>) {
    for &id in tick.joined {
        if let Some(e) = tick.entities.get_mut(&id) {
            let slot = id.saturating_sub(1) % 64;
            e.position = [
                ((slot % 8) as f32 - 3.5) * 2.,
                0.5,
                ((slot / 8) as f32) * 2.,
            ];
        }
    }
    for (&id, input) in tick.players {
        let Some(e) = tick.entities.get_mut(&id) else {
            continue;
        };
        let speed = input.direction * 2.;
        e.position = (e.position_vec3() + speed * tick.dt_seconds)
            .clamp(Vec3::splat(-2000.), Vec3::splat(2000.))
            .to_array();
        e.velocity = speed.to_array();
    }
}

fn mapped<E: std::fmt::Debug>(e: E) -> anyhow::Error {
    anyhow::anyhow!("{e:?}")
}

struct Observed<'a> {
    entities: &'a mut BTreeMap<u64, EntityState>,
    players: &'a [(u64, [f32; 3])],
    dt: f32,
}
impl npc::NpcWorld for Observed<'_> {
    fn position(&self, id: u64) -> Option<[f32; 3]> {
        self.entities.get(&id).map(|s| s.position)
    }
    fn sense(&mut self, id: u64, out: &mut npc::Senses<u64>) {
        let Some(p) = self.position(id) else { return };
        for &(peer, pos) in self.players {
            let d = Vec3::from(p).distance(Vec3::from(pos));
            if d < 12. {
                out.offer(Some(peer), pos, 1. - d / 12.);
            }
        }
    }
    fn condition(&mut self, _: u64, f: Option<&npc::Interest>, name: &str) -> bool {
        name == "nearby" && f.is_some()
    }
    fn action(&mut self, id: u64, f: Option<&npc::Interest>, name: &str) -> BtStatus {
        let Some(e) = self.entities.get_mut(&id) else {
            return BtStatus::Failure;
        };
        let Some(f) = f.filter(|_| name == "approach") else {
            e.velocity = [0.; 3];
            return BtStatus::Failure;
        };
        let delta = Vec3::from(f.position) - e.position_vec3();
        if delta.length() < 1. {
            e.velocity = [0.; 3];
            return BtStatus::Success;
        }
        let v = delta.normalize_or_zero() * 1.25;
        e.position = (e.position_vec3() + v * self.dt).to_array();
        e.velocity = v.to_array();
        BtStatus::Running
    }
    fn cancel(&mut self, id: u64, _: &str) {
        if let Some(e) = self.entities.get_mut(&id) {
            e.velocity = [0.; 3]
        }
    }
}
struct PeerState {
    welcome: Option<SessionId>,
    receipt: Option<SessionNotice>,
    coord: [i32; 3],
    installed: Option<u64>,
    sent: Option<(u64, Instant)>,
}
struct Services {
    epoch: NonZeroU64,
    terrain: TerrainRuntime,
    inventory: InventoryHost<Inventory>,
    registry: ItemRegistry,
    peers: BTreeMap<u64, PeerState>,
    chunks: BTreeMap<[i32; 3], ChunkPublisher>,
}
impl Services {
    fn new(epoch: NonZeroU64, seed: u64) -> Result<Self> {
        let mut registry = ItemRegistry::new();
        registry.register(ItemDef::new("ration", "Ration", 8))?;
        Ok(Self {
            epoch,
            terrain: TerrainRuntime::new(seed),
            inventory: InventoryHost::new(epoch),
            registry,
            peers: BTreeMap::new(),
            chunks: BTreeMap::new(),
        })
    }
    fn chunk(&mut self, c: [i32; 3]) -> Result<&mut ChunkPublisher> {
        let seed = self.terrain.world().seed();
        let epoch = self.epoch.get();
        if !self.chunks.contains_key(&c) {
            // Evict unedited chunks without live subscribers; history is retained for edited chunks.
            if self.chunks.len() >= 1024 {
                let victim = self
                    .chunks
                    .iter()
                    .find(|(k, p)| {
                        p.snapshot().revision() == 0
                            && self.peers.values().all(|peer| peer.coord != **k)
                    })
                    .map(|(k, _)| *k);
                if let Some(v) = victim {
                    self.chunks.remove(&v);
                }
            }
            ensure!(
                self.chunks.len() < 1024,
                "chunk publication budget exhausted"
            );
            let key = ChunkKey {
                epoch,
                seed,
                generator_version: GENERATOR_VERSION,
                coord: c,
            };
            self.chunks.insert(c, ChunkPublisher::new(key, 0, [])?);
        }
        Ok(self.chunks.get_mut(&c).unwrap())
    }
    fn connect(&mut self, id: u64, coord: [i32; 3]) -> Result<()> {
        let make = |offset: u64| {
            id.checked_mul(2)
                .and_then(|i| i.checked_add(offset))
                .context("container ID space exhausted")
        };
        let s = self.inventory.join(id).map_err(mapped)?;
        let mut pocket = Inventory::new(6);
        pocket.add_stack_exact(&self.registry, ItemStack::new("ration", 1))?;
        self.inventory.put(make(0)?, pocket).map_err(mapped)?;
        self.inventory
            .put(make(1)?, Inventory::new(12))
            .map_err(mapped)?;
        for n in 0..2 {
            self.inventory
                .set_access(id, make(n)?, Some(Access::Both))
                .map_err(mapped)?;
        }
        self.peers.insert(
            id,
            PeerState {
                welcome: Some(s),
                receipt: None,
                coord,
                installed: None,
                sent: None,
            },
        );
        Ok(())
    }
    fn remove_peer(&mut self, id: u64) {
        self.peers.remove(&id);
        self.inventory.disconnect(id);
        for n in 0..2 {
            if let Some(k) = id.checked_mul(2).and_then(|k| k.checked_add(n)) {
                let _ = self.inventory.remove(k);
            }
        }
    }
    fn pump(&mut self, host: &mut MultiplayerHost) -> Result<()> {
        let now = Instant::now();
        let clients: BTreeSet<_> = host.feature_clients().into_iter().collect();
        let gone: Vec<_> = self
            .peers
            .keys()
            .filter(|id| !clients.contains(id))
            .copied()
            .collect();
        for id in gone {
            self.remove_peer(id);
        }
        for id in clients {
            let Some(actor) = host.snapshot().entities.get(&id) else {
                continue;
            };
            let pos = actor.position_vec3();
            let coord = split_cell(pos.floor().as_ivec3().to_array()).0;
            if !self.peers.contains_key(&id) {
                self.connect(id, coord)?;
            }
            let r = self.update_peer(host, id, pos, coord, now);
            if let Err(e) = r {
                if e.downcast_ref::<io::Error>()
                    .is_some_and(|e| e.kind() == io::ErrorKind::WouldBlock)
                {
                    continue;
                }
                host.drop_feature_peer(id);
                self.remove_peer(id);
            }
        }
        Ok(())
    }
    fn update_peer(
        &mut self,
        h: &mut MultiplayerHost,
        id: u64,
        pos: Vec3,
        coord: [i32; 3],
        now: Instant,
    ) -> Result<()> {
        let p = self.peers.get_mut(&id).unwrap();
        if p.coord != coord {
            p.coord = coord;
            p.installed = None;
            p.sent = None;
        }
        if let Some(s) = p.welcome {
            h.send_notice(id, SessionNotice::InventoryJoin(s))?;
            p.welcome = None;
        }
        if let Some(r) = p.receipt.clone() {
            h.send_notice(id, r)?;
            p.receipt = None;
        }
        // One authoritative decision per peer per fixed tick. Never infer ownership from a command.
        if let Some(a) = h.pop_action(id) {
            match a {
                SessionAction::InventoryTransfer(cmd) => {
                    let r = self
                        .inventory
                        .execute(id, cmd, &self.registry, Inventory::transfer_slot_to_exact)
                        .map_err(mapped)?;
                    let n = SessionNotice::InventoryReceipt(r.receipt);
                    self.peers.get_mut(&id).unwrap().receipt = Some(n.clone());
                    h.send_notice(id, n)?;
                    self.peers.get_mut(&id).unwrap().receipt = None;
                }
                SessionAction::InventoryResync => self.inventory.resync(id).map_err(mapped)?,
                SessionAction::ChunkInstalled { key, revision } => {
                    let pubkey = self.chunk(coord)?.snapshot().key();
                    let p = self.peers.get_mut(&id).unwrap();
                    if key == pubkey && p.sent.is_some_and(|(r, _)| r == revision) {
                        p.installed = Some(revision);
                    }
                }
                SessionAction::ChunkResync(req) => {
                    if req.key == self.chunk(coord)?.snapshot().key() {
                        self.chunk(coord)?.resync(&req)?;
                        let p = self.peers.get_mut(&id).unwrap();
                        p.installed = None;
                        p.sent = None;
                    }
                }
                SessionAction::VoxelEdit { cell, material } => {
                    // Only the actor's current chunk and a four-unit reach. No client-supplied world/epoch.
                    if material <= 3
                        && split_cell(cell).0 == coord
                        && pos.distance(Vec3::from_array(cell.map(|v| v as f32)) + Vec3::splat(0.5))
                            <= 4.
                    {
                        let base = base_voxel(self.terrain.world().seed(), cell);
                        self.chunk(coord)?
                            .publish([(cell, (material != base).then_some(material))])?;
                        self.terrain.set_voxel(cell, material);
                    }
                }
            }
        }
        self.inventory.replicate(id, |f| {
            let owned = serde_json::from_value(serde_json::to_value(f)?)?;
            h.send_notice(id, SessionNotice::Inventory(owned))
        })?;
        let p = &self.peers[&id];
        let installed = p.installed;
        let sent = p.sent;
        if let Some(packet) = self.chunk(coord)?.for_peer(installed) {
            let rev = packet.revision();
            if sent.is_none_or(|(old, at)| {
                old != rev || now.saturating_duration_since(at) >= Duration::from_millis(500)
            }) {
                h.send_notice(id, SessionNotice::chunk(packet)?)?;
                self.peers.get_mut(&id).unwrap().sent = Some((rev, now));
            }
        }
        Ok(())
    }
}

pub fn run(args: impl IntoIterator<Item = String>) -> Result<()> {
    let mut args = args.into_iter();
    let mut port = 43170u16;
    let mut limit = None;
    let mut scene = None;
    let mut room = String::from("Cairn");
    let mut seed = 1u64;
    let mut observe = false;
    let mut resume_check = false;
    while let Some(a) = args.next() {
        let mut val = || {
            args.next()
                .with_context(|| format!("missing value for {a}"))
        };
        match a.as_str() {
            "--resume-check" => resume_check = true,
            "--observe" => observe = true,
            "--port" => port = val()?.parse()?,
            "--session" => room = val()?,
            "--ticks" => {
                let t: u64 = val()?.parse()?;
                ensure!(t > 0, "--ticks must be positive");
                limit = Some(t)
            }
            "--scene" => {
                ensure!(scene.is_none(), "specify one --project or --scene");
                scene = Some(Scene::load(Path::new(&val()?))?);
            }
            "--project" => {
                ensure!(scene.is_none(), "specify one --project or --scene");
                let path = std::path::PathBuf::from(val()?).canonicalize()?;
                let root = if path.is_dir() {
                    path.clone()
                } else {
                    path.parent().context("missing project root")?.to_owned()
                };
                let meta = cairn_tools::ProjectManifest::load(&path)?;
                let entry = root.join(meta.entry_scene).canonicalize()?;
                ensure!(
                    entry.starts_with(&root) && entry.is_file(),
                    "project entry scene is outside its root"
                );
                scene = Some(Scene::load(&entry)?);
            }
            "--seed" => seed = val()?.parse()?,
            v => bail!("unknown server parameter {v}"),
        }
    }
    if let Some(scene) = &scene {
        cairn_tools::next_50_project_export::build_profiles::validate_dedicated_scene(scene)?;
    }
    if resume_check {
        ensure!(
            !observe,
            "--resume-check and --observe are mutually exclusive"
        );
        let mut local = cairn_collab::multiplayer::embedded::EmbeddedRoom::new(
            room,
            Duration::from_secs(5),
            Default::default(),
        )?;
        let mut p = local.join()?;
        let stable = p.player_id();
        for _ in 0..3 {
            local.advance(Duration::from_millis(17), |tick| {
                tick.entities.get_mut(&stable).unwrap().position = [1., 2., 3.];
                Ok(())
            })?;
            p.client_mut().poll()?;
        }
        let saved = local.park(p)?;
        local.advance(Duration::from_millis(17), |_| Ok(()))?;
        let mut p = local.resume(saved)?;
        for _ in 0..3 {
            local.advance(Duration::from_millis(17), |_| Ok(()))?;
            p.client_mut().poll()?;
        }
        ensure!(
            p.client().client_id() == Some(stable)
                && local.snapshot().entities[&stable].position == [1., 2., 3.],
            "resume failed"
        );
        println!("embedded_resume=ok stable_player={stable} position=[1,2,3]");
        local.leave(p)?;
        return Ok(());
    }
    if observe {
        return observer::observe(SocketAddr::from((Ipv4Addr::LOCALHOST, port)), &room);
    }
    let mut host = MultiplayerHost::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)), room)?;
    host.enable_interest()?;
    host.enable_local_extensions()?;
    let tree = BehaviorTree::new(BtNode::Sequence(vec![
        BtNode::condition("nearby"),
        BtNode::action("approach"),
    ]));
    let mut ai = npc::NpcRuntime::new(npc::NpcPolicy {
        near: 12.,
        wake: 45.,
        sleep: 55.,
        idle_period: 8,
        max_sample_age: 3,
    })
    .context("NPC policy")?;
    let mut spawn = BTreeMap::new();
    if let Some(scene) = scene {
        for e in scene
            .entities
            .iter()
            .filter(|e| e.tag.eq_ignore_ascii_case("npc"))
        {
            ensure!(
                e.id < (1u64 << 62) && spawn.len() < 256,
                "NPC limits exceeded"
            );
            let id = e.id | (1u64 << 62);
            ai.register(id, &tree);
            spawn.insert(
                id,
                EntityState {
                    position: scene.world_position(e.id).to_array(),
                    ..Default::default()
                },
            );
        }
    }
    let mut runtime = HeadlessRuntime::new(host, TickBudget::default())?;
    let epoch = (SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos() as u64)
        ^ u64::from(std::process::id());
    let mut services = Services::new(NonZeroU64::new(epoch).unwrap_or(NonZeroU64::MIN), seed)?;
    println!(
        "Cairn dedicated {} (loopback only); NPCs={}, seed={seed}",
        runtime.host().local_addr()?,
        spawn.len()
    );
    let mut clock = Instant::now();
    loop {
        let now = Instant::now();
        let dt = now.duration_since(clock);
        clock = now;
        let r = runtime.advance(dt, |mut tick| {
            if tick.number == 1 {
                tick.entities.extend(spawn.iter().map(|(&id, e)| (id, *e)));
            }
            step_players(&mut tick);
            let players: Vec<_> = tick
                .players
                .keys()
                .filter_map(|&id| tick.entities.get(&id).map(|e| (id, e.position)))
                .collect();
            let obs = players.iter().map(|(_, p)| *p).collect::<Vec<_>>();
            ai.tick(
                &obs,
                npc::TickBudget {
                    max_senses: 32,
                    max_ticks: 32,
                    max_steps: 128,
                    steps_per_tick: 8,
                },
                &mut Observed {
                    players: &players,
                    entities: tick.entities,
                    dt: tick.dt_seconds,
                },
            );
            Ok(())
        })?;
        if r.steps > 0 {
            services.pump(runtime.host_mut())?;
        }
        if limit.is_some_and(|n| r.tick >= n) {
            println!(
                "server_ticks={} active={} entities={}",
                r.tick,
                r.active,
                runtime.host().snapshot().entities.len()
            );
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}

#[cfg(test)]
#[path = "net_session_tests.rs"]
mod session_tests;
