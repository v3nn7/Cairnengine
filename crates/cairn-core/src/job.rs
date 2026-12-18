//! Multi-threaded worker pool job scheduler (`JobSystem`) with parallel slice execution.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

type BoxedJob = Box<dyn FnOnce() + Send + 'static>;

struct SharedQueue {
    jobs: Mutex<VecDeque<BoxedJob>>,
    cv: Condvar,
    shutdown: Mutex<bool>,
}

/// Multi-threaded job scheduler backing CPU-parallel engine tasks.
pub struct JobSystem {
    shared: Arc<SharedQueue>,
    workers: Vec<JoinHandle<()>>,
}

impl JobSystem {
    pub fn new(worker_count: usize) -> Self {
        let count = worker_count.max(1);
        let shared = Arc::new(SharedQueue {
            jobs: Mutex::new(VecDeque::new()),
            cv: Condvar::new(),
            shutdown: Mutex::new(false),
        });
        let mut workers = Vec::with_capacity(count);
        for i in 0..count {
            let shared_clone = Arc::clone(&shared);
            let handle = thread::Builder::new()
                .name(format!("cairn-job-{i}"))
                .spawn(move || {
                    loop {
                        let job = {
                            let mut queue = shared_clone.jobs.lock().unwrap();
                            while queue.is_empty() {
                                if *shared_clone.shutdown.lock().unwrap() {
                                    return;
                                }
                                queue = shared_clone.cv.wait(queue).unwrap();
                            }
                            queue.pop_front()
                        };
                        if let Some(j) = job {
                            j();
                        }
                    }
                })
                .expect("spawn cairn job worker");
            workers.push(handle);
        }
        Self { shared, workers }
    }

    pub fn worker_count(&self) -> usize {
        self.workers.len()
    }

    pub fn submit(&self, job: impl FnOnce() + Send + 'static) {
        let mut queue = self.shared.jobs.lock().unwrap();
        queue.push_back(Box::new(job));
        self.shared.cv.notify_one();
    }

    /// Executes `f(index)` across `0..count` in parallel using scoped worker threads.
    pub fn parallel_for(&self, count: usize, f: impl Fn(usize) + Sync) {
        if count == 0 {
            return;
        }
        let chunk_count = self.workers.len().min(count);
        let chunk_size = count.div_ceil(chunk_count);
        let f_ref = &f;
        thread::scope(|s| {
            for chunk_idx in 0..chunk_count {
                let start = chunk_idx * chunk_size;
                let end = (start + chunk_size).min(count);
                s.spawn(move || {
                    for i in start..end {
                        f_ref(i);
                    }
                });
            }
        });
    }
}

impl Drop for JobSystem {
    fn drop(&mut self) {
        *self.shared.shutdown.lock().unwrap() = true;
        self.shared.cv.notify_all();
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn job_system_runs_submitted_jobs_and_parallel_for() {
        let js = JobSystem::new(4);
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
}
