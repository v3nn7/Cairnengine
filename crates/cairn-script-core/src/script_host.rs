//! Native `cdylib` script host ABI contract, hot-reload state tracker, and dispatch table.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Magic identifier (`"CRNS"`) stamped into every [`ScriptHostVTable`].
pub const SCRIPT_HOST_ABI_MAGIC: u32 = 0x4352_4E53;

/// Major version of the native script host C-ABI.
pub const SCRIPT_HOST_ABI_MAJOR: u16 = 1;

/// Minor version of the native script host C-ABI.
pub const SCRIPT_HOST_ABI_MINOR: u16 = 0;

/// Default exported symbol name for native script host vtables.
pub const DEFAULT_SCRIPT_EXPORT_SYMBOL: &str = "cairn_script_host_vtable";

/// Semantic C-ABI version shared between the engine host and native `cdylib` modules.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AbiVersion {
    pub major: u16,
    pub minor: u16,
}

impl AbiVersion {
    /// Current ABI version compiled into this host binary.
    pub const CURRENT: Self = Self {
        major: SCRIPT_HOST_ABI_MAJOR,
        minor: SCRIPT_HOST_ABI_MINOR,
    };

    /// Creates a new ABI version pair.
    #[must_use]
    pub const fn new(major: u16, minor: u16) -> Self {
        Self { major, minor }
    }

    /// Returns `true` when `self` (a module ABI) can safely load into `host`.
    ///
    /// Major versions must match exactly, and the module minor version must not exceed
    /// the host minor version.
    #[must_use]
    pub const fn is_compatible_with(self, host: Self) -> bool {
        self.major == host.major && self.minor <= host.minor
    }
}

impl Default for AbiVersion {
    fn default() -> Self {
        Self::CURRENT
    }
}

impl fmt::Display for AbiVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// Result status code returned across the C-ABI boundary by script callbacks.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ScriptHostStatus {
    #[default]
    Ok = 0,
    AbiMismatch = 1,
    InvalidHandle = 2,
    PanicTrapped = 3,
    NotFound = 4,
    Error = -1,
}

/// C-ABI snapshot supplied to native script `on_start` and `on_update` callbacks.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScriptHostContext {
    pub abi_version: AbiVersion,
    pub entity_id: u64,
    pub frame_index: u64,
    pub delta_time: f32,
    pub elapsed_time: f32,
    pub position: [f32; 3],
    pub rotation_euler_deg: [f32; 3],
    pub scale: [f32; 3],
    pub flags: u32,
}

impl ScriptHostContext {
    /// Builds a context snapshot from `glam` transform vectors.
    #[must_use]
    pub fn from_glam(
        entity_id: u64,
        frame_index: u64,
        delta_time: f32,
        elapsed_time: f32,
        position: Vec3,
        rotation_euler_deg: Vec3,
        scale: Vec3,
    ) -> Self {
        Self {
            abi_version: AbiVersion::CURRENT,
            entity_id,
            frame_index,
            delta_time,
            elapsed_time,
            position: position.to_array(),
            rotation_euler_deg: rotation_euler_deg.to_array(),
            scale: scale.to_array(),
            flags: 0,
        }
    }

    /// Returns the entity position as a [`Vec3`].
    #[must_use]
    pub fn position_vec3(&self) -> Vec3 {
        Vec3::from_array(self.position)
    }

    /// Returns the entity Euler rotation (degrees) as a [`Vec3`].
    #[must_use]
    pub fn rotation_vec3(&self) -> Vec3 {
        Vec3::from_array(self.rotation_euler_deg)
    }

    /// Returns the entity scale as a [`Vec3`].
    #[must_use]
    pub fn scale_vec3(&self) -> Vec3 {
        Vec3::from_array(self.scale)
    }
}

impl Default for ScriptHostContext {
    fn default() -> Self {
        Self {
            abi_version: AbiVersion::CURRENT,
            entity_id: 0,
            frame_index: 0,
            delta_time: 0.0,
            elapsed_time: 0.0,
            position: [0.0; 3],
            rotation_euler_deg: [0.0; 3],
            scale: [1.0; 3],
            flags: 0,
        }
    }
}

