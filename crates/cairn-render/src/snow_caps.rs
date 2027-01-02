//! Lying snow with real thickness. Every object that is open to the sky gets a soft cap, which is
//! built from its height map on a thread of its own and drawn like any other model.
use crate::{
    cover::{self, Footprint, Mesh, OPEN, Solid},
    gltf_import::{ImportedMesh, MeshPart, import_gltf_file},
    gltf_loader::GltfPbrMetallicRoughness,
    mesh::Vertex,
};
use cairn_scene::{Entity, MeshKind, Scene, Snow};
use glam::{Mat3, Mat4, Vec2, Vec3, Vec3Swizzles};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

/// Tag of the entities that are snow themselves.
pub(crate) const TAG: &str = "Snow";
const ID: u64 = 1 << 62;
/// The two meshes that the physics of the snow shapes around the viewer.
pub(crate) const NEAR_ID: u64 = (1 << 62) - 1;
pub(crate) const MID_ID: u64 = (1 << 62) - 2;
/// Cells along the longer side of a cap at most.
const SIDE: f32 = 260.0;
const BACKDROP: f32 = 400.0;
/// Surfaces of at least this many square meters give way below feet and objects.
const WALKABLE: f32 = 60.0;
/// The same for the ground of a scene, which everything else stands on.
const GROUND_SIDE: f32 = 520.0;
/// Objects keep still this long before their snow is built anew.
const REST: Duration = Duration::from_millis(220);

/// What may lie on the surface of an object itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Exposure {
    /// Leaves and blades are too fine for a cap.
    pub lying: bool,
    pub frost: bool,
}

struct Item {
    id: u64,
    path: Option<String>,
    world: Mat4,
}

struct Job {
    root: PathBuf,
    epoch: u64,
    snow: Snow,
    items: Vec<Item>,
}

/// Lying snow on a large surface, as heights in the world.
pub(crate) struct Ground {
    pub low: Vec2,
    pub cell: f32,
    pub size: [usize; 2],
    /// Height of the surface below and of the snow on it. Without snow both are `OPEN`.
    pub base: Vec<f32>,
    pub top: Vec<f32>,
    /// The cap as it was built, and how many of its points are lying snow and not loose lumps.
    pub vertices: Vec<Vertex>,
    pub lying: usize,
    pub origin: Vec3,
}

impl Ground {
    /// Height of the surface and thickness of the snow at a point, if any lies there.
    pub fn at(&self, p: Vec2) -> Option<Vec2> {
        let q = (p - self.low) / self.cell - 0.5;
        let i = q.floor();
        if i.x < 0.0 || i.y < 0.0 {
            return None;
        }
        let (x, z) = (i.x as usize, i.y as usize);
        if x + 1 >= self.size[0] || z + 1 >= self.size[1] {
            return None;
        }
        let f = q - i;
        let k = z * self.size[0] + x;
        let corners = [k, k + 1, k + self.size[0], k + self.size[0] + 1];
        if corners.iter().any(|&c| self.top[c] <= OPEN) {
            return None;
        }
        let mix = |v: &[f32]| {
            let [a, b, c, d] = corners.map(|i| v[i]);
            (a * (1.0 - f.x) + b * f.x) * (1.0 - f.y) + (c * (1.0 - f.x) + d * f.x) * f.y
        };
        let base = mix(&self.base);
        Some(Vec2::new(base, mix(&self.top) - base))
    }
}

struct Built {
    id: u64,
    ground: Option<Arc<Ground>>,
    linear: Mat3,
    hash: u64,
    exposure: Exposure,
    /// Absent if it is the same as before.
    mesh: Option<ImportedMesh>,
    empty: bool,
}

struct Cap {
    ground: Option<Arc<Ground>>,
    linear: Mat3,
    hash: u64,
    exposure: Exposure,
    empty: bool,
}

pub(crate) struct SnowCaps {
    jobs: Sender<Job>,
    done: Receiver<Vec<Built>>,
    /// Fingerprint of the objects in the last job.
    asked: u64,
    seen: u64,
    changed: Instant,
    working: bool,
    caps: HashMap<u64, Cap>,
}

impl Default for SnowCaps {
    fn default() -> Self {
        let (jobs, work) = channel::<Job>();
        let (send, done) = channel();
        std::thread::spawn(move || {
            let mut cook = Cook::default();
            while let Ok(mut job) = work.recv() {
                while let Ok(newer) = work.try_recv() {
                    job = newer;
                }
                if send.send(cook.run(&job)).is_err() {
                    return;
                }
            }
        });
        Self {
            jobs,
            done,
            asked: 0,
            seen: 0,
            changed: Instant::now(),
            working: false,
            caps: HashMap::new(),
        }
    }
}

impl SnowCaps {
    /// The large snow surfaces with the ids of their objects.
    pub fn grounds(&self) -> impl Iterator<Item = (u64, &Arc<Ground>)> {
        self.caps
            .iter()
            .filter_map(|(id, c)| Some((*id, c.ground.as_ref()?)))
    }

    /// Bits for `snow_layer` in snow.wgsl. Nothing lies on an object until it is known.
    pub fn flags(&self, entity: &Entity) -> f32 {
        if entity.tag == TAG {
            let trodden = entity.id == NEAR_ID || entity.id == MID_ID;
            return if trodden { 192.0 } else { 64.0 };
        }
        let e = self.caps.get(&entity.id).map(|c| c.exposure);
        let e = e.unwrap_or_default();
        f32::from(u8::from(e.lying) * 16 + u8::from(e.frost) * 32)
    }

