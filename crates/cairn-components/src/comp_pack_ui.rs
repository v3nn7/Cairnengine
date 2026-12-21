//! Standalone UI and HUD component pack for Cairn Engine.
//!
//! Provides six serde-serializable game-engine UI components:
//! - [`ProgressBarComponent`]
//! - [`TooltipComponent`]
//! - [`CrosshairComponent`]
//! - [`MinimapMarkerComponent`]
//! - [`SubtitleCueComponent`]
//! - [`PromptBadgeComponent`]

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// A linear progress, health, stamina, or loading bar HUD element.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressBarComponent {
    /// Display label associated with the bar (for example `"Health"` or `"Loading"`).
    pub label: String,
    /// Current logical value, clamped to `[0.0, max]` when updated through helpers.
    pub current: f32,
    /// Maximum logical value.
    pub max: f32,
    /// Visually displayed value that smoothly interpolates toward `current`.
    pub displayed: f32,
    /// Exponential smoothing speed (units per second factor) for `displayed`.
    pub smooth_speed: f32,
    /// Foreground fill color in linear RGBA `[0.0, 1.0]`.
    pub fill_color: [f32; 4],
    /// Background track color in linear RGBA `[0.0, 1.0]`.
    pub background_color: [f32; 4],
    /// Whether to render a numeric percentage readout.
    pub show_percentage: bool,
    /// Whether the bar is currently visible.
    pub visible: bool,
}

impl Default for ProgressBarComponent {
    fn default() -> Self {
        Self {
            label: String::new(),
            current: 100.0,
            max: 100.0,
            displayed: 100.0,
            smooth_speed: 8.0,
            fill_color: [0.2, 0.8, 0.4, 1.0],
            background_color: [0.1, 0.1, 0.12, 0.85],
            show_percentage: false,
            visible: true,
        }
    }
}

impl ProgressBarComponent {
    /// Creates a new progress bar with `current` clamped to `[0.0, max]`.
    pub fn new(label: impl Into<String>, current: f32, max: f32) -> Self {
        let safe_max = max.max(0.0);
        let safe_current = current.clamp(0.0, safe_max);
        Self {
            label: label.into(),
            current: safe_current,
            max: safe_max,
            displayed: safe_current,
            ..Self::default()
        }
    }

    /// Returns the normalized logical value in `[0.0, 1.0]`.
    pub fn normalized(&self) -> f32 {
        if self.max <= 0.0 {
            0.0
        } else {
            (self.current / self.max).clamp(0.0, 1.0)
        }
    }

    /// Returns the normalized smoothed display value in `[0.0, 1.0]`.
    pub fn displayed_normalized(&self) -> f32 {
        if self.max <= 0.0 {
            0.0
        } else {
            (self.displayed / self.max).clamp(0.0, 1.0)
        }
    }

    /// Returns the logical fill percentage in `[0.0, 100.0]`.
    pub fn percentage(&self) -> f32 {
        self.normalized() * 100.0
    }

    /// Sets the logical value, clamped to `[0.0, self.max]`.
    pub fn set_value(&mut self, value: f32) {
        self.current = value.clamp(0.0, self.max.max(0.0));
    }

    /// Updates `max` and clamps `current` and `displayed` into the new range.
    pub fn set_max(&mut self, max: f32) {
        self.max = max.max(0.0);
        self.current = self.current.clamp(0.0, self.max);
        self.displayed = self.displayed.clamp(0.0, self.max);
    }

    /// Adds a signed delta to `current`, clamping to `[0.0, self.max]`.
    pub fn add(&mut self, delta: f32) {
        self.set_value(self.current + delta);
    }

    /// Immediately aligns the smoothed display value with `current`.
    pub fn snap_display(&mut self) {
        self.displayed = self.current;
    }

    /// Returns `true` when the bar is at or above its maximum value.
    pub fn is_full(&self) -> bool {
        self.max > 0.0 && self.current >= self.max - f32::EPSILON
    }

    /// Returns `true` when the bar is effectively empty.
    pub fn is_empty(&self) -> bool {
        self.current <= f32::EPSILON
    }

