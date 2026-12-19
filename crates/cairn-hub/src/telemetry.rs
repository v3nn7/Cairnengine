//! Opt-in, privacy-safe local telemetry ring buffer.
//!
//! Collects bounded in-memory event records, monotonic counters, and timing
//! statistics with deterministic JSON snapshot export. No data leaves the
//! process, no filesystem or network I/O is performed, and collection is
//! **disabled by default** until explicitly opted in.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// Current schema version emitted in [`TelemetrySnapshot`].
pub const SNAPSHOT_SCHEMA_VERSION: u32 = 1;

/// Default maximum number of events retained in the ring buffer.
pub const DEFAULT_RING_CAPACITY: usize = 1024;

/// Default maximum number of recent timing samples retained per metric for
/// percentile estimation.
pub const DEFAULT_TIMING_SAMPLE_CAPACITY: usize = 256;

/// Default maximum byte/character length allowed for sanitized metric keys.
pub const MAX_KEY_LEN: usize = 64;

/// Category assigned to a [`TelemetryEvent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// A counter increment event.
    Counter,
    /// A timing measurement event (value in milliseconds).
    Timing,
    /// An application lifecycle event (e.g. startup, shutdown, focus change).
    Lifecycle,
    /// A generic user-defined local metric event.
    Custom,
}

/// A single bounded telemetry event stored in the local ring buffer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelemetryEvent {
    /// Monotonic sequence number assigned when the event was recorded.
    pub sequence: u64,
    /// Elapsed milliseconds relative to the collector's start time (or caller
    /// supplied timestamp via [`TelemetryCollector::record_event_at`]).
    pub timestamp_ms: u64,
    /// Category of the event.
    pub kind: EventKind,
    /// Sanitized, privacy-safe metric name.
    pub name: String,
    /// Numeric value associated with the event (e.g. delta or milliseconds).
    pub value: f64,
}

/// Configuration for [`TelemetryCollector`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelemetryConfig {
    /// Whether collection is enabled. Defaults to `false` (strictly opt-in).
    pub enabled: bool,
    /// Maximum number of events kept in the ring buffer.
    pub ring_capacity: usize,
    /// Maximum number of recent samples retained per timing metric.
    pub timing_sample_capacity: usize,
    /// Maximum length for sanitized metric keys.
    pub max_key_len: usize,
}

impl Default for TelemetryConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            ring_capacity: DEFAULT_RING_CAPACITY,
            timing_sample_capacity: DEFAULT_TIMING_SAMPLE_CAPACITY,
            max_key_len: MAX_KEY_LEN,
        }
    }
}

impl TelemetryConfig {
    /// Returns a configuration that starts enabled with default capacities.
    #[must_use]
    pub fn opt_in() -> Self {
        Self {
            enabled: true,
            ..Self::default()
        }
    }

    /// Sets the ring buffer event capacity.
    #[must_use]
    pub fn with_ring_capacity(mut self, capacity: usize) -> Self {
        self.ring_capacity = capacity;
        self
    }

    /// Sets the per-metric sample window used for percentile computation.
    #[must_use]
    pub fn with_timing_sample_capacity(mut self, capacity: usize) -> Self {
        self.timing_sample_capacity = capacity;
        self
    }

    /// Sets the maximum allowed length for sanitized metric keys.
    #[must_use]
    pub fn with_max_key_len(mut self, max_len: usize) -> Self {
        self.max_key_len = max_len.max(1);
        self
    }
}

/// Accumulator for timing measurements of a single named operation.
#[derive(Debug, Clone)]
pub struct TimingStats {
    count: u64,
    total_ms: f64,
    min_ms: f64,
    max_ms: f64,
    last_ms: f64,
    sample_capacity: usize,
    samples: VecDeque<f64>,
}

impl TimingStats {
    /// Creates an empty timing accumulator with the given sample window size.
    #[must_use]
    pub fn new(sample_capacity: usize) -> Self {
        Self {
            count: 0,
            total_ms: 0.0,
            min_ms: f64::INFINITY,
            max_ms: f64::NEG_INFINITY,
            last_ms: 0.0,
            sample_capacity,
            samples: VecDeque::with_capacity(sample_capacity.min(DEFAULT_TIMING_SAMPLE_CAPACITY)),
        }
    }

