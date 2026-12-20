//! Photo mode camera controller with orbit bounds, lens presets, roll tilt, and time-scale pause.
//!
//! Uses a right-handed Y-up coordinate system and `[0, 1]` NDC projection matrices
//! matching [`cairn_scene::camera::FlyCamera`].

use std::f32::consts::{PI, TAU};

use glam::{Mat4, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Configuration bounds and defaults for [`PhotoModeController`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhotoModeConfig {
    /// Minimum allowed orbit distance from the target.
    pub min_radius: f32,
    /// Maximum allowed orbit distance from the target.
    pub max_radius: f32,
    /// Default orbit distance used by [`PhotoModeController::reset_view`].
    pub default_radius: f32,
    /// Minimum allowed pitch angle in radians.
    pub min_pitch_rad: f32,
    /// Maximum allowed pitch angle in radians.
    pub max_pitch_rad: f32,
    /// Minimum allowed vertical field of view in degrees.
    pub min_fov_deg: f32,
    /// Maximum allowed vertical field of view in degrees.
    pub max_fov_deg: f32,
    /// Default vertical field of view in degrees.
    pub default_fov_deg: f32,
    /// Maximum absolute roll tilt angle in degrees.
    pub max_roll_deg: f32,
    /// Near clip plane distance.
    pub near: f32,
    /// Far clip plane distance.
    pub far: f32,
    /// Multiplier applied to [`PhotoModeInput::orbit_delta`].
    pub orbit_sensitivity: f32,
    /// Multiplier applied to [`PhotoModeInput::zoom_delta`].
    pub zoom_sensitivity: f32,
    /// Multiplier applied to [`PhotoModeInput::pan_delta`].
    pub pan_sensitivity: f32,
}

impl Default for PhotoModeConfig {
    fn default() -> Self {
        Self {
            min_radius: 1.0,
            max_radius: 20.0,
            default_radius: 5.0,
            min_pitch_rad: -85.0_f32.to_radians(),
            max_pitch_rad: 85.0_f32.to_radians(),
            min_fov_deg: 15.0,
            max_fov_deg: 110.0,
            default_fov_deg: 55.0,
            max_roll_deg: 45.0,
            near: 0.1,
            far: 500.0,
            orbit_sensitivity: 0.005,
            zoom_sensitivity: 0.75,
            pan_sensitivity: 0.01,
        }
    }
}

impl PhotoModeConfig {
    /// Ensures all min/max intervals and distances are finite and ordered.
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        self.min_radius = finite_or(self.min_radius, 1.0).max(0.05);
        self.max_radius = finite_or(self.max_radius, 20.0).max(self.min_radius);
        self.default_radius = finite_or(self.default_radius, self.min_radius)
            .clamp(self.min_radius, self.max_radius);

        let hard_pitch_limit = 89.0_f32.to_radians();
        self.min_pitch_rad = finite_or(self.min_pitch_rad, -85.0_f32.to_radians())
            .clamp(-hard_pitch_limit, hard_pitch_limit);
        self.max_pitch_rad = finite_or(self.max_pitch_rad, 85.0_f32.to_radians())
            .clamp(self.min_pitch_rad, hard_pitch_limit);

        self.min_fov_deg = finite_or(self.min_fov_deg, 15.0).clamp(1.0, 170.0);
        self.max_fov_deg = finite_or(self.max_fov_deg, 110.0).clamp(self.min_fov_deg, 170.0);
        self.default_fov_deg = finite_or(self.default_fov_deg, 55.0)
            .clamp(self.min_fov_deg, self.max_fov_deg);

        self.max_roll_deg = finite_or(self.max_roll_deg, 45.0).clamp(0.0, 180.0);
        self.near = finite_or(self.near, 0.1).max(0.001);
        self.far = finite_or(self.far, 500.0).max(self.near + 0.1);

        self.orbit_sensitivity = finite_or(self.orbit_sensitivity, 0.005).max(0.0);
        self.zoom_sensitivity = finite_or(self.zoom_sensitivity, 0.75).max(0.0);
        self.pan_sensitivity = finite_or(self.pan_sensitivity, 0.01).max(0.0);
        self
    }
}

/// Standard photographic aperture (f-stop) presets.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AperturePreset {
    F1_4,
    F2_0,
    #[default]
    F2_8,
    F4_0,
    F5_6,
    F8_0,
    F11,
    F16,
}

