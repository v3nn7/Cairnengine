//! Budgeted streaming of editable terrain. Coordinates are signed integer cells; +Y is up.
//! Only resident chunks occupy dense voxel memory. Saves hold a seed and sparse overrides;
//! neighbour arrival, departure and edits invalidate only affected resident meshes.

use crate::{
    voxel_chunk::{AIR_ID, CHUNK_SIZE, ChunkNeighbors, FaceQuad, VoxelChunk, VoxelId},
    voxel_terrain::{GENERATOR_VERSION, base_voxel, generate},
};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, VecDeque},
    error::Error,
    fmt,
};

pub type ChunkPos = [i32; 3];
const EDGE: i32 = CHUNK_SIZE as i32;
const DIRECTIONS: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];
pub const MAX_HORIZONTAL_RADIUS: u8 = 8;
pub const MAX_VERTICAL_RADIUS: u8 = 2;
fn valid(p: ChunkPos) -> bool {
    p.into_iter()
        .all(|v| (i32::MIN / EDGE..=i32::MAX / EDGE).contains(&v))
}
fn offset(p: ChunkPos, d: [i32; 3]) -> ChunkPos {
    [p[0] + d[0], p[1] + d[1], p[2] + d[2]]
}
fn distance(a: ChunkPos, b: ChunkPos) -> i64 {
    a.into_iter()
        .zip(b)
        .map(|(x, y)| {
            let d = i64::from(x) - i64::from(y);
            d * d
        })
        .sum()
}

/// Negative world positions use Euclidean division: x=-1 is local cell 15 in chunk -1.
#[must_use]
pub fn split_cell(world: [i32; 3]) -> (ChunkPos, [u8; 3]) {
    (
        world.map(|v| v.div_euclid(EDGE)),
        world.map(|v| v.rem_euclid(EDGE) as u8),
    )
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorldError {
    InvalidRadius,
    InvalidFocus,
    UnsupportedGenerator(u16),
    DuplicateEdit([i32; 3]),
}
impl fmt::Display for WorldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRadius => write!(
                f,
                "streaming radius exceeds {MAX_HORIZONTAL_RADIUS} horizontal / {MAX_VERTICAL_RADIUS} vertical chunks"
            ),
            Self::InvalidFocus => write!(f, "chunk lies outside signed 32-bit cell space"),
            Self::UnsupportedGenerator(v) => write!(f, "unsupported voxel generator version {v}"),
            Self::DuplicateEdit(p) => write!(f, "duplicate saved voxel at {p:?}"),
        }
    }
}
impl Error for WorldError {}

/// Serde format for persistent saves. Generated chunks and transient residency are not serialized.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoxelWorldSave {
    pub generator_version: u16,
    pub seed: u64,
    pub edits: Vec<VoxelEdit>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoxelEdit {
    pub position: [i32; 3],
    pub value: VoxelId,
}

/// Renderer consumers drop meshes for `unloaded` and rebuild dirty meshes separately.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct StreamStep {
    pub loaded: Vec<ChunkPos>,
    pub unloaded: Vec<ChunkPos>,
    pub remaining: usize,
}
type Focus = (ChunkPos, u8, u8);
#[derive(Default)]
struct Plan {
    focus: Option<Focus>,
    loads: VecDeque<ChunkPos>,
    unloads: VecDeque<ChunkPos>,
    cap: usize,
    load_next: bool,
}

