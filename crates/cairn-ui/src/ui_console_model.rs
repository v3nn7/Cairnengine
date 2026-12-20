//! Pure-Rust editor console log view-model.
//!
//! Provides log entry storage with a bounded ring capacity, level filtering,
//! substring search, duplicate collapsing with repeat counts, a command history
//! ring buffer with bidirectional cursor navigation, and plain-text export.
//!
//! This module has no UI toolkit dependencies and can be driven from any
//! frontend or headless test harness.

use std::collections::{HashMap, VecDeque};
use std::fmt;

use serde::{Deserialize, Serialize};

/// Default maximum number of log entries retained by [`ConsoleModel`].
pub const DEFAULT_MAX_LOG_ENTRIES: usize = 4096;

/// Default maximum number of commands retained by [`CommandHistory`].
pub const DEFAULT_COMMAND_HISTORY_CAPACITY: usize = 64;

/// Severity level for a console log entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum LogLevel {
    /// Fine-grained diagnostic output.
    Trace,
    /// Development and debugging information.
    Debug,
    /// General informational messages.
    Info,
    /// Non-fatal warnings that may deserve attention.
    Warn,
    /// Errors representing failed operations or invalid state.
    Error,
}

impl LogLevel {
    /// All log levels in ascending severity order.
    pub const ALL: [LogLevel; 5] = [
        Self::Trace,
        Self::Debug,
        Self::Info,
        Self::Warn,
        Self::Error,
    ];

    /// Returns the uppercase display label for this log level.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Trace => "TRACE",
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }
}

impl fmt::Display for LogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Bit-like boolean toggles controlling which [`LogLevel`]s are visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLevelFilter {
    /// Show [`LogLevel::Trace`] entries.
    pub trace: bool,
    /// Show [`LogLevel::Debug`] entries.
    pub debug: bool,
    /// Show [`LogLevel::Info`] entries.
    pub info: bool,
    /// Show [`LogLevel::Warn`] entries.
    pub warn: bool,
    /// Show [`LogLevel::Error`] entries.
    pub error: bool,
}

impl LogLevelFilter {
    /// Creates a filter with every log level enabled.
    #[must_use]
    pub const fn all() -> Self {
        Self {
            trace: true,
            debug: true,
            info: true,
            warn: true,
            error: true,
        }
    }

    /// Creates a filter with every log level disabled.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            trace: false,
            debug: false,
            info: false,
            warn: false,
            error: false,
        }
    }

    /// Creates a filter enabling `min_level` and every higher severity level.
    #[must_use]
    pub const fn at_least(min_level: LogLevel) -> Self {
        Self {
            trace: (min_level as u8) <= (LogLevel::Trace as u8),
            debug: (min_level as u8) <= (LogLevel::Debug as u8),
            info: (min_level as u8) <= (LogLevel::Info as u8),
            warn: (min_level as u8) <= (LogLevel::Warn as u8),
            error: (min_level as u8) <= (LogLevel::Error as u8),
        }
    }

    /// Returns `true` if entries of `level` pass this filter.
    #[must_use]
    pub const fn is_enabled(self, level: LogLevel) -> bool {
        match level {
            LogLevel::Trace => self.trace,
            LogLevel::Debug => self.debug,
            LogLevel::Info => self.info,
            LogLevel::Warn => self.warn,
            LogLevel::Error => self.error,
        }
    }

    /// Sets whether entries of `level` are enabled.
    pub fn set(&mut self, level: LogLevel, enabled: bool) {
        match level {
            LogLevel::Trace => self.trace = enabled,
            LogLevel::Debug => self.debug = enabled,
            LogLevel::Info => self.info = enabled,
            LogLevel::Warn => self.warn = enabled,
            LogLevel::Error => self.error = enabled,
        }
    }

    /// Toggles the enabled state for `level` and returns the new state.
    pub fn toggle(&mut self, level: LogLevel) -> bool {
        let next = !self.is_enabled(level);
        self.set(level, next);
        next
    }
}

