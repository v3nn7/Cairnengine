//! Door component supporting hinge and slide motion, lock/key validation,
//! normalized open progress, and optional auto-close timing.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Motion mode describing how a door transforms from closed (`0.0`) to open (`1.0`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum DoorMode {
    /// Rotates around a local axis by `open_angle_rad * progress`.
    Hinge {
        /// Local rotation axis (normalized during evaluation; falls back to `Vec3::Y` if zero).
        axis: Vec3,
        /// Target rotation angle in radians when fully open.
        open_angle_rad: f32,
    },
    /// Translates linearly by `offset * progress`.
    Slide {
        /// Local-space displacement when fully open.
        offset: Vec3,
    },
}

impl Default for DoorMode {
    fn default() -> Self {
        Self::Hinge {
            axis: Vec3::Y,
            open_angle_rad: std::f32::consts::FRAC_PI_2,
        }
    }
}

impl DoorMode {
    /// Creates a hinge door rotating around the local `+Y` axis.
    pub fn hinge_y(open_angle_rad: f32) -> Self {
        Self::Hinge {
            axis: Vec3::Y,
            open_angle_rad,
        }
    }

    /// Creates a hinge door rotating around `axis` by `open_angle_deg` degrees.
    pub fn hinge_deg(axis: Vec3, open_angle_deg: f32) -> Self {
        Self::Hinge {
            axis,
            open_angle_rad: open_angle_deg.to_radians(),
        }
    }

    /// Creates a sliding door moving by `offset` when fully open.
    pub fn slide(offset: Vec3) -> Self {
        Self::Slide { offset }
    }
}

/// Finite-state-machine state for a door.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DoorState {
    /// Fully closed (`progress == 0.0`).
    #[default]
    Closed,
    /// Moving toward open (`progress` increasing).
    Opening,
    /// Fully open (`progress == 1.0`).
    Open,
    /// Moving toward closed (`progress` decreasing).
    Closing,
}

/// High-level events emitted by [`DoorComponent`] transitions and interactions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DoorEvent {
    /// Door reached the fully open state.
    Opened,
    /// Door reached the fully closed state.
    Closed,
    /// Attempt to open or toggle failed because the door is locked and no matching key was supplied.
    Denied,
}

/// Component describing an interactive hinge or sliding door.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoorComponent {
    /// Hinge rotation or linear slide configuration.
    pub mode: DoorMode,
    /// Current door state.
    pub state: DoorState,
    /// Normalized openness in `[0.0, 1.0]` (`0.0` = closed, `1.0` = open).
    pub progress: f32,
    /// Normalized progress units per second while opening.
    pub open_speed: f32,
    /// Normalized progress units per second while closing.
    pub close_speed: f32,
    /// Whether the door is currently locked.
    pub locked: bool,
    /// Optional key identifier required to unlock the door via interaction.
    pub required_key_id: Option<String>,
    /// Optional delay in seconds after reaching `Open` before automatically closing.
    pub auto_close_delay: Option<f32>,
    /// Remaining countdown time in seconds while in `DoorState::Open`.
    pub auto_close_timer: f32,
}

impl Default for DoorComponent {
    fn default() -> Self {
        Self {
            mode: DoorMode::default(),
            state: DoorState::Closed,
            progress: 0.0,
            open_speed: 2.0,
            close_speed: 2.0,
            locked: false,
            required_key_id: None,
            auto_close_delay: None,
            auto_close_timer: 0.0,
        }
    }
}

impl DoorComponent {
    /// Creates a new closed, unlocked door with the given motion mode.
    pub fn new(mode: DoorMode) -> Self {
        Self {
            mode,
            ..Self::default()
        }
    }

    /// Creates a new `+Y` hinge door opening by `open_angle_rad` radians.
    pub fn hinge(open_angle_rad: f32) -> Self {
        Self::new(DoorMode::hinge_y(open_angle_rad))
    }

    /// Creates a new sliding door translating by `offset`.
    pub fn slide(offset: Vec3) -> Self {
        Self::new(DoorMode::slide(offset))
    }

