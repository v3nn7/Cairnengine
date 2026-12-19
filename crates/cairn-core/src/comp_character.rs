//! Character stats, stamina, movement state machine, coyote time, and jump buffering.

use serde::{Deserialize, Serialize};

/// Discrete locomotion state for a character entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum MovementState {
    /// Standing still (or airborne with no horizontal intent).
    #[default]
    Idle,
    /// Standard walking pace.
    Walk,
    /// High-speed sprinting that consumes stamina.
    Sprint,
    /// Reduced-speed crouching stance.
    Crouch,
    /// Short burst dash that consumes stamina and respects a cooldown.
    Dash,
}

impl MovementState {
    /// Returns `true` when the character is sprinting.
    #[must_use]
    pub const fn is_sprinting(self) -> bool {
        matches!(self, Self::Sprint)
    }

    /// Returns `true` when the character is crouching.
    #[must_use]
    pub const fn is_crouching(self) -> bool {
        matches!(self, Self::Crouch)
    }

    /// Returns `true` when the character is dashing.
    #[must_use]
    pub const fn is_dashing(self) -> bool {
        matches!(self, Self::Dash)
    }

    /// Returns `true` for any active movement state other than [`Self::Idle`].
    #[must_use]
    pub const fn is_moving(self) -> bool {
        !matches!(self, Self::Idle)
    }
}

/// Per-frame locomotion input fed into [`CharacterStatsComponent::tick`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CharacterInput {
    /// Whether the character has non-zero horizontal movement intent.
    pub is_moving: bool,
    /// Whether the sprint button is currently held.
    pub sprint_held: bool,
    /// Whether the crouch button is currently held.
    pub crouch_held: bool,
    /// Whether the dash button was pressed this tick.
    pub dash_pressed: bool,
    /// Whether the jump button was pressed this tick.
    pub jump_pressed: bool,
    /// Whether the character is currently grounded.
    pub grounded: bool,
}

/// Edge-triggered events emitted by a single [`CharacterStatsComponent::tick`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CharacterTickResult {
    /// A jump was triggered (either directly, via coyote time, or via jump buffer).
    pub jumped: bool,
    /// A dash began this tick.
    pub dash_started: bool,
    /// An active dash ended this tick.
    pub dash_ended: bool,
    /// Stamina bottomed out and the character entered the exhausted state.
    pub exhausted_started: bool,
    /// Stamina recovered past the threshold and exhaustion cleared.
    pub exhausted_ended: bool,
}

/// Gameplay stats and movement state machine component for playable characters.
///
/// Tracks stamina drain/regeneration with exhaustion hysteresis, a
/// sprint/crouch/dash state machine with speed multipliers, coyote time after
/// leaving a ledge, and input buffering for jumps pressed slightly before landing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CharacterStatsComponent {
    // --- Stamina ---
    /// Maximum stamina pool.
    pub max_stamina: f32,
    /// Current stamina pool, clamped to `[0.0, max_stamina]`.
    pub stamina: f32,
    /// Stamina consumed per second while sprinting.
    pub sprint_drain_per_sec: f32,
    /// Flat stamina cost paid when initiating a dash.
    pub dash_stamina_cost: f32,
    /// Stamina regenerated per second when not draining.
    pub stamina_regen_per_sec: f32,
    /// Delay in seconds after spending stamina before regeneration resumes.
    pub stamina_regen_delay: f32,
    /// Fraction of `max_stamina` required to clear the exhausted state (`0.0..=1.0`).
    pub exhausted_recovery_ratio: f32,
    /// Whether the character is currently exhausted and barred from sprinting/dashing.
    pub exhausted: bool,
    /// Remaining delay timer before stamina regeneration begins.
    pub regen_delay_timer: f32,

    // --- Speed multipliers ---
    /// Base horizontal movement speed in world units per second.
    pub base_speed: f32,
    /// Speed multiplier applied while walking or idle.
    pub walk_speed_multiplier: f32,
    /// Speed multiplier applied while sprinting.
    pub sprint_speed_multiplier: f32,
    /// Speed multiplier applied while crouching.
    pub crouch_speed_multiplier: f32,
    /// Speed multiplier applied while dashing.
    pub dash_speed_multiplier: f32,
    /// External multiplier for buffs, slows, or surface friction.
    pub external_speed_multiplier: f32,

    // --- Dash ---
    /// Duration of a single dash in seconds.
    pub dash_duration: f32,
    /// Cooldown between consecutive dashes in seconds.
    pub dash_cooldown: f32,
    /// Remaining active dash time in seconds.
    pub dash_timer: f32,
    /// Remaining dash cooldown time in seconds.
    pub dash_cooldown_timer: f32,

    // --- Coyote time & jump buffer ---
    /// Grace window in seconds after leaving the ground during which jumping is allowed.
    pub coyote_duration: f32,
    /// Remaining coyote grace time in seconds.
    pub coyote_timer: f32,
    /// Window in seconds to remember a jump input pressed before becoming grounded.
    pub jump_buffer_duration: f32,
    /// Remaining buffered jump time in seconds.
    pub jump_buffer_timer: f32,

    // --- Current state ---
    /// Active locomotion state.
    pub state: MovementState,
    /// Whether the character was grounded on the most recent update.
    pub grounded: bool,
}

