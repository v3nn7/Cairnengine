//! Structured, bounded ring-buffer logger with level and category filtering.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

/// Default ring-buffer capacity for [`Logger`].
pub const DEFAULT_LOG_CAPACITY: usize = 1024;

/// Severity level for a [`LogRecord`], ordered from most verbose to most severe.
#[derive(
    Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum LogLevel {
    Trace,
    Debug,
    #[default]
    Info,
    Warn,
    Error,
}

impl LogLevel {
    /// Returns the uppercase canonical name for this level.
    pub fn as_str(self) -> &'static str {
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

/// A single structured log entry stored inside [`Logger`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogRecord {
    pub level: LogLevel,
    pub category: String,
    pub message: String,
    /// Timestamp in milliseconds since the Unix epoch (or caller-supplied clock).
    pub timestamp: u64,
}

impl LogRecord {
    /// Creates a new log record with an explicit timestamp.
    pub fn new(
        level: LogLevel,
        category: impl Into<String>,
        message: impl Into<String>,
        timestamp: u64,
    ) -> Self {
        Self {
            level,
            category: category.into(),
            message: message.into(),
            timestamp,
        }
    }
}

/// Filter criteria for querying records from a [`Logger`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogFilter {
    pub min_level: LogLevel,
    /// When `Some`, only records whose category matches exactly are returned.
    pub category: Option<String>,
}

impl LogFilter {
    /// Creates a filter matching records at or above `min_level`.
    pub fn level(min_level: LogLevel) -> Self {
        Self {
            min_level,
            category: None,
        }
    }

    /// Creates a filter matching records at or above `min_level` and in `category`.
    pub fn level_and_category(min_level: LogLevel, category: impl Into<String>) -> Self {
        Self {
            min_level,
            category: Some(category.into()),
        }
    }

    /// Returns `true` if `record` satisfies this filter.
    pub fn matches(&self, record: &LogRecord) -> bool {
        if record.level < self.min_level {
            return false;
        }
        match &self.category {
            Some(cat) => record.category == *cat,
            None => true,
        }
    }
}

/// Bounded ring-buffer logger supporting ingestion thresholds and query filtering.
#[derive(Debug, Clone)]
pub struct Logger {
    capacity: usize,
    min_level: LogLevel,
    records: VecDeque<LogRecord>,
    dropped_count: u64,
}

impl Default for Logger {
    fn default() -> Self {
        Self::new(DEFAULT_LOG_CAPACITY)
    }
}

impl Logger {
    /// Creates a new logger retaining at most `capacity` records.
    ///
    /// Ingestion defaults to [`LogLevel::Trace`] so all records are captured
    /// unless narrowed via [`Self::set_min_level`].
    pub fn new(capacity: usize) -> Self {
        Self::with_min_level(capacity, LogLevel::Trace)
    }

    /// Creates a new logger retaining at most `capacity` records and ignoring
    /// records below `min_level`.
    pub fn with_min_level(capacity: usize, min_level: LogLevel) -> Self {
        Self {
            capacity,
            min_level,
            records: VecDeque::with_capacity(capacity),
            dropped_count: 0,
        }
    }

    /// Maximum number of records retained in the ring buffer.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Current number of buffered records.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Returns `true` if no records are currently buffered.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Total number of older records evicted because the ring buffer was full.
    pub fn dropped_count(&self) -> u64 {
        self.dropped_count
    }

    /// Current minimum severity accepted on ingestion.
    pub fn min_level(&self) -> LogLevel {
        self.min_level
    }

    /// Updates the minimum severity accepted on ingestion.
    pub fn set_min_level(&mut self, level: LogLevel) {
        self.min_level = level;
    }

    /// Removes all buffered records and resets the dropped counter.
    pub fn clear(&mut self) {
        self.records.clear();
        self.dropped_count = 0;
    }

    /// Logs a record stamped with the current Unix epoch time in milliseconds.
    ///
    /// Returns `true` if the record was stored, or `false` if filtered out or
    /// the logger has zero capacity.
    pub fn log(
        &mut self,
        level: LogLevel,
        category: impl Into<String>,
        message: impl Into<String>,
    ) -> bool {
        self.log_at(level, category, message, current_timestamp_ms())
    }

    /// Logs a record with an explicit `timestamp`.
    pub fn log_at(
        &mut self,
        level: LogLevel,
        category: impl Into<String>,
        message: impl Into<String>,
        timestamp: u64,
    ) -> bool {
        self.log_record(LogRecord::new(level, category, message, timestamp))
    }

    /// Stores a prebuilt [`LogRecord`], evicting the oldest entry if full.
    pub fn log_record(&mut self, record: LogRecord) -> bool {
        if record.level < self.min_level {
            return false;
        }
        if self.capacity == 0 {
            self.dropped_count = self.dropped_count.saturating_add(1);
            return false;
        }
        if self.records.len() == self.capacity {
            self.records.pop_front();
            self.dropped_count = self.dropped_count.saturating_add(1);
        }
        self.records.push_back(record);
        true
    }

    pub fn trace(&mut self, category: impl Into<String>, message: impl Into<String>) -> bool {
        self.log(LogLevel::Trace, category, message)
    }

    pub fn debug(&mut self, category: impl Into<String>, message: impl Into<String>) -> bool {
        self.log(LogLevel::Debug, category, message)
    }

    pub fn info(&mut self, category: impl Into<String>, message: impl Into<String>) -> bool {
        self.log(LogLevel::Info, category, message)
    }

    pub fn warn(&mut self, category: impl Into<String>, message: impl Into<String>) -> bool {
        self.log(LogLevel::Warn, category, message)
    }

    pub fn error(&mut self, category: impl Into<String>, message: impl Into<String>) -> bool {
        self.log(LogLevel::Error, category, message)
    }

