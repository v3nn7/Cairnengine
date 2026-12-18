use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// Subdirectory under the install root used for in-progress staged extractions.
pub const STAGING_SUBDIR: &str = ".staging";
/// Subdirectory under the install root containing finalized editor installs.
pub const VERSIONS_SUBDIR: &str = "versions";
/// Subdirectory under the install root holding backups during atomic upgrades.
pub const BACKUP_SUBDIR: &str = ".backup";
/// Multiplier applied to archive size when uncompressed size is unknown.
pub const DEFAULT_EXTRACTION_MULTIPLIER: u64 = 3;
/// Default safety headroom reserved on top of staging and backup requirements (64 MiB).
pub const DEFAULT_OVERHEAD_BYTES: u64 = 64 * 1024 * 1024;

/// Errors produced by [`EditorInstaller`] path planning, validation, estimation, or state transitions.
#[derive(Debug)]
pub enum InstallerError {
    InvalidVersion {
        version: String,
        reason: String,
    },
    InvalidPath {
        path: PathBuf,
        reason: String,
    },
    InvalidTransition {
        from: InstallState,
        event: InstallEvent,
    },
    StagingNotFound {
        path: PathBuf,
    },
    StagingEmpty {
        path: PathBuf,
    },
    BackupNotFound {
        path: PathBuf,
    },
    DiskSpaceOverflow,
    InsufficientDiskSpace {
        required_bytes: u64,
        available_bytes: u64,
    },
    Io {
        operation: &'static str,
        path: PathBuf,
        source: io::Error,
    },
}

impl fmt::Display for InstallerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidVersion { version, reason } => {
                write!(f, "invalid editor version '{version}': {reason}")
            }
            Self::InvalidPath { path, reason } => {
                write!(f, "invalid path '{}': {reason}", path.display())
            }
            Self::InvalidTransition { from, event } => {
                write!(f, "invalid install state transition: {from:?} + {event:?}")
            }
            Self::StagingNotFound { path } => {
                write!(f, "staging directory does not exist: {}", path.display())
            }
            Self::StagingEmpty { path } => {
                write!(f, "staging directory is empty: {}", path.display())
            }
            Self::BackupNotFound { path } => {
                write!(f, "backup directory does not exist: {}", path.display())
            }
            Self::DiskSpaceOverflow => write!(f, "disk space estimate overflowed u64"),
            Self::InsufficientDiskSpace {
                required_bytes,
                available_bytes,
            } => write!(
                f,
                "insufficient disk space: require {required_bytes} bytes, available {available_bytes} bytes"
            ),
            Self::Io {
                operation,
                path,
                source,
            } => write!(f, "failed to {operation} '{}': {source}", path.display()),
        }
    }
}

impl Error for InstallerError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// States of the atomic editor install/rollback state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InstallState {
    Idle,
    Planned,
    Staging,
    Staged,
    Installing,
    Installed,
    RollingBack,
    RolledBack,
    Failed,
}

/// Events that drive transitions in the install/rollback state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InstallEvent {
    Plan,
    BeginStaging,
    FinishStaging,
    BeginInstall,
    CompleteInstall,
    BeginRollback,
    CompleteRollback,
    Fail,
    Reset,
}

