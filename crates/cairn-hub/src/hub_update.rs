use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

/// Release channel tracked by [`HubUpdateManager`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    /// Production releases only (pre-release versions are excluded).
    #[default]
    Stable,
    /// Includes pre-release / nightly builds in addition to stable releases.
    Nightly,
}

impl UpdateChannel {
    /// Returns the lowercase canonical name for this channel.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Nightly => "nightly",
        }
    }

    /// Returns `true` if pre-release semver identifiers are eligible on this channel.
    pub fn allows_prerelease(self) -> bool {
        matches!(self, Self::Nightly)
    }
}

impl fmt::Display for UpdateChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for UpdateChannel {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "stable" => Ok(Self::Stable),
            "nightly" => Ok(Self::Nightly),
            other => bail!("Unknown update channel '{other}' (expected 'stable' or 'nightly')"),
        }
    }
}

/// Lightweight Semantic Versioning (2.0.0) representation used for update checks.
///
/// Per SemVer 2.0.0, build metadata (`+...`) is preserved for display but ignored
/// when comparing precedence or equality.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    #[serde(default)]
    pub prerelease: Option<String>,
    #[serde(default)]
    pub build: Option<String>,
}

impl SemVer {
    /// Creates a stable `major.minor.patch` version.
    pub fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self {
            major,
            minor,
            patch,
            prerelease: None,
            build: None,
        }
    }

    /// Parses a semver string, optionally prefixed with `v` or `V`.
    pub fn parse(input: &str) -> Result<Self> {
        let trimmed = input.trim();
        let raw = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);

        if raw.is_empty() {
            bail!("Version string cannot be empty");
        }

        let (without_build, build) = match raw.split_once('+') {
            Some((core, build_meta)) => {
                validate_build_metadata(build_meta, trimmed)?;
                (core, Some(build_meta.to_string()))
            }
            None => (raw, None),
        };

        let (core, prerelease) = match without_build.split_once('-') {
            Some((core, pre)) => {
                validate_prerelease(pre, trimmed)?;
                (core, Some(pre.to_string()))
            }
            None => (without_build, None),
        };

        let mut parts = core.split('.');
        let major = parse_numeric_core(parts.next(), "major", trimmed)?;
        let minor = parse_numeric_core(parts.next(), "minor", trimmed)?;
        let patch = parse_numeric_core(parts.next(), "patch", trimmed)?;
        if parts.next().is_some() {
            bail!("Invalid version '{trimmed}': expected major.minor.patch");
        }

        Ok(Self {
            major,
            minor,
            patch,
            prerelease,
            build,
        })
    }

    /// Returns `true` if this version carries a pre-release identifier.
    pub fn is_prerelease(&self) -> bool {
        self.prerelease.is_some()
    }
}

impl PartialEq for SemVer {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for SemVer {}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then_with(|| self.minor.cmp(&other.minor))
            .then_with(|| self.patch.cmp(&other.patch))
            .then_with(|| {
                compare_prerelease(self.prerelease.as_deref(), other.prerelease.as_deref())
            })
    }
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(pre) = &self.prerelease {
            write!(f, "-{pre}")?;
        }
        if let Some(build) = &self.build {
            write!(f, "+{build}")?;
        }
        Ok(())
    }
}

impl FromStr for SemVer {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        Self::parse(s)
    }
}

fn parse_numeric_core(segment: Option<&str>, label: &str, full: &str) -> Result<u64> {
    let seg =
        segment.ok_or_else(|| anyhow::anyhow!("Invalid version '{full}': missing {label}"))?;
    if seg.is_empty() || !seg.bytes().all(|b| b.is_ascii_digit()) {
        bail!("Invalid version '{full}': {label} component '{seg}' must be ASCII digits");
    }
    if seg.len() > 1 && seg.starts_with('0') {
        bail!("Invalid version '{full}': {label} component '{seg}' must not have leading zeros");
    }
    seg.parse::<u64>()
        .with_context(|| format!("Invalid version '{full}': {label} component '{seg}' overflowed"))
}

fn validate_prerelease(pre: &str, full: &str) -> Result<()> {
    if pre.is_empty() {
        bail!("Invalid version '{full}': prerelease identifier cannot be empty");
    }
    for ident in pre.split('.') {
        if ident.is_empty()
            || !ident
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            bail!("Invalid version '{full}': invalid prerelease identifier '{ident}'");
        }
        if ident.len() > 1 && ident.starts_with('0') && ident.bytes().all(|b| b.is_ascii_digit()) {
            bail!(
                "Invalid version '{full}': numeric prerelease identifier '{ident}' must not have leading zeros"
            );
        }
    }
    Ok(())
}

