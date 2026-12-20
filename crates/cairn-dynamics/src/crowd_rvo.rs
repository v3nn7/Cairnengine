//! RVO2 / ORCA (Optimal Reciprocal Collision Avoidance) 2D crowd solver.
//!
//! Computes collision-free velocities for `N` circular agents with per-agent
//! maximum speeds, neighbor radii, and lookahead time horizons by constructing
//! reciprocal half-plane velocity constraints and solving the resulting 2D
//! linear program.

use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Small numerical tolerance used for parallel-line and zero-length checks.
const RVO_EPSILON: f32 = 1.0e-5;

/// Default maximum neighbor search distance in meters.
const DEFAULT_NEIGHBOR_DIST: f32 = 15.0;

/// Default maximum number of nearest neighbors considered per agent.
const DEFAULT_MAX_NEIGHBORS: usize = 10;

/// Default lookahead time horizon for agent-agent avoidance in seconds.
const DEFAULT_TIME_HORIZON: f32 = 2.0;

/// A single agent simulated by the [`RvoSolver`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RvoAgent {
    /// Stable user-defined identifier for the agent.
    pub id: u64,
    /// Current 2D world position.
    pub position: Vec2,
    /// Current 2D velocity.
    pub velocity: Vec2,
    /// Desired velocity before collision avoidance is applied.
    pub preferred_velocity: Vec2,
    /// Collision radius of the agent.
    pub radius: f32,
    /// Maximum allowed speed.
    pub max_speed: f32,
    /// Maximum distance at which other agents are considered as neighbors.
    pub neighbor_dist: f32,
    /// Maximum number of nearest neighbors included in avoidance constraints.
    pub max_neighbors: usize,
    /// Lookahead horizon (seconds) for computing reciprocal avoidance planes.
    pub time_horizon: f32,
}

impl Default for RvoAgent {
    fn default() -> Self {
        Self {
            id: 0,
            position: Vec2::ZERO,
            velocity: Vec2::ZERO,
            preferred_velocity: Vec2::ZERO,
            radius: 0.5,
            max_speed: 2.0,
            neighbor_dist: DEFAULT_NEIGHBOR_DIST,
            max_neighbors: DEFAULT_MAX_NEIGHBORS,
            time_horizon: DEFAULT_TIME_HORIZON,
        }
    }
}

impl RvoAgent {
    /// Creates a new agent with sensible RVO2 defaults for neighbor search and
    /// lookahead horizon.
    pub fn new(id: u64, position: Vec2, radius: f32, max_speed: f32) -> Self {
        Self {
            id,
            position,
            radius: radius.max(0.0),
            max_speed: max_speed.max(0.0),
            ..Self::default()
        }
    }
}

/// A directed half-plane constraint line in velocity space.
///
/// Feasible velocities `v` lie on the left side of the line, satisfying:
/// `det(direction, v - point) >= 0.0`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RvoLine {
    /// A point lying on the constraint boundary line.
    pub point: Vec2,
    /// Unit direction vector along the constraint boundary line.
    pub direction: Vec2,
}

/// RVO2-style crowd avoidance solver managing `N` 2D agents.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RvoSolver {
    agents: Vec<RvoAgent>,
}

impl RvoSolver {
    /// Creates an empty solver with no agents.
    pub fn new() -> Self {
        Self { agents: Vec::new() }
    }

    /// Adds an agent to the simulation and returns its slice index.
    pub fn add_agent(&mut self, agent: RvoAgent) -> usize {
        let index = self.agents.len();
        self.agents.push(agent);
        index
    }

    /// Removes the first agent matching `id`, returning it if found.
    pub fn remove_agent(&mut self, id: u64) -> Option<RvoAgent> {
        let idx = self.agents.iter().position(|a| a.id == id)?;
        Some(self.agents.swap_remove(idx))
    }

    /// Returns a shared slice of all agents.
    pub fn agents(&self) -> &[RvoAgent] {
        &self.agents
    }

    /// Returns a mutable slice of all agents.
    pub fn agents_mut(&mut self) -> &mut [RvoAgent] {
        &mut self.agents
    }

    /// Finds an agent by its `id`.
    pub fn get_agent(&self, id: u64) -> Option<&RvoAgent> {
        self.agents.iter().find(|a| a.id == id)
    }

