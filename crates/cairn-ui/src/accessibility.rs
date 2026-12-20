//! Accessibility settings manager and color-vision transform utilities.
//!
//! Provides:
//! - Linear-RGB <-> LMS color-space conversion and dichromacy simulation /
//!   daltonization (correction) matrices derived from Viénot, Brettel & Mollon
//!   (1999), suitable for CPU color conversion or GPU post-process uniforms.
//! - UI scaling and high-contrast preferences.
//! - Subtitle and closed-caption configuration.
//! - Screen-shake intensity and motion-sensitivity flags.
//! - Per-action hold-to-toggle input flags with a stateless transition helper.
//! - [`AccessibilityManager`] with presets, dirty tracking, monotonic version
//!   stamps, sanitization on load, and JSON serialization.

use glam::{Mat3, Vec3};
use serde::{Deserialize, Serialize};

/// Minimum supported global UI scale factor.
pub const MIN_UI_SCALE: f32 = 0.5;
/// Maximum supported global UI scale factor.
pub const MAX_UI_SCALE: f32 = 2.5;
/// Default global UI scale factor.
pub const DEFAULT_UI_SCALE: f32 = 1.0;

/// Minimum supported subtitle font scale factor.
pub const MIN_SUBTITLE_FONT_SCALE: f32 = 0.75;
/// Maximum supported subtitle font scale factor.
pub const MAX_SUBTITLE_FONT_SCALE: f32 = 2.0;
/// Default subtitle font scale factor.
pub const DEFAULT_SUBTITLE_FONT_SCALE: f32 = 1.0;

/// Minimum supported subtitle reading-duration multiplier.
pub const MIN_SUBTITLE_DURATION_MULTIPLIER: f32 = 0.5;
/// Maximum supported subtitle reading-duration multiplier.
pub const MAX_SUBTITLE_DURATION_MULTIPLIER: f32 = 2.5;
/// Default subtitle reading-duration multiplier.
pub const DEFAULT_SUBTITLE_DURATION_MULTIPLIER: f32 = 1.0;

/// Minimum supported maximum characters per subtitle line.
pub const MIN_SUBTITLE_CHARS_PER_LINE: usize = 20;
/// Maximum supported maximum characters per subtitle line.
pub const MAX_SUBTITLE_CHARS_PER_LINE: usize = 80;
/// Default maximum characters per subtitle line.
pub const DEFAULT_SUBTITLE_CHARS_PER_LINE: usize = 42;

/// Constructs a column-major [`Mat3`] from three row vectors.
#[inline]
const fn mat3_from_rows(r0: [f32; 3], r1: [f32; 3], r2: [f32; 3]) -> Mat3 {
    Mat3::from_cols(
        Vec3::new(r0[0], r1[0], r2[0]),
        Vec3::new(r0[1], r1[1], r2[1]),
        Vec3::new(r0[2], r1[2], r2[2]),
    )
}

/// Linear sRGB to LMS cone-response matrix (Viénot, Brettel & Mollon, 1999).
pub const RGB_TO_LMS: Mat3 = mat3_from_rows(
    [17.8824, 43.5161, 4.11935],
    [3.45565, 27.1554, 3.86714],
    [0.0299566, 0.184309, 1.46709],
);

/// Inverse of [`RGB_TO_LMS`]: LMS cone response to linear sRGB.
pub const LMS_TO_RGB: Mat3 = mat3_from_rows(
    [0.080_944_45, -0.130_504_41, 0.116_721_07],
    [-0.010_248_533_5, 0.054_019_327, -0.113_614_71],
    [-0.000_365_296_94, -0.004_121_614_7, 0.693_511_4],
);

/// LMS-space simulation matrix for protanopia (missing L cones).
pub const LMS_SIM_PROTANOPIA: Mat3 =
    mat3_from_rows([0.0, 2.02344, -2.52581], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);

/// LMS-space simulation matrix for deuteranopia (missing M cones).
pub const LMS_SIM_DEUTERANOPIA: Mat3 =
    mat3_from_rows([1.0, 0.0, 0.0], [0.494207, 0.0, 1.24827], [0.0, 0.0, 1.0]);

/// LMS-space simulation matrix for tritanopia (missing S cones).
pub const LMS_SIM_TRITANOPIA: Mat3 =
    mat3_from_rows([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-0.395913, 0.801109, 0.0]);

/// Error-redistribution matrix used to shift lost red/green detail into visible channels.
const DALTONIZE_ERROR_RED_GREEN: Mat3 =
    mat3_from_rows([0.0, 0.0, 0.0], [0.7, 1.0, 0.0], [0.7, 0.0, 1.0]);

