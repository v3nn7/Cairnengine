//! Gamepad input state with analog stick radial deadzone curves and button edge tracking.

use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Standard gamepad buttons mapped to a compact bitmask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub enum GamepadButton {
    South = 0,
    East = 1,
    West = 2,
    North = 3,
    LeftBumper = 4,
    RightBumper = 5,
    LeftTrigger = 6,
    RightTrigger = 7,
    Select = 8,
    Start = 9,
    LeftStick = 10,
    RightStick = 11,
    DPadUp = 12,
    DPadDown = 13,
    DPadLeft = 14,
    DPadRight = 15,
    Guide = 16,
}

impl GamepadButton {
    /// All standard buttons in enum order.
    pub const ALL: [GamepadButton; 17] = [
        Self::South,
        Self::East,
        Self::West,
        Self::North,
        Self::LeftBumper,
        Self::RightBumper,
        Self::LeftTrigger,
        Self::RightTrigger,
        Self::Select,
        Self::Start,
        Self::LeftStick,
        Self::RightStick,
        Self::DPadUp,
        Self::DPadDown,
        Self::DPadLeft,
        Self::DPadRight,
        Self::Guide,
    ];

    /// Bitmask value corresponding to this button.
    #[inline]
    pub const fn bit(self) -> u32 {
        1u32 << (self as u8)
    }
}

/// Radial deadzone and response curve settings for an analog stick.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DeadzoneConfig {
    /// Magnitudes at or below `inner` map to zero (clamped to `[0.0, 1.0)`).
    pub inner: f32,
    /// Magnitudes at or above `outer` saturate to `1.0` (clamped to `(inner, 1.0]`).
    pub outer: f32,
    /// Response curve exponent applied after rescaling (`1.0` = linear, `> 1.0` = finer center control).
    pub curve: f32,
}

impl Default for DeadzoneConfig {
    fn default() -> Self {
        Self {
            inner: 0.15,
            outer: 1.0,
            curve: 1.0,
        }
    }
}

impl DeadzoneConfig {
    pub const fn new(inner: f32, outer: f32, curve: f32) -> Self {
        Self {
            inner,
            outer,
            curve,
        }
    }

    /// Applies this radial deadzone and curve configuration to a raw stick vector.
    #[inline]
    pub fn apply(self, raw: Vec2) -> Vec2 {
        apply_radial_deadzone(raw, self.inner, self.outer, self.curve)
    }
}

/// Applies a radial deadzone, outer saturation, and power response curve to a 2D analog stick.
///
/// Non-finite inputs return `Vec2::ZERO`. Magnitudes `<= inner` return `Vec2::ZERO`.
/// Magnitudes in `(inner, outer)` are rescaled to `(0, 1)` and raised to `curve`
/// (clamped to a positive value), preserving stick direction. Magnitudes `>= outer`
/// are normalized to length `1.0`.
pub fn apply_radial_deadzone(raw: Vec2, inner: f32, outer: f32, curve: f32) -> Vec2 {
    if !raw.is_finite() {
        return Vec2::ZERO;
    }

    let inner = if inner.is_finite() {
        inner.clamp(0.0, 0.999)
    } else {
        0.0
    };
    let outer = if outer.is_finite() {
        outer.clamp(inner + 1e-4, 1.0)
    } else {
        1.0
    };
    let curve = if curve.is_finite() && curve > 0.0 {
        curve
    } else {
        1.0
    };

    let mag = raw.length();
    if mag <= inner || mag <= f32::EPSILON {
        return Vec2::ZERO;
    }

    let dir = raw / mag;
    if mag >= outer {
        return dir;
    }

    let normalized = ((mag - inner) / (outer - inner)).clamp(0.0, 1.0);
    let curved = if (curve - 1.0).abs() <= f32::EPSILON {
        normalized
    } else {
        normalized.powf(curve)
    };
    dir * curved
}

/// Per-frame gamepad state tracking buttons with edge detection and dual analog sticks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GamepadState {
    pub connected: bool,
    pub deadzone: DeadzoneConfig,
    /// Raw left analog stick input prior to deadzone filtering.
    pub left_stick_raw: Vec2,
    /// Raw right analog stick input prior to deadzone filtering.
    pub right_stick_raw: Vec2,
    /// Analog left trigger value in `[0.0, 1.0]`.
    pub left_trigger: f32,
    /// Analog right trigger value in `[0.0, 1.0]`.
    pub right_trigger: f32,
    current_buttons: u32,
    previous_buttons: u32,
}

impl Default for GamepadState {
    fn default() -> Self {
        Self {
            connected: false,
            deadzone: DeadzoneConfig::default(),
            left_stick_raw: Vec2::ZERO,
            right_stick_raw: Vec2::ZERO,
            left_trigger: 0.0,
            right_trigger: 0.0,
            current_buttons: 0,
            previous_buttons: 0,
        }
    }
}

impl GamepadState {
    /// Creates a new disconnected gamepad state with default radial deadzone settings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a new gamepad state with a custom deadzone configuration.
    pub fn with_deadzone(deadzone: DeadzoneConfig) -> Self {
        Self {
            deadzone,
            ..Self::default()
        }
    }

