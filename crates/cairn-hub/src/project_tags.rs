//! Project list favorite, pin, tag, sort, and filter management with serde persistence.
//!
//! This module provides [`ProjectTagManager`], a self-contained metadata store keyed by
//! project ID (such as a canonical path string or hub UUID). It handles:
//! - Favorites and pinned entries
//! - Normalized, deduplicated per-project tags and global tag rename/delete operations
//! - Multi-criteria filtering (search query, favorites, pins, required/any/excluded tags)
//! - Deterministic sorting with optional pin-first and favorite-first grouping
//! - JSON serialization and atomic file persistence with schema version validation

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Current on-disk schema version for [`ProjectTagManager`].
pub const SCHEMA_VERSION: u32 = 1;

/// Normalizes a user-supplied tag by trimming whitespace and lowercasing.
///
/// Returns `None` if the trimmed tag is empty.
#[must_use]
pub fn normalize_tag(tag: &str) -> Option<String> {
    let trimmed = tag.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_lowercase())
    }
}

/// Metadata associated with a single project in the hub project list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectTagMeta {
    /// Whether the project is starred/favorited.
    pub favorite: bool,
    /// Whether the project is pinned to the top of the list.
    pub pinned: bool,
    /// Normalized, deduplicated tags assigned to the project.
    pub tags: BTreeSet<String>,
    /// Unix timestamp (seconds) when the project was last opened, if known.
    pub last_opened_unix: Option<u64>,
    /// Optional manual ordering key (smaller values sort earlier).
    pub display_order: Option<u64>,
}

impl ProjectTagMeta {
    /// Returns `true` if no flags, tags, timestamps, or ordering keys are set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.favorite
            && !self.pinned
            && self.tags.is_empty()
            && self.last_opened_unix.is_none()
            && self.display_order.is_none()
    }

    /// Adds a normalized tag. Returns `true` if the tag was newly inserted.
    pub fn add_tag(&mut self, tag: &str) -> bool {
        match normalize_tag(tag) {
            Some(norm) => self.tags.insert(norm),
            None => false,
        }
    }

    /// Removes a tag (case-insensitive after trimming). Returns `true` if it was present.
    pub fn remove_tag(&mut self, tag: &str) -> bool {
        match normalize_tag(tag) {
            Some(norm) => self.tags.remove(&norm),
            None => false,
        }
    }

    /// Returns `true` if the project has the given tag (case-insensitive after trimming).
    #[must_use]
    pub fn has_tag(&self, tag: &str) -> bool {
        normalize_tag(tag).is_some_and(|norm| self.tags.contains(&norm))
    }
}

/// Lightweight project description passed into filtering and sorting operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDescriptor {
    /// Stable unique identifier matching keys in [`ProjectTagManager`].
    pub id: String,
    /// Human-readable project name.
    pub name: String,
    /// Filesystem path to the project root.
    pub path: PathBuf,
    /// Last-modified Unix timestamp in seconds.
    pub last_modified_unix: u64,
}

impl ProjectDescriptor {
    /// Creates a new project descriptor.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        path: impl Into<PathBuf>,
        last_modified_unix: u64,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            path: path.into(),
            last_modified_unix,
        }
    }
}

/// Primary sort key for project lists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectSortKey {
    /// Alphabetical by project name (A–Z, case-insensitive).
    #[default]
    NameAsc,
    /// Reverse alphabetical by project name (Z–A, case-insensitive).
    NameDesc,
    /// Most recently opened first (falls back to name ascending).
    LastOpenedDesc,
    /// Most recently modified first (falls back to name ascending).
    LastModifiedDesc,
    /// Manual `display_order` ascending; unordered items follow by name ascending.
    ManualOrder,
}

/// Filtering and sorting criteria for the project list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectFilter {
    /// Free-text query matched case-insensitively against name, ID, path, and tags.
    pub query: String,
    /// When `true`, include only favorited projects.
    pub favorites_only: bool,
    /// When `true`, include only pinned projects.
    pub pinned_only: bool,
    /// Projects must contain ALL of these normalized tags.
    pub required_tags: BTreeSet<String>,
    /// If non-empty, projects must contain AT LEAST ONE of these normalized tags.
    pub any_tags: BTreeSet<String>,
    /// Projects must contain NONE of these normalized tags.
    pub excluded_tags: BTreeSet<String>,
    /// Primary sort key within each group.
    pub sort_key: ProjectSortKey,
    /// When `true`, pinned projects are always sorted before unpinned projects.
    pub pins_first: bool,
    /// When `true`, favorited projects are sorted before non-favorited projects (within pin groups).
    pub favorites_first: bool,
}