fn validate_build_metadata(build: &str, full: &str) -> Result<()> {
    if build.is_empty() {
        bail!("Invalid version '{full}': build metadata cannot be empty");
    }
    for ident in build.split('.') {
        if ident.is_empty()
            || !ident
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            bail!("Invalid version '{full}': invalid build metadata identifier '{ident}'");
        }
    }
    Ok(())
}

fn compare_prerelease(a: Option<&str>, b: Option<&str>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a_str), Some(b_str)) => {
            let mut a_parts = a_str.split('.');
            let mut b_parts = b_str.split('.');
            loop {
                match (a_parts.next(), b_parts.next()) {
                    (None, None) => return Ordering::Equal,
                    (None, Some(_)) => return Ordering::Less,
                    (Some(_), None) => return Ordering::Greater,
                    (Some(a_id), Some(b_id)) => {
                        let ord = compare_prerelease_ident(a_id, b_id);
                        if ord != Ordering::Equal {
                            return ord;
                        }
                    }
                }
            }
        }
    }
}

fn compare_prerelease_ident(a: &str, b: &str) -> Ordering {
    let a_num = a.parse::<u64>().ok();
    let b_num = b.parse::<u64>().ok();
    match (a_num, b_num) {
        (Some(an), Some(bn)) => an.cmp(&bn),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.cmp(b),
    }
}

/// Stateless helper for comparing semantic versions against an [`UpdateChannel`].
#[derive(Debug, Default, Clone, Copy)]
pub struct SemVerChecker;

impl SemVerChecker {
    /// Returns `true` if `candidate` has strictly higher precedence than `current`.
    pub fn is_newer(current: &SemVer, candidate: &SemVer) -> bool {
        candidate > current
    }

    /// Returns `true` if `version` is eligible under `channel`.
    pub fn is_eligible_for_channel(version: &SemVer, channel: UpdateChannel) -> bool {
        channel.allows_prerelease() || !version.is_prerelease()
    }

    /// Parses `current` and `candidate`, returning `Some(candidate)` when `candidate`
    /// is eligible for `channel` and strictly newer than `current`.
    pub fn evaluate_update(
        current: &str,
        candidate: &str,
        channel: UpdateChannel,
    ) -> Result<Option<SemVer>> {
        let current_ver = SemVer::parse(current)?;
        let candidate_ver = SemVer::parse(candidate)?;
        if Self::is_eligible_for_channel(&candidate_ver, channel)
            && Self::is_newer(&current_ver, &candidate_ver)
        {
            Ok(Some(candidate_ver))
        } else {
            Ok(None)
        }
    }
}

/// Metadata describing a candidate or active hub update release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubUpdateInfo {
    pub version: String,
    pub channel: UpdateChannel,
    #[serde(default)]
    pub release_notes: Option<String>,
    #[serde(default)]
    pub download_url: Option<String>,
    #[serde(default)]
    pub sha256_hex: Option<String>,
    #[serde(default)]
    pub size_bytes: Option<u64>,
}

impl HubUpdateInfo {
    /// Creates a minimal [`HubUpdateInfo`] for the given version and channel.
    pub fn new(version: impl Into<String>, channel: UpdateChannel) -> Self {
        Self {
            version: version.into(),
            channel,
            release_notes: None,
            download_url: None,
            sha256_hex: None,
            size_bytes: None,
        }
    }

    /// Parses `self.version` as a [`SemVer`].
    pub fn parsed_version(&self) -> Result<SemVer> {
        SemVer::parse(&self.version)
    }
}

/// Update decision state machine for the Cairn Hub self-updater.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HubUpdateState {
    /// No newer eligible update is currently known.
    #[default]
    UpToDate,
    /// A newer eligible release has been discovered and can be downloaded.
    Available(HubUpdateInfo),
    /// An update payload is actively being downloaded.
    Downloading {
        info: HubUpdateInfo,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    /// The update payload is downloaded and staged, waiting for a hub restart.
    ReadyToRestart {
        info: HubUpdateInfo,
        staged_path: PathBuf,
    },
}

