//! Multi-threaded worker pool job scheduler (`JobSystem`) with parallel slice execution.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

type BoxedJob = Box<dyn FnOnce() + Send + 'static>;

/// Cumulative timing for finished jobs on a profiled worker pool.
///
/// Durations use a monotonic wall clock. Queue wait includes submission and
/// dispatch, and run time includes blocking and OS preemption.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct JobMetrics {
    /// Jobs whose closures returned or unwound.
    pub finished_jobs: u64,
    /// Sum of the intervals from submit to start.
    pub total_queue_wait: Duration,
    /// Longest interval from submit to start.
    pub max_queue_wait: Duration,
    /// Sum of the intervals from start to finish across all workers.
    pub total_run_time: Duration,
    /// Longest interval from start to finish.
    pub max_run_time: Duration,
}

struct QueueState {
    jobs: VecDeque<BoxedJob>,
    shutdown: bool,
}

struct SharedQueue {
    state: Mutex<QueueState>,
    cv: Condvar,
    pending: AtomicUsize,
}

/// Decrements the pending task counter on drop so panicking jobs never leak counts.
struct PendingGuard<'a>(&'a AtomicUsize);

impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

struct JobTimer<'a> {
    metrics: &'a Mutex<JobMetrics>,
    submitted_at: Instant,
    started_at: Instant,
}

impl Drop for JobTimer<'_> {
    fn drop(&mut self) {
        let run_time = self.started_at.elapsed();
        let queue_wait = self.started_at.duration_since(self.submitted_at);
        let mut metrics = self.metrics.lock().unwrap();
        metrics.finished_jobs = metrics.finished_jobs.saturating_add(1);
        metrics.total_queue_wait = metrics.total_queue_wait.saturating_add(queue_wait);
        metrics.max_queue_wait = metrics.max_queue_wait.max(queue_wait);
        metrics.total_run_time = metrics.total_run_time.saturating_add(run_time);
        metrics.max_run_time = metrics.max_run_time.max(run_time);
    }
}

/// Multi-threaded job scheduler backing CPU-parallel engine tasks.
pub struct JobSystem {
    shared: Arc<SharedQueue>,
    workers: Vec<JoinHandle<()>>,
    metrics: Option<Arc<Mutex<JobMetrics>>>,
}

impl JobSystem {
    pub fn new(worker_count: usize) -> Self {
        Self::start(worker_count, false)
    }

    /// Creates a scheduler that times worker jobs from [`Self::submit`] and
    /// [`Self::spawn_result`].
    pub fn new_profiled(worker_count: usize) -> Self {
        Self::start(worker_count, true)
    }

    fn start(worker_count: usize, profiling: bool) -> Self {
        let count = worker_count.max(1);
        let shared = Arc::new(SharedQueue {
            state: Mutex::new(QueueState {
                jobs: VecDeque::new(),
                shutdown: false,
            }),
            cv: Condvar::new(),
            pending: AtomicUsize::new(0),
        });
        let mut workers = Vec::with_capacity(count);
        for i in 0..count {
            let shared_clone = Arc::clone(&shared);
            let handle = thread::Builder::new()
                .name(format!("cairn-job-{i}"))
                .spawn(move || {
                    loop {
                        let job = {
                            let mut state = shared_clone.state.lock().unwrap();
                            while state.jobs.is_empty() {
                                if state.shutdown {
                                    return;
                                }
                                state = shared_clone.cv.wait(state).unwrap();
                            }
                            state.jobs.pop_front()
                        };
                        if let Some(j) = job {
                            let _guard = PendingGuard(&shared_clone.pending);
                            j();
                        }
                    }
                })
                .expect("spawn cairn job worker");
            workers.push(handle);
        }
        Self {
            shared,
            workers,
            metrics: profiling.then(Arc::default),
        }
    }

    /// Returns the number of worker threads owned by this scheduler.
    pub fn worker_count(&self) -> usize {
        self.workers.len()
    }

    /// Returns the number of queued or currently executing tasks.
    pub fn pending_count(&self) -> usize {
        self.shared.pending.load(Ordering::Acquire)
    }

