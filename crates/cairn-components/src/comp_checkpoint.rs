//! Checkpoint and respawn tracking components.
//!
//! Provides [`CheckpointComponent`] for defining ordered activation volumes with
//! associated spawn transforms, and [`RespawnState`] for managing progression,
//! active spawn selection, backtracking rules, and respawn bookkeeping.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Position and orientation used when spawning or respawning an entity.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpawnTransform {
    /// World-space spawn position.
    pub position: Vec3,
    /// World-space spawn orientation.
    pub rotation: Quat,
}

impl Default for SpawnTransform {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
        }
    }
}

impl SpawnTransform {
    /// Creates a new spawn transform from a position and rotation.
    pub fn new(position: Vec3, rotation: Quat) -> Self {
        Self { position, rotation }
    }

    /// Creates a spawn transform with identity rotation at `position`.
    pub fn from_position(position: Vec3) -> Self {
        Self {
            position,
            rotation: Quat::IDENTITY,
        }
    }

    /// Creates a spawn transform facing a given yaw angle (radians around +Y).
    pub fn from_position_yaw(position: Vec3, yaw_radians: f32) -> Self {
        Self {
            position,
            rotation: Quat::from_rotation_y(yaw_radians),
        }
    }

    /// Returns the forward direction vector (rotated `-Z`).
    pub fn forward(&self) -> Vec3 {
        self.rotation * Vec3::NEG_Z
    }

    /// Returns `true` if both position and rotation contain finite values and
    /// the rotation quaternion is non-zero.
    pub fn is_valid(&self) -> bool {
        self.position.is_finite()
            && self.rotation.is_finite()
            && self.rotation.length_squared() > 1e-6
    }

    /// Linearly interpolates position and spherically interpolates rotation.
    pub fn lerp(&self, other: &Self, t: f32) -> Self {
        let clamped = t.clamp(0.0, 1.0);
        Self {
            position: self.position.lerp(other.position, clamped),
            rotation: self.rotation.slerp(other.rotation, clamped),
        }
    }
}

/// Component describing a single ordered checkpoint volume.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckpointComponent {
    /// Stable unique identifier for this checkpoint.
    pub id: u64,
    /// Optional human-readable label.
    pub name: String,
    /// Progression order (higher values represent later checkpoints).
    pub order: u32,
    /// Transform applied when respawning at this checkpoint.
    pub spawn_transform: SpawnTransform,
    /// Center of the spherical activation volume in world space.
    pub trigger_position: Vec3,
    /// Radius of the spherical activation volume in world units.
    pub activation_radius: f32,
    /// Whether this checkpoint has been activated at least once.
    pub activated: bool,
    /// When `true`, the checkpoint cannot be re-activated after its first trigger.
    pub one_shot: bool,
    /// When `false`, activation checks ignore this checkpoint.
    pub enabled: bool,
    /// When `true`, the checkpoint can only activate if its `order` is strictly
    /// greater than the current active checkpoint order.
    pub requires_strict_order: bool,
    /// Number of times this checkpoint has been activated.
    pub activation_count: u32,
    /// Timestamp (e.g. elapsed simulation seconds) of the most recent activation.
    pub last_activated_time: Option<f64>,
    /// Arbitrary metadata tags for filtering or scripting.
    pub tags: Vec<String>,
}

impl Default for CheckpointComponent {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            order: 0,
            spawn_transform: SpawnTransform::default(),
            trigger_position: Vec3::ZERO,
            activation_radius: 2.0,
            activated: false,
            one_shot: false,
            enabled: true,
            requires_strict_order: false,
            activation_count: 0,
            last_activated_time: None,
            tags: Vec::new(),
        }
    }
}

impl CheckpointComponent {
    /// Creates a new enabled checkpoint whose trigger volume is centered at
    /// `spawn_transform.position`.
    pub fn new(id: u64, order: u32, spawn_transform: SpawnTransform) -> Self {
        Self {
            id,
            order,
            trigger_position: spawn_transform.position,
            spawn_transform,
            ..Self::default()
        }
    }