/// Error-redistribution matrix used to shift lost blue/yellow detail into visible channels.
const DALTONIZE_ERROR_TRITAN: Mat3 =
    mat3_from_rows([1.0, 0.0, 0.7], [0.0, 1.0, 0.7], [0.0, 0.0, 0.0]);

/// Rec. 709 linear-RGB luminance matrix for achromatopsia (monochromacy).
const ACHROMATOPSIA_MATRIX: Mat3 = mat3_from_rows(
    [0.2126, 0.7152, 0.0722],
    [0.2126, 0.7152, 0.0722],
    [0.2126, 0.7152, 0.0722],
);

/// Color-vision deficiency profile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ColorblindMode {
    /// Standard trichromatic vision (no color transform).
    #[default]
    None,
    /// Red-weak / red-blind (missing or shifted L cones).
    Protanopia,
    /// Green-weak / green-blind (missing or shifted M cones).
    Deuteranopia,
    /// Blue-weak / blue-blind (missing or shifted S cones).
    Tritanopia,
    /// Complete color blindness (luminance only).
    Achromatopsia,
}

impl ColorblindMode {
    /// Returns the LMS-space simulation matrix for this deficiency, or
    /// `None` for [`ColorblindMode::None`] and [`ColorblindMode::Achromatopsia`]
    /// (which does not use an LMS projection).
    #[must_use]
    pub const fn lms_simulation_matrix(self) -> Option<Mat3> {
        match self {
            Self::Protanopia => Some(LMS_SIM_PROTANOPIA),
            Self::Deuteranopia => Some(LMS_SIM_DEUTERANOPIA),
            Self::Tritanopia => Some(LMS_SIM_TRITANOPIA),
            Self::None | Self::Achromatopsia => None,
        }
    }

    /// Computes the full linear-RGB simulation matrix for this deficiency.
    ///
    /// For dichromatic modes this is `LMS_TO_RGB * M_sim * RGB_TO_LMS`.
    #[must_use]
    pub fn rgb_simulation_matrix(self) -> Mat3 {
        match self {
            Self::None => Mat3::IDENTITY,
            Self::Achromatopsia => ACHROMATOPSIA_MATRIX,
            Self::Protanopia | Self::Deuteranopia | Self::Tritanopia => {
                let sim = self.lms_simulation_matrix().unwrap_or(Mat3::IDENTITY);
                LMS_TO_RGB * sim * RGB_TO_LMS
            }
        }
    }

    /// Computes the linear-RGB daltonization (correction) matrix for this
    /// deficiency.
    ///
    /// Daltonization simulates the deficiency, computes the lost color error
    /// `I - M_sim`, redistributes that error into channels the viewer can
    /// distinguish, and adds it back to the original color.
    ///
    /// For [`ColorblindMode::None`] and [`ColorblindMode::Achromatopsia`],
    /// returns [`Mat3::IDENTITY`] because no chromatic channel redistribution
    /// can restore hue discrimination for monochromacy.
    #[must_use]
    pub fn rgb_daltonization_matrix(self) -> Mat3 {
        let error_mod = match self {
            Self::Protanopia | Self::Deuteranopia => DALTONIZE_ERROR_RED_GREEN,
            Self::Tritanopia => DALTONIZE_ERROR_TRITAN,
            Self::None | Self::Achromatopsia => return Mat3::IDENTITY,
        };
        let sim = self.rgb_simulation_matrix();
        Mat3::IDENTITY + error_mod * (Mat3::IDENTITY - sim)
    }

    /// Blends linearly between two 3×3 matrices.
    #[inline]
    fn lerp_mat3(a: Mat3, b: Mat3, t: f32) -> Mat3 {
        Mat3::from_cols(
            a.x_axis.lerp(b.x_axis, t),
            a.y_axis.lerp(b.y_axis, t),
            a.z_axis.lerp(b.z_axis, t),
        )
    }

    /// Computes the linear-RGB simulation matrix blended by `severity` in `[0.0, 1.0]`.
    #[must_use]
    pub fn simulation_matrix_with_severity(self, severity: f32) -> Mat3 {
        let t = sanitize_unit(severity, 1.0);
        if t == 0.0 || self == Self::None {
            return Mat3::IDENTITY;
        }
        Self::lerp_mat3(Mat3::IDENTITY, self.rgb_simulation_matrix(), t)
    }

    /// Computes the linear-RGB daltonization matrix blended by `strength` in `[0.0, 1.0]`.
    #[must_use]
    pub fn daltonization_matrix_with_strength(self, strength: f32) -> Mat3 {
        let t = sanitize_unit(strength, 1.0);
        if t == 0.0 || matches!(self, Self::None | Self::Achromatopsia) {
            return Mat3::IDENTITY;
        }
        Self::lerp_mat3(Mat3::IDENTITY, self.rgb_daltonization_matrix(), t)
    }
}

