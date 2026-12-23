//! Non-blocking wgpu pass profiling backed by the engine's existing GpuTimer.
//! See INTEGRATION.md for the device feature, encoder and submission contract.

mod readback;

use crate::gpu_timer::{GpuTimer, GpuTimerBreakdown, GpuTimerConfig, PassTimingSample, TimerError};
use readback::Slot;
use std::collections::VecDeque;
use std::ops::{Deref, DerefMut};
use std::time::Instant;

/// OR this mask into the device's existing required features before request_device.
pub fn optional_features(available: wgpu::Features) -> wgpu::Features {
    available & wgpu::Features::TIMESTAMP_QUERY
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum TimingSource {
    GpuTimestamp,
    /// Host time spent creating, recording and ending the pass. Excludes submission.
    CpuEncoding,
}

fn source(features: wgpu::Features, period: f32) -> TimingSource {
    if !optional_features(features).is_empty() && period.is_finite() && period > 0.0 {
        TimingSource::GpuTimestamp
    } else {
        TimingSource::CpuEncoding
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ProfileSnapshot {
    pub source: TimingSource,
    /// Milliseconds for the indicated source. Repeated labels are summed per frame.
    pub timings: GpuTimerBreakdown,
    pub pending_frames: usize,
    pub busy_frames: u64,
    pub overflow_frames: u64,
    pub failed_readbacks: u64,
}

struct Gpu {
    device: wgpu::Device,
    slots: Vec<Slot>,
    // Keep EMA updates in recording order, even when mapping callbacks reorder.
    pending: VecDeque<(usize, u64)>,
}

/// Own one per renderer/device. Use stable, low-cardinality pass labels.
pub struct GpuPassProfiler {
    timer: GpuTimer,
    gpu: Option<Gpu>,
    ticks: Vec<u64>,
    last_passes: Vec<PassTimingSample>,
    busy_frames: u64,
    overflow_frames: u64,
    failed_readbacks: u64,
}

impl GpuPassProfiler {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Self::with_config(device, queue, GpuTimerConfig::default())
            .expect("default GPU timer config is valid")
    }

    /// The queue determines the tick period. The config supplies ring depth,
    /// pass capacity and EMA smoothing only.
    pub fn with_config(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mut config: GpuTimerConfig,
    ) -> Result<Self, TimerError> {
        let period = queue.get_timestamp_period();
        let mode = source(device.features(), period);
        config.timestamp_period_ns = match mode {
            TimingSource::GpuTimestamp => f64::from(period),
            TimingSource::CpuEncoding => 1.0,
        };
        config.validate()?;
        let count = config.queries_per_frame();
        if count > wgpu::QUERY_SET_MAX_QUERIES {
            return Err(TimerError::InvalidConfig {
                message: "too many pass timestamps for a wgpu query set",
            });
        }
        let depth = config.ring_depth;
        let timer = GpuTimer::new(config)?;
        let gpu = (mode == TimingSource::GpuTimestamp).then(|| Gpu {
            device: device.clone(),
            slots: (0..depth).map(|_| Slot::new(device, count)).collect(),
            pending: VecDeque::with_capacity(depth),
        });
        Ok(Self {
            timer,
            gpu,
            ticks: vec![0; count as usize],
            last_passes: Vec::new(),
            busy_frames: 0,
            overflow_frames: 0,
            failed_readbacks: 0,
        })
    }

    pub fn source(&self) -> TimingSource {
        if self.gpu.is_some() {
            TimingSource::GpuTimestamp
        } else {
            TimingSource::CpuEncoding
        }
    }

    /// Individual calls in the last completed sample, in recording order.
    /// The timer's historical breakdown can also include passes absent in this frame.
    pub fn last_passes(&self) -> &[PassTimingSample] {
        &self.last_passes
    }

    /// Take a snapshot on demand, e.g. at the HUD refresh rate.
    pub fn snapshot(&self) -> ProfileSnapshot {
        let mut timings = self.timer.breakdown();
        timings.dropped_frames = self.busy_frames + self.overflow_frames + self.failed_readbacks;
        ProfileSnapshot {
            source: self.source(),
            timings,
            pending_frames: self.gpu.as_ref().map_or(0, |gpu| gpu.pending.len()),
            busy_frames: self.busy_frames,
            overflow_frames: self.overflow_frames,
            failed_readbacks: self.failed_readbacks,
        }
    }

    /// Also called by begin_frame. Poll at most once and never wait for completion.
    /// Returns the number of newly resolved frames.
    pub fn poll(&mut self) -> usize {
        let Some(gpu) = &mut self.gpu else { return 0 };
        if gpu.pending.is_empty() {
            return 0;
        }
        let _ = gpu.device.poll(wgpu::PollType::Poll);
        let mut resolved = 0;
        while let Some(&(index, frame)) = gpu.pending.front() {
            let Some(valid) = gpu.slots[index].read(&gpu.device, &mut self.ticks) else {
                break;
            };
            gpu.pending.pop_front();
            if valid && let Ok(Some(report)) = self.timer.resolve_slot(index, &self.ticks) {
                self.last_passes = report.passes;
                resolved += 1;
            } else {
                // Release the timer's matching pending record without feeding fake ticks
                // to the EMA. No frame can be active while we hold &mut self here.
                self.timer.begin_frame(frame).expect("no active recording");
                self.timer.abort_frame();
                self.failed_readbacks += 1;
            }
        }
        resolved
    }

    /// Begin one frame on the encoder that will contain both passes and resolve.
    /// A busy slot skips just this frame's profiling. Rendering continues normally.
    pub fn begin_frame<'a>(
        &'a mut self,
        frame_index: u64,
        encoder: &'a mut wgpu::CommandEncoder,
    ) -> ProfiledFrame<'a> {
        self.poll();
        let index = self.timer.slot_index_for_frame(frame_index);
        let busy = self
            .gpu
            .as_ref()
            .is_some_and(|gpu| gpu.pending.iter().any(|&(slot, _)| slot == index));
        let slot = if busy {
            self.busy_frames += 1;
            None
        } else {
            Some(
                self.timer
                    .begin_frame(frame_index)
                    .expect("exclusive frame"),
            )
        };
        let origin = self.gpu.is_none().then(Instant::now);
        ProfiledFrame {
            profiler: self,
            encoder,
            frame_index,
            slot,
            origin,
        }
    }

    fn stamp(
        &mut self,
        slot: &mut Option<usize>,
        origin: Option<Instant>,
        name: &str,
    ) -> Stamp<'_> {
        let Some(index) = *slot else {
            return Stamp::default();
        };
        let Ok((pass, begin)) = self.timer.begin_pass(name) else {
            // A partial frame would bias total_last_ms and its moving average.
            self.timer.abort_frame();
            self.overflow_frames += 1;
            *slot = None;
            return Stamp::default();
        };
        let end = self
            .timer
            .end_pass(pass)
            .expect("paired timestamp allocation");
        if let Some(gpu) = &self.gpu {
            Stamp {
                writes: Some((&gpu.slots[index].queries, begin, end)),
                cpu: None,
            }
        } else {
            let origin = origin.expect("CPU recording has a clock");
            self.ticks[begin as usize] = origin.elapsed().as_nanos() as u64;
            Stamp {
                writes: None,
                cpu: Some(CpuEnd {
                    origin,
                    tick: &mut self.ticks[end as usize],
                }),
            }
        }
    }
}

