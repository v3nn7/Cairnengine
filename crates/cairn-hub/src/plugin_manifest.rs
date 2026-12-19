//! Hub and Editor plugin manifest parser, validator, and SemVer range checker.
//!
//! This module provides:
//! - [`SemVer`]: strict Semantic Versioning 2.0.0 parsing, formatting, and ordering.
//! - [`VersionReq`]: Cargo-style version requirement ranges (`^`, `~`, `=`, `!=`,
//!   `<`, `<=`, `>`, `>=`, wildcards `*`, and comma-separated AND clauses).
//! - [`PluginManifest`]: serde-backed descriptor for Cairn Hub/Editor plugins.
//! - [`validate_manifest`] / [`parse_and_validate_json`]: structural and security
//!   validation returning typed errors and warnings.
//! - [`check_compatibility`]: checks a manifest against a [`HostEnvironment`]
//!   (engine version, host API version, platform, capabilities, and dependencies).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Highest plugin manifest schema version supported by this parser.
pub const SUPPORTED_SCHEMA_VERSION: u32 = 1;

/// Maximum allowed length for a plugin identifier.
const MAX_ID_LEN: usize = 128;

/// Minimum allowed length for a plugin identifier.
const MIN_ID_LEN: usize = 3;

/// Maximum allowed length for a plugin display name.
const MAX_NAME_LEN: usize = 128;

/// Maximum allowed length for a plugin description.
const MAX_DESCRIPTION_LEN: usize = 2048;

/// Soft limit on the number of tags before emitting a validation warning.
const MAX_RECOMMENDED_TAGS: usize = 16;

// ---------------------------------------------------------------------------
// Errors and validation diagnostics
// ---------------------------------------------------------------------------

/// Error returned when parsing a [`SemVer`] string fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVerError {
    /// Human-readable description of the parse failure.
    pub message: String,
}

impl SemVerError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for SemVerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid semantic version: {}", self.message)
    }
}

impl Error for SemVerError {}

/// Error returned when parsing a [`VersionReq`] string fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionReqError {
    /// Human-readable description of the parse failure.
    pub message: String,
}

impl VersionReqError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for VersionReqError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid version requirement: {}", self.message)
    }
}

impl Error for VersionReqError {}

/// Severity level for a [`ValidationIssue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueSeverity {
    /// Non-blocking recommendation or quality issue.
    Warning,
    /// Blocking issue that prevents the plugin from being loaded.
    Error,
}

impl fmt::Display for IssueSeverity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Warning => f.write_str("warning"),
            Self::Error => f.write_str("error"),
        }
    }
}

/// A single diagnostic produced while validating a [`PluginManifest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationIssue {
    /// Dotted field path within the manifest (e.g. `"entry_point"` or `"dependencies[0].id"`).
    pub field: String,
    /// Human-readable explanation of the issue.
    pub message: String,
    /// Whether the issue is a blocking error or a warning.
    pub severity: IssueSeverity,
}

impl ValidationIssue {
    fn error(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            message: message.into(),
            severity: IssueSeverity::Error,
        }
    }

    fn warning(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            message: message.into(),
            severity: IssueSeverity::Warning,
        }
    }
}

impl fmt::Display for ValidationIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}: {}", self.severity, self.field, self.message)
    }
}

/// Error returned by [`parse_and_validate_json`].
#[derive(Debug)]
pub enum ManifestError {
    /// JSON decoding failed.
    Json(serde_json::Error),
    /// Manifest decoded successfully but failed validation with one or more errors.
    Validation(Vec<ValidationIssue>),
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(err) => write!(f, "failed to parse plugin manifest JSON: {err}"),
            Self::Validation(issues) => {
                writeln!(f, "plugin manifest validation failed:")?;
                for issue in issues {
                    writeln!(f, "  - {issue}")?;
                }
                Ok(())
            }
        }
    }
}

impl Error for ManifestError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Json(err) => Some(err),
            Self::Validation(_) => None,
        }
    }
}

impl From<serde_json::Error> for ManifestError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err)
    }
}

// ---------------------------------------------------------------------------
// Semantic Versioning 2.0.0
// ---------------------------------------------------------------------------

/// A single dot-separated identifier in a SemVer prerelease label.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PrereleaseId {
    /// Strictly numeric identifier without leading zeros (unless `"0"`).
    Numeric(u64),
    /// Alphanumeric identifier containing at least one non-digit ASCII character.
    AlphaNumeric(String),
}

impl Ord for PrereleaseId {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            // SemVer 2.0.0 §11.4.3: numeric identifiers always have lower precedence.
            (Self::Numeric(_), Self::AlphaNumeric(_)) => Ordering::Less,
            (Self::AlphaNumeric(_), Self::Numeric(_)) => Ordering::Greater,
            (Self::AlphaNumeric(a), Self::AlphaNumeric(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PrereleaseId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for PrereleaseId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Numeric(n) => write!(f, "{n}"),
            Self::AlphaNumeric(s) => f.write_str(s),
        }
    }
}

/// A Semantic Versioning 2.0.0 version (`major.minor.patch[-pre][+build]`).
///
/// Per SemVer 2.0.0 §10–§11, build metadata is preserved for display and
/// [`Self::exact_eq`], while [`PartialEq`], [`Eq`], [`Hash`], [`PartialOrd`],
/// and [`Ord`] ignore build metadata.
#[derive(Debug, Clone)]
pub struct SemVer {
    /// Major version component.
    pub major: u64,
    /// Minor version component.
    pub minor: u64,
    /// Patch version component.
    pub patch: u64,
    /// Optional dot-separated prerelease identifiers.
    pub pre: Vec<PrereleaseId>,
    /// Optional dot-separated build metadata identifiers.
    pub build: Vec<String>,
}

impl SemVer {
    /// Creates a release version with empty prerelease and build metadata.
    pub const fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self {
            major,
            minor,
            patch,
            pre: Vec::new(),
            build: Vec::new(),
        }
    }

    /// Parses a strict SemVer 2.0.0 string.
    pub fn parse(input: &str) -> Result<Self, SemVerError> {
        input.parse()
    }

    /// Returns `true` if this version has prerelease identifiers.
    pub fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }

    /// Compares two versions including their build metadata.
    pub fn exact_eq(&self, other: &Self) -> bool {
        self.major == other.major
            && self.minor == other.minor
            && self.patch == other.patch
            && self.pre == other.pre
            && self.build == other.build
    }

    fn cmp_precedence(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then_with(|| self.minor.cmp(&other.minor))
            .then_with(|| self.patch.cmp(&other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                // SemVer 2.0.0 §11.3: a pre-release version has lower precedence than a normal version.
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => {
                    for (a, b) in self.pre.iter().zip(other.pre.iter()) {
                        let ord = a.cmp(b);
                        if ord != Ordering::Equal {
                            return ord;
                        }
                    }
                    self.pre.len().cmp(&other.pre.len())
                }
            })
    }
}

impl PartialEq for SemVer {
    fn eq(&self, other: &Self) -> bool {
        self.major == other.major
            && self.minor == other.minor
            && self.patch == other.patch
            && self.pre == other.pre
    }
}

impl Eq for SemVer {}

