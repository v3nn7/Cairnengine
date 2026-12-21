//! GUID-to-path asset database with extension indexing, rename tracking,
//! and a reverse dependency graph.
//!
//! All paths are normalized to forward slashes with redundant separators and
//! leading `./` prefixes removed. Extensions are stored lowercase without a
//! leading dot.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A 128-bit globally unique identifier for an asset.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct AssetGuid(pub u128);

impl AssetGuid {
    /// The nil (all-zero) GUID.
    pub const NIL: Self = Self(0);

    /// Creates a new [`AssetGuid`] from a raw 128-bit value.
    #[must_use]
    pub const fn new(raw: u128) -> Self {
        Self(raw)
    }

    /// Returns the underlying 128-bit value.
    #[must_use]
    pub const fn as_u128(self) -> u128 {
        self.0
    }

    /// Returns `true` if this GUID is [`AssetGuid::NIL`].
    #[must_use]
    pub const fn is_nil(self) -> bool {
        self.0 == 0
    }

    /// Parses a GUID from a 32-character hex string, optionally containing hyphens
    /// (such as canonical `8-4-4-4-12` UUID formatting).
    pub fn from_hex(input: &str) -> Result<Self, AssetDbError> {
        let filtered: String = input.trim().chars().filter(|c| *c != '-').collect();
        if filtered.len() != 32 || !filtered.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(AssetDbError::InvalidGuid(input.to_string()));
        }
        u128::from_str_radix(&filtered, 16)
            .map(Self)
            .map_err(|_| AssetDbError::InvalidGuid(input.to_string()))
    }

    /// Formats the GUID as a 32-character lowercase hexadecimal string.
    #[must_use]
    pub fn to_hex(self) -> String {
        format!("{:032x}", self.0)
    }

    /// Formats the GUID as a canonical hyphenated `8-4-4-4-12` lowercase UUID string.
    #[must_use]
    pub fn to_uuid_string(self) -> String {
        let hex = self.to_hex();
        format!(
            "{}-{}-{}-{}-{}",
            &hex[0..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..32]
        )
    }
}

impl From<u128> for AssetGuid {
    fn from(value: u128) -> Self {
        Self(value)
    }
}

impl fmt::Debug for AssetGuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AssetGuid({})", self.to_uuid_string())
    }
}

impl fmt::Display for AssetGuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_uuid_string())
    }
}

impl Serialize for AssetGuid {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_uuid_string())
    }
}

impl<'de> Deserialize<'de> for AssetGuid {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        AssetGuid::from_hex(&s).map_err(serde::de::Error::custom)
    }
}

/// Errors produced by [`AssetDatabase`] operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssetDbError {
    /// The requested asset GUID does not exist in the database.
    NotFound(AssetGuid),
    /// An asset with the same GUID is already registered.
    DuplicateGuid(AssetGuid),
    /// Another asset is already registered at the given normalized path.
    DuplicatePath(String),
    /// A GUID string could not be parsed.
    InvalidGuid(String),
    /// An empty path was supplied.
    EmptyPath,
    /// A dependency edge is invalid (for example, a self-dependency).
    InvalidDependency {
        source: AssetGuid,
        target: AssetGuid,
    },
    /// JSON serialization or deserialization failed.
    Serialization(String),
}

impl fmt::Display for AssetDbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(guid) => write!(f, "asset not found: {guid}"),
            Self::DuplicateGuid(guid) => write!(f, "duplicate asset guid: {guid}"),
            Self::DuplicatePath(path) => write!(f, "path already registered: {path}"),
            Self::InvalidGuid(raw) => write!(f, "invalid asset guid: {raw}"),
            Self::EmptyPath => f.write_str("asset path must not be empty"),
            Self::InvalidDependency { source, target } => {
                write!(f, "invalid dependency from {source} to {target}")
            }
            Self::Serialization(msg) => write!(f, "serialization error: {msg}"),
        }
    }
}

impl std::error::Error for AssetDbError {}

/// Metadata record for a single registered asset.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetRecord {
    /// Stable unique identifier of the asset.
    pub guid: AssetGuid,
    /// Normalized asset path (forward slashes, no leading `./`).
    pub path: String,
    /// Lowercase file extension without a leading dot, or empty if none.
    pub extension: String,
    /// Direct forward dependencies referenced by this asset.
    pub dependencies: BTreeSet<AssetGuid>,
    /// Optional asset size in bytes.
    pub size_bytes: u64,
    /// Optional content hash for change detection.
    pub content_hash: Option<String>,
}