impl AperturePreset {
    /// All aperture presets ordered from widest (shallowest DoF) to narrowest (deepest DoF).
    pub const ALL: [Self; 8] = [
        Self::F1_4,
        Self::F2_0,
        Self::F2_8,
        Self::F4_0,
        Self::F5_6,
        Self::F8_0,
        Self::F11,
        Self::F16,
    ];

    /// Numeric f-stop value.
    #[must_use]
    pub const fn f_stop(self) -> f32 {
        match self {
            Self::F1_4 => 1.4,
            Self::F2_0 => 2.0,
            Self::F2_8 => 2.8,
            Self::F4_0 => 4.0,
            Self::F5_6 => 5.6,
            Self::F8_0 => 8.0,
            Self::F11 => 11.0,
            Self::F16 => 16.0,
        }
    }

    /// Display label such as `"f/2.8"`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::F1_4 => "f/1.4",
            Self::F2_0 => "f/2.0",
            Self::F2_8 => "f/2.8",
            Self::F4_0 => "f/4.0",
            Self::F5_6 => "f/5.6",
            Self::F8_0 => "f/8.0",
            Self::F11 => "f/11",
            Self::F16 => "f/16",
        }
    }

    /// Normalized depth-of-field blur strength hint in `[0.0, 1.0]`.
    ///
    /// Wider apertures (smaller f-stop) produce stronger background blur.
    #[must_use]
    pub fn dof_blur_factor(self) -> f32 {
        let min_inv = 1.0 / Self::F16.f_stop();
        let max_inv = 1.0 / Self::F1_4.f_stop();
        let inv = 1.0 / self.f_stop();
        ((inv - min_inv) / (max_inv - min_inv)).clamp(0.0, 1.0)
    }

    /// Index of this preset inside [`Self::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::F1_4 => 0,
            Self::F2_0 => 1,
            Self::F2_8 => 2,
            Self::F4_0 => 3,
            Self::F5_6 => 4,
            Self::F8_0 => 5,
            Self::F11 => 6,
            Self::F16 => 7,
        }
    }

    /// Returns the preset stepped by `delta`, clamped to [`Self::ALL`].
    #[must_use]
    pub fn stepped(self, delta: i32) -> Self {
        let max_idx = (Self::ALL.len() - 1) as i32;
        let next_idx = (self.index() as i32 + delta).clamp(0, max_idx) as usize;
        Self::ALL[next_idx]
    }
}

/// Standard photographic exposure compensation (EV) presets.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExposurePreset {
    VeryDark,
    Dark,
    #[default]
    Neutral,
    Bright,
    VeryBright,
}

impl ExposurePreset {
    /// All exposure presets ordered from darkest to brightest.
    pub const ALL: [Self; 5] = [
        Self::VeryDark,
        Self::Dark,
        Self::Neutral,
        Self::Bright,
        Self::VeryBright,
    ];

    /// Exposure compensation value in stops (EV).
    #[must_use]
    pub const fn ev(self) -> f32 {
        match self {
            Self::VeryDark => -2.0,
            Self::Dark => -1.0,
            Self::Neutral => 0.0,
            Self::Bright => 1.0,
            Self::VeryBright => 2.0,
        }
    }

    /// Linear brightness multiplier equal to `2^ev`.
    #[must_use]
    pub fn multiplier(self) -> f32 {
        2.0_f32.powf(self.ev())
    }

    /// Display label such as `"+1.0 EV"`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::VeryDark => "-2.0 EV",
            Self::Dark => "-1.0 EV",
            Self::Neutral => "0.0 EV",
            Self::Bright => "+1.0 EV",
            Self::VeryBright => "+2.0 EV",
        }
    }

    /// Index of this preset inside [`Self::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::VeryDark => 0,
            Self::Dark => 1,
            Self::Neutral => 2,
            Self::Bright => 3,
            Self::VeryBright => 4,
        }
    }

    /// Returns the preset stepped by `delta`, clamped to [`Self::ALL`].
    #[must_use]
    pub fn stepped(self, delta: i32) -> Self {
        let max_idx = (Self::ALL.len() - 1) as i32;
        let next_idx = (self.index() as i32 + delta).clamp(0, max_idx) as usize;
        Self::ALL[next_idx]
    }
}

