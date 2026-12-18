use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Canonical names for the built-in default PBR materials.
pub const DEFAULT_MATERIAL_STONE: &str = "Stone";
pub const DEFAULT_MATERIAL_BRASS: &str = "Brass";
pub const DEFAULT_MATERIAL_CHROME: &str = "Chrome";
pub const DEFAULT_MATERIAL_CLAY: &str = "Clay";
pub const DEFAULT_MATERIAL_OBSIDIAN: &str = "Obsidian";

fn default_base_color() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}

fn default_roughness() -> f32 {
    0.5
}

fn default_unit_scalar() -> f32 {
    1.0
}

/// Serializable metallic-roughness PBR material definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PbrMaterialAsset {
    pub name: String,
    #[serde(default = "default_base_color")]
    pub base_color: [f32; 4],
    #[serde(default)]
    pub metallic: f32,
    #[serde(default = "default_roughness")]
    pub roughness: f32,
    #[serde(default)]
    pub emissive: [f32; 3],
    #[serde(default = "default_unit_scalar")]
    pub normal_scale: f32,
    #[serde(default = "default_unit_scalar")]
    pub ao_strength: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub albedo_texture: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_texture: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metallic_roughness_texture: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emissive_texture: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ao_texture: Option<String>,
    #[serde(default)]
    pub double_sided: bool,
}

impl Default for PbrMaterialAsset {
    fn default() -> Self {
        Self {
            name: "Default".to_string(),
            base_color: default_base_color(),
            metallic: 0.0,
            roughness: default_roughness(),
            emissive: [0.0, 0.0, 0.0],
            normal_scale: default_unit_scalar(),
            ao_strength: default_unit_scalar(),
            albedo_texture: None,
            normal_texture: None,
            metallic_roughness_texture: None,
            emissive_texture: None,
            ao_texture: None,
            double_sided: false,
        }
    }
}

impl PbrMaterialAsset {
    /// Creates a new neutral material with the given name.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    /// Returns a copy with numeric parameters clamped to physically sensible ranges
    /// and any non-finite values replaced with defaults.
    pub fn sanitized(&self) -> Self {
        let clamp_unit = |v: f32, fallback: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                fallback
            }
        };
        let clamp_non_neg = |v: f32, fallback: f32| {
            if v.is_finite() { v.max(0.0) } else { fallback }
        };

        Self {
            name: self.name.clone(),
            base_color: [
                clamp_unit(self.base_color[0], 1.0),
                clamp_unit(self.base_color[1], 1.0),
                clamp_unit(self.base_color[2], 1.0),
                clamp_unit(self.base_color[3], 1.0),
            ],
            metallic: clamp_unit(self.metallic, 0.0),
            roughness: clamp_unit(self.roughness, default_roughness()),
            emissive: [
                clamp_non_neg(self.emissive[0], 0.0),
                clamp_non_neg(self.emissive[1], 0.0),
                clamp_non_neg(self.emissive[2], 0.0),
            ],
            normal_scale: clamp_non_neg(self.normal_scale, default_unit_scalar()),
            ao_strength: clamp_unit(self.ao_strength, default_unit_scalar()),
            albedo_texture: self.albedo_texture.clone(),
            normal_texture: self.normal_texture.clone(),
            metallic_roughness_texture: self.metallic_roughness_texture.clone(),
            emissive_texture: self.emissive_texture.clone(),
            ao_texture: self.ao_texture.clone(),
            double_sided: self.double_sided,
        }
    }

    /// Built-in matte stone preset.
    pub fn stone() -> Self {
        Self {
            name: DEFAULT_MATERIAL_STONE.to_string(),
            base_color: [0.42, 0.40, 0.37, 1.0],
            metallic: 0.0,
            roughness: 0.85,
            ..Self::default()
        }
    }

    /// Built-in brushed brass preset.
    pub fn brass() -> Self {
        Self {
            name: DEFAULT_MATERIAL_BRASS.to_string(),
            base_color: [0.88, 0.71, 0.36, 1.0],
            metallic: 1.0,
            roughness: 0.28,
            ..Self::default()
        }
    }

    /// Built-in mirror chrome preset.
    pub fn chrome() -> Self {
        Self {
            name: DEFAULT_MATERIAL_CHROME.to_string(),
            base_color: [0.92, 0.93, 0.95, 1.0],
            metallic: 1.0,
            roughness: 0.06,
            ..Self::default()
        }
    }

    /// Built-in unglazed terracotta clay preset.
    pub fn clay() -> Self {
        Self {
            name: DEFAULT_MATERIAL_CLAY.to_string(),
            base_color: [0.66, 0.34, 0.24, 1.0],
            metallic: 0.0,
            roughness: 0.92,
            ..Self::default()
        }
    }

    /// Built-in glossy volcanic obsidian preset.
    pub fn obsidian() -> Self {
        Self {
            name: DEFAULT_MATERIAL_OBSIDIAN.to_string(),
            base_color: [0.04, 0.04, 0.05, 1.0],
            metallic: 0.0,
            roughness: 0.10,
            ..Self::default()
        }
    }
}

