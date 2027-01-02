//! Category registry and atomic JSON persistence for `Edit -> Preferences...`
//! in `cairn-editor`.
//!
//! Provides [`PrefsCategory`], [`CustomPrefEntry`], and [`PreferencesIndex`] as a
//! self-contained index and extensible key/value preference store backed by
//! [`cairn_base::atomic_write`].

use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Schema version for persisted [`PreferencesIndex`] JSON files.
pub const PREFS_SCHEMA_VERSION: u32 = 1;

/// Default filename used when persisting editor preferences to disk.
pub const PREFS_FILENAME: &str = "editor_preferences.json";

/// Top-level preference categories displayed in `Edit -> Preferences...`.
#[derive(
    Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum PrefsCategory {
    /// Core editor behavior, auto-save cadence, undo stack, and startup options.
    #[default]
    General,
    /// Viewport rendering quality, VSync, frame rate caps, and shadows.
    Graphics,
    /// Camera navigation, transform snapping, and customizable keybindings.
    Input,
    /// Simulation timestep, gravity, solver iterations, and debug visuals.
    Physics,
    /// Master preview volume, output device routing, and spatial audio options.
    Audio,
    /// External IDE integration, hot-reload, and script build settings.
    Scripting,
    /// Color theme, font scaling, accent color, and panel density.
    Appearance,
    /// Active project metadata, paths, asset pipeline, and build defaults.
    Project,
    /// The built-in assistant and the services it may use.
    Assistant,
}

impl PrefsCategory {
    /// All preference categories in canonical display order.
    pub const ALL: [Self; 9] = [
        Self::General,
        Self::Graphics,
        Self::Input,
        Self::Physics,
        Self::Audio,
        Self::Scripting,
        Self::Appearance,
        Self::Project,
        Self::Assistant,
    ];

    /// Human-readable display label for this category.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Graphics => "Graphics",
            Self::Input => "Input",
            Self::Physics => "Physics",
            Self::Audio => "Audio",
            Self::Scripting => "Scripting",
            Self::Appearance => "Appearance",
            Self::Project => "Project",
            Self::Assistant => "AI",
        }
    }

    /// Short summary describing the preferences grouped under this category.
    #[must_use]
    pub const fn description(&self) -> &'static str {
        match self {
            Self::General => {
                "Auto-save cadence, undo stack size, startup scene, and editor workflow defaults."
            }
            Self::Graphics => {
                "Viewport rendering quality, VSync, frame rate caps, shadows, and post-processing."
            }
            Self::Input => {
                "Viewport camera controls, transform snapping, mouse sensitivity, and keybindings."
            }
            Self::Physics => {
                "Fixed timestep, gravity, solver iterations, and collider debug visualization."
            }
            Self::Audio => {
                "Master preview volume, mute-on-unfocus, spatialization, and device selection."
            }
            Self::Scripting => {
                "External IDE path, hot-reload behavior, diagnostics, and script build options."
            }
            Self::Appearance => "Color theme, font scaling, layout density, and accent colors.",
            Self::Project => {
                "Project metadata, default asset paths, target platform, and build settings."
            }
            Self::Assistant => "The built-in assistant and the key for generated modules.",
        }
    }

    /// Search keywords associated with this category for quick filtering.
    const fn keywords(&self) -> &'static [&'static str] {
        match self {
            Self::General => &[
                "autosave",
                "auto-save",
                "undo",
                "redo",
                "locale",
                "tooltips",
                "startup",
            ],
            Self::Graphics => &[
                "render",
                "vsync",
                "fps",
                "msaa",
                "antialiasing",
                "shadow",
                "gpu",
                "shader",
                "grid",
            ],
            Self::Input => &[
                "keyboard",
                "mouse",
                "shortcut",
                "keybind",
                "hotkey",
                "camera",
                "fly",
                "snap",
                "sensitivity",
            ],
            Self::Physics => &[
                "gravity",
                "timestep",
                "collision",
                "collider",
                "rigidbody",
                "solver",
                "simulation",
            ],
            Self::Audio => &[
                "sound",
                "volume",
                "mute",
                "speaker",
                "headphone",
                "spatial",
                "mixer",
            ],
            Self::Scripting => &[
                "code",
                "ide",
                "vscode",
                "compile",
                "hot-reload",
                "rust",
                "luau",
                "wasm",
            ],
            Self::Appearance => &[
                "theme", "dark", "light", "font", "scale", "dpi", "ui", "color", "layout",
            ],
            Self::Assistant => &["claude", "codex", "opencode", "meshy", "api key"],
            Self::Project => &[
                "manifest",
                "assets",
                "export",
                "build",
                "git",
                "scene",
                "directory",
            ],
        }
    }

    /// Returns `true` when `query` is empty/whitespace or matches this category's
    /// label, description, or keywords (case-insensitive).
    #[must_use]
    pub fn matches_search(&self, query: &str) -> bool {
        let query = query.trim();
        if query.is_empty() {
            return true;
        }
        let needle = query.to_lowercase();
        self.label().to_lowercase().contains(&needle)
            || self.description().to_lowercase().contains(&needle)
            || self
                .keywords()
                .iter()
                .any(|kw| kw.to_lowercase().contains(&needle))
    }
}