    /// Advances the smoothed display value toward `current` over `dt` seconds.
    pub fn update(&mut self, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        if self.smooth_speed <= 0.0 {
            self.displayed = self.current;
            return;
        }
        let alpha = (1.0 - (-self.smooth_speed * dt).exp()).clamp(0.0, 1.0);
        self.displayed += (self.current - self.displayed) * alpha;
        if (self.current - self.displayed).abs() < 1e-4 {
            self.displayed = self.current;
        }
    }
}

/// Hover tooltip metadata and visibility timer for interactive UI or world elements.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TooltipComponent {
    /// Short heading text for the tooltip.
    pub title: String,
    /// Detailed body description shown below the title.
    pub body: String,
    /// Delay in seconds before the tooltip appears after hovering begins.
    pub delay_secs: f32,
    /// Accumulated hover duration in seconds.
    pub hover_timer: f32,
    /// Whether the tooltip is currently visible.
    pub visible: bool,
    /// Maximum layout width in logical pixels.
    pub max_width: f32,
    /// Screen-space offset relative to the cursor or anchor in pixels.
    pub offset: Vec2,
    /// When `true`, the tooltip remains visible even when unhovered.
    pub pinned: bool,
}

impl Default for TooltipComponent {
    fn default() -> Self {
        Self {
            title: String::new(),
            body: String::new(),
            delay_secs: 0.4,
            hover_timer: 0.0,
            visible: false,
            max_width: 280.0,
            offset: Vec2::new(12.0, 12.0),
            pinned: false,
        }
    }
}

impl TooltipComponent {
    /// Creates a new tooltip with the given title and body copy.
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            ..Self::default()
        }
    }

    /// Builder helper to configure the hover delay in seconds.
    pub fn with_delay(mut self, delay_secs: f32) -> Self {
        self.delay_secs = delay_secs.max(0.0);
        self
    }

    /// Returns `true` if either `title` or `body` is non-empty.
    pub fn has_content(&self) -> bool {
        !self.title.is_empty() || !self.body.is_empty()
    }

    /// Replaces the tooltip title and body text.
    pub fn set_content(&mut self, title: impl Into<String>, body: impl Into<String>) {
        self.title = title.into();
        self.body = body.into();
    }

    /// Advances the hover timer and sets `visible = true` once `delay_secs` elapses.
    ///
    /// Returns the resulting visibility state.
    pub fn on_hover(&mut self, dt: f32) -> bool {
        if !self.has_content() {
            self.visible = false;
            return false;
        }
        if dt > 0.0 {
            self.hover_timer = (self.hover_timer + dt).min(self.delay_secs.max(0.0));
        }
        if self.hover_timer >= self.delay_secs {
            self.visible = true;
        }
        self.visible
    }

    /// Clears hover state and hides the tooltip unless it is pinned.
    pub fn on_unhover(&mut self) {
        self.hover_timer = 0.0;
        if !self.pinned {
            self.visible = false;
        }
    }

    /// Forces the tooltip visible immediately if it has content.
    pub fn show_immediately(&mut self) {
        if self.has_content() {
            self.hover_timer = self.delay_secs.max(0.0);
            self.visible = true;
        }
    }

    /// Hides the tooltip and resets its hover timer (also unpins it).
    pub fn hide(&mut self) {
        self.pinned = false;
        self.hover_timer = 0.0;
        self.visible = false;
    }

    /// Returns normalized hover progress in `[0.0, 1.0]` toward becoming visible.
    pub fn delay_progress(&self) -> f32 {
        if self.delay_secs <= 0.0 {
            if self.visible { 1.0 } else { 0.0 }
        } else {
            (self.hover_timer / self.delay_secs).clamp(0.0, 1.0)
        }
    }
}

/// Dynamic aiming reticle with bloom spread, recovery, and hit-marker timing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrosshairComponent {
    /// Visual style identifier (for example `"cross"`, `"dot"`, or `"circle"`).
    pub style: String,
    /// Resting spread radius in pixels.
    pub base_spread: f32,
    /// Current spread radius in pixels including bloom.
    pub current_spread: f32,
    /// Maximum allowed spread radius in pixels.
    pub max_spread: f32,
    /// Rate at which bloom recovers toward `base_spread` (pixels per second).
    pub recovery_rate: f32,
    /// Reticle color in linear RGBA `[0.0, 1.0]`.
    pub color: [f32; 4],
    /// Global opacity multiplier in `[0.0, 1.0]`.
    pub opacity: f32,
    /// Line thickness in pixels.
    pub thickness: f32,
    /// Inner gap offset added to `current_spread` in pixels.
    pub gap: f32,
    /// Remaining hit-marker display time in seconds.
    pub hit_marker_timer: f32,
    /// Default duration for a hit-marker flash in seconds.
    pub hit_marker_duration: f32,
    /// Whether the crosshair is currently rendered.
    pub visible: bool,
}

