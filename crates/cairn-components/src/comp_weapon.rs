//! Weapon component supporting hitscan and projectile firing modes.
//!
//! Tracks fire rate cooldowns, magazine and reserve ammunition, reload state
//! and timers, dynamic spread bloom with recovery, and recoil kick/recovery.

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// How a fired shot travels and resolves hits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FireMode {
    /// Instantaneous raycast hit resolution.
    #[default]
    Hitscan,
    /// Physical projectile spawned with velocity and lifetime.
    Projectile,
}

/// Configuration for [`FireMode::Hitscan`] shots.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HitscanConfig {
    /// Maximum raycast distance in world units.
    pub max_range: f32,
    /// Number of targets a single shot can pierce past the first hit.
    pub pierce_count: u32,
}

impl Default for HitscanConfig {
    fn default() -> Self {
        Self {
            max_range: 150.0,
            pierce_count: 0,
        }
    }
}

/// Configuration for [`FireMode::Projectile`] shots.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectileConfig {
    /// Initial muzzle speed in world units per second.
    pub speed: f32,
    /// Multiplier applied to world gravity.
    pub gravity_scale: f32,
    /// Maximum projectile lifetime in seconds before despawning.
    pub lifetime: f32,
    /// Maximum number of surface bounces before stopping or detonating.
    pub max_bounces: u32,
}

impl Default for ProjectileConfig {
    fn default() -> Self {
        Self {
            speed: 80.0,
            gravity_scale: 1.0,
            lifetime: 5.0,
            max_bounces: 0,
        }
    }
}

/// Magazine and reserve ammunition state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AmmoState {
    /// Rounds currently loaded in the magazine.
    pub magazine: u32,
    /// Maximum capacity of the magazine.
    pub magazine_size: u32,
    /// Spare rounds carried outside the magazine.
    pub reserve: u32,
    /// Maximum spare rounds that can be carried.
    pub max_reserve: u32,
    /// When `true`, reloading refills the magazine without consuming reserve.
    pub infinite_reserve: bool,
    /// Rounds consumed from the magazine per trigger pull.
    pub ammo_per_shot: u32,
}

impl Default for AmmoState {
    fn default() -> Self {
        Self {
            magazine: 30,
            magazine_size: 30,
            reserve: 120,
            max_reserve: 180,
            infinite_reserve: false,
            ammo_per_shot: 1,
        }
    }
}

/// Dynamic angular spread (bloom) configuration and runtime state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpreadState {
    /// Minimum cone half-angle in degrees when fully settled.
    pub base_spread_deg: f32,
    /// Additional bloom half-angle in degrees accumulated from firing.
    pub current_spread_deg: f32,
    /// Maximum total spread half-angle in degrees (base + bloom).
    pub max_spread_deg: f32,
    /// Bloom added in degrees on each shot.
    pub spread_per_shot_deg: f32,
    /// Rate at which bloom decays back to zero in degrees per second.
    pub spread_recovery_deg_per_sec: f32,
}

impl Default for SpreadState {
    fn default() -> Self {
        Self {
            base_spread_deg: 0.5,
            current_spread_deg: 0.0,
            max_spread_deg: 6.0,
            spread_per_shot_deg: 0.6,
            spread_recovery_deg_per_sec: 4.0,
        }
    }
}

/// Camera/weapon recoil kick configuration and runtime state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecoilState {
    /// Per-shot recoil impulse in degrees `(yaw, pitch)`.
    pub recoil_per_shot: Vec2,
    /// Current accumulated recoil offset in degrees `(yaw, pitch)`.
    pub current_offset: Vec2,
    /// Maximum absolute offset allowed per axis in degrees `(yaw, pitch)`.
    pub max_offset: Vec2,
    /// Recovery speed returning `current_offset` toward zero in degrees per second.
    pub recovery_rate: f32,
}

impl Default for RecoilState {
    fn default() -> Self {
        Self {
            recoil_per_shot: Vec2::new(0.25, 1.2),
            current_offset: Vec2::ZERO,
            max_offset: Vec2::new(4.0, 12.0),
            recovery_rate: 8.0,
        }
    }
}