impl Default for ProjectFilter {
    fn default() -> Self {
        Self {
            query: String::new(),
            favorites_only: false,
            pinned_only: false,
            required_tags: BTreeSet::new(),
            any_tags: BTreeSet::new(),
            excluded_tags: BTreeSet::new(),
            sort_key: ProjectSortKey::default(),
            pins_first: true,
            favorites_first: false,
        }
    }
}

impl ProjectFilter {
    /// Creates a default filter (`pins_first = true`, `sort_key = NameAsc`).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if any filtering constraint (query, flags, or tag sets) is active.
    #[must_use]
    pub fn is_active(&self) -> bool {
        !self.query.trim().is_empty()
            || self.favorites_only
            || self.pinned_only
            || !self.required_tags.is_empty()
            || !self.any_tags.is_empty()
            || !self.excluded_tags.is_empty()
    }

    /// Sets the free-text search query.
    #[must_use]
    pub fn with_query(mut self, query: impl Into<String>) -> Self {
        self.query = query.into();
        self
    }

    /// Restricts results to favorited projects when `enabled` is `true`.
    #[must_use]
    pub fn favorites_only(mut self, enabled: bool) -> Self {
        self.favorites_only = enabled;
        self
    }

    /// Restricts results to pinned projects when `enabled` is `true`.
    #[must_use]
    pub fn pinned_only(mut self, enabled: bool) -> Self {
        self.pinned_only = enabled;
        self
    }

    /// Adds a required tag (AND semantics).
    #[must_use]
    pub fn with_required_tag(mut self, tag: &str) -> Self {
        if let Some(norm) = normalize_tag(tag) {
            self.required_tags.insert(norm);
        }
        self
    }

    /// Adds an optional tag (OR semantics when one or more are present).
    #[must_use]
    pub fn with_any_tag(mut self, tag: &str) -> Self {
        if let Some(norm) = normalize_tag(tag) {
            self.any_tags.insert(norm);
        }
        self
    }

    /// Adds an excluded tag (NOT semantics).
    #[must_use]
    pub fn with_excluded_tag(mut self, tag: &str) -> Self {
        if let Some(norm) = normalize_tag(tag) {
            self.excluded_tags.insert(norm);
        }
        self
    }

    /// Sets the primary sort key.
    #[must_use]
    pub fn with_sort(mut self, sort_key: ProjectSortKey) -> Self {
        self.sort_key = sort_key;
        self
    }

    /// Controls whether pinned entries group above unpinned entries.
    #[must_use]
    pub fn with_pins_first(mut self, pins_first: bool) -> Self {
        self.pins_first = pins_first;
        self
    }

    /// Controls whether favorited entries group above unstarred entries.
    #[must_use]
    pub fn with_favorites_first(mut self, favorites_first: bool) -> Self {
        self.favorites_first = favorites_first;
        self
    }
}

/// Errors produced when persisting or loading [`ProjectTagManager`] state.
#[derive(Debug)]
pub enum ProjectTagsError {
    /// Filesystem I/O failure.
    Io(io::Error),
    /// JSON serialization or deserialization failure.
    Serde(serde_json::Error),
    /// The persisted schema version is newer than this binary supports.
    UnsupportedSchemaVersion { found: u32, max_supported: u32 },
}

impl fmt::Display for ProjectTagsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "project tags I/O error: {err}"),
            Self::Serde(err) => write!(f, "project tags JSON error: {err}"),
            Self::UnsupportedSchemaVersion {
                found,
                max_supported,
            } => write!(
                f,
                "unsupported project tags schema version {found} (max supported: {max_supported})"
            ),
        }
    }
}

impl std::error::Error for ProjectTagsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Serde(err) => Some(err),
            Self::UnsupportedSchemaVersion { .. } => None,
        }
    }
}

impl From<io::Error> for ProjectTagsError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<serde_json::Error> for ProjectTagsError {
    fn from(err: serde_json::Error) -> Self {
        Self::Serde(err)
    }
}

