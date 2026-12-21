//! Resumable chunked download queue with byte progress, speed EMA, retry backoff,
//! and ETA estimation.
//!
//! This module is pure state management with no network or filesystem I/O so it
//! can be driven by any HTTP transport, persisted with `serde_json`, and tested
//! deterministically.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Unique identifier for a queued download item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DownloadId(pub u64);

impl fmt::Display for DownloadId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "dl-{}", self.0)
    }
}

/// Lifecycle status of a single byte-range chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChunkStatus {
    /// Waiting to be assigned to a worker.
    Pending,
    /// Currently being fetched by a worker.
    InFlight,
    /// All bytes in the chunk have been downloaded.
    Completed,
    /// Last fetch attempt failed; eligible for retry from `resume_offset()`.
    Failed,
}

/// A contiguous half-open byte range `[start, end_exclusive)` within a download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByteChunk {
    /// Zero-based chunk index.
    pub index: usize,
    /// Inclusive start byte offset.
    pub start: u64,
    /// Exclusive end byte offset.
    pub end_exclusive: u64,
    /// Number of bytes already downloaded within this chunk.
    pub downloaded: u64,
    /// Current state of this chunk.
    pub status: ChunkStatus,
    /// Number of failed attempts recorded for this chunk.
    pub attempts: u32,
}

impl ByteChunk {
    /// Total byte length of this chunk.
    pub fn len(&self) -> u64 {
        self.end_exclusive.saturating_sub(self.start)
    }

    /// Returns `true` if this chunk spans zero bytes.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Bytes remaining to download in this chunk.
    pub fn remaining(&self) -> u64 {
        self.len().saturating_sub(self.downloaded)
    }

    /// Byte offset where the next HTTP `Range` request should resume.
    pub fn resume_offset(&self) -> u64 {
        self.start
            .saturating_add(self.downloaded)
            .min(self.end_exclusive)
    }

    /// Returns `true` if all bytes in this chunk have been received.
    pub fn is_complete(&self) -> bool {
        self.status == ChunkStatus::Completed || self.downloaded >= self.len()
    }
}

/// Lifecycle status of a download item in the queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadStatus {
    /// Waiting for an available concurrency slot.
    Queued,
    /// Actively downloading one or more chunks.
    Downloading,
    /// Paused by the caller; partial chunk progress is preserved.
    Paused,
    /// Backed off after an error until `next_retry_at_ms`.
    WaitingRetry {
        /// Monotonic timestamp (ms) when the item may be retried.
        next_retry_at_ms: u64,
        /// Number of failed attempts so far.
        attempt: u32,
        /// Most recent error message.
        last_error: String,
    },
    /// All bytes have been downloaded.
    Completed,
    /// Exhausted retry budget and stopped.
    Failed {
        /// Final error message.
        error: String,
        /// Total failed attempts.
        attempts: u32,
    },
    /// Cancelled by the caller.
    Cancelled,
}

impl DownloadStatus {
    /// Returns `true` for terminal states (`Completed`, `Failed`, `Cancelled`).
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Failed { .. } | Self::Cancelled
        )
    }

    /// Returns `true` if the download is currently active.
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Downloading)
    }
}

/// Exponential moving average estimator for transfer speed in bytes per second.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeedEma {
    alpha: f64,
    bytes_per_sec: f64,
    initialized: bool,
}

impl SpeedEma {
    /// Creates a new EMA estimator with smoothing factor `alpha` clamped to `(0.0, 1.0]`.
    pub fn new(alpha: f64) -> Self {
        let clamped = if alpha.is_finite() {
            alpha.clamp(f64::EPSILON, 1.0)
        } else {
            0.2
        };
        Self {
            alpha: clamped,
            bytes_per_sec: 0.0,
            initialized: false,
        }
    }

    /// Returns the configured smoothing factor.
    pub fn alpha(&self) -> f64 {
        self.alpha
    }

    /// Records a byte delta over an elapsed millisecond interval and returns the updated EMA.
    ///
    /// Returns the current estimate unchanged if `elapsed_ms == 0`.
    pub fn record_sample(&mut self, bytes_delta: u64, elapsed_ms: u64) -> f64 {
        if elapsed_ms == 0 {
            return self.bytes_per_sec;
        }
        let instantaneous = (bytes_delta as f64) / (elapsed_ms as f64 / 1000.0);
        self.update_rate(instantaneous)
    }

    /// Updates the EMA directly with an instantaneous rate in bytes per second.
    pub fn update_rate(&mut self, bytes_per_sec: f64) -> f64 {
        if !bytes_per_sec.is_finite() || bytes_per_sec < 0.0 {
            return self.bytes_per_sec;
        }
        if !self.initialized {
            self.bytes_per_sec = bytes_per_sec;
            self.initialized = true;
        } else {
            self.bytes_per_sec =
                self.alpha * bytes_per_sec + (1.0 - self.alpha) * self.bytes_per_sec;
        }
        self.bytes_per_sec
    }

    /// Current smoothed speed in bytes per second.
    pub fn bytes_per_sec(&self) -> f64 {
        self.bytes_per_sec
    }

    /// Returns `true` if at least one valid sample has been recorded.
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    /// Estimates remaining time in seconds for `remaining_bytes`, or `None` if speed is zero.
    pub fn eta_seconds(&self, remaining_bytes: u64) -> Option<f64> {
        estimate_eta_seconds(remaining_bytes, self.bytes_per_sec)
    }

    /// Resets the estimator to its uninitialized state.
    pub fn reset(&mut self) {
        self.bytes_per_sec = 0.0;
        self.initialized = false;
    }
}

impl Default for SpeedEma {
    fn default() -> Self {
        Self::new(0.2)
    }
}