/// C-ABI transform delta emitted by native script `on_update` callbacks.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScriptHostDelta {
    pub position_delta: [f32; 3],
    pub rotation_delta_deg: [f32; 3],
    pub scale_factor: [f32; 3],
    pub status: ScriptHostStatus,
}

impl ScriptHostDelta {
    /// Applies this delta to an entity's transform vectors.
    pub fn apply_to(&self, position: &mut Vec3, rotation_euler_deg: &mut Vec3, scale: &mut Vec3) {
        *position += Vec3::from_array(self.position_delta);
        *rotation_euler_deg += Vec3::from_array(self.rotation_delta_deg);
        *scale *= Vec3::from_array(self.scale_factor);
    }

    /// Returns `true` if this delta leaves position, rotation, and scale unchanged.
    #[must_use]
    pub fn is_identity(&self) -> bool {
        self.position_delta == [0.0; 3]
            && self.rotation_delta_deg == [0.0; 3]
            && self.scale_factor == [1.0; 3]
    }
}

impl Default for ScriptHostDelta {
    fn default() -> Self {
        Self {
            position_delta: [0.0; 3],
            rotation_delta_deg: [0.0; 3],
            scale_factor: [1.0; 3],
            status: ScriptHostStatus::Ok,
        }
    }
}

/// Function signature for module initialization per entity.
pub type ScriptStartFn = extern "C" fn(ctx: *const ScriptHostContext) -> ScriptHostStatus;

/// Function signature for per-frame entity update.
pub type ScriptUpdateFn = extern "C" fn(
    ctx: *const ScriptHostContext,
    out_delta: *mut ScriptHostDelta,
) -> ScriptHostStatus;

/// Function signature for entity teardown or pre-reload cleanup.
pub type ScriptShutdownFn = extern "C" fn(entity_id: u64);

/// C-ABI vtable exported by a native `cdylib` script plugin.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ScriptHostVTable {
    pub magic: u32,
    pub abi_version: AbiVersion,
    pub struct_size: u32,
    pub on_start: Option<ScriptStartFn>,
    pub on_update: Option<ScriptUpdateFn>,
    pub on_shutdown: Option<ScriptShutdownFn>,
}

impl ScriptHostVTable {
    /// Constructs a vtable stamped with the current magic, ABI version, and struct size.
    #[must_use]
    pub const fn new(
        on_start: Option<ScriptStartFn>,
        on_update: Option<ScriptUpdateFn>,
        on_shutdown: Option<ScriptShutdownFn>,
    ) -> Self {
        Self {
            magic: SCRIPT_HOST_ABI_MAGIC,
            abi_version: AbiVersion::CURRENT,
            struct_size: size_of::<Self>() as u32,
            on_start,
            on_update,
            on_shutdown,
        }
    }

    /// Validates magic tag, struct size, and ABI compatibility against `host_abi`.
    pub fn validate(&self, host_abi: AbiVersion) -> Result<(), ScriptHostError> {
        if self.magic != SCRIPT_HOST_ABI_MAGIC {
            return Err(ScriptHostError::InvalidMagic {
                expected: SCRIPT_HOST_ABI_MAGIC,
                actual: self.magic,
            });
        }
        let min_size = size_of::<Self>() as u32;
        if self.struct_size < min_size {
            return Err(ScriptHostError::InvalidStructSize {
                expected_min: min_size,
                actual: self.struct_size,
            });
        }
        if !self.abi_version.is_compatible_with(host_abi) {
            return Err(ScriptHostError::IncompatibleAbi {
                host: host_abi,
                module: self.abi_version,
            });
        }
        Ok(())
    }
}

/// Errors produced when validating or dispatching native script modules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScriptHostError {
    InvalidMagic {
        expected: u32,
        actual: u32,
    },
    InvalidStructSize {
        expected_min: u32,
        actual: u32,
    },
    IncompatibleAbi {
        host: AbiVersion,
        module: AbiVersion,
    },
    ModuleNotFound {
        module_id: String,
    },
    CallbackFailed {
        module_id: String,
        hook: String,
        status: ScriptHostStatus,
    },
}

