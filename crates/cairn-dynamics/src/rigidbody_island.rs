//! Union-find connected-component island builder with sleep/wake evaluation.
//!
//! Physics engines group dynamically interacting rigid bodies into independent
//! **islands** so each connected component can be solved and put to sleep as a
//! unit. Static bodies never bridge two dynamic bodies into the same island,
//! preventing unrelated resting stacks on a shared floor from merging.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Opaque index identifying an island produced by the most recent build step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct IslandId(pub usize);

/// Configuration thresholds controlling rigidbody island sleeping and waking.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SleepConfig {
    /// Maximum linear speed (units/s) at or below which a body may sleep.
    pub linear_velocity_threshold: f32,
    /// Maximum angular speed (rad/s) at or below which a body may sleep.
    pub angular_velocity_threshold: f32,
    /// Continuous duration (seconds) all bodies in an island must remain below
    /// velocity thresholds before the island transitions to sleep.
    pub sleep_time_threshold: f32,
    /// Minimum external impulse magnitude required to wake a sleeping body.
    pub wake_impulse_threshold: f32,
    /// Global toggle allowing or forbidding islands from sleeping.
    pub allow_sleep: bool,
}

impl Default for SleepConfig {
    fn default() -> Self {
        Self {
            linear_velocity_threshold: 0.05,
            angular_velocity_threshold: 0.05,
            sleep_time_threshold: 0.5,
            wake_impulse_threshold: 0.01,
            allow_sleep: true,
        }
    }
}

impl SleepConfig {
    /// Creates a new sleep configuration with the given thresholds.
    pub fn new(
        linear_velocity_threshold: f32,
        angular_velocity_threshold: f32,
        sleep_time_threshold: f32,
        wake_impulse_threshold: f32,
        allow_sleep: bool,
    ) -> Self {
        Self {
            linear_velocity_threshold,
            angular_velocity_threshold,
            sleep_time_threshold,
            wake_impulse_threshold,
            allow_sleep,
        }
    }

    /// Returns `true` if all numeric thresholds are finite and non-negative.
    pub fn is_valid(&self) -> bool {
        self.linear_velocity_threshold.is_finite()
            && self.linear_velocity_threshold >= 0.0
            && self.angular_velocity_threshold.is_finite()
            && self.angular_velocity_threshold >= 0.0
            && self.sleep_time_threshold.is_finite()
            && self.sleep_time_threshold >= 0.0
            && self.wake_impulse_threshold.is_finite()
            && self.wake_impulse_threshold >= 0.0
    }
}

/// Per-body motion and sleep state consumed and updated by [`IslandBuilder`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BodyMotionState {
    /// World-space linear velocity of the body.
    pub linear_velocity: Vec3,
    /// World-space angular velocity of the body.
    pub angular_velocity: Vec3,
    /// Accumulated time (seconds) this body has continuously stayed below
    /// the configured velocity thresholds.
    pub sleep_timer: f32,
    /// Whether this body is currently asleep.
    pub sleeping: bool,
    /// Whether this body is static (infinite mass). Static bodies are excluded
    /// from dynamic islands and do not connect separate dynamic bodies.
    pub is_static: bool,
    /// Whether this dynamic body is permitted to enter sleep.
    pub can_sleep: bool,
}

impl Default for BodyMotionState {
    fn default() -> Self {
        Self::new_dynamic(Vec3::ZERO, Vec3::ZERO)
    }
}

impl BodyMotionState {
    /// Creates an awake dynamic body with the given linear and angular velocities.
    pub fn new_dynamic(linear_velocity: Vec3, angular_velocity: Vec3) -> Self {
        Self {
            linear_velocity,
            angular_velocity,
            sleep_timer: 0.0,
            sleeping: false,
            is_static: false,
            can_sleep: true,
        }
    }

    /// Creates a static body that never joins dynamic islands or sleeps.
    pub fn new_static() -> Self {
        Self {
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            sleep_timer: 0.0,
            sleeping: false,
            is_static: true,
            can_sleep: false,
        }
    }