/// Configuration for [`DownloadQueue`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DownloadQueueConfig {
    /// Maximum number of downloads in the `Downloading` state at once.
    pub max_concurrent: usize,
    /// Target byte size of each chunk when partitioning known-length downloads.
    pub chunk_size: u64,
    /// Maximum failed attempts before transitioning a download to `Failed`.
    pub max_retries: u32,
    /// Initial retry backoff delay in milliseconds (for attempt 1).
    pub base_backoff_ms: u64,
    /// Upper bound on retry backoff delay in milliseconds.
    pub max_backoff_ms: u64,
    /// Exponential growth multiplier applied on each subsequent retry.
    pub backoff_factor: f64,
    /// Smoothing factor used for per-item speed EMA updates.
    pub speed_ema_alpha: f64,
    /// Minimum milliseconds between speed EMA samples for an item.
    pub speed_sample_min_ms: u64,
}

impl Default for DownloadQueueConfig {
    fn default() -> Self {
        Self {
            max_concurrent: 2,
            chunk_size: 4 * 1024 * 1024, // 4 MiB
            max_retries: 5,
            base_backoff_ms: 1_000,
            max_backoff_ms: 60_000,
            backoff_factor: 2.0,
            speed_ema_alpha: 0.2,
            speed_sample_min_ms: 100,
        }
    }
}

impl DownloadQueueConfig {
    /// Computes the retry delay in milliseconds for a 1-based `attempt` number.
    pub fn retry_delay_ms(&self, attempt: u32) -> u64 {
        compute_backoff_ms(
            attempt,
            self.base_backoff_ms,
            self.backoff_factor,
            self.max_backoff_ms,
        )
    }
}

/// Request builder for enqueuing a new download item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadRequest {
    /// Source URL.
    pub url: String,
    /// Destination path or logical target identifier.
    pub destination: String,
    /// Known total byte length, if reported ahead of time.
    pub total_bytes: Option<u64>,
    /// Higher values are scheduled first.
    pub priority: i32,
    /// Optional HTTP ETag for resume validation.
    pub etag: Option<String>,
    /// Optional expected SHA-256 hex digest.
    pub sha256: Option<String>,
}

impl DownloadRequest {
    /// Creates a new request with default priority `0` and unknown size.
    pub fn new(url: impl Into<String>, destination: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            destination: destination.into(),
            total_bytes: None,
            priority: 0,
            etag: None,
            sha256: None,
        }
    }

    /// Sets the expected total byte length.
    pub fn with_total_bytes(mut self, total_bytes: u64) -> Self {
        self.total_bytes = Some(total_bytes);
        self
    }

    /// Sets the scheduling priority (higher starts first).
    pub fn with_priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }

    /// Sets the optional ETag for resume validation.
    pub fn with_etag(mut self, etag: impl Into<String>) -> Self {
        self.etag = Some(etag.into());
        self
    }

    /// Sets the optional expected SHA-256 digest.
    pub fn with_sha256(mut self, sha256: impl Into<String>) -> Self {
        self.sha256 = Some(sha256.into());
        self
    }
}

/// State tracked for a single download item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DownloadItem {
    /// Unique item ID.
    pub id: DownloadId,
    /// Source URL.
    pub url: String,
    /// Destination path or identifier.
    pub destination: String,
    /// Total file size in bytes, if known.
    pub total_bytes: Option<u64>,
    /// Total bytes downloaded across all chunks (or unbounded stream).
    pub downloaded_bytes: u64,
    /// Current lifecycle state.
    pub status: DownloadStatus,
    /// Scheduling priority (higher runs first).
    pub priority: i32,
    /// Byte-range chunks (empty when `total_bytes` is `None` or `0`).
    pub chunks: Vec<ByteChunk>,
    /// Number of failed attempts recorded for this item.
    pub attempts: u32,
    /// Most recent error message, if any.
    pub last_error: Option<String>,
    /// Optional ETag for verifying resume integrity.
    pub etag: Option<String>,
    /// Optional expected SHA-256 hex digest.
    pub sha256: Option<String>,
    /// Timestamp when the item was enqueued.
    pub created_at_ms: u64,
    /// Timestamp when the item first entered `Downloading`.
    pub started_at_ms: Option<u64>,
    /// Timestamp when the item transitioned to `Completed`.
    pub completed_at_ms: Option<u64>,
    /// Smoothed transfer speed estimator.
    pub speed_ema: SpeedEma,
    /// Timestamp of the last speed sample boundary.
    pub last_sample_at_ms: Option<u64>,
    /// Cumulative downloaded byte count at `last_sample_at_ms`.
    pub last_sample_bytes: u64,
}

impl DownloadItem {
    /// Returns completion fraction in `[0.0, 1.0]`, or `None` if `total_bytes` is unknown.
    pub fn progress_fraction(&self) -> Option<f64> {
        let total = self.total_bytes?;
        if total == 0 {
            return Some(if self.status == DownloadStatus::Completed {
                1.0
            } else {
                0.0
            });
        }
        Some((self.downloaded_bytes as f64 / total as f64).clamp(0.0, 1.0))
    }

    /// Returns bytes remaining, or `None` if `total_bytes` is unknown.
    pub fn remaining_bytes(&self) -> Option<u64> {
        let total = self.total_bytes?;
        Some(total.saturating_sub(self.downloaded_bytes))
    }

    /// Returns current smoothed transfer speed in bytes per second.
    pub fn speed_bps(&self) -> f64 {
        self.speed_ema.bytes_per_sec()
    }

    /// Returns estimated time remaining in seconds, or `None` if size or speed is unknown.
    pub fn eta_seconds(&self) -> Option<f64> {
        if self.status == DownloadStatus::Completed {
            return Some(0.0);
        }
        let remaining = self.remaining_bytes()?;
        self.speed_ema.eta_seconds(remaining)
    }

