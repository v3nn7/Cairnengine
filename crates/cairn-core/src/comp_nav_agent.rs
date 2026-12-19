//! Navigation agent ECS component for path-following, steering, and avoidance.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Default maximum linear travel speed in world units per second.
pub const DEFAULT_MAX_SPEED: f32 = 5.0;
/// Default maximum acceleration and deceleration rate in units per second squared.
pub const DEFAULT_ACCELERATION: f32 = 12.0;
/// Default distance from the final destination at which the agent stops.
pub const DEFAULT_STOPPING_DISTANCE: f32 = 0.5;
/// Default arrival radius for intermediate path waypoints.
pub const DEFAULT_WAYPOINT_RADIUS: f32 = 0.35;
/// Default crowd avoidance priority (`0` = highest priority, `100` = lowest).
pub const DEFAULT_AVOIDANCE_PRIORITY: u8 = 50;
/// Default agent collision/avoidance radius in world units.
pub const DEFAULT_AGENT_RADIUS: f32 = 0.5;
/// Default agent height in world units.
pub const DEFAULT_AGENT_HEIGHT: f32 = 1.8;

/// Component driving path-following movement, steering, and crowd avoidance priority.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NavAgentComponent {
    /// Maximum linear travel speed in world units per second.
    pub max_speed: f32,
    /// Maximum acceleration (and deceleration) magnitude in units per second squared.
    pub acceleration: f32,
    /// Distance from the final waypoint at which the agent is considered arrived.
    pub stopping_distance: f32,
    /// Distance at which intermediate waypoints are popped from the queue.
    pub waypoint_radius: f32,
    /// Crowd avoidance priority. Lower values represent higher priority
    /// (`0` resists yielding the most; higher values yield more readily).
    pub avoidance_priority: u8,
    /// Agent horizontal avoidance radius in world units.
    pub radius: f32,
    /// Agent vertical height in world units.
    pub height: f32,
    /// Whether to smoothly decelerate when approaching the final destination.
    pub auto_braking: bool,
    /// Whether steering updates are active for this agent.
    pub enabled: bool,
    /// Current world-space velocity vector.
    pub velocity: Vec3,
    /// Most recently computed target velocity before acceleration clamping.
    pub desired_velocity: Vec3,
    /// FIFO queue of remaining world-space path waypoints.
    pub path: VecDeque<Vec3>,
}

impl Default for NavAgentComponent {
    fn default() -> Self {
        Self {
            max_speed: DEFAULT_MAX_SPEED,
            acceleration: DEFAULT_ACCELERATION,
            stopping_distance: DEFAULT_STOPPING_DISTANCE,
            waypoint_radius: DEFAULT_WAYPOINT_RADIUS,
            avoidance_priority: DEFAULT_AVOIDANCE_PRIORITY,
            radius: DEFAULT_AGENT_RADIUS,
            height: DEFAULT_AGENT_HEIGHT,
            auto_braking: true,
            enabled: true,
            velocity: Vec3::ZERO,
            desired_velocity: Vec3::ZERO,
            path: VecDeque::new(),
        }
    }
}

impl NavAgentComponent {
    /// Creates a new navigation agent with the given speed, acceleration, and stopping distance.
    pub fn new(max_speed: f32, acceleration: f32, stopping_distance: f32) -> Self {
        Self {
            max_speed: max_speed.max(0.0),
            acceleration: acceleration.max(0.0),
            stopping_distance: stopping_distance.max(0.0),
            ..Self::default()
        }
    }

    /// Builder helper to set the agent's crowd avoidance priority.
    pub fn with_avoidance_priority(mut self, priority: u8) -> Self {
        self.avoidance_priority = priority;
        self
    }

    /// Builder helper to set the agent's horizontal radius and vertical height.
    pub fn with_dimensions(mut self, radius: f32, height: f32) -> Self {
        self.radius = radius.max(0.0);
        self.height = height.max(0.0);
        self
    }

    /// Replaces the queued path with the provided iterator of world-space waypoints.
    pub fn set_path<I>(&mut self, waypoints: I)
    where
        I: IntoIterator<Item = Vec3>,
    {
        self.path.clear();
        self.path.extend(waypoints);
    }

    /// Appends a waypoint to the back of the path queue.
    pub fn push_waypoint(&mut self, waypoint: Vec3) {
        self.path.push_back(waypoint);
    }

    /// Returns the next waypoint the agent is steering toward, if any.
    pub fn current_waypoint(&self) -> Option<Vec3> {
        self.path.front().copied()
    }