impl fmt::Display for PrefsCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Error returned when parsing an unrecognized [`PrefsCategory`] name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsePrefsCategoryError {
    /// The unrecognized input string.
    pub value: String,
}

impl fmt::Display for ParsePrefsCategoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown preferences category '{}'", self.value)
    }
}

impl std::error::Error for ParsePrefsCategoryError {}

impl FromStr for PrefsCategory {
    type Err = ParsePrefsCategoryError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        let trimmed = s.trim();
        Self::ALL
            .into_iter()
            .find(|cat| cat.label().eq_ignore_ascii_case(trimmed))
            .ok_or_else(|| ParsePrefsCategoryError {
                value: trimmed.to_owned(),
            })
    }
}

/// Extensible key/value preference entry for future additions or plugin settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomPrefEntry {
    /// Unique preference key (e.g., `"viewport.show_fps"`).
    pub key: String,
    /// String-encoded preference value.
    pub value: String,
    /// Category label under which this preference is grouped.
    pub category: String,
}

impl CustomPrefEntry {
    /// Creates a new custom preference entry.
    #[must_use]
    pub fn new(
        key: impl Into<String>,
        value: impl Into<String>,
        category: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
            category: category.into(),
        }
    }

    /// Returns `true` if `query` is empty/whitespace or matches the entry's
    /// key, value, or category (case-insensitive).
    #[must_use]
    pub fn matches_search(&self, query: &str) -> bool {
        let query = query.trim();
        if query.is_empty() {
            return true;
        }
        let needle = query.to_lowercase();
        self.key.to_lowercase().contains(&needle)
            || self.value.to_lowercase().contains(&needle)
            || self.category.to_lowercase().contains(&needle)
    }
}

/// Category registry, search helper, and extensible JSON persistence store for
/// `Edit -> Preferences...` in `cairn-editor`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PreferencesIndex {
    /// Persisted format version for forward-compatible migrations.
    pub version: u32,
    /// Currently selected category tab in the preferences window.
    pub active_category: PrefsCategory,
    /// Extensible custom key/value preferences for future additions or plugins.
    pub custom_entries: Vec<CustomPrefEntry>,
}

impl Default for PreferencesIndex {
    fn default() -> Self {
        Self {
            version: PREFS_SCHEMA_VERSION,
            active_category: PrefsCategory::General,
            custom_entries: Vec::new(),
        }
    }
}