/// Payload emitted by [`WeaponComponent::try_fire`] or [`WeaponComponent::try_fire_with_jitter`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShotResult {
    /// Firing mode active when the shot was emitted.
    pub mode: FireMode,
    /// Base damage per shot/pellet.
    pub damage: f32,
    /// World-space muzzle origin.
    pub origin: Vec3,
    /// Normalized firing direction after applying spread.
    pub direction: Vec3,
    /// Effective spread half-angle in degrees used for this shot.
    pub spread_deg: f32,
    /// Recoil kick applied by this shot in degrees `(yaw, pitch)`.
    pub recoil_kick: Vec2,
    /// Number of pellets/projectiles produced by this trigger pull.
    pub pellets: u32,
    /// Hitscan parameters when `mode == FireMode::Hitscan`.
    pub hitscan: Option<HitscanConfig>,
    /// Projectile parameters when `mode == FireMode::Projectile`.
    pub projectile: Option<ProjectileConfig>,
}

/// Reasons a fire attempt did not emit a shot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FireError {
    /// Fire-rate cooldown has not elapsed yet.
    Cooldown,
    /// Weapon is currently reloading.
    Reloading,
    /// Magazine lacks enough ammo and reserve ammo is available.
    EmptyMagazine,
    /// Neither the magazine nor the reserve has enough ammo to fire.
    OutOfAmmo,
}

/// Gameplay weapon component handling fire modes, ammo, reloads, spread, and recoil.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaponComponent {
    /// Human-readable weapon identifier.
    pub name: String,
    /// Current firing mode (hitscan or projectile).
    pub fire_mode: FireMode,
    /// Base damage dealt per shot or pellet.
    pub damage: f32,
    /// Number of pellets or projectiles emitted per shot.
    pub pellets_per_shot: u32,
    /// Maximum sustained fire rate in rounds per second.
    pub fire_rate_rps: f32,
    /// Time in seconds required to complete a reload.
    pub reload_duration: f32,
    /// Settings used in [`FireMode::Hitscan`].
    pub hitscan: HitscanConfig,
    /// Settings used in [`FireMode::Projectile`].
    pub projectile: ProjectileConfig,
    /// Magazine and reserve ammo state.
    pub ammo: AmmoState,
    /// Spread bloom configuration and state.
    pub spread: SpreadState,
    /// Recoil kick configuration and state.
    pub recoil: RecoilState,
    /// Automatically begin reloading when attempting to fire an empty magazine.
    pub auto_reload: bool,
    /// Seconds remaining until the next shot may be fired.
    pub cooldown_remaining: f32,
    /// Seconds remaining until the active reload completes.
    pub reload_remaining: f32,
    /// Whether a reload is currently in progress.
    pub is_reloading: bool,
    /// Total number of shots fired by this component.
    pub shots_fired: u64,
}

impl Default for WeaponComponent {
    fn default() -> Self {
        Self {
            name: "Standard Rifle".to_string(),
            fire_mode: FireMode::Hitscan,
            damage: 25.0,
            pellets_per_shot: 1,
            fire_rate_rps: 10.0,
            reload_duration: 1.8,
            hitscan: HitscanConfig::default(),
            projectile: ProjectileConfig::default(),
            ammo: AmmoState::default(),
            spread: SpreadState::default(),
            recoil: RecoilState::default(),
            auto_reload: true,
            cooldown_remaining: 0.0,
            reload_remaining: 0.0,
            is_reloading: false,
            shots_fired: 0,
        }
    }
}

impl WeaponComponent {
    /// Creates a new hitscan weapon with the provided core stats.
    pub fn hitscan(
        name: impl Into<String>,
        damage: f32,
        fire_rate_rps: f32,
        magazine_size: u32,
        reload_duration: f32,
        max_range: f32,
    ) -> Self {
        Self {
            name: name.into(),
            fire_mode: FireMode::Hitscan,
            damage,
            fire_rate_rps,
            reload_duration,
            hitscan: HitscanConfig {
                max_range,
                ..HitscanConfig::default()
            },
            ammo: AmmoState {
                magazine: magazine_size,
                magazine_size,
                ..AmmoState::default()
            },
            ..Self::default()
        }
    }

    /// Creates a new projectile weapon with the provided core stats.
    pub fn projectile(
        name: impl Into<String>,
        damage: f32,
        fire_rate_rps: f32,
        magazine_size: u32,
        reload_duration: f32,
        speed: f32,
    ) -> Self {
        Self {
            name: name.into(),
            fire_mode: FireMode::Projectile,
            damage,
            fire_rate_rps,
            reload_duration,
            projectile: ProjectileConfig {
                speed,
                ..ProjectileConfig::default()
            },
            ammo: AmmoState {
                magazine: magazine_size,
                magazine_size,
                ..AmmoState::default()
            },
            ..Self::default()
        }
    }