impl Default for LogLevelFilter {
    fn default() -> Self {
        Self::all()
    }
}

/// A single console log entry (or collapsed aggregate of duplicate entries).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConsoleEntry {
    /// Monotonically increasing identifier assigned when logged.
    pub id: u64,
    /// Timestamp in seconds since engine/session start.
    pub timestamp_secs: f64,
    /// Severity level.
    pub level: LogLevel,
    /// Optional subsystem or category tag (e.g., `"render"`, `"physics"`).
    pub source: String,
    /// Log message text.
    pub message: String,
    /// Number of occurrences represented by this entry (at least `1`).
    pub repeat_count: u32,
}

impl ConsoleEntry {
    /// Constructs a new log entry with a `repeat_count` of `1`.
    #[must_use]
    pub fn new(
        id: u64,
        timestamp_secs: f64,
        level: LogLevel,
        source: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            id,
            timestamp_secs,
            level,
            source: source.into(),
            message: message.into(),
            repeat_count: 1,
        }
    }

    /// Formats this entry as a single human-readable text line.
    ///
    /// Example outputs:
    /// - `[00012.345] [INFO] [render] Swapchain created`
    /// - `[00012.500] [WARN] Frame spike (x3)`
    #[must_use]
    pub fn format_line(&self) -> String {
        let mut line = format!("[{:09.3}] [{}]", self.timestamp_secs, self.level);
        if !self.source.is_empty() {
            line.push_str(" [");
            line.push_str(&self.source);
            line.push(']');
        }
        line.push(' ');
        line.push_str(&self.message);
        if self.repeat_count > 1 {
            line.push_str(" (x");
            line.push_str(&self.repeat_count.to_string());
            line.push(')');
        }
        line
    }
}

/// Filter and presentation options applied when projecting visible console entries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsoleFilter {
    /// Enabled severity levels.
    pub levels: LogLevelFilter,
    /// Substring query matched against entry `message` and `source`.
    pub search: String,
    /// When `true`, [`Self::search`] matching is case-sensitive.
    pub case_sensitive: bool,
    /// When `true`, entries sharing `(level, source, message)` are collapsed
    /// into a single row with a summed `repeat_count`.
    pub collapse_duplicates: bool,
}

impl ConsoleFilter {
    /// Returns `true` if `entry` passes the level filter and substring search.
    #[must_use]
    pub fn matches(&self, entry: &ConsoleEntry) -> bool {
        if !self.levels.is_enabled(entry.level) {
            return false;
        }
        if self.search.is_empty() {
            return true;
        }
        if self.case_sensitive {
            entry.message.contains(&self.search) || entry.source.contains(&self.search)
        } else {
            let needle = self.search.to_lowercase();
            entry.message.to_lowercase().contains(&needle)
                || entry.source.to_lowercase().contains(&needle)
        }
    }
}

/// Per-level entry counts for a console buffer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsoleCounts {
    /// Number of [`LogLevel::Trace`] entries.
    pub trace: usize,
    /// Number of [`LogLevel::Debug`] entries.
    pub debug: usize,
    /// Number of [`LogLevel::Info`] entries.
    pub info: usize,
    /// Number of [`LogLevel::Warn`] entries.
    pub warn: usize,
    /// Number of [`LogLevel::Error`] entries.
    pub error: usize,
}

impl ConsoleCounts {
    /// Returns the total count across all severity levels.
    #[must_use]
    pub const fn total(self) -> usize {
        self.trace + self.debug + self.info + self.warn + self.error
    }

    fn increment(&mut self, level: LogLevel) {
        match level {
            LogLevel::Trace => self.trace += 1,
            LogLevel::Debug => self.debug += 1,
            LogLevel::Info => self.info += 1,
            LogLevel::Warn => self.warn += 1,
            LogLevel::Error => self.error += 1,
        }
    }
}

