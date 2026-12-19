//! Extended metadata store for recent Cairn Hub projects.
//!
//! Tracks per-project pinning, tags, last-opened timestamps, user notes,
//! and cached Git branch information alongside filesystem existence checks.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Extended metadata associated with a recent Hub project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectMeta {
    /// Filesystem path to the project root directory.
    pub path: PathBuf,
    /// Whether the project is pinned to the top of the recent projects list.
    pub pinned: bool,
    /// User-assigned tags for organizing and filtering projects.
    pub tags: Vec<String>,
    /// Unix epoch timestamp (seconds) when the project was last opened.
    pub last_opened_epoch: u64,
    /// Free-form user notes about the project.
    pub notes: String,
    /// Last known Git branch name for the project, if applicable.
    pub git_branch: Option<String>,
}

impl ProjectMeta {
    /// Creates a new [`ProjectMeta`] entry for `path` with default metadata.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            ..Self::default()
        }
    }

    /// Returns `true` if `self.path` no longer exists on disk.
    #[must_use]
    pub fn is_missing(&self) -> bool {
        !self.path.exists()
    }
}

/// Collection of extended metadata entries for recent Hub projects.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectMetaStore {
    /// Stored metadata entries keyed conceptually by `ProjectMeta::path`.
    pub entries: Vec<ProjectMeta>,
}

