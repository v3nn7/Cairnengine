//! Mod manifest parsing, dependency/incompatibility validation, cycle detection,
//! and deterministic topological load-order resolution.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet};
use std::error::Error;
use std::fmt;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Default value helper for `ModManifest::enabled`.
fn default_true() -> bool {
    true
}

/// Errors produced while parsing, validating, or resolving mod manifests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModLoaderError {
    /// Failed to parse a manifest, version, or version requirement string.
    ParseError(String),
    /// Failed to read a manifest file from disk.
    IoError(String),
    /// A manifest failed structural validation.
    InvalidManifest {
        /// Identifier of the offending mod (may be empty if missing).
        id: String,
        /// Human-readable validation failure reason.
        reason: String,
    },
    /// Two or more manifests share the same mod identifier.
    DuplicateModId(String),
    /// A required dependency is missing or disabled.
    MissingDependency {
        /// Mod declaring the dependency.
        mod_id: String,
        /// Identifier of the missing or disabled dependency.
        dependency_id: String,
    },
    /// A dependency is present, but its version does not satisfy the requirement.
    VersionMismatch {
        /// Mod declaring the dependency.
        mod_id: String,
        /// Identifier of the dependency mod.
        dependency_id: String,
        /// Required version constraint string.
        required: String,
        /// Actual installed version.
        found: ModVersion,
    },
    /// Two enabled mods are mutually incompatible.
    IncompatibleMods {
        /// Mod declaring the incompatibility.
        mod_id: String,
        /// Conflicting mod identifier.
        incompatible_id: String,
        /// Optional explanation provided by the manifest.
        reason: Option<String>,
    },
    /// A dependency or load-order cycle was detected.
    /// Contains the cycle path starting and ending with the same mod ID.
    CycleDetected(Vec<String>),
}

impl fmt::Display for ModLoaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ParseError(msg) => write!(f, "mod parse error: {msg}"),
            Self::IoError(msg) => write!(f, "mod I/O error: {msg}"),
            Self::InvalidManifest { id, reason } => {
                write!(f, "invalid manifest for mod '{id}': {reason}")
            }
            Self::DuplicateModId(id) => write!(f, "duplicate mod id '{id}'"),
            Self::MissingDependency {
                mod_id,
                dependency_id,
            } => write!(
                f,
                "mod '{mod_id}' requires missing or disabled dependency '{dependency_id}'"
            ),
            Self::VersionMismatch {
                mod_id,
                dependency_id,
                required,
                found,
            } => write!(
                f,
                "mod '{mod_id}' requires '{dependency_id}' matching '{required}', found '{found}'"
            ),
            Self::IncompatibleMods {
                mod_id,
                incompatible_id,
                reason,
            } => match reason {
                Some(r) => write!(
                    f,
                    "mod '{mod_id}' is incompatible with '{incompatible_id}': {r}"
                ),
                None => write!(f, "mod '{mod_id}' is incompatible with '{incompatible_id}'"),
            },
            Self::CycleDetected(cycle) => {
                write!(f, "mod load-order cycle detected: {}", cycle.join(" -> "))
            }
        }
    }
}

impl Error for ModLoaderError {}

/// A semantic-style `major.minor.patch` version number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ModVersion {
    /// Major version (breaking changes).
    pub major: u32,
    /// Minor version (backwards-compatible features).
    pub minor: u32,
    /// Patch version (backwards-compatible fixes).
    pub patch: u32,
}

impl ModVersion {
    /// Creates a new `ModVersion`.
    #[must_use]
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Parses a version string in `major.minor.patch` (or shorthand `major.minor` / `major`) format.
    pub fn parse(input: &str) -> Result<Self, ModLoaderError> {
        let trimmed = input.trim();
        let trimmed = trimmed.strip_prefix('v').unwrap_or(trimmed);
        if trimmed.is_empty() {
            return Err(ModLoaderError::ParseError(
                "version string is empty".to_string(),
            ));
        }

        let parts: Vec<&str> = trimmed.split('.').collect();
        if parts.len() > 3 {
            return Err(ModLoaderError::ParseError(format!(
                "invalid version '{input}': expected major.minor.patch"
            )));
        }

        let parse_part = |s: &str| {
            s.parse::<u32>().map_err(|_| {
                ModLoaderError::ParseError(format!("invalid version component '{s}' in '{input}'"))
            })
        };

        let major = parse_part(parts[0])?;
        let minor = if parts.len() >= 2 {
            parse_part(parts[1])?
        } else {
            0
        };
        let patch = if parts.len() == 3 {
            parse_part(parts[2])?
        } else {
            0
        };

        Ok(Self {
            major,
            minor,
            patch,
        })
    }
}

