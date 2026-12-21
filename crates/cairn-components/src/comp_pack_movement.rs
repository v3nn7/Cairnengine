//! Movement interaction components for vertical, traversal, and kinetic world fixtures.
//!
//! Includes six standalone, serde-serializable components:
//! - [`LadderComponent`]
//! - [`GrapplePointComponent`]
//! - [`ZiplineComponent`]
//! - [`TeleporterComponent`]
//! - [`JumpPadComponent`]
//! - [`MovingPlatformComponent`]

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Outcome of advancing a climber along a [`LadderComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LadderStepOutcome {
    /// Climber remains attached to the ladder.
    Climbing,
    /// Climber reached the top endpoint and may mantle/dismount.
    ReachedTop,
    /// Climber reached the bottom endpoint and may step off.
    ReachedBottom,
}

/// Climbable ladder volume defined by local bottom/top endpoints.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LadderComponent {
    /// Local-space bottom endpoint of the ladder centerline.
    pub bottom_offset: Vec3,
    /// Local-space top endpoint of the ladder centerline.
    pub top_offset: Vec3,
    /// Outward-facing normal pointing toward the climber side.
    pub facing_normal: Vec3,
    /// Horizontal rung width in world units.
    pub width: f32,
    /// Radial distance from the ladder centerline within which a climber can grab on.
    pub grab_radius: f32,
    /// Standard upward/downward climb speed in units per second.
    pub climb_speed: f32,
    /// Downward speed used when sliding down the ladder.
    pub slide_down_speed: f32,
    /// Impulse applied when jumping or dismounting away from the ladder.
    pub dismount_impulse: Vec3,
    /// Whether fast downward sliding is permitted.
    pub allow_slide_down: bool,
    /// Whether the climber must face the ladder to grab on.
    pub require_facing: bool,
    /// Minimum dot product between climber forward and `-facing_normal` when `require_facing` is true.
    pub min_facing_dot: f32,
    /// Whether the ladder is currently climbable.
    pub active: bool,
}

impl Default for LadderComponent {
    fn default() -> Self {
        Self {
            bottom_offset: Vec3::ZERO,
            top_offset: Vec3::new(0.0, 4.0, 0.0),
            facing_normal: Vec3::Z,
            width: 0.8,
            grab_radius: 0.75,
            climb_speed: 3.0,
            slide_down_speed: 6.0,
            dismount_impulse: Vec3::new(0.0, 1.5, 2.0),
            allow_slide_down: true,
            require_facing: true,
            min_facing_dot: 0.25,
            active: true,
        }
    }
}

impl LadderComponent {
    /// Total length of the ladder along its centerline.
    #[must_use]
    pub fn length(&self) -> f32 {
        (self.top_offset - self.bottom_offset).length()
    }

    /// Normalized direction vector from bottom to top, defaulting to [`Vec3::Y`] if degenerate.
    #[must_use]
    pub fn direction(&self) -> Vec3 {
        let delta = self.top_offset - self.bottom_offset;
        delta.try_normalize().unwrap_or(Vec3::Y)
    }

    /// Normalized outward facing normal, defaulting to [`Vec3::Z`] if degenerate.
    #[must_use]
    pub fn normalized_facing(&self) -> Vec3 {
        self.facing_normal.try_normalize().unwrap_or(Vec3::Z)
    }

    /// Evaluates a point along the ladder centerline for normalized parameter `t` in `0.0..=1.0`.
    #[must_use]
    pub fn point_at(&self, t: f32) -> Vec3 {
        self.bottom_offset.lerp(self.top_offset, t.clamp(0.0, 1.0))
    }

    /// Returns the normalized parameter `t` and closest point on the ladder centerline to `local_pos`.
    #[must_use]
    pub fn closest_point(&self, local_pos: Vec3) -> (f32, Vec3) {
        let seg = self.top_offset - self.bottom_offset;
        let len_sq = seg.length_squared();
        if len_sq <= f32::EPSILON {
            return (0.0, self.bottom_offset);
        }
        let t = ((local_pos - self.bottom_offset).dot(seg) / len_sq).clamp(0.0, 1.0);
        (t, self.bottom_offset + seg * t)
    }

    /// Checks whether a climber at `local_pos` (optionally facing `climber_forward`) can grab the ladder.
    #[must_use]
    pub fn can_grab(&self, local_pos: Vec3, climber_forward: Option<Vec3>) -> bool {
        if !self.active || self.length() <= f32::EPSILON {
            return false;
        }
        let (_, closest) = self.closest_point(local_pos);
        let dist = local_pos.distance(closest);
        if dist > self.grab_radius.max(self.width * 0.5) {
            return false;
        }
        if self.require_facing
            && let Some(fwd) = climber_forward.and_then(|v| v.try_normalize())
        {
            let into_ladder = -self.normalized_facing();
            if fwd.dot(into_ladder) < self.min_facing_dot {
                return false;
            }
        }
        true
    }

    /// Advances normalized climb progress `current_t` over `dt` seconds.
    ///
    /// Positive `input_y` climbs up; negative climbs down. If `slide` is true and allowed,
    /// the climber slides down at [`Self::slide_down_speed`].
    #[must_use]
    pub fn climb_step(
        &self,
        current_t: f32,
        input_y: f32,
        slide: bool,
        dt: f32,
    ) -> (f32, LadderStepOutcome) {
        let len = self.length();
        if !self.active || len <= f32::EPSILON || dt <= 0.0 {
            return (current_t.clamp(0.0, 1.0), LadderStepOutcome::Climbing);
        }
        let delta_units = if slide && self.allow_slide_down {
            -self.slide_down_speed.max(0.0) * dt
        } else {
            input_y.clamp(-1.0, 1.0) * self.climb_speed.max(0.0) * dt
        };
        let next_t = current_t + delta_units / len;
        if next_t >= 1.0 {
            (1.0, LadderStepOutcome::ReachedTop)
        } else if next_t <= 0.0 {
            (0.0, LadderStepOutcome::ReachedBottom)
        } else {
            (next_t, LadderStepOutcome::Climbing)
        }
    }
}

/// Anchor point usable by grappling hooks, zip-tethers, or swing launchers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrapplePointComponent {
    /// Local-space anchor offset from the owning entity's transform.
    pub anchor_offset: Vec3,
    /// Maximum distance from which the anchor can be targeted.
    pub max_range: f32,
    /// Minimum distance required to initiate a grapple.
    pub min_range: f32,
    /// Pull speed in units per second toward the anchor.
    pub pull_speed: f32,
    /// Distance at which the actor is considered to have arrived at the anchor.
    pub arrival_radius: f32,
    /// Maximum half-angle cone (in degrees) from the player's aim ray.
    pub max_aim_angle_deg: f32,
    /// Whether pendulum swinging is allowed instead of pure linear pulling.
    pub swing_enabled: bool,
    /// Whether targeting requires an unobstructed line of sight.
    pub require_line_of_sight: bool,
    /// Cooldown duration in seconds after triggering.
    pub cooldown: f32,
    /// Remaining cooldown seconds before this point can be used again.
    pub remaining_cooldown: f32,
    /// If true, this anchor can only be used once until [`Self::reset`] is called.
    pub one_shot: bool,
    /// Whether a one-shot anchor has already been consumed.
    pub consumed: bool,
    /// Whether this grapple point is currently enabled.
    pub enabled: bool,
    /// Optional designer tag (e.g. `"heavy"`, `"stealth"`, `"boss"`).
    pub tag: String,
}

impl Default for GrapplePointComponent {
    fn default() -> Self {
        Self {
            anchor_offset: Vec3::ZERO,
            max_range: 18.0,
            min_range: 2.5,
            pull_speed: 22.0,
            arrival_radius: 1.2,
            max_aim_angle_deg: 35.0,
            swing_enabled: true,
            require_line_of_sight: true,
            cooldown: 1.0,
            remaining_cooldown: 0.0,
            one_shot: false,
            consumed: false,
            enabled: true,
            tag: String::new(),
        }
    }
}

impl GrapplePointComponent {
    /// Returns true if the anchor is enabled, off cooldown, and not consumed.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.enabled && !self.consumed && self.remaining_cooldown <= 0.0
    }

    /// Computes a targeting score in `0.0..=1.0` (higher is better), or `None` if out of range or cone.
    #[must_use]
    pub fn score_target(&self, origin: Vec3, world_anchor: Vec3, aim_dir: Vec3) -> Option<f32> {
        if !self.is_ready() {
            return None;
        }
        let to_anchor = world_anchor - origin;
        let dist = to_anchor.length();
        if dist < self.min_range || dist > self.max_range || dist <= f32::EPSILON {
            return None;
        }
        let aim_norm = aim_dir.try_normalize()?;
        let dir_to_anchor = to_anchor / dist;
        let min_cos = self.max_aim_angle_deg.clamp(0.0, 180.0).to_radians().cos();
        let align = aim_norm.dot(dir_to_anchor);
        if align < min_cos {
            return None;
        }
        let aim_score = ((align - min_cos) / (1.0 - min_cos).max(1e-4)).clamp(0.0, 1.0);
        let range_span = (self.max_range - self.min_range).max(1e-4);
        let dist_score = 1.0 - ((dist - self.min_range) / range_span).clamp(0.0, 1.0);
        Some(aim_score * 0.75 + dist_score * 0.25)
    }

    /// Returns true if `origin` aiming along `aim_dir` can legally target `world_anchor`.
    #[must_use]
    pub fn can_target(&self, origin: Vec3, world_anchor: Vec3, aim_dir: Vec3) -> bool {
        self.score_target(origin, world_anchor, aim_dir).is_some()
    }

    /// Computes the pull velocity vector from `from_pos` toward `world_anchor`.
    #[must_use]
    pub fn pull_velocity(&self, from_pos: Vec3, world_anchor: Vec3) -> Vec3 {
        let dir = (world_anchor - from_pos)
            .try_normalize()
            .unwrap_or(Vec3::ZERO);
        dir * self.pull_speed.max(0.0)
    }

    /// Returns true if `pos` is within [`Self::arrival_radius`] of `world_anchor`.
    #[must_use]
    pub fn has_arrived(&self, pos: Vec3, world_anchor: Vec3) -> bool {
        pos.distance(world_anchor) <= self.arrival_radius.max(0.0)
    }

    /// Consumes a grapple activation, starting cooldown and marking one-shot points consumed.
    pub fn trigger(&mut self) -> bool {
        if !self.is_ready() {
            return false;
        }
        self.remaining_cooldown = self.cooldown.max(0.0);
        if self.one_shot {
            self.consumed = true;
        }
        true
    }

    /// Advances the cooldown timer by `dt` seconds.
    pub fn tick(&mut self, dt: f32) {
        if dt > 0.0 && self.remaining_cooldown > 0.0 {
            self.remaining_cooldown = (self.remaining_cooldown - dt).max(0.0);
        }
    }

    /// Resets cooldown and one-shot consumption state.
    pub fn reset(&mut self) {
        self.remaining_cooldown = 0.0;
        self.consumed = false;
    }
}

/// Result of advancing a rider along a [`ZiplineComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ZiplineAdvanceResult {
    /// Updated normalized parameter along the cable (`0.0..=1.0`).
    pub t: f32,
    /// Updated scalar travel speed along the cable.
    pub speed: f32,
    /// Local-space position on the sagged cable.
    pub position: Vec3,
    /// Whether the rider reached an endpoint and detached.
    pub detached: bool,
}

/// Overhead cable zipline connecting two local-space endpoints with optional parabolic sag.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ZiplineComponent {
    /// Local-space start endpoint.
    pub start_offset: Vec3,
    /// Local-space end endpoint.
    pub end_offset: Vec3,
    /// Initial/base travel speed in units per second.
    pub base_speed: f32,
    /// Maximum attainable travel speed in units per second.
    pub max_speed: f32,
    /// Gravity acceleration magnitude used to accelerate downhill / decelerate uphill.
    pub gravity_accel: f32,
    /// Linear speed damping factor per second.
    pub friction: f32,
    /// Maximum vertical midpoint sag in world units (`>= 0.0`).
    pub sag_amount: f32,
    /// Maximum distance from the cable at which an actor can attach.
    pub attach_radius: f32,
    /// Whether riders may travel from `end_offset` back toward `start_offset`.
    pub bidirectional: bool,
    /// Whether reaching either endpoint automatically detaches the rider.
    pub auto_detach_at_end: bool,
    /// Whether the zipline is currently active.
    pub enabled: bool,
}

