//! Minimal glTF 2.0 `.gltf` JSON metadata parser.
//!
//! Parses scene hierarchy, nodes, meshes, primitives, and PBR metallic-roughness
//! materials (`baseColorFactor`, `metallicFactor`, `roughnessFactor`) without
//! pulling in an external glTF crate.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Context;
use serde::{Deserialize, Serialize};

fn default_translation() -> [f32; 3] {
    [0.0, 0.0, 0.0]
}

fn default_rotation() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

fn default_scale() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

fn default_primitive_mode() -> u32 {
    4 // TRIANGLES
}

fn default_base_color_factor() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}

fn default_unit_factor() -> f32 {
    1.0
}

fn default_alpha_cutoff() -> f32 {
    0.5
}

/// Top-level glTF 2.0 JSON metadata document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GltfAsset {
    pub asset: GltfHeader,
    #[serde(default)]
    pub scene: Option<usize>,
    #[serde(default)]
    pub scenes: Vec<GltfScene>,
    #[serde(default)]
    pub nodes: Vec<GltfNode>,
    #[serde(default)]
    pub meshes: Vec<GltfMesh>,
    #[serde(default)]
    pub materials: Vec<GltfMaterial>,
}

impl GltfAsset {
    /// Parses a glTF 2.0 JSON string into typed metadata.
    pub fn from_json_str(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Reads and parses a `.gltf` JSON file from disk.
    pub fn from_file(path: impl AsRef<Path>) -> anyhow::Result<Self> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read glTF file '{}'", path.display()))?;
        Self::from_json_str(&text)
            .with_context(|| format!("failed to parse glTF JSON '{}'", path.display()))
    }

    /// Returns the root node indices for the default scene, if defined.
    pub fn active_scene_nodes(&self) -> &[usize] {
        let idx = self.scene.unwrap_or(0);
        self.scenes
            .get(idx)
            .map(|s| s.nodes.as_slice())
            .unwrap_or(&[])
    }

    /// Looks up a material by index.
    pub fn material(&self, index: usize) -> Option<&GltfMaterial> {
        self.materials.get(index)
    }

    /// Looks up a mesh by index.
    pub fn mesh(&self, index: usize) -> Option<&GltfMesh> {
        self.meshes.get(index)
    }

    /// Looks up a node by index.
    pub fn node(&self, index: usize) -> Option<&GltfNode> {
        self.nodes.get(index)
    }
}

/// glTF `asset` metadata header.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GltfHeader {
    pub version: String,
    #[serde(default)]
    pub generator: Option<String>,
    #[serde(default)]
    pub copyright: Option<String>,
}

/// glTF scene entry referencing root node indices.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GltfScene {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub nodes: Vec<usize>,
}

/// glTF scene graph node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GltfNode {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub mesh: Option<usize>,
    #[serde(default)]
    pub children: Vec<usize>,
    #[serde(default = "default_translation")]
    pub translation: [f32; 3],
    #[serde(default = "default_rotation")]
    pub rotation: [f32; 4],
    #[serde(default = "default_scale")]
    pub scale: [f32; 3],
    #[serde(default)]
    pub matrix: Option<[f32; 16]>,
}

impl Default for GltfNode {
    fn default() -> Self {
        Self {
            name: None,
            mesh: None,
            children: Vec::new(),
            translation: default_translation(),
            rotation: default_rotation(),
            scale: default_scale(),
            matrix: None,
        }
    }
}

/// glTF mesh containing one or more drawable primitives.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GltfMesh {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub primitives: Vec<GltfPrimitive>,
}

/// glTF mesh primitive referencing attribute accessors and an optional material.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GltfPrimitive {
    #[serde(default)]
    pub attributes: BTreeMap<String, usize>,
    #[serde(default)]
    pub indices: Option<usize>,
    #[serde(default)]
    pub material: Option<usize>,
    #[serde(default = "default_primitive_mode")]
    pub mode: u32,
}

impl Default for GltfPrimitive {
    fn default() -> Self {
        Self {
            attributes: BTreeMap::new(),
            indices: None,
            material: None,
            mode: default_primitive_mode(),
        }
    }
}

/// glTF alpha blending mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum GltfAlphaMode {
    #[default]
    Opaque,
    Mask,
    Blend,
}