impl fmt::Display for ModVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl Serialize for ModVersion {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for ModVersion {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

/// Comparison operator used in a single [`VersionClause`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VersionOp {
    Exact,
    Greater,
    GreaterEq,
    Less,
    LessEq,
    Caret,
    Tilde,
}

/// A single version constraint clause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct VersionClause {
    op: VersionOp,
    version: ModVersion,
}

impl VersionClause {
    fn matches(self, candidate: ModVersion) -> bool {
        match self.op {
            VersionOp::Exact => candidate == self.version,
            VersionOp::Greater => candidate > self.version,
            VersionOp::GreaterEq => candidate >= self.version,
            VersionOp::Less => candidate < self.version,
            VersionOp::LessEq => candidate <= self.version,
            VersionOp::Caret => {
                if candidate < self.version {
                    return false;
                }
                let upper = if self.version.major > 0 {
                    ModVersion::new(self.version.major.saturating_add(1), 0, 0)
                } else if self.version.minor > 0 {
                    ModVersion::new(0, self.version.minor.saturating_add(1), 0)
                } else {
                    ModVersion::new(0, 0, self.version.patch.saturating_add(1))
                };
                candidate < upper
            }
            VersionOp::Tilde => {
                if candidate < self.version {
                    return false;
                }
                let upper =
                    ModVersion::new(self.version.major, self.version.minor.saturating_add(1), 0);
                candidate < upper
            }
        }
    }
}

/// A version requirement expression such as `">=1.0.0, <2.0.0"`, `"^1.2.0"`, `"~0.5.1"`, or `"*"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionReq {
    raw: String,
    wildcard: bool,
    clauses: Vec<VersionClause>,
}

impl VersionReq {
    /// Parses a version requirement string.
    ///
    /// Supported forms:
    /// - `"*"` or `"any"` (matches every version)
    /// - `"1.2.3"` or `"=1.2.3"` (exact match)
    /// - `">1.2.3"`, `">=1.2.3"`, `"<1.2.3"`, `"<=1.2.3"`
    /// - `"^1.2.3"` (compatible with leftmost non-zero component)
    /// - `"~1.2.3"` (patch-level updates within the same major.minor)
    /// - Comma-separated conjunctions, e.g. `">=1.0.0, <2.0.0"`
    pub fn parse(input: &str) -> Result<Self, ModLoaderError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(ModLoaderError::ParseError(
                "version requirement is empty".to_string(),
            ));
        }

        if trimmed == "*" || trimmed.eq_ignore_ascii_case("any") {
            return Ok(Self {
                raw: trimmed.to_string(),
                wildcard: true,
                clauses: Vec::new(),
            });
        }

        let mut clauses = Vec::new();
        for part in trimmed.split(',') {
            let token = part.trim();
            if token.is_empty() {
                return Err(ModLoaderError::ParseError(format!(
                    "empty clause in version requirement '{input}'"
                )));
            }

            let (op, ver_str) = if let Some(rest) = token.strip_prefix(">=") {
                (VersionOp::GreaterEq, rest)
            } else if let Some(rest) = token.strip_prefix("<=") {
                (VersionOp::LessEq, rest)
            } else if let Some(rest) = token.strip_prefix('>') {
                (VersionOp::Greater, rest)
            } else if let Some(rest) = token.strip_prefix('<') {
                (VersionOp::Less, rest)
            } else if let Some(rest) = token.strip_prefix('^') {
                (VersionOp::Caret, rest)
            } else if let Some(rest) = token.strip_prefix('~') {
                (VersionOp::Tilde, rest)
            } else if let Some(rest) = token.strip_prefix('=') {
                (VersionOp::Exact, rest)
            } else {
                (VersionOp::Exact, token)
            };

            let version = ModVersion::parse(ver_str)?;
            clauses.push(VersionClause { op, version });
        }

        Ok(Self {
            raw: trimmed.to_string(),
            wildcard: false,
            clauses,
        })
    }

    /// Returns `true` if `candidate` satisfies all clauses in this requirement.
    #[must_use]
    pub fn matches(&self, candidate: ModVersion) -> bool {
        if self.wildcard {
            return true;
        }
        self.clauses.iter().all(|clause| clause.matches(candidate))
    }

    /// Returns the original requirement string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.raw
    }
}

impl fmt::Display for VersionReq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.raw)
    }
}

impl Serialize for VersionReq {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.raw)
    }
}

impl<'de> Deserialize<'de> for VersionReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

/// A declared dependency on another mod.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModDependency {
    /// Target mod identifier.
    pub id: String,
    /// Optional version requirement constraint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_req: Option<VersionReq>,
    /// If `true`, the dependency is not required to be installed; when present it still orders
    /// before the declaring mod and must match `version_req`.
    #[serde(default)]
    pub optional: bool,
}