impl Default for ZiplineComponent {
    fn default() -> Self {
        Self {
            start_offset: Vec3::ZERO,
            end_offset: Vec3::new(0.0, -4.0, 12.0),
            base_speed: 10.0,
            max_speed: 24.0,
            gravity_accel: 9.81,
            friction: 0.15,
            sag_amount: 0.5,
            attach_radius: 1.25,
            bidirectional: true,
            auto_detach_at_end: true,
            enabled: true,
        }
    }
}

impl ZiplineComponent {
    /// Straight-line chord length between endpoints.
    #[must_use]
    pub fn length(&self) -> f32 {
        (self.end_offset - self.start_offset).length()
    }

    /// Normalized chord direction from start to end.
    #[must_use]
    pub fn direction(&self) -> Vec3 {
        (self.end_offset - self.start_offset)
            .try_normalize()
            .unwrap_or(Vec3::Z)
    }

    /// Evaluates the local-space position on the sagged cable at `t` in `0.0..=1.0`.
    #[must_use]
    pub fn position_at(&self, t: f32) -> Vec3 {
        let tc = t.clamp(0.0, 1.0);
        let base = self.start_offset.lerp(self.end_offset, tc);
        let sag = 4.0 * tc * (1.0 - tc) * self.sag_amount.max(0.0);
        base - Vec3::Y * sag
    }

