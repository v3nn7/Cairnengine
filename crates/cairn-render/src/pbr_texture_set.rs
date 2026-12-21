//! PBR texture set descriptor, validation, 1x1 fallback pixel generation,
//! and mip-chain memory budget estimation.
//!
//! This module is intentionally backend-agnostic (no GPU device required) so
//! asset pipelines, editors, and runtime loaders can validate PBR material
//! texture sets, synthesize neutral fallback pixels for missing maps, and
//! estimate mip memory footprints before uploading textures.

use std::fmt;

use glam::{Vec3, Vec4};
use serde::{Deserialize, Serialize};

/// The five standard physically-based rendering texture slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PbrTextureSlot {
    /// Base color / albedo map (sRGB).
    Albedo,
    /// Tangent-space normal map (linear RGB).
    Normal,
    /// glTF-packed metallic-roughness map (linear; G = roughness, B = metallic).
    MetallicRoughness,
    /// Ambient occlusion map (linear).
    Ao,
    /// Self-emission color map (sRGB).
    Emissive,
}

impl PbrTextureSlot {
    /// All standard PBR texture slots in canonical order.
    pub const ALL: [Self; 5] = [
        Self::Albedo,
        Self::Normal,
        Self::MetallicRoughness,
        Self::Ao,
        Self::Emissive,
    ];

    /// Returns the expected color space for this slot.
    #[must_use]
    pub const fn expected_color_space(self) -> ColorSpace {
        match self {
            Self::Albedo | Self::Emissive => ColorSpace::Srgb,
            Self::Normal | Self::MetallicRoughness | Self::Ao => ColorSpace::Linear,
        }
    }

    /// Returns `true` if this slot expects sRGB-encoded texture data.
    #[must_use]
    pub const fn is_srgb(self) -> bool {
        matches!(self.expected_color_space(), ColorSpace::Srgb)
    }

    /// Returns the typical default channel count for this slot.
    #[must_use]
    pub const fn default_channels(self) -> u8 {
        match self {
            Self::Albedo | Self::Normal | Self::MetallicRoughness | Self::Emissive => 4,
            Self::Ao => 1,
        }
    }

    /// Returns a human-readable lowercase label for diagnostics and logs.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Albedo => "albedo",
            Self::Normal => "normal",
            Self::MetallicRoughness => "metallic_roughness",
            Self::Ao => "ao",
            Self::Emissive => "emissive",
        }
    }
}

impl fmt::Display for PbrTextureSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Texture encoding color space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorSpace {
    /// Non-linear sRGB transfer function (color data).
    Srgb,
    /// Linear data (normals, roughness, metallic, ambient occlusion).
    Linear,
}

impl fmt::Display for ColorSpace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Srgb => f.write_str("srgb"),
            Self::Linear => f.write_str("linear"),
        }
    }
}

/// Metadata describing a single texture image bound to a PBR slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextureDescriptor {
    /// Logical asset path or URI (e.g. `"textures/brick_albedo.png"`).
    pub uri: String,
    /// Width of mip level 0 in texels.
    pub width: u32,
    /// Height of mip level 0 in texels.
    pub height: u32,
    /// Encoding color space of the source texels.
    pub color_space: ColorSpace,
    /// Number of color channels per texel (`1..=4`).
    pub channels: u8,
    /// Total number of mip levels present (including mip level 0).
    pub mip_levels: u32,
}

impl TextureDescriptor {
    /// Creates a new texture descriptor with the full recommended mip chain.
    #[must_use]
    pub fn new(
        uri: impl Into<String>,
        width: u32,
        height: u32,
        color_space: ColorSpace,
        channels: u8,
    ) -> Self {
        Self {
            uri: uri.into(),
            width,
            height,
            color_space,
            channels,
            mip_levels: recommended_mip_levels(width, height),
        }
    }

    /// Overrides the mip level count on this descriptor.
    #[must_use]
    pub const fn with_mip_levels(mut self, mip_levels: u32) -> Self {
        self.mip_levels = mip_levels;
        self
    }

    /// Returns `true` if both dimensions are non-zero powers of two.
    #[must_use]
    pub const fn is_power_of_two(&self) -> bool {
        self.width.is_power_of_two() && self.height.is_power_of_two()
    }

    /// Returns the aspect ratio (`width / height`), or `0.0` if height is zero.
    #[must_use]
    pub fn aspect_ratio(&self) -> f32 {
        if self.height == 0 {
            0.0
        } else {
            self.width as f32 / self.height as f32
        }
    }