impl ModDependency {
    /// Creates a required dependency on `id` with no version constraint.
    #[must_use]
    pub fn required(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            version_req: None,
            optional: false,
        }
    }

    /// Creates a required dependency on `id` with a version requirement.
    #[must_use]
    pub fn required_version(id: impl Into<String>, version_req: VersionReq) -> Self {
        Self {
            id: id.into(),
            version_req: Some(version_req),
            optional: false,
        }
    }

    /// Creates an optional dependency on `id`.
    #[must_use]
    pub fn optional(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            version_req: None,
            optional: true,
        }
    }
}

/// Declares an incompatibility with another mod (optionally restricted to a version range).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModIncompatibility {
    /// Conflicting mod identifier.
    pub id: String,
    /// Optional version range that triggers the conflict. When `None`, any version conflicts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_req: Option<VersionReq>,
    /// Optional explanation shown in error messages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl ModIncompatibility {
    /// Creates an incompatibility matching any version of `id`.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            version_req: None,
            reason: None,
        }
    }

    /// Attaches a human-readable reason for the incompatibility.
    #[must_use]
    pub fn with_reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = Some(reason.into());
        self
    }

    /// Restricts the incompatibility to versions matching `version_req`.
    #[must_use]
    pub fn with_version_req(mut self, version_req: VersionReq) -> Self {
        self.version_req = Some(version_req);
        self
    }

    /// Returns `true` if `candidate` falls inside the incompatible version range.
    #[must_use]
    pub fn conflicts_with(&self, candidate: ModVersion) -> bool {
        match &self.version_req {
            Some(req) => req.matches(candidate),
            None => true,
        }
    }
}

/// Parsed representation of a mod's manifest JSON file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModManifest {
    /// Unique identifier composed of ASCII alphanumeric characters, `-`, `_`, or `.`.
    pub id: String,
    /// Display name of the mod.
    pub name: String,
    /// Mod version.
    pub version: ModVersion,
    /// Optional list of author names.
    #[serde(default)]
    pub authors: Vec<String>,
    /// Optional short description.
    #[serde(default)]
    pub description: String,
    /// Optional relative entry-point script/library path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_point: Option<String>,
    /// Required and optional mod dependencies.
    #[serde(default)]
    pub dependencies: Vec<ModDependency>,
    /// Soft ordering hint: mod IDs that should load before this mod if enabled.
    #[serde(default)]
    pub load_after: Vec<String>,
    /// Soft ordering hint: mod IDs that should load after this mod if enabled.
    #[serde(default)]
    pub load_before: Vec<String>,
    /// Incompatible mods that cannot be enabled alongside this mod.
    #[serde(default)]
    pub incompatible_with: Vec<ModIncompatibility>,
    /// Tie-breaker priority used when multiple mods are ready to load.
    /// Higher values load earlier; ties break lexicographically by `id`.
    #[serde(default)]
    pub priority: i32,
    /// Whether the mod is enabled and should participate in loading.
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl ModManifest {
    /// Parses a `ModManifest` from a JSON string and validates its structure.
    pub fn from_json(json: &str) -> Result<Self, ModLoaderError> {
        let manifest: Self = serde_json::from_str(json)
            .map_err(|e| ModLoaderError::ParseError(format!("invalid mod manifest JSON: {e}")))?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Serializes this manifest to pretty-printed JSON.
    pub fn to_json(&self) -> Result<String, ModLoaderError> {
        serde_json::to_string_pretty(self)
            .map_err(|e| ModLoaderError::ParseError(format!("failed to serialize manifest: {e}")))
    }

    /// Loads, parses, and validates a `ModManifest` from disk.
    pub fn from_json_file(path: &Path) -> Result<Self, ModLoaderError> {
        let contents = fs::read_to_string(path).map_err(|e| {
            ModLoaderError::IoError(format!("failed to read '{}': {e}", path.display()))
        })?;
        Self::from_json(&contents)
    }

    /// Validates manifest fields without checking external mods.
    pub fn validate(&self) -> Result<(), ModLoaderError> {
        if !is_valid_mod_id(&self.id) {
            return Err(ModLoaderError::InvalidManifest {
                id: self.id.clone(),
                reason:
                    "id must be non-empty and contain only ASCII letters, digits, '-', '_', or '.'"
                        .to_string(),
            });
        }

        if self.name.trim().is_empty() {
            return Err(ModLoaderError::InvalidManifest {
                id: self.id.clone(),
                reason: "name must not be empty".to_string(),
            });
        }

        for dep in &self.dependencies {
            if !is_valid_mod_id(&dep.id) {
                return Err(ModLoaderError::InvalidManifest {
                    id: self.id.clone(),
                    reason: format!("invalid dependency id '{}'", dep.id),
                });
            }
            if dep.id == self.id {
                return Err(ModLoaderError::InvalidManifest {
                    id: self.id.clone(),
                    reason: "mod cannot depend on itself".to_string(),
                });
            }
        }

        for inc in &self.incompatible_with {
            if !is_valid_mod_id(&inc.id) {
                return Err(ModLoaderError::InvalidManifest {
                    id: self.id.clone(),
                    reason: format!("invalid incompatibility id '{}'", inc.id),
                });
            }
            if inc.id == self.id {
                return Err(ModLoaderError::InvalidManifest {
                    id: self.id.clone(),
                    reason: "mod cannot declare itself as incompatible".to_string(),
                });
            }
        }

        for target in &self.load_after {
            if target == &self.id {
                return Err(ModLoaderError::InvalidManifest {
                    id: self.id.clone(),
                    reason: "mod cannot specify itself in load_after".to_string(),
                });
            }
        }

        for target in &self.load_before {
            if target == &self.id {
                return Err(ModLoaderError::InvalidManifest {
                    id: self.id.clone(),
                    reason: "mod cannot specify itself in load_before".to_string(),
                });
            }
        }

        Ok(())
    }
}

/// Returns `true` if `id` is a valid non-empty mod identifier.
#[must_use]
pub fn is_valid_mod_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
}