    /// Returns the meshes to install and the scene with its snow. `wait` is for stills.
    pub fn update(
        &mut self,
        scene: &Scene,
        root: &std::path::Path,
        epoch: u64,
        wait: bool,
    ) -> (Vec<(String, ImportedMesh)>, Scene) {
        let snow = scene.snow.unwrap_or_default().bounded();
        let solids = cover::solids(
            scene,
            |id| scene.is_effectively_visible(id),
            |id| scene.world_matrix(id),
        );
        let mut h = DefaultHasher::new();
        epoch.hash(&mut h);
        [snow.amount, snow.depth].map(f32::to_bits).hash(&mut h);
        for s in &solids {
            (s.id, &s.path).hash(&mut h);
            s.world.to_cols_array().map(f32::to_bits).hash(&mut h);
        }
        let now = h.finish();
        if now != self.seen {
            (self.seen, self.changed) = (now, Instant::now());
        }
        let rested = wait || self.caps.is_empty() || self.changed.elapsed() > REST;
        if now != self.asked && rested && (wait || !self.working) {
            let items = solids
                .iter()
                .map(|s| Item {
                    id: s.id,
                    path: s.path.clone(),
                    world: s.world,
                })
                .collect();
            let job = Job {
                root: root.to_owned(),
                epoch,
                snow,
                items,
            };
            self.working = self.jobs.send(job).is_ok();
            self.asked = now;
        }
        let mut meshes = Vec::new();
        while self.working {
            let built = if wait {
                self.done.recv().ok()
            } else {
                self.done.try_recv().ok()
            };
            let Some(built) = built else { break };
            self.working = false;
            self.caps.retain(|id, _| built.iter().any(|b| b.id == *id));
            for b in built {
                if let Some(mesh) = b.mesh {
                    meshes.push((path(b.id), mesh));
                }
                // An unchanged cap is not sent again, and neither is its ground.
                let known = self.caps.remove(&b.id).and_then(|c| c.ground);
                let cap = Cap {
                    ground: b.ground.or(known),
                    linear: b.linear,
                    hash: b.hash,
                    exposure: b.exposure,
                    empty: b.empty,
                };
                log::trace!("snow on {}: {:x}", b.id, cap.hash);
                self.caps.insert(b.id, cap);
            }
        }
        (meshes, self.cover(scene, &solids))
    }

    fn cover(&self, scene: &Scene, solids: &[Solid]) -> Scene {
        let mut out = scene.clone();
        for s in solids {
            let Some(cap) = self.caps.get(&s.id).filter(|c| !c.empty) else {
                continue;
            };
            // A cap follows a moved object, but not a turned one.
            if !cap.linear.abs_diff_eq(Mat3::from_mat4(s.world), 1e-3) {
                continue;
            }
            let origin = s.world.w_axis.truncate();
            out.entities.push(piece(ID | s.id, s.id, origin));
        }
        out
    }
}

/// An entity that shows the snow mesh with the number `mesh`.
pub(crate) fn piece(id: u64, mesh: u64, origin: Vec3) -> Entity {
    let mut e = Entity::new(id, TAG, origin, MeshKind::Cube);
    e.mesh_path = Some(path(mesh));
    e.tag = TAG.into();
    e.has_mesh_renderer = true;
    e.is_static = true;
    e.color = [1.0; 3];
    e.roughness = 0.85;
    e.metallic = 0.0;
    e
}

pub(crate) fn path(id: u64) -> String {
    format!("snow:{id}")
}

#[derive(Default)]
struct Cook {
    epoch: u64,
    /// Points of each model with whether it consists of fine leaves.
    meshes: HashMap<String, Option<(Mesh, bool)>>,
    prints: HashMap<u64, Arc<Footprint>>,
    hashes: HashMap<u64, u64>,
}

struct Place {
    print: Arc<Footprint>,
    mesh: Mesh,
    linear: Mat3,
    origin: Vec3,
    low: Vec3,
    high: Vec3,
}

impl Cook {
    fn run(&mut self, job: &Job) -> Vec<Built> {
        if self.epoch != job.epoch {
            self.epoch = job.epoch;
            self.meshes.clear();
            self.prints.clear();
        }
        let mut places = Vec::new();
        let mut used = Vec::new();
        for item in &job.items {
            let Some((mesh, leafy)) = self.mesh(job, item.path.as_deref()) else {
                continue;
            };
            let linear = Mat3::from_mat4(item.world);
            let (low, high) = mesh
                .0
                .iter()
                .map(|p| linear * *p)
                .fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(p), b.max(p)));
            let extent = (high - low).xz().max_element();
            // Scenery on the horizon brings its own winter.
            if !extent.is_finite() || mesh.1.is_empty() || extent > BACKDROP {
                continue;
            }
            let side = if extent > 25.0 { GROUND_SIDE } else { SIDE };
            let cell = (extent / side).clamp(0.014, 0.7).max(extent / 1000.0);
            let mut h = DefaultHasher::new();
            item.path.hash(&mut h);
            linear.to_cols_array().map(f32::to_bits).hash(&mut h);
            let key = h.finish();
            let print = self.prints.entry(key).or_insert_with(|| {
                Arc::new(cover::footprint(key, &mesh, linear, Vec2::splat(cell)))
            });
            used.push(key);
            let origin = item.world.w_axis.truncate();
            places.push((
                item.id,
                linear,
                leafy,
                cell,
                Place {
                    print: print.clone(),
                    mesh: mesh.clone(),
                    linear,
                    origin,
                    low: low + origin,
                    high: high + origin,
                },
            ));
        }
        self.prints.retain(|k, _| used.contains(k));
        let caps = crate::parallel::map(&places, 4, |(id, linear, leafy, cell, place)| {
            let above: Vec<(&Place, f32)> = places
                .iter()
                .filter(|(other, _, other_leafy, _, p)| {
                    // Snow falls through leaves.
                    other != id
                        && !other_leafy
                        && p.high.y > place.low.y + 0.05
                        && p.low.xz().cmple(place.high.xz()).all()
                        && p.high.xz().cmpge(place.low.xz()).all()
                })
                .map(|(_, _, _, cell, p)| (p, *cell))
                .collect();
            let (mut skin, open) = if *leafy {
                (pads(place, job.snow, *id), 1.0)
            } else {
                cap(place, *cell, &above, job.snow)
            };
            let size = place.high - place.low;
            let exposure = Exposure {
                lying: *leafy,
                // Walls stay bare. Frost is for what stands alone in the wind.
                frost: !leafy && open > 0.15 && size.xz().max_element() < 4.5,
            };
            if exposure.frost {
                rime(&mut skin, place, job.snow, *id);
            }
            let heights = skin.ground.take();
            let lying = skin.lying;
            let mesh = skin.finish();
            let ground = heights.zip(mesh.as_ref()).map(|((base, top), m)| {
                Arc::new(Ground {
                    low: place.print.low + place.origin.xz(),
                    cell: *cell,
                    size: place.print.size,
                    base,
                    top,
                    vertices: m.vertices.clone(),
                    lying,
                    origin: place.origin,
                })
            });
            let mut h = DefaultHasher::new();
            if let Some(m) = &mesh {
                bytemuck::cast_slice::<_, u8>(&m.vertices).hash(&mut h);
                m.indices.len().hash(&mut h);
            }
            Built {
                id: *id,
                ground,
                linear: *linear,
                hash: h.finish(),
                exposure,
                empty: mesh.is_none(),
                mesh,
            }
        });
        let old = std::mem::take(&mut self.hashes);
        caps.into_iter()
            .map(|mut c| {
                if old.get(&c.id) == Some(&c.hash) {
                    c.mesh = None;
                    c.ground = None;
                }
                self.hashes.insert(c.id, c.hash);
                c
            })
            .collect()
    }

    fn mesh(&mut self, job: &Job, path: Option<&str>) -> Option<(Mesh, bool)> {
        let Some(path) = path else {
            let (vertices, indices) = crate::mesh::unit_cube_geometry();
            let points = vertices.iter().map(|v| Vec3::from(v.position)).collect();
            let indices = indices.iter().map(|&i| u32::from(i)).collect();
            return Some((Arc::new((points, indices)), false));
        };
        if let Some(Some(known)) = self.meshes.get(path) {
            return Some(known.clone());
        }
        // A model that is still being made has no file yet, and is asked for again later.
        let mesh = import_gltf_file(&job.root.join(path)).ok().map(|m| {
            let cut: u32 = m
                .parts
                .iter()
                .filter(|p| p.cutoff > 0.0 || p.transmission[3] > 0.0)
                .map(|p| p.indices.len() as u32)
                .sum();
            let points = m.vertices.iter().map(|v| Vec3::from(v.position)).collect();
            let leafy = cut as usize * 3 > m.indices.len();
            (Arc::new((points, m.indices)), leafy)
        });
        self.meshes.insert(path.to_owned(), mesh.clone());
        mesh
    }
}

