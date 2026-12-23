//! Device-independent ownership transitions used for both GPU resources and
//! deterministic tests. Completion is per submission, never a CPU frame index.
use super::{Budget, BufferDesc, Error, Scope, Snapshot, TextureDesc, Viewport};
use std::collections::VecDeque;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Desc {
    Texture(TextureDesc),
    Buffer(BufferDesc),
}

impl Desc {
    fn is_texture(self) -> bool {
        matches!(self, Self::Texture(_))
    }
}

struct Entry<R> {
    desc: Desc,
    scope: Scope,
    bytes: u64,
    resource: R,
}

struct Batch<R> {
    done: Arc<AtomicBool>,
    retire_viewport: bool,
    entries: Vec<Entry<R>>,
}

pub(super) struct Cache<R> {
    limits: wgpu::Limits,
    features: wgpu::Features,
    stats: Snapshot,
    // Oldest available first. Small frame working sets, no hash keys or
    // empty buckets retained across a sequence of unique viewport sizes.
    idle: VecDeque<Entry<R>>,
    recording: Vec<Entry<R>>,
    pending: Vec<Batch<R>>,
}

impl<R> Cache<R> {
    pub(super) fn new(
        limits: wgpu::Limits,
        features: wgpu::Features,
        viewport: Viewport,
        budget: Budget,
    ) -> Result<Self, Error> {
        viewport.check(&limits)?;
        Ok(Self {
            limits,
            features,
            stats: Snapshot::new(viewport, budget),
            idle: VecDeque::new(),
            recording: Vec::new(),
            pending: Vec::new(),
        })
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        let mut s = self.stats;
        s.pending_submissions = self.pending.len();
        for entry in &self.idle {
            s.class(entry.desc.is_texture()).idle.add(entry.bytes);
        }
        for entry in &self.recording {
            s.class(entry.desc.is_texture()).recording.add(entry.bytes);
        }
        for batch in &self.pending {
            for entry in &batch.entries {
                let class = s.class(entry.desc.is_texture());
                class.in_flight.add(entry.bytes);
                if batch.retire_viewport && entry.scope == Scope::Viewport {
                    class.retiring.add(entry.bytes);
                }
            }
        }
        s
    }

    fn validate(&self, desc: Desc, scope: Scope) -> Result<u64, Error> {
        match desc {
            Desc::Texture(t) => {
                let bytes = t.estimated_bytes(&self.limits, self.features)?;
                let requested = Viewport {
                    width: t.width,
                    height: t.height,
                };
                let expected = self.stats.viewport;
                if scope == Scope::Viewport && requested != expected {
                    return Err(Error::ViewportMismatch {
                        expected,
                        requested,
                    });
                }
                Ok(bytes)
            }
            Desc::Buffer(b) => b.estimated_bytes(&self.limits),
        }
    }

    pub(super) fn acquire(
        &mut self,
        desc: Desc,
        scope: Scope,
        create: impl FnOnce() -> R,
    ) -> Result<usize, Error> {
        let texture = desc.is_texture();
        // Every hit was validated on creation. Device caps are immutable and resize retires all viewport entries.
        // Removing the entry before issuing a handle prevents aliasing even
        // when two passes request the same key in one command buffer.
        let entry = if let Some(index) = self
            .idle
            .iter()
            .rposition(|e| e.desc == desc && e.scope == scope)
        {
            self.stats.class(texture).reuses += 1;
            self.idle.remove(index).unwrap()
        } else {
            let bytes = self.validate(desc, scope).inspect_err(|_| {
                self.stats.class(texture).invalid_requests += 1;
            })?;
            let target = self.stats.budget.reserve(texture, bytes);
            if !target.is_some_and(|budget| self.make_room(budget)) {
                self.stats.class(texture).budget_rejections += 1;
                return Err(Error::BudgetExceeded {
                    requested_bytes: bytes,
                });
            }
            let resource = create();
            let class = self.stats.class(texture);
            class.allocations += 1;
            class.resident.add(bytes);
            class.peak_bytes = class.peak_bytes.max(class.resident.bytes);
            self.stats.peak_bytes = self.stats.peak_bytes.max(self.stats.resident_bytes());
            Entry {
                desc,
                scope,
                bytes,
                resource,
            }
        };
        let slot = self.recording.len();
        self.recording.push(entry);
        Ok(slot)
    }

