//! GPU timestamp query ring buffer, pass name registry, and EMA-smoothed pass breakdown.
//!
//! This module is backend-agnostic so rendering code and headless tests can share the same
//! frame-ring scheduling, query slot allocation, nested pass validation, and exponential
//! moving average (EMA) timing statistics without requiring an active GPU device.

use std::collections::HashMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// Compact identifier for a GPU timing pass registered in [`PassNameRegistry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct GpuPassId(pub u32);

impl fmt::Display for GpuPassId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GpuPassId({})", self.0)
    }
}

/// Errors produced by [`GpuTimer`] validation, recording, and resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimerError {
    /// A frame tried to allocate more timestamp queries than the slot capacity allows.
    QueryOverflow { frame_index: u64, capacity: u32 },
    /// `end_pass` was called with no matching open pass on the stack.
    UnmatchedEnd { frame_index: u64, pass: GpuPassId },
    /// `end_pass` did not match the most recently opened pass (improper nesting).
    MismatchedPass {
        frame_index: u64,
        expected: GpuPassId,
        actual: GpuPassId,
    },
    /// `end_frame` was called while at least one pass remained open.
    UnclosedPass { frame_index: u64, pass: GpuPassId },
    /// A recording method was called outside `begin_frame` / `end_frame`.
    FrameNotActive,
    /// `begin_frame` was called while a previous frame was still active.
    FrameAlreadyActive { frame_index: u64 },
    /// Provided timestamp slice was shorter than required by recorded queries.
    InvalidSlotCount { got: usize, expected: usize },
    /// Invalid slot index passed to [`GpuTimer::resolve_slot`].
    InvalidSlotIndex { slot_index: usize, ring_depth: usize },
    /// Configuration contained an invalid parameter.
    InvalidConfig { message: &'static str },
}

impl fmt::Display for TimerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QueryOverflow {
                frame_index,
                capacity,
            } => write!(
                f,
                "GPU timer query overflow on frame {frame_index} (capacity {capacity} queries)"
            ),
            Self::UnmatchedEnd { frame_index, pass } => {
                write!(f, "unmatched end_pass({pass}) on frame {frame_index}")
            }
            Self::MismatchedPass {
                frame_index,
                expected,
                actual,
            } => write!(
                f,
                "mismatched end_pass on frame {frame_index}: expected {expected}, got {actual}"
            ),
            Self::UnclosedPass { frame_index, pass } => {
                write!(f, "unclosed pass {pass} at end_frame({frame_index})")
            }
            Self::FrameNotActive => write!(f, "no GPU timer frame is currently active"),
            Self::FrameAlreadyActive { frame_index } => {
                write!(f, "GPU timer frame {frame_index} is already active")
            }
            Self::InvalidSlotCount { got, expected } => {
                write!(f, "expected at least {expected} timestamps, got {got}")
            }
            Self::InvalidSlotIndex {
                slot_index,
                ring_depth,
            } => write!(
                f,
                "invalid ring buffer slot index {slot_index} (ring_depth = {ring_depth})"
            ),
            Self::InvalidConfig { message } => write!(f, "invalid GPU timer config: {message}"),
        }
    }
}

impl std::error::Error for TimerError {}

/// Bidirectional registry mapping human-readable pass names to compact [`GpuPassId`] handles.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PassNameRegistry {
    names: Vec<String>,
    #[serde(skip)]
    by_name: HashMap<String, GpuPassId>,
}

impl PassNameRegistry {
    /// Creates an empty pass registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `name` if not already present and returns its stable [`GpuPassId`].
    pub fn register(&mut self, name: &str) -> GpuPassId {
        if self.by_name.is_empty() && !self.names.is_empty() {
            self.rebuild_index();
        }
        if let Some(&id) = self.by_name.get(name) {
            return id;
        }
        let id = GpuPassId(self.names.len() as u32);
        let owned = name.to_owned();
        self.names.push(owned.clone());
        self.by_name.insert(owned, id);
        id
    }

    /// Looks up the [`GpuPassId`] for `name`, if registered.
    pub fn get_id(&self, name: &str) -> Option<GpuPassId> {
        if let Some(&id) = self.by_name.get(name) {
            return Some(id);
        }
        // Fallback when deserialized without calling `register`.
        if self.by_name.is_empty() && !self.names.is_empty() {
            return self
                .names
                .iter()
                .position(|n| n == name)
                .map(|i| GpuPassId(i as u32));
        }
        None
    }

    /// Returns the pass name associated with `id`, if valid.
    pub fn get_name(&self, id: GpuPassId) -> Option<&str> {
        self.names.get(id.0 as usize).map(String::as_str)
    }

    /// Returns the number of registered passes.
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// Returns `true` if no passes have been registered.
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// Iterates over all `(GpuPassId, &str)` pairs in registration order.
    pub fn iter(&self) -> impl Iterator<Item = (GpuPassId, &str)> {
        self.names
            .iter()
            .enumerate()
            .map(|(i, name)| (GpuPassId(i as u32), name.as_str()))
    }

    /// Clears all registered pass names and IDs.
    pub fn clear(&mut self) {
        self.names.clear();
        self.by_name.clear();
    }