    /// Returns the final destination waypoint in the path queue, if any.
    pub fn destination(&self) -> Option<Vec3> {
        self.path.back().copied()
    }

    /// Removes and returns the next waypoint from the front of the queue.
    pub fn pop_waypoint(&mut self) -> Option<Vec3> {
        self.path.pop_front()
    }

    /// Clears all queued waypoints and zeroes `desired_velocity`.
    pub fn clear_path(&mut self) {
        self.path.clear();
        self.desired_velocity = Vec3::ZERO;
    }

    /// Immediately halts the agent by clearing its path and zeroing both velocity vectors.
    pub fn stop(&mut self) {
        self.path.clear();
        self.velocity = Vec3::ZERO;
        self.desired_velocity = Vec3::ZERO;
    }

    /// Returns `true` if the agent has at least one queued waypoint.
    pub fn has_path(&self) -> bool {
        !self.path.is_empty()
    }

    /// Returns the number of remaining waypoints in the queue.
    pub fn waypoint_count(&self) -> usize {
        self.path.len()
    }

    /// Returns the agent's current linear speed magnitude.
    pub fn speed(&self) -> f32 {
        self.velocity.length()
    }

    /// Computes the total remaining polyline distance from `current_position` through the queue.
    ///
    /// Returns `0.0` when no waypoints are queued.
    pub fn remaining_distance(&self, current_position: Vec3) -> f32 {
        let mut total = 0.0;
        let mut prev = current_position;
        for &wp in &self.path {
            total += prev.distance(wp);
            prev = wp;
        }
        total
    }

    /// Returns `true` when the path queue is empty or the final waypoint is within
    /// `stopping_distance` of `current_position`.
    pub fn is_arrived(&self, current_position: Vec3) -> bool {
        match self.path.len() {
            0 => true,
            1 => {
                let target = self.path[0];
                current_position.distance(target) <= self.stopping_distance.max(0.0)
            }
            _ => false,
        }
    }

    /// Returns `true` if `self` has strictly higher avoidance priority than `other`.
    ///
    /// Lower numeric values represent higher priority.
    pub fn has_higher_priority_than(&self, other: &Self) -> bool {
        self.avoidance_priority < other.avoidance_priority
    }

    /// Computes how strongly `self` should yield to `other` in the range `[0.0, 1.0]`.
    ///
    /// - Equal priorities return `0.5`.
    /// - Higher priority (`self < other`) yields less (`< 0.5`).
    /// - Lower priority (`self > other`) yields more (`> 0.5`).
    pub fn compute_avoidance_yield_factor(&self, other: &Self) -> f32 {
        if self.avoidance_priority == other.avoidance_priority {
            return 0.5;
        }
        let self_p = f32::from(self.avoidance_priority);
        let other_p = f32::from(other.avoidance_priority);
        let diff = (self_p - other_p) / 255.0;
        (0.5 + diff * 0.5).clamp(0.0, 1.0)
    }

    /// Applies a priority-weighted separation steering adjustment when overlapping `neighbor`.
    ///
    /// Does nothing if disabled, `dt <= 0.0`, non-finite `dt`, or the agents do not overlap.
    pub fn apply_avoidance_impulse(
        &mut self,
        self_pos: Vec3,
        neighbor_pos: Vec3,
        neighbor: &Self,
        dt: f32,
    ) {
        if !self.enabled || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let min_dist = self.radius.max(0.0) + neighbor.radius.max(0.0);
        if min_dist <= 0.0 {
            return;
        }

        let offset = self_pos - neighbor_pos;
        let dist = offset.length();
        if dist >= min_dist {
            return;
        }

        let dir = if dist > 1.0e-5 {
            offset / dist
        } else {
            Vec3::X
        };
        let penetration = (min_dist - dist) / min_dist;
        let yield_factor = self.compute_avoidance_yield_factor(neighbor);
        let push = dir * (self.acceleration.max(0.0) * penetration * yield_factor * dt);

        self.velocity += push;
        let max_speed = self.max_speed.max(0.0);
        if self.velocity.length() > max_speed {
            self.velocity = self.velocity.normalize_or_zero() * max_speed;
        }
    }

