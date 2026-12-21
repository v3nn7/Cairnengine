//! Trigger volume component for spatial overlap queries and occupancy events.
//!
//! Provides [`TriggerVolumeComponent`] supporting box, sphere, and capsule
//! shapes with layer-mask filtering, deterministic enter/stay/exit occupancy
//! diffing, and optional one-shot firing.

use std::collections::BTreeSet;

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Geometric shape of a trigger volume in its local coordinate space.
///
/// All shapes are centered at the volume's local origin (`offset` from the
/// owning entity's world position) and oriented by the owning entity's
/// rotation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum TriggerShape {
    /// Axis-aligned box in local space defined by positive half-extents.
    Box {
        /// Half-size along the local X, Y, and Z axes.
        half_extents: Vec3,
    },
    /// Sphere defined by its radius.
    Sphere {
        /// Radius of the sphere.
        radius: f32,
    },
    /// Capsule aligned along the local Y axis.
    ///
    /// Total height is `2.0 * (half_height + radius)`.
    Capsule {
        /// Radius of the cylindrical body and hemispherical end caps.
        radius: f32,
        /// Half-length of the inner cylindrical segment along local Y.
        half_height: f32,
    },
}

impl Default for TriggerShape {
    fn default() -> Self {
        Self::Box {
            half_extents: Vec3::splat(0.5),
        }
    }
}

impl TriggerShape {
    /// Returns `true` if `local_point` lies inside or on the boundary of this shape.
    ///
    /// Non-finite coordinates return `false`. Negative dimensions are clamped to `0.0`.
    #[must_use]
    pub fn contains_point(&self, local_point: Vec3) -> bool {
        if !local_point.is_finite() {
            return false;
        }

        match *self {
            Self::Box { half_extents } => {
                if !half_extents.is_finite() {
                    return false;
                }
                let extents = half_extents.max(Vec3::ZERO);
                local_point.x.abs() <= extents.x
                    && local_point.y.abs() <= extents.y
                    && local_point.z.abs() <= extents.z
            }
            Self::Sphere { radius } => {
                if !radius.is_finite() {
                    return false;
                }
                let r = radius.max(0.0);
                local_point.length_squared() <= r * r
            }
            Self::Capsule {
                radius,
                half_height,
            } => {
                if !radius.is_finite() || !half_height.is_finite() {
                    return false;
                }
                let r = radius.max(0.0);
                let hh = half_height.max(0.0);
                let closest_y = local_point.y.clamp(-hh, hh);
                let closest = Vec3::new(0.0, closest_y, 0.0);
                (local_point - closest).length_squared() <= r * r
            }
        }
    }

    /// Returns `true` if `point` in world space lies inside this shape positioned
    /// at `center` with orientation `rotation`.
    #[must_use]
    pub fn contains_world_point(&self, point: Vec3, center: Vec3, rotation: Quat) -> bool {
        if !point.is_finite() || !center.is_finite() {
            return false;
        }
        let rot = safe_normalize_quat(rotation);
        let local_point = rot.inverse() * (point - center);
        self.contains_point(local_point)
    }

    /// Returns a conservative bounding-sphere radius around the shape's local origin.
    #[must_use]
    pub fn bounding_radius(&self) -> f32 {
        match *self {
            Self::Box { half_extents } => {
                if !half_extents.is_finite() {
                    return 0.0;
                }
                half_extents.max(Vec3::ZERO).length()
            }
            Self::Sphere { radius } => {
                if !radius.is_finite() {
                    0.0
                } else {
                    radius.max(0.0)
                }
            }
            Self::Capsule {
                radius,
                half_height,
            } => {
                if !radius.is_finite() || !half_height.is_finite() {
                    0.0
                } else {
                    radius.max(0.0) + half_height.max(0.0)
                }
            }
        }
    }
}

/// Snapshot of an entity tested against a [`TriggerVolumeComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TriggerCandidate {
    /// Unique entity identifier.
    pub entity_id: u64,
    /// Candidate world-space position.
    pub position: Vec3,
    /// Layer bitmask advertised by the candidate.
    pub layer_mask: u32,
}

impl TriggerCandidate {
    /// Creates a new trigger candidate snapshot.
    #[must_use]
    pub const fn new(entity_id: u64, position: Vec3, layer_mask: u32) -> Self {
        Self {
            entity_id,
            position,
            layer_mask,
        }
    }
}