/// An entry in the database's rename audit log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameEvent {
    /// GUID of the renamed asset.
    pub guid: AssetGuid,
    /// Previous normalized path.
    pub old_path: String,
    /// New normalized path.
    pub new_path: String,
    /// Monotonically increasing sequence number for ordering renames.
    pub sequence: u64,
}

/// In-memory GUID-to-path asset database with extension indexing,
/// rename tracking, redirect resolution, and a reverse dependency graph.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AssetDatabase {
    assets: BTreeMap<AssetGuid, AssetRecord>,
    rename_history: Vec<RenameEvent>,
    next_rename_seq: u64,
    old_path_redirects: BTreeMap<String, AssetGuid>,

    #[serde(skip)]
    path_to_guid: BTreeMap<String, AssetGuid>,
    #[serde(skip)]
    ext_index: BTreeMap<String, BTreeSet<AssetGuid>>,
    #[serde(skip)]
    reverse_deps: BTreeMap<AssetGuid, BTreeSet<AssetGuid>>,
}

impl AssetDatabase {
    /// Creates an empty [`AssetDatabase`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the number of registered assets.
    #[must_use]
    pub fn len(&self) -> usize {
        self.assets.len()
    }

    /// Returns `true` if no assets are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.assets.is_empty()
    }

    /// Removes all assets, indices, redirects, and rename history.
    pub fn clear(&mut self) {
        self.assets.clear();
        self.rename_history.clear();
        self.next_rename_seq = 0;
        self.old_path_redirects.clear();
        self.path_to_guid.clear();
        self.ext_index.clear();
        self.reverse_deps.clear();
    }

    /// Registers a new asset with default metadata.
    pub fn register(
        &mut self,
        guid: AssetGuid,
        path: impl AsRef<str>,
    ) -> Result<&AssetRecord, AssetDbError> {
        self.register_with_metadata(guid, path, 0, None)
    }

    /// Registers a new asset with explicit size and content hash metadata.
    pub fn register_with_metadata(
        &mut self,
        guid: AssetGuid,
        path: impl AsRef<str>,
        size_bytes: u64,
        content_hash: Option<String>,
    ) -> Result<&AssetRecord, AssetDbError> {
        let normalized = normalize_path(path.as_ref());
        if normalized.is_empty() {
            return Err(AssetDbError::EmptyPath);
        }
        if self.assets.contains_key(&guid) {
            return Err(AssetDbError::DuplicateGuid(guid));
        }
        if self.path_to_guid.contains_key(&normalized) {
            return Err(AssetDbError::DuplicatePath(normalized));
        }

        let extension = extract_extension(&normalized);
        self.old_path_redirects.remove(&normalized);
        self.path_to_guid.insert(normalized.clone(), guid);
        self.ext_index
            .entry(extension.clone())
            .or_default()
            .insert(guid);

        let record = AssetRecord {
            guid,
            path: normalized,
            extension,
            dependencies: BTreeSet::new(),
            size_bytes,
            content_hash,
        };
        self.assets.insert(guid, record);
        Ok(self.assets.get(&guid).expect("just inserted asset"))
    }

    /// Inserts an asset if its GUID is unknown, or renames it if it already exists
    /// at a different path.
    pub fn upsert(&mut self, guid: AssetGuid, path: impl AsRef<str>) -> Result<(), AssetDbError> {
        if self.assets.contains_key(&guid) {
            let _ = self.rename(guid, path)?;
        } else {
            let _ = self.register(guid, path)?;
        }
        Ok(())
    }

    /// Removes an asset and cleans up all secondary indices, dependency links,
    /// and redirects referencing it.
    pub fn remove(&mut self, guid: AssetGuid) -> Option<AssetRecord> {
        let record = self.assets.remove(&guid)?;

        self.path_to_guid.remove(&record.path);
        self.remove_from_ext_index(&record.extension, guid);

        for target in &record.dependencies {
            if let Some(dependents) = self.reverse_deps.get_mut(target) {
                dependents.remove(&guid);
                if dependents.is_empty() {
                    self.reverse_deps.remove(target);
                }
            }
        }

        if let Some(dependents) = self.reverse_deps.remove(&guid) {
            for dep_guid in dependents {
                if let Some(dep_record) = self.assets.get_mut(&dep_guid) {
                    dep_record.dependencies.remove(&guid);
                }
            }
        }

        self.old_path_redirects.retain(|_, target| *target != guid);
        Some(record)
    }

    /// Returns the asset record for `guid`, if registered.
    #[must_use]
    pub fn get(&self, guid: AssetGuid) -> Option<&AssetRecord> {
        self.assets.get(&guid)
    }

    /// Returns the asset record currently located at `path`, if any.
    #[must_use]
    pub fn get_by_path(&self, path: impl AsRef<str>) -> Option<&AssetRecord> {
        let guid = self.guid_for_path(path)?;
        self.assets.get(&guid)
    }

    /// Looks up the GUID currently mapped to `path`.
    #[must_use]
    pub fn guid_for_path(&self, path: impl AsRef<str>) -> Option<AssetGuid> {
        let normalized = normalize_path(path.as_ref());
        self.path_to_guid.get(&normalized).copied()
    }

    /// Looks up the current path for `guid`.
    #[must_use]
    pub fn path_for_guid(&self, guid: AssetGuid) -> Option<&str> {
        self.assets.get(&guid).map(|r| r.path.as_str())
    }

    /// Resolves `path` to a GUID using current paths first, then falling back
    /// to historical rename redirects.
    #[must_use]
    pub fn resolve_path_or_redirect(&self, path: impl AsRef<str>) -> Option<AssetGuid> {
        let normalized = normalize_path(path.as_ref());
        self.path_to_guid
            .get(&normalized)
            .copied()
            .or_else(|| self.old_path_redirects.get(&normalized).copied())
    }

    /// Returns `true` if `guid` is registered.
    #[must_use]
    pub fn contains_guid(&self, guid: AssetGuid) -> bool {
        self.assets.contains_key(&guid)
    }

    /// Returns `true` if an asset is currently registered at `path`.
    #[must_use]
    pub fn contains_path(&self, path: impl AsRef<str>) -> bool {
        self.guid_for_path(path).is_some()
    }

    /// Iterates over all registered asset records ordered by GUID.
    pub fn all_assets(&self) -> impl Iterator<Item = &AssetRecord> {
        self.assets.values()
    }

    /// Returns all GUIDs whose asset extension matches `ext`
    /// (case-insensitive, leading dot optional).
    #[must_use]
    pub fn guids_by_extension(&self, ext: impl AsRef<str>) -> Vec<AssetGuid> {
        let key = normalize_extension(ext.as_ref());
        self.ext_index
            .get(&key)
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default()
    }

    /// Returns all asset records whose extension matches `ext`.
    #[must_use]
    pub fn assets_by_extension(&self, ext: impl AsRef<str>) -> Vec<&AssetRecord> {
        let key = normalize_extension(ext.as_ref());
        self.ext_index
            .get(&key)
            .map(|set| set.iter().filter_map(|g| self.assets.get(g)).collect())
            .unwrap_or_default()
    }

    /// Returns a map from normalized extension to the number of assets with it.
    #[must_use]
    pub fn extension_counts(&self) -> BTreeMap<String, usize> {
        self.ext_index
            .iter()
            .map(|(ext, set)| (ext.clone(), set.len()))
            .collect()
    }

    /// Renames an asset identified by `guid` to `new_path`, updating extension
    /// and path indices and recording a [`RenameEvent`] + redirect.
    ///
    /// Renaming an asset to its own current normalized path is a no-op that
    /// returns an event without adding duplicate history or a self-redirect.
    pub fn rename(
        &mut self,
        guid: AssetGuid,
        new_path: impl AsRef<str>,
    ) -> Result<RenameEvent, AssetDbError> {
        let normalized_new = normalize_path(new_path.as_ref());
        if normalized_new.is_empty() {
            return Err(AssetDbError::EmptyPath);
        }

        let old_path = self
            .assets
            .get(&guid)
            .map(|r| r.path.clone())
            .ok_or(AssetDbError::NotFound(guid))?;

        if old_path == normalized_new {
            return Ok(RenameEvent {
                guid,
                old_path,
                new_path: normalized_new,
                sequence: self.next_rename_seq,
            });
        }

        if let Some(&occupant) = self.path_to_guid.get(&normalized_new)
            && occupant != guid
        {
            return Err(AssetDbError::DuplicatePath(normalized_new));
        }

        let new_ext = extract_extension(&normalized_new);
        let old_ext = {
            let record = self.assets.get_mut(&guid).expect("checked asset exists");
            let prev_ext = std::mem::replace(&mut record.extension, new_ext.clone());
            record.path = normalized_new.clone();
            prev_ext
        };

        self.path_to_guid.remove(&old_path);
        self.path_to_guid.insert(normalized_new.clone(), guid);

        if old_ext != new_ext {
            self.remove_from_ext_index(&old_ext, guid);
            self.ext_index.entry(new_ext).or_default().insert(guid);
        }

        self.old_path_redirects.remove(&normalized_new);
        self.old_path_redirects.insert(old_path.clone(), guid);

        let sequence = self.next_rename_seq;
        self.next_rename_seq += 1;
        let event = RenameEvent {
            guid,
            old_path,
            new_path: normalized_new,
            sequence,
        };
        self.rename_history.push(event.clone());
        Ok(event)
    }

    /// Renames the asset currently located at `old_path` to `new_path`.
    pub fn rename_by_path(
        &mut self,
        old_path: impl AsRef<str>,
        new_path: impl AsRef<str>,
    ) -> Result<RenameEvent, AssetDbError> {
        let normalized_old = normalize_path(old_path.as_ref());
        let guid = self
            .path_to_guid
            .get(&normalized_old)
            .copied()
            .ok_or(AssetDbError::NotFound(AssetGuid::NIL))?;
        self.rename(guid, new_path)
    }

    /// Returns the full chronological rename history.
    #[must_use]
    pub fn rename_history(&self) -> &[RenameEvent] {
        &self.rename_history
    }

    /// Returns all rename events associated with `guid`.
    #[must_use]
    pub fn rename_history_for(&self, guid: AssetGuid) -> Vec<&RenameEvent> {
        self.rename_history
            .iter()
            .filter(|e| e.guid == guid)
            .collect()
    }

    /// Replaces the direct dependencies of `source` with `targets`.
    ///
    /// Returns an error if `source` is unregistered or if `targets` contains
    /// `source` itself. Targets do not need to be registered yet, allowing
    /// tracking of missing or forward-referenced assets.
    pub fn set_dependencies(
        &mut self,
        source: AssetGuid,
        targets: impl IntoIterator<Item = AssetGuid>,
    ) -> Result<(), AssetDbError> {
        if !self.assets.contains_key(&source) {
            return Err(AssetDbError::NotFound(source));
        }

        let new_deps: BTreeSet<AssetGuid> = targets.into_iter().collect();
        if new_deps.contains(&source) {
            return Err(AssetDbError::InvalidDependency {
                source,
                target: source,
            });
        }

        let old_deps = {
            let record = self.assets.get_mut(&source).expect("checked asset exists");
            std::mem::replace(&mut record.dependencies, new_deps.clone())
        };

        for old_target in old_deps.difference(&new_deps) {
            if let Some(dependents) = self.reverse_deps.get_mut(old_target) {
                dependents.remove(&source);
                if dependents.is_empty() {
                    self.reverse_deps.remove(old_target);
                }
            }
        }

        for new_target in new_deps.difference(&old_deps) {
            self.reverse_deps
                .entry(*new_target)
                .or_default()
                .insert(source);
        }

        Ok(())
    }

    /// Adds a single direct dependency from `source` to `target`.
    ///
    /// Returns `Ok(true)` if the edge was newly added, or `Ok(false)` if it
    /// already existed.
    pub fn add_dependency(
        &mut self,
        source: AssetGuid,
        target: AssetGuid,
    ) -> Result<bool, AssetDbError> {
        if !self.assets.contains_key(&source) {
            return Err(AssetDbError::NotFound(source));
        }
        if source == target {
            return Err(AssetDbError::InvalidDependency { source, target });
        }

        let inserted = self
            .assets
            .get_mut(&source)
            .expect("checked asset exists")
            .dependencies
            .insert(target);

        if inserted {
            self.reverse_deps.entry(target).or_default().insert(source);
        }
        Ok(inserted)
    }

    /// Removes a single direct dependency from `source` to `target`.
    ///
    /// Returns `Ok(true)` if the edge existed and was removed.
    pub fn remove_dependency(
        &mut self,
        source: AssetGuid,
        target: AssetGuid,
    ) -> Result<bool, AssetDbError> {
        if !self.assets.contains_key(&source) {
            return Err(AssetDbError::NotFound(source));
        }

        let removed = self
            .assets
            .get_mut(&source)
            .expect("checked asset exists")
            .dependencies
            .remove(&target);

        if removed && let Some(dependents) = self.reverse_deps.get_mut(&target) {
            dependents.remove(&source);
            if dependents.is_empty() {
                self.reverse_deps.remove(&target);
            }
        }
        Ok(removed)
    }

    /// Returns the direct forward dependencies of `guid`.
    #[must_use]
    pub fn dependencies_of(&self, guid: AssetGuid) -> Vec<AssetGuid> {
        self.assets
            .get(&guid)
            .map(|r| r.dependencies.iter().copied().collect())
            .unwrap_or_default()
    }

    /// Returns the direct reverse dependents (assets that depend on `guid`).
    #[must_use]
    pub fn dependents_of(&self, guid: AssetGuid) -> Vec<AssetGuid> {
        self.reverse_deps
            .get(&guid)
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default()
    }

    /// Returns all transitive forward dependencies of `guid`, excluding `guid`
    /// itself. Safe in the presence of cycles.
    #[must_use]
    pub fn transitive_dependencies(&self, guid: AssetGuid) -> BTreeSet<AssetGuid> {
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::new();
        if let Some(record) = self.assets.get(&guid) {
            for &dep in &record.dependencies {
                if dep != guid && visited.insert(dep) {
                    queue.push_back(dep);
                }
            }
        }

        while let Some(current) = queue.pop_front() {
            if let Some(record) = self.assets.get(&current) {
                for &dep in &record.dependencies {
                    if dep != guid && visited.insert(dep) {
                        queue.push_back(dep);
                    }
                }
            }
        }
        visited
    }

    /// Returns all transitive reverse dependents of `guid`, excluding `guid`
    /// itself. Useful for impact analysis when modifying or removing an asset.
    #[must_use]
    pub fn transitive_dependents(&self, guid: AssetGuid) -> BTreeSet<AssetGuid> {
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::new();
        if let Some(dependents) = self.reverse_deps.get(&guid) {
            for &dep in dependents {
                if dep != guid && visited.insert(dep) {
                    queue.push_back(dep);
                }
            }
        }

        while let Some(current) = queue.pop_front() {
            if let Some(dependents) = self.reverse_deps.get(&current) {
                for &dep in dependents {
                    if dep != guid && visited.insert(dep) {
                        queue.push_back(dep);
                    }
                }
            }
        }
        visited
    }

    /// Returns `true` if adding a dependency `source -> target` would introduce
    /// a cycle in the dependency graph.
    #[must_use]
    pub fn would_create_cycle(&self, source: AssetGuid, target: AssetGuid) -> bool {
        if source == target {
            return true;
        }
        self.transitive_dependencies(target).contains(&source)
    }

    /// Returns all `(source, missing_target)` pairs where `source` depends on a
    /// GUID that is not currently registered.
    #[must_use]
    pub fn missing_dependencies(&self) -> Vec<(AssetGuid, AssetGuid)> {
        let mut missing = Vec::new();
        for (&source, record) in &self.assets {
            for &target in &record.dependencies {
                if !self.assets.contains_key(&target) {
                    missing.push((source, target));
                }
            }
        }
        missing
    }

    /// Returns all registered assets that have no incoming dependents.
    #[must_use]
    pub fn orphaned_assets(&self) -> Vec<AssetGuid> {
        self.assets
            .keys()
            .copied()
            .filter(|guid| {
                self.reverse_deps
                    .get(guid)
                    .is_none_or(|deps| deps.is_empty())
            })
            .collect()
    }

    /// Rebuilds all derived indices (`path_to_guid`, `ext_index`, `reverse_deps`)
    /// from the primary `assets` map.
    pub fn rebuild_indices(&mut self) {
        self.path_to_guid.clear();
        self.ext_index.clear();
        self.reverse_deps.clear();

        for (&guid, record) in &self.assets {
            self.path_to_guid.insert(record.path.clone(), guid);
            self.ext_index
                .entry(record.extension.clone())
                .or_default()
                .insert(guid);
            for &target in &record.dependencies {
                self.reverse_deps.entry(target).or_default().insert(guid);
            }
        }
    }

    /// Serializes the database to pretty-printed JSON.
    pub fn to_json_pretty(&self) -> Result<String, AssetDbError> {
        serde_json::to_string_pretty(self).map_err(|e| AssetDbError::Serialization(e.to_string()))
    }

    /// Deserializes a database from JSON and rebuilds all derived indices.
    pub fn from_json(json: &str) -> Result<Self, AssetDbError> {
        let mut db: Self =
            serde_json::from_str(json).map_err(|e| AssetDbError::Serialization(e.to_string()))?;
        db.rebuild_indices();
        Ok(db)
    }

    fn remove_from_ext_index(&mut self, ext: &str, guid: AssetGuid) {
        if let Some(set) = self.ext_index.get_mut(ext) {
            set.remove(&guid);
            if set.is_empty() {
                self.ext_index.remove(ext);
            }
        }
    }
}

