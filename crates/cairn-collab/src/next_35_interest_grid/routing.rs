//! Bounded routing and per-connection transport state. The scheduler is
//! independent of the codec so it can also be exercised with rustc --test.

#[path = "spatial.rs"]
mod spatial;
pub use spatial::Candidate;
use spatial::{Bounds, Cell, View, cell};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Excluded, Unbounded};

type Id = u64;
type Mask = u32;
pub(crate) const SLOTS: usize = Mask::BITS as usize;
const MAX_ENTITIES: usize = 4096;

// Upper bounds for compact SnapshotDelta JSON with decimal u64 keys, full
// field masks and the TCP newline. The wire tests check worst-case values.
pub(crate) const HEADER: usize = 128;
pub(crate) const ITEM: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridError {
    InvalidCellSize,
    InvalidPosition,
    InvalidRadius,
    ViewTooLarge,
    ClientLimit,
    EntityLimit,
    UnknownClient,
    UnknownEntity,
}

/// Cost per pump, including rejected transport attempts. A route step visits
/// one recipient, one local object, one known ID or one scan boundary.
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    pub route_steps: usize,
    pub checks: usize,
    pub changes: usize,
    pub changes_per_frame: usize,
    pub frames: usize,
    pub bytes: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            route_steps: 4096,
            checks: 2048,
            changes: 512,
            changes_per_frame: 64,
            frames: SLOTS,
            bytes: 128 * 1024,
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Report {
    pub route_steps: usize,
    pub checks: usize,
    pub attempted_changes: usize,
    pub reserved_bytes: usize,
    pub accepted_frames: usize,
    pub blocked_frames: usize,
    pub pending_jobs: usize,
    pub pending_pairs: usize,
    pub pending_baselines: usize,
}

#[derive(Default)]
struct Bucket {
    members: BTreeSet<Id>,
    observers: Mask,
}

struct Object<S> {
    at: [f32; 3],
    cell: Cell,
    state: S,
    dirty: Mask,
    next_slot: u32,
}

#[derive(Clone, Copy, PartialOrd, Ord, PartialEq, Eq)]
enum Job {
    Scan(Id),
    Route(Id),
}

fn next_key<K: Ord + Copy>(set: &BTreeSet<K>, after: Option<K>) -> Option<K> {
    after
        .and_then(|key| set.range((Excluded(key), Unbounded)).next())
        .or_else(|| set.first())
        .copied()
}

struct Scan {
    bounds: Bounds,
    // Visit sent IDs first, including exits after teleports. Then visit
    // the enter cells. Never materialize a list of all local candidates.
    cell: Option<Cell>,
    after: Option<Id>,
    repeat: bool,
}

impl Scan {
    fn new(bounds: Bounds) -> Self {
        Self {
            bounds,
            cell: None,
            after: None,
            repeat: false,
        }
    }
}

struct Peer<S> {
    slot: usize,
    view: View,
    pins: BTreeSet<Id>,
    sent: BTreeMap<Id, S>,
    tick: Option<u64>,
    pending: BTreeSet<Id>,
    after: Option<Id>,
    scan: Option<Scan>,
}

impl<S: Copy> Peer<S> {
    fn step(&mut self, cells: &BTreeMap<Cell, Bucket>) -> bool {
        let scan = self.scan.as_mut().expect("scheduled scan");
        let range = (scan.after.map_or(Unbounded, Excluded), Unbounded);
        if let Some(key) = scan.cell {
            if let Some(&id) = cells.get(&key).and_then(|b| b.members.range(range).next()) {
                if !self.sent.contains_key(&id) {
                    self.pending.insert(id);
                }
                scan.after = Some(id);
            } else if let Some(next) = scan.bounds.next(key) {
                scan.cell = Some(next);
                scan.after = None;
            } else {
                self.scan = scan.repeat.then(|| Scan::new(self.view.bounds));
            }
        } else if let Some((&id, _)) = self.sent.range(range).next() {
            self.pending.insert(id);
            scan.after = Some(id);
        } else {
            scan.cell = Some(scan.bounds.first);
            scan.after = None;
        }
        self.scan.is_some()
    }