/// Lens and exposure parameters active during photo mode.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PhotoLensSettings {
    /// Selected aperture preset.
    pub aperture: AperturePreset,
    /// Selected exposure preset.
    pub exposure: ExposurePreset,
    /// Fine-grained exposure bias offset in EV, clamped to `[-4.0, 4.0]`.
    pub exposure_bias_ev: f32,
    /// Focus distance in world units (`>= 0.1`).
    pub focus_distance: f32,
}

impl Default for PhotoLensSettings {
    fn default() -> Self {
        Self {
            aperture: AperturePreset::default(),
            exposure: ExposurePreset::default(),
            exposure_bias_ev: 0.0,
            focus_distance: 5.0,
        }
    }
}

impl PhotoLensSettings {
    /// Combined exposure compensation in stops (`preset + bias`).
    #[must_use]
    pub fn total_ev(&self) -> f32 {
        self.exposure.ev() + self.exposure_bias_ev
    }

    /// Combined linear exposure multiplier (`2^total_ev`).
    #[must_use]
    pub fn exposure_multiplier(&self) -> f32 {
        2.0_f32.powf(self.total_ev())
    }
}

/// World time-scale state managed when entering, toggling, or exiting photo mode.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PhotoTimeState {
    /// Whether world simulation time is currently paused by photo mode.
    pub paused: bool,
    /// Time scale captured before pausing so it can be restored on resume/exit.
    pub saved_time_scale: f32,
    /// Current unpaused time scale (`[0.0, 2.0]`).
    pub time_scale: f32,
}

impl Default for PhotoTimeState {
    fn default() -> Self {
        Self {
            paused: false,
            saved_time_scale: 1.0,
            time_scale: 1.0,
        }
    }
}

impl PhotoTimeState {
    /// Maximum allowed time scale.
    pub const MAX_TIME_SCALE: f32 = 2.0;

    /// Pauses simulation time, remembering the active unpaused time scale.
    pub fn pause(&mut self) {
        if !self.paused {
            self.saved_time_scale = self.time_scale;
            self.paused = true;
        }
    }

    /// Resumes simulation time, restoring the previously saved time scale.
    ///
    /// Returns the restored effective time scale.
    pub fn resume(&mut self) -> f32 {
        if self.paused {
            self.paused = false;
            self.time_scale = self.saved_time_scale;
        }
        self.effective_time_scale()
    }

    /// Toggles between paused and unpaused states.
    ///
    /// Returns `true` if simulation time is now paused.
    pub fn toggle_pause(&mut self) -> bool {
        if self.paused {
            self.resume();
        } else {
            self.pause();
        }
        self.paused
    }

    /// Sets the simulation time scale (clamped to `[0.0, 2.0]`).
    ///
    /// Setting a scale of `0.0` marks time as paused; any positive value unpauses.
    pub fn set_time_scale(&mut self, scale: f32) -> f32 {
        let clamped = finite_or(scale, 1.0).clamp(0.0, Self::MAX_TIME_SCALE);
        if clamped == 0.0 {
            if !self.paused {
                self.saved_time_scale = self.time_scale;
            }
            self.paused = true;
        } else {
            self.paused = false;
            self.time_scale = clamped;
            self.saved_time_scale = clamped;
        }
        self.effective_time_scale()
    }

    /// Effective time scale to apply to the simulation (`0.0` when paused).
    #[must_use]
    pub const fn effective_time_scale(&self) -> f32 {
        if self.paused {
            0.0
        } else {
            self.time_scale
        }
    }
}

/// Per-frame user input deltas for [`PhotoModeController::apply_input`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PhotoModeInput {
    /// Horizontal (`x` = yaw) and vertical (`y` = pitch) orbit input deltas.
    pub orbit_delta: Vec2,
    /// Zoom delta (positive zooms out, negative zooms in).
    pub zoom_delta: f32,
    /// Field-of-view delta in degrees.
    pub fov_delta_deg: f32,
    /// Roll tilt delta in degrees.
    pub roll_delta_deg: f32,
    /// Target pan delta in camera-local `(right, up)` space.
    pub pan_delta: Vec2,
}