    /// Advances the agent's steering by `dt` seconds from `current_position` and returns
    /// the recommended position delta (`self.velocity * dt`).
    ///
    /// - Intermediate waypoints are popped once within `waypoint_radius`.
    /// - The final waypoint is popped once within `stopping_distance`.
    /// - Velocity changes are limited by `acceleration * dt` and speed is clamped to `max_speed`.
    /// - When `auto_braking` is enabled, speed ramps down kinematically as the agent approaches
    ///   the final waypoint's stopping distance.
    pub fn steering_step(&mut self, current_position: Vec3, dt: f32) -> Vec3 {
        if !self.enabled || !dt.is_finite() || dt <= 0.0 {
            return Vec3::ZERO;
        }

        let max_speed = self.max_speed.max(0.0);
        let accel = self.acceleration.max(0.0);
        let wp_radius = self.waypoint_radius.max(0.0);
        let stop_dist = self.stopping_distance.max(0.0);

        // Consume reached intermediate waypoints.
        while self.path.len() > 1 {
            let front = self.path[0];
            if current_position.distance(front) <= wp_radius {
                self.path.pop_front();
            } else {
                break;
            }
        }

        let target = match self.path.front().copied() {
            Some(wp) => wp,
            None => {
                self.desired_velocity = Vec3::ZERO;
                self.velocity = move_toward_vec3(self.velocity, Vec3::ZERO, accel * dt);
                return self.velocity * dt;
            }
        };

        let to_target = target - current_position;
        let distance = to_target.length();
        let is_final = self.path.len() == 1;

        if is_final && distance <= stop_dist {
            self.path.pop_front();
            self.desired_velocity = Vec3::ZERO;
            if self.auto_braking {
                self.velocity = move_toward_vec3(self.velocity, Vec3::ZERO, accel * dt);
            } else {
                self.velocity = Vec3::ZERO;
            }
            return self.velocity * dt;
        }

        let direction = if distance > 1.0e-5 {
            to_target / distance
        } else {
            Vec3::ZERO
        };

        let target_speed = if is_final && self.auto_braking && accel > 0.0 {
            let brake_dist = (distance - stop_dist).max(0.0);
            (2.0 * accel * brake_dist).sqrt().min(max_speed)
        } else {
            max_speed
        };

        self.desired_velocity = direction * target_speed;
        self.velocity = move_toward_vec3(self.velocity, self.desired_velocity, accel * dt);

        if self.velocity.length() > max_speed {
            self.velocity = self.velocity.normalize_or_zero() * max_speed;
        }

        self.velocity * dt
    }
}

