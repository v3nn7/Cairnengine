//! Transactional reload of a complete set of pipelines per WGSL source.
//!
//! Feed final WGSL snapshots in watcher order. Run one or more reloads at a
//! frame boundary on the rendering thread. See README.md for SceneRenderer.

mod gpu;
mod interface;

use std::collections::{HashMap, VecDeque};
use std::mem;

use anyhow::{Context, Result, ensure};

use crate::shader_variant::hash_bytes_fnv1a;
use interface::Interface;

/// Bound the text retained for each queued or compiled version.
pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Change {
    /// The active program already has exactly this WGSL.
    Unchanged,
    /// Reused a previous successful program without recompiling.
    Restored,
    /// Validated and built a new program.
    Rebuilt,
}

/// On error the old program and all cache entries remain intact.
#[derive(Debug)]
#[must_use]
pub struct ReloadReport {
    pub label: String,
    pub revision: u64,
    pub outcome: Result<Change>,
}

/// One owner per device and fixed pipeline configuration. P includes every
/// pipeline using the module, so a single replacement commits the entire set.
pub struct ShaderReload<P> {
    device: wgpu::Device,
    state: State<P>,
}

impl<P> ShaderReload<P> {
    /// The active program is never evicted, including when history is disabled.
    pub fn new(device: &wgpu::Device, history_per_program: usize) -> Self {
        Self {
            device: device.clone(),
            state: State::new(history_per_program),
        }
    }

    /// Seed a slot with the working program built at startup from this exact
    /// final WGSL on this device. Labels must be unique, also across variants.
    pub fn register(&mut self, label: &str, source: &str, initial: P) -> Result<()> {
        self.state.register(label, source, initial)
    }

    pub fn active(&self, label: &str) -> Option<&P> {
        self.state.slots.get(label).map(|slot| &slot.active.program)
    }

    pub fn pending_len(&self) -> usize {
        self.state.pending.len()
    }

    /// Submit a snapshot or its read/preprocessing error. Allocate positive
    /// revisions at notification time, before any asynchronous I/O. An error
    /// supersedes an older pending edit too. Returns false for stale revisions.
    pub fn enqueue(
        &mut self,
        label: &str,
        revision: u64,
        snapshot: Result<String>,
    ) -> Result<bool> {
        self.state.enqueue(label, revision, snapshot)
    }

    /// Process at most one pending edit. Build all dependent pipelines on the
    /// same device with the existing explicit layouts. Do not mutate live state
    /// inside build. The returned bundle is published only after both error
    /// scopes (module and pipeline creation) have completed successfully.
    pub async fn process_next(
        &mut self,
        build: impl FnOnce(&wgpu::Device, &str, &wgpu::ShaderModule) -> Result<P>,
    ) -> Option<ReloadReport> {
        let device = &self.device;
        self.state
            .process_next(async move |label, source| {
                gpu::compile(device, label, source, build).await
            })
            .await
    }
}

#[derive(PartialEq, Eq)]
struct Source {
    // Hash is a quick rejection only. Equality also checks every byte.
    hash: u64,
    text: Box<str>,
}

impl Source {
    fn new(text: Box<str>) -> Self {
        Self {
            hash: hash_bytes_fnv1a(text.as_bytes()),
            text,
        }
    }
}

struct Compiled<P> {
    source: Source,
    program: P,
}

struct Slot<P> {
    interface: Interface,
    latest: u64,
    active: Compiled<P>,
    history: VecDeque<Compiled<P>>,
}

struct Edit {
    label: String,
    source: Box<str>,
}

struct State<P> {
    slots: HashMap<String, Slot<P>>,
    // Only registered labels can enter this FIFO, at most once per label.
    pending: VecDeque<Edit>,
    history_limit: usize,
}

impl<P> State<P> {
    fn new(history_limit: usize) -> Self {
        Self {
            slots: HashMap::new(),
            pending: VecDeque::new(),
            history_limit,
        }
    }

    fn register(&mut self, label: &str, source: &str, program: P) -> Result<()> {
        ensure!(!label.trim().is_empty(), "Missing shader label");
        ensure!(
            !self.slots.contains_key(label),
            "Already registered {label}"
        );
        ensure!(
            source.len() <= MAX_SOURCE_BYTES,
            "{label} exceeds WGSL size limit"
        );
        let interface = Interface::read(label, source)?;
        self.slots.insert(
            label.to_owned(),
            Slot {
                interface,
                latest: 0,
                active: Compiled {
                    source: Source::new(source.into()),
                    program,
                },
                history: VecDeque::new(),
            },
        );
        Ok(())
    }

    fn enqueue(&mut self, label: &str, revision: u64, snapshot: Result<String>) -> Result<bool> {
        let slot = self
            .slots
            .get_mut(label)
            .with_context(|| format!("Unknown shader {label}"))?;
        if revision <= slot.latest {
            return Ok(false);
        }
        slot.latest = revision;
        let source = snapshot
            .and_then(|text| {
                ensure!(
                    text.len() <= MAX_SOURCE_BYTES,
                    "{label} exceeds WGSL size limit"
                );
                Ok(text.into_boxed_str())
            })
            .inspect_err(|_| self.pending.retain(|edit| edit.label != label))
            .with_context(|| format!("Could not load {label} revision {revision}"))?;
        if let Some(edit) = self.pending.iter_mut().find(|edit| edit.label == label) {
            edit.source = source;
        } else {
            self.pending.push_back(Edit {
                label: label.to_owned(),
                source,
            });
        }
        Ok(true)
    }

    async fn process_next(
        &mut self,
        build: impl AsyncFnOnce(&str, &str) -> Result<P>,
    ) -> Option<ReloadReport> {
        let Edit { label, source } = self.pending.pop_front()?;
        // A queued label always has a registered slot. Slots live for the queue's lifetime.
        let slot = self.slots.get_mut(&label).expect("registered shader");
        let outcome = slot
            .replace(&label, Source::new(source), self.history_limit, build)
            .await;
        Some(ReloadReport {
            label,
            revision: slot.latest,
            outcome,
        })
    }
}

impl<P> Slot<P> {
    async fn replace(
        &mut self,
        label: &str,
        source: Source,
        history_limit: usize,
        build: impl AsyncFnOnce(&str, &str) -> Result<P>,
    ) -> Result<Change> {
        if self.active.source == source {
            return Ok(Change::Unchanged);
        }
        let (candidate, change) =
            if let Some(i) = self.history.iter().position(|p| p.source == source) {
                (
                    self.history.remove(i).expect("matched history entry"),
                    Change::Restored,
                )
            } else {
                self.interface.check(label, &source.text)?;
                let program = build(label, &source.text)
                    .await
                    .with_context(|| format!("Could not build {label}"))?;
                (Compiled { source, program }, Change::Rebuilt)
            };

        let previous = mem::replace(&mut self.active, candidate);
        if history_limit != 0 {
            self.history.push_front(previous);
            self.history.truncate(history_limit);
        }
        Ok(change)
    }
}

#[cfg(test)]
mod tests;