/// Bounded ring buffer of submitted console commands with cursor navigation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandHistory {
    entries: VecDeque<String>,
    capacity: usize,
    /// Current navigation index from oldest (`0`) to most recent (`len - 1`).
    /// `None` indicates the live (unsubmitted) input line.
    cursor: Option<usize>,
}

impl CommandHistory {
    /// Creates an empty history ring holding at most `capacity` commands.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::with_capacity(capacity),
            capacity,
            cursor: None,
        }
    }

    /// Maximum number of commands retained before evicting the oldest entry.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// Number of commands currently stored.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no commands are stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Iterates over stored commands from oldest to newest.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.entries.iter().map(String::as_str)
    }

    /// Records a command in the history ring and resets navigation state.
    ///
    /// Empty/whitespace-only commands are ignored, and consecutive duplicates
    /// of the most recent command are skipped.
    pub fn push(&mut self, command: impl Into<String>) {
        let cmd = command.into();
        let trimmed = cmd.trim();
        if trimmed.is_empty() || self.capacity == 0 {
            self.cursor = None;
            return;
        }
        if self.entries.back().map(String::as_str) != Some(trimmed) {
            if self.entries.len() >= self.capacity {
                self.entries.pop_front();
            }
            self.entries.push_back(trimmed.to_owned());
        }
        self.cursor = None;
    }

    /// Moves the navigation cursor one step toward older commands.
    ///
    /// Once at the oldest command, subsequent calls continue returning it.
    pub fn prev(&mut self) -> Option<&str> {
        if self.entries.is_empty() {
            return None;
        }
        let next_idx = match self.cursor {
            None => self.entries.len() - 1,
            Some(0) => 0,
            Some(idx) => idx - 1,
        };
        self.cursor = Some(next_idx);
        self.entries.get(next_idx).map(String::as_str)
    }

    /// Moves the navigation cursor one step toward newer commands.
    ///
    /// Returns `None` once the cursor moves past the most recent command back
    /// to the live input line.
    pub fn next_command(&mut self) -> Option<&str> {
        let current = self.cursor?;
        if current + 1 >= self.entries.len() {
            self.cursor = None;
            None
        } else {
            let next_idx = current + 1;
            self.cursor = Some(next_idx);
            self.entries.get(next_idx).map(String::as_str)
        }
    }

    /// Resets the navigation cursor to the live input line.
    pub fn reset_cursor(&mut self) {
        self.cursor = None;
    }

    /// Removes all stored commands and resets the navigation cursor.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.cursor = None;
    }
}

impl Default for CommandHistory {
    fn default() -> Self {
        Self::new(DEFAULT_COMMAND_HISTORY_CAPACITY)
    }
}

/// Pure-Rust view-model for the editor console panel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConsoleModel {
    entries: VecDeque<ConsoleEntry>,
    max_entries: usize,
    next_id: u64,
    /// Active filtering and collapsing configuration.
    pub filter: ConsoleFilter,
    /// Ring buffer of previously entered console commands.
    pub history: CommandHistory,
}

