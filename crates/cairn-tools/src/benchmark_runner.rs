//! Deterministic headless benchmark runner.
//!
//! Provides warmup/measured frame accounting, frame-time and FPS statistics
//! (including percentiles and 1% / 0.1% lows), regression threshold checks
//! against a baseline report, and JSON/CSV report serialization.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::{Duration, Instant};

/// Errors produced while configuring, running, or serializing a benchmark.
#[derive(Debug)]
pub enum BenchmarkError {
    /// The benchmark configuration is invalid.
    InvalidConfig(String),
    /// A recorded frame sample is negative, NaN, or infinite.
    InvalidSample(String),
    /// Attempted to finalize a report before any measured frames were recorded.
    NoSamples,
    /// Failed to serialize or deserialize a JSON report.
    Serialization(serde_json::Error),
}

impl fmt::Display for BenchmarkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(msg) => write!(f, "invalid benchmark config: {msg}"),
            Self::InvalidSample(msg) => write!(f, "invalid benchmark sample: {msg}"),
            Self::NoSamples => write!(f, "no measured benchmark frames recorded"),
            Self::Serialization(err) => write!(f, "benchmark serialization error: {err}"),
        }
    }
}

impl std::error::Error for BenchmarkError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Serialization(err) => Some(err),
            _ => None,
        }
    }
}

impl From<serde_json::Error> for BenchmarkError {
    fn from(err: serde_json::Error) -> Self {
        Self::Serialization(err)
    }
}

/// Current execution phase of a [`BenchmarkRunner`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FramePhase {
    /// Frames executed to warm caches/pipelines; excluded from statistics.
    Warmup,
    /// Frames recorded and included in statistics and reports.
    Measured,
    /// All configured warmup and measured frames have completed.
    Complete,
}

/// Configuration for a headless benchmark run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchmarkConfig {
    /// Human-readable benchmark name.
    pub name: String,
    /// Number of warmup frames to discard before measuring.
    pub warmup_frames: u64,
    /// Number of measured frames to capture.
    pub measured_frames: u64,
    /// Deterministic fixed timestep delta in seconds passed to step callbacks.
    pub fixed_dt_secs: f64,
    /// Deterministic seed recorded in the report for reproducibility.
    pub seed: u64,
    /// Optional target FPS used to compute over-budget frame counts.
    pub target_fps: Option<f64>,
    /// Arbitrary sorted metadata tags (e.g., scene, platform, commit).
    pub tags: BTreeMap<String, String>,
}

impl Default for BenchmarkConfig {
    fn default() -> Self {
        Self {
            name: "unnamed_benchmark".to_string(),
            warmup_frames: 60,
            measured_frames: 300,
            fixed_dt_secs: 1.0 / 60.0,
            seed: 0,
            target_fps: Some(60.0),
            tags: BTreeMap::new(),
        }
    }
}

impl BenchmarkConfig {
    /// Creates a new configuration with the given benchmark name and default timings.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    /// Sets the number of warmup frames.
    pub fn with_warmup(mut self, warmup_frames: u64) -> Self {
        self.warmup_frames = warmup_frames;
        self
    }

    /// Sets the number of measured frames.
    pub fn with_measured(mut self, measured_frames: u64) -> Self {
        self.measured_frames = measured_frames;
        self
    }

    /// Sets the deterministic fixed timestep delta in seconds.
    pub fn with_fixed_dt(mut self, fixed_dt_secs: f64) -> Self {
        self.fixed_dt_secs = fixed_dt_secs;
        self
    }

    /// Sets the deterministic seed recorded with the benchmark report.
    pub fn with_seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }

    /// Sets or clears the target FPS budget.
    pub fn with_target_fps(mut self, target_fps: Option<f64>) -> Self {
        self.target_fps = target_fps;
        self
    }

    /// Adds a metadata tag to the benchmark configuration.
    pub fn with_tag(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.tags.insert(key.into(), value.into());
        self
    }

    /// Validates that configuration values are finite and within sensible bounds.
    pub fn validate(&self) -> Result<(), BenchmarkError> {
        if self.name.trim().is_empty() {
            return Err(BenchmarkError::InvalidConfig(
                "name must not be empty".to_string(),
            ));
        }
        if self.measured_frames == 0 {
            return Err(BenchmarkError::InvalidConfig(
                "measured_frames must be greater than 0".to_string(),
            ));
        }
        if !self.fixed_dt_secs.is_finite() || self.fixed_dt_secs <= 0.0 {
            return Err(BenchmarkError::InvalidConfig(
                "fixed_dt_secs must be finite and greater than 0".to_string(),
            ));
        }
        if let Some(fps) = self.target_fps
            && (!fps.is_finite() || fps <= 0.0)
        {
            return Err(BenchmarkError::InvalidConfig(
                "target_fps must be finite and greater than 0".to_string(),
            ));
        }
        Ok(())
    }
}

/// A single recorded benchmark frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameSample {
    /// Zero-based measured frame index.
    pub frame_index: u64,
    /// Phase in which the sample was recorded.
    pub phase: FramePhase,
    /// Frame duration in milliseconds.
    pub frame_time_ms: f64,
    /// Accumulated deterministic simulation time in seconds at this frame.
    pub sim_time_secs: f64,
    /// Optional per-frame numeric counters (e.g., entity count, draw calls).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub counters: BTreeMap<String, f64>,
}