    fn rebuild_index(&mut self) {
        self.by_name.clear();
        for (i, name) in self.names.iter().enumerate() {
            self.by_name.insert(name.clone(), GpuPassId(i as u32));
        }
    }
}

/// Configuration parameters for [`GpuTimer`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuTimerConfig {
    /// Number of frames kept in the query ring buffer (typically 2–4).
    pub ring_depth: usize,
    /// Maximum number of timed passes per frame (each pass uses 2 timestamp queries).
    pub max_passes_per_frame: u32,
    /// Nanoseconds per GPU timestamp tick (`wgpu::Queue::get_timestamp_period`).
    pub timestamp_period_ns: f64,
    /// Exponential moving average smoothing factor in `(0.0, 1.0]`.
    pub ema_alpha: f64,
}

impl Default for GpuTimerConfig {
    fn default() -> Self {
        Self {
            ring_depth: 3,
            max_passes_per_frame: 64,
            timestamp_period_ns: 1.0,
            ema_alpha: 0.15,
        }
    }
}

impl GpuTimerConfig {
    /// Validates configuration invariants.
    pub fn validate(&self) -> Result<(), TimerError> {
        if self.ring_depth == 0 {
            return Err(TimerError::InvalidConfig {
                message: "ring_depth must be at least 1",
            });
        }
        if self.max_passes_per_frame == 0 {
            return Err(TimerError::InvalidConfig {
                message: "max_passes_per_frame must be at least 1",
            });
        }
        if self.max_passes_per_frame.checked_mul(2).is_none() {
            return Err(TimerError::InvalidConfig {
                message: "max_passes_per_frame overflows u32 query count",
            });
        }
        if !self.timestamp_period_ns.is_finite() || self.timestamp_period_ns <= 0.0 {
            return Err(TimerError::InvalidConfig {
                message: "timestamp_period_ns must be finite and positive",
            });
        }
        if !self.ema_alpha.is_finite() || self.ema_alpha <= 0.0 || self.ema_alpha > 1.0 {
            return Err(TimerError::InvalidConfig {
                message: "ema_alpha must be finite and in (0.0, 1.0]",
            });
        }
        Ok(())
    }

    /// Number of timestamp queries allocated per ring slot (`max_passes_per_frame * 2`).
    pub fn queries_per_frame(&self) -> u32 {
        self.max_passes_per_frame * 2
    }
}

/// Recorded pair of begin/end query indices for a single pass invocation in a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuerySlotRange {
    pub begin_query: u32,
    pub end_query: u32,
    pub pass: GpuPassId,
    pub parent: Option<GpuPassId>,
    pub depth: u32,
}

/// Single resolved timing sample from one pass invocation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PassTimingSample {
    pub pass: GpuPassId,
    pub name: String,
    pub parent: Option<GpuPassId>,
    pub depth: u32,
    pub start_tick: u64,
    pub end_tick: u64,
    pub duration_ms: f64,
}

/// Resolved timing report for a single frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameTimingReport {
    pub frame_index: u64,
    /// Sum of durations of top-level passes (`depth == 0`) in milliseconds.
    pub total_gpu_ms: f64,
    /// Elapsed span from earliest `start_tick` to latest `end_tick` in milliseconds.
    pub span_gpu_ms: f64,
    pub passes: Vec<PassTimingSample>,
}

/// EMA-smoothed statistics for a single GPU pass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmoothedPassStats {
    pub pass: GpuPassId,
    pub name: String,
    pub parent: Option<GpuPassId>,
    pub depth: u32,
    pub last_ms: f64,
    pub ema_ms: f64,
    pub min_ms: f64,
    pub max_ms: f64,
    pub sample_count: u64,
    /// Fraction of `total_ema_ms` (`[0.0, 1.0]` for typical non-overlapping passes).
    pub share_of_frame: f64,
}

/// Aggregated EMA-smoothed GPU pass duration breakdown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuTimerBreakdown {
    pub last_frame_index: Option<u64>,
    pub total_ema_ms: f64,
    pub total_last_ms: f64,
    pub ema_alpha: f64,
    pub dropped_frames: u64,
    pub passes: Vec<SmoothedPassStats>,
}

impl GpuTimerBreakdown {
    /// Returns up to `n` passes sorted by descending `ema_ms`.
    pub fn top_passes(&self, n: usize) -> Vec<&SmoothedPassStats> {
        let mut refs: Vec<&SmoothedPassStats> = self.passes.iter().collect();
        refs.sort_by(|a, b| b.ema_ms.total_cmp(&a.ema_ms));
        refs.truncate(n);
        refs
    }

