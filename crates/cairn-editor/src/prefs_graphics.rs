//! Unity-style Graphics & Viewport preferences for the Cairn editor.
//!
//! Defines [`GraphicsPrefs`] and [`ShadowQuality`] with `serde` defaults,
//! bounds validation, and reset helpers for persistent viewport configuration.

use serde::{Deserialize, Serialize};

/// Minimum allowed opacity for the viewport reference grid.
pub const MIN_GRID_OPACITY: f32 = 0.0;
/// Maximum allowed opacity for the viewport reference grid.
pub const MAX_GRID_OPACITY: f32 = 1.0;

/// Minimum major grid line spacing in world units (meters).
pub const MIN_GRID_MAJOR_STEP: f32 = 0.1;
/// Maximum major grid line spacing in world units (meters).
pub const MAX_GRID_MAJOR_STEP: f32 = 1000.0;

/// Maximum number of planar/raytraced mirror reflection bounces.
pub const MAX_MIRROR_BOUNCES: u32 = 8;

/// Minimum positive frame-rate cap when `target_fps` is non-zero.
pub const MIN_TARGET_FPS: u32 = 15;
/// Maximum frame-rate cap (`0` disables the cap).
pub const MAX_TARGET_FPS: u32 = 360;

/// Minimum viewport exposure multiplier.
pub const MIN_EXPOSURE: f32 = 0.1;
/// Maximum viewport exposure multiplier.
pub const MAX_EXPOSURE: f32 = 10.0;

/// Minimum vertical camera field of view in degrees.
pub const MIN_FOV_DEG: f32 = 15.0;
/// Maximum vertical camera field of view in degrees.
pub const MAX_FOV_DEG: f32 = 120.0;

/// Shadow filtering quality tier for viewport directional and local shadows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ShadowQuality {
    /// Hard single-sample shadows for maximum viewport performance.
    Low,
    /// Soft 2x2 PCF shadow filtering.
    Medium,
    /// Soft 3x3 PCF shadow filtering.
    #[default]
    High,
    /// High-quality 4x4 PCF shadow filtering.
    Ultra,
}

impl ShadowQuality {
    /// All shadow quality tiers ordered from lowest to highest cost.
    pub const ALL: [ShadowQuality; 4] = [
        ShadowQuality::Low,
        ShadowQuality::Medium,
        ShadowQuality::High,
        ShadowQuality::Ultra,
    ];

    /// Returns the number of PCF shadow-map filter taps used by this quality tier.
    pub fn tap_count(&self) -> u32 {
        match self {
            ShadowQuality::Low => 1,
            ShadowQuality::Medium => 4,
            ShadowQuality::High => 9,
            ShadowQuality::Ultra => 16,
        }
    }

    /// Returns a human-readable label for UI dropdowns and badges.
    pub fn label(&self) -> &'static str {
        match self {
            ShadowQuality::Low => "Low",
            ShadowQuality::Medium => "Medium",
            ShadowQuality::High => "High",
            ShadowQuality::Ultra => "Ultra",
        }
    }
}

/// Serializable Unity-style Graphics & Viewport preferences.
///
/// Annotated with `#[serde(default)]` so missing fields in saved preference files
/// fall back to [`Default`] instead of failing deserialization.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GraphicsPrefs {
    /// Whether the infinite world-space reference grid is visible in the viewport.
    pub show_infinite_grid: bool,
    /// Opacity of the viewport reference grid (`0.0` = transparent, `1.0` = opaque).
    pub grid_opacity: f32,
    /// Spacing between major grid lines in world meters.
    pub grid_major_step: f32,
    /// Shadow map filtering quality preset.
    pub shadow_quality: ShadowQuality,
    /// Enable screen-space contact ambient occlusion in the viewport.
    pub contact_ao_enabled: bool,
    /// Maximum reflection bounce depth for mirror surfaces (`0` disables bounces).
    pub mirror_bounces: u32,
    /// Enable vertical sync when presenting viewport frames.
    pub vsync: bool,
    /// Target frame rate cap in FPS (`0` = uncapped).
    pub target_fps: u32,
    /// Linear scene exposure multiplier.
    pub exposure: f32,
    /// Vertical camera field of view in degrees.
    pub field_of_view_deg: f32,
}