/// Aggregate statistics for a custom numeric frame counter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CounterStats {
    /// Number of measured frames that reported this counter.
    pub sample_count: usize,
    /// Minimum observed value.
    pub min: f64,
    /// Maximum observed value.
    pub max: f64,
    /// Arithmetic mean of observed values.
    pub mean: f64,
    /// Sum of all observed values.
    pub total: f64,
}

/// Summary frame-time and FPS statistics computed over measured frames.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameStats {
    /// Total number of measured samples included.
    pub sample_count: usize,
    /// Total measured frame time in milliseconds.
    pub total_time_ms: f64,
    /// Fastest measured frame time in milliseconds.
    pub min_ms: f64,
    /// Slowest measured frame time in milliseconds.
    pub max_ms: f64,
    /// Arithmetic mean frame time in milliseconds.
    pub mean_ms: f64,
    /// Population standard deviation of frame times in milliseconds.
    pub std_dev_ms: f64,
    /// 50th percentile (median) frame time in milliseconds.
    pub p50_ms: f64,
    /// 90th percentile frame time in milliseconds.
    pub p90_ms: f64,
    /// 95th percentile frame time in milliseconds.
    pub p95_ms: f64,
    /// 99th percentile frame time in milliseconds.
    pub p99_ms: f64,
    /// 99.9th percentile frame time in milliseconds.
    pub p99_9_ms: f64,
    /// Average FPS computed from `mean_ms` (`1000 / mean_ms`, or `0.0` if `mean_ms == 0`).
    pub avg_fps: f64,
    /// Minimum FPS computed from `max_ms`.
    pub min_fps: f64,
    /// Maximum FPS computed from `min_ms`.
    pub max_fps: f64,
    /// Average FPS across the slowest 1% of frames (minimum 1 frame).
    pub one_percent_low_fps: f64,
    /// Average FPS across the slowest 0.1% of frames (minimum 1 frame).
    pub zero_point_one_percent_low_fps: f64,
    /// Frame budget in milliseconds derived from `target_fps`, if configured.
    pub budget_ms: Option<f64>,
    /// Number of measured frames exceeding `budget_ms`.
    pub over_budget_frames: u64,
    /// Fraction `[0.0, 1.0]` of measured frames exceeding `budget_ms`.
    pub over_budget_ratio: f64,
}

impl FrameStats {
    /// Computes frame statistics from a slice of [`FrameSample`] entries.
    pub fn from_samples(
        samples: &[FrameSample],
        target_fps: Option<f64>,
    ) -> Result<Self, BenchmarkError> {
        if samples.is_empty() {
            return Err(BenchmarkError::NoSamples);
        }

        let mut times: Vec<f64> = Vec::with_capacity(samples.len());
        let mut total_time_ms = 0.0_f64;

        for sample in samples {
            validate_frame_time_ms(sample.frame_time_ms)?;
            times.push(sample.frame_time_ms);
            total_time_ms += sample.frame_time_ms;
        }

        times.sort_by(f64::total_cmp);

        let n = times.len();
        let min_ms = times[0];
        let max_ms = times[n - 1];
        let mean_ms = total_time_ms / n as f64;

        let variance = times
            .iter()
            .map(|t| {
                let diff = t - mean_ms;
                diff * diff
            })
            .sum::<f64>()
            / n as f64;
        let std_dev_ms = variance.sqrt();

        let p50_ms = percentile_sorted(&times, 50.0);
        let p90_ms = percentile_sorted(&times, 90.0);
        let p95_ms = percentile_sorted(&times, 95.0);
        let p99_ms = percentile_sorted(&times, 99.0);
        let p99_9_ms = percentile_sorted(&times, 99.9);

        let avg_fps = ms_to_fps(mean_ms);
        let min_fps = ms_to_fps(max_ms);
        let max_fps = ms_to_fps(min_ms);

        let one_pct_count = ((n as f64) * 0.01).ceil().max(1.0) as usize;
        let one_pct_mean_ms = mean_slice(&times[n.saturating_sub(one_pct_count)..]);
        let one_percent_low_fps = ms_to_fps(one_pct_mean_ms);

        let zero_point_one_pct_count = ((n as f64) * 0.001).ceil().max(1.0) as usize;
        let zero_point_one_pct_mean_ms =
            mean_slice(&times[n.saturating_sub(zero_point_one_pct_count)..]);
        let zero_point_one_percent_low_fps = ms_to_fps(zero_point_one_pct_mean_ms);

        let budget_ms = target_fps.map(|fps| 1000.0 / fps);
        let over_budget_frames = match budget_ms {
            Some(budget) => times.iter().filter(|&&t| t > budget).count() as u64,
            None => 0,
        };
        let over_budget_ratio = over_budget_frames as f64 / n as f64;

        Ok(Self {
            sample_count: n,
            total_time_ms,
            min_ms,
            max_ms,
            mean_ms,
            std_dev_ms,
            p50_ms,
            p90_ms,
            p95_ms,
            p99_ms,
            p99_9_ms,
            avg_fps,
            min_fps,
            max_fps,
            one_percent_low_fps,
            zero_point_one_percent_low_fps,
            budget_ms,
            over_budget_frames,
            over_budget_ratio,
        })
    }
}

