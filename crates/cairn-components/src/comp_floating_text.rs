//! World-space floating text popups for damage numbers, heals, and status labels.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Semantic category for a floating text popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FloatingTextStyle {
    /// Standard damage number popup.
    #[default]
    Damage,
    /// Emphasized critical hit popup.
    Critical,
    /// Healing or restoration popup.
    Heal,
    /// Status effect label (e.g. `"STUNNED"`, `"POISON"`).
    Status,
    /// User-defined popup style.
    Custom,
}

/// Scale animation curve evaluated over a popup's normalized lifetime `t` in `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ScaleCurve {
    /// Constant scale multiplier of `1.0`.
    Constant,
    /// Linearly shrinks from `1.0` to `0.0`.
    LinearShrink,
    /// Starts small (`0.5`), eases out to `1.0`.
    EaseOutGrow,
    /// Pops in past `1.0`, settles to hold, then shrinks slightly at exit.
    #[default]
    PopInHoldOut,
    /// Subtle pulse around `1.0` peaking at mid-life.
    Pulse,
}

impl ScaleCurve {
    /// Evaluates the scale multiplier at normalized lifetime `t` (clamped to `[0.0, 1.0]`).
    pub fn sample(self, t: f32) -> f32 {
        let t = if t.is_nan() { 0.0 } else { sanitize_unit(t) };
        match self {
            Self::Constant => 1.0,
            Self::LinearShrink => 1.0 - t,
            Self::EaseOutGrow => {
                let inv = 1.0 - t;
                0.5 + 0.5 * (1.0 - inv * inv)
            }
            Self::PopInHoldOut => {
                if t < 0.15 {
                    let u = t / 0.15;
                    let ease = 1.0 - (1.0 - u) * (1.0 - u);
                    0.5 + 0.75 * ease
                } else if t < 0.30 {
                    let u = (t - 0.15) / 0.15;
                    1.25 - 0.25 * u
                } else if t < 0.80 {
                    1.0
                } else {
                    let u = (t - 0.80) / 0.20;
                    1.0 - 0.4 * u
                }
            }
            Self::Pulse => 1.0 + 0.25 * (std::f32::consts::PI * t).sin(),
        }
    }
}

/// Alpha opacity curve evaluated over a popup's normalized lifetime `t` in `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AlphaCurve {
    /// Constant opacity of `1.0`.
    Constant,
    /// Linearly fades from `1.0` to `0.0` across the entire lifetime.
    LinearFade,
    /// Stays mostly visible early, then fades out smoothly (quadratic ease-in).
    EaseInFade,
    /// Holds full opacity until `65%` of lifetime, then fades linearly to `0.0`.
    #[default]
    HoldThenFade,
    /// Fades in during the first `15%`, holds until `70%`, then fades out.
    FadeInOut,
}

impl AlphaCurve {
    /// Evaluates the alpha multiplier at normalized lifetime `t` (clamped to `[0.0, 1.0]`).
    pub fn sample(self, t: f32) -> f32 {
        let t = sanitize_unit(t);
        match self {
            Self::Constant => 1.0,
            Self::LinearFade => 1.0 - t,
            Self::EaseInFade => 1.0 - t * t,
            Self::HoldThenFade => {
                if t <= 0.65 {
                    1.0
                } else {
                    (1.0 - (t - 0.65) / 0.35).clamp(0.0, 1.0)
                }
            }
            Self::FadeInOut => {
                if t < 0.15 {
                    (t / 0.15).clamp(0.0, 1.0)
                } else if t <= 0.70 {
                    1.0
                } else {
                    (1.0 - (t - 0.70) / 0.30).clamp(0.0, 1.0)
                }
            }
        }
    }
}