    /// Serializes this breakdown to compact JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Serializes this breakdown to pretty-printed JSON.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Formats a human-readable summary table of pass timings.
    pub fn format_summary(&self) -> String {
        let mut out = String::new();
        match self.last_frame_index {
            Some(frame) => {
                out.push_str(&format!(
                    "GPU Frame {frame}: EMA {:.3} ms (last {:.3} ms, dropped {})\n",
                    self.total_ema_ms, self.total_last_ms, self.dropped_frames
                ));
            }
            None => {
                out.push_str("GPU Frame: no resolved samples\n");
            }
        }
        for p in &self.passes {
            let indent = "  ".repeat(p.depth as usize);
            out.push_str(&format!(
                "  {indent}{}: ema={:.3} ms last={:.3} ms min={:.3} ms max={:.3} ms ({:.1}%)\n",
                p.name,
                p.ema_ms,
                p.last_ms,
                p.min_ms,
                p.max_ms,
                p.share_of_frame * 100.0
            ));
        }
        out
    }
}

#[derive(Debug, Clone)]
struct FrameQuerySlot {
    frame_index: u64,
    active: bool,
    pending_resolve: bool,
    next_query: u32,
    records: Vec<QuerySlotRange>,
    open_stack: Vec<usize>,
}

impl FrameQuerySlot {
    fn new(max_passes: u32) -> Self {
        Self {
            frame_index: 0,
            active: false,
            pending_resolve: false,
            next_query: 0,
            records: Vec::with_capacity(max_passes as usize),
            open_stack: Vec::with_capacity(8),
        }
    }

    fn reset(&mut self, frame_index: u64) {
        self.frame_index = frame_index;
        self.active = true;
        self.pending_resolve = false;
        self.next_query = 0;
        self.records.clear();
        self.open_stack.clear();
    }
}

#[derive(Debug, Clone)]
struct InternalPassStats {
    parent: Option<GpuPassId>,
    depth: u32,
    last_ms: f64,
    ema_ms: f64,
    min_ms: f64,
    max_ms: f64,
    sample_count: u64,
}

impl InternalPassStats {
    fn new(parent: Option<GpuPassId>, depth: u32, value_ms: f64) -> Self {
        Self {
            parent,
            depth,
            last_ms: value_ms,
            ema_ms: value_ms,
            min_ms: value_ms,
            max_ms: value_ms,
            sample_count: 1,
        }
    }

    fn update(&mut self, value_ms: f64, alpha: f64) {
        self.last_ms = value_ms;
        self.ema_ms = alpha * value_ms + (1.0 - alpha) * self.ema_ms;
        if value_ms < self.min_ms {
            self.min_ms = value_ms;
        }
        if value_ms > self.max_ms {
            self.max_ms = value_ms;
        }
        self.sample_count += 1;
    }
}

/// Manages a multi-buffered ring of GPU timestamp query slots, pass name registration,
/// and EMA-smoothed pass duration tracking.
#[derive(Debug, Clone)]
pub struct GpuTimer {
    config: GpuTimerConfig,
    registry: PassNameRegistry,
    slots: Vec<FrameQuerySlot>,
    active_slot: Option<usize>,
    last_resolved_frame: Option<u64>,
    stats: HashMap<GpuPassId, InternalPassStats>,
    pass_order: Vec<GpuPassId>,
    total_ema_ms: f64,
    total_last_ms: f64,
    total_samples: u64,
    dropped_frames: u64,
}

impl Default for GpuTimer {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl GpuTimer {
    /// Creates a new [`GpuTimer`] with the given validated configuration.
    pub fn new(config: GpuTimerConfig) -> Result<Self, TimerError> {
        config.validate()?;
        let slots = (0..config.ring_depth)
            .map(|_| FrameQuerySlot::new(config.max_passes_per_frame))
            .collect();
        Ok(Self {
            config,
            registry: PassNameRegistry::new(),
            slots,
            active_slot: None,
            last_resolved_frame: None,
            stats: HashMap::new(),
            pass_order: Vec::new(),
            total_ema_ms: 0.0,
            total_last_ms: 0.0,
            total_samples: 0,
            dropped_frames: 0,
        })
    }

    /// Creates a [`GpuTimer`] using [`GpuTimerConfig::default`].
    pub fn with_defaults() -> Self {
        Self::new(GpuTimerConfig::default()).expect("default GpuTimerConfig is valid")
    }

    /// Returns the active configuration.
    pub fn config(&self) -> &GpuTimerConfig {
        &self.config
    }

    /// Returns a reference to the pass name registry.
    pub fn registry(&self) -> &PassNameRegistry {
        &self.registry
    }

    /// Returns a mutable reference to the pass name registry.
    pub fn registry_mut(&mut self) -> &mut PassNameRegistry {
        &mut self.registry
    }

    /// Number of queries reserved per frame slot.
    pub fn queries_per_frame(&self) -> u32 {
        self.config.queries_per_frame()
    }

    /// Total number of queries across all ring slots (`ring_depth * queries_per_frame`).
    pub fn total_query_capacity(&self) -> u32 {
        self.config.queries_per_frame() * self.config.ring_depth as u32
    }

    /// Updates the timestamp period (nanoseconds per tick).
    pub fn set_timestamp_period_ns(&mut self, period_ns: f64) -> Result<(), TimerError> {
        if !period_ns.is_finite() || period_ns <= 0.0 {
            return Err(TimerError::InvalidConfig {
                message: "timestamp_period_ns must be finite and positive",
            });
        }
        self.config.timestamp_period_ns = period_ns;
        Ok(())
    }