impl fmt::Display for ScriptHostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMagic { expected, actual } => {
                write!(
                    f,
                    "invalid script vtable magic: expected 0x{expected:08X}, got 0x{actual:08X}"
                )
            }
            Self::InvalidStructSize {
                expected_min,
                actual,
            } => {
                write!(
                    f,
                    "invalid script vtable size: expected at least {expected_min} bytes, got {actual}"
                )
            }
            Self::IncompatibleAbi { host, module } => {
                write!(
                    f,
                    "incompatible script ABI: host is {host}, module is {module}"
                )
            }
            Self::ModuleNotFound { module_id } => {
                write!(f, "script module not found: {module_id}")
            }
            Self::CallbackFailed {
                module_id,
                hook,
                status,
            } => {
                write!(f, "script callback {module_id}::{hook} failed: {status:?}")
            }
        }
    }
}

impl std::error::Error for ScriptHostError {}

/// Computes a deterministic 64-bit FNV-1a hash for hot-reload change detection.
#[must_use]
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xCBF2_9CE4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01B3;

    let mut hash = OFFSET_BASIS;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

/// Snapshot of a script binary's modification timestamp, length, and content hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptFingerprint {
    pub modified_ns: u128,
    pub byte_len: u64,
    pub content_hash: u64,
}

impl ScriptFingerprint {
    /// Creates a fingerprint from a modification timestamp (ns since epoch) and raw bytes.
    #[must_use]
    pub fn from_bytes(modified_ns: u128, bytes: &[u8]) -> Self {
        Self {
            modified_ns,
            byte_len: bytes.len() as u64,
            content_hash: fnv1a_64(bytes),
        }
    }

    /// Reads file metadata and contents from `path` to compute a fingerprint.
    pub fn from_path(path: &Path) -> io::Result<Self> {
        let metadata = fs::metadata(path)?;
        let modified_ns = metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        let bytes = fs::read(path)?;
        Ok(Self::from_bytes(modified_ns, &bytes))
    }

    /// Returns `true` when the byte length or content hash differs from `other`.
    #[must_use]
    pub const fn has_content_changed(&self, other: &Self) -> bool {
        self.byte_len != other.byte_len || self.content_hash != other.content_hash
    }

    /// Returns `true` when the modification timestamp differs from `other`.
    #[must_use]
    pub const fn has_mtime_changed(&self, other: &Self) -> bool {
        self.modified_ns != other.modified_ns
    }
}

/// Result of polling a tracked script module for hot-reload changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReloadChangeKind {
    Unchanged,
    Modified,
    Missing,
}

/// Lifecycle state of a tracked hot-reloadable script module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReloadState {
    Idle,
    PendingReload,
    Loaded,
    Failed,
}

/// Metadata and fingerprint state for a single tracked script library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackedScriptModule {
    pub module_id: String,
    pub path: PathBuf,
    pub export_symbol: String,
    pub abi_version: AbiVersion,
    pub fingerprint: Option<ScriptFingerprint>,
    pub generation: u64,
    pub state: ReloadState,
    pub last_error: Option<String>,
}

/// Tracks mtime/hash fingerprints and reload generations for native script modules.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HotReloadTracker {
    modules: BTreeMap<String, TrackedScriptModule>,
}

impl HotReloadTracker {
    /// Creates an empty hot-reload tracker.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a module for hot-reload tracking using default symbol and current ABI.
    pub fn register(&mut self, module_id: impl Into<String>, path: impl Into<PathBuf>) {
        let id = module_id.into();
        let entry = TrackedScriptModule {
            module_id: id.clone(),
            path: path.into(),
            export_symbol: DEFAULT_SCRIPT_EXPORT_SYMBOL.to_string(),
            abi_version: AbiVersion::CURRENT,
            fingerprint: None,
            generation: 0,
            state: ReloadState::Idle,
            last_error: None,
        };
        self.modules.insert(id, entry);
    }

    /// Registers a module with an already-known fingerprint and marks it as loaded.
    pub fn register_with_fingerprint(
        &mut self,
        module_id: impl Into<String>,
        path: impl Into<PathBuf>,
        fingerprint: ScriptFingerprint,
    ) {
        let id = module_id.into();
        let entry = TrackedScriptModule {
            module_id: id.clone(),
            path: path.into(),
            export_symbol: DEFAULT_SCRIPT_EXPORT_SYMBOL.to_string(),
            abi_version: AbiVersion::CURRENT,
            fingerprint: Some(fingerprint),
            generation: 1,
            state: ReloadState::Loaded,
            last_error: None,
        };
        self.modules.insert(id, entry);
    }