/// A single world-space floating text popup component.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FloatingTextComponent {
    /// Displayed text content (damage value, heal amount, or status label).
    pub text: String,
    /// Current world-space anchor position.
    pub position: Vec3,
    /// Linear velocity in world units per second.
    pub velocity: Vec3,
    /// Vertical acceleration applied to `velocity.y` each second.
    pub gravity: f32,
    /// Linear velocity damping factor (`>= 0.0`).
    pub drag: f32,
    /// Base RGBA color in `[0.0, 1.0]`; alpha is modulated by `alpha_curve`.
    pub color: [f32; 4],
    /// Base scale multiplier before applying `scale_curve`.
    pub base_scale: f32,
    /// Scale curve sampled across the popup's lifetime.
    pub scale_curve: ScaleCurve,
    /// Alpha curve sampled across the popup's lifetime.
    pub alpha_curve: AlphaCurve,
    /// Elapsed lifetime in seconds.
    pub age: f32,
    /// Total lifetime in seconds before cleanup.
    pub lifetime: f32,
    /// Semantic popup style.
    pub style: FloatingTextStyle,
    /// Whether the popup is still active.
    pub active: bool,
}

impl Default for FloatingTextComponent {
    fn default() -> Self {
        Self {
            text: String::new(),
            position: Vec3::ZERO,
            velocity: Vec3::new(0.0, 1.5, 0.0),
            gravity: 0.0,
            drag: 0.0,
            color: [1.0, 1.0, 1.0, 1.0],
            base_scale: 1.0,
            scale_curve: ScaleCurve::default(),
            alpha_curve: AlphaCurve::default(),
            age: 0.0,
            lifetime: 1.0,
            style: FloatingTextStyle::default(),
            active: true,
        }
    }
}

impl FloatingTextComponent {
    /// Creates a new floating text popup at `position` with the given `lifetime` (seconds).
    pub fn new(text: impl Into<String>, position: Vec3, lifetime: f32) -> Self {
        let clamped_lifetime = if lifetime.is_finite() {
            lifetime.max(0.0)
        } else {
            0.0
        };
        Self {
            text: text.into(),
            position,
            lifetime: clamped_lifetime,
            active: clamped_lifetime > 0.0,
            ..Self::default()
        }
    }

    /// Creates a standard damage popup with upward drift.
    pub fn damage(text: impl Into<String>, position: Vec3) -> Self {
        Self::new(text, position, 0.9)
            .with_style(FloatingTextStyle::Damage)
            .with_velocity(Vec3::new(0.0, 1.6, 0.0))
            .with_color([1.0, 0.92, 0.85, 1.0])
            .with_base_scale(1.0)
            .with_scale_curve(ScaleCurve::PopInHoldOut)
            .with_alpha_curve(AlphaCurve::HoldThenFade)
    }

    /// Creates an emphasized critical-hit popup.
    pub fn critical(text: impl Into<String>, position: Vec3) -> Self {
        Self::new(text, position, 1.2)
            .with_style(FloatingTextStyle::Critical)
            .with_velocity(Vec3::new(0.0, 2.2, 0.0))
            .with_color([1.0, 0.35, 0.15, 1.0])
            .with_base_scale(1.5)
            .with_scale_curve(ScaleCurve::PopInHoldOut)
            .with_alpha_curve(AlphaCurve::HoldThenFade)
    }

    /// Creates a healing popup in green with gentle upward rise.
    pub fn heal(text: impl Into<String>, position: Vec3) -> Self {
        Self::new(text, position, 1.0)
            .with_style(FloatingTextStyle::Heal)
            .with_velocity(Vec3::new(0.0, 1.3, 0.0))
            .with_color([0.3, 0.95, 0.45, 1.0])
            .with_base_scale(1.0)
            .with_scale_curve(ScaleCurve::EaseOutGrow)
            .with_alpha_curve(AlphaCurve::HoldThenFade)
    }

    /// Creates a status popup with fade-in/fade-out opacity.
    pub fn status(text: impl Into<String>, position: Vec3) -> Self {
        Self::new(text, position, 1.4)
            .with_style(FloatingTextStyle::Status)
            .with_velocity(Vec3::new(0.0, 1.0, 0.0))
            .with_color([0.95, 0.85, 0.3, 1.0])
            .with_base_scale(0.95)
            .with_scale_curve(ScaleCurve::Pulse)
            .with_alpha_curve(AlphaCurve::FadeInOut)
    }