    /// Records a single duration in milliseconds.
    ///
    /// Negative or non-finite values (`NaN`, `INFINITY`) are ignored so they
    /// cannot corrupt aggregate statistics.
    pub fn record_ms(&mut self, duration_ms: f64) {
        if !duration_ms.is_finite() || duration_ms < 0.0 {
            return;
        }

        self.count = self.count.saturating_add(1);
        self.total_ms += duration_ms;
        if duration_ms < self.min_ms {
            self.min_ms = duration_ms;
        }
        if duration_ms > self.max_ms {
            self.max_ms = duration_ms;
        }
        self.last_ms = duration_ms;

        if self.sample_capacity > 0 {
            if self.samples.len() == self.sample_capacity {
                self.samples.pop_front();
            }
            self.samples.push_back(duration_ms);
        }
    }

    /// Returns the total number of valid samples recorded.
    #[must_use]
    pub fn count(&self) -> u64 {
        self.count
    }

    /// Returns the sum of all recorded durations in milliseconds.
    #[must_use]
    pub fn total_ms(&self) -> f64 {
        self.total_ms
    }

    /// Returns the minimum recorded duration, or `0.0` if no samples exist.
    #[must_use]
    pub fn min_ms(&self) -> f64 {
        if self.count == 0 { 0.0 } else { self.min_ms }
    }

    /// Returns the maximum recorded duration, or `0.0` if no samples exist.
    #[must_use]
    pub fn max_ms(&self) -> f64 {
        if self.count == 0 { 0.0 } else { self.max_ms }
    }

    /// Returns the most recently recorded duration in milliseconds.
    #[must_use]
    pub fn last_ms(&self) -> f64 {
        self.last_ms
    }

    /// Returns the arithmetic mean duration in milliseconds, or `0.0` if empty.
    #[must_use]
    pub fn mean_ms(&self) -> f64 {
        if self.count == 0 {
            0.0
        } else {
            self.total_ms / (self.count as f64)
        }
    }

    /// Returns the number of recent samples currently retained for percentiles.
    #[must_use]
    pub fn retained_sample_count(&self) -> usize {
        self.samples.len()
    }

    /// Computes a nearest-rank percentile (`p` in `0.0..=100.0`) over the
    /// retained sample window. Returns `None` if no samples are retained.
    #[must_use]
    pub fn percentile_ms(&self, p: f64) -> Option<f64> {
        if self.samples.is_empty() {
            return None;
        }
        let clamped = if p.is_nan() {
            0.0
        } else {
            p.clamp(0.0, 100.0)
        };

        let mut sorted: Vec<f64> = self.samples.iter().copied().collect();
        sorted.sort_by(f64::total_cmp);

        let rank = ((clamped / 100.0) * (sorted.len() as f64)).ceil() as usize;
        let idx = rank.saturating_sub(1).min(sorted.len() - 1);
        sorted.get(idx).copied()
    }

    /// Produces a serializable snapshot of these timing statistics.
    #[must_use]
    pub fn to_snapshot(&self) -> TimingSnapshot {
        TimingSnapshot {
            count: self.count,
            total_ms: self.total_ms,
            min_ms: self.min_ms(),
            max_ms: self.max_ms(),
            mean_ms: self.mean_ms(),
            last_ms: self.last_ms,
            p50_ms: self.percentile_ms(50.0),
            p95_ms: self.percentile_ms(95.0),
            p99_ms: self.percentile_ms(99.0),
        }
    }
}

/// Serializable summary of timing statistics for a single metric.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimingSnapshot {
    /// Total number of recorded timing samples.
    pub count: u64,
    /// Sum of all recorded durations in milliseconds.
    pub total_ms: f64,
    /// Minimum recorded duration in milliseconds.
    pub min_ms: f64,
    /// Maximum recorded duration in milliseconds.
    pub max_ms: f64,
    /// Arithmetic mean duration in milliseconds.
    pub mean_ms: f64,
    /// Most recently recorded duration in milliseconds.
    pub last_ms: f64,
    /// 50th percentile over the retained sample window, if available.
    pub p50_ms: Option<f64>,
    /// 95th percentile over the retained sample window, if available.
    pub p95_ms: Option<f64>,
    /// 99th percentile over the retained sample window, if available.
    pub p99_ms: Option<f64>,
}