impl Default for CrosshairComponent {
    fn default() -> Self {
        Self {
            style: "cross".to_string(),
            base_spread: 4.0,
            current_spread: 4.0,
            max_spread: 32.0,
            recovery_rate: 24.0,
            color: [1.0, 1.0, 1.0, 1.0],
            opacity: 0.9,
            thickness: 2.0,
            gap: 4.0,
            hit_marker_timer: 0.0,
            hit_marker_duration: 0.15,
            visible: true,
        }
    }
}

impl CrosshairComponent {
    /// Creates a new crosshair with the requested visual style identifier.
    pub fn new(style: impl Into<String>) -> Self {
        Self {
            style: style.into(),
            ..Self::default()
        }
    }

    /// Expands the crosshair spread by `amount`, clamped to `[base_spread, max_spread]`.
    pub fn add_bloom(&mut self, amount: f32) {
        let min_s = self.base_spread.max(0.0);
        let max_s = self.max_spread.max(min_s);
        self.current_spread = (self.current_spread + amount.max(0.0)).clamp(min_s, max_s);
    }

    /// Activates the hit-marker indicator for `hit_marker_duration` seconds.
    pub fn trigger_hit_marker(&mut self) {
        self.hit_marker_timer = self.hit_marker_duration.max(0.0);
    }

    /// Returns `true` while the hit-marker flash is active.
    pub fn is_hit_marker_active(&self) -> bool {
        self.hit_marker_timer > 0.0
    }

    /// Returns the combined center gap including current bloom spread.
    pub fn effective_gap(&self) -> f32 {
        (self.gap + self.current_spread).max(0.0)
    }

    /// Returns normalized bloom ratio in `[0.0, 1.0]` between `base_spread` and `max_spread`.
    pub fn spread_ratio(&self) -> f32 {
        let range = self.max_spread - self.base_spread;
        if range <= 0.0 {
            0.0
        } else {
            ((self.current_spread - self.base_spread) / range).clamp(0.0, 1.0)
        }
    }

    /// Resets spread immediately back to `base_spread`.
    pub fn reset_spread(&mut self) {
        self.current_spread = self.base_spread.max(0.0);
    }

    /// Recovers bloom toward `base_spread` and decrements the hit-marker timer.
    pub fn update(&mut self, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        let target = self.base_spread.max(0.0);
        if self.current_spread > target {
            self.current_spread =
                (self.current_spread - self.recovery_rate.max(0.0) * dt).max(target);
        } else {
            self.current_spread = target;
        }
        if self.hit_marker_timer > 0.0 {
            self.hit_marker_timer = (self.hit_marker_timer - dt).max(0.0);
        }
    }
}

/// Icon marker placed on a minimap or compass HUD widget.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MinimapMarkerComponent {
    /// Icon asset or glyph identifier (for example `"objective"`, `"enemy"`, `"dot"`).
    pub icon: String,
    /// Optional short label rendered near the marker.
    pub label: String,
    /// Marker tint color in linear RGBA `[0.0, 1.0]`.
    pub color: [f32; 4],
    /// Base display scale factor.
    pub scale: f32,
    /// Draw-order priority (higher values draw on top).
    pub priority: i32,
    /// Whether the marker clamps to the minimap perimeter when out of range.
    pub clamp_to_edge: bool,
    /// Whether the icon rotates with its owning entity's yaw.
    pub rotate_with_owner: bool,
    /// Current pulse animation phase in radians.
    pub pulse_phase: f32,
    /// Pulse oscillation speed in radians per second (`0.0` disables pulsing).
    pub pulse_speed: f32,
    /// Whether the marker is currently visible.
    pub visible: bool,
    /// Local world-space offset from the owning entity position.
    pub world_offset: Vec3,
}

