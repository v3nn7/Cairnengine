//! Engine versions and local installs catalog model for Cairn Hub.
//!
//! Tracks discovered or registered Cairn Engine installations across release
//! channels (`Stable`, `Beta`, `Nightly`), manages the active default install,
//! inspects install directories for disk size and DLL counts, and formats
//! human-readable catalog summaries.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fmt::{self, Write as _};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

const BYTES_PER_MIB: u64 = 1024 * 1024;
const DEFAULT_SCAN_MAX_DEPTH: usize = 3;

/// Release channel for a Cairn Engine installation.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReleaseChannel {
    /// Production release build.
    #[default]
    Stable,
    /// Pre-release beta or release-candidate build.
    Beta,
    /// Automated nightly or development build.
    Nightly,
}

impl ReleaseChannel {
    /// Returns the canonical lowercase identifier for this release channel.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Beta => "beta",
            Self::Nightly => "nightly",
        }
    }

    /// Returns a capitalized display label for UI presentation.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Stable => "Stable",
            Self::Beta => "Beta",
            Self::Nightly => "Nightly",
        }
    }

    /// Returns all supported release channels in display order.
    #[must_use]
    pub const fn all() -> [Self; 3] {
        [Self::Stable, Self::Beta, Self::Nightly]
    }

    /// Infers the most likely [`ReleaseChannel`] from a version string.
    #[must_use]
    pub fn infer_from_version(version: &str) -> Self {
        let lower = version.trim().to_ascii_lowercase();
        if lower.contains("nightly") || lower.contains("dev") || lower.contains("canary") {
            Self::Nightly
        } else if lower.contains("beta") || lower.contains("alpha") || lower.contains("-rc") {
            Self::Beta
        } else {
            Self::Stable
        }
    }
}

impl fmt::Display for ReleaseChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ReleaseChannel {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "stable" => Ok(Self::Stable),
            "beta" => Ok(Self::Beta),
            "nightly" => Ok(Self::Nightly),
            other => {
                bail!("Unknown release channel '{other}' (expected 'stable', 'beta', or 'nightly')")
            }
        }
    }
}

/// Metadata describing a single Cairn Engine installation managed by Cairn Hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineInstall {
    /// Semantic version string for this engine build (e.g. `"0.1.0"`).
    pub version: String,
    /// Release channel associated with this build.
    pub channel: ReleaseChannel,
    /// Root directory of the engine installation.
    pub path: PathBuf,
    /// Whether this installation is the active default used for launches.
    pub is_default: bool,
    /// ISO-8601 UTC timestamp describing when the install was recorded.
    pub installed_at: String,
    /// Approximate on-disk footprint in MiB (rounded up to whole MiB when non-empty).
    pub size_mb: u64,
    /// Number of `.dll` dynamic libraries found in the install directory.
    pub dll_count: usize,
    /// Optional human-readable notes (e.g. source, target, or custom build flags).
    pub notes: String,
}

impl EngineInstall {
    /// Creates a new [`EngineInstall`] record with default metadata fields.
    #[must_use]
    pub fn new(
        version: impl Into<String>,
        channel: ReleaseChannel,
        path: impl Into<PathBuf>,
    ) -> Self {
        Self {
            version: version.into(),
            channel,
            path: path.into(),
            is_default: false,
            installed_at: String::new(),
            size_mb: 0,
            dll_count: 0,
            notes: String::new(),
        }
    }

    /// Returns `true` if `self.path` currently exists as a directory on disk.
    #[must_use]
    pub fn exists_on_disk(&self) -> bool {
        self.path.is_dir()
    }

