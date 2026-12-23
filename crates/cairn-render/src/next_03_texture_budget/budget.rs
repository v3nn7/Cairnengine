use crate::texture_compress::{TextureFormatClass, calculate_mip_count, mips_byte_budget};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    fmt,
};

/// Unique across the manager. Include asset generation and color space in the
/// runtime key that maps to this ID. glTF image indices are local to a mesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextureId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureDesc {
    pub width: u32,
    pub height: u32,
    /// Number of available levels, including the finest (mip 0).
    pub levels: u32,
    pub format: TextureFormatClass,
}

/// Byte counts are tightly packed texels or blocks. Driver heap alignment and
/// staging buffers are outside this accounting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Committed tails plus growth promised to outstanding uploads.
    pub resident_bytes: u64,
    /// Separate allowance for the part duplicated during compact-tail swaps.
    pub overlap_bytes: u64,
    pub upload_bytes_per_frame: u64,
    /// Includes both promotions and evictions.
    pub transfers_per_frame: usize,
    pub max_in_flight: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BudgetError {
    DuplicateId,
    UnknownId,
    InvalidDescriptor,
    SizeOverflow,
    InvalidMip,
    InFlight,
    StaleTransfer,
}

impl fmt::Display for BudgetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::DuplicateId => "texture ID is already registered",
            Self::UnknownId => "texture ID is not registered",
            Self::InvalidDescriptor => "invalid 2D texture dimensions or mip count",
            Self::SizeOverflow => "texture byte size overflow",
            Self::InvalidMip => "requested mip is outside the registered chain",
            Self::InFlight => "texture has a pending GPU transfer",
            Self::StaleTransfer => "transfer is no longer pending",
        })
    }
}
impl std::error::Error for BudgetError {}

/// Only confirmed levels are visible. The range first_mip..levels is contiguous.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Residency {
    pub levels: u32,
    pub first_mip: Option<u32>,
    pub wanted_mip: Option<u32>,
    pub pinned_from: Option<u32>,
    pub bytes: u64,
    pub in_flight: bool,
}