    /// Advances cooldowns, reload progress, spread bloom recovery, and recoil recovery.
    ///
    /// Non-positive or non-finite `dt` values are ignored.
    pub fn update(&mut self, dt: f32) {
        if dt <= 0.0 || !dt.is_finite() {
            return;
        }

        if self.cooldown_remaining > 0.0 {
            self.cooldown_remaining = (self.cooldown_remaining - dt).max(0.0);
        }

        if self.is_reloading {
            self.reload_remaining = (self.reload_remaining - dt).max(0.0);
            if self.reload_remaining <= 0.0 {
                self.complete_reload();
            }
        }

        if self.spread.current_spread_deg > 0.0 {
            let decay = self.spread.spread_recovery_deg_per_sec.max(0.0) * dt;
            self.spread.current_spread_deg = (self.spread.current_spread_deg - decay).max(0.0);
        }

        let offset_len = self.recoil.current_offset.length();
        if offset_len > 0.0 {
            let decay = self.recoil.recovery_rate.max(0.0) * dt;
            if decay >= offset_len {
                self.recoil.current_offset = Vec2::ZERO;
            } else {
                self.recoil.current_offset *= (offset_len - decay) / offset_len;
            }
        }
    }

    /// Returns the minimum time in seconds between consecutive shots.
    pub fn fire_interval(&self) -> f32 {
        if self.fire_rate_rps > 0.0 && self.fire_rate_rps.is_finite() {
            1.0 / self.fire_rate_rps
        } else {
            0.0
        }
    }

    /// Returns `true` if the magazine contains enough ammo for one shot.
    pub fn has_magazine_ammo(&self) -> bool {
        self.ammo.magazine >= self.ammo.ammo_per_shot
    }

    /// Returns `true` if the weapon can immediately fire a shot.
    pub fn can_fire(&self) -> bool {
        !self.is_reloading && self.cooldown_remaining <= 0.0 && self.has_magazine_ammo()
    }

    /// Returns `true` if a reload can be started right now.
    pub fn can_reload(&self) -> bool {
        !self.is_reloading
            && self.ammo.magazine < self.ammo.magazine_size
            && (self.ammo.infinite_reserve || self.ammo.reserve > 0)
    }

    /// Returns total available rounds (magazine + reserve), or `u32::MAX` if reserve is infinite.
    pub fn total_ammo(&self) -> u32 {
        if self.ammo.infinite_reserve {
            u32::MAX
        } else {
            self.ammo.magazine.saturating_add(self.ammo.reserve)
        }
    }

    /// Returns the effective spread half-angle in degrees (`base + bloom`, clamped to `max`).
    pub fn total_spread_deg(&self) -> f32 {
        let base = self.spread.base_spread_deg.max(0.0);
        let max_total = self.spread.max_spread_deg.max(base);
        (base + self.spread.current_spread_deg.max(0.0)).min(max_total)
    }

    /// Returns normalized reload progress in `[0.0, 1.0]`, or `0.0` if not reloading.
    pub fn reload_progress(&self) -> f32 {
        if !self.is_reloading {
            return 0.0;
        }
        if self.reload_duration <= 0.0 || !self.reload_duration.is_finite() {
            return 1.0;
        }
        (1.0 - self.reload_remaining / self.reload_duration).clamp(0.0, 1.0)
    }

    /// Switches between [`FireMode::Hitscan`] and [`FireMode::Projectile`].
    pub fn set_fire_mode(&mut self, mode: FireMode) {
        self.fire_mode = mode;
    }

    /// Attempts to fire with zero spread jitter (deterministic center shot).
    pub fn try_fire(&mut self, origin: Vec3, forward: Vec3) -> Result<ShotResult, FireError> {
        self.try_fire_with_jitter(origin, forward, Vec2::ZERO)
    }