    /// Normalized tangent vector along the sagged cable at `t` in `0.0..=1.0`.
    #[must_use]
    pub fn tangent_at(&self, t: f32) -> Vec3 {
        let tc = t.clamp(0.0, 1.0);
        let chord = self.end_offset - self.start_offset;
        let dsag_dt = 4.0 * (1.0 - 2.0 * tc) * self.sag_amount.max(0.0);
        let deriv = chord - Vec3::Y * dsag_dt;
        deriv.try_normalize().unwrap_or(Vec3::Z)
    }

    /// Finds the closest parameter `t` and cable point to `local_pos`.
    #[must_use]
    pub fn closest_point(&self, local_pos: Vec3) -> (f32, Vec3) {
        let seg = self.end_offset - self.start_offset;
        let len_sq = seg.length_squared();
        if len_sq <= f32::EPSILON {
            return (0.0, self.start_offset);
        }
        let t = ((local_pos - self.start_offset).dot(seg) / len_sq).clamp(0.0, 1.0);
        (t, self.position_at(t))
    }

    /// If `local_pos` is within [`Self::attach_radius`], returns the attachment parameter `t`.
    #[must_use]
    pub fn can_attach(&self, local_pos: Vec3) -> Option<f32> {
        if !self.enabled || self.length() <= f32::EPSILON {
            return None;
        }
        let (t, point) = self.closest_point(local_pos);
        if local_pos.distance(point) <= self.attach_radius.max(0.0) {
            Some(t)
        } else {
            None
        }
    }

