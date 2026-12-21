//! Craig Reynolds-style AI steering behaviors for autonomous 3D agents.
//!
//! All steering functions return a force vector clamped to [`SteeringAgent::max_force`].
//! Behaviors are pure and deterministic (aside from the explicit jitter sample passed to
//! [`wander`]), making them straightforward to unit-test, replay, and compose.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// Small epsilon used to guard against division by zero and degenerate normalizations.
const EPSILON: f32 = 1e-6;

/// Kinematic state and limits for a steered agent.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SteeringAgent {
    /// World-space position of the agent.
    pub position: Vec3,
    /// Current world-space linear velocity.
    pub velocity: Vec3,
    /// Maximum linear speed (units per second).
    pub max_speed: f32,
    /// Maximum steering force magnitude that behaviors may produce.
    pub max_force: f32,
    /// Agent mass used to convert steering force to acceleration (`a = F / m`).
    pub mass: f32,
}

impl Default for SteeringAgent {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            velocity: Vec3::ZERO,
            max_speed: 10.0,
            max_force: 20.0,
            mass: 1.0,
        }
    }
}

impl SteeringAgent {
    /// Creates a new steering agent with the given position, velocity, and limits.
    pub fn new(position: Vec3, velocity: Vec3, max_speed: f32, max_force: f32, mass: f32) -> Self {
        Self {
            position,
            velocity,
            max_speed,
            max_force,
            mass,
        }
    }

    /// Returns a unit forward direction derived from velocity, defaulting to [`Vec3::Z`]
    /// when the agent is stationary or has a non-finite velocity.
    pub fn forward(&self) -> Vec3 {
        if self.velocity.is_finite() && self.velocity.length_squared() > EPSILON * EPSILON {
            self.velocity.normalize()
        } else {
            Vec3::Z
        }
    }

    /// Applies a steering force for `dt` seconds using semi-implicit Euler integration.
    ///
    /// The force is clamped to [`Self::max_force`], divided by a safe mass (defaulting to
    /// `1.0` if non-positive or non-finite), and the resulting velocity is clamped to
    /// [`Self::max_speed`]. Non-positive or non-finite `dt` values are ignored.
    pub fn integrate(&mut self, steering_force: Vec3, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let clamped_force = clamp_magnitude(steering_force, self.max_force);
        let safe_mass = if self.mass.is_finite() && self.mass > EPSILON {
            self.mass
        } else {
            1.0
        };
        let acceleration = clamped_force / safe_mass;
        self.velocity = clamp_magnitude(self.velocity + acceleration * dt, self.max_speed);
        self.position += self.velocity * dt;
    }
}

/// Configuration parameters for the [`wander`] steering behavior.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WanderParams {
    /// Distance ahead of the agent to place the wander circle center.
    pub circle_distance: f32,
    /// Radius of the wander circle.
    pub circle_radius: f32,
    /// Maximum angle change (in radians) per wander update when `random_signed` is `±1.0`.
    pub jitter: f32,
}

impl Default for WanderParams {
    fn default() -> Self {
        Self {
            circle_distance: 2.0,
            circle_radius: 1.0,
            jitter: 0.35,
        }
    }
}

/// Persistent angle state for the [`wander`] steering behavior.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct WanderState {
    /// Current target angle around the wander circle, in radians.
    pub angle: f32,
}

impl WanderState {
    /// Creates a new wander state initialized to `angle` radians.
    pub fn new(angle: f32) -> Self {
        Self { angle }
    }
}

/// Blending weights for flocking behaviors in [`flock`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FlockWeights {
    /// Weight applied to [`separation`].
    pub separation: f32,
    /// Weight applied to [`alignment`].
    pub alignment: f32,
    /// Weight applied to [`cohesion`].
    pub cohesion: f32,
}

impl Default for FlockWeights {
    fn default() -> Self {
        Self {
            separation: 1.5,
            alignment: 1.0,
            cohesion: 1.0,
        }
    }
}

