//! Interaction components for world objects and actors that interact with them.
//!
//! Provides [`InteractableComponent`] for objects that can be activated (doors,
//! pickups, levers, terminals) and [`InteractorComponent`] for actors (players,
//! NPCs) that focus and trigger them. Both components support range checks,
//! instant or hold-to-interact progress, cooldowns, prompt text, and enabled
//! state.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Outcome of advancing or attempting an interaction for a single frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum InteractionResult {
    /// Either the interactor or the interactable is disabled, on cooldown, or exhausted.
    Unavailable,
    /// The interactor is outside the effective interaction range.
    OutOfRange,
    /// Interaction is available and in range, but input is not currently held.
    Idle,
    /// A hold-to-interact action is underway; `progress` is normalized to `[0.0, 1.0]`.
    InProgress { progress: f32 },
    /// The interaction completed this tick.
    Completed,
}

/// Component attached to world entities that can be interacted with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InteractableComponent {
    /// Whether this object can currently be interacted with.
    pub enabled: bool,
    /// Prompt text displayed to the user when focused (e.g. `"Open Door"`).
    pub prompt: String,
    /// Maximum distance (in world units) from which interaction is allowed.
    pub range: f32,
    /// Seconds an interactor must hold input to complete (`0.0` for instant).
    pub hold_duration: f32,
    /// Current elapsed hold time in seconds, clamped to `[0.0, hold_duration]`.
    pub hold_progress: f32,
    /// Cooldown duration in seconds applied after each completed interaction.
    pub cooldown: f32,
    /// Remaining cooldown time in seconds before interaction is available again.
    pub cooldown_remaining: f32,
    /// Optional cap on how many times this object can be used (`None` = unlimited).
    pub max_uses: Option<u32>,
    /// Number of times this object has successfully been interacted with.
    pub uses_completed: u32,
}

impl Default for InteractableComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            prompt: "Interact".to_string(),
            range: 2.5,
            hold_duration: 0.0,
            hold_progress: 0.0,
            cooldown: 0.0,
            cooldown_remaining: 0.0,
            max_uses: None,
            uses_completed: 0,
        }
    }
}

impl InteractableComponent {
    /// Creates a new enabled interactable with the given prompt text.
    pub fn new(prompt: impl Into<String>) -> Self {
        Self {
            prompt: prompt.into(),
            ..Self::default()
        }
    }

    /// Sets the interaction range, clamping negative or non-finite values to `0.0`.
    pub fn with_range(mut self, range: f32) -> Self {
        self.range = sanitize_non_negative(range);
        self
    }

    /// Sets the hold-to-interact duration in seconds (`0.0` for instant interaction).
    pub fn with_hold_duration(mut self, seconds: f32) -> Self {
        self.hold_duration = sanitize_non_negative(seconds);
        self.hold_progress = self.hold_progress.clamp(0.0, self.hold_duration);
        self
    }

    /// Sets the cooldown duration in seconds applied after each completion.
    pub fn with_cooldown(mut self, seconds: f32) -> Self {
        self.cooldown = sanitize_non_negative(seconds);
        self
    }

    /// Sets the maximum number of completed uses allowed.
    pub fn with_max_uses(mut self, max_uses: u32) -> Self {
        self.max_uses = Some(max_uses);
        self
    }

