//! Runs Scratch-like block scripts during Play, identically in the editor and the Player.
//!
//! Every script is a cooperative thread. Like in Scratch, a loop runs one round per tick, and
//! ticks come at a fixed 60 Hz, so scripts behave the same at any frame rate.
use cairn_components::comp_blocks::{Arg, Block, Op, Shape};
use cairn_scene::{
    PlayInput,
    prefab::Prefab,
    scene::{Entity, MeshKind, Scene},
};
use glam::Vec3;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    rc::Rc,
};

pub const TICK_HZ: f64 = 60.0;
/// Ticks caught up after a stall; the rest is dropped.
const MAX_TICKS: u32 = 6;
const MAX_CLONES: usize = 300;
const MAX_THREADS: usize = 4096;
/// Blocks one thread may run in a tick without reaching a loop or a wait.
const MAX_BLOCKS: u32 = 10_000;
const MAX_TEXT: usize = 1024;
/// A held key fires its hat again after this many ticks.
const KEY_REPEAT: u32 = 30;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Num(f64),
    Text(String),
    Bool(bool),
}
impl Value {
    pub fn num(&self) -> f64 {
        let v = match self {
            Self::Num(v) => *v,
            Self::Bool(b) => f64::from(u8::from(*b)),
            Self::Text(t) => t.trim().parse().unwrap_or(0.0),
        };
        if v.is_finite() { v } else { 0.0 }
    }
    pub fn truth(&self) -> bool {
        match self {
            Self::Bool(b) => *b,
            Self::Num(v) => *v != 0.0 && !v.is_nan(),
            Self::Text(t) => !matches!(t.to_ascii_lowercase().as_str(), "" | "0" | "false"),
        }
    }
    pub fn text(&self) -> String {
        match self {
            // At most four decimals: scene positions are f32.
            Self::Num(v) => format!("{}", (v * 1e4).round() / 1e4),
            Self::Bool(b) => b.to_string(),
            Self::Text(t) => t.clone(),
        }
    }
    /// Numbers compare as numbers, anything else as text without case.
    fn compare(&self, other: &Self) -> std::cmp::Ordering {
        let number = |v: &Self| match v {
            Self::Text(t) => t.trim().parse::<f64>().ok().filter(|v| v.is_finite()),
            v => Some(v.num()),
        };
        match (number(self), number(other)) {
            (Some(a), Some(b)) => a.total_cmp(&b),
            _ => self.text().to_lowercase().cmp(&other.text().to_lowercase()),
        }
    }
}

/// Effects outside the scene, collected during [`BlockPlay::step`].
#[derive(Debug, Default, PartialEq)]
pub struct BlockEffects {
    /// Lines from `say`, as `object: text`.
    pub said: Vec<String>,
    /// New velocities of rigid bodies.
    pub launches: Vec<(u64, Vec3)>,
}

enum Source {
    Fixed(Value),
    Block(Rc<Node>),
}
struct Node {
    op: Op,
    args: Vec<Source>,
    body: Rc<[Node]>,
    other: Rc<[Node]>,
}
fn compile(blocks: &[Block]) -> Rc<[Node]> {
    blocks.iter().map(compile_block).collect()
}
fn compile_block(block: &Block) -> Node {
    let mut b = block.clone();
    b.repair();
    Node {
        op: b.op,
        args: b
            .args
            .iter()
            .map(|arg| match arg {
                Arg::Empty => Source::Fixed(Value::Bool(false)),
                Arg::Num(v) => Source::Fixed(Value::Num(*v)),
                Arg::Text(t) => Source::Fixed(Value::Text(t.clone())),
                Arg::Block(b) => Source::Block(Rc::new(compile_block(b))),
            })
            .collect(),
        body: compile(&b.body),
        other: compile(&b.other),
    }
}

#[derive(Clone)]
struct Instance {
    /// Stacks starting with a hat. The hat is node 0.
    scripts: Rc<Vec<Rc<[Node]>>>,
    base_scale: Vec3,
    size: f64,
    /// Overlap of each touch hat in the previous tick.
    touching: Vec<bool>,
    clone: bool,
    said: String,
}