    /// Advances button edge tracking for a new frame.
    ///
    /// Call once at the beginning of each frame before applying new button events.
    #[inline]
    pub fn begin_frame(&mut self) {
        self.previous_buttons = self.current_buttons;
    }

    /// Clears all button and analog state while preserving `connected` and `deadzone`.
    pub fn clear_inputs(&mut self) {
        self.current_buttons = 0;
        self.previous_buttons = 0;
        self.left_stick_raw = Vec2::ZERO;
        self.right_stick_raw = Vec2::ZERO;
        self.left_trigger = 0.0;
        self.right_trigger = 0.0;
    }

    /// Resets the state completely, including disconnecting the gamepad.
    pub fn reset(&mut self) {
        self.connected = false;
        self.clear_inputs();
    }

    /// Sets the pressed state of a single button for the current frame.
    #[inline]
    pub fn set_button(&mut self, button: GamepadButton, pressed: bool) {
        let mask = button.bit();
        if pressed {
            self.current_buttons |= mask;
        } else {
            self.current_buttons &= !mask;
        }
    }

    /// Sets the raw left analog stick vector.
    #[inline]
    pub fn set_left_stick(&mut self, value: Vec2) {
        self.left_stick_raw = if value.is_finite() {
            value.clamp_length_max(1.0)
        } else {
            Vec2::ZERO
        };
    }

    /// Sets the raw right analog stick vector.
    #[inline]
    pub fn set_right_stick(&mut self, value: Vec2) {
        self.right_stick_raw = if value.is_finite() {
            value.clamp_length_max(1.0)
        } else {
            Vec2::ZERO
        };
    }