    /// Updates the EMA smoothing factor in `(0.0, 1.0]`.
    pub fn set_ema_alpha(&mut self, alpha: f64) -> Result<(), TimerError> {
        if !alpha.is_finite() || alpha <= 0.0 || alpha > 1.0 {
            return Err(TimerError::InvalidConfig {
                message: "ema_alpha must be finite and in (0.0, 1.0]",
            });
        }
        self.config.ema_alpha = alpha;
        Ok(())
    }

    /// Registers a pass name and returns its stable [`GpuPassId`].
    pub fn register_pass(&mut self, name: &str) -> GpuPassId {
        self.registry.register(name)
    }

    /// Returns the ring buffer slot index assigned to `frame_index`.
    pub fn slot_index_for_frame(&self, frame_index: u64) -> usize {
        (frame_index as usize) % self.config.ring_depth
    }

    /// Converts a slot-local query index into a flat query buffer index.
    pub fn global_query_index(&self, slot_index: usize, local_query: u32) -> u32 {
        slot_index as u32 * self.queries_per_frame() + local_query
    }

    /// Begins recording timestamp queries for `frame_index`.
    ///
    /// If the target ring slot still holds unresolved queries from an older frame, that older
    /// frame is dropped and counted in [`Self::dropped_frames`].
    pub fn begin_frame(&mut self, frame_index: u64) -> Result<usize, TimerError> {
        if let Some(active) = self.active_slot {
            return Err(TimerError::FrameAlreadyActive {
                frame_index: self.slots[active].frame_index,
            });
        }
        let slot_index = self.slot_index_for_frame(frame_index);
        let slot = &mut self.slots[slot_index];
        if slot.pending_resolve {
            self.dropped_frames += 1;
        }
        slot.reset(frame_index);
        self.active_slot = Some(slot_index);
        Ok(slot_index)
    }

    /// Opens a timed pass by name, registering it if needed, and returns `(GpuPassId, begin_query)`.
    pub fn begin_pass(&mut self, name: &str) -> Result<(GpuPassId, u32), TimerError> {
        let id = self.registry.register(name);
        let begin_query = self.begin_pass_id(id)?;
        Ok((id, begin_query))
    }

    /// Opens a timed pass by [`GpuPassId`] and returns its slot-local begin query index.
    pub fn begin_pass_id(&mut self, pass: GpuPassId) -> Result<u32, TimerError> {
        let slot_index = self.active_slot.ok_or(TimerError::FrameNotActive)?;
        let capacity = self.config.queries_per_frame();
        let slot = &mut self.slots[slot_index];
        let begin_query = slot.next_query;
        let end_query = begin_query
            .checked_add(1)
            .filter(|&end| end < capacity)
            .ok_or(TimerError::QueryOverflow {
                frame_index: slot.frame_index,
                capacity,
            })?;
        slot.next_query = end_query + 1;

        let parent = slot.open_stack.last().map(|&idx| slot.records[idx].pass);
        let depth = slot.open_stack.len() as u32;
        let record_index = slot.records.len();
        slot.records.push(QuerySlotRange {
            begin_query,
            end_query,
            pass,
            parent,
            depth,
        });
        slot.open_stack.push(record_index);
        Ok(begin_query)
    }

    /// Closes the most recently opened pass and returns its slot-local end query index.
    pub fn end_pass(&mut self, pass: GpuPassId) -> Result<u32, TimerError> {
        let slot_index = self.active_slot.ok_or(TimerError::FrameNotActive)?;
        let slot = &mut self.slots[slot_index];
        let Some(&top_idx) = slot.open_stack.last() else {
            return Err(TimerError::UnmatchedEnd {
                frame_index: slot.frame_index,
                pass,
            });
        };
        let expected = slot.records[top_idx].pass;
        if expected != pass {
            return Err(TimerError::MismatchedPass {
                frame_index: slot.frame_index,
                expected,
                actual: pass,
            });
        }
        slot.open_stack.pop();
        Ok(slot.records[top_idx].end_query)
    }

    /// Finalizes the active frame and returns the ring slot index awaiting GPU readback.
    pub fn end_frame(&mut self) -> Result<usize, TimerError> {
        let slot_index = self.active_slot.ok_or(TimerError::FrameNotActive)?;
        let slot = &mut self.slots[slot_index];
        if let Some(&open_idx) = slot.open_stack.last() {
            let pass = slot.records[open_idx].pass;
            return Err(TimerError::UnclosedPass {
                frame_index: slot.frame_index,
                pass,
            });
        }
        slot.active = false;
        slot.pending_resolve = !slot.records.is_empty();
        self.active_slot = None;
        Ok(slot_index)
    }

    /// Cancels the currently active frame without marking its slot for resolution.
    pub fn abort_frame(&mut self) {
        if let Some(slot_index) = self.active_slot.take() {
            let slot = &mut self.slots[slot_index];
            slot.active = false;
            slot.pending_resolve = false;
            slot.next_query = 0;
            slot.records.clear();
            slot.open_stack.clear();
        }
    }