/// Lifecycle transition kind for an entity interacting with a trigger volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TriggerEventKind {
    /// Entity entered the trigger volume during this update.
    Enter,
    /// Entity remained inside the trigger volume from the previous update.
    Stay,
    /// Entity left the trigger volume (or was filtered/disabled out).
    Exit,
}

/// Single occupancy event emitted by a trigger volume update.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TriggerEvent {
    /// Entity identifier associated with the transition.
    pub entity_id: u64,
    /// Transition kind.
    pub kind: TriggerEventKind,
}

/// Deterministic occupancy diff produced by [`TriggerVolumeComponent::update`].
///
/// Entity IDs within each list are sorted in ascending order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerOccupancyDiff {
    /// Entities that newly entered the volume.
    pub entered: Vec<u64>,
    /// Entities that remained inside the volume.
    pub stayed: Vec<u64>,
    /// Entities that exited the volume.
    pub exited: Vec<u64>,
}

impl TriggerOccupancyDiff {
    /// Returns `true` if no enter, stay, or exit transitions occurred.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entered.is_empty() && self.stayed.is_empty() && self.exited.is_empty()
    }

    /// Returns the total number of transitions across enter, stay, and exit.
    #[must_use]
    pub fn total_events(&self) -> usize {
        self.entered.len() + self.stayed.len() + self.exited.len()
    }

    /// Flattens this diff into a flat list of [`TriggerEvent`] values ordered
    /// as `Enter`, then `Stay`, then `Exit`.
    #[must_use]
    pub fn into_events(self) -> Vec<TriggerEvent> {
        let mut events = Vec::with_capacity(self.total_events());
        for entity_id in self.entered {
            events.push(TriggerEvent {
                entity_id,
                kind: TriggerEventKind::Enter,
            });
        }
        for entity_id in self.stayed {
            events.push(TriggerEvent {
                entity_id,
                kind: TriggerEventKind::Stay,
            });
        }
        for entity_id in self.exited {
            events.push(TriggerEvent {
                entity_id,
                kind: TriggerEventKind::Exit,
            });
        }
        events
    }
}

/// Spatial trigger volume component with layer filtering, enter/stay/exit
/// occupancy diffing, and optional one-shot firing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriggerVolumeComponent {
    /// Volume shape in local space.
    pub shape: TriggerShape,
    /// Local offset from the owning entity's world origin.
    pub offset: Vec3,
    /// Bitmask of candidate layers accepted by this trigger.
    ///
    /// A candidate passes the filter when `(candidate.layer_mask & self.layer_mask) != 0`.
    pub layer_mask: u32,
    /// When `false`, the trigger rejects all candidates and exits existing occupants.
    pub enabled: bool,
    /// When `true`, the trigger fires on the first update with an enter event and
    /// ignores subsequent updates until [`Self::reset`] is called.
    pub one_shot: bool,
    /// Whether a one-shot trigger has already fired.
    pub triggered: bool,
    /// Damage dealt per second to a player standing inside this volume.
    /// `0.0` means the volume only reports overlap.
    #[serde(default)]
    pub damage_per_second: f32,
    occupants: BTreeSet<u64>,
    enter_count: u64,
}

impl Default for TriggerVolumeComponent {
    fn default() -> Self {
        Self {
            shape: TriggerShape::default(),
            offset: Vec3::ZERO,
            layer_mask: u32::MAX,
            enabled: true,
            one_shot: false,
            triggered: false,
            damage_per_second: 0.0,
            occupants: BTreeSet::new(),
            enter_count: 0,
        }
    }
}

impl TriggerVolumeComponent {
    /// Creates a new enabled trigger volume with the given `shape`.
    #[must_use]
    pub fn new(shape: TriggerShape) -> Self {
        Self {
            shape,
            ..Self::default()
        }
    }

    /// Sets the local-space center offset.
    #[must_use]
    pub fn with_offset(mut self, offset: Vec3) -> Self {
        self.offset = offset;
        self
    }

    /// Sets the accepted candidate layer bitmask.
    #[must_use]
    pub fn with_layer_mask(mut self, layer_mask: u32) -> Self {
        self.layer_mask = layer_mask;
        self
    }