    /// Estimates the uncompressed byte size of this texture's mip chain.
    #[must_use]
    pub fn estimated_bytes(&self) -> u64 {
        estimate_mip_chain_bytes(
            self.width,
            self.height,
            u32::from(self.channels),
            self.mip_levels,
        )
    }

    /// Estimates the uncompressed byte size when skipping the top `mip_bias`
    /// mip levels (always keeping at least the 1x1 tail level if valid).
    #[must_use]
    pub fn estimated_bytes_with_bias(&self, mip_bias: u32) -> u64 {
        if self.width == 0 || self.height == 0 || self.channels == 0 || self.mip_levels == 0 {
            return 0;
        }
        let max_skip = self.mip_levels.saturating_sub(1);
        let skip = mip_bias.min(max_skip);
        let w = (self.width >> skip.min(31)).max(1);
        let h = (self.height >> skip.min(31)).max(1);
        let levels = self.mip_levels.saturating_sub(skip);
        estimate_mip_chain_bytes(w, h, u32::from(self.channels), levels)
    }
}

/// Complete descriptor for a PBR material's texture set and scalar fallbacks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PbrTextureSet {
    /// Logical material or texture set name.
    pub name: String,
    /// Optional base color / albedo map (sRGB).
    pub albedo: Option<TextureDescriptor>,
    /// Optional tangent-space normal map (linear RGB).
    pub normal: Option<TextureDescriptor>,
    /// Optional glTF-style metallic-roughness map (linear; G=roughness, B=metallic).
    pub metallic_roughness: Option<TextureDescriptor>,
    /// Optional ambient occlusion map (linear).
    pub ao: Option<TextureDescriptor>,
    /// Optional emissive color map (sRGB).
    pub emissive: Option<TextureDescriptor>,
    /// Linear base color factor multiplied with the albedo texture (or used for fallback).
    pub base_color_factor: [f32; 4],
    /// Scalar metallic factor in `[0.0, 1.0]`.
    pub metallic_factor: f32,
    /// Scalar roughness factor in `[0.0, 1.0]`.
    pub roughness_factor: f32,
    /// Linear emissive color factor (`>= 0.0` per channel).
    pub emissive_factor: [f32; 3],
    /// Ambient occlusion blend strength in `[0.0, 1.0]`.
    pub ao_strength: f32,
}