impl Default for GraphicsPrefs {
    fn default() -> Self {
        Self {
            show_infinite_grid: true,
            grid_opacity: 0.65,
            grid_major_step: 10.0,
            shadow_quality: ShadowQuality::High,
            contact_ao_enabled: true,
            mirror_bounces: 2,
            vsync: true,
            target_fps: 60,
            exposure: 1.0,
            field_of_view_deg: 60.0,
        }
    }
}

impl GraphicsPrefs {
    /// Creates a new [`GraphicsPrefs`] initialized with default values.
    pub fn new() -> Self {
        Self::default()
    }

    /// Validates and clamps all numeric preferences into safe ranges.
    ///
    /// Non-finite floating-point values (`NaN`, `±inf`) are replaced with their
    /// default values. A `target_fps` of `0` is preserved to represent uncapped
    /// frame pacing, while positive values are clamped to `[MIN_TARGET_FPS, MAX_TARGET_FPS]`.
    pub fn validate(&mut self) {
        let defaults = Self::default();
        self.grid_opacity = sanitize_f32(
            self.grid_opacity,
            MIN_GRID_OPACITY,
            MAX_GRID_OPACITY,
            defaults.grid_opacity,
        );
        self.grid_major_step = sanitize_f32(
            self.grid_major_step,
            MIN_GRID_MAJOR_STEP,
            MAX_GRID_MAJOR_STEP,
            defaults.grid_major_step,
        );
        self.mirror_bounces = self.mirror_bounces.min(MAX_MIRROR_BOUNCES);
        if self.target_fps != 0 {
            self.target_fps = self.target_fps.clamp(MIN_TARGET_FPS, MAX_TARGET_FPS);
        }
        self.exposure = sanitize_f32(
            self.exposure,
            MIN_EXPOSURE,
            MAX_EXPOSURE,
            defaults.exposure,
        );
        self.field_of_view_deg = sanitize_f32(
            self.field_of_view_deg,
            MIN_FOV_DEG,
            MAX_FOV_DEG,
            defaults.field_of_view_deg,
        );
    }

    /// Restores every preference field to its [`Default`] value.
    pub fn reset_defaults(&mut self) {
        *self = Self::default();
    }
}

