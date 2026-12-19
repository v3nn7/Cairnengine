//! Standalone PBR material graph editor view-model.
//!
//! Provides a pure-Rust data model for editing physically based rendering (PBR)
//! materials and their node graphs without any UI framework dependency.
//! Includes built-in material presets, parameter and graph validation,
//! live CPU preview evaluation, WGSL snippet generation, and JSON serialization.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write as _;

use glam::{Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};

/// Unique identifier for a node inside a [`MaterialEditorModel`] graph.
pub type NodeId = u32;

/// Reserved port names on the PBR output node.
pub mod ports {
    /// Linear RGBA base color input port.
    pub const BASE_COLOR: &str = "base_color";
    /// Scalar metallic factor input port (`0.0..=1.0`).
    pub const METALLIC: &str = "metallic";
    /// Scalar roughness factor input port (`0.0..=1.0`).
    pub const ROUGHNESS: &str = "roughness";
    /// Scalar ambient occlusion factor input port (`0.0..=1.0`).
    pub const AO: &str = "ao";
    /// Linear RGB emissive radiance input port.
    pub const EMISSIVE: &str = "emissive";
    /// Scalar alpha opacity input port (`0.0..=1.0`).
    pub const ALPHA: &str = "alpha";
    /// Scalar clearcoat layer strength input port (`0.0..=1.0`).
    pub const CLEARCOAT: &str = "clearcoat";
    /// Scalar clearcoat roughness input port (`0.0..=1.0`).
    pub const CLEARCOAT_ROUGHNESS: &str = "clearcoat_roughness";
    /// Default single-output port name on value/math nodes.
    pub const OUT: &str = "out";
    /// First operand input port on binary math nodes.
    pub const A: &str = "a";
    /// Second operand input port on binary math nodes.
    pub const B: &str = "b";
    /// Value input port on unary/filter nodes.
    pub const IN: &str = "in";
    /// Interpolation factor port on [`super::MaterialNodeKind::Lerp`] nodes.
    pub const T: &str = "t";
}

/// Logical PBR channel targeted by an editor control or graph link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MaterialChannel {
    /// Albedo / base color in linear space.
    BaseColor,
    /// Metalness factor (`0.0` dielectric, `1.0` conductor).
    Metallic,
    /// Microfacet surface roughness (`0.0` mirror, `1.0` diffuse-rough).
    Roughness,
    /// Tangent-space normal map scale.
    Normal,
    /// Ambient occlusion multiplier.
    AmbientOcclusion,
    /// Emissive radiance output.
    Emissive,
    /// Surface opacity.
    Alpha,
    /// Clearcoat layer intensity.
    Clearcoat,
    /// Clearcoat layer roughness.
    ClearcoatRoughness,
}

impl MaterialChannel {
    /// Returns the corresponding input port name on the PBR output node.
    #[must_use]
    pub const fn port_name(self) -> &'static str {
        match self {
            Self::BaseColor => ports::BASE_COLOR,
            Self::Metallic => ports::METALLIC,
            Self::Roughness => ports::ROUGHNESS,
            Self::Normal => "normal",
            Self::AmbientOcclusion => ports::AO,
            Self::Emissive => ports::EMISSIVE,
            Self::Alpha => ports::ALPHA,
            Self::Clearcoat => ports::CLEARCOAT,
            Self::ClearcoatRoughness => ports::CLEARCOAT_ROUGHNESS,
        }
    }
}

/// Alpha blending mode for a PBR material.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub enum BlendMode {
    /// Fully opaque surface with depth write enabled.
    #[default]
    Opaque,
    /// Alpha-tested cutout surface discarding fragments below `cutoff`.
    Mask {
        /// Alpha threshold in `0.0..=1.0`.
        cutoff: f32,
    },
    /// Alpha-blended translucent surface.
    Transparent,
}

/// Texture channel swizzle mask for packed texture sampling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ChannelMask {
    /// Red channel.
    R,
    /// Green channel.
    G,
    /// Blue channel.
    B,
    /// Alpha channel.
    A,
    /// RGB triplet.
    #[default]
    Rgb,
}

/// Parameters describing a texture binding inside a material graph node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextureBinding {
    /// Logical asset path or URI of the texture.
    pub asset_path: String,
    /// UV tiling multiplier.
    pub uv_scale: Vec2,
    /// UV offset added after scaling.
    pub uv_offset: Vec2,
    /// Whether the texture should be decoded from sRGB to linear space.
    pub srgb: bool,
    /// Channel mask extracted during sampling.
    pub mask: ChannelMask,
    /// Whether this binding is active.
    pub enabled: bool,
}

impl Default for TextureBinding {
    fn default() -> Self {
        Self {
            asset_path: String::new(),
            uv_scale: Vec2::ONE,
            uv_offset: Vec2::ZERO,
            srgb: false,
            mask: ChannelMask::Rgb,
            enabled: true,
        }
    }
}

/// Core scalar and vector parameters of a PBR metallic-roughness material.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PbrParameters {
    /// Linear RGBA base color.
    pub base_color: Vec4,
    /// Metallic factor (`0.0..=1.0`).
    pub metallic: f32,
    /// Microfacet roughness (`0.04..=1.0` recommended).
    pub roughness: f32,
    /// Tangent-space normal perturbation strength (`>= 0.0`).
    pub normal_scale: f32,
    /// Ambient occlusion influence (`0.0..=1.0`).
    pub ao_strength: f32,
    /// Linear RGB emissive tint (`>= 0.0` per channel).
    pub emissive_color: Vec3,
    /// Multiplier applied to `emissive_color` (`>= 0.0`).
    pub emissive_intensity: f32,
    /// Index of refraction for dielectric specular reflectance (`1.0..=3.0`).
    pub ior: f32,
    /// Clearcoat layer strength (`0.0..=1.0`).
    pub clearcoat: f32,
    /// Clearcoat layer roughness (`0.04..=1.0` recommended).
    pub clearcoat_roughness: f32,
    /// Disable backface culling when `true`.
    pub double_sided: bool,
    /// Alpha compositing mode.
    pub blend_mode: BlendMode,
}

impl Default for PbrParameters {
    fn default() -> Self {
        Self {
            base_color: Vec4::new(0.8, 0.8, 0.8, 1.0),
            metallic: 0.0,
            roughness: 0.5,
            normal_scale: 1.0,
            ao_strength: 1.0,
            emissive_color: Vec3::ZERO,
            emissive_intensity: 0.0,
            ior: 1.5,
            clearcoat: 0.0,
            clearcoat_roughness: 0.1,
            double_sided: false,
            blend_mode: BlendMode::Opaque,
        }
    }
}

impl PbrParameters {
    /// Clamps all finite parameters to valid physical ranges and replaces
    /// non-finite values with safe defaults.
    pub fn clamp_in_place(&mut self) {
        let def = Self::default();
        self.base_color = sanitize_vec4(self.base_color, def.base_color).clamp(Vec4::ZERO, Vec4::ONE);
        self.metallic = sanitize_f32(self.metallic, def.metallic).clamp(0.0, 1.0);
        self.roughness = sanitize_f32(self.roughness, def.roughness).clamp(0.04, 1.0);
        self.normal_scale = sanitize_f32(self.normal_scale, def.normal_scale).clamp(0.0, 2.0);
        self.ao_strength = sanitize_f32(self.ao_strength, def.ao_strength).clamp(0.0, 1.0);
        self.emissive_color = sanitize_vec3(self.emissive_color, def.emissive_color).max(Vec3::ZERO);
        self.emissive_intensity =
            sanitize_f32(self.emissive_intensity, def.emissive_intensity).max(0.0);
        self.ior = sanitize_f32(self.ior, def.ior).clamp(1.0, 3.0);
        self.clearcoat = sanitize_f32(self.clearcoat, def.clearcoat).clamp(0.0, 1.0);
        self.clearcoat_roughness =
            sanitize_f32(self.clearcoat_roughness, def.clearcoat_roughness).clamp(0.04, 1.0);
        if let BlendMode::Mask { cutoff } = &mut self.blend_mode {
            *cutoff = sanitize_f32(*cutoff, 0.5).clamp(0.0, 1.0);
        }
    }