    /// Sets open and close speeds (in normalized progress units per second).
    pub fn with_speeds(mut self, open_speed: f32, close_speed: f32) -> Self {
        self.open_speed = sanitize_non_negative(open_speed);
        self.close_speed = sanitize_non_negative(close_speed);
        self
    }

    /// Locks the door and assigns the required key identifier.
    pub fn with_lock(mut self, required_key_id: impl Into<String>) -> Self {
        self.locked = true;
        self.required_key_id = Some(required_key_id.into());
        self
    }

    /// Enables automatic closing after remaining open for `delay_secs` seconds.
    pub fn with_auto_close(mut self, delay_secs: f32) -> Self {
        self.auto_close_delay = delay_secs.is_finite().then(|| delay_secs.max(0.0));
        self
    }

    /// Returns `true` when the door is fully open.
    pub fn is_open(&self) -> bool {
        self.state == DoorState::Open
    }

    /// Returns `true` when the door is fully closed.
    pub fn is_closed(&self) -> bool {
        self.state == DoorState::Closed
    }

    /// Returns `true` while the door is transitioning between closed and open.
    pub fn is_moving(&self) -> bool {
        matches!(self.state, DoorState::Opening | DoorState::Closing)
    }

    /// Returns `true` if the door is currently locked.
    pub fn is_locked(&self) -> bool {
        self.locked
    }

    /// Returns `true` if the door is unlocked or `key_id` matches `required_key_id`.
    ///
    /// A locked door with `required_key_id == None` cannot be unlocked by presenting a key;
    /// use [`Self::force_unlock`] instead.
    pub fn can_unlock_with(&self, key_id: Option<&str>) -> bool {
        if !self.locked {
            return true;
        }
        matches!(
            (self.required_key_id.as_deref(), key_id),
            (Some(required), Some(provided)) if required == provided
        )
    }

    /// Locks the door without changing its current state or progress.
    pub fn lock(&mut self) {
        self.locked = true;
    }

    /// Attempts to unlock the door using `key_id`. Returns `true` if the door is now unlocked.
    pub fn unlock(&mut self, key_id: Option<&str>) -> bool {
        if self.can_unlock_with(key_id) {
            self.locked = false;
            true
        } else {
            false
        }
    }

    /// Unlocks the door unconditionally (e.g. via lever, trigger, or script).
    pub fn force_unlock(&mut self) {
        self.locked = false;
    }

    /// Attempts to open the door, unlocking it first if a matching `key_id` is provided.
    ///
    /// Returns `Err(DoorEvent::Denied)` if the door remains locked.
    pub fn try_open(&mut self, key_id: Option<&str>) -> Result<(), DoorEvent> {
        if self.locked && !self.unlock(key_id) {
            return Err(DoorEvent::Denied);
        }

        self.progress = sanitize_unit(self.progress);
        if self.progress >= 1.0 {
            self.progress = 1.0;
            self.state = DoorState::Open;
            self.reset_auto_close_timer();
        } else {
            self.state = DoorState::Opening;
            self.auto_close_timer = 0.0;
        }
        Ok(())
    }

    /// Begins closing the door (or marks it closed immediately if `progress <= 0.0`).
    pub fn close(&mut self) {
        self.auto_close_timer = 0.0;
        self.progress = sanitize_unit(self.progress);
        if self.progress <= 0.0 {
            self.progress = 0.0;
            self.state = DoorState::Closed;
        } else {
            self.state = DoorState::Closing;
        }
    }

    /// Toggles the door: opens when closed or closing, closes when open or opening.
    pub fn toggle(&mut self, key_id: Option<&str>) -> Result<(), DoorEvent> {
        match self.state {
            DoorState::Closed | DoorState::Closing => self.try_open(key_id),
            DoorState::Open | DoorState::Opening => {
                self.close();
                Ok(())
            }
        }
    }