impl Residency {
    /// Original mip number to sample, or None for a missing map / invalid LOD.
    pub fn resolve(self, requested: u32) -> Option<u32> {
        (requested < self.levels).then_some(requested.max(self.first_mip?))
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stats {
    pub resident_bytes: u64,
    pub reserved_bytes: u64,
    /// Still included in resident_bytes until completion.
    pub retiring_bytes: u64,
    pub overlap_bytes: u64,
    pub over_budget_bytes: u64,
    pub in_flight: usize,
    /// Unmet targets with no outstanding transfer, including throttled ones.
    pub queued: usize,
    pub frame_transfers: usize,
    pub frame_upload_bytes: u64,
}

/// A reservation for one compact texture replacement. Keep this token for
/// completion on the render thread, even if the load fails or is cancelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "finish every issued transfer, including failed transfers"]
pub struct Transfer {
    ticket: u64,
    id: TextureId,
    desc: TextureDesc,
    // The empty tail begins at levels. This also makes a full drop a valid range.
    from: u32,
    to: u32,
    upload: u64,
    release: u64,
    overlap: u64,
}

impl Transfer {
    pub fn id(self) -> TextureId {
        self.id
    }
    pub fn desc(self) -> TextureDesc {
        self.desc
    }
    pub fn old_first(self) -> Option<u32> {
        (self.from < self.desc.levels).then_some(self.from)
    }
    pub fn new_first(self) -> Option<u32> {
        (self.to < self.desc.levels).then_some(self.to)
    }
    /// A promotion fetches one new level. A trim only copies retained levels.
    pub fn load_mip(self) -> Option<u32> {
        (self.to < self.from).then_some(self.to)
    }
    pub fn upload_bytes(self) -> u64 {
        self.upload
    }
    pub fn released_bytes(self) -> u64 {
        self.release
    }
    pub fn overlap_bytes(self) -> u64 {
        self.overlap
    }

    /// Source and destination indices of the shared levels, in both compact
    /// allocations. Absolute level is provided for computing copy extents.
    pub fn copies(self) -> impl Iterator<Item = (u32, u32, u32)> {
        (self.from.max(self.to)..self.desc.levels)
            .map(move |level| (level, level - self.from, level - self.to))
    }
}

// Ascending value. Surplus detail < active demand < pinned demand.
// Pinned levels are never eviction candidates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Rank(u8, u32, u64, bool);

struct Entry {
    desc: TextureDesc,
    // Size of each possible tail, plus the zero-sized empty tail.
    suffix: Vec<u64>,
    first: u32,
    wanted: Option<u32>,
    pinned: Option<u32>,
    priority: u32,
    last_used: u64,
    last_issued: u64,
    pending: Option<Transfer>,
}

impl Entry {
    fn new(desc: TextureDesc) -> Result<Self, BudgetError> {
        if desc.levels == 0 || desc.levels > calculate_mip_count(desc.width, desc.height) {
            return Err(BudgetError::InvalidDescriptor);
        }
        let layout = mips_byte_budget(desc.width, desc.height, desc.format, Some(desc.levels), 1);
        if layout.total_tight_bytes == usize::MAX {
            return Err(BudgetError::SizeOverflow);
        }
        let mut suffix = vec![0u64; desc.levels as usize + 1];
        for level in layout.levels.iter().rev() {
            let i = level.level as usize;
            suffix[i] = suffix[i + 1] + level.tight_bytes as u64;
        }
        Ok(Self {
            desc,
            suffix,
            first: desc.levels,
            wanted: None,
            pinned: None,
            priority: 0,
            last_used: 0,
            last_issued: 0,
            pending: None,
        })
    }

    fn bytes(&self, first: u32) -> u64 {
        self.suffix[first as usize]
    }
    fn target(&self) -> u32 {
        self.wanted
            .unwrap_or(self.desc.levels)
            .min(self.pinned.unwrap_or(self.desc.levels))
    }

    fn rank(&self, level: u32) -> Rank {
        let class = if level >= self.pinned.unwrap_or(self.desc.levels) {
            2
        } else if level >= self.target() {
            1
        } else {
            0
        };
        Rank(
            class,
            self.priority,
            self.last_used,
            level + 1 == self.desc.levels,
        )
    }

    fn key(&self, id: TextureId) -> Option<QueueKey> {
        (self.pending.is_none() && self.first > self.target())
            .then(|| (Reverse(self.rank(self.first - 1)), self.last_issued, id))
    }

    fn transfer(&self, id: TextureId, to: u32) -> Transfer {
        let old = self.bytes(self.first);
        let new = self.bytes(to);
        Transfer {
            ticket: 0,
            id,
            desc: self.desc,
            from: self.first,
            to,
            upload: new.saturating_sub(old),
            release: old.saturating_sub(new),
            overlap: old.min(new),
        }
    }
}

type QueueKey = (Reverse<Rank>, u64, TextureId);

/// Render-thread scheduler. A registered texture occupies at most one queue slot
/// and one transfer. The requested level persists until changed or released.
pub struct TextureBudget {
    limits: Limits,
    entries: BTreeMap<TextureId, Entry>,
    frame: u64,
    ticket: u64,
    counters: Stats,
    queue: BTreeSet<QueueKey>,
}

impl TextureBudget {
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            entries: BTreeMap::new(),
            frame: 0,
            ticket: 0,
            counters: Stats::default(),
            queue: BTreeSet::new(),
        }
    }

    /// Reset dispatch quotas once per frame. Existing transfers retain their
    /// reservations. A lower budget triggers trimming on the next poll.
    pub fn begin_frame(&mut self, limits: Limits) {
        self.frame = self.frame.saturating_add(1);
        self.limits = limits;
        self.counters.frame_transfers = 0;
        self.counters.frame_upload_bytes = 0;
    }

    pub fn register(&mut self, id: TextureId, desc: TextureDesc) -> Result<(), BudgetError> {
        if self.entries.contains_key(&id) {
            return Err(BudgetError::DuplicateId);
        }
        self.entries.insert(id, Entry::new(desc)?);
        Ok(())
    }

    /// Only after the runtime has released all bindings and allocations for id.
    /// Drain or fail any outstanding transfer first.
    pub fn unregister(&mut self, id: TextureId) -> Result<(), BudgetError> {
        let e = self.entries.get(&id).ok_or(BudgetError::UnknownId)?;
        if e.pending.is_some() {
            return Err(BudgetError::InFlight);
        }
        if let Some(key) = e.key(id) {
            self.queue.remove(&key);
        }
        self.counters.resident_bytes -= e.bytes(e.first);
        self.entries.remove(&id);
        Ok(())
    }