    /// Returns a cumulative snapshot for a scheduler created with [`Self::new_profiled`].
    ///
    /// Each job enters the snapshot after its closure exits, before it stops
    /// counting as pending. A typed result may arrive before the timing does.
    pub fn metrics(&self) -> Option<JobMetrics> {
        self.metrics
            .as_ref()
            .map(|metrics| *metrics.lock().unwrap())
    }

    pub fn submit(&self, job: impl FnOnce() + Send + 'static) {
        let boxed: BoxedJob = match &self.metrics {
            Some(metrics) => {
                let submitted_at = Instant::now();
                let metrics = Arc::clone(metrics);
                Box::new(move || {
                    let _timer = JobTimer {
                        metrics: &metrics,
                        submitted_at,
                        started_at: Instant::now(),
                    };
                    job();
                })
            }
            None => Box::new(job),
        };
        let mut state = self.shared.state.lock().unwrap();
        self.shared.pending.fetch_add(1, Ordering::AcqRel);
        state.jobs.push_back(boxed);
        drop(state);
        self.shared.cv.notify_one();
    }

    /// Spawns a typed background task and returns a receiver for its result.
    pub fn spawn_result<T: Send + 'static, F: FnOnce() -> T + Send + 'static>(
        &self,
        f: F,
    ) -> mpsc::Receiver<T> {
        let (tx, rx) = mpsc::channel();
        self.submit(move || {
            let result = f();
            let _ = tx.send(result);
        });
        rx
    }

    /// Executes `f(start, end)` over disjoint sub-ranges covering `0..len`.
    ///
    /// Runs directly on the calling thread when `len <= min_chunk` or only one
    /// worker is configured, avoiding thread-spawn overhead on tiny slices.
    pub fn parallel_for_chunks<F>(&self, len: usize, min_chunk: usize, f: F)
    where
        F: Fn(usize, usize) + Sync,
    {
        if len == 0 {
            return;
        }
        let min_chunk = min_chunk.max(1);
        let chunk_count = len.div_ceil(min_chunk).min(self.worker_count().max(1));
        if chunk_count <= 1 {
            f(0, len);
            return;
        }

        let chunk_size = len.div_ceil(chunk_count);
        let first_end = chunk_size.min(len);
        let f_ref = &f;
        thread::scope(|s| {
            let mut start = first_end;
            while start < len {
                let end = start.saturating_add(chunk_size).min(len);
                s.spawn(move || f_ref(start, end));
                start = end;
            }
            f_ref(0, first_end);
        });
    }

    /// Executes `f(index)` across `0..count` in parallel using scoped worker threads.
    pub fn parallel_for(&self, count: usize, f: impl Fn(usize) + Sync) {
        self.parallel_for_chunks(count, 1, |start, end| {
            for i in start..end {
                f(i);
            }
        });
    }
}

impl Drop for JobSystem {
    fn drop(&mut self) {
        {
            let mut state = self.shared.state.lock().unwrap();
            state.shutdown = true;
        }
        self.shared.cv.notify_all();
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;

    #[test]
    fn job_system_runs_submitted_jobs_and_parallel_for() {
        let js = JobSystem::new(4);
        assert_eq!(js.metrics(), None);
        let sum = Arc::new(AtomicUsize::new(0));
        for i in 1..=10 {
            let s = Arc::clone(&sum);
            js.submit(move || {
                s.fetch_add(i, Ordering::Relaxed);
            });
        }

        let pf_sum = AtomicUsize::new(0);
        js.parallel_for(100, |i| {
            pf_sum.fetch_add(i, Ordering::Relaxed);
        });
        assert_eq!(pf_sum.load(Ordering::Relaxed), (0..100).sum::<usize>());

        drop(js);
        assert_eq!(sum.load(Ordering::Relaxed), 55);
    }

    #[test]
    fn worker_count_clamps_and_reports_pool_size() {
        let js_zero = JobSystem::new(0);
        assert_eq!(js_zero.worker_count(), 1);

        let js_four = JobSystem::new(4);
        assert_eq!(js_four.worker_count(), 4);
    }

    #[test]
    fn pending_count_tracks_queued_and_completed_tasks() {
        let js = JobSystem::new(1);
        assert_eq!(js.pending_count(), 0);

        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));