    /// Returns `true` if both linear and angular velocities are finite and at
    /// or below the configured sleep thresholds.
    pub fn is_below_threshold(&self, config: &SleepConfig) -> bool {
        if !self.linear_velocity.is_finite() || !self.angular_velocity.is_finite() {
            return false;
        }
        let lin_sq = self.linear_velocity.length_squared();
        let ang_sq = self.angular_velocity.length_squared();
        let lin_thresh_sq = config.linear_velocity_threshold * config.linear_velocity_threshold;
        let ang_thresh_sq = config.angular_velocity_threshold * config.angular_velocity_threshold;
        lin_sq <= lin_thresh_sq && ang_sq <= ang_thresh_sq
    }

    /// Wakes this body and resets its sleep timer. Returns `true` if it was sleeping.
    pub fn wake(&mut self) -> bool {
        let was_sleeping = self.sleeping;
        self.sleeping = false;
        self.sleep_timer = 0.0;
        was_sleeping
    }

    /// Forces this body to sleep if it is dynamic and allowed to sleep, zeroing
    /// its velocities. Returns `true` if it transitioned to sleeping.
    pub fn force_sleep(&mut self) -> bool {
        if self.is_static || !self.can_sleep {
            return false;
        }
        let was_awake = !self.sleeping;
        self.sleeping = true;
        self.linear_velocity = Vec3::ZERO;
        self.angular_velocity = Vec3::ZERO;
        was_awake
    }
}

/// A contact or joint edge connecting two body indices for island merging.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IslandEdge {
    /// Index of the first body.
    pub body_a: usize,
    /// Index of the second body.
    pub body_b: usize,
    /// Whether this constraint is currently active and should merge islands.
    pub active: bool,
}

impl IslandEdge {
    /// Creates an active edge between `body_a` and `body_b`.
    pub const fn new(body_a: usize, body_b: usize) -> Self {
        Self {
            body_a,
            body_b,
            active: true,
        }
    }

    /// Creates an inactive edge that will be ignored during island construction.
    pub const fn inactive(body_a: usize, body_b: usize) -> Self {
        Self {
            body_a,
            body_b,
            active: false,
        }
    }
}

/// Iterative disjoint-set (union-find) structure with path compression and
/// union by rank.
#[derive(Debug, Clone, Default)]
pub struct UnionFind {
    parent: Vec<usize>,
    rank: Vec<u8>,
    size: Vec<usize>,
}

impl UnionFind {
    /// Creates a new union-find structure with `count` singleton elements.
    pub fn new(count: usize) -> Self {
        let mut uf = Self::default();
        uf.reset(count);
        uf
    }

    /// Reinitializes the structure to `count` singleton elements, reusing capacity.
    pub fn reset(&mut self, count: usize) {
        self.parent.clear();
        self.rank.clear();
        self.size.clear();
        self.parent.extend(0..count);
        self.rank.resize(count, 0);
        self.size.resize(count, 1);
    }

    /// Returns the number of tracked elements.
    pub fn len(&self) -> usize {
        self.parent.len()
    }

    /// Returns `true` if there are no tracked elements.
    pub fn is_empty(&self) -> bool {
        self.parent.is_empty()
    }

    /// Finds the canonical root of `x`, applying iterative full path compression.
    ///
    /// # Panics
    /// Panics if `x >= self.len()`.
    pub fn find(&mut self, x: usize) -> usize {
        let mut root = x;
        while self.parent[root] != root {
            root = self.parent[root];
        }
        let mut current = x;
        while self.parent[current] != root {
            let next = self.parent[current];
            self.parent[current] = root;
            current = next;
        }
        root
    }

    /// Merges the sets containing `a` and `b`.
    ///
    /// Returns `true` if two distinct sets were merged, or `false` if they were
    /// already in the same set.
    ///
    /// # Panics
    /// Panics if `a >= self.len()` or `b >= self.len()`.
    pub fn union(&mut self, a: usize, b: usize) -> bool {
        let mut root_a = self.find(a);
        let mut root_b = self.find(b);
        if root_a == root_b {
            return false;
        }
        if self.rank[root_a] < self.rank[root_b] {
            std::mem::swap(&mut root_a, &mut root_b);
        }
        self.parent[root_b] = root_a;
        self.size[root_a] += self.size[root_b];
        if self.rank[root_a] == self.rank[root_b] {
            self.rank[root_a] = self.rank[root_a].saturating_add(1);
        }
        true
    }

