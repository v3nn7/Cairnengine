//! Package and asset store index for Cairn Hub.
//!
//! Provides SemVer 2.0.0 parsing and ordering, version requirement matching,
//! category and license filtering, deterministic dependency resolution with
//! cycle and conflict detection, and topological install-plan construction.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Semantic version conforming to SemVer 2.0.0 precedence rules.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SemVer {
    /// Major version component.
    pub major: u64,
    /// Minor version component.
    pub minor: u64,
    /// Patch version component.
    pub patch: u64,
    /// Optional dot-separated pre-release tag (e.g. `"alpha.1"`, `"rc.2"`).
    pub pre_release: Option<String>,
}

impl SemVer {
    /// Creates a stable release version (`major.minor.patch`).
    #[must_use]
    pub const fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self {
            major,
            minor,
            patch,
            pre_release: None,
        }
    }

    /// Attaches a pre-release tag to this version.
    #[must_use]
    pub fn with_pre_release(mut self, pre_release: impl Into<String>) -> Self {
        let tag = pre_release.into();
        self.pre_release = if tag.is_empty() { None } else { Some(tag) };
        self
    }

    /// Returns `true` if this version has a pre-release tag.
    #[must_use]
    pub const fn is_pre_release(&self) -> bool {
        self.pre_release.is_some()
    }

    /// Returns `true` if `other` is caret-compatible with `self` (`^self`).
    #[must_use]
    pub fn is_compatible_with(&self, other: &Self) -> bool {
        Comparator::new(CompareOp::Caret, self.clone()).matches(other)
    }
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(pre) = &self.pre_release {
            write!(f, "-{pre}")?;
        }
        Ok(())
    }
}

impl FromStr for SemVer {
    type Err = IndexError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let input = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
        if input.is_empty() {
            return Err(IndexError::ParseError("empty version string".to_owned()));
        }

        // Strip build metadata (+...) as it does not affect precedence.
        let without_build = input.split('+').next().unwrap_or(input);
        let (core, pre_release) = match without_build.split_once('-') {
            Some((c, pre)) => {
                if pre.is_empty() {
                    return Err(IndexError::ParseError(format!(
                        "empty pre-release tag in '{raw}'"
                    )));
                }
                for ident in pre.split('.') {
                    if ident.is_empty()
                        || !ident
                            .chars()
                            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
                    {
                        return Err(IndexError::ParseError(format!(
                            "invalid pre-release identifier '{ident}' in '{raw}'"
                        )));
                    }
                    if ident.len() > 1
                        && ident.starts_with('0')
                        && ident.chars().all(|ch| ch.is_ascii_digit())
                    {
                        return Err(IndexError::ParseError(format!(
                            "leading zero in numeric pre-release identifier '{ident}' in '{raw}'"
                        )));
                    }
                }
                (c, Some(pre.to_owned()))
            }
            None => (without_build, None),
        };

        let mut parts = core.split('.');
        let major = parse_semver_component(parts.next(), raw, "major")?;
        let minor = parse_semver_component(parts.next(), raw, "minor")?;
        let patch = parse_semver_component(parts.next(), raw, "patch")?;
        if parts.next().is_some() {
            return Err(IndexError::ParseError(format!(
                "too many version components in '{raw}'"
            )));
        }

        Ok(Self {
            major,
            minor,
            patch,
            pre_release,
        })
    }
}

fn parse_semver_component(part: Option<&str>, raw: &str, name: &str) -> Result<u64, IndexError> {
    let text =
        part.ok_or_else(|| IndexError::ParseError(format!("missing {name} component in '{raw}'")))?;
    if text.is_empty() || !text.chars().all(|ch| ch.is_ascii_digit()) {
        return Err(IndexError::ParseError(format!(
            "invalid {name} component '{text}' in '{raw}'"
        )));
    }
    if text.len() > 1 && text.starts_with('0') {
        return Err(IndexError::ParseError(format!(
            "leading zero in {name} component '{text}' in '{raw}'"
        )));
    }
    text.parse::<u64>()
        .map_err(|_| IndexError::ParseError(format!("{name} component overflows u64 in '{raw}'")))
}