        let entered_worker = Arc::clone(&entered);
        let release_worker = Arc::clone(&release);
        js.submit(move || {
            entered_worker.wait();
            release_worker.wait();
        });

        // Wait until worker is actively executing the first job.
        entered.wait();
        assert_eq!(js.pending_count(), 1);

        // Enqueue a second job while the single worker is blocked.
        let (done_tx, done_rx) = mpsc::channel();
        js.submit(move || {
            let _ = done_tx.send(());
        });
        assert_eq!(js.pending_count(), 2);

        release.wait();
        done_rx.recv().unwrap();

        // Drain the worker pool so the final task guard is guaranteed dropped.
        drop(js);
    }

    #[test]
    fn pending_count_returns_to_zero_after_completion() {
        let js = JobSystem::new(2);
        let r1 = js.spawn_result(|| 10usize);
        let r2 = js.spawn_result(|| 20usize);
        assert_eq!(r1.recv().unwrap() + r2.recv().unwrap(), 30);

        // Barrier-like round-trip on a single worker isn't needed; wait until
        // the pending decrement after tx.send() finishes.
        while js.pending_count() != 0 {
            thread::yield_now();
        }
        assert_eq!(js.pending_count(), 0);
    }

    #[test]
    fn spawn_result_returns_typed_values_and_handles_dropped_receiver() {
        let js = JobSystem::new(2);
        let rx_num = js.spawn_result(|| 6 * 7);
        let rx_str = js.spawn_result(|| String::from("cairn-ready"));
        assert_eq!(rx_num.recv().unwrap(), 42);
        assert_eq!(rx_str.recv().unwrap(), "cairn-ready");

        // Dropped receiver must not panic the worker.
        let done = Arc::new(AtomicUsize::new(0));
        let done_clone = Arc::clone(&done);
        let rx_dropped = js.spawn_result(move || {
            done_clone.store(1, Ordering::Release);
            123usize
        });
        drop(rx_dropped);
        drop(js);
        assert_eq!(done.load(Ordering::Acquire), 1);
    }

    #[test]
    fn parallel_for_chunks_handles_empty_small_and_large_ranges() {
        let js = JobSystem::new(4);

        // Empty range invokes closure zero times.
        let empty_calls = AtomicUsize::new(0);
        js.parallel_for_chunks(0, 16, |_, _| {
            empty_calls.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(empty_calls.load(Ordering::Relaxed), 0);

        // len < min_chunk runs as a single inline chunk on the calling thread.
        let caller_tid = thread::current().id();
        let small_calls = AtomicUsize::new(0);
        js.parallel_for_chunks(10, 64, |start, end| {
            assert_eq!((start, end), (0, 10));
            assert_eq!(thread::current().id(), caller_tid);
            small_calls.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(small_calls.load(Ordering::Relaxed), 1);

        // min_chunk == 0 is treated as 1.
        let zero_min_sum = AtomicUsize::new(0);
        js.parallel_for_chunks(16, 0, |start, end| {
            let local: usize = (start..end).sum();
            zero_min_sum.fetch_add(local, Ordering::Relaxed);
        });
        assert_eq!(zero_min_sum.load(Ordering::Relaxed), (0..16).sum::<usize>());

        // Large parallel sum across multiple chunks covers every index exactly once.
        let n = 100_000usize;
        let total = AtomicUsize::new(0);
        let chunks = AtomicUsize::new(0);
        js.parallel_for_chunks(n, 1_000, |start, end| {
            assert!(start < end);
            let local: usize = (start..end).sum();
            total.fetch_add(local, Ordering::Relaxed);
            chunks.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(total.load(Ordering::Relaxed), (0..n).sum::<usize>());
        assert_eq!(chunks.load(Ordering::Relaxed), 4);
    }
}
