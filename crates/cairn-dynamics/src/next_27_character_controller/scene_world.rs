//! Snapshot of Play-mode solids for the engine's capsule queries.

use super::geometry::{EPS, Solid, floor_contact, sweep};
use crate::bvh::{Bvh, BvhAabb, BvhItem};
use crate::character_controller::{CapsuleShape, CollisionWorld, SweepHit, horizontalize};
use cairn_scene::scene::{MeshKind, Scene};
use glam::Vec3;

#[derive(Debug, Clone)]
pub struct SceneCollisionWorld {
    /// Optional infinite horizontal plane, in addition to authored geometry.
    pub ground_y: Option<f32>,
    solids: Vec<(u64, Solid)>,
    scratch: Vec<(u64, Solid)>,
    tree: Bvh,
}

impl SceneCollisionWorld {
    /// Start with an empty snapshot. Call [Self::refresh] after scene changes.
    pub fn new(ground_y: Option<f32>) -> Self {
        Self {
            ground_y,
            solids: Vec::new(),
            scratch: Vec::new(),
            tree: Bvh::empty(),
        }
    }

    /// Follow PlaySession visibility and cube fallback rules. An explicit
    /// trigger never falls through to a blocking mesh. The player and its
    /// attachments cannot collide with their own capsule.
    pub fn refresh(&mut self, scene: &Scene, exclude: Option<u64>) {
        self.scratch.clear();
        for e in &scene.entities {
            if !e.visible || Some(e.id) == exclude {
                continue;
            }
            let (offset, size) = match &e.box_collider {
                Some(c) if !c.is_trigger => (c.center, c.size),
                None if e.trigger.is_none() && e.has_mesh_renderer && e.mesh == MeshKind::Cube => {
                    (Vec3::ZERO, Vec3::ONE)
                }
                _ => continue,
            };
            let world = if e.parent_id.is_none() {
                e.model_matrix()
            } else {
                if exclude.is_some_and(|id| scene.is_descendant(e.id, id))
                    || !scene.is_effectively_visible(e.id)
                {
                    continue;
                }
                scene.world_matrix(e.id)
            };
            if let Some(solid) = Solid::new(world, offset, size) {
                self.scratch.push((e.id, solid));
            }
        }
        if self.solids != self.scratch {
            std::mem::swap(&mut self.solids, &mut self.scratch);
            let items: Vec<_> = self
                .solids
                .iter()
                .enumerate()
                .map(|(i, (_, solid))| BvhItem::new(i as u32, solid.bounds()))
                .collect();
            self.tree = Bvh::build(&items);
        }
    }

    fn candidates(&self, cap: &CapsuleShape, delta: Vec3) -> Vec<u32> {
        let extent = cap.up.abs() * cap.half_height + Vec3::splat(cap.radius + EPS);
        let end = cap.center + delta;
        self.tree.query_aabb_collect(&BvhAabb::new(
            cap.center.min(end) - extent,
            cap.center.max(end) + extent,
        ))
    }

    fn closest(
        &self,
        cap: &CapsuleShape,
        dir: Vec3,
        limit: f32,
    ) -> Option<(SweepHit, Option<u32>)> {
        if !limit.is_finite() || limit < 0.0 || !cap.center.is_finite() || !dir.is_finite() {
            return None;
        }
        let mut first = self
            .ground_y
            .filter(|y| y.is_finite())
            .and_then(|y| sweep(cap, dir, limit, |c| floor_contact(c, y)))
            .map(|hit| (hit, None));
        for i in self.candidates(cap, dir * limit) {
            let (id, solid) = &self.solids[i as usize];
            let Some(hit) = sweep(cap, dir, limit, |c| solid.contact(c)) else {
                continue;
            };
            // Prefer the plane and then the smaller entity ID on exact ties.
            if first.is_none_or(|(old, index)| {
                hit.distance < old.distance
                    || (hit.distance == old.distance
                        && index.is_some_and(|j: u32| *id < self.solids[j as usize].0))
            }) {
                first = Some((hit, Some(i)));
            }
        }
        first
    }
}

impl CollisionWorld for SceneCollisionWorld {
    fn cast_capsule(&self, cap: &CapsuleShape, dir: Vec3, limit: f32) -> Option<SweepHit> {
        self.closest(cap, dir, limit).map(|(hit, _)| hit)
    }

    fn compute_penetration(&self, cap: &CapsuleShape) -> Option<Vec3> {
        // The controller requests one correction. Resolve multiple overlapping
        // solids here, with a bounded pass count for impossible spawn poses.
        let mut delta = Vec3::ZERO;
        for _ in 0..8 {
            let current = cap.translated(delta);
            let mut deepest = self
                .ground_y
                .filter(|y| y.is_finite())
                .map(|y| floor_contact(&current, y));
            let mut key = 0;
            for i in self.candidates(&current, Vec3::ZERO) {
                let (id, solid) = &self.solids[i as usize];
                let contact = solid.contact(&current);
                if deepest.is_none_or(|old| {
                    contact.gap < old.gap || (contact.gap == old.gap && *id < key)
                }) {
                    deepest = Some(contact);
                    key = *id;
                }
            }
            let Some(contact) = deepest.filter(|c| c.gap < -EPS) else {
                break;
            };
            delta += contact.normal * (EPS - contact.gap);
        }
        (delta != Vec3::ZERO && delta.is_finite()).then_some(delta)
    }
}

/// A rounded cap first meets a step at its lip. With small frame distances
/// the native up-forward-down probe can only reach the lip, whose radial
/// normal can be steeper than the tread. Classify just that feature during
/// grounded walking. Preserve the true time of impact and position.
pub(super) struct WalkingWorld<'a> {
    pub world: &'a SceneCollisionWorld,
    pub start: CapsuleShape,
    pub step_height: f32,
    pub skin: f32,
}

impl CollisionWorld for WalkingWorld<'_> {
    fn cast_capsule(&self, cap: &CapsuleShape, dir: Vec3, limit: f32) -> Option<SweepHit> {
        let (mut hit, index) = self.world.closest(cap, dir, limit)?;
        let Some(i) = index else { return Some(hit) };
        let up = cap.up;
        let rise = (hit.point - self.start.feet_position()).dot(up);
        let vertical = dir.dot(up);
        let n_up = up.dot(hit.normal);
        if rise > EPS
            && n_up > EPS
            && n_up < 1.0 - EPS
            && self.world.solids[i as usize].1.on_level_top(hit.point, up)
        {
            let side = horizontalize(hit.normal, up).normalize_or_zero();
            if vertical.abs() <= EPS {
                // Ask the existing step solver to check headroom and travel.
                hit.normal = side;
            } else if vertical < -1.0 + EPS {
                let reachable = rise <= self.step_height + EPS
                    && self.step_height > 0.0
                    && self
                        .world
                        .cast_capsule(&self.start, up, rise + self.skin)
                        .is_none_or(|ceiling| ceiling.distance + EPS >= rise + self.skin);
                hit.normal = if reachable { up } else { side };
            }
        }
        Some(hit)
    }

    fn compute_penetration(&self, cap: &CapsuleShape) -> Option<Vec3> {
        self.world.compute_penetration(cap)
    }
}