    /// Removes a module from tracking and returns its last recorded state.
    pub fn unregister(&mut self, module_id: &str) -> Option<TrackedScriptModule> {
        self.modules.remove(module_id)
    }

    /// Looks up a tracked module by ID.
    #[must_use]
    pub fn get(&self, module_id: &str) -> Option<&TrackedScriptModule> {
        self.modules.get(module_id)
    }

    /// Evaluates whether a module changed given an observed fingerprint (`None` if missing).
    ///
    /// A pure timestamp touch with identical byte length and content hash is treated as
    /// [`ReloadChangeKind::Unchanged`] (updating the cached timestamp) to avoid spurious reloads.
    pub fn poll_module(
        &mut self,
        module_id: &str,
        observed: Option<ScriptFingerprint>,
    ) -> ReloadChangeKind {
        let Some(entry) = self.modules.get_mut(module_id) else {
            return ReloadChangeKind::Missing;
        };

        let Some(new_fp) = observed else {
            entry.state = ReloadState::Failed;
            entry.last_error = Some(format!("script binary missing: {}", entry.path.display()));
            return ReloadChangeKind::Missing;
        };

        match entry.fingerprint {
            None => {
                entry.state = ReloadState::PendingReload;
                ReloadChangeKind::Modified
            }
            Some(ref mut prev_fp) => {
                if prev_fp.has_content_changed(&new_fp) {
                    entry.state = ReloadState::PendingReload;
                    ReloadChangeKind::Modified
                } else {
                    if prev_fp.has_mtime_changed(&new_fp) {
                        prev_fp.modified_ns = new_fp.modified_ns;
                    }
                    ReloadChangeKind::Unchanged
                }
            }
        }
    }

    /// Checks a module's file on disk and updates its reload state.
    pub fn poll_module_fs(&mut self, module_id: &str) -> ReloadChangeKind {
        let Some(path) = self.modules.get(module_id).map(|m| m.path.clone()) else {
            return ReloadChangeKind::Missing;
        };
        let observed = ScriptFingerprint::from_path(&path).ok();
        self.poll_module(module_id, observed)
    }

    /// Polls every tracked module against the filesystem in deterministic ID order.
    pub fn poll_all_fs(&mut self) -> Vec<(String, ReloadChangeKind)> {
        let ids: Vec<String> = self.modules.keys().cloned().collect();
        ids.into_iter()
            .map(|id| {
                let change = self.poll_module_fs(&id);
                (id, change)
            })
            .collect()
    }

    /// Records a successful load/reload, bumping generation and clearing any prior error.
    pub fn mark_loaded(&mut self, module_id: &str, fingerprint: ScriptFingerprint) -> Option<u64> {
        let entry = self.modules.get_mut(module_id)?;
        entry.fingerprint = Some(fingerprint);
        entry.generation = entry.generation.saturating_add(1);
        entry.state = ReloadState::Loaded;
        entry.last_error = None;
        Some(entry.generation)
    }

    /// Records a failed load/reload attempt for a module.
    pub fn mark_failed(&mut self, module_id: &str, error: impl Into<String>) -> bool {
        let Some(entry) = self.modules.get_mut(module_id) else {
            return false;
        };
        entry.state = ReloadState::Failed;
        entry.last_error = Some(error.into());
        true
    }

    /// Returns all modules currently marked as [`ReloadState::PendingReload`].
    #[must_use]
    pub fn pending_modules(&self) -> Vec<&TrackedScriptModule> {
        self.modules
            .values()
            .filter(|m| m.state == ReloadState::PendingReload)
            .collect()
    }

    /// Returns the number of tracked modules.
    #[must_use]
    pub fn len(&self) -> usize {
        self.modules.len()
    }

    /// Returns `true` when no modules are tracked.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }
}