    /// Sets the popup velocity.
    pub fn with_velocity(mut self, velocity: Vec3) -> Self {
        self.velocity = velocity;
        self
    }

    /// Sets vertical gravity acceleration.
    pub fn with_gravity(mut self, gravity: f32) -> Self {
        self.gravity = if gravity.is_finite() { gravity } else { 0.0 };
        self
    }

    /// Sets linear velocity drag (`>= 0.0`).
    pub fn with_drag(mut self, drag: f32) -> Self {
        self.drag = if drag.is_finite() { drag.max(0.0) } else { 0.0 };
        self
    }

    /// Sets the base RGBA color.
    pub fn with_color(mut self, color: [f32; 4]) -> Self {
        self.color = color;
        self
    }

    /// Sets the base scale multiplier (`>= 0.0`).
    pub fn with_base_scale(mut self, base_scale: f32) -> Self {
        self.base_scale = if base_scale.is_finite() {
            base_scale.max(0.0)
        } else {
            0.0
        };
        self
    }

    /// Sets the scale animation curve.
    pub fn with_scale_curve(mut self, curve: ScaleCurve) -> Self {
        self.scale_curve = curve;
        self
    }

    /// Sets the alpha opacity curve.
    pub fn with_alpha_curve(mut self, curve: AlphaCurve) -> Self {
        self.alpha_curve = curve;
        self
    }

    /// Sets the semantic style.
    pub fn with_style(mut self, style: FloatingTextStyle) -> Self {
        self.style = style;
        self
    }

    /// Returns normalized lifetime progress in `[0.0, 1.0]`.
    pub fn normalized_age(&self) -> f32 {
        if !self.lifetime.is_finite() || self.lifetime <= 0.0 {
            return 1.0;
        }
        sanitize_unit(self.age / self.lifetime)
    }

    /// Returns `true` if the popup is inactive or has reached/exceeded its lifetime.
    pub fn is_expired(&self) -> bool {
        !self.active
            || !self.lifetime.is_finite()
            || self.lifetime <= 0.0
            || self.age >= self.lifetime
    }

    /// Returns the evaluated world-space scale at the current age.
    pub fn current_scale(&self) -> f32 {
        self.base_scale * self.scale_curve.sample(self.normalized_age())
    }

    /// Returns the evaluated alpha opacity in `[0.0, 1.0]` at the current age.
    pub fn current_alpha(&self) -> f32 {
        (self.color[3] * self.alpha_curve.sample(self.normalized_age())).clamp(0.0, 1.0)
    }

    /// Returns the base RGB color combined with the current evaluated alpha.
    pub fn current_color(&self) -> [f32; 4] {
        [
            self.color[0],
            self.color[1],
            self.color[2],
            self.current_alpha(),
        ]
    }

    /// Advances motion and lifetime by `dt` seconds.
    ///
    /// Non-positive or non-finite `dt` values, as well as already-expired popups, are ignored.
    pub fn update(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 || self.is_expired() {
            return;
        }

        self.velocity.y += self.gravity * dt;
        if self.drag > 0.0 {
            let damping = (1.0 - self.drag * dt).max(0.0);
            self.velocity *= damping;
        }
        self.position += self.velocity * dt;
        self.age += dt;
        if self.age >= self.lifetime {
            self.age = self.lifetime;
            self.active = false;
        }
    }

    /// Immediately marks the popup inactive for cleanup.
    pub fn kill(&mut self) {
        self.active = false;
    }
}

/// Pool managing active world-space floating text popups and lifetime cleanup.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FloatingTextPool {
    /// Active floating text entries.
    pub entries: Vec<FloatingTextComponent>,
    /// Maximum number of retained entries (`0` means unlimited).
    pub max_entries: usize,
}

impl Default for FloatingTextPool {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            max_entries: 256,
        }
    }
}