    /// Advances a rider along the zipline using slope gravity and friction.
    ///
    /// `dir_sign` is `+1.0` to travel start-to-end or `-1.0` to travel end-to-start.
    #[must_use]
    pub fn advance(&self, t: f32, speed: f32, dir_sign: f32, dt: f32) -> ZiplineAdvanceResult {
        let clamped_t = t.clamp(0.0, 1.0);
        let len = self.length();
        if !self.enabled || len <= f32::EPSILON || dt <= 0.0 {
            return ZiplineAdvanceResult {
                t: clamped_t,
                speed: speed.max(0.0),
                position: self.position_at(clamped_t),
                detached: false,
            };
        }
        let effective_sign = if dir_sign < 0.0 && self.bidirectional {
            -1.0
        } else {
            1.0
        };
        let travel_dir = self.tangent_at(clamped_t) * effective_sign;
        let slope_accel = (-Vec3::Y * self.gravity_accel.max(0.0)).dot(travel_dir);
        let damped = (speed + slope_accel * dt) * (1.0 - (self.friction.max(0.0) * dt)).max(0.0);
        let new_speed = damped.clamp(0.0, self.max_speed.max(self.base_speed).max(0.0));
        let raw_t = clamped_t + (effective_sign * new_speed * dt) / len;
        let reached_end = raw_t >= 1.0 || raw_t <= 0.0;
        let new_t = raw_t.clamp(0.0, 1.0);
        ZiplineAdvanceResult {
            t: new_t,
            speed: new_speed,
            position: self.position_at(new_t),
            detached: reached_end && self.auto_detach_at_end,
        }
    }
}

/// Payload produced when a [`TeleporterComponent`] successfully executes a teleport.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TeleportResult {
    /// Destination world position.
    pub destination_position: Vec3,
    /// Destination world rotation.
    pub destination_rotation: Quat,
    /// Transformed velocity after teleportation.
    pub exit_velocity: Vec3,
}

/// Point-to-point or named-target teleporter pad/portal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeleporterComponent {
    /// Logical identifier of the destination teleporter entity.
    pub target_id: String,
    /// Explicit world-space destination override when not resolving by `target_id`.
    pub target_position: Option<Vec3>,
    /// Explicit destination rotation override.
    pub target_rotation: Option<Quat>,
    /// Offset applied in the destination's local space to avoid immediate re-triggering.
    pub exit_offset: Vec3,
    /// Radius within which entities activate the teleporter.
    pub trigger_radius: f32,
    /// Cooldown duration in seconds after each use.
    pub cooldown: f32,
    /// Remaining cooldown time in seconds.
    pub remaining_cooldown: f32,
    /// Whether incoming velocity is preserved across teleportation.
    pub preserve_velocity: bool,
    /// Whether preserved velocity is rotated from source orientation into destination orientation.
    pub align_velocity_to_exit: bool,
    /// If true, this teleporter only sends and does not accept incoming transfers.
    pub one_way: bool,
    /// Whether the player must press an interact action instead of merely entering range.
    pub requires_interact: bool,
    /// Channel filter ID for pairing linked portals.
    pub channel_id: u32,
    /// Lifetime count of successful teleport activations.
    pub total_uses: u64,
    /// Whether the teleporter is currently active.
    pub enabled: bool,
}

impl Default for TeleporterComponent {
    fn default() -> Self {
        Self {
            target_id: String::new(),
            target_position: None,
            target_rotation: None,
            exit_offset: Vec3::new(0.0, 0.0, 1.5),
            trigger_radius: 1.5,
            cooldown: 1.0,
            remaining_cooldown: 0.0,
            preserve_velocity: true,
            align_velocity_to_exit: false,
            one_way: false,
            requires_interact: false,
            channel_id: 0,
            total_uses: 0,
            enabled: true,
        }
    }
}

impl TeleporterComponent {
    /// Returns true if the teleporter is enabled and off cooldown.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.enabled && self.remaining_cooldown <= 0.0
    }

    /// Returns true if `entity_pos` is within [`Self::trigger_radius`] of `teleporter_pos`.
    #[must_use]
    pub fn is_in_range(&self, teleporter_pos: Vec3, entity_pos: Vec3) -> bool {
        teleporter_pos.distance(entity_pos) <= self.trigger_radius.max(0.0)
    }

    /// Checks whether an entity can trigger this teleporter right now.
    #[must_use]
    pub fn can_teleport(&self, teleporter_pos: Vec3, entity_pos: Vec3, interacting: bool) -> bool {
        self.is_ready()
            && self.is_in_range(teleporter_pos, entity_pos)
            && (!self.requires_interact || interacting)
    }

    /// Computes the destination position and rotation including [`Self::exit_offset`].
    #[must_use]
    pub fn compute_destination(&self, fallback_pos: Vec3, fallback_rot: Quat) -> (Vec3, Quat) {
        let base_rot = self.target_rotation.unwrap_or(fallback_rot).normalize();
        let base_pos = self.target_position.unwrap_or(fallback_pos);
        (base_pos + base_rot * self.exit_offset, base_rot)
    }

    /// Transforms an entity's incoming velocity according to teleport velocity settings.
    #[must_use]
    pub fn transform_velocity(&self, velocity: Vec3, source_rot: Quat, dest_rot: Quat) -> Vec3 {
        if !self.preserve_velocity {
            return Vec3::ZERO;
        }
        if self.align_velocity_to_exit {
            let delta_rot = dest_rot.normalize() * source_rot.normalize().inverse();
            delta_rot * velocity
        } else {
            velocity
        }
    }

    /// Executes the teleporter if ready, starting cooldown and incrementing [`Self::total_uses`].
    pub fn trigger(
        &mut self,
        fallback_pos: Vec3,
        source_rot: Quat,
        velocity: Vec3,
    ) -> Option<TeleportResult> {
        if !self.is_ready() {
            return None;
        }
        let (destination_position, destination_rotation) =
            self.compute_destination(fallback_pos, source_rot);
        let exit_velocity = self.transform_velocity(velocity, source_rot, destination_rotation);
        self.remaining_cooldown = self.cooldown.max(0.0);
        self.total_uses = self.total_uses.saturating_add(1);
        Some(TeleportResult {
            destination_position,
            destination_rotation,
            exit_velocity,
        })
    }

    /// Advances the cooldown timer by `dt` seconds.
    pub fn tick(&mut self, dt: f32) {
        if dt > 0.0 && self.remaining_cooldown > 0.0 {
            self.remaining_cooldown = (self.remaining_cooldown - dt).max(0.0);
        }
    }

    /// Clears remaining cooldown and resets the activation counter.
    pub fn reset(&mut self) {
        self.remaining_cooldown = 0.0;
        self.total_uses = 0;
    }
}

