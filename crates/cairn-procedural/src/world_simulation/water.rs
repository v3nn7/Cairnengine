//! The live solver owns the sole inventory of a closed water region. Static river/lake
//! classifications seed only the first frame; neither LOD nor a new hydrology revision refills it.
use super::{BedIndex, Result, Xz, invalid};
use crate::next_14_hydrology::{HydroChunk, HydroError, Hydrology, Settings};
use crate::next_15_shallow_water::{Cell, ShallowWater};
use crate::next_16_water_lod::{LodError, Step, WaterLod};
use crate::voxel_chunk::CHUNK_SIZE as N;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, mpsc};
use std::thread;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct WaterRegion {
    /// Southwest chunk, not a cell or floating-point world origin.
    pub origin: Xz,
    /// Rectangular connected domain, 1..=8 chunks per axis.
    pub size: [u8; 2],
}
impl WaterRegion {
    pub(super) fn validate(self) -> Result<()> {
        for axis in 0..2 {
            if !(1..=8).contains(&self.size[axis]) {
                return Err(invalid("water region must be 1..8 chunks on each axis"));
            }
            let last = i64::from(self.origin[axis]) + i64::from(self.size[axis]) - 1;
            if i32::try_from(i64::from(self.origin[axis]) * N as i64).is_err()
                || i32::try_from(last * N as i64 + N as i64 - 1).is_err()
            {
                return Err(invalid("water region leaves signed voxel space"));
            }
        }
        Ok(())
    }
    pub(super) fn iter(self) -> impl Iterator<Item = Xz> {
        (0..i32::from(self.size[1])).flat_map(move |z| {
            (0..i32::from(self.size[0])).map(move |x| [self.origin[0] + x, self.origin[1] + z])
        })
    }
    fn local(self, cell: Xz) -> Option<[usize; 2]> {
        let local = [0, 1].map(|i| i64::from(cell[i]) - i64::from(self.origin[i]) * N as i64);
        (0..2)
            .all(|i| (0..i64::from(self.size[i]) * N as i64).contains(&local[i]))
            .then(|| local.map(|v| v as usize))
    }
}
#[derive(Clone)]
pub struct WaterPatch {
    region: WaterRegion,
    // Keep a complete halo at the edge of the closed domain even on the frame a
    // bed edit invalidates static drainage. Only halo data, never a second inventory.
    pub(super) halos: BTreeMap<Xz, Arc<HydroChunk>>,
    solver: ShallowWater,
    lod: WaterLod,
    pending: f64,
}
impl WaterPatch {
    pub(super) fn seed(
        region: WaterRegion,
        chunks: &BTreeMap<Xz, Arc<HydroChunk>>,
    ) -> Result<Self> {
        let [w, h] = region.size.map(|v| usize::from(v) * N);
        let mut beds = vec![0.; w * h];
        let mut depths = vec![0.; w * h];
        for key in region.iter() {
            let tile = chunks
                .get(&key)
                .ok_or_else(|| invalid("water tile not ready"))?;
            let [bx, bz] = [0, 1].map(|i| (key[i] - region.origin[i]) as usize * N);
            for z in 0..N {
                for x in 0..N {
                    let i = (bz + z) * w + bx + x;
                    let col = tile.get([x as i32, z as i32]).unwrap();
                    beds[i] = col.bed_y as f32;
                    depths[i] = col.depth();
                }
            }
        }
        let mut solver = ShallowWater::new(w, h, 1., &beds)?;
        for (i, d) in depths.into_iter().enumerate() {
            if d > 0. {
                solver.set_water(i % w, i / w, d, [0.; 2])?;
            }
        }
        let lod = WaterLod::new(w, h, 1., solver.cells().to_vec())?;
        Ok(Self {
            region,
            halos: region
                .iter()
                .map(|key| (key, Arc::clone(&chunks[&key])))
                .collect(),
            solver,
            lod,
            pending: 0.,
        })
    }
    pub fn region(&self) -> WaterRegion {
        self.region
    }
    pub fn dimensions(&self) -> (usize, usize, f32) {
        self.lod.dimensions()
    }
    pub fn level(&self) -> usize {
        self.lod.level()
    }
    pub fn volume_m3(&self) -> f64 {
        self.solver.volume_m3()
    }
    pub fn pending_seconds(&self) -> f64 {
        self.pending
    }
    pub fn cells(&self) -> &[Cell] {
        self.solver.cells()
    }
    /// World XZ, returned cell at current LOD; a dry cell has no surface_y.
    pub fn sample(&self, pos: Xz) -> Option<&Cell> {
        let [x, z] = self.region.local(pos)?;
        self.solver.cell(x >> self.level(), z >> self.level())
    }
    fn change(&mut self, step: Step) -> Result<()> {
        if step != Step::Hold {
            self.lod.sync(self.solver.cells())?;
            match self.lod.transition(step) {
                Ok(()) => self
                    .solver
                    .restore_grid(self.lod.dimensions(), self.lod.cells())?,
                Err(LodError::MixedWall | LodError::UnalignedExtent) if step == Step::Coarsen => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
    pub(super) fn prepared_resolution(
        &self,
        mut keys: impl Iterator<Item = Xz>,
    ) -> Result<Option<Self>> {
        if self.level() == 0 || !keys.any(|p| self.region.local(p).is_some()) {
            return Ok(None);
        }
        // This uncommon coarse-to-fine transaction is staged, not published before WAL fsync.
        let mut staged = self.clone();
        while staged.level() > 0 {
            staged.change(Step::Refine)?;
        }
        Ok(Some(staged))
    }
    pub(super) fn update_beds(&mut self, index: &BedIndex, changed: &BTreeSet<Xz>) {
        for &p in changed {
            if let Some([x, z]) = self.region.local(p) {
                // The prevalidated resolution has restored unit cells. Both integer bounds and elevation are valid.
                self.solver
                    .set_bed(x, z, index.face(p) as f32)
                    .expect("validated unit-grid bed");
            }
        }
    }
    pub(super) fn step(&mut self, focus: [i32; 3], dt: f64, substeps: u32) -> Result<()> {
        let mut d2 = 0f64;
        for (i, f) in [focus[0], focus[2]].into_iter().enumerate() {
            let c = (f as f64 + 0.5) * N as f64;
            let lo = self.region.origin[i] as f64 * N as f64;
            let hi = lo + self.region.size[i] as f64 * N as f64;
            d2 += (c - c.clamp(lo, hi)).powi(2);
        }
        self.change(self.lod.suggest(d2.sqrt() as f32, 32., 64., 3)?)?;
        let t = self.pending + dt;
        if !t.is_finite() {
            return Err(invalid("water simulation time overflow"));
        }
        self.pending = self.solver.advance(t, substeps)?.remaining_seconds;
        Ok(())
    }
}
type Work = (u64, u64, Arc<BTreeMap<Xz, i32>>, Xz);
type Output = (u64, Xz, std::result::Result<HydroChunk, HydroError>);
/// One bounded worker per active world, never one thread per tile. The solver sees the
/// full immutable terrain, including sparse overrides outside the current streaming window.
pub(super) struct Tiles {
    tx: Option<mpsc::SyncSender<Work>>,
    rx: Option<mpsc::Receiver<Output>>,
    busy: bool,
    pub ready: BTreeMap<Xz, Arc<HydroChunk>>,
    pub failed: BTreeMap<Xz, HydroError>,
}
impl Tiles {
    pub fn new() -> Self {
        Self {
            tx: None,
            rx: None,
            busy: false,
            ready: BTreeMap::new(),
            failed: BTreeMap::new(),
        }
    }
    fn start(&mut self) -> Result<()> {
        if self.tx.is_some() {
            return Ok(());
        }
        let (tx, jobs) = mpsc::sync_channel::<Work>(1);
        let (done, rx) = mpsc::channel::<Output>();
        thread::Builder::new()
            .name("cairn-drainage".into())
            .spawn(move || {
                let mut worker: Option<(u64, Hydrology)> = None;
                while let Ok((epoch, seed, bed, p)) = jobs.recv() {
                    if worker.as_ref().map(|w| w.0) != Some(epoch) {
                        worker = Some((
                            epoch,
                            Hydrology::from_bed(
                                move |xz| {
                                    bed.get(&xz).copied().unwrap_or_else(|| {
                                        crate::voxel_terrain::surface_height(seed, xz[0], xz[1]) + 1
                                    })
                                },
                                Settings::default(),
                            ),
                        ));
                    }
                    let result = worker.as_mut().unwrap().1.chunk(p);
                    if done.send((epoch, p, result)).is_err() {
                        break;
                    }
                }
            })?;
        self.tx = Some(tx);
        self.rx = Some(rx);
        Ok(())
    }
    pub fn invalidate(&mut self) {
        self.ready.clear();
        self.failed.clear();
    }
    pub fn retain(&mut self, wanted: &BTreeSet<Xz>) {
        self.ready.retain(|p, _| wanted.contains(p));
        self.failed.retain(|p, _| wanted.contains(p));
    }
    pub fn poll(&mut self, epoch: u64, wanted: &BTreeSet<Xz>, block: bool) -> Result<()> {
        if !self.busy {
            return Ok(());
        }
        let rx = self.rx.as_ref().unwrap();
        let reply = if block {
            Some(rx.recv().map_err(|_| invalid("drainage worker stopped"))?)
        } else {
            match rx.try_recv() {
                Ok(r) => Some(r),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(_) => return Err(invalid("drainage worker stopped")),
            }
        };
        if let Some((e, p, r)) = reply {
            self.busy = false;
            if e == epoch && wanted.contains(&p) {
                match r {
                    Ok(tile) => {
                        self.ready.insert(p, Arc::new(tile));
                    }
                    Err(err) => {
                        self.failed.insert(p, err);
                    }
                }
            }
        }
        Ok(())
    }
    pub fn queue(
        &mut self,
        epoch: u64,
        bed: &BedIndex,
        keys: impl IntoIterator<Item = Xz>,
    ) -> Result<()> {
        if self.busy {
            return Ok(());
        }
        if let Some(p) = keys
            .into_iter()
            .find(|p| !self.ready.contains_key(p) && !self.failed.contains_key(p))
        {
            self.start()?;
            self.tx
                .as_ref()
                .unwrap()
                .send((epoch, bed.seed, Arc::clone(&bed.faces), p))
                .map_err(|_| invalid("drainage worker disconnected"))?;
            self.busy = true;
        }
        Ok(())
    }
}