/// Runtime dispatch counters for a registered script module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchStats {
    pub generation: u64,
    pub start_count: u64,
    pub update_count: u64,
    pub active_entities: usize,
    pub last_status: ScriptHostStatus,
}

#[derive(Debug)]
struct DispatchEntry {
    vtable: ScriptHostVTable,
    generation: u64,
    started_entities: BTreeSet<u64>,
    start_count: u64,
    update_count: u64,
    last_status: ScriptHostStatus,
}

/// Manages validated `on_start` / `on_update` / `on_shutdown` dispatch for loaded modules.
#[derive(Debug)]
pub struct ScriptDispatchTable {
    host_abi: AbiVersion,
    entries: BTreeMap<String, DispatchEntry>,
}

impl Default for ScriptDispatchTable {
    fn default() -> Self {
        Self::new(AbiVersion::CURRENT)
    }
}

impl ScriptDispatchTable {
    /// Creates a new dispatch table enforcing `host_abi`.
    #[must_use]
    pub const fn new(host_abi: AbiVersion) -> Self {
        Self {
            host_abi,
            entries: BTreeMap::new(),
        }
    }

    /// Returns the ABI version enforced by this host table.
    #[must_use]
    pub const fn host_abi(&self) -> AbiVersion {
        self.host_abi
    }

    /// Validates and registers (or hot-replaces) a module vtable.
    ///
    /// When replacing an existing module, `on_shutdown` is invoked on the old vtable for
    /// every entity previously started by it, and the started-entity set is cleared so the
    /// new generation runs `on_start` cleanly.
    pub fn register(
        &mut self,
        module_id: impl Into<String>,
        generation: u64,
        vtable: ScriptHostVTable,
    ) -> Result<(), ScriptHostError> {
        vtable.validate(self.host_abi)?;
        let id = module_id.into();

        if let Some(old) = self.entries.remove(&id)
            && let Some(shutdown_fn) = old.vtable.on_shutdown
        {
            for entity_id in old.started_entities {
                shutdown_fn(entity_id);
            }
        }

        self.entries.insert(
            id,
            DispatchEntry {
                vtable,
                generation,
                started_entities: BTreeSet::new(),
                start_count: 0,
                update_count: 0,
                last_status: ScriptHostStatus::Ok,
            },
        );
        Ok(())
    }

    /// Unregisters a module, shutting down all entities it started. Returns its generation.
    pub fn unregister(&mut self, module_id: &str) -> Option<u64> {
        let entry = self.entries.remove(module_id)?;
        if let Some(shutdown_fn) = entry.vtable.on_shutdown {
            for entity_id in entry.started_entities {
                shutdown_fn(entity_id);
            }
        }
        Some(entry.generation)
    }

    /// Dispatches `on_start` once per `(module_id, generation, entity_id)`.
    pub fn dispatch_start(
        &mut self,
        module_id: &str,
        ctx: &ScriptHostContext,
    ) -> Result<ScriptHostStatus, ScriptHostError> {
        let entry =
            self.entries
                .get_mut(module_id)
                .ok_or_else(|| ScriptHostError::ModuleNotFound {
                    module_id: module_id.to_string(),
                })?;

        if entry.started_entities.contains(&ctx.entity_id) {
            return Ok(ScriptHostStatus::Ok);
        }

        let status = match entry.vtable.on_start {
            Some(start_fn) => start_fn(ctx),
            None => ScriptHostStatus::Ok,
        };
        entry.last_status = status;

        if status != ScriptHostStatus::Ok {
            return Err(ScriptHostError::CallbackFailed {
                module_id: module_id.to_string(),
                hook: "on_start".to_string(),
                status,
            });
        }

        entry.started_entities.insert(ctx.entity_id);
        entry.start_count = entry.start_count.saturating_add(1);
        Ok(status)
    }