    /// Returns the number of completed chunks.
    pub fn completed_chunk_count(&self) -> usize {
        self.chunks.iter().filter(|c| c.is_complete()).count()
    }

    /// Returns the first chunk eligible to start or resume (`Pending` or `Failed`).
    pub fn next_pending_chunk(&self) -> Option<&ByteChunk> {
        self.chunks
            .iter()
            .find(|c| matches!(c.status, ChunkStatus::Pending | ChunkStatus::Failed))
    }

    /// Returns `true` if the item has partial progress that can be resumed.
    pub fn is_resumable(&self) -> bool {
        self.downloaded_bytes > 0
            && !self.status.is_terminal()
            && self
                .total_bytes
                .is_some_and(|total| self.downloaded_bytes < total)
    }

    fn record_speed_sample(&mut self, now_ms: u64, min_interval_ms: u64) {
        match self.last_sample_at_ms {
            None => {
                self.last_sample_at_ms = Some(now_ms);
                self.last_sample_bytes = self.downloaded_bytes;
            }
            Some(prev_ms) => {
                let elapsed_ms = now_ms.saturating_sub(prev_ms);
                if elapsed_ms >= min_interval_ms {
                    let delta = self.downloaded_bytes.saturating_sub(self.last_sample_bytes);
                    self.speed_ema.record_sample(delta, elapsed_ms);
                    self.last_sample_at_ms = Some(now_ms);
                    self.last_sample_bytes = self.downloaded_bytes;
                }
            }
        }
    }

    fn recompute_downloaded_from_chunks(&mut self) {
        if !self.chunks.is_empty() {
            self.downloaded_bytes = self
                .chunks
                .iter()
                .fold(0u64, |acc, c| acc.saturating_add(c.downloaded));
        }
    }

    fn all_chunks_complete(&self) -> bool {
        !self.chunks.is_empty() && self.chunks.iter().all(ByteChunk::is_complete)
    }
}

/// Aggregate snapshot of the entire download queue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueueSummary {
    /// Total items tracked in the queue.
    pub total_items: usize,
    /// Items in `Queued`.
    pub queued: usize,
    /// Items in `Downloading`.
    pub downloading: usize,
    /// Items in `Paused`.
    pub paused: usize,
    /// Items in `WaitingRetry`.
    pub waiting_retry: usize,
    /// Items in `Completed`.
    pub completed: usize,
    /// Items in `Failed`.
    pub failed: usize,
    /// Items in `Cancelled`.
    pub cancelled: usize,
    /// Sum of known `total_bytes` across non-cancelled items, or `None` if any lacks a size.
    pub total_bytes: Option<u64>,
    /// Sum of `downloaded_bytes` across non-cancelled items.
    pub downloaded_bytes: u64,
    /// Sum of smoothed speeds across actively downloading items.
    pub aggregate_speed_bps: f64,
    /// Overall completion fraction when `total_bytes` is known.
    pub overall_progress: Option<f64>,
    /// Estimated time remaining for the whole queue in seconds.
    pub eta_seconds: Option<f64>,
}

/// Error returned by [`DownloadQueue`] operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueError {
    /// No item exists with the specified ID.
    NotFound(DownloadId),
    /// The referenced chunk index does not exist on the item.
    InvalidChunk {
        /// Item identifier.
        id: DownloadId,
        /// Out-of-bounds chunk index.
        chunk_index: usize,
    },
    /// The operation is not valid for the item's current status.
    InvalidState {
        /// Item identifier.
        id: DownloadId,
        /// Name of the attempted action.
        action: &'static str,
    },
    /// Serialization or deserialization failed.
    Serialization(String),
}

impl fmt::Display for QueueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(id) => write!(f, "download {id} not found"),
            Self::InvalidChunk { id, chunk_index } => {
                write!(f, "download {id} has no chunk at index {chunk_index}")
            }
            Self::InvalidState { id, action } => {
                write!(f, "cannot {action} download {id} in its current state")
            }
            Self::Serialization(msg) => write!(f, "queue serialization error: {msg}"),
        }
    }
}

impl std::error::Error for QueueError {}

/// Resumable chunked download queue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadQueue {
    config: DownloadQueueConfig,
    next_id: u64,
    items: Vec<DownloadItem>,
}

impl DownloadQueue {
    /// Creates a new empty queue with the given configuration.
    pub fn new(config: DownloadQueueConfig) -> Self {
        Self {
            config,
            next_id: 1,
            items: Vec::new(),
        }
    }

    /// Creates a new empty queue with [`DownloadQueueConfig::default`].
    pub fn with_default_config() -> Self {
        Self::new(DownloadQueueConfig::default())
    }

    /// Returns the queue configuration.
    pub fn config(&self) -> &DownloadQueueConfig {
        &self.config
    }

    /// Returns the total number of items in the queue.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns `true` if the queue contains no items.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Returns a slice of all items in insertion order.
    pub fn items(&self) -> &[DownloadItem] {
        &self.items
    }

    /// Looks up an item by ID.
    pub fn get(&self, id: DownloadId) -> Option<&DownloadItem> {
        self.items.iter().find(|item| item.id == id)
    }

    /// Counts how many items are currently in the `Downloading` state.
    pub fn active_count(&self) -> usize {
        self.items
            .iter()
            .filter(|item| item.status.is_active())
            .count()
    }

    /// Enqueues a new download described by `request` at timestamp `now_ms`.
    pub fn enqueue(&mut self, request: DownloadRequest, now_ms: u64) -> DownloadId {
        let id = DownloadId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);

        let chunks = request
            .total_bytes
            .map(|total| partition_chunks(total, self.config.chunk_size))
            .unwrap_or_default();