impl PbrTextureSet {
    /// Creates an empty PBR texture set with neutral default scalar factors.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            albedo: None,
            normal: None,
            metallic_roughness: None,
            ao: None,
            emissive: None,
            base_color_factor: [1.0, 1.0, 1.0, 1.0],
            metallic_factor: 0.0,
            roughness_factor: 1.0,
            emissive_factor: [0.0, 0.0, 0.0],
            ao_strength: 1.0,
        }
    }

    /// Returns a reference to the descriptor bound to `slot`, if any.
    #[must_use]
    pub const fn get(&self, slot: PbrTextureSlot) -> Option<&TextureDescriptor> {
        match slot {
            PbrTextureSlot::Albedo => self.albedo.as_ref(),
            PbrTextureSlot::Normal => self.normal.as_ref(),
            PbrTextureSlot::MetallicRoughness => self.metallic_roughness.as_ref(),
            PbrTextureSlot::Ao => self.ao.as_ref(),
            PbrTextureSlot::Emissive => self.emissive.as_ref(),
        }
    }

    /// Replaces the descriptor bound to `slot` and returns the previous value.
    pub fn set(
        &mut self,
        slot: PbrTextureSlot,
        descriptor: Option<TextureDescriptor>,
    ) -> Option<TextureDescriptor> {
        match slot {
            PbrTextureSlot::Albedo => std::mem::replace(&mut self.albedo, descriptor),
            PbrTextureSlot::Normal => std::mem::replace(&mut self.normal, descriptor),
            PbrTextureSlot::MetallicRoughness => {
                std::mem::replace(&mut self.metallic_roughness, descriptor)
            }
            PbrTextureSlot::Ao => std::mem::replace(&mut self.ao, descriptor),
            PbrTextureSlot::Emissive => std::mem::replace(&mut self.emissive, descriptor),
        }
    }

    /// Returns `base_color_factor` as a [`Vec4`].
    #[must_use]
    pub fn base_color_vec4(&self) -> Vec4 {
        Vec4::from_array(self.base_color_factor)
    }

    /// Sets `base_color_factor` from a [`Vec4`].
    pub fn set_base_color(&mut self, color: Vec4) {
        self.base_color_factor = color.to_array();
    }

    /// Returns `emissive_factor` as a [`Vec3`].
    #[must_use]
    pub fn emissive_vec3(&self) -> Vec3 {
        Vec3::from_array(self.emissive_factor)
    }

    /// Sets `emissive_factor` from a [`Vec3`].
    pub fn set_emissive(&mut self, emissive: Vec3) {
        self.emissive_factor = emissive.to_array();
    }

    /// Returns all slots that currently have a texture descriptor assigned.
    #[must_use]
    pub fn present_slots(&self) -> Vec<PbrTextureSlot> {
        PbrTextureSlot::ALL
            .into_iter()
            .filter(|&slot| self.get(slot).is_some())
            .collect()
    }

    /// Returns all slots that currently lack a texture descriptor.
    #[must_use]
    pub fn missing_slots(&self) -> Vec<PbrTextureSlot> {
        PbrTextureSlot::ALL
            .into_iter()
            .filter(|&slot| self.get(slot).is_none())
            .collect()
    }

    /// Returns the total uncompressed byte estimate across all present textures.
    #[must_use]
    pub fn total_estimated_bytes(&self) -> u64 {
        PbrTextureSlot::ALL
            .into_iter()
            .filter_map(|slot| self.get(slot))
            .map(TextureDescriptor::estimated_bytes)
            .fold(0u64, u64::saturating_add)
    }

    /// Returns the sum of mip levels across all present textures.
    #[must_use]
    pub fn total_mip_count(&self) -> u32 {
        PbrTextureSlot::ALL
            .into_iter()
            .filter_map(|slot| self.get(slot))
            .map(|d| d.mip_levels)
            .fold(0u32, u32::saturating_add)
    }

    /// Generates a 1x1 RGBA8 fallback pixel for the specified slot.
    #[must_use]
    pub fn fallback_pixel(&self, slot: PbrTextureSlot) -> [u8; 4] {
        match slot {
            PbrTextureSlot::Albedo => fallback_albedo_rgba(self.base_color_factor),
            PbrTextureSlot::Normal => fallback_normal_rgba(),
            PbrTextureSlot::MetallicRoughness => {
                fallback_metallic_roughness_rgba(self.metallic_factor, self.roughness_factor)
            }
            PbrTextureSlot::Ao => fallback_ao_rgba(),
            PbrTextureSlot::Emissive => fallback_emissive_rgba(self.emissive_factor),
        }
    }

    /// Generates 1x1 RGBA8 fallback texture payloads for all five PBR slots.
    #[must_use]
    pub fn all_fallback_textures(&self) -> [FallbackTexture1x1; 5] {
        PbrTextureSlot::ALL.map(|slot| FallbackTexture1x1 {
            slot,
            color_space: slot.expected_color_space(),
            rgba: self.fallback_pixel(slot),
        })
    }

    /// Validates this texture set descriptor and returns a full report of
    /// errors and warnings.
    #[must_use]
    pub fn validate(&self) -> ValidationReport {
        let mut issues = Vec::new();

        if self.name.trim().is_empty() {
            issues.push(ValidationIssue::error(
                None,
                "texture set name must not be empty",
            ));
        }

        validate_unit_slice(&self.base_color_factor, "base_color_factor", &mut issues);
        validate_unit_scalar(self.metallic_factor, "metallic_factor", &mut issues);
        validate_unit_scalar(self.roughness_factor, "roughness_factor", &mut issues);
        validate_unit_scalar(self.ao_strength, "ao_strength", &mut issues);
        validate_non_negative_slice(&self.emissive_factor, "emissive_factor", &mut issues);

        let mut reference_dims: Option<(PbrTextureSlot, u32, u32)> = None;

        for slot in PbrTextureSlot::ALL {
            let Some(desc) = self.get(slot) else {
                continue;
            };

            if desc.uri.trim().is_empty() {
                issues.push(ValidationIssue::error(
                    Some(slot),
                    "texture URI must not be empty",
                ));
            }

            if desc.width == 0 || desc.height == 0 {
                issues.push(ValidationIssue::error(
                    Some(slot),
                    format!(
                        "texture dimensions must be non-zero, got {}x{}",
                        desc.width, desc.height
                    ),
                ));
            }

            if !(1..=4).contains(&desc.channels) {
                issues.push(ValidationIssue::error(
                    Some(slot),
                    format!("channel count must be in 1..=4, got {}", desc.channels),
                ));
            }

            let expected = slot.expected_color_space();
            if desc.color_space != expected {
                issues.push(ValidationIssue::error(
                    Some(slot),
                    format!(
                        "color space mismatch: expected {expected}, got {}",
                        desc.color_space
                    ),
                ));
            }

            if desc.width > 0 && desc.height > 0 {
                let max_mips = recommended_mip_levels(desc.width, desc.height);
                if desc.mip_levels == 0 {
                    issues.push(ValidationIssue::error(
                        Some(slot),
                        "mip_levels must be at least 1",
                    ));
                } else if desc.mip_levels > max_mips {
                    issues.push(ValidationIssue::error(
                        Some(slot),
                        format!(
                            "mip_levels ({}) exceeds maximum ({max_mips}) for {}x{}",
                            desc.mip_levels, desc.width, desc.height
                        ),
                    ));
                }

                if !desc.is_power_of_two() {
                    issues.push(ValidationIssue::warning(
                        Some(slot),
                        format!(
                            "non-power-of-two dimensions {}x{} may degrade mip filtering",
                            desc.width, desc.height
                        ),
                    ));
                }

                match reference_dims {
                    None => reference_dims = Some((slot, desc.width, desc.height)),
                    Some((ref_slot, ref_w, ref_h))
                        if (desc.width, desc.height) != (ref_w, ref_h) =>
                    {
                        issues.push(ValidationIssue::warning(
                            Some(slot),
                            format!(
                                "dimensions {}x{} differ from {ref_slot} ({ref_w}x{ref_h})",
                                desc.width, desc.height
                            ),
                        ));
                    }
                    Some(_) => {}
                }
            }

            match slot {
                PbrTextureSlot::Normal if desc.channels < 2 => {
                    issues.push(ValidationIssue::error(
                        Some(slot),
                        format!(
                            "normal map requires at least 2 channels (XY), got {}",
                            desc.channels
                        ),
                    ));
                }
                PbrTextureSlot::Normal if desc.channels == 2 => {
                    issues.push(ValidationIssue::warning(
                        Some(slot),
                        "2-channel normal map requires Z reconstruction in shader",
                    ));
                }
                PbrTextureSlot::MetallicRoughness if desc.channels < 3 => {
                    issues.push(ValidationIssue::error(
                        Some(slot),
                        format!(
                            "metallic_roughness map requires at least 3 channels (G=roughness, B=metallic), got {}",
                            desc.channels
                        ),
                    ));
                }
                _ => {}
            }
        }

        ValidationReport { issues }
    }

    /// Serializes this texture set to pretty-printed JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes a texture set from a JSON string.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

