//! Virtual asset browser view-model state.
//!
//! Pure-Rust editor state for navigating a virtual asset hierarchy with
//! breadcrumbs, back/forward history, tag and type filtering, sorting,
//! selection, and validated rename/move operations. Contains no UI toolkit
//! dependencies.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

/// Unique identifier for an entry in the virtual asset browser.
pub type AssetId = u64;

/// Classification of an entry in the virtual asset browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AssetKind {
    Folder,
    Mesh,
    Texture,
    Material,
    Shader,
    Audio,
    Scene,
    Prefab,
    Script,
    Font,
    Other,
}

impl AssetKind {
    /// Human-readable display label for the asset kind.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Folder => "Folder",
            Self::Mesh => "Mesh",
            Self::Texture => "Texture",
            Self::Material => "Material",
            Self::Shader => "Shader",
            Self::Audio => "Audio",
            Self::Scene => "Scene",
            Self::Prefab => "Prefab",
            Self::Script => "Script",
            Self::Font => "Font",
            Self::Other => "Other",
        }
    }

    /// Returns `true` if this kind represents a folder.
    #[must_use]
    pub const fn is_folder(self) -> bool {
        matches!(self, Self::Folder)
    }

    /// Infers an [`AssetKind`] from a file extension (with or without a leading dot).
    #[must_use]
    pub fn from_extension(ext: &str) -> Self {
        let normalized = ext.trim_start_matches('.').to_ascii_lowercase();
        match normalized.as_str() {
            "obj" | "fbx" | "gltf" | "glb" | "mesh" => Self::Mesh,
            "png" | "jpg" | "jpeg" | "tga" | "bmp" | "hdr" | "exr" | "dds" | "ktx2" => {
                Self::Texture
            }
            "mat" | "cmat" | "mtl" => Self::Material,
            "wgsl" | "glsl" | "hlsl" | "vert" | "frag" | "comp" | "spv" => Self::Shader,
            "wav" | "ogg" | "mp3" | "flac" => Self::Audio,
            "scene" | "cscene" => Self::Scene,
            "prefab" | "cprefab" => Self::Prefab,
            "rs" | "lua" | "rhai" | "py" | "js" | "ts" => Self::Script,
            "ttf" | "otf" | "woff" | "woff2" => Self::Font,
            _ => Self::Other,
        }
    }
}

impl fmt::Display for AssetKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// A single virtual file or folder in the asset browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetEntry {
    pub id: AssetId,
    pub name: String,
    /// Normalized virtual path separated by `/`, with no leading or trailing slash.
    pub path: String,
    pub kind: AssetKind,
    pub size_bytes: u64,
    pub tags: Vec<String>,
    pub modified_unix: u64,
}

impl AssetEntry {
    /// Returns `true` if this entry is a folder.
    #[must_use]
    pub const fn is_folder(&self) -> bool {
        self.kind.is_folder()
    }

    /// Returns the normalized parent folder path (`""` for root-level entries).
    #[must_use]
    pub fn parent_path(&self) -> &str {
        parent_of(&self.path)
    }

    /// Returns the file extension (without leading dot), if any, for non-folder entries.
    #[must_use]
    pub fn extension(&self) -> Option<&str> {
        if self.is_folder() {
            return None;
        }
        let (_, ext) = self.name.rsplit_once('.')?;
        if ext.is_empty() { None } else { Some(ext) }
    }

    /// Returns `true` if the entry has the given tag (case-insensitive).
    #[must_use]
    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.iter().any(|t| t.eq_ignore_ascii_case(tag))
    }
}

/// One clickable segment in the browser breadcrumb bar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BreadcrumbSegment {
    pub label: String,
    /// Normalized target path (`""` for root).
    pub path: String,
}

/// Field used to sort visible asset browser entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SortField {
    #[default]
    Name,
    Kind,
    Size,
    Modified,
}

/// Sort direction applied to [`SortField`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SortOrder {
    #[default]
    Ascending,
    Descending,
}

/// Filtering rules applied when listing entries in [`AssetBrowserState`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetFilter {
    /// Case-insensitive substring query matched against entry name and path.
    pub query: String,
    /// Allowed asset kinds. Empty means all kinds are allowed.
    pub kinds: Vec<AssetKind>,
    /// Required tags (AND semantics, case-insensitive). Empty means no tag filter.
    pub tags: Vec<String>,
    /// Whether folders should be included in filtered results.
    pub include_folders: bool,
    /// When `false`, only direct children of the current folder are shown.
    /// When `true`, all descendants under the current folder are searched.
    pub recursive: bool,
}