    /// Sets the display name of the checkpoint.
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// Sets a custom trigger center and activation radius.
    pub fn with_trigger(mut self, position: Vec3, radius: f32) -> Self {
        self.trigger_position = position;
        self.activation_radius = radius.max(0.0);
        self
    }

    /// Sets the spherical activation radius (clamped to `>= 0.0`).
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.activation_radius = radius.max(0.0);
        self
    }

    /// Configures whether the checkpoint is single-use.
    pub fn with_one_shot(mut self, one_shot: bool) -> Self {
        self.one_shot = one_shot;
        self
    }

    /// Configures whether the checkpoint starts enabled.
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Configures whether activation requires strictly higher progression order.
    pub fn with_strict_order(mut self, requires_strict_order: bool) -> Self {
        self.requires_strict_order = requires_strict_order;
        self
    }

    /// Appends a tag to this checkpoint.
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.push(tag.into());
        self
    }

    /// Returns `true` if `point` lies within the spherical trigger volume.
    ///
    /// Returns `false` if the radius is negative/non-finite or either position
    /// contains non-finite components.
    pub fn contains_point(&self, point: Vec3) -> bool {
        if !self.activation_radius.is_finite()
            || self.activation_radius < 0.0
            || !self.trigger_position.is_finite()
            || !point.is_finite()
        {
            return false;
        }
        let dist_sq = self.trigger_position.distance_squared(point);
        dist_sq <= self.activation_radius * self.activation_radius
    }

    /// Returns the Euclidean distance from `point` to the trigger center.
    pub fn distance_to(&self, point: Vec3) -> f32 {
        self.trigger_position.distance(point)
    }

    /// Returns `true` if this checkpoint is structurally valid.
    pub fn is_valid(&self) -> bool {
        self.spawn_transform.is_valid()
            && self.trigger_position.is_finite()
            && self.activation_radius.is_finite()
            && self.activation_radius >= 0.0
    }

    /// Checks whether an entity at `point` can activate this checkpoint given
    /// the current progression order.
    pub fn can_activate(&self, point: Vec3, current_order: Option<u32>) -> bool {
        if !self.enabled {
            return false;
        }
        if self.one_shot && self.activated {
            return false;
        }
        if self.requires_strict_order {
            if let Some(current) = current_order {
                if self.order <= current {
                    return false;
                }
            }
        }
        self.contains_point(point)
    }

    /// Attempts to mark this checkpoint as activated.
    ///
    /// Returns `false` if the checkpoint is disabled or is a one-shot checkpoint
    /// that has already been activated.
    pub fn activate(&mut self, time: Option<f64>) -> bool {
        if !self.enabled || (self.one_shot && self.activated) {
            return false;
        }
        self.activated = true;
        self.activation_count = self.activation_count.saturating_add(1);
        self.last_activated_time = time;
        true
    }

    /// Clears activation history for this checkpoint without changing its config.
    pub fn reset(&mut self) {
        self.activated = false;
        self.activation_count = 0;
        self.last_activated_time = None;
    }

    /// Returns `true` if the checkpoint carries the specified tag.
    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.iter().any(|t| t == tag)
    }
}

/// Manages an ordered collection of checkpoints and the active respawn state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RespawnState {
    /// Fallback spawn transform used before any checkpoint is activated.
    pub default_spawn: SpawnTransform,
    /// ID of the currently active checkpoint, if any.
    pub active_checkpoint_id: Option<u64>,
    /// Progression order of the currently active checkpoint, if any.
    pub active_order: Option<u32>,
    /// Effective transform used on the next respawn.
    pub active_spawn: SpawnTransform,
    /// Checkpoints kept sorted in ascending `(order, id)` order.
    checkpoints: Vec<CheckpointComponent>,
    /// When `false`, activating an earlier checkpoint will not move the active
    /// spawn backward.
    pub allow_backtracking: bool,
    /// Total number of respawns executed since creation or last reset.
    pub respawn_count: u32,
    /// Timestamp of the most recent respawn.
    pub last_respawn_time: Option<f64>,
}