    /// Lists `(slot_index, frame_index)` pairs currently awaiting timestamp resolution.
    pub fn pending_slots(&self) -> Vec<(usize, u64)> {
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.pending_resolve)
            .map(|(i, s)| (i, s.frame_index))
            .collect()
    }

    /// Returns the number of unresolved frames overwritten due to ring buffer wrap-around.
    pub fn dropped_frames(&self) -> u64 {
        self.dropped_frames
    }

    /// Resolves raw GPU timestamp ticks for `slot_index` and updates EMA statistics.
    ///
    /// Returns `Ok(None)` if the slot has no pending queries.
    pub fn resolve_slot(
        &mut self,
        slot_index: usize,
        timestamps: &[u64],
    ) -> Result<Option<FrameTimingReport>, TimerError> {
        if slot_index >= self.slots.len() {
            return Err(TimerError::InvalidSlotIndex {
                slot_index,
                ring_depth: self.slots.len(),
            });
        }
        if !self.slots[slot_index].pending_resolve {
            return Ok(None);
        }

        let needed = self.slots[slot_index].next_query as usize;
        if timestamps.len() < needed {
            return Err(TimerError::InvalidSlotCount {
                got: timestamps.len(),
                expected: needed,
            });
        }

        let frame_index = self.slots[slot_index].frame_index;
        let tick_to_ms = self.config.timestamp_period_ns * 1e-6;
        let alpha = self.config.ema_alpha;

        let mut samples = Vec::with_capacity(self.slots[slot_index].records.len());
        let mut total_gpu_ms = 0.0;
        let mut min_start = u64::MAX;
        let mut max_end = 0u64;

        // Aggregate durations per pass ID within this frame so repeated invocations accumulate
        // into a single EMA sample per frame.
        let mut per_pass_totals: HashMap<GpuPassId, (Option<GpuPassId>, u32, f64)> = HashMap::new();
        let mut seen_order: Vec<GpuPassId> = Vec::new();

        for rec in &self.slots[slot_index].records {
            let start_tick = timestamps[rec.begin_query as usize];
            let end_tick = timestamps[rec.end_query as usize];
            let delta_ticks = end_tick.saturating_sub(start_tick);
            let duration_ms = delta_ticks as f64 * tick_to_ms;

            if start_tick < min_start {
                min_start = start_tick;
            }
            if end_tick > max_end {
                max_end = end_tick;
            }
            if rec.depth == 0 {
                total_gpu_ms += duration_ms;
            }

            let entry = per_pass_totals.entry(rec.pass).or_insert_with(|| {
                seen_order.push(rec.pass);
                (rec.parent, rec.depth, 0.0)
            });
            entry.2 += duration_ms;

            let name = self
                .registry
                .get_name(rec.pass)
                .unwrap_or("<unnamed>")
                .to_owned();
            samples.push(PassTimingSample {
                pass: rec.pass,
                name,
                parent: rec.parent,
                depth: rec.depth,
                start_tick,
                end_tick,
                duration_ms,
            });
        }

        let span_gpu_ms = if min_start <= max_end && !samples.is_empty() {
            max_end.saturating_sub(min_start) as f64 * tick_to_ms
        } else {
            0.0
        };

        for pass in seen_order {
            let (parent, depth, duration_ms) = per_pass_totals[&pass];
            if let Some(st) = self.stats.get_mut(&pass) {
                st.parent = parent;
                st.depth = depth;
                st.update(duration_ms, alpha);
            } else {
                self.pass_order.push(pass);
                self.stats
                    .insert(pass, InternalPassStats::new(parent, depth, duration_ms));
            }
        }

        self.total_last_ms = total_gpu_ms;
        if self.total_samples == 0 {
            self.total_ema_ms = total_gpu_ms;
        } else {
            self.total_ema_ms = alpha * total_gpu_ms + (1.0 - alpha) * self.total_ema_ms;
        }
        self.total_samples += 1;
        self.last_resolved_frame = Some(frame_index);
        self.slots[slot_index].pending_resolve = false;

        Ok(Some(FrameTimingReport {
            frame_index,
            total_gpu_ms,
            span_gpu_ms,
            passes: samples,
        }))
    }

    /// Resolves a pending frame by its `frame_index`.
    ///
    /// Returns `Ok(None)` if no ring slot currently holds pending queries for `frame_index`.
    pub fn resolve_frame(
        &mut self,
        frame_index: u64,
        timestamps: &[u64],
    ) -> Result<Option<FrameTimingReport>, TimerError> {
        let Some(slot_index) = self
            .slots
            .iter()
            .position(|s| s.pending_resolve && s.frame_index == frame_index)
        else {
            return Ok(None);
        };
        self.resolve_slot(slot_index, timestamps)
    }

    /// Returns the recorded [`QuerySlotRange`] entries for `slot_index`, if valid.
    pub fn slot_records(&self, slot_index: usize) -> Option<&[QuerySlotRange]> {
        self.slots.get(slot_index).map(|s| s.records.as_slice())
    }