impl InstallState {
    /// Applies `event` to the current state, returning the next state or
    /// [`InstallerError::InvalidTransition`] if the transition is not permitted.
    pub fn transition(self, event: InstallEvent) -> Result<Self, InstallerError> {
        let next = match (self, event) {
            (Self::Idle, InstallEvent::Plan) => Self::Planned,
            (Self::Planned, InstallEvent::BeginStaging) => Self::Staging,
            (Self::Planned, InstallEvent::Fail) => Self::Failed,
            (Self::Staging, InstallEvent::FinishStaging) => Self::Staged,
            (Self::Staging, InstallEvent::BeginRollback) => Self::RollingBack,
            (Self::Staging, InstallEvent::Fail) => Self::Failed,
            (Self::Staged, InstallEvent::BeginInstall) => Self::Installing,
            (Self::Staged, InstallEvent::BeginRollback) => Self::RollingBack,
            (Self::Staged, InstallEvent::Fail) => Self::Failed,
            (Self::Installing, InstallEvent::CompleteInstall) => Self::Installed,
            (Self::Installing, InstallEvent::BeginRollback) => Self::RollingBack,
            (Self::Installing, InstallEvent::Fail) => Self::Failed,
            (Self::Installed, InstallEvent::Reset) => Self::Idle,
            (Self::RollingBack, InstallEvent::CompleteRollback) => Self::RolledBack,
            (Self::RollingBack, InstallEvent::Fail) => Self::Failed,
            (Self::RolledBack, InstallEvent::Reset) => Self::Idle,
            (Self::Failed, InstallEvent::BeginRollback) => Self::RollingBack,
            (Self::Failed, InstallEvent::Reset) => Self::Idle,
            (from, event) => return Err(InstallerError::InvalidTransition { from, event }),
        };
        Ok(next)
    }

    /// Returns `true` for terminal states that can only return to [`InstallState::Idle`] via `Reset`.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Installed | Self::RolledBack | Self::Failed)
    }
}

/// Resolved filesystem layout for installing a specific editor version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPaths {
    pub version: String,
    pub install_root: PathBuf,
    pub staging_dir: PathBuf,
    pub final_dir: PathBuf,
    pub backup_dir: PathBuf,
}

/// Breakdown of estimated disk space required to stage and atomically install an editor build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSpaceEstimate {
    pub archive_bytes: u64,
    pub extracted_bytes: u64,
    pub staging_bytes: u64,
    pub backup_bytes: u64,
    pub overhead_bytes: u64,
    pub total_required_bytes: u64,
}

impl DiskSpaceEstimate {
    /// Checks whether `available_bytes` satisfies `total_required_bytes`.
    pub fn ensure_available(&self, available_bytes: u64) -> Result<(), InstallerError> {
        if available_bytes < self.total_required_bytes {
            return Err(InstallerError::InsufficientDiskSpace {
                required_bytes: self.total_required_bytes,
                available_bytes,
            });
        }
        Ok(())
    }
}

/// Tracks the lifecycle, paths, and transition history of a single install attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallSession {
    paths: InstallPaths,
    state: InstallState,
    had_previous_install: bool,
    history: Vec<InstallState>,
    last_error: Option<String>,
}

impl InstallSession {
    fn new(paths: InstallPaths) -> Result<Self, InstallerError> {
        let initial = InstallState::Idle.transition(InstallEvent::Plan)?;
        Ok(Self {
            paths,
            state: initial,
            had_previous_install: false,
            history: vec![InstallState::Idle, initial],
            last_error: None,
        })
    }

    pub fn paths(&self) -> &InstallPaths {
        &self.paths
    }

    pub fn state(&self) -> InstallState {
        self.state
    }

    pub fn had_previous_install(&self) -> bool {
        self.had_previous_install
    }

