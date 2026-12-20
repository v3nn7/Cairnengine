//! Project template catalog for Cairn Hub.
//!
//! Provides a structured catalog of starter project templates with category
//! grouping, composable tag and metadata filtering, relevance-ranked search,
//! similarity recommendations, and validated project manifest generation.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Current schema version emitted in generated [`ProjectManifest`] files.
pub const MANIFEST_SCHEMA_VERSION: u32 = 1;

/// Default engine version assigned to built-in templates.
pub const DEFAULT_ENGINE_VERSION: &str = "0.1.0";

/// High-level genre or purpose category for a project template.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemplateCategory {
    /// Minimal blank or bare-bones starting point.
    Starter,
    /// First-person or third-person action games.
    Action,
    /// 2D or 3D platforming games.
    Platformer,
    /// Role-playing and character-progression games.
    Rpg,
    /// Puzzle and logic games.
    Puzzle,
    /// Strategy, tactics, and management games.
    Strategy,
    /// Racing and vehicle simulation games.
    Racing,
    /// Physics, world, or systems simulation.
    Simulation,
    /// Virtual reality and spatial computing projects.
    Vr,
    /// Rendering, audio, VFX, or UI technology showcases.
    Showcase,
}

impl TemplateCategory {
    /// Returns every category in canonical display order.
    pub const fn all() -> &'static [Self] {
        &[
            Self::Starter,
            Self::Action,
            Self::Platformer,
            Self::Rpg,
            Self::Puzzle,
            Self::Strategy,
            Self::Racing,
            Self::Simulation,
            Self::Vr,
            Self::Showcase,
        ]
    }

    /// Returns the stable machine-readable slug for this category.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Starter => "starter",
            Self::Action => "action",
            Self::Platformer => "platformer",
            Self::Rpg => "rpg",
            Self::Puzzle => "puzzle",
            Self::Strategy => "strategy",
            Self::Racing => "racing",
            Self::Simulation => "simulation",
            Self::Vr => "vr",
            Self::Showcase => "showcase",
        }
    }

    /// Returns the human-readable label for UI display.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Starter => "Starter",
            Self::Action => "Action",
            Self::Platformer => "Platformer",
            Self::Rpg => "RPG",
            Self::Puzzle => "Puzzle",
            Self::Strategy => "Strategy",
            Self::Racing => "Racing",
            Self::Simulation => "Simulation",
            Self::Vr => "VR / XR",
            Self::Showcase => "Showcase",
        }
    }
}

impl fmt::Display for TemplateCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_name())
    }
}

impl FromStr for TemplateCategory {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "starter" | "empty" | "blank" => Ok(Self::Starter),
            "action" => Ok(Self::Action),
            "platformer" => Ok(Self::Platformer),
            "rpg" | "roleplaying" => Ok(Self::Rpg),
            "puzzle" => Ok(Self::Puzzle),
            "strategy" | "tactics" => Ok(Self::Strategy),
            "racing" | "driving" => Ok(Self::Racing),
            "simulation" | "sim" => Ok(Self::Simulation),
            "vr" | "xr" | "vr/xr" => Ok(Self::Vr),
            "showcase" | "demo" => Ok(Self::Showcase),
            other => Err(format!("unknown template category: {other}")),
        }
    }
}

/// Recommended experience level for working with a template.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Difficulty {
    /// Minimal setup and straightforward architecture.
    Beginner,
    /// Introduces multi-system workflows such as AI, animation, or state machines.
    Intermediate,
    /// Full-featured architecture with advanced rendering or networking patterns.
    Advanced,
}

impl Difficulty {
    /// Returns the human-readable label for this difficulty level.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Beginner => "Beginner",
            Self::Intermediate => "Intermediate",
            Self::Advanced => "Advanced",
        }
    }
}

impl fmt::Display for Difficulty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_name())
    }
}

impl FromStr for Difficulty {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "beginner" | "easy" => Ok(Self::Beginner),
            "intermediate" | "medium" => Ok(Self::Intermediate),
            "advanced" | "hard" => Ok(Self::Advanced),
            other => Err(format!("unknown difficulty: {other}")),
        }
    }
}

/// Default rendering pipeline configured by a template.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderPipeline {
    /// Lightweight unlit or minimal pipeline.
    Minimal,
    /// Dedicated 2D sprite and pixel-art renderer.
    Pixel2D,
    /// Single-pass forward PBR renderer.
    Forward,
    /// Clustered forward+ renderer for many dynamic lights.
    ForwardPlus,
    /// Deferred G-buffer PBR renderer.
    Deferred,
}

impl RenderPipeline {
    /// Returns the human-readable label for this render pipeline.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Minimal => "Minimal",
            Self::Pixel2D => "Pixel 2D",
            Self::Forward => "Forward PBR",
            Self::ForwardPlus => "Forward+",
            Self::Deferred => "Deferred PBR",
        }
    }
}

impl fmt::Display for RenderPipeline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_name())
    }
}

impl FromStr for RenderPipeline {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "minimal" => Ok(Self::Minimal),
            "pixel2d" | "pixel_2d" | "2d" => Ok(Self::Pixel2D),
            "forward" => Ok(Self::Forward),
            "forwardplus" | "forward_plus" | "forward+" => Ok(Self::ForwardPlus),
            "deferred" => Ok(Self::Deferred),
            other => Err(format!("unknown render pipeline: {other}")),
        }
    }
}

/// Target deployment platform supported by a template.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetPlatform {
    /// Microsoft Windows desktop.
    Windows,
    /// Apple macOS desktop.
    MacOs,
    /// Linux desktop.
    Linux,
    /// WebAssembly in the browser.
    WebAssembly,
    /// Android mobile devices.
    Android,
    /// Apple iOS mobile devices.
    Ios,
}

impl TargetPlatform {
    /// Returns the human-readable label for this platform.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::MacOs => "macOS",
            Self::Linux => "Linux",
            Self::WebAssembly => "WebAssembly",
            Self::Android => "Android",
            Self::Ios => "iOS",
        }
    }
}

impl fmt::Display for TargetPlatform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_name())
    }
}

impl FromStr for TargetPlatform {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "windows" | "win" => Ok(Self::Windows),
            "macos" | "mac" | "darwin" => Ok(Self::MacOs),
            "linux" => Ok(Self::Linux),
            "webassembly" | "wasm" | "web" => Ok(Self::WebAssembly),
            "android" => Ok(Self::Android),
            "ios" => Ok(Self::Ios),
            other => Err(format!("unknown target platform: {other}")),
        }
    }
}

/// Description of a single file generated when instantiating a template.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateFile {
    /// Relative path inside the created project directory (forward slashes).
    pub path: String,
    /// Human-readable description of the file's role.
    pub description: String,
    /// Whether this file serves as the project's primary entry point.
    pub is_entry_point: bool,
    /// Optional inline file content with `{{project_name}}`, `{{project_id}}`,
    /// and `{{author}}` placeholder tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_content: Option<String>,
}

impl TemplateFile {
    /// Creates a new template file descriptor.
    pub fn new(
        path: impl Into<String>,
        description: impl Into<String>,
        is_entry_point: bool,
    ) -> Self {
        Self {
            path: path.into(),
            description: description.into(),
            is_entry_point,
            template_content: None,
        }
    }

    /// Attaches inline template content containing placeholder tokens.
    #[must_use]
    pub fn with_content(mut self, content: impl Into<String>) -> Self {
        self.template_content = Some(content.into());
        self
    }

    fn validate(&self, template_id: &str) -> Result<(), GalleryError> {
        if !is_safe_relative_path(&self.path) {
            return Err(GalleryError::InvalidFilePath {
                template_id: template_id.to_owned(),
                path: self.path.clone(),
            });
        }
        Ok(())
    }
}