    /// Immediately sets normalized openness in `[0.0, 1.0]` and updates state accordingly.
    pub fn set_progress_immediate(&mut self, progress: f32) {
        let clamped = sanitize_unit(progress);
        self.progress = clamped;
        if clamped <= 0.0 {
            self.state = DoorState::Closed;
            self.auto_close_timer = 0.0;
        } else if clamped >= 1.0 {
            self.state = DoorState::Open;
            self.reset_auto_close_timer();
        } else if !self.is_moving() {
            self.state = DoorState::Opening;
            self.auto_close_timer = 0.0;
        }
    }

    /// Resets the auto-close countdown timer to `auto_close_delay` (or `0.0` if unset).
    pub fn reset_auto_close_timer(&mut self) {
        self.auto_close_timer = self
            .auto_close_delay
            .filter(|d| d.is_finite())
            .map_or(0.0, |d| d.max(0.0));
    }

    /// Advances door motion and the auto-close timer by `dt` seconds.
    ///
    /// Returns `Some(DoorEvent::Opened)` or `Some(DoorEvent::Closed)` when the door
    /// finishes opening or closing during this step.
    pub fn update(&mut self, dt: f32) -> Option<DoorEvent> {
        if !dt.is_finite() || dt <= 0.0 {
            return None;
        }

        self.progress = sanitize_unit(self.progress);

        match self.state {
            DoorState::Opening => {
                let speed = sanitize_non_negative(self.open_speed);
                if speed == 0.0 {
                    return None;
                }
                self.progress = (self.progress + speed * dt).clamp(0.0, 1.0);
                if self.progress >= 1.0 {
                    self.state = DoorState::Open;
                    self.reset_auto_close_timer();
                    return Some(DoorEvent::Opened);
                }
                None
            }
            DoorState::Closing => {
                let speed = sanitize_non_negative(self.close_speed);
                if speed == 0.0 {
                    return None;
                }
                self.progress = (self.progress - speed * dt).clamp(0.0, 1.0);
                if self.progress <= 0.0 {
                    self.state = DoorState::Closed;
                    self.auto_close_timer = 0.0;
                    return Some(DoorEvent::Closed);
                }
                None
            }
            DoorState::Open => {
                if let Some(delay) = self.auto_close_delay
                    && delay.is_finite()
                    && delay >= 0.0
                {
                    self.auto_close_timer -= dt;
                    if self.auto_close_timer <= 0.0 {
                        self.auto_close_timer = 0.0;
                        self.state = DoorState::Closing;
                    }
                }
                None
            }
            DoorState::Closed => None,
        }
    }

    /// Computes the current local-space translation offset from the closed pose.
    pub fn current_translation_offset(&self) -> Vec3 {
        let t = sanitize_unit(self.progress);
        match self.mode {
            DoorMode::Slide { offset } => offset * t,
            DoorMode::Hinge { .. } => Vec3::ZERO,
        }
    }

    /// Computes the current local-space rotation offset from the closed pose.
    pub fn current_rotation_offset(&self) -> Quat {
        let t = sanitize_unit(self.progress);
        match self.mode {
            DoorMode::Hinge {
                axis,
                open_angle_rad,
            } => {
                let normalized = axis.normalize_or_zero();
                let safe_axis = if normalized.length_squared() > 0.0 {
                    normalized
                } else {
                    Vec3::Y
                };
                let angle = if open_angle_rad.is_finite() {
                    open_angle_rad * t
                } else {
                    0.0
                };
                Quat::from_axis_angle(safe_axis, angle)
            }
            DoorMode::Slide { .. } => Quat::IDENTITY,
        }
    }

    /// Returns the current hinge angle in radians (`0.0` for sliding doors).
    pub fn current_angle_rad(&self) -> f32 {
        let t = sanitize_unit(self.progress);
        match self.mode {
            DoorMode::Hinge { open_angle_rad, .. } if open_angle_rad.is_finite() => {
                open_angle_rad * t
            }
            DoorMode::Hinge { .. } | DoorMode::Slide { .. } => 0.0,
        }
    }

