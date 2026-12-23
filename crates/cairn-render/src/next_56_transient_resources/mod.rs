//! Transient 2D textures and GPU buffers for a single device, queue and view.
//! A Frame owns all leases until its command buffers are submitted together.
//! Reuse requires the matching wgpu callback. See INTEGRATION.md for lifetimes.

mod cache;
mod descriptor;
mod telemetry;

pub use descriptor::{BufferDesc, Error, Scope, TextureDesc, Viewport};
pub use telemetry::{Budget, PoolStats, Snapshot, Usage};

use cache::{Cache, Desc};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

enum Resource {
    // A wgpu 30 view owns its parent texture, available through view.texture().
    Texture(wgpu::TextureView),
    Buffer(wgpu::Buffer),
}

/// Keep one pool for the lifetime of a device and its associated queue.
pub struct TransientResources {
    device: wgpu::Device,
    queue: wgpu::Queue,
    cache: Cache<Resource>,
}

impl TransientResources {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        viewport: Viewport,
        budget: Budget,
    ) -> Result<Self, Error> {
        Ok(Self {
            device: device.clone(),
            queue: queue.clone(),
            cache: Cache::new(device.limits(), device.features(), viewport, budget)?,
        })
    }

    /// Non-blocking. Returns the number of newly completed tracked submissions.
    pub fn poll(&mut self) -> Result<usize, wgpu::PollError> {
        self.device.poll(wgpu::PollType::Poll)?;
        Ok(self.cache.collect())
    }

    pub fn begin_frame(&mut self) -> Result<Frame<'_>, wgpu::PollError> {
        self.poll()?;
        // Also fail closed if a previous guard was leaked using mem::forget.
        self.cache.abandon();
        Ok(Frame {
            pool: self,
            signal: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Zero or out-of-limit extents leave the existing viewport intact.
    pub fn resize(&mut self, viewport: Viewport) -> Result<bool, Error> {
        self.cache.resize(viewport)
    }

    /// A reduction below protected residency fails without changing the limits.
    pub fn set_budget(&mut self, budget: Budget) -> Result<(), Error> {
        self.cache.collect();
        self.cache.set_budget(budget)
    }

    /// Drop every free resource, returning the estimated number of bytes freed.
    pub fn trim_idle(&mut self) -> u64 {
        self.cache.collect();
        self.cache.trim_idle()
    }

    pub fn snapshot(&self) -> Snapshot {
        self.cache.snapshot()
    }
}

#[derive(Debug)]
struct Ticket {
    signal: Arc<AtomicBool>,
    slot: usize,
}

/// Only usable on the frame that issued it, including across multiple passes.
#[derive(Debug)]
pub struct TextureHandle(Ticket);

#[derive(Debug)]
pub struct BufferHandle(Ticket);

/// Acquire all handles before borrowing views and buffers. Initialize before
/// reading, as a reused resource may still contain a previous frame's data.
#[must_use = "submit the frame or drop it to discard its leases"]
pub struct Frame<'a> {
    pool: &'a mut TransientResources,
    signal: Arc<AtomicBool>,
}

impl Frame<'_> {
    pub fn acquire_texture(
        &mut self,
        desc: TextureDesc,
        scope: Scope,
        label: &str,
    ) -> Result<TextureHandle, Error> {
        let device = &self.pool.device;
        let slot = self.pool.cache.acquire(Desc::Texture(desc), scope, || {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: desc.extent(),
                mip_level_count: desc.mip_levels,
                sample_count: desc.samples,
                dimension: wgpu::TextureDimension::D2,
                format: desc.format,
                usage: desc.usage,
                view_formats: &[],
            });
            Resource::Texture(texture.create_view(&Default::default()))
        })?;
        Ok(TextureHandle(Ticket {
            signal: self.signal.clone(),
            slot,
        }))
    }

    pub fn acquire_buffer(
        &mut self,
        desc: BufferDesc,
        scope: Scope,
        label: &str,
    ) -> Result<BufferHandle, Error> {
        let device = &self.pool.device;
        let slot = self.pool.cache.acquire(Desc::Buffer(desc), scope, || {
            Resource::Buffer(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: desc.size,
                usage: desc.usage,
                mapped_at_creation: false,
            }))
        })?;
        Ok(BufferHandle(Ticket {
            signal: self.signal.clone(),
            slot,
        }))
    }

    fn get(&self, ticket: &Ticket) -> Result<&Resource, Error> {
        // Each frame has a fresh Arc. Even a handle retained across pool
        // destruction keeps the old identity alive and cannot alias a new one.
        if !Arc::ptr_eq(&self.signal, &ticket.signal) {
            return Err(Error::StaleHandle);
        }
        Ok(self.pool.cache.resource(ticket.slot))
    }

    pub fn view(&self, handle: &TextureHandle) -> Result<&wgpu::TextureView, Error> {
        match self.get(&handle.0)? {
            Resource::Texture(view) => Ok(view),
            _ => unreachable!("private typed handle"),
        }
    }

    pub fn buffer(&self, handle: &BufferHandle) -> Result<&wgpu::Buffer, Error> {
        match self.get(&handle.0)? {
            Resource::Buffer(buffer) => Ok(buffer),
            _ => unreachable!("private typed handle"),
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.pool.snapshot()
    }

    /// Submit *all* users of these resources here. Never submit another
    /// command buffer referring to this frame afterwards.
    pub fn submit(
        self,
        commands: impl IntoIterator<Item = wgpu::CommandBuffer>,
    ) -> wgpu::SubmissionIndex {
        let tracked = self.pool.cache.seal(self.signal.clone());
        let index = self.pool.queue.submit(commands);
        if tracked {
            let done = self.signal.clone();
            self.pool
                .queue
                .on_submitted_work_done(move || done.store(true, Ordering::Release));
        }
        index
    }
}

impl Drop for Frame<'_> {
    fn drop(&mut self) {
        // seal() already removed everything on the submit path.
        self.pool.cache.abandon();
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod headless;