/// Kinetic launch pad that propels entering entities along a configured direction.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JumpPadComponent {
    /// Launch direction vector (normalized automatically when queried).
    pub launch_direction: Vec3,
    /// Launch speed magnitude in units per second.
    pub launch_speed: f32,
    /// Whether the pad replaces existing vertical velocity instead of adding to it.
    pub override_vertical_velocity: bool,
    /// Whether incoming horizontal velocity is kept when launching.
    pub preserve_horizontal_velocity: bool,
    /// Fraction (`0.0..=1.0`) of horizontal velocity preserved when `preserve_horizontal_velocity` is true.
    pub horizontal_retention: f32,
    /// Activation radius around the pad center.
    pub trigger_radius: f32,
    /// Cooldown duration in seconds between activations.
    pub cooldown: f32,
    /// Remaining cooldown seconds.
    pub remaining_cooldown: f32,
    /// Optional duration during which player air-control is locked after launch.
    pub air_control_lock_duration: f32,
    /// Total number of times this pad has launched an entity.
    pub activation_count: u64,
    /// Whether the jump pad is currently active.
    pub enabled: bool,
}

impl Default for JumpPadComponent {
    fn default() -> Self {
        Self {
            launch_direction: Vec3::new(0.0, 1.0, 0.35),
            launch_speed: 16.0,
            override_vertical_velocity: true,
            preserve_horizontal_velocity: true,
            horizontal_retention: 0.5,
            trigger_radius: 1.5,
            cooldown: 0.5,
            remaining_cooldown: 0.0,
            air_control_lock_duration: 0.0,
            activation_count: 0,
            enabled: true,
        }
    }
}

impl JumpPadComponent {
    /// Normalized launch direction, defaulting to [`Vec3::Y`] if degenerate.
    #[must_use]
    pub fn normalized_direction(&self) -> Vec3 {
        self.launch_direction.try_normalize().unwrap_or(Vec3::Y)
    }

    /// Raw launch velocity vector produced by the pad.
    #[must_use]
    pub fn launch_velocity(&self) -> Vec3 {
        self.normalized_direction() * self.launch_speed.max(0.0)
    }

    /// Combines the pad's launch impulse with an entity's `current_velocity`.
    #[must_use]
    pub fn apply_to_velocity(&self, current_velocity: Vec3) -> Vec3 {
        let launch = self.launch_velocity();
        let kept_h = if self.preserve_horizontal_velocity {
            Vec3::new(current_velocity.x, 0.0, current_velocity.z)
                * self.horizontal_retention.clamp(0.0, 1.0)
        } else {
            Vec3::ZERO
        };
        let vy = if self.override_vertical_velocity {
            launch.y
        } else {
            current_velocity.y + launch.y
        };
        Vec3::new(launch.x + kept_h.x, vy, launch.z + kept_h.z)
    }

    /// Returns true if the pad is enabled and off cooldown.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.enabled && self.remaining_cooldown <= 0.0
    }

    /// Returns true if `entity_pos` is within [`Self::trigger_radius`] of `pad_pos`.
    #[must_use]
    pub fn is_in_range(&self, pad_pos: Vec3, entity_pos: Vec3) -> bool {
        pad_pos.distance(entity_pos) <= self.trigger_radius.max(0.0)
    }

    /// Attempts to launch an entity at `entity_pos`, returning its new velocity if triggered.
    pub fn try_launch(
        &mut self,
        pad_pos: Vec3,
        entity_pos: Vec3,
        current_velocity: Vec3,
    ) -> Option<Vec3> {
        if !self.is_ready() || !self.is_in_range(pad_pos, entity_pos) {
            return None;
        }
        let result = self.apply_to_velocity(current_velocity);
        self.remaining_cooldown = self.cooldown.max(0.0);
        self.activation_count = self.activation_count.saturating_add(1);
        Some(result)
    }

    /// Estimates the apex height reached above the pad under positive downward `gravity`.
    #[must_use]
    pub fn peak_height(&self, gravity: f32) -> f32 {
        let g = gravity.abs();
        let vy = self.launch_velocity().y.max(0.0);
        if g <= f32::EPSILON {
            return 0.0;
        }
        (vy * vy) / (2.0 * g)
    }

    /// Estimates total round-trip airtime over flat ground under positive downward `gravity`.
    #[must_use]
    pub fn estimate_flight_time(&self, gravity: f32) -> f32 {
        let g = gravity.abs();
        let vy = self.launch_velocity().y.max(0.0);
        if g <= f32::EPSILON {
            return 0.0;
        }
        (2.0 * vy) / g
    }

    /// Advances the cooldown timer by `dt` seconds.
    pub fn tick(&mut self, dt: f32) {
        if dt > 0.0 && self.remaining_cooldown > 0.0 {
            self.remaining_cooldown = (self.remaining_cooldown - dt).max(0.0);
        }
    }

    /// Resets cooldown and activation count.
    pub fn reset(&mut self) {
        self.remaining_cooldown = 0.0;
        self.activation_count = 0;
    }
}