/// Whether the active colorblind matrix simulates or corrects (daltonizes) color.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ColorFilterOperation {
    /// Redistribute lost color information into distinguishable channels.
    #[default]
    Correct,
    /// Simulate how the scene appears under the selected deficiency.
    Simulate,
}

/// Color-vision filter configuration.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ColorblindSettings {
    /// Active color-vision deficiency profile.
    pub mode: ColorblindMode,
    /// Whether to apply correction (daltonization) or simulation.
    pub operation: ColorFilterOperation,
    /// Filter strength/severity in `[0.0, 1.0]`.
    pub strength: f32,
}

impl Default for ColorblindSettings {
    fn default() -> Self {
        Self {
            mode: ColorblindMode::None,
            operation: ColorFilterOperation::Correct,
            strength: 1.0,
        }
    }
}

impl ColorblindSettings {
    /// Clamps `strength` to `[0.0, 1.0]`, replacing non-finite values with `1.0`.
    pub fn sanitize(&mut self) {
        self.strength = sanitize_unit(self.strength, 1.0);
    }

    /// Returns the effective 3×3 linear-RGB transform matrix for the current settings.
    #[must_use]
    pub fn transform_matrix(&self) -> Mat3 {
        match self.operation {
            ColorFilterOperation::Correct => {
                self.mode.daltonization_matrix_with_strength(self.strength)
            }
            ColorFilterOperation::Simulate => {
                self.mode.simulation_matrix_with_severity(self.strength)
            }
        }
    }

    /// Applies the active transform matrix to a linear-RGB color and clamps each
    /// channel to `[0.0, 1.0]`.
    #[must_use]
    pub fn apply(&self, linear_rgb: Vec3) -> Vec3 {
        (self.transform_matrix() * linear_rgb).clamp(Vec3::ZERO, Vec3::ONE)
    }
}

/// Vertical anchor position for subtitles and closed captions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SubtitlePosition {
    /// Bottom-center safe area (default).
    #[default]
    Bottom,
    /// Top-center safe area.
    Top,
}

/// Subtitle and closed-caption display preferences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubtitlePrefs {
    /// Master toggle for dialogue subtitles.
    pub enabled: bool,
    /// Font size multiplier relative to the base subtitle size (`[0.75, 2.0]`).
    pub font_scale: f32,
    /// Opacity of the subtitle background box (`[0.0, 1.0]`).
    pub background_opacity: f32,
    /// Show speaker names ahead of dialogue text.
    pub speaker_labels: bool,
    /// Tint speaker labels with per-character colors for quick attribution.
    pub speaker_colors: bool,
    /// Display closed captions for non-speech audio cues (e.g. footsteps, alarms).
    pub sound_captions: bool,
    /// Screen vertical anchor for subtitle placement.
    pub position: SubtitlePosition,
    /// Soft maximum character count per rendered line (`[20, 80]`).
    pub max_chars_per_line: usize,
    /// Multiplier applied to base subtitle display durations (`[0.5, 2.5]`).
    pub duration_multiplier: f32,
}

impl Default for SubtitlePrefs {
    fn default() -> Self {
        Self {
            enabled: true,
            font_scale: DEFAULT_SUBTITLE_FONT_SCALE,
            background_opacity: 0.7,
            speaker_labels: true,
            speaker_colors: true,
            sound_captions: false,
            position: SubtitlePosition::Bottom,
            max_chars_per_line: DEFAULT_SUBTITLE_CHARS_PER_LINE,
            duration_multiplier: DEFAULT_SUBTITLE_DURATION_MULTIPLIER,
        }
    }
}

impl SubtitlePrefs {
    /// Clamps numeric fields to their valid ranges and replaces non-finite floats with defaults.
    pub fn sanitize(&mut self) {
        self.font_scale = sanitize_range(
            self.font_scale,
            MIN_SUBTITLE_FONT_SCALE,
            MAX_SUBTITLE_FONT_SCALE,
            DEFAULT_SUBTITLE_FONT_SCALE,
        );
        self.background_opacity = sanitize_unit(self.background_opacity, 0.7);
        self.max_chars_per_line = self
            .max_chars_per_line
            .clamp(MIN_SUBTITLE_CHARS_PER_LINE, MAX_SUBTITLE_CHARS_PER_LINE);
        self.duration_multiplier = sanitize_range(
            self.duration_multiplier,
            MIN_SUBTITLE_DURATION_MULTIPLIER,
            MAX_SUBTITLE_DURATION_MULTIPLIER,
            DEFAULT_SUBTITLE_DURATION_MULTIPLIER,
        );
    }

    /// Computes the scaled subtitle font size in logical pixels.
    #[must_use]
    pub fn effective_font_size(&self, base_px: f32) -> f32 {
        base_px.max(0.0) * self.font_scale
    }