fn sanitize_f32(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        let clamped = value.clamp(min, max);
        if clamped == 0.0 { 0.0 } else { clamped }
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_sane_and_stable_under_validate() {
        let mut prefs = GraphicsPrefs::default();
        assert!(prefs.show_infinite_grid);
        assert_eq!(prefs.grid_opacity, 0.65);
        assert_eq!(prefs.grid_major_step, 10.0);
        assert_eq!(prefs.shadow_quality, ShadowQuality::High);
        assert!(prefs.contact_ao_enabled);
        assert_eq!(prefs.mirror_bounces, 2);
        assert!(prefs.vsync);
        assert_eq!(prefs.target_fps, 60);
        assert_eq!(prefs.exposure, 1.0);
        assert_eq!(prefs.field_of_view_deg, 60.0);

        let before = prefs.clone();
        prefs.validate();
        assert_eq!(prefs, before);
    }

    #[test]
    fn shadow_quality_tap_counts_increase_monotonically() {
        assert_eq!(ShadowQuality::Low.tap_count(), 1);
        assert_eq!(ShadowQuality::Medium.tap_count(), 4);
        assert_eq!(ShadowQuality::High.tap_count(), 9);
        assert_eq!(ShadowQuality::Ultra.tap_count(), 16);

        for pair in ShadowQuality::ALL.windows(2) {
            assert!(pair[0].tap_count() < pair[1].tap_count());
        }
    }

    #[test]
    fn validate_clamps_out_of_range_and_replaces_non_finite() {
        let defaults = GraphicsPrefs::default();
        let mut prefs = GraphicsPrefs {
            show_infinite_grid: false,
            grid_opacity: -0.5,
            grid_major_step: f32::NAN,
            shadow_quality: ShadowQuality::Ultra,
            contact_ao_enabled: false,
            mirror_bounces: 99,
            vsync: false,
            target_fps: 5,
            exposure: f32::INFINITY,
            field_of_view_deg: 200.0,
        };

        prefs.validate();

        assert!(!prefs.show_infinite_grid);
        assert_eq!(prefs.grid_opacity, MIN_GRID_OPACITY);
        assert_eq!(prefs.grid_major_step, defaults.grid_major_step);
        assert_eq!(prefs.shadow_quality, ShadowQuality::Ultra);
        assert!(!prefs.contact_ao_enabled);
        assert_eq!(prefs.mirror_bounces, MAX_MIRROR_BOUNCES);
        assert!(!prefs.vsync);
        assert_eq!(prefs.target_fps, MIN_TARGET_FPS);
        assert_eq!(prefs.exposure, defaults.exposure);
        assert_eq!(prefs.field_of_view_deg, MAX_FOV_DEG);
    }

    #[test]
    fn validate_preserves_uncapped_fps_and_clamps_high_bounds() {
        let mut prefs = GraphicsPrefs {
            grid_opacity: 2.5,
            grid_major_step: 0.001,
            target_fps: 0,
            exposure: 0.0,
            field_of_view_deg: f32::NEG_INFINITY,
            ..GraphicsPrefs::default()
        };

        prefs.validate();

        assert_eq!(prefs.grid_opacity, MAX_GRID_OPACITY);
        assert_eq!(prefs.grid_major_step, MIN_GRID_MAJOR_STEP);
        assert_eq!(prefs.target_fps, 0);
        assert_eq!(prefs.exposure, MIN_EXPOSURE);
        assert_eq!(prefs.field_of_view_deg, GraphicsPrefs::default().field_of_view_deg);

        prefs.target_fps = 1000;
        prefs.validate();
        assert_eq!(prefs.target_fps, MAX_TARGET_FPS);
    }

    #[test]
    fn reset_defaults_restores_all_fields() {
        let mut prefs = GraphicsPrefs {
            show_infinite_grid: false,
            grid_opacity: 0.2,
            grid_major_step: 25.0,
            shadow_quality: ShadowQuality::Low,
            contact_ao_enabled: false,
            mirror_bounces: 6,
            vsync: false,
            target_fps: 144,
            exposure: 2.5,
            field_of_view_deg: 90.0,
        };

        prefs.reset_defaults();
        assert_eq!(prefs, GraphicsPrefs::default());
    }

    #[test]
    fn serde_round_trip_and_partial_defaults() {
        let original = GraphicsPrefs {
            shadow_quality: ShadowQuality::Ultra,
            target_fps: 120,
            field_of_view_deg: 75.0,
            ..GraphicsPrefs::default()
        };

        let json = serde_json::to_string(&original).expect("serialize GraphicsPrefs");
        let restored: GraphicsPrefs =
            serde_json::from_str(&json).expect("deserialize GraphicsPrefs");
        assert_eq!(restored, original);

        let partial: GraphicsPrefs =
            serde_json::from_str(r#"{"vsync":false,"shadow_quality":"Low"}"#)
                .expect("deserialize partial GraphicsPrefs");
        assert!(!partial.vsync);
        assert_eq!(partial.shadow_quality, ShadowQuality::Low);
        assert_eq!(partial.exposure, GraphicsPrefs::default().exposure);
        assert_eq!(
            partial.field_of_view_deg,
            GraphicsPrefs::default().field_of_view_deg
        );
    }
}