pub struct VoxelWorld {
    seed: u64,
    resident: BTreeMap<ChunkPos, VoxelChunk>,
    edits: BTreeMap<ChunkPos, BTreeMap<[u8; 3], VoxelId>>,
    dirty: BTreeSet<ChunkPos>,
    plan: Plan,
}
impl VoxelWorld {
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            resident: BTreeMap::new(),
            edits: BTreeMap::new(),
            dirty: BTreeSet::new(),
            plan: Plan::default(),
        }
    }
    #[must_use]
    pub fn seed(&self) -> u64 {
        self.seed
    }
    #[must_use]
    pub fn resident_len(&self) -> usize {
        self.resident.len()
    }
    #[must_use]
    pub fn chunk(&self, p: ChunkPos) -> Option<&VoxelChunk> {
        self.resident.get(&p)
    }
    /// Logical value, including persistent edits even when the dense chunk is not loaded.
    #[must_use]
    pub fn voxel(&self, world: [i32; 3]) -> VoxelId {
        let (p, l) = split_cell(world);
        if let Some(chunk) = self.resident.get(&p) {
            let [x, y, z] = l.map(usize::from);
            return chunk.get(x, y, z).expect("Euclidean local coordinate");
        }
        self.edits
            .get(&p)
            .and_then(|e| e.get(&l).copied())
            .unwrap_or_else(|| base_voxel(self.seed, world))
    }
    /// Changes one cell (resident or not). A no-op returns false; restoring the baseline removes its edit.
    pub fn set_voxel(&mut self, world: [i32; 3], value: VoxelId) -> bool {
        let (p, l) = split_cell(world);
        let base = base_voxel(self.seed, world);
        let old = self
            .edits
            .get(&p)
            .and_then(|e| e.get(&l).copied())
            .unwrap_or(base);
        if old == value {
            return false;
        }
        if value == base {
            if let Some(e) = self.edits.get_mut(&p) {
                e.remove(&l);
                if e.is_empty() {
                    self.edits.remove(&p);
                }
            }
        } else {
            self.edits.entry(p).or_default().insert(l, value);
        }
        if let Some(c) = self.resident.get_mut(&p) {
            let [x, y, z] = l.map(usize::from);
            c.set(x, y, z, value).expect("Euclidean local coordinate");
            self.dirty.insert(p);
            if (value == AIR_ID) != (old == AIR_ID) {
                for (ax, &coord) in l.iter().enumerate() {
                    if coord == 0 || usize::from(coord) == CHUNK_SIZE - 1 {
                        let mut n = p;
                        n[ax] += if coord == 0 { -1 } else { 1 };
                        if self.resident.contains_key(&n) {
                            self.dirty.insert(n);
                        }
                    }
                }
            }
        }
        true
    }
    fn invalidate_neighbors(&mut self, p: ChunkPos) {
        for d in DIRECTIONS {
            let n = offset(p, d);
            if self.resident.contains_key(&n) {
                self.dirty.insert(n);
            }
        }
    }
    /// A step performs at most `budget` dense loads and unloads *combined*. The target is only
    /// replanned when focus/radii change. Loading priority: squared distance, then lexicographic XYZ.
    /// Radius is in chunks: 0 means just the focus chunk. At i32 world edges the window is clipped.
    pub fn stream_to(
        &mut self,
        center: ChunkPos,
        horizontal: u8,
        vertical: u8,
        budget: usize,
    ) -> Result<StreamStep, WorldError> {
        if horizontal > MAX_HORIZONTAL_RADIUS || vertical > MAX_VERTICAL_RADIUS {
            return Err(WorldError::InvalidRadius);
        }
        if !valid(center) {
            return Err(WorldError::InvalidFocus);
        }
        let key = (center, horizontal, vertical);
        if self.plan.focus != Some(key) {
            let h = i32::from(horizontal);
            let v = i32::from(vertical);
            let mut target = BTreeSet::new();
            for y in -v..=v {
                for z in -h..=h {
                    for x in -h..=h {
                        let p = offset(center, [x, y, z]);
                        if valid(p) {
                            target.insert(p);
                        }
                    }
                }
            }
            let mut add: Vec<_> = target
                .iter()
                .copied()
                .filter(|p| !self.resident.contains_key(p))
                .collect();
            let mut remove: Vec<_> = self
                .resident
                .keys()
                .copied()
                .filter(|p| !target.contains(p))
                .collect();
            add.sort_unstable_by_key(|&p| (distance(p, center), p));
            remove.sort_unstable_by_key(|&p| (Reverse(distance(p, center)), p));
            self.plan = Plan {
                focus: Some(key),
                loads: add.into(),
                unloads: remove.into(),
                cap: target.len().max(self.resident.len()),
                load_next: true,
            };
        }
        let mut step = StreamStep::default();
        for _ in 0..budget {
            let do_load = !self.plan.loads.is_empty()
                && (self.plan.unloads.is_empty()
                    || (self.plan.load_next && self.resident.len() < self.plan.cap));
            if do_load {
                let p = self.plan.loads.pop_front().unwrap();
                let mut c = generate(self.seed, p.map(|v| v * EDGE));
                if let Some(e) = self.edits.get(&p) {
                    for (&l, &id) in e {
                        let [x, y, z] = l.map(usize::from);
                        c.set(x, y, z, id).expect("saved local coordinate");
                    }
                }
                self.resident.insert(p, c);
                self.dirty.insert(p);
                self.invalidate_neighbors(p);
                step.loaded.push(p);
                self.plan.load_next = false;
            } else if let Some(p) = self.plan.unloads.pop_front() {
                self.resident.remove(&p);
                self.dirty.remove(&p);
                self.invalidate_neighbors(p);
                step.unloaded.push(p);
                self.plan.load_next = true;
            } else {
                break;
            }
        }
        step.remaining = self.plan.loads.len() + self.plan.unloads.len();
        Ok(step)
    }
    /// Number of resident chunks awaiting a mesh rebuild.
    #[must_use]
    pub fn dirty_len(&self) -> usize {
        self.dirty.len()
    }

    /// Pops a stable, bounded batch of resident chunk coordinates that need new meshes.
    pub fn take_dirty(&mut self, budget: usize) -> Vec<ChunkPos> {
        let mut out = Vec::new();
        for _ in 0..budget {
            if let Some(p) = self.dirty.pop_first() {
                out.push(p);
            } else {
                break;
            }
        }
        out
    }
    /// Local-space mesh with shared solid faces culled. Use chunk position for placement (or a floating origin).
    #[must_use]
    pub fn mesh(&self, p: ChunkPos) -> Option<Vec<FaceQuad>> {
        let c = self.resident.get(&p)?;
        let [pos_x, neg_x, pos_y, neg_y, pos_z, neg_z] =
            DIRECTIONS.map(|d| self.resident.get(&offset(p, d)));
        Some(c.emit_quads_with_neighbors(ChunkNeighbors {
            pos_x,
            neg_x,
            pos_y,
            neg_y,
            pos_z,
            neg_z,
        }))
    }
    /// Canonical order independent of the order in which cells were changed or chunks streamed.
    #[must_use]
    pub fn snapshot(&self) -> VoxelWorldSave {
        let edits = self
            .edits
            .iter()
            .flat_map(|(p, changes)| {
                changes.iter().map(move |(l, &value)| VoxelEdit {
                    position: std::array::from_fn(|i| p[i] * EDGE + i32::from(l[i])),
                    value,
                })
            })
            .collect();
        VoxelWorldSave {
            generator_version: GENERATOR_VERSION,
            seed: self.seed,
            edits,
        }
    }
    pub fn from_snapshot(save: VoxelWorldSave) -> Result<Self, WorldError> {
        if save.generator_version != GENERATOR_VERSION {
            return Err(WorldError::UnsupportedGenerator(save.generator_version));
        }
        let mut w = Self::new(save.seed);
        let mut seen = BTreeSet::new();
        for e in save.edits {
            if !seen.insert(e.position) {
                return Err(WorldError::DuplicateEdit(e.position));
            }
            w.set_voxel(e.position, e.value);
        }
        Ok(w)
    }
}
