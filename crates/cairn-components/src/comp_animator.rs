//! Animator component storing typed runtime parameters, layers, crossfade state, and playback speed.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Typed parameter value driven by gameplay code and consumed by an animator state machine.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum AnimatorParam {
    /// Boolean flag parameter.
    Bool(bool),
    /// Signed 32-bit integer parameter.
    Int(i32),
    /// Single-precision floating-point parameter.
    Float(f32),
    /// One-shot trigger parameter that is consumed when evaluated.
    Trigger(bool),
}

impl AnimatorParam {
    /// Returns the inner value if this parameter is [`AnimatorParam::Bool`].
    #[must_use]
    pub fn as_bool(self) -> Option<bool> {
        match self {
            Self::Bool(v) => Some(v),
            _ => None,
        }
    }

    /// Returns the inner value if this parameter is [`AnimatorParam::Int`].
    #[must_use]
    pub fn as_int(self) -> Option<i32> {
        match self {
            Self::Int(v) => Some(v),
            _ => None,
        }
    }

    /// Returns the inner value if this parameter is [`AnimatorParam::Float`].
    #[must_use]
    pub fn as_float(self) -> Option<f32> {
        match self {
            Self::Float(v) => Some(v),
            _ => None,
        }
    }

    /// Returns `true` if this parameter is an active [`AnimatorParam::Trigger`].
    #[must_use]
    pub fn is_trigger_set(self) -> bool {
        matches!(self, Self::Trigger(true))
    }
}

/// A single animation layer with blend weight, state playback time, speed, and crossfade tracking.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnimatorLayer {
    /// Unique layer name (e.g. `"Base"`, `"UpperBody"`).
    pub name: String,
    /// Blend weight clamped to `0.0..=1.0`.
    pub weight: f32,
    /// Currently active state name.
    pub current_state: String,
    /// Destination state name while a crossfade is in progress.
    pub target_state: Option<String>,
    /// Elapsed playback time in the current state (in seconds).
    pub state_time: f32,
    /// Elapsed time within the active crossfade transition (in seconds).
    pub crossfade_elapsed: f32,
    /// Total duration of the active crossfade transition (in seconds).
    pub crossfade_duration: f32,
    /// Per-layer playback speed multiplier (negative values reverse `state_time`).
    pub speed: f32,
    /// Whether this layer blends additively over lower layers.
    pub additive: bool,
}

impl Default for AnimatorLayer {
    fn default() -> Self {
        Self {
            name: "Base".to_string(),
            weight: 1.0,
            current_state: String::new(),
            target_state: None,
            state_time: 0.0,
            crossfade_elapsed: 0.0,
            crossfade_duration: 0.0,
            speed: 1.0,
            additive: false,
        }
    }
}

impl AnimatorLayer {
    /// Creates a new layer with the given name and weight clamped to `0.0..=1.0`.
    #[must_use]
    pub fn new(name: impl Into<String>, weight: f32) -> Self {
        Self {
            name: name.into(),
            weight: clamp_unit(weight),
            ..Self::default()
        }
    }

    /// Sets the blend weight, clamping to `0.0..=1.0` and treating non-finite values as `0.0`.
    pub fn set_weight(&mut self, weight: f32) {
        self.weight = clamp_unit(weight);
    }

    /// Sets the per-layer playback speed multiplier, treating non-finite values as `0.0`.
    pub fn set_speed(&mut self, speed: f32) {
        self.speed = sanitize_speed(speed);
    }

    /// Starts a crossfade transition to `target_state` over `duration` seconds.
    ///
    /// If `duration` is non-positive or non-finite, the layer snaps immediately to `target_state`.
    pub fn crossfade_to(&mut self, target_state: impl Into<String>, duration: f32) {
        let target = target_state.into();
        if !duration.is_finite() || duration <= 0.0 {
            self.current_state = target;
            self.target_state = None;
            self.state_time = 0.0;
            self.crossfade_elapsed = 0.0;
            self.crossfade_duration = 0.0;
            return;
        }
        self.target_state = Some(target);
        self.crossfade_elapsed = 0.0;
        self.crossfade_duration = duration;
    }

