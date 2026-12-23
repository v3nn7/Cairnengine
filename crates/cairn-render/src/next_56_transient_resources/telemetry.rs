use super::Viewport;

/// Three independent ceilings, all expressed in estimated bytes. A zero
/// ceiling disables new allocations of the corresponding class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub total: u64,
    pub textures: u64,
    pub buffers: u64,
}

impl Budget {
    pub const fn shared(total: u64) -> Self {
        Self {
            total,
            textures: total,
            buffers: total,
        }
    }

    /// Subtract the request first, so even a u64::MAX budget cannot wrap.
    pub(super) fn reserve(mut self, texture: bool, bytes: u64) -> Option<Self> {
        self.total = self.total.checked_sub(bytes)?;
        let cap = if texture {
            &mut self.textures
        } else {
            &mut self.buffers
        };
        *cap = cap.checked_sub(bytes)?;
        Some(self)
    }

    pub(super) fn fits(self, textures: u64, buffers: u64) -> bool {
        textures <= self.textures
            && buffers <= self.buffers
            && textures
                .checked_add(buffers)
                .is_some_and(|n| n <= self.total)
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Usage {
    pub count: usize,
    pub bytes: u64,
}

impl Usage {
    pub(super) fn add(&mut self, bytes: u64) {
        self.count += 1;
        self.bytes += bytes;
    }

    pub(super) fn remove(&mut self, bytes: u64) {
        self.count -= 1;
        self.bytes -= bytes;
    }
}

/// Per-class live occupancy and lifetime counters. The three disjoint states
/// idle, recording and in_flight sum to resident. Retiring is a subset of
/// in_flight that will be dropped as soon as the matching GPU signal arrives.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct PoolStats {
    pub resident: Usage,
    pub idle: Usage,
    pub recording: Usage,
    pub in_flight: Usage,
    pub retiring: Usage,
    pub peak_bytes: u64,
    pub allocations: u64,
    pub reuses: u64,
    pub evictions: u64,
    pub resize_drops: u64,
    pub abandoned: u64,
    pub budget_rejections: u64,
    pub invalid_requests: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub viewport: Viewport,
    pub budget: Budget,
    pub textures: PoolStats,
    pub buffers: PoolStats,
    /// Peak simultaneous residency, not the sum of independent peaks.
    pub peak_bytes: u64,
    /// Counts only submissions containing pooled resources.
    pub submissions: u64,
    pub completed: u64,
    pub pending_submissions: usize,
    pub abandoned_frames: u64,
    pub resizes: u64,
    pub invalid_resizes: u64,
}

impl Snapshot {
    pub fn resident_bytes(&self) -> u64 {
        self.textures.resident.bytes + self.buffers.resident.bytes
    }

    pub(super) fn class(&mut self, texture: bool) -> &mut PoolStats {
        if texture {
            &mut self.textures
        } else {
            &mut self.buffers
        }
    }

    pub(super) fn new(viewport: Viewport, budget: Budget) -> Self {
        Self {
            viewport,
            budget,
            textures: PoolStats::default(),
            buffers: PoolStats::default(),
            peak_bytes: 0,
            submissions: 0,
            completed: 0,
            pending_submissions: 0,
            abandoned_frames: 0,
            resizes: 0,
            invalid_resizes: 0,
        }
    }
}