    /// Inspects `dir` on disk to populate `size_mb`, `dll_count`, and `installed_at`.
    pub fn inspect_directory(
        version: impl Into<String>,
        channel: ReleaseChannel,
        dir: impl AsRef<Path>,
    ) -> Result<Self> {
        let path = dir.as_ref();
        if !path.exists() {
            bail!(
                "Engine install directory does not exist: {}",
                path.display()
            );
        }
        if !path.is_dir() {
            bail!("Engine install path is not a directory: {}", path.display());
        }

        let (total_bytes, dll_count) = scan_dir_stats(path, DEFAULT_SCAN_MAX_DEPTH)
            .with_context(|| format!("Failed to scan engine install at {}", path.display()))?;

        let size_mb = if total_bytes == 0 {
            0
        } else {
            total_bytes.div_ceil(BYTES_PER_MIB)
        };

        Ok(Self {
            version: version.into(),
            channel,
            path: path.to_path_buf(),
            is_default: false,
            installed_at: current_utc_timestamp(),
            size_mb,
            dll_count,
            notes: String::new(),
        })
    }
}

/// Catalog of Cairn Engine installations tracked by Cairn Hub.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallsCatalog {
    /// Registered engine installations.
    pub installs: Vec<EngineInstall>,
}

impl InstallsCatalog {
    /// Creates an empty [`InstallsCatalog`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Loads an [`InstallsCatalog`] from a JSON file, returning an empty catalog if missing.
    pub fn load(path: &Path) -> Result<Self> {
        let raw = match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => {
                return Err(err).with_context(|| {
                    format!("Failed to read engine installs catalog: {}", path.display())
                });
            }
        };
        let mut catalog: Self = serde_json::from_str(&raw).with_context(|| {
            format!(
                "Failed to parse engine installs catalog JSON: {}",
                path.display()
            )
        })?;
        catalog.normalize_default_invariant();
        Ok(catalog)
    }

    /// Atomically writes the catalog to `path` as pretty-printed JSON.
    pub fn save(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)
            .context("Failed to serialize engine installs catalog to JSON")?;
        cairn_base::atomic_write(path, json.as_bytes())
    }

    /// Detects the currently running Cairn installation from the active executable directory.
    ///
    /// Inspects `std::env::current_exe()`'s parent directory using the compiled
    /// `CARGO_PKG_VERSION`, infers the [`ReleaseChannel`], counts `.dll` libraries,
    /// and measures the directory footprint.
    pub fn detect_current_install() -> Result<EngineInstall> {
        let exe_path =
            std::env::current_exe().context("Failed to resolve current executable path")?;
        let install_dir = exe_path.parent().with_context(|| {
            format!(
                "Current executable has no parent directory: {}",
                exe_path.display()
            )
        })?;
        let version = env!("CARGO_PKG_VERSION");
        let mut install = Self::detect_install_in_dir(install_dir, version)?;
        install.is_default = true;
        install.notes = format!(
            "Detected from current executable ({})",
            exe_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("cairn-hub")
        );
        Ok(install)
    }

    /// Inspects `dir` for an installation of `version` and builds an [`EngineInstall`].
    pub fn detect_install_in_dir(dir: &Path, version: &str) -> Result<EngineInstall> {
        let trimmed = version.trim();
        if trimmed.is_empty() {
            bail!("Detected engine version must not be empty");
        }
        let channel = ReleaseChannel::infer_from_version(trimmed);
        EngineInstall::inspect_directory(trimmed, channel, dir)
    }

    /// Adds a new [`EngineInstall`] or updates an existing entry with the same `version`.
    ///
    /// Maintains the single-default invariant: if `install.is_default` is `true`, all
    /// existing entries have `is_default` cleared; if the catalog was empty, the newly
    /// added install becomes the default automatically.
    pub fn add_install(&mut self, mut install: EngineInstall) -> Result<()> {
        let trimmed_version = install.version.trim();
        if trimmed_version.is_empty() {
            bail!("Engine install version must not be empty");
        }
        if trimmed_version.len() != install.version.len() {
            install.version = trimmed_version.to_string();
        }
        if install.installed_at.trim().is_empty() {
            install.installed_at = current_utc_timestamp();
        }

        if self.installs.is_empty() {
            install.is_default = true;
            self.installs.push(install);
            return Ok(());
        }

        if install.is_default {
            for existing in &mut self.installs {
                existing.is_default = false;
            }
        }

        let other_has_default = self
            .installs
            .iter()
            .any(|e| e.version != install.version && e.is_default);
        if let Some(existing) = self
            .installs
            .iter_mut()
            .find(|entry| entry.version == install.version)
        {
            let was_default = existing.is_default;
            *existing = install;
            if was_default && !existing.is_default && !other_has_default {
                existing.is_default = true;
            }
        } else {
            self.installs.push(install);
        }

        Ok(())
    }

    /// Marks the installed engine matching `version` as the active default.
    pub fn set_default(&mut self, version: &str) -> Result<()> {
        if !self.installs.iter().any(|entry| entry.version == version) {
            bail!("Engine version '{version}' is not in the installs catalog");
        }
        for entry in &mut self.installs {
            entry.is_default = entry.version == version;
        }
        Ok(())
    }

    /// Removes the install matching `version` from the catalog.
    ///
    /// Returns `true` if an entry was removed. If the removed entry was marked
    /// `is_default`, the first remaining install (if any) becomes the new default.
    pub fn remove_install(&mut self, version: &str) -> bool {
        let mut removed = false;
        let mut removed_default = false;

        self.installs.retain(|entry| {
            if entry.version == version {
                removed = true;
                if entry.is_default {
                    removed_default = true;
                }
                false
            } else {
                true
            }
        });

        if removed_default
            && !self.installs.is_empty()
            && !self.installs.iter().any(|entry| entry.is_default)
        {
            self.installs[0].is_default = true;
        }

        removed
    }

    /// Returns references to all installs matching `channel` in catalog order.
    #[must_use]
    pub fn filtered_by_channel(&self, channel: ReleaseChannel) -> Vec<&EngineInstall> {
        self.installs
            .iter()
            .filter(|entry| entry.channel == channel)
            .collect()
    }

    /// Returns the currently selected default [`EngineInstall`], if any.
    #[must_use]
    pub fn default_install(&self) -> Option<&EngineInstall> {
        self.installs.iter().find(|entry| entry.is_default)
    }

    /// Looks up an install by exact version string.
    #[must_use]
    pub fn get(&self, version: &str) -> Option<&EngineInstall> {
        self.installs.iter().find(|entry| entry.version == version)
    }

    /// Returns the number of registered installs.
    #[must_use]
    pub fn len(&self) -> usize {
        self.installs.len()
    }

    /// Returns `true` when the catalog contains no installs.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.installs.is_empty()
    }

    /// Returns the sum of `size_mb` across all registered installs.
    #[must_use]
    pub fn total_size_mb(&self) -> u64 {
        self.installs
            .iter()
            .fold(0u64, |acc, entry| acc.saturating_add(entry.size_mb))
    }

    /// Formats a multi-line human-readable summary of all engine installs in the catalog.
    #[must_use]
    pub fn format_summary(&self) -> String {
        if self.installs.is_empty() {
            return String::from("Cairn Engine Installs: 0 installed (0 MB total)\n  (none)");
        }

        let default_label = self
            .default_install()
            .map(|d| d.version.as_str())
            .unwrap_or("none");

        let mut out = String::new();
        let _ = writeln!(
            out,
            "Cairn Engine Installs: {} installed ({} MB total, default: {})",
            self.installs.len(),
            self.total_size_mb(),
            default_label
        );

        for install in &self.installs {
            let marker = if install.is_default { "*" } else { " " };
            let dll_word = if install.dll_count == 1 {
                "DLL"
            } else {
                "DLLs"
            };
            let _ = write!(
                out,
                "  [{marker}] {} [{}] - {} MB, {} {dll_word} - {}",
                install.version,
                install.channel,
                install.size_mb,
                install.dll_count,
                install.path.display(),
            );
            if !install.installed_at.is_empty() {
                let _ = write!(out, " (installed {})", install.installed_at);
            }
            if !install.notes.is_empty() {
                let _ = write!(out, " — {}", install.notes);
            }
            out.push('\n');
        }

        // Trim trailing newline so callers get consistent line-terminated blocks without extra blank lines.
        if out.ends_with('\n') {
            out.pop();
        }
        out
    }

    /// Ensures at most one install is marked `is_default` (keeping the first marked entry).
    fn normalize_default_invariant(&mut self) {
        let mut seen_default = false;
        for entry in &mut self.installs {
            if entry.is_default {
                if seen_default {
                    entry.is_default = false;
                } else {
                    seen_default = true;
                }
            }
        }
        if !seen_default && !self.installs.is_empty() {
            self.installs[0].is_default = true;
        }
    }
}