impl FloatingTextPool {
    /// Creates an empty pool with the given capacity limit (`0` = unlimited).
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: Vec::new(),
            max_entries,
        }
    }

    /// Spawns a popup into the pool, returning its index if accepted.
    ///
    /// Already-expired entries are rejected (`None`). When `max_entries > 0` and the pool
    /// is full, the oldest entry is evicted first.
    pub fn spawn(&mut self, entry: FloatingTextComponent) -> Option<usize> {
        if entry.is_expired() {
            return None;
        }
        if self.max_entries > 0 && self.entries.len() >= self.max_entries {
            self.entries.remove(0);
        }
        let idx = self.entries.len();
        self.entries.push(entry);
        Some(idx)
    }

    /// Spawns a standard damage popup at `position`.
    pub fn spawn_damage(&mut self, text: impl Into<String>, position: Vec3) -> Option<usize> {
        self.spawn(FloatingTextComponent::damage(text, position))
    }

    /// Spawns a critical-hit popup at `position`.
    pub fn spawn_critical(&mut self, text: impl Into<String>, position: Vec3) -> Option<usize> {
        self.spawn(FloatingTextComponent::critical(text, position))
    }

    /// Spawns a healing popup at `position`.
    pub fn spawn_heal(&mut self, text: impl Into<String>, position: Vec3) -> Option<usize> {
        self.spawn(FloatingTextComponent::heal(text, position))
    }

    /// Spawns a status label popup at `position`.
    pub fn spawn_status(&mut self, text: impl Into<String>, position: Vec3) -> Option<usize> {
        self.spawn(FloatingTextComponent::status(text, position))
    }

    /// Advances every popup by `dt` seconds and removes expired entries.
    pub fn update(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            self.cleanup_expired();
            return;
        }
        for entry in &mut self.entries {
            entry.update(dt);
        }
        self.entries.retain(|e| !e.is_expired());
    }

    /// Removes all expired or inactive entries and returns the number removed.
    pub fn cleanup_expired(&mut self) -> usize {
        let before = self.entries.len();
        self.entries.retain(|e| !e.is_expired());
        before - self.entries.len()
    }

    /// Removes all entries from the pool.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Returns the total number of entries currently stored.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no entries are stored.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the count of non-expired entries.
    pub fn active_count(&self) -> usize {
        self.entries.iter().filter(|e| !e.is_expired()).count()
    }

    /// Iterates over all entries in the pool.
    pub fn iter(&self) -> std::slice::Iter<'_, FloatingTextComponent> {
        self.entries.iter()
    }

    /// Mutably iterates over all entries in the pool.
    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, FloatingTextComponent> {
        self.entries.iter_mut()
    }

    /// Returns references to active entries sorted back-to-front relative to `camera_pos`.
    pub fn sorted_by_distance_desc(&self, camera_pos: Vec3) -> Vec<&FloatingTextComponent> {
        let mut refs: Vec<&FloatingTextComponent> =
            self.entries.iter().filter(|e| !e.is_expired()).collect();
        refs.sort_by(|a, b| {
            let da = a.position.distance_squared(camera_pos);
            let db = b.position.distance_squared(camera_pos);
            db.total_cmp(&da)
        });
        refs
    }
}

