//! Structured parser for Markdown changelogs following Keep a Changelog conventions.
//!
//! Extracts an optional title, preamble, and ordered list of releases with their
//! version strings, optional ISO-like dates, yanked flags, and categorized bullet
//! entries (`Added`, `Changed`, `Fixed`, `Removed`, plus standard `Deprecated`
//! and `Security` sections).

use serde::{Deserialize, Serialize};

/// Category for a changelog bullet entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeCategory {
    /// New features or capabilities.
    Added,
    /// Changes to existing functionality.
    Changed,
    /// Bug fixes.
    Fixed,
    /// Removed features or APIs.
    Removed,
    /// Features marked for upcoming removal.
    Deprecated,
    /// Vulnerability fixes or security hardening.
    Security,
}

impl ChangeCategory {
    /// Parses a `### ` subsection heading into a [`ChangeCategory`].
    ///
    /// Matching is case-insensitive and ignores surrounding whitespace and a
    /// trailing colon.
    #[must_use]
    pub fn from_heading(heading: &str) -> Option<Self> {
        let normalized = heading.trim().trim_end_matches(':').trim();
        if normalized.eq_ignore_ascii_case("added") {
            Some(Self::Added)
        } else if normalized.eq_ignore_ascii_case("changed") {
            Some(Self::Changed)
        } else if normalized.eq_ignore_ascii_case("fixed") {
            Some(Self::Fixed)
        } else if normalized.eq_ignore_ascii_case("removed") {
            Some(Self::Removed)
        } else if normalized.eq_ignore_ascii_case("deprecated") {
            Some(Self::Deprecated)
        } else if normalized.eq_ignore_ascii_case("security") {
            Some(Self::Security)
        } else {
            None
        }
    }

    /// Returns the canonical display label for this category.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Added => "Added",
            Self::Changed => "Changed",
            Self::Fixed => "Fixed",
            Self::Removed => "Removed",
            Self::Deprecated => "Deprecated",
            Self::Security => "Security",
        }
    }
}

/// A single release section extracted from a changelog document.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangelogRelease {
    /// Release version string (e.g. `"1.2.3"`, `"0.4.0-alpha.1"`, or `"Unreleased"`).
    pub version: String,
    /// Optional release date string (e.g. `"2026-04-12"`).
    pub date: Option<String>,
    /// Whether the release heading carried a `[YANKED]` marker.
    pub yanked: bool,
    /// Bullet items under `### Added`.
    pub added: Vec<String>,
    /// Bullet items under `### Changed`.
    pub changed: Vec<String>,
    /// Bullet items under `### Fixed`.
    pub fixed: Vec<String>,
    /// Bullet items under `### Removed`.
    pub removed: Vec<String>,
    /// Bullet items under `### Deprecated`.
    pub deprecated: Vec<String>,
    /// Bullet items under `### Security`.
    pub security: Vec<String>,
}

impl ChangelogRelease {
    /// Creates an empty release entry with the given version and optional date.
    #[must_use]
    pub fn new(version: impl Into<String>, date: Option<String>, yanked: bool) -> Self {
        Self {
            version: version.into(),
            date,
            yanked,
            ..Self::default()
        }
    }

    /// Returns `true` if this release represents an `Unreleased` section.
    #[must_use]
    pub fn is_unreleased(&self) -> bool {
        self.version.eq_ignore_ascii_case("unreleased")
    }

    /// Returns the slice of bullet entries for the given category.
    #[must_use]
    pub fn entries(&self, category: ChangeCategory) -> &[String] {
        match category {
            ChangeCategory::Added => &self.added,
            ChangeCategory::Changed => &self.changed,
            ChangeCategory::Fixed => &self.fixed,
            ChangeCategory::Removed => &self.removed,
            ChangeCategory::Deprecated => &self.deprecated,
            ChangeCategory::Security => &self.security,
        }
    }

    /// Appends a bullet entry to the given category.
    pub fn push_entry(&mut self, category: ChangeCategory, entry: String) {
        self.entries_mut(category).push(entry);
    }

    /// Returns the total number of categorized bullet entries in this release.
    #[must_use]
    pub fn total_entries(&self) -> usize {
        self.added.len()
            + self.changed.len()
            + self.fixed.len()
            + self.removed.len()
            + self.deprecated.len()
            + self.security.len()
    }

    /// Returns `true` if the release contains no categorized bullet entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.total_entries() == 0
    }

    fn entries_mut(&mut self, category: ChangeCategory) -> &mut Vec<String> {
        match category {
            ChangeCategory::Added => &mut self.added,
            ChangeCategory::Changed => &mut self.changed,
            ChangeCategory::Fixed => &mut self.fixed,
            ChangeCategory::Removed => &mut self.removed,
            ChangeCategory::Deprecated => &mut self.deprecated,
            ChangeCategory::Security => &mut self.security,
        }
    }
}