impl Hash for SemVer {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.major.hash(state);
        self.minor.hash(state);
        self.patch.hash(state);
        self.pre.hash(state);
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        self.cmp_precedence(other)
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            f.write_str("-")?;
            for (i, id) in self.pre.iter().enumerate() {
                if i > 0 {
                    f.write_str(".")?;
                }
                write!(f, "{id}")?;
            }
        }
        if !self.build.is_empty() {
            f.write_str("+")?;
            for (i, id) in self.build.iter().enumerate() {
                if i > 0 {
                    f.write_str(".")?;
                }
                f.write_str(id)?;
            }
        }
        Ok(())
    }
}

impl FromStr for SemVer {
    type Err = SemVerError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        if input.is_empty() {
            return Err(SemVerError::new("version string is empty"));
        }

        let (without_build, build) = match input.split_once('+') {
            Some((rest, build_str)) => (rest, parse_build_metadata(build_str)?),
            None => (input, Vec::new()),
        };

        let (core, pre) = match without_build.split_once('-') {
            Some((core_str, pre_str)) => (core_str, parse_prerelease(pre_str)?),
            None => (without_build, Vec::new()),
        };

        let mut parts = core.split('.');
        let major_s = parts
            .next()
            .ok_or_else(|| SemVerError::new("missing major version"))?;
        let minor_s = parts
            .next()
            .ok_or_else(|| SemVerError::new("missing minor version"))?;
        let patch_s = parts
            .next()
            .ok_or_else(|| SemVerError::new("missing patch version"))?;

        if parts.next().is_some() {
            return Err(SemVerError::new(
                "version must have exactly three numeric components",
            ));
        }

        let major = parse_numeric_component(major_s, "major")?;
        let minor = parse_numeric_component(minor_s, "minor")?;
        let patch = parse_numeric_component(patch_s, "patch")?;

        Ok(Self {
            major,
            minor,
            patch,
            pre,
            build,
        })
    }
}

impl Serialize for SemVer {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for SemVer {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        SemVer::parse(&s).map_err(serde::de::Error::custom)
    }
}

fn parse_numeric_component(s: &str, label: &str) -> Result<u64, SemVerError> {
    if s.is_empty() {
        return Err(SemVerError::new(format!("{label} component is empty")));
    }
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(SemVerError::new(format!(
            "{label} component '{s}' contains non-digit characters"
        )));
    }
    if s.len() > 1 && s.starts_with('0') {
        return Err(SemVerError::new(format!(
            "{label} component '{s}' must not have leading zeros"
        )));
    }
    s.parse::<u64>()
        .map_err(|_| SemVerError::new(format!("{label} component '{s}' overflows u64")))
}

fn is_valid_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-'
}

fn parse_prerelease(s: &str) -> Result<Vec<PrereleaseId>, SemVerError> {
    if s.is_empty() {
        return Err(SemVerError::new("prerelease label is empty"));
    }
    let mut ids = Vec::new();
    for part in s.split('.') {
        if part.is_empty() {
            return Err(SemVerError::new("prerelease identifier is empty"));
        }
        if !part.bytes().all(is_valid_ident_char) {
            return Err(SemVerError::new(format!(
                "prerelease identifier '{part}' contains invalid characters"
            )));
        }
        if part.bytes().all(|b| b.is_ascii_digit()) {
            if part.len() > 1 && part.starts_with('0') {
                return Err(SemVerError::new(format!(
                    "numeric prerelease identifier '{part}' must not have leading zeros"
                )));
            }
            let num = part.parse::<u64>().map_err(|_| {
                SemVerError::new(format!("numeric prerelease identifier '{part}' overflows u64"))
            })?;
            ids.push(PrereleaseId::Numeric(num));
        } else {
            ids.push(PrereleaseId::AlphaNumeric(part.to_owned()));
        }
    }
    Ok(ids)
}

fn parse_build_metadata(s: &str) -> Result<Vec<String>, SemVerError> {
    if s.is_empty() {
        return Err(SemVerError::new("build metadata is empty"));
    }
    let mut ids = Vec::new();
    for part in s.split('.') {
        if part.is_empty() {
            return Err(SemVerError::new("build metadata identifier is empty"));
        }
        if !part.bytes().all(is_valid_ident_char) {
            return Err(SemVerError::new(format!(
                "build metadata identifier '{part}' contains invalid characters"
            )));
        }
        ids.push(part.to_owned());
    }
    Ok(ids)
}

// ---------------------------------------------------------------------------
// Version Requirements (SemVer ranges)
// ---------------------------------------------------------------------------

/// Comparison operator used in a [`Comparator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompOp {
    /// Exact match (`=` or `==`).
    Exact,
    /// Inequality (`!=`).
    NotEqual,
    /// Strictly greater than (`>`).
    Greater,
    /// Greater than or equal (`>=`).
    GreaterEq,
    /// Strictly less than (`<`).
    Less,
    /// Less than or equal (`<=`).
    LessEq,
    /// Tilde requirement (`~`), allows patch-level changes when minor is specified.
    Tilde,
    /// Caret requirement (`^`, default when no operator is given).
    Caret,
    /// Wildcard requirement (`*`, `1.*`, `1.2.*`).
    Wildcard,
}

impl fmt::Display for CompOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exact => f.write_str("="),
            Self::NotEqual => f.write_str("!="),
            Self::Greater => f.write_str(">"),
            Self::GreaterEq => f.write_str(">="),
            Self::Less => f.write_str("<"),
            Self::LessEq => f.write_str("<="),
            Self::Tilde => f.write_str("~"),
            Self::Caret => f.write_str("^"),
            Self::Wildcard => Ok(()),
        }
    }
}

/// A single version requirement comparator inside a [`VersionReq`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Comparator {
    /// Comparison operator.
    pub op: CompOp,
    /// Major version number (`None` only for unrestricted `*`).
    pub major: Option<u64>,
    /// Optional minor version number.
    pub minor: Option<u64>,
    /// Optional patch version number.
    pub patch: Option<u64>,
    /// Optional prerelease identifiers.
    pub pre: Vec<PrereleaseId>,
}

impl Comparator {
    /// Returns `true` if `ver` satisfies this comparator on its own.
    pub fn matches(&self, ver: &SemVer) -> bool {
        match self.op {
            CompOp::Wildcard => self.matches_wildcard(ver),
            CompOp::Exact => self.matches_exact(ver),
            CompOp::NotEqual => !self.matches_exact(ver),
            CompOp::Greater => self.matches_greater(ver),
            CompOp::GreaterEq => self.matches_greater_eq(ver),
            CompOp::Less => self.matches_less(ver),
            CompOp::LessEq => self.matches_less_eq(ver),
            CompOp::Tilde => self.matches_tilde(ver),
            CompOp::Caret => self.matches_caret(ver),
        }
    }

    fn matches_wildcard(&self, ver: &SemVer) -> bool {
        match (self.major, self.minor, self.patch) {
            (None, _, _) => true,
            (Some(maj), None, _) => ver.major == maj,
            (Some(maj), Some(min), None) => ver.major == maj && ver.minor == min,
            (Some(maj), Some(min), Some(pat)) => {
                ver.major == maj && ver.minor == min && ver.patch == pat
            }
        }
    }