/// Named store of [`PbrMaterialAsset`] entries with deterministic ordering and JSON serde helpers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialRegistry {
    materials: BTreeMap<String, PbrMaterialAsset>,
}

impl Default for MaterialRegistry {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl MaterialRegistry {
    /// Creates an empty material registry.
    pub fn new() -> Self {
        Self {
            materials: BTreeMap::new(),
        }
    }

    /// Creates a registry pre-populated with Stone, Brass, Chrome, Clay, and Obsidian presets.
    pub fn with_defaults() -> Self {
        let mut registry = Self::new();
        registry.register(PbrMaterialAsset::stone());
        registry.register(PbrMaterialAsset::brass());
        registry.register(PbrMaterialAsset::chrome());
        registry.register(PbrMaterialAsset::clay());
        registry.register(PbrMaterialAsset::obsidian());
        registry
    }

    /// Inserts or replaces a material keyed by `material.name`.
    /// Returns the previously stored material if one existed with the same name.
    pub fn register(&mut self, material: PbrMaterialAsset) -> Option<PbrMaterialAsset> {
        self.materials.insert(material.name.clone(), material)
    }

    /// Looks up a material by exact name.
    pub fn get(&self, name: &str) -> Option<&PbrMaterialAsset> {
        self.materials.get(name)
    }

    /// Looks up a material by exact name, falling back to an ASCII case-insensitive match.
    pub fn get_case_insensitive(&self, name: &str) -> Option<&PbrMaterialAsset> {
        if let Some(mat) = self.materials.get(name) {
            return Some(mat);
        }
        self.materials
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v)
    }

    /// Returns `true` if a material with the given exact name exists.
    pub fn contains(&self, name: &str) -> bool {
        self.materials.contains_key(name)
    }

    /// Removes and returns the material with the given exact name, if present.
    pub fn remove(&mut self, name: &str) -> Option<PbrMaterialAsset> {
        self.materials.remove(name)
    }

    /// Number of materials currently registered.
    pub fn len(&self) -> usize {
        self.materials.len()
    }

    /// Returns `true` if no materials are registered.
    pub fn is_empty(&self) -> bool {
        self.materials.is_empty()
    }