impl Default for MinimapMarkerComponent {
    fn default() -> Self {
        Self {
            icon: "dot".to_string(),
            label: String::new(),
            color: [1.0, 1.0, 1.0, 1.0],
            scale: 1.0,
            priority: 0,
            clamp_to_edge: false,
            rotate_with_owner: false,
            pulse_phase: 0.0,
            pulse_speed: 0.0,
            visible: true,
            world_offset: Vec3::ZERO,
        }
    }
}

impl MinimapMarkerComponent {
    /// Creates a new minimap marker with an icon key and label.
    pub fn new(icon: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            icon: icon.into(),
            label: label.into(),
            ..Self::default()
        }
    }

    /// Builder helper to set the marker RGBA color.
    pub fn with_color(mut self, color: [f32; 4]) -> Self {
        self.color = color;
        self
    }

    /// Builder helper to set the marker draw priority.
    pub fn with_priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }

    /// Enables or disables pulsing by setting `pulse_speed` (radians per second).
    pub fn set_pulsing(&mut self, speed: f32) {
        self.pulse_speed = speed.max(0.0);
        if self.pulse_speed == 0.0 {
            self.pulse_phase = 0.0;
        }
    }

    /// Returns the effective marker scale including pulse oscillation.
    pub fn pulse_scale(&self) -> f32 {
        if self.pulse_speed <= 0.0 {
            return self.scale.max(0.0);
        }
        let pulse = 1.0 + 0.15 * self.pulse_phase.sin();
        (self.scale * pulse).max(0.0)
    }

    /// Returns `true` if `self` should render above `other`.
    pub fn is_higher_priority_than(&self, other: &Self) -> bool {
        self.priority > other.priority
    }

    /// Advances the marker pulse phase over `dt` seconds.
    pub fn update(&mut self, dt: f32) {
        if dt <= 0.0 || self.pulse_speed <= 0.0 {
            return;
        }
        self.pulse_phase = (self.pulse_phase + self.pulse_speed * dt) % std::f32::consts::TAU;
    }
}

/// Timed subtitle or caption entry with fade-in and fade-out envelopes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitleCueComponent {
    /// Speaker display name (may be empty for sound captions or narration).
    pub speaker: String,
    /// Subtitle body text.
    pub text: String,
    /// Total display duration in seconds.
    pub duration_secs: f32,
    /// Elapsed playback time in seconds.
    pub elapsed_secs: f32,
    /// Fade-in duration in seconds at the start of the cue.
    pub fade_in_secs: f32,
    /// Fade-out duration in seconds at the end of the cue.
    pub fade_out_secs: f32,
    /// Whether this cue is currently playing.
    pub active: bool,
    /// Priority used when resolving overlapping subtitle cues.
    pub priority: i32,
    /// Color tint for the speaker prefix in linear RGBA `[0.0, 1.0]`.
    pub speaker_color: [f32; 4],
}

impl Default for SubtitleCueComponent {
    fn default() -> Self {
        Self {
            speaker: String::new(),
            text: String::new(),
            duration_secs: 3.0,
            elapsed_secs: 0.0,
            fade_in_secs: 0.2,
            fade_out_secs: 0.3,
            active: false,
            priority: 0,
            speaker_color: [1.0, 1.0, 1.0, 1.0],
        }
    }
}

impl SubtitleCueComponent {
    /// Creates a new inactive subtitle cue with the given speaker, text, and duration.
    pub fn new(speaker: impl Into<String>, text: impl Into<String>, duration_secs: f32) -> Self {
        Self {
            speaker: speaker.into(),
            text: text.into(),
            duration_secs: duration_secs.max(0.0),
            ..Self::default()
        }
    }

    /// Starts or restarts playback from the beginning.
    pub fn play(&mut self) {
        self.elapsed_secs = 0.0;
        self.active = self.duration_secs > 0.0 && !self.text.is_empty();
    }

    /// Stops playback and resets elapsed time.
    pub fn stop(&mut self) {
        self.active = false;
        self.elapsed_secs = 0.0;
    }

    /// Returns `true` when the cue has reached or passed its total duration.
    pub fn is_finished(&self) -> bool {
        self.elapsed_secs >= self.duration_secs
    }