impl Default for PbrTextureSet {
    fn default() -> Self {
        Self::new("default")
    }
}

/// Severity level for a [`ValidationIssue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValidationSeverity {
    /// Non-fatal issue that may hurt quality or performance.
    Warning,
    /// Invalid configuration that must be fixed before GPU upload.
    Error,
}

impl fmt::Display for ValidationSeverity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Warning => f.write_str("warning"),
            Self::Error => f.write_str("error"),
        }
    }
}

/// A single warning or error produced by [`PbrTextureSet::validate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationIssue {
    /// Severity of the issue.
    pub severity: ValidationSeverity,
    /// Associated PBR texture slot, or `None` for set-level issues.
    pub slot: Option<PbrTextureSlot>,
    /// Human-readable description of the issue.
    pub message: String,
}

impl ValidationIssue {
    /// Creates an error issue.
    #[must_use]
    pub fn error(slot: Option<PbrTextureSlot>, message: impl Into<String>) -> Self {
        Self {
            severity: ValidationSeverity::Error,
            slot,
            message: message.into(),
        }
    }

    /// Creates a warning issue.
    #[must_use]
    pub fn warning(slot: Option<PbrTextureSlot>, message: impl Into<String>) -> Self {
        Self {
            severity: ValidationSeverity::Warning,
            slot,
            message: message.into(),
        }
    }
}

impl fmt::Display for ValidationIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.slot {
            Some(slot) => write!(f, "[{}] ({slot}) {}", self.severity, self.message),
            None => write!(f, "[{}] {}", self.severity, self.message),
        }
    }
}

/// Result of validating a [`PbrTextureSet`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationReport {
    /// All collected warnings and errors.
    pub issues: Vec<ValidationIssue>,
}

impl ValidationReport {
    /// Returns `true` if no errors were reported (warnings are permitted).
    #[must_use]
    pub fn is_valid(&self) -> bool {
        !self
            .issues
            .iter()
            .any(|issue| issue.severity == ValidationSeverity::Error)
    }