        let item = DownloadItem {
            id,
            url: request.url,
            destination: request.destination,
            total_bytes: request.total_bytes,
            downloaded_bytes: 0,
            status: DownloadStatus::Queued,
            priority: request.priority,
            chunks,
            attempts: 0,
            last_error: None,
            etag: request.etag,
            sha256: request.sha256,
            created_at_ms: now_ms,
            started_at_ms: None,
            completed_at_ms: None,
            speed_ema: SpeedEma::new(self.config.speed_ema_alpha),
            last_sample_at_ms: None,
            last_sample_bytes: 0,
        };

        self.items.push(item);
        id
    }

    /// Promotes eligible `Queued` and due `WaitingRetry` items to `Downloading`
    /// up to `config.max_concurrent`, ordered by descending priority then ascending ID.
    ///
    /// Returns the IDs that transitioned to `Downloading`.
    pub fn start_next(&mut self, now_ms: u64) -> Vec<DownloadId> {
        let active = self.active_count();
        let slots = self.config.max_concurrent.saturating_sub(active);
        if slots == 0 {
            return Vec::new();
        }

        let mut candidates: Vec<(usize, i32, DownloadId)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(idx, item)| {
                let eligible = match item.status {
                    DownloadStatus::Queued => true,
                    DownloadStatus::WaitingRetry {
                        next_retry_at_ms, ..
                    } => now_ms >= next_retry_at_ms,
                    _ => false,
                };
                eligible.then_some((idx, item.priority, item.id))
            })
            .collect();

        candidates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.cmp(&b.2)));

        let mut started = Vec::new();
        for (idx, _, id) in candidates.into_iter().take(slots) {
            let item = &mut self.items[idx];
            if item.total_bytes == Some(0) {
                item.status = DownloadStatus::Completed;
                item.started_at_ms.get_or_insert(now_ms);
                item.completed_at_ms = Some(now_ms);
                started.push(id);
                continue;
            }
            item.status = DownloadStatus::Downloading;
            item.started_at_ms.get_or_insert(now_ms);
            item.last_sample_at_ms = Some(now_ms);
            item.last_sample_bytes = item.downloaded_bytes;
            started.push(id);
        }

        started
    }

    /// Claims the next `Pending` or `Failed` chunk of an active download, marking it `InFlight`.
    ///
    /// Returns `Ok(None)` if no chunk is currently available to claim (e.g. all are `InFlight`,
    /// completed, or the download has unknown total size).
    pub fn next_chunk_to_fetch(&mut self, id: DownloadId) -> Result<Option<ByteChunk>, QueueError> {
        let item = self.get_mut(id)?;
        if item.status != DownloadStatus::Downloading {
            return Err(QueueError::InvalidState {
                id,
                action: "fetch chunk for",
            });
        }

        let Some(chunk) = item
            .chunks
            .iter_mut()
            .find(|c| matches!(c.status, ChunkStatus::Pending | ChunkStatus::Failed))
        else {
            return Ok(None);
        };

        chunk.status = ChunkStatus::InFlight;
        Ok(Some(chunk.clone()))
    }

    /// Records `bytes_added` received for `chunk_index` at `now_ms`.
    ///
    /// Clamps progress at the chunk boundary, marks the chunk `Completed` when full,
    /// updates the speed EMA, and completes the entire item when all chunks finish.
    /// Returns `Ok(true)` if this update completed the entire download.
    pub fn record_chunk_progress(
        &mut self,
        id: DownloadId,
        chunk_index: usize,
        bytes_added: u64,
        now_ms: u64,
    ) -> Result<bool, QueueError> {
        let min_interval = self.config.speed_sample_min_ms;
        let item = self.get_mut(id)?;
        if item.status != DownloadStatus::Downloading {
            return Err(QueueError::InvalidState {
                id,
                action: "record progress for",
            });
        }

        let chunk = item
            .chunks
            .get_mut(chunk_index)
            .ok_or(QueueError::InvalidChunk { id, chunk_index })?;

        let max_len = chunk.len();
        chunk.downloaded = chunk.downloaded.saturating_add(bytes_added).min(max_len);
        if chunk.downloaded >= max_len {
            chunk.status = ChunkStatus::Completed;
        } else {
            chunk.status = ChunkStatus::InFlight;
        }

        item.recompute_downloaded_from_chunks();
        item.record_speed_sample(now_ms, min_interval);

        if item.all_chunks_complete() {
            item.status = DownloadStatus::Completed;
            item.completed_at_ms = Some(now_ms);
            return Ok(true);
        }

        Ok(false)
    }

    /// Records progress for a download whose `total_bytes` is unknown (no chunk table).
    pub fn record_unbounded_progress(
        &mut self,
        id: DownloadId,
        bytes_added: u64,
        now_ms: u64,
    ) -> Result<(), QueueError> {
        let min_interval = self.config.speed_sample_min_ms;
        let item = self.get_mut(id)?;
        if item.status != DownloadStatus::Downloading {
            return Err(QueueError::InvalidState {
                id,
                action: "record progress for",
            });
        }

        item.downloaded_bytes = item.downloaded_bytes.saturating_add(bytes_added);
        item.record_speed_sample(now_ms, min_interval);
        Ok(())
    }

    /// Records a failure on `chunk_index` and either schedules a retry with exponential backoff
    /// or transitions the item to `Failed` when `config.max_retries` is reached.
    pub fn record_chunk_failure(
        &mut self,
        id: DownloadId,
        chunk_index: usize,
        error: impl Into<String>,
        now_ms: u64,
    ) -> Result<DownloadStatus, QueueError> {
        let max_retries = self.config.max_retries;
        let config = self.config.clone();
        let error_msg = error.into();

        let item = self.get_mut(id)?;
        if item.status.is_terminal() {
            return Err(QueueError::InvalidState {
                id,
                action: "record failure for",
            });
        }

        let chunk = item
            .chunks
            .get_mut(chunk_index)
            .ok_or(QueueError::InvalidChunk { id, chunk_index })?;
        chunk.status = ChunkStatus::Failed;
        chunk.attempts = chunk.attempts.saturating_add(1);

        item.attempts = item.attempts.saturating_add(1);
        item.last_error = Some(error_msg.clone());
        item.last_sample_at_ms = None;

        if item.attempts >= max_retries {
            item.status = DownloadStatus::Failed {
                error: error_msg,
                attempts: item.attempts,
            };
        } else {
            let delay_ms = config.retry_delay_ms(item.attempts);
            item.status = DownloadStatus::WaitingRetry {
                next_retry_at_ms: now_ms.saturating_add(delay_ms),
                attempt: item.attempts,
                last_error: error_msg,
            };
        }

        Ok(item.status.clone())
    }

    /// Sets or updates `total_bytes` after headers arrive and partitions chunks while
    /// preserving any already-downloaded byte count across the front chunks.
    pub fn set_total_bytes(&mut self, id: DownloadId, total_bytes: u64) -> Result<(), QueueError> {
        let chunk_size = self.config.chunk_size;
        let item = self.get_mut(id)?;
        item.total_bytes = Some(total_bytes);

        let mut chunks = partition_chunks(total_bytes, chunk_size);
        let mut remaining = item.downloaded_bytes.min(total_bytes);
        for chunk in &mut chunks {
            if remaining == 0 {
                break;
            }
            let take = remaining.min(chunk.len());
            chunk.downloaded = take;
            if take >= chunk.len() {
                chunk.status = ChunkStatus::Completed;
            }
            remaining = remaining.saturating_sub(take);
        }

        item.chunks = chunks;
        item.downloaded_bytes = item.downloaded_bytes.min(total_bytes);
        Ok(())
    }

    /// Explicitly marks an active download as `Completed` (used for unbounded streams).
    pub fn complete(&mut self, id: DownloadId, now_ms: u64) -> Result<(), QueueError> {
        let item = self.get_mut(id)?;
        if item.status != DownloadStatus::Downloading {
            return Err(QueueError::InvalidState {
                id,
                action: "complete",
            });
        }
        if item.total_bytes.is_none() {
            item.total_bytes = Some(item.downloaded_bytes);
        }
        item.status = DownloadStatus::Completed;
        item.completed_at_ms = Some(now_ms);
        Ok(())
    }

    /// Pauses a `Queued`, `Downloading`, or `WaitingRetry` item while preserving partial chunks.
    /// Any `InFlight` chunks are reset to `Pending` so they resume cleanly.
    pub fn pause(&mut self, id: DownloadId) -> Result<(), QueueError> {
        let item = self.get_mut(id)?;
        match item.status {
            DownloadStatus::Queued
            | DownloadStatus::Downloading
            | DownloadStatus::WaitingRetry { .. } => {
                for chunk in &mut item.chunks {
                    if chunk.status == ChunkStatus::InFlight {
                        chunk.status = ChunkStatus::Pending;
                    }
                }
                item.status = DownloadStatus::Paused;
                item.last_sample_at_ms = None;
                Ok(())
            }
            DownloadStatus::Paused => Ok(()),
            _ => Err(QueueError::InvalidState {
                id,
                action: "pause",
            }),
        }
    }

    /// Resumes a `Paused` or `Failed` item by moving it back to `Queued`.
    /// Resuming from `Failed` resets the item attempt counter so retries start fresh.
    pub fn resume(&mut self, id: DownloadId) -> Result<(), QueueError> {
        let item = self.get_mut(id)?;
        match item.status {
            DownloadStatus::Paused => {
                item.status = DownloadStatus::Queued;
                Ok(())
            }
            DownloadStatus::Failed { .. } => {
                item.attempts = 0;
                item.status = DownloadStatus::Queued;
                Ok(())
            }
            DownloadStatus::Queued => Ok(()),
            _ => Err(QueueError::InvalidState {
                id,
                action: "resume",
            }),
        }
    }

    /// Moves a `WaitingRetry` or `Failed` item immediately back to `Queued`.
    pub fn retry_now(&mut self, id: DownloadId) -> Result<(), QueueError> {
        let item = self.get_mut(id)?;
        match item.status {
            DownloadStatus::WaitingRetry { .. } => {
                item.status = DownloadStatus::Queued;
                Ok(())
            }
            DownloadStatus::Failed { .. } => {
                item.attempts = 0;
                item.status = DownloadStatus::Queued;
                Ok(())
            }
            _ => Err(QueueError::InvalidState {
                id,
                action: "retry",
            }),
        }
    }

    /// Cancels any non-completed item. Any `InFlight` chunks are reset to `Pending`.
    pub fn cancel(&mut self, id: DownloadId) -> Result<(), QueueError> {
        let item = self.get_mut(id)?;
        if item.status == DownloadStatus::Completed {
            return Err(QueueError::InvalidState {
                id,
                action: "cancel",
            });
        }
        for chunk in &mut item.chunks {
            if chunk.status == ChunkStatus::InFlight {
                chunk.status = ChunkStatus::Pending;
            }
        }
        item.status = DownloadStatus::Cancelled;
        item.last_sample_at_ms = None;
        Ok(())
    }

    /// Removes and returns an item by ID.
    pub fn remove(&mut self, id: DownloadId) -> Option<DownloadItem> {
        let pos = self.items.iter().position(|item| item.id == id)?;
        Some(self.items.remove(pos))
    }

    /// Removes all `Completed` and `Cancelled` items, returning how many were removed.
    pub fn clear_finished(&mut self) -> usize {
        let before = self.items.len();
        self.items.retain(|item| {
            !matches!(
                item.status,
                DownloadStatus::Completed | DownloadStatus::Cancelled
            )
        });
        before - self.items.len()
    }

    /// Normalizes state after restoring a persisted queue (e.g. after a process restart):
    /// `Downloading` items become `Queued`, `InFlight` chunks become `Pending`, and speed
    /// sample anchors are cleared while preserving all downloaded bytes.
    pub fn normalize_after_restore(&mut self) {
        for item in &mut self.items {
            if item.status == DownloadStatus::Downloading {
                item.status = DownloadStatus::Queued;
            }
            for chunk in &mut item.chunks {
                if chunk.status == ChunkStatus::InFlight {
                    chunk.status = ChunkStatus::Pending;
                }
            }
            item.last_sample_at_ms = None;
        }
    }

    /// Computes an aggregate summary snapshot across all queue items.
    pub fn summary(&self) -> QueueSummary {
        let mut summary = QueueSummary {
            total_items: self.items.len(),
            queued: 0,
            downloading: 0,
            paused: 0,
            waiting_retry: 0,
            completed: 0,
            failed: 0,
            cancelled: 0,
            total_bytes: Some(0),
            downloaded_bytes: 0,
            aggregate_speed_bps: 0.0,
            overall_progress: None,
            eta_seconds: None,
        };

        let mut all_known_size = true;
        let mut known_total = 0u64;

        for item in &self.items {
            match item.status {
                DownloadStatus::Queued => summary.queued += 1,
                DownloadStatus::Downloading => {
                    summary.downloading += 1;
                    summary.aggregate_speed_bps += item.speed_bps();
                }
                DownloadStatus::Paused => summary.paused += 1,
                DownloadStatus::WaitingRetry { .. } => summary.waiting_retry += 1,
                DownloadStatus::Completed => summary.completed += 1,
                DownloadStatus::Failed { .. } => summary.failed += 1,
                DownloadStatus::Cancelled => {
                    summary.cancelled += 1;
                    continue;
                }
            }

            summary.downloaded_bytes = summary
                .downloaded_bytes
                .saturating_add(item.downloaded_bytes);
            match item.total_bytes {
                Some(total) => known_total = known_total.saturating_add(total),
                None => all_known_size = false,
            }
        }

        if all_known_size {
            summary.total_bytes = Some(known_total);
            if known_total == 0 {
                let all_done = summary.queued == 0
                    && summary.downloading == 0
                    && summary.paused == 0
                    && summary.waiting_retry == 0;
                summary.overall_progress = Some(if all_done { 1.0 } else { 0.0 });
                summary.eta_seconds = Some(0.0);
            } else {
                summary.overall_progress =
                    Some((summary.downloaded_bytes as f64 / known_total as f64).clamp(0.0, 1.0));
                let remaining = known_total.saturating_sub(summary.downloaded_bytes);
                summary.eta_seconds = estimate_eta_seconds(remaining, summary.aggregate_speed_bps);
            }
        } else {
            summary.total_bytes = None;
        }

        summary
    }

    /// Serializes the queue state to JSON for persistence across restarts.
    pub fn to_json(&self) -> Result<String, QueueError> {
        serde_json::to_string_pretty(self).map_err(|e| QueueError::Serialization(e.to_string()))
    }

    /// Restores a queue from JSON and normalizes any in-flight state for clean resumption.
    pub fn from_json(json: &str) -> Result<Self, QueueError> {
        let mut queue: Self =
            serde_json::from_str(json).map_err(|e| QueueError::Serialization(e.to_string()))?;
        queue.normalize_after_restore();
        Ok(queue)
    }

    fn get_mut(&mut self, id: DownloadId) -> Result<&mut DownloadItem, QueueError> {
        self.items
            .iter_mut()
            .find(|item| item.id == id)
            .ok_or(QueueError::NotFound(id))
    }
}