/// Complete metadata entry for a single project template in the catalog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateEntry {
    /// Unique lowercase identifier (ASCII alphanumeric, `-`, `_`).
    pub id: String,
    /// Display name shown in the hub UI.
    pub name: String,
    /// Concise single-sentence summary shown on template cards.
    pub summary: String,
    /// Detailed description shown in the template detail panel.
    pub description: String,
    /// Primary template category.
    pub category: TemplateCategory,
    /// Recommended developer experience level.
    pub difficulty: Difficulty,
    /// Default render pipeline configured by the template.
    pub pipeline: RenderPipeline,
    /// Normalized lowercase search/filter tags.
    pub tags: Vec<String>,
    /// Supported target platforms.
    pub platforms: Vec<TargetPlatform>,
    /// Minimum compatible Cairn Engine version.
    pub engine_version: String,
    /// Template author or organization name.
    pub author: String,
    /// Whether the template is highlighted in the featured row.
    pub featured: bool,
    /// Relative popularity score used for tie-breaking and sorting.
    pub popularity: u32,
    /// Estimated disk footprint in megabytes after scaffolding.
    pub estimated_disk_mb: u32,
    /// Engine modules or crates declared as dependencies.
    pub dependencies: Vec<String>,
    /// Scaffold files created when instantiating the template.
    pub files: Vec<TemplateFile>,
    /// Default project configuration key-value pairs.
    #[serde(default)]
    pub default_settings: BTreeMap<String, String>,
}

impl TemplateEntry {
    /// Returns `true` if the template contains `tag` (case-insensitive).
    pub fn has_tag(&self, tag: &str) -> bool {
        let needle = normalize_tag(tag);
        !needle.is_empty() && self.tags.iter().any(|t| normalize_tag(t) == needle)
    }

    /// Returns `true` if the template contains every tag in `tags`.
    pub fn has_all_tags(&self, tags: &[&str]) -> bool {
        tags.iter().all(|tag| self.has_tag(tag))
    }

    /// Returns `true` if `tags` is empty or the template contains at least one tag.
    pub fn has_any_tag(&self, tags: &[&str]) -> bool {
        tags.is_empty() || tags.iter().any(|tag| self.has_tag(tag))
    }

    /// Returns `true` if the template supports `platform`.
    pub fn supports_platform(&self, platform: TargetPlatform) -> bool {
        self.platforms.contains(&platform)
    }

    /// Validates template identifiers, name, and scaffold file paths.
    pub fn validate(&self) -> Result<(), GalleryError> {
        if !is_valid_template_id(&self.id) {
            return Err(GalleryError::InvalidTemplateId(self.id.clone()));
        }
        if self.name.trim().is_empty() {
            return Err(GalleryError::EmptyTemplateName(self.id.clone()));
        }
        for file in &self.files {
            file.validate(&self.id)?;
        }
        Ok(())
    }

    fn normalize(&mut self) {
        self.id = self.id.trim().to_ascii_lowercase();
        self.name = self.name.trim().to_owned();
        self.summary = self.summary.trim().to_owned();
        self.description = self.description.trim().to_owned();
        self.author = self.author.trim().to_owned();
        self.engine_version = self.engine_version.trim().to_owned();

        let mut seen_tags = BTreeSet::new();
        self.tags.retain_mut(|tag| {
            let norm = normalize_tag(tag);
            if norm.is_empty() || !seen_tags.insert(norm.clone()) {
                false
            } else {
                *tag = norm;
                true
            }
        });
        self.tags.sort();

        let mut seen_deps = BTreeSet::new();
        self.dependencies.retain(|dep| {
            let trimmed = dep.trim();
            !trimmed.is_empty() && seen_deps.insert(trimmed.to_owned())
        });
    }
}

/// Composable filter specification for querying a [`TemplateGallery`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TemplateFilter {
    /// Free-text search query. Empty or whitespace-only queries match everything.
    pub query: Option<String>,
    /// Optional exact category filter.
    pub category: Option<TemplateCategory>,
    /// Optional exact difficulty filter.
    pub difficulty: Option<Difficulty>,
    /// Optional exact render pipeline filter.
    pub pipeline: Option<RenderPipeline>,
    /// Optional required target platform filter.
    pub platform: Option<TargetPlatform>,
    /// Tags that must all be present on a matching template (AND semantics).
    pub required_tags: Vec<String>,
    /// Tags where at least one must be present if non-empty (OR semantics).
    pub any_tags: Vec<String>,
    /// If `true`, only featured templates match.
    pub featured_only: bool,
    /// Optional inclusive upper bound on estimated disk footprint (MB).
    pub max_disk_mb: Option<u32>,
}

impl TemplateFilter {
    /// Creates an empty filter matching all templates.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the free-text search query.
    #[must_use]
    pub fn with_query(mut self, query: impl Into<String>) -> Self {
        self.query = Some(query.into());
        self
    }

    /// Restricts results to a single category.
    #[must_use]
    pub fn with_category(mut self, category: TemplateCategory) -> Self {
        self.category = Some(category);
        self
    }

    /// Restricts results to a single difficulty level.
    #[must_use]
    pub fn with_difficulty(mut self, difficulty: Difficulty) -> Self {
        self.difficulty = Some(difficulty);
        self
    }

    /// Restricts results to a single render pipeline.
    #[must_use]
    pub fn with_pipeline(mut self, pipeline: RenderPipeline) -> Self {
        self.pipeline = Some(pipeline);
        self
    }

    /// Restricts results to templates supporting `platform`.
    #[must_use]
    pub fn with_platform(mut self, platform: TargetPlatform) -> Self {
        self.platform = Some(platform);
        self
    }

    /// Requires that matching templates contain `tag` (AND semantics).
    #[must_use]
    pub fn require_tag(mut self, tag: impl Into<String>) -> Self {
        let norm = normalize_tag(&tag.into());
        if !norm.is_empty() && !self.required_tags.contains(&norm) {
            self.required_tags.push(norm);
        }
        self
    }

    /// Requires that matching templates contain at least one added `any_tag` (OR semantics).
    #[must_use]
    pub fn any_tag(mut self, tag: impl Into<String>) -> Self {
        let norm = normalize_tag(&tag.into());
        if !norm.is_empty() && !self.any_tags.contains(&norm) {
            self.any_tags.push(norm);
        }
        self
    }

    /// Restricts results to featured templates only.
    #[must_use]
    pub fn featured_only(mut self) -> Self {
        self.featured_only = true;
        self
    }

    /// Restricts results to templates with disk footprint at most `max_mb`.
    #[must_use]
    pub fn max_disk_mb(mut self, max_mb: u32) -> Self {
        self.max_disk_mb = Some(max_mb);
        self
    }

    fn matches_metadata(&self, entry: &TemplateEntry) -> bool {
        if let Some(category) = self.category {
            if entry.category != category {
                return false;
            }
        }
        if let Some(difficulty) = self.difficulty {
            if entry.difficulty != difficulty {
                return false;
            }
        }
        if let Some(pipeline) = self.pipeline {
            if entry.pipeline != pipeline {
                return false;
            }
        }
        if let Some(platform) = self.platform {
            if !entry.supports_platform(platform) {
                return false;
            }
        }
        if self.featured_only && !entry.featured {
            return false;
        }
        if let Some(max_mb) = self.max_disk_mb {
            if entry.estimated_disk_mb > max_mb {
                return false;
            }
        }
        if !self.required_tags.iter().all(|tag| entry.has_tag(tag)) {
            return false;
        }
        if !self.any_tags.is_empty() && !self.any_tags.iter().any(|tag| entry.has_tag(tag)) {
            return false;
        }
        true
    }
}

/// Sort order applied to catalog query results.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortOrder {
    /// Highest search relevance first, then featured, popularity, and name.
    #[default]
    Relevance,
    /// Alphabetical ascending by display name.
    NameAsc,
    /// Alphabetical descending by display name.
    NameDesc,
    /// Highest popularity score first.
    Popularity,
    /// Smallest estimated disk footprint first.
    DiskSizeAsc,
    /// Easiest difficulty first.
    DifficultyAsc,
}