fn hash(x: i32, z: i32) -> f32 {
    let mut v = (x as u32).wrapping_mul(0x9E37_79B1) ^ (z as u32).wrapping_mul(0x85EB_CA77);
    v = (v ^ (v >> 15)).wrapping_mul(0x2C1B_3C6D);
    v = (v ^ (v >> 12)).wrapping_mul(0x297A_2D39);
    (v ^ (v >> 15)) as f32 / u32::MAX as f32
}

fn noise(p: Vec2) -> f32 {
    let i = p.floor();
    let f = p - i;
    let w = f * f * (3.0 - 2.0 * f);
    let (x, z) = (i.x as i32, i.y as i32);
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    mix(
        mix(hash(x, z), hash(x + 1, z), w.x),
        mix(hash(x, z + 1), hash(x + 1, z + 1), w.x),
        w.y,
    )
}

/// Snow on one object, relative to its origin, and the share of its top that is open to the sky.
fn cap(place: &Place, cell: f32, above: &[(&Place, f32)], snow: Snow) -> (Skin, f32) {
    let f = &*place.print;
    let [w, d] = f.size;
    let middle = |x: usize, z: usize| f.low + (Vec2::new(x as f32, z as f32) + 0.5) * cell;
    let own = |x: i32, z: i32| -> f32 {
        if x < 0 || z < 0 || x >= w as i32 || z >= d as i32 {
            OPEN
        } else {
            f.heights[z as usize * w + x as usize]
        }
    };
    let base = place.origin;
    let mut ground = vec![OPEN; w * d];
    let mut stands = vec![false; w * d];
    let mut traces = vec![false; w * d];
    let (mut all, mut open) = (0usize, 0usize);
    for z in 0..d {
        for x in 0..w {
            let h = f.heights[z * w + x];
            if h <= OPEN {
                continue;
            }
            all += 1;
            let p = middle(x, z) + base.xz();
            let mut sheltered = false;
            for (o, c) in above {
                let q = ((p - o.origin.xz() - o.print.low) / *c).floor();
                let [ow, od] = o.print.size;
                if q.x < 0.0 || q.y < 0.0 || q.x as usize >= ow || q.y as usize >= od {
                    continue;
                }
                let top = o.print.heights[q.y as usize * ow + q.x as usize] + o.origin.y;
                if top > h + base.y + 0.06 {
                    sheltered = true;
                    // Snow leans against what stands on this surface.
                    stands[z * w + x] |= o.low.y < h + base.y + 0.25;
                    // Once a small thing is moved away, a trace of snow shows below it.
                    let small = (o.high - o.low).xz().max_element() < 4.5;
                    traces[z * w + x] |= small && o.low.y < h + base.y + 0.25;
                }
            }
            if !sheltered {
                ground[z * w + x] = h;
                open += 1;
            }
        }
    }
    let share = open as f32 / all.max(1) as f32;
    let depth = snow.depth * snow.amount;
    if open == 0 || depth < 0.004 {
        return (Skin::default(), share);
    }
    // The first cells below an object still carry snow, so that no gap shows around it.
    let reach = (0.12 / cell).ceil().clamp(1.0, 3.0) as usize;
    for _ in 0..reach {
        let old = ground.clone();
        for z in 1..d.saturating_sub(1) {
            for x in 1..w.saturating_sub(1) {
                let i = z * w + x;
                if stands[i]
                    && old[i] <= OPEN
                    && [i - 1, i + 1, i - w, i + w].iter().any(|&n| old[n] > OPEN)
                {
                    ground[i] = f.heights[i];
                }
            }
        }
    }
    let at = |x: i32, z: i32| -> f32 {
        if x < 0 || z < 0 || x >= w as i32 || z >= d as i32 {
            OPEN
        } else {
            ground[z as usize * w + x as usize]
        }
    };
    let jump = 1.5 * cell + 0.035;
    // Distance to the nearest edge over which snow falls. A wall beside it holds it instead.
    let far = f32::from(u16::MAX);
    let mut edge = vec![far; w * d];
    // Distance to the nearest thing that stands in the way of the wind.
    let mut wall = vec![far; w * d];
    for z in 0..d as i32 {
        for x in 0..w as i32 {
            let h = at(x, z);
            let i = z as usize * w + x as usize;
            if stands[i] {
                wall[i] = 0.0;
            }
            if h <= OPEN {
                if !stands[i] {
                    edge[i] = 0.0;
                }
                continue;
            }
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let n = own(x + dx, z + dz);
                if n < h - jump {
                    edge[i] = edge[i].min(0.5);
                } else if n > h + jump {
                    wall[i] = wall[i].min(0.5);
                }
            }
        }
    }
    let spread = |edge: &mut Vec<f32>, x: i32, z: i32, steps: [(i32, i32, f32); 4]| {
        let i = z as usize * w + x as usize;
        for (dx, dz, cost) in steps {
            let (nx, nz) = (x + dx, z + dz);
            if nx >= 0 && nz >= 0 && nx < w as i32 && nz < d as i32 {
                let n = edge[nz as usize * w + nx as usize];
                // Sheltered cells lie next to open ones on the same surface.
                edge[i] = edge[i].min(n.max(0.0) + cost);
            }
        }
    };
    const DIAGONAL: f32 = std::f32::consts::SQRT_2;
    for z in 0..d as i32 {
        for x in 0..w as i32 {
            let steps = [
                (-1, 0, 1.0),
                (0, -1, 1.0),
                (-1, -1, DIAGONAL),
                (1, -1, DIAGONAL),
            ];
            spread(&mut edge, x, z, steps);
            spread(&mut wall, x, z, steps);
        }
    }
    for z in (0..d as i32).rev() {
        for x in (0..w as i32).rev() {
            let steps = [
                (1, 0, 1.0),
                (0, 1, 1.0),
                (1, 1, DIAGONAL),
                (-1, 1, DIAGONAL),
            ];
            spread(&mut edge, x, z, steps);
            spread(&mut wall, x, z, steps);
        }
    }
    // A narrow board holds less than a roof does, also as a part of the same object. Every cell
    // learns how wide the surface around it is from the ridge that it slopes up to.
    let mut girth = edge.clone();
    let mut order: Vec<u32> = (0..(w * d) as u32)
        .filter(|&i| edge[i as usize] > 0.0)
        .collect();
    order.sort_unstable_by(|&a, &b| edge[b as usize].total_cmp(&edge[a as usize]));
    for &i in &order {
        let (x, z) = ((i as usize % w) as i32, (i as usize / w) as i32);
        for (dx, dz) in [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (-1, 1),
            (1, -1),
            (-1, -1),
        ] {
            let (nx, nz) = (x + dx, z + dz);
            if nx >= 0 && nz >= 0 && nx < w as i32 && nz < d as i32 {
                let n = nz as usize * w + nx as usize;
                let level = (at(nx, nz) - at(x, z)).abs() < jump;
                if level && edge[n] >= edge[i as usize] {
                    girth[i as usize] = girth[i as usize].max(girth[n]);
                }
            }
        }
    }
    let small = 0.26 * (1.0 - (cell - 0.08) / 0.12).clamp(0.0, 1.0);
    let mut top = vec![0.0f32; w * d];
    let mut thick = vec![0.0f32; w * d];
    for z in 0..d as i32 {
        for x in 0..w as i32 {
            let i = z as usize * w + x as usize;
            let h = at(x, z);
            if h <= OPEN {
                continue;
            }
            let near = |a: i32, b: i32| Some(at(a, b)).filter(|n| (n - h).abs() < jump);
            let slope = |a: Option<f32>, b: Option<f32>| match (a, b) {
                (Some(a), Some(b)) => (a - b) / (2.0 * cell),
                (Some(a), None) => (a - h) / cell,
                (None, Some(b)) => (h - b) / cell,
                _ => 0.0,
            };
            let steep = Vec2::new(
                slope(near(x + 1, z), near(x - 1, z)),
                slope(near(x, z + 1), near(x, z - 1)),
            )
            .length();
            let hold = 1.0 - ((steep - 0.62) / 0.62).clamp(0.0, 1.0);
            let widest = girth[i] * cell;
            let depth = depth.min(widest * 0.95 + 0.004);
            let round = (depth * 1.5).clamp(1.2 * cell, widest.max(1.2 * cell));
            let t = (edge[i] * cell / round).min(1.0);
            let rim = (1.0 - (1.0 - t) * (1.0 - t)).sqrt();
            let p = middle(x as usize, z as usize) + base.xz();
            let drift = 0.66 + 0.46 * noise(p * 0.9) + small * (noise(p * 3.1) - 0.5);
            // Banks build up where the wind slows down, higher on some sides than on others.
            let near = (-wall[i] * cell / 0.55).exp();
            let bank = near * (0.25 + 1.15 * noise(p * 0.8 + 40.0));
            thick[i] = depth * hold * rim * (drift + bank);
            top[i] = h + thick[i];
        }
    }
    // Snow rounds off what lies below it.
    for _ in 0..((depth / cell).ceil() as usize).clamp(1, 5) {
        let old = top.clone();
        for z in 0..d as i32 {
            for x in 0..w as i32 {
                let i = z as usize * w + x as usize;
                if thick[i] <= 0.0 {
                    continue;
                }
                let (mut sum, mut weight) = (old[i] * 2.0, 2.0);
                for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let n = at(x + dx, z + dz);
                    if (n - ground[i]).abs() < jump {
                        let j = (z + dz) as usize * w + (x + dx) as usize;
                        sum += old[j];
                        weight += 1.0;
                    }
                }
                top[i] = (sum / weight).max(ground[i] + thick[i] * 0.3);
            }
        }
    }
    let mut skin = surface(f, cell, &ground, &top, &thick, &wall, jump, depth);
    let lying = Lying {
        f,
        cell,
        top: &top,
        thick: &thick,
        wall: &wall,
    };
    lying.crumbs(&mut skin, base, depth);
    if (w * d) as f32 * cell * cell > WALKABLE {
        let heights = |lift: fn(f32, f32) -> f32, trace: f32| {
            (0..w * d)
                .map(|i| {
                    if thick[i] > 0.0 {
                        lift(ground[i], top[i]) + base.y
                    } else if traces[i] {
                        f.heights[i] + base.y + trace
                    } else {
                        OPEN
                    }
                })
                .collect()
        };
        skin.ground = Some((heights(|low, _| low, 0.0), heights(|_, high| high, 0.035)));
    }
    (skin, share)
}