    fn candidate(&self, id: Id, object: &Object<S>) -> Candidate {
        Candidate::new(
            object.at,
            self.view,
            self.pins.contains(&id),
            self.sent.contains_key(&id),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Change<S> {
    pub id: Id,
    pub before: Option<S>,
    pub after: Option<S>,
}

/// Live objects, spatial observers and explicit subscriptions for one session.
pub struct Grid<S> {
    size: f32,
    cells: BTreeMap<Cell, Bucket>,
    objects: BTreeMap<Id, Object<S>>,
    peers: BTreeMap<Id, Peer<S>>,
    slots: [Option<Id>; SLOTS],
    // Includes sent objects awaiting despawn, even after world removal.
    audience: BTreeMap<Id, Mask>,
    jobs: BTreeSet<Job>,
    last_job: Option<Job>,
    first_slot: usize,
}

fn set_bit(index: &mut BTreeMap<Id, Mask>, id: Id, bit: Mask, on: bool) {
    if on {
        *index.entry(id).or_default() |= bit;
    } else if let Some(mask) = index.get_mut(&id) {
        *mask &= !bit;
        if *mask == 0 {
            index.remove(&id);
        }
    }
}

impl<S: Copy + Eq> Grid<S> {
    pub fn new(cell_size: f32) -> Result<Self, GridError> {
        if !cell_size.is_finite() || cell_size <= 0.0 {
            return Err(GridError::InvalidCellSize);
        }
        Ok(Self {
            size: cell_size,
            cells: BTreeMap::new(),
            objects: BTreeMap::new(),
            peers: BTreeMap::new(),
            slots: [None; SLOTS],
            audience: BTreeMap::new(),
            jobs: BTreeSet::new(),
            last_job: None,
            first_slot: 0,
        })
    }

    fn prune(&mut self, key: Cell) {
        if self
            .cells
            .get(&key)
            .is_some_and(|b| b.observers == 0 && b.members.is_empty())
        {
            self.cells.remove(&key);
        }
    }

    fn unwatch(&mut self, bounds: Bounds, slot: usize) {
        for key in bounds.cells() {
            if let Some(bucket) = self.cells.get_mut(&key) {
                bucket.observers &= !(1 << slot);
            }
            self.prune(key);
        }
    }

    pub(crate) fn observe(
        &mut self,
        client: Id,
        center: [f32; 3],
        enter: f32,
        exit: f32,
    ) -> Result<(), GridError> {
        let view = View::new(center, enter, exit, self.size)?;
        let (slot, old) = if let Some(peer) = self.peers.get_mut(&client) {
            if peer.view == view {
                return Ok(());
            }
            let old = peer.view.bounds;
            peer.view = view;
            // Finish the current pass, then scan the latest view. Restarting
            // on every camera move would starve the end of a dense cell.
            if let Some(scan) = &mut peer.scan {
                scan.repeat = true;
            } else {
                peer.scan = Some(Scan::new(view.bounds));
            }
            (peer.slot, Some(old))
        } else {
            let slot = self
                .slots
                .iter()
                .position(Option::is_none)
                .ok_or(GridError::ClientLimit)?;
            self.slots[slot] = Some(client);
            self.peers.insert(
                client,
                Peer {
                    slot,
                    view,
                    pins: BTreeSet::new(),
                    sent: BTreeMap::new(),
                    tick: None,
                    pending: BTreeSet::new(),
                    after: None,
                    scan: Some(Scan::new(view.bounds)),
                },
            );
            (slot, None)
        };
        if old != Some(view.bounds) {
            if let Some(bounds) = old {
                self.unwatch(bounds, slot);
            }
            for key in view.bounds.cells() {
                self.cells.entry(key).or_default().observers |= 1 << slot;
            }
        }
        self.jobs.insert(Job::Scan(client));
        Ok(())
    }

    pub fn remove_client(&mut self, client: Id) -> bool {
        let Some(peer) = self.peers.remove(&client) else {
            return false;
        };
        self.slots[peer.slot] = None;
        self.jobs.remove(&Job::Scan(client));
        self.unwatch(peer.view.bounds, peer.slot);
        for &id in peer.sent.keys().chain(&peer.pins) {
            set_bit(&mut self.audience, id, 1 << peer.slot, false);
        }
        // Old route bits are just hints. Exact interest and the baseline
        // are always looked up on the current connection before sending.
        true
    }

    /// Pin an existing object independently of spatial range. Idempotent.
    pub fn subscribe(&mut self, client: Id, id: Id) -> Result<bool, GridError> {
        let peer = self
            .peers
            .get_mut(&client)
            .ok_or(GridError::UnknownClient)?;
        if !self.objects.contains_key(&id) {
            return Err(GridError::UnknownEntity);
        }
        if !peer.pins.insert(id) {
            return Ok(false);
        }
        set_bit(&mut self.audience, id, 1 << peer.slot, true);
        peer.pending.insert(id);
        Ok(true)
    }

    /// A spatially visible object can remain after its pin is removed.
    pub fn unsubscribe(&mut self, client: Id, id: Id) -> bool {
        let Some(peer) = self.peers.get_mut(&client) else {
            return false;
        };
        if !peer.pins.remove(&id) {
            return false;
        }
        set_bit(
            &mut self.audience,
            id,
            1 << peer.slot,
            peer.sent.contains_key(&id),
        );
        peer.pending.insert(id);
        true
    }

    pub fn subscriptions(&self, client: Id) -> Option<&BTreeSet<Id>> {
        self.peers.get(&client).map(|p| &p.pins)
    }

    /// Baseline accepted by the transport. May lag the authoritative scene.
    pub fn replica(&self, client: Id) -> Option<&BTreeMap<Id, S>> {
        self.peers.get(&client).map(|p| &p.sent)
    }

    /// Input to the optional diagnostics shader, also used by the CPU filter.
    pub fn candidate(&self, client: Id, id: Id) -> Option<Candidate> {
        Some(
            self.peers
                .get(&client)?
                .candidate(id, self.objects.get(&id)?),
        )
    }

    pub(crate) fn put(&mut self, id: Id, at: [f32; 3], state: S) -> Result<(), GridError> {
        let key = cell(at, self.size)?;
        let old = self.objects.get(&id);
        let moved = old.is_none_or(|o| o.at != at);
        if !moved && old.is_some_and(|o| o.state == state) {
            return Ok(());
        }
        if old.is_none() && self.objects.len() >= MAX_ENTITIES {
            return Err(GridError::EntityLimit);
        }
        let old_key = old.map(|o| o.cell);
        if old_key != Some(key) {
            if let Some(previous) = old_key {
                self.cells.get_mut(&previous).unwrap().members.remove(&id);
                self.prune(previous);
            }
            self.cells.entry(key).or_default().members.insert(id);
        }

        // No peer loop on the hot path. A payload-only change cannot make
        // an out-of-range object enter. A move can reach new observers.
        let object = self.objects.entry(id).or_insert(Object {
            at,
            cell: key,
            state,
            dirty: 0,
            next_slot: 0,
        });
        object.at = at;
        object.cell = key;
        object.state = state;
        object.dirty |= self.audience.get(&id).copied().unwrap_or(0);
        if moved {
            object.dirty |= self.cells[&key].observers;
        }
        if object.dirty != 0 {
            self.jobs.insert(Job::Route(id));
        }
        Ok(())
    }

    /// Revoke all pins. Keep only required exits, even if the peer is blocked.
    pub fn remove_entity(&mut self, id: Id) -> bool {
        let Some(object) = self.objects.remove(&id) else {
            return false;
        };
        self.cells
            .get_mut(&object.cell)
            .unwrap()
            .members
            .remove(&id);
        self.prune(object.cell);
        self.jobs.remove(&Job::Route(id));
        // At most SLOTS peers. Also drop unsent entries for prior views so
        // continuous spawn/remove churn cannot grow the pending sets.
        self.audience.remove(&id);
        for peer in self.peers.values_mut() {
            peer.pins.remove(&id);
            if peer.sent.contains_key(&id) {
                peer.pending.insert(id);
                set_bit(&mut self.audience, id, 1 << peer.slot, true);
            } else {
                peer.pending.remove(&id);
            }
        }
        true
    }

    fn route(&mut self, max: usize) -> usize {
        let mut steps = 0;
        while steps < max {
            let Some(job) = next_key(&self.jobs, self.last_job) else {
                break;
            };
            self.last_job = Some(job);
            let more = match job {
                Job::Scan(client) => self.peers.get_mut(&client).unwrap().step(&self.cells),
                Job::Route(id) => {
                    let object = self.objects.get_mut(&id).unwrap();
                    // Rotate even when a hot object is modified between every step.
                    let offset = object.dirty.rotate_right(object.next_slot).trailing_zeros();
                    let slot = (offset + object.next_slot) % Mask::BITS;
                    object.dirty &= !(1 << slot);
                    object.next_slot = (slot + 1) % Mask::BITS;
                    if let Some(client) = self.slots[slot as usize] {
                        self.peers.get_mut(&client).unwrap().pending.insert(id);
                    }
                    object.dirty != 0
                }
            };
            if !more {
                self.jobs.remove(&job);
            }
            steps += 1;
        }
        steps
    }

    pub(crate) fn dispatch(
        &mut self,
        tick: u64,
        budget: Budget,
        visible: impl Fn(Candidate) -> bool,
        mut send: impl FnMut(Id, Option<u64>, &[Change<S>]) -> bool,
    ) -> Report {
        let mut report = Report {
            route_steps: self.route(budget.route_steps),
            pending_jobs: self.jobs.len(),
            ..Report::default()
        };
        let mut batch = Vec::new();
        let first = self.first_slot;
        for offset in 0..SLOTS {
            let slot = (first + offset) % SLOTS;
            let Some(client) = self.slots[slot] else {
                continue;
            };
            let peer = self.peers.get_mut(&client).unwrap();
            if peer
                .tick
                .is_some_and(|prev| prev >= tick || peer.pending.is_empty())
            {
                continue;
            }
            let available = budget.bytes - report.reserved_bytes;
            let limit = budget
                .changes_per_frame
                .min(budget.changes - report.attempted_changes)
                .min(available.saturating_sub(HEADER) / ITEM)
                .min((1024 * 1024 - HEADER) / ITEM);
            if report.accepted_frames + report.blocked_frames >= budget.frames
                || report.checks >= budget.checks
                || limit == 0
            {
                break;
            }
            self.first_slot = (slot + 1) % SLOTS;

            batch.clear();
            let mut count = peer.sent.len();
            for _ in 0..peer.pending.len().min(budget.checks - report.checks) {
                let id = next_key(&peer.pending, peer.after).unwrap();
                peer.after = Some(id);
                report.checks += 1;
                let before = peer.sent.get(&id).copied();
                // Always re-evaluate at dispatch, including after WouldBlock,
                // teleports, pin revocation, coalescing or slot reuse.
                let after = self
                    .objects
                    .get(&id)
                    .filter(|o| visible(peer.candidate(id, o)))
                    .map(|o| o.state);
                if before.is_none() && after.is_some() && count >= MAX_ENTITIES {
                    // A full replica must free space before admitting a new ID.
                    continue;
                }
                peer.pending.remove(&id);
                if before == after {
                    continue;
                }
                count = count + usize::from(after.is_some()) - usize::from(before.is_some());
                batch.push(Change { id, before, after });
                if batch.len() >= limit {
                    break;
                }
            }
            // A new connection needs a baseline even in an empty world.
            if batch.is_empty() && peer.tick.is_some() {
                continue;
            }
            report.reserved_bytes += HEADER + ITEM * batch.len();
            report.attempted_changes += batch.len();
            if !send(client, peer.tick, &batch) {
                report.blocked_frames += 1;
                peer.pending.extend(batch.iter().map(|op| op.id));
                continue;
            }
            report.accepted_frames += 1;
            peer.tick = Some(tick);
            for change in &batch {
                if let Some(state) = change.after {
                    peer.sent.insert(change.id, state);
                } else {
                    peer.sent.remove(&change.id);
                }
                set_bit(
                    &mut self.audience,
                    change.id,
                    1 << slot,
                    change.after.is_some(),
                );
            }
        }
        report.pending_pairs = self.peers.values().map(|p| p.pending.len()).sum();
        report.pending_baselines = self.peers.values().filter(|p| p.tick.is_none()).count();
        report
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
