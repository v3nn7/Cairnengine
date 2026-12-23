//! Persistent coordination of the already-public voxel, biome, drainage, construction,
//! navigation-input and distant-terrain contracts. No GPU or game-specific dependency.
use crate::{
    next_13_biome_world as biome,
    next_14_hydrology::{HydroChunk, HydroError},
    next_18_voxel_structure::{self as structure, Footing, Structure},
    next_19_structural_support::{Role, SupportGraph, SupportReport},
    next_20_world_journal::{JournalError, MAX_BATCH_EDITS, WorldJournal},
    next_21_poi_placement::{PoiPlacement, PoiPlacer, PoiRule, PoiTerrain},
    next_22_terrain_distance as far,
    voxel_chunk::{AIR_ID, VoxelId},
    voxel_runtime::{TerrainFrame, TerrainRuntime},
    voxel_terrain::{base_voxel, surface_height},
    voxel_world::{ChunkPos, VoxelEdit, VoxelWorld, WorldError, split_cell},
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
mod water;
use water::Tiles;
pub use water::{WaterPatch, WaterRegion};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub type Xz = [i32; 2];
fn invalid(msg: &str) -> Box<dyn std::error::Error + Send + Sync> {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, msg).into()
}
pub type StructurePolicy = fn([i32; 3], VoxelId) -> Role;
fn default_policy(_: [i32; 3], id: VoxelId) -> Role {
    if id <= crate::voxel_terrain::GRASS {
        Role::Foundation
    } else {
        Role::Member
    }
}
#[derive(Clone, Copy, Debug)]
pub struct WorldView {
    pub focus: ChunkPos,
    pub horizontal: u8,
    pub vertical: u8,
    pub distant: u16,
    pub anchor: [i32; 3],
}
impl Default for WorldView {
    fn default() -> Self {
        Self {
            focus: [0; 3],
            horizontal: 1,
            vertical: 1,
            distant: 16,
            anchor: [0; 3],
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct WorldBudget {
    pub stream: usize,
    pub cook: usize,
    pub far: usize,
    pub water_substeps: u32,
    pub request_hydrology: bool,
}
impl Default for WorldBudget {
    fn default() -> Self {
        Self {
            stream: 4,
            cook: 4,
            far: 4,
            water_substeps: 8,
            request_hydrology: true,
        }
    }
}
pub struct WorldFrame {
    pub terrain: TerrainFrame,
    pub far: far::Frame,
    /// Replaced biome bytes and removed columns. Vertical owners share a single tile.
    pub biome_added: Vec<(Xz, Arc<biome::BiomeMap>)>,
    pub biome_removed: Vec<Xz>,
    /// Live prefab delta: only one when the chunk containing an eligible support cell is cooked.
    pub poi_added: Vec<PoiPlacement>,
    pub poi_removed: Vec<PoiPlacement>,
    /// Static hydrology tile lifecycle. Fetch authoritative surface_texels for active solver regions.
    pub hydro_added: Vec<(Xz, Arc<HydroChunk>)>,
    pub hydro_removed: Vec<Xz>,
}
pub struct EditResult {
    pub revision: u64,
    pub changed: usize,
    pub support: SupportReport,
}

enum Source {
    Memory(TerrainRuntime, u64),
    Journal(WorldJournal),
}
impl Source {
    fn rt(&self) -> &TerrainRuntime {
        match self {
            Self::Memory(rt, _) => rt,
            Self::Journal(j) => j.runtime(),
        }
    }
    fn revision(&self) -> u64 {
        match self {
            Self::Memory(_, r) => *r,
            Self::Journal(j) => j.revision(),
        }
    }
    fn tick(
        &mut self,
        v: WorldView,
        b: WorldBudget,
    ) -> std::result::Result<TerrainFrame, WorldError> {
        match self {
            Self::Memory(rt, _) => rt.tick(v.focus, v.horizontal, v.vertical, b.stream, b.cook),
            Self::Journal(j) => j.tick(v.focus, v.horizontal, v.vertical, b.stream, b.cook),
        }
    }
}

struct BedIndex {
    seed: u64,
    columns: BTreeMap<Xz, BTreeMap<i32, VoxelId>>,
    /// Map only deviating top faces. Immutable snapshots copied on write for a worker.
    faces: Arc<BTreeMap<Xz, i32>>,
}
impl BedIndex {
    fn new(world: &VoxelWorld) -> Self {
        let mut me = Self {
            seed: world.seed(),
            columns: BTreeMap::new(),
            faces: Default::default(),
        };
        let mut changed = BTreeSet::new();
        for e in world.snapshot().edits {
            me.store(e);
            changed.insert([e.position[0], e.position[2]]);
        }
        me.recompute(&changed);
        me
    }
    fn store(&mut self, e: VoxelEdit) {
        let [x, y, z] = e.position;
        let key = [x, z];
        if base_voxel(self.seed, e.position) == e.value {
            if let Some(col) = self.columns.get_mut(&key) {
                col.remove(&y);
                if col.is_empty() {
                    self.columns.remove(&key);
                }
            }
        } else {
            self.columns.entry(key).or_default().insert(y, e.value);
        }
    }
    fn face(&self, p: Xz) -> i32 {
        self.faces
            .get(&p)
            .copied()
            .unwrap_or_else(|| surface_height(self.seed, p[0], p[1]) + 1)
    }
    fn recompute(&mut self, keys: &BTreeSet<Xz>) -> BTreeSet<Xz> {
        let mut changed = BTreeSet::new();
        for &p in keys {
            let orig = surface_height(self.seed, p[0], p[1]);
            let mut y = orig;
            if let Some(col) = self.columns.get(&p) {
                // Excavations below the original surface matter only if contiguous with the top.
                while col.get(&y) == Some(&AIR_ID) {
                    if y == i32::MIN {
                        break;
                    }
                    y -= 1;
                }
                if let Some((&h, _)) = col.iter().rev().find(|(_, id)| **id != AIR_ID) {
                    y = y.max(h);
                }
            }
            let new = y.saturating_add(1);
            if self.face(p) != new {
                changed.insert(p);
                let out = Arc::make_mut(&mut self.faces);
                if new == orig + 1 {
                    out.remove(&p);
                } else {
                    out.insert(p, new);
                }
            }
        }
        changed
    }
}
/// Use the actual top of an edited column, not just the generator's old candidate surface.
struct ActualSurface<'a>(&'a VoxelWorld, &'a BedIndex);
impl PoiTerrain for ActualSurface<'_> {
    fn world_seed(&self) -> u64 {
        self.0.seed()
    }
    fn ground(&self, x: i32, z: i32) -> Option<(i32, VoxelId)> {
        let y = self.1.face([x, z]).checked_sub(1)?;
        let id = self.0.voxel([x, y, z]);
        (id != AIR_ID).then_some((y, id))
    }
    fn clear(&self, x: i32, z: i32, bottom: i32, top: i32) -> bool {
        (bottom..=top).all(|y| self.0.voxel([x, y, z]) == AIR_ID)
    }
}

pub struct WorldSimulation {
    source: Source,
    support: SupportGraph<StructurePolicy>,
    bed: BedIndex,
    placer: PoiPlacer,
    far: far::TerrainDistance,
    owners: BTreeMap<Xz, BTreeSet<i32>>,
    biomes: BTreeMap<Xz, Arc<biome::BiomeMap>>,
    poi: BTreeMap<Xz, PoiPlacement>,
    replan: BTreeSet<Xz>,
    hydro_visible: BTreeMap<Xz, Arc<HydroChunk>>,
    tiles: Tiles,
    hydro_epoch: u64,
    region: Option<WaterRegion>,
    patch: Option<WaterPatch>,
}
impl WorldSimulation {
    pub fn new(seed: u64, rules: Vec<PoiRule>) -> Result<Self> {
        Self::make(
            Source::Memory(TerrainRuntime::new(seed), 0),
            rules,
            default_policy,
        )
    }
    pub fn from_journal(journal: WorldJournal, rules: Vec<PoiRule>) -> Result<Self> {
        Self::make(Source::Journal(journal), rules, default_policy)
    }
    pub fn with_policy(
        rt: TerrainRuntime,
        rules: Vec<PoiRule>,
        classify: StructurePolicy,
    ) -> Result<Self> {
        Self::make(Source::Memory(rt, 0), rules, classify)
    }
    fn make(source: Source, rules: Vec<PoiRule>, policy: StructurePolicy) -> Result<Self> {
        let w = source.rt().world();
        let (support, _) = SupportGraph::with_policy(w, policy);
        let bed = BedIndex::new(w);
        let placer = PoiPlacer::new(w.seed(), rules)?;
        let mut s = Self {
            source,
            support,
            bed,
            placer,
            far: far::TerrainDistance::new(1024),
            owners: Default::default(),
            biomes: Default::default(),
            poi: Default::default(),
            replan: Default::default(),
            hydro_visible: Default::default(),
            tiles: Tiles::new(),
            hydro_epoch: 0,
            region: None,
            patch: None,
        };
        // Also handle a caller handing over a runtime that already cooked chunks.
        let loaded: Vec<_> = s.runtime().chunks().map(|p| p.coord).collect();
        for [x, y, z] in loaded {
            s.owners.entry([x, z]).or_default().insert(y);
            s.replan.insert([x, z]);
        }
        Ok(s)
    }
    pub fn runtime(&self) -> &TerrainRuntime {
        self.source.rt()
    }
    pub fn revision(&self) -> u64 {
        self.source.revision()
    }
    /// First air height above the highest solid in this column, including journaled edits.
    pub fn top_face_y(&self, cell: Xz) -> i32 {
        self.bed.face(cell)
    }
    pub fn support(&self) -> &SupportGraph<StructurePolicy> {
        &self.support
    }
    pub fn water(&self) -> Option<&WaterPatch> {
        self.patch.as_ref()
    }
    pub fn biome(&self, p: Xz) -> Option<&biome::BiomeMap> {
        self.biomes.get(&p).map(Arc::as_ref)
    }
    pub fn hydrology(&self, p: Xz) -> Option<&HydroChunk> {
        self.tiles.ready.get(&p).map(Arc::as_ref)
    }
    /// One renderer-facing Y/depth/unit-flow tile with halos. Active SWE cells override the
    /// static seed, so excavation and flow show up without drawing a second water surface.
    /// Dynamic values may change every physics tick even without a stream replacement.
    pub fn surface_texels(&self, key: Xz, origin_y: i32) -> Option<Vec<[f32; 4]>> {
        let patch = self.water();
        let stat = self
            .hydrology(key)
            .or_else(|| patch.and_then(|w| w.halos.get(&key)).map(Arc::as_ref));
        let base = key.map(|n| n.checked_mul(crate::voxel_chunk::CHUNK_SIZE as i32));
        let [Some(bx), Some(bz)] = base else {
            return None;
        };
        // Halos require either an available static tile or complete dynamic coverage.
        let n = crate::next_14_hydrology::TILE_EDGE;
        let mut out = stat
            .map(|tile| tile.texels(origin_y))
            .unwrap_or_else(|| vec![[0.; 4]; n * n]);
        for (i, pixel) in out.iter_mut().enumerate() {
            let p = [
                bx.saturating_add((i % n) as i32 - 1),
                bz.saturating_add((i / n) as i32 - 1),
            ];
            if let Some(c) = patch.and_then(|w| w.sample(p)) {
                let [vx, vz] = c.velocity();
                let length = vx.hypot(vz);
                let (dx, dz) = if length > 1e-10 {
                    ((vx / length) as f32, (vz / length) as f32)
                } else {
                    (0., 0.)
                };
                *pixel = [
                    (c.surface_y().unwrap_or(f64::from(c.bed)) - f64::from(origin_y)) as f32,
                    c.depth as f32,
                    dx,
                    dz,
                ];
            } else if stat.is_none() {
                return None;
            }
        }
        Some(out)
    }
    pub fn hydrology_errors(&self) -> &BTreeMap<Xz, HydroError> {
        &self.tiles.failed
    }
    pub fn active_pois(&self) -> impl Iterator<Item = &PoiPlacement> {
        self.poi.values()
    }
    pub fn far_resident(&self) -> impl ExactSizeIterator<Item = &far::Upload> {
        self.far.resident()
    }

    /// Request a fixed connected basin. LOD varies with the view; walking away never deletes
    /// its simulated mass or silently replaces it with the original river on return.
    pub fn request_water(&mut self, region: WaterRegion) -> Result<()> {
        region.validate()?;
        if self.region.is_some_and(|r| r != region) {
            return Err(invalid(
                "the running water region cannot be replaced implicitly",
            ));
        }
        self.region = Some(region);
        Ok(())
    }
    /// Explicit loading-screen/headless barrier for initial hydrology. Normal ticks never wait.
    pub fn prime_water(&mut self) -> Result<()> {
        let region = self
            .region
            .ok_or_else(|| invalid("no water region requested"))?;
        let keys: BTreeSet<_> = region.iter().collect();
        while self.patch.is_none() {
            if let Some(e) = keys.iter().find_map(|p| self.tiles.failed.get(p)) {
                return Err((*e).into());
            }
            if self.try_seed()? {
                break;
            }
            self.tiles
                .queue(self.hydro_epoch, &self.bed, keys.iter().copied())?;
            self.tiles.poll(self.hydro_epoch, &keys, true)?;
        }
        Ok(())
    }
    fn try_seed(&mut self) -> Result<bool> {
        if self.patch.is_none()
            && let Some(r) = self.region
            && r.iter().all(|p| self.tiles.ready.contains_key(&p))
        {
            self.patch = Some(WaterPatch::seed(r, &self.tiles.ready)?);
        }
        Ok(self.patch.is_some())
    }
    /// Conditional atomic edits, including unloaded cells. On a journaled world the WAL
    /// must fsync before any observation changes. A no-op never invalidates water or POIs.
    pub fn edit(&mut self, expected: u64, edits: &[VoxelEdit]) -> Result<EditResult> {
        let rev = self.revision();
        if expected != rev {
            return Err(JournalError::RevisionMismatch {
                expected,
                actual: rev,
            }
            .into());
        }
        if edits.len() > MAX_BATCH_EDITS {
            return Err(JournalError::TooLarge.into());
        }
        let mut unique = BTreeSet::new();
        let mut changed = Vec::new();
        for &e in edits {
            if !unique.insert(e.position) {
                return Err(WorldError::DuplicateEdit(e.position).into());
            }
            if self.runtime().world().voxel(e.position) != e.value {
                changed.push(e);
            }
        }
        let refined = match &self.patch {
            Some(w) => {
                w.prepared_resolution(changed.iter().map(|e| [e.position[0], e.position[2]]))?
            }
            None => None,
        };
        match &mut self.source {
            Source::Journal(j) => {
                j.commit(rev, &changed)?;
            }
            Source::Memory(rt, r) => {
                if !changed.is_empty() {
                    *r = r.checked_add(1).ok_or(JournalError::RevisionOverflow)?;
                    for e in &changed {
                        rt.set_voxel(e.position, e.value);
                    }
                }
            }
        }
        if let Some(refined) = refined {
            self.patch = Some(refined);
        }
        let support = self
            .support
            .after_edits(self.source.rt().world(), changed.iter().map(|e| e.position));
        let mut columns = BTreeSet::new();
        let mut chunks = BTreeSet::new();
        for &e in &changed {
            self.bed.store(e);
            columns.insert([e.position[0], e.position[2]]);
            let [x, _, z] = split_cell(e.position).0;
            chunks.insert([x, z]);
        }
        let modified = self.bed.recompute(&columns);
        if !modified.is_empty() {
            self.hydro_epoch = self.revision();
            self.tiles.invalidate();
            if let Some(patch) = &mut self.patch {
                patch.update_beds(&self.bed, &modified);
            }
        }
        let r = self.placer.edit_radius();
        for &col in self.owners.keys() {
            if chunks
                .iter()
                .any(|c| col[0].abs_diff(c[0]) <= r as u32 && col[1].abs_diff(c[1]) <= r as u32)
            {
                self.replan.insert(col);
            }
        }
        Ok(EditResult {
            revision: self.revision(),
            changed: changed.len(),
            support,
        })
    }
    /// The caller owns stable structure IDs and their metadata. Use the trusted previous
    /// piece; never infer ownership of arbitrary terrain from equal material IDs.
    pub fn replace_structure(
        &mut self,
        expected: u64,
        old: Option<&Structure>,
        new: Option<&Structure>,
        footing: Footing,
    ) -> Result<EditResult> {
        let rev = self.revision();
        if rev != expected {
            return Err(JournalError::RevisionMismatch {
                expected,
                actual: rev,
            }
            .into());
        }
        let changes =
            structure::preview(self.runtime().world(), old, new, footing)?.into_changes()?;
        self.edit(expected, &changes.after)
    }
    pub fn tick(&mut self, v: WorldView, b: WorldBudget, dt: f64) -> Result<WorldFrame> {
        self.tick_visible(v, b, dt, |_| true)
    }
    pub fn tick_visible(
        &mut self,
        v: WorldView,
        b: WorldBudget,
        dt: f64,
        visible: impl FnMut(far::Bounds) -> bool,
    ) -> Result<WorldFrame> {
        if !dt.is_finite() || dt < 0. {
            return Err(invalid("world dt must be finite and nonnegative"));
        }
        let terrain = self.source.tick(v, b)?;
        for &[x, y, z] in &terrain.removed {
            let k = [x, z];
            if let Some(ys) = self.owners.get_mut(&k) {
                ys.remove(&y);
                if ys.is_empty() {
                    self.owners.remove(&k);
                }
                self.replan.insert(k);
            }
        }
        for p in &terrain.replaced {
            let [x, y, z] = p.coord;
            let k = [x, z];
            if self.owners.entry(k).or_default().insert(y) {
                self.replan.insert(k);
            }
        }
        let mut poi_added = Vec::new();
        let mut poi_removed = Vec::new();
        let mut biome_added = Vec::new();
        let mut biome_removed = Vec::new();
        for k in std::mem::take(&mut self.replan) {
            if self.owners.contains_key(&k) {
                if let std::collections::btree_map::Entry::Vacant(e) = self.biomes.entry(k)
                    && let Some(map) = biome::BiomeMap::for_chunk(self.bed.seed, k)
                {
                    let map = Arc::new(map);
                    e.insert(map.clone());
                    biome_added.push((k, map));
                }
            } else if self.biomes.remove(&k).is_some() {
                biome_removed.push(k);
            }
            let next = self
                .owners
                .get(&k)
                .and_then(|_| {
                    self.placer.plan_column_with(
                        &ActualSurface(self.source.rt().world(), &self.bed),
                        k,
                        |_, [x, _, z]| {
                            biome::sample(self.bed.seed, x, z).dominant() != biome::Biome::Wetland
                        },
                    )
                })
                .filter(|p| self.source.rt().chunk(p.chunk_transform().0).is_some());
            if self.poi.get(&k).copied() != next {
                if let Some(old) = self.poi.remove(&k) {
                    poi_removed.push(old);
                }
                if let Some(new) = next {
                    self.poi.insert(k, new);
                    poi_added.push(new);
                }
            }
        }
        let far = self.far.tick(
            self.source.rt(),
            far::View {
                focus: v.focus,
                editable_radius: v.horizontal,
                radius: v.distant,
                anchor: v.anchor,
            },
            b.far,
            visible,
        )?;
        let mut wanted: BTreeSet<_> = self.owners.keys().copied().collect();
        let pinned: Vec<_> = self
            .region
            .filter(|_| self.patch.is_none())
            .into_iter()
            .flat_map(WaterRegion::iter)
            .collect();
        wanted.extend(pinned.iter().copied());
        self.tiles.retain(&wanted);
        self.tiles.poll(self.hydro_epoch, &wanted, false)?;
        if b.request_hydrology {
            let mut keys: Vec<_> = wanted.iter().copied().collect();
            keys.sort_by_key(|k| {
                (i64::from(k[0]) - i64::from(v.focus[0])).abs()
                    + (i64::from(k[1]) - i64::from(v.focus[2])).abs()
            });
            self.tiles
                .queue(self.hydro_epoch, &self.bed, pinned.into_iter().chain(keys))?;
        }
        self.try_seed()?;
        if let Some(p) = self.patch.as_mut() {
            p.step(v.focus, dt, b.water_substeps)?;
        }
        if let Some(water) = &mut self.patch {
            for (key, tile) in &self.tiles.ready {
                if let Some(halo) = water.halos.get_mut(key) {
                    *halo = Arc::clone(tile);
                }
            }
        }
        let halos = self.patch.as_ref().map(|w| &w.halos);
        let mut hydro_added = Vec::new();
        let mut hydro_removed = Vec::new();
        self.hydro_visible.retain(|p, _| {
            let keep = self.owners.contains_key(p)
                && (self.tiles.ready.contains_key(p)
                    || halos.is_some_and(|tiles| tiles.contains_key(p)));
            if !keep {
                hydro_removed.push(*p);
            }
            keep
        });
        for p in self.owners.keys() {
            let Some(tile) = self
                .tiles
                .ready
                .get(p)
                .or_else(|| halos.and_then(|tiles| tiles.get(p)))
            else {
                continue;
            };
            if self
                .hydro_visible
                .get(p)
                .is_none_or(|old| !Arc::ptr_eq(old, tile))
            {
                self.hydro_visible.insert(*p, Arc::clone(tile));
                hydro_added.push((*p, Arc::clone(tile)));
            }
        }
        Ok(WorldFrame {
            terrain,
            far,
            poi_added,
            poi_removed,
            biome_added,
            biome_removed,
            hydro_added,
            hydro_removed,
        })
    }
}