    /// Sets the analog left trigger value, clamped to `[0.0, 1.0]`.
    #[inline]
    pub fn set_left_trigger(&mut self, value: f32) {
        self.left_trigger = if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    /// Sets the analog right trigger value, clamped to `[0.0, 1.0]`.
    #[inline]
    pub fn set_right_trigger(&mut self, value: f32) {
        self.right_trigger = if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    /// Returns the left analog stick after applying the radial deadzone curve.
    #[inline]
    pub fn left_stick(&self) -> Vec2 {
        self.deadzone.apply(self.left_stick_raw)
    }

    /// Returns the right analog stick after applying the radial deadzone curve.
    #[inline]
    pub fn right_stick(&self) -> Vec2 {
        self.deadzone.apply(self.right_stick_raw)
    }

    /// Returns `true` if `button` is currently held down.
    #[inline]
    pub fn pressed(&self, button: GamepadButton) -> bool {
        (self.current_buttons & button.bit()) != 0
    }

    /// Returns `true` if `button` transitioned from released to pressed this frame.
    #[inline]
    pub fn just_pressed(&self, button: GamepadButton) -> bool {
        let mask = button.bit();
        (self.current_buttons & mask) != 0 && (self.previous_buttons & mask) == 0
    }

    /// Returns `true` if `button` transitioned from pressed to released this frame.
    #[inline]
    pub fn just_released(&self, button: GamepadButton) -> bool {
        let mask = button.bit();
        (self.current_buttons & mask) == 0 && (self.previous_buttons & mask) != 0
    }

    /// Returns all currently pressed buttons in enum order.
    pub fn pressed_buttons(&self) -> Vec<GamepadButton> {
        GamepadButton::ALL
            .into_iter()
            .filter(|&b| self.pressed(b))
            .collect()
    }

    /// Returns all buttons pressed this frame in enum order.
    pub fn just_pressed_buttons(&self) -> Vec<GamepadButton> {
        GamepadButton::ALL
            .into_iter()
            .filter(|&b| self.just_pressed(b))
            .collect()
    }

    /// Returns all buttons released this frame in enum order.
    pub fn just_released_buttons(&self) -> Vec<GamepadButton> {
        GamepadButton::ALL
            .into_iter()
            .filter(|&b| self.just_released(b))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-4;

    #[test]
    fn button_edge_tracking_across_frames() {
        let mut pad = GamepadState::new();
        pad.connected = true;

        assert!(!pad.pressed(GamepadButton::South));
        assert!(!pad.just_pressed(GamepadButton::South));
        assert!(!pad.just_released(GamepadButton::South));

        // Frame 1: press South and Start.
        pad.begin_frame();
        pad.set_button(GamepadButton::South, true);
        pad.set_button(GamepadButton::Start, true);

        assert!(pad.pressed(GamepadButton::South));
        assert!(pad.just_pressed(GamepadButton::South));
        assert!(!pad.just_released(GamepadButton::South));
        assert_eq!(
            pad.just_pressed_buttons(),
            vec![GamepadButton::South, GamepadButton::Start]
        );

        // Frame 2: hold South, release Start.
        pad.begin_frame();
        pad.set_button(GamepadButton::Start, false);

        assert!(pad.pressed(GamepadButton::South));
        assert!(!pad.just_pressed(GamepadButton::South));
        assert!(!pad.just_released(GamepadButton::South));

        assert!(!pad.pressed(GamepadButton::Start));
        assert!(!pad.just_pressed(GamepadButton::Start));
        assert!(pad.just_released(GamepadButton::Start));
        assert_eq!(pad.pressed_buttons(), vec![GamepadButton::South]);
        assert_eq!(pad.just_released_buttons(), vec![GamepadButton::Start]);

        // Frame 3: South remains held, Start stays released.
        pad.begin_frame();
        assert!(!pad.just_pressed(GamepadButton::South));
        assert!(!pad.just_released(GamepadButton::Start));
        assert!(pad.just_pressed_buttons().is_empty());
        assert!(pad.just_released_buttons().is_empty());
    }

    #[test]
    fn radial_deadzone_filters_inner_and_rescales_linearly() {
        let inner = 0.2;
        let outer = 1.0;

        assert_eq!(
            apply_radial_deadzone(Vec2::new(0.1, 0.1), inner, outer, 1.0),
            Vec2::ZERO
        );
        assert_eq!(
            apply_radial_deadzone(Vec2::new(0.2, 0.0), inner, outer, 1.0),
            Vec2::ZERO
        );

        // Midpoint between 0.2 and 1.0 is 0.6 -> rescaled magnitude 0.5.
        let mid = apply_radial_deadzone(Vec2::new(0.6, 0.0), inner, outer, 1.0);
        assert!((mid.x - 0.5).abs() < EPS);
        assert!(mid.y.abs() < EPS);

        // Diagonal preserves direction and saturates to unit length.
        let diag = Vec2::new(1.5, 1.5);
        let saturated = apply_radial_deadzone(diag, inner, outer, 1.0);
        assert!((saturated.length() - 1.0).abs() < EPS);
        assert!((saturated.x - saturated.y).abs() < EPS);
    }

    #[test]
    fn radial_deadzone_applies_curve_and_outer_saturation() {
        let inner = 0.1;
        let outer = 0.9;
        let curve = 2.0;

        // Midpoint 0.5 -> normalized 0.5 -> quadratic curve 0.25.
        let curved = apply_radial_deadzone(Vec2::new(0.0, 0.5), inner, outer, curve);
        assert!(curved.x.abs() < EPS);
        assert!((curved.y - 0.25).abs() < EPS);

        // Above outer threshold clamps to unit length.
        let clamped = apply_radial_deadzone(Vec2::new(0.0, -0.95), inner, outer, curve);
        assert!(clamped.x.abs() < EPS);
        assert!((clamped.y + 1.0).abs() < EPS);
    }

    #[test]
    fn radial_deadzone_handles_non_finite_and_invalid_params() {
        assert_eq!(
            apply_radial_deadzone(Vec2::new(f32::NAN, 0.5), 0.15, 1.0, 1.0),
            Vec2::ZERO
        );
        assert_eq!(
            apply_radial_deadzone(Vec2::new(f32::INFINITY, 0.0), 0.15, 1.0, 1.0),
            Vec2::ZERO
        );

        let fallback = apply_radial_deadzone(Vec2::new(0.5, 0.0), f32::NAN, f32::NAN, -2.0);
        assert!((fallback.x - 0.5).abs() < EPS);
        assert!(fallback.y.abs() < EPS);
    }

    #[test]
    fn sticks_triggers_and_reset_work() {
        let mut pad = GamepadState::with_deadzone(DeadzoneConfig::new(0.2, 1.0, 1.0));
        pad.connected = true;
        pad.set_left_stick(Vec2::new(0.1, 0.1));
        pad.set_right_stick(Vec2::new(0.6, 0.0));
        pad.set_left_trigger(1.4);
        pad.set_right_trigger(-0.2);

        assert_eq!(pad.left_stick(), Vec2::ZERO);
        assert!((pad.right_stick().x - 0.5).abs() < EPS);
        assert!((pad.left_trigger - 1.0).abs() < EPS);
        assert_eq!(pad.right_trigger, 0.0);

        // Oversized stick inputs are clamped in raw storage.
        pad.set_left_stick(Vec2::new(3.0, 4.0));
        assert!((pad.left_stick_raw.length() - 1.0).abs() < EPS);

        pad.set_button(GamepadButton::West, true);
        pad.reset();
        assert!(!pad.connected);
        assert!(!pad.pressed(GamepadButton::West));
        assert_eq!(pad.left_stick_raw, Vec2::ZERO);
        assert_eq!(pad.right_stick_raw, Vec2::ZERO);
        assert_eq!(pad.left_trigger, 0.0);
        assert_eq!(pad.right_trigger, 0.0);
    }

    #[test]
    fn serde_roundtrip_preserves_state() {
        let mut pad = GamepadState::with_deadzone(DeadzoneConfig::new(0.15, 0.95, 1.5));
        pad.connected = true;
        pad.begin_frame();
        pad.set_button(GamepadButton::East, true);
        pad.set_left_stick(Vec2::new(-0.4, 0.3));
        pad.set_right_trigger(0.75);

        let json = serde_json::to_string(&pad).unwrap();
        let restored: GamepadState = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, pad);
        assert!(restored.just_pressed(GamepadButton::East));
    }
}