struct Frame {
    list: Rc<[Node]>,
    pc: usize,
    /// Rounds left of the `repeat` at `pc`.
    rounds: Option<u32>,
    is_loop: bool,
}
enum Pause {
    None,
    Until(u64),
    Glide {
        from: Vec3,
        to: Vec3,
        start: u64,
        end: u64,
    },
    Threads(Vec<u64>),
}
struct Thread {
    id: u64,
    entity: u64,
    script: usize,
    frames: Vec<Frame>,
    pause: Pause,
}

pub struct BlockPlay {
    instances: BTreeMap<u64, Instance>,
    threads: Vec<Thread>,
    next_thread: u64,
    variables: HashMap<String, Value>,
    tick: u64,
    timer_start: u64,
    remainder: f64,
    held: BTreeMap<String, u32>,
    random: u64,
}
impl Default for BlockPlay {
    fn default() -> Self {
        Self {
            instances: BTreeMap::new(),
            threads: Vec::new(),
            next_thread: 0,
            variables: HashMap::new(),
            tick: 0,
            timer_start: 0,
            remainder: 0.0,
            held: BTreeMap::new(),
            random: 0x9e37_79b9_7f4a_7c15,
        }
    }
}

/// Everything a running block may touch.
struct Stage<'a> {
    scene: &'a mut Scene,
    index: HashMap<u64, usize>,
    dead: BTreeSet<u64>,
    player: Option<u64>,
    /// Broadcasts of this tick, with the thread that waits for the answer.
    messages: Vec<(String, Option<u64>)>,
    spawned: Vec<(u64, u64)>,
    effects: &'a mut BlockEffects,
}
impl Stage<'_> {
    fn entity(&self, id: u64) -> Option<&Entity> {
        (!self.dead.contains(&id)).then_some(())?;
        self.scene.entities.get(*self.index.get(&id)?)
    }
    fn entity_mut(&mut self, id: u64) -> Option<&mut Entity> {
        (!self.dead.contains(&id)).then_some(())?;
        self.scene.entities.get_mut(*self.index.get(&id)?)
    }
    /// Objects meant by a target slot: a special word, else a name, else a tag.
    fn targets(&self, me: u64, name: &str) -> Vec<u64> {
        let alive = |id: &u64| !self.dead.contains(id);
        match name {
            "myself" => return Some(me).into_iter().filter(alive).collect(),
            "player" if self.player.is_some() => {
                return self.player.into_iter().filter(alive).collect();
            }
            _ => {}
        }
        let find = |matches: fn(&Entity, &str) -> bool| {
            let all = self.scene.entities.iter();
            all.filter(|e| e.id != me && matches(e, name))
                .map(|e| e.id)
                .filter(alive)
                .collect::<Vec<_>>()
        };
        let named = find(|e, name| e.name.eq_ignore_ascii_case(name));
        if named.is_empty() {
            find(|e, name| e.tag.eq_ignore_ascii_case(name))
        } else {
            named
        }
    }
    fn nearest(&self, me: u64, name: &str) -> Option<u64> {
        let here = self.scene.world_position(me);
        self.targets(me, name).into_iter().min_by(|&a, &b| {
            let distance = |id| self.scene.world_position(id).distance_squared(here);
            distance(a).total_cmp(&distance(b))
        })
    }
    /// World-space bounds: the collider, else a unit shape, else the standing player.
    fn bounds(&self, id: u64) -> Option<(Vec3, Vec3)> {
        let e = self.entity(id)?;
        let (center, half) = match &e.box_collider {
            Some(c) => (c.center, c.size * 0.5),
            None if e.has_mesh_renderer => {
                let flat = matches!(e.mesh, MeshKind::Plane);
                (
                    Vec3::ZERO,
                    Vec3::new(0.5, if flat { 0.02 } else { 0.5 }, 0.5),
                )
            }
            None if self.player == Some(id) => {
                let eye = self.scene.world_position(id);
                return Some((
                    eye - Vec3::new(0.32, 1.7, 0.32),
                    eye + Vec3::new(0.32, 0.1, 0.32),
                ));
            }
            None => (Vec3::ZERO, Vec3::splat(0.05)),
        };
        let m = self.scene.world_matrix(id);
        let mid = m.transform_point3(center);
        let axis = |v: glam::Vec4, h: f32| v.truncate().abs() * h.abs();
        let reach = axis(m.x_axis, half.x) + axis(m.y_axis, half.y) + axis(m.z_axis, half.z);
        Some((mid - reach, mid + reach))
    }
    /// Resting contact counts, so the boxes grow by a small margin.
    fn touching(&self, me: u64, name: &str) -> bool {
        let Some((min, max)) = self.bounds(me) else {
            return false;
        };
        self.targets(me, name).into_iter().any(|id| {
            let near =
                |(a, b): (Vec3, Vec3)| (a - 0.03).cmple(max).all() && (b + 0.03).cmpge(min).all();
            id != me && self.bounds(id).is_some_and(near)
        })
    }
    fn place(&mut self, id: u64, position: Vec3) {
        if position.is_finite()
            && position.abs().max_element() < 1e6
            && let Some(e) = self.entity_mut(id)
        {
            e.position = position;
        }
    }
    /// Moves to a world point although positions are stored relative to the parent.
    fn place_world(&mut self, id: u64, point: Vec3) {
        let parent = self.entity(id).and_then(|e| e.parent_id);
        let local = parent.map_or(point, |p| {
            self.scene.world_matrix(p).inverse().transform_point3(point)
        });
        self.place(id, local);
    }
}