/// Traversal mode for a [`MovingPlatformComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PlatformMode {
    /// Wraps from the final waypoint directly back to the first.
    Loop,
    /// Reverses direction at the start and end waypoints.
    #[default]
    PingPong,
    /// Travels to the final waypoint and stops.
    Once,
    /// Does not advance automatically unless driven externally.
    Manual,
}

/// Interpolation curve applied within each platform waypoint segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PlatformEasing {
    /// Constant velocity within each segment.
    Linear,
    /// Hermite smoothstep easing (`3t^2 - 2t^3`).
    #[default]
    SmoothStep,
    /// Cubic ease-in-out curve for gentle acceleration and braking.
    EaseInOutCubic,
}

impl PlatformEasing {
    /// Evaluates the easing curve for `t` clamped to `0.0..=1.0`.
    #[must_use]
    pub fn apply(self, t: f32) -> f32 {
        let x = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => x,
            Self::SmoothStep => x * x * (3.0 - 2.0 * x),
            Self::EaseInOutCubic => {
                if x < 0.5 {
                    4.0 * x * x * x
                } else {
                    1.0 - (-2.0 * x + 2.0).powi(3) * 0.5
                }
            }
        }
    }
}

/// Waypoint-driven moving platform with easing, dwell delays, and passenger delta tracking.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MovingPlatformComponent {
    /// Ordered waypoints in local or world space.
    pub waypoints: Vec<Vec3>,
    /// Path cycling mode.
    pub mode: PlatformMode,
    /// Segment interpolation easing curve.
    pub easing: PlatformEasing,
    /// Linear travel speed in units per second.
    pub speed: f32,
    /// Dwell pause in seconds upon arriving at each waypoint.
    pub wait_time: f32,
    /// Index of the segment's starting waypoint.
    pub current_segment: usize,
    /// Normalized progress within the current segment (`0.0..=1.0`).
    pub segment_t: f32,
    /// Direction of travel: `+1` forward, `-1` backward.
    pub direction: i8,
    /// Remaining dwell timer in seconds at the current waypoint.
    pub wait_timer: f32,
    /// Most recently evaluated platform position.
    pub current_position: Vec3,
    /// Displacement applied during the most recent [`Self::update`] call.
    pub last_delta: Vec3,
    /// Instantaneous velocity computed during the most recent [`Self::update`] call.
    pub velocity: Vec3,
    /// Whether the platform is currently advancing.
    pub active: bool,
    /// Whether standing passengers should inherit [`Self::last_delta`].
    pub carry_passengers: bool,
}

impl Default for MovingPlatformComponent {
    fn default() -> Self {
        Self {
            waypoints: vec![Vec3::ZERO, Vec3::new(0.0, 0.0, 6.0)],
            mode: PlatformMode::PingPong,
            easing: PlatformEasing::SmoothStep,
            speed: 3.0,
            wait_time: 0.5,
            current_segment: 0,
            segment_t: 0.0,
            direction: 1,
            wait_timer: 0.0,
            current_position: Vec3::ZERO,
            last_delta: Vec3::ZERO,
            velocity: Vec3::ZERO,
            active: true,
            carry_passengers: true,
        }
    }
}

impl MovingPlatformComponent {
    /// Number of waypoints defined on this platform.
    #[must_use]
    pub fn waypoint_count(&self) -> usize {
        self.waypoints.len()
    }

    /// Returns true while paused at a waypoint.
    #[must_use]
    pub fn is_waiting(&self) -> bool {
        self.wait_timer > 0.0
    }

    /// Total polyline path length across all segments (closing loop if [`PlatformMode::Loop`]).
    #[must_use]
    pub fn total_path_length(&self) -> f32 {
        if self.waypoints.len() < 2 {
            return 0.0;
        }
        let mut total = 0.0;
        for pair in self.waypoints.windows(2) {
            total += pair[0].distance(pair[1]);
        }
        if self.mode == PlatformMode::Loop
            && let (Some(first), Some(last)) = (self.waypoints.first(), self.waypoints.last())
        {
            total += last.distance(*first);
        }
        total
    }

    /// Returns the index of the next waypoint being approached, if any.
    #[must_use]
    pub fn current_target_index(&self) -> Option<usize> {
        let count = self.waypoints.len();
        if count < 2 {
            return None;
        }
        let idx = self.current_segment % count;
        if self.direction >= 0 {
            if idx + 1 < count {
                Some(idx + 1)
            } else if self.mode == PlatformMode::Loop {
                Some(0)
            } else {
                None
            }
        } else if idx > 0 {
            Some(idx - 1)
        } else if self.mode == PlatformMode::Loop {
            Some(count - 1)
        } else {
            None
        }
    }

    /// Evaluates an eased position between waypoint indices `from` and `to` at `t`.
    #[must_use]
    pub fn evaluate_segment_position(&self, from: usize, to: usize, t: f32) -> Vec3 {
        let a = self
            .waypoints
            .get(from)
            .copied()
            .unwrap_or(self.current_position);
        let b = self.waypoints.get(to).copied().unwrap_or(a);
        a.lerp(b, self.easing.apply(t))
    }