    /// Computes dielectric base specular reflectance `F0` from `ior`.
    #[must_use]
    pub fn dielectric_f0(&self) -> f32 {
        let ior = sanitize_f32(self.ior, 1.5).max(1.0);
        let r = (ior - 1.0) / (ior + 1.0);
        r * r
    }
}

/// Built-in physically plausible PBR material presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MaterialPreset {
    /// Smooth non-metallic plastic.
    DielectricPlastic,
    /// Anisotropy-approximated brushed aluminum.
    BrushedMetal,
    /// Mirror-polished metallic gold.
    PolishedGold,
    /// Rough matte architectural stone.
    RoughStone,
    /// Translucent frosted glass.
    FrostedGlass,
    /// High-intensity emissive neon strip.
    EmissiveNeon,
    /// Glossy automotive paint with clearcoat layer.
    ClearcoatCarPaint,
    /// Soft diffuse rubber.
    MatteRubber,
}

impl MaterialPreset {
    /// Returns every built-in preset in display order.
    #[must_use]
    pub const fn all() -> &'static [Self] {
        &[
            Self::DielectricPlastic,
            Self::BrushedMetal,
            Self::PolishedGold,
            Self::RoughStone,
            Self::FrostedGlass,
            Self::EmissiveNeon,
            Self::ClearcoatCarPaint,
            Self::MatteRubber,
        ]
    }

    /// Returns a human-readable preset name.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::DielectricPlastic => "Dielectric Plastic",
            Self::BrushedMetal => "Brushed Metal",
            Self::PolishedGold => "Polished Gold",
            Self::RoughStone => "Rough Stone",
            Self::FrostedGlass => "Frosted Glass",
            Self::EmissiveNeon => "Emissive Neon",
            Self::ClearcoatCarPaint => "Clearcoat Car Paint",
            Self::MatteRubber => "Matte Rubber",
        }
    }

    /// Returns the base [`PbrParameters`] associated with this preset.
    #[must_use]
    pub fn to_parameters(self) -> PbrParameters {
        match self {
            Self::DielectricPlastic => PbrParameters {
                base_color: Vec4::new(0.18, 0.45, 0.85, 1.0),
                metallic: 0.0,
                roughness: 0.35,
                ior: 1.49,
                ..PbrParameters::default()
            },
            Self::BrushedMetal => PbrParameters {
                base_color: Vec4::new(0.76, 0.78, 0.81, 1.0),
                metallic: 1.0,
                roughness: 0.32,
                ior: 1.5,
                ..PbrParameters::default()
            },
            Self::PolishedGold => PbrParameters {
                base_color: Vec4::new(1.0, 0.766, 0.336, 1.0),
                metallic: 1.0,
                roughness: 0.08,
                ior: 1.5,
                ..PbrParameters::default()
            },
            Self::RoughStone => PbrParameters {
                base_color: Vec4::new(0.42, 0.40, 0.37, 1.0),
                metallic: 0.0,
                roughness: 0.88,
                normal_scale: 1.25,
                ao_strength: 1.0,
                ior: 1.52,
                ..PbrParameters::default()
            },
            Self::FrostedGlass => PbrParameters {
                base_color: Vec4::new(0.88, 0.94, 0.98, 0.35),
                metallic: 0.0,
                roughness: 0.22,
                ior: 1.52,
                double_sided: true,
                blend_mode: BlendMode::Transparent,
                ..PbrParameters::default()
            },
            Self::EmissiveNeon => PbrParameters {
                base_color: Vec4::new(0.05, 0.05, 0.08, 1.0),
                metallic: 0.0,
                roughness: 0.2,
                emissive_color: Vec3::new(0.15, 0.92, 1.0),
                emissive_intensity: 6.0,
                ..PbrParameters::default()
            },
            Self::ClearcoatCarPaint => PbrParameters {
                base_color: Vec4::new(0.72, 0.04, 0.06, 1.0),
                metallic: 0.65,
                roughness: 0.28,
                ior: 1.55,
                clearcoat: 1.0,
                clearcoat_roughness: 0.06,
                ..PbrParameters::default()
            },
            Self::MatteRubber => PbrParameters {
                base_color: Vec4::new(0.12, 0.12, 0.13, 1.0),
                metallic: 0.0,
                roughness: 0.94,
                ior: 1.51,
                ..PbrParameters::default()
            },
        }
    }
}

/// Functional category of a node in the PBR material graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MaterialNodeKind {
    /// Emits a constant scalar float value.
    ConstantFloat {
        /// Output scalar value.
        value: f32,
    },
    /// Emits a constant linear RGBA color.
    ConstantColor {
        /// Output color vector.
        value: Vec4,
    },
    /// Samples a texture resource (evaluated deterministically as a tint proxy on CPU).
    TextureSample {
        /// Texture binding configuration.
        binding: TextureBinding,
    },
    /// Multiplies input `a` by input `b` (or `factor` if `b` is unconnected).
    Multiply {
        /// Fallback multiplier when port `b` is unconnected.
        factor: f32,
    },
    /// Adds inputs `a` and `b`.
    Add,
    /// Linearly interpolates between `a` and `b` using factor `t`.
    Lerp {
        /// Fallback blend factor when port `t` is unconnected.
        t: f32,
    },
    /// Clamps input `in` to `[min, max]`.
    Clamp {
        /// Lower bound.
        min: f32,
        /// Upper bound.
        max: f32,
    },
    /// Clamps input `in` to `[0.0, 1.0]`.
    Saturate,
    /// View-dependent Fresnel term `bias + (1 - bias) * pow(1 - n_dot_v, power)`.
    Fresnel {
        /// Exponent controlling falloff steepness.
        power: f32,
        /// Base value at facing angles (`n_dot_v = 1`).
        bias: f32,
    },
    /// Terminal sink node collecting final PBR surface attributes.
    PbrOutput,
}

impl MaterialNodeKind {
    /// Returns whether this node is the terminal PBR output sink.
    #[must_use]
    pub const fn is_output(&self) -> bool {
        matches!(self, Self::PbrOutput)
    }

    /// Returns a short display label for the node kind.
    #[must_use]
    pub const fn kind_name(&self) -> &'static str {
        match self {
            Self::ConstantFloat { .. } => "Constant Float",
            Self::ConstantColor { .. } => "Constant Color",
            Self::TextureSample { .. } => "Texture Sample",
            Self::Multiply { .. } => "Multiply",
            Self::Add => "Add",
            Self::Lerp { .. } => "Lerp",
            Self::Clamp { .. } => "Clamp",
            Self::Saturate => "Saturate",
            Self::Fresnel { .. } => "Fresnel",
            Self::PbrOutput => "PBR Output",
        }
    }
}

/// A single node inside the material graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialNode {
    /// Unique identifier within the graph.
    pub id: NodeId,
    /// User-visible node title.
    pub label: String,
    /// 2D editor canvas coordinates.
    pub position: Vec2,
    /// Node behavior and embedded parameters.
    pub kind: MaterialNodeKind,
}

/// A directed edge connecting an output port to an input port.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MaterialEdge {
    /// Source node identifier.
    pub from_node: NodeId,
    /// Source output port name.
    pub from_port: String,
    /// Destination node identifier.
    pub to_node: NodeId,
    /// Destination input port name.
    pub to_port: String,
}

/// Severity level for validation diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ValidationSeverity {
    /// Non-blocking issue or best-practice recommendation.
    Warning,
    /// Blocking issue that makes the material invalid for rendering or export.
    Error,
}

/// A single validation diagnostic emitted by [`MaterialEditorModel::validate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationIssue {
    /// Dotted field path or node identifier associated with the issue.
    pub field: String,
    /// Issue severity.
    pub severity: ValidationSeverity,
    /// Human-readable description of the problem.
    pub message: String,
}