/// A resolved mod entry with its position in the final load order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedMod {
    /// Mod identifier.
    pub id: String,
    /// Cloned mod manifest.
    pub manifest: ModManifest,
    /// Zero-based index in the resolved load order.
    pub load_index: usize,
}

/// The output of a successful topological load-order resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadPlan {
    /// Enabled mods sorted in valid, deterministic load order.
    pub ordered: Vec<ResolvedMod>,
    /// Identifiers of disabled mods excluded from the load plan.
    pub skipped_disabled: Vec<String>,
}

impl LoadPlan {
    /// Returns the ordered slice of mod IDs.
    #[must_use]
    pub fn ids(&self) -> Vec<&str> {
        self.ordered.iter().map(|m| m.id.as_str()).collect()
    }

    /// Looks up a resolved mod by identifier.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&ResolvedMod> {
        self.ordered.iter().find(|m| m.id == id)
    }

    /// Number of mods scheduled to load.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ordered.len()
    }

    /// Returns `true` if no enabled mods are scheduled to load.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ordered.is_empty()
    }
}

/// Non-fail-fast validation report describing all detected issues across a mod set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModReport {
    /// `true` when `issues` is empty.
    pub valid: bool,
    /// All validation, dependency, incompatibility, and cycle errors found.
    pub issues: Vec<ModLoaderError>,
    /// Missing or disabled optional dependencies as `(mod_id, dependency_id)` pairs.
    pub missing_optional: Vec<(String, String)>,
}

/// Priority-queue entry ordering higher priority first, then lexicographically smaller ID.
#[derive(Debug, Clone, Eq, PartialEq)]
struct ReadyMod {
    priority: i32,
    id: String,
}

impl Ord for ReadyMod {
    fn cmp(&self, other: &Self) -> Ordering {
        self.priority
            .cmp(&other.priority)
            .then_with(|| other.id.cmp(&self.id))
    }
}

impl PartialOrd for ReadyMod {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Builds the directed dependency graph (`edge u -> v` means `u` must load before `v`)
/// for the supplied map of enabled mods.
fn build_graph<'a>(
    enabled: &BTreeMap<&'a str, &'a ModManifest>,
) -> (
    BTreeMap<&'a str, BTreeSet<&'a str>>,
    BTreeMap<&'a str, usize>,
) {
    let mut adjacency: BTreeMap<&'a str, BTreeSet<&'a str>> = BTreeMap::new();
    let mut in_degree: BTreeMap<&'a str, usize> = BTreeMap::new();

    for &id in enabled.keys() {
        adjacency.entry(id).or_default();
        in_degree.entry(id).or_insert(0);
    }

    let mut add_edge = |before: &'a str, after: &'a str| {
        if before == after {
            return;
        }
        if let (Some(b_key), Some(a_key)) = (
            enabled.get_key_value(before).map(|(&k, _)| k),
            enabled.get_key_value(after).map(|(&k, _)| k),
        ) && adjacency.entry(b_key).or_default().insert(a_key)
        {
            *in_degree.entry(a_key).or_insert(0) += 1;
        }
    };

    for (&id, manifest) in enabled {
        for dep in &manifest.dependencies {
            if enabled.contains_key(dep.id.as_str()) {
                add_edge(dep.id.as_str(), id);
            }
        }
        for after_id in &manifest.load_after {
            if enabled.contains_key(after_id.as_str()) {
                add_edge(after_id.as_str(), id);
            }
        }
        for before_id in &manifest.load_before {
            if enabled.contains_key(before_id.as_str()) {
                add_edge(id, before_id.as_str());
            }
        }
    }

    (adjacency, in_degree)
}