/// A frame guard keeps query writes and resolution on a single command encoder.
#[must_use = "call finish before submitting the encoder to collect a sample"]
pub struct ProfiledFrame<'a> {
    profiler: &'a mut GpuPassProfiler,
    encoder: &'a mut wgpu::CommandEncoder,
    frame_index: u64,
    slot: Option<usize>,
    origin: Option<Instant>,
}

impl ProfiledFrame<'_> {
    /// For copies, debug groups and helpers that are not instrumented yet.
    pub fn encoder(&mut self) -> &mut wgpu::CommandEncoder {
        self.encoder
    }

    /// Same descriptor as wgpu. Explicit caller-owned timestamp writes take priority.
    pub fn begin_render_pass(
        &mut self,
        desc: &wgpu::RenderPassDescriptor<'_>,
    ) -> ProfiledPass<'_, wgpu::RenderPass<'_>> {
        let mut desc = desc.clone();
        let mut stamp = Stamp::default();
        if desc.timestamp_writes.is_none() {
            stamp =
                self.profiler
                    .stamp(&mut self.slot, self.origin, desc.label.unwrap_or("Render"));
            if let Some((query_set, begin, end)) = stamp.writes {
                desc.timestamp_writes = Some(wgpu::RenderPassTimestampWrites {
                    query_set,
                    beginning_of_pass_write_index: Some(begin),
                    end_of_pass_write_index: Some(end),
                });
            }
        }
        ProfiledPass {
            pass: self.encoder.begin_render_pass(&desc),
            _cpu: stamp.cpu,
        }
    }

    pub fn begin_compute_pass(
        &mut self,
        desc: &wgpu::ComputePassDescriptor<'_>,
    ) -> ProfiledPass<'_, wgpu::ComputePass<'_>> {
        let mut desc = desc.clone();
        let mut stamp = Stamp::default();
        if desc.timestamp_writes.is_none() {
            stamp =
                self.profiler
                    .stamp(&mut self.slot, self.origin, desc.label.unwrap_or("Compute"));
            if let Some((query_set, begin, end)) = stamp.writes {
                desc.timestamp_writes = Some(wgpu::ComputePassTimestampWrites {
                    query_set,
                    beginning_of_pass_write_index: Some(begin),
                    end_of_pass_write_index: Some(end),
                });
            }
        }
        ProfiledPass {
            pass: self.encoder.begin_compute_pass(&desc),
            _cpu: stamp.cpu,
        }
    }

    /// Encode only the used query range. The caller retains control of queue.submit.
    pub fn finish(mut self) {
        let Some(index) = self.slot.take() else {
            return;
        };
        let profiler = &mut self.profiler;
        profiler
            .timer
            .end_frame()
            .expect("all timestamp pairs closed");
        let records = profiler.timer.slot_records(index).expect("allocated slot");
        let Some(last) = records.last() else { return };
        if let Some(gpu) = &mut profiler.gpu {
            gpu.slots[index].encode(self.encoder, last.end_query + 1);
            gpu.pending.push_back((index, self.frame_index));
        } else {
            let report = profiler
                .timer
                .resolve_slot(index, &profiler.ticks)
                .expect("CPU ticks cover all pairs")
                .expect("nonempty CPU recording");
            profiler.last_passes = report.passes;
        }
    }
}

impl Drop for ProfiledFrame<'_> {
    fn drop(&mut self) {
        if self.slot.is_some() {
            self.profiler.timer.abort_frame();
        }
    }
}

#[derive(Default)]
struct Stamp<'a> {
    writes: Option<(&'a wgpu::QuerySet, u32, u32)>,
    cpu: Option<CpuEnd<'a>>,
}

struct CpuEnd<'a> {
    origin: Instant,
    tick: &'a mut u64,
}

impl Drop for CpuEnd<'_> {
    fn drop(&mut self) {
        *self.tick = self.origin.elapsed().as_nanos() as u64;
    }
}

/// Field order makes wgpu end the pass before the CPU fallback takes its end time.
pub struct ProfiledPass<'a, P> {
    pass: P,
    _cpu: Option<CpuEnd<'a>>,
}

impl<P> Deref for ProfiledPass<'_, P> {
    type Target = P;

    fn deref(&self) -> &P {
        &self.pass
    }
}

impl<P> DerefMut for ProfiledPass<'_, P> {
    fn deref_mut(&mut self) -> &mut P {
        &mut self.pass
    }
}

#[cfg(test)]
mod tests;
