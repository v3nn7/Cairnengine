use super::*;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

const ARCH: &[u8] = include_bytes!("../../../../examples/stone-arch/assets/arch.glb");
const TIMEOUT: Duration = Duration::from_secs(15);

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("cairn-import-test-{}", Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn source(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    fn files(&self) -> usize {
        fs::read_dir(&self.0).unwrap().count()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn imports_exact_glb_once_and_rejects_duplicate_without_overwrite() {
    let project = Project::new();
    let source = project.source("arch.GLB", ARCH);
    let jobs = JobSystem::new(2);
    let caller = thread::current().id();
    let queue = ImportQueue::new(&project.0, move |bytes| {
        assert_ne!(thread::current().id(), caller);
        assert_eq!(bytes, ARCH);
        Ok(vec!["decoder warning".into()])
    })
    .unwrap();
    let first = queue.enqueue(&jobs, &source).unwrap();
    let second = queue.enqueue(&jobs, &source).unwrap();
    drop(jobs); // deterministic drain of this test's pool
    assert_eq!(queue.progress(first), Some(Progress::Finished));
    assert!(!queue.cancel(first));
    let done = queue.try_recv().unwrap();
    assert_eq!(done.id, first);
    assert_eq!(done.source, source);
    let ImportOutcome::Imported {
        relative_path,
        report,
    } = done.outcome
    else {
        panic!("unexpected result: {:?}", done.outcome);
    };
    assert_eq!(relative_path, "assets/arch.GLB");
    assert_eq!(fs::read(project.0.join(relative_path)).unwrap(), ARCH);
    assert_eq!(report.bytes, ARCH.len());
    assert_eq!(report.sha256, glb::check(ARCH).sha256);
    assert!(report.warnings.iter().any(|w| w == "decoder warning"));
    assert_eq!(queue.progress(first), None);
    let duplicate = queue.try_recv().unwrap();
    assert_eq!(duplicate.id, second);
    assert!(matches!(duplicate.outcome, ImportOutcome::Failed(_)));
    assert!(queue.try_recv().is_none());
    assert_eq!(fs::read_dir(project.0.join("assets")).unwrap().count(), 1);
}

#[test]
fn packs_external_buffer_and_validates_the_published_bytes() {
    let project = Project::new();
    let source = project.source(
        "triangle.gltf",
        br#"{
        "asset":{"version":"2.0"},
        "scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
        "buffers":[{"uri":"mesh.bin","byteLength":36}],
        "bufferViews":[{"buffer":0,"byteLength":36}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}]
    }"#,
    );
    let positions: Vec<_> = [0f32, 0., 0., 1., 0., 0., 0., 1., 0.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    project.source("mesh.bin", &positions);
    let jobs = JobSystem::new(1);
    let (tx, rx) = mpsc::channel();
    let queue = ImportQueue::new(&project.0, move |bytes| {
        tx.send(bytes.to_vec())?;
        Ok(vec![])
    })
    .unwrap();
    queue.enqueue(&jobs, source).unwrap();
    drop(jobs);
    let done = queue.try_recv().unwrap();
    let ImportOutcome::Imported {
        relative_path,
        report,
    } = done.outcome
    else {
        panic!("unexpected result: {:?}", done.outcome);
    };
    assert_eq!(relative_path, "assets/triangle.glb");
    assert_eq!(report.triangles, 1);
    let bytes = fs::read(project.0.join(relative_path)).unwrap();
    assert_eq!(rx.try_recv().unwrap(), bytes);
    assert!(glb::check(&bytes).errors.is_empty());
}

#[test]
fn rejects_bad_names_bad_geometry_and_decoder_errors_before_writing() {
    let project = Project::new();
    let jobs = JobSystem::new(1);
    let queue = ImportQueue::new(&project.0, |_| anyhow::bail!("invalid pixels")).unwrap();
    for name in ["mesh.obj", "file", ".hidden.glb"] {
        assert!(queue.enqueue(&jobs, name).is_err());
    }
    project.source("mesh.bin", &[0; 4]);
    let no_mesh = project.source(
        "empty.gltf",
        br#"{
        "asset":{"version":"2.0"}, "buffers":[{"uri":"mesh.bin","byteLength":4}]
    }"#,
    );
    for source in [
        project.source("broken.glb", b"glTF"),
        no_mesh,
        project.source("arch.glb", ARCH),
    ] {
        queue.enqueue(&jobs, source).unwrap();
    }
    drop(jobs);
    for expected in ["preflight", "no supported triangles", "invalid pixels"] {
        let ImportOutcome::Failed(error) = queue.try_recv().unwrap().outcome else {
            panic!("should have failed: {expected}");
        };
        assert!(format!("{error:#}").contains(expected), "{error:#}");
    }
    assert!(!project.0.join("assets").exists());
}

#[test]
fn cancels_waiting_and_active_jobs_without_blocking_the_ui() {
    let project = Project::new();
    let source = project.source("arch.glb", ARCH);
    let jobs = JobSystem::new(2);
    let (entered, ready) = mpsc::channel();
    let (resume, blocked) = mpsc::channel();
    let blocked = Mutex::new(blocked);
    let queue = ImportQueue::new(&project.0, move |_| {
        entered.send(())?;
        blocked.lock().unwrap().recv_timeout(TIMEOUT)?;
        Ok(vec![])
    })
    .unwrap();
    let active = queue.enqueue(&jobs, &source).unwrap();
    ready.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(queue.progress(active), Some(Progress::Validating));
    let waiting = queue.enqueue(&jobs, &source).unwrap();
    assert_eq!(queue.progress(waiting), Some(Progress::Queued));
    assert!(queue.cancel(waiting));
    assert!(!queue.cancel(waiting));
    let cancelled = queue.try_recv().unwrap();
    assert_eq!(cancelled.id, waiting);
    assert!(matches!(cancelled.outcome, ImportOutcome::Cancelled));
    assert!(queue.cancel(active));
    assert_eq!(queue.progress(active), Some(Progress::Cancelling));
    assert!(!queue.cancel(active));
    assert!(queue.try_recv().is_none());
    resume.send(()).unwrap();
    drop(jobs);
    let done = queue.try_recv().unwrap();
    assert_eq!(done.id, active);
    assert!(matches!(done.outcome, ImportOutcome::Cancelled));
    assert!(!project.0.join("assets").exists());
    assert!(queue.try_recv().is_none());
}

#[test]
fn bounded_until_drained_and_drop_discards_waiting_work() {
    let project = Project::new();
    let source = project.source("arch.glb", ARCH);
    let jobs = JobSystem::new(1);
    let (release, worker) = mpsc::channel();
    jobs.submit(move || {
        let _ = worker.recv_timeout(TIMEOUT);
    });
    let queue = ImportQueue::new(&project.0, |_| Ok(vec![])).unwrap();
    let ids: Vec<_> = (0..CAPACITY)
        .map(|_| queue.enqueue(&jobs, &source).unwrap())
        .collect();
    assert!(queue.cancel(ids[0]));
    assert!(queue.enqueue(&jobs, &source).is_err());
    assert_eq!(queue.try_recv().unwrap().id, ids[0]);
    queue.enqueue(&jobs, &source).unwrap();
    drop(queue);
    release.send(()).unwrap();
    drop(jobs);
    assert!(!project.0.join("assets").exists());
}

#[test]
fn decoder_panic_does_not_strand_the_queue_or_the_pool() {
    let project = Project::new();
    let source = project.source("arch.glb", ARCH);
    let jobs = JobSystem::new(1);
    let first = AtomicBool::new(true);
    let queue = ImportQueue::new(&project.0, move |_| {
        assert!(!first.swap(false, Ordering::Relaxed), "test decoder panic");
        Ok(vec![])
    })
    .unwrap();
    for _ in 0..2 {
        queue.enqueue(&jobs, &source).unwrap();
    }
    let alive = jobs.spawn_result(|| true);
    drop(jobs);
    assert!(alive.try_recv().unwrap());
    assert!(matches!(
        queue.try_recv().unwrap().outcome,
        ImportOutcome::Failed(_)
    ));
    assert!(matches!(
        queue.try_recv().unwrap().outcome,
        ImportOutcome::Imported { .. }
    ));
}

#[test]
fn chunk_progress_and_last_cancellation_gate_leave_no_partial_files() {
    let project = Project::new();
    let target = project.0.join("model.glb");
    let queue = ImportQueue::new(&project.0, |_| Ok(vec![])).unwrap();
    for at_publication in [false, true] {
        let id = ImportId(Uuid::new_v4());
        queue.0.state.lock().unwrap().active = Some((id, Progress::Validating));
        let mut previous = 0;
        let mut cancelled = false;
        let result = publish::save(
            &target,
            id,
            ARCH,
            |next| {
                assert!(!target.exists());
                if let Progress::Writing { written, total } = next {
                    assert!(written > previous && written <= total);
                    assert_eq!(total, ARCH.len());
                    previous = written;
                }
                if matches!(
                    (at_publication, next),
                    (true, Progress::Publishing) | (false, Progress::Writing { .. })
                ) {
                    cancelled = queue.cancel(id);
                }
                queue.0.advance(next)
            },
            &mut Vec::new(),
        );
        assert!(result.is_err() && cancelled);
        assert_eq!(previous == ARCH.len(), at_publication);
        assert_eq!(project.files(), 0);
    }
}

#[test]
fn concurrent_creator_wins_without_clobber_or_late_cancellation() {
    let project = Project::new();
    let target = project.0.join("model.glb");
    let queue = ImportQueue::new(&project.0, |_| Ok(vec![])).unwrap();
    let id = ImportId(Uuid::new_v4());
    queue.0.state.lock().unwrap().active = Some((id, Progress::Validating));
    let result = publish::save(
        &target,
        id,
        ARCH,
        |next| {
            queue.0.advance(next)?;
            if next == Progress::Publishing {
                assert!(!queue.cancel(id));
                fs::write(&target, b"other creator")?;
            }
            Ok(())
        },
        &mut Vec::new(),
    );
    assert!(result.is_err());
    assert_eq!(fs::read(target).unwrap(), b"other creator");
    assert_eq!(project.files(), 1);
}

#[test]
fn closing_project_during_validation_suppresses_publication() {
    let project = Project::new();
    let jobs = JobSystem::new(1);
    let (entered, ready) = mpsc::channel();
    let (resume, blocked) = mpsc::channel();
    let blocked = Mutex::new(blocked);
    let queue = ImportQueue::new(&project.0, move |_| {
        entered.send(())?;
        blocked.lock().unwrap().recv_timeout(TIMEOUT)?;
        Ok(vec![])
    })
    .unwrap();
    queue
        .enqueue(&jobs, project.source("arch.glb", ARCH))
        .unwrap();
    ready.recv_timeout(TIMEOUT).unwrap();
    drop(queue);
    resume.send(()).unwrap();
    drop(jobs);
    assert!(!project.0.join("assets").exists());
}

#[test]
fn staging_collision_preserves_the_other_file() {
    let project = Project::new();
    let id = ImportId(Uuid::new_v4());
    let temp = project.source(&format!(".cairn-import-{}.tmp", id.0), b"reserved");
    let target = project.0.join("model.glb");
    let result = publish::save(&target, id, ARCH, |_| Ok(()), &mut Vec::new());
    assert!(result.is_err());
    assert_eq!(fs::read(temp).unwrap(), b"reserved");
    assert!(!target.exists());
    assert_eq!(project.files(), 1);
}