fn axis(name: &str) -> usize {
    match name {
        "x" => 0,
        "z" => 2,
        _ => 1,
    }
}
/// Models face +Z like glTF. Cameras look along +X at zero yaw.
fn forward(e: &Entity) -> Vec3 {
    if e.camera_component.is_some() {
        let yaw = e.rotation_deg.y.to_radians();
        return Vec3::new(yaw.cos(), 0.0, yaw.sin());
    }
    e.model_matrix()
        .transform_vector3(Vec3::Z)
        .normalize_or_zero()
}

impl BlockPlay {
    /// Makes `pick random` differ between plays. Without it every run repeats exactly.
    pub fn randomize(&mut self) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        self.random ^= now.map_or(1, |t| t.as_nanos() as u64);
        self.random = self.random.max(1);
    }
    pub fn variable(&self, name: &str) -> Option<&Value> {
        self.variables.get(name)
    }
    /// Runs the ticks due after `input.dt`. `keys` holds names from `comp_blocks::KEYS`;
    /// movement flags of `input` also count as their default keys.
    pub fn step(
        &mut self,
        scene: &mut Scene,
        player: Option<u64>,
        input: &PlayInput,
        keys: &HashSet<String>,
    ) -> BlockEffects {
        let mut effects = BlockEffects::default();
        if self.instances.is_empty() && !scene.entities.iter().any(|e| e.blocks.is_some()) {
            return effects;
        }
        let mut down = keys.iter().map(String::as_str).collect::<BTreeSet<_>>();
        for (on, key) in [
            (input.forward, "W"),
            (input.backward, "S"),
            (input.left, "A"),
            (input.right, "D"),
            (input.jump, "Space"),
        ] {
            if on {
                down.insert(key);
            }
        }
        self.remainder += f64::from(input.dt.clamp(0.0, 1.0)) * TICK_HZ;
        // Frame times such as 1/60 are not exact in binary.
        let due = (self.remainder + 1e-4).floor().max(0.0);
        self.remainder = (self.remainder - due).max(0.0);
        for _ in 0..(due as u32).min(MAX_TICKS) {
            self.run_tick(scene, player, &down, &mut effects);
        }
        effects
    }

    fn run_tick(
        &mut self,
        scene: &mut Scene,
        player: Option<u64>,
        down: &BTreeSet<&str>,
        effects: &mut BlockEffects,
    ) {
        self.tick += 1;
        self.held.retain(|key, _| down.contains(key.as_str()));
        for key in down {
            *self.held.entry((*key).to_owned()).or_insert(0) += 1;
        }
        let index: HashMap<u64, usize> = scene
            .entities
            .iter()
            .enumerate()
            .map(|(i, e)| (e.id, i))
            .collect();
        self.instances.retain(|id, _| index.contains_key(id));
        let mut stage = Stage {
            index,
            dead: BTreeSet::new(),
            player,
            messages: Vec::new(),
            spawned: Vec::new(),
            effects,
            scene,
        };
        // Also picks up objects created by spawners and C# scripts.
        let mut started = Vec::new();
        for e in &stage.scene.entities {
            let Some(blocks) = e.blocks.as_ref().filter(|b| b.enabled) else {
                continue;
            };
            if self.instances.contains_key(&e.id) {
                continue;
            }
            let scripts: Vec<_> = blocks
                .stacks
                .iter()
                .filter(|s| {
                    s.blocks
                        .first()
                        .is_some_and(|b| b.op.spec().shape == Shape::Hat)
                })
                .map(|s| compile(&s.blocks))
                .collect();
            started.push((e.id, scripts, e.scale));
        }
        for (id, scripts, base_scale) in started {
            let instance = Instance {
                touching: vec![false; scripts.len()],
                scripts: Rc::new(scripts),
                base_scale,
                size: 100.0,
                clone: false,
                said: String::new(),
            };
            self.instances.insert(id, instance);
            self.fire(|node, _| node.op == Op::WhenStart, Some(id), false);
        }
        self.fire_hats(&stage);

        let mut threads = std::mem::take(&mut self.threads);
        let mut alive = threads.iter().map(|t| t.id).collect::<HashSet<_>>();
        let mut stopped: Vec<(u64, u64)> = Vec::new();
        let mut stop_all = false;
        for thread in &mut threads {
            let skip = stop_all
                || stage.dead.contains(&thread.entity)
                || stopped
                    .iter()
                    .any(|&(e, keep)| e == thread.entity && keep != thread.id);
            let flow = if skip || !self.instances.contains_key(&thread.entity) {
                Flow::Done
            } else {
                self.run(thread, &mut stage, &alive)
            };
            match flow {
                Flow::Yield => continue,
                Flow::Done => {}
                Flow::StopOthers => {
                    stopped.push((thread.entity, thread.id));
                    continue;
                }
                Flow::StopAll => stop_all = true,
            }
            thread.frames.clear();
            alive.remove(&thread.id);
        }
        // Threads that already ran before a stop still have to end.
        threads.retain(|t| {
            !t.frames.is_empty()
                && !stop_all
                && !stage.dead.contains(&t.entity)
                && !stopped
                    .iter()
                    .any(|&(e, keep)| e == t.entity && keep != t.id)
        });
        self.threads = threads;
        for (message, waiting) in std::mem::take(&mut stage.messages) {
            let ids = self.receive(&message);
            if let Some(t) = self.threads.iter_mut().find(|t| Some(t.id) == waiting) {
                t.pause = Pause::Threads(ids);
            }
        }
        for (source, id) in std::mem::take(&mut stage.spawned) {
            if let Some(mut instance) = self.instances.get(&source).cloned() {
                instance.clone = true;
                instance.touching.fill(false);
                self.instances.insert(id, instance);
                self.fire(|node, _| node.op == Op::WhenClone, Some(id), false);
            }
        }
        for id in std::mem::take(&mut stage.dead) {
            stage.scene.delete_entity_recursive(id);
        }
    }

    fn fire_hats(&mut self, stage: &Stage<'_>) {
        let held = std::mem::take(&mut self.held);
        self.fire(
            |node, _| {
                let Some(Source::Fixed(Value::Text(key))) = node.args.first() else {
                    return false;
                };
                let pressed = |&t: &u32| t == 1 || (t > KEY_REPEAT && t % 2 == 0);
                node.op == Op::WhenKey
                    && match key.as_str() {
                        "any" => held.values().any(pressed),
                        key => held.get(key).is_some_and(pressed),
                    }
            },
            None,
            false,
        );
        self.held = held;
        let mut entered = Vec::new();
        for (&id, instance) in &mut self.instances {
            for (i, script) in instance.scripts.iter().enumerate() {
                if script[0].op != Op::WhenTouch {
                    continue;
                }
                let name = match script[0].args.first() {
                    Some(Source::Fixed(Value::Text(name))) => name.as_str(),
                    _ => continue,
                };
                let now = stage.touching(id, name);
                if now && !instance.touching[i] {
                    entered.push((id, i));
                }
                instance.touching[i] = now;
            }
        }
        for (id, script) in entered {
            self.start(id, script, true);
        }
    }

    /// Starts the scripts of one or all objects whose hat matches.
    fn fire(
        &mut self,
        matches: impl Fn(&Node, u64) -> bool,
        only: Option<u64>,
        restart: bool,
    ) -> Vec<u64> {
        let mut found = Vec::new();
        for (&id, instance) in &self.instances {
            if only.is_some_and(|o| o != id) {
                continue;
            }
            for (i, script) in instance.scripts.iter().enumerate() {
                if matches(&script[0], id) {
                    found.push((id, i));
                }
            }
        }
        found
            .into_iter()
            .filter_map(|(id, i)| self.start(id, i, restart))
            .collect()
    }
    fn receive(&mut self, message: &str) -> Vec<u64> {
        let matches = |node: &Node, _| {
            node.op == Op::WhenMessage
                && matches!(node.args.first(), Some(Source::Fixed(v))
                    if v.text().eq_ignore_ascii_case(message))
        };
        self.fire(matches, None, true)
    }
    fn start(&mut self, entity: u64, script: usize, restart: bool) -> Option<u64> {
        let list = self.instances.get(&entity)?.scripts.get(script)?.clone();
        let running = self
            .threads
            .iter()
            .position(|t| t.entity == entity && t.script == script);
        match running {
            Some(_) if !restart => return None,
            Some(i) => _ = self.threads.remove(i),
            None if self.threads.len() >= MAX_THREADS => return None,
            None => {}
        }
        self.next_thread += 1;
        self.threads.push(Thread {
            id: self.next_thread,
            entity,
            script,
            frames: vec![Frame {
                list,
                pc: 1,
                rounds: None,
                is_loop: false,
            }],
            pause: Pause::None,
        });
        Some(self.next_thread)
    }

    fn run(&mut self, t: &mut Thread, stage: &mut Stage<'_>, alive: &HashSet<u64>) -> Flow {
        match &t.pause {
            Pause::None => {}
            Pause::Until(end) if self.tick < *end => return Flow::Yield,
            Pause::Glide {
                from,
                to,
                start,
                end,
            } => {
                let done = (self.tick - start) as f32 / (end - start).max(1) as f32;
                stage.place(t.entity, from.lerp(*to, done.min(1.0)));
                if self.tick < *end {
                    return Flow::Yield;
                }
            }
            Pause::Threads(ids) => {
                if ids.iter().any(|id| alive.contains(id)) {
                    return Flow::Yield;
                }
            }
            Pause::Until(_) => {}
        }
        t.pause = Pause::None;
        for _ in 0..MAX_BLOCKS {
            let Some(frame) = t.frames.last_mut() else {
                return Flow::Done;
            };
            let list = frame.list.clone();
            let Some(node) = list.get(frame.pc) else {
                let ended = t.frames.pop().expect("just read");
                if ended.is_loop {
                    return Flow::Yield;
                }
                continue;
            };
            let arg = |play: &mut Self, stage: &Stage<'_>, i| play.eval(node, i, t.entity, stage);
            // Loops keep `pc` on themselves until they finish.
            let again = match node.op {
                Op::Forever => true,
                Op::RepeatUntil => !arg(self, stage, 0).truth(),
                Op::Repeat => {
                    let left = match frame.rounds {
                        Some(left) => left,
                        None => arg(self, stage, 0).num().round().clamp(0.0, 1e9) as u32,
                    };
                    frame.rounds = left.checked_sub(1);
                    left > 0
                }
                Op::WaitUntil => {
                    if !arg(self, stage, 0).truth() {
                        return Flow::Yield;
                    }
                    false
                }
                _ => false,
            };
            if again {
                t.frames.push(Frame {
                    list: node.body.clone(),
                    pc: 0,
                    rounds: None,
                    is_loop: true,
                });
                continue;
            }
            frame.rounds = None;
            frame.pc += 1;
            match node.op {
                Op::If | Op::IfElse => {
                    let list = if arg(self, stage, 0).truth() {
                        &node.body
                    } else {
                        &node.other
                    };
                    t.frames.push(Frame {
                        list: list.clone(),
                        pc: 0,
                        rounds: None,
                        is_loop: false,
                    });
                }
                Op::Wait => {
                    let ticks = (arg(self, stage, 0).num().clamp(0.0, 1e6) * TICK_HZ).round();
                    t.pause = Pause::Until(self.tick + (ticks as u64).max(1));
                    return Flow::Yield;
                }
                Op::Glide => {
                    let [secs, x, y, z] = [0, 1, 2, 3].map(|i| arg(self, stage, i).num());
                    let Some(e) = stage.entity(t.entity) else {
                        return Flow::Done;
                    };
                    t.pause = Pause::Glide {
                        from: e.position,
                        to: Vec3::new(x as f32, y as f32, z as f32),
                        start: self.tick,
                        end: self.tick + ((secs.clamp(0.0, 1e6) * TICK_HZ).round() as u64).max(1),
                    };
                    return Flow::Yield;
                }
                Op::BroadcastWait => {
                    let message = arg(self, stage, 0).text();
                    stage.messages.push((message, Some(t.id)));
                    return Flow::Yield;
                }
                Op::Stop => {
                    return match arg(self, stage, 0).text().as_str() {
                        "everything" => Flow::StopAll,
                        "my other scripts" => Flow::StopOthers,
                        _ => Flow::Done,
                    };
                }
                Op::Delete => {
                    // The Player has to stay: it carries the camera.
                    if stage.player != Some(t.entity) {
                        stage.dead.insert(t.entity);
                    }
                    return Flow::Done;
                }
                _ => {
                    let args: Vec<_> = (0..node.args.len()).map(|i| arg(self, stage, i)).collect();
                    self.act(node.op, &args, t.entity, stage);
                }
            }
        }
        Flow::Yield
    }

    /// Commands that finish at once.
    fn act(&mut self, op: Op, args: &[Value], me: u64, stage: &mut Stage<'_>) {
        let num = |i: usize| args.get(i).map_or(0.0, Value::num);
        let text = |i: usize| args.get(i).map_or_else(String::new, Value::text);
        let point = || Vec3::new(num(0) as f32, num(1) as f32, num(2) as f32);
        let Some(e) = stage.entity(me) else { return };
        let mut position = e.position;
        match op {
            Op::Move => stage.place(me, position + forward(e) * num(0) as f32),
            Op::ChangeAxis => {
                position[axis(&text(0))] += num(1) as f32;
                stage.place(me, position);
            }
            Op::SetAxis => {
                position[axis(&text(0))] = num(1) as f32;
                stage.place(me, position);
            }
            Op::GoTo => stage.place(me, point()),
            Op::GoToTarget => {
                if let Some(id) = stage.nearest(me, &text(0)) {
                    stage.place_world(me, stage.scene.world_position(id));
                }
            }
            Op::Turn => {
                if let Some(e) = stage.entity_mut(me) {
                    let angle = &mut e.rotation_deg[axis(&text(0))];
                    *angle = ((f64::from(*angle) + num(1)) % 360.0) as f32;
                }
            }
            Op::PointAt => {
                if let Some(id) = stage.nearest(me, &text(0)) {
                    let to = stage.scene.world_position(id) - stage.scene.world_position(me);
                    let camera = e.camera_component.is_some();
                    let yaw = if camera {
                        to.z.atan2(to.x)
                    } else {
                        to.x.atan2(to.z)
                    };
                    if to.x.abs() + to.z.abs() > 1e-5
                        && let Some(e) = stage.entity_mut(me)
                    {
                        e.rotation_deg.y = yaw.to_degrees();
                    }
                }
            }
            Op::Push => {
                if e.rigidbody.is_some() {
                    let v = point().clamp(Vec3::splat(-1000.0), Vec3::splat(1000.0));
                    stage.effects.launches.push((me, v));
                }
            }
            Op::Say => {
                let line: String = text(0).chars().take(MAX_TEXT).collect();
                let line = format!("{}: {line}", e.name);
                // `forever say` must not flood the console.
                if let Some(instance) = self.instances.get_mut(&me)
                    && instance.said != line
                {
                    instance.said.clone_from(&line);
                    stage.effects.said.push(line);
                }
            }
            Op::Show | Op::Hide => {
                if let Some(e) = stage.entity_mut(me) {
                    e.visible = op == Op::Show;
                }
            }
            Op::SetSize | Op::ChangeSize => {
                if let Some(instance) = self.instances.get_mut(&me) {
                    let old = if op == Op::SetSize {
                        0.0
                    } else {
                        instance.size
                    };
                    instance.size = (old + num(0)).clamp(1.0, 10_000.0);
                    let scale = instance.base_scale * (instance.size / 100.0) as f32;
                    if let Some(e) = stage.entity_mut(me) {
                        e.scale = scale;
                    }
                }
            }
            Op::SetColor => {
                if let Some(e) = stage.entity_mut(me) {
                    e.color = [0, 1, 2].map(|i| num(i).clamp(0.0, 1.0) as f32);
                }
            }
            Op::SetOpacity => {
                if let Some(e) = stage.entity_mut(me) {
                    e.opacity = (num(0) / 100.0).clamp(0.0, 1.0) as f32;
                }
            }
            Op::Broadcast => stage.messages.push((text(0), None)),
            Op::Clone => {
                let clones = self.instances.values().filter(|i| i.clone).count();
                if clones + stage.spawned.len() >= MAX_CLONES {
                    return;
                }
                let Some(source) = stage.nearest(me, &text(0)) else {
                    return;
                };
                let Some(e) = stage.entity(source) else {
                    return;
                };
                let (name, parent) = (e.name.clone(), e.parent_id);
                let before = stage.scene.entities.len();
                let copy = Prefab::from_scene(stage.scene, source, "");
                let Some(id) = copy.and_then(|c| c.instantiate(stage.scene, parent, Vec3::ZERO))
                else {
                    return;
                };
                for (i, e) in stage.scene.entities.iter_mut().enumerate().skip(before) {
                    stage.index.insert(e.id, i);
                    e.camera_component = None;
                    if e.id == id {
                        e.name.clone_from(&name);
                    }
                }
                stage.spawned.push((source, id));
            }
            Op::ChangeHealth => {
                if let Some(id) = stage.nearest(me, &text(0))
                    && let Some(health) = stage.entity_mut(id).and_then(|e| e.health.as_mut())
                {
                    let hp = f64::from(health.hp) + num(1);
                    health.hp = hp.clamp(0.0, f64::from(health.max_hp.max(0.0))) as f32;
                }
            }
            Op::ResetTimer => self.timer_start = self.tick,
            Op::SetVariable => _ = self.variables.insert(text(0), args[1].clone()),
            Op::ChangeVariable => {
                let name = text(0);
                let old = self.variables.get(&name).map_or(0.0, Value::num);
                self.variables.insert(name, Value::Num(old + num(1)));
            }
            _ => {}
        }
    }

    fn eval(&mut self, node: &Node, i: usize, me: u64, stage: &Stage<'_>) -> Value {
        let block = match node.args.get(i) {
            Some(Source::Fixed(v)) => return v.clone(),
            Some(Source::Block(b)) => b.clone(),
            None => return Value::Num(0.0),
        };
        // `and` / `or` skip the right side when the left one decides.
        let first = self.eval(&block, 0, me, stage);
        match block.op {
            Op::And if !first.truth() => return Value::Bool(false),
            Op::Or if first.truth() => return Value::Bool(true),
            _ => {}
        }
        let second = self.eval(&block, 1, me, stage);
        let (a, b) = (first.num(), second.num());
        let e = stage.entity(me);
        let number = match block.op {
            Op::Add => a + b,
            Op::Subtract => a - b,
            Op::Multiply => a * b,
            Op::Divide => a / b,
            Op::Modulo => a - b * (a / b).floor(),
            Op::Round => a.round(),
            Op::Math => match first.text().as_str() {
                "abs" => b.abs(),
                "floor" => b.floor(),
                "ceiling" => b.ceil(),
                "sqrt" => b.sqrt(),
                "sin" => b.to_radians().sin(),
                "cos" => b.to_radians().cos(),
                _ => b.to_radians().tan(),
            },
            Op::Random => self.pick(a.min(b), a.max(b)),
            Op::Greater => return Value::Bool(first.compare(&second).is_gt()),
            Op::Less => return Value::Bool(first.compare(&second).is_lt()),
            Op::Equal => return Value::Bool(first.compare(&second).is_eq()),
            Op::And | Op::Or => return Value::Bool(second.truth()),
            Op::Not => return Value::Bool(!first.truth()),
            Op::Join => {
                let both = first.text() + &second.text();
                return Value::Text(both.chars().take(MAX_TEXT).collect());
            }
            Op::Variable => {
                let value = self.variables.get(&first.text());
                return value.cloned().unwrap_or(Value::Num(0.0));
            }
            Op::Position => e.map_or(0.0, |e| e.position[axis(&first.text())].into()),
            Op::Angle => e.map_or(0.0, |e| e.rotation_deg[axis(&first.text())].into()),
            Op::Size => self.instances.get(&me).map_or(100.0, |i| i.size),
            Op::Touching => return Value::Bool(stage.touching(me, &first.text())),
            Op::KeyDown => {
                let key = first.text();
                let any = key == "any" && !self.held.is_empty();
                return Value::Bool(any || self.held.contains_key(&key));
            }
            Op::Distance => stage.nearest(me, &first.text()).map_or(0.0, |id| {
                let here = stage.scene.world_position(me);
                stage.scene.world_position(id).distance(here).into()
            }),
            Op::Health => stage
                .nearest(me, &first.text())
                .and_then(|id| stage.entity(id)?.health.as_ref())
                .map_or(0.0, |h| h.hp.into()),
            Op::Timer => (self.tick - self.timer_start) as f64 / TICK_HZ,
            _ => 0.0,
        };
        // Division by zero and the like count as zero.
        Value::Num(if number.is_finite() { number } else { 0.0 })
    }
    /// Whole numbers between whole bounds, fractions otherwise, like Scratch.
    fn pick(&mut self, low: f64, high: f64) -> f64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        let unit = (self.random >> 11) as f64 / (1u64 << 53) as f64;
        if low.fract() == 0.0 && high.fract() == 0.0 {
            (low + (unit * (high - low + 1.0)).floor()).min(high)
        } else {
            low + unit * (high - low)
        }
    }
}

enum Flow {
    Yield,
    Done,
    StopOthers,
    StopAll,
}

#[cfg(test)]
#[path = "block_play_tests.rs"]
mod tests;