    /// Enables or disables this interactable. Disabling cancels any active hold.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.reset_hold();
        }
    }

    /// Updates the displayed prompt text.
    pub fn set_prompt(&mut self, prompt: impl Into<String>) {
        self.prompt = prompt.into();
    }

    /// Returns `true` if the cooldown timer has not yet elapsed.
    pub fn is_on_cooldown(&self) -> bool {
        self.cooldown_remaining > 0.0
    }

    /// Returns `true` if `max_uses` is set and has been reached.
    pub fn is_exhausted(&self) -> bool {
        self.max_uses
            .is_some_and(|limit| self.uses_completed >= limit)
    }

    /// Returns `true` if enabled, not on cooldown, and not exhausted.
    pub fn can_interact(&self) -> bool {
        self.enabled && !self.is_on_cooldown() && !self.is_exhausted()
    }

    /// Returns `true` if `distance` is finite, non-negative, and within `range`.
    pub fn is_in_range(&self, distance: f32) -> bool {
        distance.is_finite() && distance >= 0.0 && distance <= sanitize_non_negative(self.range)
    }

    /// Returns `true` if `interactor_pos` is within `range` of `interactable_pos`.
    pub fn is_position_in_range(&self, interactable_pos: Vec3, interactor_pos: Vec3) -> bool {
        let range = sanitize_non_negative(self.range);
        let dist_sq = interactable_pos.distance_squared(interactor_pos);
        dist_sq.is_finite() && dist_sq <= range * range
    }

    /// Returns normalized hold progress in `[0.0, 1.0]`.
    ///
    /// Instant interactables (`hold_duration <= 0.0`) always report `0.0`.
    pub fn progress_ratio(&self) -> f32 {
        if self.hold_duration <= 0.0 || !self.hold_duration.is_finite() {
            return 0.0;
        }
        (self.hold_progress / self.hold_duration).clamp(0.0, 1.0)
    }

    /// Advances the cooldown timer by `dt` seconds.
    ///
    /// Non-positive or non-finite `dt` values are ignored.
    pub fn tick_cooldown(&mut self, dt: f32) {
        if dt.is_finite() && dt > 0.0 && self.cooldown_remaining > 0.0 {
            self.cooldown_remaining = (self.cooldown_remaining - dt).max(0.0);
        }
    }

    /// Clears any accumulated hold progress without affecting cooldown or uses.
    pub fn reset_hold(&mut self) {
        self.hold_progress = 0.0;
    }

    /// Immediately clears any remaining cooldown time.
    pub fn reset_cooldown(&mut self) {
        self.cooldown_remaining = 0.0;
    }

    /// Resets the completed-use counter to zero.
    pub fn reset_uses(&mut self) {
        self.uses_completed = 0;
    }

    /// Marks the interaction complete if currently available.
    ///
    /// Resets hold progress, increments `uses_completed`, and starts the cooldown
    /// timer. Returns `true` if completion succeeded.
    pub fn complete(&mut self) -> bool {
        if !self.can_interact() {
            return false;
        }
        self.hold_progress = 0.0;
        self.uses_completed = self.uses_completed.saturating_add(1);
        self.cooldown_remaining = sanitize_non_negative(self.cooldown);
        true
    }

    /// Advances hold-to-interact progress by `dt` seconds.
    ///
    /// If `hold_duration <= 0.0`, completes immediately when available.
    /// Does not tick `cooldown_remaining`; call [`Self::tick_cooldown`] once per
    /// frame in your update system.
    pub fn advance_hold(&mut self, dt: f32) -> InteractionResult {
        if !self.can_interact() {
            self.reset_hold();
            return InteractionResult::Unavailable;
        }

        let duration = sanitize_non_negative(self.hold_duration);
        if duration == 0.0 {
            self.complete();
            return InteractionResult::Completed;
        }

        if dt.is_finite() && dt > 0.0 {
            self.hold_progress = (self.hold_progress + dt).clamp(0.0, duration);
        }

        if self.hold_progress >= duration {
            self.complete();
            InteractionResult::Completed
        } else {
            InteractionResult::InProgress {
                progress: self.progress_ratio(),
            }
        }
    }
}

/// Component attached to actors capable of interacting with world objects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InteractorComponent {
    /// Whether this actor can currently initiate interactions.
    pub enabled: bool,
    /// Maximum reach distance (in world units) for this actor.
    pub range: f32,
    /// Entity ID of the currently focused or active interactable, if any.
    pub target_id: Option<u64>,
    /// Whether the interact input is currently being held.
    pub holding: bool,
    /// Normalized `[0.0, 1.0]` hold progress mirrored for UI display.
    pub hold_progress: f32,
    /// Personal cooldown in seconds applied after this actor completes an interaction.
    pub cooldown: f32,
    /// Remaining personal cooldown time in seconds.
    pub cooldown_remaining: f32,
    /// Cached prompt text for the currently focused interactable.
    pub active_prompt: Option<String>,
}

impl Default for InteractorComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            range: 3.0,
            target_id: None,
            holding: false,
            hold_progress: 0.0,
            cooldown: 0.0,
            cooldown_remaining: 0.0,
            active_prompt: None,
        }
    }
}

impl InteractorComponent {
    /// Creates a new enabled interactor with the given reach range.
    pub fn new(range: f32) -> Self {
        Self {
            range: sanitize_non_negative(range),
            ..Self::default()
        }
    }

    /// Sets the personal cooldown duration in seconds after completing an interaction.
    pub fn with_cooldown(mut self, seconds: f32) -> Self {
        self.cooldown = sanitize_non_negative(seconds);
        self
    }