    fn matches_exact(&self, ver: &SemVer) -> bool {
        let Some(maj) = self.major else {
            return true;
        };
        if ver.major != maj {
            return false;
        }
        if let Some(min) = self.minor
            && ver.minor != min
        {
            return false;
        }
        if let Some(pat) = self.patch
            && ver.patch != pat
        {
            return false;
        }
        ver.pre == self.pre
    }

    fn matches_greater(&self, ver: &SemVer) -> bool {
        let Some(maj) = self.major else {
            return false;
        };
        match (self.minor, self.patch) {
            (None, _) => ver.major > maj,
            (Some(min), None) => (ver.major, ver.minor) > (maj, min),
            (Some(min), Some(pat)) => {
                let bound = SemVer {
                    major: maj,
                    minor: min,
                    patch: pat,
                    pre: self.pre.clone(),
                    build: Vec::new(),
                };
                ver.cmp_precedence(&bound) == Ordering::Greater
            }
        }
    }

    fn matches_greater_eq(&self, ver: &SemVer) -> bool {
        let Some(maj) = self.major else {
            return true;
        };
        let bound = SemVer {
            major: maj,
            minor: self.minor.unwrap_or(0),
            patch: self.patch.unwrap_or(0),
            pre: self.pre.clone(),
            build: Vec::new(),
        };
        ver.cmp_precedence(&bound) != Ordering::Less
    }

    fn matches_less(&self, ver: &SemVer) -> bool {
        let Some(maj) = self.major else {
            return false;
        };
        let bound = SemVer {
            major: maj,
            minor: self.minor.unwrap_or(0),
            patch: self.patch.unwrap_or(0),
            pre: self.pre.clone(),
            build: Vec::new(),
        };
        ver.cmp_precedence(&bound) == Ordering::Less
    }

    fn matches_less_eq(&self, ver: &SemVer) -> bool {
        let Some(maj) = self.major else {
            return true;
        };
        match (self.minor, self.patch) {
            (None, _) => ver.major <= maj,
            (Some(min), None) => (ver.major, ver.minor) <= (maj, min),
            (Some(min), Some(pat)) => {
                let bound = SemVer {
                    major: maj,
                    minor: min,
                    patch: pat,
                    pre: self.pre.clone(),
                    build: Vec::new(),
                };
                ver.cmp_precedence(&bound) != Ordering::Greater
            }
        }
    }

    fn matches_tilde(&self, ver: &SemVer) -> bool {
        let Some(maj) = self.major else {
            return true;
        };
        let lower = SemVer {
            major: maj,
            minor: self.minor.unwrap_or(0),
            patch: self.patch.unwrap_or(0),
            pre: self.pre.clone(),
            build: Vec::new(),
        };
        if ver.cmp_precedence(&lower) == Ordering::Less {
            return false;
        }
        match self.minor {
            None => ver.major == maj,
            Some(min) => ver.major == maj && ver.minor == min,
        }
    }

    fn matches_caret(&self, ver: &SemVer) -> bool {
        let Some(maj) = self.major else {
            return true;
        };
        let lower = SemVer {
            major: maj,
            minor: self.minor.unwrap_or(0),
            patch: self.patch.unwrap_or(0),
            pre: self.pre.clone(),
            build: Vec::new(),
        };
        if ver.cmp_precedence(&lower) == Ordering::Less {
            return false;
        }
        if maj > 0 {
            ver.major == maj
        } else if let Some(min) = self.minor {
            if min > 0 {
                ver.major == 0 && ver.minor == min
            } else if let Some(pat) = self.patch {
                ver.major == 0 && ver.minor == 0 && ver.patch == pat
            } else {
                ver.major == 0 && ver.minor == 0
            }
        } else {
            ver.major == 0
        }
    }

    /// Cargo/SemVer prerelease opt-in check: a prerelease version only matches
    /// if a comparator targets the exact same `major.minor.patch` with a prerelease tag.
    fn allows_prerelease(&self, ver: &SemVer) -> bool {
        !self.pre.is_empty()
            && self.major == Some(ver.major)
            && self.minor.unwrap_or(0) == ver.minor
            && self.patch.unwrap_or(0) == ver.patch
    }
}

impl fmt::Display for Comparator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.op {
            CompOp::Wildcard => match (self.major, self.minor, self.patch) {
                (None, _, _) => f.write_str("*"),
                (Some(maj), None, _) => write!(f, "{maj}.*"),
                (Some(maj), Some(min), None) => write!(f, "{maj}.{min}.*"),
                (Some(maj), Some(min), Some(pat)) => write!(f, "{maj}.{min}.{pat}"),
            },
            op => {
                write!(f, "{op}")?;
                if let Some(maj) = self.major {
                    write!(f, "{maj}")?;
                    if let Some(min) = self.minor {
                        write!(f, ".{min}")?;
                        if let Some(pat) = self.patch {
                            write!(f, ".{pat}")?;
                        }
                    }
                }
                if !self.pre.is_empty() {
                    f.write_str("-")?;
                    for (i, id) in self.pre.iter().enumerate() {
                        if i > 0 {
                            f.write_str(".")?;
                        }
                        write!(f, "{id}")?;
                    }
                }
                Ok(())
            }
        }
    }
}

/// A conjunction (logical AND) of SemVer [`Comparator`]s.
///
/// Follows Cargo SemVer range semantics:
/// - Empty operator defaults to caret (`^`).
/// - Multiple comparators are separated by commas (e.g. `">=1.2.0, <2.0.0"`).
/// - Prerelease versions only match if at least one comparator explicitly
///   specifies a prerelease tag for the same `major.minor.patch`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VersionReq {
    /// Comparators that must all be satisfied.
    pub comparators: Vec<Comparator>,
}

impl VersionReq {
    /// A requirement matching any non-prerelease version (`*`).
    pub fn any() -> Self {
        Self {
            comparators: vec![Comparator {
                op: CompOp::Wildcard,
                major: None,
                minor: None,
                patch: None,
                pre: Vec::new(),
            }],
        }
    }

    /// Parses a version requirement string.
    pub fn parse(input: &str) -> Result<Self, VersionReqError> {
        input.parse()
    }

    /// Returns `true` if `ver` satisfies this version requirement.
    pub fn matches(&self, ver: &SemVer) -> bool {
        if self.comparators.is_empty() {
            return false;
        }
        if !self.comparators.iter().all(|c| c.matches(ver)) {
            return false;
        }
        if ver.is_prerelease() {
            return self.comparators.iter().any(|c| c.allows_prerelease(ver));
        }
        true
    }
}

impl fmt::Display for VersionReq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, comp) in self.comparators.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{comp}")?;
        }
        Ok(())
    }
}

impl FromStr for VersionReq {
    type Err = VersionReqError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(VersionReqError::new("version requirement is empty"));
        }

        let mut comparators = Vec::new();
        for clause in trimmed.split(',') {
            let c = clause.trim();
            if c.is_empty() {
                return Err(VersionReqError::new("empty comparator clause"));
            }
            comparators.push(parse_comparator(c)?);
        }

        Ok(Self { comparators })
    }
}

impl Serialize for VersionReq {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for VersionReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        VersionReq::parse(&s).map_err(serde::de::Error::custom)
    }
}

fn is_wildcard_token(s: &str) -> bool {
    matches!(s, "*" | "x" | "X")
}