/// A template reference paired with its computed search relevance score.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScoredTemplate<'a> {
    /// Matching template entry.
    pub entry: &'a TemplateEntry,
    /// Relevance score (`0` when no search query was provided).
    pub score: u32,
}

/// Aggregated template count for a single tag.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagCount {
    /// Normalized lowercase tag name.
    pub tag: String,
    /// Number of templates carrying this tag.
    pub count: usize,
}

/// Aggregated statistics for a single [`TemplateCategory`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategorySummary {
    /// Category represented by this summary.
    pub category: TemplateCategory,
    /// Total templates in the category.
    pub count: usize,
    /// Featured templates in the category.
    pub featured_count: usize,
}

/// Errors produced by catalog registration, lookup, serialization, or manifest building.
#[derive(Debug)]
pub enum GalleryError {
    /// Attempted to register a template with an ID already present in the gallery.
    DuplicateId(String),
    /// Requested template ID does not exist in the gallery.
    TemplateNotFound(String),
    /// Template ID is empty or contains disallowed characters.
    InvalidTemplateId(String),
    /// Template display name is empty or whitespace-only.
    EmptyTemplateName(String),
    /// Scaffold file path is empty, absolute, or attempts directory traversal.
    InvalidFilePath {
        /// Owning template ID.
        template_id: String,
        /// Rejected path string.
        path: String,
    },
    /// Project name is empty or contains no alphanumeric characters for a slug.
    InvalidProjectName(String),
    /// Project directory path is empty or whitespace-only.
    InvalidProjectPath(String),
    /// JSON serialization or deserialization failed.
    JsonError(serde_json::Error),
}

impl fmt::Display for GalleryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateId(id) => write!(f, "duplicate template id: {id}"),
            Self::TemplateNotFound(id) => write!(f, "template not found: {id}"),
            Self::InvalidTemplateId(id) => write!(f, "invalid template id: {id}"),
            Self::EmptyTemplateName(id) => {
                write!(f, "template '{id}' must have a non-empty name")
            }
            Self::InvalidFilePath { template_id, path } => {
                write!(f, "template '{template_id}' has invalid file path: {path}")
            }
            Self::InvalidProjectName(name) => write!(f, "invalid project name: {name}"),
            Self::InvalidProjectPath(path) => write!(f, "invalid project directory: {path}"),
            Self::JsonError(err) => write!(f, "json error: {err}"),
        }
    }
}

impl std::error::Error for GalleryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::JsonError(err) => Some(err),
            _ => None,
        }
    }
}

impl From<serde_json::Error> for GalleryError {
    fn from(value: serde_json::Error) -> Self {
        Self::JsonError(value)
    }
}

/// Parameters for instantiating a [`ProjectManifest`] from a template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestRequest {
    /// ID of the source template in the gallery.
    pub template_id: String,
    /// User-chosen display name for the new project.
    pub project_name: String,
    /// Destination directory path for the new project.
    pub project_dir: String,
    /// Optional author override (defaults to the template's author).
    pub author: Option<String>,
    /// Optional engine version override (defaults to the template's version).
    pub engine_version: Option<String>,
    /// Additional tags to merge into the generated manifest.
    pub extra_tags: Vec<String>,
    /// Optional target platform override (defaults to the template's platforms).
    pub target_platforms: Option<Vec<TargetPlatform>>,
    /// Settings merged on top of the template's `default_settings`.
    pub settings_overrides: BTreeMap<String, String>,
    /// Creation timestamp as Unix epoch seconds.
    pub created_at_unix: u64,
}

impl ManifestRequest {
    /// Creates a new manifest request for the given template, project name, and path.
    pub fn new(
        template_id: impl Into<String>,
        project_name: impl Into<String>,
        project_dir: impl Into<String>,
    ) -> Self {
        Self {
            template_id: template_id.into(),
            project_name: project_name.into(),
            project_dir: project_dir.into(),
            author: None,
            engine_version: None,
            extra_tags: Vec::new(),
            target_platforms: None,
            settings_overrides: BTreeMap::new(),
            created_at_unix: 0,
        }
    }

    /// Overrides the manifest author.
    #[must_use]
    pub fn with_author(mut self, author: impl Into<String>) -> Self {
        self.author = Some(author.into());
        self
    }

    /// Overrides the target engine version.
    #[must_use]
    pub fn with_engine_version(mut self, version: impl Into<String>) -> Self {
        self.engine_version = Some(version.into());
        self
    }

    /// Adds an extra tag to the generated manifest.
    #[must_use]
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.extra_tags.push(tag.into());
        self
    }

    /// Overrides the supported target platform list.
    #[must_use]
    pub fn with_platforms(mut self, platforms: Vec<TargetPlatform>) -> Self {
        self.target_platforms = Some(platforms);
        self
    }

    /// Adds or overrides a single configuration setting.
    #[must_use]
    pub fn with_setting(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.settings_overrides.insert(key.into(), value.into());
        self
    }

    /// Sets the creation timestamp in Unix epoch seconds.
    #[must_use]
    pub fn with_created_at(mut self, unix_seconds: u64) -> Self {
        self.created_at_unix = unix_seconds;
        self
    }
}

/// Resolved project manifest written to disk when scaffolding from a template.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectManifest {
    /// Manifest format schema version.
    pub schema_version: u32,
    /// Slugified project identifier derived from `project_name`.
    pub project_id: String,
    /// Human-readable project display name.
    pub project_name: String,
    /// Target directory path for the project.
    pub project_dir: String,
    /// Source template ID used to generate this manifest.
    pub template_id: String,
    /// Source template display name.
    pub template_name: String,
    /// Category inherited from the template.
    pub category: TemplateCategory,
    /// Render pipeline inherited from the template.
    pub pipeline: RenderPipeline,
    /// Target Cairn Engine version.
    pub engine_version: String,
    /// Project author name.
    pub author: String,
    /// Sorted, deduplicated list of lowercase tags.
    pub tags: Vec<String>,
    /// Target platforms enabled for the project.
    pub platforms: Vec<TargetPlatform>,
    /// Engine modules and crate dependencies.
    pub dependencies: Vec<String>,
    /// Scaffold files with placeholder tokens resolved.
    pub files: Vec<TemplateFile>,
    /// Final merged configuration settings.
    pub settings: BTreeMap<String, String>,
    /// Creation timestamp as Unix epoch seconds.
    pub created_at_unix: u64,
}

impl ProjectManifest {
    /// Serializes this manifest as pretty-printed JSON.
    pub fn to_json_pretty(&self) -> Result<String, GalleryError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Deserializes a manifest from JSON.
    pub fn from_json(json: &str) -> Result<Self, GalleryError> {
        Ok(serde_json::from_str(json)?)
    }
}

/// In-memory catalog of project templates with filtering, ranking, and manifest building.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateGallery {
    entries: Vec<TemplateEntry>,
}

impl TemplateGallery {
    /// Creates an empty template gallery.
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Creates a gallery pre-populated with Cairn Engine's built-in templates.
    pub fn with_defaults() -> Self {
        let mut gallery = Self::new();
        for entry in builtin_templates() {
            // Built-in entries are statically defined and guaranteed valid with unique IDs.
            let _ = gallery.register(entry);
        }
        gallery
    }

    /// Normalizes, validates, and registers a new template entry.
    pub fn register(&mut self, mut entry: TemplateEntry) -> Result<(), GalleryError> {
        entry.normalize();
        entry.validate()?;
        if self.entries.iter().any(|existing| existing.id == entry.id) {
            return Err(GalleryError::DuplicateId(entry.id));
        }
        self.entries.push(entry);
        Ok(())
    }