/// Aggregated result of validating material parameters and graph topology.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationReport {
    /// All diagnostics gathered during validation.
    pub issues: Vec<ValidationIssue>,
}

impl ValidationReport {
    /// Returns `true` when there are no error-level diagnostics.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        !self
            .issues
            .iter()
            .any(|issue| issue.severity == ValidationSeverity::Error)
    }

    /// Returns `true` when at least one warning-level diagnostic is present.
    #[must_use]
    pub fn has_warnings(&self) -> bool {
        self.issues
            .iter()
            .any(|issue| issue.severity == ValidationSeverity::Warning)
    }

    /// Iterates over error-level issues.
    pub fn errors(&self) -> impl Iterator<Item = &ValidationIssue> {
        self.issues
            .iter()
            .filter(|issue| issue.severity == ValidationSeverity::Error)
    }

    /// Iterates over warning-level issues.
    pub fn warnings(&self) -> impl Iterator<Item = &ValidationIssue> {
        self.issues
            .iter()
            .filter(|issue| issue.severity == ValidationSeverity::Warning)
    }

    fn push(&mut self, field: impl Into<String>, severity: ValidationSeverity, message: impl Into<String>) {
        self.issues.push(ValidationIssue {
            field: field.into(),
            severity,
            message: message.into(),
        });
    }
}

/// Lighting and geometry inputs for CPU live preview evaluation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviewEnvironment {
    /// Direction pointing toward the primary directional light.
    pub light_dir: Vec3,
    /// Linear RGB color of the primary directional light.
    pub light_color: Vec3,
    /// Intensity multiplier for the primary directional light.
    pub light_intensity: f32,
    /// Linear RGB ambient irradiance.
    pub ambient_color: Vec3,
    /// Direction pointing toward the camera.
    pub view_dir: Vec3,
    /// Unit surface normal at the preview sample point.
    pub normal: Vec3,
    /// UV coordinates for graph evaluation.
    pub uv: Vec2,
}

impl Default for PreviewEnvironment {
    fn default() -> Self {
        Self {
            light_dir: Vec3::new(0.45, 0.78, 0.44).normalize(),
            light_color: Vec3::ONE,
            light_intensity: 2.5,
            ambient_color: Vec3::splat(0.18),
            view_dir: Vec3::new(0.0, 0.25, 0.97).normalize(),
            normal: Vec3::Z,
            uv: Vec2::new(0.5, 0.5),
        }
    }
}

/// Evaluated CPU preview result for a single sample point on the material.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PbrPreviewSample {
    /// Effective linear RGBA base color after graph evaluation.
    pub base_color: Vec4,
    /// Effective metallic value (`0.0..=1.0`).
    pub metallic: f32,
    /// Effective roughness value (`0.04..=1.0`).
    pub roughness: f32,
    /// Effective linear RGB emissive contribution.
    pub emissive: Vec3,
    /// Effective ambient occlusion multiplier (`0.0..=1.0`).
    pub ao: f32,
    /// Effective surface alpha (`0.0..=1.0`).
    pub alpha: f32,
    /// Effective clearcoat intensity (`0.0..=1.0`).
    pub clearcoat: f32,
    /// Effective clearcoat roughness (`0.04..=1.0`).
    pub clearcoat_roughness: f32,
    /// Surface base reflectance `F0`.
    pub f0: Vec3,
    /// Clamped dot product `N · L`.
    pub n_dot_l: f32,
    /// Clamped dot product `N · V`.
    pub n_dot_v: f32,
    /// Schlick Fresnel term at the preview half-vector angle.
    pub fresnel_schlick: Vec3,
    /// Shaded linear RGB radiance before tone mapping.
    pub final_linear_rgb: Vec3,
    /// Gamma-encoded sRGB preview color clamped to `0.0..=1.0`.
    pub srgb_preview_rgb: Vec3,
    /// `true` when [`BlendMode::Mask`] discards this sample.
    pub is_cutout_discarded: bool,
}

/// Options controlling WGSL shader snippet generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WgslGenOptions {
    /// Name of the generated uniform struct (when enabled).
    pub struct_name: String,
    /// Name of the generated evaluation function.
    pub fn_name: String,
    /// Emit descriptive WGSL comments in the output.
    pub include_comments: bool,
    /// Emit the uniform parameter struct definition.
    pub include_uniform_struct: bool,
}

impl Default for WgslGenOptions {
    fn default() -> Self {
        Self {
            struct_name: "MaterialParams".to_string(),
            fn_name: "eval_material".to_string(),
            include_comments: true,
            include_uniform_struct: true,
        }
    }
}

/// Pure-Rust view-model for a PBR material and its optional node graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialEditorModel {
    /// Human-readable material asset name.
    pub name: String,
    /// Direct PBR parameters used directly or as defaults for unconnected ports.
    pub params: PbrParameters,
    /// Graph nodes (always contains a [`MaterialNodeKind::PbrOutput`] sink by default).
    pub nodes: Vec<MaterialNode>,
    /// Directed edges linking node ports.
    pub edges: Vec<MaterialEdge>,
    /// Currently selected node in the editor UI, if any.
    pub selected_node: Option<NodeId>,
    /// Whether the model has unsaved modifications.
    pub dirty: bool,
    next_node_id: NodeId,
}

impl Default for MaterialEditorModel {
    fn default() -> Self {
        Self::new("Untitled Material")
    }
}