fn parse_comparator(raw: &str) -> Result<Comparator, VersionReqError> {
    let (op, rest) = if let Some(r) = raw.strip_prefix(">=") {
        (Some(CompOp::GreaterEq), r)
    } else if let Some(r) = raw.strip_prefix("<=") {
        (Some(CompOp::LessEq), r)
    } else if let Some(r) = raw.strip_prefix("!=") {
        (Some(CompOp::NotEqual), r)
    } else if let Some(r) = raw.strip_prefix("==") {
        (Some(CompOp::Exact), r)
    } else if let Some(r) = raw.strip_prefix('>') {
        (Some(CompOp::Greater), r)
    } else if let Some(r) = raw.strip_prefix('<') {
        (Some(CompOp::Less), r)
    } else if let Some(r) = raw.strip_prefix('=') {
        (Some(CompOp::Exact), r)
    } else if let Some(r) = raw.strip_prefix('~') {
        (Some(CompOp::Tilde), r)
    } else if let Some(r) = raw.strip_prefix('^') {
        (Some(CompOp::Caret), r)
    } else {
        (None, raw)
    };

    let rest = rest.trim();
    if rest.is_empty() {
        return Err(VersionReqError::new(format!(
            "missing version in comparator '{raw}'"
        )));
    }

    // Strip optional build metadata in comparator strings (SemVer ignores it for matching).
    let without_build = match rest.split_once('+') {
        Some((r, build_s)) => {
            parse_build_metadata(build_s).map_err(|e| VersionReqError::new(e.message))?;
            r
        }
        None => rest,
    };

    let (core, pre) = match without_build.split_once('-') {
        Some((c, pre_s)) => (
            c,
            parse_prerelease(pre_s).map_err(|e| VersionReqError::new(e.message))?,
        ),
        None => (without_build, Vec::new()),
    };

    let parts: Vec<&str> = core.split('.').collect();
    if parts.is_empty() || parts.len() > 3 {
        return Err(VersionReqError::new(format!(
            "comparator '{raw}' must have 1 to 3 version components"
        )));
    }

    if is_wildcard_token(parts[0]) {
        if op.is_some() {
            return Err(VersionReqError::new(format!(
                "wildcard cannot be combined with operator in '{raw}'"
            )));
        }
        if !pre.is_empty() {
            return Err(VersionReqError::new(format!(
                "wildcard cannot have prerelease metadata in '{raw}'"
            )));
        }
        if parts.len() > 1 && !parts[1..].iter().all(|p| is_wildcard_token(p)) {
            return Err(VersionReqError::new(format!(
                "invalid wildcard pattern in '{raw}'"
            )));
        }
        return Ok(Comparator {
            op: CompOp::Wildcard,
            major: None,
            minor: None,
            patch: None,
            pre: Vec::new(),
        });
    }

    let major = parse_numeric_component(parts[0], "major")
        .map_err(|e| VersionReqError::new(e.message))?;

    let mut has_wildcard = false;
    let minor = match parts.get(1) {
        None => None,
        Some(p) if is_wildcard_token(p) => {
            has_wildcard = true;
            None
        }
        Some(p) => Some(
            parse_numeric_component(p, "minor").map_err(|e| VersionReqError::new(e.message))?,
        ),
    };

    let patch = match parts.get(2) {
        None => None,
        Some(p) if is_wildcard_token(p) => {
            has_wildcard = true;
            None
        }
        Some(_) if has_wildcard => {
            return Err(VersionReqError::new(format!(
                "numeric patch cannot follow wildcard minor in '{raw}'"
            )));
        }
        Some(p) => Some(
            parse_numeric_component(p, "patch").map_err(|e| VersionReqError::new(e.message))?,
        ),
    };

    if has_wildcard {
        if op.is_some() {
            return Err(VersionReqError::new(format!(
                "wildcard cannot be combined with operator in '{raw}'"
            )));
        }
        if !pre.is_empty() {
            return Err(VersionReqError::new(format!(
                "wildcard cannot have prerelease metadata in '{raw}'"
            )));
        }
        return Ok(Comparator {
            op: CompOp::Wildcard,
            major: Some(major),
            minor,
            patch: None,
            pre: Vec::new(),
        });
    }

    let effective_op = op.unwrap_or(CompOp::Caret);
    Ok(Comparator {
        op: effective_op,
        major: Some(major),
        minor,
        patch,
        pre,
    })
}

// ---------------------------------------------------------------------------
// Plugin Manifest Types
// ---------------------------------------------------------------------------

/// Where a plugin is intended to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginKind {
    /// Extends the Cairn Editor UI or workflows.
    Editor,
    /// Extends the Cairn Hub project launcher/manager.
    Hub,
    /// Runs inside the game engine runtime.
    Runtime,
    /// Targets both Hub and Editor environments.
    Hybrid,
}

/// Supported target platforms declared by a plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetPlatform {
    /// Microsoft Windows.
    Windows,
    /// Linux desktop/server.
    Linux,
    /// Apple macOS.
    MacOs,
    /// WebAssembly target.
    Wasm,
}

/// Permission/capability requested by a plugin.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PluginCapability {
    /// Read files within project or allowed directories.
    FilesystemRead,
    /// Write or delete files within project or allowed directories.
    FilesystemWrite,
    /// Perform outbound or inbound network requests.
    Network,
    /// Spawn external OS processes.
    Subprocess,
    /// Dispatch GPU compute shaders.
    GpuCompute,
    /// Read or mutate the active scene graph.
    SceneGraph,
    /// Hook into asset import/export pipelines.
    AssetPipeline,
    /// Register panels, menus, or gizmos in the Editor.
    EditorUi,
    /// Register templates, tools, or feeds in the Hub.
    HubIntegration,
    /// Custom extension capability identifier.
    Custom(String),
}

impl PluginCapability {
    /// Returns the canonical snake_case string representation.
    pub fn as_str(&self) -> &str {
        match self {
            Self::FilesystemRead => "filesystem_read",
            Self::FilesystemWrite => "filesystem_write",
            Self::Network => "network",
            Self::Subprocess => "subprocess",
            Self::GpuCompute => "gpu_compute",
            Self::SceneGraph => "scene_graph",
            Self::AssetPipeline => "asset_pipeline",
            Self::EditorUi => "editor_ui",
            Self::HubIntegration => "hub_integration",
            Self::Custom(s) => s.as_str(),
        }
    }
}

impl fmt::Display for PluginCapability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PluginCapability {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let cap = match s {
            "filesystem_read" => Self::FilesystemRead,
            "filesystem_write" => Self::FilesystemWrite,
            "network" => Self::Network,
            "subprocess" => Self::Subprocess,
            "gpu_compute" => Self::GpuCompute,
            "scene_graph" => Self::SceneGraph,
            "asset_pipeline" => Self::AssetPipeline,
            "editor_ui" => Self::EditorUi,
            "hub_integration" => Self::HubIntegration,
            other => Self::Custom(other.to_owned()),
        };
        Ok(cap)
    }
}

impl Serialize for PluginCapability {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for PluginCapability {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(PluginCapability::from_str(&s).unwrap_or_else(|e| match e {}))
    }
}

/// Dependency on another plugin identified by ID and version range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginDependency {
    /// Target plugin identifier.
    pub id: String,
    /// Required SemVer range.
    pub version: VersionReq,
    /// Whether the plugin can still load if this dependency is missing or incompatible.
    #[serde(default)]
    pub optional: bool,
}