    /// Returns `true` if a crossfade transition is currently active.
    #[must_use]
    pub fn is_crossfading(&self) -> bool {
        self.target_state.is_some()
    }

    /// Returns normalized crossfade progress in `0.0..=1.0`.
    ///
    /// Returns `1.0` when no crossfade is active or when the crossfade duration is zero.
    #[must_use]
    pub fn crossfade_progress(&self) -> f32 {
        if self.target_state.is_none() || self.crossfade_duration <= 0.0 {
            return 1.0;
        }
        clamp_unit(self.crossfade_elapsed / self.crossfade_duration)
    }

    /// Advances playback time and any active crossfade using `dt` and `global_speed`.
    ///
    /// Non-positive or non-finite `dt` values are ignored. When a crossfade reaches completion,
    /// `current_state` becomes the target state and `state_time` resets to `0.0`.
    pub fn advance(&mut self, dt: f32, global_speed: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let effective_speed = sanitize_speed(self.speed) * sanitize_speed(global_speed);
        if effective_speed == 0.0 {
            return;
        }

        self.state_time += dt * effective_speed;

        if self.target_state.is_some() {
            if self.crossfade_duration <= 0.0 {
                self.finish_crossfade();
            } else {
                self.crossfade_elapsed += dt * effective_speed.abs();
                if self.crossfade_elapsed >= self.crossfade_duration {
                    self.finish_crossfade();
                }
            }
        }
    }

    fn finish_crossfade(&mut self) {
        if let Some(target) = self.target_state.take() {
            self.current_state = target;
            self.state_time = 0.0;
        }
        self.crossfade_elapsed = 0.0;
        self.crossfade_duration = 0.0;
    }
}

/// Component holding runtime animation parameters, layers, blend weights, crossfades, and speed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnimatorComponent {
    /// Whether this animator advances when [`Self::update`] is called.
    pub enabled: bool,
    /// Global playback speed multiplier applied to all layers.
    pub playback_speed: f32,
    /// Named runtime parameters ordered deterministically for serialization.
    pub parameters: BTreeMap<String, AnimatorParam>,
    /// Ordered animation layers evaluated from bottom to top.
    pub layers: Vec<AnimatorLayer>,
}

impl Default for AnimatorComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            playback_speed: 1.0,
            parameters: BTreeMap::new(),
            layers: vec![AnimatorLayer::new("Base", 1.0)],
        }
    }
}

impl AnimatorComponent {
    /// Creates a new enabled animator component with a single `"Base"` layer at weight `1.0`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the global playback speed multiplier, treating non-finite values as `0.0`.
    pub fn set_playback_speed(&mut self, speed: f32) {
        self.playback_speed = sanitize_speed(speed);
    }

    /// Sets a boolean parameter.
    pub fn set_bool(&mut self, name: impl Into<String>, value: bool) {
        self.parameters
            .insert(name.into(), AnimatorParam::Bool(value));
    }

    /// Returns the value of a boolean parameter, or `None` if missing or of another type.
    #[must_use]
    pub fn get_bool(&self, name: &str) -> Option<bool> {
        self.parameters
            .get(name)
            .copied()
            .and_then(AnimatorParam::as_bool)
    }

    /// Sets an integer parameter.
    pub fn set_int(&mut self, name: impl Into<String>, value: i32) {
        self.parameters
            .insert(name.into(), AnimatorParam::Int(value));
    }

    /// Returns the value of an integer parameter, or `None` if missing or of another type.
    #[must_use]
    pub fn get_int(&self, name: &str) -> Option<i32> {
        self.parameters
            .get(name)
            .copied()
            .and_then(AnimatorParam::as_int)
    }

    /// Sets a floating-point parameter.
    pub fn set_float(&mut self, name: impl Into<String>, value: f32) {
        self.parameters
            .insert(name.into(), AnimatorParam::Float(value));
    }