/// Serializable snapshot of the local telemetry collector state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelemetrySnapshot {
    /// Snapshot format version.
    pub schema_version: u32,
    /// Whether telemetry collection was enabled when the snapshot was taken.
    pub enabled: bool,
    /// Configured ring buffer capacity.
    pub ring_capacity: usize,
    /// Number of events evicted because the ring buffer was full (or had zero capacity).
    pub dropped_events: u64,
    /// Total number of events recorded since creation or last [`TelemetryCollector::clear`].
    pub total_events_recorded: u64,
    /// Monotonic event counters keyed by sanitized metric name.
    pub counters: BTreeMap<String, u64>,
    /// Aggregate timing statistics keyed by sanitized metric name.
    pub timings: BTreeMap<String, TimingSnapshot>,
    /// Retained ring buffer events ordered from oldest to newest.
    pub events: Vec<TelemetryEvent>,
}

/// Opt-in, privacy-safe local metrics collector with a bounded ring buffer.
#[derive(Debug, Clone)]
pub struct TelemetryCollector {
    config: TelemetryConfig,
    started_at: Instant,
    next_sequence: u64,
    total_events_recorded: u64,
    dropped_events: u64,
    events: VecDeque<TelemetryEvent>,
    counters: BTreeMap<String, u64>,
    timings: BTreeMap<String, TimingStats>,
}

impl Default for TelemetryCollector {
    fn default() -> Self {
        Self::new(TelemetryConfig::default())
    }
}

impl TelemetryCollector {
    /// Creates a new collector using the given configuration.
    #[must_use]
    pub fn new(config: TelemetryConfig) -> Self {
        let initial_cap = config.ring_capacity.min(DEFAULT_RING_CAPACITY);
        Self {
            config,
            started_at: Instant::now(),
            next_sequence: 1,
            total_events_recorded: 0,
            dropped_events: 0,
            events: VecDeque::with_capacity(initial_cap),
            counters: BTreeMap::new(),
            timings: BTreeMap::new(),
        }
    }

    /// Creates a collector that is opted out (disabled) with default capacities.
    #[must_use]
    pub fn disabled() -> Self {
        Self::new(TelemetryConfig::default())
    }

    /// Creates a collector that is opted in (enabled) with the given ring capacity.
    #[must_use]
    pub fn with_capacity(ring_capacity: usize) -> Self {
        Self::new(TelemetryConfig::opt_in().with_ring_capacity(ring_capacity))
    }