/// Drops pieces of only a few cells. They would turn into splinters.
fn shreds(
    indices: &mut Vec<u32>,
    border: &mut HashMap<(u32, u32), ()>,
    points: &[Vec3],
    cell: f32,
) {
    let mut owner: Vec<u32> = (0..points.len() as u32).collect();
    fn root(owner: &mut [u32], mut i: u32) -> u32 {
        while owner[i as usize] != i {
            owner[i as usize] = owner[owner[i as usize] as usize];
            i = owner[i as usize];
        }
        i
    }
    for t in indices.as_chunks::<3>().0 {
        let first = root(&mut owner, t[0]);
        for &i in &t[1..] {
            let other = root(&mut owner, i);
            owner[other as usize] = first;
        }
    }
    let mut area = vec![0.0f32; points.len()];
    for t in indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| points[i as usize].xz());
        area[root(&mut owner, t[0]) as usize] += (b - a).perp_dot(c - a).abs() * 0.5;
    }
    let least = 9.0 * cell * cell;
    let keep: Vec<bool> = (0..points.len() as u32)
        .map(|i| area[root(&mut owner, i) as usize] >= least)
        .collect();
    let kept = indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|t| keep[t[0] as usize])
        .flatten()
        .copied()
        .collect();
    *indices = kept;
    border.retain(|(a, _), ()| keep[*a as usize]);
}