fn move_toward_vec3(current: Vec3, target: Vec3, max_delta: f32) -> Vec3 {
    let delta = target - current;
    let dist = delta.length();
    if dist <= max_delta || dist <= 1.0e-6 {
        target
    } else {
        current + (delta / dist) * max_delta
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1.0e-4;

    #[test]
    fn default_values_are_sensible() {
        let agent = NavAgentComponent::default();
        assert!((agent.max_speed - DEFAULT_MAX_SPEED).abs() < EPS);
        assert!((agent.acceleration - DEFAULT_ACCELERATION).abs() < EPS);
        assert!((agent.stopping_distance - DEFAULT_STOPPING_DISTANCE).abs() < EPS);
        assert!((agent.waypoint_radius - DEFAULT_WAYPOINT_RADIUS).abs() < EPS);
        assert_eq!(agent.avoidance_priority, DEFAULT_AVOIDANCE_PRIORITY);
        assert!((agent.radius - DEFAULT_AGENT_RADIUS).abs() < EPS);
        assert!((agent.height - DEFAULT_AGENT_HEIGHT).abs() < EPS);
        assert!(agent.auto_braking);
        assert!(agent.enabled);
        assert_eq!(agent.velocity, Vec3::ZERO);
        assert_eq!(agent.desired_velocity, Vec3::ZERO);
        assert!(!agent.has_path());
        assert_eq!(agent.waypoint_count(), 0);
    }

    #[test]
    fn new_clamps_negative_parameters() {
        let agent = NavAgentComponent::new(-4.0, -9.0, -1.0)
            .with_dimensions(-0.5, -2.0)
            .with_avoidance_priority(10);
        assert_eq!(agent.max_speed, 0.0);
        assert_eq!(agent.acceleration, 0.0);
        assert_eq!(agent.stopping_distance, 0.0);
        assert_eq!(agent.radius, 0.0);
        assert_eq!(agent.height, 0.0);
        assert_eq!(agent.avoidance_priority, 10);
    }

    #[test]
    fn waypoint_queue_operations() {
        let mut agent = NavAgentComponent::default();
        assert_eq!(agent.current_waypoint(), None);
        assert_eq!(agent.destination(), None);
        assert_eq!(agent.pop_waypoint(), None);

        agent.set_path([Vec3::new(1.0, 0.0, 0.0), Vec3::new(4.0, 0.0, 0.0)]);
        agent.push_waypoint(Vec3::new(4.0, 0.0, 3.0));

        assert!(agent.has_path());
        assert_eq!(agent.waypoint_count(), 3);
        assert_eq!(agent.current_waypoint(), Some(Vec3::new(1.0, 0.0, 0.0)));
        assert_eq!(agent.destination(), Some(Vec3::new(4.0, 0.0, 3.0)));
        assert!((agent.remaining_distance(Vec3::ZERO) - 7.0).abs() < EPS);

        assert_eq!(agent.pop_waypoint(), Some(Vec3::new(1.0, 0.0, 0.0)));
        assert_eq!(agent.waypoint_count(), 2);

        agent.clear_path();
        assert!(!agent.has_path());
        assert_eq!(agent.remaining_distance(Vec3::ZERO), 0.0);
        assert!(agent.is_arrived(Vec3::ZERO));
    }

    #[test]
    fn stop_clears_path_and_velocities() {
        let mut agent = NavAgentComponent::default();
        agent.set_path([Vec3::new(10.0, 0.0, 0.0)]);
        agent.velocity = Vec3::new(3.0, 0.0, 0.0);
        agent.desired_velocity = Vec3::new(5.0, 0.0, 0.0);

        agent.stop();
        assert!(!agent.has_path());
        assert_eq!(agent.velocity, Vec3::ZERO);
        assert_eq!(agent.desired_velocity, Vec3::ZERO);
        assert_eq!(agent.speed(), 0.0);
    }

    #[test]
    fn steering_step_ignores_disabled_or_invalid_dt() {
        let mut agent = NavAgentComponent::default();
        agent.set_path([Vec3::new(10.0, 0.0, 0.0)]);

        assert_eq!(agent.steering_step(Vec3::ZERO, 0.0), Vec3::ZERO);
        assert_eq!(agent.steering_step(Vec3::ZERO, -0.1), Vec3::ZERO);
        assert_eq!(agent.steering_step(Vec3::ZERO, f32::NAN), Vec3::ZERO);
        assert_eq!(agent.steering_step(Vec3::ZERO, f32::INFINITY), Vec3::ZERO);

        agent.enabled = false;
        assert_eq!(agent.steering_step(Vec3::ZERO, 0.1), Vec3::ZERO);
        assert_eq!(agent.velocity, Vec3::ZERO);
    }

    #[test]
    fn steering_step_accelerates_and_clamps_to_max_speed() {
        let mut agent = NavAgentComponent::new(4.0, 10.0, 0.2);
        agent.set_path([Vec3::new(100.0, 0.0, 0.0)]);

        let delta = agent.steering_step(Vec3::ZERO, 0.1);
        assert!((agent.velocity.x - 1.0).abs() < EPS);
        assert!((delta.x - 0.1).abs() < EPS);

        let mut pos = delta;
        for _ in 0..20 {
            pos += agent.steering_step(pos, 0.1);
        }
        assert!(agent.speed() <= 4.0 + EPS);
        assert!((agent.velocity.x - 4.0).abs() < EPS);
    }

    #[test]
    fn steering_step_follows_multiple_waypoints_and_stops_at_destination() {
        let mut agent = NavAgentComponent::new(6.0, 15.0, 0.25);
        agent.set_path([Vec3::new(5.0, 0.0, 0.0), Vec3::new(5.0, 0.0, 5.0)]);

        let mut pos = Vec3::ZERO;
        let dt = 1.0 / 60.0;
        for _ in 0..600 {
            pos += agent.steering_step(pos, dt);
            if agent.is_arrived(pos) && agent.speed() < 0.05 {
                break;
            }
        }

        assert!(agent.is_arrived(pos));
        assert!(!agent.has_path());
        assert!(pos.distance(Vec3::new(5.0, 0.0, 5.0)) <= 0.35);
    }

    #[test]
    fn steering_step_brakes_without_path() {
        let mut agent = NavAgentComponent::new(5.0, 10.0, 0.5);
        agent.velocity = Vec3::new(5.0, 0.0, 0.0);

        let delta = agent.steering_step(Vec3::ZERO, 0.2);
        assert!((agent.velocity.x - 3.0).abs() < EPS);
        assert!((delta.x - 0.6).abs() < EPS);
        assert_eq!(agent.desired_velocity, Vec3::ZERO);

        agent.steering_step(Vec3::ZERO, 1.0);
        assert_eq!(agent.velocity, Vec3::ZERO);
    }

    #[test]
    fn steering_step_auto_braking_disabled_stops_immediately_on_arrival() {
        let mut agent = NavAgentComponent::new(5.0, 10.0, 0.5);
        agent.auto_braking = false;
        agent.velocity = Vec3::new(5.0, 0.0, 0.0);
        agent.set_path([Vec3::new(0.2, 0.0, 0.0)]);

        let delta = agent.steering_step(Vec3::ZERO, 0.05);
        assert_eq!(delta, Vec3::ZERO);
        assert_eq!(agent.velocity, Vec3::ZERO);
        assert!(!agent.has_path());
    }

    #[test]
    fn avoidance_priority_and_yield_factor() {
        let high = NavAgentComponent::default().with_avoidance_priority(10);
        let low = NavAgentComponent::default().with_avoidance_priority(90);
        let equal = NavAgentComponent::default().with_avoidance_priority(10);

        assert!(high.has_higher_priority_than(&low));
        assert!(!low.has_higher_priority_than(&high));
        assert!(!high.has_higher_priority_than(&equal));

        assert!((high.compute_avoidance_yield_factor(&equal) - 0.5).abs() < EPS);
        assert!(high.compute_avoidance_yield_factor(&low) < 0.5);
        assert!(low.compute_avoidance_yield_factor(&high) > 0.5);
    }

    #[test]
    fn avoidance_impulse_pushes_overlapping_lower_priority_agent_more() {
        let mut high = NavAgentComponent::new(10.0, 20.0, 0.5).with_avoidance_priority(10);
        let mut low = NavAgentComponent::new(10.0, 20.0, 0.5).with_avoidance_priority(200);

        let pos_a = Vec3::new(0.0, 0.0, 0.0);
        let pos_b = Vec3::new(0.5, 0.0, 0.0);

        let high_snapshot = high.clone();
        let low_snapshot = low.clone();

        high.apply_avoidance_impulse(pos_a, pos_b, &low_snapshot, 0.1);
        low.apply_avoidance_impulse(pos_b, pos_a, &high_snapshot, 0.1);

        assert!(high.velocity.x < 0.0);
        assert!(low.velocity.x > 0.0);
        assert!(low.velocity.x.abs() > high.velocity.x.abs());
    }

    #[test]
    fn avoidance_impulse_handles_identical_positions_and_non_overlapping() {
        let mut agent = NavAgentComponent::new(5.0, 10.0, 0.5);
        let other = NavAgentComponent::new(5.0, 10.0, 0.5);

        // Non-overlapping: no change.
        agent.apply_avoidance_impulse(Vec3::ZERO, Vec3::new(5.0, 0.0, 0.0), &other, 0.1);
        assert_eq!(agent.velocity, Vec3::ZERO);

        // Identical position: pushes along fallback +X direction without NaN.
        agent.apply_avoidance_impulse(Vec3::ZERO, Vec3::ZERO, &other, 0.1);
        assert!(agent.velocity.is_finite());
        assert!(agent.velocity.x > 0.0);
    }

    #[test]
    fn serde_round_trip() {
        let mut agent = NavAgentComponent::new(7.5, 18.0, 0.4)
            .with_avoidance_priority(25)
            .with_dimensions(0.6, 2.0);
        agent.auto_braking = false;
        agent.velocity = Vec3::new(1.0, 0.0, -2.0);
        agent.set_path([Vec3::new(1.0, 2.0, 3.0), Vec3::new(4.0, 5.0, 6.0)]);

        let json = serde_json::to_string(&agent).expect("serialize NavAgentComponent");
        let restored: NavAgentComponent =
            serde_json::from_str(&json).expect("deserialize NavAgentComponent");

        assert!((restored.max_speed - 7.5).abs() < EPS);
        assert!((restored.acceleration - 18.0).abs() < EPS);
        assert!((restored.stopping_distance - 0.4).abs() < EPS);
        assert_eq!(restored.avoidance_priority, 25);
        assert!((restored.radius - 0.6).abs() < EPS);
        assert!((restored.height - 2.0).abs() < EPS);
        assert!(!restored.auto_braking);
        assert_eq!(restored.velocity, Vec3::new(1.0, 0.0, -2.0));
        assert_eq!(restored.waypoint_count(), 2);
        assert_eq!(restored.current_waypoint(), Some(Vec3::new(1.0, 2.0, 3.0)));
        assert_eq!(restored.destination(), Some(Vec3::new(4.0, 5.0, 6.0)));
    }
}