/// Parsed representation of a Markdown changelog file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changelog {
    /// Document title from the first `# ` heading, if present.
    pub title: Option<String>,
    /// Introductory text between the title and the first `## ` release heading.
    pub preamble: Option<String>,
    /// Releases in document order (typically newest first).
    pub releases: Vec<ChangelogRelease>,
}

impl Changelog {
    /// Parses a Markdown changelog string into a structured [`Changelog`].
    #[must_use]
    pub fn parse(markdown: &str) -> Self {
        let mut changelog = Self::default();
        let mut preamble_lines: Vec<&str> = Vec::new();
        let mut current_release: Option<ChangelogRelease> = None;
        let mut current_category: Option<ChangeCategory> = None;
        let mut accepting_continuation = false;

        for raw_line in markdown.lines() {
            let trimmed = raw_line.trim();

            if is_link_reference_definition(trimmed) {
                accepting_continuation = false;
                continue;
            }

            if let Some(heading) = strip_atx_heading(raw_line, 2) {
                if let Some(release) = current_release.take() {
                    changelog.releases.push(release);
                }
                current_release = Some(parse_release_heading(heading));
                current_category = None;
                accepting_continuation = false;
                continue;
            }

            if current_release.is_none() {
                if changelog.title.is_none() {
                    if let Some(title) = strip_atx_heading(raw_line, 1) {
                        let title = title.trim();
                        if !title.is_empty() {
                            changelog.title = Some(title.to_owned());
                        }
                        continue;
                    }
                }
                if !trimmed.is_empty() || !preamble_lines.is_empty() {
                    preamble_lines.push(trimmed);
                }
                continue;
            }

            if let Some(heading) = strip_atx_heading(raw_line, 3) {
                current_category = ChangeCategory::from_heading(heading);
                accepting_continuation = false;
                continue;
            }

            if trimmed.is_empty() {
                accepting_continuation = false;
                continue;
            }

            if let (Some(release), Some(category)) = (current_release.as_mut(), current_category) {
                if let Some(item) = strip_bullet(raw_line) {
                    let item = item.trim();
                    if !item.is_empty() {
                        release.push_entry(category, item.to_owned());
                        accepting_continuation = true;
                    }
                } else if accepting_continuation && is_indented_continuation(raw_line) {
                    if let Some(last) = release.entries_mut(category).last_mut() {
                        last.push(' ');
                        last.push_str(trimmed);
                    }
                } else {
                    accepting_continuation = false;
                }
            }
        }

        if let Some(release) = current_release {
            changelog.releases.push(release);
        }

        while preamble_lines.last().is_some_and(|line| line.is_empty()) {
            preamble_lines.pop();
        }
        if !preamble_lines.is_empty() {
            changelog.preamble = Some(preamble_lines.join("\n"));
        }

        changelog
    }

    /// Returns the `Unreleased` section, if present.
    #[must_use]
    pub fn unreleased(&self) -> Option<&ChangelogRelease> {
        self.releases.iter().find(|r| r.is_unreleased())
    }

    /// Returns the newest published (non-`Unreleased`) release, if present.
    #[must_use]
    pub fn latest_release(&self) -> Option<&ChangelogRelease> {
        self.releases.iter().find(|r| !r.is_unreleased())
    }

    /// Finds a release by version string, ignoring an optional leading `v` or `V`.
    #[must_use]
    pub fn find_version(&self, version: &str) -> Option<&ChangelogRelease> {
        let target = normalize_version_key(version);
        self.releases
            .iter()
            .find(|r| normalize_version_key(&r.version).eq_ignore_ascii_case(target))
    }

    /// Returns all releases listed before `version` in document order.
    ///
    /// Useful for displaying release notes newer than an installed version. If
    /// `version` is not found, returns an empty slice.
    #[must_use]
    pub fn releases_since(&self, version: &str) -> &[ChangelogRelease] {
        let target = normalize_version_key(version);
        match self
            .releases
            .iter()
            .position(|r| normalize_version_key(&r.version).eq_ignore_ascii_case(target))
        {
            Some(idx) => &self.releases[..idx],
            None => &[],
        }
    }
}

/// Convenience wrapper around [`Changelog::parse`].
#[must_use]
pub fn parse_changelog(markdown: &str) -> Changelog {
    Changelog::parse(markdown)
}

fn normalize_version_key(version: &str) -> &str {
    let trimmed = version.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
}