    /// Iterates over all buffered records from oldest to newest.
    pub fn records(&self) -> impl Iterator<Item = &LogRecord> {
        self.records.iter()
    }

    /// Returns the most recently stored record, if any.
    pub fn latest(&self) -> Option<&LogRecord> {
        self.records.back()
    }

    /// Returns all records matching `min_level` and optional exact `category`.
    pub fn filtered(&self, min_level: LogLevel, category: Option<&str>) -> Vec<&LogRecord> {
        self.records
            .iter()
            .filter(|r| r.level >= min_level && category.is_none_or(|cat| r.category == cat))
            .collect()
    }

    /// Returns all records satisfying `filter`.
    pub fn filter(&self, filter: &LogFilter) -> Vec<&LogRecord> {
        self.records.iter().filter(|r| filter.matches(r)).collect()
    }
}

fn current_timestamp_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_level_ordering_and_display() {
        assert!(LogLevel::Trace < LogLevel::Debug);
        assert!(LogLevel::Debug < LogLevel::Info);
        assert!(LogLevel::Info < LogLevel::Warn);
        assert!(LogLevel::Warn < LogLevel::Error);
        assert_eq!(LogLevel::Trace.to_string(), "TRACE");
        assert_eq!(LogLevel::Debug.to_string(), "DEBUG");
        assert_eq!(LogLevel::Info.to_string(), "INFO");
        assert_eq!(LogLevel::Warn.to_string(), "WARN");
        assert_eq!(LogLevel::Error.to_string(), "ERROR");
        assert_eq!(LogLevel::default(), LogLevel::Info);
    }

    #[test]
    fn ring_buffer_evicts_oldest_and_tracks_drops() {
        let mut logger = Logger::new(3);
        assert!(logger.is_empty());
        assert_eq!(logger.capacity(), 3);

        assert!(logger.log_at(LogLevel::Info, "core", "first", 1));
        assert!(logger.log_at(LogLevel::Info, "core", "second", 2));
        assert!(logger.log_at(LogLevel::Info, "core", "third", 3));
        assert_eq!(logger.len(), 3);
        assert_eq!(logger.dropped_count(), 0);

        assert!(logger.log_at(LogLevel::Warn, "core", "fourth", 4));
        assert!(logger.log_at(LogLevel::Error, "core", "fifth", 5));
        assert_eq!(logger.len(), 3);
        assert_eq!(logger.dropped_count(), 2);

        let msgs: Vec<&str> = logger.records().map(|r| r.message.as_str()).collect();
        assert_eq!(msgs, vec!["third", "fourth", "fifth"]);
        assert_eq!(logger.latest().unwrap().timestamp, 5);
    }

    #[test]
    fn min_level_ingestion_filter() {
        let mut logger = Logger::with_min_level(8, LogLevel::Warn);
        assert!(!logger.trace("net", "t"));
        assert!(!logger.debug("net", "d"));
        assert!(!logger.info("net", "i"));
        assert!(logger.warn("net", "w"));
        assert!(logger.error("net", "e"));
        assert_eq!(logger.len(), 2);
        assert_eq!(logger.dropped_count(), 0);

        logger.set_min_level(LogLevel::Debug);
        assert_eq!(logger.min_level(), LogLevel::Debug);
        assert!(logger.debug("net", "d2"));
        assert_eq!(logger.len(), 3);
    }

    #[test]
    fn filter_by_level_and_category() {
        let mut logger = Logger::new(16);
        logger.log_at(LogLevel::Trace, "render", "draw call", 10);
        logger.log_at(LogLevel::Debug, "render", "shader bind", 11);
        logger.log_at(LogLevel::Info, "physics", "step ok", 12);
        logger.log_at(LogLevel::Warn, "render", "slow frame", 13);
        logger.log_at(LogLevel::Error, "audio", "device lost", 14);

        let warn_up = logger.filtered(LogLevel::Warn, None);
        assert_eq!(warn_up.len(), 2);
        assert_eq!(warn_up[0].category, "render");
        assert_eq!(warn_up[1].category, "audio");

        let render_debug = logger.filtered(LogLevel::Debug, Some("render"));
        let msgs: Vec<&str> = render_debug.iter().map(|r| r.message.as_str()).collect();
        assert_eq!(msgs, vec!["shader bind", "slow frame"]);

        let filter = LogFilter::level_and_category(LogLevel::Info, "physics");
        let phys = logger.filter(&filter);
        assert_eq!(phys.len(), 1);
        assert_eq!(phys[0].message, "step ok");

        let empty_filter = LogFilter::level_and_category(LogLevel::Error, "physics");
        assert!(logger.filter(&empty_filter).is_empty());
    }

    #[test]
    fn zero_capacity_and_clear() {
        let mut zero = Logger::new(0);
        assert!(!zero.log_at(LogLevel::Error, "core", "dropped", 1));
        assert!(zero.is_empty());
        assert_eq!(zero.dropped_count(), 1);

        let mut logger = Logger::new(2);
        logger.log_at(LogLevel::Info, "a", "1", 1);
        logger.log_at(LogLevel::Info, "a", "2", 2);
        logger.log_at(LogLevel::Info, "a", "3", 3);
        assert_eq!(logger.dropped_count(), 1);

        logger.clear();
        assert!(logger.is_empty());
        assert_eq!(logger.dropped_count(), 0);
        assert!(logger.latest().is_none());
    }

    #[test]
    fn log_record_serde_roundtrip() {
        let rec = LogRecord::new(LogLevel::Warn, "io", "retrying write", 42_000);
        let json = serde_json::to_string(&rec).unwrap();
        let decoded: LogRecord = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, rec);
    }
}