    fn update(
        &mut self,
        id: TextureId,
        f: impl FnOnce(&mut Entry) -> Result<(), BudgetError>,
    ) -> Result<(), BudgetError> {
        let e = self.entries.get_mut(&id).ok_or(BudgetError::UnknownId)?;
        let old = e.key(id);
        f(e)?;
        let new = e.key(id);
        if old != new {
            if let Some(key) = old {
                self.queue.remove(&key);
            }
            if let Some(key) = new {
                self.queue.insert(key);
            }
        }
        Ok(())
    }

    /// Larger priority wins. Multiple views in a frame contribute their finest
    /// target and highest priority. A later frame may relax either value.
    pub fn request(&mut self, id: TextureId, mip: u32, priority: u32) -> Result<(), BudgetError> {
        let frame = self.frame;
        self.update(id, |e| {
            if mip >= e.desc.levels {
                return Err(BudgetError::InvalidMip);
            }
            if let Some(previous) = e.wanted.filter(|_| e.last_used == frame) {
                e.wanted = Some(previous.min(mip));
                e.priority = e.priority.max(priority);
            } else {
                e.wanted = Some(mip);
                e.priority = priority;
            }
            e.last_used = frame;
            Ok(())
        })
    }

    /// Stop demand. Cached levels remain cheap eviction candidates. A submitted
    /// transfer stays charged until the caller finishes it.
    pub fn release(&mut self, id: TextureId) -> Result<(), BudgetError> {
        self.update(id, |e| {
            e.wanted = None;
            e.priority = 0;
            Ok(())
        })
    }

    /// Some(mip) both requests and protects mip..levels, even after release.
    /// None removes the floor. Pins never create unbudgeted memory.
    pub fn pin(&mut self, id: TextureId, first: Option<u32>) -> Result<(), BudgetError> {
        self.update(id, |e| {
            if let Some(mip) = first {
                if mip >= e.desc.levels {
                    return Err(BudgetError::InvalidMip);
                }
                if e.pending.is_some_and(|t| t.release > 0 && t.to > mip) {
                    return Err(BudgetError::InFlight);
                }
            }
            e.pinned = first;
            Ok(())
        })
    }

    pub fn residency(&self, id: TextureId) -> Option<Residency> {
        let e = self.entries.get(&id)?;
        Some(Residency {
            levels: e.desc.levels,
            first_mip: (e.first < e.desc.levels).then_some(e.first),
            wanted_mip: (e.target() < e.desc.levels).then_some(e.target()),
            pinned_from: e.pinned,
            bytes: e.bytes(e.first),
            in_flight: e.pending.is_some(),
        })
    }

    fn occupied(&self) -> u64 {
        self.counters.resident_bytes + self.counters.reserved_bytes
    }

    pub fn stats(&self) -> Stats {
        Stats {
            queued: self.queue.len(),
            over_budget_bytes: self.occupied().saturating_sub(self.limits.resident_bytes),
            ..self.counters
        }
    }

    /// Poll in a loop until None. No budget is credited for an eviction until
    /// successful completion. At most one operation per texture is in flight.
    pub fn next_transfer(&mut self) -> Option<Transfer> {
        if self.counters.frame_transfers >= self.limits.transfers_per_frame
            || self.counters.in_flight >= self.limits.max_in_flight
        {
            return None;
        }
        let mut work = self.choose_transfer()?;
        self.ticket = self.ticket.checked_add(1)?;
        work.ticket = self.ticket;
        self.update(work.id, |e| {
            e.pending = Some(work);
            e.last_issued = work.ticket;
            Ok(())
        })
        .expect("selected texture is registered");
        self.counters.in_flight += 1;
        self.counters.frame_transfers += 1;
        self.counters.frame_upload_bytes += work.upload;
        self.counters.reserved_bytes += work.upload;
        self.counters.retiring_bytes += work.release;
        self.counters.overlap_bytes += work.overlap;
        Some(work)
    }

    /// Report success only when the new binding can replace the old one and
    /// duplicate storage is no longer live. Failure keeps the old tail and
    /// queues unmet demand again. The per-frame dispatch charge is never refunded.
    pub fn finish(&mut self, work: Transfer, success: bool) -> Result<(), BudgetError> {
        if !self.is_pending(work) {
            return Err(BudgetError::StaleTransfer);
        }
        self.update(work.id, |e| {
            e.pending = None;
            if success {
                e.first = work.to;
            }
            Ok(())
        })?;
        self.counters.in_flight -= 1;
        self.counters.reserved_bytes -= work.upload;
        self.counters.retiring_bytes -= work.release;
        self.counters.overlap_bytes -= work.overlap;
        if success {
            self.counters.resident_bytes =
                self.counters.resident_bytes - work.release + work.upload;
        }
        Ok(())
    }