/// Points and triangles that are still being collected.
#[derive(Default)]
struct Skin {
    points: Vec<Vec3>,
    indices: Vec<u32>,
    /// Points that belong to lying snow. Loose lumps follow them.
    lying: usize,
    /// Heights below and on top of the snow in the world, for surfaces that one walks on.
    ground: Option<(Vec<f32>, Vec<f32>)>,
}

struct Lying<'a> {
    f: &'a Footprint,
    cell: f32,
    top: &'a [f32],
    thick: &'a [f32],
    wall: &'a [f32],
}

impl Lying<'_> {
    /// Small lumps that broke off or rolled down. They gather in patches and around objects.
    fn crumbs(&self, skin: &mut Skin, base: Vec3, depth: f32) {
        let [w, d] = self.f.size;
        let area = (w * d) as f32 * self.cell * self.cell;
        // Roofs and crates stay smooth; lumps belong to the ground.
        if area < 150.0 || depth < 0.05 {
            return;
        }
        let near: Vec<u32> = (0..(w * d) as u32)
            .filter(|&i| self.wall[i as usize] * self.cell < 1.5)
            .collect();
        let around = (near.len() as f32 * self.cell * self.cell * 260.0).min(16_000.0) as i32;
        let count = around + (area * 9.0).min(12_000.0) as i32;
        for k in 0..count {
            let r = |n: i32| hash(k * 7 + n, 911);
            let (x, z) = if k < around {
                let i = near[(r(0) * near.len() as f32) as usize % near.len()] as usize;
                ((i % w) as f32 + r(1), (i / w) as f32 + r(8))
            } else {
                (r(0) * w as f32, r(1) * d as f32)
            };
            let i = (z as usize).min(d - 1) * w + (x as usize).min(w - 1);
            if self.thick[i] < depth * 0.35 {
                continue;
            }
            let at = self.f.low + Vec2::new(x, z) * self.cell;
            let p = at + base.xz();
            let patch = ((noise(p * 0.35 + 9.0) - 0.60) * 5.0).clamp(0.0, 1.0);
            let near = (-self.wall[i] * self.cell / 0.5).exp();
            if r(2) > 0.03 + 0.9 * patch + 0.55 * near {
                continue;
            }
            // Many small ones, few large ones.
            let size = 0.005 + 0.036 * r(3).powi(6) + 0.011 * r(4) * r(4);
            let center = Vec3::new(at.x, self.top[i] + size * 0.12, at.y);
            let flat = Vec3::new(1.0 + 0.5 * r(5), 0.62 + 0.3 * r(6), 1.0 + 0.5 * r(7));
            skin.lump(center, flat * size, Vec3::Y, k);
        }
    }
}

impl Skin {
    /// An irregular little stone of snow with fourteen corners. The side away from `seen` is left
    /// out, as it lies against something.
    fn lump(&mut self, center: Vec3, size: Vec3, seen: Vec3, seed: i32) {
        const AXES: [[f32; 3]; 6] = [
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -1.0],
        ];
        let first = self.points.len() as u32;
        let jitter = |n: i32| 0.72 + 0.56 * hash(seed, n);
        for (n, axis) in AXES.into_iter().enumerate() {
            self.points
                .push(center + Vec3::from(axis) * size * jitter(n as i32));
        }
        for n in 0..8 {
            let side = |bit: i32| if n >> bit & 1 == 0 { 0.66 } else { -0.66 };
            let corner = Vec3::new(side(0), side(1), side(2));
            self.points.push(center + corner * size * jitter(20 + n));
        }
        for n in 0..8u32 {
            let corner = first + 6 + n;
            let [x, y, z] = [0, 1, 2].map(|bit| first + bit * 2 + (n >> bit & 1));
            // Three faces around each corner, each cut in two at the axes.
            let turned = n.count_ones() % 2 == 1;
            for (a, b) in [(x, y), (y, z), (z, x)] {
                let (a, b) = if turned { (b, a) } else { (a, b) };
                let [p, q, r] = [a, b, corner].map(|i| self.points[i as usize]);
                if (q - p).cross(r - p).normalize_or_zero().dot(seen) > -0.35 {
                    self.indices.extend([a, b, corner]);
                }
            }
        }
    }

    fn finish(self) -> Option<ImportedMesh> {
        if self.indices.is_empty() {
            return None;
        }
        let Self {
            points,
            indices,
            lying,
            ..
        } = self;
        let mut normals = vec![Vec3::ZERO; points.len()];
        for t in indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| points[i as usize]);
            let n = (b - a).cross(c - a);
            for &i in t {
                normals[i as usize] += n;
            }
        }
        // Light passes through small lumps, so their shade is weak. Without this they look like stone.
        let soft = |i: usize| if i < lying { 0.0 } else { 0.55 };
        let vertices: Vec<Vertex> = points
            .iter()
            .zip(&normals)
            .enumerate()
            .map(|(i, (p, n))| Vertex {
                position: p.to_array(),
                normal: (n.normalize_or(Vec3::Y) + Vec3::Y * soft(i))
                    .normalize_or(Vec3::Y)
                    .to_array(),
            })
            .collect();
        let count = indices.len() as u32;
        Some(ImportedMesh {
            uvs: points.iter().map(|p| [p.x, p.z]).collect(),
            tangents: vec![[0.0; 4]; points.len()],
            vertices,
            indices,
            images: HashMap::new(),
            parts: vec![MeshPart {
                indices: 0..count,
                material: GltfPbrMetallicRoughness {
                    base_color_factor: [1.0; 4],
                    metallic_factor: 0.0,
                    roughness_factor: 1.0,
                    base_color_texture: None,
                    metallic_roughness_texture: None,
                },
                maps: [None; 3],
                normal_scale: 1.0,
                blend: false,
                emission: [0.0; 3],
                transmission: [0.0; 4],
                cutoff: 0.0,
            }],
            warnings: Vec::new(),
        })
    }
}

