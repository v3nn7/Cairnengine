//! Bounded, per-project model imports on the editor's existing job pool.
//! Only the worker touches files. Polling, cancellation and enqueueing never
//! wait for a decoder, a filesystem operation or a worker to finish.

mod publish;

use crate::glb;
use anyhow::{Context, Result, anyhow, ensure};
use cairn_base::{JobSystem, Uuid};
use std::{
    collections::VecDeque,
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf, absolute},
    sync::{Arc, Mutex},
};

/// Includes uncollected results, so a stalled UI cannot accumulate reports.
pub const CAPACITY: usize = 32;

/// Identifies a request, independently of the project's asset GUIDs.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ImportId(pub Uuid);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Progress {
    Queued,
    CheckingPaths,
    /// Includes GLB preflight and embedding local glTF resources.
    Packing,
    /// The caller's CPU decoder is checking the exact candidate bytes.
    Validating,
    Writing {
        written: usize,
        total: usize,
    },
    Syncing,
    /// Cancellation has closed. Publication can still fail, e.g. on collision.
    Publishing,
    Cancelling,
    /// The result is ready for `try_recv`.
    Finished,
}

#[derive(Debug)]
pub enum ImportOutcome {
    Imported {
        /// Forward slashes, suitable for the editor's model path.
        relative_path: String,
        /// Also includes decoder and cleanup warnings.
        report: Box<glb::Report>,
    },
    Cancelled,
    Failed(anyhow::Error),
}

#[derive(Debug)]
pub struct CompletedImport {
    pub id: ImportId,
    pub source: PathBuf,
    pub outcome: ImportOutcome,
}

struct Request {
    id: ImportId,
    source: PathBuf,
    name: String,
}

impl Request {
    fn finish(self, outcome: ImportOutcome) -> CompletedImport {
        CompletedImport {
            id: self.id,
            source: self.source,
            outcome,
        }
    }
}

#[derive(Default)]
struct State {
    waiting: VecDeque<Request>,
    active: Option<(ImportId, Progress)>,
    ready: VecDeque<CompletedImport>,
    // Also true while the pool has not started our worker yet.
    scheduled: bool,
}

impl State {
    fn cancel_active(&mut self, id: ImportId) -> bool {
        if let Some((current, stage)) = &mut self.active
            && *current == id
            && !matches!(stage, Progress::Publishing | Progress::Cancelling)
        {
            *stage = Progress::Cancelling;
            return true;
        }
        false
    }
}

type Validator = dyn Fn(&[u8]) -> Result<Vec<String>> + Send + Sync;

struct Shared {
    root: PathBuf,
    validate: Box<Validator>,
    state: Mutex<State>,
}

/// One FIFO consumer per project limits peak model memory and orders collisions.
/// Dropping the queue discards waiting requests and cancels pre-publication work.
pub struct ImportQueue(Arc<Shared>);

impl ImportQueue {
    /// Pass the runtime's CPU decoder, returning its warnings or an error.
    /// This keeps the tools crate independent of the renderer and GPU.
    pub fn new(
        root: impl AsRef<Path>,
        validate: impl Fn(&[u8]) -> Result<Vec<String>> + Send + Sync + 'static,
    ) -> Result<Self> {
        Ok(Self(Arc::new(Shared {
            root: absolute(root)?,
            validate: Box::new(validate),
            state: Mutex::default(),
        })))
    }

    /// Schedules a .glb or .gltf file. No I/O or decoding on the calling thread.
    /// The filename alone determines the output under the project's assets/.
    pub fn enqueue(&self, jobs: &JobSystem, source: impl AsRef<Path>) -> Result<ImportId> {
        let source = absolute(source)?;
        let name = source
            .file_name()
            .and_then(|s| s.to_str())
            .context("expected a UTF-8 model filename")?;
        let (stem, extension) = name.rsplit_once('.').context("expected .glb or .gltf")?;
        ensure!(
            !name.starts_with('.') && !name.contains([':', '\\', '\0']),
            "expected a visible model filename without path separators or streams"
        );
        let name = if extension.eq_ignore_ascii_case("gltf") {
            format!("{stem}.glb")
        } else {
            ensure!(
                extension.eq_ignore_ascii_case("glb"),
                "expected .glb or .gltf"
            );
            name.to_owned()
        };
        let id = ImportId(Uuid::new_v4());
        let mut state = self.0.state.lock().unwrap();
        let count = state.waiting.len() + usize::from(state.active.is_some()) + state.ready.len();
        ensure!(count < CAPACITY, "asset import queue full");
        state.waiting.push_back(Request { id, source, name });
        if !state.scheduled {
            state.scheduled = true;
            drop(state);
            let shared = Arc::clone(&self.0);
            jobs.submit(move || shared.run());
        }
        Ok(id)
    }