/// Thresholds controlling regression detection between a baseline and candidate run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegressionThresholds {
    /// Maximum allowed percentage increase in mean frame time.
    pub max_mean_ms_increase_pct: f64,
    /// Maximum allowed percentage increase in P95 frame time.
    pub max_p95_ms_increase_pct: f64,
    /// Maximum allowed percentage increase in P99 frame time.
    pub max_p99_ms_increase_pct: f64,
    /// Maximum allowed percentage drop in average FPS.
    pub max_fps_drop_pct: f64,
    /// Maximum allowed percentage drop in 1% low FPS.
    pub max_one_percent_low_drop_pct: f64,
    /// Minimum absolute frame-time increase (ms) required before flagging a frame-time regression.
    pub min_absolute_delta_ms: f64,
}

impl Default for RegressionThresholds {
    fn default() -> Self {
        Self {
            max_mean_ms_increase_pct: 5.0,
            max_p95_ms_increase_pct: 10.0,
            max_p99_ms_increase_pct: 15.0,
            max_fps_drop_pct: 5.0,
            max_one_percent_low_drop_pct: 10.0,
            min_absolute_delta_ms: 0.05,
        }
    }
}

/// Comparison result for a single benchmark metric.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetricDelta {
    /// Metric name (e.g., `mean_ms`, `avg_fps`).
    pub metric: String,
    /// Baseline value.
    pub baseline: f64,
    /// Candidate value.
    pub candidate: f64,
    /// `candidate - baseline`.
    pub absolute_delta: f64,
    /// Percentage change relative to baseline (`0.0` if baseline is `0.0`).
    pub percent_delta: f64,
    /// Threshold percentage used for the regression check.
    pub threshold_pct: f64,
    /// Whether this metric breached its regression threshold.
    pub regressed: bool,
}

/// Result of comparing candidate statistics against a baseline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegressionCheck {
    /// `true` when no tracked metric regressed.
    pub passed: bool,
    /// Per-metric comparison entries.
    pub deltas: Vec<MetricDelta>,
    /// Concise human-readable summary of the check.
    pub summary: String,
}

impl RegressionCheck {
    /// Evaluates candidate frame statistics against a baseline using the supplied thresholds.
    pub fn evaluate(
        baseline: &FrameStats,
        candidate: &FrameStats,
        thresholds: &RegressionThresholds,
    ) -> Self {
        let deltas = vec![
            check_higher_is_worse(
                "mean_ms",
                baseline.mean_ms,
                candidate.mean_ms,
                thresholds.max_mean_ms_increase_pct,
                thresholds.min_absolute_delta_ms,
            ),
            check_higher_is_worse(
                "p95_ms",
                baseline.p95_ms,
                candidate.p95_ms,
                thresholds.max_p95_ms_increase_pct,
                thresholds.min_absolute_delta_ms,
            ),
            check_higher_is_worse(
                "p99_ms",
                baseline.p99_ms,
                candidate.p99_ms,
                thresholds.max_p99_ms_increase_pct,
                thresholds.min_absolute_delta_ms,
            ),
            check_lower_is_worse(
                "avg_fps",
                baseline.avg_fps,
                candidate.avg_fps,
                thresholds.max_fps_drop_pct,
            ),
            check_lower_is_worse(
                "one_percent_low_fps",
                baseline.one_percent_low_fps,
                candidate.one_percent_low_fps,
                thresholds.max_one_percent_low_drop_pct,
            ),
        ];

        let regressed_names: Vec<&str> = deltas
            .iter()
            .filter(|d| d.regressed)
            .map(|d| d.metric.as_str())
            .collect();
        let passed = regressed_names.is_empty();
        let summary = if passed {
            "PASS: no benchmark regressions detected".to_string()
        } else {
            format!("FAIL: regressions in [{}]", regressed_names.join(", "))
        };

        Self {
            passed,
            deltas,
            summary,
        }
    }
}

/// Complete report emitted by a finished [`BenchmarkRunner`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchmarkReport {
    /// Benchmark name.
    pub name: String,
    /// Deterministic seed used for the run.
    pub seed: u64,
    /// Deterministic fixed timestep delta in seconds.
    pub fixed_dt_secs: f64,
    /// Number of warmup frames completed.
    pub warmup_frames: u64,
    /// Number of measured frames recorded.
    pub measured_frames: u64,
    /// Metadata tags copied from the configuration.
    pub tags: BTreeMap<String, String>,
    /// Computed frame-time and FPS statistics.
    pub stats: FrameStats,
    /// Aggregate statistics for any recorded per-frame counters.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub counters: BTreeMap<String, CounterStats>,
    /// All measured frame samples in execution order.
    pub samples: Vec<FrameSample>,
}

impl BenchmarkReport {
    /// Compares this report (candidate) against a baseline report.
    pub fn compare_against(
        &self,
        baseline: &BenchmarkReport,
        thresholds: &RegressionThresholds,
    ) -> RegressionCheck {
        RegressionCheck::evaluate(&baseline.stats, &self.stats, thresholds)
    }

    /// Serializes the report as compact JSON.
    pub fn to_json(&self) -> Result<String, BenchmarkError> {
        Ok(serde_json::to_string(self)?)
    }