/// Splits `total_bytes` into contiguous [`ByteChunk`] ranges of at most `chunk_size` bytes.
///
/// Returns an empty vector when `total_bytes == 0`. A `chunk_size` of `0` is treated as `1`.
pub fn partition_chunks(total_bytes: u64, chunk_size: u64) -> Vec<ByteChunk> {
    if total_bytes == 0 {
        return Vec::new();
    }
    let step = chunk_size.max(1);
    let mut chunks = Vec::new();
    let mut start = 0u64;
    let mut index = 0usize;

    while start < total_bytes {
        let end_exclusive = start.saturating_add(step).min(total_bytes);
        chunks.push(ByteChunk {
            index,
            start,
            end_exclusive,
            downloaded: 0,
            status: ChunkStatus::Pending,
            attempts: 0,
        });
        start = end_exclusive;
        index += 1;
    }

    chunks
}

/// Computes deterministic exponential retry backoff in milliseconds for a 1-based `attempt`.
pub fn compute_backoff_ms(attempt: u32, base_ms: u64, factor: f64, max_ms: u64) -> u64 {
    if attempt == 0 || base_ms == 0 || max_ms == 0 {
        return 0;
    }
    let safe_factor = if factor.is_finite() && factor >= 1.0 {
        factor
    } else {
        1.0
    };
    let exponent = attempt.saturating_sub(1).min(63) as i32;
    let scaled = (base_ms as f64) * safe_factor.powi(exponent);
    if !scaled.is_finite() || scaled >= max_ms as f64 {
        max_ms
    } else {
        (scaled.round() as u64).min(max_ms)
    }
}

