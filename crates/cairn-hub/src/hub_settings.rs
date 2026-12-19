//! Persistent user preferences for Cairn Hub (`hub_settings.json`).

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Persistent user preferences for Cairn Hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HubSettings {
    /// Selected UI theme preset index.
    pub theme_index: usize,
    /// Default root directory used when scaffolding new projects.
    pub default_projects_dir: String,
    /// Display name advertised in collaborative editing sessions.
    pub collab_display_name: String,
    /// Whether newly created projects automatically initialize a Git repository.
    pub auto_init_git: bool,
    /// Preferred editor release channel (for example `"stable"` or `"nightly"`).
    pub preferred_channel: String,
    /// Whether Cairn Hub closes automatically after launching an editor instance.
    pub close_on_launch: bool,
}

impl Default for HubSettings {
    fn default() -> Self {
        Self {
            theme_index: 0,
            default_projects_dir: String::new(),
            collab_display_name: String::new(),
            auto_init_git: true,
            preferred_channel: "stable".to_string(),
            close_on_launch: false,
        }
    }
}

impl HubSettings {
    /// Returns the default on-disk location for `hub_settings.json`.
    #[must_use]
    pub fn default_path() -> PathBuf {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return PathBuf::from(xdg)
                .join("cairn-engine")
                .join("hub_settings.json");
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.is_empty()
        {
            return PathBuf::from(home)
                .join(".config")
                .join("cairn-engine")
                .join("hub_settings.json");
        }
        PathBuf::from(".cairn_hub_settings.json")
    }

    /// Loads [`HubSettings`] from a JSON file at `path`.
    ///
    /// Returns [`HubSettings::default()`] when the file does not exist yet.
    /// Returns an error if the file exists but cannot be read or contains invalid JSON.
    pub fn load_from(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let raw = match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("Failed to read hub settings: {}", path.display()));
            }
        };
        serde_json::from_str(&raw)
            .with_context(|| format!("Failed to parse hub settings JSON: {}", path.display()))
    }

    /// Atomically persists these settings to `path` as pretty-printed JSON.
    pub fn save_to(&self, path: impl AsRef<Path>) -> Result<()> {
        let json = serde_json::to_string_pretty(self)
            .context("Failed to serialize hub settings to JSON")?;
        cairn_core::atomic_write(path.as_ref(), json.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_test_dir(label: &str) -> PathBuf {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "cairn_hub_settings_{label}_{}_{}",
            std::process::id(),
            id
        ))
    }

    #[test]
    fn default_values_match_expected() {
        let settings = HubSettings::default();
        assert_eq!(settings.theme_index, 0);
        assert_eq!(settings.default_projects_dir, "");
        assert_eq!(settings.collab_display_name, "");
        assert!(settings.auto_init_git);
        assert_eq!(settings.preferred_channel, "stable");
        assert!(!settings.close_on_launch);
    }

    #[test]
    fn serde_json_round_trip() {
        let original = HubSettings {
            theme_index: 2,
            default_projects_dir: "/workspace/cairn-projects".to_string(),
            collab_display_name: "Alice".to_string(),
            auto_init_git: false,
            preferred_channel: "nightly".to_string(),
            close_on_launch: true,
        };

        let json = serde_json::to_string_pretty(&original).expect("serialize should succeed");
        let decoded: HubSettings =
            serde_json::from_str(&json).expect("deserialize should succeed");
        assert_eq!(decoded, original);

        let partial: HubSettings =
            serde_json::from_str(r#"{"theme_index": 3, "close_on_launch": true}"#)
                .expect("partial JSON should fall back to defaults");
        assert_eq!(
            partial,
            HubSettings {
                theme_index: 3,
                close_on_launch: true,
                ..HubSettings::default()
            }
        );
    }

    #[test]
    fn save_to_and_load_from_round_trip() {
        let dir = temp_test_dir("roundtrip");
        let path = dir.join("nested").join("hub_settings.json");

        let settings = HubSettings {
            theme_index: 1,
            default_projects_dir: "/home/dev/CairnProjects".to_string(),
            collab_display_name: "Builder".to_string(),
            auto_init_git: false,
            preferred_channel: "nightly".to_string(),
            close_on_launch: true,
        };

        settings.save_to(&path).expect("save_to should succeed");
        let loaded = HubSettings::load_from(&path).expect("load_from should succeed");
        assert_eq!(loaded, settings);

        let entries: Vec<_> = fs::read_dir(dir.join("nested"))
            .expect("nested dir should exist")
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["hub_settings.json"]);

        let missing = HubSettings::load_from(dir.join("missing.json"))
            .expect("missing file should return defaults");
        assert_eq!(missing, HubSettings::default());

        let corrupt_path = dir.join("corrupt.json");
        cairn_core::atomic_write(&corrupt_path, b"{ not valid json").unwrap();
        let err = HubSettings::load_from(&corrupt_path).unwrap_err();
        assert!(err.to_string().contains("parse hub settings JSON"));

        let _ = fs::remove_dir_all(&dir);
    }
}