    /// Enables or disables one-shot mode.
    #[must_use]
    pub fn with_one_shot(mut self, one_shot: bool) -> Self {
        self.one_shot = one_shot;
        self
    }

    /// Sets whether the trigger is active.
    #[must_use]
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Returns the world-space center of this trigger volume given the owner's transform.
    #[must_use]
    pub fn world_center(&self, origin: Vec3, rotation: Quat) -> Vec3 {
        origin + safe_normalize_quat(rotation) * self.offset
    }

    /// Returns `true` if `candidate_mask` shares at least one set bit with `self.layer_mask`.
    #[must_use]
    pub const fn matches_layer(&self, candidate_mask: u32) -> bool {
        (self.layer_mask & candidate_mask) != 0
    }

    /// Tests whether a world-space `point` lies inside this trigger volume.
    #[must_use]
    pub fn contains_point(&self, point: Vec3, origin: Vec3, rotation: Quat) -> bool {
        let center = self.world_center(origin, rotation);
        self.shape.contains_world_point(point, center, rotation)
    }

    /// Returns `true` if `entity_id` is currently recorded as occupying this volume.
    #[must_use]
    pub fn is_occupant(&self, entity_id: u64) -> bool {
        self.occupants.contains(&entity_id)
    }

    /// Returns the number of entities currently occupying this volume.
    #[must_use]
    pub fn occupant_count(&self) -> usize {
        self.occupants.len()
    }

    /// Iterates over current occupant entity IDs in ascending order.
    pub fn occupants(&self) -> impl Iterator<Item = u64> + '_ {
        self.occupants.iter().copied()
    }

    /// Returns `true` if this trigger is in one-shot mode and has already fired.
    #[must_use]
    pub const fn is_spent(&self) -> bool {
        self.one_shot && self.triggered
    }

    /// Returns the cumulative number of enter events emitted by this trigger.
    #[must_use]
    pub const fn enter_count(&self) -> u64 {
        self.enter_count
    }

    /// Evaluates `candidates` against this trigger volume and returns the
    /// resulting enter/stay/exit occupancy diff.
    ///
    /// Duplicate entity IDs in `candidates` are deduplicated.
    pub fn update(
        &mut self,
        origin: Vec3,
        rotation: Quat,
        candidates: &[TriggerCandidate],
    ) -> TriggerOccupancyDiff {
        if !self.enabled {
            return self.exit_all();
        }
        if self.is_spent() {
            return TriggerOccupancyDiff::default();
        }

        let rot = safe_normalize_quat(rotation);
        let center = origin + rot * self.offset;
        let mut next = BTreeSet::new();

        for candidate in candidates {
            if self.matches_layer(candidate.layer_mask)
                && self
                    .shape
                    .contains_world_point(candidate.position, center, rot)
            {
                next.insert(candidate.entity_id);
            }
        }

        self.apply_next_occupants(next)
    }

    /// Updates occupancy directly from an iterator of pre-filtered entity IDs
    /// known to overlap this volume.
    pub fn update_ids(
        &mut self,
        inside_ids: impl IntoIterator<Item = u64>,
    ) -> TriggerOccupancyDiff {
        if !self.enabled {
            return self.exit_all();
        }
        if self.is_spent() {
            return TriggerOccupancyDiff::default();
        }

        let next: BTreeSet<u64> = inside_ids.into_iter().collect();
        self.apply_next_occupants(next)
    }

    /// Resets a one-shot trigger and clears all tracked occupants, returning the
    /// removed occupant IDs in ascending order.
    pub fn reset(&mut self) -> Vec<u64> {
        self.triggered = false;
        self.clear_occupants()
    }

    /// Clears all tracked occupants without changing `triggered`, returning the
    /// removed occupant IDs in ascending order.
    pub fn clear_occupants(&mut self) -> Vec<u64> {
        let removed: Vec<u64> = self.occupants.iter().copied().collect();
        self.occupants.clear();
        removed
    }

    fn exit_all(&mut self) -> TriggerOccupancyDiff {
        let exited = self.clear_occupants();
        TriggerOccupancyDiff {
            entered: Vec::new(),
            stayed: Vec::new(),
            exited,
        }
    }

    fn apply_next_occupants(&mut self, next: BTreeSet<u64>) -> TriggerOccupancyDiff {
        let mut entered = Vec::new();
        let mut stayed = Vec::new();
        let mut exited = Vec::new();

        for &id in &next {
            if self.occupants.contains(&id) {
                stayed.push(id);
            } else {
                entered.push(id);
            }
        }

        for &id in &self.occupants {
            if !next.contains(&id) {
                exited.push(id);
            }
        }

        self.occupants = next;
        self.enter_count = self.enter_count.saturating_add(entered.len() as u64);

        if self.one_shot && !entered.is_empty() {
            self.triggered = true;
        }

        TriggerOccupancyDiff {
            entered,
            stayed,
            exited,
        }
    }
}