    /// Returns the value of a floating-point parameter, or `None` if missing or of another type.
    #[must_use]
    pub fn get_float(&self, name: &str) -> Option<f32> {
        self.parameters
            .get(name)
            .copied()
            .and_then(AnimatorParam::as_float)
    }

    /// Fires a trigger parameter by setting it to active (`Trigger(true)`).
    pub fn set_trigger(&mut self, name: impl Into<String>) {
        self.parameters
            .insert(name.into(), AnimatorParam::Trigger(true));
    }

    /// Resets an existing trigger parameter to inactive (`Trigger(false)`).
    ///
    /// Returns `true` if the named parameter existed and was a trigger.
    pub fn reset_trigger(&mut self, name: &str) -> bool {
        if let Some(AnimatorParam::Trigger(active)) = self.parameters.get_mut(name) {
            *active = false;
            true
        } else {
            false
        }
    }

    /// Returns `true` if the named parameter is an active trigger.
    #[must_use]
    pub fn is_trigger_set(&self, name: &str) -> bool {
        self.parameters
            .get(name)
            .copied()
            .is_some_and(AnimatorParam::is_trigger_set)
    }

    /// Consumes an active trigger parameter, resetting it to `false`.
    ///
    /// Returns `true` only if the parameter existed, was a trigger, and was active.
    pub fn consume_trigger(&mut self, name: &str) -> bool {
        if let Some(AnimatorParam::Trigger(active)) = self.parameters.get_mut(name)
            && *active
        {
            *active = false;
            return true;
        }
        false
    }

    /// Consumes all active triggers and returns their names in sorted order.
    pub fn consume_all_triggers(&mut self) -> Vec<String> {
        let mut consumed = Vec::new();
        for (name, param) in &mut self.parameters {
            if let AnimatorParam::Trigger(active) = param
                && *active
            {
                *active = false;
                consumed.push(name.clone());
            }
        }
        consumed
    }

    /// Removes a parameter by name and returns its previous value, if present.
    pub fn remove_parameter(&mut self, name: &str) -> Option<AnimatorParam> {
        self.parameters.remove(name)
    }

    /// Adds a layer, or replaces the existing layer with the same name.
    pub fn add_layer(&mut self, mut layer: AnimatorLayer) {
        layer.weight = clamp_unit(layer.weight);
        layer.speed = sanitize_speed(layer.speed);
        if let Some(existing) = self.layers.iter_mut().find(|l| l.name == layer.name) {
            *existing = layer;
        } else {
            self.layers.push(layer);
        }
    }

    /// Returns a shared reference to the named layer.
    #[must_use]
    pub fn layer(&self, name: &str) -> Option<&AnimatorLayer> {
        self.layers.iter().find(|l| l.name == name)
    }

    /// Returns a mutable reference to the named layer.
    pub fn layer_mut(&mut self, name: &str) -> Option<&mut AnimatorLayer> {
        self.layers.iter_mut().find(|l| l.name == name)
    }

    /// Sets the blend weight of the named layer, clamped to `0.0..=1.0`.
    ///
    /// Returns `true` if the layer was found.
    pub fn set_layer_weight(&mut self, name: &str, weight: f32) -> bool {
        if let Some(layer) = self.layer_mut(name) {
            layer.set_weight(weight);
            true
        } else {
            false
        }
    }

    /// Returns the blend weight of the named layer.
    #[must_use]
    pub fn layer_weight(&self, name: &str) -> Option<f32> {
        self.layer(name).map(|l| l.weight)
    }

    /// Starts a crossfade on the named layer.
    ///
    /// Returns `true` if the layer was found.
    pub fn crossfade(
        &mut self,
        layer_name: &str,
        target_state: impl Into<String>,
        duration: f32,
    ) -> bool {
        if let Some(layer) = self.layer_mut(layer_name) {
            layer.crossfade_to(target_state, duration);
            true
        } else {
            false
        }
    }