    pub fn history(&self) -> &[InstallState] {
        &self.history
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    fn apply(&mut self, event: InstallEvent) -> Result<InstallState, InstallerError> {
        let next = self.state.transition(event)?;
        self.state = next;
        self.history.push(next);
        Ok(next)
    }

    fn record_failure(&mut self, err: &InstallerError) {
        self.last_error = Some(err.to_string());
        if self.state.transition(InstallEvent::Fail).is_ok() {
            self.state = InstallState::Failed;
            self.history.push(InstallState::Failed);
        }
    }
}

/// Validates and normalizes a semantic editor version string (`[v]MAJOR.MINOR.PATCH[-pre][+build]`).
///
/// Returns the canonical version without a leading `'v'` so equivalent tags like `"v0.2.0"` and
/// `"0.2.0"` map to the same install directory.
pub fn validate_editor_version(version: &str) -> Result<String, InstallerError> {
    let invalid = |reason: &str| InstallerError::InvalidVersion {
        version: version.to_string(),
        reason: reason.to_string(),
    };

    if version.is_empty() {
        return Err(invalid("must not be empty"));
    }
    if version != version.trim() {
        return Err(invalid("must not have leading or trailing whitespace"));
    }
    if version.contains('\0') {
        return Err(invalid("must not contain null bytes"));
    }
    if version.contains('/') || version.contains('\\') {
        return Err(invalid("must not contain path separators"));
    }
    if version.contains("..") {
        return Err(invalid("must not contain '..'"));
    }

    let without_v = version.strip_prefix('v').unwrap_or(version);
    if without_v.is_empty() {
        return Err(invalid("missing version numbers after 'v'"));
    }

    let (core_and_pre, build) = match without_v.split_once('+') {
        Some((left, right)) => (left, Some(right)),
        None => (without_v, None),
    };
    let (core, pre) = match core_and_pre.split_once('-') {
        Some((left, right)) => (left, Some(right)),
        None => (core_and_pre, None),
    };

    let mut parts = core.split('.');
    let major = parts.next();
    let minor = parts.next();
    let patch = parts.next();
    if parts.next().is_some() {
        return Err(invalid("expected MAJOR.MINOR.PATCH"));
    }

    for (label, part) in [("major", major), ("minor", minor), ("patch", patch)] {
        let Some(p) = part else {
            return Err(invalid(&format!("missing {label} component")));
        };
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return Err(invalid(&format!("{label} component '{p}' is not numeric")));
        }
    }

    if let Some(pre_str) = pre
        && !is_valid_semver_suffix(pre_str)
    {
        return Err(invalid(&format!("invalid prerelease '{pre_str}'")));
    }
    if let Some(build_str) = build
        && !is_valid_semver_suffix(build_str)
    {
        return Err(invalid(&format!("invalid build metadata '{build_str}'")));
    }

    Ok(without_v.to_string())
}