    /// Produces a snapshot of the EMA-smoothed GPU pass duration breakdown.
    pub fn breakdown(&self) -> GpuTimerBreakdown {
        let denom = self.total_ema_ms;
        let passes = self
            .pass_order
            .iter()
            .filter_map(|&pass| {
                let st = self.stats.get(&pass)?;
                let name = self
                    .registry
                    .get_name(pass)
                    .unwrap_or("<unnamed>")
                    .to_owned();
                let share_of_frame = if denom > 0.0 {
                    st.ema_ms / denom
                } else {
                    0.0
                };
                Some(SmoothedPassStats {
                    pass,
                    name,
                    parent: st.parent,
                    depth: st.depth,
                    last_ms: st.last_ms,
                    ema_ms: st.ema_ms,
                    min_ms: st.min_ms,
                    max_ms: st.max_ms,
                    sample_count: st.sample_count,
                    share_of_frame,
                })
            })
            .collect();

        GpuTimerBreakdown {
            last_frame_index: self.last_resolved_frame,
            total_ema_ms: self.total_ema_ms,
            total_last_ms: self.total_last_ms,
            ema_alpha: self.config.ema_alpha,
            dropped_frames: self.dropped_frames,
            passes,
        }
    }

    /// Clears accumulated timing statistics while preserving registered passes and config.
    pub fn reset_stats(&mut self) {
        self.stats.clear();
        self.pass_order.clear();
        self.total_ema_ms = 0.0;
        self.total_last_ms = 0.0;
        self.total_samples = 0;
        self.last_resolved_frame = None;
        self.dropped_frames = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn pass_name_registry_round_trip() {
        let mut reg = PassNameRegistry::new();
        assert!(reg.is_empty());

        let shadow = reg.register("shadow");
        let gbuffer = reg.register("gbuffer");
        let shadow_again = reg.register("shadow");

        assert_eq!(shadow, GpuPassId(0));
        assert_eq!(gbuffer, GpuPassId(1));
        assert_eq!(shadow, shadow_again);
        assert_eq!(reg.len(), 2);
        assert_eq!(reg.get_id("gbuffer"), Some(gbuffer));
        assert_eq!(reg.get_id("missing"), None);
        assert_eq!(reg.get_name(shadow), Some("shadow"));
        assert_eq!(reg.get_name(GpuPassId(99)), None);

        let all: Vec<_> = reg.iter().collect();
        assert_eq!(all, vec![(shadow, "shadow"), (gbuffer, "gbuffer")]);

        let json = serde_json::to_string(&reg).expect("serialize registry");
        let decoded: PassNameRegistry = serde_json::from_str(&json).expect("deserialize registry");
        assert_eq!(decoded.get_id("shadow"), Some(shadow));
        assert_eq!(decoded.get_id("gbuffer"), Some(gbuffer));
    }

    #[test]
    fn config_validation_rejects_invalid_values() {
        let bad_ring = GpuTimerConfig {
            ring_depth: 0,
            ..Default::default()
        };
        assert!(GpuTimer::new(bad_ring).is_err());

        let bad_passes = GpuTimerConfig {
            max_passes_per_frame: 0,
            ..Default::default()
        };
        assert!(GpuTimer::new(bad_passes).is_err());

        let overflow_passes = GpuTimerConfig {
            max_passes_per_frame: u32::MAX,
            ..Default::default()
        };
        assert!(GpuTimer::new(overflow_passes).is_err());

        let bad_period = GpuTimerConfig {
            timestamp_period_ns: 0.0,
            ..Default::default()
        };
        assert!(GpuTimer::new(bad_period).is_err());

        let nan_alpha = GpuTimerConfig {
            ema_alpha: f64::NAN,
            ..Default::default()
        };
        assert!(GpuTimer::new(nan_alpha).is_err());

        let high_alpha = GpuTimerConfig {
            ema_alpha: 1.5,
            ..Default::default()
        };
        assert!(GpuTimer::new(high_alpha).is_err());
    }

    #[test]
    fn ring_buffer_wrap_and_dropped_frames() {
        let mut timer = GpuTimer::new(GpuTimerConfig {
            ring_depth: 2,
            max_passes_per_frame: 8,
            timestamp_period_ns: 1.0,
            ema_alpha: 0.5,
        })
        .unwrap();

        assert_eq!(timer.total_query_capacity(), 32);

        // Frame 0 -> slot 0
        let s0 = timer.begin_frame(0).unwrap();
        assert_eq!(s0, 0);
        let (p, q_beg) = timer.begin_pass("main").unwrap();
        let q_end = timer.end_pass(p).unwrap();
        assert_eq!((q_beg, q_end), (0, 1));
        assert_eq!(timer.global_query_index(s0, q_end), 1);
        timer.end_frame().unwrap();

        // Frame 1 -> slot 1
        let s1 = timer.begin_frame(1).unwrap();
        assert_eq!(s1, 1);
        let (p1, _) = timer.begin_pass("main").unwrap();
        timer.end_pass(p1).unwrap();
        assert_eq!(timer.global_query_index(s1, 0), 16);
        timer.end_frame().unwrap();

        assert_eq!(timer.pending_slots(), vec![(0, 0), (1, 1)]);
        assert_eq!(timer.dropped_frames(), 0);

        // Frame 2 wraps onto slot 0 while frame 0 is still unresolved -> dropped_frames = 1.
        let s2 = timer.begin_frame(2).unwrap();
        assert_eq!(s2, 0);
        assert_eq!(timer.dropped_frames(), 1);
        let (p2, _) = timer.begin_pass("main").unwrap();
        timer.end_pass(p2).unwrap();
        timer.end_frame().unwrap();

        // Frame 0 is no longer pending.
        assert!(timer.resolve_frame(0, &[0, 1_000_000]).unwrap().is_none());
        // Frame 2 resolves cleanly.
        let r2 = timer
            .resolve_frame(2, &[0, 2_000_000])
            .unwrap()
            .expect("frame 2 report");
        assert_eq!(r2.frame_index, 2);
        assert!(approx_eq(r2.total_gpu_ms, 2.0, 1e-9));
    }

    #[test]
    fn nested_passes_do_not_double_count_frame_total() {
        let mut timer = GpuTimer::new(GpuTimerConfig {
            ring_depth: 2,
            max_passes_per_frame: 8,
            timestamp_period_ns: 1_000.0, // 1 µs per tick
            ema_alpha: 1.0,
        })
        .unwrap();

        timer.begin_frame(10).unwrap();
        let (frame, _) = timer.begin_pass("frame").unwrap();
        let (shadow, _) = timer.begin_pass("shadow").unwrap();
        timer.end_pass(shadow).unwrap();
        let (lighting, _) = timer.begin_pass("lighting").unwrap();
        timer.end_pass(lighting).unwrap();
        timer.end_pass(frame).unwrap();
        let slot = timer.end_frame().unwrap();

        // Queries: frame=[0,1], shadow=[2,3], lighting=[4,5]
        // ticks: frame=0..5000 (5 ms), shadow=100..1100 (1 ms), lighting=1500..4500 (3 ms)
        let ts = [0, 5_000, 100, 1_100, 1_500, 4_500];
        let report = timer.resolve_slot(slot, &ts).unwrap().unwrap();
        assert!(approx_eq(report.total_gpu_ms, 5.0, 1e-9));
        assert!(approx_eq(report.span_gpu_ms, 5.0, 1e-9));
        assert_eq!(report.passes.len(), 3);
        assert_eq!(report.passes[0].depth, 0);
        assert_eq!(report.passes[1].parent, Some(frame));
        assert_eq!(report.passes[1].depth, 1);
        assert_eq!(report.passes[2].parent, Some(frame));
        assert_eq!(report.passes[2].depth, 1);

        let bd = timer.breakdown();
        assert!(approx_eq(bd.total_ema_ms, 5.0, 1e-9));
        assert!(approx_eq(bd.passes[1].share_of_frame, 0.2, 1e-9));
        assert!(approx_eq(bd.passes[2].share_of_frame, 0.6, 1e-9));
    }

    #[test]
    fn ema_smoothing_and_min_max_tracking() {
        let mut timer = GpuTimer::new(GpuTimerConfig {
            ring_depth: 2,
            max_passes_per_frame: 4,
            timestamp_period_ns: 1.0,
            ema_alpha: 0.5,
        })
        .unwrap();

        let durations_ms = [10.0, 20.0, 4.0];
        for (frame, &ms) in durations_ms.iter().enumerate() {
            let ticks = (ms * 1_000_000.0) as u64;
            let slot = timer.begin_frame(frame as u64).unwrap();
            let (p, _) = timer.begin_pass("opaque").unwrap();
            timer.end_pass(p).unwrap();
            timer.end_frame().unwrap();
            timer.resolve_slot(slot, &[0, ticks]).unwrap().unwrap();
        }

        // EMA sequence with alpha = 0.5:
        // frame 0: 10.0
        // frame 1: 0.5*20 + 0.5*10 = 15.0
        // frame 2: 0.5*4  + 0.5*15 = 9.5
        let bd = timer.breakdown();
        assert_eq!(bd.last_frame_index, Some(2));
        assert!(approx_eq(bd.total_ema_ms, 9.5, 1e-6));
        assert!(approx_eq(bd.total_last_ms, 4.0, 1e-6));

        let opaque = &bd.passes[0];
        assert_eq!(opaque.sample_count, 3);
        assert!(approx_eq(opaque.ema_ms, 9.5, 1e-6));
        assert!(approx_eq(opaque.min_ms, 4.0, 1e-6));
        assert!(approx_eq(opaque.max_ms, 20.0, 1e-6));
        assert!(approx_eq(opaque.share_of_frame, 1.0, 1e-6));

        let json = bd.to_json().unwrap();
        let parsed: GpuTimerBreakdown = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.passes.len(), 1);

        let summary = bd.format_summary();
        assert!(summary.contains("opaque"));
        assert!(summary.contains("GPU Frame 2"));
    }