    /// Returns the normalized crossfade progress (`0.0..=1.0`) for the named layer.
    #[must_use]
    pub fn crossfade_progress(&self, layer_name: &str) -> Option<f32> {
        self.layer(layer_name)
            .map(AnimatorLayer::crossfade_progress)
    }

    /// Advances all layers by `dt` seconds using [`Self::playback_speed`].
    ///
    /// Does nothing if [`Self::enabled`] is `false` or if `dt` is non-positive/non-finite.
    pub fn update(&mut self, dt: f32) {
        if !self.enabled || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let global_speed = sanitize_speed(self.playback_speed);
        for layer in &mut self.layers {
            layer.advance(dt, global_speed);
        }
    }
}

fn clamp_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn sanitize_speed(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn default_has_enabled_base_layer() {
        let anim = AnimatorComponent::default();
        assert!(anim.enabled);
        assert!(approx_eq(anim.playback_speed, 1.0));
        assert!(anim.parameters.is_empty());
        assert_eq!(anim.layers.len(), 1);
        assert_eq!(anim.layers[0].name, "Base");
        assert!(approx_eq(anim.layer_weight("Base").unwrap(), 1.0));
    }

    #[test]
    fn typed_parameters_and_mismatched_lookups() {
        let mut anim = AnimatorComponent::new();
        anim.set_bool("grounded", true);
        anim.set_int("combo", 3);
        anim.set_float("speed", 4.5);
        anim.set_trigger("attack");

        assert_eq!(anim.get_bool("grounded"), Some(true));
        assert_eq!(anim.get_int("combo"), Some(3));
        assert!(approx_eq(anim.get_float("speed").unwrap(), 4.5));
        assert!(anim.is_trigger_set("attack"));

        // Mismatched type lookups return None instead of coercing.
        assert_eq!(anim.get_int("speed"), None);
        assert_eq!(anim.get_float("combo"), None);
        assert_eq!(anim.get_bool("attack"), None);
        assert_eq!(anim.get_bool("missing"), None);

        assert!(anim.remove_parameter("combo").is_some());
        assert_eq!(anim.get_int("combo"), None);
    }

    #[test]
    fn trigger_consume_and_reset_semantics() {
        let mut anim = AnimatorComponent::new();
        assert!(!anim.consume_trigger("jump"));
        assert!(!anim.reset_trigger("jump"));

        anim.set_trigger("jump");
        assert!(anim.is_trigger_set("jump"));
        assert!(anim.consume_trigger("jump"));
        assert!(!anim.is_trigger_set("jump"));
        assert!(!anim.consume_trigger("jump"));

        // Non-trigger parameter cannot be consumed or reset as a trigger.
        anim.set_bool("jump", true);
        assert!(!anim.consume_trigger("jump"));
        assert!(!anim.reset_trigger("jump"));
        assert_eq!(anim.get_bool("jump"), Some(true));

        anim.set_trigger("roll");
        anim.set_trigger("dash");
        let consumed = anim.consume_all_triggers();
        assert_eq!(consumed, vec!["dash".to_string(), "roll".to_string()]);
        assert!(!anim.is_trigger_set("dash"));
        assert!(!anim.is_trigger_set("roll"));

        anim.set_trigger("land");
        assert!(anim.reset_trigger("land"));
        assert!(!anim.is_trigger_set("land"));
    }

    #[test]
    fn layer_weights_are_clamped_and_sanitized() {
        let mut anim = AnimatorComponent::new();
        anim.add_layer(AnimatorLayer::new("UpperBody", 1.8));
        assert!(approx_eq(anim.layer_weight("UpperBody").unwrap(), 1.0));

        assert!(anim.set_layer_weight("UpperBody", -0.5));
        assert!(approx_eq(anim.layer_weight("UpperBody").unwrap(), 0.0));

        assert!(anim.set_layer_weight("UpperBody", f32::NAN));
        assert!(approx_eq(anim.layer_weight("UpperBody").unwrap(), 0.0));

        assert!(anim.set_layer_weight("UpperBody", 0.35));
        assert!(approx_eq(anim.layer_weight("UpperBody").unwrap(), 0.35));

        assert!(!anim.set_layer_weight("NonExistent", 0.5));
        assert_eq!(anim.layer_weight("NonExistent"), None);
    }

    #[test]
    fn crossfade_progress_and_completion() {
        let mut anim = AnimatorComponent::new();
        assert!(approx_eq(anim.crossfade_progress("Base").unwrap(), 1.0));

        assert!(anim.crossfade("Base", "Run", 0.4));
        assert!(anim.layer("Base").unwrap().is_crossfading());
        assert!(approx_eq(anim.crossfade_progress("Base").unwrap(), 0.0));

        anim.update(0.1);
        assert!(approx_eq(anim.crossfade_progress("Base").unwrap(), 0.25));
        assert!(approx_eq(anim.layer("Base").unwrap().state_time, 0.1));

        anim.update(0.3);
        let base = anim.layer("Base").unwrap();
        assert!(!base.is_crossfading());
        assert_eq!(base.current_state, "Run");
        assert!(approx_eq(base.state_time, 0.0));
        assert!(approx_eq(base.crossfade_progress(), 1.0));
    }

    #[test]
    fn zero_duration_crossfade_snaps_immediately() {
        let mut anim = AnimatorComponent::new();
        anim.layer_mut("Base").unwrap().state_time = 2.0;

        assert!(anim.crossfade("Base", "Jump", 0.0));
        let base = anim.layer("Base").unwrap();
        assert_eq!(base.current_state, "Jump");
        assert!(!base.is_crossfading());
        assert!(approx_eq(base.state_time, 0.0));
        assert!(approx_eq(base.crossfade_progress(), 1.0));

        assert!(!anim.crossfade("Missing", "Idle", 0.2));
    }

    #[test]
    fn playback_speed_pause_reverse_and_disabled() {
        let mut anim = AnimatorComponent::new();
        anim.set_playback_speed(2.0);
        anim.layer_mut("Base").unwrap().set_speed(0.5);
        anim.update(0.5);
        assert!(approx_eq(anim.layer("Base").unwrap().state_time, 0.5));

        // Zero speed pauses playback and crossfade.
        anim.crossfade("Base", "Walk", 1.0);
        anim.set_playback_speed(0.0);
        anim.update(1.0);
        assert!(approx_eq(anim.layer("Base").unwrap().state_time, 0.5));
        assert!(approx_eq(anim.crossfade_progress("Base").unwrap(), 0.0));

        // Negative speed reverses state_time while still advancing crossfade.
        anim.set_playback_speed(-1.0);
        anim.layer_mut("Base").unwrap().set_speed(1.0);
        anim.update(0.25);
        assert!(approx_eq(anim.layer("Base").unwrap().state_time, 0.25));
        assert!(approx_eq(anim.crossfade_progress("Base").unwrap(), 0.25));

        // Non-finite speeds sanitize to 0.0; disabled ignores update.
        anim.set_playback_speed(f32::INFINITY);
        assert!(approx_eq(anim.playback_speed, 0.0));
        anim.set_playback_speed(1.0);
        anim.enabled = false;
        anim.update(1.0);
        assert!(approx_eq(anim.crossfade_progress("Base").unwrap(), 0.25));

        // Non-positive or NaN dt is ignored.
        anim.enabled = true;
        anim.update(-0.5);
        anim.update(f32::NAN);
        assert!(approx_eq(anim.crossfade_progress("Base").unwrap(), 0.25));
    }

    #[test]
    fn serde_json_round_trip() {
        let mut anim = AnimatorComponent::new();
        anim.set_playback_speed(1.25);
        anim.set_bool("grounded", false);
        anim.set_int("deaths", 2);
        anim.set_float("aim_pitch", -0.3);
        anim.set_trigger("shoot");
        anim.add_layer(AnimatorLayer::new("Aim", 0.75));
        anim.crossfade("Aim", "ADS", 0.2);
        anim.update(0.05);

        let json = serde_json::to_string(&anim).unwrap();
        let restored: AnimatorComponent = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, anim);
    }
}