    /// Returns remaining playback time in seconds.
    pub fn remaining(&self) -> f32 {
        (self.duration_secs - self.elapsed_secs).max(0.0)
    }

    /// Returns normalized playback progress in `[0.0, 1.0]`.
    pub fn progress(&self) -> f32 {
        if self.duration_secs <= 0.0 {
            1.0
        } else {
            (self.elapsed_secs / self.duration_secs).clamp(0.0, 1.0)
        }
    }

    /// Computes the current opacity in `[0.0, 1.0]` including fade-in/fade-out envelopes.
    pub fn alpha(&self) -> f32 {
        if !self.active || self.duration_secs <= 0.0 || self.elapsed_secs >= self.duration_secs {
            return 0.0;
        }
        let fade_in = if self.fade_in_secs > 0.0 {
            (self.elapsed_secs / self.fade_in_secs).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let remaining = self.duration_secs - self.elapsed_secs;
        let fade_out = if self.fade_out_secs > 0.0 {
            (remaining / self.fade_out_secs).clamp(0.0, 1.0)
        } else {
            1.0
        };
        fade_in.min(fade_out)
    }

    /// Formats the cue as `"Speaker: text"` when a speaker is set, otherwise just `text`.
    pub fn formatted_line(&self) -> String {
        if self.speaker.is_empty() {
            self.text.clone()
        } else {
            format!("{}: {}", self.speaker, self.text)
        }
    }

    /// Advances playback by `dt` seconds. Returns `true` while still active.
    pub fn update(&mut self, dt: f32) -> bool {
        if !self.active {
            return false;
        }
        if dt > 0.0 {
            self.elapsed_secs = (self.elapsed_secs + dt).min(self.duration_secs.max(0.0));
        }
        if self.is_finished() {
            self.active = false;
        }
        self.active
    }
}

/// Interactive input prompt badge (for example `[E] Open Door` or hold-to-interact).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptBadgeComponent {
    /// Logical input action identifier (for example `"interact"`).
    pub action_name: String,
    /// Display glyph or key label (for example `"E"`, `"F"`, `"X"`).
    pub key_glyph: String,
    /// Human-readable verb or description next to the key badge.
    pub label: String,
    /// Required hold duration in seconds (`0.0` for instant press).
    pub hold_duration: f32,
    /// Current hold accumulation in seconds.
    pub hold_elapsed: f32,
    /// Whether the prompt can currently be triggered.
    pub enabled: bool,
    /// Whether the prompt is currently visible.
    pub visible: bool,
    /// Remaining cooldown time in seconds before re-triggering.
    pub cooldown_remaining: f32,
    /// Cooldown duration applied after triggering in seconds.
    pub cooldown_duration: f32,
}

impl Default for PromptBadgeComponent {
    fn default() -> Self {
        Self {
            action_name: String::new(),
            key_glyph: String::new(),
            label: String::new(),
            hold_duration: 0.0,
            hold_elapsed: 0.0,
            enabled: true,
            visible: true,
            cooldown_remaining: 0.0,
            cooldown_duration: 0.0,
        }
    }
}

impl PromptBadgeComponent {
    /// Creates a new interactive prompt badge.
    pub fn new(
        action_name: impl Into<String>,
        key_glyph: impl Into<String>,
        label: impl Into<String>,
    ) -> Self {
        Self {
            action_name: action_name.into(),
            key_glyph: key_glyph.into(),
            label: label.into(),
            ..Self::default()
        }
    }

    /// Builder helper to require holding the input for `duration_secs`.
    pub fn with_hold(mut self, duration_secs: f32) -> Self {
        self.hold_duration = duration_secs.max(0.0);
        self
    }

    /// Builder helper to set the post-trigger cooldown duration in seconds.
    pub fn with_cooldown(mut self, duration_secs: f32) -> Self {
        self.cooldown_duration = duration_secs.max(0.0);
        self
    }

    /// Returns `true` when this prompt requires holding rather than a single tap.
    pub fn requires_hold(&self) -> bool {
        self.hold_duration > 0.0
    }

