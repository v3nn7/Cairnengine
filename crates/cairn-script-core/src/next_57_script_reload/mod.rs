//! Frame-boundary reload of a single Cairn SDK script for all its bound entities.
//! A successful reload consumes this frame's tick. Apply the returned deltas once.
//! On error (or no change), the previous instances are still ready for update().

use crate::script_host::ScriptFingerprint;
use crate::scripting::{
    CAIRN_SCRIPT_ABI_VERSION, ScriptTickContext, ScriptTransformDelta, ScriptVTable,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::NativeDll;

#[cfg(test)]
mod tests;

/// Optional, versioned *serialized* state. No pointers or Rust object layouts.
/// Bump the nonzero schema ID whenever the byte format changes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct StateLayout {
    pub schema: u64,
    pub bytes: usize,
}

pub const MAX_STATE_BYTES: usize = 1024 * 1024;

/// One independent, initially unstarted module per entity. Own the library handle
/// here, keep vtable and layout stable, and release the handle only on drop.
/// Snapshot must be read-only. No callback may publish effects during staging.
/// The slot itself pairs on_start with on_destroy, including failed attempts.
pub trait Module {
    fn vtable(&self) -> &ScriptVTable;

    fn layout(&self) -> Option<StateLayout> {
        None
    }

    fn save(&self, _entity: u64, _out: &mut [u8]) -> Result<(), String> {
        Err("state export unavailable".into())
    }

    fn restore(&mut self, _entity: u64, _bytes: &[u8]) -> Result<(), String> {
        Err("state import unavailable".into())
    }
}

impl Module for ScriptVTable {
    fn vtable(&self) -> &ScriptVTable {
        self
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum StatePolicy {
    /// Fail if state would be lost. Stateless scripts can gain initial state.
    #[default]
    Preserve,
    /// Permit an incompatible instance to start from defaults. A failed
    /// transfer of compatible state still aborts the entire transaction.
    ResetIncompatible,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage {
    Read,
    Bindings,
    Context,
    Load,
    Validate,
    Compatibility,
    Save,
    Restore,
    Update,
    Commit,
}

#[derive(Debug, Eq, PartialEq)]
pub struct ReloadError {
    pub stage: Stage,
    pub entity: Option<u64>,
    pub detail: String,
}

impl ReloadError {
    fn new(stage: Stage, entity: Option<u64>, detail: impl ToString) -> Self {
        Self {
            stage,
            entity,
            detail: detail.to_string(),
        }
    }
}

impl fmt::Display for ReloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "script {:?}", self.stage)?;
        if let Some(id) = self.entity {
            write!(f, " for entity {id}")?;
        }
        write!(f, ": {}", self.detail)
    }
}

impl std::error::Error for ReloadError {}

/// Results are in input order. An entity absent from both lists had no
/// previous exported state (including ordinary SDK scripts).
#[derive(Debug)]
#[must_use = "apply the staged deltas once, without ticking the new DLL again"]
pub struct Commit {
    pub generation: u64,
    pub restored: Vec<u64>,
    pub reset: Vec<u64>,
    pub deltas: Vec<(u64, ScriptTransformDelta)>,
}

struct Instance<M: Module> {
    id: u64,
    module: M,
}

impl<M: Module> Instance<M> {
    fn start(id: u64, module: M) -> Self {
        if let Some(start) = module.vtable().on_start {
            start(id);
        }
        Self { id, module }
    }

    fn update(&self, ctx: ScriptTickContext) -> Result<ScriptTransformDelta, ReloadError> {
        let update = self.module.vtable().on_update.ok_or_else(|| {
            ReloadError::new(Stage::Update, Some(self.id), "missing update callback")
        })?;
        let delta = update(ctx);
        // Follow the editor's exact additions/multiplication. Finite offsets
        // alone do not guarantee that the resulting transform stays finite.
        for axis in 0..3 {
            if !(ctx.position[axis] + delta.position_offset[axis]).is_finite()
                || !(ctx.rotation_deg[axis] + delta.rotation_offset_deg[axis]).is_finite()
                || !(ctx.scale[axis] * delta.scale_mul[axis]).is_finite()
            {
                return Err(ReloadError::new(
                    Stage::Update,
                    Some(self.id),
                    "non-finite transform",
                ));
            }
        }
        Ok(delta)
    }
}