impl Default for AssetFilter {
    fn default() -> Self {
        Self {
            query: String::new(),
            kinds: Vec::new(),
            tags: Vec::new(),
            include_folders: true,
            recursive: false,
        }
    }
}

impl AssetFilter {
    /// Clears query, kind, and tag filters while keeping traversal flags intact.
    pub fn clear(&mut self) {
        self.query.clear();
        self.kinds.clear();
        self.tags.clear();
    }

    /// Returns `true` if no query, kind, or tag constraints are active.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.query.trim().is_empty() && self.kinds.is_empty() && self.tags.is_empty()
    }

    /// Returns `true` if `entry` satisfies this filter's query, kind, and tag rules.
    #[must_use]
    pub fn matches(&self, entry: &AssetEntry) -> bool {
        if entry.is_folder() && !self.include_folders {
            return false;
        }

        if !self.kinds.is_empty() && !self.kinds.contains(&entry.kind) {
            return false;
        }

        for required_tag in &self.tags {
            let trimmed = required_tag.trim();
            if !trimmed.is_empty() && !entry.has_tag(trimmed) {
                return false;
            }
        }

        let q = self.query.trim();
        if !q.is_empty() {
            let q_lower = q.to_ascii_lowercase();
            let name_match = entry.name.to_ascii_lowercase().contains(&q_lower);
            let path_match = entry.path.to_ascii_lowercase().contains(&q_lower);
            if !name_match && !path_match {
                return false;
            }
        }

        true
    }
}

/// Errors produced by virtual asset browser navigation or mutation operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssetOpError {
    NotFound(AssetId),
    EmptyName,
    InvalidName { name: String, reason: &'static str },
    NameConflict { parent: String, name: String },
    TargetFolderNotFound(String),
    TargetNotAFolder(String),
    CannotMoveIntoSelfOrDescendant { source: String, target: String },
    SamePath,
}

impl fmt::Display for AssetOpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(id) => write!(f, "asset id {id} not found"),
            Self::EmptyName => f.write_str("asset name cannot be empty"),
            Self::InvalidName { name, reason } => {
                write!(f, "invalid asset name '{name}': {reason}")
            }
            Self::NameConflict { parent, name } => {
                if parent.is_empty() {
                    write!(f, "an entry named '{name}' already exists at root")
                } else {
                    write!(f, "an entry named '{name}' already exists in '{parent}'")
                }
            }
            Self::TargetFolderNotFound(path) => write!(f, "target folder '{path}' not found"),
            Self::TargetNotAFolder(path) => write!(f, "target path '{path}' is not a folder"),
            Self::CannotMoveIntoSelfOrDescendant { source, target } => {
                write!(
                    f,
                    "cannot move '{source}' into itself or descendant '{target}'"
                )
            }
            Self::SamePath => f.write_str("source and destination paths are identical"),
        }
    }
}

impl std::error::Error for AssetOpError {}

/// Pure-Rust view-model state for the virtual asset browser panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetBrowserState {
    root_label: String,
    current_path: String,
    history: Vec<String>,
    history_index: usize,
    entries: Vec<AssetEntry>,
    next_id: AssetId,
    selected_ids: Vec<AssetId>,
    pub filter: AssetFilter,
    pub sort_field: SortField,
    pub sort_order: SortOrder,
    pub folders_first: bool,
}

impl Default for AssetBrowserState {
    fn default() -> Self {
        Self::new()
    }
}

impl AssetBrowserState {
    /// Creates an empty asset browser rooted at `""` (displayed as `"Assets"`).
    #[must_use]
    pub fn new() -> Self {
        Self {
            root_label: String::from("Assets"),
            current_path: String::new(),
            history: vec![String::new()],
            history_index: 0,
            entries: Vec::new(),
            next_id: 1,
            selected_ids: Vec::new(),
            filter: AssetFilter::default(),
            sort_field: SortField::Name,
            sort_order: SortOrder::Ascending,
            folders_first: true,
        }
    }