    /// Dispatches `on_update` for a single module, auto-starting the entity if needed.
    pub fn dispatch_update(
        &mut self,
        module_id: &str,
        ctx: &ScriptHostContext,
    ) -> Result<ScriptHostDelta, ScriptHostError> {
        self.dispatch_start(module_id, ctx)?;

        let entry =
            self.entries
                .get_mut(module_id)
                .ok_or_else(|| ScriptHostError::ModuleNotFound {
                    module_id: module_id.to_string(),
                })?;

        let mut delta = ScriptHostDelta::default();
        let status = match entry.vtable.on_update {
            Some(update_fn) => update_fn(ctx, &mut delta),
            None => ScriptHostStatus::Ok,
        };
        delta.status = status;
        entry.last_status = status;

        if status != ScriptHostStatus::Ok {
            return Err(ScriptHostError::CallbackFailed {
                module_id: module_id.to_string(),
                hook: "on_update".to_string(),
                status,
            });
        }

        entry.update_count = entry.update_count.saturating_add(1);
        Ok(delta)
    }

    /// Dispatches `on_update` across all registered modules in deterministic order.
    pub fn dispatch_update_all(
        &mut self,
        ctx: &ScriptHostContext,
    ) -> Vec<(String, Result<ScriptHostDelta, ScriptHostError>)> {
        let ids: Vec<String> = self.entries.keys().cloned().collect();
        ids.into_iter()
            .map(|id| {
                let result = self.dispatch_update(&id, ctx);
                (id, result)
            })
            .collect()
    }

    /// Notifies every module that previously started `entity_id` to shut it down.
    pub fn shutdown_entity(&mut self, entity_id: u64) {
        for entry in self.entries.values_mut() {
            if entry.started_entities.remove(&entity_id)
                && let Some(shutdown_fn) = entry.vtable.on_shutdown
            {
                shutdown_fn(entity_id);
            }
        }
    }

    /// Returns `true` if `module_id` has completed `on_start` for `entity_id`.
    #[must_use]
    pub fn has_started(&self, module_id: &str, entity_id: u64) -> bool {
        self.entries
            .get(module_id)
            .is_some_and(|e| e.started_entities.contains(&entity_id))
    }

    /// Returns runtime dispatch stats for `module_id`.
    #[must_use]
    pub fn stats(&self, module_id: &str) -> Option<DispatchStats> {
        self.entries.get(module_id).map(|e| DispatchStats {
            generation: e.generation,
            start_count: e.start_count,
            update_count: e.update_count,
            active_entities: e.started_entities.len(),
            last_status: e.last_status,
        })
    }

    /// Returns registered module IDs in sorted order.
    #[must_use]
    pub fn module_ids(&self) -> Vec<&str> {
        self.entries.keys().map(String::as_str).collect()
    }

    /// Returns the number of registered modules.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no modules are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_START_CALLS: AtomicU64 = AtomicU64::new(0);
    static TEST_UPDATE_CALLS: AtomicU64 = AtomicU64::new(0);
    static TEST_SHUTDOWN_CALLS: AtomicU64 = AtomicU64::new(0);

    extern "C" fn test_on_start(ctx: *const ScriptHostContext) -> ScriptHostStatus {
        if ctx.is_null() {
            return ScriptHostStatus::InvalidHandle;
        }
        TEST_START_CALLS.fetch_add(1, Ordering::Relaxed);
        ScriptHostStatus::Ok
    }

    extern "C" fn test_on_update(
        ctx: *const ScriptHostContext,
        out_delta: *mut ScriptHostDelta,
    ) -> ScriptHostStatus {
        if ctx.is_null() || out_delta.is_null() {
            return ScriptHostStatus::InvalidHandle;
        }
        TEST_UPDATE_CALLS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: Test caller passes valid stack references.
        let ctx_ref = unsafe { &*ctx };
        // SAFETY: Test caller passes valid mutable stack reference.
        let delta_ref = unsafe { &mut *out_delta };
        *delta_ref = ScriptHostDelta {
            position_delta: [ctx_ref.delta_time * 3.0, 0.0, 0.0],
            rotation_delta_deg: [0.0, ctx_ref.delta_time * 45.0, 0.0],
            scale_factor: [1.0, 1.0, 1.0],
            status: ScriptHostStatus::Ok,
        };
        ScriptHostStatus::Ok
    }

    extern "C" fn test_on_shutdown(_entity_id: u64) {
        TEST_SHUTDOWN_CALLS.fetch_add(1, Ordering::Relaxed);
    }

    extern "C" fn failing_start(_ctx: *const ScriptHostContext) -> ScriptHostStatus {
        ScriptHostStatus::PanicTrapped
    }