    /// Computes the adjusted subtitle display duration in seconds.
    #[must_use]
    pub fn effective_duration(&self, base_seconds: f32) -> f32 {
        base_seconds.max(0.0) * self.duration_multiplier
    }
}

/// Actions that can be configured as hold or toggle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ToggleAction {
    /// Sprint movement modifier.
    Sprint,
    /// Crouch stance.
    Crouch,
    /// Aim down sights / zoom.
    Aim,
    /// Sustained interact / channel.
    Interact,
    /// Peek / lean left or right.
    Lean,
    /// Slow walk movement modifier.
    Walk,
    /// Decoupled camera free-look.
    FreeLook,
    /// Push-to-talk vs. toggle-mute voice chat.
    VoiceChat,
}

/// Per-action hold-to-toggle flags (`false` = hold, `true` = toggle).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HoldToToggleFlags {
    /// Toggle sprint instead of holding.
    pub sprint: bool,
    /// Toggle crouch instead of holding.
    pub crouch: bool,
    /// Toggle aim-down-sights instead of holding.
    pub aim: bool,
    /// Toggle sustained interact instead of holding.
    pub interact: bool,
    /// Toggle lean instead of holding.
    pub lean: bool,
    /// Toggle walk modifier instead of holding.
    pub walk: bool,
    /// Toggle free-look instead of holding.
    pub free_look: bool,
    /// Toggle voice chat transmission instead of push-to-talk.
    pub voice_chat: bool,
}

impl HoldToToggleFlags {
    /// Returns a configuration where every action uses hold behavior.
    #[must_use]
    pub const fn all_hold() -> Self {
        Self {
            sprint: false,
            crouch: false,
            aim: false,
            interact: false,
            lean: false,
            walk: false,
            free_look: false,
            voice_chat: false,
        }
    }

    /// Returns a configuration where every action uses toggle behavior.
    #[must_use]
    pub const fn all_toggle() -> Self {
        Self {
            sprint: true,
            crouch: true,
            aim: true,
            interact: true,
            lean: true,
            walk: true,
            free_look: true,
            voice_chat: true,
        }
    }

    /// Returns `true` if `action` is configured as toggle, `false` for hold.
    #[must_use]
    pub const fn is_toggle(&self, action: ToggleAction) -> bool {
        match action {
            ToggleAction::Sprint => self.sprint,
            ToggleAction::Crouch => self.crouch,
            ToggleAction::Aim => self.aim,
            ToggleAction::Interact => self.interact,
            ToggleAction::Lean => self.lean,
            ToggleAction::Walk => self.walk,
            ToggleAction::FreeLook => self.free_look,
            ToggleAction::VoiceChat => self.voice_chat,
        }
    }

    /// Sets whether `action` uses toggle (`true`) or hold (`false`) behavior.
    pub const fn set_toggle(&mut self, action: ToggleAction, toggle: bool) {
        match action {
            ToggleAction::Sprint => self.sprint = toggle,
            ToggleAction::Crouch => self.crouch = toggle,
            ToggleAction::Aim => self.aim = toggle,
            ToggleAction::Interact => self.interact = toggle,
            ToggleAction::Lean => self.lean = toggle,
            ToggleAction::Walk => self.walk = toggle,
            ToggleAction::FreeLook => self.free_look = toggle,
            ToggleAction::VoiceChat => self.voice_chat = toggle,
        }
    }

    /// Computes the next active state for an action given frame input events.
    ///
    /// - In **toggle** mode: flips `current_active` on `pressed_this_frame`.
    /// - In **hold** mode: follows `is_held`.
    #[must_use]
    pub const fn resolve_active(
        &self,
        action: ToggleAction,
        current_active: bool,
        pressed_this_frame: bool,
        is_held: bool,
    ) -> bool {
        if self.is_toggle(action) {
            if pressed_this_frame {
                !current_active
            } else {
                current_active
            }
        } else {
            is_held
        }
    }
}

/// Complete collection of persisted accessibility preferences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccessibilitySettings {
    /// Colorblind simulation / daltonization configuration.
    pub colorblind: ColorblindSettings,
    /// Global UI scale factor (`[0.5, 2.5]`).
    pub ui_scale: f32,
    /// Enable high-contrast UI borders and text backgrounds.
    pub high_contrast_ui: bool,
    /// Subtitle and closed-caption preferences.
    pub subtitles: SubtitlePrefs,
    /// Camera screen-shake multiplier (`[0.0, 1.0]`).
    pub screen_shake_factor: f32,
    /// Suppress camera shake, bobbing, and rapid UI transitions.
    pub reduce_motion: bool,
    /// Suppress high-frequency or full-screen flashing effects.
    pub disable_flash_effects: bool,
    /// Per-action hold-to-toggle input behavior flags.
    pub hold_to_toggle: HoldToToggleFlags,
}