    /// Sets the display label used for the root breadcrumb segment.
    pub fn set_root_label(&mut self, label: impl Into<String>) {
        let next = label.into();
        if !next.trim().is_empty() {
            self.root_label = next;
        }
    }

    /// Returns the display label used for the root breadcrumb segment.
    #[must_use]
    pub fn root_label(&self) -> &str {
        &self.root_label
    }

    /// Normalizes a virtual path: converts `\` to `/`, strips leading/trailing
    /// slashes, collapses duplicate separators, and resolves `.` / `..` safely.
    #[must_use]
    pub fn normalize_path(path: &str) -> String {
        let mut segments: Vec<&str> = Vec::new();
        for raw in path.split(['/', '\\']) {
            match raw {
                "" | "." => {}
                ".." => {
                    segments.pop();
                }
                seg => segments.push(seg),
            }
        }
        segments.join("/")
    }

    /// Validates a single file or folder name (not a full path).
    pub fn validate_name(name: &str) -> Result<(), AssetOpError> {
        if name.is_empty() || name.trim().is_empty() {
            return Err(AssetOpError::EmptyName);
        }
        if name == "." || name == ".." {
            return Err(AssetOpError::InvalidName {
                name: name.to_owned(),
                reason: "reserved relative path segment",
            });
        }
        if name.starts_with(' ') || name.ends_with(' ') {
            return Err(AssetOpError::InvalidName {
                name: name.to_owned(),
                reason: "leading or trailing whitespace is not allowed",
            });
        }
        if name.chars().any(|c| {
            matches!(
                c,
                '/' | '\\' | '\0' | '<' | '>' | ':' | '"' | '|' | '?' | '*'
            ) || c.is_control()
        }) {
            return Err(AssetOpError::InvalidName {
                name: name.to_owned(),
                reason: "contains forbidden path or control characters",
            });
        }
        Ok(())
    }

    /// Adds a new folder inside `parent_path`.
    pub fn add_folder(&mut self, parent_path: &str, name: &str) -> Result<AssetId, AssetOpError> {
        self.add_entry_internal(parent_path, name, AssetKind::Folder, 0, Vec::new(), 0)
    }

    /// Adds a new asset inside `parent_path`.
    pub fn add_asset(
        &mut self,
        parent_path: &str,
        name: &str,
        kind: AssetKind,
        size_bytes: u64,
        tags: Vec<String>,
        modified_unix: u64,
    ) -> Result<AssetId, AssetOpError> {
        self.add_entry_internal(parent_path, name, kind, size_bytes, tags, modified_unix)
    }

    fn add_entry_internal(
        &mut self,
        parent_path: &str,
        name: &str,
        kind: AssetKind,
        size_bytes: u64,
        tags: Vec<String>,
        modified_unix: u64,
    ) -> Result<AssetId, AssetOpError> {
        Self::validate_name(name)?;
        let parent = Self::normalize_path(parent_path);
        self.ensure_target_folder(&parent)?;

        if self.has_name_in_parent(&parent, name, None) {
            return Err(AssetOpError::NameConflict {
                parent,
                name: name.to_owned(),
            });
        }

        let id = self.next_id;
        self.next_id += 1;
        let path = join_path(&parent, name);
        let entry = AssetEntry {
            id,
            name: name.to_owned(),
            path,
            kind,
            size_bytes,
            tags,
            modified_unix,
        };
        self.entries.push(entry);
        Ok(id)
    }

    /// Returns all entries stored in the virtual browser.
    #[must_use]
    pub fn entries(&self) -> &[AssetEntry] {
        &self.entries
    }

    /// Looks up an entry by [`AssetId`].
    #[must_use]
    pub fn get(&self, id: AssetId) -> Option<&AssetEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Looks up an entry by virtual path (normalized automatically).
    #[must_use]
    pub fn get_by_path(&self, path: &str) -> Option<&AssetEntry> {
        let normalized = Self::normalize_path(path);
        self.entries.iter().find(|e| e.path == normalized)
    }