impl HubUpdateState {
    pub fn is_up_to_date(&self) -> bool {
        matches!(self, Self::UpToDate)
    }

    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available(_))
    }

    pub fn is_downloading(&self) -> bool {
        matches!(self, Self::Downloading { .. })
    }

    pub fn is_ready_to_restart(&self) -> bool {
        matches!(self, Self::ReadyToRestart { .. })
    }

    /// Returns the release info associated with any non-`UpToDate` state.
    pub fn pending_info(&self) -> Option<&HubUpdateInfo> {
        match self {
            Self::UpToDate => None,
            Self::Available(info)
            | Self::Downloading { info, .. }
            | Self::ReadyToRestart { info, .. } => Some(info),
        }
    }

    /// Returns download progress in `[0.0, 1.0]` when downloading with a known total size.
    pub fn progress_fraction(&self) -> Option<f32> {
        match self {
            Self::Downloading {
                downloaded_bytes,
                total_bytes: Some(total),
                ..
            } if *total > 0 => Some((*downloaded_bytes as f32 / *total as f32).clamp(0.0, 1.0)),
            _ => None,
        }
    }
}

/// Manages update channel selection, semver checks, and the hub update state machine.
#[derive(Debug, Clone)]
pub struct HubUpdateManager {
    current_version: SemVer,
    channel: UpdateChannel,
    state: HubUpdateState,
}

impl HubUpdateManager {
    /// Creates a new manager for the running hub `current_version` and `channel`.
    pub fn new(current_version: &str, channel: UpdateChannel) -> Result<Self> {
        let parsed = SemVer::parse(current_version)?;
        Ok(Self::with_semver(parsed, channel))
    }

    /// Creates a new manager from an already-parsed [`SemVer`].
    pub fn with_semver(current_version: SemVer, channel: UpdateChannel) -> Self {
        Self {
            current_version,
            channel,
            state: HubUpdateState::UpToDate,
        }
    }

    pub fn current_version(&self) -> &SemVer {
        &self.current_version
    }

    pub fn channel(&self) -> UpdateChannel {
        self.channel
    }

    pub fn state(&self) -> &HubUpdateState {
        &self.state
    }

    /// Updates the tracked release channel.
    ///
    /// If an update is currently in [`HubUpdateState::Available`] and is no longer
    /// eligible under the new channel, the state resets to [`HubUpdateState::UpToDate`].
    pub fn set_channel(&mut self, channel: UpdateChannel) {
        self.channel = channel;
        if let HubUpdateState::Available(info) = &self.state {
            let still_eligible = info
                .parsed_version()
                .map(|ver| SemVerChecker::is_eligible_for_channel(&ver, channel))
                .unwrap_or(false)
                && (channel == UpdateChannel::Nightly || info.channel == UpdateChannel::Stable);
            if !still_eligible {
                self.state = HubUpdateState::UpToDate;
            }
        }
    }

    /// Evaluates a single candidate release and updates the state machine.
    ///
    /// Returns an error if a download is already in progress or staged for restart.
    pub fn check_release(&mut self, candidate: HubUpdateInfo) -> Result<&HubUpdateState> {
        self.ensure_checkable()?;
        let ver = candidate.parsed_version()?;
        if self.is_candidate_offered(&candidate, &ver) {
            self.state = HubUpdateState::Available(candidate);
        } else {
            self.state = HubUpdateState::UpToDate;
        }
        Ok(&self.state)
    }

    /// Evaluates multiple candidate releases and selects the highest newer eligible version.
    ///
    /// Returns an error if a download is already in progress or staged for restart.
    pub fn select_best_release(
        &mut self,
        candidates: impl IntoIterator<Item = HubUpdateInfo>,
    ) -> Result<&HubUpdateState> {
        self.ensure_checkable()?;
        let mut best: Option<(SemVer, HubUpdateInfo)> = None;
        for candidate in candidates {
            let ver = candidate.parsed_version()?;
            if !self.is_candidate_offered(&candidate, &ver) {
                continue;
            }
            let replace = match &best {
                None => true,
                Some((best_ver, _)) => ver > *best_ver,
            };
            if replace {
                best = Some((ver, candidate));
            }
        }

        self.state = match best {
            Some((_, info)) => HubUpdateState::Available(info),
            None => HubUpdateState::UpToDate,
        };
        Ok(&self.state)
    }

    /// Transitions [`HubUpdateState::Available`] to [`HubUpdateState::Downloading`].
    pub fn begin_download(&mut self, total_bytes: Option<u64>) -> Result<&HubUpdateState> {
        match std::mem::take(&mut self.state) {
            HubUpdateState::Available(info) => {
                let total = total_bytes.or(info.size_bytes);
                self.state = HubUpdateState::Downloading {
                    info,
                    downloaded_bytes: 0,
                    total_bytes: total,
                };
                Ok(&self.state)
            }
            other => {
                self.state = other;
                bail!("Cannot begin download unless an update is available")
            }
        }
    }