/// Clamps `v` so its length does not exceed `max_len`.
///
/// Returns [`Vec3::ZERO`] when `v` is non-finite or `max_len` is non-positive/non-finite.
pub fn clamp_magnitude(v: Vec3, max_len: f32) -> Vec3 {
    if !v.is_finite() || !max_len.is_finite() || max_len <= 0.0 {
        return Vec3::ZERO;
    }
    let len_sq = v.length_squared();
    if len_sq > max_len * max_len {
        v * (max_len / len_sq.sqrt())
    } else {
        v
    }
}

/// Computes a steering force that accelerates `agent` toward `target` at maximum speed.
///
/// Returns [`Vec3::ZERO`] if the agent is already at `target` or if inputs are non-finite.
pub fn seek(agent: &SteeringAgent, target: Vec3) -> Vec3 {
    if !target.is_finite() || !agent.position.is_finite() || agent.max_speed <= 0.0 {
        return Vec3::ZERO;
    }
    let to_target = target - agent.position;
    let dist_sq = to_target.length_squared();
    if dist_sq <= EPSILON * EPSILON {
        return Vec3::ZERO;
    }
    let desired = to_target * (agent.max_speed / dist_sq.sqrt());
    clamp_magnitude(desired - agent.velocity, agent.max_force)
}

/// Computes a steering force that accelerates `agent` away from `threat` at maximum speed.
///
/// Returns [`Vec3::ZERO`] if the agent is at the exact position of `threat` or inputs are
/// non-finite.
pub fn flee(agent: &SteeringAgent, threat: Vec3) -> Vec3 {
    if !threat.is_finite() || !agent.position.is_finite() || agent.max_speed <= 0.0 {
        return Vec3::ZERO;
    }
    let away = agent.position - threat;
    let dist_sq = away.length_squared();
    if dist_sq <= EPSILON * EPSILON {
        return Vec3::ZERO;
    }
    let desired = away * (agent.max_speed / dist_sq.sqrt());
    clamp_magnitude(desired - agent.velocity, agent.max_force)
}

/// Computes a [`flee`] force only when `threat` is within `panic_distance` of `agent`.
pub fn flee_within(agent: &SteeringAgent, threat: Vec3, panic_distance: f32) -> Vec3 {
    if !panic_distance.is_finite() || panic_distance <= 0.0 {
        return Vec3::ZERO;
    }
    let dist_sq = (agent.position - threat).length_squared();
    if !dist_sq.is_finite() || dist_sq > panic_distance * panic_distance {
        return Vec3::ZERO;
    }
    flee(agent, threat)
}

/// Computes a steering force that moves `agent` toward `target` and decelerates smoothly
/// inside `slowing_radius` to come to a stop at the target.
///
/// When `slowing_radius <= 0.0`, this behaves like [`seek`].
pub fn arrive(agent: &SteeringAgent, target: Vec3, slowing_radius: f32) -> Vec3 {
    if !target.is_finite() || !agent.position.is_finite() || agent.max_speed <= 0.0 {
        return Vec3::ZERO;
    }
    let to_target = target - agent.position;
    let dist_sq = to_target.length_squared();
    if dist_sq <= EPSILON * EPSILON {
        return clamp_magnitude(-agent.velocity, agent.max_force);
    }
    let dist = dist_sq.sqrt();
    let speed = if slowing_radius.is_finite() && slowing_radius > 0.0 && dist < slowing_radius {
        agent.max_speed * (dist / slowing_radius)
    } else {
        agent.max_speed
    };
    let desired = to_target * (speed / dist);
    clamp_magnitude(desired - agent.velocity, agent.max_force)
}

/// Estimates how far ahead in time to predict a moving target's position.
fn prediction_time(agent: &SteeringAgent, other_position: Vec3, max_prediction: f32) -> f32 {
    if !max_prediction.is_finite() || max_prediction <= 0.0 {
        return 0.0;
    }
    let dist = (other_position - agent.position).length();
    if !dist.is_finite() || dist <= EPSILON {
        return 0.0;
    }
    let speed = agent.velocity.length();
    if speed.is_finite() && speed > EPSILON {
        (dist / speed).min(max_prediction)
    } else {
        max_prediction
    }
}