/// Orbiting photo mode camera controller with lens presets and time-scale pause.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhotoModeController {
    /// Whether photo mode is currently active.
    pub active: bool,
    /// Bounds and sensitivity configuration.
    pub config: PhotoModeConfig,
    /// World-space anchor point captured when entering photo mode.
    pub anchor: Vec3,
    /// Current orbit target (starts at `anchor` and shifts with panning).
    pub target: Vec3,
    /// Current orbit radius around `target`, clamped to config bounds.
    pub orbit_radius: f32,
    /// Orbit yaw angle in radians, wrapped to `[-PI, PI]`.
    pub yaw_rad: f32,
    /// Orbit pitch angle in radians, clamped to config bounds.
    pub pitch_rad: f32,
    /// Vertical field of view in degrees, clamped to config bounds.
    pub fov_deg: f32,
    /// Camera roll tilt around the forward axis in degrees.
    pub roll_deg: f32,
    /// Aperture, exposure, and focus settings.
    pub lens: PhotoLensSettings,
    /// World time-scale pause state.
    pub time: PhotoTimeState,
}

impl Default for PhotoModeController {
    fn default() -> Self {
        Self::new(PhotoModeConfig::default())
    }
}

impl PhotoModeController {
    /// Creates an inactive photo mode controller with the provided configuration.
    #[must_use]
    pub fn new(config: PhotoModeConfig) -> Self {
        let config = config.sanitized();
        let default_radius = config.default_radius;
        let default_fov = config.default_fov_deg;
        Self {
            active: false,
            config,
            anchor: Vec3::ZERO,
            target: Vec3::ZERO,
            orbit_radius: default_radius,
            yaw_rad: 0.0,
            pitch_rad: 0.0,
            fov_deg: default_fov,
            roll_deg: 0.0,
            lens: PhotoLensSettings {
                focus_distance: default_radius,
                ..PhotoLensSettings::default()
            },
            time: PhotoTimeState::default(),
        }
    }

    /// Enters photo mode orbiting `anchor` and pauses world time.
    ///
    /// `current_time_scale` is saved so [`Self::exit`] can restore it cleanly.
    pub fn enter(
        &mut self,
        anchor: Vec3,
        initial_yaw_rad: f32,
        initial_pitch_rad: f32,
        initial_radius: f32,
        current_time_scale: f32,
    ) {
        let safe_anchor = if anchor.is_finite() {
            anchor
        } else {
            Vec3::ZERO
        };
        self.active = true;
        self.anchor = safe_anchor;
        self.target = safe_anchor;
        self.set_yaw_rad(initial_yaw_rad);
        self.set_pitch_rad(initial_pitch_rad);
        self.set_orbit_radius(initial_radius);
        self.roll_deg = 0.0;
        self.lens.focus_distance = self.orbit_radius.max(0.1);

        let saved = finite_or(current_time_scale, 1.0).clamp(0.0, PhotoTimeState::MAX_TIME_SCALE);
        self.time.time_scale = saved;
        self.time.saved_time_scale = saved;
        self.time.paused = true;
    }

    /// Exits photo mode, resumes simulation time, and returns the restored time scale.
    pub fn exit(&mut self) -> f32 {
        self.active = false;
        self.time.resume()
    }

    /// Resets the camera target, roll tilt, radius, and FOV to configured defaults.
    pub fn reset_view(&mut self) {
        self.target = self.anchor;
        self.orbit_radius = self.config.default_radius;
        self.fov_deg = self.config.default_fov_deg;
        self.roll_deg = 0.0;
        self.lens.focus_distance = self.orbit_radius.max(0.1);
    }

    /// Sets and clamps the orbit radius, returning the clamped value.
    pub fn set_orbit_radius(&mut self, radius: f32) -> f32 {
        let clamped = finite_or(radius, self.orbit_radius)
            .clamp(self.config.min_radius, self.config.max_radius);
        self.orbit_radius = clamped;
        clamped
    }