/// Estimates remaining seconds given `remaining_bytes` and `speed_bps`.
///
/// Returns `Some(0.0)` when `remaining_bytes == 0`, and `None` when speed is non-positive
/// or non-finite.
pub fn estimate_eta_seconds(remaining_bytes: u64, speed_bps: f64) -> Option<f64> {
    if remaining_bytes == 0 {
        return Some(0.0);
    }
    if !speed_bps.is_finite() || speed_bps <= 0.0 {
        return None;
    }
    Some(remaining_bytes as f64 / speed_bps)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> DownloadQueueConfig {
        DownloadQueueConfig {
            max_concurrent: 2,
            chunk_size: 100,
            max_retries: 3,
            base_backoff_ms: 500,
            max_backoff_ms: 5_000,
            backoff_factor: 2.0,
            speed_ema_alpha: 0.5,
            speed_sample_min_ms: 100,
        }
    }

    #[test]
    fn partition_chunks_handles_empty_exact_and_tail() {
        assert!(partition_chunks(0, 100).is_empty());

        let exact = partition_chunks(200, 100);
        assert_eq!(exact.len(), 2);
        assert_eq!((exact[0].start, exact[0].end_exclusive), (0, 100));
        assert_eq!((exact[1].start, exact[1].end_exclusive), (100, 200));

        let uneven = partition_chunks(250, 100);
        assert_eq!(uneven.len(), 3);
        assert_eq!(uneven[2].len(), 50);
        assert_eq!(uneven[2].start, 200);
        assert_eq!(uneven[2].end_exclusive, 250);

        let tiny = partition_chunks(3, 0);
        assert_eq!(tiny.len(), 3);
        assert_eq!(tiny[1].resume_offset(), 1);
    }

    #[test]
    fn compute_backoff_ms_scales_and_caps() {
        assert_eq!(compute_backoff_ms(0, 500, 2.0, 5_000), 0);
        assert_eq!(compute_backoff_ms(1, 500, 2.0, 5_000), 500);
        assert_eq!(compute_backoff_ms(2, 500, 2.0, 5_000), 1_000);
        assert_eq!(compute_backoff_ms(3, 500, 2.0, 5_000), 2_000);
        assert_eq!(compute_backoff_ms(4, 500, 2.0, 5_000), 4_000);
        assert_eq!(compute_backoff_ms(5, 500, 2.0, 5_000), 5_000);
        assert_eq!(compute_backoff_ms(100, 500, 2.0, 5_000), 5_000);
        assert_eq!(compute_backoff_ms(3, 500, f64::NAN, 5_000), 500);
    }

    #[test]
    fn speed_ema_and_eta_behavior() {
        let mut ema = SpeedEma::new(0.5);
        assert!(!ema.is_initialized());
        assert_eq!(ema.eta_seconds(100), None);
        assert_eq!(ema.eta_seconds(0), Some(0.0));

        // First sample initializes directly: 1000 B / 1.0 s = 1000 B/s
        assert!((ema.record_sample(1_000, 1_000) - 1_000.0).abs() < 1e-6);
        assert!(ema.is_initialized());
        assert!((ema.eta_seconds(2_500).unwrap() - 2.5).abs() < 1e-6);

        // Zero elapsed time is ignored
        assert!((ema.record_sample(5_000, 0) - 1_000.0).abs() < 1e-6);

        // Second sample blends 50/50 with 2000 B/s -> 1500 B/s
        assert!((ema.record_sample(1_000, 500) - 1_500.0).abs() < 1e-6);

        ema.reset();
        assert!(!ema.is_initialized());
        assert_eq!(ema.bytes_per_sec(), 0.0);
    }

    #[test]
    fn priority_and_concurrency_scheduling() {
        let mut q = DownloadQueue::new(test_config());
        let low = q.enqueue(
            DownloadRequest::new("https://a/low", "low")
                .with_priority(1)
                .with_total_bytes(100),
            0,
        );
        let high = q.enqueue(
            DownloadRequest::new("https://a/high", "high")
                .with_priority(10)
                .with_total_bytes(100),
            0,
        );
        let mid = q.enqueue(
            DownloadRequest::new("https://a/mid", "mid")
                .with_priority(5)
                .with_total_bytes(100),
            0,
        );

        let started = q.start_next(0);
        assert_eq!(started, vec![high, mid]);
        assert_eq!(q.active_count(), 2);
        assert_eq!(q.get(low).unwrap().status, DownloadStatus::Queued);

        // Calling start_next again while slots are full starts nothing
        assert!(q.start_next(100).is_empty());
    }

    #[test]
    fn chunked_download_completes_with_progress_and_eta() {
        let mut q = DownloadQueue::new(test_config());
        let id = q.enqueue(
            DownloadRequest::new("https://example.com/file.bin", "file.bin").with_total_bytes(250),
            0,
        );
        q.start_next(0);

        let c0 = q.next_chunk_to_fetch(id).unwrap().unwrap();
        assert_eq!((c0.index, c0.start, c0.end_exclusive), (0, 0, 100));

        // Partial chunk 0 progress at t=1000ms (50 bytes -> 50 B/s)
        assert!(!q.record_chunk_progress(id, 0, 50, 1_000).unwrap());
        let item = q.get(id).unwrap();
        assert_eq!(item.downloaded_bytes, 50);
        assert!((item.progress_fraction().unwrap() - 0.2).abs() < 1e-6);
        assert!((item.speed_bps() - 50.0).abs() < 1e-6);
        assert!((item.eta_seconds().unwrap() - 4.0).abs() < 1e-6);
        assert_eq!(item.chunks[0].resume_offset(), 50);

        // Over-reporting clamps to chunk size and completes chunk 0
        assert!(!q.record_chunk_progress(id, 0, 999, 2_000).unwrap());
        assert_eq!(q.get(id).unwrap().chunks[0].downloaded, 100);
        assert_eq!(q.get(id).unwrap().chunks[0].status, ChunkStatus::Completed);

        let c1 = q.next_chunk_to_fetch(id).unwrap().unwrap();
        assert_eq!(c1.index, 1);
        assert!(!q.record_chunk_progress(id, 1, 100, 3_000).unwrap());

        let c2 = q.next_chunk_to_fetch(id).unwrap().unwrap();
        assert_eq!(c2.index, 2);
        assert_eq!(c2.len(), 50);
        assert!(q.record_chunk_progress(id, 2, 50, 4_000).unwrap());

        let done = q.get(id).unwrap();
        assert_eq!(done.status, DownloadStatus::Completed);
        assert_eq!(done.downloaded_bytes, 250);
        assert_eq!(done.completed_chunk_count(), 3);
        assert_eq!(done.completed_at_ms, Some(4_000));
        assert_eq!(done.eta_seconds(), Some(0.0));
    }

    #[test]
    fn retry_backoff_and_exhaustion() {
        let mut q = DownloadQueue::new(test_config());
        let id = q.enqueue(
            DownloadRequest::new("https://example.com/flaky", "flaky").with_total_bytes(100),
            0,
        );
        q.start_next(0);
        q.next_chunk_to_fetch(id).unwrap().unwrap();

        // Attempt 1 fails -> backoff 500ms
        let st1 = q.record_chunk_failure(id, 0, "timeout", 100).unwrap();
        assert_eq!(
            st1,
            DownloadStatus::WaitingRetry {
                next_retry_at_ms: 600,
                attempt: 1,
                last_error: "timeout".into(),
            }
        );
        assert!(q.start_next(599).is_empty());
        assert_eq!(q.start_next(600), vec![id]);

        // Attempt 2 fails -> backoff 1000ms
        q.next_chunk_to_fetch(id).unwrap().unwrap();
        let st2 = q.record_chunk_failure(id, 0, "reset", 600).unwrap();
        assert_eq!(
            st2,
            DownloadStatus::WaitingRetry {
                next_retry_at_ms: 1_600,
                attempt: 2,
                last_error: "reset".into(),
            }
        );

        // Attempt 3 fails -> max_retries=3 reached -> Failed
        assert_eq!(q.start_next(1_600), vec![id]);
        q.next_chunk_to_fetch(id).unwrap().unwrap();
        let st3 = q.record_chunk_failure(id, 0, "503", 1_600).unwrap();
        assert_eq!(
            st3,
            DownloadStatus::Failed {
                error: "503".into(),
                attempts: 3,
            }
        );

        // Resuming from Failed resets attempts and re-queues
        q.resume(id).unwrap();
        assert_eq!(q.get(id).unwrap().status, DownloadStatus::Queued);
        assert_eq!(q.get(id).unwrap().attempts, 0);
    }

    #[test]
    fn pause_serialize_restore_and_resume_preserves_offset() {
        let mut q = DownloadQueue::new(test_config());
        let id = q.enqueue(
            DownloadRequest::new("https://example.com/big.pak", "big.pak")
                .with_total_bytes(300)
                .with_etag("\"abc123\""),
            0,
        );
        q.start_next(0);
        q.next_chunk_to_fetch(id).unwrap().unwrap();
        q.record_chunk_progress(id, 0, 42, 500).unwrap();

        // Simulate crash/persistence while chunk 0 is still InFlight
        let json = q.to_json().unwrap();
        let mut restored = DownloadQueue::from_json(&json).unwrap();
        let item = restored.get(id).unwrap();
        assert_eq!(item.status, DownloadStatus::Queued);
        assert_eq!(item.chunks[0].status, ChunkStatus::Pending);
        assert_eq!(item.chunks[0].resume_offset(), 42);
        assert_eq!(item.etag.as_deref(), Some("\"abc123\""));
        assert!(item.is_resumable());

        restored.start_next(1_000);
        let resumed_chunk = restored.next_chunk_to_fetch(id).unwrap().unwrap();
        assert_eq!(resumed_chunk.resume_offset(), 42);
        assert_eq!(resumed_chunk.remaining(), 58);

        // Pause resets InFlight chunk back to Pending
        restored.pause(id).unwrap();
        assert_eq!(restored.get(id).unwrap().status, DownloadStatus::Paused);
        assert_eq!(
            restored.get(id).unwrap().chunks[0].status,
            ChunkStatus::Pending
        );
    }

    #[test]
    fn unbounded_download_and_set_total_bytes() {
        let mut q = DownloadQueue::new(test_config());
        let id = q.enqueue(
            DownloadRequest::new("https://example.com/stream", "stream"),
            0,
        );
        q.start_next(0);

        q.record_unbounded_progress(id, 120, 1_000).unwrap();
        assert_eq!(q.get(id).unwrap().progress_fraction(), None);
        assert_eq!(q.summary().total_bytes, None);

        // Server reports total size mid-stream
        q.set_total_bytes(id, 250).unwrap();
        let item = q.get(id).unwrap();
        assert_eq!(item.chunks.len(), 3);
        assert_eq!(item.chunks[0].downloaded, 100);
        assert_eq!(item.chunks[0].status, ChunkStatus::Completed);
        assert_eq!(item.chunks[1].downloaded, 20);
        assert_eq!(item.chunks[1].status, ChunkStatus::Pending);
        assert_eq!(item.chunks[2].downloaded, 0);
        assert!(q.summary().total_bytes == Some(250));
    }

    #[test]
    fn zero_byte_download_and_clear_finished() {
        let mut q = DownloadQueue::new(test_config());
        let empty_id = q.enqueue(
            DownloadRequest::new("https://example.com/empty", "empty").with_total_bytes(0),
            0,
        );
        let cancel_id = q.enqueue(
            DownloadRequest::new("https://example.com/cancel", "cancel").with_total_bytes(100),
            0,
        );
        q.start_next(0);
        assert_eq!(q.get(empty_id).unwrap().status, DownloadStatus::Completed);
        assert_eq!(q.get(empty_id).unwrap().progress_fraction(), Some(1.0));

        q.cancel(cancel_id).unwrap();
        assert_eq!(q.get(cancel_id).unwrap().status, DownloadStatus::Cancelled);
        assert_eq!(q.clear_finished(), 2);
        assert!(q.is_empty());
    }
}