    /// Iterates over all registered material names in sorted order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.materials.keys().map(String::as_str)
    }

    /// Iterates over all `(name, material)` pairs in sorted order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &PbrMaterialAsset)> {
        self.materials.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Serializes the registry to a pretty-printed JSON string.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes a registry from a JSON string.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Saves the registry to `path` as pretty-printed JSON, creating parent directories if needed.
    pub fn save_to_path(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).with_context(|| {
                    format!(
                        "failed to create parent directories for material registry '{}'",
                        path.display()
                    )
                })?;
            }
        }
        let json = self
            .to_json_pretty()
            .context("failed to serialize material registry to JSON")?;
        fs::write(path, json)
            .with_context(|| format!("failed to write material registry '{}'", path.display()))?;
        Ok(())
    }

    /// Loads a registry from a JSON file at `path`.
    pub fn load_from_path(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let json = fs::read_to_string(path)
            .with_context(|| format!("failed to read material registry '{}'", path.display()))?;
        Self::from_json(&json)
            .with_context(|| format!("failed to parse material registry '{}'", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn defaults_contain_all_five_presets() {
        let reg = MaterialRegistry::with_defaults();
        assert_eq!(reg.len(), 5);
        assert!(!reg.is_empty());

        for name in [
            DEFAULT_MATERIAL_STONE,
            DEFAULT_MATERIAL_BRASS,
            DEFAULT_MATERIAL_CHROME,
            DEFAULT_MATERIAL_CLAY,
            DEFAULT_MATERIAL_OBSIDIAN,
        ] {
            let mat = reg
                .get(name)
                .unwrap_or_else(|| panic!("missing default preset {name}"));
            assert_eq!(mat.name, name);
            assert!((0.0..=1.0).contains(&mat.metallic));
            assert!((0.0..=1.0).contains(&mat.roughness));
            assert_eq!(mat.base_color[3], 1.0);
        }

        let brass = reg.get("Brass").unwrap();
        let chrome = reg.get("Chrome").unwrap();
        assert_eq!(brass.metallic, 1.0);
        assert_eq!(chrome.metallic, 1.0);
        assert!(chrome.roughness < brass.roughness);

        let stone = reg.get("Stone").unwrap();
        let clay = reg.get("Clay").unwrap();
        let obsidian = reg.get("Obsidian").unwrap();
        assert_eq!(stone.metallic, 0.0);
        assert_eq!(clay.metallic, 0.0);
        assert_eq!(obsidian.metallic, 0.0);
        assert!(obsidian.roughness < stone.roughness);
        assert!(clay.roughness > obsidian.roughness);
    }

    #[test]
    fn register_lookup_and_remove() {
        let mut reg = MaterialRegistry::new();
        assert!(reg.is_empty());
        assert!(reg.get("Custom").is_none());

        let mut custom = PbrMaterialAsset::new("Copper");
        custom.base_color = [0.95, 0.64, 0.54, 1.0];
        custom.metallic = 1.0;
        custom.roughness = 0.22;

        assert!(reg.register(custom.clone()).is_none());
        assert!(reg.contains("Copper"));
        assert_eq!(reg.get("Copper"), Some(&custom));
        assert_eq!(reg.get_case_insensitive("copper"), Some(&custom));
        assert_eq!(reg.get_case_insensitive("COPPER"), Some(&custom));
        assert!(reg.get("copper").is_none());

        let mut updated = custom.clone();
        updated.roughness = 0.4;
        let previous = reg.register(updated.clone());
        assert_eq!(previous, Some(custom));
        assert_eq!(reg.get("Copper").unwrap().roughness, 0.4);

        let removed = reg.remove("Copper");
        assert_eq!(removed, Some(updated));
        assert!(reg.is_empty());
    }

    #[test]
    fn sanitized_clamps_and_replaces_non_finite() {
        let dirty = PbrMaterialAsset {
            name: "Dirty".to_string(),
            base_color: [2.0, -0.5, f32::NAN, 1.5],
            metallic: f32::INFINITY,
            roughness: -0.2,
            emissive: [-1.0, f32::NAN, 3.5],
            normal_scale: -2.0,
            ao_strength: 1.8,
            ..PbrMaterialAsset::default()
        };

        let clean = dirty.sanitized();
        assert_eq!(clean.base_color, [1.0, 0.0, 1.0, 1.0]);
        assert_eq!(clean.metallic, 0.0);
        assert_eq!(clean.roughness, 0.0);
        assert_eq!(clean.emissive, [0.0, 0.0, 3.5]);
        assert_eq!(clean.normal_scale, 0.0);
        assert_eq!(clean.ao_strength, 1.0);
    }

    #[test]
    fn json_round_trip() {
        let mut reg = MaterialRegistry::with_defaults();
        let mut neon = PbrMaterialAsset::new("NeonCyan");
        neon.emissive = [0.0, 4.0, 5.0];
        neon.albedo_texture = Some("textures/neon_albedo.png".to_string());
        neon.double_sided = true;
        reg.register(neon);

        let json = reg.to_json_pretty().expect("serialize registry");
        let loaded = MaterialRegistry::from_json(&json).expect("deserialize registry");
        assert_eq!(loaded, reg);
    }

    #[test]
    fn minimal_json_uses_defaults() {
        let json = r#"{
            "materials": {
                "Simple": { "name": "Simple" }
            }
        }"#;
        let reg = MaterialRegistry::from_json(json).expect("parse minimal json");
        let simple = reg.get("Simple").expect("Simple exists");
        assert_eq!(simple.base_color, [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(simple.metallic, 0.0);
        assert_eq!(simple.roughness, 0.5);
        assert_eq!(simple.emissive, [0.0, 0.0, 0.0]);
        assert_eq!(simple.normal_scale, 1.0);
        assert_eq!(simple.ao_strength, 1.0);
        assert!(!simple.double_sided);
    }

    #[test]
    fn save_and_load_file_round_trip() {
        let reg = MaterialRegistry::with_defaults();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("cairn_mat_reg_test_{nanos}"));
        let path = dir.join("nested").join("materials.json");

        reg.save_to_path(&path).expect("save registry to file");
        let loaded = MaterialRegistry::load_from_path(&path).expect("load registry from file");
        assert_eq!(loaded, reg);

        let _ = fs::remove_dir_all(&dir);
    }
}