    /// Removes and returns the template matching `id`, if present.
    pub fn remove(&mut self, id: &str) -> Option<TemplateEntry> {
        let key = id.trim().to_ascii_lowercase();
        let pos = self.entries.iter().position(|entry| entry.id == key)?;
        Some(self.entries.remove(pos))
    }

    /// Looks up a template by ID (case-insensitive).
    pub fn get(&self, id: &str) -> Option<&TemplateEntry> {
        let key = id.trim().to_ascii_lowercase();
        self.entries.iter().find(|entry| entry.id == key)
    }

    /// Returns the number of registered templates.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the catalog contains no templates.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns a slice of all registered templates in insertion order.
    pub fn all(&self) -> &[TemplateEntry] {
        &self.entries
    }

    /// Returns all featured templates ordered by popularity descending, then name.
    pub fn featured(&self) -> Vec<&TemplateEntry> {
        let mut items: Vec<&TemplateEntry> = self.entries.iter().filter(|e| e.featured).collect();
        items.sort_by(|a, b| {
            b.popularity
                .cmp(&a.popularity)
                .then_with(|| a.name.cmp(&b.name))
        });
        items
    }

    /// Returns per-category counts for categories that contain at least one template.
    pub fn categories(&self) -> Vec<CategorySummary> {
        let mut summaries = Vec::new();
        for &category in TemplateCategory::all() {
            let mut count = 0usize;
            let mut featured_count = 0usize;
            for entry in &self.entries {
                if entry.category == category {
                    count += 1;
                    if entry.featured {
                        featured_count += 1;
                    }
                }
            }
            if count > 0 {
                summaries.push(CategorySummary {
                    category,
                    count,
                    featured_count,
                });
            }
        }
        summaries
    }

    /// Returns every distinct tag with its template count, sorted by count desc then name asc.
    pub fn tags(&self) -> Vec<TagCount> {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for entry in &self.entries {
            for tag in &entry.tags {
                *counts.entry(tag.clone()).or_insert(0) += 1;
            }
        }
        let mut result: Vec<TagCount> = counts
            .into_iter()
            .map(|(tag, count)| TagCount { tag, count })
            .collect();
        result.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.tag.cmp(&b.tag)));
        result
    }

    /// Runs a relevance-ranked free-text search across all templates.
    pub fn search(&self, query: &str) -> Vec<ScoredTemplate<'_>> {
        let filter = TemplateFilter::new().with_query(query);
        self.query(&filter, SortOrder::Relevance)
    }

    /// Filters templates using `filter` and returns them in the default sort order.
    pub fn filter(&self, filter: &TemplateFilter) -> Vec<&TemplateEntry> {
        self.query(filter, SortOrder::Relevance)
            .into_iter()
            .map(|scored| scored.entry)
            .collect()
    }

    /// Filters, scores, and sorts templates according to `filter` and `sort`.
    pub fn query(&self, filter: &TemplateFilter, sort: SortOrder) -> Vec<ScoredTemplate<'_>> {
        let tokens = tokenize_query(filter.query.as_deref().unwrap_or(""));
        let mut results: Vec<ScoredTemplate<'_>> = self
            .entries
            .iter()
            .filter(|entry| filter.matches_metadata(entry))
            .filter_map(|entry| {
                if tokens.is_empty() {
                    Some(ScoredTemplate { entry, score: 0 })
                } else {
                    score_entry(entry, &tokens).map(|score| ScoredTemplate { entry, score })
                }
            })
            .collect();

        results.sort_by(|a, b| match sort {
            SortOrder::Relevance => b
                .score
                .cmp(&a.score)
                .then_with(|| b.entry.featured.cmp(&a.entry.featured))
                .then_with(|| b.entry.popularity.cmp(&a.entry.popularity))
                .then_with(|| a.entry.name.cmp(&b.entry.name)),
            SortOrder::NameAsc => a.entry.name.cmp(&b.entry.name),
            SortOrder::NameDesc => b.entry.name.cmp(&a.entry.name),
            SortOrder::Popularity => b
                .entry
                .popularity
                .cmp(&a.entry.popularity)
                .then_with(|| a.entry.name.cmp(&b.entry.name)),
            SortOrder::DiskSizeAsc => a
                .entry
                .estimated_disk_mb
                .cmp(&b.entry.estimated_disk_mb)
                .then_with(|| a.entry.name.cmp(&b.entry.name)),
            SortOrder::DifficultyAsc => a
                .entry
                .difficulty
                .cmp(&b.entry.difficulty)
                .then_with(|| b.entry.popularity.cmp(&a.entry.popularity))
                .then_with(|| a.entry.name.cmp(&b.entry.name)),
        });

        results
    }

    /// Suggests up to `limit` templates similar to `id` based on shared category,
    /// tags, render pipeline, and difficulty.
    pub fn related(&self, id: &str, limit: usize) -> Vec<&TemplateEntry> {
        if limit == 0 {
            return Vec::new();
        }
        let Some(target) = self.get(id) else {
            return Vec::new();
        };

        let mut scored: Vec<(u32, &TemplateEntry)> = self
            .entries
            .iter()
            .filter(|entry| entry.id != target.id)
            .filter_map(|entry| {
                let mut similarity = 0u32;
                if entry.category == target.category {
                    similarity += 40;
                }
                if entry.pipeline == target.pipeline {
                    similarity += 15;
                }
                if entry.difficulty == target.difficulty {
                    similarity += 10;
                }
                let shared_tags = entry
                    .tags
                    .iter()
                    .filter(|tag| target.tags.contains(tag))
                    .count() as u32;
                similarity += shared_tags * 12;

                (similarity > 0).then_some((similarity, entry))
            })
            .collect();

        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.popularity.cmp(&a.1.popularity))
                .then_with(|| a.1.name.cmp(&b.1.name))
        });

        scored
            .into_iter()
            .take(limit)
            .map(|(_, entry)| entry)
            .collect()
    }

    /// Builds a validated [`ProjectManifest`] from `request` and the referenced template.
    pub fn build_manifest(
        &self,
        request: &ManifestRequest,
    ) -> Result<ProjectManifest, GalleryError> {
        let template = self
            .get(&request.template_id)
            .ok_or_else(|| GalleryError::TemplateNotFound(request.template_id.clone()))?;

        let project_name = request.project_name.trim();
        let project_id = slugify(project_name);
        if project_name.is_empty() || project_id.is_empty() {
            return Err(GalleryError::InvalidProjectName(
                request.project_name.clone(),
            ));
        }

        let project_dir = request.project_dir.trim();
        if project_dir.is_empty() {
            return Err(GalleryError::InvalidProjectPath(
                request.project_dir.clone(),
            ));
        }

        let author = request
            .author
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&template.author)
            .to_owned();

        let engine_version = request
            .engine_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&template.engine_version)
            .to_owned();

        let mut tag_set: BTreeSet<String> = template.tags.iter().cloned().collect();
        for extra in &request.extra_tags {
            let norm = normalize_tag(extra);
            if !norm.is_empty() {
                tag_set.insert(norm);
            }
        }
        let tags: Vec<String> = tag_set.into_iter().collect();

        let platforms = match &request.target_platforms {
            Some(override_list) if !override_list.is_empty() => override_list.clone(),
            _ => template.platforms.clone(),
        };

        let mut settings = template.default_settings.clone();
        for (key, value) in &request.settings_overrides {
            settings.insert(key.clone(), value.clone());
        }

        let files = template
            .files
            .iter()
            .map(|file| TemplateFile {
                path: file.path.clone(),
                description: file.description.clone(),
                is_entry_point: file.is_entry_point,
                template_content: file.template_content.as_ref().map(|content| {
                    content
                        .replace("{{project_name}}", project_name)
                        .replace("{{project_id}}", &project_id)
                        .replace("{{author}}", &author)
                }),
            })
            .collect();

        Ok(ProjectManifest {
            schema_version: MANIFEST_SCHEMA_VERSION,
            project_id,
            project_name: project_name.to_owned(),
            project_dir: project_dir.to_owned(),
            template_id: template.id.clone(),
            template_name: template.name.clone(),
            category: template.category,
            pipeline: template.pipeline,
            engine_version,
            author,
            tags,
            platforms,
            dependencies: template.dependencies.clone(),
            files,
            settings,
            created_at_unix: request.created_at_unix,
        })
    }

    /// Serializes the entire gallery to pretty-printed JSON.
    pub fn to_json(&self) -> Result<String, GalleryError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Deserializes and validates a gallery from JSON, rejecting duplicate IDs.
    pub fn from_json(json: &str) -> Result<Self, GalleryError> {
        let raw: Self = serde_json::from_str(json)?;
        let mut gallery = Self::new();
        for entry in raw.entries {
            gallery.register(entry)?;
        }
        Ok(gallery)
    }
}