impl Default for CharacterStatsComponent {
    fn default() -> Self {
        Self {
            max_stamina: 100.0,
            stamina: 100.0,
            sprint_drain_per_sec: 20.0,
            dash_stamina_cost: 25.0,
            stamina_regen_per_sec: 15.0,
            stamina_regen_delay: 0.75,
            exhausted_recovery_ratio: 0.25,
            exhausted: false,
            regen_delay_timer: 0.0,

            base_speed: 5.0,
            walk_speed_multiplier: 1.0,
            sprint_speed_multiplier: 1.6,
            crouch_speed_multiplier: 0.55,
            dash_speed_multiplier: 2.8,
            external_speed_multiplier: 1.0,

            dash_duration: 0.2,
            dash_cooldown: 0.6,
            dash_timer: 0.0,
            dash_cooldown_timer: 0.0,

            coyote_duration: 0.12,
            coyote_timer: 0.0,
            jump_buffer_duration: 0.12,
            jump_buffer_timer: 0.0,

            state: MovementState::Idle,
            grounded: true,
        }
    }
}

impl CharacterStatsComponent {
    /// Creates a new character stats component with custom base speed and maximum stamina.
    #[must_use]
    pub fn new(base_speed: f32, max_stamina: f32) -> Self {
        let clamped_max = max_stamina.max(0.0);
        Self {
            base_speed: base_speed.max(0.0),
            max_stamina: clamped_max,
            stamina: clamped_max,
            ..Self::default()
        }
    }

    /// Returns current stamina normalized to `[0.0, 1.0]`.
    #[must_use]
    pub fn stamina_ratio(&self) -> f32 {
        if self.max_stamina <= 0.0 {
            0.0
        } else {
            (self.stamina / self.max_stamina).clamp(0.0, 1.0)
        }
    }

    /// Returns `true` if the character is currently exhausted.
    #[must_use]
    pub const fn is_exhausted(&self) -> bool {
        self.exhausted
    }

    /// Returns `true` if the character can sprint right now.
    #[must_use]
    pub fn can_sprint(&self) -> bool {
        !self.exhausted && self.stamina > 0.0
    }

    /// Returns `true` if the character can initiate a dash right now.
    #[must_use]
    pub fn can_dash(&self) -> bool {
        !self.exhausted
            && !self.state.is_dashing()
            && self.dash_cooldown_timer <= 0.0
            && self.stamina >= self.dash_stamina_cost.max(0.0)
    }

    /// Returns `true` if the character can jump right now (grounded or within coyote time).
    #[must_use]
    pub fn can_jump(&self) -> bool {
        self.grounded || self.coyote_timer > 0.0
    }

    /// Returns `true` if a jump input is currently buffered.
    #[must_use]
    pub fn has_buffered_jump(&self) -> bool {
        self.jump_buffer_timer > 0.0
    }

    /// Returns the combined speed multiplier for the active state and external modifiers.
    #[must_use]
    pub fn speed_multiplier(&self) -> f32 {
        let state_mult = match self.state {
            MovementState::Idle | MovementState::Walk => self.walk_speed_multiplier,
            MovementState::Sprint => self.sprint_speed_multiplier,
            MovementState::Crouch => self.crouch_speed_multiplier,
            MovementState::Dash => self.dash_speed_multiplier,
        };
        state_mult.max(0.0) * self.external_speed_multiplier.max(0.0)
    }