impl ConsoleModel {
    /// Creates a new console view-model with bounded log and command history capacities.
    #[must_use]
    pub fn new(max_entries: usize, history_capacity: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            max_entries,
            next_id: 1,
            filter: ConsoleFilter::default(),
            history: CommandHistory::new(history_capacity),
        }
    }

    /// Returns the maximum number of raw log entries retained.
    #[must_use]
    pub const fn max_entries(&self) -> usize {
        self.max_entries
    }

    /// Updates the maximum number of retained log entries, evicting the oldest
    /// entries if the current buffer exceeds the new limit.
    pub fn set_max_entries(&mut self, max_entries: usize) {
        self.max_entries = max_entries;
        while self.entries.len() > self.max_entries {
            self.entries.pop_front();
        }
    }

    /// Returns the number of raw log entries currently stored.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if there are no stored log entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns a slice-like view of all raw log entries in insertion order.
    #[must_use]
    pub fn entries(&self) -> &VecDeque<ConsoleEntry> {
        &self.entries
    }

    /// Appends a log entry and returns its assigned monotonic identifier.
    ///
    /// If `max_entries` is `0`, the entry is discarded immediately and the
    /// reserved identifier is still returned.
    pub fn push(
        &mut self,
        timestamp_secs: f64,
        level: LogLevel,
        source: impl Into<String>,
        message: impl Into<String>,
    ) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        if self.max_entries == 0 {
            return id;
        }
        if self.entries.len() >= self.max_entries {
            self.entries.pop_front();
        }
        self.entries.push_back(ConsoleEntry::new(
            id,
            timestamp_secs,
            level,
            source,
            message,
        ));
        id
    }

    /// Convenience helper to append a message with timestamp `0.0` and an empty source.
    pub fn log(&mut self, level: LogLevel, message: impl Into<String>) -> u64 {
        self.push(0.0, level, "", message)
    }

    /// Clears all stored log entries while preserving filter settings and command history.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Returns per-level counts across all raw stored entries.
    #[must_use]
    pub fn counts(&self) -> ConsoleCounts {
        let mut counts = ConsoleCounts::default();
        for entry in &self.entries {
            counts.increment(entry.level);
        }
        counts
    }

    /// Returns the entries matching [`Self::filter`].
    ///
    /// When `filter.collapse_duplicates` is `true`, entries with the same
    /// `(level, source, message)` are merged into the first matching position
    /// with their `repeat_count` summed and `timestamp_secs` updated to the
    /// most recent occurrence.
    #[must_use]
    pub fn visible_entries(&self) -> Vec<ConsoleEntry> {
        let mut result: Vec<ConsoleEntry> = Vec::new();
        if !self.filter.collapse_duplicates {
            for entry in &self.entries {
                if self.filter.matches(entry) {
                    result.push(entry.clone());
                }
            }
            return result;
        }

        let mut seen: HashMap<(LogLevel, &str, &str), usize> = HashMap::new();
        for entry in &self.entries {
            if !self.filter.matches(entry) {
                continue;
            }
            let key = (entry.level, entry.source.as_str(), entry.message.as_str());
            if let Some(&idx) = seen.get(&key) {
                let existing = &mut result[idx];
                existing.repeat_count = existing.repeat_count.saturating_add(entry.repeat_count);
                existing.timestamp_secs = entry.timestamp_secs;
            } else {
                let idx = result.len();
                seen.insert(key, idx);
                result.push(entry.clone());
            }
        }
        result
    }

    /// Exports log entries as newline-separated plain text.
    ///
    /// When `filtered_only` is `true`, the output reflects [`Self::visible_entries`]
    /// (including active level filters, search query, and duplicate collapsing).
    /// Otherwise, all raw entries in insertion order are exported.
    #[must_use]
    pub fn export_text(&self, filtered_only: bool) -> String {
        if filtered_only {
            self.visible_entries()
                .iter()
                .map(ConsoleEntry::format_line)
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            self.entries
                .iter()
                .map(ConsoleEntry::format_line)
                .collect::<Vec<_>>()
                .join("\n")
        }
    }

    /// Records a submitted command in [`Self::history`].
    pub fn push_command(&mut self, command: impl Into<String>) {
        self.history.push(command);
    }

    /// Steps backward in command history toward older entries.
    pub fn history_prev(&mut self) -> Option<&str> {
        self.history.prev()
    }

    /// Steps forward in command history toward newer entries.
    pub fn history_next(&mut self) -> Option<&str> {
        self.history.next_command()
    }

    /// Resets the command history navigation cursor to the live input line.
    pub fn reset_history_cursor(&mut self) {
        self.history.reset_cursor();
    }
}