impl PreferencesIndex {
    /// Creates a new [`PreferencesIndex`] with default values.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns all registered preference categories in canonical display order.
    #[must_use]
    pub const fn categories() -> &'static [PrefsCategory] {
        &PrefsCategory::ALL
    }

    /// Returns all categories matching `query`, including categories that hold
    /// matching [`CustomPrefEntry`] items.
    #[must_use]
    pub fn search_categories(&self, query: &str) -> Vec<PrefsCategory> {
        PrefsCategory::ALL
            .into_iter()
            .filter(|cat| {
                cat.matches_search(query)
                    || self.custom_entries.iter().any(|entry| {
                        entry.category.trim().eq_ignore_ascii_case(cat.label())
                            && entry.matches_search(query)
                    })
            })
            .collect()
    }

    /// Returns all custom preference entries matching `query`.
    #[must_use]
    pub fn search_custom(&self, query: &str) -> Vec<&CustomPrefEntry> {
        self.custom_entries
            .iter()
            .filter(|entry| entry.matches_search(query))
            .collect()
    }

    /// Inserts or updates a custom preference entry keyed by `key`.
    pub fn set_custom(
        &mut self,
        key: impl Into<String>,
        value: impl Into<String>,
        category: impl Into<String>,
    ) {
        let key = key.into();
        let value = value.into();
        let category = category.into();
        if let Some(existing) = self.custom_entries.iter_mut().find(|e| e.key == key) {
            existing.value = value;
            existing.category = category;
        } else {
            self.custom_entries
                .push(CustomPrefEntry::new(key, value, category));
        }
    }

    /// Looks up a custom preference entry by exact key.
    #[must_use]
    pub fn get_custom(&self, key: &str) -> Option<&CustomPrefEntry> {
        self.custom_entries.iter().find(|e| e.key == key)
    }

    /// Returns the stored value for a custom preference key, if present.
    #[must_use]
    pub fn get_custom_value(&self, key: &str) -> Option<&str> {
        self.get_custom(key).map(|e| e.value.as_str())
    }

    /// Removes a custom preference entry by exact key, returning `true` if one was removed.
    pub fn remove_custom(&mut self, key: &str) -> bool {
        let before = self.custom_entries.len();
        self.custom_entries.retain(|e| e.key != key);
        self.custom_entries.len() < before
    }

    /// Removes all custom preference entries.
    pub fn clear_custom(&mut self) {
        self.custom_entries.clear();
    }

    /// Returns all custom preference entries assigned to `category`.
    #[must_use]
    pub fn custom_in_category(&self, category: PrefsCategory) -> Vec<&CustomPrefEntry> {
        self.custom_for_category_name(category.label())
    }

    /// Returns all custom preference entries whose category matches `category`
    /// (case-insensitive, trimmed).
    #[must_use]
    pub fn custom_for_category_name(&self, category: &str) -> Vec<&CustomPrefEntry> {
        let needle = category.trim();
        self.custom_entries
            .iter()
            .filter(|e| e.category.trim().eq_ignore_ascii_case(needle))
            .collect()
    }

    /// Returns the default on-disk path for `editor_preferences.json`.
    #[must_use]
    pub fn default_path() -> PathBuf {
        let xdg = std::env::var("XDG_CONFIG_HOME").ok();
        #[cfg(windows)]
        let appdata = std::env::var("APPDATA").ok();
        #[cfg(not(windows))]
        let appdata: Option<String> = None;
        let home = std::env::var("HOME").ok();
        resolve_default_path(xdg.as_deref(), appdata.as_deref(), home.as_deref())
    }

    /// Serializes this preferences index as pretty-printed JSON.
    pub fn to_json_string(&self) -> Result<String> {
        serde_json::to_string_pretty(self).context("Failed to serialize editor preferences to JSON")
    }

    /// Deserializes a [`PreferencesIndex`] from a JSON string.
    pub fn from_json_str(raw: &str) -> Result<Self> {
        serde_json::from_str(raw).context("Failed to parse editor preferences JSON")
    }

    /// Atomically persists this preferences index to `path` as pretty-printed JSON.
    pub fn save_json(&self, path: impl AsRef<Path>) -> Result<()> {
        let json = self.to_json_string()?;
        cairn_base::atomic_write(path.as_ref(), json.as_bytes())
    }

    /// Loads [`PreferencesIndex`] from a JSON file at `path`.
    ///
    /// Returns [`PreferencesIndex::default()`] when the file does not exist yet.
    /// Returns an error if the file exists but cannot be read or contains invalid JSON.
    pub fn load_json(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let raw = match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => {
                return Err(err).with_context(|| {
                    format!("Failed to read editor preferences: {}", path.display())
                });
            }
        };
        Self::from_json_str(&raw).with_context(|| {
            format!(
                "Failed to parse editor preferences JSON: {}",
                path.display()
            )
        })
    }
}

