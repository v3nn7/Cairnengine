use super::{COLUMNS, Cell, Chunk, DynamicNav, EDGE, Tile};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

/// The agent occupies one column. Rise/drop and standing height are measured
/// in voxels. A material cost of zero forbids standing on that solid.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub height: u8,
    pub max_rise: u8,
    pub max_drop: u8,
    pub uphill_per_voxel: u16,
    pub entry_cost: fn(u16) -> u16,
    pub max_cost: u64,
    /// Total heap pops, including superseded entries and retries after edits.
    pub max_pops: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            height: 2,
            max_rise: 1,
            max_drop: 1,
            uphill_per_voxel: 1,
            entry_cost: |_| 1,
            max_cost: u64::MAX,
            max_pops: 4096,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Request {
    pub id: u64,
    pub start: Cell,
    pub goal: Cell,
    pub limits: Limits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitError {
    InvalidLimits,
    QueueFull,
}

impl std::fmt::Display for SubmitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidLimits => "invalid navigation height, rise, drop or pop budget",
            Self::QueueFull => "navigation request queue full",
        })
    }
}

impl std::error::Error for SubmitError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    BlockedStart,
    BlockedGoal,
    Unreachable,
    /// At least one branch was pruned by the inclusive cost ceiling.
    CostLimit,
    SearchLimit,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Path {
    /// Ordered feet cells, including both endpoints.
    pub cells: Vec<Cell>,
    /// Entry charges plus uphill costs. The starting cell is free.
    pub cost: u64,
    pub(super) dependencies: BTreeMap<Chunk, Option<u64>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ResultItem {
    pub id: u64,
    pub pops: u32,
    pub outcome: Result<Path, Failure>,
}

// Record both hits and misses, including support and headroom on other floors.
// Pending data pauses the search. Unloaded chunks are impassable.
struct View<'a> {
    tiles: &'a BTreeMap<Chunk, Tile>,
    reads: &'a mut BTreeMap<Chunk, Option<u64>>,
    waiting: Option<Chunk>,
}

impl View<'_> {
    fn column(&mut self, cell: Cell) -> Option<(&Tile, usize, usize)> {
        let coord = cell.map(|v| v.div_euclid(EDGE as i32));
        let tile = self.tiles.get(&coord);
        self.reads.insert(coord, tile.map(|t| t.revision));
        let tile = tile?;
        if tile.masks.is_none() {
            self.waiting = Some(coord);
            return None;
        }
        let [x, y, z] = cell.map(|v| v.rem_euclid(EDGE as i32) as usize);
        Some((tile, x + z * EDGE, y))
    }

    fn clear(&mut self, [x, mut y, z]: Cell, mut height: usize) -> bool {
        loop {
            let Some((tile, col, offset)) = self.column([x, y, z]) else {
                return false;
            };
            let count = height.min(EDGE - offset);
            let bits = tile.masks.as_ref().unwrap()[col] >> offset;
            if bits & ((1 << count) - 1) != 0 {
                return false;
            }
            height -= count;
            if height == 0 {
                return true;
            }
            let Some(next) = y.checked_add(count as i32) else {
                return false;
            };
            y = next;
        }
    }

    fn entry(&mut self, cell: Cell, extra: usize, limits: Limits) -> Option<u64> {
        let [x, y, z] = cell;
        let (tile, col, offset) = self.column([x, y.checked_sub(1)?, z])?;
        let material = tile.voxels[col + COLUMNS * offset];
        if material == 0 {
            return None;
        }
        let cost = (limits.entry_cost)(material);
        (cost > 0 && self.clear(cell, usize::from(limits.height) + extra))
            .then_some(u64::from(cost))
    }
}

// Each traversable step costs at least one. The unavoidable net climb is
// also a lower bound, even when the best path changes storeys.
fn estimate([x, y, z]: Cell, req: Request) -> u64 {
    let [gx, gy, gz] = req.goal;
    let rise = i64::from(gy) - i64::from(y);
    u64::from(gx.abs_diff(x))
        + u64::from(gz.abs_diff(z))
        + rise.max(0) as u64 * u64::from(req.limits.uphill_per_voxel)
}

// Minimum f first, then greater g and lexicographic cell order for stable ties.
type Priority = Reverse<(u64, Reverse<u64>, Cell)>;

#[derive(Default)]
struct Search {
    open: BinaryHeap<Priority>,
    best: BTreeMap<Cell, (u64, Cell)>,
    pruned: bool,
}