    /// Serializes the report as pretty-printed JSON.
    pub fn to_json_pretty(&self) -> Result<String, BenchmarkError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Deserializes a report from a JSON string.
    pub fn from_json(json: &str) -> Result<Self, BenchmarkError> {
        Ok(serde_json::from_str(json)?)
    }

    /// Exports all measured samples as CSV with deterministic column ordering.
    pub fn to_csv(&self) -> String {
        let mut counter_keys: BTreeSet<&str> = BTreeSet::new();
        for sample in &self.samples {
            for key in sample.counters.keys() {
                counter_keys.insert(key.as_str());
            }
        }
        let sorted_keys: Vec<&str> = counter_keys.into_iter().collect();

        let mut out = String::new();
        out.push_str("name,frame_index,phase,frame_time_ms,sim_time_secs");
        for key in &sorted_keys {
            out.push(',');
            out.push_str(&csv_escape(key));
        }
        out.push('\n');

        let escaped_name = csv_escape(&self.name);
        for sample in &self.samples {
            let phase_str = match sample.phase {
                FramePhase::Warmup => "warmup",
                FramePhase::Measured => "measured",
                FramePhase::Complete => "complete",
            };
            out.push_str(&format!(
                "{},{},{},{:.6},{:.6}",
                escaped_name,
                sample.frame_index,
                phase_str,
                sample.frame_time_ms,
                sample.sim_time_secs
            ));
            for key in &sorted_keys {
                out.push(',');
                if let Some(value) = sample.counters.get(*key) {
                    out.push_str(&format!("{value:.6}"));
                }
            }
            out.push('\n');
        }

        out
    }

    /// Exports a single-row summary CSV suitable for longitudinal tracking in CI.
    pub fn to_summary_csv(&self) -> String {
        let s = &self.stats;
        let mut out = String::new();
        out.push_str(
            "name,seed,warmup_frames,measured_frames,mean_ms,min_ms,max_ms,std_dev_ms,p50_ms,p90_ms,p95_ms,p99_ms,p99_9_ms,avg_fps,min_fps,max_fps,one_percent_low_fps,zero_point_one_percent_low_fps,over_budget_frames,over_budget_ratio\n",
        );
        out.push_str(&format!(
            "{},{},{},{},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6},{},{:.6}\n",
            csv_escape(&self.name),
            self.seed,
            self.warmup_frames,
            self.measured_frames,
            s.mean_ms,
            s.min_ms,
            s.max_ms,
            s.std_dev_ms,
            s.p50_ms,
            s.p90_ms,
            s.p95_ms,
            s.p99_ms,
            s.p99_9_ms,
            s.avg_fps,
            s.min_fps,
            s.max_fps,
            s.one_percent_low_fps,
            s.zero_point_one_percent_low_fps,
            s.over_budget_frames,
            s.over_budget_ratio,
        ));
        out
    }
}

/// Deterministic headless benchmark runner with warmup/measured frame accounting.
#[derive(Debug, Clone)]
pub struct BenchmarkRunner {
    config: BenchmarkConfig,
    warmup_completed: u64,
    measured_samples: Vec<FrameSample>,
    sim_time_secs: f64,
    total_frames_recorded: u64,
}

impl BenchmarkRunner {
    /// Creates a new runner after validating `config`.
    pub fn new(config: BenchmarkConfig) -> Result<Self, BenchmarkError> {
        config.validate()?;
        let capacity = config.measured_frames.min(100_000) as usize;
        Ok(Self {
            config,
            warmup_completed: 0,
            measured_samples: Vec::with_capacity(capacity),
            sim_time_secs: 0.0,
            total_frames_recorded: 0,
        })
    }

    /// Returns a reference to the runner's configuration.
    pub fn config(&self) -> &BenchmarkConfig {
        &self.config
    }

    /// Returns the current phase of the benchmark run.
    pub fn phase(&self) -> FramePhase {
        if self.warmup_completed < self.config.warmup_frames {
            FramePhase::Warmup
        } else if (self.measured_samples.len() as u64) < self.config.measured_frames {
            FramePhase::Measured
        } else {
            FramePhase::Complete
        }
    }

    /// Returns `true` when all warmup and measured frames have completed.
    pub fn is_complete(&self) -> bool {
        self.phase() == FramePhase::Complete
    }

    /// Returns the number of warmup frames completed so far.
    pub fn warmup_completed(&self) -> u64 {
        self.warmup_completed
    }

    /// Returns the number of measured samples recorded so far.
    pub fn measured_count(&self) -> usize {
        self.measured_samples.len()
    }

    /// Returns the total number of frames processed (warmup + measured).
    pub fn total_frames_recorded(&self) -> u64 {
        self.total_frames_recorded
    }

    /// Returns the accumulated deterministic simulation time in seconds.
    pub fn sim_time_secs(&self) -> f64 {
        self.sim_time_secs
    }

    /// Returns a slice of the measured samples recorded so far.
    pub fn samples(&self) -> &[FrameSample] {
        &self.measured_samples
    }

    /// Resets recorded samples and counters while keeping the configuration.
    pub fn reset(&mut self) {
        self.warmup_completed = 0;
        self.measured_samples.clear();
        self.sim_time_secs = 0.0;
        self.total_frames_recorded = 0;
    }

