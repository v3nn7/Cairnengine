//! Runtime game utility systems: `InputActions`, `Localization`, and `SaveData`.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Named input action bindings supporting multiple keys/buttons per logical action.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InputActions {
    bindings: BTreeMap<String, Vec<String>>,
}

impl InputActions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bind(&mut self, action: impl Into<String>, key: impl Into<String>) {
        let list = self.bindings.entry(action.into()).or_default();
        let key = key.into();
        if !list.contains(&key) {
            list.push(key);
        }
    }

    pub fn bindings_for(&self, action: &str) -> &[String] {
        self.bindings
            .get(action)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    pub fn is_triggered(&self, action: &str, pressed_keys: &[String]) -> bool {
        self.bindings_for(action)
            .iter()
            .any(|bound| pressed_keys.contains(bound))
    }
}

/// Multi-locale string table with fallback to key when missing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Localization {
    pub active_locale: String,
    tables: BTreeMap<String, BTreeMap<String, String>>,
}

impl Localization {
    pub fn new(locale: impl Into<String>) -> Self {
        Self {
            active_locale: locale.into(),
            tables: BTreeMap::new(),
        }
    }

    pub fn insert(
        &mut self,
        locale: impl Into<String>,
        key: impl Into<String>,
        value: impl Into<String>,
    ) {
        self.tables
            .entry(locale.into())
            .or_default()
            .insert(key.into(), value.into());
    }

    pub fn tr<'a>(&'a self, key: &'a str) -> &'a str {
        self.tables
            .get(&self.active_locale)
            .and_then(|t| t.get(key))
            .map(|s| s.as_str())
            .unwrap_or(key)
    }
}

/// JSON-backed game save state store with atomic writes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SaveData {
    pub slot: String,
    pub values: BTreeMap<String, serde_json::Value>,
}

impl SaveData {
    pub fn new(slot: impl Into<String>) -> Self {
        Self {
            slot: slot.into(),
            values: BTreeMap::new(),
        }
    }

    pub fn set(&mut self, key: impl Into<String>, value: serde_json::Value) {
        self.values.insert(key.into(), value);
    }

    pub fn get(&self, key: &str) -> Option<&serde_json::Value> {
        self.values.get(key)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)?;
        crate::atomic_write(path, json.as_bytes())
            .with_context(|| format!("Failed to save SaveData: {}", path.display()))
    }

    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("Failed to read SaveData: {}", path.display()))?;
        serde_json::from_str(&raw)
            .with_context(|| format!("Failed to parse SaveData: {}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_actions_localization_and_save_data_work() {
        let mut input = InputActions::new();
        input.bind("Jump", "Space");
        input.bind("Jump", "GamepadSouth");
        assert!(input.is_triggered("Jump", &["Space".to_string()]));
        assert!(!input.is_triggered("Jump", &["KeyW".to_string()]));

        let mut loc = Localization::new("pl");
        loc.insert("pl", "menu.play", "Graj");
        loc.insert("en", "menu.play", "Play");
        assert_eq!(loc.tr("menu.play"), "Graj");
        loc.active_locale = "en".to_string();
        assert_eq!(loc.tr("menu.play"), "Play");
        assert_eq!(loc.tr("missing.key"), "missing.key");

        let mut save = SaveData::new("slot1");
        save.set("level", serde_json::json!(3));
        let path = std::env::temp_dir().join("cairn_savedata_test.json");
        let _ = fs::remove_file(&path);
        save.save(&path).unwrap();
        let loaded = SaveData::load(&path).unwrap();
        assert_eq!(loaded.slot, "slot1");
        assert_eq!(loaded.get("level"), Some(&serde_json::json!(3)));
        let _ = fs::remove_file(&path);
    }
}