    /// Sets the yaw angle in radians, wrapping to `[-PI, PI]`.
    pub fn set_yaw_rad(&mut self, yaw_rad: f32) -> f32 {
        let wrapped = wrap_angle_pi(finite_or(yaw_rad, self.yaw_rad));
        self.yaw_rad = wrapped;
        wrapped
    }

    /// Sets and clamps the pitch angle in radians, returning the clamped value.
    pub fn set_pitch_rad(&mut self, pitch_rad: f32) -> f32 {
        let clamped = finite_or(pitch_rad, self.pitch_rad)
            .clamp(self.config.min_pitch_rad, self.config.max_pitch_rad);
        self.pitch_rad = clamped;
        clamped
    }

    /// Sets and clamps the vertical FOV in degrees, returning the clamped value.
    pub fn set_fov_deg(&mut self, fov_deg: f32) -> f32 {
        let clamped =
            finite_or(fov_deg, self.fov_deg).clamp(self.config.min_fov_deg, self.config.max_fov_deg);
        self.fov_deg = clamped;
        clamped
    }

    /// Sets and clamps the roll tilt angle in degrees, returning the clamped value.
    pub fn set_roll_deg(&mut self, roll_deg: f32) -> f32 {
        let max_roll = self.config.max_roll_deg;
        let clamped = finite_or(roll_deg, self.roll_deg).clamp(-max_roll, max_roll);
        self.roll_deg = clamped;
        clamped
    }

    /// Selects an aperture preset.
    pub fn set_aperture(&mut self, preset: AperturePreset) {
        self.lens.aperture = preset;
    }

    /// Steps the active aperture preset by `delta` (clamped).
    pub fn cycle_aperture(&mut self, delta: i32) -> AperturePreset {
        self.lens.aperture = self.lens.aperture.stepped(delta);
        self.lens.aperture
    }

    /// Selects an exposure preset.
    pub fn set_exposure(&mut self, preset: ExposurePreset) {
        self.lens.exposure = preset;
    }

    /// Steps the active exposure preset by `delta` (clamped).
    pub fn cycle_exposure(&mut self, delta: i32) -> ExposurePreset {
        self.lens.exposure = self.lens.exposure.stepped(delta);
        self.lens.exposure
    }

    /// Sets fine exposure bias in EV, clamped to `[-4.0, 4.0]`.
    pub fn set_exposure_bias_ev(&mut self, bias_ev: f32) -> f32 {
        let clamped = finite_or(bias_ev, self.lens.exposure_bias_ev).clamp(-4.0, 4.0);
        self.lens.exposure_bias_ev = clamped;
        clamped
    }

    /// Sets focus distance in world units (`>= 0.1`).
    pub fn set_focus_distance(&mut self, distance: f32) -> f32 {
        let clamped = finite_or(distance, self.lens.focus_distance).max(0.1);
        self.lens.focus_distance = clamped;
        clamped
    }

    /// Applies user input deltas to the camera. Does nothing if photo mode is inactive.
    pub fn apply_input(&mut self, input: PhotoModeInput) {
        if !self.active {
            return;
        }

        if input.orbit_delta.is_finite() {
            self.set_yaw_rad(self.yaw_rad + input.orbit_delta.x * self.config.orbit_sensitivity);
            self.set_pitch_rad(self.pitch_rad + input.orbit_delta.y * self.config.orbit_sensitivity);
        }

        if input.zoom_delta.is_finite() && input.zoom_delta != 0.0 {
            self.set_orbit_radius(self.orbit_radius + input.zoom_delta * self.config.zoom_sensitivity);
        }

        if input.fov_delta_deg.is_finite() && input.fov_delta_deg != 0.0 {
            self.set_fov_deg(self.fov_deg + input.fov_delta_deg);
        }

        if input.roll_delta_deg.is_finite() && input.roll_delta_deg != 0.0 {
            self.set_roll_deg(self.roll_deg + input.roll_delta_deg);
        }

        if input.pan_delta.is_finite() && input.pan_delta.length_squared() > 0.0 {
            let right = self.right();
            let up = self.up();
            let scale = self.config.pan_sensitivity * self.orbit_radius;
            self.target += (right * input.pan_delta.x + up * input.pan_delta.y) * scale;
        }
    }

