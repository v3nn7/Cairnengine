//! Projectile simulation component with gravity, lifetime, bounce, and pierce support.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Default world gravity acceleration in meters per second squared.
pub const DEFAULT_GRAVITY: Vec3 = Vec3::new(0.0, -9.81, 0.0);

/// Outcome returned when a projectile resolves a surface bounce or entity hit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ProjectileImpact {
    /// The projectile bounced off a surface with a new reflected velocity.
    Bounced {
        /// Velocity immediately after the bounce response.
        reflected_velocity: Vec3,
        /// Remaining bounce count allowed after this bounce.
        bounces_remaining: u32,
    },
    /// The projectile pierced through a target and remains active.
    Pierced {
        /// Remaining targets this projectile can pierce through.
        pierces_remaining: u32,
    },
    /// The projectile has expired and should be despawned or recycled.
    Expired,
}

/// ECS component representing a ballistic projectile.
///
/// Tracks linear velocity, gravity scaling, lifetime/age, surface bounce
/// restitution, and remaining pierce count.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectileComponent {
    /// Current linear velocity in meters per second.
    pub velocity: Vec3,
    /// Multiplier applied to world gravity (`0.0` for gravity-free projectiles).
    pub gravity_scale: f32,
    /// Maximum lifetime in seconds (`0.0` or negative disables automatic expiry).
    pub lifetime: f32,
    /// Elapsed age in seconds.
    pub age: f32,
    /// Bounce coefficient of restitution clamped to `[0.0, 1.0]` during bounces.
    pub bounce_restitution: f32,
    /// Maximum number of bounces allowed before expiring on the next bounce.
    pub max_bounces: u32,
    /// Number of bounces already performed.
    pub bounces_used: u32,
    /// Number of targets the projectile can still pierce through before expiring.
    pub pierce_count: u32,
    /// Whether the projectile is currently active.
    pub active: bool,
}

impl Default for ProjectileComponent {
    fn default() -> Self {
        Self {
            velocity: Vec3::ZERO,
            gravity_scale: 1.0,
            lifetime: 5.0,
            age: 0.0,
            bounce_restitution: 0.0,
            max_bounces: 0,
            bounces_used: 0,
            pierce_count: 0,
            active: true,
        }
    }
}

impl ProjectileComponent {
    /// Creates a new active projectile with the given initial `velocity`.
    pub fn new(velocity: Vec3) -> Self {
        Self {
            velocity,
            ..Self::default()
        }
    }

    /// Sets the gravity multiplier applied during integration.
    pub fn with_gravity_scale(mut self, scale: f32) -> Self {
        self.gravity_scale = scale;
        self
    }

    /// Sets the maximum lifetime in seconds (`<= 0.0` disables expiry).
    pub fn with_lifetime(mut self, lifetime: f32) -> Self {
        self.lifetime = lifetime;
        self
    }