    /// None for unknown IDs and already collected results.
    pub fn progress(&self, id: ImportId) -> Option<Progress> {
        let state = self.0.state.lock().unwrap();
        if let Some((current, stage)) = state.active
            && current == id
        {
            return Some(stage);
        }
        if state.waiting.iter().any(|r| r.id == id) {
            return Some(Progress::Queued);
        }
        state
            .ready
            .iter()
            .any(|r| r.id == id)
            .then_some(Progress::Finished)
    }

    /// True guarantees this request cannot publish. Packing, decoder calls and
    /// sync are cooperative boundaries. Waiting requests finish immediately.
    pub fn cancel(&self, id: ImportId) -> bool {
        let mut state = self.0.state.lock().unwrap();
        if let Some(i) = state.waiting.iter().position(|r| r.id == id) {
            let request = state.waiting.remove(i).unwrap();
            state
                .ready
                .push_back(request.finish(ImportOutcome::Cancelled));
            return true;
        }
        state.cancel_active(id)
    }

    /// Collect a single terminal result in completion order, without blocking.
    pub fn try_recv(&self) -> Option<CompletedImport> {
        self.0.state.lock().unwrap().ready.pop_front()
    }
}

impl Drop for ImportQueue {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap();
        state.waiting.clear();
        if let Some((id, _)) = state.active {
            state.cancel_active(id);
        }
    }
}

impl Shared {
    fn run(&self) {
        loop {
            let request = {
                let mut state = self.state.lock().unwrap();
                let Some(request) = state.waiting.pop_front() else {
                    state.scheduled = false;
                    return;
                };
                state.active = Some((request.id, Progress::CheckingPaths));
                request
            };
            // Decoder panics must not strand later requests or kill a shared worker.
            let result = catch_unwind(AssertUnwindSafe(|| self.import(&request)))
                .unwrap_or_else(|_| Err(anyhow!("asset import worker panicked")));
            let mut state = self.state.lock().unwrap();
            let (_, stage) = state.active.take().unwrap();
            let outcome = if stage == Progress::Cancelling {
                ImportOutcome::Cancelled
            } else {
                result.unwrap_or_else(ImportOutcome::Failed)
            };
            state.ready.push_back(request.finish(outcome));
        }
    }

    // The same lock arbitrates cancellation and the final Publishing transition.
    // No filesystem or user code runs while holding it.
    fn advance(&self, next: Progress) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        let (_, stage) = state.active.as_mut().unwrap();
        ensure!(*stage != Progress::Cancelling, "import cancelled");
        *stage = next;
        Ok(())
    }

    fn import(&self, request: &Request) -> Result<ImportOutcome> {
        let dir = self.root.join("assets");
        let target = dir.join(&request.name);
        ensure!(!target.try_exists()?, "{} already exists", target.display());
        ensure!(
            fs::metadata(&request.source)
                .context("cannot inspect source")?
                .is_file(),
            "expected a regular source file"
        );
        self.advance(Progress::Packing)?;
        let (mut report, candidate) = glb::pack(&request.source).context("model preflight")?;
        ensure!(report.errors.is_empty(), "{}", report.errors.join("\n"));
        let bytes = candidate.context("no validated GLB candidate")?;
        self.advance(Progress::Validating)?;
        report
            .warnings
            .extend((self.validate)(&bytes).context("model decoder")?);
        self.advance(Progress::Writing {
            written: 0,
            total: bytes.len(),
        })?;
        fs::create_dir_all(&dir)?;
        ensure!(
            dir.canonicalize()? == self.root.canonicalize()?.join("assets"),
            "assets must be a real project directory"
        );
        publish::save(
            &target,
            request.id,
            &bytes,
            |next| self.advance(next),
            &mut report.warnings,
        )
        .with_context(|| format!("cannot publish {}", target.display()))?;
        Ok(ImportOutcome::Imported {
            relative_path: format!("assets/{}", request.name),
            report: Box::new(report),
        })
    }
}

#[cfg(test)]
mod tests;