    /// Returns an iterator over all error-severity issues.
    pub fn errors(&self) -> impl Iterator<Item = &ValidationIssue> {
        self.issues
            .iter()
            .filter(|issue| issue.severity == ValidationSeverity::Error)
    }

    /// Returns an iterator over all warning-severity issues.
    pub fn warnings(&self) -> impl Iterator<Item = &ValidationIssue> {
        self.issues
            .iter()
            .filter(|issue| issue.severity == ValidationSeverity::Warning)
    }
}

/// Synthesized 1x1 RGBA8 fallback texture payload for a missing PBR slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FallbackTexture1x1 {
    /// Target PBR slot.
    pub slot: PbrTextureSlot,
    /// Color space interpretation of `rgba`.
    pub color_space: ColorSpace,
    /// Single RGBA8 pixel value.
    pub rgba: [u8; 4],
}

/// Generates an sRGB-encoded 1x1 RGBA8 fallback pixel for an albedo map.
#[must_use]
pub fn fallback_albedo_rgba(base_color_factor: [f32; 4]) -> [u8; 4] {
    [
        linear_to_srgb_u8(base_color_factor[0]),
        linear_to_srgb_u8(base_color_factor[1]),
        linear_to_srgb_u8(base_color_factor[2]),
        unit_to_u8(base_color_factor[3]),
    ]
}

/// Generates a neutral flat tangent-space normal 1x1 RGBA8 pixel `(0, 0, 1)`.
#[must_use]
pub const fn fallback_normal_rgba() -> [u8; 4] {
    [128, 128, 255, 255]
}

/// Generates a glTF-packed linear metallic-roughness 1x1 RGBA8 pixel.
///
/// Channel layout: `R = 255` (unused), `G = roughness`, `B = metallic`, `A = 255`.
#[must_use]
pub fn fallback_metallic_roughness_rgba(metallic: f32, roughness: f32) -> [u8; 4] {
    [255, unit_to_u8(roughness), unit_to_u8(metallic), 255]
}

/// Generates an unoccluded linear ambient occlusion 1x1 RGBA8 pixel.
///
/// Shaders apply `ao_strength` as `mix(1.0, sampled_ao, ao_strength)`, so the
/// neutral fallback texture is always fully unoccluded (`1.0`).
#[must_use]
pub const fn fallback_ao_rgba() -> [u8; 4] {
    [255, 255, 255, 255]
}

/// Generates an sRGB-encoded 1x1 RGBA8 fallback pixel for an emissive map.
#[must_use]
pub fn fallback_emissive_rgba(emissive_factor: [f32; 3]) -> [u8; 4] {
    [
        linear_to_srgb_u8(emissive_factor[0]),
        linear_to_srgb_u8(emissive_factor[1]),
        linear_to_srgb_u8(emissive_factor[2]),
        255,
    ]
}

/// Computes the full mip-chain level count for a 2D texture of size `width x height`.
///
/// Returns `0` if either dimension is zero.
#[must_use]
pub const fn recommended_mip_levels(width: u32, height: u32) -> u32 {
    if width == 0 || height == 0 {
        return 0;
    }
    let max_dim = if width >= height { width } else { height };
    32 - max_dim.leading_zeros()
}

/// Estimates total uncompressed bytes for a 2D mip chain using saturating arithmetic.
///
/// Returns `0` if any parameter is zero.
#[must_use]
pub fn estimate_mip_chain_bytes(
    width: u32,
    height: u32,
    bytes_per_pixel: u32,
    mip_levels: u32,
) -> u64 {
    if width == 0 || height == 0 || bytes_per_pixel == 0 || mip_levels == 0 {
        return 0;
    }

    let bpp = u64::from(bytes_per_pixel);
    let mut w = u64::from(width);
    let mut h = u64::from(height);
    let mut total = 0u64;

    for _ in 0..mip_levels {
        let level_bytes = w.saturating_mul(h).saturating_mul(bpp);
        total = total.saturating_add(level_bytes);
        if w == 1 && h == 1 {
            break;
        }
        w = (w / 2).max(1);
        h = (h / 2).max(1);
    }

    total
}

/// Memory budget configuration for evaluating a [`PbrTextureSet`] mip chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MipBudget {
    /// Maximum allowed total bytes across all slots (including 1x1 fallbacks).
    pub max_bytes: u64,
    /// Optional cap on mip bias search range.
    pub max_mip_bias: u32,
}

impl MipBudget {
    /// Creates a new mip budget with the given byte limit.
    #[must_use]
    pub const fn new(max_bytes: u64) -> Self {
        Self {
            max_bytes,
            max_mip_bias: 16,
        }
    }