    /// Records a single frame duration in milliseconds and returns the new phase.
    ///
    /// Frames recorded after [`FramePhase::Complete`] are ignored and return
    /// [`FramePhase::Complete`].
    pub fn record_frame_ms(&mut self, frame_time_ms: f64) -> Result<FramePhase, BenchmarkError> {
        self.record_frame_ms_with_counters(frame_time_ms, BTreeMap::new())
    }

    /// Records a single [`Duration`] frame sample and returns the new phase.
    pub fn record_frame_duration(
        &mut self,
        duration: Duration,
    ) -> Result<FramePhase, BenchmarkError> {
        self.record_frame_ms(duration.as_secs_f64() * 1000.0)
    }

    /// Records a frame duration in milliseconds along with custom numeric counters.
    pub fn record_frame_ms_with_counters(
        &mut self,
        frame_time_ms: f64,
        counters: BTreeMap<String, f64>,
    ) -> Result<FramePhase, BenchmarkError> {
        validate_frame_time_ms(frame_time_ms)?;
        for (k, v) in &counters {
            if !v.is_finite() {
                return Err(BenchmarkError::InvalidSample(format!(
                    "counter '{k}' must be finite, got {v}"
                )));
            }
        }

        match self.phase() {
            FramePhase::Warmup => {
                self.warmup_completed += 1;
                self.total_frames_recorded += 1;
                self.sim_time_secs += self.config.fixed_dt_secs;
            }
            FramePhase::Measured => {
                let frame_index = self.measured_samples.len() as u64;
                self.total_frames_recorded += 1;
                self.sim_time_secs += self.config.fixed_dt_secs;
                self.measured_samples.push(FrameSample {
                    frame_index,
                    phase: FramePhase::Measured,
                    frame_time_ms,
                    sim_time_secs: self.sim_time_secs,
                    counters,
                });
            }
            FramePhase::Complete => {}
        }

        Ok(self.phase())
    }

    /// Runs the full benchmark using a deterministic step callback returning frame time in ms.
    ///
    /// The callback receives `(frame_index, fixed_dt_secs, current_phase)`.
    pub fn run_deterministic<F>(&mut self, mut step: F) -> Result<BenchmarkReport, BenchmarkError>
    where
        F: FnMut(u64, f64, FramePhase) -> f64,
    {
        self.reset();
        let dt = self.config.fixed_dt_secs;

        while !self.is_complete() {
            let current_phase = self.phase();
            let frame_idx = self.total_frames_recorded;
            let frame_ms = step(frame_idx, dt, current_phase);
            self.record_frame_ms(frame_ms)?;
        }

        self.finish()
    }

    /// Runs the full benchmark while timing each frame callback with a monotonic clock.
    pub fn run_measured<F>(&mut self, mut step: F) -> Result<BenchmarkReport, BenchmarkError>
    where
        F: FnMut(u64, f64, FramePhase),
    {
        self.reset();
        let dt = self.config.fixed_dt_secs;

        while !self.is_complete() {
            let current_phase = self.phase();
            let frame_idx = self.total_frames_recorded;
            let start = Instant::now();
            step(frame_idx, dt, current_phase);
            let elapsed = start.elapsed();
            self.record_frame_duration(elapsed)?;
        }

        self.finish()
    }

    /// Builds a [`BenchmarkReport`] from the measured samples recorded so far.
    pub fn finish(&self) -> Result<BenchmarkReport, BenchmarkError> {
        let stats = FrameStats::from_samples(&self.measured_samples, self.config.target_fps)?;
        let counters = aggregate_counters(&self.measured_samples);

        Ok(BenchmarkReport {
            name: self.config.name.clone(),
            seed: self.config.seed,
            fixed_dt_secs: self.config.fixed_dt_secs,
            warmup_frames: self.warmup_completed,
            measured_frames: self.measured_samples.len() as u64,
            tags: self.config.tags.clone(),
            stats,
            counters,
            samples: self.measured_samples.clone(),
        })
    }
}

fn validate_frame_time_ms(frame_time_ms: f64) -> Result<(), BenchmarkError> {
    if !frame_time_ms.is_finite() || frame_time_ms < 0.0 {
        return Err(BenchmarkError::InvalidSample(format!(
            "frame_time_ms must be finite and >= 0.0, got {frame_time_ms}"
        )));
    }
    Ok(())
}

fn ms_to_fps(ms: f64) -> f64 {
    if ms > 0.0 { 1000.0 / ms } else { 0.0 }
}

fn mean_slice(values: &[f64]) -> f64 {
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    }
}

/// Computes a linearly interpolated percentile from a non-empty ascending slice.
fn percentile_sorted(sorted: &[f64], percentile: f64) -> f64 {
    debug_assert!(!sorted.is_empty());
    if sorted.len() == 1 {
        return sorted[0];
    }
    let p = percentile.clamp(0.0, 100.0) / 100.0;
    let rank = p * (sorted.len() - 1) as f64;
    let low = rank.floor() as usize;
    let high = rank.ceil() as usize;
    if low == high {
        sorted[low]
    } else {
        let weight = rank - low as f64;
        sorted[low] + (sorted[high] - sorted[low]) * weight
    }
}

