//! Local gameplay client built on the existing authoritative Cairn multiplayer stream.
//! Presentation is disposable and never changes or saves the authored scene.
use anyhow::{Context, Result, bail, ensure};
use cairn_collab::{
    multiplayer::MultiplayerClient,
    network_sync::{EntityState, NetworkEntityId},
};
use cairn_scene::{FlyCamera, Scene};
use cairn_tools::{
    ProjectManifest,
    project_settings::{ProjectSettings, Snapshot},
};
use glam::{EulerRot, Vec3};
use std::collections::{BTreeMap, HashSet};
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use winit::keyboard::KeyCode;

const PEER_COLOR: [f32; 3] = [0.92, 0.64, 0.12];
const OWN_COLOR: [f32; 3] = [0.16, 0.82, 0.85];
const NPC_COLOR: [f32; 3] = [0.48, 0.56, 0.72];
const INPUT_PERIOD: Duration = Duration::from_millis(33);
const STREAM_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Default)]
struct Presentation {
    /// Wire IDs deliberately separate from local authored scene IDs.
    local: BTreeMap<NetworkEntityId, u64>,
}
impl Presentation {
    fn clear(&mut self, scene: &mut Scene) {
        scene
            .entities
            .retain(|e| !self.local.values().any(|id| *id == e.id));
        self.local.clear();
    }
    fn sync(
        &mut self,
        scene: &mut Scene,
        mine: u64,
        actors: impl IntoIterator<Item = (NetworkEntityId, EntityState)>,
    ) {
        let poses = actors.into_iter().collect::<BTreeMap<_, _>>();
        let mut removed = HashSet::new();
        self.local.retain(|id, local| {
            if !poses.contains_key(id) {
                removed.insert(*local);
                false
            } else {
                true
            }
        });
        scene.entities.retain(|e| !removed.contains(&e.id));
        for (&id, &pose) in &poses {
            let local = match self
                .local
                .get(&id)
                .copied()
                .filter(|n| scene.entities.iter().any(|e| e.id == *n))
            {
                Some(local) => local,
                None => {
                    let local = scene.add_cube(format!("Network actor {id}"), pose.position_vec3());
                    self.local.insert(id, local);
                    local
                }
            };
            let e = scene
                .entities
                .iter_mut()
                .find(|e| e.id == local)
                .expect("created entity");
            e.position = pose.position_vec3();
            e.scale = pose.scale_vec3();
            let (x, y, z) = pose.rotation_quat().to_euler(EulerRot::XYZ);
            e.rotation_deg = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
            e.color = if mine == id {
                OWN_COLOR
            } else if id & (1u64 << 62) != 0 {
                NPC_COLOR
            } else {
                PEER_COLOR
            };
        }
    }
}
pub(super) struct NetPlay {
    wire: Option<MultiplayerClient>,
    presentation: Presentation,
    last_input: Option<Instant>,
    last_direction: Vec3,
    last_snapshot: Instant,
    room: String,
    status: String,
}
impl NetPlay {
    pub(super) fn connect(addr: SocketAddr, room: &str) -> Result<Self> {
        ensure!(
            addr.ip().is_loopback(),
            "gameplay clients are currently loopback-only"
        );
        let wire = MultiplayerClient::connect(addr, room)
            .context("could not connect to local gameplay host")?;
        Ok(Self {
            wire: Some(wire),
            presentation: Default::default(),
            last_input: None,
            last_direction: Vec3::ZERO,
            last_snapshot: Instant::now(),
            room: room.to_owned(),
            status: "Joining...".into(),
        })
    }
    fn pump(&mut self, scene: &mut Scene, direction: Vec3) -> Result<()> {
        let now = Instant::now();
        let Some(w) = &mut self.wire else {
            return Ok(());
        };
        if w.poll()? {
            self.last_snapshot = now;
        }
        ensure!(
            now.duration_since(self.last_snapshot) < STREAM_TIMEOUT,
            "gameplay stream timed out"
        );
        if let (Some(id), Some(snap)) = (w.client_id(), w.snapshot()) {
            let sample = w.render_sample();
            // The latest baseline is the roster. Smooth position locally, never
            // invent a network ID or keep an already despawned entity around.
            let poses = snap
                .entities
                .iter()
                .map(|(&id, &pose)| (id, sample.and_then(|s| s.entity(id)).unwrap_or(pose)));
            self.presentation.sync(scene, id, poses);
            let active = snap
                .entities
                .keys()
                .filter(|&&id| id & (1u64 << 62) == 0)
                .count();
            self.status = format!(
                "Room {} | You #{id} | visible players {active} | Tick {} | Arrows move, WASD camera",
                self.room, snap.tick
            );
            if self
                .last_input
                .is_none_or(|t| now.duration_since(t) >= INPUT_PERIOD)
                || self.last_direction != direction
            {
                match w.send_input(direction) {
                    Ok(_) => {
                        self.last_input = Some(now);
                        self.last_direction = direction
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => (),
                    Err(e) => return Err(e.into()),
                }
            }
        }
        Ok(())
    }
    pub(super) fn update(&mut self, scene: &mut Scene, keys: &HashSet<KeyCode>) {
        let mut d = Vec3::ZERO;
        if keys.contains(&KeyCode::ArrowLeft) {
            d.x -= 1.;
        }
        if keys.contains(&KeyCode::ArrowRight) {
            d.x += 1.;
        }
        if keys.contains(&KeyCode::ArrowUp) {
            d.z -= 1.;
        }
        if keys.contains(&KeyCode::ArrowDown) {
            d.z += 1.;
        }
        if let Err(e) = self.pump(scene, d.normalize_or_zero()) {
            log::warn!("Gameplay disconnected: {e:#}");
            self.wire = None;
            self.presentation.clear(scene);
            self.status = format!("Disconnected from {}. Esc to leave.", self.room);
        }
    }
    pub(super) fn title(&self) -> &str {
        &self.status
    }
}
struct JoinArgs {
    addr: SocketAddr,
    room: String,
    project: Option<PathBuf>,
    scene: Option<PathBuf>,
    ticks: Option<u64>,
    movement: Vec3,
}
impl JoinArgs {
    fn parse(args: impl IntoIterator<Item = String>) -> Result<Self> {
        let mut port = 43170u16;
        let mut room = "Cairn".to_string();
        let (mut project, mut scene, mut ticks) = (None, None, None);
        let mut movement = Vec3::ZERO;
        let mut move_arg = false;
        let mut args = args.into_iter();
        while let Some(a) = args.next() {
            let val = args
                .next()
                .with_context(|| format!("missing value for {a}"))?;
            match a.as_str() {
                "--port" => {
                    port = val.parse()?;
                    ensure!(port > 0, "--port must be nonzero");
                }
                "--session" => {
                    ensure!(
                        !val.trim().is_empty() && val.len() <= 128,
                        "invalid session name"
                    );
                    room = val;
                }
                "--project" => {
                    ensure!(project.is_none(), "repeated --project");
                    project = Some(PathBuf::from(val));
                }
                "--scene" => {
                    ensure!(scene.is_none(), "repeated --scene");
                    scene = Some(PathBuf::from(val));
                }
                "--ticks" => {
                    let n = val.parse::<u64>()?;
                    ensure!((1..=600).contains(&n), "--ticks must be 1..600");
                    ticks = Some(n);
                }
                "--move" => {
                    move_arg = true;
                    movement = match val.as_str() {
                        "east" => Vec3::X,
                        "west" => Vec3::NEG_X,
                        "north" => Vec3::NEG_Z,
                        "south" => Vec3::Z,
                        "stop" => Vec3::ZERO,
                        _ => bail!("--move must be east/west/north/south/stop"),
                    };
                }
                _ => bail!("unknown join parameter {a}"),
            }
        }
        ensure!(
            project.is_none() || scene.is_none(),
            "use --project OR --scene"
        );
        ensure!(
            !move_arg || ticks.is_some(),
            "--move is only for a bounded headless --ticks session"
        );
        Ok(Self {
            addr: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            room,
            project,
            scene,
            ticks,
            movement,
        })
    }
}
fn playground() -> Scene {
    let mut scene = Scene::default_demo();
    scene.name = "Network playground".into();
    scene.entities.retain(|e| e.id == 1);
    scene
}
pub(super) fn run(args: impl IntoIterator<Item = String>) -> Result<()> {
    let a = JoinArgs::parse(args)?;
    let (mut scene, root, settings) = if let Some(p) = a.project {
        let p = p.canonicalize()?;
        let root = if p.is_dir() {
            p.clone()
        } else {
            p.parent().context("missing project root")?.to_owned()
        };
        let meta = ProjectManifest::load(&p)?;
        let scene = Scene::load(&root.join(meta.entry_scene))?;
        let settings = Snapshot::load(&root)?.value;
        (scene, root, settings)
    } else if let Some(p) = a.scene {
        let p = p.canonicalize()?;
        let scene = Scene::load(&p)?;
        (
            scene,
            p.parent().context("missing scene root")?.to_owned(),
            ProjectSettings::default(),
        )
    } else {
        (
            playground(),
            std::env::current_dir()?,
            ProjectSettings::default(),
        )
    };
    let mut net = NetPlay::connect(a.addr, &a.room)?;
    if let Some(ticks) = a.ticks {
        let start = Instant::now();
        let mut first = None;
        while start.elapsed() < Duration::from_secs(20) {
            net.pump(&mut scene, a.movement)?;
            if let Some(w) = &net.wire
                && let (Some(id), Some(snap)) = (w.client_id(), w.snapshot())
                && let Some(me) = snap.entities.get(&id)
            {
                let origin = *first.get_or_insert(snap.tick);
                if snap.tick.saturating_sub(origin) >= ticks {
                    println!(
                        "{}",
                        serde_json::json!({"id":id,"tick":snap.tick,"actors":snap.entities.len(),"position":me.position})
                    );
                    return Ok(());
                }
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        bail!("timed out waiting for {ticks} server ticks");
    }
    super::run_windowed(
        format!("Cairn Multiplayer | {}", a.room),
        scene,
        root,
        settings,
        Some(net),
        false,
        Some(false), // Network join keeps native resolution; no DRS flag in join CLI.
    )
}

pub(super) fn camera_for_playground() -> FlyCamera {
    FlyCamera {
        position: Vec3::new(0., 13., 20.),
        pitch: -0.52,
        ..Default::default()
    }
}

#[cfg(test)]
#[path = "net_play_tests.rs"]
mod tests;
