//! Pure-Rust editor profiler view-model.
//!
//! Provides a UI-agnostic model for frame timing diagnostics including:
//! - Bounded frame ring buffer with pause/resume and selection state
//! - Hierarchical scope trees with inclusive/self timings and UI-ready rows
//! - Frame duration statistics including p50, p95, and p99 percentiles
//! - Configurable frame spike detection with dominant-scope attribution
//! - RFC 4180-escaped CSV export for frames and per-frame scope breakdowns

use std::collections::{BTreeSet, VecDeque};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

/// Default number of frames retained in the ring buffer (~5 seconds at 60 FPS).
pub const DEFAULT_HISTORY_CAPACITY: usize = 300;

/// Default frame budget in milliseconds (60 FPS).
pub const DEFAULT_FRAME_BUDGET_MS: f64 = 1000.0 / 60.0;

/// Sanitizes a floating-point duration to a finite non-negative millisecond value.
#[inline]
fn sanitize_ms(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

/// Computes a linearly interpolated percentile in `[0.0, 100.0]` over a sorted slice.
///
/// Returns `0.0` if `sorted` is empty.
pub fn percentile_sorted(sorted: &[f64], percentile: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }
    let p = percentile.clamp(0.0, 100.0) / 100.0;
    let rank = p * (sorted.len() - 1) as f64;
    let lower = rank.floor() as usize;
    let upper = rank.ceil() as usize;
    let frac = rank - lower as f64;
    sorted[lower] + (sorted[upper] - sorted[lower]) * frac
}

/// Escapes a string field for RFC 4180 CSV output.
fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        let mut out = String::with_capacity(field.len() + 2);
        out.push('"');
        for ch in field.chars() {
            if ch == '"' {
                out.push('"');
            }
            out.push(ch);
        }
        out.push('"');
        out
    } else {
        field.to_string()
    }
}

/// A single node in a frame's hierarchical scope timing tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScopeNode {
    /// Human-readable scope name (e.g. `"Render"`, `"Physics.Broadphase"`).
    pub name: String,
    /// Inclusive duration in milliseconds.
    pub duration_ms: f64,
    /// Number of invocations recorded for this scope during the frame.
    pub calls: u32,
    /// Nested child scopes measured inside this scope.
    pub children: Vec<ScopeNode>,
}

impl ScopeNode {
    /// Creates a new scope node with sanitized duration and no children.
    pub fn new(name: impl Into<String>, duration_ms: f64, calls: u32) -> Self {
        Self {
            name: name.into(),
            duration_ms: sanitize_ms(duration_ms),
            calls,
            children: Vec::new(),
        }
    }

    /// Creates a new scope node with pre-populated children.
    pub fn with_children(
        name: impl Into<String>,
        duration_ms: f64,
        calls: u32,
        children: Vec<ScopeNode>,
    ) -> Self {
        Self {
            name: name.into(),
            duration_ms: sanitize_ms(duration_ms),
            calls,
            children,
        }
    }

    /// Adds a child scope node and returns `&mut Self` for chaining.
    pub fn add_child(&mut self, child: ScopeNode) -> &mut Self {
        self.children.push(child);
        self
    }

    /// Total inclusive time spent in direct child scopes.
    pub fn children_duration_ms(&self) -> f64 {
        self.children
            .iter()
            .map(|c| sanitize_ms(c.duration_ms))
            .sum()
    }

    /// Exclusive (self) time spent in this scope excluding direct children.
    pub fn self_ms(&self) -> f64 {
        (sanitize_ms(self.duration_ms) - self.children_duration_ms()).max(0.0)
    }

    /// Returns the total number of nodes in this subtree including `self`.
    pub fn node_count(&self) -> usize {
        1 + self.children.iter().map(Self::node_count).sum::<usize>()
    }