fn sanitize_unit(t: f32) -> f32 {
    if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else if t.is_sign_positive() {
        1.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn scale_curves_endpoints_and_bounds() {
        assert!(approx_eq(ScaleCurve::Constant.sample(0.0), 1.0, 1e-6));
        assert!(approx_eq(ScaleCurve::Constant.sample(1.0), 1.0, 1e-6));

        assert!(approx_eq(ScaleCurve::LinearShrink.sample(0.0), 1.0, 1e-6));
        assert!(approx_eq(ScaleCurve::LinearShrink.sample(0.5), 0.5, 1e-6));
        assert!(approx_eq(ScaleCurve::LinearShrink.sample(1.0), 0.0, 1e-6));

        assert!(approx_eq(ScaleCurve::EaseOutGrow.sample(0.0), 0.5, 1e-6));
        assert!(approx_eq(ScaleCurve::EaseOutGrow.sample(1.0), 1.0, 1e-6));

        let pop = ScaleCurve::PopInHoldOut;
        assert!(approx_eq(pop.sample(0.0), 0.5, 1e-5));
        assert!(approx_eq(pop.sample(0.15), 1.25, 1e-4));
        assert!(approx_eq(pop.sample(0.30), 1.0, 1e-4));
        assert!(approx_eq(pop.sample(0.50), 1.0, 1e-4));
        assert!(approx_eq(pop.sample(1.0), 0.6, 1e-4));

        assert!(approx_eq(ScaleCurve::Pulse.sample(0.0), 1.0, 1e-5));
        assert!(approx_eq(ScaleCurve::Pulse.sample(0.5), 1.25, 1e-5));
        assert!(approx_eq(ScaleCurve::Pulse.sample(1.0), 1.0, 1e-5));

        // Non-finite inputs clamp cleanly.
        assert!(approx_eq(
            ScaleCurve::LinearShrink.sample(f32::NAN),
            1.0,
            1e-6
        ));
        assert!(approx_eq(
            ScaleCurve::LinearShrink.sample(f32::INFINITY),
            0.0,
            1e-6
        ));
        assert!(approx_eq(
            ScaleCurve::LinearShrink.sample(f32::NEG_INFINITY),
            1.0,
            1e-6
        ));
    }

    #[test]
    fn alpha_curves_endpoints_and_segments() {
        assert!(approx_eq(AlphaCurve::Constant.sample(0.5), 1.0, 1e-6));
        assert!(approx_eq(AlphaCurve::LinearFade.sample(0.0), 1.0, 1e-6));
        assert!(approx_eq(AlphaCurve::LinearFade.sample(1.0), 0.0, 1e-6));

        assert!(approx_eq(AlphaCurve::EaseInFade.sample(0.0), 1.0, 1e-6));
        assert!(approx_eq(AlphaCurve::EaseInFade.sample(0.5), 0.75, 1e-6));
        assert!(approx_eq(AlphaCurve::EaseInFade.sample(1.0), 0.0, 1e-6));

        let hold = AlphaCurve::HoldThenFade;
        assert!(approx_eq(hold.sample(0.0), 1.0, 1e-6));
        assert!(approx_eq(hold.sample(0.65), 1.0, 1e-6));
        assert!(approx_eq(hold.sample(1.0), 0.0, 1e-6));
        assert!(hold.sample(0.825) > 0.45 && hold.sample(0.825) < 0.55);

        let fio = AlphaCurve::FadeInOut;
        assert!(approx_eq(fio.sample(0.0), 0.0, 1e-6));
        assert!(approx_eq(fio.sample(0.15), 1.0, 1e-6));
        assert!(approx_eq(fio.sample(0.5), 1.0, 1e-6));
        assert!(approx_eq(fio.sample(0.70), 1.0, 1e-6));
        assert!(approx_eq(fio.sample(1.0), 0.0, 1e-6));
    }

    #[test]
    fn component_motion_gravity_drag_and_expiry() {
        let mut popup = FloatingTextComponent::new("42", Vec3::new(1.0, 2.0, 3.0), 1.0)
            .with_velocity(Vec3::new(0.0, 2.0, 0.0))
            .with_gravity(-1.0)
            .with_drag(0.0);

        popup.update(0.5);
        assert!(approx_eq(popup.velocity.y, 1.5, 1e-6));
        assert!(approx_eq(popup.position.y, 2.75, 1e-6));
        assert!(approx_eq(popup.age, 0.5, 1e-6));
        assert!(!popup.is_expired());

        // Non-positive and non-finite dt are ignored.
        popup.update(0.0);
        popup.update(-1.0);
        popup.update(f32::NAN);
        popup.update(f32::INFINITY);
        assert!(approx_eq(popup.age, 0.5, 1e-6));

        // Advancing past lifetime clamps age and marks inactive.
        popup.update(2.0);
        assert!(approx_eq(popup.age, 1.0, 1e-6));
        assert!(popup.is_expired());
        assert!(!popup.active);
    }

    #[test]
    fn high_drag_clamps_velocity_without_reversing() {
        let mut popup = FloatingTextComponent::new("MISS", Vec3::ZERO, 2.0)
            .with_velocity(Vec3::new(0.0, 4.0, 0.0))
            .with_drag(100.0);
        popup.update(0.5);
        assert!(approx_eq(popup.velocity.y, 0.0, 1e-6));
        assert!(approx_eq(popup.position.y, 0.0, 1e-6));
    }

    #[test]
    fn zero_or_invalid_lifetime_is_immediately_expired() {
        let p0 = FloatingTextComponent::new("0", Vec3::ZERO, 0.0);
        assert!(p0.is_expired());
        assert!(approx_eq(p0.normalized_age(), 1.0, 1e-6));

        let p_neg = FloatingTextComponent::new("-1", Vec3::ZERO, -2.0);
        assert!(p_neg.is_expired());

        let p_nan = FloatingTextComponent::new("nan", Vec3::ZERO, f32::NAN);
        assert!(p_nan.is_expired());
    }

    #[test]
    fn pool_spawns_evicts_and_cleans_up() {
        let mut pool = FloatingTextPool::new(2);
        assert!(pool.is_empty());

        // Expired entry is rejected.
        assert!(
            pool.spawn(FloatingTextComponent::new("dead", Vec3::ZERO, 0.0))
                .is_none()
        );
        assert_eq!(pool.len(), 0);

        pool.spawn_damage("10", Vec3::new(0.0, 0.0, 0.0));
        pool.spawn_heal("+5", Vec3::new(0.0, 1.0, 0.0));
        assert_eq!(pool.len(), 2);

        // Exceeding max_entries evicts oldest entry ("10").
        pool.spawn_critical("99!", Vec3::new(0.0, 2.0, 0.0));
        assert_eq!(pool.len(), 2);
        assert_eq!(pool.entries[0].text, "+5");
        assert_eq!(pool.entries[1].text, "99!");

        // Heal lifetime is 1.0s, critical is 1.2s.
        pool.update(1.05);
        assert_eq!(pool.len(), 1);
        assert_eq!(pool.entries[0].text, "99!");

        // Kill manually and verify cleanup_expired count.
        pool.entries[0].kill();
        assert_eq!(pool.active_count(), 0);
        assert_eq!(pool.cleanup_expired(), 1);
        assert!(pool.is_empty());
    }

    #[test]
    fn pool_sorts_back_to_front_by_distance() {
        let mut pool = FloatingTextPool::new(10);
        pool.spawn_damage("near", Vec3::new(0.0, 0.0, 1.0));
        pool.spawn_damage("far", Vec3::new(0.0, 0.0, 10.0));
        pool.spawn_damage("mid", Vec3::new(0.0, 0.0, 5.0));

        let sorted = pool.sorted_by_distance_desc(Vec3::ZERO);
        let labels: Vec<&str> = sorted.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(labels, vec!["far", "mid", "near"]);
    }

    #[test]
    fn serde_roundtrip_preserves_state() {
        let mut pool = FloatingTextPool::new(16);
        pool.spawn_status("STUNNED", Vec3::new(3.0, 4.0, 5.0));
        pool.update(0.25);

        let json = serde_json::to_string(&pool).expect("serialize pool");
        let restored: FloatingTextPool = serde_json::from_str(&json).expect("deserialize pool");
        assert_eq!(restored.max_entries, 16);
        assert_eq!(restored.len(), 1);
        assert_eq!(restored.entries[0].text, "STUNNED");
        assert_eq!(restored.entries[0].style, FloatingTextStyle::Status);
        assert!(approx_eq(restored.entries[0].age, 0.25, 1e-6));
        assert!(restored.entries[0].current_alpha() > 0.99);
    }
}