impl Default for RespawnState {
    fn default() -> Self {
        Self::new(SpawnTransform::default())
    }
}

impl RespawnState {
    /// Creates a new respawn state with the given fallback spawn transform.
    pub fn new(default_spawn: SpawnTransform) -> Self {
        Self {
            default_spawn,
            active_checkpoint_id: None,
            active_order: None,
            active_spawn: default_spawn,
            checkpoints: Vec::new(),
            allow_backtracking: false,
            respawn_count: 0,
            last_respawn_time: None,
        }
    }

    /// Inserts or replaces a checkpoint (matched by `id`) while keeping the list
    /// sorted by ascending `(order, id)`.
    pub fn add_checkpoint(&mut self, checkpoint: CheckpointComponent) {
        if let Some(existing) = self.checkpoints.iter_mut().find(|c| c.id == checkpoint.id) {
            *existing = checkpoint;
        } else {
            self.checkpoints.push(checkpoint);
        }
        self.sort_checkpoints();
    }

    /// Removes the checkpoint with the given `id`, returning it if present.
    ///
    /// If the removed checkpoint was active, the state falls back to the
    /// highest-order remaining activated checkpoint, or `default_spawn` if none.
    pub fn remove_checkpoint(&mut self, id: u64) -> Option<CheckpointComponent> {
        let idx = self.checkpoints.iter().position(|c| c.id == id)?;
        let removed = self.checkpoints.remove(idx);
        if self.active_checkpoint_id == Some(id) {
            self.recompute_active_from_activated();
        }
        Some(removed)
    }

    /// Returns an immutable slice of all checkpoints ordered by `(order, id)`.
    pub fn checkpoints(&self) -> &[CheckpointComponent] {
        &self.checkpoints
    }

    /// Looks up a checkpoint by ID.
    pub fn get(&self, id: u64) -> Option<&CheckpointComponent> {
        self.checkpoints.iter().find(|c| c.id == id)
    }

    /// Looks up a mutable reference to a checkpoint by ID.
    pub fn get_mut(&mut self, id: u64) -> Option<&mut CheckpointComponent> {
        self.checkpoints.iter_mut().find(|c| c.id == id)
    }

    /// Returns the currently active checkpoint, if one is set and still exists.
    pub fn active_checkpoint(&self) -> Option<&CheckpointComponent> {
        let id = self.active_checkpoint_id?;
        self.get(id)
    }

    /// Returns the transform where an entity will respawn.
    pub fn active_spawn_transform(&self) -> SpawnTransform {
        self.active_spawn
    }

    /// Checks all checkpoints against `entity_position` and activates the best
    /// eligible match.
    ///
    /// When multiple checkpoints overlap `entity_position`, the candidate with
    /// the highest `order` wins; ties break by shortest distance to the trigger
    /// center, then lowest `id`.
    ///
    /// Returns `Some(checkpoint_id)` when a checkpoint is activated and becomes
    /// active, or `None` if no checkpoint triggered a state change.
    pub fn update(&mut self, entity_position: Vec3, time: Option<f64>) -> Option<u64> {
        let current_order = self.active_order;
        let allow_backtracking = self.allow_backtracking;

        let mut best_index: Option<usize> = None;
        let mut best_key: Option<(u32, f32, u64)> = None;

        for (idx, cp) in self.checkpoints.iter().enumerate() {
            if !cp.can_activate(entity_position, current_order) {
                continue;
            }
            if !allow_backtracking {
                if let Some(curr) = current_order {
                    if cp.order < curr {
                        continue;
                    }
                }
            }
            if self.active_checkpoint_id == Some(cp.id) && cp.activated && !cp.one_shot {
                // Already the active checkpoint; avoid noisy re-triggering on every frame.
                continue;
            }
            let dist_sq = cp.trigger_position.distance_squared(entity_position);
            let candidate_is_better = match best_key {
                None => true,
                Some((best_order, best_dist_sq, best_id)) => {
                    cp.order > best_order
                        || (cp.order == best_order
                            && (dist_sq < best_dist_sq
                                || ((dist_sq - best_dist_sq).abs() <= f32::EPSILON
                                    && cp.id < best_id)))
                }
            };
            if candidate_is_better {
                best_index = Some(idx);
                best_key = Some((cp.order, dist_sq, cp.id));
            }
        }

        let idx = best_index?;
        let cp = &mut self.checkpoints[idx];
        if !cp.activate(time) {
            return None;
        }
        let id = cp.id;
        self.active_checkpoint_id = Some(id);
        self.active_order = Some(cp.order);
        self.active_spawn = cp.spawn_transform;
        Some(id)
    }