    /// Finds a mutable agent by its `id`.
    pub fn get_agent_mut(&mut self, id: u64) -> Option<&mut RvoAgent> {
        self.agents.iter_mut().find(|a| a.id == id)
    }

    /// Updates the preferred velocity of the agent matching `id`.
    /// Returns `true` if the agent was found and updated.
    pub fn set_preferred_velocity(&mut self, id: u64, preferred_velocity: Vec2) -> bool {
        if let Some(agent) = self.get_agent_mut(id) {
            agent.preferred_velocity = preferred_velocity;
            true
        } else {
            false
        }
    }

    /// Returns the number of agents in the solver.
    pub fn len(&self) -> usize {
        self.agents.len()
    }

    /// Returns `true` if there are no agents in the solver.
    pub fn is_empty(&self) -> bool {
        self.agents.is_empty()
    }

    /// Removes all agents from the solver.
    pub fn clear(&mut self) {
        self.agents.clear();
    }

    /// Computes ORCA half-plane constraint lines for the agent at `agent_index`.
    ///
    /// Returns an empty vector if `agent_index` is out of bounds or `dt <= 0.0`.
    pub fn compute_orca_lines_for(&self, agent_index: usize, dt: f32) -> Vec<RvoLine> {
        if agent_index >= self.agents.len() || dt <= 0.0 || !dt.is_finite() {
            return Vec::new();
        }
        let agent = &self.agents[agent_index];
        let neighbors = self.collect_neighbors(agent_index);
        let mut lines = Vec::with_capacity(neighbors.len());
        for neighbor_idx in neighbors {
            lines.push(compute_orca_line(agent, &self.agents[neighbor_idx], dt));
        }
        lines
    }

    /// Computes collision-free velocities for all agents without mutating state.
    ///
    /// If `dt <= 0.0` or is non-finite, returns each agent's current velocity.
    pub fn compute_new_velocities(&self, dt: f32) -> Vec<Vec2> {
        if dt <= 0.0 || !dt.is_finite() {
            return self.agents.iter().map(|a| a.velocity).collect();
        }

        let mut new_velocities = Vec::with_capacity(self.agents.len());
        let mut lines = Vec::new();

        for i in 0..self.agents.len() {
            let agent = &self.agents[i];
            let max_speed = agent.max_speed.max(0.0);
            if max_speed <= RVO_EPSILON {
                new_velocities.push(Vec2::ZERO);
                continue;
            }

            let neighbors = self.collect_neighbors(i);
            lines.clear();
            lines.reserve(neighbors.len());
            for neighbor_idx in neighbors {
                lines.push(compute_orca_line(agent, &self.agents[neighbor_idx], dt));
            }

            let mut result = agent.preferred_velocity;
            let line_fail = linear_program_2(
                &lines,
                max_speed,
                agent.preferred_velocity,
                false,
                &mut result,
            );
            if line_fail < lines.len() {
                linear_program_3(&lines, line_fail, max_speed, &mut result);
            }

            new_velocities.push(clamp_length(result, max_speed));
        }

        new_velocities
    }

    /// Advances the simulation by `dt` seconds: solves collision-free velocities
    /// and integrates each agent's position via `position += velocity * dt`.
    ///
    /// Non-positive or non-finite `dt` values are ignored.
    pub fn step(&mut self, dt: f32) {
        if dt <= 0.0 || !dt.is_finite() {
            return;
        }
        let new_velocities = self.compute_new_velocities(dt);
        for (agent, vel) in self.agents.iter_mut().zip(new_velocities) {
            agent.velocity = vel;
            agent.position += vel * dt;
        }
    }

    /// Returns indices of up to `agent.max_neighbors` nearest neighbors within
    /// `agent.neighbor_dist`, sorted deterministically by distance then `id`.
    fn collect_neighbors(&self, agent_index: usize) -> Vec<usize> {
        let agent = &self.agents[agent_index];
        if agent.max_neighbors == 0 || agent.neighbor_dist <= 0.0 {
            return Vec::new();
        }

        let max_dist_sq = agent.neighbor_dist * agent.neighbor_dist;
        let mut candidates: Vec<(f32, u64, usize)> = Vec::new();

        for (j, other) in self.agents.iter().enumerate() {
            if j == agent_index {
                continue;
            }
            let dist_sq = (other.position - agent.position).length_squared();
            if dist_sq <= max_dist_sq {
                candidates.push((dist_sq, other.id, j));
            }
        }

        candidates.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        candidates.truncate(agent.max_neighbors);
        candidates.into_iter().map(|(_, _, idx)| idx).collect()
    }
}

