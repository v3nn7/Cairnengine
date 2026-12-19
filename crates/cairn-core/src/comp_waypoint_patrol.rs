//! Waypoint patrol component supporting `Loop`, `PingPong`, and `Once` traversal.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Traversal strategy used when advancing past the current waypoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PatrolMode {
    /// Wrap from the last waypoint back to the first.
    #[default]
    Loop,
    /// Reverse direction at each end of the waypoint list.
    PingPong,
    /// Traverse from the first waypoint to the last and then stop.
    Once,
}

/// A single waypoint along a patrol route.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatrolWaypoint {
    /// World-space position of the waypoint.
    pub position: Vec3,
    /// Optional per-node wait duration in seconds, overriding [`WaypointPatrolComponent::wait_time`].
    #[serde(default)]
    pub wait_time: Option<f32>,
}

impl Default for PatrolWaypoint {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            wait_time: None,
        }
    }
}

impl PatrolWaypoint {
    /// Creates a waypoint using the component's default wait time.
    #[must_use]
    pub const fn new(position: Vec3) -> Self {
        Self {
            position,
            wait_time: None,
        }
    }

    /// Creates a waypoint with an explicit per-node wait duration in seconds.
    #[must_use]
    pub fn with_wait(position: Vec3, wait_time: f32) -> Self {
        Self {
            position,
            wait_time: Some(wait_time.max(0.0)),
        }
    }
}

/// Outcome returned by [`WaypointPatrolComponent::advance_step`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PatrolStep {
    /// Patrol is inactive or has no waypoints.
    Idle,
    /// Patrol completed in [`PatrolMode::Once`].
    Finished,
    /// Entity is waiting at `waypoint_index` with `remaining` seconds left.
    Waiting {
        waypoint_index: usize,
        remaining: f32,
    },
    /// Entity moved toward (or arrived at) `waypoint_index`.
    Moving {
        waypoint_index: usize,
        position: Vec3,
        arrived: bool,
    },
}

/// Component that moves an entity along an ordered sequence of waypoints.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WaypointPatrolComponent {
    /// Ordered list of patrol waypoints.
    pub waypoints: Vec<PatrolWaypoint>,
    /// Traversal mode (`Loop`, `PingPong`, or `Once`).
    pub mode: PatrolMode,
    /// Movement speed in world units per second.
    pub speed: f32,
    /// Default wait duration at each waypoint in seconds.
    pub wait_time: f32,
    /// Distance threshold within which a waypoint is considered reached.
    pub arrival_threshold: f32,
    /// Index of the active target waypoint.
    pub current_index: usize,
    /// Traversal direction (`1` forward, `-1` backward). Used by [`PatrolMode::PingPong`].
    pub direction: i8,
    /// Remaining wait time at the current waypoint in seconds.
    pub wait_timer: f32,
    /// Whether traversal has completed in [`PatrolMode::Once`].
    pub finished: bool,
    /// Whether the patrol updates when stepped.
    pub active: bool,
}

impl Default for WaypointPatrolComponent {
    fn default() -> Self {
        Self {
            waypoints: Vec::new(),
            mode: PatrolMode::Loop,
            speed: 2.0,
            wait_time: 0.0,
            arrival_threshold: 0.1,
            current_index: 0,
            direction: 1,
            wait_timer: 0.0,
            finished: false,
            active: true,
        }
    }
}

impl WaypointPatrolComponent {
    /// Creates a patrol component from a list of positions and a traversal mode.
    #[must_use]
    pub fn new(positions: Vec<Vec3>, mode: PatrolMode) -> Self {
        Self {
            waypoints: positions.into_iter().map(PatrolWaypoint::new).collect(),
            mode,
            ..Self::default()
        }
    }

    /// Creates a patrol component from pre-built [`PatrolWaypoint`] entries.
    #[must_use]
    pub fn with_waypoints(waypoints: Vec<PatrolWaypoint>, mode: PatrolMode) -> Self {
        Self {
            waypoints,
            mode,
            ..Self::default()
        }
    }

    /// Appends a waypoint using the component's default wait time.
    pub fn add_waypoint(&mut self, position: Vec3) {
        self.waypoints.push(PatrolWaypoint::new(position));
    }

    /// Appends a waypoint with a per-node wait time override in seconds.
    pub fn add_waypoint_with_wait(&mut self, position: Vec3, wait_time: f32) {
        self.waypoints
            .push(PatrolWaypoint::with_wait(position, wait_time));
    }

    /// Returns the number of waypoints in the patrol route.
    #[must_use]
    pub fn len(&self) -> usize {
        self.waypoints.len()
    }