    #[test]
    fn abi_version_compatibility_rules() {
        let host = AbiVersion::new(1, 2);
        assert!(AbiVersion::new(1, 0).is_compatible_with(host));
        assert!(AbiVersion::new(1, 2).is_compatible_with(host));
        assert!(!AbiVersion::new(1, 3).is_compatible_with(host));
        assert!(!AbiVersion::new(2, 0).is_compatible_with(host));
        assert_eq!(host.to_string(), "1.2");
    }

    #[test]
    fn vtable_validation_catches_invalid_headers() {
        let valid = ScriptHostVTable::new(Some(test_on_start), Some(test_on_update), None);
        assert!(valid.validate(AbiVersion::CURRENT).is_ok());

        let bad_magic = ScriptHostVTable {
            magic: 0xDEAD_BEEF,
            ..valid
        };
        assert!(matches!(
            bad_magic.validate(AbiVersion::CURRENT),
            Err(ScriptHostError::InvalidMagic { .. })
        ));

        let bad_size = ScriptHostVTable {
            struct_size: 4,
            ..valid
        };
        assert!(matches!(
            bad_size.validate(AbiVersion::CURRENT),
            Err(ScriptHostError::InvalidStructSize { .. })
        ));

        let bad_abi = ScriptHostVTable {
            abi_version: AbiVersion::new(99, 0),
            ..valid
        };
        assert!(matches!(
            bad_abi.validate(AbiVersion::CURRENT),
            Err(ScriptHostError::IncompatibleAbi { .. })
        ));
    }

    #[test]
    fn context_and_delta_glam_conversion() {
        let ctx = ScriptHostContext::from_glam(
            42,
            7,
            0.5,
            3.5,
            Vec3::new(1.0, 2.0, 3.0),
            Vec3::new(0.0, 90.0, 0.0),
            Vec3::ONE,
        );
        assert_eq!(ctx.position_vec3(), Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(ctx.rotation_vec3(), Vec3::new(0.0, 90.0, 0.0));
        assert_eq!(ctx.scale_vec3(), Vec3::ONE);

        let identity = ScriptHostDelta::default();
        assert!(identity.is_identity());

        let delta = ScriptHostDelta {
            position_delta: [2.0, -1.0, 0.5],
            rotation_delta_deg: [0.0, 30.0, 0.0],
            scale_factor: [2.0, 1.0, 1.0],
            status: ScriptHostStatus::Ok,
        };
        assert!(!delta.is_identity());

        let mut pos = ctx.position_vec3();
        let mut rot = ctx.rotation_vec3();
        let mut scale = ctx.scale_vec3();
        delta.apply_to(&mut pos, &mut rot, &mut scale);
        assert_eq!(pos, Vec3::new(3.0, 1.0, 3.5));
        assert_eq!(rot, Vec3::new(0.0, 120.0, 0.0));
        assert_eq!(scale, Vec3::new(2.0, 1.0, 1.0));
    }

    #[test]
    fn hot_reload_tracker_detects_hash_and_mtime_changes() {
        let mut tracker = HotReloadTracker::new();
        let fp_v1 = ScriptFingerprint::from_bytes(100, b"module-v1");
        tracker.register_with_fingerprint("gameplay", "scripts/gameplay.dll", fp_v1);

        // Identical fingerprint -> Unchanged.
        assert_eq!(
            tracker.poll_module("gameplay", Some(fp_v1)),
            ReloadChangeKind::Unchanged
        );

        // Only mtime touched with identical bytes -> Unchanged (timestamp updated).
        let fp_touched = ScriptFingerprint::from_bytes(200, b"module-v1");
        assert_eq!(
            tracker.poll_module("gameplay", Some(fp_touched)),
            ReloadChangeKind::Unchanged
        );
        assert_eq!(
            tracker
                .get("gameplay")
                .unwrap()
                .fingerprint
                .unwrap()
                .modified_ns,
            200
        );

        // Same mtime but different content -> Modified.
        let fp_v2 = ScriptFingerprint::from_bytes(200, b"module-v2!");
        assert_eq!(
            tracker.poll_module("gameplay", Some(fp_v2)),
            ReloadChangeKind::Modified
        );
        assert_eq!(tracker.pending_modules().len(), 1);

        // Mark loaded increments generation.
        let generation = tracker.mark_loaded("gameplay", fp_v2).unwrap();
        assert_eq!(generation, 2);
        assert!(tracker.pending_modules().is_empty());

        // Missing file reports Missing and Failed state.
        assert_eq!(
            tracker.poll_module("gameplay", None),
            ReloadChangeKind::Missing
        );
        assert_eq!(tracker.get("gameplay").unwrap().state, ReloadState::Failed);

        // Serde round-trip preserves state.
        let json = serde_json::to_string(&tracker).unwrap();
        let decoded: HotReloadTracker = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.get("gameplay").unwrap().generation, 2);
    }

