//! Read-only update information model for Cairn Hub.
//!
//! Exposes immutable release channel metadata (fixed `'static` manifest URLs
//! that end-users cannot mutate at runtime) along with pure helpers for
//! semantic version comparison, changelog line formatting, and HTTPS URL
//! validation.

use std::cmp::Ordering;

/// Immutable metadata describing an official Cairn Hub update channel.
///
/// All fields are `'static` string slices so the manifest URL is compiled-in
/// and cannot be mutated by end-users.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdateChannelInfo {
    pub name: &'static str,
    pub manifest_url: &'static str,
    pub description: &'static str,
}

/// Official default stable release channel for Cairn Hub.
pub const STABLE_CHANNEL: UpdateChannelInfo = UpdateChannelInfo {
    name: "Stable",
    manifest_url: "https://v3nn7.github.io/Cairnengine/latest.json",
    description: "Official stable releases for Cairn Engine and Cairn Hub.",
};

/// Read-only list of official update channels supported by Cairn Hub.
pub const OFFICIAL_CHANNELS: [UpdateChannelInfo; 1] = [STABLE_CHANNEL];

/// Returns the default read-only update channel metadata.
#[must_use]
pub const fn default_channel() -> &'static UpdateChannelInfo {
    &STABLE_CHANNEL
}

/// Returns the read-only slice of official update channels.
#[must_use]
pub const fn official_channels() -> &'static [UpdateChannelInfo] {
    &OFFICIAL_CHANNELS
}

/// Read-only update view model for Cairn Hub.
///
/// Holds the installed version, the selected immutable [`UpdateChannelInfo`],
/// and optional remote release metadata without exposing any mutable manifest
/// URL field or setter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubUpdatesModel {
    installed_version: String,
    channel: &'static UpdateChannelInfo,
    latest_version: Option<String>,
    release_notes: Option<String>,
    download_url: Option<String>,
}

impl HubUpdatesModel {
    /// Creates a new read-only update model bound to [`STABLE_CHANNEL`].
    #[must_use]
    pub fn new(installed_version: impl Into<String>) -> Self {
        Self::with_channel(installed_version, &STABLE_CHANNEL)
    }

    /// Creates a new read-only update model bound to a static [`UpdateChannelInfo`].
    #[must_use]
    pub fn with_channel(
        installed_version: impl Into<String>,
        channel: &'static UpdateChannelInfo,
    ) -> Self {
        Self {
            installed_version: installed_version.into(),
            channel,
            latest_version: None,
            release_notes: None,
            download_url: None,
        }
    }

    /// Returns the immutable channel metadata.
    #[must_use]
    pub const fn channel(&self) -> &'static UpdateChannelInfo {
        self.channel
    }

    /// Returns the read-only manifest URL for the active channel.
    #[must_use]
    pub const fn manifest_url(&self) -> &'static str {
        self.channel.manifest_url
    }

    /// Returns the currently installed version string.
    #[must_use]
    pub fn installed_version(&self) -> &str {
        &self.installed_version
    }

    /// Returns the latest version string reported by the manifest, if fetched.
    #[must_use]
    pub fn latest_version(&self) -> Option<&str> {
        self.latest_version.as_deref()
    }

    /// Returns the raw release notes reported by the manifest, if fetched.
    #[must_use]
    pub fn release_notes(&self) -> Option<&str> {
        self.release_notes.as_deref()
    }

    /// Returns the release download URL only if it is a valid HTTPS URL.
    #[must_use]
    pub fn download_url(&self) -> Option<&str> {
        self.download_url
            .as_deref()
            .filter(|url| is_valid_https_url(url))
    }

    /// Populates fetched release metadata without altering the channel's manifest URL.
    pub fn set_release_metadata(
        &mut self,
        latest_version: impl Into<String>,
        release_notes: impl Into<String>,
        download_url: impl Into<String>,
    ) {
        let url = download_url.into();
        self.latest_version = Some(latest_version.into());
        self.release_notes = Some(release_notes.into());
        self.download_url = is_valid_https_url(&url).then_some(url);
    }

    /// Returns `true` when a fetched `latest_version` is strictly newer than `installed_version`.
    #[must_use]
    pub fn is_update_available(&self) -> bool {
        self.latest_version
            .as_deref()
            .is_some_and(|latest| compare_semver(&self.installed_version, latest) == Ordering::Less)
    }

    /// Returns the formatted changelog lines for the current release notes.
    #[must_use]
    pub fn formatted_changelog(&self) -> Vec<String> {
        self.release_notes
            .as_deref()
            .map(format_changelog_lines)
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedSemVer<'a> {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Option<&'a str>,
}