    #[test]
    fn repeated_pass_in_single_frame_aggregates_for_ema() {
        let mut timer = GpuTimer::new(GpuTimerConfig {
            ring_depth: 1,
            max_passes_per_frame: 4,
            timestamp_period_ns: 1.0,
            ema_alpha: 1.0,
        })
        .unwrap();

        let slot = timer.begin_frame(0).unwrap();
        let (blur, _) = timer.begin_pass("blur").unwrap();
        timer.end_pass(blur).unwrap();
        let (blur2, _) = timer.begin_pass("blur").unwrap();
        assert_eq!(blur, blur2);
        timer.end_pass(blur2).unwrap();
        timer.end_frame().unwrap();

        let report = timer
            .resolve_slot(slot, &[0, 1_000_000, 1_000_000, 3_500_000])
            .unwrap()
            .unwrap();
        assert_eq!(report.passes.len(), 2);
        assert!(approx_eq(report.total_gpu_ms, 3.5, 1e-9));

        let bd = timer.breakdown();
        assert_eq!(bd.passes.len(), 1);
        assert_eq!(bd.passes[0].sample_count, 1);
        assert!(approx_eq(bd.passes[0].ema_ms, 3.5, 1e-9));
    }

    #[test]
    fn error_conditions_and_abort_frame() {
        let mut timer = GpuTimer::new(GpuTimerConfig {
            ring_depth: 2,
            max_passes_per_frame: 2,
            timestamp_period_ns: 1.0,
            ema_alpha: 0.2,
        })
        .unwrap();

        // Recording outside active frame fails.
        assert_eq!(timer.begin_pass("x"), Err(TimerError::FrameNotActive));
        assert_eq!(timer.end_frame(), Err(TimerError::FrameNotActive));

        // Double begin_frame fails.
        timer.begin_frame(0).unwrap();
        assert_eq!(
            timer.begin_frame(1),
            Err(TimerError::FrameAlreadyActive { frame_index: 0 })
        );

        // Unmatched end_pass fails.
        let p = timer.register_pass("a");
        assert_eq!(
            timer.end_pass(p),
            Err(TimerError::UnmatchedEnd {
                frame_index: 0,
                pass: p
            })
        );

        // Mismatched nesting fails.
        let (a, _) = timer.begin_pass("a").unwrap();
        let (b, _) = timer.begin_pass("b").unwrap();
        assert_eq!(
            timer.end_pass(a),
            Err(TimerError::MismatchedPass {
                frame_index: 0,
                expected: b,
                actual: a
            })
        );

        // Query overflow fails (max_passes_per_frame = 2).
        assert_eq!(
            timer.begin_pass("c"),
            Err(TimerError::QueryOverflow {
                frame_index: 0,
                capacity: 4
            })
        );

        // Unclosed pass prevents end_frame.
        assert_eq!(
            timer.end_frame(),
            Err(TimerError::UnclosedPass {
                frame_index: 0,
                pass: b
            })
        );

        // Abort resets cleanly.
        timer.abort_frame();
        assert!(timer.pending_slots().is_empty());

        // Short timestamp slice fails.
        let slot = timer.begin_frame(5).unwrap();
        let (a, _) = timer.begin_pass("a").unwrap();
        timer.end_pass(a).unwrap();
        timer.end_frame().unwrap();
        assert_eq!(
            timer.resolve_slot(slot, &[0]),
            Err(TimerError::InvalidSlotCount {
                got: 1,
                expected: 2
            })
        );
        // Invalid slot index fails.
        assert_eq!(
            timer.resolve_slot(9, &[]),
            Err(TimerError::InvalidSlotIndex {
                slot_index: 9,
                ring_depth: 2
            })
        );
    }