/// Normalizes an asset path to forward slashes without leading `./`, redundant
/// separators, or trailing slashes.
#[must_use]
pub fn normalize_path(raw: &str) -> String {
    let replaced = raw.trim().replace('\\', "/");
    let mut parts = Vec::new();
    for segment in replaced.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        parts.push(segment);
    }
    parts.join("/")
}

/// Normalizes a file extension to lowercase without a leading dot.
#[must_use]
pub fn normalize_extension(ext: &str) -> String {
    ext.trim()
        .strip_prefix('.')
        .unwrap_or(ext.trim())
        .to_ascii_lowercase()
}

/// Extracts the lowercase extension (without dot) from a normalized path.
/// Returns an empty string if the filename has no extension or is a dotfile
/// with no additional dot.
#[must_use]
pub fn extract_extension(normalized_path: &str) -> String {
    let file_name = normalized_path
        .rsplit('/')
        .next()
        .unwrap_or(normalized_path);
    match file_name.rfind('.') {
        Some(idx) if idx > 0 && idx + 1 < file_name.len() => {
            file_name[idx + 1..].to_ascii_lowercase()
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(id: u128) -> AssetGuid {
        AssetGuid::new(id)
    }

    #[test]
    fn guid_hex_and_uuid_roundtrip() {
        let guid = AssetGuid::new(0x0123_4567_89ab_cdef_fedc_ba98_7654_3210);
        let uuid = guid.to_uuid_string();
        assert_eq!(uuid, "01234567-89ab-cdef-fedc-ba9876543210");
        assert_eq!(AssetGuid::from_hex(&uuid).unwrap(), guid);
        assert_eq!(AssetGuid::from_hex(&guid.to_hex()).unwrap(), guid);
        assert!(AssetGuid::NIL.is_nil());
        assert!(!guid.is_nil());
        assert!(AssetGuid::from_hex("not-a-guid").is_err());
        assert!(AssetGuid::from_hex("1234").is_err());
    }

    #[test]
    fn path_and_extension_normalization() {
        assert_eq!(
            normalize_path(r".\assets\\Textures\hero.PNG"),
            "assets/Textures/hero.PNG"
        );
        assert_eq!(normalize_path("./models//ship.glb/"), "models/ship.glb");
        assert_eq!(normalize_path("   ./   "), "");
        assert_eq!(extract_extension("assets/Textures/hero.PNG"), "png");
        assert_eq!(extract_extension("assets/.gitignore"), "");
        assert_eq!(extract_extension("assets/README"), "");
        assert_eq!(extract_extension("assets/file."), "");
        assert_eq!(normalize_extension(".GLTF"), "gltf");
        assert_eq!(normalize_extension("  png "), "png");
    }

    #[test]
    fn register_lookup_and_duplicates() {
        let mut db = AssetDatabase::new();
        let rec = db
            .register_with_metadata(g(1), r".\textures\albedo.PNG", 1024, Some("abc".into()))
            .unwrap();
        assert_eq!(rec.path, "textures/albedo.PNG");
        assert_eq!(rec.extension, "png");
        assert_eq!(rec.size_bytes, 1024);

        assert_eq!(db.len(), 1);
        assert!(db.contains_guid(g(1)));
        assert!(db.contains_path("textures/albedo.PNG"));
        assert_eq!(db.guid_for_path("./textures\\albedo.PNG"), Some(g(1)));
        assert_eq!(db.path_for_guid(g(1)), Some("textures/albedo.PNG"));

        assert_eq!(
            db.register(g(1), "other/path.png"),
            Err(AssetDbError::DuplicateGuid(g(1)))
        );
        assert_eq!(
            db.register(g(2), "textures/albedo.PNG"),
            Err(AssetDbError::DuplicatePath("textures/albedo.PNG".into()))
        );
        assert_eq!(db.register(g(3), "   "), Err(AssetDbError::EmptyPath));
    }

    #[test]
    fn extension_indexing_tracks_register_rename_and_remove() {
        let mut db = AssetDatabase::new();
        db.register(g(1), "textures/a.png").unwrap();
        db.register(g(2), "textures/b.PNG").unwrap();
        db.register(g(3), "meshes/c.glb").unwrap();
        db.register(g(4), "README").unwrap();

        assert_eq!(db.guids_by_extension(".png"), vec![g(1), g(2)]);
        assert_eq!(db.assets_by_extension("glb").len(), 1);
        assert_eq!(db.guids_by_extension(""), vec![g(4)]);

        let counts = db.extension_counts();
        assert_eq!(counts.get("png"), Some(&2));
        assert_eq!(counts.get("glb"), Some(&1));
        assert_eq!(counts.get(""), Some(&1));

        // Renaming changes extension index buckets.
        db.rename(g(1), "textures/a.ktx2").unwrap();
        assert_eq!(db.guids_by_extension("png"), vec![g(2)]);
        assert_eq!(db.guids_by_extension("ktx2"), vec![g(1)]);

        // Removing empties and prunes extension buckets.
        db.remove(g(1));
        assert!(db.guids_by_extension("ktx2").is_empty());
        assert!(!db.extension_counts().contains_key("ktx2"));
    }

    #[test]
    fn rename_tracking_and_redirect_resolution() {
        let mut db = AssetDatabase::new();
        db.register(g(1), "models/old.glb").unwrap();
        db.register(g(2), "models/other.glb").unwrap();

        let e1 = db.rename(g(1), "models/mid.glb").unwrap();
        assert_eq!(e1.sequence, 0);
        assert_eq!(e1.old_path, "models/old.glb");
        assert_eq!(e1.new_path, "models/mid.glb");

        let e2 = db
            .rename_by_path("models/mid.glb", "models/new.glb")
            .unwrap();
        assert_eq!(e2.sequence, 1);

        assert_eq!(db.guid_for_path("models/old.glb"), None);
        assert_eq!(db.resolve_path_or_redirect("models/old.glb"), Some(g(1)));
        assert_eq!(db.resolve_path_or_redirect("models/mid.glb"), Some(g(1)));
        assert_eq!(db.resolve_path_or_redirect("models/new.glb"), Some(g(1)));
        assert_eq!(db.rename_history().len(), 2);
        assert_eq!(db.rename_history_for(g(1)).len(), 2);
        assert!(db.rename_history_for(g(2)).is_empty());

        // Collision with another asset's current path fails.
        assert_eq!(
            db.rename(g(1), "models/other.glb"),
            Err(AssetDbError::DuplicatePath("models/other.glb".into()))
        );

        // No-op rename does not add history or self-redirect.
        let noop = db.rename(g(1), "./models/new.glb").unwrap();
        assert_eq!(noop.old_path, "models/new.glb");
        assert_eq!(db.rename_history().len(), 2);

        // Removing clears redirects pointing to the removed GUID.
        db.remove(g(1));
        assert_eq!(db.resolve_path_or_redirect("models/old.glb"), None);
    }

    #[test]
    fn upsert_registers_or_renames() {
        let mut db = AssetDatabase::new();
        db.upsert(g(10), "shaders/water.wgsl").unwrap();
        assert_eq!(db.path_for_guid(g(10)), Some("shaders/water.wgsl"));

        db.upsert(g(10), "shaders/ocean.wgsl").unwrap();
        assert_eq!(db.path_for_guid(g(10)), Some("shaders/ocean.wgsl"));
        assert_eq!(
            db.resolve_path_or_redirect("shaders/water.wgsl"),
            Some(g(10))
        );
    }

    #[test]
    fn reverse_dependency_graph_and_transitive_queries() {
        let mut db = AssetDatabase::new();
        let scene = g(1);
        let prefab = g(2);
        let material = g(3);
        let texture = g(4);
        let missing = g(99);

        for (id, path) in [
            (scene, "scenes/main.scene"),
            (prefab, "prefabs/tree.prefab"),
            (material, "materials/bark.mat"),
            (texture, "textures/bark.png"),
        ] {
            db.register(id, path).unwrap();
        }

        assert!(db.add_dependency(scene, prefab).unwrap());
        assert!(!db.add_dependency(scene, prefab).unwrap()); // duplicate edge
        assert!(db.add_dependency(prefab, material).unwrap());
        assert!(db.add_dependency(material, texture).unwrap());
        assert!(db.add_dependency(material, missing).unwrap());

        assert_eq!(
            db.add_dependency(material, material),
            Err(AssetDbError::InvalidDependency {
                source: material,
                target: material,
            })
        );

        assert_eq!(db.dependents_of(texture), vec![material]);
        assert_eq!(db.dependents_of(material), vec![prefab]);
        assert_eq!(
            db.transitive_dependents(texture),
            BTreeSet::from([material, prefab, scene])
        );
        assert_eq!(
            db.transitive_dependencies(scene),
            BTreeSet::from([prefab, material, texture, missing])
        );
        assert_eq!(db.missing_dependencies(), vec![(material, missing)]);
        assert_eq!(db.orphaned_assets(), vec![scene]);
        assert!(db.would_create_cycle(texture, scene));
        assert!(!db.would_create_cycle(scene, texture));

        // Replacing dependencies updates reverse index cleanly.
        db.set_dependencies(material, [texture]).unwrap();
        assert!(db.dependents_of(missing).is_empty());
        assert!(db.missing_dependencies().is_empty());

        // Removing a dependency updates reverse index.
        assert!(db.remove_dependency(material, texture).unwrap());
        assert!(!db.remove_dependency(material, texture).unwrap());
        assert!(db.dependents_of(texture).is_empty());
    }

    #[test]
    fn cycle_safe_transitive_traversal_and_removal_cleanup() {
        let mut db = AssetDatabase::new();
        db.register(g(1), "a.asset").unwrap();
        db.register(g(2), "b.asset").unwrap();
        db.register(g(3), "c.asset").unwrap();

        db.add_dependency(g(1), g(2)).unwrap();
        db.add_dependency(g(2), g(3)).unwrap();
        db.add_dependency(g(3), g(1)).unwrap();

        assert_eq!(
            db.transitive_dependencies(g(1)),
            BTreeSet::from([g(2), g(3)])
        );
        assert_eq!(db.transitive_dependents(g(1)), BTreeSet::from([g(2), g(3)]));

        db.remove(g(2));
        assert!(db.dependencies_of(g(1)).is_empty());
        assert!(db.dependents_of(g(3)).is_empty());
    }

    #[test]
    fn json_roundtrip_rebuilds_indices() {
        let mut db = AssetDatabase::new();
        db.register(g(1), "scenes/level.scene").unwrap();
        db.register(g(2), "meshes/rock.glb").unwrap();
        db.add_dependency(g(1), g(2)).unwrap();
        db.rename(g(2), "meshes/boulder.glb").unwrap();

        let json = db.to_json_pretty().unwrap();
        let restored = AssetDatabase::from_json(&json).unwrap();

        assert_eq!(restored.len(), 2);
        assert_eq!(restored.guid_for_path("meshes/boulder.glb"), Some(g(2)));
        assert_eq!(
            restored.resolve_path_or_redirect("meshes/rock.glb"),
            Some(g(2))
        );
        assert_eq!(restored.guids_by_extension("glb"), vec![g(2)]);
        assert_eq!(restored.dependents_of(g(2)), vec![g(1)]);
        assert_eq!(restored.rename_history().len(), 1);
    }
}
