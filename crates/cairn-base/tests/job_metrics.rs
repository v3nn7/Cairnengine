use cairn_base::noise::{FbmConfig, fbm_2d};
use cairn_base::{JobMetrics, JobSystem};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(10);
const SAMPLES_PER_JOB: u32 = 1024;

fn wait_for_idle(jobs: &JobSystem) {
    let started_at = Instant::now();
    while jobs.pending_count() != 0 {
        assert!(started_at.elapsed() < TIMEOUT, "worker pool did not drain");
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn metrics_distinguish_queue_wait_and_run_time() {
    let jobs = JobSystem::new_profiled(1);
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    jobs.submit(move || {
        started_tx.send(()).unwrap();
        let _ = release_rx.recv();
    });

    started_rx.recv_timeout(TIMEOUT).unwrap();
    let running_since = Instant::now();
    let queued = jobs.spawn_result(|| 42);
    let queued_since = Instant::now();
    assert_eq!(jobs.pending_count(), 2);
    assert_eq!(jobs.metrics(), Some(JobMetrics::default()));

    thread::sleep(Duration::from_millis(5));
    let released_at = Instant::now();
    release_tx.send(()).unwrap();
    assert_eq!(queued.recv_timeout(TIMEOUT).unwrap(), 42);
    wait_for_idle(&jobs);

    let metrics = jobs.metrics().unwrap();
    assert_eq!(metrics.finished_jobs, 2);
    assert!(metrics.max_queue_wait >= released_at.duration_since(queued_since));
    assert!(metrics.max_run_time >= released_at.duration_since(running_since));
    assert!(metrics.total_queue_wait >= metrics.max_queue_wait);
    assert!(metrics.total_run_time >= metrics.max_run_time);
}

#[cfg(panic = "unwind")]
#[test]
fn metrics_record_a_job_that_unwinds() {
    let jobs = JobSystem::new_profiled(1);
    let result = jobs.spawn_result::<(), _>(|| panic!("test job panic"));
    assert_eq!(
        result.recv_timeout(TIMEOUT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    wait_for_idle(&jobs);
    assert_eq!(jobs.metrics().unwrap().finished_jobs, 1);
}

fn sum_noise_row(row: u32) -> f32 {
    let config = FbmConfig::default();
    let y = row as f32 * 0.17;
    (0..SAMPLES_PER_JOB)
        .map(|x| fbm_2d(x as f32 * 0.13, y, &config))
        .sum()
}

#[test]
fn profiled_pool_runs_procedural_noise_jobs() {
    const JOB_COUNT: u32 = 64;

    let expected: Vec<_> = (0..JOB_COUNT).map(sum_noise_row).collect();
    let jobs = JobSystem::new_profiled(2);
    let results: Vec<_> = (0..JOB_COUNT)
        .map(|row| jobs.spawn_result(move || sum_noise_row(row)))
        .collect();
    for (result, expected) in results.into_iter().zip(expected) {
        assert_eq!(result.recv_timeout(TIMEOUT).unwrap(), expected);
    }
    wait_for_idle(&jobs);

    let metrics = jobs.metrics().unwrap();
    assert_eq!(metrics.finished_jobs, u64::from(JOB_COUNT));
    assert!(!metrics.total_run_time.is_zero());
    let count = metrics.finished_jobs as f64;
    println!(
        "{JOB_COUNT} jobs x {SAMPLES_PER_JOB} FBM samples, {} workers, queue wait mean/max {:.3}/{:.3} ms, run time mean/max {:.3}/{:.3} ms",
        jobs.worker_count(),
        metrics.total_queue_wait.as_secs_f64() * 1000.0 / count,
        metrics.max_queue_wait.as_secs_f64() * 1000.0,
        metrics.total_run_time.as_secs_f64() * 1000.0 / count,
        metrics.max_run_time.as_secs_f64() * 1000.0,
    );
}