    /// Manually activates a checkpoint by ID without checking its trigger volume.
    ///
    /// Respects `enabled`, `one_shot`, `requires_strict_order`, and
    /// `allow_backtracking`. Returns `true` if the checkpoint was activated.
    pub fn try_activate_by_id(&mut self, id: u64, time: Option<f64>) -> bool {
        let current_order = self.active_order;
        let allow_backtracking = self.allow_backtracking;
        let Some(cp) = self.checkpoints.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        if !allow_backtracking {
            if let Some(curr) = current_order {
                if cp.order < curr {
                    return false;
                }
            }
        }
        if cp.requires_strict_order {
            if let Some(curr) = current_order {
                if cp.order <= curr {
                    return false;
                }
            }
        }
        if !cp.activate(time) {
            return false;
        }
        self.active_checkpoint_id = Some(cp.id);
        self.active_order = Some(cp.order);
        self.active_spawn = cp.spawn_transform;
        true
    }

    /// Records a respawn event and returns the active spawn transform.
    pub fn respawn(&mut self, time: Option<f64>) -> SpawnTransform {
        self.respawn_count = self.respawn_count.saturating_add(1);
        self.last_respawn_time = time;
        self.active_spawn
    }

    /// Overrides the active spawn transform without changing `active_checkpoint_id`.
    pub fn set_active_spawn_override(&mut self, transform: SpawnTransform) {
        self.active_spawn = transform;
    }

    /// Forces the active checkpoint to a specific existing checkpoint ID,
    /// marking it activated if it wasn't already.
    ///
    /// Returns `false` if no checkpoint with `id` exists.
    pub fn reset_to_checkpoint(&mut self, id: u64) -> bool {
        let Some(cp) = self.checkpoints.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        cp.activated = true;
        self.active_checkpoint_id = Some(cp.id);
        self.active_order = Some(cp.order);
        self.active_spawn = cp.spawn_transform;
        true
    }

    /// Returns the number of checkpoints that have been activated.
    pub fn activated_count(&self) -> usize {
        self.checkpoints.iter().filter(|c| c.activated).count()
    }

    /// Returns progression as a fraction in `[0.0, 1.0]`.
    pub fn progress_fraction(&self) -> f32 {
        if self.checkpoints.is_empty() {
            return 0.0;
        }
        self.activated_count() as f32 / self.checkpoints.len() as f32
    }

    /// Returns the first enabled checkpoint in progression order that has not
    /// been activated yet.
    pub fn next_unactivated(&self) -> Option<&CheckpointComponent> {
        self.checkpoints.iter().find(|c| c.enabled && !c.activated)
    }

    /// Resets all checkpoints and respawn bookkeeping back to the initial state.
    pub fn reset_progress(&mut self) {
        for cp in &mut self.checkpoints {
            cp.reset();
        }
        self.active_checkpoint_id = None;
        self.active_order = None;
        self.active_spawn = self.default_spawn;
        self.respawn_count = 0;
        self.last_respawn_time = None;
    }