    /// Returns `true` if there are no waypoints.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.waypoints.is_empty()
    }

    /// Returns `true` while waiting at a waypoint.
    #[must_use]
    pub fn is_waiting(&self) -> bool {
        self.wait_timer > 0.0
    }

    /// Returns `true` if a [`PatrolMode::Once`] patrol has finished.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// Returns the currently targeted waypoint, if any.
    #[must_use]
    pub fn current_waypoint(&self) -> Option<&PatrolWaypoint> {
        self.waypoints.get(self.current_index)
    }

    /// Returns the world-space position of the currently targeted waypoint, if any.
    #[must_use]
    pub fn current_target(&self) -> Option<Vec3> {
        self.current_waypoint().map(|wp| wp.position)
    }

    /// Returns the distance from `current_pos` to the active target waypoint, if any.
    #[must_use]
    pub fn distance_to_target(&self, current_pos: Vec3) -> Option<f32> {
        self.current_target()
            .map(|target| current_pos.distance(target))
    }

    /// Returns `true` if `current_pos` is within `arrival_threshold` of the active waypoint.
    #[must_use]
    pub fn has_arrived(&self, current_pos: Vec3) -> bool {
        self.distance_to_target(current_pos)
            .is_some_and(|dist| dist <= self.arrival_threshold.max(0.0))
    }

    /// Returns the effective non-negative wait duration for the waypoint at `index`.
    #[must_use]
    pub fn wait_time_for_index(&self, index: usize) -> f32 {
        let raw = self
            .waypoints
            .get(index)
            .and_then(|wp| wp.wait_time)
            .unwrap_or(self.wait_time);
        if raw.is_finite() && raw > 0.0 {
            raw
        } else {
            0.0
        }
    }

    /// Resets patrol progress back to the first waypoint.
    pub fn reset(&mut self) {
        self.current_index = 0;
        self.direction = 1;
        self.wait_timer = 0.0;
        self.finished = false;
    }

    /// Advances `current_index` according to [`Self::mode`].
    ///
    /// Returns `true` if a valid next waypoint is active, or `false` if the route is empty
    /// or [`PatrolMode::Once`] has reached its end.
    pub fn advance_index(&mut self) -> bool {
        let len = self.waypoints.len();
        if len == 0 {
            return false;
        }
        if self.current_index >= len {
            self.current_index = len - 1;
        }

        if len == 1 {
            return match self.mode {
                PatrolMode::Loop | PatrolMode::PingPong => true,
                PatrolMode::Once => {
                    self.finished = true;
                    false
                }
            };
        }

        match self.mode {
            PatrolMode::Loop => {
                self.direction = 1;
                self.current_index = (self.current_index + 1) % len;
                true
            }
            PatrolMode::PingPong => {
                if self.direction >= 0 {
                    if self.current_index + 1 < len {
                        self.current_index += 1;
                    } else {
                        self.direction = -1;
                        self.current_index = len - 2;
                    }
                } else if self.current_index > 0 {
                    self.current_index -= 1;
                } else {
                    self.direction = 1;
                    self.current_index = 1;
                }
                true
            }
            PatrolMode::Once => {
                if self.current_index + 1 < len {
                    self.current_index += 1;
                    true
                } else {
                    self.finished = true;
                    false
                }
            }
        }
    }

    /// Advances the patrol by `dt` seconds from `current_pos`.
    ///
    /// Handles waiting at reached nodes, moving toward the active target without
    /// overshooting, arrival threshold checks, and transitioning between nodes
    /// according to [`Self::mode`].
    pub fn advance_step(&mut self, current_pos: Vec3, dt: f32) -> PatrolStep {
        if !self.active || self.waypoints.is_empty() {
            return PatrolStep::Idle;
        }
        if self.finished {
            return PatrolStep::Finished;
        }

        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };

        if self.current_index >= self.waypoints.len() {
            self.current_index = self.waypoints.len() - 1;
        }

        if self.wait_timer > 0.0 {
            self.wait_timer -= dt;
            if self.wait_timer > 0.0 {
                return PatrolStep::Waiting {
                    waypoint_index: self.current_index,
                    remaining: self.wait_timer,
                };
            }
            self.wait_timer = 0.0;
            if !self.advance_index() {
                return PatrolStep::Finished;
            }
            return PatrolStep::Moving {
                waypoint_index: self.current_index,
                position: current_pos,
                arrived: false,
            };
        }

        let target_index = self.current_index;
        let target = self.waypoints[target_index].position;
        let to_target = target - current_pos;
        let dist = to_target.length();
        let threshold = self.arrival_threshold.max(0.0);

        if dist <= threshold {
            return self.handle_arrival(target_index, target);
        }

        let speed = if self.speed.is_finite() && self.speed > 0.0 {
            self.speed
        } else {
            0.0
        };
        let max_step = speed * dt;
        if max_step <= 0.0 {
            return PatrolStep::Moving {
                waypoint_index: target_index,
                position: current_pos,
                arrived: false,
            };
        }

        if max_step >= dist {
            return self.handle_arrival(target_index, target);
        }

        let next_pos = current_pos + (to_target / dist) * max_step;
        if next_pos.distance(target) <= threshold {
            return self.handle_arrival(target_index, target);
        }

        PatrolStep::Moving {
            waypoint_index: target_index,
            position: next_pos,
            arrived: false,
        }
    }

    fn handle_arrival(&mut self, arrived_index: usize, target_pos: Vec3) -> PatrolStep {
        let wait = self.wait_time_for_index(arrived_index);
        if wait > 0.0 {
            self.wait_timer = wait;
            return PatrolStep::Moving {
                waypoint_index: arrived_index,
                position: target_pos,
                arrived: true,
            };
        }

        if !self.advance_index() {
            return PatrolStep::Finished;
        }

        PatrolStep::Moving {
            waypoint_index: arrived_index,
            position: target_pos,
            arrived: true,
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
    fn default_component_is_idle() {
        let mut patrol = WaypointPatrolComponent::default();
        assert!(patrol.is_empty());
        assert_eq!(patrol.len(), 0);
        assert_eq!(patrol.mode, PatrolMode::Loop);
        assert!(patrol.active);
        assert!(!patrol.is_finished());
        assert!(!patrol.is_waiting());
        assert_eq!(patrol.current_target(), None);
        assert_eq!(patrol.advance_step(Vec3::ZERO, 1.0), PatrolStep::Idle);
    }

    #[test]
    fn inactive_patrol_is_idle() {
        let mut patrol = WaypointPatrolComponent::new(
            vec![Vec3::ZERO, Vec3::new(5.0, 0.0, 0.0)],
            PatrolMode::Loop,
        );
        patrol.active = false;
        assert_eq!(patrol.advance_step(Vec3::ZERO, 1.0), PatrolStep::Idle);
    }

    #[test]
    fn loop_mode_wraps_around() {
        let mut patrol = WaypointPatrolComponent::new(
            vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(4.0, 0.0, 0.0),
            ],
            PatrolMode::Loop,
        );
        assert!(patrol.advance_index());
        assert_eq!(patrol.current_index, 1);
        assert!(patrol.advance_index());
        assert_eq!(patrol.current_index, 2);
        assert!(patrol.advance_index());
        assert_eq!(patrol.current_index, 0);
        assert!(!patrol.is_finished());
    }

    #[test]
    fn ping_pong_mode_reverses_at_ends() {
        let mut patrol = WaypointPatrolComponent::new(
            vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
            ],
            PatrolMode::PingPong,
        );
        let expected = [1, 2, 1, 0, 1, 2];
        for idx in expected {
            assert!(patrol.advance_index());
            assert_eq!(patrol.current_index, idx);
        }
        assert!(!patrol.is_finished());
    }

    #[test]
    fn ping_pong_mode_with_two_waypoints() {
        let mut patrol = WaypointPatrolComponent::new(
            vec![Vec3::ZERO, Vec3::X],
            PatrolMode::PingPong,
        );
        let expected = [1, 0, 1, 0];
        for idx in expected {
            assert!(patrol.advance_index());
            assert_eq!(patrol.current_index, idx);
        }
    }

    #[test]
    fn once_mode_stops_at_last_waypoint() {
        let mut patrol = WaypointPatrolComponent::new(
            vec![Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0)],
            PatrolMode::Once,
        );
        assert!(patrol.advance_index());
        assert_eq!(patrol.current_index, 1);
        assert!(!patrol.is_finished());

        assert!(!patrol.advance_index());
        assert!(patrol.is_finished());
        assert_eq!(patrol.advance_step(Vec3::new(2.0, 0.0, 0.0), 0.5), PatrolStep::Finished);

        patrol.reset();
        assert_eq!(patrol.current_index, 0);
        assert_eq!(patrol.direction, 1);
        assert!(!patrol.is_finished());
    }

    #[test]
    fn single_waypoint_behavior_for_all_modes() {
        let mut loop_patrol = WaypointPatrolComponent::new(vec![Vec3::X], PatrolMode::Loop);
        assert!(loop_patrol.advance_index());
        assert_eq!(loop_patrol.current_index, 0);

        let mut pp_patrol = WaypointPatrolComponent::new(vec![Vec3::X], PatrolMode::PingPong);
        assert!(pp_patrol.advance_index());
        assert_eq!(pp_patrol.current_index, 0);

        let mut once_patrol = WaypointPatrolComponent::new(vec![Vec3::X], PatrolMode::Once);
        assert!(!once_patrol.advance_index());
        assert!(once_patrol.is_finished());
    }

    #[test]
    fn move_and_wait_with_default_and_override() {
        let mut patrol = WaypointPatrolComponent::with_waypoints(
            vec![
                PatrolWaypoint::new(Vec3::new(10.0, 0.0, 0.0)),
                PatrolWaypoint::with_wait(Vec3::new(12.0, 0.0, 0.0), 2.5),
            ],
            PatrolMode::Once,
        );
        patrol.speed = 4.0;
        patrol.wait_time = 1.0;
        patrol.arrival_threshold = 0.25;

        // First step moves 4.0 units toward x=10.0.
        let step1 = patrol.advance_step(Vec3::ZERO, 1.0);
        match step1 {
            PatrolStep::Moving {
                waypoint_index,
                position,
                arrived,
            } => {
                assert_eq!(waypoint_index, 0);
                assert!(!arrived);
                assert!(approx_eq(position.x, 4.0));
            }
            other => panic!("expected Moving, got {other:?}"),
        }

        // Next step arrives within threshold (dist remaining 0.15 <= 0.25).
        let step2 = patrol.advance_step(Vec3::new(5.85, 0.0, 0.0), 1.0);
        assert_eq!(
            step2,
            PatrolStep::Moving {
                waypoint_index: 0,
                position: Vec3::new(10.0, 0.0, 0.0),
                arrived: true,
            }
        );
        assert!(patrol.is_waiting());

        // Wait partially elapses.
        let step3 = patrol.advance_step(Vec3::new(10.0, 0.0, 0.0), 0.4);
        match step3 {
            PatrolStep::Waiting {
                waypoint_index,
                remaining,
            } => {
                assert_eq!(waypoint_index, 0);
                assert!(approx_eq(remaining, 0.6));
            }
            other => panic!("expected Waiting, got {other:?}"),
        }

        // Wait completes and advances target to waypoint 1.
        let step4 = patrol.advance_step(Vec3::new(10.0, 0.0, 0.0), 0.6);
        assert_eq!(
            step4,
            PatrolStep::Moving {
                waypoint_index: 1,
                position: Vec3::new(10.0, 0.0, 0.0),
                arrived: false,
            }
        );
        assert!(!patrol.is_waiting());
        assert_eq!(patrol.current_index, 1);

        // Reach waypoint 1; per-node wait override of 2.5s applies.
        let step5 = patrol.advance_step(Vec3::new(10.0, 0.0, 0.0), 1.0);
        assert_eq!(
            step5,
            PatrolStep::Moving {
                waypoint_index: 1,
                position: Vec3::new(12.0, 0.0, 0.0),
                arrived: true,
            }
        );
        assert!(approx_eq(patrol.wait_timer, 2.5));

        // Finishing wait at final waypoint marks Once patrol as Finished.
        let step6 = patrol.advance_step(Vec3::new(12.0, 0.0, 0.0), 3.0);
        assert_eq!(step6, PatrolStep::Finished);
        assert!(patrol.is_finished());
    }

    #[test]
    fn non_positive_dt_and_speed_do_not_advance() {
        let mut patrol = WaypointPatrolComponent::new(
            vec![Vec3::new(10.0, 0.0, 0.0)],
            PatrolMode::Loop,
        );
        patrol.speed = 5.0;
        let step_zero_dt = patrol.advance_step(Vec3::ZERO, 0.0);
        assert_eq!(
            step_zero_dt,
            PatrolStep::Moving {
                waypoint_index: 0,
                position: Vec3::ZERO,
                arrived: false,
            }
        );

        let step_neg_dt = patrol.advance_step(Vec3::ZERO, -1.0);
        assert_eq!(
            step_neg_dt,
            PatrolStep::Moving {
                waypoint_index: 0,
                position: Vec3::ZERO,
                arrived: false,
            }
        );

        patrol.speed = 0.0;
        let step_zero_speed = patrol.advance_step(Vec3::ZERO, 1.0);
        assert_eq!(
            step_zero_speed,
            PatrolStep::Moving {
                waypoint_index: 0,
                position: Vec3::ZERO,
                arrived: false,
            }
        );
    }

    #[test]
    fn serialization_roundtrip() {
        let mut patrol = WaypointPatrolComponent::new(
            vec![Vec3::new(1.0, 2.0, 3.0), Vec3::new(4.0, 5.0, 6.0)],
            PatrolMode::PingPong,
        );
        patrol.add_waypoint_with_wait(Vec3::new(7.0, 8.0, 9.0), 1.5);
        patrol.speed = 3.5;
        patrol.wait_time = 0.5;
        patrol.arrival_threshold = 0.2;

        let json = serde_json::to_string(&patrol).expect("serialize patrol component");
        let restored: WaypointPatrolComponent =
            serde_json::from_str(&json).expect("deserialize patrol component");
        assert_eq!(restored, patrol);
    }
}