    /// Updates byte progress while in [`HubUpdateState::Downloading`].
    pub fn update_progress(
        &mut self,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    ) -> Result<&HubUpdateState> {
        match &mut self.state {
            HubUpdateState::Downloading {
                downloaded_bytes: current,
                total_bytes: total,
                ..
            } => {
                *current = downloaded_bytes;
                if total_bytes.is_some() {
                    *total = total_bytes;
                }
                Ok(&self.state)
            }
            _ => bail!("Cannot update download progress when no download is in progress"),
        }
    }

    /// Transitions [`HubUpdateState::Downloading`] to [`HubUpdateState::ReadyToRestart`].
    pub fn finish_download(&mut self, staged_path: impl Into<PathBuf>) -> Result<&HubUpdateState> {
        match std::mem::take(&mut self.state) {
            HubUpdateState::Downloading { info, .. } => {
                self.state = HubUpdateState::ReadyToRestart {
                    info,
                    staged_path: staged_path.into(),
                };
                Ok(&self.state)
            }
            other => {
                self.state = other;
                bail!("Cannot mark update ready to restart when no download is in progress")
            }
        }
    }

    /// Cancels an active download and returns to [`HubUpdateState::Available`].
    pub fn cancel_download(&mut self) -> Result<&HubUpdateState> {
        match std::mem::take(&mut self.state) {
            HubUpdateState::Downloading { info, .. } => {
                self.state = HubUpdateState::Available(info);
                Ok(&self.state)
            }
            other => {
                self.state = other;
                bail!("Cannot cancel download when no download is in progress")
            }
        }
    }

    /// Resets the state machine back to [`HubUpdateState::UpToDate`].
    pub fn reset(&mut self) {
        self.state = HubUpdateState::UpToDate;
    }

    fn ensure_checkable(&self) -> Result<()> {
        match &self.state {
            HubUpdateState::Downloading { .. } => {
                bail!("Cannot check for updates while a download is in progress")
            }
            HubUpdateState::ReadyToRestart { .. } => {
                bail!("Cannot check for updates while an update is ready to restart")
            }
            HubUpdateState::UpToDate | HubUpdateState::Available(_) => Ok(()),
        }
    }