/// 2D scalar determinant (cross product): `a.x * b.y - a.y * b.x`.
#[inline]
fn det(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

/// Normalizes `v`, returning `Vec2::ZERO` if its length is within `RVO_EPSILON`.
#[inline]
fn safe_normalize(v: Vec2) -> Vec2 {
    let len_sq = v.length_squared();
    if len_sq > RVO_EPSILON * RVO_EPSILON {
        v / len_sq.sqrt()
    } else {
        Vec2::ZERO
    }
}

/// Clamps vector magnitude to at most `max_len`.
#[inline]
fn clamp_length(v: Vec2, max_len: f32) -> Vec2 {
    let len_sq = v.length_squared();
    if len_sq > max_len * max_len && len_sq > 0.0 {
        v * (max_len / len_sq.sqrt())
    } else {
        v
    }
}

/// Constructs the reciprocal ORCA half-plane constraint for `agent` relative
/// to `other`.
fn compute_orca_line(agent: &RvoAgent, other: &RvoAgent, dt: f32) -> RvoLine {
    let time_horizon = agent.time_horizon.max(dt).max(RVO_EPSILON);
    let inv_time_horizon = 1.0 / time_horizon;

    let relative_position = other.position - agent.position;
    let relative_velocity = agent.velocity - other.velocity;
    let dist_sq = relative_position.length_squared();
    let combined_radius = (agent.radius + other.radius).max(0.0);
    let combined_radius_sq = combined_radius * combined_radius;

    let u: Vec2;
    let direction: Vec2;

    if dist_sq > combined_radius_sq {
        // No collision yet: compute closest vector from cutoff circle/legs to relative_velocity.
        let w = relative_velocity - relative_position * inv_time_horizon;
        let w_len_sq = w.length_squared();
        let dot_product1 = w.dot(relative_position);

        if dot_product1 < 0.0 && dot_product1 * dot_product1 > combined_radius_sq * w_len_sq {
            // Project onto the cutoff circle.
            let w_len = w_len_sq.sqrt();
            let unit_w = if w_len > RVO_EPSILON {
                w / w_len
            } else {
                Vec2::new(1.0, 0.0)
            };
            direction = Vec2::new(unit_w.y, -unit_w.x);
            u = unit_w * (combined_radius * inv_time_horizon - w_len);
        } else {
            // Project onto the left or right leg of the velocity obstacle cone.
            let leg = (dist_sq - combined_radius_sq).max(0.0).sqrt();
            if det(relative_position, w) > 0.0 {
                direction = Vec2::new(
                    relative_position.x * leg - relative_position.y * combined_radius,
                    relative_position.x * combined_radius + relative_position.y * leg,
                ) / dist_sq;
            } else {
                direction = -Vec2::new(
                    relative_position.x * leg + relative_position.y * combined_radius,
                    -relative_position.x * combined_radius + relative_position.y * leg,
                ) / dist_sq;
            }
            let dot_product2 = relative_velocity.dot(direction);
            u = direction * dot_product2 - relative_velocity;
        }
    } else {
        // Collision: project onto cutoff circle using current time step.
        let inv_time_step = 1.0 / dt.max(RVO_EPSILON);
        let w = relative_velocity - relative_position * inv_time_step;
        let w_len = w.length();
        let unit_w = if w_len > RVO_EPSILON {
            w / w_len
        } else {
            // Deterministic separation when positions and velocities match exactly.
            let sign = if agent.id < other.id { 1.0 } else { -1.0 };
            Vec2::new(sign, 0.0)
        };
        direction = Vec2::new(unit_w.y, -unit_w.x);
        u = unit_w * (combined_radius * inv_time_step - w_len);
    }

    RvoLine {
        point: agent.velocity + u * 0.5,
        direction,
    }
}

/// Solves a 1D linear program along `lines[line_no]` subject to the circle
/// `||v|| <= radius` and all preceding half-plane constraints `lines[..line_no]`.
fn linear_program_1(
    lines: &[RvoLine],
    line_no: usize,
    radius: f32,
    opt_velocity: Vec2,
    direction_opt: bool,
    result: &mut Vec2,
) -> bool {
    let line = lines[line_no];
    let dot_product = line.point.dot(line.direction);
    let discriminant = dot_product * dot_product + radius * radius - line.point.length_squared();

    if discriminant < 0.0 {
        // Max speed circle does not intersect this constraint line.
        return false;
    }

    let sqrt_discriminant = discriminant.sqrt();
    let mut t_left = -dot_product - sqrt_discriminant;
    let mut t_right = -dot_product + sqrt_discriminant;

    for prev in &lines[..line_no] {
        let denominator = det(line.direction, prev.direction);
        let numerator = det(prev.direction, line.point - prev.point);

        if denominator.abs() <= RVO_EPSILON {
            // Lines are nearly parallel.
            if numerator < 0.0 {
                return false;
            }
            continue;
        }

        let t = numerator / denominator;
        if denominator >= 0.0 {
            t_right = t_right.min(t);
        } else {
            t_left = t_left.max(t);
        }

        if t_left > t_right {
            return false;
        }
    }

    if direction_opt {
        if opt_velocity.dot(line.direction) > 0.0 {
            *result = line.point + line.direction * t_right;
        } else {
            *result = line.point + line.direction * t_left;
        }
    } else {
        let t = line
            .direction
            .dot(opt_velocity - line.point)
            .clamp(t_left, t_right);
        *result = line.point + line.direction * t;
    }

    true
}

/// Solves a 2D linear program over all `lines` within `||v|| <= radius`.
///
/// Returns `lines.len()` if feasible; otherwise returns the index of the first
/// constraint line that could not be satisfied.
fn linear_program_2(
    lines: &[RvoLine],
    radius: f32,
    opt_velocity: Vec2,
    direction_opt: bool,
    result: &mut Vec2,
) -> usize {
    if direction_opt {
        *result = opt_velocity * radius;
    } else if opt_velocity.length_squared() > radius * radius {
        *result = safe_normalize(opt_velocity) * radius;
    } else {
        *result = opt_velocity;
    }

    for i in 0..lines.len() {
        if det(lines[i].direction, lines[i].point - *result) > 0.0 {
            let temp_result = *result;
            if !linear_program_1(lines, i, radius, opt_velocity, direction_opt, result) {
                *result = temp_result;
                return i;
            }
        }
    }

    lines.len()
}

/// Fallback 3D-style relaxation when [`linear_program_2`] is infeasible.
/// Minimizes the maximum signed violation across all constraint lines.
fn linear_program_3(lines: &[RvoLine], begin_line: usize, radius: f32, result: &mut Vec2) {
    let mut distance = 0.0f32;
    let mut proj_lines: Vec<RvoLine> = Vec::with_capacity(lines.len());

    for i in begin_line..lines.len() {
        if det(lines[i].direction, lines[i].point - *result) > distance {
            proj_lines.clear();

            for prev in &lines[..i] {
                let determinant = det(lines[i].direction, prev.direction);
                let point = if determinant.abs() <= RVO_EPSILON {
                    if lines[i].direction.dot(prev.direction) > 0.0 {
                        continue;
                    }
                    (lines[i].point + prev.point) * 0.5
                } else {
                    let t = det(prev.direction, lines[i].point - prev.point) / determinant;
                    lines[i].point + lines[i].direction * t
                };

                let direction = safe_normalize(prev.direction - lines[i].direction);
                if direction.length_squared() > 0.0 {
                    proj_lines.push(RvoLine { point, direction });
                }
            }

            let temp_result = *result;
            let opt_dir = Vec2::new(-lines[i].direction.y, lines[i].direction.x);
            if linear_program_2(&proj_lines, radius, opt_dir, true, result) < proj_lines.len() {
                // Keep previous best result if relaxation itself is numerically infeasible.
                *result = temp_result;
            }

            distance = det(lines[i].direction, lines[i].point - *result);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_solver_step_is_noop() {
        let mut solver = RvoSolver::new();
        assert!(solver.is_empty());
        assert_eq!(solver.len(), 0);
        solver.step(0.016);
        assert!(solver.is_empty());
        assert!(solver.compute_new_velocities(0.016).is_empty());
        assert!(solver.compute_orca_lines_for(0, 0.016).is_empty());
    }

    #[test]
    fn single_agent_moves_at_clamped_preferred_velocity() {
        let mut solver = RvoSolver::new();
        let mut agent = RvoAgent::new(1, Vec2::ZERO, 0.5, 2.0);
        agent.preferred_velocity = Vec2::new(10.0, 0.0); // exceeds max_speed
        solver.add_agent(agent);

        solver.step(0.5);
        let a = solver.get_agent(1).expect("agent should exist");
        assert!((a.velocity.length() - 2.0).abs() < 1.0e-4);
        assert!((a.position.x - 1.0).abs() < 1.0e-4);
        assert!(a.position.y.abs() < 1.0e-4);
    }

    #[test]
    fn non_positive_or_nan_dt_is_ignored() {
        let mut solver = RvoSolver::new();
        let mut a = RvoAgent::new(1, Vec2::new(1.0, 2.0), 0.5, 3.0);
        a.velocity = Vec2::new(0.5, 0.0);
        a.preferred_velocity = Vec2::new(3.0, 0.0);
        solver.add_agent(a);

        for bad_dt in [0.0, -0.1, f32::NAN, f32::INFINITY] {
            solver.step(bad_dt);
            let agent = solver.get_agent(1).unwrap();
            assert_eq!(agent.position, Vec2::new(1.0, 2.0));
            assert_eq!(agent.velocity, Vec2::new(0.5, 0.0));
        }
    }

    #[test]
    fn zero_max_speed_keeps_agent_stationary() {
        let mut solver = RvoSolver::new();
        let mut a = RvoAgent::new(1, Vec2::new(3.0, 4.0), 0.5, 0.0);
        a.preferred_velocity = Vec2::new(5.0, 5.0);
        solver.add_agent(a);

        solver.step(1.0);
        let agent = solver.get_agent(1).unwrap();
        assert_eq!(agent.velocity, Vec2::ZERO);
        assert_eq!(agent.position, Vec2::new(3.0, 4.0));
    }

    #[test]
    fn two_head_on_agents_avoid_collision_and_pass() {
        let mut solver = RvoSolver::new();
        let radius = 0.5;
        let max_speed = 2.0;

        let mut a = RvoAgent::new(1, Vec2::new(-5.0, 0.0), radius, max_speed);
        a.preferred_velocity = Vec2::new(2.0, 0.0);
        // Tiny offset breaks exact symmetry cleanly.
        let mut b = RvoAgent::new(2, Vec2::new(5.0, 0.05), radius, max_speed);
        b.preferred_velocity = Vec2::new(-2.0, 0.0);

        solver.add_agent(a);
        solver.add_agent(b);

        let dt = 0.05;
        let mut min_dist = f32::MAX;
        for _ in 0..160 {
            let p1 = solver.get_agent(1).unwrap().position;
            let p2 = solver.get_agent(2).unwrap().position;
            min_dist = min_dist.min((p1 - p2).length());
            solver.step(dt);
        }

        // Combined radius is 1.0; agents must remain separated while passing.
        assert!(min_dist >= radius * 2.0 - 0.15, "min_dist was {min_dist}");
        let p1 = solver.get_agent(1).unwrap().position;
        let p2 = solver.get_agent(2).unwrap().position;
        assert!(
            p1.x > 3.0,
            "agent 1 did not make progress past center: {p1:?}"
        );
        assert!(
            p2.x < -3.0,
            "agent 2 did not make progress past center: {p2:?}"
        );
    }

    #[test]
    fn neighbor_radius_ignores_distant_agents() {
        let mut solver = RvoSolver::new();
        let mut a = RvoAgent::new(1, Vec2::ZERO, 0.5, 2.0);
        a.neighbor_dist = 3.0;
        a.preferred_velocity = Vec2::new(2.0, 0.0);

        let mut b = RvoAgent::new(2, Vec2::new(10.0, 0.0), 0.5, 2.0);
        b.neighbor_dist = 3.0;
        b.preferred_velocity = Vec2::new(-2.0, 0.0);

        solver.add_agent(a);
        solver.add_agent(b);

        let lines = solver.compute_orca_lines_for(0, 0.1);
        assert!(lines.is_empty());

        let vels = solver.compute_new_velocities(0.1);
        assert_eq!(vels[0], Vec2::new(2.0, 0.0));
        assert_eq!(vels[1], Vec2::new(-2.0, 0.0));
    }

    #[test]
    fn max_neighbors_caps_constraint_count() {
        let mut solver = RvoSolver::new();
        let mut center = RvoAgent::new(0, Vec2::ZERO, 0.5, 2.0);
        center.max_neighbors = 2;
        center.neighbor_dist = 20.0;
        solver.add_agent(center);

        for i in 1..=5 {
            solver.add_agent(RvoAgent::new(i, Vec2::new(i as f32, 0.0), 0.5, 2.0));
        }

        let lines = solver.compute_orca_lines_for(0, 0.1);
        assert_eq!(lines.len(), 2);
    }

    #[test]
    fn overlapping_agents_at_identical_position_separate_deterministically() {
        let mut solver = RvoSolver::new();
        solver.add_agent(RvoAgent::new(1, Vec2::ZERO, 0.5, 2.0));
        solver.add_agent(RvoAgent::new(2, Vec2::ZERO, 0.5, 2.0));

        let vels = solver.compute_new_velocities(0.1);
        assert!(vels[0].length() > 0.0);
        assert!(vels[1].length() > 0.0);
        assert!(
            vels[0].dot(vels[1]) < 0.0,
            "agents should push in opposite directions"
        );

        solver.step(0.1);
        let d = (solver.get_agent(1).unwrap().position - solver.get_agent(2).unwrap().position)
            .length();
        assert!(d > 0.0);
    }

    #[test]
    fn circle_swap_crowd_avoids_collisions_and_respects_max_speed() {
        let mut solver = RvoSolver::new();
        let count = 8;
        let ring_radius = 6.0;
        let agent_radius = 0.45;
        let max_speed = 1.8;

        let mut goals = Vec::with_capacity(count);
        for i in 0..count {
            let angle = (i as f32) * std::f32::consts::TAU / (count as f32);
            let pos = Vec2::new(angle.cos(), angle.sin()) * ring_radius;
            goals.push(-pos);
            solver.add_agent(RvoAgent::new(i as u64, pos, agent_radius, max_speed));
        }

        let dt = 0.05;
        for _ in 0..240 {
            for i in 0..count {
                let agent = &mut solver.agents_mut()[i];
                let to_goal = goals[i] - agent.position;
                let dist = to_goal.length();
                agent.preferred_velocity = if dist > 0.1 {
                    let dir = to_goal / dist;
                    let perp = Vec2::new(-dir.y, dir.x);
                    (dir + perp * 0.08).normalize() * max_speed
                } else {
                    Vec2::ZERO
                };
            }
            solver.step(dt);

            for a in solver.agents() {
                assert!(
                    a.velocity.length() <= max_speed + 1.0e-3,
                    "speed {} exceeded max_speed {}",
                    a.velocity.length(),
                    max_speed
                );
            }
        }

        for (i, goal) in goals.iter().enumerate() {
            let pos = solver.get_agent(i as u64).unwrap().position;
            let dist = (pos - *goal).length();
            assert!(dist < 1.5, "agent {i} did not reach goal: dist={dist}");
        }
    }

    #[test]
    fn add_remove_set_preferred_velocity_and_clear() {
        let mut solver = RvoSolver::new();
        let idx = solver.add_agent(RvoAgent::new(42, Vec2::new(1.0, 1.0), 0.5, 2.0));
        assert_eq!(idx, 0);
        assert!(solver.set_preferred_velocity(42, Vec2::new(1.0, -1.0)));
        assert!(!solver.set_preferred_velocity(999, Vec2::ZERO));

        let removed = solver.remove_agent(42).expect("agent 42 should be removed");
        assert_eq!(removed.preferred_velocity, Vec2::new(1.0, -1.0));
        assert!(solver.remove_agent(42).is_none());

        solver.add_agent(RvoAgent::new(7, Vec2::ZERO, 0.5, 1.0));
        solver.clear();
        assert!(solver.is_empty());
    }

    #[test]
    fn serde_json_roundtrip() {
        let mut solver = RvoSolver::new();
        let mut a = RvoAgent::new(10, Vec2::new(2.0, -3.0), 0.6, 2.5);
        a.preferred_velocity = Vec2::new(1.0, 0.5);
        solver.add_agent(a);

        let json = serde_json::to_string(&solver).expect("serialize solver");
        let decoded: RvoSolver = serde_json::from_str(&json).expect("deserialize solver");
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded.get_agent(10), solver.get_agent(10));
    }
}