    /// Returns normalized hold completion progress in `[0.0, 1.0]`.
    pub fn hold_progress(&self) -> f32 {
        if self.hold_duration <= 0.0 {
            0.0
        } else {
            (self.hold_elapsed / self.hold_duration).clamp(0.0, 1.0)
        }
    }

    /// Returns `true` while the prompt is cooling down after activation.
    pub fn is_on_cooldown(&self) -> bool {
        self.cooldown_remaining > 0.0
    }

    /// Returns `true` when the prompt is enabled, visible, and not on cooldown.
    pub fn is_interactable(&self) -> bool {
        self.enabled && self.visible && !self.is_on_cooldown()
    }

    /// Starts the configured cooldown timer.
    pub fn trigger_cooldown(&mut self) {
        self.cooldown_remaining = self.cooldown_duration.max(0.0);
        self.hold_elapsed = 0.0;
    }

    /// Updates hold state for the current frame.
    ///
    /// Returns `true` on the frame the prompt triggers (either immediately when
    /// `hold_duration == 0.0`, or when `hold_elapsed` reaches `hold_duration`).
    pub fn advance_hold(&mut self, dt: f32, held: bool) -> bool {
        if !self.is_interactable() {
            self.hold_elapsed = 0.0;
            return false;
        }
        if !held {
            self.hold_elapsed = 0.0;
            return false;
        }
        if !self.requires_hold() {
            self.trigger_cooldown();
            return true;
        }
        if dt > 0.0 {
            self.hold_elapsed = (self.hold_elapsed + dt).min(self.hold_duration);
        }
        if self.hold_elapsed >= self.hold_duration {
            self.trigger_cooldown();
            return true;
        }
        false
    }