fn aggregate_counters(samples: &[FrameSample]) -> BTreeMap<String, CounterStats> {
    let mut accum: BTreeMap<String, (usize, f64, f64, f64)> = BTreeMap::new();
    for sample in samples {
        for (key, &val) in &sample.counters {
            accum
                .entry(key.clone())
                .and_modify(|(count, min, max, total)| {
                    *count += 1;
                    *min = min.min(val);
                    *max = max.max(val);
                    *total += val;
                })
                .or_insert((1, val, val, val));
        }
    }

    accum
        .into_iter()
        .map(|(k, (sample_count, min, max, total))| {
            let mean = total / sample_count as f64;
            (
                k,
                CounterStats {
                    sample_count,
                    min,
                    max,
                    mean,
                    total,
                },
            )
        })
        .collect()
}

fn check_higher_is_worse(
    metric: &str,
    baseline: f64,
    candidate: f64,
    threshold_pct: f64,
    min_absolute_delta_ms: f64,
) -> MetricDelta {
    let absolute_delta = candidate - baseline;
    let percent_delta = if baseline > 0.0 {
        (absolute_delta / baseline) * 100.0
    } else {
        0.0
    };
    let regressed = absolute_delta > min_absolute_delta_ms && percent_delta > threshold_pct;
    MetricDelta {
        metric: metric.to_string(),
        baseline,
        candidate,
        absolute_delta,
        percent_delta,
        threshold_pct,
        regressed,
    }
}

fn check_lower_is_worse(
    metric: &str,
    baseline: f64,
    candidate: f64,
    threshold_pct: f64,
) -> MetricDelta {
    let absolute_delta = candidate - baseline;
    let percent_delta = if baseline > 0.0 {
        (absolute_delta / baseline) * 100.0
    } else {
        0.0
    };
    let drop_pct = -percent_delta;
    let regressed = drop_pct > threshold_pct;
    MetricDelta {
        metric: metric.to_string(),
        baseline,
        candidate,
        absolute_delta,
        percent_delta,
        threshold_pct,
        regressed,
    }
}

fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn config_validation_rejects_invalid_values() {
        let empty = BenchmarkConfig::new("   ");
        assert!(matches!(
            empty.validate(),
            Err(BenchmarkError::InvalidConfig(_))
        ));

        let zero_measured = BenchmarkConfig::new("ok").with_measured(0);
        assert!(matches!(
            zero_measured.validate(),
            Err(BenchmarkError::InvalidConfig(_))
        ));

        let bad_dt = BenchmarkConfig::new("ok").with_fixed_dt(0.0);
        assert!(matches!(
            bad_dt.validate(),
            Err(BenchmarkError::InvalidConfig(_))
        ));

        let nan_dt = BenchmarkConfig::new("ok").with_fixed_dt(f64::NAN);
        assert!(matches!(
            nan_dt.validate(),
            Err(BenchmarkError::InvalidConfig(_))
        ));

        let bad_fps = BenchmarkConfig::new("ok").with_target_fps(Some(-10.0));
        assert!(matches!(
            bad_fps.validate(),
            Err(BenchmarkError::InvalidConfig(_))
        ));

        let valid = BenchmarkConfig::new("valid")
            .with_warmup(0)
            .with_measured(10)
            .with_target_fps(None);
        assert!(valid.validate().is_ok());
    }

    #[test]
    fn warmup_and_measured_phase_accounting() {
        let cfg = BenchmarkConfig::new("phases")
            .with_warmup(3)
            .with_measured(4)
            .with_fixed_dt(0.01);
        let mut runner = BenchmarkRunner::new(cfg).expect("valid config");

        assert_eq!(runner.phase(), FramePhase::Warmup);
        assert_eq!(runner.record_frame_ms(50.0).unwrap(), FramePhase::Warmup);
        assert_eq!(runner.record_frame_ms(50.0).unwrap(), FramePhase::Warmup);
        assert_eq!(runner.record_frame_ms(50.0).unwrap(), FramePhase::Measured);
        assert_eq!(runner.warmup_completed(), 3);
        assert_eq!(runner.measured_count(), 0);

        for i in 1..=3 {
            assert_eq!(runner.record_frame_ms(10.0).unwrap(), FramePhase::Measured);
            assert_eq!(runner.measured_count(), i);
        }
        assert_eq!(runner.record_frame_ms(20.0).unwrap(), FramePhase::Complete);
        assert!(runner.is_complete());

        // Extra frames after completion are ignored.
        assert_eq!(runner.record_frame_ms(999.0).unwrap(), FramePhase::Complete);
        assert_eq!(runner.measured_count(), 4);
        assert_eq!(runner.total_frames_recorded(), 7);
        assert!(approx_eq(runner.sim_time_secs(), 0.07, 1e-9));

        let report = runner.finish().expect("report");
        assert_eq!(report.warmup_frames, 3);
        assert_eq!(report.measured_frames, 4);
        // Warmup 50ms spikes must not pollute stats.
        assert!(approx_eq(report.stats.min_ms, 10.0, 1e-9));
        assert!(approx_eq(report.stats.max_ms, 20.0, 1e-9));
        assert!(approx_eq(report.stats.mean_ms, 12.5, 1e-9));
    }

    #[test]
    fn rejects_invalid_frame_samples() {
        let cfg = BenchmarkConfig::new("bad_samples")
            .with_warmup(0)
            .with_measured(2);
        let mut runner = BenchmarkRunner::new(cfg).unwrap();

        assert!(matches!(
            runner.record_frame_ms(-1.0),
            Err(BenchmarkError::InvalidSample(_))
        ));
        assert!(matches!(
            runner.record_frame_ms(f64::NAN),
            Err(BenchmarkError::InvalidSample(_))
        ));
        assert!(matches!(
            runner.record_frame_ms(f64::INFINITY),
            Err(BenchmarkError::InvalidSample(_))
        ));
        assert!(matches!(runner.finish(), Err(BenchmarkError::NoSamples)));
    }

    #[test]
    fn zero_frame_time_produces_zero_fps_instead_of_infinity() {
        let cfg = BenchmarkConfig::new("zero_ms")
            .with_warmup(0)
            .with_measured(3);
        let mut runner = BenchmarkRunner::new(cfg).unwrap();
        let report = runner.run_deterministic(|_, _, _| 0.0).unwrap();

        assert_eq!(report.stats.mean_ms, 0.0);
        assert_eq!(report.stats.avg_fps, 0.0);
        assert_eq!(report.stats.min_fps, 0.0);
        assert_eq!(report.stats.max_fps, 0.0);
        assert_eq!(report.stats.one_percent_low_fps, 0.0);
        assert!(report.to_json().is_ok());
    }

    #[test]
    fn computes_percentiles_fps_and_budget_stats() {
        let cfg = BenchmarkConfig::new("stats")
            .with_warmup(0)
            .with_measured(100)
            .with_target_fps(Some(60.0)); // budget ~16.6667ms
        let mut runner = BenchmarkRunner::new(cfg).unwrap();

        // Measured frames: 1.0, 2.0, ..., 100.0 ms.
        let report = runner
            .run_deterministic(|idx, _, _| (idx + 1) as f64)
            .unwrap();
        let s = &report.stats;

        assert_eq!(s.sample_count, 100);
        assert!(approx_eq(s.min_ms, 1.0, 1e-9));
        assert!(approx_eq(s.max_ms, 100.0, 1e-9));
        assert!(approx_eq(s.mean_ms, 50.5, 1e-9));
        assert!(approx_eq(s.p50_ms, 50.5, 1e-9));
        assert!(approx_eq(s.p90_ms, 90.1, 1e-9));
        assert!(approx_eq(s.p95_ms, 95.05, 1e-9));
        assert!(approx_eq(s.p99_ms, 99.01, 1e-9));
        assert!(approx_eq(s.avg_fps, 1000.0 / 50.5, 1e-6));
        assert!(approx_eq(s.one_percent_low_fps, 10.0, 1e-9));
        assert!(approx_eq(s.zero_point_one_percent_low_fps, 10.0, 1e-9));
        // Frames 17..=100 exceed 16.6667ms => 84 frames.
        assert_eq!(s.over_budget_frames, 84);
        assert!(approx_eq(s.over_budget_ratio, 0.84, 1e-9));
    }

    #[test]
    fn deterministic_run_is_reproducible() {
        let make_report = || {
            let cfg = BenchmarkConfig::new("physics_step")
                .with_warmup(5)
                .with_measured(20)
                .with_fixed_dt(1.0 / 60.0)
                .with_seed(42)
                .with_tag("scene", "arena");
            let mut runner = BenchmarkRunner::new(cfg).unwrap();
            runner
                .run_deterministic(|idx, dt, _| {
                    let wave = ((idx as f64) * 0.5).sin().abs();
                    8.0 + wave * (dt * 60.0) * 4.0
                })
                .unwrap()
        };

        let a = make_report();
        let b = make_report();
        assert_eq!(a, b);
    }

    #[test]
    fn run_measured_executes_all_frames() {
        let cfg = BenchmarkConfig::new("wall_clock")
            .with_warmup(2)
            .with_measured(5)
            .with_fixed_dt(1.0 / 60.0);
        let mut runner = BenchmarkRunner::new(cfg).unwrap();
        let mut calls = 0u64;
        let report = runner
            .run_measured(|idx, _, _| {
                assert_eq!(idx, calls);
                calls += 1;
            })
            .unwrap();

        assert_eq!(calls, 7);
        assert_eq!(report.warmup_frames, 2);
        assert_eq!(report.measured_frames, 5);
        assert!(report.stats.mean_ms >= 0.0);
    }

    #[test]
    fn counter_aggregation_works() {
        let cfg = BenchmarkConfig::new("counters")
            .with_warmup(1)
            .with_measured(2);
        let mut runner = BenchmarkRunner::new(cfg).unwrap();

        let mut warmup_c = BTreeMap::new();
        warmup_c.insert("entities".to_string(), 9999.0);
        runner
            .record_frame_ms_with_counters(10.0, warmup_c)
            .unwrap();

        let mut c1 = BTreeMap::new();
        c1.insert("entities".to_string(), 100.0);
        c1.insert("draw_calls".to_string(), 20.0);
        runner.record_frame_ms_with_counters(10.0, c1).unwrap();

        let mut c2 = BTreeMap::new();
        c2.insert("entities".to_string(), 200.0);
        runner.record_frame_ms_with_counters(12.0, c2).unwrap();

        let report = runner.finish().unwrap();
        let ent = report.counters.get("entities").unwrap();
        assert_eq!(ent.sample_count, 2);
        assert!(approx_eq(ent.min, 100.0, 1e-9));
        assert!(approx_eq(ent.max, 200.0, 1e-9));
        assert!(approx_eq(ent.mean, 150.0, 1e-9));
        assert!(approx_eq(ent.total, 300.0, 1e-9));

        let dc = report.counters.get("draw_calls").unwrap();
        assert_eq!(dc.sample_count, 1);
        assert!(approx_eq(dc.mean, 20.0, 1e-9));
    }

    #[test]
    fn regression_check_detects_pass_and_fail() {
        let base_cfg = BenchmarkConfig::new("base")
            .with_warmup(0)
            .with_measured(10);
        let mut base_runner = BenchmarkRunner::new(base_cfg).unwrap();
        let baseline = base_runner.run_deterministic(|_, _, _| 10.0).unwrap();

        // Within thresholds (+2% mean_ms).
        let ok_cfg = BenchmarkConfig::new("ok").with_warmup(0).with_measured(10);
        let mut ok_runner = BenchmarkRunner::new(ok_cfg).unwrap();
        let ok_candidate = ok_runner.run_deterministic(|_, _, _| 10.2).unwrap();

        let thresholds = RegressionThresholds::default();
        let pass_res = ok_candidate.compare_against(&baseline, &thresholds);
        assert!(pass_res.passed);
        assert!(pass_res.summary.starts_with("PASS"));

        // Regressed (+25% mean_ms).
        let slow_cfg = BenchmarkConfig::new("slow")
            .with_warmup(0)
            .with_measured(10);
        let mut slow_runner = BenchmarkRunner::new(slow_cfg).unwrap();
        let slow_candidate = slow_runner.run_deterministic(|_, _, _| 12.5).unwrap();

        let fail_res = slow_candidate.compare_against(&baseline, &thresholds);
        assert!(!fail_res.passed);
        assert!(fail_res.summary.starts_with("FAIL"));
        assert!(
            fail_res
                .deltas
                .iter()
                .any(|d| d.metric == "mean_ms" && d.regressed)
        );
        assert!(
            fail_res
                .deltas
                .iter()
                .any(|d| d.metric == "avg_fps" && d.regressed)
        );
    }

    #[test]
    fn regression_check_ignores_sub_threshold_absolute_noise() {
        let base_cfg = BenchmarkConfig::new("tiny_base")
            .with_warmup(0)
            .with_measured(5);
        let mut base_runner = BenchmarkRunner::new(base_cfg).unwrap();
        let baseline = base_runner.run_deterministic(|_, _, _| 0.10).unwrap();

        let cand_cfg = BenchmarkConfig::new("tiny_cand")
            .with_warmup(0)
            .with_measured(5);
        let mut cand_runner = BenchmarkRunner::new(cand_cfg).unwrap();
        // +20% relative, but only +0.02ms absolute (< default 0.05ms floor).
        let candidate = cand_runner.run_deterministic(|_, _, _| 0.12).unwrap();

        let thresholds = RegressionThresholds {
            max_fps_drop_pct: 25.0,
            max_one_percent_low_drop_pct: 25.0,
            ..RegressionThresholds::default()
        };
        let check = candidate.compare_against(&baseline, &thresholds);
        assert!(check.passed);
    }

    #[test]
    fn json_and_csv_roundtrip_and_escaping() {
        let cfg = BenchmarkConfig::new("scene, \"main\"")
            .with_warmup(1)
            .with_measured(2)
            .with_seed(7)
            .with_tag("build", "release");
        let mut runner = BenchmarkRunner::new(cfg).unwrap();

        runner.record_frame_ms(5.0).unwrap();
        let mut c1 = BTreeMap::new();
        c1.insert("entities".to_string(), 10.0);
        c1.insert("bodies".to_string(), 3.0);
        runner.record_frame_ms_with_counters(10.0, c1).unwrap();
        let mut c2 = BTreeMap::new();
        c2.insert("entities".to_string(), 12.0);
        runner.record_frame_ms_with_counters(12.0, c2).unwrap();

        let report = runner.finish().unwrap();

        let json = report.to_json_pretty().unwrap();
        let decoded = BenchmarkReport::from_json(&json).unwrap();
        assert_eq!(report.name, decoded.name);
        assert_eq!(report.measured_frames, decoded.measured_frames);
        assert!((report.stats.p99_9_ms - decoded.stats.p99_9_ms).abs() < 1e-12);
        assert!((report.stats.mean_ms - decoded.stats.mean_ms).abs() < 1e-12);

        let csv = report.to_csv();
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(
            lines[0],
            "name,frame_index,phase,frame_time_ms,sim_time_secs,bodies,entities"
        );
        assert!(lines[1].starts_with("\"scene, \"\"main\"\"\",0,measured,10.000000,"));
        assert!(lines[1].ends_with(",3.000000,10.000000"));
        assert!(lines[2].ends_with(",,12.000000"));

        let summary_csv = report.to_summary_csv();
        let summary_lines: Vec<&str> = summary_csv.lines().collect();
        assert_eq!(summary_lines.len(), 2);
        assert!(summary_lines[1].starts_with("\"scene, \"\"main\"\"\",7,1,2,"));
    }
}