impl MaterialEditorModel {
    /// Creates a new material editor model with default PBR parameters and a single output node.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        let output_node = MaterialNode {
            id: 1,
            label: "PBR Output".to_string(),
            position: Vec2::new(420.0, 120.0),
            kind: MaterialNodeKind::PbrOutput,
        };
        Self {
            name: name.into(),
            params: PbrParameters::default(),
            nodes: vec![output_node],
            edges: Vec::new(),
            selected_node: Some(1),
            dirty: false,
            next_node_id: 2,
        }
    }

    /// Creates a material editor model initialized from a built-in [`MaterialPreset`].
    #[must_use]
    pub fn from_preset(preset: MaterialPreset) -> Self {
        let mut model = Self::new(preset.display_name());
        model.params = preset.to_parameters();
        model
    }

    /// Applies a built-in preset to the material parameters and marks the model dirty.
    pub fn apply_preset(&mut self, preset: MaterialPreset) {
        self.params = preset.to_parameters();
        self.dirty = true;
    }

    /// Adds a new node to the graph and returns its assigned [`NodeId`].
    pub fn add_node(
        &mut self,
        label: impl Into<String>,
        position: Vec2,
        kind: MaterialNodeKind,
    ) -> NodeId {
        let id = self.next_node_id;
        self.next_node_id = self.next_node_id.saturating_add(1);
        self.nodes.push(MaterialNode {
            id,
            label: label.into(),
            position,
            kind,
        });
        self.dirty = true;
        id
    }

    /// Removes a node and all incident edges. Returns `false` if the node was not found
    /// or is the terminal output node.
    pub fn remove_node(&mut self, id: NodeId) -> bool {
        let Some(pos) = self.nodes.iter().position(|n| n.id == id) else {
            return false;
        };
        if self.nodes[pos].kind.is_output() {
            return false;
        }
        self.nodes.remove(pos);
        self.edges
            .retain(|edge| edge.from_node != id && edge.to_node != id);
        if self.selected_node == Some(id) {
            self.selected_node = None;
        }
        self.dirty = true;
        true
    }

    /// Looks up a node by its identifier.
    #[must_use]
    pub fn node(&self, id: NodeId) -> Option<&MaterialNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Returns the identifier of the first [`MaterialNodeKind::PbrOutput`] node.
    #[must_use]
    pub fn output_node_id(&self) -> Option<NodeId> {
        self.nodes.iter().find(|n| n.kind.is_output()).map(|n| n.id)
    }

    /// Connects `from_node:from_port` to `to_node:to_port`, replacing any existing
    /// edge targeting the same destination port. Rejects missing nodes, self-loops,
    /// and edges that would introduce a cycle.
    pub fn connect(
        &mut self,
        from_node: NodeId,
        from_port: impl Into<String>,
        to_node: NodeId,
        to_port: impl Into<String>,
    ) -> Result<(), String> {
        if from_node == to_node {
            return Err("Self-connections are not allowed".to_string());
        }
        if self.node(from_node).is_none() {
            return Err(format!("Source node {from_node} does not exist"));
        }
        if self.node(to_node).is_none() {
            return Err(format!("Destination node {to_node} does not exist"));
        }
        let from_port = from_port.into();
        let to_port = to_port.into();

        let previous_edges = self.edges.clone();
        self.edges
            .retain(|e| !(e.to_node == to_node && e.to_port == to_port));
        self.edges.push(MaterialEdge {
            from_node,
            from_port,
            to_node,
            to_port,
        });

        if self.has_cycle() {
            self.edges = previous_edges;
            return Err("Connection would introduce a cycle in the material graph".to_string());
        }

        self.dirty = true;
        Ok(())
    }

    /// Removes any edge targeting `to_node:to_port`. Returns `true` if an edge was removed.
    pub fn disconnect_input(&mut self, to_node: NodeId, to_port: &str) -> bool {
        let before = self.edges.len();
        self.edges
            .retain(|e| !(e.to_node == to_node && e.to_port == to_port));
        let removed = self.edges.len() != before;
        if removed {
            self.dirty = true;
        }
        removed
    }

    /// Returns a topological ordering of node IDs (sources before sinks), or `None`
    /// if the graph contains a cycle.
    #[must_use]
    pub fn topological_order(&self) -> Option<Vec<NodeId>> {
        let node_ids: HashSet<NodeId> = self.nodes.iter().map(|n| n.id).collect();
        let mut indegree: HashMap<NodeId, usize> = node_ids.iter().map(|&id| (id, 0)).collect();
        let mut outgoing: HashMap<NodeId, Vec<NodeId>> = HashMap::new();

        for edge in &self.edges {
            if !node_ids.contains(&edge.from_node) || !node_ids.contains(&edge.to_node) {
                continue;
            }
            if let Some(deg) = indegree.get_mut(&edge.to_node) {
                *deg += 1;
            }
            outgoing.entry(edge.from_node).or_default().push(edge.to_node);
        }

        let mut queue: VecDeque<NodeId> = self
            .nodes
            .iter()
            .filter(|n| indegree.get(&n.id).copied().unwrap_or(0) == 0)
            .map(|n| n.id)
            .collect();

        let mut order = Vec::with_capacity(self.nodes.len());
        while let Some(id) = queue.pop_front() {
            order.push(id);
            if let Some(neighbors) = outgoing.get(&id) {
                for &next in neighbors {
                    if let Some(deg) = indegree.get_mut(&next) {
                        *deg -= 1;
                        if *deg == 0 {
                            queue.push_back(next);
                        }
                    }
                }
            }
        }

        if order.len() == self.nodes.len() {
            Some(order)
        } else {
            None
        }
    }

    /// Returns `true` when the graph contains a directed cycle.
    #[must_use]
    pub fn has_cycle(&self) -> bool {
        self.topological_order().is_none()
    }

    /// Clamps all material parameters and marks the model dirty if anything changed.
    pub fn clamp_parameters(&mut self) {
        let before = self.params.clone();
        self.params.clamp_in_place();
        if self.params != before {
            self.dirty = true;
        }
    }

    /// Clears the dirty flag after saving.
    pub fn mark_clean(&mut self) {
        self.dirty = false;
    }

    /// Validates all PBR parameters, node values, and graph topology.
    #[must_use]
    pub fn validate(&self) -> ValidationReport {
        let mut report = ValidationReport::default();
        self.validate_params(&mut report);
        self.validate_graph(&mut report);
        report
    }

    fn validate_params(&self, report: &mut ValidationReport) {
        let p = &self.params;

        validate_vec4_unit("base_color", p.base_color, report);
        validate_unit_scalar("metallic", p.metallic, report);

        if !p.roughness.is_finite() {
            report.push(
                "roughness",
                ValidationSeverity::Error,
                "Roughness must be a finite number",
            );
        } else if !(0.0..=1.0).contains(&p.roughness) {
            report.push(
                "roughness",
                ValidationSeverity::Error,
                "Roughness must be in the range 0.0..=1.0",
            );
        } else if p.roughness < 0.04 {
            report.push(
                "roughness",
                ValidationSeverity::Warning,
                "Roughness below 0.04 may cause specular aliasing artifacts",
            );
        }

        if !p.normal_scale.is_finite() || p.normal_scale < 0.0 {
            report.push(
                "normal_scale",
                ValidationSeverity::Error,
                "Normal scale must be a finite non-negative number",
            );
        } else if p.normal_scale > 2.0 {
            report.push(
                "normal_scale",
                ValidationSeverity::Warning,
                "Normal scale above 2.0 may produce extreme shading distortion",
            );
        }

        validate_unit_scalar("ao_strength", p.ao_strength, report);

        if !p.emissive_color.is_finite()
            || p.emissive_color.x < 0.0
            || p.emissive_color.y < 0.0
            || p.emissive_color.z < 0.0
        {
            report.push(
                "emissive_color",
                ValidationSeverity::Error,
                "Emissive color channels must be finite and non-negative",
            );
        }

        if !p.emissive_intensity.is_finite() || p.emissive_intensity < 0.0 {
            report.push(
                "emissive_intensity",
                ValidationSeverity::Error,
                "Emissive intensity must be finite and non-negative",
            );
        }

        if !p.ior.is_finite() || p.ior < 1.0 {
            report.push(
                "ior",
                ValidationSeverity::Error,
                "Index of refraction (IOR) must be finite and >= 1.0",
            );
        } else if p.ior > 3.0 {
            report.push(
                "ior",
                ValidationSeverity::Warning,
                "Index of refraction above 3.0 is outside common physical materials",
            );
        }

        validate_unit_scalar("clearcoat", p.clearcoat, report);

        if !p.clearcoat_roughness.is_finite() || !(0.0..=1.0).contains(&p.clearcoat_roughness) {
            report.push(
                "clearcoat_roughness",
                ValidationSeverity::Error,
                "Clearcoat roughness must be in the range 0.0..=1.0",
            );
        } else if p.clearcoat_roughness < 0.04 {
            report.push(
                "clearcoat_roughness",
                ValidationSeverity::Warning,
                "Clearcoat roughness below 0.04 may cause specular aliasing artifacts",
            );
        }

        if let BlendMode::Mask { cutoff } = p.blend_mode {
            validate_unit_scalar("blend_mode.cutoff", cutoff, report);
        }
    }

    fn validate_graph(&self, report: &mut ValidationReport) {
        let output_count = self.nodes.iter().filter(|n| n.kind.is_output()).count();
        if output_count == 0 {
            report.push(
                "graph",
                ValidationSeverity::Error,
                "Material graph is missing a PBR Output node",
            );
        } else if output_count > 1 {
            report.push(
                "graph",
                ValidationSeverity::Warning,
                "Material graph has multiple PBR Output nodes; only the first is evaluated",
            );
        }

        let node_ids: HashSet<NodeId> = self.nodes.iter().map(|n| n.id).collect();
        for node in &self.nodes {
            match &node.kind {
                MaterialNodeKind::ConstantFloat { value } if !value.is_finite() => {
                    report.push(
                        format!("node.{}", node.id),
                        ValidationSeverity::Error,
                        "Constant float node contains a non-finite value",
                    );
                }
                MaterialNodeKind::ConstantColor { value } if !value.is_finite() => {
                    report.push(
                        format!("node.{}", node.id),
                        ValidationSeverity::Error,
                        "Constant color node contains a non-finite component",
                    );
                }
                MaterialNodeKind::Clamp { min, max } if !min.is_finite() || !max.is_finite() => {
                    report.push(
                        format!("node.{}", node.id),
                        ValidationSeverity::Error,
                        "Clamp bounds must be finite numbers",
                    );
                }
                MaterialNodeKind::Clamp { min, max } if min > max => {
                    report.push(
                        format!("node.{}", node.id),
                        ValidationSeverity::Warning,
                        "Clamp minimum exceeds maximum",
                    );
                }
                MaterialNodeKind::Fresnel { power, bias }
                    if !power.is_finite() || !bias.is_finite() =>
                {
                    report.push(
                        format!("node.{}", node.id),
                        ValidationSeverity::Error,
                        "Fresnel parameters must be finite numbers",
                    );
                }
                MaterialNodeKind::Multiply { factor } if !factor.is_finite() => {
                    report.push(
                        format!("node.{}", node.id),
                        ValidationSeverity::Error,
                        "Multiply factor must be finite",
                    );
                }
                MaterialNodeKind::Lerp { t } if !t.is_finite() => {
                    report.push(
                        format!("node.{}", node.id),
                        ValidationSeverity::Error,
                        "Lerp factor must be finite",
                    );
                }
                _ => {}
            }
        }

        for edge in &self.edges {
            if edge.from_node == edge.to_node {
                report.push(
                    format!("edge.{}->{}", edge.from_node, edge.to_node),
                    ValidationSeverity::Error,
                    "Edge forms a self-loop",
                );
            }
            if !node_ids.contains(&edge.from_node) || !node_ids.contains(&edge.to_node) {
                report.push(
                    format!("edge.{}->{}", edge.from_node, edge.to_node),
                    ValidationSeverity::Error,
                    "Edge references a missing node",
                );
            }
        }

        if self.has_cycle() {
            report.push(
                "graph",
                ValidationSeverity::Error,
                "Material graph contains a cycle",
            );
        }
    }

    /// Evaluates connected graph nodes for the given `uv` and `n_dot_v`, producing
    /// effective [`PbrParameters`] with `self.params` as defaults for unconnected ports.
    #[must_use]
    pub fn evaluate_graph_parameters(&self, uv: Vec2, n_dot_v: f32) -> PbrParameters {
        let mut effective = self.params.clone();
        let Some(order) = self.topological_order() else {
            return effective;
        };

        let mut values: HashMap<NodeId, Vec4> = HashMap::with_capacity(self.nodes.len());
        let incoming_map = self.build_incoming_map();
        let ndv = n_dot_v.clamp(0.0, 1.0);

        for node_id in order {
            let Some(node) = self.node(node_id) else {
                continue;
            };
            let get_input = |port: &str| -> Option<Vec4> {
                incoming_map
                    .get(&(node_id, port))
                    .and_then(|&src| values.get(&src).copied())
            };

            let evaluated = match &node.kind {
                MaterialNodeKind::ConstantFloat { value } => Vec4::splat(*value),
                MaterialNodeKind::ConstantColor { value } => *value,
                MaterialNodeKind::TextureSample { binding } => {
                    if !binding.enabled || binding.asset_path.is_empty() {
                        Vec4::ONE
                    } else {
                        let st = uv * binding.uv_scale + binding.uv_offset;
                        let checker = ((st.x.floor() + st.y.floor()).rem_euclid(2.0)) * 0.25 + 0.75;
                        match binding.mask {
                            ChannelMask::R => Vec4::splat(checker),
                            ChannelMask::G => Vec4::splat((st.y.fract()).clamp(0.0, 1.0)),
                            ChannelMask::B => Vec4::splat((st.x.fract()).clamp(0.0, 1.0)),
                            ChannelMask::A => Vec4::ONE,
                            ChannelMask::Rgb => Vec4::new(checker, checker, checker, 1.0),
                        }
                    }
                }
                MaterialNodeKind::Multiply { factor } => {
                    let a = get_input(ports::A).unwrap_or(Vec4::ONE);
                    let b = get_input(ports::B).unwrap_or(Vec4::splat(*factor));
                    a * b
                }
                MaterialNodeKind::Add => {
                    let a = get_input(ports::A).unwrap_or(Vec4::ZERO);
                    let b = get_input(ports::B).unwrap_or(Vec4::ZERO);
                    a + b
                }
                MaterialNodeKind::Lerp { t } => {
                    let a = get_input(ports::A).unwrap_or(Vec4::ZERO);
                    let b = get_input(ports::B).unwrap_or(Vec4::ONE);
                    let factor = get_input(ports::T)
                        .map_or(*t, |v| v.x)
                        .clamp(0.0, 1.0);
                    a.lerp(b, factor)
                }
                MaterialNodeKind::Clamp { min, max } => {
                    let lo = min.min(*max);
                    let hi = min.max(*max);
                    get_input(ports::IN)
                        .unwrap_or(Vec4::ZERO)
                        .clamp(Vec4::splat(lo), Vec4::splat(hi))
                }
                MaterialNodeKind::Saturate => get_input(ports::IN)
                    .unwrap_or(Vec4::ZERO)
                    .clamp(Vec4::ZERO, Vec4::ONE),
                MaterialNodeKind::Fresnel { power, bias } => {
                    let f = bias + (1.0 - bias) * (1.0 - ndv).powf(power.max(0.01));
                    Vec4::splat(f.clamp(0.0, 1.0))
                }
                MaterialNodeKind::PbrOutput => {
                    if let Some(v) = get_input(ports::BASE_COLOR) {
                        effective.base_color = v.clamp(Vec4::ZERO, Vec4::ONE);
                    }
                    if let Some(v) = get_input(ports::METALLIC) {
                        effective.metallic = v.x.clamp(0.0, 1.0);
                    }
                    if let Some(v) = get_input(ports::ROUGHNESS) {
                        effective.roughness = v.x.clamp(0.04, 1.0);
                    }
                    if let Some(v) = get_input(ports::AO) {
                        effective.ao_strength = v.x.clamp(0.0, 1.0);
                    }
                    if let Some(v) = get_input(ports::EMISSIVE) {
                        effective.emissive_color = v.truncate().max(Vec3::ZERO);
                        if effective.emissive_intensity == 0.0 {
                            effective.emissive_intensity = 1.0;
                        }
                    }
                    if let Some(v) = get_input(ports::ALPHA) {
                        effective.base_color.w = v.x.clamp(0.0, 1.0);
                    }
                    if let Some(v) = get_input(ports::CLEARCOAT) {
                        effective.clearcoat = v.x.clamp(0.0, 1.0);
                    }
                    if let Some(v) = get_input(ports::CLEARCOAT_ROUGHNESS) {
                        effective.clearcoat_roughness = v.x.clamp(0.04, 1.0);
                    }
                    Vec4::ZERO
                }
            };

            values.insert(node_id, evaluated);
        }

        effective
    }

    /// Evaluates a single live preview sample under the supplied [`PreviewEnvironment`].
    #[must_use]
    pub fn evaluate_preview(&self, env: &PreviewEnvironment) -> PbrPreviewSample {
        let n = normalize_or(env.normal, Vec3::Z);
        let l = normalize_or(env.light_dir, Vec3::Y);
        let v = normalize_or(env.view_dir, Vec3::Z);
        let h = normalize_or(l + v, n);

        let n_dot_l = n.dot(l).clamp(0.0, 1.0);
        let n_dot_v = n.dot(v).clamp(0.0, 1.0);
        let n_dot_h = n.dot(h).clamp(0.0, 1.0);
        let v_dot_h = v.dot(h).clamp(0.0, 1.0);

        let mut p = self.evaluate_graph_parameters(env.uv, n_dot_v);
        p.clamp_in_place();

        let albedo = p.base_color.truncate();
        let alpha = match p.blend_mode {
            BlendMode::Opaque => 1.0,
            BlendMode::Mask { .. } | BlendMode::Transparent => p.base_color.w,
        };
        let is_cutout_discarded = matches!(
            p.blend_mode,
            BlendMode::Mask { cutoff } if alpha < cutoff
        );

        let dielectric_f0 = Vec3::splat(p.dielectric_f0());
        let f0 = dielectric_f0.lerp(albedo, p.metallic);
        let fresnel_schlick = fresnel_schlick_vec3(v_dot_h, f0);

        let d = distribution_ggx(n_dot_h, p.roughness);
        let g = geometry_smith(n_dot_v, n_dot_l, p.roughness);
        let denom = (4.0 * n_dot_v * n_dot_l).max(0.0001);
        let specular = (d * g * fresnel_schlick) / denom;

        let k_d = (Vec3::ONE - fresnel_schlick) * (1.0 - p.metallic);
        let diffuse = k_d * albedo / std::f32::consts::PI;

        let radiance = env.light_color.max(Vec3::ZERO) * env.light_intensity.max(0.0);
        let mut direct = (diffuse + specular) * radiance * n_dot_l;

        if p.clearcoat > 0.0 {
            let cc_d = distribution_ggx(n_dot_h, p.clearcoat_roughness);
            let cc_g = geometry_smith(n_dot_v, n_dot_l, p.clearcoat_roughness);
            let cc_f = fresnel_schlick_vec3(v_dot_h, Vec3::splat(0.04));
            let cc_spec = (cc_d * cc_g * cc_f) / denom;
            direct += cc_spec * radiance * n_dot_l * p.clearcoat;
        }

        let ambient = env.ambient_color.max(Vec3::ZERO) * albedo * p.ao_strength;
        let emissive = p.emissive_color * p.emissive_intensity;
        let final_linear_rgb = (ambient + direct + emissive).max(Vec3::ZERO);
        let srgb_preview_rgb = linear_to_srgb(final_linear_rgb);

        PbrPreviewSample {
            base_color: p.base_color,
            metallic: p.metallic,
            roughness: p.roughness,
            emissive,
            ao: p.ao_strength,
            alpha,
            clearcoat: p.clearcoat,
            clearcoat_roughness: p.clearcoat_roughness,
            f0,
            n_dot_l,
            n_dot_v,
            fresnel_schlick,
            final_linear_rgb,
            srgb_preview_rgb,
            is_cutout_discarded,
        }
    }

    /// Generates a self-contained WGSL snippet representing the material and its graph.
    #[must_use]
    pub fn generate_wgsl(&self, options: &WgslGenOptions) -> String {
        let mut out = String::new();
        let struct_name = sanitize_ident(&options.struct_name, "MaterialParams");
        let fn_name = sanitize_ident(&options.fn_name, "eval_material");

        if options.include_comments {
            let _ = writeln!(out, "// Generated by Cairn Material Editor: {}", self.name);
        }

        if options.include_uniform_struct {
            let _ = writeln!(out, "struct {struct_name} {{");
            let _ = writeln!(out, "    base_color: vec4<f32>,");
            let _ = writeln!(out, "    metallic: f32,");
            let _ = writeln!(out, "    roughness: f32,");
            let _ = writeln!(out, "    ao: f32,");
            let _ = writeln!(out, "    ior: f32,");
            let _ = writeln!(out, "    emissive: vec3<f32>,");
            let _ = writeln!(out, "    clearcoat: f32,");
            let _ = writeln!(out, "    clearcoat_roughness: f32,");
            let _ = writeln!(out, "}};\n");
        }

        let _ = writeln!(
            out,
            "fn {fn_name}(uv: vec2<f32>, n_dot_v: f32) -> {struct_name} {{"
        );

        let p = &self.params;
        let _ = writeln!(out, "    var mat: {struct_name};");
        let _ = writeln!(out, "    mat.base_color = {};", fmt_vec4(p.base_color));
        let _ = writeln!(out, "    mat.metallic = {};", fmt_f32(p.metallic));
        let _ = writeln!(out, "    mat.roughness = {};", fmt_f32(p.roughness));
        let _ = writeln!(out, "    mat.ao = {};", fmt_f32(p.ao_strength));
        let _ = writeln!(out, "    mat.ior = {};", fmt_f32(p.ior));
        let _ = writeln!(
            out,
            "    mat.emissive = {};",
            fmt_vec3(p.emissive_color * p.emissive_intensity)
        );
        let _ = writeln!(out, "    mat.clearcoat = {};", fmt_f32(p.clearcoat));
        let _ = writeln!(
            out,
            "    mat.clearcoat_roughness = {};",
            fmt_f32(p.clearcoat_roughness)
        );

        if let Some(order) = self.topological_order() {
            let incoming_map = self.build_incoming_map();
            let mut emitted: HashSet<NodeId> = HashSet::new();

            for node_id in order {
                let Some(node) = self.node(node_id) else {
                    continue;
                };
                let src_var = |port: &str| -> Option<String> {
                    incoming_map
                        .get(&(node_id, port))
                        .filter(|id| emitted.contains(id))
                        .map(|id| format!("n{id}"))
                };

                match &node.kind {
                    MaterialNodeKind::ConstantFloat { value } => {
                        let _ = writeln!(
                            out,
                            "    let n{node_id} = vec4<f32>({});",
                            fmt_f32(*value)
                        );
                        emitted.insert(node_id);
                    }
                    MaterialNodeKind::ConstantColor { value } => {
                        let _ = writeln!(out, "    let n{node_id} = {};", fmt_vec4(*value));
                        emitted.insert(node_id);
                    }
                    MaterialNodeKind::TextureSample { binding } => {
                        if options.include_comments && !binding.asset_path.is_empty() {
                            let _ = writeln!(out, "    // Texture: {}", binding.asset_path);
                        }
                        let st_expr = format!(
                            "(uv * {} + {})",
                            fmt_vec2(binding.uv_scale),
                            fmt_vec2(binding.uv_offset)
                        );
                        let _ = writeln!(
                            out,
                            "    let n{node_id}_checker = select(0.75, 1.0, ((floor({st_expr}.x) + floor({st_expr}.y)) % 2.0) == 0.0);"
                        );
                        let _ = writeln!(
                            out,
                            "    let n{node_id} = vec4<f32>(n{node_id}_checker, n{node_id}_checker, n{node_id}_checker, 1.0);"
                        );
                        emitted.insert(node_id);
                    }
                    MaterialNodeKind::Multiply { factor } => {
                        let a = src_var(ports::A)
                            .unwrap_or_else(|| "vec4<f32>(1.0)".to_string());
                        let b = src_var(ports::B)
                            .unwrap_or_else(|| format!("vec4<f32>({})", fmt_f32(*factor)));
                        let _ = writeln!(out, "    let n{node_id} = {a} * {b};");
                        emitted.insert(node_id);
                    }
                    MaterialNodeKind::Add => {
                        let a = src_var(ports::A)
                            .unwrap_or_else(|| "vec4<f32>(0.0)".to_string());
                        let b = src_var(ports::B)
                            .unwrap_or_else(|| "vec4<f32>(0.0)".to_string());
                        let _ = writeln!(out, "    let n{node_id} = {a} + {b};");
                        emitted.insert(node_id);
                    }
                    MaterialNodeKind::Lerp { t } => {
                        let a = src_var(ports::A)
                            .unwrap_or_else(|| "vec4<f32>(0.0)".to_string());
                        let b = src_var(ports::B)
                            .unwrap_or_else(|| "vec4<f32>(1.0)".to_string());
                        let factor = src_var(ports::T)
                            .map_or_else(|| fmt_f32(*t), |v| format!("clamp({v}.x, 0.0, 1.0)"));
                        let _ = writeln!(out, "    let n{node_id} = mix({a}, {b}, {factor});");
                        emitted.insert(node_id);
                    }
                    MaterialNodeKind::Clamp { min, max } => {
                        let input = src_var(ports::IN)
                            .unwrap_or_else(|| "vec4<f32>(0.0)".to_string());
                        let lo = min.min(*max);
                        let hi = min.max(*max);
                        let _ = writeln!(
                            out,
                            "    let n{node_id} = clamp({input}, vec4<f32>({}), vec4<f32>({}));",
                            fmt_f32(lo),
                            fmt_f32(hi)
                        );
                        emitted.insert(node_id);
                    }
                    MaterialNodeKind::Saturate => {
                        let input = src_var(ports::IN)
                            .unwrap_or_else(|| "vec4<f32>(0.0)".to_string());
                        let _ = writeln!(
                            out,
                            "    let n{node_id} = clamp({input}, vec4<f32>(0.0), vec4<f32>(1.0));"
                        );
                        emitted.insert(node_id);
                    }
                    MaterialNodeKind::Fresnel { power, bias } => {
                        let _ = writeln!(
                            out,
                            "    let n{node_id}_f = clamp({} + (1.0 - {}) * pow(max(1.0 - clamp(n_dot_v, 0.0, 1.0), 0.0), {}), 0.0, 1.0);",
                            fmt_f32(*bias),
                            fmt_f32(*bias),
                            fmt_f32(power.max(0.01))
                        );
                        let _ = writeln!(
                            out,
                            "    let n{node_id} = vec4<f32>(n{node_id}_f);"
                        );
                        emitted.insert(node_id);
                    }
                    MaterialNodeKind::PbrOutput => {
                        if let Some(v) = src_var(ports::BASE_COLOR) {
                            let _ = writeln!(
                                out,
                                "    mat.base_color = clamp({v}, vec4<f32>(0.0), vec4<f32>(1.0));"
                            );
                        }
                        if let Some(v) = src_var(ports::METALLIC) {
                            let _ = writeln!(out, "    mat.metallic = clamp({v}.x, 0.0, 1.0);");
                        }
                        if let Some(v) = src_var(ports::ROUGHNESS) {
                            let _ = writeln!(out, "    mat.roughness = clamp({v}.x, 0.04, 1.0);");
                        }
                        if let Some(v) = src_var(ports::AO) {
                            let _ = writeln!(out, "    mat.ao = clamp({v}.x, 0.0, 1.0);");
                        }
                        if let Some(v) = src_var(ports::EMISSIVE) {
                            let _ = writeln!(
                                out,
                                "    mat.emissive = max({v}.xyz, vec3<f32>(0.0));"
                            );
                        }
                        if let Some(v) = src_var(ports::ALPHA) {
                            let _ = writeln!(
                                out,
                                "    mat.base_color.w = clamp({v}.x, 0.0, 1.0);"
                            );
                        }
                        if let Some(v) = src_var(ports::CLEARCOAT) {
                            let _ = writeln!(out, "    mat.clearcoat = clamp({v}.x, 0.0, 1.0);");
                        }
                        if let Some(v) = src_var(ports::CLEARCOAT_ROUGHNESS) {
                            let _ = writeln!(
                                out,
                                "    mat.clearcoat_roughness = clamp({v}.x, 0.04, 1.0);"
                            );
                        }
                    }
                }
            }
        }

        if let BlendMode::Mask { cutoff } = p.blend_mode
            && options.include_comments
        {
            let _ = writeln!(
                out,
                "    // Alpha mask cutoff: {} (apply `discard` in fragment stage)",
                fmt_f32(cutoff)
            );
        }

        let _ = writeln!(out, "    return mat;");
        let _ = writeln!(out, "}}");
        out
    }

    /// Serializes this material editor model to pretty-printed JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes a material editor model from JSON and restores `next_node_id`.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let mut model: Self = serde_json::from_str(json)?;
        let max_id = model.nodes.iter().map(|n| n.id).max().unwrap_or(0);
        model.next_node_id = model.next_node_id.max(max_id.saturating_add(1));
        Ok(model)
    }

    fn build_incoming_map(&self) -> HashMap<(NodeId, &str), NodeId> {
        self.edges
            .iter()
            .map(|e| ((e.to_node, e.to_port.as_str()), e.from_node))
            .collect()
    }
}