    /// Returns whether telemetry collection is currently enabled.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.config.enabled
    }

    /// Enables telemetry collection.
    pub fn enable(&mut self) {
        self.config.enabled = true;
    }

    /// Disables telemetry collection without discarding previously recorded data.
    pub fn disable(&mut self) {
        self.config.enabled = false;
    }

    /// Sets whether telemetry collection is enabled.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.config.enabled = enabled;
    }

    /// Returns the active configuration.
    #[must_use]
    pub fn config(&self) -> &TelemetryConfig {
        &self.config
    }

    /// Returns the configured ring buffer capacity.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.config.ring_capacity
    }

    /// Returns the number of events currently retained in the ring buffer.
    #[must_use]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// Returns `true` if no events are currently retained in the ring buffer.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Returns the number of events dropped due to ring buffer capacity limits.
    #[must_use]
    pub fn dropped_events(&self) -> u64 {
        self.dropped_events
    }

    /// Returns the total number of events recorded since creation or last clear.
    #[must_use]
    pub fn total_events_recorded(&self) -> u64 {
        self.total_events_recorded
    }

    /// Clears all buffered events, counters, and timing statistics while
    /// preserving the current configuration and opt-in state.
    pub fn clear(&mut self) {
        self.events.clear();
        self.counters.clear();
        self.timings.clear();
        self.total_events_recorded = 0;
        self.dropped_events = 0;
        self.next_sequence = 1;
    }

    /// Increments a named counter by `1`. No-op if collection is disabled.
    pub fn increment(&mut self, name: &str) {
        self.increment_by(name, 1);
    }

    /// Increments a named counter by `delta` and appends a counter event.
    /// No-op if collection is disabled.
    pub fn increment_by(&mut self, name: &str, delta: u64) {
        if !self.config.enabled {
            return;
        }
        let key = sanitize_key(name, self.config.max_key_len);
        let entry = self.counters.entry(key.clone()).or_insert(0);
        *entry = entry.saturating_add(delta);

        let timestamp_ms = self.elapsed_ms();
        self.push_event(EventKind::Counter, key, delta as f64, timestamp_ms);
    }

    /// Returns the current value for a named counter, or `0` if absent.
    #[must_use]
    pub fn counter(&self, name: &str) -> u64 {
        let key = sanitize_key(name, self.config.max_key_len);
        self.counters.get(&key).copied().unwrap_or(0)
    }

    /// Returns all recorded counters ordered by key.
    #[must_use]
    pub fn counters(&self) -> &BTreeMap<String, u64> {
        &self.counters
    }

    /// Records a timing measurement in milliseconds. No-op if disabled or if
    /// `duration_ms` is negative or non-finite.
    pub fn record_timing_ms(&mut self, name: &str, duration_ms: f64) {
        if !self.config.enabled || !duration_ms.is_finite() || duration_ms < 0.0 {
            return;
        }
        let key = sanitize_key(name, self.config.max_key_len);
        let sample_cap = self.config.timing_sample_capacity;
        self.timings
            .entry(key.clone())
            .or_insert_with(|| TimingStats::new(sample_cap))
            .record_ms(duration_ms);

        let timestamp_ms = self.elapsed_ms();
        self.push_event(EventKind::Timing, key, duration_ms, timestamp_ms);
    }

    /// Records a timing measurement from a [`Duration`]. No-op if disabled.
    pub fn record_duration(&mut self, name: &str, duration: Duration) {
        self.record_timing_ms(name, duration.as_secs_f64() * 1000.0);
    }

    /// Executes `f`, records its elapsed wall time when enabled, and returns
    /// its result.
    pub fn time_scope<R>(&mut self, name: &str, f: impl FnOnce() -> R) -> R {
        if !self.config.enabled {
            return f();
        }
        let start = Instant::now();
        let result = f();
        self.record_duration(name, start.elapsed());
        result
    }

    /// Returns timing statistics for a named metric, if recorded.
    #[must_use]
    pub fn timing(&self, name: &str) -> Option<&TimingStats> {
        let key = sanitize_key(name, self.config.max_key_len);
        self.timings.get(&key)
    }

    /// Returns all timing accumulators ordered by key.
    #[must_use]
    pub fn timings(&self) -> &BTreeMap<String, TimingStats> {
        &self.timings
    }

    /// Records an event using the collector's monotonic elapsed timestamp.
    /// No-op if collection is disabled or `value` is non-finite.
    pub fn record_event(&mut self, kind: EventKind, name: &str, value: f64) {
        let timestamp_ms = self.elapsed_ms();
        self.record_event_at(kind, name, value, timestamp_ms);
    }

    /// Records an event with an explicit caller-provided timestamp in
    /// milliseconds. No-op if collection is disabled or `value` is non-finite.
    pub fn record_event_at(&mut self, kind: EventKind, name: &str, value: f64, timestamp_ms: u64) {
        if !self.config.enabled || !value.is_finite() {
            return;
        }
        let key = sanitize_key(name, self.config.max_key_len);
        self.push_event(kind, key, value, timestamp_ms);
    }

    /// Iterates over retained events from oldest to newest.
    pub fn recent_events(&self) -> impl Iterator<Item = &TelemetryEvent> {
        self.events.iter()
    }

    /// Builds a serializable snapshot of the current telemetry state.
    #[must_use]
    pub fn snapshot(&self) -> TelemetrySnapshot {
        let timings = self
            .timings
            .iter()
            .map(|(k, v)| (k.clone(), v.to_snapshot()))
            .collect();

        TelemetrySnapshot {
            schema_version: SNAPSHOT_SCHEMA_VERSION,
            enabled: self.config.enabled,
            ring_capacity: self.config.ring_capacity,
            dropped_events: self.dropped_events,
            total_events_recorded: self.total_events_recorded,
            counters: self.counters.clone(),
            timings,
            events: self.events.iter().cloned().collect(),
        }
    }

    /// Exports the current snapshot as a compact JSON string.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(&self.snapshot())
    }

    /// Exports the current snapshot as a pretty-printed JSON string.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(&self.snapshot())
    }

    fn elapsed_ms(&self) -> u64 {
        let millis = self.started_at.elapsed().as_millis();
        u64::try_from(millis).unwrap_or(u64::MAX)
    }

    fn push_event(&mut self, kind: EventKind, name: String, value: f64, timestamp_ms: u64) {
        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.saturating_add(1);
        self.total_events_recorded = self.total_events_recorded.saturating_add(1);

        if self.config.ring_capacity == 0 {
            self.dropped_events = self.dropped_events.saturating_add(1);
            return;
        }

        if self.events.len() == self.config.ring_capacity {
            self.events.pop_front();
            self.dropped_events = self.dropped_events.saturating_add(1);
        }

        self.events.push_back(TelemetryEvent {
            sequence,
            timestamp_ms,
            kind,
            name,
            value,
        });
    }
}