    /// Removes an entry (and all descendants if it is a folder), returning the removed entries.
    pub fn remove(&mut self, id: AssetId) -> Result<Vec<AssetEntry>, AssetOpError> {
        let target = self.get(id).ok_or(AssetOpError::NotFound(id))?.clone();
        let prefix = if target.is_folder() {
            Some(format!("{}/", target.path))
        } else {
            None
        };

        let mut removed = Vec::new();
        let mut kept = Vec::with_capacity(self.entries.len());
        for entry in self.entries.drain(..) {
            let is_match = entry.id == id
                || prefix
                    .as_ref()
                    .is_some_and(|p| entry.path.starts_with(p.as_str()));
            if is_match {
                removed.push(entry);
            } else {
                kept.push(entry);
            }
        }
        self.entries = kept;

        self.selected_ids
            .retain(|sel| !removed.iter().any(|r| r.id == *sel));

        if target.is_folder() && is_same_or_descendant(&self.current_path, &target.path) {
            let fallback = parent_of(&target.path).to_owned();
            self.current_path = fallback;
            self.history
                .retain(|h| !is_same_or_descendant(h, &target.path));
            if self.history.is_empty() {
                self.history.push(String::new());
            }
            self.history_index = self.history.len() - 1;
        }

        Ok(removed)
    }

    /// Returns the currently viewed normalized folder path (`""` for root).
    #[must_use]
    pub fn current_path(&self) -> &str {
        &self.current_path
    }

    /// Navigates to `path` (root or an existing folder), updating history.
    pub fn navigate_to(&mut self, path: &str) -> Result<(), AssetOpError> {
        let target = Self::normalize_path(path);
        self.ensure_target_folder(&target)?;
        if target == self.current_path {
            return Ok(());
        }
        // Drop any forward history entries when branching.
        self.history.truncate(self.history_index + 1);
        self.history.push(target.clone());
        self.history_index = self.history.len() - 1;
        self.current_path = target;
        Ok(())
    }

    /// Navigates to the parent folder of the current path. Returns `false` if already at root.
    pub fn navigate_up(&mut self) -> bool {
        if self.current_path.is_empty() {
            return false;
        }
        let parent = parent_of(&self.current_path).to_owned();
        self.navigate_to(&parent).is_ok()
    }

    /// Returns `true` if stepping backward in history is possible.
    #[must_use]
    pub const fn can_go_back(&self) -> bool {
        self.history_index > 0
    }

    /// Returns `true` if stepping forward in history is possible.
    #[must_use]
    pub fn can_go_forward(&self) -> bool {
        self.history_index + 1 < self.history.len()
    }

    /// Steps backward in navigation history. Returns `false` if already at the start.
    pub fn go_back(&mut self) -> bool {
        if !self.can_go_back() {
            return false;
        }
        self.history_index -= 1;
        self.current_path
            .clone_from(&self.history[self.history_index]);
        true
    }

    /// Steps forward in navigation history. Returns `false` if already at the end.
    pub fn go_forward(&mut self) -> bool {
        if !self.can_go_forward() {
            return false;
        }
        self.history_index += 1;
        self.current_path
            .clone_from(&self.history[self.history_index]);
        true
    }

    /// Returns the breadcrumb trail from root to [`Self::current_path`].
    #[must_use]
    pub fn breadcrumbs(&self) -> Vec<BreadcrumbSegment> {
        let mut crumbs = vec![BreadcrumbSegment {
            label: self.root_label.clone(),
            path: String::new(),
        }];
        if self.current_path.is_empty() {
            return crumbs;
        }
        let mut acc = String::new();
        for seg in self.current_path.split('/') {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(seg);
            crumbs.push(BreadcrumbSegment {
                label: seg.to_owned(),
                path: acc.clone(),
            });
        }
        crumbs
    }