impl<M: Module> Drop for Instance<M> {
    fn drop(&mut self) {
        if let Some(destroy) = self.module.vtable().on_destroy {
            destroy(self.id);
        }
    }
}

struct Generation<M: Module> {
    number: u64,
    fingerprint: ScriptFingerprint,
    instances: BTreeMap<u64, Instance<M>>,
}

/// A single script path and binding group. Keep one slot per project script
/// on the editor's main thread. Failed attempts never update the fingerprint.
pub struct ScriptSlot<M: Module> {
    path: PathBuf,
    live: Option<Generation<M>>,
}

impl<M: Module> ScriptSlot<M> {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            live: None,
        }
    }

    pub fn generation(&self) -> u64 {
        self.live.as_ref().map_or(0, |g| g.number)
    }

    pub fn fingerprint(&self) -> Option<ScriptFingerprint> {
        self.live.as_ref().map(|g| g.fingerprint)
    }

    /// Normal tick between polls, on no change, or after an unsuccessful reload.
    pub fn update(&self, ctx: ScriptTickContext) -> Result<ScriptTransformDelta, ReloadError> {
        validate_context(&ctx)?;
        let instance = self
            .live
            .as_ref()
            .and_then(|g| g.instances.get(&ctx.entity_id))
            .ok_or_else(|| ReloadError::new(Stage::Bindings, Some(ctx.entity_id), "not bound"))?;
        instance.update(ctx)
    }

    /// Explicit removal keeps a missing context from silently deleting state.
    pub fn detach(&mut self, entity: u64) -> bool {
        self.live
            .as_mut()
            .is_some_and(|g| g.instances.remove(&entity).is_some())
    }

    /// Read a compiled image once for all instances. The loader must create a
    /// fresh, independent module from these exact bytes (never reopen the path).
    /// Pass a complete frame of contexts. New entities may join, but removing
    /// one requires detach(). Returns None for an unchanged image and bindings.
    pub fn try_reload(
        &mut self,
        frame: &[ScriptTickContext],
        policy: StatePolicy,
        mut load: impl FnMut(u64, &[u8]) -> Result<M, String>,
    ) -> Result<Option<Commit>, ReloadError> {
        let mut ids = BTreeSet::new();
        for ctx in frame {
            validate_context(ctx)?;
            if !ids.insert(ctx.entity_id) {
                return Err(ReloadError::new(
                    Stage::Bindings,
                    Some(ctx.entity_id),
                    "duplicate context",
                ));
            }
        }
        if ids.is_empty() {
            return Err(ReloadError::new(Stage::Bindings, None, "empty frame"));
        }
        if let Some(live) = &self.live
            && let Some(&missing) = live.instances.keys().find(|id| !ids.contains(id))
        {
            return Err(ReloadError::new(
                Stage::Bindings,
                Some(missing),
                "missing context",
            ));
        }

        let (image, fingerprint) =
            read_image(&self.path).map_err(|e| ReloadError::new(Stage::Read, None, e))?;
        if let Some(live) = &self.live
            && live.instances.len() == ids.len()
            && !live.fingerprint.has_content_changed(&fingerprint)
        {
            return Ok(None);
        }
        let generation = self
            .generation()
            .checked_add(1)
            .ok_or_else(|| ReloadError::new(Stage::Commit, None, "generation exhausted"))?;
        let mut commit = Commit {
            generation,
            restored: Vec::new(),
            reset: Vec::new(),
            deltas: Vec::with_capacity(frame.len()),
        };

        // Validate the whole batch before invoking even the first start hook.
        let mut prepared = Vec::with_capacity(frame.len());
        for &ctx in frame {
            let id = ctx.entity_id;
            let module =
                load(id, &image).map_err(|e| ReloadError::new(Stage::Load, Some(id), e))?;
            let table = module.vtable();
            if !table.is_compatible() || table.on_update.is_none() {
                return Err(ReloadError::new(
                    Stage::Validate,
                    Some(id),
                    format!(
                        "expected SDK ABI {CAIRN_SCRIPT_ABI_VERSION} with on_update, got ABI {} (update: {})",
                        table.abi_version,
                        table.on_update.is_some()
                    ),
                ));
            }
            let layout = module.layout();
            if layout.is_some_and(|l| l.schema == 0 || !(1..=MAX_STATE_BYTES).contains(&l.bytes)) {
                return Err(ReloadError::new(
                    Stage::Validate,
                    Some(id),
                    "invalid state layout",
                ));
            }

            let previous = self.live.as_ref().and_then(|g| g.instances.get(&id));
            let transfer =
                match previous.and_then(|old| old.module.layout().map(|l| (&old.module, l))) {
                    Some((old, old_layout)) if layout == Some(old_layout) => {
                        Some((old, old_layout.bytes))
                    }
                    Some(_) if policy == StatePolicy::ResetIncompatible => {
                        commit.reset.push(id);
                        None
                    }
                    Some((_, old_layout)) => {
                        return Err(ReloadError::new(
                            Stage::Compatibility,
                            Some(id),
                            format!("would lose state {old_layout:?} -> {layout:?}"),
                        ));
                    }
                    None => None,
                };
            prepared.push((ctx, module, transfer));
        }

        // Only the new generation is mutated. Each snapshot lives for one
        // iteration. Dropping a partially built batch destroys only its starters.
        let mut instances = BTreeMap::new();
        for (ctx, module, transfer) in prepared {
            let id = ctx.entity_id;
            let snapshot = if let Some((old, len)) = transfer {
                let mut bytes = vec![0; len];
                old.save(id, &mut bytes)
                    .map_err(|e| ReloadError::new(Stage::Save, Some(id), e))?;
                Some(bytes)
            } else {
                None
            };
            let mut next = Instance::start(id, module);
            if let Some(bytes) = snapshot {
                next.module
                    .restore(id, &bytes)
                    .map_err(|e| ReloadError::new(Stage::Restore, Some(id), e))?;
                commit.restored.push(id);
            }
            commit.deltas.push((id, next.update(ctx)?));
            instances.insert(id, next);
        }

        // A concurrent rebuild must not publish a superseded image. Use content,
        // not mtime, just like script_host::HotReloadTracker.
        drop(image);
        let current = ScriptFingerprint::from_path(&self.path)
            .map_err(|e| ReloadError::new(Stage::Commit, None, e))?;
        if fingerprint.has_content_changed(&current) {
            return Err(ReloadError::new(
                Stage::Commit,
                None,
                "image changed during staging",
            ));
        }
        let retired = self.live.replace(Generation {
            number: generation,
            fingerprint: current,
            instances,
        });
        drop(retired);
        Ok(Some(commit))
    }
}

fn read_image(path: &Path) -> io::Result<(Vec<u8>, ScriptFingerprint)> {
    let mut file = File::open(path)?;
    let modified = file
        .metadata()?
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let mut image = Vec::new();
    file.read_to_end(&mut image)?;
    if image.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "empty script image",
        ));
    }
    let fingerprint = ScriptFingerprint::from_bytes(modified, &image);
    Ok((image, fingerprint))
}

fn validate_context(ctx: &ScriptTickContext) -> Result<(), ReloadError> {
    if ctx.abi_version != CAIRN_SCRIPT_ABI_VERSION
        || ctx.dt < 0.0
        || ![ctx.dt, ctx.elapsed]
            .into_iter()
            .chain(ctx.position)
            .chain(ctx.rotation_deg)
            .chain(ctx.scale)
            .all(f32::is_finite)
    {
        return Err(ReloadError::new(
            Stage::Context,
            Some(ctx.entity_id),
            "invalid ABI, time or transform",
        ));
    }
    Ok(())
}