fn is_valid_semver_suffix(suffix: &str) -> bool {
    if suffix.is_empty() {
        return false;
    }
    suffix.split('.').all(|ident| {
        !ident.is_empty()
            && ident
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// Validates an installer root path.
///
/// Rejects empty paths, NUL bytes, relative paths, and parent-directory (`..`) components.
pub fn validate_install_root(path: &Path) -> Result<PathBuf, InstallerError> {
    let raw = path.to_string_lossy();
    let invalid = |reason: &str| InstallerError::InvalidPath {
        path: path.to_path_buf(),
        reason: reason.to_string(),
    };

    if path.as_os_str().is_empty() {
        return Err(invalid("path must not be empty"));
    }
    if raw.contains('\0') {
        return Err(invalid("path must not contain null bytes"));
    }
    if !path.is_absolute() {
        return Err(invalid("install root must be an absolute path"));
    }
    for comp in path.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(invalid("path must not contain '..' traversal"));
        }
    }

    Ok(path.to_path_buf())
}

/// Estimates total disk space required to stage and install an editor release.
///
/// When `extracted_bytes` is `None`, the uncompressed footprint is estimated as
/// `archive_bytes * DEFAULT_EXTRACTION_MULTIPLIER`. All arithmetic is checked for overflow.
pub fn estimate_disk_space(
    archive_bytes: u64,
    extracted_bytes: Option<u64>,
    existing_install_bytes: u64,
    overhead_bytes: u64,
) -> Result<DiskSpaceEstimate, InstallerError> {
    let extracted = match extracted_bytes {
        Some(bytes) => bytes,
        None => archive_bytes
            .checked_mul(DEFAULT_EXTRACTION_MULTIPLIER)
            .ok_or(InstallerError::DiskSpaceOverflow)?,
    };

    let staging_bytes = extracted;
    let backup_bytes = existing_install_bytes;
    let total_required_bytes = archive_bytes
        .checked_add(staging_bytes)
        .and_then(|v| v.checked_add(backup_bytes))
        .and_then(|v| v.checked_add(overhead_bytes))
        .ok_or(InstallerError::DiskSpaceOverflow)?;

    Ok(DiskSpaceEstimate {
        archive_bytes,
        extracted_bytes: extracted,
        staging_bytes,
        backup_bytes,
        overhead_bytes,
        total_required_bytes,
    })
}

/// Recursively computes the total size in bytes of regular files under `path`.
///
/// Returns `0` when `path` does not exist.
pub fn dir_size_bytes(path: &Path) -> Result<u64, InstallerError> {
    if !path.exists() {
        return Ok(0);
    }
    let meta = fs::metadata(path).map_err(|source| InstallerError::Io {
        operation: "stat",
        path: path.to_path_buf(),
        source,
    })?;
    if meta.is_file() {
        return Ok(meta.len());
    }

    let mut total: u64 = 0;
    let entries = fs::read_dir(path).map_err(|source| InstallerError::Io {
        operation: "read directory",
        path: path.to_path_buf(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| InstallerError::Io {
            operation: "read directory entry",
            path: path.to_path_buf(),
            source,
        })?;
        let entry_path = entry.path();
        let file_type = entry.file_type().map_err(|source| InstallerError::Io {
            operation: "read file type",
            path: entry_path.clone(),
            source,
        })?;
        if file_type.is_symlink() {
            continue;
        }
        let child_size = if file_type.is_dir() {
            dir_size_bytes(&entry_path)?
        } else {
            entry
                .metadata()
                .map_err(|source| InstallerError::Io {
                    operation: "stat",
                    path: entry_path,
                    source,
                })?
                .len()
        };
        total = total
            .checked_add(child_size)
            .ok_or(InstallerError::DiskSpaceOverflow)?;
    }

    Ok(total)
}

/// Plans versioned staging paths, estimates disk space requirements, and executes
/// atomic directory swaps with rollback support.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorInstaller {
    install_root: PathBuf,
}

impl EditorInstaller {
    /// Creates a new [`EditorInstaller`] rooted at `install_root`.
    ///
    /// Returns [`InstallerError::InvalidPath`] if the root path is empty, relative,
    /// contains NUL bytes, or contains `..` traversal components.
    pub fn new(install_root: impl Into<PathBuf>) -> Result<Self, InstallerError> {
        let validated = validate_install_root(&install_root.into())?;
        Ok(Self {
            install_root: validated,
        })
    }

    pub fn install_root(&self) -> &Path {
        &self.install_root
    }

    /// Computes staging, final, and backup paths for `version`.
    pub fn plan_paths(&self, version: &str) -> Result<InstallPaths, InstallerError> {
        let normalized = validate_editor_version(version)?;
        Ok(InstallPaths {
            staging_dir: self.install_root.join(STAGING_SUBDIR).join(&normalized),
            final_dir: self.install_root.join(VERSIONS_SUBDIR).join(&normalized),
            backup_dir: self.install_root.join(BACKUP_SUBDIR).join(&normalized),
            install_root: self.install_root.clone(),
            version: normalized,
        })
    }

    pub fn staging_dir_for(&self, version: &str) -> Result<PathBuf, InstallerError> {
        Ok(self.plan_paths(version)?.staging_dir)
    }

    pub fn version_dir_for(&self, version: &str) -> Result<PathBuf, InstallerError> {
        Ok(self.plan_paths(version)?.final_dir)
    }

    pub fn backup_dir_for(&self, version: &str) -> Result<PathBuf, InstallerError> {
        Ok(self.plan_paths(version)?.backup_dir)
    }

    /// Estimates required disk space for installing `version`, including the size of any
    /// existing installation that would be backed up during an atomic swap.
    pub fn estimate_install_space(
        &self,
        version: &str,
        archive_bytes: u64,
        extracted_bytes: Option<u64>,
    ) -> Result<DiskSpaceEstimate, InstallerError> {
        let paths = self.plan_paths(version)?;
        let existing_bytes = dir_size_bytes(&paths.final_dir)?;
        estimate_disk_space(
            archive_bytes,
            extracted_bytes,
            existing_bytes,
            DEFAULT_OVERHEAD_BYTES,
        )
    }

    /// Lists installed version directory names sorted lexicographically.
    pub fn list_installed_versions(&self) -> Result<Vec<String>, InstallerError> {
        let versions_dir = self.install_root.join(VERSIONS_SUBDIR);
        if !versions_dir.exists() {
            return Ok(Vec::new());
        }
        let mut versions = Vec::new();
        let entries = fs::read_dir(&versions_dir).map_err(|source| InstallerError::Io {
            operation: "read versions directory",
            path: versions_dir.clone(),
            source,
        })?;
        for entry in entries {
            let entry = entry.map_err(|source| InstallerError::Io {
                operation: "read versions directory entry",
                path: versions_dir.clone(),
                source,
            })?;
            let path = entry.path();
            if path.is_dir()
                && let Some(name) = path.file_name().and_then(|n| n.to_str())
            {
                versions.push(name.to_string());
            }
        }
        versions.sort();
        Ok(versions)
    }

    /// Begins a new install session in the [`InstallState::Planned`] state.
    pub fn begin_install(&self, version: &str) -> Result<InstallSession, InstallerError> {
        let paths = self.plan_paths(version)?;
        InstallSession::new(paths)
    }

    /// Creates a clean staging directory for `session` and transitions it to
    /// [`InstallState::Staging`].
    pub fn prepare_staging<'a>(
        &self,
        session: &'a mut InstallSession,
    ) -> Result<&'a Path, InstallerError> {
        session.apply(InstallEvent::BeginStaging)?;

        if session.paths.staging_dir.exists()
            && let Err(source) = fs::remove_dir_all(&session.paths.staging_dir)
        {
            let err = InstallerError::Io {
                operation: "clear staging directory",
                path: session.paths.staging_dir.clone(),
                source,
            };
            session.record_failure(&err);
            return Err(err);
        }

        if let Err(source) = fs::create_dir_all(&session.paths.staging_dir) {
            let err = InstallerError::Io {
                operation: "create staging directory",
                path: session.paths.staging_dir.clone(),
                source,
            };
            session.record_failure(&err);
            return Err(err);
        }

        Ok(&session.paths.staging_dir)
    }

    /// Validates that staged contents exist and are non-empty, then transitions
    /// `session` to [`InstallState::Staged`].
    pub fn mark_staged(&self, session: &mut InstallSession) -> Result<(), InstallerError> {
        if session.state != InstallState::Staging {
            return Err(InstallerError::InvalidTransition {
                from: session.state,
                event: InstallEvent::FinishStaging,
            });
        }

        if !session.paths.staging_dir.is_dir() {
            let err = InstallerError::StagingNotFound {
                path: session.paths.staging_dir.clone(),
            };
            session.record_failure(&err);
            return Err(err);
        }

        let mut entries =
            fs::read_dir(&session.paths.staging_dir).map_err(|source| InstallerError::Io {
                operation: "read staging directory",
                path: session.paths.staging_dir.clone(),
                source,
            })?;
        if entries.next().is_none() {
            let err = InstallerError::StagingEmpty {
                path: session.paths.staging_dir.clone(),
            };
            session.record_failure(&err);
            return Err(err);
        }

        session.apply(InstallEvent::FinishStaging)?;
        Ok(())
    }

    /// Atomically swaps the staged directory into its final version directory.
    ///
    /// If a previous install already exists at the destination, it is moved to the backup
    /// path first. If promoting staging fails, the backup is automatically restored.
    pub fn commit(&self, session: &mut InstallSession) -> Result<PathBuf, InstallerError> {
        session.apply(InstallEvent::BeginInstall)?;

        let versions_parent = self.install_root.join(VERSIONS_SUBDIR);
        let backup_parent = self.install_root.join(BACKUP_SUBDIR);
        for dir in [&versions_parent, &backup_parent] {
            if let Err(source) = fs::create_dir_all(dir) {
                let err = InstallerError::Io {
                    operation: "create directory",
                    path: dir.clone(),
                    source,
                };
                session.record_failure(&err);
                return Err(err);
            }
        }

        if !session.paths.staging_dir.is_dir() {
            let err = InstallerError::StagingNotFound {
                path: session.paths.staging_dir.clone(),
            };
            session.record_failure(&err);
            return Err(err);
        }

        if session.paths.final_dir.exists() {
            if session.paths.backup_dir.exists()
                && let Err(source) = fs::remove_dir_all(&session.paths.backup_dir)
            {
                let err = InstallerError::Io {
                    operation: "clear stale backup directory",
                    path: session.paths.backup_dir.clone(),
                    source,
                };
                session.record_failure(&err);
                return Err(err);
            }

            if let Err(source) = fs::rename(&session.paths.final_dir, &session.paths.backup_dir) {
                let err = InstallerError::Io {
                    operation: "backup existing install",
                    path: session.paths.final_dir.clone(),
                    source,
                };
                session.record_failure(&err);
                return Err(err);
            }
            session.had_previous_install = true;
        }

        if let Err(source) = fs::rename(&session.paths.staging_dir, &session.paths.final_dir) {
            let commit_err = InstallerError::Io {
                operation: "promote staged install",
                path: session.paths.final_dir.clone(),
                source,
            };
            session.last_error = Some(commit_err.to_string());
            let _ = self.rollback(session);
            return Err(commit_err);
        }

        if session.had_previous_install && session.paths.backup_dir.exists() {
            let _ = fs::remove_dir_all(&session.paths.backup_dir);
        }

        session.apply(InstallEvent::CompleteInstall)?;
        Ok(session.paths.final_dir.clone())
    }

    /// Rolls back an in-progress or failed install session, cleaning staging artifacts
    /// and restoring any backed-up previous installation.
    pub fn rollback(&self, session: &mut InstallSession) -> Result<(), InstallerError> {
        session.apply(InstallEvent::BeginRollback)?;

        if session.paths.staging_dir.exists()
            && let Err(source) = fs::remove_dir_all(&session.paths.staging_dir)
        {
            let err = InstallerError::Io {
                operation: "remove staging directory during rollback",
                path: session.paths.staging_dir.clone(),
                source,
            };
            session.record_failure(&err);
            return Err(err);
        }

        if session.had_previous_install {
            if !session.paths.backup_dir.exists() {
                let err = InstallerError::BackupNotFound {
                    path: session.paths.backup_dir.clone(),
                };
                session.record_failure(&err);
                return Err(err);
            }
            if session.paths.final_dir.exists()
                && let Err(source) = fs::remove_dir_all(&session.paths.final_dir)
            {
                let err = InstallerError::Io {
                    operation: "remove partial install during rollback",
                    path: session.paths.final_dir.clone(),
                    source,
                };
                session.record_failure(&err);
                return Err(err);
            }
            if let Err(source) = fs::rename(&session.paths.backup_dir, &session.paths.final_dir) {
                let err = InstallerError::Io {
                    operation: "restore backup install",
                    path: session.paths.backup_dir.clone(),
                    source,
                };
                session.record_failure(&err);
                return Err(err);
            }
        }

        session.apply(InstallEvent::CompleteRollback)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "cairn_editor_installer_{label}_{}_{}",
                std::process::id(),
                unique
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn validate_version_accepts_semver_and_normalizes_v_prefix() {
        assert_eq!(validate_editor_version("0.1.0").unwrap(), "0.1.0");
        assert_eq!(validate_editor_version("v1.2.3").unwrap(), "1.2.3");
        assert_eq!(
            validate_editor_version("v2.0.0-alpha.1+build.42").unwrap(),
            "2.0.0-alpha.1+build.42"
        );
    }

    #[test]
    fn validate_version_rejects_invalid_inputs() {
        for bad in [
            "",
            "   ",
            "v",
            " 1.2.3",
            "1.2.3 ",
            "1.2",
            "1.2.3.4",
            "1.a.3",
            "../1.2.3",
            "1.2.3/foo",
            "1.2.3\\foo",
            "1.2.3\0",
            "1.2.3-",
            "1.2.3+",
            "1.2.3-bad_char",
        ] {
            assert!(
                matches!(
                    validate_editor_version(bad),
                    Err(InstallerError::InvalidVersion { .. })
                ),
                "expected InvalidVersion for {bad:?}"
            );
        }
    }

    #[test]
    fn validate_install_root_rejects_bad_paths() {
        assert!(matches!(
            EditorInstaller::new(""),
            Err(InstallerError::InvalidPath { .. })
        ));
        assert!(matches!(
            EditorInstaller::new("relative/editors"),
            Err(InstallerError::InvalidPath { .. })
        ));

        let temp = TempDir::new("bad_root");
        let with_parent = temp.path().join("..").join("escape");
        assert!(matches!(
            EditorInstaller::new(with_parent),
            Err(InstallerError::InvalidPath { .. })
        ));
        let with_null = PathBuf::from(format!("{}\0evil", temp.path().display()));
        assert!(matches!(
            EditorInstaller::new(with_null),
            Err(InstallerError::InvalidPath { .. })
        ));
    }

    #[test]
    fn plan_paths_produces_expected_layout() {
        let temp = TempDir::new("plan");
        let installer = EditorInstaller::new(temp.path()).unwrap();
        let paths = installer.plan_paths("v0.4.2").unwrap();

        assert_eq!(paths.version, "0.4.2");
        assert_eq!(
            paths.staging_dir,
            temp.path().join(".staging").join("0.4.2")
        );
        assert_eq!(paths.final_dir, temp.path().join("versions").join("0.4.2"));
        assert_eq!(paths.backup_dir, temp.path().join(".backup").join("0.4.2"));
    }

    #[test]
    fn state_machine_valid_and_invalid_transitions() {
        let s = InstallState::Idle;
        let s = s.transition(InstallEvent::Plan).unwrap();
        assert_eq!(s, InstallState::Planned);
        let s = s.transition(InstallEvent::BeginStaging).unwrap();
        assert_eq!(s, InstallState::Staging);
        let s = s.transition(InstallEvent::FinishStaging).unwrap();
        assert_eq!(s, InstallState::Staged);
        let s = s.transition(InstallEvent::BeginInstall).unwrap();
        assert_eq!(s, InstallState::Installing);
        let s = s.transition(InstallEvent::CompleteInstall).unwrap();
        assert_eq!(s, InstallState::Installed);
        assert!(s.is_terminal());

        let err = InstallState::Idle
            .transition(InstallEvent::CompleteInstall)
            .unwrap_err();
        assert!(matches!(
            err,
            InstallerError::InvalidTransition {
                from: InstallState::Idle,
                event: InstallEvent::CompleteInstall,
            }
        ));
        assert!(matches!(
            InstallState::Installed.transition(InstallEvent::BeginStaging),
            Err(InstallerError::InvalidTransition { .. })
        ));
    }

    #[test]
    fn disk_space_estimate_and_overflow() {
        let est = estimate_disk_space(100, None, 50, 25).unwrap();
        assert_eq!(est.extracted_bytes, 300);
        assert_eq!(est.staging_bytes, 300);
        assert_eq!(est.backup_bytes, 50);
        assert_eq!(est.overhead_bytes, 25);
        assert_eq!(est.total_required_bytes, 475);
        assert!(est.ensure_available(475).is_ok());
        assert!(matches!(
            est.ensure_available(474),
            Err(InstallerError::InsufficientDiskSpace {
                required_bytes: 475,
                available_bytes: 474,
            })
        ));

        let explicit = estimate_disk_space(100, Some(220), 0, 10).unwrap();
        assert_eq!(explicit.total_required_bytes, 330);

        assert!(matches!(
            estimate_disk_space(u64::MAX, None, 0, 0),
            Err(InstallerError::DiskSpaceOverflow)
        ));
        assert!(matches!(
            estimate_disk_space(u64::MAX, Some(1), 0, 0),
            Err(InstallerError::DiskSpaceOverflow)
        ));
    }

    #[test]
    fn atomic_install_and_list_versions() {
        let temp = TempDir::new("install");
        let installer = EditorInstaller::new(temp.path()).unwrap();

        let mut session = installer.begin_install("0.1.0").unwrap();
        assert_eq!(session.state(), InstallState::Planned);

        let staging = installer
            .prepare_staging(&mut session)
            .unwrap()
            .to_path_buf();
        assert_eq!(session.state(), InstallState::Staging);
        fs::write(staging.join("cairn-editor"), b"bin-v1").unwrap();

        installer.mark_staged(&mut session).unwrap();
        assert_eq!(session.state(), InstallState::Staged);

        let final_dir = installer.commit(&mut session).unwrap();
        assert_eq!(session.state(), InstallState::Installed);
        assert!(!session.had_previous_install());
        assert_eq!(fs::read(final_dir.join("cairn-editor")).unwrap(), b"bin-v1");
        assert!(!staging.exists());
        assert_eq!(installer.list_installed_versions().unwrap(), vec!["0.1.0"]);
    }

    #[test]
    fn upgrade_replaces_existing_and_cleans_backup() {
        let temp = TempDir::new("upgrade");
        let installer = EditorInstaller::new(temp.path()).unwrap();

        let mut s1 = installer.begin_install("0.2.0").unwrap();
        let st1 = installer.prepare_staging(&mut s1).unwrap().to_path_buf();
        fs::write(st1.join("cairn-editor"), b"old-build").unwrap();
        installer.mark_staged(&mut s1).unwrap();
        installer.commit(&mut s1).unwrap();

        let est = installer
            .estimate_install_space("0.2.0", 10, Some(20))
            .unwrap();
        assert_eq!(est.backup_bytes, 9);

        let mut s2 = installer.begin_install("0.2.0").unwrap();
        let st2 = installer.prepare_staging(&mut s2).unwrap().to_path_buf();
        fs::write(st2.join("cairn-editor"), b"new-build").unwrap();
        installer.mark_staged(&mut s2).unwrap();
        let final_dir = installer.commit(&mut s2).unwrap();

        assert!(s2.had_previous_install());
        assert_eq!(
            fs::read(final_dir.join("cairn-editor")).unwrap(),
            b"new-build"
        );
        assert!(!s2.paths().backup_dir.exists());
    }

    #[test]
    fn rollback_restores_previous_install_and_cleans_staging() {
        let temp = TempDir::new("rollback");
        let installer = EditorInstaller::new(temp.path()).unwrap();

        let mut s1 = installer.begin_install("0.3.0").unwrap();
        let st1 = installer.prepare_staging(&mut s1).unwrap().to_path_buf();
        fs::write(st1.join("cairn-editor"), b"good-v1").unwrap();
        installer.mark_staged(&mut s1).unwrap();
        let final_dir = installer.commit(&mut s1).unwrap();

        let mut s2 = installer.begin_install("0.3.0").unwrap();
        let st2 = installer.prepare_staging(&mut s2).unwrap().to_path_buf();
        fs::write(st2.join("cairn-editor"), b"bad-v2").unwrap();
        installer.mark_staged(&mut s2).unwrap();

        // Simulate backup already taken and partial new install written.
        fs::create_dir_all(s2.paths().backup_dir.parent().unwrap()).unwrap();
        fs::rename(&final_dir, &s2.paths().backup_dir).unwrap();
        s2.had_previous_install = true;
        fs::create_dir_all(&final_dir).unwrap();
        fs::write(final_dir.join("cairn-editor"), b"corrupt").unwrap();

        installer.rollback(&mut s2).unwrap();
        assert_eq!(session_state(&s2), InstallState::RolledBack);
        assert_eq!(
            fs::read(final_dir.join("cairn-editor")).unwrap(),
            b"good-v1"
        );
        assert!(!s2.paths().staging_dir.exists());
        assert!(!s2.paths().backup_dir.exists());
    }

    #[test]
    fn mark_staged_rejects_empty_staging_directory() {
        let temp = TempDir::new("empty_stage");
        let installer = EditorInstaller::new(temp.path()).unwrap();

        let mut session = installer.begin_install("0.5.0").unwrap();
        installer.prepare_staging(&mut session).unwrap();
        let err = installer.mark_staged(&mut session).unwrap_err();
        assert!(matches!(err, InstallerError::StagingEmpty { .. }));
        assert_eq!(session.state(), InstallState::Failed);
        assert!(session.last_error().is_some());
    }

    fn session_state(session: &InstallSession) -> InstallState {
        session.state()
    }
}