    /// Ticks down the cooldown timer over `dt` seconds.
    pub fn update(&mut self, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        if self.cooldown_remaining > 0.0 {
            self.cooldown_remaining = (self.cooldown_remaining - dt).max(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_bar_clamping_smoothing_and_serde() {
        let mut bar = ProgressBarComponent::new("Health", 150.0, 100.0);
        assert!(bar.is_full());
        assert!((bar.normalized() - 1.0).abs() < 1e-6);

        bar.set_value(50.0);
        assert!((bar.percentage() - 50.0).abs() < 1e-4);
        bar.update(0.1);
        assert!(bar.displayed < 100.0 && bar.displayed > 50.0);
        assert!(bar.displayed_normalized() > 0.5);

        bar.add(-80.0);
        assert!(bar.is_empty());
        bar.set_max(200.0);
        bar.set_value(200.0);
        bar.snap_display();
        assert!((bar.displayed - 200.0).abs() < 1e-6);

        let json = serde_json::to_string(&bar).expect("serialize ProgressBarComponent");
        let back: ProgressBarComponent =
            serde_json::from_str(&json).expect("deserialize ProgressBarComponent");
        assert_eq!(back.label, "Health");
        assert!((back.max - 200.0).abs() < 1e-6);
    }

    #[test]
    fn tooltip_hover_delay_pin_and_serde() {
        let mut tip = TooltipComponent::new("Sword", "Deals 15 slash damage.").with_delay(0.5);
        assert!(tip.has_content());
        assert!(!tip.on_hover(0.25));
        assert!((tip.delay_progress() - 0.5).abs() < 1e-6);
        assert!(tip.on_hover(0.3));
        assert!(tip.visible);

        tip.pinned = true;
        tip.on_unhover();
        assert!(tip.visible);

        tip.hide();
        assert!(!tip.visible);
        assert!(!tip.pinned);

        tip.set_content("", "");
        tip.show_immediately();
        assert!(!tip.visible);

        tip.set_content("Shield", "Blocks incoming attacks.");
        let json = serde_json::to_string(&tip).expect("serialize TooltipComponent");
        let back: TooltipComponent =
            serde_json::from_str(&json).expect("deserialize TooltipComponent");
        assert_eq!(back.title, "Shield");
    }

    #[test]
    fn crosshair_bloom_recovery_hit_marker_and_serde() {
        let mut crosshair = CrosshairComponent::new("dot");
        assert!((crosshair.spread_ratio() - 0.0).abs() < 1e-6);
        crosshair.add_bloom(14.0);
        assert!(crosshair.spread_ratio() > 0.4);
        assert!(crosshair.effective_gap() > crosshair.gap + crosshair.base_spread);

        crosshair.trigger_hit_marker();
        assert!(crosshair.is_hit_marker_active());

        crosshair.update(0.2);
        assert!(!crosshair.is_hit_marker_active());
        assert!(crosshair.current_spread < 18.0);

        crosshair.reset_spread();
        assert!((crosshair.current_spread - crosshair.base_spread).abs() < 1e-6);

        let json = serde_json::to_string(&crosshair).expect("serialize CrosshairComponent");
        let back: CrosshairComponent =
            serde_json::from_str(&json).expect("deserialize CrosshairComponent");
        assert_eq!(back.style, "dot");
    }

    #[test]
    fn minimap_marker_priority_pulse_and_serde() {
        let mut objective = MinimapMarkerComponent::new("star", "Extract")
            .with_color([1.0, 0.8, 0.1, 1.0])
            .with_priority(10);
        let dot = MinimapMarkerComponent::default();
        assert!(objective.is_higher_priority_than(&dot));

        objective.set_pulsing(4.0);
        objective.update(std::f32::consts::FRAC_PI_2 / 4.0);
        assert!(objective.pulse_scale() > objective.scale);

        objective.set_pulsing(0.0);
        assert!((objective.pulse_scale() - objective.scale).abs() < 1e-6);

        let json = serde_json::to_string(&objective).expect("serialize MinimapMarkerComponent");
        let back: MinimapMarkerComponent =
            serde_json::from_str(&json).expect("deserialize MinimapMarkerComponent");
        assert_eq!(back.icon, "star");
        assert_eq!(back.priority, 10);
    }

    #[test]
    fn subtitle_cue_playback_fade_and_serde() {
        let mut cue = SubtitleCueComponent::new("Guide", "Watch your step.", 2.0);
        cue.fade_in_secs = 0.5;
        cue.fade_out_secs = 0.5;
        cue.play();
        assert!(cue.active);
        assert_eq!(cue.formatted_line(), "Guide: Watch your step.");

        assert!(cue.update(0.25));
        assert!((cue.alpha() - 0.5).abs() < 1e-5);
        assert!(cue.update(0.75));
        assert!((cue.alpha() - 1.0).abs() < 1e-5);
        assert!((cue.progress() - 0.5).abs() < 1e-5);
        assert!((cue.remaining() - 1.0).abs() < 1e-5);

        assert!(!cue.update(1.5));
        assert!(cue.is_finished());
        assert!((cue.alpha() - 0.0).abs() < 1e-6);

        cue.stop();
        assert!(!cue.active);

        let json = serde_json::to_string(&cue).expect("serialize SubtitleCueComponent");
        let back: SubtitleCueComponent =
            serde_json::from_str(&json).expect("deserialize SubtitleCueComponent");
        assert_eq!(back.speaker, "Guide");
        assert_eq!(back.text, "Watch your step.");
    }

    #[test]
    fn prompt_badge_hold_cooldown_and_serde() {
        let mut prompt = PromptBadgeComponent::new("interact", "E", "Unlock")
            .with_hold(1.0)
            .with_cooldown(0.5);
        assert!(prompt.requires_hold());
        assert!(prompt.is_interactable());

        assert!(!prompt.advance_hold(0.4, true));
        assert!((prompt.hold_progress() - 0.4).abs() < 1e-6);
        assert!(!prompt.advance_hold(0.2, false));
        assert!((prompt.hold_progress() - 0.0).abs() < 1e-6);

        assert!(prompt.advance_hold(1.0, true));
        assert!(prompt.is_on_cooldown());
        assert!(!prompt.is_interactable());

        prompt.update(0.6);
        assert!(!prompt.is_on_cooldown());
        assert!(prompt.is_interactable());

        let mut tap = PromptBadgeComponent::new("jump", "Space", "Jump");
        assert!(tap.advance_hold(0.016, true));

        let json = serde_json::to_string(&prompt).expect("serialize PromptBadgeComponent");
        let back: PromptBadgeComponent =
            serde_json::from_str(&json).expect("deserialize PromptBadgeComponent");
        assert_eq!(back.action_name, "interact");
        assert_eq!(back.key_glyph, "E");
    }
}