/// Recursively walks `dir` up to `max_depth` levels and returns `(total_bytes, dll_count)`.
fn scan_dir_stats(dir: &Path, max_depth: usize) -> Result<(u64, usize)> {
    let mut total_bytes: u64 = 0;
    let mut dll_count: usize = 0;
    let mut stack: Vec<(PathBuf, usize)> = vec![(dir.to_path_buf(), 0)];

    while let Some((current, depth)) = stack.pop() {
        let entries = fs::read_dir(&current)
            .with_context(|| format!("Failed to read directory {}", current.display()))?;
        for entry_res in entries {
            let entry = entry_res
                .with_context(|| format!("Failed to read entry in {}", current.display()))?;
            let metadata = fs::symlink_metadata(entry.path())
                .with_context(|| format!("Failed to stat {}", entry.path().display()))?;
            let file_type = metadata.file_type();
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                if depth < max_depth {
                    stack.push((entry.path(), depth + 1));
                }
                continue;
            }
            if file_type.is_file() {
                total_bytes = total_bytes.saturating_add(metadata.len());
                if entry
                    .path()
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("dll"))
                {
                    dll_count = dll_count.saturating_add(1);
                }
            }
        }
    }

    Ok((total_bytes, dll_count))
}

/// Formats the current system time as an ISO-8601 UTC string (`YYYY-MM-DDTHH:MM:SSZ`).
fn current_utc_timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format_unix_utc(secs)
}