/// Loads of snow on the boughs of a tree.
fn pads(place: &Place, snow: Snow, id: u64) -> Skin {
    let mut skin = Skin::default();
    let size = place.high - place.low;
    let load = snow.amount * (snow.depth / 0.2).clamp(0.3, 1.6);
    let mut faces = Vec::new();
    let mut area = 0.0;
    for t in place.mesh.1.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| place.linear * place.mesh.0[i as usize]);
        let n = (b - a).cross(c - a);
        // Both sides of a leaf are in the mesh, and only the upper one counts.
        if n.y > 0.55 * n.length() && n.y > 0.0 {
            area += n.y * 0.5;
            faces.push((area, [a, b, c]));
        }
    }
    let count = (area * 12.0 * load).min(620.0) as i32;
    for k in 0..count {
        let r = |n: i32| hash(k * 13 + n, id as i32 ^ 1201);
        let pick = r(0) * area;
        let i = faces.partition_point(|f| f.0 < pick).min(faces.len() - 1);
        let [a, b, c] = faces[i].1;
        let (mut u, mut v) = (r(1), r(2));
        if u + v > 1.0 {
            (u, v) = (1.0 - u, 1.0 - v);
        }
        let p = a + (b - a) * u + (c - a) * v;
        let wide = (0.066 + 0.10 * r(3) * r(4)) * (size.y / 6.0).clamp(0.45, 1.15) * load.min(1.2);
        let flat = Vec3::new(1.0 + 0.7 * r(5), 0.34 + 0.16 * r(6), 1.0 + 0.7 * r(7));
        skin.lump(p + Vec3::Y * wide * 0.16, flat * wide, Vec3::Y, k ^ 0x3c3);
    }
    skin
}

/// Feathers of ice that grow towards the wind on posts and rocks.
fn rime(skin: &mut Skin, place: &Place, snow: Snow, id: u64) {
    const MOST: usize = 6000;
    let [x, z] = snow.windward();
    let wind = Vec3::new(x, 0.16, z).normalize();
    let strength = ((snow.amount - 0.35) / 0.65).clamp(0.0, 1.0);
    if strength <= 0.0 {
        return;
    }
    let corner = |i: u32| place.linear * place.mesh.0[i as usize];
    let mut faces = Vec::new();
    let mut area = 0.0;
    let flip = if place.linear.determinant() < 0.0 {
        -1.0
    } else {
        1.0
    };
    for t in place.mesh.1.as_chunks::<3>().0 {
        let [a, b, c] = t.map(corner);
        let n = (b - a).cross(c - a) * flip;
        let size = n.length() * 0.5;
        let n = n.normalize_or_zero();
        let facing = n.dot(wind);
        if size > 0.0 && facing > 0.12 {
            area += size;
            faces.push((area, [a, b, c], n, facing));
        }
    }
    // Thin stalks get fine crystals.
    let fine = (area.sqrt() * 2.2).clamp(0.22, 1.0);
    let count = ((area * 5200.0 * strength / fine) as usize).min(MOST);
    for k in 0..count {
        let r = |n: i32| hash(k as i32 * 11 + n, id as i32 ^ 77);
        let pick = r(0) * area;
        let i = faces.partition_point(|f| f.0 < pick).min(faces.len() - 1);
        let (_, [a, b, c], n, facing) = faces[i];
        let (mut u, mut v) = (r(1), r(2));
        if u + v > 1.0 {
            (u, v) = (1.0 - u, 1.0 - v);
        }
        let p = a + (b - a) * u + (c - a) * v;
        let world = p + place.origin;
        // Clusters leave dark gaps between them, and thin out towards the sides.
        let spot = Vec2::new(world.x + world.y * 0.83, world.z - world.y * 0.57);
        let cluster = 0.6 * noise(spot * 7.0) + 0.4 * noise(spot * 21.0 + 5.0);
        let grown = facing * 1.9 - 0.72 + 1.1 * (cluster - 0.5) + 0.35 * (strength - 1.0);
        if grown < 0.38 + 0.25 * r(3) {
            continue;
        }
        let long = fine * (0.004 + 0.013 * r(4).powi(3)) * (0.6 + grown).min(1.5);
        let wide = long * (0.42 + 0.4 * r(5));
        let out = (wind * 0.75 + n * 0.6).normalize();
        // The lump is stretched towards the wind.
        let size = Vec3::splat(wide) + out.abs() * (long - wide * 0.5);
        skin.lump(p + out * long * 0.45, size, out, k as i32 ^ 0x5a5a);
    }
}