    /// Flattens this subtree into UI-ready rows using slash-delimited scope paths.
    // Recursive row-flattening helper: carries traversal state (path, depth,
    // frame/parent timings, collapse set, filter) plus the output buffer.
    #[allow(clippy::too_many_arguments)]
    fn flatten_into(
        &self,
        parent_path: &str,
        depth: usize,
        frame_ms: f64,
        parent_ms: f64,
        collapsed: &BTreeSet<String>,
        filter_lower: Option<&str>,
        out: &mut Vec<ScopeBreakdownRow>,
    ) {
        let path = if parent_path.is_empty() {
            self.name.clone()
        } else {
            format!("{parent_path}/{}", self.name)
        };
        let duration_ms = sanitize_ms(self.duration_ms);
        let self_ms = self.self_ms();
        let percent_of_frame = if frame_ms > 0.0 {
            (duration_ms / frame_ms) * 100.0
        } else {
            0.0
        };
        let percent_of_parent = if parent_ms > 0.0 {
            (duration_ms / parent_ms) * 100.0
        } else {
            0.0
        };
        let has_children = !self.children.is_empty();
        let is_collapsed = collapsed.contains(&path);

        let matches_self =
            filter_lower.is_none_or(|needle| self.name.to_ascii_lowercase().contains(needle));

        if let Some(needle) = filter_lower {
            let mut child_rows = Vec::new();
            for child in &self.children {
                child.flatten_into(
                    &path,
                    depth + 1,
                    frame_ms,
                    duration_ms,
                    collapsed,
                    Some(needle),
                    &mut child_rows,
                );
            }
            if matches_self || !child_rows.is_empty() {
                out.push(ScopeBreakdownRow {
                    path,
                    name: self.name.clone(),
                    depth,
                    duration_ms,
                    self_ms,
                    percent_of_frame,
                    percent_of_parent,
                    calls: self.calls,
                    has_children,
                    is_expanded: !is_collapsed,
                });
                out.extend(child_rows);
            }
        } else {
            out.push(ScopeBreakdownRow {
                path: path.clone(),
                name: self.name.clone(),
                depth,
                duration_ms,
                self_ms,
                percent_of_frame,
                percent_of_parent,
                calls: self.calls,
                has_children,
                is_expanded: !is_collapsed,
            });
            if !is_collapsed {
                for child in &self.children {
                    child.flatten_into(
                        &path,
                        depth + 1,
                        frame_ms,
                        duration_ms,
                        collapsed,
                        None,
                        out,
                    );
                }
            }
        }
    }
}

/// Flattened, display-ready row representing a scope in a hierarchical breakdown table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScopeBreakdownRow {
    /// Stable slash-delimited path (e.g. `"Frame/Render/Shadows"`).
    pub path: String,
    /// Local scope name.
    pub name: String,
    /// Nesting depth (`0` for root scopes).
    pub depth: usize,
    /// Inclusive duration in milliseconds.
    pub duration_ms: f64,
    /// Self (exclusive) duration in milliseconds.
    pub self_ms: f64,
    /// Percentage of the owning frame's total duration.
    pub percent_of_frame: f64,
    /// Percentage of the parent scope's duration (or frame duration for roots).
    pub percent_of_parent: f64,
    /// Invocation count within the frame.
    pub calls: u32,
    /// Whether this scope has child scopes.
    pub has_children: bool,
    /// Whether child scopes are currently expanded in the view-model.
    pub is_expanded: bool,
}

/// Recorded timing data for a single engine frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameProfile {
    /// Monotonic frame index.
    pub frame_index: u64,
    /// Wall-clock frame duration in milliseconds.
    pub total_ms: f64,
    /// Root scope nodes captured during this frame.
    pub scopes: Vec<ScopeNode>,
}

impl FrameProfile {
    /// Creates a new frame profile with sanitized duration.
    pub fn new(frame_index: u64, total_ms: f64, scopes: Vec<ScopeNode>) -> Self {
        Self {
            frame_index,
            total_ms: sanitize_ms(total_ms),
            scopes,
        }
    }

    /// Instantaneous frames per second derived from `total_ms`.
    pub fn fps(&self) -> f64 {
        let ms = sanitize_ms(self.total_ms);
        if ms > 0.0 { 1000.0 / ms } else { 0.0 }
    }

    /// Returns the root scope with the highest inclusive duration, if any.
    pub fn dominant_scope(&self) -> Option<&ScopeNode> {
        self.scopes
            .iter()
            .max_by(|a, b| sanitize_ms(a.duration_ms).total_cmp(&sanitize_ms(b.duration_ms)))
    }