impl Default for AccessibilitySettings {
    fn default() -> Self {
        Self {
            colorblind: ColorblindSettings::default(),
            ui_scale: DEFAULT_UI_SCALE,
            high_contrast_ui: false,
            subtitles: SubtitlePrefs::default(),
            screen_shake_factor: 1.0,
            reduce_motion: false,
            disable_flash_effects: false,
            hold_to_toggle: HoldToToggleFlags::default(),
        }
    }
}

impl AccessibilitySettings {
    /// Clamps every numeric field into its supported range and replaces
    /// non-finite floats with safe defaults.
    pub fn sanitize(&mut self) {
        self.colorblind.sanitize();
        self.ui_scale = sanitize_range(self.ui_scale, MIN_UI_SCALE, MAX_UI_SCALE, DEFAULT_UI_SCALE);
        self.subtitles.sanitize();
        self.screen_shake_factor = sanitize_unit(self.screen_shake_factor, 1.0);
    }

    /// Computes a UI size scaled by [`Self::ui_scale`].
    #[must_use]
    pub fn scaled_ui_size(&self, logical_px: f32) -> f32 {
        logical_px.max(0.0) * self.ui_scale
    }

    /// Computes the effective screen-shake intensity after applying
    /// [`Self::reduce_motion`] and [`Self::screen_shake_factor`].
    ///
    /// Returns `0.0` when `reduce_motion` is enabled or `raw_intensity <= 0.0`.
    #[must_use]
    pub fn effective_screen_shake(&self, raw_intensity: f32) -> f32 {
        if self.reduce_motion || !raw_intensity.is_finite() || raw_intensity <= 0.0 {
            return 0.0;
        }
        raw_intensity * self.screen_shake_factor
    }
}

/// Built-in accessibility presets for quick onboarding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AccessibilityPreset {
    /// Factory defaults.
    Default,
    /// Larger UI, high contrast, larger opaque subtitles.
    LowVision,
    /// Zero camera shake, reduced motion, no flashing effects.
    MotionSensitive,
    /// Full subtitles with speaker labels and sound captions enabled.
    FullCaptions,
    /// Daltonization tuned for protanopia.
    ProtanopiaAssist,
    /// Daltonization tuned for deuteranopia.
    DeuteranopiaAssist,
    /// Daltonization tuned for tritanopia.
    TritanopiaAssist,
}

/// Manages runtime [`AccessibilitySettings`] with sanitization, dirty tracking,
/// monotonic change versions, presets, and JSON serialization.
#[derive(Debug, Clone)]
pub struct AccessibilityManager {
    settings: AccessibilitySettings,
    dirty: bool,
    version: u64,
}

impl Default for AccessibilityManager {
    fn default() -> Self {
        Self::new(AccessibilitySettings::default())
    }
}

impl AccessibilityManager {
    /// Creates a new manager from the provided settings, sanitizing numeric fields.
    #[must_use]
    pub fn new(mut settings: AccessibilitySettings) -> Self {
        settings.sanitize();
        Self {
            settings,
            dirty: false,
            version: 0,
        }
    }

    /// Returns a read-only view of the current settings.
    #[must_use]
    pub const fn settings(&self) -> &AccessibilitySettings {
        &self.settings
    }

    /// Returns the monotonic version counter, incremented whenever settings change.
    #[must_use]
    pub const fn version(&self) -> u64 {
        self.version
    }