/// Finds a deterministic cycle path in `adjacency`, returning `None` if the graph is acyclic.
fn find_cycle_in_graph(adjacency: &BTreeMap<&str, BTreeSet<&str>>) -> Option<Vec<String>> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Color {
        White,
        Gray,
        Black,
    }

    let mut colors: HashMap<&str, Color> = adjacency.keys().map(|&k| (k, Color::White)).collect();
    let mut stack: Vec<&str> = Vec::new();

    fn dfs<'a>(
        node: &'a str,
        adjacency: &BTreeMap<&'a str, BTreeSet<&'a str>>,
        colors: &mut HashMap<&'a str, Color>,
        stack: &mut Vec<&'a str>,
    ) -> Option<Vec<String>> {
        colors.insert(node, Color::Gray);
        stack.push(node);

        if let Some(neighbors) = adjacency.get(node) {
            for &next in neighbors {
                match colors.get(next).copied().unwrap_or(Color::White) {
                    Color::Gray => {
                        if let Some(start) = stack.iter().position(|&n| n == next) {
                            let mut cycle: Vec<String> =
                                stack[start..].iter().map(|&s| s.to_string()).collect();
                            cycle.push(next.to_string());
                            return Some(cycle);
                        }
                    }
                    Color::White => {
                        if let Some(cycle) = dfs(next, adjacency, colors, stack) {
                            return Some(cycle);
                        }
                    }
                    Color::Black => {}
                }
            }
        }

        stack.pop();
        colors.insert(node, Color::Black);
        None
    }

    for &node in adjacency.keys() {
        if colors.get(node).copied().unwrap_or(Color::White) == Color::White
            && let Some(cycle) = dfs(node, adjacency, &mut colors, &mut stack)
        {
            return Some(cycle);
        }
    }

    None
}

/// Checks a collection of manifests without stopping at the first error.
///
/// Validates individual manifests, detects duplicate IDs, checks required/optional dependencies
/// and version requirements, checks incompatibilities, and detects load-order cycles.
#[must_use]
pub fn check_mods(manifests: &[ModManifest]) -> ModReport {
    let mut issues = Vec::new();
    let mut missing_optional = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut enabled: BTreeMap<&str, &ModManifest> = BTreeMap::new();

    for manifest in manifests {
        if let Err(err) = manifest.validate() {
            issues.push(err);
            continue;
        }
        if !seen_ids.insert(manifest.id.as_str()) {
            issues.push(ModLoaderError::DuplicateModId(manifest.id.clone()));
            continue;
        }
        if manifest.enabled {
            enabled.insert(manifest.id.as_str(), manifest);
        }
    }

    for (&id, manifest) in &enabled {
        for dep in &manifest.dependencies {
            match enabled.get(dep.id.as_str()) {
                Some(target) => {
                    if let Some(req) = &dep.version_req
                        && !req.matches(target.version)
                    {
                        issues.push(ModLoaderError::VersionMismatch {
                            mod_id: id.to_string(),
                            dependency_id: dep.id.clone(),
                            required: req.to_string(),
                            found: target.version,
                        });
                    }
                }
                None => {
                    if dep.optional {
                        missing_optional.push((id.to_string(), dep.id.clone()));
                    } else {
                        issues.push(ModLoaderError::MissingDependency {
                            mod_id: id.to_string(),
                            dependency_id: dep.id.clone(),
                        });
                    }
                }
            }
        }

        for inc in &manifest.incompatible_with {
            if let Some(target) = enabled.get(inc.id.as_str())
                && inc.conflicts_with(target.version)
            {
                issues.push(ModLoaderError::IncompatibleMods {
                    mod_id: id.to_string(),
                    incompatible_id: inc.id.clone(),
                    reason: inc.reason.clone(),
                });
            }
        }
    }

    let (adjacency, _) = build_graph(&enabled);
    if let Some(cycle) = find_cycle_in_graph(&adjacency) {
        issues.push(ModLoaderError::CycleDetected(cycle));
    }

    ModReport {
        valid: issues.is_empty(),
        issues,
        missing_optional,
    }
}

/// Detects a dependency or load-order cycle among enabled manifests.
///
/// Returns `Some(cycle)` (with the repeated node at both ends) if a cycle exists,
/// or `None` if the graph is acyclic.
#[must_use]
pub fn detect_cycle(manifests: &[ModManifest]) -> Option<Vec<String>> {
    let mut enabled: BTreeMap<&str, &ModManifest> = BTreeMap::new();
    for manifest in manifests {
        if manifest.enabled {
            enabled.entry(manifest.id.as_str()).or_insert(manifest);
        }
    }
    let (adjacency, _) = build_graph(&enabled);
    find_cycle_in_graph(&adjacency)
}