/// Turns the heights into a closed skin with a rounded lip along every edge.
#[allow(clippy::too_many_arguments)]
fn surface(
    f: &Footprint,
    cell: f32,
    ground: &[f32],
    top: &[f32],
    thick: &[f32],
    wall: &[f32],
    jump: f32,
    depth: f32,
) -> Skin {
    let [w, d] = f.size;
    let least = (depth * 0.04).max(0.002);
    let solid = |i: usize| thick[i] > least;
    let mut number = vec![u32::MAX; w * d];
    let mut points: Vec<Vec3> = Vec::new();
    let mut low: Vec<f32> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    // Directed edges that only one triangle uses form the border.
    let mut border: HashMap<(u32, u32), ()> = HashMap::new();
    // Large calm areas need few triangles.
    const BLOCK: usize = 4;
    let (bw, bd) = (w.saturating_sub(1) / BLOCK, d.saturating_sub(1) / BLOCK);
    let calm: Vec<bool> = (0..bw * bd)
        .map(|b| {
            let (x, z) = (b % bw * BLOCK, b / bw * BLOCK);
            let corner = |i: usize, k: usize| top[(z + k * BLOCK) * w + x + i * BLOCK];
            let [a, b, c, e] = [corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1)];
            (0..=BLOCK).all(|k| {
                (0..=BLOCK).all(|i| {
                    let at = (z + k) * w + x + i;
                    let (u, v) = (i as f32 / BLOCK as f32, k as f32 / BLOCK as f32);
                    let flat = (a * (1.0 - u) + b * u) * (1.0 - v) + (c * (1.0 - u) + e * u) * v;
                    solid(at)
                        && thick[at] > depth * 0.3
                        && wall[at] * cell > 2.2
                        && (top[at] - flat).abs() < 0.03
                })
            })
        })
        .collect();
    let is_calm = |x: usize, z: usize| x < bw && z < bd && calm[z * bw + x];
    let mut corner = |i: usize, points: &mut Vec<Vec3>, low: &mut Vec<f32>| {
        if number[i] == u32::MAX {
            number[i] = points.len() as u32;
            let p = f.low + (Vec2::new((i % w) as f32, (i / w) as f32) + 0.5) * cell;
            points.push(Vec3::new(p.x, top[i], p.y));
            low.push(ground[i]);
        }
        number[i]
    };
    let mut ring = |v: &[u32]| {
        for k in 0..v.len() {
            let (a, b) = (v[k], v[(k + 1) % v.len()]);
            if border.remove(&(b, a)).is_none() {
                border.insert((a, b), ());
            }
        }
    };
    for z in 0..bd {
        for x in 0..bw {
            if !is_calm(x, z) {
                continue;
            }
            // Beside finer parts the edge keeps all of its points, so that no crack opens.
            let (x0, z0) = (x * BLOCK, z * BLOCK);
            let sides = [
                (is_calm(x.wrapping_sub(1), z), (0, 0), (0, 1)),
                (is_calm(x, z + 1), (0, BLOCK), (1, 0)),
                (is_calm(x + 1, z), (BLOCK, BLOCK), (0, -1)),
                (is_calm(x, z.wrapping_sub(1)), (BLOCK, 0), (-1, 0)),
            ];
            let mut outline = Vec::with_capacity(4 * BLOCK);
            for (coarse, from, step) in sides {
                let count = if coarse { 1 } else { BLOCK };
                for k in 0..count as isize {
                    let px = (x0 + from.0).wrapping_add_signed(step.0 * k);
                    let pz = (z0 + from.1).wrapping_add_signed(step.1 * k);
                    outline.push(corner(pz * w + px, &mut points, &mut low));
                }
            }
            if outline.len() == 4 {
                let v = &outline;
                indices.extend([v[0], v[1], v[2], v[0], v[2], v[3]]);
            } else {
                let half = BLOCK / 2;
                let middle = corner((z0 + half) * w + x0 + half, &mut points, &mut low);
                for k in 0..outline.len() {
                    indices.extend([middle, outline[k], outline[(k + 1) % outline.len()]]);
                }
            }
            ring(&outline);
        }
    }
    for z in 0..d.saturating_sub(1) {
        for x in 0..w.saturating_sub(1) {
            if is_calm(x / BLOCK, z / BLOCK) {
                continue;
            }
            let c = [
                z * w + x,
                (z + 1) * w + x,
                (z + 1) * w + x + 1,
                z * w + x + 1,
            ];
            if !c.iter().all(|&i| solid(i)) {
                continue;
            }
            let (a, b) = c.iter().fold((f32::MAX, f32::MIN), |(a, b), &i| {
                (a.min(ground[i]), b.max(ground[i]))
            });
            if b - a > jump * 1.45 {
                continue;
            }
            let v = c.map(|i| corner(i, &mut points, &mut low));
            indices.extend([v[0], v[1], v[2], v[0], v[2], v[3]]);
            ring(&v);
        }
    }
    shreds(&mut indices, &mut border, &points, cell);
    if indices.is_empty() {
        return Skin::default();
    }
    // The grid follows the world and not the object, which leaves steps along turned edges.
    let mut beside: HashMap<u32, [Option<u32>; 2]> = HashMap::new();
    for &(a, b) in border.keys() {
        beside.entry(a).or_default()[1] = Some(b);
        beside.entry(b).or_default()[0] = Some(a);
    }
    for _ in 0..4 {
        let moved: Vec<(u32, Vec2)> = beside
            .iter()
            .filter_map(|(&v, sides)| {
                let [Some(a), Some(b)] = sides else {
                    return None;
                };
                let [p, a, b] = [v, *a, *b].map(|i| points[i as usize].xz());
                Some((v, p * 0.5 + (a + b) * 0.25))
            })
            .collect();
        for (v, p) in moved {
            let y = points[v as usize].y;
            points[v as usize] = Vec3::new(p.x, y, p.y);
        }
    }
    // The lip leans out over the edge and closes below it.
    let mut away: HashMap<u32, Vec2> = HashMap::new();
    for &(a, b) in border.keys() {
        let side = (points[b as usize] - points[a as usize]).xz();
        let out = Vec2::new(-side.y, side.x).normalize_or_zero();
        *away.entry(a).or_default() += out;
        *away.entry(b).or_default() += out;
    }
    let mut lips: HashMap<u32, [u32; 2]> = HashMap::new();
    let mut rim: Vec<(u32, Vec2)> = away.into_iter().collect();
    rim.sort_unstable_by_key(|r| r.0);
    for (v, out) in rim {
        let (p, ground) = (points[v as usize], low[v as usize]);
        let out = out.normalize_or_zero();
        let high = p.y - ground;
        let lean = 0.5 * cell + 0.22 * high.min(depth);
        let first = points.len() as u32;
        let bulge = p.xz() + out * lean;
        points.push(Vec3::new(bulge.x, ground + high * 0.42, bulge.y));
        let foot = p.xz() + out * (lean - 0.18 * high.min(depth));
        points.push(Vec3::new(foot.x, ground - 0.012 - 0.25 * cell, foot.y));
        lips.insert(v, [first, first + 1]);
    }
    let mut edges: Vec<(u32, u32)> = border.into_keys().collect();
    edges.sort_unstable();
    for (a, b) in edges {
        let ([a1, a2], [b1, b2]) = (lips[&a], lips[&b]);
        indices.extend([a, a1, b, b, a1, b1, a1, a2, b1, b1, a2, b2]);
    }
    let lying = points.len();
    Skin {
        points,
        indices,
        lying,
        ground: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(id: u64, at: [f32; 3], size: [f32; 3]) -> Item {
        Item {
            id,
            path: None,
            world: Mat4::from_translation(Vec3::from(at)) * Mat4::from_scale(Vec3::from(size)),
        }
    }

    fn cook(items: Vec<Item>) -> Vec<Built> {
        Cook::default().run(&Job {
            root: PathBuf::new(),
            epoch: 0,
            snow: Snow {
                depth: 0.3,
                ..Default::default()
            },
            items,
        })
    }

    fn bounds(mesh: &ImportedMesh) -> (Vec3, Vec3) {
        mesh.bounds().unwrap()
    }

    #[test]
    fn a_roof_gets_a_rounded_cap_that_closes_at_its_edge() {
        let built = cook(vec![cube(1, [0.0, 2.0, 0.0], [6.0, 1.0, 4.0])]);
        let mesh = built[0].mesh.as_ref().unwrap();
        let (lo, hi) = bounds(mesh);
        // The top of the box lies half a meter above its origin.
        assert!(hi.y > 0.5 + 0.2 && hi.y < 0.5 + 0.46, "{hi}");
        assert!(lo.y < 0.5 && lo.y > 0.42, "{lo}");
        assert!(
            hi.x > 3.0 && hi.x < 3.2 && lo.z < -2.0 && lo.z > -2.2,
            "{lo} {hi}"
        );
        // Every edge of the skin except its foot belongs to two triangles in opposite order.
        let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
        for t in mesh.indices.as_chunks::<3>().0 {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                *edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
            }
        }
        for ((a, b), sum) in edges {
            let y = |i: u32| mesh.vertices[i as usize].position[1];
            assert!(sum == 0 || (y(a) < 0.5 && y(b) < 0.5), "open edge {a} {b}");
        }
        // The same area faces the sky as on the box below.
        let sky: f32 = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| Vec3::from(mesh.vertices[i as usize].position));
                (b - a).cross(c - a).y * 0.5
            })
            .filter(|y| *y > 0.0)
            .sum();
        assert!((23.0..27.0).contains(&sky), "{sky}");
    }

    #[test]
    fn nothing_lies_below_a_roof() {
        let built = cook(vec![
            cube(1, [0.0, -0.5, 0.0], [20.0, 1.0, 20.0]),
            cube(2, [0.0, 3.0, 0.0], [6.0, 0.2, 6.0]),
            cube(3, [0.0, 0.5, 0.0], [1.0, 1.0, 1.0]),
        ]);
        assert!(
            built[2].empty && !built[2].exposure.frost,
            "the crate stands inside"
        );
        let ground = built[0].mesh.as_ref().unwrap();
        let inside = |v: &&Vertex| v.position[0].abs() < 2.5 && v.position[2].abs() < 2.5;
        assert_eq!(ground.vertices.iter().filter(inside).count(), 0);
        assert!(built[1].mesh.is_some());
    }

    #[test]
    fn a_narrow_post_carries_little_and_collects_frost() {
        let built = cook(vec![cube(1, [0.0, 1.0, 0.0], [0.2, 2.0, 0.2])]);
        let (_, hi) = bounds(built[0].mesh.as_ref().unwrap());
        assert!(hi.y > 1.01 && hi.y < 1.16, "{hi}");
        assert!(built[0].exposure.frost && !built[0].exposure.lying);
    }

    #[test]
    fn snow_banks_up_against_an_object_without_a_gap() {
        let built = cook(vec![
            cube(1, [0.0, -0.5, 0.0], [12.0, 1.0, 12.0]),
            cube(2, [0.0, 1.0, 0.0], [1.0, 2.0, 1.0]),
        ]);
        let ground = built[0].mesh.as_ref().unwrap();
        let mean = |from: f32, to: f32| {
            let heights: Vec<f32> = ground
                .vertices
                .iter()
                .filter(|v| {
                    let r = v.position[0].abs().max(v.position[2].abs());
                    (from..to).contains(&r) && v.normal[1] > 0.6
                })
                .map(|v| v.position[1] - 0.5)
                .collect();
            assert!(heights.len() > 20, "nothing between {from} and {to}");
            heights.iter().sum::<f32>() / heights.len() as f32
        };
        assert!(mean(0.44, 0.62) > mean(3.0, 5.0) + 0.05);
    }

    #[test]
    fn calm_ground_takes_few_triangles_and_shows_no_cracks() {
        let built = cook(vec![
            cube(1, [0.0, -0.5, 0.0], [60.0, 1.0, 60.0]),
            cube(2, [4.0, 1.0, 3.0], [2.0, 2.0, 2.0]),
        ]);
        let ground = built[0].mesh.as_ref().unwrap();
        let cells = (60.0f32 / (60.0 / GROUND_SIDE)).powi(2) as usize;
        let skin: Vec<_> = ground.indices.as_chunks::<3>().0.iter().collect();
        assert!(skin.len() < cells, "{} triangles", skin.len());
        let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
        for t in skin {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                *edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
            }
        }
        // Open edges may only lie at the foot of a lip or below a lump.
        for ((a, b), sum) in edges {
            let up = |i: u32| ground.vertices[i as usize].position[1] - 0.5 > 0.15;
            let wide = Vec3::from(ground.vertices[a as usize].position)
                .distance(ground.vertices[b as usize].position.into());
            assert!(
                sum == 0 || wide < 0.114 || !(up(a) && up(b)),
                "crack of {wide} m"
            );
        }
    }

    #[test]
    fn lumps_are_closed_and_face_outwards() {
        let mut skin = Skin::default();
        skin.lump(
            Vec3::new(1.0, 2.0, 3.0),
            Vec3::new(0.1, 0.05, 0.08),
            Vec3::ZERO,
            4,
        );
        let mut volume = 0.0;
        for t in skin.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| skin.points[i as usize] - Vec3::new(1.0, 2.0, 3.0));
            let outside = (b - a).cross(c - a).dot(a + b + c);
            assert!(outside > 0.0);
            volume += a.dot(b.cross(c)) / 6.0;
        }
        assert!(volume > 0.0003, "{volume}");
    }

    #[test]
    fn rime_grows_only_towards_the_wind() {
        let built = cook(vec![cube(1, [0.0, 1.0, 0.0], [0.2, 2.0, 0.2])]);
        let mesh = built[0].mesh.as_ref().unwrap();
        let [x, z] = Snow::default().windward();
        let side = |v: &Vertex| v.position[0] * x + v.position[2] * z;
        let low = mesh.vertices.iter().filter(|v| v.position[1] < 0.9);
        let (mut lee, mut windward) = (0, 0);
        for v in low {
            if side(v) < -0.02 {
                lee += 1
            } else {
                windward += 1
            }
        }
        assert!(windward > 500 && lee * 10 < windward, "{windward} {lee}");
    }

    #[test]
    fn thin_boards_carry_a_thin_layer_without_splinters() {
        // A bench: slats that are turned against the grid, and a back that rises above the seat.
        let turn = Mat4::from_rotation_y(0.4);
        let board = |id, at: [f32; 3], size: [f32; 3]| Item {
            id,
            path: None,
            world: turn * cube(id, at, size).world,
        };
        let built = cook(vec![
            board(1, [0.0, 0.45, 0.00], [1.8, 0.03, 0.10]),
            board(2, [0.0, 0.45, 0.13], [1.8, 0.03, 0.10]),
            board(3, [0.0, 0.85, -0.12], [1.8, 0.10, 0.03]),
        ]);
        for (b, [y, wide]) in built
            .iter()
            .zip([[0.015, 0.10], [0.015, 0.10], [0.05, 0.03]])
        {
            let Some(mesh) = &b.mesh else { continue };
            let (_, hi) = bounds(mesh);
            assert!(
                hi.y < y + wide * 0.9 + 0.012,
                "{} m of snow on {wide} m",
                hi.y - y
            );
        }
        assert!(built[0].mesh.is_some());
    }

    #[test]
    fn unchanged_caps_are_not_sent_again() {
        let job = || Job {
            root: PathBuf::new(),
            epoch: 0,
            snow: Snow::default(),
            items: vec![
                cube(1, [0.0; 3], [2.0; 3]),
                cube(2, [9.0, 0.0, 0.0], [2.0; 3]),
            ],
        };
        let mut cook = Cook::default();
        assert!(cook.run(&job()).iter().all(|b| b.mesh.is_some()));
        assert!(
            cook.run(&job())
                .iter()
                .all(|b| b.mesh.is_none() && !b.empty)
        );
    }
}