impl Default for ConsoleModel {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_LOG_ENTRIES, DEFAULT_COMMAND_HISTORY_CAPACITY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_level_display_and_filter() {
        assert_eq!(LogLevel::Trace.to_string(), "TRACE");
        assert_eq!(LogLevel::Debug.to_string(), "DEBUG");
        assert_eq!(LogLevel::Info.to_string(), "INFO");
        assert_eq!(LogLevel::Warn.to_string(), "WARN");
        assert_eq!(LogLevel::Error.to_string(), "ERROR");
        assert_eq!(LogLevel::ALL.len(), 5);

        let mut filter = LogLevelFilter::at_least(LogLevel::Warn);
        assert!(!filter.is_enabled(LogLevel::Trace));
        assert!(!filter.is_enabled(LogLevel::Debug));
        assert!(!filter.is_enabled(LogLevel::Info));
        assert!(filter.is_enabled(LogLevel::Warn));
        assert!(filter.is_enabled(LogLevel::Error));

        assert!(!filter.toggle(LogLevel::Warn));
        assert!(!filter.is_enabled(LogLevel::Warn));
        assert!(filter.toggle(LogLevel::Info));
        assert!(filter.is_enabled(LogLevel::Info));

        assert!(!LogLevelFilter::none().is_enabled(LogLevel::Error));
        assert!(LogLevelFilter::all().is_enabled(LogLevel::Trace));
    }

    #[test]
    fn console_ring_eviction_and_resize() {
        let mut model = ConsoleModel::new(3, 8);
        let id1 = model.push(1.0, LogLevel::Info, "core", "first");
        let id2 = model.push(2.0, LogLevel::Warn, "core", "second");
        let id3 = model.push(3.0, LogLevel::Error, "core", "third");
        let id4 = model.push(4.0, LogLevel::Debug, "core", "fourth");

        assert_eq!((id1, id2, id3, id4), (1, 2, 3, 4));
        assert_eq!(model.len(), 3);
        let msgs: Vec<&str> = model.entries().iter().map(|e| e.message.as_str()).collect();
        assert_eq!(msgs, vec!["second", "third", "fourth"]);

        model.set_max_entries(2);
        assert_eq!(model.len(), 2);
        let msgs: Vec<&str> = model.entries().iter().map(|e| e.message.as_str()).collect();
        assert_eq!(msgs, vec!["third", "fourth"]);

        model.set_max_entries(0);
        assert!(model.is_empty());
        let id5 = model.log(LogLevel::Info, "dropped");
        assert_eq!(id5, 5);
        assert!(model.is_empty());
    }

    #[test]
    fn filtering_by_level_and_search() {
        let mut model = ConsoleModel::default();
        model.push(0.1, LogLevel::Info, "render", "Swapchain initialized");
        model.push(0.2, LogLevel::Warn, "physics", "High penetration depth");
        model.push(0.3, LogLevel::Error, "Render", "Shader compile failed");
        model.push(0.4, LogLevel::Debug, "audio", "Mixer started");

        model.filter.levels = LogLevelFilter::at_least(LogLevel::Info);
        model.filter.search = "render".to_owned();
        model.filter.case_sensitive = false;

        let visible = model.visible_entries();
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[0].message, "Swapchain initialized");
        assert_eq!(visible[1].message, "Shader compile failed");