    /// Evaluates a texture set against this budget at `mip_bias = 0`.
    #[must_use]
    pub fn evaluate(&self, set: &PbrTextureSet) -> MipBudgetReport {
        self.evaluate_with_bias(set, 0)
    }

    /// Evaluates a texture set against this budget after skipping `mip_bias`
    /// top mip levels on present textures.
    #[must_use]
    pub fn evaluate_with_bias(&self, set: &PbrTextureSet, mip_bias: u32) -> MipBudgetReport {
        let mut slots = Vec::with_capacity(PbrTextureSlot::ALL.len());
        let mut total_bytes = 0u64;

        for slot in PbrTextureSlot::ALL {
            let (is_fallback, mip_levels, estimated_bytes) = match set.get(slot) {
                Some(desc) => {
                    let skip = mip_bias.min(desc.mip_levels.saturating_sub(1));
                    let levels = desc.mip_levels.saturating_sub(skip);
                    (false, levels, desc.estimated_bytes_with_bias(mip_bias))
                }
                // Missing slots synthesize a 1x1 RGBA8 fallback texture (4 bytes).
                None => (true, 1, 4),
            };
            total_bytes = total_bytes.saturating_add(estimated_bytes);
            slots.push(MipSlotEstimate {
                slot,
                is_fallback,
                mip_levels,
                estimated_bytes,
            });
        }

        let overage_bytes = total_bytes.saturating_sub(self.max_bytes);
        MipBudgetReport {
            max_bytes: self.max_bytes,
            mip_bias,
            total_bytes,
            overage_bytes,
            within_budget: total_bytes <= self.max_bytes,
            slots,
        }
    }

    /// Finds the smallest mip bias in `0..=max_mip_bias` that fits within
    /// `max_bytes`, or `None` if even the coarsest allowed bias exceeds it.
    #[must_use]
    pub fn recommended_mip_bias(&self, set: &PbrTextureSet) -> Option<u32> {
        (0..=self.max_mip_bias).find(|&bias| self.evaluate_with_bias(set, bias).within_budget)
    }
}

/// Per-slot byte footprint entry within a [`MipBudgetReport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MipSlotEstimate {
    /// Target PBR slot.
    pub slot: PbrTextureSlot,
    /// `true` when the slot uses a synthesized 1x1 RGBA8 fallback texture.
    pub is_fallback: bool,
    /// Effective mip level count after applying any bias.
    pub mip_levels: u32,
    /// Estimated uncompressed byte footprint.
    pub estimated_bytes: u64,
}

/// Summary of a [`PbrTextureSet`] evaluated against a [`MipBudget`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MipBudgetReport {
    /// Configured maximum budget in bytes.
    pub max_bytes: u64,
    /// Mip bias applied during evaluation.
    pub mip_bias: u32,
    /// Sum of estimated bytes across all five PBR slots.
    pub total_bytes: u64,
    /// Bytes exceeding `max_bytes`, or `0` if within budget.
    pub overage_bytes: u64,
    /// `true` when `total_bytes <= max_bytes`.
    pub within_budget: bool,
    /// Per-slot footprint breakdown.
    pub slots: Vec<MipSlotEstimate>,
}

fn validate_unit_scalar(value: f32, field: &str, issues: &mut Vec<ValidationIssue>) {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        issues.push(ValidationIssue::error(
            None,
            format!("{field} must be finite and in 0.0..=1.0, got {value}"),
        ));
    }
}

fn validate_unit_slice(values: &[f32], field: &str, issues: &mut Vec<ValidationIssue>) {
    for (i, &value) in values.iter().enumerate() {
        if !value.is_finite() || !(0.0..=1.0).contains(&value) {
            issues.push(ValidationIssue::error(
                None,
                format!("{field}[{i}] must be finite and in 0.0..=1.0, got {value}"),
            ));
        }
    }
}

fn validate_non_negative_slice(values: &[f32], field: &str, issues: &mut Vec<ValidationIssue>) {
    for (i, &value) in values.iter().enumerate() {
        if !value.is_finite() || value < 0.0 {
            issues.push(ValidationIssue::error(
                None,
                format!("{field}[{i}] must be finite and >= 0.0, got {value}"),
            ));
        }
    }
}

fn unit_to_u8(value: f32) -> u8 {
    let clamped = if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    };
    (clamped * 255.0).round() as u8
}