fn default_schema_version() -> u32 {
    SUPPORTED_SCHEMA_VERSION
}

/// Descriptor loaded from a plugin's manifest JSON file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    /// Manifest format version (defaults to [`SUPPORTED_SCHEMA_VERSION`]).
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    /// Globally unique plugin identifier (e.g. `"com.cairn.terrain-tools"`).
    pub id: String,
    /// Human-readable display name.
    pub name: String,
    /// Plugin semantic version.
    pub version: SemVer,
    /// Optional short description.
    #[serde(default)]
    pub description: Option<String>,
    /// List of plugin authors.
    #[serde(default)]
    pub authors: Vec<String>,
    /// Optional SPDX license identifier.
    #[serde(default)]
    pub license: Option<String>,
    /// Optional homepage URL.
    #[serde(default)]
    pub homepage: Option<String>,
    /// Optional source repository URL.
    #[serde(default)]
    pub repository: Option<String>,
    /// Target environment category.
    pub kind: PluginKind,
    /// Required Cairn engine version range.
    pub engine_version: VersionReq,
    /// Optional Hub/Editor host API version range.
    #[serde(default)]
    pub host_api_version: Option<VersionReq>,
    /// Relative path to the plugin entry point inside the plugin directory.
    pub entry_point: String,
    /// Requested host capabilities.
    #[serde(default)]
    pub capabilities: Vec<PluginCapability>,
    /// Dependencies on other plugins.
    #[serde(default)]
    pub dependencies: Vec<PluginDependency>,
    /// Supported target platforms. Empty means all platforms are supported.
    #[serde(default)]
    pub platforms: Vec<TargetPlatform>,
    /// Discovery tags for the Hub marketplace/browser.
    #[serde(default)]
    pub tags: Vec<String>,
}

impl PluginManifest {
    /// Parses a manifest from a JSON string without running validation.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Serializes this manifest to a pretty-printed JSON string.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Runs [`validate_manifest`] on this descriptor.
    pub fn validate(&self) -> Vec<ValidationIssue> {
        validate_manifest(self)
    }

    /// Returns `true` if validation produces no blocking errors.
    pub fn is_valid(&self) -> bool {
        !validate_manifest(self)
            .iter()
            .any(|i| i.severity == IssueSeverity::Error)
    }

    /// Returns `true` if the given engine version satisfies `self.engine_version`.
    pub fn is_compatible_with_engine(&self, engine_version: &SemVer) -> bool {
        self.engine_version.matches(engine_version)
    }

    /// Checks this manifest against a full [`HostEnvironment`].
    pub fn check_compatibility(&self, host: &HostEnvironment) -> CompatibilityReport {
        check_compatibility(self, host)
    }
}

/// Parses a plugin manifest JSON string and validates it.
///
/// Returns `Ok((manifest, warnings))` when there are no blocking errors, or
/// `Err(ManifestError::Validation(issues))` when one or more validation errors occur.
pub fn parse_and_validate_json(
    json: &str,
) -> Result<(PluginManifest, Vec<ValidationIssue>), ManifestError> {
    let manifest: PluginManifest = serde_json::from_str(json)?;
    let issues = validate_manifest(&manifest);
    let has_error = issues.iter().any(|i| i.severity == IssueSeverity::Error);
    if has_error {
        Err(ManifestError::Validation(issues))
    } else {
        Ok((manifest, issues))
    }
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

/// Validates a [`PluginManifest`] and returns all errors and warnings found.
pub fn validate_manifest(manifest: &PluginManifest) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();

    if manifest.schema_version == 0 || manifest.schema_version > SUPPORTED_SCHEMA_VERSION {
        issues.push(ValidationIssue::error(
            "schema_version",
            format!(
                "unsupported schema_version {}; expected 1..={SUPPORTED_SCHEMA_VERSION}",
                manifest.schema_version
            ),
        ));
    }

    if let Some(msg) = validate_plugin_id(&manifest.id) {
        issues.push(ValidationIssue::error("id", msg));
    }

    let trimmed_name = manifest.name.trim();
    if trimmed_name.is_empty() {
        issues.push(ValidationIssue::error("name", "name must not be empty"));
    } else if trimmed_name.chars().count() > MAX_NAME_LEN {
        issues.push(ValidationIssue::error(
            "name",
            format!("name exceeds maximum length of {MAX_NAME_LEN} characters"),
        ));
    } else if trimmed_name.chars().any(|c| c.is_control()) {
        issues.push(ValidationIssue::error(
            "name",
            "name must not contain control characters",
        ));
    }

    if manifest.version == SemVer::new(0, 0, 0) {
        issues.push(ValidationIssue::warning(
            "version",
            "version 0.0.0 is discouraged for published plugins",
        ));
    }

    match manifest.description.as_deref().map(str::trim) {
        None | Some("") => {
            issues.push(ValidationIssue::warning(
                "description",
                "description is missing or empty",
            ));
        }
        Some(desc) if desc.chars().count() > MAX_DESCRIPTION_LEN => {
            issues.push(ValidationIssue::error(
                "description",
                format!("description exceeds maximum length of {MAX_DESCRIPTION_LEN} characters"),
            ));
        }
        Some(_) => {}
    }

    if manifest.authors.is_empty() {
        issues.push(ValidationIssue::warning(
            "authors",
            "no authors specified",
        ));
    }

    if manifest
        .license
        .as_deref()
        .is_none_or(|l| l.trim().is_empty())
    {
        issues.push(ValidationIssue::warning(
            "license",
            "license identifier is missing",
        ));
    }

    if let Some(url) = &manifest.homepage
        && let Some(msg) = validate_url(url)
    {
        issues.push(ValidationIssue::error("homepage", msg));
    }

    if let Some(url) = &manifest.repository
        && let Some(msg) = validate_url(url)
    {
        issues.push(ValidationIssue::error("repository", msg));
    }

    if let Some(msg) = validate_entry_point(&manifest.entry_point) {
        issues.push(ValidationIssue::error("entry_point", msg));
    }

    // Capabilities: reject empty custom identifiers and duplicate entries.
    let mut seen_caps = BTreeSet::new();
    for (idx, cap) in manifest.capabilities.iter().enumerate() {
        let field = format!("capabilities[{idx}]");
        if let PluginCapability::Custom(name) = cap
            && (name.trim().is_empty()
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b':'))
        {
            issues.push(ValidationIssue::error(
                field.clone(),
                format!("invalid custom capability '{name}'"),
            ));
        }
        if !seen_caps.insert(cap.as_str()) {
            issues.push(ValidationIssue::error(
                field,
                format!("duplicate capability '{}'", cap.as_str()),
            ));
        }
    }

    // Dependencies: validate ID, prevent self-dependency and duplicates.
    let mut seen_deps = BTreeSet::new();
    for (idx, dep) in manifest.dependencies.iter().enumerate() {
        let field = format!("dependencies[{idx}].id");
        if let Some(msg) = validate_plugin_id(&dep.id) {
            issues.push(ValidationIssue::error(field.clone(), msg));
        }
        if dep.id == manifest.id {
            issues.push(ValidationIssue::error(
                field.clone(),
                "plugin must not depend on itself",
            ));
        }
        if !seen_deps.insert(dep.id.as_str()) {
            issues.push(ValidationIssue::error(
                field,
                format!("duplicate dependency '{}'", dep.id),
            ));
        }
    }

    // Platforms: warn on duplicates.
    let mut seen_platforms = BTreeSet::new();
    for (idx, platform) in manifest.platforms.iter().enumerate() {
        if !seen_platforms.insert(*platform) {
            issues.push(ValidationIssue::warning(
                format!("platforms[{idx}]"),
                format!("duplicate platform entry '{platform:?}'"),
            ));
        }
    }

    // Tags: disallow blank tags, warn if excessive.
    if manifest.tags.len() > MAX_RECOMMENDED_TAGS {
        issues.push(ValidationIssue::warning(
            "tags",
            format!(
                "manifest declares {} tags; recommended maximum is {MAX_RECOMMENDED_TAGS}",
                manifest.tags.len()
            ),
        ));
    }
    for (idx, tag) in manifest.tags.iter().enumerate() {
        if tag.trim().is_empty() {
            issues.push(ValidationIssue::error(
                format!("tags[{idx}]"),
                "tag must not be empty or whitespace",
            ));
        }
    }

    issues
}