    /// Returns the displacement delta that should be applied to passengers on this platform.
    #[must_use]
    pub fn carry_offset(&self) -> Vec3 {
        if self.carry_passengers {
            self.last_delta
        } else {
            Vec3::ZERO
        }
    }

    /// Enables or pauses automatic platform motion.
    pub fn set_active(&mut self, active: bool) {
        self.active = active;
    }

    /// Reverses the platform's travel direction in-place along the current segment.
    pub fn reverse(&mut self) {
        if let Some(target) = self.current_target_index() {
            self.current_segment = target;
            self.segment_t = 1.0 - self.segment_t.clamp(0.0, 1.0);
        }
        self.direction = if self.direction >= 0 { -1 } else { 1 };
    }

    /// Resets the platform back to its first waypoint.
    pub fn reset(&mut self) {
        self.current_segment = 0;
        self.segment_t = 0.0;
        self.direction = 1;
        self.wait_timer = 0.0;
        self.current_position = self.waypoints.first().copied().unwrap_or(Vec3::ZERO);
        self.last_delta = Vec3::ZERO;
        self.velocity = Vec3::ZERO;
    }

    /// Advances the platform by `dt` seconds and returns the world/local displacement delta.
    pub fn update(&mut self, dt: f32) -> Vec3 {
        if !self.active
            || self.mode == PlatformMode::Manual
            || dt <= 0.0
            || self.waypoints.len() < 2
        {
            self.last_delta = Vec3::ZERO;
            self.velocity = Vec3::ZERO;
            return Vec3::ZERO;
        }

        if self.wait_timer > 0.0 {
            self.wait_timer = (self.wait_timer - dt).max(0.0);
            self.last_delta = Vec3::ZERO;
            self.velocity = Vec3::ZERO;
            return Vec3::ZERO;
        }

        let Some(target_idx) = self.current_target_index() else {
            self.last_delta = Vec3::ZERO;
            self.velocity = Vec3::ZERO;
            return Vec3::ZERO;
        };

        let from_idx = self.current_segment % self.waypoints.len();
        let seg_len = self.waypoints[from_idx].distance(self.waypoints[target_idx]);
        let next_t = if seg_len <= f32::EPSILON {
            1.0
        } else {
            self.segment_t + (self.speed.max(0.0) * dt) / seg_len
        };

        let prev_pos = self.current_position;
        if next_t >= 1.0 {
            self.current_position = self.waypoints[target_idx];
            self.segment_t = 0.0;
            self.current_segment = target_idx;
            self.wait_timer = self.wait_time.max(0.0);

            let count = self.waypoints.len();
            match self.mode {
                PlatformMode::PingPong => {
                    if self.direction >= 0 && self.current_segment + 1 >= count {
                        self.direction = -1;
                    } else if self.direction < 0 && self.current_segment == 0 {
                        self.direction = 1;
                    }
                }
                PlatformMode::Once => {
                    if self.direction >= 0 && self.current_segment + 1 >= count {
                        self.active = false;
                    }
                }
                PlatformMode::Loop | PlatformMode::Manual => {}
            }
        } else {
            self.segment_t = next_t;
            self.current_position =
                self.evaluate_segment_position(from_idx, target_idx, self.segment_t);
        }

        self.last_delta = self.current_position - prev_pos;
        self.velocity = self.last_delta / dt;
        self.last_delta
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ladder_climb_and_grab() {
        let ladder = LadderComponent::default();
        assert!((ladder.length() - 4.0).abs() < 1e-4);
        assert!(ladder.can_grab(Vec3::new(0.0, 1.5, 0.5), Some(-Vec3::Z)));
        assert!(!ladder.can_grab(Vec3::new(0.0, 1.5, 0.5), Some(Vec3::Z)));
        assert!(!ladder.can_grab(Vec3::new(5.0, 1.5, 0.0), None));

        let (t1, out1) = ladder.climb_step(0.0, 1.0, false, 0.5);
        assert_eq!(out1, LadderStepOutcome::Climbing);
        assert!((t1 - 0.375).abs() < 1e-4);

        let (t_top, out_top) = ladder.climb_step(0.9, 1.0, false, 1.0);
        assert_eq!(t_top, 1.0);
        assert_eq!(out_top, LadderStepOutcome::ReachedTop);

        let (t_bot, out_bot) = ladder.climb_step(0.2, 0.0, true, 1.0);
        assert_eq!(t_bot, 0.0);
        assert_eq!(out_bot, LadderStepOutcome::ReachedBottom);
    }

    #[test]
    fn grapple_point_targeting_and_cooldown() {
        let mut grapple = GrapplePointComponent {
            one_shot: true,
            cooldown: 2.0,
            ..Default::default()
        };
        let origin = Vec3::ZERO;
        let anchor = Vec3::new(0.0, 4.0, 10.0);
        let aim = (anchor - origin).normalize();

        let score = grapple.score_target(origin, anchor, aim).unwrap();
        assert!(score > 0.7 && score <= 1.0);
        assert!(!grapple.can_target(origin, anchor, -aim));
        assert!(!grapple.can_target(origin, Vec3::new(0.0, 0.0, 1.0), Vec3::Z));

        assert!(grapple.trigger());
        assert!(!grapple.is_ready());
        assert!(!grapple.trigger());

        grapple.tick(2.5);
        assert!(grapple.consumed);
        assert!(!grapple.is_ready());

        grapple.reset();
        assert!(grapple.is_ready());
    }

    #[test]
    fn zipline_sag_and_advance() {
        let zip = ZiplineComponent {
            start_offset: Vec3::ZERO,
            end_offset: Vec3::new(0.0, -2.0, 10.0),
            sag_amount: 1.0,
            ..Default::default()
        };
        let mid = zip.position_at(0.5);
        assert!((mid.y - (-2.0)).abs() < 1e-4);
        assert!(zip.can_attach(mid + Vec3::new(0.0, 0.5, 0.0)).is_some());
        assert!(zip.can_attach(Vec3::new(10.0, 0.0, 0.0)).is_none());

        let step = zip.advance(0.0, zip.base_speed, 1.0, 0.25);
        assert!(step.t > 0.0 && step.t < 1.0);
        assert!(!step.detached);

        let end = zip.advance(0.95, 20.0, 1.0, 0.5);
        assert_eq!(end.t, 1.0);
        assert!(end.detached);
    }

    #[test]
    fn teleporter_trigger_and_velocity_alignment() {
        let mut tp = TeleporterComponent {
            target_position: Some(Vec3::new(20.0, 0.0, 0.0)),
            target_rotation: Some(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2)),
            align_velocity_to_exit: true,
            cooldown: 1.0,
            ..Default::default()
        };
        assert!(tp.can_teleport(Vec3::ZERO, Vec3::new(0.5, 0.0, 0.0), false));
        assert!(!tp.can_teleport(Vec3::ZERO, Vec3::new(5.0, 0.0, 0.0), true));

        let res = tp
            .trigger(Vec3::ZERO, Quat::IDENTITY, Vec3::new(0.0, 0.0, 5.0))
            .unwrap();
        assert_eq!(tp.total_uses, 1);
        assert!(!tp.is_ready());
        assert!((res.destination_position - Vec3::new(21.5, 0.0, 0.0)).length() < 1e-3);
        assert!((res.exit_velocity.x - 5.0).abs() < 1e-3);

        tp.tick(1.0);
        assert!(tp.is_ready());
    }