    /// Sets whether this interactor starts enabled.
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Enables or disables this interactor. Disabling clears focus and hold state.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.clear_target();
        }
    }

    /// Returns `true` if the interactor's personal cooldown has not yet elapsed.
    pub fn is_on_cooldown(&self) -> bool {
        self.cooldown_remaining > 0.0
    }

    /// Returns `true` if enabled and not on personal cooldown.
    pub fn can_interact(&self) -> bool {
        self.enabled && !self.is_on_cooldown()
    }

    /// Computes the effective interaction range as the minimum of actor and target ranges.
    pub fn effective_range(&self, target: &InteractableComponent) -> f32 {
        sanitize_non_negative(self.range).min(sanitize_non_negative(target.range))
    }

    /// Returns `true` if `target_pos` is within the effective interaction range of `self_pos`.
    pub fn is_in_range(
        &self,
        self_pos: Vec3,
        target_pos: Vec3,
        target: &InteractableComponent,
    ) -> bool {
        let range = self.effective_range(target);
        let dist_sq = self_pos.distance_squared(target_pos);
        dist_sq.is_finite() && dist_sq <= range * range
    }

    /// Updates the currently focused target and cached prompt.
    ///
    /// Resets mirrored hold progress if the target entity changes.
    pub fn set_target(&mut self, target_id: Option<u64>, prompt: Option<String>) {
        if self.target_id != target_id {
            self.hold_progress = 0.0;
            self.holding = false;
        }
        self.target_id = target_id;
        self.active_prompt = if target_id.is_some() { prompt } else { None };
    }

    /// Clears the current target, cached prompt, and hold state.
    pub fn clear_target(&mut self) {
        self.target_id = None;
        self.active_prompt = None;
        self.holding = false;
        self.hold_progress = 0.0;
    }

    /// Advances the personal cooldown timer by `dt` seconds.
    ///
    /// Non-positive or non-finite `dt` values are ignored.
    pub fn tick_cooldown(&mut self, dt: f32) {
        if dt.is_finite() && dt > 0.0 && self.cooldown_remaining > 0.0 {
            self.cooldown_remaining = (self.cooldown_remaining - dt).max(0.0);
        }
    }

    /// Evaluates and advances interaction between this actor and `target`.
    ///
    /// This method does **not** tick cooldown timers on either component so that
    /// callers can tick all entities once per frame without double-decrementing.
    pub fn update_interaction(
        &mut self,
        dt: f32,
        target_id: u64,
        self_pos: Vec3,
        target_pos: Vec3,
        target: &mut InteractableComponent,
        input_held: bool,
    ) -> InteractionResult {
        if !self.can_interact() || !target.can_interact() {
            if self.target_id == Some(target_id) {
                self.holding = false;
                self.hold_progress = 0.0;
            }
            target.reset_hold();
            return InteractionResult::Unavailable;
        }

        if !self.is_in_range(self_pos, target_pos, target) {
            if self.target_id == Some(target_id) {
                self.clear_target();
            }
            target.reset_hold();
            return InteractionResult::OutOfRange;
        }

        if self.target_id != Some(target_id) {
            target.reset_hold();
        }
        self.set_target(Some(target_id), Some(target.prompt.clone()));
        self.holding = input_held;

        if !input_held {
            target.reset_hold();
            self.hold_progress = 0.0;
            return InteractionResult::Idle;
        }

        let result = target.advance_hold(dt);
        match result {
            InteractionResult::InProgress { progress } => {
                self.hold_progress = progress;
            }
            InteractionResult::Completed => {
                self.hold_progress = 0.0;
                self.holding = false;
                self.cooldown_remaining = sanitize_non_negative(self.cooldown);
            }
            InteractionResult::Unavailable | InteractionResult::OutOfRange | InteractionResult::Idle => {
                self.hold_progress = 0.0;
                self.holding = false;
            }
        }
        result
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

    #[test]
    fn defaults_are_sensible() {
        let target = InteractableComponent::default();
        assert!(target.enabled);
        assert_eq!(target.prompt, "Interact");
        assert!(target.range > 0.0);
        assert_eq!(target.hold_duration, 0.0);
        assert_eq!(target.hold_progress, 0.0);
        assert_eq!(target.cooldown, 0.0);
        assert_eq!(target.cooldown_remaining, 0.0);
        assert_eq!(target.max_uses, None);
        assert_eq!(target.uses_completed, 0);
        assert!(target.can_interact());

        let actor = InteractorComponent::default();
        assert!(actor.enabled);
        assert!(actor.range > 0.0);
        assert_eq!(actor.target_id, None);
        assert!(!actor.holding);
        assert_eq!(actor.hold_progress, 0.0);
        assert_eq!(actor.cooldown, 0.0);
        assert_eq!(actor.cooldown_remaining, 0.0);
        assert_eq!(actor.active_prompt, None);
        assert!(actor.can_interact());
    }

    #[test]
    fn sanitize_negative_and_non_finite_parameters() {
        let target = InteractableComponent::new("Test")
            .with_range(-5.0)
            .with_hold_duration(f32::NAN)
            .with_cooldown(f32::INFINITY);
        assert_eq!(target.range, 0.0);
        assert_eq!(target.hold_duration, 0.0);
        assert_eq!(target.cooldown, 0.0);

        let actor = InteractorComponent::new(f32::NEG_INFINITY).with_cooldown(-1.0);
        assert_eq!(actor.range, 0.0);
        assert_eq!(actor.cooldown, 0.0);
    }

    #[test]
    fn instant_interaction_and_cooldown() {
        let mut target = InteractableComponent::new("Pull Lever")
            .with_range(3.0)
            .with_cooldown(2.0);
        let mut actor = InteractorComponent::new(4.0).with_cooldown(1.0);

        let res = actor.update_interaction(
            0.016,
            10,
            Vec3::ZERO,
            Vec3::new(2.0, 0.0, 0.0),
            &mut target,
            true,
        );
        assert_eq!(res, InteractionResult::Completed);
        assert_eq!(target.uses_completed, 1);
        assert_eq!(target.cooldown_remaining, 2.0);
        assert_eq!(actor.cooldown_remaining, 1.0);
        assert!(!actor.holding);
        assert_eq!(actor.hold_progress, 0.0);

        // Immediately retrying is unavailable due to cooldown.
        let retry = actor.update_interaction(
            0.016,
            10,
            Vec3::ZERO,
            Vec3::new(2.0, 0.0, 0.0),
            &mut target,
            true,
        );
        assert_eq!(retry, InteractionResult::Unavailable);

        // Advance past actor cooldown only; target is still on cooldown.
        actor.tick_cooldown(1.0);
        target.tick_cooldown(1.0);
        assert!(actor.can_interact());
        assert!(!target.can_interact());
        assert_eq!(
            actor.update_interaction(
                0.016,
                10,
                Vec3::ZERO,
                Vec3::new(2.0, 0.0, 0.0),
                &mut target,
                true,
            ),
            InteractionResult::Unavailable
        );

        // Advance remaining target cooldown.
        target.tick_cooldown(1.0);
        assert!(target.can_interact());
        assert_eq!(
            actor.update_interaction(
                0.016,
                10,
                Vec3::ZERO,
                Vec3::new(2.0, 0.0, 0.0),
                &mut target,
                true,
            ),
            InteractionResult::Completed
        );
        assert_eq!(target.uses_completed, 2);
    }

    #[test]
    fn hold_to_interact_progress_and_release_reset() {
        let mut target = InteractableComponent::new("Unlock Chest")
            .with_range(2.5)
            .with_hold_duration(2.0);
        let mut actor = InteractorComponent::new(3.0);

        // Idle when input is not held.
        let idle = actor.update_interaction(
            0.5,
            42,
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            &mut target,
            false,
        );
        assert_eq!(idle, InteractionResult::Idle);
        assert_eq!(actor.target_id, Some(42));
        assert_eq!(actor.active_prompt.as_deref(), Some("Unlock Chest"));
        assert_eq!(target.hold_progress, 0.0);

        // Hold halfway.
        let half = actor.update_interaction(
            1.0,
            42,
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            &mut target,
            true,
        );
        assert_eq!(half, InteractionResult::InProgress { progress: 0.5 });
        assert_eq!(actor.hold_progress, 0.5);

        // Releasing resets progress.
        let released = actor.update_interaction(
            0.1,
            42,
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            &mut target,
            false,
        );
        assert_eq!(released, InteractionResult::Idle);
        assert_eq!(target.hold_progress, 0.0);
        assert_eq!(actor.hold_progress, 0.0);

        // Full hold completes.
        let step1 = actor.update_interaction(
            0.8,
            42,
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            &mut target,
            true,
        );
        assert_eq!(step1, InteractionResult::InProgress { progress: 0.4 });
        let step2 = actor.update_interaction(
            1.5,
            42,
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            &mut target,
            true,
        );
        assert_eq!(step2, InteractionResult::Completed);
        assert_eq!(target.hold_progress, 0.0);
        assert_eq!(actor.hold_progress, 0.0);
        assert_eq!(target.uses_completed, 1);
    }

    #[test]
    fn range_uses_minimum_of_both_and_clears_on_exit() {
        let mut target = InteractableComponent::new("Switch")
            .with_range(2.0)
            .with_hold_duration(1.0);
        let mut actor = InteractorComponent::new(5.0);

        assert_eq!(actor.effective_range(&target), 2.0);
        assert!(actor.is_in_range(Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0), &target));
        assert!(!actor.is_in_range(Vec3::ZERO, Vec3::new(2.1, 0.0, 0.0), &target));

        // Start holding in range.
        let progress = actor.update_interaction(
            0.5,
            7,
            Vec3::ZERO,
            Vec3::new(1.5, 0.0, 0.0),
            &mut target,
            true,
        );
        assert_eq!(progress, InteractionResult::InProgress { progress: 0.5 });

        // Move out of range; focus and progress clear.
        let out = actor.update_interaction(
            0.5,
            7,
            Vec3::ZERO,
            Vec3::new(3.0, 0.0, 0.0),
            &mut target,
            true,
        );
        assert_eq!(out, InteractionResult::OutOfRange);
        assert_eq!(actor.target_id, None);
        assert_eq!(actor.active_prompt, None);
        assert_eq!(target.hold_progress, 0.0);

        // Distance helpers handle invalid inputs.
        assert!(!target.is_in_range(-0.1));
        assert!(!target.is_in_range(f32::NAN));
        assert!(target.is_in_range(2.0));
        assert!(target.is_position_in_range(Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0)));
    }

    #[test]
    fn disabled_and_max_uses_block_interaction() {
        let mut target = InteractableComponent::new("One-shot")
            .with_hold_duration(1.0)
            .with_max_uses(1);
        let mut actor = InteractorComponent::new(3.0);

        // Disable target mid-hold.
        let _ = actor.update_interaction(
            0.4,
            1,
            Vec3::ZERO,
            Vec3::X,
            &mut target,
            true,
        );
        target.set_enabled(false);
        assert_eq!(target.hold_progress, 0.0);
        assert_eq!(
            actor.update_interaction(0.6, 1, Vec3::ZERO, Vec3::X, &mut target, true),
            InteractionResult::Unavailable
        );

        // Re-enable target, disable actor.
        target.set_enabled(true);
        actor.set_enabled(false);
        assert_eq!(actor.target_id, None);
        assert_eq!(
            actor.update_interaction(1.0, 1, Vec3::ZERO, Vec3::X, &mut target, true),
            InteractionResult::Unavailable
        );

        // Re-enable actor and complete the single allowed use.
        actor.set_enabled(true);
        assert_eq!(
            actor.update_interaction(1.0, 1, Vec3::ZERO, Vec3::X, &mut target, true),
            InteractionResult::Completed
        );
        assert!(target.is_exhausted());
        assert!(!target.can_interact());
        assert_eq!(
            actor.update_interaction(1.0, 1, Vec3::ZERO, Vec3::X, &mut target, true),
            InteractionResult::Unavailable
        );

        target.reset_uses();
        assert!(!target.is_exhausted());
        assert!(target.can_interact());
    }

    #[test]
    fn tick_cooldown_ignores_non_positive_and_non_finite_dt() {
        let mut target = InteractableComponent::new("Door").with_cooldown(2.0);
        target.cooldown_remaining = 1.5;
        target.tick_cooldown(-1.0);
        target.tick_cooldown(0.0);
        target.tick_cooldown(f32::NAN);
        target.tick_cooldown(f32::INFINITY);
        assert_eq!(target.cooldown_remaining, 1.5);
        target.tick_cooldown(10.0);
        assert_eq!(target.cooldown_remaining, 0.0);

        let mut actor = InteractorComponent::new(3.0).with_cooldown(1.0);
        actor.cooldown_remaining = 0.75;
        actor.tick_cooldown(-0.5);
        actor.tick_cooldown(f32::NAN);
        assert_eq!(actor.cooldown_remaining, 0.75);
        actor.tick_cooldown(0.75);
        assert_eq!(actor.cooldown_remaining, 0.0);
    }

    #[test]
    fn serde_round_trip() {
        let target = InteractableComponent::new("Refuel")
            .with_range(3.5)
            .with_hold_duration(1.5)
            .with_cooldown(4.0)
            .with_max_uses(3);
        let json = serde_json::to_string(&target).expect("serialize interactable");
        let decoded: InteractableComponent =
            serde_json::from_str(&json).expect("deserialize interactable");
        assert_eq!(target, decoded);

        let mut actor = InteractorComponent::new(4.0).with_cooldown(0.5);
        actor.set_target(Some(99), Some("Refuel".to_string()));
        actor.holding = true;
        actor.hold_progress = 0.25;
        let actor_json = serde_json::to_string(&actor).expect("serialize interactor");
        let actor_decoded: InteractorComponent =
            serde_json::from_str(&actor_json).expect("deserialize interactor");
        assert_eq!(actor, actor_decoded);
    }
}