fn linear_to_srgb_u8(linear: f32) -> u8 {
    let c = if linear.is_finite() {
        linear.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let srgb = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (srgb * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn complete_valid_set() -> PbrTextureSet {
        let mut set = PbrTextureSet::new("brick_wall");
        set.albedo = Some(TextureDescriptor::new(
            "textures/brick_albedo.png",
            512,
            512,
            ColorSpace::Srgb,
            4,
        ));
        set.normal = Some(TextureDescriptor::new(
            "textures/brick_normal.png",
            512,
            512,
            ColorSpace::Linear,
            4,
        ));
        set.metallic_roughness = Some(TextureDescriptor::new(
            "textures/brick_mr.png",
            512,
            512,
            ColorSpace::Linear,
            4,
        ));
        set.ao = Some(TextureDescriptor::new(
            "textures/brick_ao.png",
            512,
            512,
            ColorSpace::Linear,
            1,
        ));
        set.emissive = Some(TextureDescriptor::new(
            "textures/brick_emissive.png",
            512,
            512,
            ColorSpace::Srgb,
            3,
        ));
        set
    }

    #[test]
    fn slot_metadata_is_consistent() {
        assert_eq!(PbrTextureSlot::ALL.len(), 5);
        assert!(PbrTextureSlot::Albedo.is_srgb());
        assert!(PbrTextureSlot::Emissive.is_srgb());
        assert!(!PbrTextureSlot::Normal.is_srgb());
        assert!(!PbrTextureSlot::MetallicRoughness.is_srgb());
        assert!(!PbrTextureSlot::Ao.is_srgb());
        assert_eq!(PbrTextureSlot::Ao.default_channels(), 1);
        assert_eq!(PbrTextureSlot::Normal.label(), "normal");
    }

    #[test]
    fn recommended_mip_levels_handles_edge_cases() {
        assert_eq!(recommended_mip_levels(0, 512), 0);
        assert_eq!(recommended_mip_levels(512, 0), 0);
        assert_eq!(recommended_mip_levels(1, 1), 1);
        assert_eq!(recommended_mip_levels(4, 4), 3);
        assert_eq!(recommended_mip_levels(1024, 512), 11);
        assert_eq!(recommended_mip_levels(300, 150), 9);
    }

    #[test]
    fn mip_chain_byte_estimation_matches_exact_totals() {
        assert_eq!(estimate_mip_chain_bytes(0, 4, 4, 3), 0);
        assert_eq!(estimate_mip_chain_bytes(4, 4, 0, 3), 0);
        assert_eq!(estimate_mip_chain_bytes(4, 4, 4, 0), 0);
        assert_eq!(estimate_mip_chain_bytes(1, 1, 4, 1), 4);
        // 4x4*4 (64) + 2x2*4 (16) + 1x1*4 (4) = 84
        assert_eq!(estimate_mip_chain_bytes(4, 4, 4, 3), 84);
        // Extra mip levels stop at 1x1 rather than double-counting.
        assert_eq!(estimate_mip_chain_bytes(4, 4, 4, 8), 84);
    }

    #[test]
    fn valid_complete_set_passes_without_issues() {
        let set = complete_valid_set();
        let report = set.validate();
        assert!(report.is_valid());
        assert_eq!(report.errors().count(), 0);
        assert_eq!(report.warnings().count(), 0);
        assert_eq!(set.present_slots().len(), 5);
        assert!(set.missing_slots().is_empty());
    }

    #[test]
    fn validate_detects_color_space_mismatch_and_invalid_fields() {
        let mut set = PbrTextureSet::new("   ");
        set.albedo =
            Some(TextureDescriptor::new("", 0, 64, ColorSpace::Linear, 5).with_mip_levels(0));
        set.normal =
            Some(TextureDescriptor::new("n.png", 64, 64, ColorSpace::Srgb, 1).with_mip_levels(99));
        set.metallic_roughness = Some(TextureDescriptor::new(
            "mr.png",
            64,
            64,
            ColorSpace::Linear,
            2,
        ));
        set.metallic_factor = 1.5;
        set.roughness_factor = f32::NAN;
        set.emissive_factor = [-0.2, 1.0, 2.0];

        let report = set.validate();
        assert!(!report.is_valid());
        let error_msgs: Vec<&str> = report.errors().map(|e| e.message.as_str()).collect();
        assert!(
            error_msgs
                .iter()
                .any(|m| m.contains("name must not be empty"))
        );
        assert!(
            error_msgs
                .iter()
                .any(|m| m.contains("URI must not be empty"))
        );
        assert!(
            error_msgs
                .iter()
                .any(|m| m.contains("dimensions must be non-zero"))
        );
        assert!(error_msgs.iter().any(|m| m.contains("channel count")));
        assert!(
            error_msgs
                .iter()
                .any(|m| m.contains("color space mismatch"))
        );
        assert!(error_msgs.iter().any(|m| m.contains("exceeds maximum")));
        assert!(error_msgs.iter().any(|m| m.contains("normal map requires")));
        assert!(
            error_msgs
                .iter()
                .any(|m| m.contains("metallic_roughness map requires"))
        );
        assert!(error_msgs.iter().any(|m| m.contains("metallic_factor")));
        assert!(error_msgs.iter().any(|m| m.contains("roughness_factor")));
        assert!(error_msgs.iter().any(|m| m.contains("emissive_factor[0]")));
    }

    #[test]
    fn validate_emits_warnings_for_npot_and_dimension_mismatch() {
        let mut set = PbrTextureSet::new("mixed_dims");
        set.albedo = Some(TextureDescriptor::new(
            "a.png",
            300,
            200,
            ColorSpace::Srgb,
            4,
        ));
        set.normal = Some(TextureDescriptor::new(
            "n.png",
            256,
            256,
            ColorSpace::Linear,
            2,
        ));

        let report = set.validate();
        assert!(report.is_valid());
        let warnings: Vec<&str> = report.warnings().map(|w| w.message.as_str()).collect();
        assert!(warnings.iter().any(|m| m.contains("non-power-of-two")));
        assert!(warnings.iter().any(|m| m.contains("differ from albedo")));
        assert!(warnings.iter().any(|m| m.contains("Z reconstruction")));
    }

    #[test]
    fn fallback_pixels_match_pbr_conventions() {
        assert_eq!(fallback_normal_rgba(), [128, 128, 255, 255]);
        assert_eq!(fallback_ao_rgba(), [255, 255, 255, 255]);
        assert_eq!(fallback_albedo_rgba([1.0, 0.0, 0.0, 0.5]), [255, 0, 0, 128]);
        assert_eq!(
            fallback_metallic_roughness_rgba(0.25, 0.75),
            [255, 191, 64, 255]
        );
        assert_eq!(fallback_emissive_rgba([2.0, -1.0, 0.0]), [255, 0, 0, 255]);

        // Linear 0.214041 ~= sRGB 0.5 (128).
        let mid = fallback_albedo_rgba([0.214_041, 0.214_041, 0.214_041, 1.0]);
        assert!((i16::from(mid[0]) - 128).abs() <= 1);
        assert_eq!(mid[3], 255);
    }

    #[test]
    fn mip_budget_detects_overage_and_recommends_bias() {
        let mut set = PbrTextureSet::new("budget_test");
        set.albedo = Some(TextureDescriptor::new(
            "albedo.png",
            16,
            16,
            ColorSpace::Srgb,
            4,
        ));
        // Albedo 16x16 RGBA8 full chain = 1024 + 256 + 64 + 16 + 4 = 1364 bytes
        // Plus 4 missing slots * 4 bytes fallback = 16 bytes -> total = 1380 bytes.
        let tight = MipBudget::new(400);
        let report = tight.evaluate(&set);
        assert!(!report.within_budget);
        assert_eq!(report.total_bytes, 1380);
        assert_eq!(report.overage_bytes, 980);
        assert_eq!(report.slots.iter().filter(|s| s.is_fallback).count(), 4);

        let bias = tight.recommended_mip_bias(&set);
        assert_eq!(bias, Some(1));
        let biased_report = tight.evaluate_with_bias(&set, 1);
        assert!(biased_report.within_budget);
        // Skipping mip 0 leaves 256+64+16+4 = 340 + 16 fallback = 356 bytes.
        assert_eq!(biased_report.total_bytes, 356);

        let impossible = MipBudget::new(8);
        assert_eq!(impossible.recommended_mip_bias(&set), None);
    }

    #[test]
    fn serde_json_roundtrip_and_glam_helpers() {
        let mut set = complete_valid_set();
        set.set_base_color(Vec4::new(0.8, 0.7, 0.6, 1.0));
        set.set_emissive(Vec3::new(0.1, 0.2, 0.3));

        let json = set.to_json().expect("serialize texture set");
        let parsed = PbrTextureSet::from_json(&json).expect("deserialize texture set");
        assert_eq!(parsed, set);
        assert_eq!(parsed.base_color_vec4(), Vec4::new(0.8, 0.7, 0.6, 1.0));
        assert_eq!(parsed.emissive_vec3(), Vec3::new(0.1, 0.2, 0.3));
    }
}