fn sanitize_f32(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

fn sanitize_vec3(value: Vec3, fallback: Vec3) -> Vec3 {
    Vec3::new(
        sanitize_f32(value.x, fallback.x),
        sanitize_f32(value.y, fallback.y),
        sanitize_f32(value.z, fallback.z),
    )
}

fn sanitize_vec4(value: Vec4, fallback: Vec4) -> Vec4 {
    Vec4::new(
        sanitize_f32(value.x, fallback.x),
        sanitize_f32(value.y, fallback.y),
        sanitize_f32(value.z, fallback.z),
        sanitize_f32(value.w, fallback.w),
    )
}

fn normalize_or(v: Vec3, fallback: Vec3) -> Vec3 {
    let len_sq = v.length_squared();
    if len_sq > 1e-8 && len_sq.is_finite() {
        v / len_sq.sqrt()
    } else {
        fallback
    }
}

fn validate_unit_scalar(field: &str, value: f32, report: &mut ValidationReport) {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        report.push(
            field,
            ValidationSeverity::Error,
            format!("{field} must be a finite number in the range 0.0..=1.0"),
        );
    }
}

fn validate_vec4_unit(field: &str, value: Vec4, report: &mut ValidationReport) {
    if !value.is_finite()
        || !(0.0..=1.0).contains(&value.x)
        || !(0.0..=1.0).contains(&value.y)
        || !(0.0..=1.0).contains(&value.z)
        || !(0.0..=1.0).contains(&value.w)
    {
        report.push(
            field,
            ValidationSeverity::Error,
            format!("{field} components must be finite numbers in the range 0.0..=1.0"),
        );
    }
}