    fn is_candidate_offered(&self, info: &HubUpdateInfo, ver: &SemVer) -> bool {
        let channel_match =
            self.channel == UpdateChannel::Nightly || info.channel == UpdateChannel::Stable;
        channel_match
            && SemVerChecker::is_eligible_for_channel(ver, self.channel)
            && SemVerChecker::is_newer(&self.current_version, ver)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_channel_round_trip() {
        assert_eq!(UpdateChannel::Stable.as_str(), "stable");
        assert_eq!(UpdateChannel::Nightly.as_str(), "nightly");
        assert_eq!(
            "Stable".parse::<UpdateChannel>().unwrap(),
            UpdateChannel::Stable
        );
        assert_eq!(
            "nightly".parse::<UpdateChannel>().unwrap(),
            UpdateChannel::Nightly
        );
        assert!("beta".parse::<UpdateChannel>().is_err());
        assert!(!UpdateChannel::Stable.allows_prerelease());
        assert!(UpdateChannel::Nightly.allows_prerelease());
    }

    #[test]
    fn semver_parsing_and_validation() {
        let v = SemVer::parse("v1.2.3-nightly.10+abc123").unwrap();
        assert_eq!(v.major, 1);
        assert_eq!(v.minor, 2);
        assert_eq!(v.patch, 3);
        assert_eq!(v.prerelease.as_deref(), Some("nightly.10"));
        assert_eq!(v.build.as_deref(), Some("abc123"));
        assert!(v.is_prerelease());
        assert_eq!(v.to_string(), "1.2.3-nightly.10+abc123");

        assert!(SemVer::parse("").is_err());
        assert!(SemVer::parse("1.2").is_err());
        assert!(SemVer::parse("1.2.3.4").is_err());
        assert!(SemVer::parse("01.2.3").is_err());
        assert!(SemVer::parse("1.2.3-").is_err());
        assert!(SemVer::parse("1.2.3+").is_err());
        assert!(SemVer::parse("1.2.3-alpha.01").is_err());
    }

    #[test]
    fn semver_ordering_and_build_metadata() {
        let v1 = SemVer::parse("1.0.0-alpha").unwrap();
        let v2 = SemVer::parse("1.0.0-alpha.1").unwrap();
        let v3 = SemVer::parse("1.0.0-nightly.2").unwrap();
        let v4 = SemVer::parse("1.0.0-nightly.10").unwrap();
        let v5 = SemVer::parse("1.0.0+build.1").unwrap();
        let v6 = SemVer::parse("1.0.0+build.2").unwrap();
        let v7 = SemVer::parse("1.0.1").unwrap();

        assert!(v1 < v2);
        assert!(v2 < v3);
        assert!(v3 < v4);
        assert!(v4 < v5);
        assert_eq!(v5, v6);
        assert!(v6 < v7);
    }

    #[test]
    fn semver_checker_filters_by_channel() {
        assert_eq!(
            SemVerChecker::evaluate_update("1.0.0", "1.1.0-nightly.1", UpdateChannel::Stable)
                .unwrap(),
            None
        );
        assert_eq!(
            SemVerChecker::evaluate_update("1.0.0", "1.1.0-nightly.1", UpdateChannel::Nightly)
                .unwrap(),
            Some(SemVer::parse("1.1.0-nightly.1").unwrap())
        );
        assert_eq!(
            SemVerChecker::evaluate_update("1.1.0", "1.0.9", UpdateChannel::Stable).unwrap(),
            None
        );
        assert_eq!(
            SemVerChecker::evaluate_update("1.1.0", "1.1.0", UpdateChannel::Nightly).unwrap(),
            None
        );
    }

    #[test]
    fn state_machine_happy_path() {
        let mut mgr = HubUpdateManager::new("0.1.0", UpdateChannel::Stable).unwrap();
        assert!(mgr.state().is_up_to_date());

        let info = HubUpdateInfo {
            version: "0.2.0".to_string(),
            channel: UpdateChannel::Stable,
            release_notes: Some("Bug fixes".to_string()),
            download_url: Some("https://example.invalid/cairn-0.2.0.zip".to_string()),
            sha256_hex: None,
            size_bytes: Some(1000),
        };
        mgr.check_release(info).unwrap();
        assert!(mgr.state().is_available());
        assert_eq!(mgr.state().pending_info().unwrap().version, "0.2.0");

        mgr.begin_download(None).unwrap();
        assert!(mgr.state().is_downloading());
        assert_eq!(mgr.state().progress_fraction(), Some(0.0));

        mgr.update_progress(250, None).unwrap();
        assert_eq!(mgr.state().progress_fraction(), Some(0.25));

        mgr.update_progress(1200, Some(1000)).unwrap();
        assert_eq!(mgr.state().progress_fraction(), Some(1.0));

        mgr.finish_download("staging/cairn-hub.exe").unwrap();
        assert!(mgr.state().is_ready_to_restart());
        match mgr.state() {
            HubUpdateState::ReadyToRestart { staged_path, info } => {
                assert_eq!(staged_path, &PathBuf::from("staging/cairn-hub.exe"));
                assert_eq!(info.version, "0.2.0");
            }
            other => panic!("expected ReadyToRestart, got {other:?}"),
        }

        mgr.reset();
        assert!(mgr.state().is_up_to_date());
    }

    #[test]
    fn state_machine_rejects_invalid_transitions() {
        let mut mgr = HubUpdateManager::new("1.0.0", UpdateChannel::Stable).unwrap();
        assert!(mgr.begin_download(Some(10)).is_err());
        assert!(mgr.update_progress(5, Some(10)).is_err());
        assert!(mgr.finish_download("x").is_err());
        assert!(mgr.cancel_download().is_err());

        mgr.check_release(HubUpdateInfo::new("1.1.0", UpdateChannel::Stable))
            .unwrap();
        mgr.begin_download(Some(100)).unwrap();
        assert!(
            mgr.check_release(HubUpdateInfo::new("1.2.0", UpdateChannel::Stable))
                .is_err()
        );

        mgr.cancel_download().unwrap();
        assert!(mgr.state().is_available());

        mgr.begin_download(Some(100)).unwrap();
        mgr.finish_download("staged/bin").unwrap();
        assert!(
            mgr.select_best_release([HubUpdateInfo::new("2.0.0", UpdateChannel::Stable)])
                .is_err()
        );
    }

    #[test]
    fn select_best_release_and_channel_switch() {
        let mut mgr = HubUpdateManager::new("0.1.0", UpdateChannel::Nightly).unwrap();
        let candidates = vec![
            HubUpdateInfo::new("0.1.0", UpdateChannel::Stable),
            HubUpdateInfo::new("0.2.0-nightly.2", UpdateChannel::Nightly),
            HubUpdateInfo::new("0.2.0-nightly.10", UpdateChannel::Nightly),
            HubUpdateInfo::new("0.1.5", UpdateChannel::Stable),
        ];

        mgr.select_best_release(candidates).unwrap();
        assert_eq!(
            mgr.state().pending_info().unwrap().version,
            "0.2.0-nightly.10"
        );

        // Switching to Stable drops the currently available nightly release.
        mgr.set_channel(UpdateChannel::Stable);
        assert!(mgr.state().is_up_to_date());
    }
}