/// Converts Unix epoch seconds into an ISO-8601 UTC string using civil calendar arithmetic.
fn format_unix_utc(epoch_secs: u64) -> String {
    let days = (epoch_secs / 86_400) as i64;
    let rem = epoch_secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    // Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if month <= 2 { 1 } else { 0 };

    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn make_temp_dir(label: &str) -> PathBuf {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "cairn_hub_versions_{label}_{}_{}",
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn sample_install(version: &str, channel: ReleaseChannel, is_default: bool) -> EngineInstall {
        EngineInstall {
            version: version.to_string(),
            channel,
            path: PathBuf::from(format!("C:\\Cairn\\{version}")),
            is_default,
            installed_at: "2026-12-19T18:00:00Z".to_string(),
            size_mb: 256,
            dll_count: 4,
            notes: String::new(),
        }
    }

    #[test]
    fn release_channel_parsing_formatting_and_inference() {
        assert_eq!(ReleaseChannel::Stable.as_str(), "stable");
        assert_eq!(ReleaseChannel::Beta.label(), "Beta");
        assert_eq!(ReleaseChannel::Nightly.to_string(), "nightly");
        assert_eq!(ReleaseChannel::all().len(), 3);

        assert_eq!(
            "STABLE".parse::<ReleaseChannel>().unwrap(),
            ReleaseChannel::Stable
        );
        assert_eq!(
            "beta".parse::<ReleaseChannel>().unwrap(),
            ReleaseChannel::Beta
        );
        assert_eq!(
            " Nightly ".parse::<ReleaseChannel>().unwrap(),
            ReleaseChannel::Nightly
        );
        assert!("canary".parse::<ReleaseChannel>().is_err());

        assert_eq!(
            ReleaseChannel::infer_from_version("0.1.0"),
            ReleaseChannel::Stable
        );
        assert_eq!(
            ReleaseChannel::infer_from_version("0.2.0-beta.1"),
            ReleaseChannel::Beta
        );
        assert_eq!(
            ReleaseChannel::infer_from_version("0.2.0-rc.2"),
            ReleaseChannel::Beta
        );
        assert_eq!(
            ReleaseChannel::infer_from_version("0.3.0-nightly.20261219"),
            ReleaseChannel::Nightly
        );
    }

    #[test]
    fn add_install_validates_and_enforces_single_default() {
        let mut catalog = InstallsCatalog::new();

        let empty = EngineInstall::new("   ", ReleaseChannel::Stable, "C:\\Cairn\\empty");
        assert!(catalog.add_install(empty).is_err());

        // First install automatically becomes default.
        let v1 = sample_install("0.1.0", ReleaseChannel::Stable, false);
        catalog.add_install(v1).unwrap();
        assert_eq!(catalog.len(), 1);
        assert!(catalog.installs[0].is_default);

        // Adding another install marked is_default=true clears the previous default.
        let v2 = sample_install("0.2.0-beta.1", ReleaseChannel::Beta, true);
        catalog.add_install(v2).unwrap();
        assert_eq!(catalog.len(), 2);
        assert!(!catalog.get("0.1.0").unwrap().is_default);
        assert!(catalog.get("0.2.0-beta.1").unwrap().is_default);

        // Updating an existing version replaces metadata in place.
        let mut v1_updated = sample_install("0.1.0", ReleaseChannel::Stable, false);
        v1_updated.notes = "LTS patch".to_string();
        catalog.add_install(v1_updated).unwrap();
        assert_eq!(catalog.len(), 2);
        assert_eq!(catalog.get("0.1.0").unwrap().notes, "LTS patch");
    }

    #[test]
    fn set_default_switches_active_and_errors_when_missing() {
        let mut catalog = InstallsCatalog::new();
        catalog
            .add_install(sample_install("0.1.0", ReleaseChannel::Stable, true))
            .unwrap();
        catalog
            .add_install(sample_install("0.2.0", ReleaseChannel::Beta, false))
            .unwrap();

        assert!(catalog.set_default("9.9.9").is_err());
        catalog.set_default("0.2.0").unwrap();

        assert_eq!(
            catalog.default_install().map(|i| i.version.as_str()),
            Some("0.2.0")
        );
        assert!(!catalog.get("0.1.0").unwrap().is_default);
    }

    #[test]
    fn remove_install_promotes_fallback_default() {
        let mut catalog = InstallsCatalog::new();
        catalog
            .add_install(sample_install("0.1.0", ReleaseChannel::Stable, true))
            .unwrap();
        catalog
            .add_install(sample_install("0.2.0", ReleaseChannel::Beta, false))
            .unwrap();
        catalog
            .add_install(sample_install(
                "0.3.0-nightly",
                ReleaseChannel::Nightly,
                false,
            ))
            .unwrap();

        assert!(!catalog.remove_install("0.0.0"));
        assert!(catalog.remove_install("0.1.0"));
        assert_eq!(catalog.len(), 2);
        assert_eq!(
            catalog.default_install().map(|i| i.version.as_str()),
            Some("0.2.0")
        );

        assert!(catalog.remove_install("0.3.0-nightly"));
        assert!(catalog.remove_install("0.2.0"));
        assert!(catalog.is_empty());
        assert!(catalog.default_install().is_none());
    }

    #[test]
    fn filtered_by_channel_returns_only_matching_entries() {
        let mut catalog = InstallsCatalog::new();
        catalog
            .add_install(sample_install("0.1.0", ReleaseChannel::Stable, true))
            .unwrap();
        catalog
            .add_install(sample_install("0.1.1", ReleaseChannel::Stable, false))
            .unwrap();
        catalog
            .add_install(sample_install("0.2.0-beta.1", ReleaseChannel::Beta, false))
            .unwrap();
        catalog
            .add_install(sample_install(
                "0.3.0-nightly.1",
                ReleaseChannel::Nightly,
                false,
            ))
            .unwrap();

        let stable = catalog.filtered_by_channel(ReleaseChannel::Stable);
        assert_eq!(stable.len(), 2);
        assert_eq!(stable[0].version, "0.1.0");
        assert_eq!(stable[1].version, "0.1.1");

        let beta = catalog.filtered_by_channel(ReleaseChannel::Beta);
        assert_eq!(beta.len(), 1);
        assert_eq!(beta[0].version, "0.2.0-beta.1");

        let nightly = catalog.filtered_by_channel(ReleaseChannel::Nightly);
        assert_eq!(nightly.len(), 1);
        assert_eq!(nightly[0].version, "0.3.0-nightly.1");
    }

    #[test]
    fn format_summary_handles_empty_and_populated_catalogs() {
        let empty = InstallsCatalog::new();
        let empty_summary = empty.format_summary();
        assert!(empty_summary.contains("0 installed"));
        assert!(empty_summary.contains("(none)"));

        let mut catalog = InstallsCatalog::new();
        let mut primary = sample_install("0.1.0", ReleaseChannel::Stable, true);
        primary.size_mb = 512;
        primary.dll_count = 1;
        primary.notes = "Bundled editor".to_string();
        catalog.add_install(primary).unwrap();

        let mut secondary = sample_install("0.2.0-nightly", ReleaseChannel::Nightly, false);
        secondary.size_mb = 600;
        secondary.dll_count = 3;
        catalog.add_install(secondary).unwrap();

        let summary = catalog.format_summary();
        assert!(summary.contains("2 installed (1112 MB total, default: 0.1.0)"));
        assert!(summary.contains("[*] 0.1.0 [stable] - 512 MB, 1 DLL -"));
        assert!(summary.contains("Bundled editor"));
        assert!(summary.contains("[ ] 0.2.0-nightly [nightly] - 600 MB, 3 DLLs -"));
    }

    #[test]
    fn detect_install_in_dir_counts_dlls_and_measures_size() {
        let root = make_temp_dir("detect_dir");
        let bin_dir = root.join("bin");
        fs::create_dir_all(&bin_dir).unwrap();

        fs::write(root.join("cairn-editor.exe"), vec![0u8; 4096]).unwrap();
        fs::write(root.join("dxcompiler.dll"), vec![1u8; 2048]).unwrap();
        fs::write(bin_dir.join("AUDIO_MOD.DLL"), vec![2u8; 1024]).unwrap();
        fs::write(bin_dir.join("readme.txt"), b"hello").unwrap();

        let install = InstallsCatalog::detect_install_in_dir(&root, "0.2.0-beta.3").unwrap();
        assert_eq!(install.version, "0.2.0-beta.3");
        assert_eq!(install.channel, ReleaseChannel::Beta);
        assert_eq!(install.path, root);
        assert_eq!(install.dll_count, 2);
        assert_eq!(install.size_mb, 1);
        assert!(install.installed_at.ends_with('Z'));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn detect_current_install_succeeds_for_running_binary() {
        let detected = InstallsCatalog::detect_current_install().unwrap();
        assert_eq!(detected.version, env!("CARGO_PKG_VERSION"));
        assert!(detected.is_default);
        assert!(detected.exists_on_disk());
        assert!(!detected.notes.is_empty());
    }

    #[test]
    fn catalog_json_round_trip() {
        let mut catalog = InstallsCatalog::new();
        catalog
            .add_install(sample_install("0.1.0", ReleaseChannel::Stable, true))
            .unwrap();
        catalog
            .add_install(sample_install("0.2.0-beta.1", ReleaseChannel::Beta, false))
            .unwrap();

        let json = serde_json::to_string_pretty(&catalog).unwrap();
        let parsed: InstallsCatalog = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, catalog);
    }

    #[test]
    fn unix_epoch_formats_to_expected_utc_iso_string() {
        assert_eq!(format_unix_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_unix_utc(1_766_168_078), "2025-12-19T18:14:38Z");
    }
}