    pub(super) fn resource(&self, slot: usize) -> &R {
        &self.recording[slot].resource
    }

    /// Preflight before evicting anything. Protected entries include old
    /// viewport generations until their own callbacks have fired.
    fn make_room(&mut self, target: Budget) -> bool {
        let mut textures = self.stats.textures.resident.bytes;
        let mut buffers = self.stats.buffers.resident.bytes;
        if target.fits(textures, buffers) {
            return true;
        }
        for entry in &self.idle {
            if entry.desc.is_texture() {
                textures -= entry.bytes;
            } else {
                buffers -= entry.bytes;
            }
        }
        if !target.fits(textures, buffers) {
            return false;
        }

        // Resolve per-class pressure first to avoid evicting the wrong kind.
        let stats = &mut self.stats;
        self.idle.retain(|entry| {
            let texture = entry.desc.is_texture();
            let class = stats.class(texture);
            let limit = if texture {
                target.textures
            } else {
                target.buffers
            };
            if class.resident.bytes > limit {
                class.resident.remove(entry.bytes);
                class.evictions += 1;
                return false;
            }
            true
        });
        while stats.resident_bytes() > target.total {
            let entry = self
                .idle
                .pop_front()
                .expect("preflight reserved sufficient idle memory");
            let class = stats.class(entry.desc.is_texture());
            class.resident.remove(entry.bytes);
            class.evictions += 1;
        }
        true
    }

    pub(super) fn set_budget(&mut self, budget: Budget) -> Result<(), Error> {
        if !self.make_room(budget) {
            return Err(Error::BudgetInUse);
        }
        self.stats.budget = budget;
        Ok(())
    }

    pub(super) fn trim_idle(&mut self) -> u64 {
        let before = self.stats.resident_bytes();
        for entry in self.idle.drain(..) {
            let class = self.stats.class(entry.desc.is_texture());
            class.resident.remove(entry.bytes);
            class.evictions += 1;
        }
        before - self.stats.resident_bytes()
    }

    pub(super) fn resize(&mut self, viewport: Viewport) -> Result<bool, Error> {
        viewport
            .check(&self.limits)
            .inspect_err(|_| self.stats.invalid_resizes += 1)?;
        if viewport == self.stats.viewport {
            return Ok(false);
        }
        self.stats.viewport = viewport;
        self.stats.resizes += 1;
        self.idle.retain(|entry| {
            if entry.scope == Scope::Fixed {
                return true;
            }
            let class = self.stats.class(entry.desc.is_texture());
            class.resident.remove(entry.bytes);
            class.resize_drops += 1;
            false
        });
        // Sticky across A -> B -> A. A matching extent alone is insufficient.
        for batch in &mut self.pending {
            batch.retire_viewport = true;
        }
        Ok(true)
    }

    /// Seal the active list before queue submission. If submit unwinds we
    /// cannot know what the GPU received, so the batch stays protected.
    pub(super) fn seal(&mut self, done: Arc<AtomicBool>) -> bool {
        if self.recording.is_empty() {
            return false;
        }
        self.pending.push(Batch {
            done,
            retire_viewport: false,
            entries: std::mem::take(&mut self.recording),
        });
        self.stats.submissions += 1;
        true
    }

    /// A dropped recording might already have escaped into an external
    /// encoder. Discard the pool's references instead of ever reissuing them.
    pub(super) fn abandon(&mut self) {
        if self.recording.is_empty() {
            return;
        }
        self.stats.abandoned_frames += 1;
        for entry in self.recording.drain(..) {
            let class = self.stats.class(entry.desc.is_texture());
            class.resident.remove(entry.bytes);
            class.abandoned += 1;
        }
    }

    pub(super) fn collect(&mut self) -> usize {
        let before = self.pending.len();
        self.pending.retain_mut(|batch| {
            if !batch.done.load(Ordering::Acquire) {
                return true;
            }
            for entry in batch.entries.drain(..) {
                if batch.retire_viewport && entry.scope == Scope::Viewport {
                    let class = self.stats.class(entry.desc.is_texture());
                    class.resident.remove(entry.bytes);
                    class.resize_drops += 1;
                } else {
                    self.idle.push_back(entry);
                }
            }
            false
        });
        let completed = before - self.pending.len();
        self.stats.completed += completed as u64;
        completed
    }
}