/// Manages favorites, pins, tags, sorting, and filtering for a hub project list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectTagManager {
    /// Format version for forward/backward compatibility checks.
    pub schema_version: u32,
    /// Per-project metadata keyed by project ID.
    entries: BTreeMap<String, ProjectTagMeta>,
    /// Explicitly registered global tags (preserved even if unused by any project).
    known_tags: BTreeSet<String>,
}

impl Default for ProjectTagManager {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            entries: BTreeMap::new(),
            known_tags: BTreeSet::new(),
        }
    }
}

impl ProjectTagManager {
    /// Creates an empty [`ProjectTagManager`] with the current schema version.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the number of project entries currently stored.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no project metadata entries are stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the stored metadata for `project_id`, if any.
    #[must_use]
    pub fn meta(&self, project_id: &str) -> Option<&ProjectTagMeta> {
        self.entries.get(project_id)
    }

    /// Returns `true` if `project_id` is marked as a favorite.
    #[must_use]
    pub fn is_favorite(&self, project_id: &str) -> bool {
        self.entries.get(project_id).is_some_and(|m| m.favorite)
    }

    /// Sets the favorite flag for `project_id` and returns the new value.
    pub fn set_favorite(&mut self, project_id: &str, value: bool) -> bool {
        if value {
            self.entry_mut(project_id).favorite = true;
        } else if let Some(meta) = self.entries.get_mut(project_id) {
            meta.favorite = false;
            self.prune_if_empty(project_id);
        }
        value
    }

    /// Toggles the favorite flag for `project_id` and returns the new value.
    pub fn toggle_favorite(&mut self, project_id: &str) -> bool {
        let next = !self.is_favorite(project_id);
        self.set_favorite(project_id, next)
    }

    /// Returns `true` if `project_id` is pinned.
    #[must_use]
    pub fn is_pinned(&self, project_id: &str) -> bool {
        self.entries.get(project_id).is_some_and(|m| m.pinned)
    }

    /// Sets the pinned flag for `project_id` and returns the new value.
    pub fn set_pinned(&mut self, project_id: &str, value: bool) -> bool {
        if value {
            self.entry_mut(project_id).pinned = true;
        } else if let Some(meta) = self.entries.get_mut(project_id) {
            meta.pinned = false;
            self.prune_if_empty(project_id);
        }
        value
    }

    /// Toggles the pinned flag for `project_id` and returns the new value.
    pub fn toggle_pinned(&mut self, project_id: &str) -> bool {
        let next = !self.is_pinned(project_id);
        self.set_pinned(project_id, next)
    }

    /// Records the last-opened Unix timestamp (seconds) for `project_id`.
    pub fn set_last_opened(&mut self, project_id: &str, unix_secs: u64) {
        self.entry_mut(project_id).last_opened_unix = Some(unix_secs);
    }

    /// Sets or clears the manual display order for `project_id`.
    pub fn set_display_order(&mut self, project_id: &str, order: Option<u64>) {
        match order {
            Some(value) => self.entry_mut(project_id).display_order = Some(value),
            None => {
                if let Some(meta) = self.entries.get_mut(project_id) {
                    meta.display_order = None;
                    self.prune_if_empty(project_id);
                }
            }
        }
    }

    /// Adds a normalized tag to `project_id` and registers it globally.
    ///
    /// Returns `true` if the tag was newly added to the project.
    pub fn add_tag(&mut self, project_id: &str, tag: &str) -> bool {
        let Some(norm) = normalize_tag(tag) else {
            return false;
        };
        self.known_tags.insert(norm.clone());
        self.entry_mut(project_id).tags.insert(norm)
    }

    /// Removes a tag from `project_id`. Returns `true` if it was present.
    pub fn remove_tag(&mut self, project_id: &str, tag: &str) -> bool {
        let Some(norm) = normalize_tag(tag) else {
            return false;
        };
        let removed = self
            .entries
            .get_mut(project_id)
            .is_some_and(|meta| meta.tags.remove(&norm));
        if removed {
            self.prune_if_empty(project_id);
        }
        removed
    }

    /// Returns `true` if `project_id` has `tag` (case-insensitive after trimming).
    #[must_use]
    pub fn has_tag(&self, project_id: &str, tag: &str) -> bool {
        self.entries
            .get(project_id)
            .is_some_and(|meta| meta.has_tag(tag))
    }