    #[test]
    fn hot_reload_tracker_fs_poll() {
        let dir = std::env::temp_dir().join("cairn_script_host_fs_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("dummy_script.bin");

        fs::write(&path, b"alpha").unwrap();
        let mut tracker = HotReloadTracker::new();
        tracker.register("dummy", &path);

        assert_eq!(tracker.poll_module_fs("dummy"), ReloadChangeKind::Modified);
        let fp1 = ScriptFingerprint::from_path(&path).unwrap();
        tracker.mark_loaded("dummy", fp1);
        assert_eq!(tracker.poll_module_fs("dummy"), ReloadChangeKind::Unchanged);

        fs::write(&path, b"alpha-updated").unwrap();
        assert_eq!(tracker.poll_module_fs("dummy"), ReloadChangeKind::Modified);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dispatch_table_lifecycle_and_hot_reload() {
        TEST_START_CALLS.store(0, Ordering::Relaxed);
        TEST_UPDATE_CALLS.store(0, Ordering::Relaxed);
        TEST_SHUTDOWN_CALLS.store(0, Ordering::Relaxed);

        let mut table = ScriptDispatchTable::default();
        let vtable = ScriptHostVTable::new(
            Some(test_on_start),
            Some(test_on_update),
            Some(test_on_shutdown),
        );
        table.register("player", 1, vtable).unwrap();

        let ctx = ScriptHostContext::from_glam(10, 1, 0.5, 0.5, Vec3::ZERO, Vec3::ZERO, Vec3::ONE);

        // Update auto-starts entity 10 once.
        let d1 = table.dispatch_update("player", &ctx).unwrap();
        let d2 = table.dispatch_update("player", &ctx).unwrap();
        assert!((d1.position_delta[0] - 1.5).abs() < 1e-6);
        assert!((d2.rotation_delta_deg[1] - 22.5).abs() < 1e-6);
        assert!(table.has_started("player", 10));

        let stats = table.stats("player").unwrap();
        assert_eq!(stats.generation, 1);
        assert_eq!(stats.start_count, 1);
        assert_eq!(stats.update_count, 2);
        assert_eq!(stats.active_entities, 1);

        // Hot-reload shuts down old generation and re-arms on_start.
        table.register("player", 2, vtable).unwrap();
        assert!(!table.has_started("player", 10));
        assert_eq!(TEST_SHUTDOWN_CALLS.load(Ordering::Relaxed), 1);

        let results = table.dispatch_update_all(&ctx);
        assert_eq!(results.len(), 1);
        assert!(results[0].1.is_ok());
        assert_eq!(TEST_START_CALLS.load(Ordering::Relaxed), 2);
        assert_eq!(TEST_UPDATE_CALLS.load(Ordering::Relaxed), 3);

        table.shutdown_entity(10);
        assert_eq!(TEST_SHUTDOWN_CALLS.load(Ordering::Relaxed), 2);

        let bad_table = ScriptHostVTable::new(Some(failing_start), None, None);
        table.register("broken", 1, bad_table).unwrap();
        assert!(matches!(
            table.dispatch_start("broken", &ctx),
            Err(ScriptHostError::CallbackFailed {
                status: ScriptHostStatus::PanicTrapped,
                ..
            })
        ));

        assert!(matches!(
            table.dispatch_update("missing", &ctx),
            Err(ScriptHostError::ModuleNotFound { .. })
        ));
        assert_eq!(table.unregister("player"), Some(2));
    }
}