    /// Returns `true` if settings have changed since the last call to [`Self::take_dirty`].
    #[must_use]
    pub const fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Clears and returns the dirty flag.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::replace(&mut self.dirty, false)
    }

    /// Applies an arbitrary mutation closure, sanitizes the result, and marks the
    /// manager dirty (incrementing [`Self::version`]) only if a value actually changed.
    pub fn update(&mut self, mutate: impl FnOnce(&mut AccessibilitySettings)) -> bool {
        let mut next = self.settings.clone();
        mutate(&mut next);
        next.sanitize();
        if next != self.settings {
            self.settings = next;
            self.dirty = true;
            self.version += 1;
            true
        } else {
            false
        }
    }

    /// Applies a built-in [`AccessibilityPreset`].
    pub fn apply_preset(&mut self, preset: AccessibilityPreset) -> bool {
        self.update(|s| match preset {
            AccessibilityPreset::Default => *s = AccessibilitySettings::default(),
            AccessibilityPreset::LowVision => {
                s.ui_scale = 1.5;
                s.high_contrast_ui = true;
                s.subtitles.enabled = true;
                s.subtitles.font_scale = 1.4;
                s.subtitles.background_opacity = 0.9;
            }
            AccessibilityPreset::MotionSensitive => {
                s.screen_shake_factor = 0.0;
                s.reduce_motion = true;
                s.disable_flash_effects = true;
            }
            AccessibilityPreset::FullCaptions => {
                s.subtitles.enabled = true;
                s.subtitles.speaker_labels = true;
                s.subtitles.speaker_colors = true;
                s.subtitles.sound_captions = true;
                s.subtitles.background_opacity = 0.85;
                s.subtitles.duration_multiplier = 1.25;
            }
            AccessibilityPreset::ProtanopiaAssist => {
                s.colorblind = ColorblindSettings {
                    mode: ColorblindMode::Protanopia,
                    operation: ColorFilterOperation::Correct,
                    strength: 1.0,
                };
            }
            AccessibilityPreset::DeuteranopiaAssist => {
                s.colorblind = ColorblindSettings {
                    mode: ColorblindMode::Deuteranopia,
                    operation: ColorFilterOperation::Correct,
                    strength: 1.0,
                };
            }
            AccessibilityPreset::TritanopiaAssist => {
                s.colorblind = ColorblindSettings {
                    mode: ColorblindMode::Tritanopia,
                    operation: ColorFilterOperation::Correct,
                    strength: 1.0,
                };
            }
        })
    }

    /// Convenience accessor returning the active 3×3 linear-RGB colorblind transform matrix.
    #[must_use]
    pub fn colorblind_matrix(&self) -> Mat3 {
        self.settings.colorblind.transform_matrix()
    }

    /// Convenience accessor applying the active colorblind transform to a linear-RGB color.
    #[must_use]
    pub fn apply_color_filter(&self, linear_rgb: Vec3) -> Vec3 {
        self.settings.colorblind.apply(linear_rgb)
    }

    /// Convenience accessor returning the effective UI size in logical pixels.
    #[must_use]
    pub fn scaled_ui_size(&self, logical_px: f32) -> f32 {
        self.settings.scaled_ui_size(logical_px)
    }

    /// Convenience accessor returning the effective screen-shake intensity.
    #[must_use]
    pub fn effective_screen_shake(&self, raw_intensity: f32) -> f32 {
        self.settings.effective_screen_shake(raw_intensity)
    }

    /// Sets the global UI scale factor (clamped to `[MIN_UI_SCALE, MAX_UI_SCALE]`).
    pub fn set_ui_scale(&mut self, scale: f32) -> bool {
        self.update(|s| s.ui_scale = scale)
    }

    /// Sets the screen-shake factor (clamped to `[0.0, 1.0]`).
    pub fn set_screen_shake_factor(&mut self, factor: f32) -> bool {
        self.update(|s| s.screen_shake_factor = factor)
    }

    /// Sets the colorblind mode, operation, and strength.
    pub fn set_colorblind(
        &mut self,
        mode: ColorblindMode,
        operation: ColorFilterOperation,
        strength: f32,
    ) -> bool {
        self.update(|s| {
            s.colorblind = ColorblindSettings {
                mode,
                operation,
                strength,
            };
        })
    }

    /// Sets hold (`false`) vs. toggle (`true`) behavior for a specific action.
    pub fn set_toggle_action(&mut self, action: ToggleAction, toggle: bool) -> bool {
        self.update(|s| s.hold_to_toggle.set_toggle(action, toggle))
    }

    /// Serializes the current settings to pretty-printed JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(&self.settings)
    }

    /// Deserializes settings from JSON and sanitizes all numeric fields.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let settings: AccessibilitySettings = serde_json::from_str(json)?;
        Ok(Self::new(settings))
    }
}

#[inline]
fn sanitize_range(value: f32, min: f32, max: f32, default: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        default
    }
}