    /// Attempts to fire using a caller-supplied spread sample in the unit disk.
    ///
    /// Samples with length greater than `1.0` are normalized onto the unit circle.
    pub fn try_fire_with_jitter(
        &mut self,
        origin: Vec3,
        forward: Vec3,
        spread_sample: Vec2,
    ) -> Result<ShotResult, FireError> {
        if self.is_reloading {
            return Err(FireError::Reloading);
        }

        if self.cooldown_remaining > 0.0 {
            return Err(FireError::Cooldown);
        }

        if !self.has_magazine_ammo() {
            if self.ammo.infinite_reserve || self.ammo.reserve > 0 {
                if self.auto_reload {
                    self.start_reload();
                }
                return Err(FireError::EmptyMagazine);
            }
            return Err(FireError::OutOfAmmo);
        }

        self.ammo.magazine -= self.ammo.ammo_per_shot;
        self.cooldown_remaining = self.fire_interval();
        self.shots_fired = self.shots_fired.saturating_add(1);

        let spread_deg = self.total_spread_deg();
        let direction = apply_spread(forward, spread_deg, spread_sample);

        let max_bloom = (self.spread.max_spread_deg - self.spread.base_spread_deg).max(0.0);
        self.spread.current_spread_deg = (self.spread.current_spread_deg
            + self.spread.spread_per_shot_deg.max(0.0))
        .min(max_bloom);

        let kick = self.recoil.recoil_per_shot;
        let max_x = self.recoil.max_offset.x.abs();
        let max_y = self.recoil.max_offset.y.abs();
        self.recoil.current_offset = Vec2::new(
            (self.recoil.current_offset.x + kick.x).clamp(-max_x, max_x),
            (self.recoil.current_offset.y + kick.y).clamp(-max_y, max_y),
        );

        let (hitscan, projectile) = match self.fire_mode {
            FireMode::Hitscan => (Some(self.hitscan.clone()), None),
            FireMode::Projectile => (None, Some(self.projectile.clone())),
        };

        Ok(ShotResult {
            mode: self.fire_mode,
            damage: self.damage,
            origin,
            direction,
            spread_deg,
            recoil_kick: kick,
            pellets: self.pellets_per_shot.max(1),
            hitscan,
            projectile,
        })
    }

    /// Starts reloading if possible. Returns `true` if a reload started or completed instantly.
    pub fn start_reload(&mut self) -> bool {
        if !self.can_reload() {
            return false;
        }
        if self.reload_duration <= 0.0 || !self.reload_duration.is_finite() {
            self.complete_reload();
            return true;
        }
        self.is_reloading = true;
        self.reload_remaining = self.reload_duration;
        true
    }

    /// Cancels an active reload. Returns `true` if a reload was cancelled.
    pub fn cancel_reload(&mut self) -> bool {
        if !self.is_reloading {
            return false;
        }
        self.is_reloading = false;
        self.reload_remaining = 0.0;
        true
    }

    /// Adds ammo to the reserve pool, clamped to `max_reserve`. Returns rounds actually added.
    pub fn add_reserve_ammo(&mut self, amount: u32) -> u32 {
        let room = self.ammo.max_reserve.saturating_sub(self.ammo.reserve);
        let added = amount.min(room);
        self.ammo.reserve = self.ammo.reserve.saturating_add(added);
        added
    }

    /// Clears accumulated spread bloom and recoil offset immediately.
    pub fn reset_bloom_and_recoil(&mut self) {
        self.spread.current_spread_deg = 0.0;
        self.recoil.current_offset = Vec2::ZERO;
    }

    fn complete_reload(&mut self) -> u32 {
        let needed = self.ammo.magazine_size.saturating_sub(self.ammo.magazine);
        let loaded = if self.ammo.infinite_reserve {
            needed
        } else {
            let take = needed.min(self.ammo.reserve);
            self.ammo.reserve -= take;
            take
        };

        self.ammo.magazine = self.ammo.magazine.saturating_add(loaded);
        self.is_reloading = false;
        self.reload_remaining = 0.0;
        loaded
    }
}