    /// Replaces the tag set for `project_id` with the normalized values from `tags`.
    pub fn set_tags<I, S>(&mut self, project_id: &str, tags: I)
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let normalized: BTreeSet<String> = tags
            .into_iter()
            .filter_map(|t| normalize_tag(t.as_ref()))
            .collect();

        if normalized.is_empty() {
            if let Some(meta) = self.entries.get_mut(project_id) {
                meta.tags.clear();
                self.prune_if_empty(project_id);
            }
            return;
        }

        for tag in &normalized {
            self.known_tags.insert(tag.clone());
        }
        self.entry_mut(project_id).tags = normalized;
    }

    /// Returns a cloned set of tags assigned to `project_id`.
    #[must_use]
    pub fn tags_for(&self, project_id: &str) -> BTreeSet<String> {
        self.entries
            .get(project_id)
            .map(|m| m.tags.clone())
            .unwrap_or_default()
    }

    /// Registers a tag globally without assigning it to any project.
    ///
    /// Returns `true` if the tag was valid and newly registered.
    pub fn register_tag(&mut self, tag: &str) -> bool {
        match normalize_tag(tag) {
            Some(norm) => self.known_tags.insert(norm),
            None => false,
        }
    }

    /// Deletes a tag globally and removes it from all projects.
    ///
    /// Returns the number of projects from which the tag was removed.
    pub fn delete_tag_globally(&mut self, tag: &str) -> usize {
        let Some(norm) = normalize_tag(tag) else {
            return 0;
        };
        self.known_tags.remove(&norm);
        let mut removed_count = 0;
        for meta in self.entries.values_mut() {
            if meta.tags.remove(&norm) {
                removed_count += 1;
            }
        }
        self.prune_empty();
        removed_count
    }

    /// Renames a tag globally across all projects and the known tag set.
    ///
    /// If `new_tag` is empty/whitespace or identical to `old_tag`, returns `0` without changes.
    /// Returns the number of projects updated.
    pub fn rename_tag_globally(&mut self, old_tag: &str, new_tag: &str) -> usize {
        let (Some(old_norm), Some(new_norm)) = (normalize_tag(old_tag), normalize_tag(new_tag))
        else {
            return 0;
        };
        if old_norm == new_norm {
            return 0;
        }

        let was_known = self.known_tags.remove(&old_norm);
        let mut updated = 0;
        for meta in self.entries.values_mut() {
            if meta.tags.remove(&old_norm) {
                meta.tags.insert(new_norm.clone());
                updated += 1;
            }
        }
        if was_known || updated > 0 {
            self.known_tags.insert(new_norm);
        }
        updated
    }

    /// Returns all known tags (union of registered tags and tags currently assigned to projects).
    #[must_use]
    pub fn all_tags(&self) -> BTreeSet<String> {
        let mut result = self.known_tags.clone();
        for meta in self.entries.values() {
            result.extend(meta.tags.iter().cloned());
        }
        result
    }

    /// Returns a map of each tag to the number of projects carrying it.
    ///
    /// Registered tags with zero assigned projects are included with count `0`.
    #[must_use]
    pub fn tag_counts(&self) -> BTreeMap<String, usize> {
        let mut counts = BTreeMap::new();
        for tag in &self.known_tags {
            counts.insert(tag.clone(), 0);
        }
        for meta in self.entries.values() {
            for tag in &meta.tags {
                *counts.entry(tag.clone()).or_insert(0) += 1;
            }
        }
        counts
    }

    /// Removes all stored metadata for `project_id`.
    pub fn remove_project(&mut self, project_id: &str) -> Option<ProjectTagMeta> {
        self.entries.remove(project_id)
    }

    /// Renames a project key from `old_id` to `new_id`.
    ///
    /// Returns `true` if `old_id` existed and `new_id` was not already present.
    pub fn rename_project_id(&mut self, old_id: &str, new_id: &str) -> bool {
        if old_id == new_id
            || !self.entries.contains_key(old_id)
            || self.entries.contains_key(new_id)
        {
            return false;
        }
        if let Some(meta) = self.entries.remove(old_id) {
            self.entries.insert(new_id.to_owned(), meta);
            true
        } else {
            false
        }
    }

    /// Removes all empty project entries and returns the count removed.
    pub fn prune_empty(&mut self) -> usize {
        let before = self.entries.len();
        self.entries.retain(|_, meta| !meta.is_empty());
        before - self.entries.len()
    }

    /// Evaluates whether `project` satisfies `filter`.
    #[must_use]
    pub fn matches_filter(&self, project: &ProjectDescriptor, filter: &ProjectFilter) -> bool {
        let meta = self.entries.get(&project.id);

        if filter.favorites_only && !meta.is_some_and(|m| m.favorite) {
            return false;
        }
        if filter.pinned_only && !meta.is_some_and(|m| m.pinned) {
            return false;
        }

        if !filter.required_tags.is_empty() {
            let Some(m) = meta else {
                return false;
            };
            if !filter.required_tags.iter().all(|t| match normalize_tag(t) {
                Some(norm) => m.tags.contains(&norm),
                None => true,
            }) {
                return false;
            }
        }

        if !filter.any_tags.is_empty() {
            let Some(m) = meta else {
                return false;
            };
            if !filter
                .any_tags
                .iter()
                .any(|t| normalize_tag(t).is_some_and(|norm| m.tags.contains(&norm)))
            {
                return false;
            }
        }

        if !filter.excluded_tags.is_empty() {
            if let Some(m) = meta {
                if filter
                    .excluded_tags
                    .iter()
                    .any(|t| normalize_tag(t).is_some_and(|norm| m.tags.contains(&norm)))
                {
                    return false;
                }
            }
        }

        let query = filter.query.trim().to_lowercase();
        if !query.is_empty() {
            let path_text = project.path.to_string_lossy().to_lowercase();
            let hit = project.name.to_lowercase().contains(&query)
                || project.id.to_lowercase().contains(&query)
                || path_text.contains(&query)
                || meta.is_some_and(|m| m.tags.iter().any(|t| t.contains(&query)));
            if !hit {
                return false;
            }
        }

        true
    }

    /// Filters and sorts `projects` according to `filter`.
    #[must_use]
    pub fn filter_and_sort<'a>(
        &self,
        projects: &'a [ProjectDescriptor],
        filter: &ProjectFilter,
    ) -> Vec<&'a ProjectDescriptor> {
        let mut results: Vec<&'a ProjectDescriptor> = projects
            .iter()
            .filter(|project| self.matches_filter(project, filter))
            .collect();

        results.sort_by(|a, b| self.compare_projects(a, b, filter));
        results
    }

    /// Serializes this manager to pretty-printed JSON.
    pub fn to_json_pretty(&self) -> Result<String, ProjectTagsError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Deserializes a manager from JSON, rejecting unsupported future schema versions.
    pub fn from_json(json: &str) -> Result<Self, ProjectTagsError> {
        let mut manager: Self = serde_json::from_str(json)?;
        if manager.schema_version > SCHEMA_VERSION {
            return Err(ProjectTagsError::UnsupportedSchemaVersion {
                found: manager.schema_version,
                max_supported: SCHEMA_VERSION,
            });
        }
        manager.normalize_in_place();
        Ok(manager)
    }

    /// Atomically saves this manager to `path` as pretty-printed JSON.
    ///
    /// Parent directories are created if they do not exist.
    pub fn save_to_path(&self, path: &Path) -> Result<(), ProjectTagsError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let json = self.to_json_pretty()?;
        let tmp_name = match path.file_name() {
            Some(name) => format!("{}.tmp", name.to_string_lossy()),
            None => "project_tags.json.tmp".to_owned(),
        };
        let tmp_path = path.with_file_name(tmp_name);

        if let Err(err) = fs::write(&tmp_path, json.as_bytes()) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err.into());
        }

        if let Err(err) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err.into());
        }

        Ok(())
    }

    /// Loads a manager from a JSON file at `path`.
    pub fn load_from_path(path: &Path) -> Result<Self, ProjectTagsError> {
        let content = fs::read_to_string(path)?;
        Self::from_json(&content)
    }

    /// Loads a manager from `path`, returning [`Self::default()`] if the file does not exist.
    pub fn load_or_default(path: &Path) -> Result<Self, ProjectTagsError> {
        match fs::read_to_string(path) {
            Ok(content) => Self::from_json(&content),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err.into()),
        }
    }

    fn entry_mut(&mut self, project_id: &str) -> &mut ProjectTagMeta {
        self.entries.entry(project_id.to_owned()).or_default()
    }

    fn prune_if_empty(&mut self, project_id: &str) {
        if self
            .entries
            .get(project_id)
            .is_some_and(ProjectTagMeta::is_empty)
        {
            self.entries.remove(project_id);
        }
    }

    fn normalize_in_place(&mut self) {
        let normalized_known: BTreeSet<String> = self
            .known_tags
            .iter()
            .filter_map(|t| normalize_tag(t))
            .collect();
        self.known_tags = normalized_known;

        for meta in self.entries.values_mut() {
            let normalized_tags: BTreeSet<String> =
                meta.tags.iter().filter_map(|t| normalize_tag(t)).collect();
            for tag in &normalized_tags {
                self.known_tags.insert(tag.clone());
            }
            meta.tags = normalized_tags;
        }
        self.prune_empty();
    }

    fn compare_projects(
        &self,
        a: &ProjectDescriptor,
        b: &ProjectDescriptor,
        filter: &ProjectFilter,
    ) -> Ordering {
        let ma = self.entries.get(&a.id);
        let mb = self.entries.get(&b.id);

        if filter.pins_first {
            let pa = ma.is_some_and(|m| m.pinned);
            let pb = mb.is_some_and(|m| m.pinned);
            match pb.cmp(&pa) {
                Ordering::Equal => {}
                ord => return ord,
            }
        }

        if filter.favorites_first {
            let fa = ma.is_some_and(|m| m.favorite);
            let fb = mb.is_some_and(|m| m.favorite);
            match fb.cmp(&fa) {
                Ordering::Equal => {}
                ord => return ord,
            }
        }

        let primary = match filter.sort_key {
            ProjectSortKey::NameAsc => compare_names_asc(a, b),
            ProjectSortKey::NameDesc => compare_names_asc(b, a),
            ProjectSortKey::LastOpenedDesc => {
                let oa = ma.and_then(|m| m.last_opened_unix);
                let ob = mb.and_then(|m| m.last_opened_unix);
                ob.cmp(&oa)
            }
            ProjectSortKey::LastModifiedDesc => b.last_modified_unix.cmp(&a.last_modified_unix),
            ProjectSortKey::ManualOrder => {
                let da = ma.and_then(|m| m.display_order);
                let db = mb.and_then(|m| m.display_order);
                match (da, db) {
                    (Some(x), Some(y)) => x.cmp(&y),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => Ordering::Equal,
                }
            }
        };

        primary
            .then_with(|| compare_names_asc(a, b))
            .then_with(|| a.id.cmp(&b.id))
    }
}