    /// Returns the leaf or inner scope with the highest self (exclusive) time.
    pub fn hottest_self_scope(&self) -> Option<(&str, f64)> {
        fn visit<'a>(node: &'a ScopeNode, best: &mut Option<(&'a str, f64)>) {
            let self_ms = node.self_ms();
            if best.is_none_or(|(_, ms)| self_ms > ms) {
                *best = Some((node.name.as_str(), self_ms));
            }
            for child in &node.children {
                visit(child, best);
            }
        }

        let mut best = None;
        for root in &self.scopes {
            visit(root, &mut best);
        }
        best
    }

    /// Builds a flat UI-ready scope breakdown for this frame.
    pub fn scope_breakdown(
        &self,
        collapsed: &BTreeSet<String>,
        filter: Option<&str>,
    ) -> Vec<ScopeBreakdownRow> {
        let filter_lower = filter
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_ascii_lowercase);
        let frame_ms = sanitize_ms(self.total_ms);
        let mut rows = Vec::new();
        for root in &self.scopes {
            root.flatten_into(
                "",
                0,
                frame_ms,
                frame_ms,
                collapsed,
                filter_lower.as_deref(),
                &mut rows,
            );
        }
        rows
    }
}

/// Summary statistics computed over the retained frame history.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FrameStats {
    /// Number of frames included in the computation.
    pub sample_count: usize,
    /// Minimum frame duration in milliseconds.
    pub min_ms: f64,
    /// Maximum frame duration in milliseconds.
    pub max_ms: f64,
    /// Arithmetic mean frame duration in milliseconds.
    pub mean_ms: f64,
    /// Average FPS derived from `mean_ms`.
    pub avg_fps: f64,
    /// 50th percentile (median) frame duration in milliseconds.
    pub p50_ms: f64,
    /// 95th percentile frame duration in milliseconds.
    pub p95_ms: f64,
    /// 99th percentile frame duration in milliseconds.
    pub p99_ms: f64,
    /// Target frame budget in milliseconds used for overrun metrics.
    pub budget_ms: f64,
    /// Count of retained frames strictly exceeding `budget_ms`.
    pub frames_over_budget: usize,
    /// Ratio (`0.0..=1.0`) of retained frames exceeding `budget_ms`.
    pub over_budget_ratio: f64,
}

impl Default for FrameStats {
    fn default() -> Self {
        Self {
            sample_count: 0,
            min_ms: 0.0,
            max_ms: 0.0,
            mean_ms: 0.0,
            avg_fps: 0.0,
            p50_ms: 0.0,
            p95_ms: 0.0,
            p99_ms: 0.0,
            budget_ms: DEFAULT_FRAME_BUDGET_MS,
            frames_over_budget: 0,
            over_budget_ratio: 0.0,
        }
    }
}

/// Severity classification for a detected frame spike.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SpikeSeverity {
    /// Mild hitch above threshold.
    Minor,
    /// Noticeable stutter (typically >= 2.0x baseline).
    Moderate,
    /// Severe stall (typically >= 3.0x baseline).
    Severe,
}

/// Configuration controlling frame spike detection.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpikeConfig {
    /// Target frame budget in milliseconds.
    pub budget_ms: f64,
    /// Minimum absolute duration required before a frame can count as a spike.
    pub absolute_threshold_ms: f64,
    /// Multiplier over the median (p50) baseline required to trigger a spike.
    pub multiplier_vs_p50: f64,
    /// Minimum number of frames required in history before relative spike detection activates.
    pub min_history: usize,
}

impl Default for SpikeConfig {
    fn default() -> Self {
        Self {
            budget_ms: DEFAULT_FRAME_BUDGET_MS,
            absolute_threshold_ms: 25.0,
            multiplier_vs_p50: 1.75,
            min_history: 10,
        }
    }
}

/// A frame flagged as a performance spike.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameSpike {
    /// Frame index of the spike.
    pub frame_index: u64,
    /// Total duration of the spiking frame in milliseconds.
    pub duration_ms: f64,
    /// Baseline (median p50) frame duration in milliseconds at detection time.
    pub baseline_ms: f64,
    /// Ratio of `duration_ms / baseline_ms` (`0.0` if baseline is `0.0`).
    pub ratio: f64,
    /// Classified severity of the spike.
    pub severity: SpikeSeverity,
    /// Name of the largest root scope in the spiking frame, if present.
    pub dominant_scope: Option<String>,
}