/// glTF PBR material definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GltfMaterial {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub pbr_metallic_roughness: GltfPbrMetallicRoughness,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_texture: Option<NormalTexture>,
    #[serde(default)]
    pub emissive_factor: [f32; 3],
    #[serde(default)]
    pub alpha_mode: GltfAlphaMode,
    #[serde(default = "default_alpha_cutoff")]
    pub alpha_cutoff: f32,
    #[serde(default)]
    pub double_sided: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emissive_texture: Option<GltfTextureInfo>,
    #[serde(default)]
    pub extensions: GltfMaterialExtensions,
}

/// Material extensions with an effect on rendering.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GltfMaterialExtensions {
    #[serde(rename = "KHR_materials_emissive_strength")]
    pub emissive_strength: Option<GltfEmissiveStrength>,
    #[serde(rename = "KHR_materials_diffuse_transmission")]
    pub diffuse_transmission: Option<GltfDiffuseTransmission>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GltfEmissiveStrength {
    #[serde(default = "default_unit_factor")]
    pub emissive_strength: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GltfDiffuseTransmission {
    #[serde(default)]
    pub diffuse_transmission_factor: f32,
    #[serde(default = "default_white")]
    pub diffuse_transmission_color_factor: [f32; 3],
    #[serde(default)]
    pub diffuse_transmission_texture: Option<GltfTextureInfo>,
    #[serde(default)]
    pub diffuse_transmission_color_texture: Option<GltfTextureInfo>,
}

fn default_white() -> [f32; 3] {
    [1.0; 3]
}

impl GltfMaterial {
    /// Emitted radiance. Zero with an emissive texture, which would mask it.
    pub fn emission(&self) -> [f32; 3] {
        let strength = self
            .extensions
            .emissive_strength
            .as_ref()
            .map_or(1.0, |e| e.emissive_strength);
        let strength = if self.emissive_texture.is_some() || !strength.is_finite() {
            0.0
        } else {
            strength.max(0.0)
        };
        self.emissive_factor.map(|v| {
            if v.is_finite() {
                v.max(0.0) * strength
            } else {
                0.0
            }
        })
    }

    /// Color and share of light passing through a thin surface.
    pub fn transmission(&self) -> [f32; 4] {
        let Some(t) = &self.extensions.diffuse_transmission else {
            return [0.0; 4];
        };
        let unit = |v: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        let [r, g, b] = t.diffuse_transmission_color_factor.map(unit);
        [r, g, b, unit(t.diffuse_transmission_factor)]
    }
}

impl Default for GltfMaterial {
    fn default() -> Self {
        Self {
            name: None,
            pbr_metallic_roughness: GltfPbrMetallicRoughness::default(),
            normal_texture: None,
            emissive_factor: [0.0, 0.0, 0.0],
            alpha_mode: GltfAlphaMode::Opaque,
            alpha_cutoff: default_alpha_cutoff(),
            double_sided: false,
            emissive_texture: None,
            extensions: Default::default(),
        }
    }
}

/// glTF metallic-roughness PBR parameter block.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GltfPbrMetallicRoughness {
    #[serde(default = "default_base_color_factor")]
    pub base_color_factor: [f32; 4],
    #[serde(default = "default_unit_factor")]
    pub metallic_factor: f32,
    #[serde(default = "default_unit_factor")]
    pub roughness_factor: f32,
    #[serde(default)]
    pub base_color_texture: Option<GltfTextureInfo>,
    #[serde(default)]
    pub metallic_roughness_texture: Option<GltfTextureInfo>,
}