fn normalize_tag(tag: &str) -> String {
    tag.trim().to_ascii_lowercase()
}

fn is_valid_template_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

fn is_safe_relative_path(path: &str) -> bool {
    if path.is_empty() || path.starts_with('/') || path.starts_with('\\') {
        return false;
    }
    // Reject Windows drive prefixes like "C:\...".
    if path.len() >= 2 && path.as_bytes()[1] == b':' {
        return false;
    }
    !path
        .split(['/', '\\'])
        .any(|segment| segment.is_empty() || segment == "..")
}

fn slugify(input: &str) -> String {
    let mut slug = String::new();
    let mut pending_dash = false;

    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            if pending_dash && !slug.is_empty() {
                slug.push('-');
            }
            slug.push(ch.to_ascii_lowercase());
            pending_dash = false;
        } else if !slug.is_empty() {
            pending_dash = true;
        }
    }

    slug
}

fn tokenize_query(query: &str) -> Vec<String> {
    query
        .split_whitespace()
        .map(|token| token.to_ascii_lowercase())
        .filter(|token| !token.is_empty())
        .collect()
}

fn score_entry(entry: &TemplateEntry, tokens: &[String]) -> Option<u32> {
    let id = entry.id.to_ascii_lowercase();
    let name = entry.name.to_ascii_lowercase();
    let summary = entry.summary.to_ascii_lowercase();
    let description = entry.description.to_ascii_lowercase();
    let author = entry.author.to_ascii_lowercase();
    let category_slug = entry.category.as_str();
    let category_name = entry.category.display_name().to_ascii_lowercase();

    let mut total_score = 0u32;

    for token in tokens {
        let mut token_score = 0u32;

        if id == *token {
            token_score += 120;
        } else if id.starts_with(token) {
            token_score += 75;
        } else if id.contains(token) {
            token_score += 40;
        }

        if name == *token {
            token_score += 100;
        } else if name.starts_with(token) {
            token_score += 65;
        } else if name.split_whitespace().any(|word| word == token) {
            token_score += 50;
        } else if name.contains(token) {
            token_score += 35;
        }

        if entry.tags.iter().any(|tag| tag == token) {
            token_score += 55;
        } else if entry.tags.iter().any(|tag| tag.starts_with(token)) {
            token_score += 30;
        } else if entry.tags.iter().any(|tag| tag.contains(token)) {
            token_score += 18;
        }

        if category_slug == token.as_str() || category_name == *token {
            token_score += 40;
        } else if category_name.contains(token) {
            token_score += 20;
        }

        if summary.contains(token) {
            token_score += 15;
        }
        if description.contains(token) {
            token_score += 8;
        }
        if author.contains(token) {
            token_score += 6;
        }

        // Multi-token search uses AND semantics: every token must match something.
        if token_score == 0 {
            return None;
        }
        total_score += token_score;
    }

    // Small bonus for matching the full multi-word phrase inside the display name.
    if tokens.len() > 1 {
        let phrase = tokens.join(" ");
        if name.contains(&phrase) {
            total_score += 35;
        }
    }

    Some(total_score)
}

fn desktop_and_web() -> Vec<TargetPlatform> {
    vec![
        TargetPlatform::Windows,
        TargetPlatform::MacOs,
        TargetPlatform::Linux,
        TargetPlatform::WebAssembly,
    ]
}

fn desktop_only() -> Vec<TargetPlatform> {
    vec![
        TargetPlatform::Windows,
        TargetPlatform::MacOs,
        TargetPlatform::Linux,
    ]
}

fn all_platforms() -> Vec<TargetPlatform> {
    vec![
        TargetPlatform::Windows,
        TargetPlatform::MacOs,
        TargetPlatform::Linux,
        TargetPlatform::WebAssembly,
        TargetPlatform::Android,
        TargetPlatform::Ios,
    ]
}