        model.filter.case_sensitive = true;
        let visible = model.visible_entries();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].message, "Swapchain initialized");

        model.filter.levels.set(LogLevel::Info, false);
        assert!(model.visible_entries().is_empty());
    }

    #[test]
    fn collapse_duplicates_counts_and_preserves_order() {
        let mut model = ConsoleModel::default();
        model.push(1.0, LogLevel::Warn, "net", "Packet dropped");
        model.push(1.5, LogLevel::Info, "net", "Connected");
        model.push(2.0, LogLevel::Warn, "net", "Packet dropped");
        model.push(3.0, LogLevel::Warn, "net", "Packet dropped");
        model.push(3.5, LogLevel::Error, "net", "Packet dropped");

        model.filter.collapse_duplicates = true;
        let visible = model.visible_entries();
        assert_eq!(visible.len(), 3);

        assert_eq!(visible[0].level, LogLevel::Warn);
        assert_eq!(visible[0].repeat_count, 3);
        assert!((visible[0].timestamp_secs - 3.0).abs() < f64::EPSILON);

        assert_eq!(visible[1].level, LogLevel::Info);
        assert_eq!(visible[1].repeat_count, 1);

        assert_eq!(visible[2].level, LogLevel::Error);
        assert_eq!(visible[2].repeat_count, 1);

        // Raw counts still reflect all 5 entries.
        let counts = model.counts();
        assert_eq!(counts.warn, 3);
        assert_eq!(counts.info, 1);
        assert_eq!(counts.error, 1);
        assert_eq!(counts.total(), 5);
    }

    #[test]
    fn command_history_ring_and_navigation() {
        let mut history = CommandHistory::new(3);
        assert!(history.is_empty());
        assert_eq!(history.prev(), None);
        assert_eq!(history.next_command(), None);

        // Empty/whitespace ignored; consecutive duplicates skipped.
        history.push("   ");
        assert!(history.is_empty());
        history.push("help");
        history.push("  help  ");
        assert_eq!(history.len(), 1);

        history.push("stats");
        history.push("reload");
        history.push("quit");
        assert_eq!(history.len(), 3);
        assert_eq!(
            history.iter().collect::<Vec<_>>(),
            vec!["stats", "reload", "quit"]
        );

        assert_eq!(history.prev(), Some("quit"));
        assert_eq!(history.prev(), Some("reload"));
        assert_eq!(history.prev(), Some("stats"));
        assert_eq!(history.prev(), Some("stats")); // Clamped at oldest.

        assert_eq!(history.next_command(), Some("reload"));
        assert_eq!(history.next_command(), Some("quit"));
        assert_eq!(history.next_command(), None); // Back to live line.

        history.prev();
        history.reset_cursor();
        assert_eq!(history.next_command(), None);

        history.clear();
        assert!(history.is_empty());
    }

    #[test]
    fn export_text_raw_and_filtered() {
        let mut model = ConsoleModel::default();
        model.push(1.25, LogLevel::Info, "core", "Started");
        model.push(2.5, LogLevel::Warn, "", "Slow tick");
        model.push(3.0, LogLevel::Warn, "", "Slow tick");

        let raw = model.export_text(false);
        assert_eq!(
            raw,
            "[00001.250] [INFO] [core] Started\n\
             [00002.500] [WARN] Slow tick\n\
             [00003.000] [WARN] Slow tick"
        );

        model.filter.levels = LogLevelFilter::at_least(LogLevel::Warn);
        model.filter.collapse_duplicates = true;
        let filtered = model.export_text(true);
        assert_eq!(filtered, "[00003.000] [WARN] Slow tick (x2)");
    }

    #[test]
    fn console_model_command_helpers_and_clear() {
        let mut model = ConsoleModel::default();
        model.log(LogLevel::Info, "hello");
        model.push_command("clear");
        model.clear();

        assert!(model.is_empty());
        assert_eq!(model.history_prev(), Some("clear"));
        assert_eq!(model.history_next(), None);
        model.reset_history_cursor();
        assert_eq!(model.history_next(), None);
    }

    #[test]
    fn serde_round_trip() {
        let mut model = ConsoleModel::new(16, 4);
        model.push(10.5, LogLevel::Error, "fs", "Missing asset");
        model.push_command("assets.reload");
        model.filter.search = "asset".to_owned();
        model.filter.collapse_duplicates = true;

        let json = serde_json::to_string(&model).expect("serialize ConsoleModel");
        let restored: ConsoleModel = serde_json::from_str(&json).expect("deserialize ConsoleModel");
        assert_eq!(restored, model);
    }
}