fn validate_plugin_id(id: &str) -> Option<String> {
    if id.len() < MIN_ID_LEN || id.len() > MAX_ID_LEN {
        return Some(format!(
            "plugin id length must be between {MIN_ID_LEN} and {MAX_ID_LEN} characters"
        ));
    }
    let bytes = id.as_bytes();
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return Some("plugin id must start with a lowercase ASCII letter or digit".into());
    }
    if !bytes[bytes.len() - 1].is_ascii_lowercase() && !bytes[bytes.len() - 1].is_ascii_digit() {
        return Some("plugin id must end with a lowercase ASCII letter or digit".into());
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Some(
            "plugin id may only contain lowercase ASCII letters, digits, '-', '_', and '.'".into(),
        );
    }
    if id.split('.').any(|seg| seg.is_empty()) {
        return Some("plugin id must not contain empty dot-separated segments".into());
    }
    None
}

fn validate_url(url: &str) -> Option<String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Some("URL must start with 'http://' or 'https://'".into());
    }
    if url.chars().any(char::is_whitespace) {
        return Some("URL must not contain whitespace".into());
    }
    None
}

fn validate_entry_point(path: &str) -> Option<String> {
    if path.trim().is_empty() {
        return Some("entry_point must not be empty".into());
    }
    if path.contains('\0') {
        return Some("entry_point must not contain null bytes".into());
    }
    if path.starts_with('/') || path.starts_with('\\') {
        return Some("entry_point must be a relative path".into());
    }
    // Reject Windows drive prefixes such as "C:" or "D:\foo".
    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Some("entry_point must not include a drive prefix".into());
    }
    if path.split(['/', '\\']).any(|seg| seg == "..") {
        return Some("entry_point must not contain parent-directory ('..') segments".into());
    }
    None
}

// ---------------------------------------------------------------------------
// Compatibility Checking
// ---------------------------------------------------------------------------

/// Runtime environment describing a Cairn Hub or Editor host.
#[derive(Debug, Clone)]
pub struct HostEnvironment {
    /// Cairn engine version exposed by the host.
    pub engine_version: SemVer,
    /// Optional Hub/Editor plugin API version.
    pub host_api_version: Option<SemVer>,
    /// Current target platform (`None` skips platform filtering).
    pub platform: Option<TargetPlatform>,
    /// Capabilities the host is willing to grant to the plugin.
    pub granted_capabilities: BTreeSet<PluginCapability>,
    /// Installed plugins mapped from plugin ID to installed version.
    pub installed_plugins: BTreeMap<String, SemVer>,
}

impl HostEnvironment {
    /// Creates a minimal host environment with the given engine version.
    pub fn new(engine_version: SemVer) -> Self {
        Self {
            engine_version,
            host_api_version: None,
            platform: None,
            granted_capabilities: BTreeSet::new(),
            installed_plugins: BTreeMap::new(),
        }
    }
}

/// A single compatibility finding between a [`PluginManifest`] and a [`HostEnvironment`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompatibilityIssue {
    /// The host engine version does not satisfy `engine_version`.
    EngineVersionMismatch {
        /// Required version range.
        required: VersionReq,
        /// Actual host engine version.
        actual: SemVer,
    },
    /// The host API version does not satisfy `host_api_version`.
    HostApiVersionMismatch {
        /// Required API version range.
        required: VersionReq,
        /// Actual host API version.
        actual: SemVer,
    },
    /// The manifest requires a host API version, but the host did not report one.
    HostApiVersionUnavailable {
        /// Required API version range.
        required: VersionReq,
    },
    /// The host platform is not listed in the manifest's `platforms`.
    UnsupportedPlatform {
        /// Platforms declared by the plugin.
        allowed: Vec<TargetPlatform>,
        /// Host platform.
        actual: TargetPlatform,
    },
    /// The host has not granted a capability requested by the plugin.
    MissingCapability {
        /// Capability missing from the host environment.
        capability: PluginCapability,
    },
    /// A required dependency is not installed.
    MissingDependency {
        /// Missing plugin identifier.
        id: String,
        /// Required version range.
        required: VersionReq,
    },
    /// A required dependency is installed with an incompatible version.
    DependencyVersionMismatch {
        /// Plugin identifier.
        id: String,
        /// Required version range.
        required: VersionReq,
        /// Installed version.
        actual: SemVer,
    },
    /// An optional dependency is installed with a version outside the declared range.
    /// Does not block loading.
    OptionalDependencyMismatch {
        /// Plugin identifier.
        id: String,
        /// Preferred version range.
        required: VersionReq,
        /// Installed version.
        actual: SemVer,
    },
}

impl CompatibilityIssue {
    /// Returns `true` if this issue blocks loading the plugin.
    pub fn is_blocking(&self) -> bool {
        !matches!(self, Self::OptionalDependencyMismatch { .. })
    }
}

impl fmt::Display for CompatibilityIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EngineVersionMismatch { required, actual } => {
                write!(f, "engine version {actual} does not satisfy '{required}'")
            }
            Self::HostApiVersionMismatch { required, actual } => {
                write!(f, "host API version {actual} does not satisfy '{required}'")
            }
            Self::HostApiVersionUnavailable { required } => {
                write!(
                    f,
                    "host did not report an API version (plugin requires '{required}')"
                )
            }
            Self::UnsupportedPlatform { allowed, actual } => {
                write!(f, "platform {actual:?} not in supported list {allowed:?}")
            }
            Self::MissingCapability { capability } => {
                write!(f, "required capability '{capability}' is not granted")
            }
            Self::MissingDependency { id, required } => {
                write!(f, "missing required dependency '{id}' ({required})")
            }
            Self::DependencyVersionMismatch {
                id,
                required,
                actual,
            } => {
                write!(
                    f,
                    "dependency '{id}' version {actual} does not satisfy '{required}'"
                )
            }
            Self::OptionalDependencyMismatch {
                id,
                required,
                actual,
            } => {
                write!(
                    f,
                    "optional dependency '{id}' version {actual} does not satisfy '{required}'"
                )
            }
        }
    }
}