    /// Serializes this respawn state to a JSON string.
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }

    /// Deserializes a respawn state from a JSON string.
    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }

    fn sort_checkpoints(&mut self) {
        self.checkpoints.sort_by_key(|c| (c.order, c.id));
    }

    fn recompute_active_from_activated(&mut self) {
        if let Some(best) = self
            .checkpoints
            .iter()
            .filter(|c| c.activated)
            .max_by_key(|c| (c.order, c.id))
        {
            self.active_checkpoint_id = Some(best.id);
            self.active_order = Some(best.order);
            self.active_spawn = best.spawn_transform;
        } else {
            self.active_checkpoint_id = None;
            self.active_order = None;
            self.active_spawn = self.default_spawn;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawn_at(x: f32, y: f32, z: f32) -> SpawnTransform {
        SpawnTransform::from_position(Vec3::new(x, y, z))
    }

    #[test]
    fn spawn_transform_helpers_and_validation() {
        let a = SpawnTransform::from_position_yaw(Vec3::ZERO, 0.0);
        assert!(a.is_valid());
        assert!((a.forward() - Vec3::NEG_Z).length() < 1e-5);

        let b = SpawnTransform::from_position_yaw(
            Vec3::new(10.0, 0.0, 0.0),
            std::f32::consts::FRAC_PI_2,
        );
        let mid = a.lerp(&b, 0.5);
        assert!((mid.position - Vec3::new(5.0, 0.0, 0.0)).length() < 1e-5);

        let clamped_low = a.lerp(&b, -1.0);
        assert!((clamped_low.position - a.position).length() < 1e-5);

        let invalid = SpawnTransform::new(Vec3::splat(f32::NAN), Quat::IDENTITY);
        assert!(!invalid.is_valid());

        let zero_quat = SpawnTransform::new(Vec3::ZERO, Quat::from_xyzw(0.0, 0.0, 0.0, 0.0));
        assert!(!zero_quat.is_valid());
    }

    #[test]
    fn checkpoint_radius_and_edge_cases() {
        let cp = CheckpointComponent::new(1, 0, spawn_at(0.0, 0.0, 0.0))
            .with_name("Start")
            .with_radius(3.0)
            .with_tag("intro");

        assert!(cp.is_valid());
        assert!(cp.has_tag("intro"));
        assert!(!cp.has_tag("boss"));
        assert!(cp.contains_point(Vec3::new(3.0, 0.0, 0.0)));
        assert!(!cp.contains_point(Vec3::new(3.01, 0.0, 0.0)));
        assert!(!cp.contains_point(Vec3::new(f32::NAN, 0.0, 0.0)));

        let mut bad_radius = cp.clone();
        bad_radius.activation_radius = -1.0;
        assert!(!bad_radius.is_valid());
        assert!(!bad_radius.contains_point(Vec3::ZERO));

        bad_radius.activation_radius = f32::INFINITY;
        assert!(!bad_radius.is_valid());
        assert!(!bad_radius.contains_point(Vec3::ZERO));

        // Zero radius matches only exact center.
        let zero = cp.with_radius(0.0);
        assert!(zero.contains_point(Vec3::ZERO));
        assert!(!zero.contains_point(Vec3::new(0.001, 0.0, 0.0)));
    }

    #[test]
    fn checkpoint_one_shot_disabled_and_strict_order() {
        let mut cp = CheckpointComponent::new(7, 2, spawn_at(5.0, 0.0, 0.0))
            .with_radius(2.0)
            .with_one_shot(true)
            .with_strict_order(true);

        // Strict order denies same or higher current order.
        assert!(cp.can_activate(Vec3::new(5.0, 0.0, 0.0), None));
        assert!(cp.can_activate(Vec3::new(5.0, 0.0, 0.0), Some(1)));
        assert!(!cp.can_activate(Vec3::new(5.0, 0.0, 0.0), Some(2)));
        assert!(!cp.can_activate(Vec3::new(5.0, 0.0, 0.0), Some(3)));

        assert!(cp.activate(Some(12.5)));
        assert!(cp.activated);
        assert_eq!(cp.activation_count, 1);
        assert_eq!(cp.last_activated_time, Some(12.5));

        // One-shot prevents second activation.
        assert!(!cp.activate(Some(15.0)));
        assert!(!cp.can_activate(Vec3::new(5.0, 0.0, 0.0), None));

        // Reset re-enables activation.
        cp.reset();
        assert!(!cp.activated);
        assert_eq!(cp.activation_count, 0);
        assert_eq!(cp.last_activated_time, None);

        cp.enabled = false;
        assert!(!cp.can_activate(Vec3::new(5.0, 0.0, 0.0), None));
        assert!(!cp.activate(Some(20.0)));
    }

    #[test]
    fn respawn_state_orders_and_tracks_progression() {
        let default_spawn = spawn_at(-5.0, 0.0, 0.0);
        let mut state = RespawnState::new(default_spawn);

        // Add out of order; state should keep them sorted by (order, id).
        state.add_checkpoint(
            CheckpointComponent::new(20, 2, spawn_at(20.0, 0.0, 0.0)).with_radius(2.0),
        );
        state.add_checkpoint(
            CheckpointComponent::new(10, 1, spawn_at(10.0, 0.0, 0.0)).with_radius(2.0),
        );
        let ids: Vec<u64> = state.checkpoints().iter().map(|c| c.id).collect();
        assert_eq!(ids, vec![10, 20]);

        assert_eq!(state.active_spawn_transform(), default_spawn);
        assert_eq!(state.progress_fraction(), 0.0);
        assert_eq!(state.next_unactivated().map(|c| c.id), Some(10));

        // Move into checkpoint 10.
        assert_eq!(state.update(Vec3::new(10.5, 0.0, 0.0), Some(1.0)), Some(10));
        assert_eq!(state.active_checkpoint_id, Some(10));
        assert_eq!(state.active_order, Some(1));
        assert_eq!(state.active_spawn_transform(), spawn_at(10.0, 0.0, 0.0));
        assert!((state.progress_fraction() - 0.5).abs() < 1e-6);

        // Staying inside the active checkpoint does not re-trigger every tick.
        assert_eq!(state.update(Vec3::new(10.0, 0.0, 0.0), Some(2.0)), None);

        // Move into checkpoint 20.
        assert_eq!(state.update(Vec3::new(20.0, 0.0, 0.0), Some(5.0)), Some(20));
        assert_eq!(state.active_checkpoint_id, Some(20));
        assert_eq!(state.progress_fraction(), 1.0);
        assert!(state.next_unactivated().is_none());

        // Backtracking disabled by default: revisiting checkpoint 10 does not regress spawn.
        assert_eq!(state.update(Vec3::new(10.0, 0.0, 0.0), Some(6.0)), None);
        assert_eq!(state.active_checkpoint_id, Some(20));

        // Enable backtracking: revisiting checkpoint 10 now updates active spawn.
        state.allow_backtracking = true;
        assert_eq!(state.update(Vec3::new(10.0, 0.0, 0.0), Some(7.0)), Some(10));
        assert_eq!(state.active_checkpoint_id, Some(10));
        assert_eq!(state.active_spawn_transform(), spawn_at(10.0, 0.0, 0.0));

        let respawned = state.respawn(Some(8.0));
        assert_eq!(respawned, spawn_at(10.0, 0.0, 0.0));
        assert_eq!(state.respawn_count, 1);
        assert_eq!(state.last_respawn_time, Some(8.0));
    }

    #[test]
    fn overlapping_checkpoints_pick_highest_order_then_closest() {
        let mut state = RespawnState::default();
        state.add_checkpoint(
            CheckpointComponent::new(1, 1, spawn_at(0.0, 0.0, 0.0)).with_radius(5.0),
        );
        state.add_checkpoint(
            CheckpointComponent::new(2, 2, spawn_at(2.0, 0.0, 0.0)).with_radius(5.0),
        );
        state.add_checkpoint(
            CheckpointComponent::new(3, 2, spawn_at(0.5, 0.0, 0.0)).with_radius(5.0),
        );

        // At origin, order 2 beats order 1, and id 3 is closer than id 2.
        assert_eq!(state.update(Vec3::ZERO, Some(1.0)), Some(3));
        assert_eq!(state.active_checkpoint_id, Some(3));
    }

    #[test]
    fn remove_active_checkpoint_falls_back_cleanly() {
        let default_spawn = spawn_at(-1.0, 0.0, 0.0);
        let mut state = RespawnState::new(default_spawn);
        state.add_checkpoint(
            CheckpointComponent::new(1, 1, spawn_at(1.0, 0.0, 0.0)).with_radius(1.0),
        );
        state.add_checkpoint(
            CheckpointComponent::new(2, 2, spawn_at(2.0, 0.0, 0.0)).with_radius(1.0),
        );

        assert!(state.try_activate_by_id(1, Some(1.0)));
        assert!(state.try_activate_by_id(2, Some(2.0)));

        // Removing active id 2 falls back to activated id 1.
        let removed = state.remove_checkpoint(2).expect("checkpoint 2 exists");
        assert_eq!(removed.id, 2);
        assert_eq!(state.active_checkpoint_id, Some(1));
        assert_eq!(state.active_spawn_transform(), spawn_at(1.0, 0.0, 0.0));

        // Removing remaining active id 1 falls back to default_spawn.
        assert!(state.remove_checkpoint(1).is_some());
        assert_eq!(state.active_checkpoint_id, None);
        assert_eq!(state.active_order, None);
        assert_eq!(state.active_spawn_transform(), default_spawn);
    }

    #[test]
    fn reset_and_json_roundtrip() {
        let mut state = RespawnState::new(spawn_at(0.0, 1.0, 0.0));
        state.add_checkpoint(
            CheckpointComponent::new(100, 1, spawn_at(10.0, 1.0, 0.0))
                .with_name("Gate")
                .with_trigger(Vec3::new(10.0, 1.0, 0.0), 3.0)
                .with_one_shot(true),
        );
        assert!(state.try_activate_by_id(100, Some(3.5)));
        let _ = state.respawn(Some(4.0));

        let json = state.to_json().expect("serialize RespawnState");
        let restored = RespawnState::from_json(&json).expect("deserialize RespawnState");
        assert_eq!(restored, state);

        let mut reset_state = restored;
        reset_state.reset_progress();
        assert_eq!(reset_state.active_checkpoint_id, None);
        assert_eq!(reset_state.active_order, None);
        assert_eq!(reset_state.respawn_count, 0);
        assert_eq!(reset_state.last_respawn_time, None);
        assert_eq!(reset_state.activated_count(), 0);
        assert_eq!(
            reset_state.active_spawn_transform(),
            spawn_at(0.0, 1.0, 0.0)
        );

        assert!(reset_state.reset_to_checkpoint(100));
        assert_eq!(reset_state.active_checkpoint_id, Some(100));
        assert!(!reset_state.reset_to_checkpoint(999));
    }

    #[test]
    fn replace_checkpoint_and_spawn_override() {
        let mut state = RespawnState::default();
        state.add_checkpoint(
            CheckpointComponent::new(1, 5, spawn_at(5.0, 0.0, 0.0)).with_name("Old"),
        );
        state.add_checkpoint(
            CheckpointComponent::new(1, 1, spawn_at(1.0, 0.0, 0.0)).with_name("New"),
        );
        assert_eq!(state.checkpoints().len(), 1);
        assert_eq!(state.get(1).unwrap().name, "New");
        assert_eq!(state.get(1).unwrap().order, 1);

        let custom = spawn_at(42.0, 3.0, -7.0);
        state.set_active_spawn_override(custom);
        assert_eq!(state.active_spawn_transform(), custom);
        assert_eq!(state.active_checkpoint_id, None);
    }
}