/// Pure-Rust editor profiler view-model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfilerModel {
    capacity: usize,
    frames: VecDeque<FrameProfile>,
    next_frame_index: u64,
    paused: bool,
    selected_frame_index: Option<u64>,
    collapsed_scopes: BTreeSet<String>,
    scope_filter: String,
    spike_config: SpikeConfig,
}

impl Default for ProfilerModel {
    fn default() -> Self {
        Self::new(DEFAULT_HISTORY_CAPACITY)
    }
}

impl ProfilerModel {
    /// Creates a new profiler view-model with the requested ring-buffer capacity.
    ///
    /// A capacity of `0` is clamped to `1`.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            frames: VecDeque::with_capacity(capacity.max(1)),
            next_frame_index: 0,
            paused: false,
            selected_frame_index: None,
            collapsed_scopes: BTreeSet::new(),
            scope_filter: String::new(),
            spike_config: SpikeConfig::default(),
        }
    }

    /// Returns the maximum number of frames retained in the ring buffer.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Resizes the ring-buffer capacity, evicting oldest frames if necessary.
    pub fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity.max(1);
        while self.frames.len() > self.capacity {
            if let Some(evicted) = self.frames.pop_front()
                && self.selected_frame_index == Some(evicted.frame_index)
            {
                self.selected_frame_index = None;
            }
        }
    }

    /// Returns the number of frames currently stored.
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// Returns `true` if no frames are currently stored.
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Returns whether recording is currently paused.
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Pauses or resumes frame recording.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Toggles pause state and returns the new value.
    pub fn toggle_paused(&mut self) -> bool {
        self.paused = !self.paused;
        self.paused
    }

    /// Returns the current spike detection configuration.
    pub fn spike_config(&self) -> SpikeConfig {
        self.spike_config
    }

    /// Updates the spike detection configuration.
    pub fn set_spike_config(&mut self, config: SpikeConfig) {
        self.spike_config = SpikeConfig {
            budget_ms: sanitize_ms(config.budget_ms),
            absolute_threshold_ms: sanitize_ms(config.absolute_threshold_ms),
            multiplier_vs_p50: sanitize_ms(config.multiplier_vs_p50),
            min_history: config.min_history,
        };
    }

    /// Returns the active scope name filter string.
    pub fn scope_filter(&self) -> &str {
        &self.scope_filter
    }

    /// Sets the case-insensitive substring filter applied to scope breakdown views.
    pub fn set_scope_filter(&mut self, filter: impl Into<String>) {
        self.scope_filter = filter.into();
    }

    /// Marks a scope path as expanded or collapsed.
    pub fn set_scope_expanded(&mut self, path: &str, expanded: bool) {
        if expanded {
            self.collapsed_scopes.remove(path);
        } else {
            self.collapsed_scopes.insert(path.to_string());
        }
    }

    /// Toggles a scope path between expanded and collapsed, returning `true` if now expanded.
    pub fn toggle_scope_expanded(&mut self, path: &str) -> bool {
        if self.collapsed_scopes.remove(path) {
            true
        } else {
            self.collapsed_scopes.insert(path.to_string());
            false
        }
    }

    /// Expands all currently collapsed scopes.
    pub fn expand_all_scopes(&mut self) {
        self.collapsed_scopes.clear();
    }

    /// Pushes a new frame into the ring buffer unless recording is paused.
    ///
    /// Returns the assigned frame index, or `None` if ignored while paused.
    pub fn push_frame(&mut self, total_ms: f64, scopes: Vec<ScopeNode>) -> Option<u64> {
        if self.paused {
            return None;
        }
        let frame_index = self.next_frame_index;
        self.next_frame_index = self.next_frame_index.wrapping_add(1);

        if self.frames.len() >= self.capacity
            && let Some(evicted) = self.frames.pop_front()
            && self.selected_frame_index == Some(evicted.frame_index)
        {
            self.selected_frame_index = None;
        }

        self.frames
            .push_back(FrameProfile::new(frame_index, total_ms, scopes));
        Some(frame_index)
    }

    /// Clears all retained frames and resets selection state.
    pub fn clear(&mut self) {
        self.frames.clear();
        self.selected_frame_index = None;
    }

    /// Returns an iterator over retained frames from oldest to newest.
    pub fn frames(&self) -> impl Iterator<Item = &FrameProfile> {
        self.frames.iter()
    }

    /// Returns the most recently recorded frame, if any.
    pub fn latest_frame(&self) -> Option<&FrameProfile> {
        self.frames.back()
    }

    /// Looks up a retained frame by its `frame_index`.
    pub fn frame_by_index(&self, frame_index: u64) -> Option<&FrameProfile> {
        self.frames.iter().find(|f| f.frame_index == frame_index)
    }

    /// Returns the explicitly selected frame index, if any.
    pub fn selected_frame_index(&self) -> Option<u64> {
        self.selected_frame_index
    }

    /// Selects a frame by index if it is currently retained in the ring buffer.
    ///
    /// Returns `true` if the frame was found and selected.
    pub fn select_frame(&mut self, frame_index: Option<u64>) -> bool {
        match frame_index {
            None => {
                self.selected_frame_index = None;
                true
            }
            Some(idx) => {
                if self.frame_by_index(idx).is_some() {
                    self.selected_frame_index = Some(idx);
                    true
                } else {
                    false
                }
            }
        }
    }

    /// Returns the currently inspected frame (selected frame, or latest frame if none selected).
    pub fn active_frame(&self) -> Option<&FrameProfile> {
        self.selected_frame_index
            .and_then(|idx| self.frame_by_index(idx))
            .or_else(|| self.latest_frame())
    }

    /// Returns a UI-ready hierarchical breakdown of the active frame.
    pub fn active_scope_breakdown(&self) -> Vec<ScopeBreakdownRow> {
        let Some(frame) = self.active_frame() else {
            return Vec::new();
        };
        let filter = if self.scope_filter.trim().is_empty() {
            None
        } else {
            Some(self.scope_filter.as_str())
        };
        frame.scope_breakdown(&self.collapsed_scopes, filter)
    }

    /// Computes summary statistics (min, max, mean, FPS, p50, p95, p99, budget overruns).
    pub fn stats(&self) -> FrameStats {
        if self.frames.is_empty() {
            return FrameStats {
                budget_ms: self.spike_config.budget_ms,
                ..FrameStats::default()
            };
        }

        let mut sorted: Vec<f64> = self
            .frames
            .iter()
            .map(|f| sanitize_ms(f.total_ms))
            .collect();
        sorted.sort_by(f64::total_cmp);

        let sample_count = sorted.len();
        let min_ms = sorted[0];
        let max_ms = sorted[sample_count - 1];
        let sum: f64 = sorted.iter().sum();
        let mean_ms = sum / sample_count as f64;
        let avg_fps = if mean_ms > 0.0 { 1000.0 / mean_ms } else { 0.0 };
        let budget_ms = self.spike_config.budget_ms;
        let frames_over_budget = sorted.iter().filter(|&&ms| ms > budget_ms).count();
        let over_budget_ratio = frames_over_budget as f64 / sample_count as f64;

        FrameStats {
            sample_count,
            min_ms,
            max_ms,
            mean_ms,
            avg_fps,
            p50_ms: percentile_sorted(&sorted, 50.0),
            p95_ms: percentile_sorted(&sorted, 95.0),
            p99_ms: percentile_sorted(&sorted, 99.0),
            budget_ms,
            frames_over_budget,
            over_budget_ratio,
        }
    }

    /// Returns frame durations from oldest to newest for sparkline/graph rendering.
    pub fn frame_times_ms(&self) -> Vec<f64> {
        self.frames
            .iter()
            .map(|f| sanitize_ms(f.total_ms))
            .collect()
    }

    /// Evaluates whether `duration_ms` qualifies as a spike under the current config and history.
    pub fn is_spike(&self, duration_ms: f64) -> bool {
        let ms = sanitize_ms(duration_ms);
        if self.frames.len() < self.spike_config.min_history {
            return false;
        }
        let baseline = self.stats().p50_ms;
        let relative_threshold = baseline * self.spike_config.multiplier_vs_p50;
        let threshold = self
            .spike_config
            .absolute_threshold_ms
            .max(relative_threshold);
        ms >= threshold && ms > 0.0
    }

    /// Detects all spiking frames currently present in the ring buffer.
    pub fn detect_spikes(&self) -> Vec<FrameSpike> {
        if self.frames.len() < self.spike_config.min_history {
            return Vec::new();
        }
        let baseline = self.stats().p50_ms;
        let relative_threshold = baseline * self.spike_config.multiplier_vs_p50;
        let threshold = self
            .spike_config
            .absolute_threshold_ms
            .max(relative_threshold);

        let mut spikes = Vec::new();
        for frame in &self.frames {
            let ms = sanitize_ms(frame.total_ms);
            if ms >= threshold && ms > 0.0 {
                let ratio = if baseline > 0.0 { ms / baseline } else { 0.0 };
                let severity = if ratio >= 3.0 {
                    SpikeSeverity::Severe
                } else if ratio >= 2.0 {
                    SpikeSeverity::Moderate
                } else {
                    SpikeSeverity::Minor
                };
                spikes.push(FrameSpike {
                    frame_index: frame.frame_index,
                    duration_ms: ms,
                    baseline_ms: baseline,
                    ratio,
                    severity,
                    dominant_scope: frame.dominant_scope().map(|s| s.name.clone()),
                });
            }
        }
        spikes
    }

    /// Exports retained frames as an RFC 4180 CSV string.
    ///
    /// Columns: `frame_index,total_ms,fps,dominant_scope,dominant_scope_ms,is_spike`.
    pub fn export_frames_csv(&self) -> String {
        let mut out =
            String::from("frame_index,total_ms,fps,dominant_scope,dominant_scope_ms,is_spike\n");
        let spikes: BTreeSet<u64> = self
            .detect_spikes()
            .into_iter()
            .map(|s| s.frame_index)
            .collect();

        for frame in &self.frames {
            let dominant_name = frame.dominant_scope().map_or("", |s| s.name.as_str());
            let dominant_ms = frame
                .dominant_scope()
                .map_or(0.0, |s| sanitize_ms(s.duration_ms));
            let is_spike = spikes.contains(&frame.frame_index);
            let _ = writeln!(
                out,
                "{},{:.3},{:.2},{},{:.3},{}",
                frame.frame_index,
                sanitize_ms(frame.total_ms),
                frame.fps(),
                csv_escape(dominant_name),
                dominant_ms,
                is_spike,
            );
        }
        out
    }

    /// Exports the full hierarchical scope breakdown for a specific frame as RFC 4180 CSV.
    ///
    /// Ignores UI collapse/filter state so the exported dataset is always complete.
    /// Columns: `frame_index,path,name,depth,duration_ms,self_ms,percent_of_frame,percent_of_parent,calls`.
    pub fn export_scopes_csv(&self, frame_index: u64) -> Option<String> {
        let frame = self.frame_by_index(frame_index)?;
        let empty = BTreeSet::new();
        let rows = frame.scope_breakdown(&empty, None);
        let mut out = String::from(
            "frame_index,path,name,depth,duration_ms,self_ms,percent_of_frame,percent_of_parent,calls\n",
        );
        for row in rows {
            let _ = writeln!(
                out,
                "{},{},{},{},{:.3},{:.3},{:.2},{:.2},{}",
                frame.frame_index,
                csv_escape(&row.path),
                csv_escape(&row.name),
                row.depth,
                row.duration_ms,
                row.self_ms,
                row.percent_of_frame,
                row.percent_of_parent,
                row.calls,
            );
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_tree() -> Vec<ScopeNode> {
        vec![
            ScopeNode::with_children(
                "Update",
                6.0,
                1,
                vec![
                    ScopeNode::new("Physics", 3.5, 2),
                    ScopeNode::new("AI", 1.5, 4),
                ],
            ),
            ScopeNode::with_children(
                "Render",
                10.0,
                1,
                vec![
                    ScopeNode::with_children(
                        "ShadowPass",
                        4.0,
                        1,
                        vec![ScopeNode::new("Cull", 1.2, 1)],
                    ),
                    ScopeNode::new("MainPass", 5.0, 1),
                ],
            ),
        ]
    }

    #[test]
    fn ring_buffer_evicts_oldest_and_clears_evicted_selection() {
        let mut model = ProfilerModel::new(3);
        let f0 = model.push_frame(10.0, vec![]).expect("not paused");
        let f1 = model.push_frame(11.0, vec![]).expect("not paused");
        let f2 = model.push_frame(12.0, vec![]).expect("not paused");
        assert_eq!(model.len(), 3);
        assert!(model.select_frame(Some(f0)));
        assert_eq!(model.selected_frame_index(), Some(f0));

        let f3 = model.push_frame(13.0, vec![]).expect("not paused");
        assert_eq!(model.len(), 3);
        assert!(model.frame_by_index(f0).is_none());
        assert!(model.frame_by_index(f1).is_some());
        assert!(model.frame_by_index(f2).is_some());
        assert!(model.frame_by_index(f3).is_some());
        assert_eq!(model.selected_frame_index(), None);
        assert_eq!(model.active_frame().map(|f| f.frame_index), Some(f3));
    }

    #[test]
    fn pause_ignores_incoming_frames() {
        let mut model = ProfilerModel::new(4);
        assert!(model.push_frame(16.0, vec![]).is_some());
        assert!(model.toggle_paused());
        assert!(model.push_frame(32.0, vec![]).is_none());
        assert_eq!(model.len(), 1);
        model.set_paused(false);
        assert!(model.push_frame(15.0, vec![]).is_some());
        assert_eq!(model.len(), 2);
    }

    #[test]
    fn hierarchical_scope_breakdown_and_self_time() {
        let mut model = ProfilerModel::new(8);
        model.push_frame(16.0, sample_tree());

        let rows = model.active_scope_breakdown();
        assert_eq!(rows.len(), 7);

        let update = &rows[0];
        assert_eq!(update.path, "Update");
        assert_eq!(update.depth, 0);
        assert!((update.self_ms - 1.0).abs() < 1e-6);
        assert!((update.percent_of_frame - 37.5).abs() < 1e-4);

        let physics = &rows[1];
        assert_eq!(physics.path, "Update/Physics");
        assert_eq!(physics.depth, 1);
        assert_eq!(physics.calls, 2);

        let render = &rows[3];
        assert_eq!(render.name, "Render");
        assert!((render.self_ms - 1.0).abs() < 1e-6);

        let cull = &rows[5];
        assert_eq!(cull.path, "Render/ShadowPass/Cull");
        assert_eq!(cull.depth, 2);

        // Collapse Render and verify children are hidden.
        assert!(!model.toggle_scope_expanded("Render"));
        let collapsed_rows = model.active_scope_breakdown();
        assert_eq!(collapsed_rows.len(), 4);
        assert!(!collapsed_rows[3].is_expanded);

        // Expand all and apply filter; parent path should stay visible for matching child.
        model.expand_all_scopes();
        model.set_scope_filter("cull");
        let filtered = model.active_scope_breakdown();
        assert_eq!(filtered.len(), 3);
        assert_eq!(filtered[0].name, "Render");
        assert_eq!(filtered[1].name, "ShadowPass");
        assert_eq!(filtered[2].name, "Cull");
    }

    #[test]
    fn hottest_self_scope_finds_nested_leaf() {
        let frame = FrameProfile::new(0, 16.0, sample_tree());
        let (name, self_ms) = frame.hottest_self_scope().expect("has scopes");
        assert_eq!(name, "MainPass");
        assert!((self_ms - 5.0).abs() < 1e-6);
    }

    #[test]
    fn percentiles_and_stats_accuracy() {
        let mut model = ProfilerModel::new(100);
        for i in 1..=100 {
            model.push_frame(i as f64, vec![]);
        }
        let stats = model.stats();
        assert_eq!(stats.sample_count, 100);
        assert!((stats.min_ms - 1.0).abs() < 1e-6);
        assert!((stats.max_ms - 100.0).abs() < 1e-6);
        assert!((stats.mean_ms - 50.5).abs() < 1e-6);
        assert!((stats.p50_ms - 50.5).abs() < 1e-6);
        assert!((stats.p95_ms - 95.05).abs() < 1e-6);
        assert!((stats.p99_ms - 99.01).abs() < 1e-6);
        assert!(stats.frames_over_budget > 0);
        assert!(stats.avg_fps > 0.0);
    }

    #[test]
    fn stats_empty_and_sanitized_values() {
        let mut model = ProfilerModel::new(0);
        assert_eq!(model.capacity(), 1);
        let empty = model.stats();
        assert_eq!(empty.sample_count, 0);
        assert_eq!(empty.p50_ms, 0.0);

        model.push_frame(f64::NAN, vec![ScopeNode::new("Bad", -5.0, 1)]);
        let stats = model.stats();
        assert_eq!(stats.sample_count, 1);
        assert_eq!(stats.min_ms, 0.0);
        assert_eq!(stats.max_ms, 0.0);
    }

    #[test]
    fn spike_detector_classifies_severity_and_dominant_scope() {
        let mut model = ProfilerModel::new(64);
        model.set_spike_config(SpikeConfig {
            budget_ms: 16.67,
            absolute_threshold_ms: 25.0,
            multiplier_vs_p50: 1.75,
            min_history: 10,
        });

        for _ in 0..12 {
            model.push_frame(16.0, vec![ScopeNode::new("Render", 10.0, 1)]);
        }
        // Before adding spikes, none should be reported.
        assert!(model.detect_spikes().is_empty());

        let s_minor = model
            .push_frame(30.0, vec![ScopeNode::new("Physics", 20.0, 1)])
            .expect("recorded");
        let s_mod = model
            .push_frame(36.0, vec![ScopeNode::new("ShaderCompile", 28.0, 1)])
            .expect("recorded");
        let s_sev = model
            .push_frame(64.0, vec![ScopeNode::new("GC", 55.0, 1)])
            .expect("recorded");

        assert!(model.is_spike(64.0));
        assert!(!model.is_spike(16.0));

        let spikes = model.detect_spikes();
        assert_eq!(spikes.len(), 3);
        assert_eq!(spikes[0].frame_index, s_minor);
        assert_eq!(spikes[0].severity, SpikeSeverity::Minor);
        assert_eq!(spikes[0].dominant_scope.as_deref(), Some("Physics"));

        assert_eq!(spikes[1].frame_index, s_mod);
        assert_eq!(spikes[1].severity, SpikeSeverity::Moderate);
        assert_eq!(spikes[1].dominant_scope.as_deref(), Some("ShaderCompile"));

        assert_eq!(spikes[2].frame_index, s_sev);
        assert_eq!(spikes[2].severity, SpikeSeverity::Severe);
        assert_eq!(spikes[2].dominant_scope.as_deref(), Some("GC"));
    }

    #[test]
    fn csv_export_escapes_special_characters() {
        let mut model = ProfilerModel::new(16);
        let frame_idx = model
            .push_frame(
                16.0,
                vec![ScopeNode::with_children(
                    "Render, \"Main\"",
                    12.0,
                    1,
                    vec![ScopeNode::new("UI\nOverlay", 2.0, 1)],
                )],
            )
            .expect("recorded");

        let frames_csv = model.export_frames_csv();
        assert!(
            frames_csv.starts_with(
                "frame_index,total_ms,fps,dominant_scope,dominant_scope_ms,is_spike\n"
            )
        );
        assert!(frames_csv.contains("\"Render, \"\"Main\"\"\""));

        let scopes_csv = model.export_scopes_csv(frame_idx).expect("frame exists");
        assert!(scopes_csv.starts_with("frame_index,path,name,depth,duration_ms,self_ms,percent_of_frame,percent_of_parent,calls\n"));
        assert!(scopes_csv.contains("\"Render, \"\"Main\"\"\""));
        assert!(scopes_csv.contains("\"UI\nOverlay\""));

        assert!(model.export_scopes_csv(999).is_none());
    }

    #[test]
    fn serde_round_trip() {
        let mut model = ProfilerModel::new(8);
        model.push_frame(16.5, sample_tree());
        model.toggle_scope_expanded("Update");
        let json = serde_json::to_string(&model).expect("serialize");
        let decoded: ProfilerModel = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded.capacity(), 8);
        assert_eq!(
            decoded.active_scope_breakdown().len(),
            model.active_scope_breakdown().len()
        );
    }
}