/// Result of checking a [`PluginManifest`] against a [`HostEnvironment`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatibilityReport {
    /// `true` if no blocking [`CompatibilityIssue`] was recorded.
    pub compatible: bool,
    /// All blocking and non-blocking compatibility findings.
    pub issues: Vec<CompatibilityIssue>,
}

/// Evaluates whether `manifest` can run in `host`.
pub fn check_compatibility(
    manifest: &PluginManifest,
    host: &HostEnvironment,
) -> CompatibilityReport {
    let mut issues = Vec::new();

    if !manifest.engine_version.matches(&host.engine_version) {
        issues.push(CompatibilityIssue::EngineVersionMismatch {
            required: manifest.engine_version.clone(),
            actual: host.engine_version.clone(),
        });
    }

    if let Some(req) = &manifest.host_api_version {
        match &host.host_api_version {
            Some(actual) if !req.matches(actual) => {
                issues.push(CompatibilityIssue::HostApiVersionMismatch {
                    required: req.clone(),
                    actual: actual.clone(),
                });
            }
            None => {
                issues.push(CompatibilityIssue::HostApiVersionUnavailable {
                    required: req.clone(),
                });
            }
            Some(_) => {}
        }
    }

    if !manifest.platforms.is_empty()
        && let Some(platform) = host.platform
        && !manifest.platforms.contains(&platform)
    {
        issues.push(CompatibilityIssue::UnsupportedPlatform {
            allowed: manifest.platforms.clone(),
            actual: platform,
        });
    }

    for cap in &manifest.capabilities {
        if !host.granted_capabilities.contains(cap) {
            issues.push(CompatibilityIssue::MissingCapability {
                capability: cap.clone(),
            });
        }
    }

    for dep in &manifest.dependencies {
        match host.installed_plugins.get(&dep.id) {
            None if !dep.optional => {
                issues.push(CompatibilityIssue::MissingDependency {
                    id: dep.id.clone(),
                    required: dep.version.clone(),
                });
            }
            None => {}
            Some(installed) if !dep.version.matches(installed) => {
                if dep.optional {
                    issues.push(CompatibilityIssue::OptionalDependencyMismatch {
                        id: dep.id.clone(),
                        required: dep.version.clone(),
                        actual: installed.clone(),
                    });
                } else {
                    issues.push(CompatibilityIssue::DependencyVersionMismatch {
                        id: dep.id.clone(),
                        required: dep.version.clone(),
                        actual: installed.clone(),
                    });
                }
            }
            Some(_) => {}
        }
    }

    let compatible = !issues.iter().any(CompatibilityIssue::is_blocking);
    CompatibilityReport { compatible, issues }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::hash_map::DefaultHasher;

    fn hash_of<T: Hash>(value: &T) -> u64 {
        let mut hasher = DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }

    fn minimal_manifest_json() -> &'static str {
        r#"{
            "id": "com.cairn.terrain-tools",
            "name": "Terrain Tools",
            "version": "1.2.0",
            "description": "Sculpting and erosion brushes for Cairn.",
            "authors": ["Cairn Team"],
            "license": "MIT",
            "kind": "editor",
            "engine_version": "^0.4.0",
            "entry_point": "bin/terrain_tools.dll"
        }"#
    }

    #[test]
    fn semver_parse_and_display() {
        let v = SemVer::parse("1.2.3-alpha.1+build.42").unwrap();
        assert_eq!(v.major, 1);
        assert_eq!(v.minor, 2);
        assert_eq!(v.patch, 3);
        assert!(v.is_prerelease());
        assert_eq!(
            v.pre,
            vec![
                PrereleaseId::AlphaNumeric("alpha".into()),
                PrereleaseId::Numeric(1),
            ]
        );
        assert_eq!(v.build, vec!["build".to_owned(), "42".to_owned()]);
        assert_eq!(v.to_string(), "1.2.3-alpha.1+build.42");
    }

    #[test]
    fn semver_rejects_invalid_inputs() {
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "01.2.3",
            "1.02.3",
            "1.2.03",
            "1.2.3-",
            "1.2.3+",
            "1.2.3-01",
            "1.2.3-alpha..1",
            "1.2.3+build..1",
            "1.2.3-alpha_1",
            "v1.2.3",
            "1.2.x",
        ] {
            assert!(SemVer::parse(bad).is_err(), "expected error for '{bad}'");
        }
    }

    #[test]
    fn semver_ordering_and_build_metadata_equality() {
        let chain = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.1",
            "1.1.0",
            "2.0.0",
        ];
        for pair in chain.windows(2) {
            let a = SemVer::parse(pair[0]).unwrap();
            let b = SemVer::parse(pair[1]).unwrap();
            assert!(a < b, "expected {a} < {b}");
        }

        let b1 = SemVer::parse("1.0.0+001").unwrap();
        let b2 = SemVer::parse("1.0.0+002").unwrap();
        assert_eq!(b1, b2);
        assert_eq!(b1.cmp(&b2), Ordering::Equal);
        assert_eq!(hash_of(&b1), hash_of(&b2));
        assert!(!b1.exact_eq(&b2));
    }

    #[test]
    fn version_req_caret_semantics() {
        let r1 = VersionReq::parse("^1.2.3").unwrap();
        assert!(r1.matches(&SemVer::parse("1.2.3").unwrap()));
        assert!(r1.matches(&SemVer::parse("1.9.9").unwrap()));
        assert!(!r1.matches(&SemVer::parse("1.2.2").unwrap()));
        assert!(!r1.matches(&SemVer::parse("2.0.0").unwrap()));

        let r0 = VersionReq::parse("^0.2.3").unwrap();
        assert!(r0.matches(&SemVer::parse("0.2.3").unwrap()));
        assert!(r0.matches(&SemVer::parse("0.2.9").unwrap()));
        assert!(!r0.matches(&SemVer::parse("0.3.0").unwrap()));

        let r00 = VersionReq::parse("^0.0.3").unwrap();
        assert!(r00.matches(&SemVer::parse("0.0.3").unwrap()));
        assert!(!r00.matches(&SemVer::parse("0.0.4").unwrap()));

        let bare = VersionReq::parse("1.2").unwrap();
        assert!(bare.matches(&SemVer::parse("1.2.0").unwrap()));
        assert!(bare.matches(&SemVer::parse("1.9.0").unwrap()));
        assert!(!bare.matches(&SemVer::parse("2.0.0").unwrap()));

        let bare_zero = VersionReq::parse("0.0").unwrap();
        assert!(bare_zero.matches(&SemVer::parse("0.0.5").unwrap()));
        assert!(!bare_zero.matches(&SemVer::parse("0.1.0").unwrap()));
    }

    #[test]
    fn version_req_tilde_wildcards_and_ranges() {
        let t = VersionReq::parse("~1.2.3").unwrap();
        assert!(t.matches(&SemVer::parse("1.2.3").unwrap()));
        assert!(t.matches(&SemVer::parse("1.2.9").unwrap()));
        assert!(!t.matches(&SemVer::parse("1.3.0").unwrap()));

        let t_major = VersionReq::parse("~1").unwrap();
        assert!(t_major.matches(&SemVer::parse("1.5.0").unwrap()));
        assert!(!t_major.matches(&SemVer::parse("2.0.0").unwrap()));

        let w_any = VersionReq::parse("*").unwrap();
        assert!(w_any.matches(&SemVer::parse("9.9.9").unwrap()));
        assert!(!w_any.matches(&SemVer::parse("1.0.0-alpha").unwrap()));

        let w_minor = VersionReq::parse("1.2.x").unwrap();
        assert!(w_minor.matches(&SemVer::parse("1.2.0").unwrap()));
        assert!(w_minor.matches(&SemVer::parse("1.2.7").unwrap()));
        assert!(!w_minor.matches(&SemVer::parse("1.3.0").unwrap()));

        let range = VersionReq::parse(">=1.2.0, <2.0.0, !=1.5.0").unwrap();
        assert!(range.matches(&SemVer::parse("1.2.0").unwrap()));
        assert!(range.matches(&SemVer::parse("1.9.9").unwrap()));
        assert!(!range.matches(&SemVer::parse("1.5.0").unwrap()));
        assert!(!range.matches(&SemVer::parse("2.0.0").unwrap()));
    }

    #[test]
    fn version_req_prerelease_opt_in() {
        let req = VersionReq::parse(">=1.2.3-alpha.1, <2.0.0").unwrap();
        assert!(req.matches(&SemVer::parse("1.2.3-alpha.1").unwrap()));
        assert!(req.matches(&SemVer::parse("1.2.3-beta.2").unwrap()));
        assert!(req.matches(&SemVer::parse("1.5.0").unwrap()));
        assert!(!req.matches(&SemVer::parse("1.2.3-alpha.0").unwrap()));
        assert!(!req.matches(&SemVer::parse("1.5.0-alpha.1").unwrap()));

        let stable = VersionReq::parse("^1.2.0").unwrap();
        assert!(!stable.matches(&SemVer::parse("1.3.0-rc.1").unwrap()));
    }

    #[test]
    fn version_req_rejects_invalid_inputs() {
        for bad in ["", ">= ", "^*", "1.*.3", ">=1.2.0, ", "1.2.3.4"] {
            assert!(
                VersionReq::parse(bad).is_err(),
                "expected error for '{bad}'"
            );
        }
    }

    #[test]
    fn parse_and_validate_minimal_manifest() {
        let (manifest, warnings) = parse_and_validate_json(minimal_manifest_json()).unwrap();
        assert_eq!(manifest.schema_version, SUPPORTED_SCHEMA_VERSION);
        assert_eq!(manifest.id, "com.cairn.terrain-tools");
        assert_eq!(manifest.kind, PluginKind::Editor);
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        assert!(manifest.is_compatible_with_engine(&SemVer::new(0, 4, 2)));
        assert!(!manifest.is_compatible_with_engine(&SemVer::new(0, 5, 0)));
    }

    #[test]
    fn validation_catches_security_and_structural_errors() {
        let json = r#"{
            "schema_version": 99,
            "id": "Bad..ID",
            "name": "   ",
            "version": "0.0.0",
            "homepage": "ftp://example.com/plugin",
            "repository": "https://example.com/has space",
            "kind": "hub",
            "engine_version": ">=0.1.0",
            "entry_point": "../escape.dll",
            "capabilities": ["network", "network", "Bad Cap"],
            "dependencies": [
                { "id": "Bad..ID", "version": "^1.0.0" },
                { "id": "com.cairn.dep", "version": "^1.0.0" },
                { "id": "com.cairn.dep", "version": "^2.0.0" }
            ],
            "tags": ["valid", "   "]
        }"#;

        let err = parse_and_validate_json(json).unwrap_err();
        let ManifestError::Validation(issues) = err else {
            panic!("expected validation error, got {err:?}");
        };

        let fields: Vec<&str> = issues
            .iter()
            .filter(|i| i.severity == IssueSeverity::Error)
            .map(|i| i.field.as_str())
            .collect();

        for expected in [
            "schema_version",
            "id",
            "name",
            "homepage",
            "repository",
            "entry_point",
            "capabilities[1]",
            "capabilities[2]",
            "dependencies[0].id",
            "dependencies[2].id",
            "tags[1]",
        ] {
            assert!(
                fields.contains(&expected),
                "missing expected error on '{expected}' in {fields:?}"
            );
        }

        assert!(
            issues
                .iter()
                .any(|i| i.field == "version" && i.severity == IssueSeverity::Warning)
        );
    }

    #[test]
    fn entry_point_rejects_absolute_and_windows_drive_paths() {
        for bad in ["/usr/lib/p.so", "\\bin\\p.dll", "C:\\p.dll", "a/../b.dll"] {
            assert!(
                validate_entry_point(bad).is_some(),
                "expected error for entry_point '{bad}'"
            );
        }
        assert!(validate_entry_point("bin/linux/libplugin.so").is_none());
    }

    #[test]
    fn compatibility_checks_all_dimensions() {
        let json = r#"{
            "id": "com.cairn.mesh-optimizer",
            "name": "Mesh Optimizer",
            "version": "1.0.0",
            "description": "Optimizes static meshes.",
            "authors": ["Cairn"],
            "license": "Apache-2.0",
            "kind": "hybrid",
            "engine_version": "^0.5.0",
            "host_api_version": "^2.0.0",
            "entry_point": "lib/mesh_opt.dll",
            "capabilities": ["filesystem_read", "gpu_compute"],
            "platforms": ["windows", "linux"],
            "dependencies": [
                { "id": "com.cairn.core-utils", "version": "^1.0.0" },
                { "id": "com.cairn.profiler", "version": "^3.0.0", "optional": true }
            ]
        }"#;
        let (manifest, _) = parse_and_validate_json(json).unwrap();

        let mut host = HostEnvironment::new(SemVer::new(0, 5, 3));
        host.host_api_version = Some(SemVer::new(2, 1, 0));
        host.platform = Some(TargetPlatform::Windows);
        host.granted_capabilities
            .insert(PluginCapability::FilesystemRead);
        host.granted_capabilities
            .insert(PluginCapability::GpuCompute);
        host.installed_plugins
            .insert("com.cairn.core-utils".into(), SemVer::new(1, 4, 0));
        host.installed_plugins
            .insert("com.cairn.profiler".into(), SemVer::new(2, 0, 0));

        let report = manifest.check_compatibility(&host);
        assert!(
            report.compatible,
            "optional dep mismatch should not block: {:?}",
            report.issues
        );
        assert_eq!(report.issues.len(), 1);
        assert!(matches!(
            report.issues[0],
            CompatibilityIssue::OptionalDependencyMismatch { .. }
        ));

        // Break engine, host API, platform, capability, and required dependency.
        let mut bad_host = HostEnvironment::new(SemVer::new(0, 6, 0));
        bad_host.platform = Some(TargetPlatform::Wasm);
        let bad_report = manifest.check_compatibility(&bad_host);
        assert!(!bad_report.compatible);
        assert!(bad_report.issues.len() >= 5);
    }

    #[test]
    fn manifest_serde_roundtrip() {
        let (manifest, _) = parse_and_validate_json(minimal_manifest_json()).unwrap();
        let serialized = manifest.to_json_pretty().unwrap();
        let roundtripped = PluginManifest::from_json(&serialized).unwrap();
        assert_eq!(manifest, roundtripped);
    }
}