    /// Returns `(translation_offset, rotation_offset)` relative to the closed pose.
    pub fn current_transform_offset(&self) -> (Vec3, Quat) {
        (
            self.current_translation_offset(),
            self.current_rotation_offset(),
        )
    }
}

fn sanitize_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-5;

    #[test]
    fn default_door_is_closed_unlocked_y_hinge() {
        let door = DoorComponent::default();
        assert!(door.is_closed());
        assert!(!door.is_open());
        assert!(!door.is_moving());
        assert!(!door.is_locked());
        assert_eq!(door.progress, 0.0);
        assert_eq!(door.current_translation_offset(), Vec3::ZERO);
        assert!((door.current_rotation_offset().angle_between(Quat::IDENTITY)).abs() < EPS);
    }

    #[test]
    fn hinge_open_and_close_with_distinct_speeds() {
        let mut door = DoorComponent::hinge(std::f32::consts::FRAC_PI_2).with_speeds(2.0, 1.0);
        assert_eq!(door.try_open(None), Ok(()));
        assert_eq!(door.state, DoorState::Opening);

        assert_eq!(door.update(0.25), None);
        assert!((door.progress - 0.5).abs() < EPS);
        assert!((door.current_angle_rad() - std::f32::consts::FRAC_PI_4).abs() < EPS);

        assert_eq!(door.update(0.5), Some(DoorEvent::Opened));
        assert!(door.is_open());
        assert_eq!(door.progress, 1.0);
        assert!((door.current_angle_rad() - std::f32::consts::FRAC_PI_2).abs() < EPS);

        door.close();
        assert_eq!(door.state, DoorState::Closing);
        assert_eq!(door.update(0.5), None);
        assert!((door.progress - 0.5).abs() < EPS);
        assert_eq!(door.update(1.0), Some(DoorEvent::Closed));
        assert!(door.is_closed());
        assert_eq!(door.progress, 0.0);
    }

    #[test]
    fn slide_mode_interpolates_translation_only() {
        let offset = Vec3::new(2.0, 0.0, -1.0);
        let mut door = DoorComponent::slide(offset).with_speeds(4.0, 4.0);
        door.try_open(None).unwrap();
        door.update(0.125); // progress = 0.5
        let (t, r) = door.current_transform_offset();
        assert!((t - offset * 0.5).length() < EPS);
        assert!((r.angle_between(Quat::IDENTITY)).abs() < EPS);
        assert_eq!(door.current_angle_rad(), 0.0);
    }

    #[test]
    fn lock_and_key_validation() {
        let mut door = DoorComponent::default().with_lock("brass_key");
        assert!(door.is_locked());
        assert!(!door.can_unlock_with(None));
        assert!(!door.can_unlock_with(Some("iron_key")));
        assert!(door.can_unlock_with(Some("brass_key")));

        assert_eq!(door.try_open(None), Err(DoorEvent::Denied));
        assert!(door.is_closed());
        assert!(door.is_locked());

        assert_eq!(door.toggle(Some("iron_key")), Err(DoorEvent::Denied));
        assert!(door.is_locked());

        assert_eq!(door.try_open(Some("brass_key")), Ok(()));
        assert!(!door.is_locked());
        assert_eq!(door.state, DoorState::Opening);
    }

    #[test]
    fn lock_without_key_id_requires_force_unlock() {
        let mut door = DoorComponent::default();
        door.lock();
        assert!(!door.can_unlock_with(None));
        assert!(!door.can_unlock_with(Some("master_key")));
        assert_eq!(door.try_open(Some("master_key")), Err(DoorEvent::Denied));

        door.force_unlock();
        assert!(!door.is_locked());
        assert_eq!(door.try_open(None), Ok(()));
    }

    #[test]
    fn auto_close_timer_triggers_closing_after_delay() {
        let mut door = DoorComponent::default()
            .with_speeds(10.0, 2.0)
            .with_auto_close(1.5);
        door.try_open(None).unwrap();
        assert_eq!(door.update(0.2), Some(DoorEvent::Opened));
        assert!(door.is_open());
        assert!((door.auto_close_timer - 1.5).abs() < EPS);

        assert_eq!(door.update(1.0), None);
        assert!(door.is_open());
        assert!((door.auto_close_timer - 0.5).abs() < EPS);

        // Reaching zero starts closing on this tick.
        assert_eq!(door.update(0.5), None);
        assert_eq!(door.state, DoorState::Closing);

        assert_eq!(door.update(0.5), Some(DoorEvent::Closed));
        assert!(door.is_closed());
    }

    #[test]
    fn auto_close_delay_zero_closes_on_next_tick() {
        let mut door = DoorComponent::default()
            .with_speeds(5.0, 5.0)
            .with_auto_close(0.0);
        door.try_open(None).unwrap();
        assert_eq!(door.update(1.0), Some(DoorEvent::Opened));
        assert!(door.is_open());

        assert_eq!(door.update(0.01), None);
        assert_eq!(door.state, DoorState::Closing);
    }

    #[test]
    fn mid_travel_toggle_reverses_without_jumping() {
        let mut door = DoorComponent::default().with_speeds(1.0, 1.0);
        door.try_open(None).unwrap();
        door.update(0.4);
        assert!((door.progress - 0.4).abs() < EPS);

        door.toggle(None).unwrap();
        assert_eq!(door.state, DoorState::Closing);
        door.update(0.1);
        assert!((door.progress - 0.3).abs() < EPS);

        door.toggle(None).unwrap();
        assert_eq!(door.state, DoorState::Opening);
        door.update(0.2);
        assert!((door.progress - 0.5).abs() < EPS);
    }

    #[test]
    fn invalid_dt_and_zero_speed_are_safe() {
        let mut door = DoorComponent::default().with_speeds(0.0, 0.0);
        door.try_open(None).unwrap();
        assert_eq!(door.update(1.0), None);
        assert_eq!(door.progress, 0.0);

        let mut fast = DoorComponent::default().with_speeds(2.0, 2.0);
        fast.try_open(None).unwrap();
        assert_eq!(fast.update(0.0), None);
        assert_eq!(fast.update(-1.0), None);
        assert_eq!(fast.update(f32::NAN), None);
        assert_eq!(fast.update(f32::INFINITY), None);
        assert_eq!(fast.progress, 0.0);
    }

    #[test]
    fn zero_hinge_axis_falls_back_to_y() {
        let mut door = DoorComponent::new(DoorMode::hinge_deg(Vec3::ZERO, 90.0));
        door.set_progress_immediate(1.0);
        let expected = Quat::from_axis_angle(Vec3::Y, std::f32::consts::FRAC_PI_2);
        assert!(door.current_rotation_offset().dot(expected).abs() > 1.0 - 1e-5);
    }

    #[test]
    fn serde_json_roundtrip_preserves_hinge_and_slide() {
        let hinge = DoorComponent::new(DoorMode::hinge_deg(Vec3::Y, 110.0))
            .with_speeds(1.5, 0.75)
            .with_lock("dungeon_key")
            .with_auto_close(3.0);
        let json = serde_json::to_string(&hinge).unwrap();
        let decoded: DoorComponent = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.mode, hinge.mode);
        assert_eq!(decoded.open_speed, hinge.open_speed);
        assert_eq!(decoded.close_speed, hinge.close_speed);
        assert_eq!(decoded.locked, hinge.locked);
        assert_eq!(decoded.required_key_id, hinge.required_key_id);
        assert_eq!(decoded.auto_close_delay, hinge.auto_close_delay);

        let slide = DoorComponent::slide(Vec3::new(0.0, 3.0, 0.0));
        let slide_json = serde_json::to_string(&slide).unwrap();
        let slide_decoded: DoorComponent = serde_json::from_str(&slide_json).unwrap();
        assert_eq!(slide_decoded.mode, slide.mode);
    }
}