#[inline]
fn sanitize_unit(value: f32, default: f32) -> f32 {
    sanitize_range(value, 0.0, 1.0, default)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_vec3_approx(actual: Vec3, expected: Vec3, eps: f32) {
        assert!(
            actual.distance(expected) <= eps,
            "expected {expected:?}, got {actual:?} (dist={})",
            actual.distance(expected)
        );
    }

    fn assert_mat3_approx(actual: Mat3, expected: Mat3, eps: f32) {
        assert_vec3_approx(actual.x_axis, expected.x_axis, eps);
        assert_vec3_approx(actual.y_axis, expected.y_axis, eps);
        assert_vec3_approx(actual.z_axis, expected.z_axis, eps);
    }

    #[test]
    fn rgb_lms_round_trip_is_identity() {
        let product = LMS_TO_RGB * RGB_TO_LMS;
        assert_mat3_approx(product, Mat3::IDENTITY, 1e-4);

        let reverse = RGB_TO_LMS * LMS_TO_RGB;
        assert_mat3_approx(reverse, Mat3::IDENTITY, 1e-4);
    }

    #[test]
    fn colorblind_simulation_preserves_neutral_greys() {
        let modes = [
            ColorblindMode::None,
            ColorblindMode::Protanopia,
            ColorblindMode::Deuteranopia,
            ColorblindMode::Tritanopia,
            ColorblindMode::Achromatopsia,
        ];

        for level in [0.0_f32, 0.25, 0.5, 0.8, 1.0] {
            let grey = Vec3::splat(level);
            for mode in modes {
                let transformed = mode.rgb_simulation_matrix() * grey;
                assert_vec3_approx(transformed, grey, 1e-3);
            }
        }
    }

    #[test]
    fn colorblind_mode_none_and_zero_strength_are_identity() {
        assert_eq!(ColorblindMode::None.rgb_simulation_matrix(), Mat3::IDENTITY);
        assert_eq!(
            ColorblindMode::None.rgb_daltonization_matrix(),
            Mat3::IDENTITY
        );
        assert_eq!(
            ColorblindMode::Achromatopsia.rgb_daltonization_matrix(),
            Mat3::IDENTITY
        );

        for mode in [
            ColorblindMode::Protanopia,
            ColorblindMode::Deuteranopia,
            ColorblindMode::Tritanopia,
        ] {
            assert_eq!(mode.simulation_matrix_with_severity(0.0), Mat3::IDENTITY);
            assert_eq!(mode.daltonization_matrix_with_strength(0.0), Mat3::IDENTITY);
        }
    }

    #[test]
    fn protanopia_and_deuteranopia_collapse_red_green_distinction() {
        let red = Vec3::new(1.0, 0.0, 0.0);
        let green = Vec3::new(0.0, 1.0, 0.0);

        let orig_diff = (red - green).length();

        for mode in [ColorblindMode::Protanopia, ColorblindMode::Deuteranopia] {
            let sim = mode.rgb_simulation_matrix();
            let sim_diff = (sim * red - sim * green).length();
            assert!(
                sim_diff < orig_diff * 0.85,
                "{mode:?} should reduce red/green distance: orig={orig_diff}, sim={sim_diff}"
            );

            // Daltonization should shift the error so channels differ from the raw simulation.
            let daltonized = mode.rgb_daltonization_matrix() * red;
            assert!(
                daltonized.distance(red) > 0.05,
                "{mode:?} daltonization should adjust pure red"
            );
        }
    }

    #[test]
    fn achromatopsia_uses_rec709_luminance() {
        let color = Vec3::new(0.8, 0.4, 0.2);
        let expected_lum = 0.2126 * 0.8 + 0.7152 * 0.4 + 0.0722 * 0.2;
        let out = ColorblindMode::Achromatopsia.rgb_simulation_matrix() * color;
        assert_vec3_approx(out, Vec3::splat(expected_lum), 1e-5);
    }

    #[test]
    fn colorblind_settings_apply_clamps_output() {
        let settings = ColorblindSettings {
            mode: ColorblindMode::Protanopia,
            operation: ColorFilterOperation::Correct,
            strength: 1.0,
        };
        let out = settings.apply(Vec3::new(1.0, 0.1, 0.1));
        assert!(out.min_element() >= 0.0);
        assert!(out.max_element() <= 1.0);
    }

    #[test]
    fn ui_scale_and_subtitle_sanitization() {
        let mut settings = AccessibilitySettings {
            ui_scale: 99.0,
            screen_shake_factor: f32::NAN,
            colorblind: ColorblindSettings {
                mode: ColorblindMode::Deuteranopia,
                operation: ColorFilterOperation::Simulate,
                strength: -2.0,
            },
            subtitles: SubtitlePrefs {
                font_scale: 0.1,
                background_opacity: 5.0,
                max_chars_per_line: 200,
                duration_multiplier: f32::INFINITY,
                ..SubtitlePrefs::default()
            },
            ..AccessibilitySettings::default()
        };
        settings.sanitize();

        assert_eq!(settings.ui_scale, MAX_UI_SCALE);
        assert_eq!(settings.screen_shake_factor, 1.0);
        assert_eq!(settings.colorblind.strength, 0.0);
        assert_eq!(settings.subtitles.font_scale, MIN_SUBTITLE_FONT_SCALE);
        assert_eq!(settings.subtitles.background_opacity, 1.0);
        assert_eq!(
            settings.subtitles.max_chars_per_line,
            MAX_SUBTITLE_CHARS_PER_LINE
        );
        assert_eq!(
            settings.subtitles.duration_multiplier,
            DEFAULT_SUBTITLE_DURATION_MULTIPLIER
        );
    }

    #[test]
    fn subtitle_helpers_scale_size_and_duration() {
        let prefs = SubtitlePrefs {
            font_scale: 1.5,
            duration_multiplier: 1.25,
            ..SubtitlePrefs::default()
        };
        assert!((prefs.effective_font_size(20.0) - 30.0).abs() < 1e-5);
        assert!((prefs.effective_duration(4.0) - 5.0).abs() < 1e-5);
        assert_eq!(prefs.effective_font_size(-5.0), 0.0);
        assert_eq!(prefs.effective_duration(-1.0), 0.0);
    }

    #[test]
    fn screen_shake_respects_factor_and_reduce_motion() {
        let mut mgr = AccessibilityManager::default();
        assert!((mgr.effective_screen_shake(0.8) - 0.8).abs() < 1e-5);

        mgr.set_screen_shake_factor(0.25);
        assert!((mgr.effective_screen_shake(0.8) - 0.2).abs() < 1e-5);
        assert_eq!(mgr.effective_screen_shake(-0.5), 0.0);
        assert_eq!(mgr.effective_screen_shake(f32::NAN), 0.0);

        mgr.update(|s| s.reduce_motion = true);
        assert_eq!(mgr.effective_screen_shake(0.8), 0.0);
    }

    #[test]
    fn hold_to_toggle_flags_and_state_resolution() {
        let mut flags = HoldToToggleFlags::all_hold();
        assert!(!flags.is_toggle(ToggleAction::Crouch));
        assert!(!flags.resolve_active(ToggleAction::Crouch, false, false, false));
        assert!(flags.resolve_active(ToggleAction::Crouch, false, true, true));
        assert!(!flags.resolve_active(ToggleAction::Crouch, true, false, false));

        flags.set_toggle(ToggleAction::Crouch, true);
        assert!(flags.is_toggle(ToggleAction::Crouch));
        // Toggle flips only on press edge, ignores held state.
        assert!(flags.resolve_active(ToggleAction::Crouch, false, true, false));
        assert!(flags.resolve_active(ToggleAction::Crouch, true, false, false));
        assert!(!flags.resolve_active(ToggleAction::Crouch, true, true, true));

        let all_toggled = HoldToToggleFlags::all_toggle();
        assert!(all_toggled.is_toggle(ToggleAction::Sprint));
        assert!(all_toggled.is_toggle(ToggleAction::VoiceChat));
    }

    #[test]
    fn manager_dirty_tracking_and_versioning() {
        let mut mgr = AccessibilityManager::default();
        assert!(!mgr.is_dirty());
        assert_eq!(mgr.version(), 0);

        // No-op update does not bump version or dirty flag.
        assert!(!mgr.set_ui_scale(DEFAULT_UI_SCALE));
        assert!(!mgr.is_dirty());
        assert_eq!(mgr.version(), 0);

        assert!(mgr.set_ui_scale(1.25));
        assert!(mgr.is_dirty());
        assert_eq!(mgr.version(), 1);
        assert!(mgr.take_dirty());
        assert!(!mgr.is_dirty());
        assert!((mgr.scaled_ui_size(16.0) - 20.0).abs() < 1e-5);
    }

    #[test]
    fn presets_and_json_round_trip() {
        let mut mgr = AccessibilityManager::default();
        assert!(mgr.apply_preset(AccessibilityPreset::LowVision));
        assert!(mgr.settings().high_contrast_ui);
        assert_eq!(mgr.settings().ui_scale, 1.5);

        assert!(mgr.apply_preset(AccessibilityPreset::MotionSensitive));
        assert!(mgr.settings().reduce_motion);
        assert!(mgr.settings().disable_flash_effects);
        assert_eq!(mgr.settings().screen_shake_factor, 0.0);

        assert!(mgr.apply_preset(AccessibilityPreset::FullCaptions));
        assert!(mgr.settings().subtitles.sound_captions);

        assert!(mgr.apply_preset(AccessibilityPreset::DeuteranopiaAssist));
        assert_eq!(mgr.settings().colorblind.mode, ColorblindMode::Deuteranopia);
        assert_eq!(
            mgr.settings().colorblind.operation,
            ColorFilterOperation::Correct
        );

        let json = mgr.to_json().expect("serialize accessibility settings");
        let restored = AccessibilityManager::from_json(&json).expect("deserialize settings");
        assert_eq!(restored.settings(), mgr.settings());
        assert_eq!(restored.colorblind_matrix(), mgr.colorblind_matrix());
    }

    #[test]
    fn from_json_sanitizes_out_of_range_values() {
        let mut mgr = AccessibilityManager::default();
        mgr.set_ui_scale(1.0);
        let raw = mgr.to_json().expect("serialize").replace("1.0", "10.0");
        let restored = AccessibilityManager::from_json(&raw).expect("deserialize");
        assert_eq!(restored.settings().ui_scale, MAX_UI_SCALE);
        assert_eq!(restored.settings().screen_shake_factor, 1.0);
    }
}