fn cmp_pre_release(a: Option<&str>, b: Option<&str>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(lhs), Some(rhs)) => {
            let mut li = lhs.split('.');
            let mut ri = rhs.split('.');
            loop {
                match (li.next(), ri.next()) {
                    (None, None) => return Ordering::Equal,
                    (None, Some(_)) => return Ordering::Less,
                    (Some(_), None) => return Ordering::Greater,
                    (Some(lp), Some(rp)) => {
                        let l_num = lp.parse::<u64>().ok();
                        let r_num = rp.parse::<u64>().ok();
                        let ord = match (l_num, r_num) {
                            (Some(ln), Some(rn)) => ln.cmp(&rn),
                            (Some(_), None) => Ordering::Less,
                            (None, Some(_)) => Ordering::Greater,
                            (None, None) => lp.cmp(rp),
                        };
                        if ord != Ordering::Equal {
                            return ord;
                        }
                    }
                }
            }
        }
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then_with(|| self.minor.cmp(&other.minor))
            .then_with(|| self.patch.cmp(&other.patch))
            .then_with(|| {
                cmp_pre_release(self.pre_release.as_deref(), other.pre_release.as_deref())
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Comparison operator for a single [`Comparator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompareOp {
    /// Exact match (`=1.2.3`).
    Exact,
    /// Caret range (`^1.2.3`).
    Caret,
    /// Tilde range (`~1.2.3`).
    Tilde,
    /// Greater than (`>1.2.3`).
    Greater,
    /// Greater than or equal (`>=1.2.3`).
    GreaterEq,
    /// Less than (`<1.2.3`).
    Less,
    /// Less than or equal (`<=1.2.3`).
    LessEq,
}

impl fmt::Display for CompareOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::Exact => "=",
            Self::Caret => "^",
            Self::Tilde => "~",
            Self::Greater => ">",
            Self::GreaterEq => ">=",
            Self::Less => "<",
            Self::LessEq => "<=",
        };
        f.write_str(s)
    }
}

/// Single version comparator (`op` + `version`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Comparator {
    /// Comparison operator.
    pub op: CompareOp,
    /// Target version.
    pub version: SemVer,
}

impl Comparator {
    /// Creates a new comparator.
    #[must_use]
    pub const fn new(op: CompareOp, version: SemVer) -> Self {
        Self { op, version }
    }

    /// Returns `true` if `candidate` satisfies this comparator.
    #[must_use]
    pub fn matches(&self, candidate: &SemVer) -> bool {
        if candidate.is_pre_release() && !self.version.is_pre_release() {
            return false;
        }

        match self.op {
            CompareOp::Exact => candidate == &self.version,
            CompareOp::Greater => candidate > &self.version,
            CompareOp::GreaterEq => candidate >= &self.version,
            CompareOp::Less => candidate < &self.version,
            CompareOp::LessEq => candidate <= &self.version,
            CompareOp::Tilde => {
                if candidate < &self.version {
                    return false;
                }
                let upper = SemVer::new(self.version.major, self.version.minor + 1, 0);
                candidate < &upper
            }
            CompareOp::Caret => {
                if candidate < &self.version {
                    return false;
                }
                let upper = if self.version.major > 0 {
                    SemVer::new(self.version.major + 1, 0, 0)
                } else if self.version.minor > 0 {
                    SemVer::new(0, self.version.minor + 1, 0)
                } else {
                    SemVer::new(0, 0, self.version.patch + 1)
                };
                candidate < &upper
            }
        }
    }
}

impl fmt::Display for Comparator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.op, self.version)
    }
}

impl FromStr for Comparator {
    type Err = IndexError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let s = raw.trim();
        if s.is_empty() {
            return Err(IndexError::ParseError("empty comparator".to_owned()));
        }

        let (op, rest) = if let Some(r) = s.strip_prefix(">=") {
            (CompareOp::GreaterEq, r)
        } else if let Some(r) = s.strip_prefix("<=") {
            (CompareOp::LessEq, r)
        } else if let Some(r) = s.strip_prefix('>') {
            (CompareOp::Greater, r)
        } else if let Some(r) = s.strip_prefix('<') {
            (CompareOp::Less, r)
        } else if let Some(r) = s.strip_prefix('=') {
            (CompareOp::Exact, r)
        } else if let Some(r) = s.strip_prefix('^') {
            (CompareOp::Caret, r)
        } else if let Some(r) = s.strip_prefix('~') {
            (CompareOp::Tilde, r)
        } else {
            // Bare versions default to caret semantics, matching Cargo.
            (CompareOp::Caret, s)
        };

        let version = SemVer::from_str(rest)?;
        Ok(Self { op, version })
    }
}

/// Conjunction of version comparators (an empty list or `*` matches any version).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct VersionReq {
    /// Comparators that must all be satisfied.
    pub comparators: Vec<Comparator>,
}

impl VersionReq {
    /// Matches any non-pre-release version (or pre-release if explicitly allowed by caller).
    #[must_use]
    pub const fn any() -> Self {
        Self {
            comparators: Vec::new(),
        }
    }

    /// Parses a comma-separated requirement string (e.g. `">=1.0.0, <2.0.0"`, `"^0.3.0"`, `"*"`).
    pub fn parse(raw: &str) -> Result<Self, IndexError> {
        raw.parse()
    }

    /// Returns `true` if `candidate` satisfies all comparators in this requirement.
    #[must_use]
    pub fn matches(&self, candidate: &SemVer) -> bool {
        self.comparators.iter().all(|c| c.matches(candidate))
    }

    /// Returns `true` if this requirement has no comparators (`*`).
    #[must_use]
    pub fn is_any(&self) -> bool {
        self.comparators.is_empty()
    }
}

impl Default for VersionReq {
    fn default() -> Self {
        Self::any()
    }
}

impl fmt::Display for VersionReq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.comparators.is_empty() {
            return f.write_str("*");
        }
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
    type Err = IndexError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed == "*" {
            return Ok(Self::any());
        }
        let mut comparators = Vec::new();
        for token in trimmed.split(',') {
            let token = token.trim();
            if token == "*" {
                continue;
            }
            comparators.push(Comparator::from_str(token)?);
        }
        Ok(Self { comparators })
    }
}

/// Asset package category.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AssetCategory {
    /// 3D meshes and model packs.
    Models,
    /// Texture sets and sprites.
    Textures,
    /// PBR or stylized materials.
    Materials,
    /// Sound effects and music.
    Audio,
    /// WGSL/GLSL/shader graphs.
    Shaders,
    /// Scripting modules or behaviors.
    Scripts,
    /// Reusable entity prefabs.
    Prefabs,
    /// Complete scene templates.
    Scenes,
    /// Skeletal or procedural animation clips.
    Animations,
    /// Bitmap or vector fonts.
    Fonts,
    /// UI themes and widgets.
    Ui,
    /// Editor plugins and utilities.
    Tools,
    /// Custom or uncategorized package type.
    Other(String),
}

/// Recognized license classification for asset packages.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum LicenseKind {
    /// MIT License.
    Mit,
    /// Apache License 2.0.
    Apache2,
    /// BSD 2-Clause License.
    Bsd2,
    /// BSD 3-Clause License.
    Bsd3,
    /// Creative Commons Zero (public domain dedication).
    Cc0,
    /// Creative Commons Attribution 4.0.
    CcBy4,
    /// Creative Commons Attribution-ShareAlike 4.0.
    CcBySa4,
    /// GNU General Public License v3.0.
    Gpl3,
    /// GNU Lesser General Public License v3.0.
    Lgpl3,
    /// Mozilla Public License 2.0.
    Mpl2,
    /// Proprietary / commercial store license.
    Proprietary,
    /// Unrecognized or custom license identifier.
    Custom(String),
}

impl LicenseKind {
    /// Returns `true` for permissive (non-copyleft) open licenses.
    #[must_use]
    pub const fn is_permissive(&self) -> bool {
        matches!(
            self,
            Self::Mit | Self::Apache2 | Self::Bsd2 | Self::Bsd3 | Self::Cc0 | Self::CcBy4
        )
    }

    /// Returns `true` for copyleft licenses that impose share-alike obligations.
    #[must_use]
    pub const fn is_copyleft(&self) -> bool {
        matches!(self, Self::CcBySa4 | Self::Gpl3 | Self::Lgpl3 | Self::Mpl2)
    }

    /// Returns `true` if the license permits commercial use under its standard terms.
    ///
    /// Returns `false` conservatively for [`Self::Custom`] licenses.
    #[must_use]
    pub const fn allows_commercial_use(&self) -> bool {
        !matches!(self, Self::Custom(_))
    }
}

/// Filter rule applied to package licenses during search.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LicenseFilter {
    /// Accept any license.
    #[default]
    Any,
    /// Accept only an exact license kind.
    Exact(LicenseKind),
    /// Accept any license contained in the list.
    AnyOf(Vec<LicenseKind>),
    /// Accept only permissive licenses.
    PermissiveOnly,
    /// Accept only licenses known to allow commercial use.
    CommercialAllowed,
    /// Exclude copyleft / share-alike licenses.
    ExcludeCopyleft,
}

impl LicenseFilter {
    /// Returns `true` if `license` satisfies this filter.
    #[must_use]
    pub fn matches(&self, license: &LicenseKind) -> bool {
        match self {
            Self::Any => true,
            Self::Exact(expected) => license == expected,
            Self::AnyOf(allowed) => allowed.contains(license),
            Self::PermissiveOnly => license.is_permissive(),
            Self::CommercialAllowed => license.allows_commercial_use(),
            Self::ExcludeCopyleft => !license.is_copyleft(),
        }
    }
}

/// Dependency entry declared by an [`AssetPackage`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageDependency {
    /// Target package identifier.
    pub id: String,
    /// Satisfying version requirement.
    pub version_req: VersionReq,
    /// Whether this dependency is optional.
    pub optional: bool,
}

impl PackageDependency {
    /// Creates a required dependency.
    #[must_use]
    pub fn required(id: impl Into<String>, version_req: VersionReq) -> Self {
        Self {
            id: id.into(),
            version_req,
            optional: false,
        }
    }

    /// Creates an optional dependency.
    #[must_use]
    pub fn optional(id: impl Into<String>, version_req: VersionReq) -> Self {
        Self {
            id: id.into(),
            version_req,
            optional: true,
        }
    }
}

/// Metadata record for a specific version of a package in the asset store index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetPackage {
    /// Unique stable package identifier (e.g. `"cairn.nature.trees"`).
    pub id: String,
    /// Human-readable display name.
    pub name: String,
    /// Semantic version of this release.
    pub version: SemVer,
    /// Primary asset category.
    pub category: AssetCategory,
    /// License governing this release.
    pub license: LicenseKind,
    /// Short description.
    pub description: String,
    /// Publisher or author name.
    pub author: String,
    /// Free-form discovery tags.
    pub tags: Vec<String>,
    /// Compressed download size in bytes.
    pub size_bytes: u64,
    /// Optional content digest (e.g. SHA-256 hex).
    pub checksum: Option<String>,
    /// Declared dependencies.
    pub dependencies: Vec<PackageDependency>,
}

/// Query filter used by [`AssetStoreIndex::search`] and [`AssetStoreIndex::search_all_versions`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexFilter {
    /// Case-insensitive substring matched against id, name, description, author, and tags.
    pub query: Option<String>,
    /// Restrict to a specific asset category.
    pub category: Option<AssetCategory>,
    /// License filter rule.
    pub license: LicenseFilter,
    /// Include pre-release versions in results.
    pub include_pre_release: bool,
    /// Package must contain all specified tags (case-insensitive).
    pub required_tags: Vec<String>,
}

impl IndexFilter {
    /// Creates an empty filter matching all stable packages.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets a free-text search query.
    #[must_use]
    pub fn with_query(mut self, query: impl Into<String>) -> Self {
        self.query = Some(query.into());
        self
    }

    /// Restricts results to the given category.
    #[must_use]
    pub fn with_category(mut self, category: AssetCategory) -> Self {
        self.category = Some(category);
        self
    }

    /// Sets the license filter.
    #[must_use]
    pub fn with_license(mut self, license: LicenseFilter) -> Self {
        self.license = license;
        self
    }

    /// Controls whether pre-release versions are included.
    #[must_use]
    pub const fn with_pre_release(mut self, include: bool) -> Self {
        self.include_pre_release = include;
        self
    }

    /// Adds a required tag (case-insensitive).
    #[must_use]
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.required_tags.push(tag.into());
        self
    }

    /// Returns `true` if `pkg` satisfies every filter criterion.
    #[must_use]
    pub fn matches(&self, pkg: &AssetPackage) -> bool {
        if !self.include_pre_release && pkg.version.is_pre_release() {
            return false;
        }
        if let Some(cat) = &self.category
            && &pkg.category != cat
        {
            return false;
        }
        if !self.license.matches(&pkg.license) {
            return false;
        }
        for req_tag in &self.required_tags {
            let needle = req_tag.to_ascii_lowercase();
            if !pkg.tags.iter().any(|t| t.to_ascii_lowercase() == needle) {
                return false;
            }
        }
        if let Some(q) = &self.query {
            let needle = q.trim().to_ascii_lowercase();
            if !needle.is_empty() {
                let hit = pkg.id.to_ascii_lowercase().contains(&needle)
                    || pkg.name.to_ascii_lowercase().contains(&needle)
                    || pkg.description.to_ascii_lowercase().contains(&needle)
                    || pkg.author.to_ascii_lowercase().contains(&needle)
                    || pkg
                        .tags
                        .iter()
                        .any(|t| t.to_ascii_lowercase().contains(&needle));
                if !hit {
                    return false;
                }
            }
        }
        true
    }
}

/// Errors produced by version parsing, dependency resolution, or install-plan building.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexError {
    /// Referenced package ID does not exist in the index.
    PackageNotFound { id: String },
    /// Package exists, but no version satisfies the requested requirement.
    NoMatchingVersion { id: String, req: String },
    /// Two dependents require incompatible versions of the same package.
    VersionConflict {
        id: String,
        existing: SemVer,
        required_by: String,
        req: String,
    },
    /// A dependency cycle was detected during resolution.
    CyclicDependency { cycle: Vec<String> },
    /// Failed to parse a semantic version or requirement string.
    ParseError(String),
}

impl fmt::Display for IndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PackageNotFound { id } => write!(f, "package not found: '{id}'"),
            Self::NoMatchingVersion { id, req } => {
                write!(f, "no version of '{id}' satisfies '{req}'")
            }
            Self::VersionConflict {
                id,
                existing,
                required_by,
                req,
            } => write!(
                f,
                "version conflict for '{id}': selected {existing}, but '{required_by}' requires '{req}'"
            ),
            Self::CyclicDependency { cycle } => {
                write!(f, "cyclic dependency detected: {}", cycle.join(" -> "))
            }
            Self::ParseError(msg) => write!(f, "parse error: {msg}"),
        }
    }
}

impl std::error::Error for IndexError {}

/// Action to take for a single package in an [`InstallPlan`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstallAction {
    /// Download and install a package that is not currently installed.
    Install {
        /// Package release to install.
        package: AssetPackage,
    },
    /// Upgrade an already-installed package from `from` to `package.version`.
    Upgrade {
        /// Currently installed version.
        from: SemVer,
        /// Target package release.
        package: AssetPackage,
    },
    /// Keep an already-installed version that satisfies the resolved requirement.
    Skip {
        /// Package identifier.
        id: String,
        /// Installed version retained.
        version: SemVer,
    },
}

/// One step in a topologically ordered [`InstallPlan`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallStep {
    /// Action to execute.
    pub action: InstallAction,
    /// `true` if explicitly requested as a root; `false` if pulled in transitively.
    pub is_direct: bool,
}

impl InstallStep {
    /// Returns the package ID associated with this step.
    #[must_use]
    pub fn package_id(&self) -> &str {
        match &self.action {
            InstallAction::Install { package } | InstallAction::Upgrade { package, .. } => {
                &package.id
            }
            InstallAction::Skip { id, .. } => id,
        }
    }

    /// Returns the download size in bytes required for this step.
    #[must_use]
    pub fn download_bytes(&self) -> u64 {
        match &self.action {
            InstallAction::Install { package } | InstallAction::Upgrade { package, .. } => {
                package.size_bytes
            }
            InstallAction::Skip { .. } => 0,
        }
    }
}

/// Ordered execution plan produced by [`AssetStoreIndex::build_install_plan`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallPlan {
    /// Steps in topological order (dependencies precede dependents).
    pub steps: Vec<InstallStep>,
    /// Total download size across all `Install` and `Upgrade` steps.
    pub total_download_bytes: u64,
}

impl InstallPlan {
    /// Number of new packages to install.
    #[must_use]
    pub fn install_count(&self) -> usize {
        self.steps
            .iter()
            .filter(|s| matches!(s.action, InstallAction::Install { .. }))
            .count()
    }

    /// Number of installed packages to upgrade.
    #[must_use]
    pub fn upgrade_count(&self) -> usize {
        self.steps
            .iter()
            .filter(|s| matches!(s.action, InstallAction::Upgrade { .. }))
            .count()
    }

    /// Number of packages already satisfied and skipped.
    #[must_use]
    pub fn skip_count(&self) -> usize {
        self.steps
            .iter()
            .filter(|s| matches!(s.action, InstallAction::Skip { .. }))
            .count()
    }

    /// Returns `true` if no downloads (installs or upgrades) are required.
    #[must_use]
    pub fn has_no_changes(&self) -> bool {
        self.install_count() == 0 && self.upgrade_count() == 0
    }
}

/// In-memory catalog of asset packages keyed by ID with ascending SemVer release lists.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetStoreIndex {
    packages: BTreeMap<String, Vec<AssetPackage>>,
}

impl AssetStoreIndex {
    /// Creates an empty asset store index.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a package release, replacing an existing entry with the same ID and version.
    pub fn insert(&mut self, package: AssetPackage) {
        let versions = self.packages.entry(package.id.clone()).or_default();
        if let Some(pos) = versions.iter().position(|p| p.version == package.version) {
            versions[pos] = package;
        } else {
            versions.push(package);
            versions.sort_by(|a, b| a.version.cmp(&b.version));
        }
    }

    /// Removes a specific version of a package. Returns `true` if an entry was removed.
    pub fn remove_version(&mut self, id: &str, version: &SemVer) -> bool {
        let Some(versions) = self.packages.get_mut(id) else {
            return false;
        };
        let before = versions.len();
        versions.retain(|p| &p.version != version);
        let removed = versions.len() < before;
        if versions.is_empty() {
            self.packages.remove(id);
        }
        removed
    }

    /// Returns the number of distinct package IDs in the index.
    #[must_use]
    pub fn package_count(&self) -> usize {
        self.packages.len()
    }

    /// Returns the total number of indexed release versions across all packages.
    #[must_use]
    pub fn total_version_count(&self) -> usize {
        self.packages.values().map(Vec::len).sum()
    }

    /// Returns all indexed versions of `id` in ascending SemVer order.
    #[must_use]
    pub fn get_versions(&self, id: &str) -> &[AssetPackage] {
        self.packages.get(id).map_or(&[], Vec::as_slice)
    }

    /// Returns a specific package release by ID and exact version.
    #[must_use]
    pub fn get_package(&self, id: &str, version: &SemVer) -> Option<&AssetPackage> {
        self.packages
            .get(id)?
            .iter()
            .find(|p| &p.version == version)
    }

    /// Returns the highest version of `id` (optionally including pre-releases).
    #[must_use]
    pub fn latest(&self, id: &str, include_pre_release: bool) -> Option<&AssetPackage> {
        self.packages
            .get(id)?
            .iter()
            .rev()
            .find(|p| include_pre_release || !p.version.is_pre_release())
    }

    /// Returns the highest version of `id` matching `req`.
    #[must_use]
    pub fn find_best_match(
        &self,
        id: &str,
        req: &VersionReq,
        include_pre_release: bool,
    ) -> Option<&AssetPackage> {
        self.packages.get(id)?.iter().rev().find(|p| {
            (include_pre_release || !p.version.is_pre_release()) && req.matches(&p.version)
        })
    }

    /// Searches the index and returns the latest matching version for each package ID.
    #[must_use]
    pub fn search(&self, filter: &IndexFilter) -> Vec<&AssetPackage> {
        self.packages
            .values()
            .filter_map(|versions| versions.iter().rev().find(|pkg| filter.matches(pkg)))
            .collect()
    }

    /// Searches the index and returns every matching release version (newest first per package).
    #[must_use]
    pub fn search_all_versions(&self, filter: &IndexFilter) -> Vec<&AssetPackage> {
        let mut results = Vec::new();
        for versions in self.packages.values() {
            for pkg in versions.iter().rev() {
                if filter.matches(pkg) {
                    results.push(pkg);
                }
            }
        }
        results
    }

    /// Resolves root requirements and their transitive dependencies in topological order.
    ///
    /// Dependencies appear before the packages that depend on them. If an installed
    /// version already satisfies a requirement, that version is preferred to avoid
    /// unnecessary upgrades.
    pub fn resolve<'a>(
        &'a self,
        roots: &[(String, VersionReq)],
        installed: &'a BTreeMap<String, SemVer>,
        include_optional: bool,
        include_pre_release: bool,
    ) -> Result<Vec<&'a AssetPackage>, IndexError> {
        let mut ctx = ResolveContext {
            index: self,
            installed,
            include_optional,
            include_pre_release,
            visiting: Vec::new(),
            resolved: BTreeMap::new(),
            order: Vec::new(),
        };

        for (id, req) in roots {
            ctx.visit(id, req, "<root>")?;
        }

        Ok(ctx
            .order
            .into_iter()
            .filter_map(|id| ctx.resolved.get(&id).copied())
            .collect())
    }

    /// Builds a topologically ordered [`InstallPlan`] for the requested roots.
    pub fn build_install_plan(
        &self,
        roots: &[(String, VersionReq)],
        installed: &BTreeMap<String, SemVer>,
        include_optional: bool,
        include_pre_release: bool,
    ) -> Result<InstallPlan, IndexError> {
        let resolved = self.resolve(roots, installed, include_optional, include_pre_release)?;
        let direct_ids: BTreeSet<&str> = roots.iter().map(|(id, _)| id.as_str()).collect();

        let mut steps = Vec::with_capacity(resolved.len());
        let mut total_download_bytes = 0_u64;

        for pkg in resolved {
            let is_direct = direct_ids.contains(pkg.id.as_str());
            let action = match installed.get(&pkg.id) {
                Some(current) if current == &pkg.version => InstallAction::Skip {
                    id: pkg.id.clone(),
                    version: current.clone(),
                },
                Some(current) => {
                    total_download_bytes = total_download_bytes.saturating_add(pkg.size_bytes);
                    InstallAction::Upgrade {
                        from: current.clone(),
                        package: pkg.clone(),
                    }
                }
                None => {
                    total_download_bytes = total_download_bytes.saturating_add(pkg.size_bytes);
                    InstallAction::Install {
                        package: pkg.clone(),
                    }
                }
            };
            steps.push(InstallStep { action, is_direct });
        }

        Ok(InstallPlan {
            steps,
            total_download_bytes,
        })
    }

    /// Serializes the entire index to pretty-printed JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes an index from JSON.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let mut index: Self = serde_json::from_str(json)?;
        for versions in index.packages.values_mut() {
            versions.sort_by(|a, b| a.version.cmp(&b.version));
        }
        Ok(index)
    }
}

struct ResolveContext<'a> {
    index: &'a AssetStoreIndex,
    installed: &'a BTreeMap<String, SemVer>,
    include_optional: bool,
    include_pre_release: bool,
    visiting: Vec<String>,
    resolved: BTreeMap<String, &'a AssetPackage>,
    order: Vec<String>,
}

impl<'a> ResolveContext<'a> {
    fn visit(&mut self, id: &str, req: &VersionReq, required_by: &str) -> Result<(), IndexError> {
        if let Some(pos) = self.visiting.iter().position(|v| v == id) {
            let mut cycle = self.visiting[pos..].to_vec();
            cycle.push(id.to_owned());
            return Err(IndexError::CyclicDependency { cycle });
        }

        if let Some(existing) = self.resolved.get(id) {
            if !req.matches(&existing.version) {
                return Err(IndexError::VersionConflict {
                    id: id.to_owned(),
                    existing: existing.version.clone(),
                    required_by: required_by.to_owned(),
                    req: req.to_string(),
                });
            }
            return Ok(());
        }

        if !self.index.packages.contains_key(id) {
            return Err(IndexError::PackageNotFound { id: id.to_owned() });
        }

        // Prefer keeping an already-installed version when it satisfies the requirement.
        let selected = if let Some(inst_ver) = self.installed.get(id)
            && req.matches(inst_ver)
            && let Some(pkg) = self.index.get_package(id, inst_ver)
        {
            pkg
        } else {
            self.index
                .find_best_match(id, req, self.include_pre_release)
                .ok_or_else(|| IndexError::NoMatchingVersion {
                    id: id.to_owned(),
                    req: req.to_string(),
                })?
        };

        self.visiting.push(id.to_owned());
        for dep in &selected.dependencies {
            if dep.optional && !self.include_optional {
                continue;
            }
            self.visit(&dep.id, &dep.version_req, id)?;
        }
        self.visiting.pop();

        self.resolved.insert(id.to_owned(), selected);
        self.order.push(id.to_owned());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_pkg(
        id: &str,
        version: &str,
        category: AssetCategory,
        license: LicenseKind,
        size_bytes: u64,
        deps: Vec<PackageDependency>,
    ) -> AssetPackage {
        AssetPackage {
            id: id.to_owned(),
            name: format!("Package {id}"),
            version: version.parse().expect("valid semver"),
            category,
            license,
            description: format!("Assets for {id}"),
            author: "Cairn Studio".to_owned(),
            tags: vec!["core".to_owned()],
            size_bytes,
            checksum: None,
            dependencies: deps,
        }
    }

    #[test]
    fn semver_ordering_follows_spec() {
        let ordered = [
            "0.0.1-alpha",
            "0.0.1-alpha.1",
            "0.0.1-alpha.beta",
            "0.0.1-beta",
            "0.0.1-beta.2",
            "0.0.1-beta.11",
            "0.0.1-rc.1",
            "0.0.1",
            "0.1.0",
            "1.0.0-alpha",
            "1.0.0",
            "1.0.1",
            "2.0.0",
        ];
        let parsed: Vec<SemVer> = ordered.iter().map(|s| s.parse().expect("parse")).collect();
        for pair in parsed.windows(2) {
            assert!(pair[0] < pair[1], "expected {} < {}", pair[0], pair[1]);
        }
    }

    #[test]
    fn semver_parse_handles_v_prefix_and_build_metadata() {
        let v: SemVer = "v1.2.3-rc.1+build.42".parse().expect("parse");
        assert_eq!(v.major, 1);
        assert_eq!(v.minor, 2);
        assert_eq!(v.patch, 3);
        assert_eq!(v.pre_release.as_deref(), Some("rc.1"));
        assert_eq!(v.to_string(), "1.2.3-rc.1");
    }

    #[test]
    fn semver_rejects_invalid_inputs() {
        for bad in [
            "", "1.2", "1.2.3.4", "01.2.3", "1.2.3-", "1.2.3-01", "a.b.c",
        ] {
            assert!(bad.parse::<SemVer>().is_err(), "expected error for '{bad}'");
        }
    }

    #[test]
    fn version_req_caret_tilde_and_ranges() {
        let caret = VersionReq::parse("^1.2.3").expect("parse");
        assert!(caret.matches(&"1.2.3".parse().expect("v")));
        assert!(caret.matches(&"1.9.9".parse().expect("v")));
        assert!(!caret.matches(&"1.2.2".parse().expect("v")));
        assert!(!caret.matches(&"2.0.0".parse().expect("v")));
        assert!(!caret.matches(&"1.3.0-alpha.1".parse().expect("v")));

        let caret_zero = VersionReq::parse("^0.2.3").expect("parse");
        assert!(caret_zero.matches(&"0.2.9".parse().expect("v")));
        assert!(!caret_zero.matches(&"0.3.0".parse().expect("v")));

        let caret_patch = VersionReq::parse("^0.0.3").expect("parse");
        assert!(caret_patch.matches(&"0.0.3".parse().expect("v")));
        assert!(!caret_patch.matches(&"0.0.4".parse().expect("v")));

        let tilde = VersionReq::parse("~1.2.3").expect("parse");
        assert!(tilde.matches(&"1.2.9".parse().expect("v")));
        assert!(!tilde.matches(&"1.3.0".parse().expect("v")));

        let range = VersionReq::parse(">=1.0.0, <1.5.0").expect("parse");
        assert!(range.matches(&"1.0.0".parse().expect("v")));
        assert!(range.matches(&"1.4.9".parse().expect("v")));
        assert!(!range.matches(&"1.5.0".parse().expect("v")));
    }

    #[test]
    fn search_filters_by_category_license_query_and_prerelease() {
        let mut index = AssetStoreIndex::new();
        let mut trees = make_pkg(
            "nature.trees",
            "1.0.0",
            AssetCategory::Models,
            LicenseKind::Cc0,
            1000,
            vec![],
        );
        trees.tags.push("foliage".to_owned());
        index.insert(trees);
        index.insert(make_pkg(
            "nature.trees",
            "2.0.0-beta.1",
            AssetCategory::Models,
            LicenseKind::Cc0,
            1200,
            vec![],
        ));
        index.insert(make_pkg(
            "fx.water",
            "1.2.0",
            AssetCategory::Shaders,
            LicenseKind::Gpl3,
            500,
            vec![],
        ));
        index.insert(make_pkg(
            "ui.icons",
            "0.4.0",
            AssetCategory::Ui,
            LicenseKind::Mit,
            300,
            vec![],
        ));

        let models_filter = IndexFilter::new()
            .with_category(AssetCategory::Models)
            .with_license(LicenseFilter::PermissiveOnly)
            .with_tag("FOLIAGE");
        let hits = index.search(&models_filter);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "nature.trees");
        assert_eq!(hits[0].version, "1.0.0".parse().expect("v"));

        let pre_hits = index.search(&models_filter.with_pre_release(true));
        assert!(!pre_hits.is_empty());

        let no_copyleft = IndexFilter::new().with_license(LicenseFilter::ExcludeCopyleft);
        let ids: Vec<&str> = index
            .search(&no_copyleft)
            .iter()
            .map(|p| p.id.as_str())
            .collect();
        assert_eq!(ids, vec!["nature.trees", "ui.icons"]);

        let query = IndexFilter::new().with_query("water");
        let q_hits = index.search(&query);
        assert_eq!(q_hits.len(), 1);
        assert_eq!(q_hits[0].id, "fx.water");
    }

    #[test]
    fn install_plan_topological_order_and_upgrade_skip() {
        let mut index = AssetStoreIndex::new();
        index.insert(make_pkg(
            "base.textures",
            "1.0.0",
            AssetCategory::Textures,
            LicenseKind::Cc0,
            100,
            vec![],
        ));
        index.insert(make_pkg(
            "base.textures",
            "1.2.0",
            AssetCategory::Textures,
            LicenseKind::Cc0,
            120,
            vec![],
        ));
        index.insert(make_pkg(
            "env.shaders",
            "1.0.0",
            AssetCategory::Shaders,
            LicenseKind::Mit,
            200,
            vec![PackageDependency::required(
                "base.textures",
                VersionReq::parse("^1.0.0").expect("req"),
            )],
        ));
        index.insert(make_pkg(
            "scene.forest",
            "2.0.0",
            AssetCategory::Scenes,
            LicenseKind::CcBy4,
            500,
            vec![PackageDependency::required(
                "env.shaders",
                VersionReq::parse("^1.0.0").expect("req"),
            )],
        ));

        let mut installed = BTreeMap::new();
        // Already installed at a version satisfying ^1.0.0 -> should Skip.
        installed.insert("base.textures".to_owned(), "1.0.0".parse().expect("v"));
        // Outdated version of env.shaders -> not present, should Install.
        let roots = vec![(
            "scene.forest".to_owned(),
            VersionReq::parse("^2.0.0").expect("req"),
        )];
        let plan = index
            .build_install_plan(&roots, &installed, false, false)
            .expect("plan");

        let order: Vec<&str> = plan.steps.iter().map(InstallStep::package_id).collect();
        assert_eq!(order, vec!["base.textures", "env.shaders", "scene.forest"]);
        assert_eq!(plan.skip_count(), 1);
        assert_eq!(plan.install_count(), 2);
        assert_eq!(plan.upgrade_count(), 0);
        assert_eq!(plan.total_download_bytes, 700);
        assert!(!plan.steps[0].is_direct);
        assert!(!plan.steps[1].is_direct);
        assert!(plan.steps[2].is_direct);
    }

    #[test]
    fn resolver_detects_upgrade_conflict_and_cycle() {
        let mut index = AssetStoreIndex::new();
        index.insert(make_pkg(
            "lib.a",
            "1.0.0",
            AssetCategory::Scripts,
            LicenseKind::Mit,
            50,
            vec![],
        ));
        index.insert(make_pkg(
            "lib.a",
            "2.0.0",
            AssetCategory::Scripts,
            LicenseKind::Mit,
            60,
            vec![],
        ));
        index.insert(make_pkg(
            "app.x",
            "1.0.0",
            AssetCategory::Prefabs,
            LicenseKind::Mit,
            10,
            vec![PackageDependency::required(
                "lib.a",
                VersionReq::parse("^1.0.0").expect("req"),
            )],
        ));
        index.insert(make_pkg(
            "app.y",
            "1.0.0",
            AssetCategory::Prefabs,
            LicenseKind::Mit,
            10,
            vec![PackageDependency::required(
                "lib.a",
                VersionReq::parse("^2.0.0").expect("req"),
            )],
        ));

        let roots = vec![
            ("app.x".to_owned(), VersionReq::any()),
            ("app.y".to_owned(), VersionReq::any()),
        ];
        let err = index
            .resolve(&roots, &BTreeMap::new(), false, false)
            .expect_err("conflict expected");
        assert!(matches!(err, IndexError::VersionConflict { id, .. } if id == "lib.a"));

        // Cycle test
        let mut cyclic = AssetStoreIndex::new();
        cyclic.insert(make_pkg(
            "p.one",
            "1.0.0",
            AssetCategory::Scripts,
            LicenseKind::Mit,
            10,
            vec![PackageDependency::required("p.two", VersionReq::any())],
        ));
        cyclic.insert(make_pkg(
            "p.two",
            "1.0.0",
            AssetCategory::Scripts,
            LicenseKind::Mit,
            10,
            vec![PackageDependency::required("p.one", VersionReq::any())],
        ));
        let err = cyclic
            .resolve(
                &[("p.one".to_owned(), VersionReq::any())],
                &BTreeMap::new(),
                false,
                false,
            )
            .expect_err("cycle expected");
        assert!(matches!(err, IndexError::CyclicDependency { .. }));
    }

    #[test]
    fn json_round_trip_preserves_index() {
        let mut index = AssetStoreIndex::new();
        index.insert(make_pkg(
            "audio.sfx",
            "1.2.3",
            AssetCategory::Audio,
            LicenseKind::CcBy4,
            4096,
            vec![PackageDependency::optional(
                "audio.reverb",
                VersionReq::parse("^0.5.0").expect("req"),
            )],
        ));

        let json = index.to_json().expect("serialize");
        let restored = AssetStoreIndex::from_json(&json).expect("deserialize");
        assert_eq!(index, restored);
    }

    #[test]
    fn install_plan_records_upgrade_when_installed_too_old() {
        let mut index = AssetStoreIndex::new();
        index.insert(make_pkg(
            "core.mat",
            "1.0.0",
            AssetCategory::Materials,
            LicenseKind::Mit,
            100,
            vec![],
        ));
        index.insert(make_pkg(
            "core.mat",
            "2.1.0",
            AssetCategory::Materials,
            LicenseKind::Mit,
            250,
            vec![],
        ));

        let mut installed = BTreeMap::new();
        installed.insert("core.mat".to_owned(), "1.0.0".parse().expect("v"));

        let plan = index
            .build_install_plan(
                &[(
                    "core.mat".to_owned(),
                    VersionReq::parse("^2.0.0").expect("req"),
                )],
                &installed,
                false,
                false,
            )
            .expect("plan");

        assert_eq!(plan.upgrade_count(), 1);
        assert_eq!(plan.total_download_bytes, 250);
        assert!(matches!(
            &plan.steps[0].action,
            InstallAction::Upgrade { from, package }
                if from == &"1.0.0".parse().expect("v") && package.version == "2.1.0".parse().expect("v")
        ));
    }
}