fn compare_names_asc(a: &ProjectDescriptor, b: &ProjectDescriptor) -> Ordering {
    a.name
        .to_lowercase()
        .cmp(&b.name.to_lowercase())
        .then_with(|| a.name.cmp(&b.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn sample_projects() -> Vec<ProjectDescriptor> {
        vec![
            ProjectDescriptor::new("alpha", "Alpha Demo", "/work/alpha", 100),
            ProjectDescriptor::new("beta", "Beta Game", "/work/beta", 300),
            ProjectDescriptor::new("gamma", "Gamma Tool", "/work/gamma", 200),
            ProjectDescriptor::new("delta", "delta sandbox", "/work/delta", 400),
        ]
    }

    fn unique_temp_path(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "cairn_hub_project_tags_{label}_{}_{nanos}.json",
            std::process::id()
        ))
    }

    #[test]
    fn normalize_tag_trims_and_lowercases() {
        assert_eq!(normalize_tag("  RPG  "), Some("rpg".to_owned()));
        assert_eq!(
            normalize_tag("3D-Platformer"),
            Some("3d-platformer".to_owned())
        );
        assert_eq!(normalize_tag(""), None);
        assert_eq!(normalize_tag("   \t\n "), None);
    }

    #[test]
    fn favorite_and_pin_toggles_prune_empty_entries() {
        let mut mgr = ProjectTagManager::new();
        assert!(mgr.is_empty());

        assert!(mgr.toggle_favorite("alpha"));
        assert!(mgr.is_favorite("alpha"));
        assert_eq!(mgr.len(), 1);

        assert!(!mgr.toggle_favorite("alpha"));
        assert!(!mgr.is_favorite("alpha"));
        assert!(mgr.is_empty());

        assert!(mgr.set_pinned("beta", true));
        assert!(mgr.is_pinned("beta"));
        assert!(!mgr.toggle_pinned("beta"));
        assert!(mgr.is_empty());
    }

    #[test]
    fn tag_crud_and_global_operations() {
        let mut mgr = ProjectTagManager::new();
        assert!(mgr.add_tag("alpha", "  Action "));
        assert!(!mgr.add_tag("alpha", "action"));
        assert!(!mgr.add_tag("alpha", "   "));
        assert!(mgr.has_tag("alpha", "ACTION"));

        mgr.set_tags("beta", ["Action", "Multiplayer", "multiplayer", " "]);
        assert_eq!(mgr.tags_for("beta").len(), 2);

        assert!(mgr.register_tag("Unused"));
        let counts = mgr.tag_counts();
        assert_eq!(counts.get("action"), Some(&2));
        assert_eq!(counts.get("multiplayer"), Some(&1));
        assert_eq!(counts.get("unused"), Some(&0));

        assert_eq!(mgr.rename_tag_globally("Action", "ARPG"), 2);
        assert!(mgr.has_tag("alpha", "arpg"));
        assert!(mgr.has_tag("beta", "arpg"));
        assert!(!mgr.all_tags().contains("action"));

        assert_eq!(mgr.rename_tag_globally("arpg", "  "), 0);
        assert_eq!(mgr.rename_tag_globally("arpg", "ARPG"), 0);

        assert_eq!(mgr.delete_tag_globally("arpg"), 2);
        assert!(!mgr.has_tag("alpha", "arpg"));
        assert!(mgr.all_tags().contains("multiplayer"));
        assert!(mgr.all_tags().contains("unused"));
    }

    #[test]
    fn filter_by_flags_tags_and_query() {
        let projects = sample_projects();
        let mut mgr = ProjectTagManager::new();
        mgr.set_favorite("alpha", true);
        mgr.set_pinned("gamma", true);
        mgr.set_tags("alpha", ["3d", "demo"]);
        mgr.set_tags("beta", ["3d", "multiplayer"]);
        mgr.set_tags("gamma", ["tool", "internal"]);
        mgr.set_tags("delta", ["2d", "archived"]);

        let fav_filter = ProjectFilter::new().favorites_only(true);
        assert_eq!(
            mgr.filter_and_sort(&projects, &fav_filter)
                .into_iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            vec!["alpha"]
        );

        let pin_filter = ProjectFilter::new().pinned_only(true);
        assert_eq!(
            mgr.filter_and_sort(&projects, &pin_filter)
                .into_iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            vec!["gamma"]
        );

        let tag_filter = ProjectFilter::new()
            .with_required_tag("3D")
            .with_excluded_tag("multiplayer");
        assert_eq!(
            mgr.filter_and_sort(&projects, &tag_filter)
                .into_iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            vec!["alpha"]
        );

        let any_filter = ProjectFilter::new()
            .with_any_tag("tool")
            .with_any_tag("archived");
        assert_eq!(
            mgr.filter_and_sort(&projects, &any_filter)
                .into_iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            vec!["gamma", "delta"]
        );

        let query_filter = ProjectFilter::new().with_query("INTERN");
        assert_eq!(
            mgr.filter_and_sort(&projects, &query_filter)
                .into_iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            vec!["gamma"]
        );
        assert!(query_filter.is_active());
        assert!(!ProjectFilter::new().is_active());
    }

    #[test]
    fn sorting_respects_pins_favorites_and_sort_keys() {
        let projects = sample_projects();
        let mut mgr = ProjectTagManager::new();
        mgr.set_pinned("gamma", true);
        mgr.set_favorite("delta", true);
        mgr.set_last_opened("alpha", 50);
        mgr.set_last_opened("beta", 500);
        mgr.set_display_order("delta", Some(1));
        mgr.set_display_order("alpha", Some(2));

        let default_sorted = mgr
            .filter_and_sort(&projects, &ProjectFilter::new())
            .into_iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(default_sorted, vec!["gamma", "alpha", "beta", "delta"]);

        let fav_first = ProjectFilter::new()
            .with_pins_first(true)
            .with_favorites_first(true);
        assert_eq!(
            mgr.filter_and_sort(&projects, &fav_first)
                .into_iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            vec!["gamma", "delta", "alpha", "beta"]
        );

        let name_desc = ProjectFilter::new()
            .with_pins_first(false)
            .with_sort(ProjectSortKey::NameDesc);
        assert_eq!(
            mgr.filter_and_sort(&projects, &name_desc)
                .into_iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            vec!["gamma", "delta", "beta", "alpha"]
        );

        let last_opened = ProjectFilter::new()
            .with_pins_first(false)
            .with_sort(ProjectSortKey::LastOpenedDesc);
        assert_eq!(
            mgr.filter_and_sort(&projects, &last_opened)
                .into_iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            vec!["beta", "alpha", "delta", "gamma"]
        );

        let last_modified = ProjectFilter::new()
            .with_pins_first(false)
            .with_sort(ProjectSortKey::LastModifiedDesc);
        assert_eq!(
            mgr.filter_and_sort(&projects, &last_modified)
                .into_iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            vec!["delta", "beta", "gamma", "alpha"]
        );

        let manual = ProjectFilter::new()
            .with_pins_first(false)
            .with_sort(ProjectSortKey::ManualOrder);
        assert_eq!(
            mgr.filter_and_sort(&projects, &manual)
                .into_iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            vec!["delta", "alpha", "beta", "gamma"]
        );
    }

    #[test]
    fn rename_and_remove_project_id() {
        let mut mgr = ProjectTagManager::new();
        mgr.set_favorite("old", true);
        mgr.add_tag("old", "proto");

        assert!(!mgr.rename_project_id("old", "old"));
        assert!(!mgr.rename_project_id("missing", "new"));
        assert!(mgr.rename_project_id("old", "new"));
        assert!(mgr.meta("old").is_none());
        assert!(mgr.is_favorite("new"));
        assert!(mgr.has_tag("new", "proto"));

        mgr.set_pinned("existing", true);
        assert!(!mgr.rename_project_id("new", "existing"));
        assert!(mgr.remove_project("new").is_some());
        assert!(mgr.meta("new").is_none());
    }

    #[test]
    fn json_roundtrip_and_schema_validation() {
        let mut mgr = ProjectTagManager::new();
        mgr.set_favorite("alpha", true);
        mgr.set_pinned("gamma", true);
        mgr.set_last_opened("alpha", 1_700_000_000);
        mgr.set_display_order("alpha", Some(3));
        mgr.set_tags("alpha", ["3d", "wip"]);
        mgr.register_tag("template");

        let json = mgr.to_json_pretty().expect("serialize");
        let loaded = ProjectTagManager::from_json(&json).expect("deserialize");
        assert_eq!(loaded, mgr);

        let messy = r#"{
            "schema_version": 1,
            "entries": {
                "alpha": { "favorite": false, "pinned": false, "tags": ["  Foo ", "foo", " "] },
                "empty": { "favorite": false, "pinned": false, "tags": [] }
            },
            "known_tags": [" BAR "]
        }"#;
        let normalized = ProjectTagManager::from_json(messy).expect("normalize on load");
        assert!(normalized.has_tag("alpha", "foo"));
        assert!(normalized.meta("empty").is_none());
        assert!(normalized.all_tags().contains("bar"));
        assert!(normalized.all_tags().contains("foo"));

        let future = r#"{ "schema_version": 999 }"#;
        let err = ProjectTagManager::from_json(future).expect_err("reject future version");
        assert!(matches!(
            err,
            ProjectTagsError::UnsupportedSchemaVersion {
                found: 999,
                max_supported: SCHEMA_VERSION
            }
        ));
    }

    #[test]
    fn file_persistence_save_load_and_missing_default() {
        let path = unique_temp_path("persist");
        let default_mgr =
            ProjectTagManager::load_or_default(&path).expect("missing returns default");
        assert_eq!(default_mgr, ProjectTagManager::default());

        let mut mgr = ProjectTagManager::new();
        mgr.set_favorite("alpha", true);
        mgr.add_tag("alpha", "showcase");
        mgr.save_to_path(&path).expect("save succeeds");

        let loaded = ProjectTagManager::load_from_path(&path).expect("load succeeds");
        assert_eq!(loaded, mgr);

        let _ = fs::remove_file(&path);
    }
}