    /// Returns the effective horizontal speed in world units per second.
    #[must_use]
    pub fn effective_speed(&self) -> f32 {
        self.base_speed.max(0.0) * self.speed_multiplier()
    }

    /// Attempts to consume `amount` stamina.
    ///
    /// Returns `true` if enough stamina was available and deducted. Non-positive or
    /// non-finite amounts are ignored and return `false`.
    pub fn consume_stamina(&mut self, amount: f32) -> bool {
        if !amount.is_finite() || amount <= 0.0 || self.stamina < amount {
            return false;
        }
        self.stamina = (self.stamina - amount).clamp(0.0, self.max_stamina.max(0.0));
        self.regen_delay_timer = self.stamina_regen_delay.max(0.0);
        if self.stamina <= 0.0 {
            self.exhausted = true;
        }
        true
    }

    /// Restores up to `amount` stamina, clearing exhaustion if past the recovery threshold.
    pub fn restore_stamina(&mut self, amount: f32) {
        if !amount.is_finite() || amount <= 0.0 {
            return;
        }
        let max_s = self.max_stamina.max(0.0);
        self.stamina = (self.stamina + amount).clamp(0.0, max_s);
        let _ = self.update_exhaustion_recovery();
    }

    /// Refills stamina to `max_stamina` and clears exhaustion and regeneration delay.
    pub fn refill_stamina(&mut self) {
        self.stamina = self.max_stamina.max(0.0);
        self.exhausted = false;
        self.regen_delay_timer = 0.0;
    }

    /// Updates grounded state and refreshes coyote time while grounded.
    pub fn set_grounded(&mut self, grounded: bool) {
        self.grounded = grounded;
        if grounded {
            self.coyote_timer = self.coyote_duration.max(0.0);
        }
    }

    /// Records a jump input into the jump buffer.
    pub fn queue_jump(&mut self) {
        self.jump_buffer_timer = self.jump_buffer_duration.max(0.0);
    }

    /// Consumes a buffered jump if the character is allowed to jump.
    ///
    /// Clears both the jump buffer and coyote timer and marks the character airborne.
    pub fn try_consume_jump(&mut self) -> bool {
        if self.has_buffered_jump() && self.can_jump() {
            self.jump_buffer_timer = 0.0;
            self.coyote_timer = 0.0;
            self.grounded = false;
            true
        } else {
            false
        }
    }

    /// Attempts to start a dash immediately, paying stamina and starting cooldown.
    pub fn try_start_dash(&mut self) -> bool {
        if !self.can_dash() {
            return false;
        }
        let cost = self.dash_stamina_cost.max(0.0);
        if cost > 0.0 {
            self.consume_stamina(cost);
        }
        self.dash_timer = self.dash_duration.max(0.0);
        self.dash_cooldown_timer = self.dash_cooldown.max(0.0);
        self.state = MovementState::Dash;
        true
    }

    /// Immediately ends an active dash and returns to [`MovementState::Idle`].
    pub fn cancel_dash(&mut self) {
        if self.state.is_dashing() {
            self.dash_timer = 0.0;
            self.state = MovementState::Idle;
        }
    }

    /// Clears all active timers and resets locomotion state to [`MovementState::Idle`].
    pub fn reset_timers(&mut self) {
        self.regen_delay_timer = 0.0;
        self.dash_timer = 0.0;
        self.dash_cooldown_timer = 0.0;
        self.coyote_timer = if self.grounded {
            self.coyote_duration.max(0.0)
        } else {
            0.0
        };
        self.jump_buffer_timer = 0.0;
        self.state = MovementState::Idle;
    }