    /// Returns `true` if `a` and `b` currently belong to the same set.
    pub fn connected(&mut self, a: usize, b: usize) -> bool {
        self.find(a) == self.find(b)
    }

    /// Returns the number of elements in the set containing `x`.
    pub fn component_size(&mut self, x: usize) -> usize {
        let root = self.find(x);
        self.size[root]
    }
}

/// A connected component of dynamic rigid bodies sharing active constraints.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Island {
    /// Identifier of this island within the last build pass.
    pub id: IslandId,
    /// Dynamic body indices belonging to this island, sorted ascending.
    pub bodies: Vec<usize>,
    /// Whether the entire island is currently asleep.
    pub sleeping: bool,
    /// Minimum accumulated sleep timer across all bodies in the island.
    pub min_sleep_timer: f32,
}

impl Island {
    /// Returns the number of dynamic bodies in this island.
    pub fn body_count(&self) -> usize {
        self.bodies.len()
    }

    /// Returns `true` if this island contains no bodies.
    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }

    /// Returns `true` if `body_index` belongs to this island.
    pub fn contains(&self, body_index: usize) -> bool {
        self.bodies.binary_search(&body_index).is_ok()
    }
}

/// Transition event emitted during sleep/wake evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IslandEvent {
    /// All bodies in the island transitioned to sleep.
    IslandSlept {
        island: IslandId,
        body_count: usize,
    },
    /// At least one sleeping body in the island was woken up.
    IslandWoken {
        island: IslandId,
        body_count: usize,
    },
}

/// Summary statistics recorded after island sleep/wake evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct IslandStepStats {
    pub island_count: usize,
    pub active_islands: usize,
    pub sleeping_islands: usize,
    pub active_bodies: usize,
    pub sleeping_bodies: usize,
    pub static_bodies: usize,
    pub events_emitted: usize,
}

/// Reusable union-find island builder with deterministic ordering and
/// island-wide sleep/wake threshold evaluation.
#[derive(Debug, Clone, Default)]
pub struct IslandBuilder {
    uf: UnionFind,
    root_to_island: Vec<Option<usize>>,
    body_to_island: Vec<Option<IslandId>>,
    islands: Vec<Island>,
    events: Vec<IslandEvent>,
    stats: IslandStepStats,
}

impl IslandBuilder {
    /// Creates an empty island builder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds connected dynamic body islands from `bodies` and `edges`.
    ///
    /// Inactive edges, self-loops, out-of-bounds indices, and edges touching
    /// static bodies are ignored so static geometry never merges unrelated
    /// dynamic components.
    ///
    /// Returns the deterministically ordered list of built islands.
    pub fn build(&mut self, bodies: &[BodyMotionState], edges: &[IslandEdge]) -> &[Island] {
        let count = bodies.len();
        self.uf.reset(count);
        self.root_to_island.clear();
        self.root_to_island.resize(count, None);
        self.body_to_island.clear();
        self.body_to_island.resize(count, None);
        self.islands.clear();
        self.events.clear();
        self.stats = IslandStepStats::default();

        for edge in edges {
            if !edge.active || edge.body_a == edge.body_b {
                continue;
            }
            let (Some(body_a), Some(body_b)) = (bodies.get(edge.body_a), bodies.get(edge.body_b))
            else {
                continue;
            };
            if body_a.is_static || body_b.is_static {
                continue;
            }
            self.uf.union(edge.body_a, edge.body_b);
        }

        for (index, body) in bodies.iter().enumerate() {
            if body.is_static {
                self.stats.static_bodies += 1;
                continue;
            }
            let root = self.uf.find(index);
            let island_idx = match self.root_to_island[root] {
                Some(existing) => existing,
                None => {
                    let id = self.islands.len();
                    self.root_to_island[root] = Some(id);
                    self.islands.push(Island {
                        id: IslandId(id),
                        bodies: Vec::new(),
                        sleeping: body.sleeping,
                        min_sleep_timer: body.sleep_timer,
                    });
                    id
                }
            };
            self.islands[island_idx].bodies.push(index);
            self.body_to_island[index] = Some(IslandId(island_idx));
        }

        // Compute initial aggregate island state from member bodies.
        for island in &mut self.islands {
            let mut all_sleeping = true;
            let mut min_timer = f32::INFINITY;
            for &body_idx in &island.bodies {
                let body = &bodies[body_idx];
                all_sleeping &= body.sleeping;
                let timer = if body.sleep_timer.is_finite() && body.sleep_timer >= 0.0 {
                    body.sleep_timer
                } else {
                    0.0
                };
                if timer < min_timer {
                    min_timer = timer;
                }
            }
            island.sleeping = all_sleeping;
            island.min_sleep_timer = if min_timer.is_finite() {
                min_timer
            } else {
                0.0
            };
        }

        self.stats.island_count = self.islands.len();
        &self.islands
    }