fn resolve_default_path(
    xdg_config_home: Option<&str>,
    appdata: Option<&str>,
    home: Option<&str>,
) -> PathBuf {
    if let Some(xdg) = xdg_config_home
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("cairn-engine").join(PREFS_FILENAME);
    }
    if let Some(appdata) = appdata
        && !appdata.is_empty()
    {
        return PathBuf::from(appdata)
            .join("cairn-engine")
            .join(PREFS_FILENAME);
    }
    if let Some(home) = home
        && !home.is_empty()
    {
        return PathBuf::from(home)
            .join(".config")
            .join("cairn-engine")
            .join(PREFS_FILENAME);
    }
    PathBuf::from(".cairn_editor_preferences.json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_test_dir(label: &str) -> PathBuf {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "cairn_editor_prefs_store_{label}_{}_{}",
            std::process::id(),
            id
        ))
    }

    #[test]
    fn all_categories_have_unique_labels_and_descriptions() {
        assert_eq!(PrefsCategory::ALL.len(), 9);
        assert_eq!(PreferencesIndex::categories(), &PrefsCategory::ALL);

        let mut seen_labels = HashSet::new();
        for cat in PrefsCategory::ALL {
            let label = cat.label();
            let desc = cat.description();
            assert!(!label.is_empty());
            assert!(!desc.is_empty());
            assert!(seen_labels.insert(label), "duplicate label: {label}");
            assert_eq!(cat.to_string(), label);
            assert_eq!(PrefsCategory::from_str(label), Ok(cat));
            assert_eq!(
                PrefsCategory::from_str(&label.to_ascii_lowercase()),
                Ok(cat)
            );
        }

        assert!(PrefsCategory::from_str("Unknown").is_err());
    }

    #[test]
    fn category_search_matches_label_description_and_keywords() {
        let index = PreferencesIndex::new();
        assert_eq!(index.search_categories(""), PrefsCategory::ALL.to_vec());
        assert_eq!(index.search_categories("   "), PrefsCategory::ALL.to_vec());

        assert!(PrefsCategory::Graphics.matches_search("graphics"));
        assert!(PrefsCategory::Graphics.matches_search("VSYNC"));
        assert!(PrefsCategory::Physics.matches_search("gravity"));
        assert!(PrefsCategory::Input.matches_search("keybind"));
        assert!(PrefsCategory::Audio.matches_search("volume"));
        assert!(PrefsCategory::Scripting.matches_search("hot-reload"));
        assert!(PrefsCategory::Appearance.matches_search("theme"));
        assert!(PrefsCategory::Project.matches_search("manifest"));
        assert!(PrefsCategory::General.matches_search("autosave"));

        assert_eq!(
            index.search_categories("physics"),
            vec![PrefsCategory::Physics]
        );
        assert!(index.search_categories("nonexistent_pref_query").is_empty());
    }

    #[test]
    fn custom_entries_crud_and_search() {
        let mut index = PreferencesIndex::new();
        index.set_custom("viewport.bloom_intensity", "0.35", "Graphics");
        index.set_custom("plugin.terrain.brush_falloff", "smooth", "CustomTools");

        assert_eq!(index.custom_entries.len(), 2);
        assert_eq!(
            index.get_custom_value("viewport.bloom_intensity"),
            Some("0.35")
        );

        // Upsert updates in place without duplicating.
        index.set_custom("viewport.bloom_intensity", "0.50", "Graphics");
        assert_eq!(index.custom_entries.len(), 2);
        assert_eq!(
            index.get_custom_value("viewport.bloom_intensity"),
            Some("0.50")
        );

        // Category search picks up categories with matching custom entries.
        assert_eq!(
            index.search_categories("bloom_intensity"),
            vec![PrefsCategory::Graphics]
        );
        assert_eq!(index.search_custom("brush_falloff").len(), 1);
        assert_eq!(index.custom_in_category(PrefsCategory::Graphics).len(), 1);
        assert_eq!(index.custom_for_category_name(" customtools ").len(), 1);

        assert!(index.remove_custom("viewport.bloom_intensity"));
        assert!(!index.remove_custom("viewport.bloom_intensity"));
        assert!(index.get_custom("viewport.bloom_intensity").is_none());

        index.clear_custom();
        assert!(index.custom_entries.is_empty());
    }

    #[test]
    fn save_json_and_load_json_round_trip() {
        let dir = temp_test_dir("round_trip");
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("nested").join(PREFS_FILENAME);

        let mut original = PreferencesIndex {
            version: PREFS_SCHEMA_VERSION,
            active_category: PrefsCategory::Appearance,
            custom_entries: Vec::new(),
        };
        original.set_custom("ui.compact_inspector", "true", "Appearance");
        original.set_custom("audio.preview_gain_db", "-3.0", "Audio");

        original.save_json(&path).expect("save_json should succeed");
        assert!(path.exists());

        // Ensure atomic_write left no stray temp files behind.
        let files: Vec<String> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(files, vec![PREFS_FILENAME]);

        let loaded = PreferencesIndex::load_json(&path).expect("load_json should succeed");
        assert_eq!(loaded, original);

        // Overwrite existing file cleanly.
        let mut updated = loaded;
        updated.active_category = PrefsCategory::Scripting;
        updated.set_custom("ui.compact_inspector", "false", "Appearance");
        updated.save_json(&path).expect("overwrite should succeed");

        let reloaded = PreferencesIndex::load_json(&path).expect("reload should succeed");
        assert_eq!(reloaded, updated);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_json_missing_returns_default_and_invalid_errors() {
        let dir = temp_test_dir("missing_and_invalid");
        let _ = fs::remove_dir_all(&dir);
        let missing = dir.join("does_not_exist.json");

        let loaded = PreferencesIndex::load_json(&missing).expect("missing file yields default");
        assert_eq!(loaded, PreferencesIndex::default());

        fs::create_dir_all(&dir).unwrap();
        let corrupt = dir.join("corrupt.json");
        fs::write(&corrupt, "{ not valid json").unwrap();
        assert!(PreferencesIndex::load_json(&corrupt).is_err());

        let partial = PreferencesIndex::from_json_str("{}").expect("empty object uses defaults");
        assert_eq!(partial, PreferencesIndex::default());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_path_resolution_precedence() {
        assert_eq!(
            resolve_default_path(Some("/xdg/cfg"), Some("C:\\AppData"), Some("/home/u")),
            PathBuf::from("/xdg/cfg")
                .join("cairn-engine")
                .join(PREFS_FILENAME)
        );
        assert_eq!(
            resolve_default_path(Some(""), Some("C:\\AppData"), Some("/home/u")),
            PathBuf::from("C:\\AppData")
                .join("cairn-engine")
                .join(PREFS_FILENAME)
        );
        assert_eq!(
            resolve_default_path(None, None, Some("/home/u")),
            PathBuf::from("/home/u")
                .join(".config")
                .join("cairn-engine")
                .join(PREFS_FILENAME)
        );
        assert_eq!(
            resolve_default_path(None, Some(""), Some("")),
            PathBuf::from(".cairn_editor_preferences.json")
        );

        let system_default = PreferencesIndex::default_path();
        assert!(!system_default.as_os_str().is_empty());
        let file_name = system_default
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
        assert!(
            file_name == PREFS_FILENAME || file_name == ".cairn_editor_preferences.json",
            "unexpected default_path filename: {file_name}"
        );
    }
}