impl<'a> ParsedSemVer<'a> {
    fn parse(input: &'a str) -> Self {
        let trimmed = input.trim();
        let raw = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);

        let without_build = raw.split_once('+').map_or(raw, |(core, _)| core);
        let (core, prerelease) = match without_build.split_once('-') {
            Some((core, pre)) if !pre.is_empty() => (core, Some(pre)),
            Some((core, _)) => (core, None),
            None => (without_build, None),
        };

        let mut parts = core.split('.');
        let major = parts
            .next()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let minor = parts
            .next()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let patch = parts
            .next()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);

        Self {
            major,
            minor,
            patch,
            prerelease,
        }
    }
}

impl Ord for ParsedSemVer<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then_with(|| self.minor.cmp(&other.minor))
            .then_with(|| self.patch.cmp(&other.patch))
            .then_with(|| compare_prerelease(self.prerelease, other.prerelease))
    }
}

impl PartialOrd for ParsedSemVer<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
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
    let a_num = is_ascii_digits(a).then(|| a.parse::<u64>().ok()).flatten();
    let b_num = is_ascii_digits(b).then(|| b.parse::<u64>().ok()).flatten();
    match (a_num, b_num) {
        (Some(an), Some(bn)) => an.cmp(&bn),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.cmp(b),
    }
}

fn is_ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Compares two semantic version strings (`current` vs `latest`).
///
/// Supports optional leading `v`/`V` prefixes, multi-digit version components,
/// SemVer 2.0.0 pre-release precedence, and ignores build metadata (`+...`).
/// Returns `Ordering::Less` when `current < latest`, `Ordering::Equal` when
/// they have equal precedence, and `Ordering::Greater` when `current > latest`.
#[must_use]
pub fn compare_semver(current: &str, latest: &str) -> Ordering {
    ParsedSemVer::parse(current).cmp(&ParsedSemVer::parse(latest))
}

/// Splits release notes into trimmed, non-empty display lines.
///
/// Handles both LF (`\n`) and CRLF (`\r\n`) line endings and drops blank lines.
#[must_use]
pub fn format_changelog_lines(notes: &str) -> Vec<String> {
    notes
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// Returns `true` if `url` is a syntactically valid `https://` URL with a
/// non-empty host, valid optional port, and no whitespace or control characters.
#[must_use]
pub fn is_valid_https_url(url: &str) -> bool {
    if url.len() <= "https://".len() {
        return false;
    }
    if url
        .bytes()
        .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return false;
    }
    let Some(prefix) = url.get(..8) else {
        return false;
    };
    if !prefix.eq_ignore_ascii_case("https://") {
        return false;
    }

    let rest = &url[8..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return false;
    }

    let host_port = match authority.split_once('@') {
        Some((userinfo, host_port)) => {
            if userinfo.is_empty() || host_port.is_empty() {
                return false;
            }
            host_port
        }
        None => authority,
    };

    is_valid_host_port(host_port)
}

fn is_valid_host_port(host_port: &str) -> bool {
    if host_port.starts_with('[') {
        let Some(close_idx) = host_port.find(']') else {
            return false;
        };
        let ipv6 = &host_port[1..close_idx];
        if ipv6.is_empty()
            || !ipv6
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
        {
            return false;
        }
        let remainder = &host_port[close_idx + 1..];
        return remainder.is_empty() || remainder.strip_prefix(':').is_some_and(is_valid_port);
    }

    let (host, port) = match host_port.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (host_port, None),
    };

    if let Some(port_str) = port {
        if !is_valid_port(port_str) {
            return false;
        }
    }

    is_valid_hostname(host)
}

fn is_valid_port(port: &str) -> bool {
    is_ascii_digits(port) && port.parse::<u16>().is_ok_and(|p| p > 0)
}