    /// World-space camera position computed from target, orbit angles, and radius.
    #[must_use]
    pub fn camera_position(&self) -> Vec3 {
        let (sin_yaw, cos_yaw) = self.yaw_rad.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch_rad.sin_cos();
        let offset = Vec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw)
            * self.orbit_radius;
        self.target + offset
    }

    /// Unit vector pointing from the camera toward [`Self::target`].
    #[must_use]
    pub fn forward(&self) -> Vec3 {
        (self.target - self.camera_position()).normalize_or(Vec3::NEG_Z)
    }

    /// Unit up vector rotated by [`Self::roll_deg`] around [`Self::forward`].
    #[must_use]
    pub fn up(&self) -> Vec3 {
        let fwd = self.forward();
        let base_right = fwd.cross(Vec3::Y).normalize_or(Vec3::X);
        let base_up = base_right.cross(fwd).normalize_or(Vec3::Y);
        let roll_quat = Quat::from_axis_angle(fwd, self.roll_deg.to_radians());
        (roll_quat * base_up).normalize_or(Vec3::Y)
    }

    /// Unit right vector perpendicular to [`Self::forward`] and [`Self::up`].
    #[must_use]
    pub fn right(&self) -> Vec3 {
        self.forward().cross(self.up()).normalize_or(Vec3::X)
    }

    /// Right-handed view matrix.
    #[must_use]
    pub fn view_matrix(&self) -> Mat4 {
        Mat4::look_at_rh(self.camera_position(), self.target, self.up())
    }

    /// Right-handed perspective projection matrix using Z in `[0, 1]`.
    #[must_use]
    pub fn projection_matrix(&self, aspect: f32) -> Mat4 {
        let safe_aspect = finite_or(aspect, 16.0 / 9.0).max(1e-4);
        Mat4::perspective_rh(
            self.fov_deg.to_radians(),
            safe_aspect,
            self.config.near,
            self.config.far,
        )
    }

    /// Combined view-projection matrix.
    #[must_use]
    pub fn view_projection_matrix(&self, aspect: f32) -> Mat4 {
        self.projection_matrix(aspect) * self.view_matrix()
    }

    /// Effective simulation time scale (`0.0` when paused while active).
    #[must_use]
    pub const fn effective_time_scale(&self) -> f32 {
        self.time.effective_time_scale()
    }

    /// Serializes controller state to JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Deserializes controller state from JSON.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        fallback
    }
}