fn apply_spread(forward: Vec3, spread_deg: f32, sample: Vec2) -> Vec3 {
    let dir = if forward.length_squared() > 1e-8 && forward.is_finite() {
        forward.normalize()
    } else {
        Vec3::NEG_Z
    };

    if spread_deg <= 0.0 || !spread_deg.is_finite() || sample.length_squared() <= 0.0 {
        return dir;
    }

    let disk = if sample.length_squared() > 1.0 {
        sample.normalize()
    } else {
        sample
    };

    let ref_up = if dir.y.abs() > 0.99 { Vec3::X } else { Vec3::Y };
    let right = dir.cross(ref_up).normalize();
    let up = right.cross(dir).normalize();

    let radius = spread_deg.to_radians().tan();
    (dir + right * (disk.x * radius) + up * (disk.y * radius)).normalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-4;

    #[test]
    fn default_weapon_is_hitscan_and_ready() {
        let w = WeaponComponent::default();
        assert_eq!(w.fire_mode, FireMode::Hitscan);
        assert!(w.can_fire());
        assert!(!w.can_reload());
        assert!(!w.is_reloading);
        assert_eq!(w.ammo.magazine, w.ammo.magazine_size);
        assert_eq!(w.shots_fired, 0);
    }

    #[test]
    fn hitscan_and_projectile_modes_emit_matching_payloads() {
        let mut w = WeaponComponent::hitscan("Rifle", 30.0, 10.0, 20, 1.5, 200.0);
        let shot = w.try_fire(Vec3::ZERO, Vec3::NEG_Z).unwrap();
        assert_eq!(shot.mode, FireMode::Hitscan);
        assert_eq!(shot.damage, 30.0);
        assert_eq!(shot.hitscan.as_ref().unwrap().max_range, 200.0);
        assert!(shot.projectile.is_none());

        w.update(1.0);
        w.set_fire_mode(FireMode::Projectile);
        let proj = w.try_fire(Vec3::ZERO, Vec3::NEG_Z).unwrap();
        assert_eq!(proj.mode, FireMode::Projectile);
        assert!(proj.hitscan.is_none());
        assert!(proj.projectile.is_some());

        let rocket = WeaponComponent::projectile("Launcher", 120.0, 1.0, 1, 2.5, 45.0);
        assert_eq!(rocket.fire_mode, FireMode::Projectile);
        assert_eq!(rocket.projectile.speed, 45.0);
    }

    #[test]
    fn fire_rate_enforces_cooldown_between_shots() {
        let mut w = WeaponComponent::hitscan("SMG", 15.0, 5.0, 30, 1.2, 80.0);
        assert!((w.fire_interval() - 0.2).abs() < EPS);

        assert!(w.try_fire(Vec3::ZERO, Vec3::NEG_Z).is_ok());
        assert_eq!(w.shots_fired, 1);
        assert!(!w.can_fire());
        assert_eq!(
            w.try_fire(Vec3::ZERO, Vec3::NEG_Z),
            Err(FireError::Cooldown)
        );

        w.update(0.1);
        assert_eq!(
            w.try_fire(Vec3::ZERO, Vec3::NEG_Z),
            Err(FireError::Cooldown)
        );

        w.update(0.11);
        assert!(w.can_fire());
        assert!(w.try_fire(Vec3::ZERO, Vec3::NEG_Z).is_ok());
        assert_eq!(w.shots_fired, 2);
    }

    #[test]
    fn empty_magazine_triggers_auto_reload_and_out_of_ammo_error() {
        let mut w = WeaponComponent::default();
        w.ammo.magazine = 1;
        w.ammo.reserve = 2;
        w.auto_reload = true;

        assert!(w.try_fire(Vec3::ZERO, Vec3::NEG_Z).is_ok());
        assert_eq!(w.ammo.magazine, 0);
        assert!(!w.is_reloading);

        w.update(1.0);
        assert_eq!(
            w.try_fire(Vec3::ZERO, Vec3::NEG_Z),
            Err(FireError::EmptyMagazine)
        );
        assert!(w.is_reloading);
        assert_eq!(
            w.try_fire(Vec3::ZERO, Vec3::NEG_Z),
            Err(FireError::Reloading)
        );

        w.update(w.reload_duration);
        assert!(!w.is_reloading);
        assert_eq!(w.ammo.magazine, 2);
        assert_eq!(w.ammo.reserve, 0);

        w.ammo.magazine = 0;
        assert_eq!(
            w.try_fire(Vec3::ZERO, Vec3::NEG_Z),
            Err(FireError::OutOfAmmo)
        );
        assert!(!w.is_reloading);
    }

    #[test]
    fn partial_reload_infinite_reserve_and_cancel() {
        let mut w = WeaponComponent::default();
        w.ammo.magazine = 20;
        w.ammo.magazine_size = 30;
        w.ammo.reserve = 5;
        w.reload_duration = 2.0;

        assert!(w.start_reload());
        assert!(!w.start_reload());
        w.update(1.0);
        assert!((w.reload_progress() - 0.5).abs() < EPS);

        assert!(w.cancel_reload());
        assert!(!w.cancel_reload());
        assert_eq!(w.ammo.magazine, 20);
        assert_eq!(w.ammo.reserve, 5);
        assert_eq!(w.reload_progress(), 0.0);

        assert!(w.start_reload());
        w.update(2.0);
        assert_eq!(w.ammo.magazine, 25);
        assert_eq!(w.ammo.reserve, 0);

        w.ammo.infinite_reserve = true;
        w.reload_duration = 0.0;
        assert!(w.start_reload());
        assert!(!w.is_reloading);
        assert_eq!(w.ammo.magazine, 30);
        assert_eq!(w.total_ammo(), u32::MAX);
    }

    #[test]
    fn spread_bloom_and_recoil_accumulate_clamp_and_recover() {
        let mut w = WeaponComponent {
            spread: SpreadState {
                base_spread_deg: 1.0,
                current_spread_deg: 0.0,
                max_spread_deg: 3.0,
                spread_per_shot_deg: 1.5,
                spread_recovery_deg_per_sec: 2.0,
            },
            recoil: RecoilState {
                recoil_per_shot: Vec2::new(1.0, 2.0),
                current_offset: Vec2::ZERO,
                max_offset: Vec2::new(1.5, 3.0),
                recovery_rate: 5.0,
            },
            fire_rate_rps: 1000.0,
            ..Default::default()
        };

        let s1 = w.try_fire(Vec3::ZERO, Vec3::NEG_Z).unwrap();
        assert!((s1.spread_deg - 1.0).abs() < EPS);
        assert!((w.total_spread_deg() - 2.5).abs() < EPS);
        assert_eq!(w.recoil.current_offset, Vec2::new(1.0, 2.0));

        w.update(0.002);
        let _ = w.try_fire(Vec3::ZERO, Vec3::NEG_Z).unwrap();
        assert!((w.total_spread_deg() - 3.0).abs() < EPS);
        assert_eq!(w.recoil.current_offset, Vec2::new(1.5, 3.0));

        w.update(2.0);
        assert!((w.spread.current_spread_deg).abs() < EPS);
        assert!((w.total_spread_deg() - 1.0).abs() < EPS);
        assert_eq!(w.recoil.current_offset, Vec2::ZERO);
    }

    #[test]
    fn jitter_spread_deviates_direction_and_handles_vertical_forward() {
        let mut w = WeaponComponent::default();
        w.spread.base_spread_deg = 5.0;
        let shot = w
            .try_fire_with_jitter(Vec3::ZERO, Vec3::Y, Vec2::new(10.0, 0.0))
            .unwrap();

        assert!((shot.direction.length() - 1.0).abs() < EPS);
        let angle_deg = Vec3::Y.angle_between(shot.direction).to_degrees();
        assert!((angle_deg - 5.0).abs() < 0.05);

        w.update(1.0);
        let fallback = w.try_fire(Vec3::ZERO, Vec3::ZERO).unwrap();
        assert!((fallback.direction - Vec3::NEG_Z).length() < EPS);
    }

    #[test]
    fn update_ignores_invalid_dt_and_add_reserve_clamps() {
        let mut w = WeaponComponent {
            cooldown_remaining: 0.5,
            ..Default::default()
        };
        w.update(0.0);
        w.update(-1.0);
        w.update(f32::NAN);
        w.update(f32::INFINITY);
        assert!((w.cooldown_remaining - 0.5).abs() < EPS);

        w.ammo.reserve = 170;
        w.ammo.max_reserve = 180;
        assert_eq!(w.add_reserve_ammo(50), 10);
        assert_eq!(w.ammo.reserve, 180);
        assert_eq!(w.add_reserve_ammo(10), 0);
    }

    #[test]
    fn serde_json_round_trip() {
        let mut w = WeaponComponent::projectile("Plasma", 45.0, 4.0, 12, 1.4, 95.0);
        let _ = w.try_fire(Vec3::new(1.0, 2.0, 3.0), Vec3::NEG_Z).unwrap();

        let json = serde_json::to_string(&w).expect("serialize");
        let back: WeaponComponent = serde_json::from_str(&json).expect("deserialize");

        assert_eq!(back.name, "Plasma");
        assert_eq!(back.fire_mode, FireMode::Projectile);
        assert_eq!(back.ammo.magazine, 11);
        assert_eq!(back.shots_fired, 1);
        assert_eq!(back.projectile.speed, 95.0);
    }
}