fn is_valid_hostname(host: &str) -> bool {
    if host.is_empty() || host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return false;
    }

    host.split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_channel_metadata_exposes_fixed_https_manifest_url() {
        let model = HubUpdatesModel::new("0.1.0");
        assert_eq!(model.channel(), default_channel());
        assert_eq!(model.manifest_url(), STABLE_CHANNEL.manifest_url);
        assert!(is_valid_https_url(model.manifest_url()));
        assert_eq!(official_channels().len(), 1);
        assert!(!model.is_update_available());
    }

    #[test]
    fn read_only_model_tracks_update_and_rejects_non_https_download_url() {
        let mut model = HubUpdatesModel::new("v0.1.0");
        model.set_release_metadata(
            "0.2.0",
            "- Added scene tabs\n- Improved gizmos",
            "http://insecure.example.com/cairn.zip",
        );
        assert!(model.is_update_available());
        assert_eq!(model.download_url(), None);
        assert_eq!(
            model.formatted_changelog(),
            vec!["- Added scene tabs", "- Improved gizmos"]
        );

        model.set_release_metadata(
            "0.2.0",
            "Added scene tabs",
            "https://github.com/v3nn7/Cairnengine/releases/download/v0.2.0/cairn.zip",
        );
        assert_eq!(
            model.download_url(),
            Some("https://github.com/v3nn7/Cairnengine/releases/download/v0.2.0/cairn.zip")
        );
    }

    #[test]
    fn semver_compare_handles_v_prefix_and_multi_digit_components() {
        assert_eq!(compare_semver("0.1.0", "0.2.0"), Ordering::Less);
        assert_eq!(compare_semver("v0.1.0", "0.1.0"), Ordering::Equal);
        assert_eq!(compare_semver("V1.2.3", "v1.2.3"), Ordering::Equal);
        assert_eq!(compare_semver("0.9.0", "0.10.0"), Ordering::Less);
        assert_eq!(compare_semver("1.2.9", "v1.2.10"), Ordering::Less);
        assert_eq!(compare_semver("v10.0.0", "v9.99.99"), Ordering::Greater);
        assert_eq!(compare_semver("0.12.34", "0.12.34"), Ordering::Equal);
        assert_eq!(
            compare_semver("1.0.0-alpha.2", "1.0.0-alpha.10"),
            Ordering::Less
        );
        assert_eq!(compare_semver("1.0.0-rc.1", "1.0.0"), Ordering::Less);
        assert_eq!(
            compare_semver("1.0.0+build.1", "1.0.0+build.99"),
            Ordering::Equal
        );
    }

    #[test]
    fn changelog_split_trims_and_skips_blank_lines() {
        assert!(format_changelog_lines("").is_empty());
        assert!(format_changelog_lines("   \n\r\n\t  ").is_empty());

        let notes = "  Added gizmo snapping  \r\n\r\n- Fixed shader hot-reload\n   \n* Improved startup speed  \n";
        assert_eq!(
            format_changelog_lines(notes),
            vec![
                "Added gizmo snapping",
                "- Fixed shader hot-reload",
                "* Improved startup speed",
            ]
        );
    }

    #[test]
    fn https_url_check_accepts_valid_and_rejects_invalid_urls() {
        assert!(is_valid_https_url(
            "https://v3nn7.github.io/Cairnengine/latest.json"
        ));
        assert!(is_valid_https_url("https://example.com"));
        assert!(is_valid_https_url("https://example.com:8443/path?a=1#frag"));
        assert!(is_valid_https_url("https://[::1]:8443/latest.json"));

        assert!(!is_valid_https_url(""));
        assert!(!is_valid_https_url(
            "http://v3nn7.github.io/Cairnengine/latest.json"
        ));
        assert!(!is_valid_https_url("ftp://example.com/latest.json"));
        assert!(!is_valid_https_url("file:///tmp/latest.json"));
        assert!(!is_valid_https_url("https://"));
        assert!(!is_valid_https_url("https:///latest.json"));
        assert!(!is_valid_https_url("https://example.com/with space"));
        assert!(!is_valid_https_url(" https://example.com"));
        assert!(!is_valid_https_url("https://example..com/latest.json"));
        assert!(!is_valid_https_url("https://example.com:0/latest.json"));
        assert!(!is_valid_https_url("https://example.com:99999/latest.json"));
        assert!(!is_valid_https_url("https://example.com:/latest.json"));
    }
}