    /// Evaluates sleep/wake thresholds across every island produced by the last
    /// [`Self::build`] call and updates `bodies` in place.
    ///
    /// Rules enforced per island:
    /// - If `config.allow_sleep` is `false` or any body has `can_sleep == false`,
    ///   the entire island is kept awake and timers reset to `0.0`.
    /// - If an island mixes sleeping and awake bodies (for example, an awake body
    ///   collided with a sleeping stack), all sleeping bodies in the island are
    ///   woken and timers are reset to `0.0`.
    /// - Otherwise, if any body exceeds the velocity threshold (or has non-finite
    ///   velocity), the island is woken and timers reset to `0.0`.
    /// - When all bodies are below threshold, sleep timers advance by `dt` (for
    ///   finite `dt > 0.0`); once every body reaches `config.sleep_time_threshold`,
    ///   the entire island sleeps together and [`IslandEvent::IslandSlept`] is emitted.
    pub fn evaluate_sleep(
        &mut self,
        bodies: &mut [BodyMotionState],
        config: &SleepConfig,
        dt: f32,
    ) -> &[IslandEvent] {
        self.events.clear();
        let step_dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
        let config_ok = config.allow_sleep && config.is_valid();

        let mut active_islands = 0usize;
        let mut sleeping_islands = 0usize;
        let mut active_bodies = 0usize;
        let mut sleeping_bodies = 0usize;

        for island in &mut self.islands {
            if island.bodies.is_empty() {
                continue;
            }

            let mut all_can_sleep = config_ok;
            let mut all_below_threshold = true;
            let mut any_sleeping = false;
            let mut any_awake = false;

            for &body_idx in &island.bodies {
                let body = &bodies[body_idx];
                if body.sleeping {
                    any_sleeping = true;
                } else {
                    any_awake = true;
                }
                if !body.can_sleep {
                    all_can_sleep = false;
                }
                if !body.is_below_threshold(config) {
                    all_below_threshold = false;
                }
            }

            let body_count = island.bodies.len();

            // Already fully sleeping and permitted to remain asleep.
            if any_sleeping && !any_awake && all_can_sleep && all_below_threshold {
                island.sleeping = true;
                let mut min_timer = f32::INFINITY;
                for &body_idx in &island.bodies {
                    let t = bodies[body_idx].sleep_timer.max(0.0);
                    if t < min_timer {
                        min_timer = t;
                    }
                }
                island.min_sleep_timer = if min_timer.is_finite() {
                    min_timer
                } else {
                    0.0
                };
                sleeping_islands += 1;
                sleeping_bodies += body_count;
                continue;
            }

            // Mixed awake + sleeping island (e.g., collision with sleeping stack),
            // moving body, non-finite velocity, or sleep disabled -> wake entire island.
            if !all_can_sleep || !all_below_threshold || (any_sleeping && any_awake) {
                let mut woke_any = false;
                for &body_idx in &island.bodies {
                    if bodies[body_idx].wake() {
                        woke_any = true;
                    }
                }
                island.sleeping = false;
                island.min_sleep_timer = 0.0;
                if woke_any {
                    self.events.push(IslandEvent::IslandWoken {
                        island: island.id,
                        body_count,
                    });
                }
                active_islands += 1;
                active_bodies += body_count;
                continue;
            }

            // All bodies are awake and below threshold: advance sleep timers.
            let mut min_timer = f32::INFINITY;
            for &body_idx in &island.bodies {
                let body = &mut bodies[body_idx];
                let base = if body.sleep_timer.is_finite() && body.sleep_timer >= 0.0 {
                    body.sleep_timer
                } else {
                    0.0
                };
                let next = base + step_dt;
                body.sleep_timer = next;
                if next < min_timer {
                    min_timer = next;
                }
            }
            let min_timer = if min_timer.is_finite() {
                min_timer
            } else {
                0.0
            };
            island.min_sleep_timer = min_timer;

            if min_timer >= config.sleep_time_threshold {
                for &body_idx in &island.bodies {
                    bodies[body_idx].force_sleep();
                }
                island.sleeping = true;
                self.events.push(IslandEvent::IslandSlept {
                    island: island.id,
                    body_count,
                });
                sleeping_islands += 1;
                sleeping_bodies += body_count;
            } else {
                island.sleeping = false;
                active_islands += 1;
                active_bodies += body_count;
            }
        }

        let static_bodies = bodies.iter().filter(|b| b.is_static).count();
        self.stats = IslandStepStats {
            island_count: self.islands.len(),
            active_islands,
            sleeping_islands,
            active_bodies,
            sleeping_bodies,
            static_bodies,
            events_emitted: self.events.len(),
        };

        &self.events
    }