/// Sanitizes a metric key so it stays bounded and free of control characters,
/// whitespace, or unexpected punctuation.
///
/// Only ASCII alphanumerics and `_`, `-`, `.`, `:`, `/` are preserved; all
/// other characters are replaced with `_`. Empty inputs map to `"unnamed"`.
#[must_use]
pub fn sanitize_key(input: &str, max_len: usize) -> String {
    let limit = max_len.max(1);
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return "unnamed".chars().take(limit).collect();
    }

    let mut out = String::with_capacity(trimmed.len().min(limit));
    for ch in trimmed.chars().take(limit) {
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | ':' | '/') {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_by_default_is_noop() {
        let mut collector = TelemetryCollector::default();
        assert!(!collector.is_enabled());

        collector.increment("app.launch");
        collector.increment_by("frames.rendered", 10);
        collector.record_timing_ms("frame.time", 16.6);
        collector.record_event(EventKind::Lifecycle, "startup", 1.0);

        assert!(collector.is_empty());
        assert_eq!(collector.total_events_recorded(), 0);
        assert_eq!(collector.dropped_events(), 0);
        assert_eq!(collector.counter("app.launch"), 0);
        assert!(collector.timing("frame.time").is_none());
    }

    #[test]
    fn opt_in_enable_disable_toggle_preserves_data() {
        let mut collector = TelemetryCollector::disabled();
        collector.enable();
        assert!(collector.is_enabled());
        collector.increment("ui.click");

        collector.disable();
        assert!(!collector.is_enabled());
        collector.increment("ui.click");

        assert_eq!(collector.counter("ui.click"), 1);
        assert_eq!(collector.len(), 1);
    }

    #[test]
    fn ring_buffer_overwrites_oldest_and_counts_drops() {
        let mut collector = TelemetryCollector::with_capacity(3);
        for i in 1..=5 {
            collector.record_event_at(EventKind::Custom, "tick", i as f64, i * 10);
        }

        assert_eq!(collector.len(), 3);
        assert_eq!(collector.total_events_recorded(), 5);
        assert_eq!(collector.dropped_events(), 2);

        let seqs: Vec<u64> = collector.recent_events().map(|e| e.sequence).collect();
        assert_eq!(seqs, vec![3, 4, 5]);

        let timestamps: Vec<u64> = collector.recent_events().map(|e| e.timestamp_ms).collect();
        assert_eq!(timestamps, vec![30, 40, 50]);
    }

    #[test]
    fn zero_capacity_ring_buffer_drops_events_but_keeps_aggregates() {
        let mut collector = TelemetryCollector::with_capacity(0);
        collector.increment_by("asset.load", 3);
        collector.record_timing_ms("asset.load.ms", 42.5);

        assert_eq!(collector.len(), 0);
        assert!(collector.is_empty());
        assert_eq!(collector.total_events_recorded(), 2);
        assert_eq!(collector.dropped_events(), 2);
        assert_eq!(collector.counter("asset.load"), 3);
        assert_eq!(collector.timing("asset.load.ms").unwrap().count(), 1);
    }

    #[test]
    fn timing_stats_aggregates_and_percentiles() {
        let mut stats = TimingStats::new(10);
        for sample in [10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0, 90.0, 100.0] {
            stats.record_ms(sample);
        }

        assert_eq!(stats.count(), 10);
        assert_eq!(stats.min_ms(), 10.0);
        assert_eq!(stats.max_ms(), 100.0);
        assert_eq!(stats.last_ms(), 100.0);
        assert!((stats.mean_ms() - 55.0).abs() < 1e-9);
        assert_eq!(stats.percentile_ms(50.0), Some(50.0));
        assert_eq!(stats.percentile_ms(95.0), Some(100.0));
        assert_eq!(stats.percentile_ms(0.0), Some(10.0));
        assert_eq!(stats.percentile_ms(100.0), Some(100.0));
    }

    #[test]
    fn timing_stats_ignores_invalid_values_and_handles_empty() {
        let mut stats = TimingStats::new(4);
        assert_eq!(stats.mean_ms(), 0.0);
        assert_eq!(stats.min_ms(), 0.0);
        assert_eq!(stats.max_ms(), 0.0);
        assert_eq!(stats.percentile_ms(50.0), None);

        stats.record_ms(-5.0);
        stats.record_ms(f64::NAN);
        stats.record_ms(f64::INFINITY);
        stats.record_ms(f64::NEG_INFINITY);
        assert_eq!(stats.count(), 0);

        stats.record_ms(12.5);
        assert_eq!(stats.count(), 1);
        assert_eq!(stats.min_ms(), 12.5);
        assert_eq!(stats.max_ms(), 12.5);
        assert_eq!(stats.mean_ms(), 12.5);
        assert_eq!(stats.percentile_ms(f64::NAN), Some(12.5));
    }

    #[test]
    fn timing_sample_window_is_bounded() {
        let mut stats = TimingStats::new(3);
        for v in [1.0, 2.0, 3.0, 100.0, 200.0, 300.0] {
            stats.record_ms(v);
        }

        assert_eq!(stats.count(), 6);
        assert_eq!(stats.retained_sample_count(), 3);
        assert_eq!(stats.min_ms(), 1.0);
        assert_eq!(stats.max_ms(), 300.0);
        assert_eq!(stats.percentile_ms(50.0), Some(200.0));
    }

    #[test]
    fn time_scope_records_when_enabled_and_returns_value() {
        let mut collector = TelemetryCollector::with_capacity(8);
        let value = collector.time_scope("compute.answer", || 42);
        assert_eq!(value, 42);
        assert_eq!(collector.timing("compute.answer").unwrap().count(), 1);

        collector.disable();
        let value2 = collector.time_scope("compute.answer", || 99);
        assert_eq!(value2, 99);
        assert_eq!(collector.timing("compute.answer").unwrap().count(), 1);
    }

    #[test]
    fn sanitize_key_strips_unsafe_chars_and_bounds_length() {
        assert_eq!(sanitize_key("  ", 16), "unnamed");
        assert_eq!(
            sanitize_key("ui.button/click:primary-1", 64),
            "ui.button/click:primary-1"
        );
        assert_eq!(
            sanitize_key("user email@example.com\n\t", 64),
            "user_email_example.com"
        );
        assert_eq!(sanitize_key("abcdefghij", 4), "abcd");
        assert_eq!(sanitize_key("   ", 0), "u");
    }

    #[test]
    fn counter_and_event_filtering_reject_non_finite_values() {
        let mut collector = TelemetryCollector::with_capacity(8);
        collector.record_event(EventKind::Custom, "bad_nan", f64::NAN);
        collector.record_event(EventKind::Custom, "bad_inf", f64::INFINITY);
        collector.record_timing_ms("bad_neg", -1.0);

        assert!(collector.is_empty());
        assert_eq!(collector.total_events_recorded(), 0);
        assert!(collector.timings().is_empty());
    }

    #[test]
    fn clear_resets_state_but_keeps_opt_in_flag() {
        let mut collector = TelemetryCollector::with_capacity(4);
        collector.increment("starts");
        collector.record_timing_ms("boot", 100.0);
        collector.record_event(EventKind::Lifecycle, "ready", 1.0);
        collector.clear();

        assert!(collector.is_enabled());
        assert!(collector.is_empty());
        assert_eq!(collector.total_events_recorded(), 0);
        assert_eq!(collector.dropped_events(), 0);
        assert!(collector.counters().is_empty());
        assert!(collector.timings().is_empty());

        collector.record_event(EventKind::Lifecycle, "after_clear", 1.0);
        assert_eq!(collector.recent_events().next().unwrap().sequence, 1);
    }

    #[test]
    fn json_snapshot_round_trips_accurately() {
        let mut collector = TelemetryCollector::with_capacity(4);
        collector.increment_by("project.open", 2);
        collector.record_duration("shader.compile", Duration::from_millis(25));
        collector.record_event_at(EventKind::Lifecycle, "hub.ready", 1.0, 123);

        let json = collector.to_json().expect("compact json export should succeed");
        let pretty = collector
            .to_json_pretty()
            .expect("pretty json export should succeed");
        assert!(pretty.contains('\n'));

        let decoded: TelemetrySnapshot =
            serde_json::from_str(&json).expect("snapshot json should deserialize");
        let expected = collector.snapshot();
        assert_eq!(decoded, expected);
        assert_eq!(decoded.schema_version, SNAPSHOT_SCHEMA_VERSION);
        assert!(decoded.enabled);
        assert_eq!(decoded.ring_capacity, 4);
        assert_eq!(decoded.counters.get("project.open"), Some(&2));
        assert_eq!(decoded.timings.get("shader.compile").unwrap().count, 1);
        assert_eq!(decoded.events.len(), 3);
    }
}