/// Strips an exact ATX heading prefix of `level` `#` characters followed by whitespace.
fn strip_atx_heading(line: &str, level: usize) -> Option<&str> {
    let bytes = line.as_bytes();
    if bytes.len() <= level {
        return None;
    }
    if !bytes[..level].iter().all(|&b| b == b'#') {
        return None;
    }
    let rest = &line[level..];
    if !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let trimmed = rest.trim().trim_end_matches('#').trim();
    Some(trimmed)
}

/// Parses a `## ` release heading such as `[1.2.3] - 2026-04-12 [YANKED]` or `1.0.0 (2025-01-01)`.
fn parse_release_heading(heading: &str) -> ChangelogRelease {
    let mut text = heading.trim();
    let mut yanked = false;

    if let Some(stripped) = strip_yanked_tag(text) {
        text = stripped.trim();
        yanked = true;
    }

    if let Some(inner) = text.strip_prefix('[') {
        if let Some((version, rest)) = inner.split_once(']') {
            let date = parse_date_suffix(rest);
            return ChangelogRelease::new(version.trim(), date, yanked);
        }
    }

    if let Some((version, rest)) = text.split_once('(') {
        if let Some(date_inner) = rest.strip_suffix(')') {
            let date = non_empty_owned(date_inner);
            return ChangelogRelease::new(version.trim(), date, yanked);
        }
    }

    for sep in [" - ", " — ", " – "] {
        if let Some((version, rest)) = text.split_once(sep) {
            return ChangelogRelease::new(version.trim(), non_empty_owned(rest), yanked);
        }
    }

    ChangelogRelease::new(text, None, yanked)
}

fn strip_yanked_tag(text: &str) -> Option<&str> {
    let trimmed = text.trim_end();
    let split_idx = trimmed.len().checked_sub(8)?;
    let suffix = trimmed.get(split_idx..)?;
    if suffix.eq_ignore_ascii_case("[yanked]") {
        Some(&trimmed[..split_idx])
    } else {
        None
    }
}

fn parse_date_suffix(rest: &str) -> Option<String> {
    let trimmed = rest.trim();
    if trimmed.is_empty() {
        return None;
    }
    let stripped = trimmed
        .strip_prefix('-')
        .or_else(|| trimmed.strip_prefix('—'))
        .or_else(|| trimmed.strip_prefix('–'))
        .map(str::trim);

    if let Some(date) = stripped {
        return non_empty_owned(date);
    }

    if let Some(inner) = trimmed.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        return non_empty_owned(inner);
    }

    non_empty_owned(trimmed)
}

fn non_empty_owned(s: &str) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

/// Strips a top-level Markdown bullet marker (`- `, `* `, or `+ `).
fn strip_bullet(line: &str) -> Option<&str> {
    line.strip_prefix("- ")
        .or_else(|| line.strip_prefix("* "))
        .or_else(|| line.strip_prefix("+ "))
}

fn is_indented_continuation(line: &str) -> bool {
    line.starts_with(' ') || line.starts_with('\t')
}