    /// Rebuilds islands from `edges` and immediately evaluates sleep/wake state.
    pub fn rebuild_and_evaluate(
        &mut self,
        bodies: &mut [BodyMotionState],
        edges: &[IslandEdge],
        config: &SleepConfig,
        dt: f32,
    ) -> &[IslandEvent] {
        self.build(bodies, edges);
        self.evaluate_sleep(bodies, config, dt)
    }

    /// Wakes `body_index` and every other body in its current island.
    ///
    /// Returns `true` if at least one body transitioned from sleeping to awake.
    pub fn wake_body(&mut self, bodies: &mut [BodyMotionState], body_index: usize) -> bool {
        if body_index >= bodies.len() || bodies[body_index].is_static {
            return false;
        }
        let Some(island_id) = self.island_of(body_index) else {
            return bodies[body_index].wake();
        };
        let Some(island) = self.islands.get_mut(island_id.0) else {
            return bodies[body_index].wake();
        };
        let mut woke_any = false;
        for &idx in &island.bodies {
            if bodies[idx].wake() {
                woke_any = true;
            }
        }
        island.sleeping = false;
        island.min_sleep_timer = 0.0;
        if woke_any {
            self.events.push(IslandEvent::IslandWoken {
                island: island.id,
                body_count: island.bodies.len(),
            });
            self.stats.events_emitted = self.events.len();
        }
        woke_any
    }

    /// Returns `true` if `impulse` is finite and large enough to wake a body.
    pub fn should_wake_on_impulse(impulse: Vec3, config: &SleepConfig) -> bool {
        if !impulse.is_finite() || !config.wake_impulse_threshold.is_finite() {
            return true;
        }
        let thresh = config.wake_impulse_threshold.max(0.0);
        impulse.length_squared() >= thresh * thresh
    }

    /// Returns the islands built during the last [`Self::build`] call.
    pub fn islands(&self) -> &[Island] {
        &self.islands
    }

    /// Returns the transition events emitted during the last evaluation.
    pub fn events(&self) -> &[IslandEvent] {
        &self.events
    }

    /// Returns aggregate statistics from the last evaluation.
    pub fn stats(&self) -> &IslandStepStats {
        &self.stats
    }