impl ProjectMetaStore {
    /// Creates an empty [`ProjectMetaStore`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Loads a [`ProjectMetaStore`] from a JSON file at `path`.
    ///
    /// Returns an empty store if the file does not exist yet.
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let raw = match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => {
                return Err(err).with_context(|| {
                    format!("Failed to read project metadata store: {}", path.display())
                });
            }
        };
        serde_json::from_str(&raw).with_context(|| {
            format!(
                "Failed to parse project metadata store JSON: {}",
                path.display()
            )
        })
    }

    /// Serializes and writes the store to `path` as pretty-printed JSON.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).with_context(|| {
                format!(
                    "Failed to create parent directory for project metadata store: {}",
                    parent.display()
                )
            })?;
        }
        let json = serde_json::to_string_pretty(self)
            .context("Failed to serialize project metadata store to JSON")?;
        fs::write(path, json).with_context(|| {
            format!("Failed to write project metadata store: {}", path.display())
        })
    }

    /// Returns a reference to the metadata entry for `path`, if present.
    #[must_use]
    pub fn get(&self, path: impl AsRef<Path>) -> Option<&ProjectMeta> {
        let path = path.as_ref();
        self.entries.iter().find(|entry| entry.path == path)
    }

    /// Returns a mutable reference to the metadata entry for `path`, if present.
    pub fn get_mut(&mut self, path: impl AsRef<Path>) -> Option<&mut ProjectMeta> {
        let path = path.as_ref();
        self.entries.iter_mut().find(|entry| entry.path == path)
    }

    /// Inserts or replaces the metadata entry matching `meta.path`.
    pub fn upsert(&mut self, meta: ProjectMeta) {
        if let Some(existing) = self.entries.iter_mut().find(|e| e.path == meta.path) {
            *existing = meta;
        } else {
            self.entries.push(meta);
        }
    }

    /// Toggles the pinned state for `path` and returns the resulting state.
    ///
    /// If no entry exists for `path`, a new pinned entry is created and `true` is returned.
    pub fn toggle_pin(&mut self, path: impl AsRef<Path>) -> bool {
        let path = path.as_ref();
        if let Some(entry) = self.entries.iter_mut().find(|e| e.path == path) {
            entry.pinned = !entry.pinned;
            entry.pinned
        } else {
            self.entries.push(ProjectMeta {
                path: path.to_path_buf(),
                pinned: true,
                ..ProjectMeta::default()
            });
            true
        }
    }

    /// Adds a trimmed, non-empty tag to the entry for `path`.
    ///
    /// Creates a new entry if `path` is not yet tracked. Returns `true` if the tag was added,
    /// or `false` if the tag was empty or already present.
    pub fn add_tag(&mut self, path: impl AsRef<Path>, tag: impl AsRef<str>) -> bool {
        let tag = tag.as_ref().trim();
        if tag.is_empty() {
            return false;
        }
        let path = path.as_ref();
        if let Some(entry) = self.entries.iter_mut().find(|e| e.path == path) {
            if entry.tags.iter().any(|existing| existing == tag) {
                return false;
            }
            entry.tags.push(tag.to_string());
            true
        } else {
            self.entries.push(ProjectMeta {
                path: path.to_path_buf(),
                tags: vec![tag.to_string()],
                ..ProjectMeta::default()
            });
            true
        }
    }

    /// Removes a trimmed tag from the entry for `path`.
    ///
    /// Returns `true` if the tag was present and removed.
    pub fn remove_tag(&mut self, path: impl AsRef<Path>, tag: impl AsRef<str>) -> bool {
        let tag = tag.as_ref().trim();
        if tag.is_empty() {
            return false;
        }
        let path = path.as_ref();
        let Some(entry) = self.entries.iter_mut().find(|e| e.path == path) else {
            return false;
        };
        let before = entry.tags.len();
        entry.tags.retain(|existing| existing != tag);
        entry.tags.len() < before
    }

    /// Returns `true` if `path` is currently pinned in the store.
    #[must_use]
    pub fn is_pinned(&self, path: impl AsRef<Path>) -> bool {
        self.get(path).is_some_and(|entry| entry.pinned)
    }

    /// Sorts entries with pinned projects first, ordered by most recently opened within each group.
    ///
    /// Uses a stable sort so entries with equal `pinned` and `last_opened_epoch` preserve their
    /// existing relative order.
    pub fn sort_pinned_first(&mut self) {
        self.entries.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.last_opened_epoch.cmp(&a.last_opened_epoch))
        });
    }

    /// Returns `true` if the project directory at `path` is missing from disk.
    #[must_use]
    pub fn is_missing(&self, path: impl AsRef<Path>) -> bool {
        !path.as_ref().exists()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn unique_temp_path(label: &str) -> PathBuf {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "cairn_hub_projects_meta_{label}_{}_{}",
            std::process::id(),
            id
        ))
    }

    #[test]
    fn toggle_pin_creates_and_flips_entry() {
        let mut store = ProjectMetaStore::new();
        let path = PathBuf::from("/projects/alpha");

        assert!(!store.is_pinned(&path));
        assert!(store.toggle_pin(&path));
        assert!(store.is_pinned(&path));

        assert!(!store.toggle_pin(&path));
        assert!(!store.is_pinned(&path));
        assert_eq!(store.entries.len(), 1);
    }

    #[test]
    fn add_and_remove_tags_deduplicate_and_trim() {
        let mut store = ProjectMetaStore::new();
        let path = PathBuf::from("/projects/beta");

        assert!(!store.add_tag(&path, "   "));
        assert!(store.entries.is_empty());

        assert!(store.add_tag(&path, "  rpg  "));
        assert!(!store.add_tag(&path, "rpg"));
        assert!(store.add_tag(&path, "3d"));

        let entry = store.get(&path).expect("entry should be created");
        assert_eq!(entry.tags, vec!["rpg".to_string(), "3d".to_string()]);

        assert!(store.remove_tag(&path, " rpg "));
        assert!(!store.remove_tag(&path, "rpg"));
        assert!(!store.remove_tag(&path, ""));
        assert!(!store.remove_tag("/projects/nonexistent", "3d"));

        let entry = store.get(&path).expect("entry should still exist");
        assert_eq!(entry.tags, vec!["3d".to_string()]);
    }

    #[test]
    fn sort_pinned_first_groups_pins_and_orders_by_last_opened() {
        let mut store = ProjectMetaStore {
            entries: vec![
                ProjectMeta {
                    path: PathBuf::from("/projects/unpinned_old"),
                    pinned: false,
                    last_opened_epoch: 100,
                    ..ProjectMeta::default()
                },
                ProjectMeta {
                    path: PathBuf::from("/projects/pinned_old"),
                    pinned: true,
                    last_opened_epoch: 50,
                    ..ProjectMeta::default()
                },
                ProjectMeta {
                    path: PathBuf::from("/projects/unpinned_new"),
                    pinned: false,
                    last_opened_epoch: 300,
                    ..ProjectMeta::default()
                },
                ProjectMeta {
                    path: PathBuf::from("/projects/pinned_new"),
                    pinned: true,
                    last_opened_epoch: 200,
                    ..ProjectMeta::default()
                },
            ],
        };

        store.sort_pinned_first();

        let ordered_paths: Vec<&Path> = store.entries.iter().map(|e| e.path.as_path()).collect();
        assert_eq!(
            ordered_paths,
            vec![
                Path::new("/projects/pinned_new"),
                Path::new("/projects/pinned_old"),
                Path::new("/projects/unpinned_new"),
                Path::new("/projects/unpinned_old"),
            ]
        );
    }

    #[test]
    fn is_missing_checks_filesystem_existence() {
        let store = ProjectMetaStore::new();
        let dir = unique_temp_path("exists");
        fs::create_dir_all(&dir).expect("should create temp directory");

        assert!(!store.is_missing(&dir));

        fs::remove_dir_all(&dir).expect("should remove temp directory");
        assert!(store.is_missing(&dir));
    }

    #[test]
    fn serde_round_trip_and_persistence() {
        let dir = unique_temp_path("persist");
        let file = dir.join("hub_projects_meta.json");

        let mut store = ProjectMetaStore::new();
        store.upsert(ProjectMeta {
            path: PathBuf::from("/projects/cairn_demo"),
            pinned: true,
            tags: vec!["showcase".to_string(), "vulkan".to_string()],
            last_opened_epoch: 1_735_000_000,
            notes: "Test scene for shadow cascades".to_string(),
            git_branch: Some("main".to_string()),
        });

        store.save(&file).expect("save should succeed");
        let loaded = ProjectMetaStore::load(&file).expect("load should succeed");
        assert_eq!(loaded, store);

        let missing_loaded =
            ProjectMetaStore::load(dir.join("does_not_exist.json")).expect("missing file loads empty");
        assert!(missing_loaded.entries.is_empty());

        fs::remove_dir_all(&dir).expect("should clean up temp directory");
    }
}