impl Search {
    /// One heap pop, counting stale entries. All costs fit u64 even for
    /// u32::MAX pops and the largest allowed rise and material charges.
    fn step(
        &mut self,
        req: Request,
        view: &mut View<'_>,
        pops: &mut u32,
    ) -> Result<Option<u64>, Failure> {
        let limits = req.limits;
        if self.best.is_empty() {
            view.entry(req.start, 0, limits)
                .ok_or(Failure::BlockedStart)?;
            view.entry(req.goal, 0, limits)
                .ok_or(Failure::BlockedGoal)?;
            let h = estimate(req.start, req);
            if h > limits.max_cost {
                return Err(Failure::CostLimit);
            }
            self.best.insert(req.start, (0, req.start));
            self.open.push(Reverse((h, Reverse(0), req.start)));
        }
        let node @ Reverse((_, Reverse(g), current)) = self.open.pop().unwrap();
        *pops += 1;
        if self.best[&current].0 == g {
            if current == req.goal {
                return Ok(Some(g));
            }
            let [x, y, z] = current;
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (Some(nx), Some(nz)) = (x.checked_add(dx), z.checked_add(dz)) else {
                    continue;
                };
                for dy in -i32::from(limits.max_drop)..=i32::from(limits.max_rise) {
                    let Some(ny) = y.checked_add(dy) else {
                        continue;
                    };
                    let next = [nx, ny, nz];
                    // The lower side needs clearance through the entire sweep,
                    // otherwise stairs could cross a lip or a low ceiling.
                    let drop = (-dy).max(0) as usize;
                    let Some(entry) = view.entry(next, drop, limits) else {
                        continue;
                    };
                    let rise = dy.max(0) as usize;
                    if rise > 0 && !view.clear(current, usize::from(limits.height) + rise) {
                        continue;
                    }
                    let cost = g + entry + rise as u64 * u64::from(limits.uphill_per_voxel);
                    if self.best.get(&next).is_some_and(|&(old, _)| old <= cost) {
                        continue;
                    }
                    let f = cost + estimate(next, req);
                    if f > limits.max_cost {
                        self.pruned = true;
                        continue;
                    }
                    self.best.insert(next, (cost, current));
                    self.open.push(Reverse((f, Reverse(cost), next)));
                }
            }
        }
        // Revisit this incomplete expansion when the missing masks arrive.
        // Previously relaxed edges remain valid and the best-cost check
        // suppresses duplicate pushes. A newer revision still resets the job.
        if view.waiting.is_some() {
            self.open.push(node);
        }
        if self.open.is_empty() {
            return Err(if self.pruned {
                Failure::CostLimit
            } else {
                Failure::Unreachable
            });
        }
        Ok(None)
    }

    fn reconstruct(&self, req: Request) -> Vec<Cell> {
        let mut cell = req.goal;
        let mut cells = vec![cell];
        while cell != req.start {
            cell = self.best[&cell].1;
            cells.push(cell);
        }
        cells.reverse();
        cells
    }
}

pub(super) struct Job {
    req: Request,
    pops: u32,
    search: Search,
    reads: BTreeMap<Chunk, Option<u64>>,
    waiting: Option<Chunk>,
}

impl Job {
    pub(super) fn invalidate(&mut self, coord: Chunk) {
        if self.reads.contains_key(&coord) {
            self.search = Search::default();
            self.reads.clear();
            self.waiting = None;
        }
    }
}

impl DynamicNav {
    /// A newer destination for an ID replaces its pending job in place.
    /// A rejected request leaves the previous one intact.
    pub fn submit(&mut self, req: Request) -> Result<(), SubmitError> {
        let l = req.limits;
        if l.height == 0
            || usize::from(l.height.max(l.max_drop).max(l.max_rise)) > EDGE
            || l.max_pops == 0
        {
            return Err(SubmitError::InvalidLimits);
        }
        let job = Job {
            req,
            pops: 0,
            search: Search::default(),
            reads: BTreeMap::new(),
            waiting: None,
        };
        if let Some(old) = self.jobs.iter_mut().find(|j| j.req.id == req.id) {
            *old = job;
        } else if self.jobs.len() < self.job_limit {
            self.jobs.push_back(job);
        } else {
            return Err(SubmitError::QueueFull);
        }
        Ok(())
    }

    pub fn cancel(&mut self, id: u64) -> bool {
        let before = self.jobs.len();
        self.jobs.retain(|j| j.req.id != id);
        self.jobs.len() != before
    }

    /// Round-robin scheduling. Each turn checks one waiting job or does at
    /// most one heap pop. A terrain change restarts only affected searches
    /// and preserves their consumed pop counts. Finished jobs leave the queue.
    pub fn advance(&mut self, turns: usize) -> Vec<ResultItem> {
        let mut results = Vec::new();
        let mut sleeping = 0;
        for _ in 0..turns {
            let Some(mut job) = self.jobs.pop_front() else {
                break;
            };
            if job
                .waiting
                .is_some_and(|pos| self.tiles.get(&pos).is_some_and(|t| t.masks.is_none()))
            {
                self.jobs.push_back(job);
                sleeping += 1;
                if sleeping == self.jobs.len() {
                    break;
                }
                continue;
            }
            sleeping = 0;
            let mut view = View {
                tiles: &self.tiles,
                reads: &mut job.reads,
                waiting: None,
            };
            let mut step = job.search.step(job.req, &mut view, &mut job.pops);
            job.waiting = view.waiting;
            if job.waiting.is_some() {
                // Pause endpoint validation until its occupancy masks arrive.
                step = Ok(None);
            }
            let outcome = match step {
                Ok(Some(cost)) => Ok(Path {
                    cells: job.search.reconstruct(job.req),
                    cost,
                    dependencies: job.reads,
                }),
                Err(failure) => Err(failure),
                Ok(None) if job.pops == job.req.limits.max_pops => Err(Failure::SearchLimit),
                Ok(None) => {
                    self.jobs.push_back(job);
                    continue;
                }
            };
            results.push(ResultItem {
                id: job.req.id,
                pops: job.pops,
                outcome,
            });
        }
        results
    }
}