    /// Returns direct child folders of `path`, sorted alphabetically.
    #[must_use]
    pub fn subfolders(&self, path: &str) -> Vec<&AssetEntry> {
        let normalized = Self::normalize_path(path);
        let mut folders: Vec<&AssetEntry> = self
            .entries
            .iter()
            .filter(|e| e.is_folder() && e.parent_path() == normalized)
            .collect();
        folders.sort_by(|a, b| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        });
        folders
    }

    /// Returns all unique tags across all entries, sorted alphabetically.
    #[must_use]
    pub fn all_tags(&self) -> Vec<String> {
        let mut set = BTreeSet::new();
        for entry in &self.entries {
            for tag in &entry.tags {
                let trimmed = tag.trim();
                if !trimmed.is_empty() {
                    set.insert(trimmed.to_owned());
                }
            }
        }
        set.into_iter().collect()
    }

    /// Returns entries visible in the current folder after applying `filter` and sorting.
    #[must_use]
    pub fn visible_entries(&self) -> Vec<&AssetEntry> {
        let mut result: Vec<&AssetEntry> = self
            .entries
            .iter()
            .filter(|entry| {
                let in_scope = if self.filter.recursive {
                    is_strict_descendant(&entry.path, &self.current_path)
                } else {
                    entry.parent_path() == self.current_path
                };
                in_scope && self.filter.matches(entry)
            })
            .collect();

        let sort_field = self.sort_field;
        let sort_order = self.sort_order;
        let folders_first = self.folders_first;

        result.sort_by(|a, b| {
            if folders_first && a.is_folder() != b.is_folder() {
                return b.is_folder().cmp(&a.is_folder());
            }

            let ord = match sort_field {
                SortField::Name => a
                    .name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
                    .then_with(|| a.name.cmp(&b.name)),
                SortField::Kind => a.kind.cmp(&b.kind).then_with(|| {
                    a.name
                        .to_ascii_lowercase()
                        .cmp(&b.name.to_ascii_lowercase())
                }),
                SortField::Size => a.size_bytes.cmp(&b.size_bytes).then_with(|| {
                    a.name
                        .to_ascii_lowercase()
                        .cmp(&b.name.to_ascii_lowercase())
                }),
                SortField::Modified => a.modified_unix.cmp(&b.modified_unix).then_with(|| {
                    a.name
                        .to_ascii_lowercase()
                        .cmp(&b.name.to_ascii_lowercase())
                }),
            };

            match sort_order {
                SortOrder::Ascending => ord,
                SortOrder::Descending => ord.reverse(),
            }
        });

        result
    }

    /// Validates renaming `id` to `new_name`, returning the resulting normalized path.
    pub fn validate_rename(&self, id: AssetId, new_name: &str) -> Result<String, AssetOpError> {
        let entry = self.get(id).ok_or(AssetOpError::NotFound(id))?;
        Self::validate_name(new_name)?;

        let parent = entry.parent_path();
        if self.has_name_in_parent(parent, new_name, Some(id)) {
            return Err(AssetOpError::NameConflict {
                parent: parent.to_owned(),
                name: new_name.to_owned(),
            });
        }

        let new_path = join_path(parent, new_name);
        if new_path == entry.path {
            return Err(AssetOpError::SamePath);
        }
        Ok(new_path)
    }

    /// Renames `id` to `new_name` (updating descendants if `id` is a folder).
    pub fn rename(&mut self, id: AssetId, new_name: &str) -> Result<String, AssetOpError> {
        let new_path = self.validate_rename(id, new_name)?;
        let (old_path, is_folder) = match self.get(id) {
            Some(entry) => (entry.path.clone(), entry.is_folder()),
            None => return Err(AssetOpError::NotFound(id)),
        };

        if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
            entry.name = new_name.to_owned();
            entry.path.clone_from(&new_path);
        }

        if is_folder {
            self.rewrite_descendant_paths(&old_path, &new_path);
        }
        Ok(new_path)
    }

    /// Validates moving `id` into `target_folder`, returning the resulting normalized path.
    pub fn validate_move(&self, id: AssetId, target_folder: &str) -> Result<String, AssetOpError> {
        let entry = self.get(id).ok_or(AssetOpError::NotFound(id))?;
        let target = Self::normalize_path(target_folder);
        self.ensure_target_folder(&target)?;

        if entry.is_folder() && is_same_or_descendant(&target, &entry.path) {
            return Err(AssetOpError::CannotMoveIntoSelfOrDescendant {
                source: entry.path.clone(),
                target,
            });
        }

        let new_path = join_path(&target, &entry.name);
        if new_path == entry.path {
            return Err(AssetOpError::SamePath);
        }

        if self.has_name_in_parent(&target, &entry.name, Some(id)) {
            return Err(AssetOpError::NameConflict {
                parent: target,
                name: entry.name.clone(),
            });
        }

        Ok(new_path)
    }

    /// Moves `id` into `target_folder` (updating descendants if `id` is a folder).
    pub fn move_entry(&mut self, id: AssetId, target_folder: &str) -> Result<String, AssetOpError> {
        let new_path = self.validate_move(id, target_folder)?;
        let (old_path, is_folder) = match self.get(id) {
            Some(entry) => (entry.path.clone(), entry.is_folder()),
            None => return Err(AssetOpError::NotFound(id)),
        };

        if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
            entry.path.clone_from(&new_path);
        }

        if is_folder {
            self.rewrite_descendant_paths(&old_path, &new_path);
        }
        Ok(new_path)
    }

    /// Selects a single entry (replacing any previous selection).
    pub fn select_single(&mut self, id: AssetId) {
        self.selected_ids.clear();
        if self.get(id).is_some() {
            self.selected_ids.push(id);
        }
    }

    /// Toggles selection membership for `id`.
    pub fn toggle_select(&mut self, id: AssetId) {
        if let Some(pos) = self.selected_ids.iter().position(|&sel| sel == id) {
            self.selected_ids.remove(pos);
        } else if self.get(id).is_some() {
            self.selected_ids.push(id);
        }
    }

    /// Clears the current selection.
    pub fn clear_selection(&mut self) {
        self.selected_ids.clear();
    }

    /// Returns all currently selected asset IDs.
    #[must_use]
    pub fn selected_ids(&self) -> &[AssetId] {
        &self.selected_ids
    }

    /// Returns the most recently selected asset ID, if any.
    #[must_use]
    pub fn primary_selection(&self) -> Option<AssetId> {
        self.selected_ids.last().copied()
    }

    fn ensure_target_folder(&self, normalized_path: &str) -> Result<(), AssetOpError> {
        if normalized_path.is_empty() {
            return Ok(());
        }
        match self.entries.iter().find(|e| e.path == normalized_path) {
            Some(entry) if entry.is_folder() => Ok(()),
            Some(_) => Err(AssetOpError::TargetNotAFolder(normalized_path.to_owned())),
            None => Err(AssetOpError::TargetFolderNotFound(
                normalized_path.to_owned(),
            )),
        }
    }

    fn has_name_in_parent(&self, parent: &str, name: &str, exclude_id: Option<AssetId>) -> bool {
        self.entries.iter().any(|e| {
            exclude_id != Some(e.id)
                && e.parent_path() == parent
                && e.name.eq_ignore_ascii_case(name)
        })
    }

    fn rewrite_descendant_paths(&mut self, old_root: &str, new_root: &str) {
        let old_prefix = format!("{old_root}/");
        for entry in &mut self.entries {
            if let Some(suffix) = entry.path.strip_prefix(&old_prefix) {
                entry.path = format!("{new_root}/{suffix}");
            }
        }
        if let Some(updated) = rewrite_path(&self.current_path, old_root, new_root) {
            self.current_path = updated;
        }
        for hist in &mut self.history {
            if let Some(updated) = rewrite_path(hist, old_root, new_root) {
                *hist = updated;
            }
        }
    }
}