/// Validates all manifests and computes a deterministic topological load order.
///
/// Disabled mods are excluded from dependency resolution and listed in
/// [`LoadPlan::skipped_disabled`]. When multiple mods are ready to load simultaneously,
/// higher [`ModManifest::priority`] loads first; ties break lexicographically by `id`.
pub fn resolve_load_order(manifests: &[ModManifest]) -> Result<LoadPlan, ModLoaderError> {
    let mut seen_ids = HashSet::new();
    let mut enabled: BTreeMap<&str, &ModManifest> = BTreeMap::new();
    let mut skipped_disabled = Vec::new();

    for manifest in manifests {
        manifest.validate()?;
        if !seen_ids.insert(manifest.id.as_str()) {
            return Err(ModLoaderError::DuplicateModId(manifest.id.clone()));
        }
        if manifest.enabled {
            enabled.insert(manifest.id.as_str(), manifest);
        } else {
            skipped_disabled.push(manifest.id.clone());
        }
    }
    skipped_disabled.sort();

    // Verify dependencies and version requirements.
    for (&id, manifest) in &enabled {
        for dep in &manifest.dependencies {
            match enabled.get(dep.id.as_str()) {
                Some(target) => {
                    if let Some(req) = &dep.version_req
                        && !req.matches(target.version)
                    {
                        return Err(ModLoaderError::VersionMismatch {
                            mod_id: id.to_string(),
                            dependency_id: dep.id.clone(),
                            required: req.to_string(),
                            found: target.version,
                        });
                    }
                }
                None if !dep.optional => {
                    return Err(ModLoaderError::MissingDependency {
                        mod_id: id.to_string(),
                        dependency_id: dep.id.clone(),
                    });
                }
                None => {}
            }
        }
    }

    // Verify incompatibilities.
    for (&id, manifest) in &enabled {
        for inc in &manifest.incompatible_with {
            if let Some(target) = enabled.get(inc.id.as_str())
                && inc.conflicts_with(target.version)
            {
                return Err(ModLoaderError::IncompatibleMods {
                    mod_id: id.to_string(),
                    incompatible_id: inc.id.clone(),
                    reason: inc.reason.clone(),
                });
            }
        }
    }

    let (adjacency, mut in_degree) = build_graph(&enabled);

    let mut ready = BinaryHeap::new();
    for (&id, &deg) in &in_degree {
        if deg == 0 {
            ready.push(ReadyMod {
                priority: enabled[id].priority,
                id: id.to_string(),
            });
        }
    }

    let mut ordered = Vec::with_capacity(enabled.len());
    while let Some(next) = ready.pop() {
        let manifest = enabled[next.id.as_str()];
        let load_index = ordered.len();
        ordered.push(ResolvedMod {
            id: next.id.clone(),
            manifest: manifest.clone(),
            load_index,
        });

        if let Some(neighbors) = adjacency.get(next.id.as_str()) {
            for &neighbor in neighbors {
                if let Some(deg) = in_degree.get_mut(neighbor) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        ready.push(ReadyMod {
                            priority: enabled[neighbor].priority,
                            id: neighbor.to_string(),
                        });
                    }
                }
            }
        }
    }

    if ordered.len() != enabled.len() {
        let cycle = find_cycle_in_graph(&adjacency).unwrap_or_default();
        return Err(ModLoaderError::CycleDetected(cycle));
    }

    Ok(LoadPlan {
        ordered,
        skipped_disabled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_mod(id: &str, version: (u32, u32, u32)) -> ModManifest {
        ModManifest {
            id: id.to_string(),
            name: format!("Mod {id}"),
            version: ModVersion::new(version.0, version.1, version.2),
            authors: Vec::new(),
            description: String::new(),
            entry_point: None,
            dependencies: Vec::new(),
            load_after: Vec::new(),
            load_before: Vec::new(),
            incompatible_with: Vec::new(),
            priority: 0,
            enabled: true,
        }
    }

    #[test]
    fn parse_version_and_requirements() {
        assert_eq!(
            ModVersion::parse("1.2.3").unwrap(),
            ModVersion::new(1, 2, 3)
        );
        assert_eq!(ModVersion::parse("v2.4").unwrap(), ModVersion::new(2, 4, 0));
        assert_eq!(ModVersion::parse("3").unwrap(), ModVersion::new(3, 0, 0));
        assert!(ModVersion::parse("").is_err());
        assert!(ModVersion::parse("1.2.3.4").is_err());
        assert!(ModVersion::parse("1.x.3").is_err());

        let any = VersionReq::parse("*").unwrap();
        assert!(any.matches(ModVersion::new(0, 0, 1)));
        assert!(any.matches(ModVersion::new(99, 0, 0)));

        let range = VersionReq::parse(">=1.2.0, <2.0.0").unwrap();
        assert!(range.matches(ModVersion::new(1, 2, 0)));
        assert!(range.matches(ModVersion::new(1, 9, 9)));
        assert!(!range.matches(ModVersion::new(1, 1, 9)));
        assert!(!range.matches(ModVersion::new(2, 0, 0)));

        let caret = VersionReq::parse("^1.2.3").unwrap();
        assert!(caret.matches(ModVersion::new(1, 2, 3)));
        assert!(caret.matches(ModVersion::new(1, 9, 0)));
        assert!(!caret.matches(ModVersion::new(1, 2, 2)));
        assert!(!caret.matches(ModVersion::new(2, 0, 0)));

        let caret_zero = VersionReq::parse("^0.2.3").unwrap();
        assert!(caret_zero.matches(ModVersion::new(0, 2, 9)));
        assert!(!caret_zero.matches(ModVersion::new(0, 3, 0)));

        let tilde = VersionReq::parse("~1.2.3").unwrap();
        assert!(tilde.matches(ModVersion::new(1, 2, 3)));
        assert!(tilde.matches(ModVersion::new(1, 2, 9)));
        assert!(!tilde.matches(ModVersion::new(1, 3, 0)));
    }

    #[test]
    fn manifest_json_roundtrip_and_validation() {
        let json = r#"{
            "id": "core.weapons",
            "name": "Core Weapons Pack",
            "version": "1.4.2",
            "authors": ["Cairn Team"],
            "description": "Adds base weapon definitions.",
            "entry_point": "weapons.wasm",
            "dependencies": [
                { "id": "core.base", "version_req": ">=1.0.0" },
                { "id": "opt.sounds", "optional": true }
            ],
            "load_after": ["core.items"],
            "load_before": ["patch.balance"],
            "incompatible_with": [
                { "id": "legacy.weapons", "reason": "replaces same registry" }
            ],
            "priority": 10
        }"#;

        let manifest = ModManifest::from_json(json).unwrap();
        assert_eq!(manifest.id, "core.weapons");
        assert_eq!(manifest.version, ModVersion::new(1, 4, 2));
        assert!(manifest.enabled);
        assert_eq!(manifest.dependencies.len(), 2);
        assert!(manifest.dependencies[1].optional);

        let serialized = manifest.to_json().unwrap();
        let reparsed = ModManifest::from_json(&serialized).unwrap();
        assert_eq!(manifest, reparsed);
    }

    #[test]
    fn manifest_rejects_invalid_id_and_self_refs() {
        let mut m = make_mod("bad id!", (1, 0, 0));
        assert!(matches!(
            m.validate(),
            Err(ModLoaderError::InvalidManifest { .. })
        ));

        m = make_mod("self_dep", (1, 0, 0));
        m.dependencies.push(ModDependency::required("self_dep"));
        assert!(matches!(
            m.validate(),
            Err(ModLoaderError::InvalidManifest { .. })
        ));

        m = make_mod("self_inc", (1, 0, 0));
        m.incompatible_with
            .push(ModIncompatibility::new("self_inc"));
        assert!(matches!(
            m.validate(),
            Err(ModLoaderError::InvalidManifest { .. })
        ));

        m = make_mod("self_after", (1, 0, 0));
        m.load_after.push("self_after".to_string());
        assert!(matches!(
            m.validate(),
            Err(ModLoaderError::InvalidManifest { .. })
        ));
    }

    #[test]
    fn topological_order_with_deps_hints_and_priority() {
        let mut base = make_mod("base", (1, 0, 0));
        base.priority = 100;

        let mut mod_a = make_mod("mod_a", (1, 0, 0));
        mod_a.dependencies.push(ModDependency::required("base"));
        mod_a.priority = 5;

        let mut mod_b = make_mod("mod_b", (1, 0, 0));
        mod_b.dependencies.push(ModDependency::required("base"));
        mod_b.priority = 10;

        let mut patch = make_mod("patch", (1, 0, 0));
        patch.load_after.push("mod_a".to_string());
        patch.load_after.push("mod_b".to_string());

        let mut disabled = make_mod("disabled_mod", (1, 0, 0));
        disabled.enabled = false;
        disabled
            .dependencies
            .push(ModDependency::required("nonexistent"));

        let plan = resolve_load_order(&[patch, mod_a, disabled, mod_b, base]).unwrap();
        assert_eq!(plan.ids(), vec!["base", "mod_b", "mod_a", "patch"]);
        assert_eq!(plan.skipped_disabled, vec!["disabled_mod"]);
        assert_eq!(plan.len(), 4);
        assert_eq!(plan.get("mod_b").unwrap().load_index, 1);
    }

    #[test]
    fn load_before_orders_correctly() {
        let mut early = make_mod("early", (1, 0, 0));
        early.load_before.push("late".to_string());
        early.priority = -10;

        let mut late = make_mod("late", (1, 0, 0));
        late.priority = 100;

        let plan = resolve_load_order(&[late, early]).unwrap();
        assert_eq!(plan.ids(), vec!["early", "late"]);
    }

    #[test]
    fn missing_dependency_and_optional_dependency() {
        let mut consumer = make_mod("consumer", (1, 0, 0));
        consumer
            .dependencies
            .push(ModDependency::required("missing_core"));
        consumer
            .dependencies
            .push(ModDependency::optional("missing_opt"));

        let err = resolve_load_order(&[consumer.clone()]).unwrap_err();
        assert_eq!(
            err,
            ModLoaderError::MissingDependency {
                mod_id: "consumer".to_string(),
                dependency_id: "missing_core".to_string(),
            }
        );

        let report = check_mods(&[consumer]);
        assert!(!report.valid);
        assert_eq!(report.issues.len(), 1);
        assert_eq!(
            report.missing_optional,
            vec![("consumer".to_string(), "missing_opt".to_string())]
        );
    }

    #[test]
    fn version_mismatch_error() {
        let lib = make_mod("lib", (1, 0, 0));
        let mut app = make_mod("app", (1, 0, 0));
        app.dependencies.push(ModDependency::required_version(
            "lib",
            VersionReq::parse(">=2.0.0").unwrap(),
        ));

        let err = resolve_load_order(&[lib, app]).unwrap_err();
        assert_eq!(
            err,
            ModLoaderError::VersionMismatch {
                mod_id: "app".to_string(),
                dependency_id: "lib".to_string(),
                required: ">=2.0.0".to_string(),
                found: ModVersion::new(1, 0, 0),
            }
        );
    }

    #[test]
    fn incompatibility_check_respects_version_range() {
        let old_other = make_mod("other", (1, 0, 0));
        let new_other = make_mod("other", (2, 0, 0));

        let mut mod_a = make_mod("mod_a", (1, 0, 0));
        mod_a.incompatible_with.push(
            ModIncompatibility::new("other")
                .with_version_req(VersionReq::parse("<2.0.0").unwrap())
                .with_reason("fixed in v2"),
        );

        let err = resolve_load_order(&[mod_a.clone(), old_other]).unwrap_err();
        assert_eq!(
            err,
            ModLoaderError::IncompatibleMods {
                mod_id: "mod_a".to_string(),
                incompatible_id: "other".to_string(),
                reason: Some("fixed in v2".to_string()),
            }
        );

        let plan = resolve_load_order(&[mod_a, new_other]).unwrap();
        assert_eq!(plan.len(), 2);
    }

    #[test]
    fn duplicate_mod_id_rejected() {
        let a = make_mod("dup", (1, 0, 0));
        let b = make_mod("dup", (2, 0, 0));
        assert_eq!(
            resolve_load_order(&[a, b]).unwrap_err(),
            ModLoaderError::DuplicateModId("dup".to_string())
        );
    }

    #[test]
    fn cycle_detection_reports_exact_cycle() {
        let mut a = make_mod("a", (1, 0, 0));
        a.dependencies.push(ModDependency::required("c"));

        let mut b = make_mod("b", (1, 0, 0));
        b.dependencies.push(ModDependency::required("a"));

        let mut c = make_mod("c", (1, 0, 0));
        c.dependencies.push(ModDependency::required("b"));

        let mods = [a, b, c];
        let cycle = detect_cycle(&mods).unwrap();
        assert_eq!(cycle.first(), cycle.last());
        assert_eq!(cycle.len(), 4);

        let err = resolve_load_order(&mods).unwrap_err();
        assert_eq!(err, ModLoaderError::CycleDetected(cycle));
    }

    #[test]
    fn check_mods_aggregates_multiple_issues() {
        let mut a = make_mod("a", (1, 0, 0));
        a.dependencies.push(ModDependency::required("missing"));
        a.incompatible_with.push(ModIncompatibility::new("b"));
        a.load_after.push("b".to_string());

        let mut b = make_mod("b", (1, 0, 0));
        b.load_after.push("a".to_string());

        let report = check_mods(&[a, b]);
        assert!(!report.valid);
        assert!(
            report
                .issues
                .iter()
                .any(|e| matches!(e, ModLoaderError::MissingDependency { .. }))
        );
        assert!(
            report
                .issues
                .iter()
                .any(|e| matches!(e, ModLoaderError::IncompatibleMods { .. }))
        );
        assert!(
            report
                .issues
                .iter()
                .any(|e| matches!(e, ModLoaderError::CycleDetected(_)))
        );
    }
}