    /// Configures bounce restitution (clamped to `[0.0, 1.0]`) and maximum bounce count.
    pub fn with_bounce(mut self, restitution: f32, max_bounces: u32) -> Self {
        self.bounce_restitution = if restitution.is_finite() {
            restitution.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.max_bounces = max_bounces;
        self
    }

    /// Sets the number of targets the projectile may pierce before expiring.
    pub fn with_pierce(mut self, pierce_count: u32) -> Self {
        self.pierce_count = pierce_count;
        self
    }

    /// Integrates velocity and position forward by `dt` seconds using [`DEFAULT_GRAVITY`].
    ///
    /// Returns the updated position. Non-finite or non-positive `dt`, or an inactive
    /// projectile, leaves state unchanged and returns `position`.
    pub fn step(&mut self, position: Vec3, dt: f32) -> Vec3 {
        self.step_with_gravity(position, DEFAULT_GRAVITY, dt)
    }

    /// Integrates velocity and position forward by `dt` seconds using a custom `gravity`.
    ///
    /// Uses semi-implicit Euler integration. When `lifetime > 0.0` and `age + dt`
    /// reaches or exceeds `lifetime`, integration clamps to the remaining lifetime
    /// and marks the projectile inactive so it does not overshoot expiry.
    pub fn step_with_gravity(&mut self, position: Vec3, gravity: Vec3, dt: f32) -> Vec3 {
        if !self.active || !dt.is_finite() || dt <= 0.0 {
            return position;
        }

        let has_finite_lifetime = self.lifetime.is_finite() && self.lifetime > 0.0;
        let step_dt = if has_finite_lifetime {
            let remaining = (self.lifetime - self.age).max(0.0);
            if dt >= remaining {
                self.age = self.lifetime;
                self.active = false;
                remaining
            } else {
                self.age += dt;
                dt
            }
        } else {
            self.age += dt;
            dt
        };

        if step_dt <= 0.0 {
            return position;
        }

        if gravity.is_finite() && self.gravity_scale.is_finite() {
            self.velocity += gravity * self.gravity_scale * step_dt;
        }
        position + self.velocity * step_dt
    }

    /// Resolves a bounce against a surface with the given `surface_normal`.
    ///
    /// If the projectile still has bounces remaining and the normal is valid, its
    /// velocity is reflected using `bounce_restitution` (clamped to `[0.0, 1.0]`).
    /// Otherwise the projectile is marked inactive and [`ProjectileImpact::Expired`]
    /// is returned.
    pub fn apply_bounce(&mut self, surface_normal: Vec3) -> ProjectileImpact {
        if !self.active {
            return ProjectileImpact::Expired;
        }

        if self.bounces_used >= self.max_bounces {
            self.active = false;
            return ProjectileImpact::Expired;
        }

        if !surface_normal.is_finite() {
            self.active = false;
            return ProjectileImpact::Expired;
        }

        let len_sq = surface_normal.length_squared();
        if len_sq <= f32::EPSILON {
            self.active = false;
            return ProjectileImpact::Expired;
        }

        let normal = surface_normal / len_sq.sqrt();
        let vn = self.velocity.dot(normal);
        let restitution = if self.bounce_restitution.is_finite() {
            self.bounce_restitution.clamp(0.0, 1.0)
        } else {
            0.0
        };

        // Only reflect the normal component if moving into the surface.
        if vn < 0.0 {
            self.velocity -= (1.0 + restitution) * vn * normal;
        }

        self.bounces_used += 1;
        ProjectileImpact::Bounced {
            reflected_velocity: self.velocity,
            bounces_remaining: self.max_bounces - self.bounces_used,
        }
    }

    /// Resolves hitting a pierceable target.
    ///
    /// Decrements `pierce_count` and returns [`ProjectileImpact::Pierced`] while
    /// pierces remain; otherwise marks the projectile inactive and returns
    /// [`ProjectileImpact::Expired`].
    pub fn register_hit(&mut self) -> ProjectileImpact {
        if !self.active {
            return ProjectileImpact::Expired;
        }

        if self.pierce_count > 0 {
            self.pierce_count -= 1;
            ProjectileImpact::Pierced {
                pierces_remaining: self.pierce_count,
            }
        } else {
            self.active = false;
            ProjectileImpact::Expired
        }
    }

    /// Returns `true` if the projectile is inactive or has reached its finite lifetime.
    pub fn is_expired(&self) -> bool {
        !self.active
            || (self.lifetime.is_finite() && self.lifetime > 0.0 && self.age >= self.lifetime)
    }

    /// Returns the remaining lifetime in seconds, or [`f32::INFINITY`] if lifetime is disabled.
    pub fn remaining_lifetime(&self) -> f32 {
        if self.lifetime.is_finite() && self.lifetime > 0.0 {
            (self.lifetime - self.age).max(0.0)
        } else {
            f32::INFINITY
        }
    }

    /// Returns the current scalar speed in meters per second.
    pub fn speed(&self) -> f32 {
        self.velocity.length()
    }

    /// Returns the normalized travel direction, or `None` when stationary or non-finite.
    pub fn direction(&self) -> Option<Vec3> {
        if !self.velocity.is_finite() {
            return None;
        }
        let len_sq = self.velocity.length_squared();
        if len_sq <= f32::EPSILON {
            None
        } else {
            Some(self.velocity / len_sq.sqrt())
        }
    }

    /// Resets age, bounce counter, and active state for pooling/reuse with a new `velocity`.
    pub fn reset(&mut self, velocity: Vec3) {
        self.velocity = velocity;
        self.age = 0.0;
        self.bounces_used = 0;
        self.active = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_values_are_sensible() {
        let p = ProjectileComponent::default();
        assert_eq!(p.velocity, Vec3::ZERO);
        assert_eq!(p.gravity_scale, 1.0);
        assert_eq!(p.lifetime, 5.0);
        assert_eq!(p.age, 0.0);
        assert_eq!(p.bounce_restitution, 0.0);
        assert_eq!(p.max_bounces, 0);
        assert_eq!(p.bounces_used, 0);
        assert_eq!(p.pierce_count, 0);
        assert!(p.active);
        assert!(!p.is_expired());
        assert_eq!(p.remaining_lifetime(), 5.0);
        assert_eq!(p.direction(), None);
    }

    #[test]
    fn builder_methods_configure_fields_and_clamp_restitution() {
        let p = ProjectileComponent::new(Vec3::new(10.0, 0.0, 0.0))
            .with_gravity_scale(0.5)
            .with_lifetime(3.0)
            .with_bounce(1.5, 2)
            .with_pierce(4);

        assert_eq!(p.velocity, Vec3::new(10.0, 0.0, 0.0));
        assert_eq!(p.gravity_scale, 0.5);
        assert_eq!(p.lifetime, 3.0);
        assert_eq!(p.bounce_restitution, 1.0);
        assert_eq!(p.max_bounces, 2);
        assert_eq!(p.pierce_count, 4);

        let neg = ProjectileComponent::default().with_bounce(-0.4, 1);
        assert_eq!(neg.bounce_restitution, 0.0);

        let nan = ProjectileComponent::default().with_bounce(f32::NAN, 1);
        assert_eq!(nan.bounce_restitution, 0.0);
    }

    #[test]
    fn step_applies_gravity_and_advances_position() {
        let mut p = ProjectileComponent::new(Vec3::new(10.0, 0.0, 0.0));
        let dt = 0.5;
        let next = p.step(Vec3::ZERO, dt);

        let expected_vel = Vec3::new(10.0, -9.81 * 0.5, 0.0);
        let expected_pos = expected_vel * 0.5;
        assert!((p.velocity - expected_vel).length() < 1e-5);
        assert!((next - expected_pos).length() < 1e-5);
        assert!((p.age - dt).abs() < 1e-6);
        assert!(p.active);
    }

    #[test]
    fn step_with_zero_gravity_scale_travels_in_straight_line() {
        let mut p = ProjectileComponent::new(Vec3::new(0.0, 0.0, -20.0)).with_gravity_scale(0.0);
        let next = p.step(Vec3::new(1.0, 2.0, 3.0), 0.25);

        assert_eq!(p.velocity, Vec3::new(0.0, 0.0, -20.0));
        assert_eq!(next, Vec3::new(1.0, 2.0, -2.0));
    }

    #[test]
    fn step_ignores_invalid_or_non_positive_dt() {
        let mut p = ProjectileComponent::new(Vec3::new(5.0, 0.0, 0.0));
        let start = Vec3::new(1.0, 2.0, 3.0);

        assert_eq!(p.step(start, 0.0), start);
        assert_eq!(p.step(start, -1.0), start);
        assert_eq!(p.step(start, f32::NAN), start);
        assert_eq!(p.step(start, f32::INFINITY), start);
        assert_eq!(p.age, 0.0);
        assert!(p.active);
    }

    #[test]
    fn step_clamps_to_remaining_lifetime_and_deactivates() {
        let mut p = ProjectileComponent::new(Vec3::new(10.0, 0.0, 0.0))
            .with_gravity_scale(0.0)
            .with_lifetime(1.0);

        let pos1 = p.step(Vec3::ZERO, 0.6);
        assert!((pos1.x - 6.0).abs() < 1e-5);
        assert!(p.active);
        assert!((p.remaining_lifetime() - 0.4).abs() < 1e-5);

        let pos2 = p.step(pos1, 1.0);
        assert!((pos2.x - 10.0).abs() < 1e-5);
        assert!(!p.active);
        assert!(p.is_expired());
        assert_eq!(p.age, 1.0);
        assert_eq!(p.remaining_lifetime(), 0.0);

        // Further steps are no-ops.
        assert_eq!(p.step(pos2, 0.5), pos2);
    }

    #[test]
    fn zero_lifetime_disables_automatic_expiry() {
        let mut p = ProjectileComponent::new(Vec3::X)
            .with_gravity_scale(0.0)
            .with_lifetime(0.0);

        let pos = p.step(Vec3::ZERO, 100.0);
        assert_eq!(pos, Vec3::new(100.0, 0.0, 0.0));
        assert!(p.active);
        assert!(!p.is_expired());
        assert_eq!(p.remaining_lifetime(), f32::INFINITY);
    }

    #[test]
    fn bounce_reflects_velocity_and_respects_max_bounces() {
        let mut p = ProjectileComponent::new(Vec3::new(3.0, -4.0, 0.0)).with_bounce(0.5, 2);

        // Unnormalized normal should still work.
        let impact1 = p.apply_bounce(Vec3::new(0.0, 2.0, 0.0));
        match impact1 {
            ProjectileImpact::Bounced {
                reflected_velocity,
                bounces_remaining,
            } => {
                assert!((reflected_velocity.x - 3.0).abs() < 1e-5);
                assert!((reflected_velocity.y - 2.0).abs() < 1e-5);
                assert_eq!(bounces_remaining, 1);
            }
            other => panic!("expected Bounced, got {other:?}"),
        }

        // Second bounce while moving away from normal should not flip velocity.
        let impact2 = p.apply_bounce(Vec3::Y);
        assert_eq!(
            impact2,
            ProjectileImpact::Bounced {
                reflected_velocity: Vec3::new(3.0, 2.0, 0.0),
                bounces_remaining: 0,
            }
        );

        // Third bounce exceeds max_bounces and expires.
        let impact3 = p.apply_bounce(Vec3::Y);
        assert_eq!(impact3, ProjectileImpact::Expired);
        assert!(!p.active);
        assert!(p.is_expired());
    }

    #[test]
    fn bounce_with_invalid_normal_expires() {
        let mut p = ProjectileComponent::new(Vec3::new(1.0, -1.0, 0.0)).with_bounce(0.8, 3);
        assert_eq!(p.apply_bounce(Vec3::ZERO), ProjectileImpact::Expired);
        assert!(!p.active);

        let mut p2 = ProjectileComponent::new(Vec3::new(1.0, -1.0, 0.0)).with_bounce(0.8, 3);
        assert_eq!(
            p2.apply_bounce(Vec3::new(f32::NAN, 1.0, 0.0)),
            ProjectileImpact::Expired
        );
        assert!(!p2.active);
    }

    #[test]
    fn register_hit_decrements_pierce_until_expired() {
        let mut p = ProjectileComponent::new(Vec3::Z).with_pierce(2);

        assert_eq!(
            p.register_hit(),
            ProjectileImpact::Pierced {
                pierces_remaining: 1
            }
        );
        assert!(p.active);

        assert_eq!(
            p.register_hit(),
            ProjectileImpact::Pierced {
                pierces_remaining: 0
            }
        );
        assert!(p.active);

        assert_eq!(p.register_hit(), ProjectileImpact::Expired);
        assert!(!p.active);
        assert_eq!(p.register_hit(), ProjectileImpact::Expired);
    }

    #[test]
    fn speed_direction_and_reset_work() {
        let mut p = ProjectileComponent::new(Vec3::new(3.0, 4.0, 0.0))
            .with_lifetime(2.0)
            .with_bounce(0.5, 1);

        assert!((p.speed() - 5.0).abs() < 1e-5);
        assert!((p.direction().unwrap() - Vec3::new(0.6, 0.8, 0.0)).length() < 1e-5);

        let _ = p.step(Vec3::ZERO, 2.0);
        assert!(!p.active);

        p.reset(Vec3::new(0.0, 0.0, -1.0));
        assert!(p.active);
        assert_eq!(p.age, 0.0);
        assert_eq!(p.bounces_used, 0);
        assert_eq!(p.velocity, Vec3::new(0.0, 0.0, -1.0));
        assert_eq!(p.direction(), Some(Vec3::new(0.0, 0.0, -1.0)));
    }

    #[test]
    fn serde_json_round_trip() {
        let p = ProjectileComponent::new(Vec3::new(1.5, 2.5, -3.5))
            .with_gravity_scale(0.25)
            .with_lifetime(4.0)
            .with_bounce(0.75, 3)
            .with_pierce(2);

        let json = serde_json::to_string(&p).expect("serialize ProjectileComponent");
        let decoded: ProjectileComponent =
            serde_json::from_str(&json).expect("deserialize ProjectileComponent");

        assert_eq!(decoded.velocity, p.velocity);
        assert_eq!(decoded.gravity_scale, p.gravity_scale);
        assert_eq!(decoded.lifetime, p.lifetime);
        assert_eq!(decoded.age, p.age);
        assert_eq!(decoded.bounce_restitution, p.bounce_restitution);
        assert_eq!(decoded.max_bounces, p.max_bounces);
        assert_eq!(decoded.bounces_used, p.bounces_used);
        assert_eq!(decoded.pierce_count, p.pierce_count);
        assert_eq!(decoded.active, p.active);
    }
}