fn parent_of(normalized_path: &str) -> &str {
    match normalized_path.rsplit_once('/') {
        Some((parent, _)) => parent,
        None => "",
    }
}

fn join_path(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

fn is_same_or_descendant(path: &str, ancestor: &str) -> bool {
    if ancestor.is_empty() {
        return true;
    }
    path == ancestor
        || path
            .strip_prefix(ancestor)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn is_strict_descendant(path: &str, ancestor: &str) -> bool {
    if ancestor.is_empty() {
        return !path.is_empty();
    }
    path.strip_prefix(ancestor)
        .is_some_and(|rest| rest.starts_with('/'))
}

fn rewrite_path(path: &str, old_root: &str, new_root: &str) -> Option<String> {
    if path == old_root {
        return Some(new_root.to_owned());
    }
    let old_prefix = format!("{old_root}/");
    path.strip_prefix(&old_prefix)
        .map(|suffix| format!("{new_root}/{suffix}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_browser() -> AssetBrowserState {
        let mut b = AssetBrowserState::new();
        b.add_folder("", "textures").unwrap();
        b.add_folder("", "models").unwrap();
        b.add_folder("textures", "env").unwrap();

        b.add_asset(
            "textures",
            "wood.png",
            AssetKind::Texture,
            4096,
            vec!["pbr".into(), "wood".into()],
            200,
        )
        .unwrap();
        b.add_asset(
            "textures",
            "stone.tga",
            AssetKind::Texture,
            8192,
            vec!["pbr".into(), "stone".into()],
            150,
        )
        .unwrap();
        b.add_asset(
            "textures/env",
            "sky.hdr",
            AssetKind::Texture,
            16384,
            vec!["hdr".into(), "sky".into()],
            300,
        )
        .unwrap();
        b.add_asset(
            "models",
            "crate.glb",
            AssetKind::Mesh,
            2048,
            vec!["prop".into(), "wood".into()],
            100,
        )
        .unwrap();
        b.add_asset(
            "",
            "main.scene",
            AssetKind::Scene,
            512,
            vec!["startup".into()],
            250,
        )
        .unwrap();
        b
    }

    #[test]
    fn normalize_path_handles_separators_and_relative_segments() {
        assert_eq!(AssetBrowserState::normalize_path(""), "");
        assert_eq!(AssetBrowserState::normalize_path("/"), "");
        assert_eq!(AssetBrowserState::normalize_path("  ").trim(), "");
        assert_eq!(
            AssetBrowserState::normalize_path(r"\textures\\env\.\sky.hdr/"),
            "textures/env/sky.hdr"
        );
        assert_eq!(
            AssetBrowserState::normalize_path("textures/env/../wood.png"),
            "textures/wood.png"
        );
        assert_eq!(AssetBrowserState::normalize_path("../../models"), "models");
    }

    #[test]
    fn asset_kind_from_extension() {
        assert_eq!(AssetKind::from_extension(".PNG"), AssetKind::Texture);
        assert_eq!(AssetKind::from_extension("glb"), AssetKind::Mesh);
        assert_eq!(AssetKind::from_extension("wgsl"), AssetKind::Shader);
        assert_eq!(AssetKind::from_extension("ogg"), AssetKind::Audio);
        assert_eq!(AssetKind::from_extension("unknown"), AssetKind::Other);
    }

    #[test]
    fn navigation_breadcrumbs_and_history_back_forward() {
        let mut b = sample_browser();
        assert_eq!(b.current_path(), "");
        assert!(!b.can_go_back());
        assert!(!b.can_go_forward());

        b.navigate_to("textures").unwrap();
        b.navigate_to("textures/env").unwrap();
        assert_eq!(b.current_path(), "textures/env");

        let crumbs = b.breadcrumbs();
        assert_eq!(crumbs.len(), 3);
        assert_eq!(crumbs[0].label, "Assets");
        assert_eq!(crumbs[0].path, "");
        assert_eq!(crumbs[1].label, "textures");
        assert_eq!(crumbs[1].path, "textures");
        assert_eq!(crumbs[2].label, "env");
        assert_eq!(crumbs[2].path, "textures/env");

        assert!(b.go_back());
        assert_eq!(b.current_path(), "textures");
        assert!(b.can_go_forward());

        assert!(b.go_back());
        assert_eq!(b.current_path(), "");
        assert!(!b.can_go_back());

        assert!(b.go_forward());
        assert_eq!(b.current_path(), "textures");

        // Branching drops old forward history ("textures/env").
        b.navigate_to("models").unwrap();
        assert!(!b.can_go_forward());
        assert!(b.go_back());
        assert_eq!(b.current_path(), "textures");
        assert!(b.navigate_up());
        assert_eq!(b.current_path(), "");
        assert!(!b.navigate_up());
    }

    #[test]
    fn navigate_to_rejects_missing_or_file_path() {
        let mut b = sample_browser();
        assert_eq!(
            b.navigate_to("missing"),
            Err(AssetOpError::TargetFolderNotFound("missing".into()))
        );
        assert_eq!(
            b.navigate_to("main.scene"),
            Err(AssetOpError::TargetNotAFolder("main.scene".into()))
        );
    }

    #[test]
    fn filter_by_query_kind_tag_and_recursive() {
        let mut b = sample_browser();

        // Root non-recursive: folders first, then main.scene.
        let names: Vec<&str> = b
            .visible_entries()
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(names, vec!["models", "textures", "main.scene"]);

        // Recursive tag filter across entire tree.
        b.filter.recursive = true;
        b.filter.include_folders = false;
        b.filter.tags = vec!["WOOD".into()];
        let wood: Vec<&str> = b
            .visible_entries()
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(wood, vec!["crate.glb", "wood.png"]);

        // Combine with kind filter.
        b.filter.kinds = vec![AssetKind::Texture];
        let wood_tex: Vec<&str> = b
            .visible_entries()
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(wood_tex, vec!["wood.png"]);

        // Query match on path segment.
        b.filter.clear();
        b.filter.query = "env/sky".into();
        let env_sky: Vec<&str> = b
            .visible_entries()
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(env_sky, vec!["sky.hdr"]);

        assert_eq!(
            b.all_tags(),
            vec!["hdr", "pbr", "prop", "sky", "startup", "stone", "wood"]
        );
    }

    #[test]
    fn sorting_size_descending() {
        let mut b = sample_browser();
        b.navigate_to("textures").unwrap();
        b.filter.include_folders = false;
        b.sort_field = SortField::Size;
        b.sort_order = SortOrder::Descending;
        let names: Vec<&str> = b
            .visible_entries()
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(names, vec!["stone.tga", "wood.png"]);
    }

    #[test]
    fn rename_validation_and_folder_cascade() {
        let mut b = sample_browser();
        let tex_id = b.get_by_path("textures").unwrap().id;
        let wood_id = b.get_by_path("textures/wood.png").unwrap().id;

        assert!(matches!(
            b.validate_rename(wood_id, ""),
            Err(AssetOpError::EmptyName)
        ));
        assert!(matches!(
            b.validate_rename(wood_id, "bad/name.png"),
            Err(AssetOpError::InvalidName { .. })
        ));
        assert!(matches!(
            b.validate_rename(wood_id, ".."),
            Err(AssetOpError::InvalidName { .. })
        ));
        assert!(matches!(
            b.validate_rename(wood_id, " leading.png"),
            Err(AssetOpError::InvalidName { .. })
        ));
        assert!(matches!(
            b.validate_rename(wood_id, "STONE.TGA"),
            Err(AssetOpError::NameConflict { .. })
        ));
        assert_eq!(
            b.validate_rename(wood_id, "wood.png"),
            Err(AssetOpError::SamePath)
        );

        b.navigate_to("textures/env").unwrap();
        let renamed = b.rename(tex_id, "materials").unwrap();
        assert_eq!(renamed, "materials");
        assert_eq!(b.current_path(), "materials/env");
        assert!(b.get_by_path("materials/wood.png").is_some());
        assert!(b.get_by_path("materials/env/sky.hdr").is_some());
    }

    #[test]
    fn move_validation_and_folder_cascade() {
        let mut b = sample_browser();
        let tex_id = b.get_by_path("textures").unwrap().id;
        let crate_id = b.get_by_path("models/crate.glb").unwrap().id;

        assert!(matches!(
            b.move_entry(tex_id, "textures"),
            Err(AssetOpError::CannotMoveIntoSelfOrDescendant { .. })
        ));
        assert!(matches!(
            b.move_entry(tex_id, "textures/env"),
            Err(AssetOpError::CannotMoveIntoSelfOrDescendant { .. })
        ));
        assert!(matches!(
            b.move_entry(crate_id, "models"),
            Err(AssetOpError::SamePath)
        ));
        assert!(matches!(
            b.move_entry(crate_id, "main.scene"),
            Err(AssetOpError::TargetNotAFolder(_))
        ));

        let moved_folder = b.move_entry(tex_id, "models").unwrap();
        assert_eq!(moved_folder, "models/textures");
        assert!(b.get_by_path("models/textures/env/sky.hdr").is_some());
    }

    #[test]
    fn remove_folder_clears_descendants_and_updates_current_path() {
        let mut b = sample_browser();
        let tex_id = b.get_by_path("textures").unwrap().id;
        let sky_id = b.get_by_path("textures/env/sky.hdr").unwrap().id;

        b.select_single(sky_id);
        b.navigate_to("textures/env").unwrap();

        let removed = b.remove(tex_id).unwrap();
        assert_eq!(removed.len(), 5);
        assert_eq!(b.current_path(), "");
        assert!(b.selected_ids().is_empty());
        assert!(b.get_by_path("textures/wood.png").is_none());
    }

    #[test]
    fn serde_round_trip() {
        let mut b = sample_browser();
        b.navigate_to("textures").unwrap();
        b.filter.tags.push("pbr".into());

        let json = serde_json::to_string(&b).unwrap();
        let restored: AssetBrowserState = serde_json::from_str(&json).unwrap();
        assert_eq!(b, restored);
    }
}