    #[test]
    fn reversed_ticks_saturate_to_zero_without_panic() {
        let mut timer = GpuTimer::with_defaults();
        let slot = timer.begin_frame(0).unwrap();
        let (p, _) = timer.begin_pass("glitch").unwrap();
        timer.end_pass(p).unwrap();
        timer.end_frame().unwrap();

        let report = timer.resolve_slot(slot, &[500, 100]).unwrap().unwrap();
        assert_eq!(report.passes[0].duration_ms, 0.0);
        assert_eq!(report.total_gpu_ms, 0.0);
        assert_eq!(timer.breakdown().passes[0].share_of_frame, 0.0);
    }

    #[test]
    fn reset_stats_and_top_passes() {
        let mut timer = GpuTimer::new(GpuTimerConfig {
            ring_depth: 2,
            max_passes_per_frame: 4,
            timestamp_period_ns: 1.0,
            ema_alpha: 1.0,
        })
        .unwrap();

        let slot = timer.begin_frame(0).unwrap();
        let (a, _) = timer.begin_pass("fast").unwrap();
        timer.end_pass(a).unwrap();
        let (b, _) = timer.begin_pass("slow").unwrap();
        timer.end_pass(b).unwrap();
        timer.end_frame().unwrap();

        timer
            .resolve_slot(slot, &[0, 500_000, 500_000, 3_500_000])
            .unwrap()
            .unwrap();
        let bd = timer.breakdown();
        let top = bd.top_passes(1);
        assert_eq!(top.len(), 1);
        assert_eq!(top[0].name, "slow");

        timer.reset_stats();
        let empty = timer.breakdown();
        assert!(empty.passes.is_empty());
        assert_eq!(empty.last_frame_index, None);
        // Registry is preserved across reset_stats.
        assert_eq!(timer.registry().len(), 2);
    }
}