impl Default for GltfPbrMetallicRoughness {
    fn default() -> Self {
        Self {
            base_color_factor: default_base_color_factor(),
            metallic_factor: 1.0,
            roughness_factor: 1.0,
            base_color_texture: None,
            metallic_roughness_texture: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NormalTexture {
    #[serde(flatten)]
    pub info: GltfTextureInfo,
    #[serde(default = "default_unit_factor")]
    pub scale: f32,
}

/// Reference to a texture index and UV channel.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GltfTextureInfo {
    pub index: usize,
    #[serde(default)]
    pub tex_coord: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_GLTF: &str = r#"{
        "asset": {
            "version": "2.0",
            "generator": "cairn-test"
        },
        "scene": 0,
        "scenes": [
            { "name": "Main", "nodes": [0] }
        ],
        "nodes": [
            {
                "name": "Root",
                "children": [1],
                "translation": [1.0, 2.0, 3.0]
            },
            {
                "name": "Crate",
                "mesh": 0,
                "scale": [2.0, 2.0, 2.0]
            }
        ],
        "meshes": [
            {
                "name": "CrateMesh",
                "primitives": [
                    {
                        "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
                        "indices": 3,
                        "material": 0
                    }
                ]
            }
        ],
        "materials": [
            {
                "name": "PaintedMetal",
                "pbrMetallicRoughness": {
                    "baseColorFactor": [0.8, 0.2, 0.1, 1.0],
                    "metallicFactor": 0.9,
                    "roughnessFactor": 0.35,
                    "baseColorTexture": { "index": 0, "texCoord": 1 }
                },
                "alphaMode": "MASK",
                "alphaCutoff": 0.25,
                "doubleSided": true
            }
        ]
    }"#;

    #[test]
    fn parses_nodes_meshes_and_materials() {
        let gltf = GltfAsset::from_json_str(SAMPLE_GLTF).expect("sample glTF should parse");
        assert_eq!(gltf.asset.version, "2.0");
        assert_eq!(gltf.asset.generator.as_deref(), Some("cairn-test"));
        assert_eq!(gltf.active_scene_nodes(), &[0]);

        let root = gltf.node(0).expect("root node");
        assert_eq!(root.name.as_deref(), Some("Root"));
        assert_eq!(root.children, vec![1]);
        assert_eq!(root.translation, [1.0, 2.0, 3.0]);
        assert_eq!(root.rotation, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(root.scale, [1.0, 1.0, 1.0]);

        let crate_node = gltf.node(1).expect("crate node");
        assert_eq!(crate_node.mesh, Some(0));
        assert_eq!(crate_node.scale, [2.0, 2.0, 2.0]);

        let mesh = gltf.mesh(0).expect("crate mesh");
        assert_eq!(mesh.name.as_deref(), Some("CrateMesh"));
        assert_eq!(mesh.primitives.len(), 1);
        let prim = &mesh.primitives[0];
        assert_eq!(prim.attributes.get("POSITION"), Some(&0));
        assert_eq!(prim.indices, Some(3));
        assert_eq!(prim.material, Some(0));
        assert_eq!(prim.mode, 4);

        let mat = gltf.material(0).expect("material");
        assert_eq!(mat.name.as_deref(), Some("PaintedMetal"));
        assert_eq!(
            mat.pbr_metallic_roughness.base_color_factor,
            [0.8, 0.2, 0.1, 1.0]
        );
        assert_eq!(mat.pbr_metallic_roughness.metallic_factor, 0.9);
        assert_eq!(mat.pbr_metallic_roughness.roughness_factor, 0.35);
        assert_eq!(
            mat.pbr_metallic_roughness.base_color_texture,
            Some(GltfTextureInfo {
                index: 0,
                tex_coord: 1,
            })
        );
        assert_eq!(mat.alpha_mode, GltfAlphaMode::Mask);
        assert_eq!(mat.alpha_cutoff, 0.25);
        assert!(mat.double_sided);
    }

    #[test]
    fn applies_gltf_spec_defaults() {
        let minimal = r#"{
            "asset": { "version": "2.0" },
            "materials": [{}]
        }"#;
        let gltf = GltfAsset::from_json_str(minimal).expect("minimal glTF should parse");
        assert!(gltf.active_scene_nodes().is_empty());
        let mat = gltf.material(0).expect("default material");
        assert_eq!(
            mat.pbr_metallic_roughness.base_color_factor,
            [1.0, 1.0, 1.0, 1.0]
        );
        assert_eq!(mat.pbr_metallic_roughness.metallic_factor, 1.0);
        assert_eq!(mat.pbr_metallic_roughness.roughness_factor, 1.0);
        assert_eq!(mat.alpha_mode, GltfAlphaMode::Opaque);
        assert_eq!(mat.alpha_cutoff, 0.5);
        assert!(!mat.double_sided);
    }

    #[test]
    fn rejects_invalid_json() {
        assert!(GltfAsset::from_json_str("{ not valid json").is_err());
    }
}