/// Returns `true` for Markdown link reference definitions like `[1.0.0]: https://...`.
fn is_link_reference_definition(trimmed: &str) -> bool {
    let Some(rest) = trimmed.strip_prefix('[') else {
        return false;
    };
    let Some((_, after_bracket)) = rest.split_once("]:") else {
        return false;
    };
    let target = after_bracket.trim();
    target.starts_with("http://") || target.starts_with("https://") || target.starts_with('<')
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
# Changelog

All notable changes to Cairnengine will be documented in this file.
The format is based on Keep a Changelog.

## [Unreleased]

### Added
- GPU-driven occlusion culling prototype

## [0.3.0] - 2026-04-10

### Added
- Scene bookmark manager
  with quick-jump shortcuts
* Viewport camera presets

### Changed
- Upgraded asset pipeline cache key format

### Fixed
- Shadow cascade seam artifacts near far plane

### Removed
- Legacy immediate-mode debug drawer

### Deprecated
- Old TOML manifest v1 field names

### Security
- Validate zip extraction paths against traversal

## [0.2.0] - 2026-03-01 [YANKED]

### Fixed
- Crash on empty project directory

[Unreleased]: https://example.com/compare/v0.3.0...HEAD
[0.3.0]: https://example.com/compare/v0.2.0...v0.3.0
[0.2.0]: https://example.com/releases/tag/v0.2.0
";

    #[test]
    fn parses_title_preamble_and_releases() {
        let log = parse_changelog(SAMPLE);
        assert_eq!(log.title.as_deref(), Some("Changelog"));
        assert_eq!(
            log.preamble.as_deref(),
            Some(
                "All notable changes to Cairnengine will be documented in this file.\nThe format is based on Keep a Changelog."
            )
        );
        assert_eq!(log.releases.len(), 3);
    }

    #[test]
    fn parses_unreleased_and_latest_release() {
        let log = Changelog::parse(SAMPLE);
        let unreleased = log.unreleased().expect("unreleased section should exist");
        assert!(unreleased.is_unreleased());
        assert_eq!(unreleased.date, None);
        assert_eq!(
            unreleased.added,
            vec!["GPU-driven occlusion culling prototype"]
        );

        let latest = log.latest_release().expect("latest release should exist");
        assert_eq!(latest.version, "0.3.0");
        assert_eq!(latest.date.as_deref(), Some("2026-04-10"));
        assert!(!latest.yanked);
    }

    #[test]
    fn parses_all_categories_and_continuations() {
        let log = Changelog::parse(SAMPLE);
        let r = log.find_version("v0.3.0").expect("should match leading v");
        assert_eq!(
            r.added,
            vec![
                "Scene bookmark manager with quick-jump shortcuts",
                "Viewport camera presets"
            ]
        );
        assert_eq!(r.changed, vec!["Upgraded asset pipeline cache key format"]);
        assert_eq!(
            r.fixed,
            vec!["Shadow cascade seam artifacts near far plane"]
        );
        assert_eq!(r.removed, vec!["Legacy immediate-mode debug drawer"]);
        assert_eq!(r.deprecated, vec!["Old TOML manifest v1 field names"]);
        assert_eq!(
            r.security,
            vec!["Validate zip extraction paths against traversal"]
        );
        assert_eq!(r.total_entries(), 7);
        assert_eq!(r.entries(ChangeCategory::Fixed).len(), 1);
    }

    #[test]
    fn parses_yanked_marker() {
        let log = Changelog::parse(SAMPLE);
        let r = log.find_version("0.2.0").expect("0.2.0 should exist");
        assert!(r.yanked);
        assert_eq!(r.date.as_deref(), Some("2026-03-01"));
        assert_eq!(r.fixed, vec!["Crash on empty project directory"]);
    }

    #[test]
    fn supports_alternative_heading_formats() {
        let md = "\
## v1.4.0 — 2026-02-14
### added:
+ Feature A

## 1.3.0 (2026-01-20)
### FIXED
- Bug B

## 1.2.0
### Notes
- Ignored unknown section bullet

### Removed
- Old C
";
        let log = Changelog::parse(md);
        assert_eq!(log.releases.len(), 3);

        assert_eq!(log.releases[0].version, "v1.4.0");
        assert_eq!(log.releases[0].date.as_deref(), Some("2026-02-14"));
        assert_eq!(log.releases[0].added, vec!["Feature A"]);

        assert_eq!(log.releases[1].version, "1.3.0");
        assert_eq!(log.releases[1].date.as_deref(), Some("2026-01-20"));
        assert_eq!(log.releases[1].fixed, vec!["Bug B"]);

        assert_eq!(log.releases[2].version, "1.2.0");
        assert_eq!(log.releases[2].date, None);
        assert_eq!(log.releases[2].removed, vec!["Old C"]);
        assert_eq!(log.releases[2].total_entries(), 1);
    }

    #[test]
    fn releases_since_returns_newer_entries() {
        let log = Changelog::parse(SAMPLE);
        let since = log.releases_since("0.2.0");
        assert_eq!(since.len(), 2);
        assert_eq!(since[0].version, "Unreleased");
        assert_eq!(since[1].version, "0.3.0");
        assert!(log.releases_since("9.9.9").is_empty());
    }

    #[test]
    fn handles_empty_and_crlf_inputs() {
        assert_eq!(Changelog::parse(""), Changelog::default());
        assert_eq!(Changelog::parse("   \n\n  "), Changelog::default());

        let crlf = "## [0.1.0] - 2025-12-01\r\n\r\n### Added\r\n- Initial commit\r\n";
        let log = Changelog::parse(crlf);
        assert_eq!(log.releases.len(), 1);
        assert_eq!(log.releases[0].version, "0.1.0");
        assert_eq!(log.releases[0].date.as_deref(), Some("2025-12-01"));
        assert_eq!(log.releases[0].added, vec!["Initial commit"]);
    }

    #[test]
    fn serde_round_trip_preserves_changelog() {
        let log = Changelog::parse(SAMPLE);
        let json = serde_json::to_string(&log).expect("serialize changelog");
        let back: Changelog = serde_json::from_str(&json).expect("deserialize changelog");
        assert_eq!(back, log);
    }
}