fn safe_normalize_quat(q: Quat) -> Quat {
    if q.is_finite() && q.length_squared() > f32::EPSILON {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    const LAYER_PLAYER: u32 = 1 << 0;
    const LAYER_ENEMY: u32 = 1 << 1;
    const LAYER_PROJECTILE: u32 = 1 << 2;

    #[test]
    fn default_values_and_builders() {
        let trigger = TriggerVolumeComponent::default();
        assert_eq!(
            trigger.shape,
            TriggerShape::Box {
                half_extents: Vec3::splat(0.5)
            }
        );
        assert_eq!(trigger.offset, Vec3::ZERO);
        assert_eq!(trigger.layer_mask, u32::MAX);
        assert!(trigger.enabled);
        assert!(!trigger.one_shot);
        assert!(!trigger.triggered);
        assert_eq!(trigger.occupant_count(), 0);
        assert_eq!(trigger.enter_count(), 0);

        let configured = TriggerVolumeComponent::new(TriggerShape::Sphere { radius: 3.0 })
            .with_offset(Vec3::new(1.0, 2.0, 0.0))
            .with_layer_mask(LAYER_PLAYER | LAYER_ENEMY)
            .with_one_shot(true)
            .with_enabled(false);
        assert_eq!(configured.offset, Vec3::new(1.0, 2.0, 0.0));
        assert_eq!(configured.layer_mask, LAYER_PLAYER | LAYER_ENEMY);
        assert!(configured.one_shot);
        assert!(!configured.enabled);
    }

    #[test]
    fn box_containment_offset_and_rotation() {
        let shape = TriggerShape::Box {
            half_extents: Vec3::new(2.0, 1.0, 0.5),
        };
        assert!(shape.contains_point(Vec3::ZERO));
        assert!(shape.contains_point(Vec3::new(2.0, 1.0, 0.5)));
        assert!(!shape.contains_point(Vec3::new(2.01, 0.0, 0.0)));
        assert!(!shape.contains_point(Vec3::new(0.0, -1.01, 0.0)));

        // Rotate 90 degrees around Y so local X becomes world -Z.
        let rot = Quat::from_rotation_y(FRAC_PI_2);
        let trigger = TriggerVolumeComponent::new(shape).with_offset(Vec3::new(1.0, 0.0, 0.0));
        let origin = Vec3::new(10.0, 0.0, 10.0);
        let center = trigger.world_center(origin, rot);
        assert!((center - Vec3::new(10.0, 0.0, 9.0)).length() < 1e-4);

        // Along world Z from center, half-extent is 2.0.
        assert!(trigger.contains_point(center + Vec3::new(0.0, 0.0, 1.9), origin, rot));
        // Along world X from center, half-extent is 0.5.
        assert!(!trigger.contains_point(center + Vec3::new(1.0, 0.0, 0.0), origin, rot));
    }

    #[test]
    fn sphere_containment_and_negative_radius_clamped() {
        let sphere = TriggerShape::Sphere { radius: 2.0 };
        assert!(sphere.contains_point(Vec3::ZERO));
        assert!(sphere.contains_point(Vec3::new(2.0, 0.0, 0.0)));
        assert!(!sphere.contains_point(Vec3::new(2.0, 0.1, 0.0)));
        assert!((sphere.bounding_radius() - 2.0).abs() < 1e-6);

        let degenerate = TriggerShape::Sphere { radius: -5.0 };
        assert!(degenerate.contains_point(Vec3::ZERO));
        assert!(!degenerate.contains_point(Vec3::new(0.01, 0.0, 0.0)));
        assert_eq!(degenerate.bounding_radius(), 0.0);
    }

    #[test]
    fn capsule_containment_cylinder_and_caps() {
        let capsule = TriggerShape::Capsule {
            radius: 1.0,
            half_height: 2.0,
        };
        // Total height is 2 * (2 + 1) = 6, so Y spans [-3, 3].
        assert!(capsule.contains_point(Vec3::new(0.9, 0.0, 0.0)));
        assert!(capsule.contains_point(Vec3::new(0.0, 3.0, 0.0)));
        assert!(capsule.contains_point(Vec3::new(0.0, -3.0, 0.0)));
        assert!(!capsule.contains_point(Vec3::new(0.0, 3.01, 0.0)));
        assert!(!capsule.contains_point(Vec3::new(0.8, 2.8, 0.0))); // outside cap sphere
        assert!((capsule.bounding_radius() - 3.0).abs() < 1e-6);

        // Rotate 90 degrees around Z so capsule lies along X.
        let rot = Quat::from_rotation_z(FRAC_PI_2);
        assert!(capsule.contains_world_point(Vec3::new(2.9, 0.0, 0.0), Vec3::ZERO, rot));
        assert!(!capsule.contains_world_point(Vec3::new(0.0, 2.0, 0.0), Vec3::ZERO, rot));
    }

    #[test]
    fn non_finite_inputs_are_safe() {
        let box_shape = TriggerShape::Box {
            half_extents: Vec3::splat(1.0),
        };
        assert!(!box_shape.contains_point(Vec3::new(f32::NAN, 0.0, 0.0)));
        assert!(!box_shape.contains_point(Vec3::new(f32::INFINITY, 0.0, 0.0)));
        assert!(!box_shape.contains_world_point(Vec3::ZERO, Vec3::splat(f32::NAN), Quat::IDENTITY));

        let bad_quat = Quat::from_xyzw(0.0, 0.0, 0.0, 0.0);
        assert!(box_shape.contains_world_point(Vec3::new(0.5, 0.0, 0.0), Vec3::ZERO, bad_quat));
    }

    #[test]
    fn layer_mask_filtering() {
        let mut trigger = TriggerVolumeComponent::new(TriggerShape::Sphere { radius: 5.0 })
            .with_layer_mask(LAYER_PLAYER | LAYER_ENEMY);

        let candidates = vec![
            TriggerCandidate::new(1, Vec3::ZERO, LAYER_PLAYER),
            TriggerCandidate::new(2, Vec3::ZERO, LAYER_ENEMY),
            TriggerCandidate::new(3, Vec3::ZERO, LAYER_PROJECTILE),
            TriggerCandidate::new(4, Vec3::ZERO, 0),
        ];

        let diff = trigger.update(Vec3::ZERO, Quat::IDENTITY, &candidates);
        assert_eq!(diff.entered, vec![1, 2]);
        assert!(diff.stayed.is_empty());
        assert!(diff.exited.is_empty());

        // Narrow mask so enemy exits while player stays.
        trigger.layer_mask = LAYER_PLAYER;
        let diff2 = trigger.update(Vec3::ZERO, Quat::IDENTITY, &candidates);
        assert!(diff2.entered.is_empty());
        assert_eq!(diff2.stayed, vec![1]);
        assert_eq!(diff2.exited, vec![2]);
    }

    #[test]
    fn enter_stay_exit_diffing_and_dedup() {
        let mut trigger = TriggerVolumeComponent::new(TriggerShape::Sphere { radius: 2.0 });

        let step1 = vec![
            TriggerCandidate::new(10, Vec3::ZERO, 1),
            TriggerCandidate::new(5, Vec3::new(1.0, 0.0, 0.0), 1),
            TriggerCandidate::new(10, Vec3::ZERO, 1), // duplicate
            TriggerCandidate::new(99, Vec3::new(10.0, 0.0, 0.0), 1), // outside
        ];
        let diff1 = trigger.update(Vec3::ZERO, Quat::IDENTITY, &step1);
        assert_eq!(diff1.entered, vec![5, 10]);
        assert!(diff1.stayed.is_empty());
        assert!(diff1.exited.is_empty());
        assert_eq!(trigger.occupant_count(), 2);
        assert!(trigger.is_occupant(5));
        assert!(trigger.is_occupant(10));
        assert_eq!(trigger.enter_count(), 2);

        let step2 = vec![
            TriggerCandidate::new(10, Vec3::new(0.5, 0.0, 0.0), 1),
            TriggerCandidate::new(20, Vec3::ZERO, 1),
        ];
        let diff2 = trigger.update(Vec3::ZERO, Quat::IDENTITY, &step2);
        assert_eq!(diff2.entered, vec![20]);
        assert_eq!(diff2.stayed, vec![10]);
        assert_eq!(diff2.exited, vec![5]);
        assert_eq!(diff2.total_events(), 3);
        assert_eq!(trigger.enter_count(), 3);

        let events = diff2.into_events();
        assert_eq!(
            events,
            vec![
                TriggerEvent {
                    entity_id: 20,
                    kind: TriggerEventKind::Enter,
                },
                TriggerEvent {
                    entity_id: 10,
                    kind: TriggerEventKind::Stay,
                },
                TriggerEvent {
                    entity_id: 5,
                    kind: TriggerEventKind::Exit,
                },
            ]
        );
    }

    #[test]
    fn one_shot_mode_and_reset() {
        let mut trigger =
            TriggerVolumeComponent::new(TriggerShape::Sphere { radius: 2.0 }).with_one_shot(true);

        // Empty update does not spend a one-shot trigger.
        let empty = trigger.update(Vec3::ZERO, Quat::IDENTITY, &[]);
        assert!(empty.is_empty());
        assert!(!trigger.is_spent());

        // First enter spends the trigger.
        let first = trigger.update(
            Vec3::ZERO,
            Quat::IDENTITY,
            &[TriggerCandidate::new(7, Vec3::ZERO, 1)],
        );
        assert_eq!(first.entered, vec![7]);
        assert!(trigger.is_spent());
        assert_eq!(trigger.enter_count(), 1);

        // Subsequent updates are ignored while spent.
        let ignored = trigger.update(
            Vec3::ZERO,
            Quat::IDENTITY,
            &[
                TriggerCandidate::new(7, Vec3::ZERO, 1),
                TriggerCandidate::new(8, Vec3::ZERO, 1),
            ],
        );
        assert!(ignored.is_empty());
        assert_eq!(trigger.enter_count(), 1);

        // Reset re-arms the trigger and returns previous occupants.
        let cleared = trigger.reset();
        assert_eq!(cleared, vec![7]);
        assert!(!trigger.is_spent());
        assert_eq!(trigger.occupant_count(), 0);

        let second = trigger.update(
            Vec3::ZERO,
            Quat::IDENTITY,
            &[TriggerCandidate::new(8, Vec3::ZERO, 1)],
        );
        assert_eq!(second.entered, vec![8]);
        assert!(trigger.is_spent());
        assert_eq!(trigger.enter_count(), 2);
    }

    #[test]
    fn disabled_trigger_exits_existing_occupants() {
        let mut trigger = TriggerVolumeComponent::new(TriggerShape::Sphere { radius: 2.0 });
        let _ = trigger.update_ids([3, 1, 2]);
        assert_eq!(trigger.occupants().collect::<Vec<_>>(), vec![1, 2, 3]);

        trigger.enabled = false;
        let diff = trigger.update(
            Vec3::ZERO,
            Quat::IDENTITY,
            &[TriggerCandidate::new(4, Vec3::ZERO, 1)],
        );
        assert!(diff.entered.is_empty());
        assert!(diff.stayed.is_empty());
        assert_eq!(diff.exited, vec![1, 2, 3]);
        assert_eq!(trigger.occupant_count(), 0);
    }

    #[test]
    fn serde_json_round_trip() {
        let mut trigger = TriggerVolumeComponent::new(TriggerShape::Capsule {
            radius: 0.75,
            half_height: 1.5,
        })
        .with_offset(Vec3::new(0.0, 1.0, 0.0))
        .with_layer_mask(LAYER_PLAYER)
        .with_one_shot(true);
        let _ = trigger.update_ids([11, 22]);

        let json = serde_json::to_string(&trigger).expect("serialize trigger");
        let restored: TriggerVolumeComponent =
            serde_json::from_str(&json).expect("deserialize trigger");
        assert_eq!(restored, trigger);
        assert!(restored.is_spent());
        assert_eq!(restored.occupants().collect::<Vec<_>>(), vec![11, 22]);
    }
}