fn fresnel_schlick_vec3(cos_theta: f32, f0: Vec3) -> Vec3 {
    let t = (1.0 - cos_theta.clamp(0.0, 1.0)).powi(5);
    f0 + (Vec3::ONE - f0) * t
}

fn distribution_ggx(n_dot_h: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let denom = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    a2 / (std::f32::consts::PI * denom * denom).max(0.0001)
}

fn geometry_schlick_ggx(n_dot_v: f32, roughness: f32) -> f32 {
    let r = roughness + 1.0;
    let k = (r * r) / 8.0;
    n_dot_v / (n_dot_v * (1.0 - k) + k).max(0.0001)
}

fn geometry_smith(n_dot_v: f32, n_dot_l: f32, roughness: f32) -> f32 {
    geometry_schlick_ggx(n_dot_v, roughness) * geometry_schlick_ggx(n_dot_l, roughness)
}

fn linear_to_srgb(linear: Vec3) -> Vec3 {
    let encode = |c: f32| -> f32 {
        let clamped = c.clamp(0.0, 1.0);
        if clamped <= 0.003_130_8 {
            clamped * 12.92
        } else {
            1.055 * clamped.powf(1.0 / 2.4) - 0.055
        }
    };
    Vec3::new(encode(linear.x), encode(linear.y), encode(linear.z))
}