    pub fn is_pending(&self, work: Transfer) -> bool {
        self.entries
            .get(&work.id)
            .is_some_and(|e| e.pending == Some(work))
    }

    fn choose_transfer(&self) -> Option<Transfer> {
        let used = self.occupied();
        let free_overlap = self
            .limits
            .overlap_bytes
            .saturating_sub(self.counters.overlap_bytes);
        let retiring = self.counters.retiring_bytes;
        if used > self.limits.resident_bytes {
            // A budget cut may leave protected or locked bytes outstanding.
            // Make whatever progress is possible, without charging a load.
            let debt = (used - self.limits.resident_bytes).saturating_sub(retiring);
            if debt == 0 {
                return None;
            }
            return self
                .trim(&self.victims(), debt)
                .filter(|t| t.overlap <= free_overlap);
        }

        let free = self.limits.resident_bytes - used;
        let upload_left = self.limits.upload_bytes_per_frame - self.counters.frame_upload_bytes;
        let mut victims = None;
        for &(Reverse(rank), _, id) in &self.queue {
            let e = &self.entries[&id];
            let work = e.transfer(id, e.first - 1);
            if work.upload > upload_left
                || work.overlap > free_overlap
                || e.bytes(work.to) > self.limits.resident_bytes
            {
                continue;
            }
            if work.upload <= free {
                return Some(work);
            }

            let shortage = work.upload - free;
            if shortage <= retiring {
                // Hold this headroom for the waiting higher-priority request.
                return None;
            }
            let needed = shortage - retiring;
            let candidates = victims.get_or_insert_with(|| self.victims());
            let end = candidates.partition_point(|v| v.rank < rank);
            // Preflight the *whole* deficit. An impossible promotion must
            // never flush unrelated resources on the way to failing.
            if end == 0 || candidates[end - 1].cumulative < needed {
                continue;
            }
            return self
                .trim(&candidates[..end], needed)
                .filter(|t| t.overlap <= free_overlap);
        }
        None
    }

    /// Only constructed under pressure. Values are nondecreasing from finest
    /// to coarsest, so every sorted prefix is a legal set of mip removals.
    fn victims(&self) -> Vec<Victim> {
        let mut victims = Vec::new();
        for (&id, e) in &self.entries {
            if e.pending.is_some() {
                continue;
            }
            let stop = e.pinned.unwrap_or(e.desc.levels);
            let last_detail = stop.min(e.desc.levels - 1);
            // At most three equal-rank spans per image, irrespective of mip count.
            // Keep the finest legal cut inside the selected span in trim().
            let mut previous = e.first;
            for to in [e.target().min(last_detail), last_detail, stop] {
                if to <= previous {
                    continue;
                }
                let retained = e.bytes(to);
                // If a compact replacement is too big for the configured
                // overlap allowance, treat a deeper trim as indivisible.
                if retained > self.limits.overlap_bytes {
                    continue;
                }
                victims.push(Victim {
                    rank: e.rank(to - 1),
                    id,
                    to,
                    cumulative: e.bytes(previous) - retained,
                });
                previous = to;
            }
        }
        victims.sort_unstable_by_key(|v| (v.rank, v.id, v.to));
        let mut sum = 0;
        for victim in &mut victims {
            sum += victim.cumulative;
            victim.cumulative = sum;
        }
        victims
    }

    /// Combine consecutive removals on the same texture into one GPU swap.
    fn trim(&self, candidates: &[Victim], needed: u64) -> Option<Transfer> {
        let mut cut = candidates.first()?;
        for v in &candidates[1..] {
            if cut.cumulative >= needed || v.id != cut.id {
                break;
            }
            cut = v;
        }
        let entry = &self.entries[&cut.id];
        let max_kept = entry
            .bytes(entry.first)
            .saturating_sub(needed)
            .min(self.limits.overlap_bytes);
        let first = (entry.first + 1..cut.to)
            .find(|&to| entry.bytes(to) <= max_kept)
            .unwrap_or(cut.to);
        Some(entry.transfer(cut.id, first))
    }
}

struct Victim {
    rank: Rank,
    id: TextureId,
    to: u32,
    cumulative: u64,
}