    #[test]
    fn jump_pad_launch_and_kinematics() {
        let mut pad = JumpPadComponent {
            launch_direction: Vec3::Y,
            launch_speed: 10.0,
            horizontal_retention: 0.5,
            cooldown: 0.5,
            ..Default::default()
        };
        let v = pad
            .try_launch(
                Vec3::ZERO,
                Vec3::new(0.5, 0.0, 0.0),
                Vec3::new(6.0, -5.0, 0.0),
            )
            .unwrap();
        assert!((v.x - 3.0).abs() < 1e-4);
        assert!((v.y - 10.0).abs() < 1e-4);
        assert_eq!(pad.activation_count, 1);
        assert!(pad.try_launch(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO).is_none());

        assert!((pad.peak_height(10.0) - 5.0).abs() < 1e-4);
        assert!((pad.estimate_flight_time(10.0) - 2.0).abs() < 1e-4);
    }

    #[test]
    fn moving_platform_ping_pong_and_carry() {
        let mut plat = MovingPlatformComponent {
            waypoints: vec![Vec3::ZERO, Vec3::new(0.0, 0.0, 4.0)],
            mode: PlatformMode::PingPong,
            easing: PlatformEasing::Linear,
            speed: 2.0,
            wait_time: 0.5,
            ..Default::default()
        };
        let d1 = plat.update(1.0);
        assert!((d1.z - 2.0).abs() < 1e-4);
        assert!((plat.carry_offset().z - 2.0).abs() < 1e-4);

        let d2 = plat.update(1.5);
        assert!((d2.z - 2.0).abs() < 1e-4);
        assert_eq!(plat.direction, -1);
        assert!(plat.is_waiting());

        let wait_delta = plat.update(0.5);
        assert_eq!(wait_delta, Vec3::ZERO);
        assert!(!plat.is_waiting());

        let back = plat.update(1.0);
        assert!((back.z - (-2.0)).abs() < 1e-4);
    }

    #[test]
    fn serde_round_trip_all_components() {
        let ladder: LadderComponent =
            serde_json::from_str(&serde_json::to_string(&LadderComponent::default()).unwrap())
                .unwrap();
        assert!((ladder.climb_speed - 3.0).abs() < 1e-4);

        let grapple: GrapplePointComponent = serde_json::from_str(
            &serde_json::to_string(&GrapplePointComponent::default()).unwrap(),
        )
        .unwrap();
        assert!((grapple.max_range - 18.0).abs() < 1e-4);

        let zip: ZiplineComponent =
            serde_json::from_str(&serde_json::to_string(&ZiplineComponent::default()).unwrap())
                .unwrap();
        assert!((zip.sag_amount - 0.5).abs() < 1e-4);

        let tp: TeleporterComponent =
            serde_json::from_str(&serde_json::to_string(&TeleporterComponent::default()).unwrap())
                .unwrap();
        assert!((tp.trigger_radius - 1.5).abs() < 1e-4);

        let pad: JumpPadComponent =
            serde_json::from_str(&serde_json::to_string(&JumpPadComponent::default()).unwrap())
                .unwrap();
        assert!((pad.launch_speed - 16.0).abs() < 1e-4);

        let plat: MovingPlatformComponent = serde_json::from_str(
            &serde_json::to_string(&MovingPlatformComponent::default()).unwrap(),
        )
        .unwrap();
        assert_eq!(plat.waypoint_count(), 2);
    }
}