fn fmt_f32(v: f32) -> String {
    let v = sanitize_f32(v, 0.0);
    let mut s = format!("{v:.4}");
    while s.ends_with('0') && !s.ends_with(".0") {
        s.pop();
    }
    if !s.contains('.') {
        s.push_str(".0");
    }
    s
}

fn fmt_vec2(v: Vec2) -> String {
    format!("vec2<f32>({}, {})", fmt_f32(v.x), fmt_f32(v.y))
}

fn fmt_vec3(v: Vec3) -> String {
    format!(
        "vec3<f32>({}, {}, {})",
        fmt_f32(v.x),
        fmt_f32(v.y),
        fmt_f32(v.z)
    )
}

fn fmt_vec4(v: Vec4) -> String {
    format!(
        "vec4<f32>({}, {}, {}, {})",
        fmt_f32(v.x),
        fmt_f32(v.y),
        fmt_f32(v.z),
        fmt_f32(v.w)
    )
}

fn sanitize_ident(raw: &str, fallback: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    for (idx, ch) in raw.chars().enumerate() {
        let valid = ch.is_ascii_alphanumeric() || ch == '_';
        if valid && !(idx == 0 && ch.is_ascii_digit()) {
            cleaned.push(ch);
        }
    }
    if cleaned.is_empty() {
        fallback.to_string()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_presets_are_valid_and_distinct() {
        let presets = MaterialPreset::all();
        assert_eq!(presets.len(), 8);

        for &preset in presets {
            let model = MaterialEditorModel::from_preset(preset);
            let report = model.validate();
            assert!(
                report.is_valid(),
                "preset {:?} failed validation: {:?}",
                preset,
                report.issues
            );
            assert!(!report.has_warnings());
            assert_eq!(model.name, preset.display_name());
        }

        let gold = MaterialPreset::PolishedGold.to_parameters();
        let rubber = MaterialPreset::MatteRubber.to_parameters();
        assert!(gold.metallic > 0.9);
        assert!(rubber.metallic < 0.1);
        assert!(gold.roughness < rubber.roughness);
    }

    #[test]
    fn validation_catches_errors_and_warnings() {
        let mut model = MaterialEditorModel::new("Bad Material");
        model.params.base_color = Vec4::new(1.5, 0.0, 0.0, 1.0);
        model.params.metallic = -0.2;
        model.params.roughness = 0.01;
        model.params.ior = 0.5;
        model.params.emissive_intensity = -1.0;

        let report = model.validate();
        assert!(!report.is_valid());
        assert!(report.has_warnings());
        assert!(report.errors().count() >= 4);
        assert!(report.warnings().any(|i| i.field == "roughness"));

        model.clamp_parameters();
        let clamped_report = model.validate();
        assert!(clamped_report.is_valid());
        assert!(!clamped_report.has_warnings());
        assert!(model.dirty);
    }

    #[test]
    fn graph_connect_rejects_cycles_and_self_loops() {
        let mut model = MaterialEditorModel::new("Graph Test");
        let a = model.add_node("A", Vec2::ZERO, MaterialNodeKind::Add);
        let b = model.add_node("B", Vec2::new(100.0, 0.0), MaterialNodeKind::Saturate);

        assert!(model.connect(a, ports::OUT, a, ports::A).is_err());
        assert!(model.connect(a, ports::OUT, b, ports::IN).is_ok());
        assert!(model.connect(b, ports::OUT, a, ports::A).is_err());
        assert!(!model.has_cycle());
        assert!(model.validate().is_valid());

        let removed = model.remove_node(model.output_node_id().unwrap());
        assert!(!removed);
        assert!(model.remove_node(b));
        assert!(model.edges.is_empty());
    }

    #[test]
    fn evaluate_graph_parameters_overrides_connected_ports() {
        let mut model = MaterialEditorModel::new("Connected");
        let out_id = model.output_node_id().unwrap();
        let tint = model.add_node(
            "Tint",
            Vec2::ZERO,
            MaterialNodeKind::ConstantColor {
                value: Vec4::new(0.2, 0.6, 0.8, 1.0),
            },
        );
        let mul = model.add_node(
            "Darken",
            Vec2::new(150.0, 0.0),
            MaterialNodeKind::Multiply { factor: 0.5 },
        );
        let fresnel = model.add_node(
            "Rim",
            Vec2::new(150.0, 120.0),
            MaterialNodeKind::Fresnel {
                power: 2.0,
                bias: 0.1,
            },
        );

        model.connect(tint, ports::OUT, mul, ports::A).unwrap();
        model
            .connect(mul, ports::OUT, out_id, ports::BASE_COLOR)
            .unwrap();
        model
            .connect(fresnel, ports::OUT, out_id, ports::ROUGHNESS)
            .unwrap();

        let evaluated = model.evaluate_graph_parameters(Vec2::ZERO, 0.0);
        assert!((evaluated.base_color.x - 0.1).abs() < 1e-5);
        assert!((evaluated.base_color.y - 0.3).abs() < 1e-5);
        assert!((evaluated.base_color.z - 0.4).abs() < 1e-5);
        assert!((evaluated.roughness - 1.0).abs() < 1e-5);
    }

    #[test]
    fn preview_evaluation_handles_cutout_and_emissive() {
        let mut model = MaterialEditorModel::from_preset(MaterialPreset::EmissiveNeon);
        let env = PreviewEnvironment::default();
        let sample = model.evaluate_preview(&env);

        assert!(!sample.is_cutout_discarded);
        assert!(sample.emissive.length() > 1.0);
        assert!(sample.final_linear_rgb.is_finite());
        assert!(sample.srgb_preview_rgb.x >= 0.0 && sample.srgb_preview_rgb.x <= 1.0);

        model.params.base_color.w = 0.2;
        model.params.blend_mode = BlendMode::Mask { cutoff: 0.5 };
        let masked = model.evaluate_preview(&env);
        assert!(masked.is_cutout_discarded);
    }

    #[test]
    fn wgsl_generation_emits_struct_and_graph_expressions() {
        let mut model = MaterialEditorModel::from_preset(MaterialPreset::ClearcoatCarPaint);
        let out_id = model.output_node_id().unwrap();
        let c = model.add_node(
            "Paint",
            Vec2::ZERO,
            MaterialNodeKind::ConstantColor {
                value: Vec4::new(0.8, 0.1, 0.1, 1.0),
            },
        );
        let sat = model.add_node("Clamp", Vec2::new(140.0, 0.0), MaterialNodeKind::Saturate);
        model.connect(c, ports::OUT, sat, ports::IN).unwrap();
        model
            .connect(sat, ports::OUT, out_id, ports::BASE_COLOR)
            .unwrap();

        let wgsl = model.generate_wgsl(&WgslGenOptions {
            struct_name: "CarPaintUniform".to_string(),
            fn_name: "eval_car_paint".to_string(),
            include_comments: true,
            include_uniform_struct: true,
        });

        assert!(wgsl.contains("struct CarPaintUniform"));
        assert!(wgsl.contains("fn eval_car_paint(uv: vec2<f32>, n_dot_v: f32) -> CarPaintUniform"));
        assert!(wgsl.contains("let n2 = vec4<f32>(0.8, 0.1, 0.1, 1.0);"));
        assert!(wgsl.contains("let n3 = clamp(n2, vec4<f32>(0.0), vec4<f32>(1.0));"));
        assert!(wgsl.contains("mat.base_color = clamp(n3, vec4<f32>(0.0), vec4<f32>(1.0));"));
        assert!(wgsl.contains("return mat;"));
    }

    #[test]
    fn json_roundtrip_preserves_state_and_next_id() {
        let mut model = MaterialEditorModel::from_preset(MaterialPreset::BrushedMetal);
        let a = model.add_node(
            "Rough",
            Vec2::new(10.0, 20.0),
            MaterialNodeKind::ConstantFloat { value: 0.42 },
        );
        let out_id = model.output_node_id().unwrap();
        model.connect(a, ports::OUT, out_id, ports::ROUGHNESS).unwrap();
        model.mark_clean();

        let json = model.to_json().unwrap();
        let mut restored = MaterialEditorModel::from_json(&json).unwrap();
        assert_eq!(restored, model);

        let new_id = restored.add_node("New", Vec2::ZERO, MaterialNodeKind::Add);
        assert!(new_id > a);
        assert!(new_id > out_id);
    }

    #[test]
    fn preview_is_nan_free_with_degenerate_vectors() {
        let model = MaterialEditorModel::from_preset(MaterialPreset::FrostedGlass);
        let env = PreviewEnvironment {
            light_dir: Vec3::ZERO,
            view_dir: Vec3::ZERO,
            normal: Vec3::ZERO,
            ..PreviewEnvironment::default()
        };
        let sample = model.evaluate_preview(&env);
        assert!(sample.final_linear_rgb.is_finite());
        assert!(sample.srgb_preview_rgb.is_finite());
        assert!(sample.fresnel_schlick.is_finite());
    }
}