fn settings(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn builtin_templates() -> Vec<TemplateEntry> {
    vec![
        TemplateEntry {
            id: "empty-3d".to_owned(),
            name: "Empty 3D Project".to_owned(),
            summary: "Minimal 3D scene with a directional light, camera, and ground plane.".to_owned(),
            description: "Clean starting point for custom 3D experiences with zero gameplay assumptions.".to_owned(),
            category: TemplateCategory::Starter,
            difficulty: Difficulty::Beginner,
            pipeline: RenderPipeline::Forward,
            tags: vec!["3d".to_owned(), "minimal".to_owned(), "starter".to_owned(), "pbr".to_owned()],
            platforms: all_platforms(),
            engine_version: DEFAULT_ENGINE_VERSION.to_owned(),
            author: "Cairn Team".to_owned(),
            featured: true,
            popularity: 980,
            estimated_disk_mb: 12,
            dependencies: vec!["cairn-scene".to_owned(), "cairn-render".to_owned()],
            files: vec![
                TemplateFile::new("src/main.rs", "Application entry point", true)
                    .with_content("// {{project_name}} ({{project_id}}) by {{author}}\nfn main() {}\n"),
                TemplateFile::new("assets/scenes/main.scene", "Default empty 3D scene", false),
            ],
            default_settings: settings(&[("msaa", "4"), ("vsync", "true"), ("window_title", "New 3D Project")]),
        },
        TemplateEntry {
            id: "empty-2d".to_owned(),
            name: "Empty 2D Project".to_owned(),
            summary: "Lightweight 2D workspace configured for crisp sprites and tilemaps.".to_owned(),
            description: "Fast-compiling starter using the Pixel 2D pipeline with orthographic camera defaults.".to_owned(),
            category: TemplateCategory::Starter,
            difficulty: Difficulty::Beginner,
            pipeline: RenderPipeline::Pixel2D,
            tags: vec!["2d".to_owned(), "sprites".to_owned(), "minimal".to_owned(), "starter".to_owned()],
            platforms: all_platforms(),
            engine_version: DEFAULT_ENGINE_VERSION.to_owned(),
            author: "Cairn Team".to_owned(),
            featured: true,
            popularity: 940,
            estimated_disk_mb: 8,
            dependencies: vec!["cairn-scene".to_owned(), "cairn-render".to_owned()],
            files: vec![
                TemplateFile::new("src/main.rs", "Application entry point", true)
                    .with_content("// {{project_name}} by {{author}}\nfn main() {}\n"),
                TemplateFile::new("assets/scenes/level_01.scene", "Starter 2D scene", false),
            ],
            default_settings: settings(&[("pixel_snap", "true"), ("vsync", "true")]),
        },
        TemplateEntry {
            id: "fps-arena".to_owned(),
            name: "First-Person Arena".to_owned(),
            summary: "Responsive first-person controller with physics, weapons, and graybox arena.".to_owned(),
            description: "Includes mouse-look camera rig, coyote-time jumping, hitscan raycasts, and HUD reticle.".to_owned(),
            category: TemplateCategory::Action,
            difficulty: Difficulty::Intermediate,
            pipeline: RenderPipeline::ForwardPlus,
            tags: vec!["3d".to_owned(), "fps".to_owned(), "shooter".to_owned(), "physics".to_owned(), "audio".to_owned()],
            platforms: desktop_only(),
            engine_version: DEFAULT_ENGINE_VERSION.to_owned(),
            author: "Cairn Team".to_owned(),
            featured: true,
            popularity: 910,
            estimated_disk_mb: 86,
            dependencies: vec![
                "cairn-scene".to_owned(),
                "cairn-render".to_owned(),
                "cairn-physics".to_owned(),
                "cairn-audio".to_owned(),
            ],
            files: vec![
                TemplateFile::new("src/main.rs", "Game bootstrap", true),
                TemplateFile::new("src/player.rs", "First-person controller", false),
                TemplateFile::new("assets/maps/arena.scene", "Graybox arena level", false),
            ],
            default_settings: settings(&[("fov_degrees", "90"), ("mouse_sensitivity", "0.002")]),
        },
        TemplateEntry {
            id: "2d-platformer".to_owned(),
            name: "2D Precision Platformer".to_owned(),
            summary: "Tight side-scrolling platformer with tilemap levels and dash mechanics.".to_owned(),
            description: "Features coyote time, jump buffering, moving platforms, checkpoints, and parallax skies.".to_owned(),
            category: TemplateCategory::Platformer,
            difficulty: Difficulty::Beginner,
            pipeline: RenderPipeline::Pixel2D,
            tags: vec!["2d".to_owned(), "platformer".to_owned(), "tilemap".to_owned(), "physics".to_owned(), "pixel-art".to_owned()],
            platforms: all_platforms(),
            engine_version: DEFAULT_ENGINE_VERSION.to_owned(),
            author: "Cairn Team".to_owned(),
            featured: true,
            popularity: 880,
            estimated_disk_mb: 32,
            dependencies: vec!["cairn-scene".to_owned(), "cairn-render".to_owned(), "cairn-audio".to_owned()],
            files: vec![
                TemplateFile::new("src/main.rs", "Game loop", true),
                TemplateFile::new("src/controller.rs", "Platformer movement state machine", false),
                TemplateFile::new("assets/levels/world_1.tmx", "Starter tilemap level", false),
            ],
            default_settings: settings(&[("gravity", "-1200"), ("fixed_timestep_hz", "60")]),
        },
        TemplateEntry {
            id: "isometric-rpg".to_owned(),
            name: "Isometric Action RPG".to_owned(),
            summary: "Top-down RPG foundation with inventory, dialogue trees, and quest tracking.".to_owned(),
            description: "Complete data-driven setup with character stats, loot tables, click-to-move navigation, and NPC dialogue.".to_owned(),
            category: TemplateCategory::Rpg,
            difficulty: Difficulty::Advanced,
            pipeline: RenderPipeline::Deferred,
            tags: vec!["3d".to_owned(), "rpg".to_owned(), "isometric".to_owned(), "ai".to_owned(), "ui".to_owned()],
            platforms: desktop_only(),
            engine_version: DEFAULT_ENGINE_VERSION.to_owned(),
            author: "Cairn Team".to_owned(),
            featured: false,
            popularity: 820,
            estimated_disk_mb: 140,
            dependencies: vec![
                "cairn-scene".to_owned(),
                "cairn-render".to_owned(),
                "cairn-physics".to_owned(),
                "cairn-ai".to_owned(),
            ],
            files: vec![
                TemplateFile::new("src/main.rs", "Game entry point", true),
                TemplateFile::new("src/inventory.rs", "Item and inventory system", false),
                TemplateFile::new("assets/data/quests.json", "Starter quest definitions", false),
            ],
            default_settings: settings(&[("camera_angle", "45"), ("shadow_resolution", "2048")]),
        },
        TemplateEntry {
            id: "grid-puzzle".to_owned(),
            name: "Grid Puzzle Kit".to_owned(),
            summary: "Turn-based grid puzzle template with undo stack and level selector.".to_owned(),
            description: "Great for Sokoban, match-3, or logic puzzles with deterministic state transitions and tweened animations.".to_owned(),
            category: TemplateCategory::Puzzle,
            difficulty: Difficulty::Beginner,
            pipeline: RenderPipeline::Pixel2D,
            tags: vec!["2d".to_owned(), "puzzle".to_owned(), "turn-based".to_owned(), "ui".to_owned(), "web".to_owned()],
            platforms: all_platforms(),
            engine_version: DEFAULT_ENGINE_VERSION.to_owned(),
            author: "Cairn Team".to_owned(),
            featured: false,
            popularity: 760,
            estimated_disk_mb: 18,
            dependencies: vec!["cairn-scene".to_owned(), "cairn-render".to_owned()],
            files: vec![
                TemplateFile::new("src/main.rs", "Puzzle runtime", true),
                TemplateFile::new("src/board.rs", "Grid state and undo history", false),
            ],
            default_settings: settings(&[("grid_width", "8"), ("grid_height", "8")]),
        },
        TemplateEntry {
            id: "rts-skirmish".to_owned(),
            name: "Tactical RTS Skirmish".to_owned(),
            summary: "Unit selection, pathfinding, fog of war, and resource harvesting starter.".to_owned(),
            description: "Demonstrates scalable ECS queries for hundreds of units with box selection and group formations.".to_owned(),
            category: TemplateCategory::Strategy,
            difficulty: Difficulty::Advanced,
            pipeline: RenderPipeline::ForwardPlus,
            tags: vec!["3d".to_owned(), "strategy".to_owned(), "rts".to_owned(), "ai".to_owned(), "ecs".to_owned()],
            platforms: desktop_only(),
            engine_version: DEFAULT_ENGINE_VERSION.to_owned(),
            author: "Cairn Team".to_owned(),
            featured: false,
            popularity: 710,
            estimated_disk_mb: 112,
            dependencies: vec!["cairn-scene".to_owned(), "cairn-render".to_owned(), "cairn-ai".to_owned()],
            files: vec![
                TemplateFile::new("src/main.rs", "RTS simulation bootstrap", true),
                TemplateFile::new("src/pathfinding.rs", "Flow-field navigation", false),
            ],
            default_settings: settings(&[("max_units", "500"), ("fog_of_war", "true")]),
        },
        TemplateEntry {
            id: "arcade-racer".to_owned(),
            name: "Arcade Vehicle Racer".to_owned(),
            summary: "Drift-tuned raycast vehicle controller with lap timer and spline track.".to_owned(),
            description: "Includes checkpoint validation, boost pads, chase camera smoothing, and ghost replay hooks.".to_owned(),
            category: TemplateCategory::Racing,
            difficulty: Difficulty::Intermediate,
            pipeline: RenderPipeline::Forward,
            tags: vec!["3d".to_owned(), "racing".to_owned(), "vehicles".to_owned(), "physics".to_owned()],
            platforms: desktop_and_web(),
            engine_version: DEFAULT_ENGINE_VERSION.to_owned(),
            author: "Cairn Team".to_owned(),
            featured: false,
            popularity: 790,
            estimated_disk_mb: 64,
            dependencies: vec!["cairn-scene".to_owned(), "cairn-render".to_owned(), "cairn-physics".to_owned()],
            files: vec![
                TemplateFile::new("src/main.rs", "Racing game entry point", true),
                TemplateFile::new("src/vehicle.rs", "Suspension and drift physics", false),
            ],
            default_settings: settings(&[("laps", "3"), ("drift_assist", "true")]),
        },
        TemplateEntry {
            id: "physics-sandbox".to_owned(),
            name: "Physics Sandbox".to_owned(),
            summary: "Interactive rigid-body playground with joints, ragdolls, and debug gizmos.".to_owned(),
            description: "Benchmark and prototype rigid bodies, constraints, triggers, and impulse tools in real time.".to_owned(),
            category: TemplateCategory::Simulation,
            difficulty: Difficulty::Intermediate,
            pipeline: RenderPipeline::Forward,
            tags: vec!["3d".to_owned(), "physics".to_owned(), "sandbox".to_owned(), "debug".to_owned()],
            platforms: desktop_and_web(),
            engine_version: DEFAULT_ENGINE_VERSION.to_owned(),
            author: "Cairn Team".to_owned(),
            featured: false,
            popularity: 840,
            estimated_disk_mb: 42,
            dependencies: vec!["cairn-scene".to_owned(), "cairn-render".to_owned(), "cairn-physics".to_owned()],
            files: vec![
                TemplateFile::new("src/main.rs", "Sandbox launcher", true),
                TemplateFile::new("src/spawner.rs", "Interactive prop spawner", false),
            ],
            default_settings: settings(&[("solver_iterations", "8"), ("show_colliders", "true")]),
        },
        TemplateEntry {
            id: "pbr-showcase".to_owned(),
            name: "PBR & Lighting Showcase".to_owned(),
            summary: "Gallery scene demonstrating metallic-roughness materials, IBL, and volumetric fog.".to_owned(),
            description: "Reference scene for validating shader graphs, HDR tone mapping, and screen-space reflections.".to_owned(),
            category: TemplateCategory::Showcase,
            difficulty: Difficulty::Beginner,
            pipeline: RenderPipeline::Deferred,
            tags: vec!["3d".to_owned(), "pbr".to_owned(), "lighting".to_owned(), "vfx".to_owned(), "showcase".to_owned()],
            platforms: desktop_only(),
            engine_version: DEFAULT_ENGINE_VERSION.to_owned(),
            author: "Cairn Team".to_owned(),
            featured: true,
            popularity: 860,
            estimated_disk_mb: 165,
            dependencies: vec!["cairn-scene".to_owned(), "cairn-render".to_owned()],
            files: vec![
                TemplateFile::new("src/main.rs", "Showcase runner", true),
                TemplateFile::new("assets/scenes/gallery.scene", "Material calibration scene", false),
            ],
            default_settings: settings(&[("hdr", "true"), ("tone_mapper", "aces")]),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entry(id: &str, name: &str, category: TemplateCategory) -> TemplateEntry {
        TemplateEntry {
            id: id.to_owned(),
            name: name.to_owned(),
            summary: format!("Summary for {name}"),
            description: format!("Detailed description for {name}"),
            category,
            difficulty: Difficulty::Beginner,
            pipeline: RenderPipeline::Forward,
            tags: vec![" 3D ".to_owned(), "Test".to_owned(), "test".to_owned()],
            platforms: vec![TargetPlatform::Windows, TargetPlatform::Linux],
            engine_version: DEFAULT_ENGINE_VERSION.to_owned(),
            author: "Tester".to_owned(),
            featured: false,
            popularity: 100,
            estimated_disk_mb: 20,
            dependencies: vec!["cairn-scene".to_owned(), "cairn-scene".to_owned()],
            files: vec![
                TemplateFile::new("src/main.rs", "Entry point", true)
                    .with_content("// {{project_name}} ({{project_id}}) - {{author}}"),
            ],
            default_settings: settings(&[("vsync", "true"), ("msaa", "2")]),
        }
    }

    #[test]
    fn defaults_are_valid_and_populated() {
        let gallery = TemplateGallery::with_defaults();
        assert!(!gallery.is_empty());
        assert!(gallery.len() >= 10);

        let mut ids = BTreeSet::new();
        for entry in gallery.all() {
            assert!(
                entry.validate().is_ok(),
                "invalid built-in template: {}",
                entry.id
            );
            assert!(ids.insert(entry.id.clone()), "duplicate id: {}", entry.id);
        }
        assert!(gallery.get("EMPTY-3D").is_some());
    }

    #[test]
    fn register_normalizes_and_validates() {
        let mut gallery = TemplateGallery::new();
        gallery
            .register(sample_entry(
                "  My-Template_1 ",
                "  My Template  ",
                TemplateCategory::Starter,
            ))
            .expect("should register valid entry");

        let stored = gallery
            .get("my-template_1")
            .expect("id should be normalized");
        assert_eq!(stored.name, "My Template");
        assert_eq!(stored.tags, vec!["3d".to_owned(), "test".to_owned()]);
        assert_eq!(stored.dependencies, vec!["cairn-scene".to_owned()]);

        // Duplicate rejection (case-insensitive after normalization).
        let err = gallery
            .register(sample_entry(
                "my-template_1",
                "Duplicate",
                TemplateCategory::Starter,
            ))
            .unwrap_err();
        assert!(matches!(err, GalleryError::DuplicateId(_)));

        // Invalid ID rejected.
        let err = gallery
            .register(sample_entry("bad id!", "Bad", TemplateCategory::Starter))
            .unwrap_err();
        assert!(matches!(err, GalleryError::InvalidTemplateId(_)));

        // Empty name rejected.
        let err = gallery
            .register(sample_entry("valid-id", "   ", TemplateCategory::Starter))
            .unwrap_err();
        assert!(matches!(err, GalleryError::EmptyTemplateName(_)));

        // Path traversal rejected.
        let mut bad_path = sample_entry("path-check", "Path Check", TemplateCategory::Starter);
        bad_path
            .files
            .push(TemplateFile::new("../secret.txt", "Oops", false));
        let err = gallery.register(bad_path).unwrap_err();
        assert!(matches!(err, GalleryError::InvalidFilePath { .. }));

        // Remove returns entry and shrinks catalog.
        assert!(gallery.remove("MY-TEMPLATE_1").is_some());
        assert!(gallery.is_empty());
    }

    #[test]
    fn rejects_absolute_and_windows_drive_file_paths() {
        let mut gallery = TemplateGallery::new();
        for bad in ["/etc/passwd", "\\windows\\system32", "C:\\temp\\a.rs", ""] {
            let mut entry = sample_entry("abs-test", "Abs Test", TemplateCategory::Starter);
            entry.files = vec![TemplateFile::new(bad, "bad", false)];
            let err = gallery.register(entry).unwrap_err();
            assert!(
                matches!(err, GalleryError::InvalidFilePath { .. }),
                "expected InvalidFilePath for {bad:?}"
            );
        }
    }

    #[test]
    fn category_and_tag_aggregations_are_sorted() {
        let gallery = TemplateGallery::with_defaults();
        let categories = gallery.categories();
        assert!(!categories.is_empty());
        let total: usize = categories.iter().map(|c| c.count).sum();
        assert_eq!(total, gallery.len());

        let starter = categories
            .iter()
            .find(|c| c.category == TemplateCategory::Starter)
            .expect("starter category should exist");
        assert_eq!(starter.count, 2);
        assert_eq!(starter.featured_count, 2);

        let tags = gallery.tags();
        assert!(!tags.is_empty());
        assert_eq!(tags[0].tag, "3d");
        for pair in tags.windows(2) {
            assert!(
                pair[0].count > pair[1].count
                    || (pair[0].count == pair[1].count && pair[0].tag < pair[1].tag)
            );
        }
    }

    #[test]
    fn filter_supports_metadata_and_tag_logic() {
        let gallery = TemplateGallery::with_defaults();

        let featured_beginners = gallery.filter(
            &TemplateFilter::new()
                .with_difficulty(Difficulty::Beginner)
                .featured_only(),
        );
        assert!(!featured_beginners.is_empty());
        assert!(
            featured_beginners
                .iter()
                .all(|e| e.featured && e.difficulty == Difficulty::Beginner)
        );

        let physics_desktop = gallery.filter(
            &TemplateFilter::new()
                .require_tag("3D")
                .require_tag("physics")
                .with_platform(TargetPlatform::WebAssembly),
        );
        assert_eq!(physics_desktop.len(), 2);
        assert!(
            physics_desktop
                .iter()
                .all(|e| e.has_all_tags(&["3d", "physics"]))
        );

        let either_tag = gallery.filter(
            &TemplateFilter::new()
                .any_tag("rts")
                .any_tag("puzzle")
                .max_disk_mb(25),
        );
        assert_eq!(either_tag.len(), 1);
        assert_eq!(either_tag[0].id, "grid-puzzle");

        let deferred =
            gallery.filter(&TemplateFilter::new().with_pipeline(RenderPipeline::Deferred));
        assert!(deferred.len() >= 2);
        assert!(
            deferred
                .iter()
                .all(|e| e.pipeline == RenderPipeline::Deferred)
        );
    }

    #[test]
    fn search_ranks_exact_and_prefix_above_body_matches() {
        let gallery = TemplateGallery::with_defaults();

        let exact = gallery.search("fps-arena");
        assert_eq!(exact[0].entry.id, "fps-arena");
        assert!(exact[0].score > 100);

        let by_tag = gallery.search("physics");
        assert!(!by_tag.is_empty());
        assert_eq!(by_tag[0].entry.id, "physics-sandbox");

        // Multi-token AND semantics: must match both tokens.
        let multi = gallery.search("2d tilemap");
        assert!(!multi.is_empty());
        assert!(multi.iter().any(|s| s.entry.id == "2d-platformer"));

        // Impossible token combination yields no results.
        assert!(
            gallery
                .search("platformer fog-of-war-nonexistent")
                .is_empty()
        );

        // Whitespace-only query returns all templates with zero score.
        let all = gallery.search("   \t  ");
        assert_eq!(all.len(), gallery.len());
        assert!(all.iter().all(|s| s.score == 0));
    }

    #[test]
    fn query_respects_all_sort_orders() {
        let gallery = TemplateGallery::with_defaults();
        let empty = TemplateFilter::new();

        let by_name_asc = gallery.query(&empty, SortOrder::NameAsc);
        for pair in by_name_asc.windows(2) {
            assert!(pair[0].entry.name <= pair[1].entry.name);
        }

        let by_name_desc = gallery.query(&empty, SortOrder::NameDesc);
        for pair in by_name_desc.windows(2) {
            assert!(pair[0].entry.name >= pair[1].entry.name);
        }

        let by_pop = gallery.query(&empty, SortOrder::Popularity);
        for pair in by_pop.windows(2) {
            assert!(pair[0].entry.popularity >= pair[1].entry.popularity);
        }

        let by_disk = gallery.query(&empty, SortOrder::DiskSizeAsc);
        for pair in by_disk.windows(2) {
            assert!(pair[0].entry.estimated_disk_mb <= pair[1].entry.estimated_disk_mb);
        }

        let by_diff = gallery.query(&empty, SortOrder::DifficultyAsc);
        for pair in by_diff.windows(2) {
            assert!(pair[0].entry.difficulty <= pair[1].entry.difficulty);
        }
    }

    #[test]
    fn related_excludes_self_and_prefers_similarity() {
        let gallery = TemplateGallery::with_defaults();
        let related = gallery.related("empty-3d", 3);
        assert_eq!(related.len(), 3);
        assert!(related.iter().all(|e| e.id != "empty-3d"));
        assert_eq!(related[0].id, "empty-2d");

        assert!(gallery.related("empty-3d", 0).is_empty());
        assert!(gallery.related("does-not-exist", 5).is_empty());
    }

    #[test]
    fn manifest_builder_substitutes_placeholders_and_merges_overrides() {
        let gallery = TemplateGallery::with_defaults();
        let request = ManifestRequest::new("empty-3d", "Starlight Beacon!!", "/projects/starlight")
            .with_author("Ada Lovelace")
            .with_engine_version("0.2.0")
            .with_tag("  Sci-Fi ")
            .with_tag("3d")
            .with_platforms(vec![TargetPlatform::Windows, TargetPlatform::Linux])
            .with_setting("msaa", "8")
            .with_setting("bloom", "true")
            .with_created_at(1_700_000_000);

        let manifest = gallery
            .build_manifest(&request)
            .expect("manifest build should succeed");

        assert_eq!(manifest.schema_version, MANIFEST_SCHEMA_VERSION);
        assert_eq!(manifest.project_id, "starlight-beacon");
        assert_eq!(manifest.project_name, "Starlight Beacon!!");
        assert_eq!(manifest.author, "Ada Lovelace");
        assert_eq!(manifest.engine_version, "0.2.0");
        assert_eq!(manifest.created_at_unix, 1_700_000_000);
        assert_eq!(
            manifest.platforms,
            vec![TargetPlatform::Windows, TargetPlatform::Linux]
        );
        assert!(manifest.tags.contains(&"sci-fi".to_owned()));
        assert_eq!(
            manifest.tags.iter().filter(|t| t.as_str() == "3d").count(),
            1
        );
        assert_eq!(manifest.settings.get("msaa").map(String::as_str), Some("8"));
        assert_eq!(
            manifest.settings.get("vsync").map(String::as_str),
            Some("true")
        );
        assert_eq!(
            manifest.settings.get("bloom").map(String::as_str),
            Some("true")
        );

        let main_rs = manifest
            .files
            .iter()
            .find(|f| f.path == "src/main.rs")
            .and_then(|f| f.template_content.as_deref())
            .expect("main.rs template content should exist");
        assert!(main_rs.contains("Starlight Beacon!!"));
        assert!(main_rs.contains("starlight-beacon"));
        assert!(main_rs.contains("Ada Lovelace"));

        let json = manifest.to_json_pretty().expect("serialize manifest");
        let parsed = ProjectManifest::from_json(&json).expect("deserialize manifest");
        assert_eq!(parsed, manifest);
    }

    #[test]
    fn manifest_builder_reports_errors() {
        let gallery = TemplateGallery::with_defaults();

        let missing = gallery.build_manifest(&ManifestRequest::new("nope", "Game", "/tmp/game"));
        assert!(matches!(missing, Err(GalleryError::TemplateNotFound(_))));

        let bad_name =
            gallery.build_manifest(&ManifestRequest::new("empty-3d", "!!!", "/tmp/game"));
        assert!(matches!(bad_name, Err(GalleryError::InvalidProjectName(_))));

        let bad_dir = gallery.build_manifest(&ManifestRequest::new("empty-3d", "Game", "   "));
        assert!(matches!(bad_dir, Err(GalleryError::InvalidProjectPath(_))));
    }

    #[test]
    fn gallery_json_round_trip_and_duplicate_rejection() {
        let gallery = TemplateGallery::with_defaults();
        let json = gallery.to_json().expect("serialize gallery");
        let loaded = TemplateGallery::from_json(&json).expect("deserialize gallery");
        assert_eq!(loaded, gallery);

        let entry = sample_entry("dup", "Dup", TemplateCategory::Starter);
        let dup_json = serde_json::to_string(&TemplateGallery {
            entries: vec![entry.clone(), entry],
        })
        .expect("raw serialize");
        let err = TemplateGallery::from_json(&dup_json).unwrap_err();
        assert!(matches!(err, GalleryError::DuplicateId(_)));
    }

    #[test]
    fn enum_from_str_and_display_round_trip() {
        for &cat in TemplateCategory::all() {
            assert_eq!(TemplateCategory::from_str(cat.as_str()).unwrap(), cat);
            assert!(!cat.to_string().is_empty());
        }
        assert_eq!(Difficulty::from_str("EASY").unwrap(), Difficulty::Beginner);
        assert_eq!(
            RenderPipeline::from_str("forward+").unwrap(),
            RenderPipeline::ForwardPlus
        );
        assert_eq!(
            TargetPlatform::from_str("wasm").unwrap(),
            TargetPlatform::WebAssembly
        );
        assert!(TemplateCategory::from_str("unknown").is_err());
        assert!(Difficulty::from_str("impossible").is_err());
        assert!(RenderPipeline::from_str("raytrace").is_err());
        assert!(TargetPlatform::from_str("toaster").is_err());
    }
}