    /// Advances timers, stamina, locomotion state, coyote time, and jump buffering by `dt` seconds.
    ///
    /// Non-positive or non-finite `dt` values are ignored and return a default [`CharacterTickResult`].
    pub fn tick(&mut self, input: CharacterInput, dt: f32) -> CharacterTickResult {
        let mut result = CharacterTickResult::default();
        if !dt.is_finite() || dt <= 0.0 {
            return result;
        }

        let was_exhausted = self.exhausted;
        let max_stamina = self.max_stamina.max(0.0);
        self.stamina = self.stamina.clamp(0.0, max_stamina);

        // Update grounded state and coyote timer.
        if input.grounded {
            self.grounded = true;
            self.coyote_timer = self.coyote_duration.max(0.0);
        } else {
            if self.grounded {
                self.grounded = false;
                self.coyote_timer = self.coyote_duration.max(0.0);
            }
            self.coyote_timer = (self.coyote_timer - dt).max(0.0);
        }

        // Update jump buffer timer.
        if input.jump_pressed {
            self.queue_jump();
        } else {
            self.jump_buffer_timer = (self.jump_buffer_timer - dt).max(0.0);
        }

        // Tick dash cooldown and active dash timer.
        self.dash_cooldown_timer = (self.dash_cooldown_timer - dt).max(0.0);
        if self.state.is_dashing() {
            self.dash_timer = (self.dash_timer - dt).max(0.0);
            if self.dash_timer <= 0.0 {
                result.dash_ended = true;
                self.state = MovementState::Idle;
            }
        }

        // Attempt to start a new dash if requested.
        if input.dash_pressed && self.try_start_dash() {
            result.dash_started = true;
            if self.dash_timer <= 0.0 {
                result.dash_ended = true;
                self.state = MovementState::Idle;
            }
        }

        // Transition locomotion state when not actively dashing.
        if !self.state.is_dashing() {
            self.state = if input.crouch_held {
                MovementState::Crouch
            } else if input.is_moving && input.sprint_held && self.can_sprint() {
                MovementState::Sprint
            } else if input.is_moving {
                MovementState::Walk
            } else {
                MovementState::Idle
            };
        }

        // Update stamina drain or regeneration.
        if self.state.is_sprinting() {
            let drain = self.sprint_drain_per_sec.max(0.0) * dt;
            if drain > 0.0 {
                self.stamina = (self.stamina - drain).clamp(0.0, max_stamina);
                self.regen_delay_timer = self.stamina_regen_delay.max(0.0);
                if self.stamina <= 0.0 {
                    self.exhausted = true;
                    self.state = if input.is_moving {
                        MovementState::Walk
                    } else {
                        MovementState::Idle
                    };
                }
            }
        } else if !self.state.is_dashing() {
            if self.regen_delay_timer > 0.0 {
                self.regen_delay_timer = (self.regen_delay_timer - dt).max(0.0);
            } else {
                let regen = self.stamina_regen_per_sec.max(0.0) * dt;
                self.stamina = (self.stamina + regen).clamp(0.0, max_stamina);
                let _ = self.update_exhaustion_recovery();
            }
        }

        // Consume jump if requested/buffered and eligible.
        let jump_requested = input.jump_pressed || self.has_buffered_jump();
        if jump_requested && self.can_jump() {
            self.jump_buffer_timer = 0.0;
            self.coyote_timer = 0.0;
            self.grounded = false;
            result.jumped = true;
        }

        result.exhausted_started = !was_exhausted && self.exhausted;
        result.exhausted_ended = was_exhausted && !self.exhausted;
        result
    }