/// Computes a steering force that intercepts a moving target by seeking its predicted
/// future position, capped at `max_prediction` seconds ahead.
pub fn pursue(
    agent: &SteeringAgent,
    target_position: Vec3,
    target_velocity: Vec3,
    max_prediction: f32,
) -> Vec3 {
    if !target_position.is_finite() || !target_velocity.is_finite() {
        return Vec3::ZERO;
    }
    let t = prediction_time(agent, target_position, max_prediction);
    let predicted = target_position + target_velocity * t;
    seek(agent, predicted)
}

/// Computes a steering force that flees a moving threat's predicted future position,
/// capped at `max_prediction` seconds ahead.
pub fn evade(
    agent: &SteeringAgent,
    threat_position: Vec3,
    threat_velocity: Vec3,
    max_prediction: f32,
) -> Vec3 {
    if !threat_position.is_finite() || !threat_velocity.is_finite() {
        return Vec3::ZERO;
    }
    let t = prediction_time(agent, threat_position, max_prediction);
    let predicted = threat_position + threat_velocity * t;
    flee(agent, predicted)
}

/// Computes a smooth wandering steering force using a displaced circle projected ahead of
/// `agent`.
///
/// `random_signed` is clamped to `[-1.0, 1.0]` (non-finite values are treated as `0.0`)
/// and scaled by [`WanderParams::jitter`] to perturb `state.angle`. When moving
/// horizontally, the wander circle lies in the XZ plane.
pub fn wander(
    agent: &SteeringAgent,
    params: &WanderParams,
    state: &mut WanderState,
    random_signed: f32,
) -> Vec3 {
    let sample = if random_signed.is_finite() {
        random_signed.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let jitter = if params.jitter.is_finite() {
        params.jitter
    } else {
        0.0
    };
    let base_angle = if state.angle.is_finite() {
        state.angle
    } else {
        0.0
    };
    state.angle = (base_angle + sample * jitter).rem_euclid(TAU);

    let forward = agent.forward();
    let ref_up = if forward.y.abs() < 0.99 {
        Vec3::Y
    } else {
        Vec3::X
    };
    let right = ref_up.cross(forward).normalize_or_zero();

    let circle_distance = if params.circle_distance.is_finite() {
        params.circle_distance
    } else {
        0.0
    };
    let circle_radius = if params.circle_radius.is_finite() {
        params.circle_radius.max(0.0)
    } else {
        0.0
    };

    let circle_center = agent.position + forward * circle_distance;
    let offset = (forward * state.angle.cos() + right * state.angle.sin()) * circle_radius;
    seek(agent, circle_center + offset)
}

/// Computes a repulsion steering force keeping `agent` away from neighbors within `radius`.
///
/// Neighbors at the exact same position as `agent` (distance `<= 1e-6`, such as `agent`
/// itself inside a shared flock slice) are skipped. Closer neighbors exert a stronger
/// inverse-distance push.
pub fn separation(agent: &SteeringAgent, neighbors: &[SteeringAgent], radius: f32) -> Vec3 {
    if !radius.is_finite() || radius <= 0.0 || agent.max_speed <= 0.0 {
        return Vec3::ZERO;
    }
    let radius_sq = radius * radius;
    let min_dist_sq = EPSILON * EPSILON;
    let mut sum = Vec3::ZERO;
    let mut count = 0usize;

    for other in neighbors {
        let diff = agent.position - other.position;
        if !diff.is_finite() {
            continue;
        }
        let dist_sq = diff.length_squared();
        if dist_sq > min_dist_sq && dist_sq <= radius_sq {
            // Equivalent to diff.normalize() / dist.
            sum += diff / dist_sq;
            count += 1;
        }
    }

    if count == 0 {
        return Vec3::ZERO;
    }

    let avg = sum / count as f32;
    let avg_len_sq = avg.length_squared();
    if avg_len_sq <= min_dist_sq {
        return Vec3::ZERO;
    }

    let desired = avg * (agent.max_speed / avg_len_sq.sqrt());
    clamp_magnitude(desired - agent.velocity, agent.max_force)
}

/// Computes a steering force matching `agent`'s velocity to the average heading of
/// neighbors within `radius`.
///
/// Neighbors at the exact same position as `agent` (distance `<= 1e-6`) are skipped.
pub fn alignment(agent: &SteeringAgent, neighbors: &[SteeringAgent], radius: f32) -> Vec3 {
    if !radius.is_finite() || radius <= 0.0 || agent.max_speed <= 0.0 {
        return Vec3::ZERO;
    }
    let radius_sq = radius * radius;
    let min_dist_sq = EPSILON * EPSILON;
    let mut sum = Vec3::ZERO;
    let mut count = 0usize;

    for other in neighbors {
        if !other.velocity.is_finite() {
            continue;
        }
        let dist_sq = (other.position - agent.position).length_squared();
        if dist_sq > min_dist_sq && dist_sq <= radius_sq {
            sum += other.velocity;
            count += 1;
        }
    }

    if count == 0 {
        return Vec3::ZERO;
    }

    let avg = sum / count as f32;
    let avg_len_sq = avg.length_squared();
    if avg_len_sq <= min_dist_sq {
        return Vec3::ZERO;
    }

    let desired = avg * (agent.max_speed / avg_len_sq.sqrt());
    clamp_magnitude(desired - agent.velocity, agent.max_force)
}

/// Computes a steering force drawing `agent` toward the center of mass of neighbors within
/// `radius`.
///
/// Neighbors at the exact same position as `agent` (distance `<= 1e-6`) are skipped.
pub fn cohesion(agent: &SteeringAgent, neighbors: &[SteeringAgent], radius: f32) -> Vec3 {
    if !radius.is_finite() || radius <= 0.0 || agent.max_speed <= 0.0 {
        return Vec3::ZERO;
    }
    let radius_sq = radius * radius;
    let min_dist_sq = EPSILON * EPSILON;
    let mut sum = Vec3::ZERO;
    let mut count = 0usize;

    for other in neighbors {
        if !other.position.is_finite() {
            continue;
        }
        let dist_sq = (other.position - agent.position).length_squared();
        if dist_sq > min_dist_sq && dist_sq <= radius_sq {
            sum += other.position;
            count += 1;
        }
    }

    if count == 0 {
        return Vec3::ZERO;
    }

    let center_of_mass = sum / count as f32;
    seek(agent, center_of_mass)
}

/// Computes a combined boids flocking force from [`separation`], [`alignment`], and
/// [`cohesion`], clamped to [`SteeringAgent::max_force`].
pub fn flock(
    agent: &SteeringAgent,
    neighbors: &[SteeringAgent],
    weights: &FlockWeights,
    separation_radius: f32,
    neighbor_radius: f32,
) -> Vec3 {
    let sep = separation(agent, neighbors, separation_radius) * weights.separation;
    let ali = alignment(agent, neighbors, neighbor_radius) * weights.alignment;
    let coh = cohesion(agent, neighbors, neighbor_radius) * weights.cohesion;
    clamp_magnitude(sep + ali + coh, agent.max_force)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent_at(pos: Vec3, vel: Vec3) -> SteeringAgent {
        SteeringAgent::new(pos, vel, 10.0, 20.0, 1.0)
    }

    fn assert_vec3_near(actual: Vec3, expected: Vec3, tol: f32) {
        let diff = (actual - expected).length();
        assert!(
            diff <= tol,
            "expected {expected:?}, got {actual:?} (diff {diff} > tol {tol})"
        );
    }

    #[test]
    fn clamp_magnitude_handles_normal_and_edge_cases() {
        let v = Vec3::new(3.0, 4.0, 0.0);
        assert_vec3_near(clamp_magnitude(v, 10.0), v, 1e-5);
        assert_vec3_near(clamp_magnitude(v, 2.5), Vec3::new(1.5, 2.0, 0.0), 1e-5);
        assert_eq!(clamp_magnitude(v, 0.0), Vec3::ZERO);
        assert_eq!(clamp_magnitude(v, -5.0), Vec3::ZERO);
        assert_eq!(clamp_magnitude(Vec3::NAN, 5.0), Vec3::ZERO);
        assert_eq!(clamp_magnitude(v, f32::INFINITY), Vec3::ZERO);
    }

    #[test]
    fn integrate_respects_mass_limits_and_bad_dt() {
        let mut agent = SteeringAgent::new(Vec3::ZERO, Vec3::ZERO, 5.0, 4.0, 2.0);
        // Force 100 clamped to 4, / mass 2 => accel 2, * dt 1 => vel 2, pos 2.
        agent.integrate(Vec3::new(100.0, 0.0, 0.0), 1.0);
        assert_vec3_near(agent.velocity, Vec3::new(2.0, 0.0, 0.0), 1e-5);
        assert_vec3_near(agent.position, Vec3::new(2.0, 0.0, 0.0), 1e-5);

        // Velocity clamps to max_speed = 5.
        agent.integrate(Vec3::new(100.0, 0.0, 0.0), 10.0);
        assert_vec3_near(agent.velocity, Vec3::new(5.0, 0.0, 0.0), 1e-5);

        // Invalid dt values are no-ops.
        let prev = agent;
        agent.integrate(Vec3::new(0.0, 10.0, 0.0), 0.0);
        agent.integrate(Vec3::new(0.0, 10.0, 0.0), -1.0);
        agent.integrate(Vec3::new(0.0, 10.0, 0.0), f32::NAN);
        assert_eq!(agent, prev);
    }

    #[test]
    fn integrate_treats_invalid_mass_as_one() {
        let mut agent = SteeringAgent::new(Vec3::ZERO, Vec3::ZERO, 10.0, 10.0, 0.0);
        agent.integrate(Vec3::new(3.0, 0.0, 0.0), 1.0);
        assert_vec3_near(agent.velocity, Vec3::new(3.0, 0.0, 0.0), 1e-5);
    }

    #[test]
    fn seek_steers_toward_target_and_handles_overlap() {
        let agent = agent_at(Vec3::ZERO, Vec3::ZERO);
        let force = seek(&agent, Vec3::new(10.0, 0.0, 0.0));
        assert_vec3_near(force, Vec3::new(10.0, 0.0, 0.0), 1e-5);

        // Already at target => zero force, no NaN.
        assert_eq!(seek(&agent, Vec3::ZERO), Vec3::ZERO);
        assert_eq!(seek(&agent, Vec3::new(f32::NAN, 0.0, 0.0)), Vec3::ZERO);
    }

    #[test]
    fn flee_and_flee_within_behave_correctly() {
        let agent = agent_at(Vec3::ZERO, Vec3::ZERO);
        let force = flee(&agent, Vec3::new(5.0, 0.0, 0.0));
        assert_vec3_near(force, Vec3::new(-10.0, 0.0, 0.0), 1e-5);
        assert_eq!(flee(&agent, Vec3::ZERO), Vec3::ZERO);

        assert_eq!(
            flee_within(&agent, Vec3::new(5.0, 0.0, 0.0), 4.0),
            Vec3::ZERO
        );
        assert_vec3_near(
            flee_within(&agent, Vec3::new(5.0, 0.0, 0.0), 5.0),
            Vec3::new(-10.0, 0.0, 0.0),
            1e-5,
        );
        assert_eq!(
            flee_within(&agent, Vec3::new(1.0, 0.0, 0.0), -1.0),
            Vec3::ZERO
        );
    }

    #[test]
    fn arrive_slows_inside_radius_and_brakes_at_target() {
        let agent = agent_at(Vec3::ZERO, Vec3::ZERO);
        // Outside slowing radius: full speed.
        assert_vec3_near(
            arrive(&agent, Vec3::new(20.0, 0.0, 0.0), 10.0),
            Vec3::new(10.0, 0.0, 0.0),
            1e-5,
        );
        // Halfway inside slowing radius: half speed.
        assert_vec3_near(
            arrive(&agent, Vec3::new(5.0, 0.0, 0.0), 10.0),
            Vec3::new(5.0, 0.0, 0.0),
            1e-5,
        );
        // Non-positive slowing radius behaves like seek.
        assert_vec3_near(
            arrive(&agent, Vec3::new(5.0, 0.0, 0.0), 0.0),
            seek(&agent, Vec3::new(5.0, 0.0, 0.0)),
            1e-5,
        );
        // At target with velocity: brakes opposite to velocity.
        let moving = agent_at(Vec3::ZERO, Vec3::new(4.0, 0.0, 0.0));
        assert_vec3_near(
            arrive(&moving, Vec3::ZERO, 5.0),
            Vec3::new(-4.0, 0.0, 0.0),
            1e-5,
        );
    }

    #[test]
    fn pursue_and_evade_predict_moving_targets() {
        let pursuer = agent_at(Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0));
        let target_pos = Vec3::new(10.0, 0.0, 0.0);
        let target_vel = Vec3::new(0.0, 0.0, 10.0);

        // dist = 10, speed = 10 => t = 1s => predicted = (10, 0, 10).
        let force = pursue(&pursuer, target_pos, target_vel, 5.0);
        let expected = seek(&pursuer, Vec3::new(10.0, 0.0, 10.0));
        assert_vec3_near(force, expected, 1e-4);
        assert!(force.z > 0.0);

        let evade_force = evade(&pursuer, target_pos, target_vel, 5.0);
        let expected_evade = flee(&pursuer, Vec3::new(10.0, 0.0, 10.0));
        assert_vec3_near(evade_force, expected_evade, 1e-4);
        assert!(evade_force.z < 0.0);

        // Clamped to max_prediction.
        let clamped_pursue = pursue(&pursuer, Vec3::new(100.0, 0.0, 0.0), target_vel, 0.5);
        assert_vec3_near(
            clamped_pursue,
            seek(&pursuer, Vec3::new(100.0, 0.0, 5.0)),
            1e-4,
        );
    }

    #[test]
    fn wander_is_deterministic_planar_and_handles_vertical_velocity() {
        let params = WanderParams {
            circle_distance: 2.0,
            circle_radius: 1.0,
            jitter: 0.5,
        };
        let agent = agent_at(Vec3::ZERO, Vec3::new(5.0, 0.0, 0.0));
        let mut s1 = WanderState::new(0.0);
        let mut s2 = WanderState::new(0.0);

        let f1 = wander(&agent, &params, &mut s1, 0.8);
        let f2 = wander(&agent, &params, &mut s2, 0.8);
        assert_vec3_near(f1, f2, 1e-6);
        assert_eq!(s1, s2);
        assert!(
            f1.y.abs() < 1e-5,
            "horizontal wander should stay in XZ plane"
        );
        assert!(f1.length() <= agent.max_force + 1e-5);

        // Vertical forward vector must not produce NaN.
        let vertical_agent = agent_at(Vec3::ZERO, Vec3::new(0.0, 5.0, 0.0));
        let mut s3 = WanderState::new(1.0);
        let fv = wander(&vertical_agent, &params, &mut s3, -2.0);
        assert!(fv.is_finite());
        assert!((s3.angle - 0.5).abs() < 1e-5);
    }

    #[test]
    fn separation_pushes_away_with_inverse_distance_and_skips_self() {
        let self_agent = agent_at(Vec3::ZERO, Vec3::ZERO);
        let close = agent_at(Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO);
        let far = agent_at(Vec3::new(-4.0, 0.0, 0.0), Vec3::ZERO);
        let out_of_range = agent_at(Vec3::new(0.0, 20.0, 0.0), Vec3::ZERO);

        let force = separation(&self_agent, &[self_agent, close, far, out_of_range], 5.0);
        // `close` pushes much harder in -X than `far` pushes in +X.
        assert!(force.x < 0.0);
        assert_vec3_near(force, Vec3::new(-10.0, 0.0, 0.0), 1e-5);

        // No neighbors in range => zero force.
        assert_eq!(
            separation(&self_agent, &[self_agent, out_of_range], 5.0),
            Vec3::ZERO
        );
        assert_eq!(separation(&self_agent, &[close], 0.0), Vec3::ZERO);
    }

    #[test]
    fn alignment_matches_neighbor_velocity_and_ignores_self() {
        let self_agent = agent_at(Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0));
        let n1 = agent_at(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 5.0));
        let n2 = agent_at(Vec3::new(0.0, 0.0, 2.0), Vec3::new(0.0, 0.0, 7.0));
        let far = agent_at(Vec3::new(50.0, 0.0, 0.0), Vec3::new(0.0, 10.0, 0.0));

        let force = alignment(&self_agent, &[self_agent, n1, n2, far], 5.0);
        // Desired velocity = (0, 0, 10); steering = (0, 0, 10) - (10, 0, 0) = (-10, 0, 10).
        assert_vec3_near(force, Vec3::new(-10.0, 0.0, 10.0), 1e-5);
        assert_eq!(alignment(&self_agent, &[self_agent, far], 5.0), Vec3::ZERO);
    }

    #[test]
    fn cohesion_steers_toward_neighbor_center_of_mass() {
        let self_agent = agent_at(Vec3::ZERO, Vec3::ZERO);
        let n1 = agent_at(Vec3::new(2.0, 0.0, 0.0), Vec3::ZERO);
        let n2 = agent_at(Vec3::new(2.0, 0.0, 4.0), Vec3::ZERO);
        let far = agent_at(Vec3::new(-50.0, 0.0, 0.0), Vec3::ZERO);

        let force = cohesion(&self_agent, &[self_agent, n1, n2, far], 10.0);
        let expected = seek(&self_agent, Vec3::new(2.0, 0.0, 2.0));
        assert_vec3_near(force, expected, 1e-5);
        assert_eq!(cohesion(&self_agent, &[self_agent, far], 10.0), Vec3::ZERO);
    }

    #[test]
    fn flock_combines_and_clamps_to_max_force() {
        let self_agent = SteeringAgent::new(Vec3::ZERO, Vec3::ZERO, 10.0, 5.0, 1.0);
        let n1 = agent_at(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 10.0));
        let n2 = agent_at(Vec3::new(1.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 10.0));
        let weights = FlockWeights {
            separation: 2.0,
            alignment: 1.5,
            cohesion: 1.0,
        };

        let force = flock(&self_agent, &[self_agent, n1, n2], &weights, 2.0, 5.0);
        assert!(force.is_finite());
        assert!(force.length() <= self_agent.max_force + 1e-5);
    }

    #[test]
    fn types_round_trip_through_serde_json() {
        let agent = agent_at(Vec3::new(1.0, 2.0, 3.0), Vec3::new(4.0, 5.0, 6.0));
        let json = serde_json::to_string(&agent).unwrap();
        let decoded: SteeringAgent = serde_json::from_str(&json).unwrap();
        assert_eq!(agent, decoded);

        let params = WanderParams::default();
        let p_json = serde_json::to_string(&params).unwrap();
        assert_eq!(
            params,
            serde_json::from_str::<WanderParams>(&p_json).unwrap()
        );

        let state = WanderState::new(1.25);
        let s_json = serde_json::to_string(&state).unwrap();
        assert_eq!(state, serde_json::from_str::<WanderState>(&s_json).unwrap());

        let weights = FlockWeights::default();
        let w_json = serde_json::to_string(&weights).unwrap();
        assert_eq!(
            weights,
            serde_json::from_str::<FlockWeights>(&w_json).unwrap()
        );
    }
}