fn wrap_angle_pi(angle: f32) -> f32 {
    let wrapped = (angle + PI).rem_euclid(TAU) - PI;
    if wrapped == -PI && angle > 0.0 {
        PI
    } else {
        wrapped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orbit_radius_is_clamped_and_nan_safe() {
        let mut ctrl = PhotoModeController::default();
        assert_eq!(ctrl.set_orbit_radius(0.1), ctrl.config.min_radius);
        assert_eq!(ctrl.set_orbit_radius(999.0), ctrl.config.max_radius);
        assert_eq!(ctrl.set_orbit_radius(7.5), 7.5);
        assert_eq!(ctrl.set_orbit_radius(f32::NAN), 7.5);
        assert_eq!(ctrl.set_orbit_radius(f32::INFINITY), 7.5);
    }

    #[test]
    fn yaw_wraps_and_pitch_clamps() {
        let mut ctrl = PhotoModeController::default();
        let yaw = ctrl.set_yaw_rad(3.0 * PI);
        assert!((-PI..=PI).contains(&yaw));
        assert!((yaw.abs() - PI).abs() < 1e-5);

        assert_eq!(ctrl.set_pitch_rad(-10.0), ctrl.config.min_pitch_rad);
        assert_eq!(ctrl.set_pitch_rad(10.0), ctrl.config.max_pitch_rad);
        assert!((ctrl.set_pitch_rad(0.25) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn fov_and_roll_tilt_are_clamped() {
        let mut ctrl = PhotoModeController::default();
        assert_eq!(ctrl.set_fov_deg(1.0), ctrl.config.min_fov_deg);
        assert_eq!(ctrl.set_fov_deg(250.0), ctrl.config.max_fov_deg);
        assert_eq!(ctrl.set_fov_deg(f32::NAN), ctrl.config.max_fov_deg);

        assert_eq!(ctrl.set_roll_deg(-90.0), -ctrl.config.max_roll_deg);
        assert_eq!(ctrl.set_roll_deg(90.0), ctrl.config.max_roll_deg);
        assert_eq!(ctrl.set_roll_deg(15.0), 15.0);
        assert_eq!(ctrl.set_roll_deg(f32::INFINITY), 15.0);
    }

    #[test]
    fn roll_tilt_rotates_up_vector_orthonormally() {
        let mut ctrl = PhotoModeController::default();
        ctrl.enter(Vec3::new(1.0, 2.0, 3.0), 0.0, 0.0, 6.0, 1.0);
        let unrolled_up = ctrl.up();
        assert!((unrolled_up - Vec3::Y).length() < 1e-5);

        ctrl.set_roll_deg(30.0);
        let fwd = ctrl.forward();
        let up = ctrl.up();
        let right = ctrl.right();

        assert!((up.length() - 1.0).abs() < 1e-5);
        assert!((fwd.dot(up)).abs() < 1e-5);
        assert!((fwd.dot(right)).abs() < 1e-5);
        assert!((up.dot(right)).abs() < 1e-5);
        assert!((up.dot(Vec3::Y) - 30.0_f32.to_radians().cos()).abs() < 1e-5);
    }

    #[test]
    fn aperture_and_exposure_presets_step_and_compute_values() {
        let mut ctrl = PhotoModeController::default();
        ctrl.set_aperture(AperturePreset::F1_4);
        assert!((ctrl.lens.aperture.f_stop() - 1.4).abs() < 1e-5);
        assert!((ctrl.lens.aperture.dof_blur_factor() - 1.0).abs() < 1e-5);
        assert_eq!(ctrl.cycle_aperture(-5), AperturePreset::F1_4);
        assert_eq!(ctrl.cycle_aperture(100), AperturePreset::F16);
        assert!(ctrl.lens.aperture.dof_blur_factor().abs() < 1e-5);

        ctrl.set_exposure(ExposurePreset::Bright);
        assert!((ctrl.lens.exposure.ev() - 1.0).abs() < 1e-5);
        assert!((ctrl.lens.exposure.multiplier() - 2.0).abs() < 1e-5);
        ctrl.set_exposure_bias_ev(1.0);
        assert!((ctrl.lens.total_ev() - 2.0).abs() < 1e-5);
        assert!((ctrl.lens.exposure_multiplier() - 4.0).abs() < 1e-5);
        assert_eq!(ctrl.cycle_exposure(-10), ExposurePreset::VeryDark);
        assert_eq!(ctrl.cycle_exposure(10), ExposurePreset::VeryBright);
    }

    #[test]
    fn time_scale_pauses_on_enter_and_restores_on_exit() {
        let mut ctrl = PhotoModeController::default();
        assert_eq!(ctrl.effective_time_scale(), 1.0);

        ctrl.enter(Vec3::ZERO, 0.0, 0.0, 5.0, 0.5);
        assert!(ctrl.active);
        assert!(ctrl.time.paused);
        assert_eq!(ctrl.effective_time_scale(), 0.0);

        assert!(!ctrl.time.toggle_pause());
        assert_eq!(ctrl.effective_time_scale(), 0.5);

        assert!(ctrl.time.toggle_pause());
        assert_eq!(ctrl.effective_time_scale(), 0.0);

        let restored = ctrl.exit();
        assert!(!ctrl.active);
        assert_eq!(restored, 0.5);
        assert_eq!(ctrl.effective_time_scale(), 0.5);
    }

    #[test]
    fn time_scale_setter_clamps_and_updates_paused_flag() {
        let mut time = PhotoTimeState::default();
        assert_eq!(time.set_time_scale(5.0), PhotoTimeState::MAX_TIME_SCALE);
        assert!(!time.paused);

        assert_eq!(time.set_time_scale(0.0), 0.0);
        assert!(time.paused);

        assert_eq!(time.resume(), PhotoTimeState::MAX_TIME_SCALE);
        assert!(!time.paused);
    }

    #[test]
    fn apply_input_ignored_when_inactive_and_moves_when_active() {
        let mut ctrl = PhotoModeController::default();
        let input = PhotoModeInput {
            orbit_delta: Vec2::new(100.0, 40.0),
            zoom_delta: 4.0,
            fov_delta_deg: 10.0,
            roll_delta_deg: 12.0,
            pan_delta: Vec2::new(5.0, -3.0),
        };

        ctrl.apply_input(input);
        assert_eq!(ctrl.orbit_radius, ctrl.config.default_radius);
        assert_eq!(ctrl.roll_deg, 0.0);
        assert_eq!(ctrl.target, Vec3::ZERO);

        ctrl.enter(Vec3::ZERO, 0.0, 0.0, 5.0, 1.0);
        ctrl.apply_input(input);
        assert!(ctrl.yaw_rad > 0.0);
        assert!(ctrl.pitch_rad > 0.0);
        assert!(ctrl.orbit_radius > 5.0);
        assert_eq!(ctrl.fov_deg, ctrl.config.default_fov_deg + 10.0);
        assert_eq!(ctrl.roll_deg, 12.0);
        assert_ne!(ctrl.target, Vec3::ZERO);
    }

    #[test]
    fn camera_matrices_and_orbit_distance_are_valid() {
        let mut ctrl = PhotoModeController::default();
        ctrl.enter(Vec3::new(2.0, 1.0, -3.0), 0.7, 0.3, 8.0, 1.0);
        ctrl.set_roll_deg(-15.0);

        let dist = (ctrl.camera_position() - ctrl.target).length();
        assert!((dist - 8.0).abs() < 1e-4);

        let view = ctrl.view_matrix();
        let proj = ctrl.projection_matrix(16.0 / 9.0);
        let vp = ctrl.view_projection_matrix(16.0 / 9.0);

        assert!(view.is_finite());
        assert!(proj.is_finite());
        assert!(vp.is_finite());
    }

    #[test]
    fn reset_view_restores_anchor_and_defaults() {
        let mut ctrl = PhotoModeController::default();
        let anchor = Vec3::new(4.0, 2.0, -1.0);
        ctrl.enter(anchor, 0.5, 0.2, 12.0, 1.0);
        ctrl.target += Vec3::new(3.0, -1.0, 2.0);
        ctrl.set_fov_deg(90.0);
        ctrl.set_roll_deg(25.0);

        ctrl.reset_view();
        assert_eq!(ctrl.target, anchor);
        assert_eq!(ctrl.orbit_radius, ctrl.config.default_radius);
        assert_eq!(ctrl.fov_deg, ctrl.config.default_fov_deg);
        assert_eq!(ctrl.roll_deg, 0.0);
    }

    #[test]
    fn config_sanitized_orders_inverted_bounds() {
        let config = PhotoModeConfig {
            min_radius: 10.0,
            max_radius: 2.0,
            default_radius: 99.0,
            min_pitch_rad: 1.0,
            max_pitch_rad: -1.0,
            min_fov_deg: 80.0,
            max_fov_deg: 30.0,
            default_fov_deg: 5.0,
            max_roll_deg: -10.0,
            near: -1.0,
            far: 0.0,
            ..PhotoModeConfig::default()
        }
        .sanitized();

        assert!(config.max_radius >= config.min_radius);
        assert!(config.max_pitch_rad >= config.min_pitch_rad);
        assert!(config.max_fov_deg >= config.min_fov_deg);
        assert!(config.max_roll_deg >= 0.0);
        assert!(config.far > config.near);
    }

    #[test]
    fn serde_json_roundtrip_preserves_state() {
        let mut ctrl = PhotoModeController::default();
        ctrl.enter(Vec3::new(1.0, 2.0, 3.0), -0.4, 0.2, 6.5, 0.75);
        ctrl.set_fov_deg(42.0);
        ctrl.set_roll_deg(-12.5);
        ctrl.set_aperture(AperturePreset::F5_6);
        ctrl.set_exposure(ExposurePreset::Dark);
        ctrl.set_exposure_bias_ev(0.25);

        let json = ctrl.to_json().expect("serialize photo mode controller");
        let restored = PhotoModeController::from_json(&json).expect("deserialize controller");
        assert_eq!(restored, ctrl);
    }
}