    fn update_exhaustion_recovery(&mut self) -> bool {
        if !self.exhausted {
            return false;
        }
        let max_s = self.max_stamina.max(0.0);
        let threshold = max_s * self.exhausted_recovery_ratio.clamp(0.0, 1.0);
        if max_s > 0.0 && self.stamina >= threshold {
            self.exhausted = false;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn default_values_and_speed_multipliers() {
        let mut stats = CharacterStatsComponent::default();
        assert_eq!(stats.state, MovementState::Idle);
        assert!(approx_eq(stats.stamina_ratio(), 1.0));
        assert!(approx_eq(stats.effective_speed(), 5.0));

        stats.state = MovementState::Sprint;
        assert!(approx_eq(stats.effective_speed(), 5.0 * 1.6));

        stats.state = MovementState::Crouch;
        assert!(approx_eq(stats.effective_speed(), 5.0 * 0.55));

        stats.state = MovementState::Dash;
        stats.external_speed_multiplier = 0.5;
        assert!(approx_eq(stats.effective_speed(), 5.0 * 2.8 * 0.5));
    }

    #[test]
    fn sprint_drains_stamina_triggers_exhaustion_and_recovers() {
        let mut stats = CharacterStatsComponent {
            max_stamina: 40.0,
            stamina: 40.0,
            sprint_drain_per_sec: 20.0,
            stamina_regen_per_sec: 10.0,
            stamina_regen_delay: 0.5,
            exhausted_recovery_ratio: 0.25,
            ..Default::default()
        };

        let sprint_input = CharacterInput {
            is_moving: true,
            sprint_held: true,
            grounded: true,
            ..Default::default()
        };

        let r1 = stats.tick(sprint_input, 1.0);
        assert_eq!(stats.state, MovementState::Sprint);
        assert!(approx_eq(stats.stamina, 20.0));
        assert!(!r1.exhausted_started);

        let r2 = stats.tick(sprint_input, 1.0);
        assert!(r2.exhausted_started);
        assert!(stats.is_exhausted());
        assert_eq!(stats.state, MovementState::Walk);
        assert!(approx_eq(stats.stamina, 0.0));

        // Still inside regen delay; stamina should not regenerate yet.
        let rest_input = CharacterInput {
            grounded: true,
            ..Default::default()
        };
        stats.tick(rest_input, 0.5);
        assert!(approx_eq(stats.stamina, 0.0));
        assert!(stats.is_exhausted());

        // Regenerate past 25% of 40 = 10.
        let r3 = stats.tick(rest_input, 1.0);
        assert!(r3.exhausted_ended);
        assert!(!stats.is_exhausted());
        assert!(approx_eq(stats.stamina, 10.0));
    }

    #[test]
    fn crouch_overrides_sprint_and_walk() {
        let mut stats = CharacterStatsComponent::default();
        let input = CharacterInput {
            is_moving: true,
            sprint_held: true,
            crouch_held: true,
            grounded: true,
            ..Default::default()
        };

        stats.tick(input, 0.1);
        assert_eq!(stats.state, MovementState::Crouch);
        assert!(stats.state.is_crouching());
        assert!(approx_eq(stats.stamina, 100.0));
    }

    #[test]
    fn dash_consumes_stamina_respects_cooldown_and_ends() {
        let mut stats = CharacterStatsComponent {
            dash_stamina_cost: 30.0,
            dash_duration: 0.2,
            dash_cooldown: 0.5,
            ..Default::default()
        };

        let dash_input = CharacterInput {
            is_moving: true,
            dash_pressed: true,
            grounded: true,
            ..Default::default()
        };

        let start = stats.tick(dash_input, 0.05);
        assert!(start.dash_started);
        assert!(!start.dash_ended);
        assert_eq!(stats.state, MovementState::Dash);
        assert!(approx_eq(stats.stamina, 70.0));

        // Cannot re-dash while already dashing or on cooldown.
        let blocked = stats.tick(dash_input, 0.1);
        assert!(!blocked.dash_started);
        assert_eq!(stats.state, MovementState::Dash);

        // Finishing the dash transitions out cleanly.
        let end = stats.tick(
            CharacterInput {
                is_moving: true,
                grounded: true,
                ..Default::default()
            },
            0.1,
        );
        assert!(end.dash_ended);
        assert_eq!(stats.state, MovementState::Walk);

        // Still on cooldown.
        let still_cooling = stats.tick(dash_input, 0.1);
        assert!(!still_cooling.dash_started);

        // Advance past remaining cooldown and dash again.
        stats.tick(
            CharacterInput {
                grounded: true,
                ..Default::default()
            },
            0.5,
        );
        let second = stats.tick(dash_input, 0.05);
        assert!(second.dash_started);
    }

    #[test]
    fn dash_with_exact_remaining_stamina_triggers_exhaustion() {
        let mut stats = CharacterStatsComponent {
            max_stamina: 25.0,
            stamina: 25.0,
            dash_stamina_cost: 25.0,
            dash_duration: 0.15,
            ..Default::default()
        };

        let res = stats.tick(
            CharacterInput {
                dash_pressed: true,
                grounded: true,
                ..Default::default()
            },
            0.05,
        );
        assert!(res.dash_started);
        assert!(res.exhausted_started);
        assert!(stats.is_exhausted());
        assert!(approx_eq(stats.stamina, 0.0));
    }

    #[test]
    fn zero_duration_dash_starts_and_ends_same_tick() {
        let mut stats = CharacterStatsComponent {
            dash_duration: 0.0,
            dash_cooldown: 0.4,
            ..Default::default()
        };

        let res = stats.tick(
            CharacterInput {
                is_moving: true,
                dash_pressed: true,
                grounded: true,
                ..Default::default()
            },
            0.016,
        );
        assert!(res.dash_started);
        assert!(res.dash_ended);
        assert_eq!(stats.state, MovementState::Walk);
    }

    #[test]
    fn coyote_time_allows_late_jump_and_expires() {
        let mut stats = CharacterStatsComponent {
            coyote_duration: 0.12,
            ..Default::default()
        };

        // Leave the ground without jumping.
        let air = CharacterInput {
            grounded: false,
            ..Default::default()
        };
        let r1 = stats.tick(air, 0.05);
        assert!(!r1.jumped);
        assert!(stats.can_jump());

        // Jump inside coyote window.
        let r2 = stats.tick(
            CharacterInput {
                grounded: false,
                jump_pressed: true,
                ..Default::default()
            },
            0.02,
        );
        assert!(r2.jumped);
        assert!(!stats.can_jump());

        // Leaving ground again and waiting past coyote window prevents jumping.
        stats.set_grounded(true);
        stats.tick(air, 0.15);
        assert!(!stats.can_jump());
        let r3 = stats.tick(
            CharacterInput {
                grounded: false,
                jump_pressed: true,
                ..Default::default()
            },
            0.01,
        );
        assert!(!r3.jumped);
    }

    #[test]
    fn jump_buffer_triggers_on_landing_and_expires_in_air() {
        let mut stats = CharacterStatsComponent {
            coyote_duration: 0.0,
            jump_buffer_duration: 0.12,
            grounded: false,
            ..Default::default()
        };

        // Press jump while airborne; buffered, not executed.
        let r1 = stats.tick(
            CharacterInput {
                grounded: false,
                jump_pressed: true,
                ..Default::default()
            },
            0.02,
        );
        assert!(!r1.jumped);
        assert!(stats.has_buffered_jump());

        // Land within buffer window; jump fires immediately.
        let r2 = stats.tick(
            CharacterInput {
                grounded: true,
                ..Default::default()
            },
            0.05,
        );
        assert!(r2.jumped);
        assert!(!stats.has_buffered_jump());

        // Buffer expires if landing happens too late.
        stats.tick(
            CharacterInput {
                grounded: false,
                jump_pressed: true,
                ..Default::default()
            },
            0.02,
        );
        stats.tick(
            CharacterInput {
                grounded: false,
                ..Default::default()
            },
            0.2,
        );
        assert!(!stats.has_buffered_jump());
        let r3 = stats.tick(
            CharacterInput {
                grounded: true,
                ..Default::default()
            },
            0.01,
        );
        assert!(!r3.jumped);
    }

    #[test]
    fn zero_buffer_duration_still_allows_grounded_jump() {
        let mut stats = CharacterStatsComponent {
            jump_buffer_duration: 0.0,
            grounded: true,
            ..Default::default()
        };

        let res = stats.tick(
            CharacterInput {
                grounded: true,
                jump_pressed: true,
                ..Default::default()
            },
            0.016,
        );
        assert!(res.jumped);
    }

    #[test]
    fn invalid_dt_and_zero_max_stamina_are_handled_safely() {
        let mut stats = CharacterStatsComponent::new(6.0, 0.0);
        assert!(approx_eq(stats.stamina_ratio(), 0.0));
        assert!(!stats.consume_stamina(-5.0));
        assert!(!stats.consume_stamina(f32::NAN));

        let r_nan = stats.tick(
            CharacterInput {
                is_moving: true,
                grounded: true,
                ..Default::default()
            },
            f32::NAN,
        );
        assert_eq!(r_nan, CharacterTickResult::default());

        let r_neg = stats.tick(
            CharacterInput {
                is_moving: true,
                grounded: true,
                ..Default::default()
            },
            -1.0,
        );
        assert_eq!(r_neg, CharacterTickResult::default());
        assert_eq!(stats.state, MovementState::Idle);
    }

    #[test]
    fn serde_round_trip_preserves_state() {
        let mut stats = CharacterStatsComponent::new(7.5, 120.0);
        stats.stamina = 42.5;
        stats.state = MovementState::Crouch;
        stats.exhausted = true;
        stats.coyote_timer = 0.08;

        let json = serde_json::to_string(&stats).expect("serialize");
        let restored: CharacterStatsComponent = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(stats, restored);
    }
}