    /// Looks up the [`IslandId`] assigned to `body_index` during the last build.
    pub fn island_of(&self, body_index: usize) -> Option<IslandId> {
        self.body_to_island.get(body_index).copied().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resting_body() -> BodyMotionState {
        BodyMotionState::new_dynamic(Vec3::ZERO, Vec3::ZERO)
    }

    fn moving_body(speed: f32) -> BodyMotionState {
        BodyMotionState::new_dynamic(Vec3::new(speed, 0.0, 0.0), Vec3::ZERO)
    }

    #[test]
    fn union_find_basic_and_path_compression() {
        let mut uf = UnionFind::new(6);
        assert_eq!(uf.len(), 6);
        assert!(!uf.is_empty());
        assert!(!uf.connected(0, 5));

        assert!(uf.union(0, 1));
        assert!(uf.union(1, 2));
        assert!(uf.union(2, 3));
        assert!(!uf.union(0, 3)); // already merged
        assert!(uf.connected(0, 3));
        assert_eq!(uf.component_size(0), 4);
        assert_eq!(uf.component_size(3), 4);
        assert_eq!(uf.component_size(4), 1);
    }

    #[test]
    fn union_find_reset_reuses_and_handles_empty() {
        let mut uf = UnionFind::new(4);
        uf.union(0, 1);
        assert!(uf.connected(0, 1));

        uf.reset(3);
        assert_eq!(uf.len(), 3);
        assert!(!uf.connected(0, 1));

        uf.reset(0);
        assert!(uf.is_empty());
    }

    #[test]
    fn empty_world_builds_no_islands() {
        let mut builder = IslandBuilder::new();
        let mut bodies: Vec<BodyMotionState> = Vec::new();
        let events = builder.rebuild_and_evaluate(&mut bodies, &[], &SleepConfig::default(), 0.1);
        assert!(events.is_empty());
        assert!(builder.islands().is_empty());
        assert_eq!(builder.stats().island_count, 0);
        assert_eq!(builder.stats().static_bodies, 0);
    }

    #[test]
    fn static_bodies_do_not_bridge_dynamic_islands() {
        let bodies = vec![
            BodyMotionState::new_static(), // 0: floor
            resting_body(),                // 1: stack A
            resting_body(),                // 2: stack B
        ];
        let edges = vec![IslandEdge::new(0, 1), IslandEdge::new(0, 2)];

        let mut builder = IslandBuilder::new();
        let islands = builder.build(&bodies, &edges).to_vec();

        assert_eq!(islands.len(), 2);
        assert_eq!(builder.stats().static_bodies, 1);
        assert_eq!(builder.island_of(0), None);
        assert_ne!(builder.island_of(1), builder.island_of(2));
        assert!(islands[0].contains(1));
        assert!(islands[1].contains(2));
    }

    #[test]
    fn inactive_self_and_out_of_bounds_edges_are_ignored() {
        let bodies = vec![resting_body(), resting_body()];
        let edges = vec![
            IslandEdge::inactive(0, 1),
            IslandEdge::new(0, 0),
            IslandEdge::new(0, 99),
            IslandEdge::new(42, 1),
        ];

        let mut builder = IslandBuilder::new();
        let islands = builder.build(&bodies, &edges).to_vec();

        assert_eq!(islands.len(), 2);
        assert_ne!(builder.island_of(0), builder.island_of(1));
    }

    #[test]
    fn island_sleeps_after_accumulating_sleep_time() {
        let config = SleepConfig::new(0.1, 0.1, 0.5, 0.01, true);
        let mut bodies = vec![resting_body(), resting_body()];
        let edges = vec![IslandEdge::new(0, 1)];
        let mut builder = IslandBuilder::new();

        // 0.3s < 0.5s: stays awake.
        let events = builder.rebuild_and_evaluate(&mut bodies, &edges, &config, 0.3);
        assert!(events.is_empty());
        assert!(!bodies[0].sleeping);
        assert!(!bodies[1].sleeping);
        assert_eq!(builder.stats().active_islands, 1);
        assert_eq!(builder.stats().sleeping_islands, 0);

        // +0.25s = 0.55s >= 0.5s: transitions to sleep together.
        let events = builder.rebuild_and_evaluate(&mut bodies, &edges, &config, 0.25);
        assert_eq!(
            events,
            &[IslandEvent::IslandSlept {
                island: IslandId(0),
                body_count: 2
            }]
        );
        assert!(bodies[0].sleeping);
        assert!(bodies[1].sleeping);
        assert_eq!(builder.stats().sleeping_islands, 1);
        assert_eq!(builder.stats().sleeping_bodies, 2);

        // Stepping again while already sleeping emits no duplicate event.
        let events = builder.rebuild_and_evaluate(&mut bodies, &edges, &config, 0.5);
        assert!(events.is_empty());
        assert_eq!(builder.stats().sleeping_islands, 1);
    }

    #[test]
    fn moving_member_prevents_entire_island_from_sleeping() {
        let config = SleepConfig::new(0.05, 0.05, 0.2, 0.01, true);
        let mut bodies = vec![resting_body(), moving_body(1.0)];
        let edges = vec![IslandEdge::new(0, 1)];
        let mut builder = IslandBuilder::new();

        bodies[0].sleep_timer = 0.19;
        let events = builder.rebuild_and_evaluate(&mut bodies, &edges, &config, 0.2);

        assert!(events.is_empty());
        assert!(!bodies[0].sleeping);
        assert!(!bodies[1].sleeping);
        assert_eq!(bodies[0].sleep_timer, 0.0);
        assert_eq!(bodies[1].sleep_timer, 0.0);
    }

    #[test]
    fn awake_body_colliding_with_sleeping_stack_wakes_island() {
        let config = SleepConfig::new(0.05, 0.05, 0.2, 0.01, true);
        let mut bodies = vec![resting_body(), resting_body(), moving_body(2.0)];
        let mut builder = IslandBuilder::new();

        // Put stack (0, 1) to sleep first.
        builder.rebuild_and_evaluate(&mut bodies, &[IslandEdge::new(0, 1)], &config, 0.25);
        assert!(bodies[0].sleeping && bodies[1].sleeping);

        // Body 2 impacts body 1.
        let events = builder.rebuild_and_evaluate(
            &mut bodies,
            &[IslandEdge::new(0, 1), IslandEdge::new(1, 2)],
            &config,
            0.016,
        );
        assert_eq!(
            events,
            &[IslandEvent::IslandWoken {
                island: IslandId(0),
                body_count: 3
            }]
        );
        assert!(!bodies[0].sleeping);
        assert!(!bodies[1].sleeping);
        assert!(!bodies[2].sleeping);
    }

    #[test]
    fn resting_awake_body_touching_sleeping_body_wakes_for_solver_consistency() {
        let config = SleepConfig::new(0.05, 0.05, 0.5, 0.01, true);
        let mut bodies = vec![resting_body(), resting_body()];
        bodies[0].sleeping = true;
        bodies[0].sleep_timer = 1.0;

        let mut builder = IslandBuilder::new();
        let events =
            builder.rebuild_and_evaluate(&mut bodies, &[IslandEdge::new(0, 1)], &config, 0.016);

        assert_eq!(
            events,
            &[IslandEvent::IslandWoken {
                island: IslandId(0),
                body_count: 2
            }]
        );
        assert!(!bodies[0].sleeping);
        assert!(!bodies[1].sleeping);
        assert_eq!(bodies[0].sleep_timer, 0.0);
    }

    #[test]
    fn non_sleeping_body_keeps_connected_island_awake() {
        let config = SleepConfig::new(0.1, 0.1, 0.1, 0.01, true);
        let mut player = resting_body();
        player.can_sleep = false;
        let mut bodies = vec![player, resting_body()];
        let mut builder = IslandBuilder::new();

        let events =
            builder.rebuild_and_evaluate(&mut bodies, &[IslandEdge::new(0, 1)], &config, 1.0);
        assert!(events.is_empty());
        assert!(!bodies[0].sleeping);
        assert!(!bodies[1].sleeping);
    }

    #[test]
    fn non_finite_velocity_never_sleeps() {
        let config = SleepConfig::new(1.0, 1.0, 0.1, 0.01, true);
        let mut bodies = vec![BodyMotionState::new_dynamic(
            Vec3::new(f32::NAN, 0.0, 0.0),
            Vec3::ZERO,
        )];
        let mut builder = IslandBuilder::new();

        let events = builder.rebuild_and_evaluate(&mut bodies, &[], &config, 1.0);
        assert!(events.is_empty());
        assert!(!bodies[0].sleeping);
    }

    #[test]
    fn wake_body_wakes_entire_island() {
        let config = SleepConfig::new(0.1, 0.1, 0.1, 0.05, true);
        let mut bodies = vec![resting_body(), resting_body(), resting_body()];
        let edges = vec![IslandEdge::new(0, 1)];
        let mut builder = IslandBuilder::new();

        builder.rebuild_and_evaluate(&mut bodies, &edges, &config, 0.5);
        assert!(bodies.iter().all(|b| b.sleeping));

        assert!(builder.wake_body(&mut bodies, 0));
        assert!(!bodies[0].sleeping);
        assert!(!bodies[1].sleeping);
        assert!(bodies[2].sleeping); // separate island stays asleep

        // Waking an already awake body returns false.
        assert!(!builder.wake_body(&mut bodies, 0));
    }

    #[test]
    fn angular_velocity_above_threshold_keeps_body_awake() {
        let config = SleepConfig::new(0.05, 0.05, 0.2, 0.01, true);
        let mut bodies = vec![BodyMotionState::new_dynamic(
            Vec3::ZERO,
            Vec3::new(0.0, 0.2, 0.0),
        )];
        let mut builder = IslandBuilder::new();

        builder.rebuild_and_evaluate(&mut bodies, &[], &config, 1.0);
        assert!(!bodies[0].sleeping);
    }

    #[test]
    fn should_wake_on_impulse_respects_threshold() {
        let config = SleepConfig::new(0.05, 0.05, 0.5, 0.5, true);
        assert!(!IslandBuilder::should_wake_on_impulse(
            Vec3::new(0.1, 0.0, 0.0),
            &config
        ));
        assert!(IslandBuilder::should_wake_on_impulse(
            Vec3::new(0.5, 0.0, 0.0),
            &config
        ));
        assert!(IslandBuilder::should_wake_on_impulse(
            Vec3::new(f32::INFINITY, 0.0, 0.0),
            &config
        ));
    }

    #[test]
    fn allow_sleep_false_wakes_existing_sleeping_bodies() {
        let mut config = SleepConfig::new(0.1, 0.1, 0.1, 0.01, true);
        let mut bodies = vec![resting_body()];
        let mut builder = IslandBuilder::new();

        builder.rebuild_and_evaluate(&mut bodies, &[], &config, 0.5);
        assert!(bodies[0].sleeping);

        config.allow_sleep = false;
        let events = builder.rebuild_and_evaluate(&mut bodies, &[], &config, 0.5);
        assert_eq!(
            events,
            &[IslandEvent::IslandWoken {
                island: IslandId(0),
                body_count: 1
            }]
        );
        assert!(!bodies[0].sleeping);
    }

    #[test]
    fn serialization_roundtrip() {
        let island = Island {
            id: IslandId(2),
            bodies: vec![1, 4, 7],
            sleeping: true,
            min_sleep_timer: 0.75,
        };
        let json = serde_json::to_string(&island).expect("serialize island");
        let decoded: Island = serde_json::from_str(&json).expect("deserialize island");
        assert_eq!(island, decoded);

        let cfg = SleepConfig::default();
        let cfg_json = serde_json::to_string(&cfg).expect("serialize config");
        let cfg_decoded: SleepConfig = serde_json::from_str(&cfg_json).expect("deserialize config");
        assert_eq!(cfg, cfg_decoded);
    }
}
