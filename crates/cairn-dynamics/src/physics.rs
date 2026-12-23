//! Translational scene physics used by the editor's Play and Step commands.
//!
//! Non-kinematic rigid bodies sweep their box along the entire frame displacement
//! against other dynamic boxes and slide against solid static/kinematic boxes. A box can be offset,
//! rotated, parented, or non-uniformly scaled. The implicit ground remains for
//! backwards compatibility (also for bodies without an explicit collider).
//! Relative box sweeps resolve inelastic contacts with the component masses, including
//! resting stacks. This translational adapter does not solve spin, compound-body
//! contacts, or carry riders on moving platforms.

mod scene_boxes;
mod scene_pairs;

use cairn_scene::scene::{Entity, Scene};
use glam::{Mat4, Vec3};
use scene_boxes::{SceneBox, SolidSet};
use scene_pairs::Mover;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone)]
pub struct PhysicsWorld {
    pub gravity: Vec3,
    pub ground_y: f32,
    velocities: BTreeMap<u64, Vec3>,
    solids: SolidSet,
}

impl Default for PhysicsWorld {
    fn default() -> Self {
        Self::new()
    }
}

fn dynamic(entity: &Entity) -> bool {
    !entity.is_static && entity.rigidbody.as_ref().is_some_and(|rb| !rb.is_kinematic)
}

#[derive(Clone, Copy)]
struct Frame {
    world: Mat4,
    // Nearest independently simulated body, counting this node.
    mover: Option<usize>,
}

impl Frame {
    const ROOT: Self = Self {
        world: Mat4::IDENTITY,
        mover: None,
    };
}

// Only keep transforms for physical entities and their ancestors rather than two
// full matrix arrays for every decorative mesh in a large scene. Imported scenes
// need not be parent-first; an unresolved ancestor in this walk means a cycle.
fn frames(entities: &[Entity], ids: &HashMap<u64, usize>) -> HashMap<usize, Option<Frame>> {
    let mut result = HashMap::new();
    let mut path = Vec::new();
    for (start, e) in entities.iter().enumerate() {
        if (e.box_collider.is_none() && !dynamic(e)) || result.contains_key(&start) {
            continue;
        }
        let mut next = Some(start);
        while let Some(i) = next {
            if result.contains_key(&i) {
                break;
            }
            result.insert(i, None);
            path.push(i);
            next = entities[i].parent_id.and_then(|id| ids.get(&id).copied());
        }
        let mut parent = next.map_or(Some(Frame::ROOT), |i| result[&i]);
        while let Some(i) = path.pop() {
            let frame = parent.and_then(|p: Frame| {
                let world = p.world * entities[i].model_matrix();
                world.is_finite().then_some(Frame {
                    world,
                    mover: if dynamic(&entities[i]) {
                        Some(i)
                    } else {
                        p.mover
                    },
                })
            });
            result.insert(i, frame);
            parent = frame;
        }
    }
    result
}

impl PhysicsWorld {
    pub fn new() -> Self {
        Self {
            gravity: Vec3::new(0.0, -9.81, 0.0),
            ground_y: 0.0,
            velocities: BTreeMap::new(),
            solids: SolidSet::new(),
        }
    }

    /// The body's linear velocity in world space, including after collision response.
    pub fn velocity(&self, entity_id: u64) -> Vec3 {
        self.velocities
            .get(&entity_id)
            .copied()
            .unwrap_or(Vec3::ZERO)
    }

    pub fn set_velocity(&mut self, entity_id: u64, velocity: Vec3) {
        if velocity.is_finite() {
            self.velocities.insert(entity_id, velocity);
        }
    }

    pub fn clear(&mut self) {
        self.velocities.clear();
        self.solids = SolidSet::new();
    }

    /// Advances dynamic scene bodies and resolves continuous solid-box contacts.
    pub fn step(&mut self, scene: &mut Scene, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let dt = dt.min(0.1);
        let entities = &scene.entities;
        if !entities.iter().any(dynamic) {
            self.velocities.clear();
            return;
        }
        let ids: HashMap<_, _> = entities
            .iter()
            .enumerate()
            .map(|(i, e)| (e.id, i))
            .collect();
        let frames = frames(entities, &ids);
        self.velocities
            .retain(|id, _| ids.get(id).is_some_and(|&i| dynamic(&entities[i])));
        self.solids
            .prepare(entities.iter().enumerate().filter_map(|(i, e)| {
                let col = e.box_collider.as_ref()?;
                let frame = frames[&i]?;
                // A collider on a moving body's child is not stationary scenery and
                // must not stop its own parent; independent dynamic bodies are collected below.
                if frame.mover.is_some() || col.is_trigger {
                    return None;
                }
                Some((e.id, SceneBox::new(frame.world, col.center, col.size)?))
            }));
        let mut displacements = BTreeMap::new();
        let mut candidates = Vec::new();
        let mut movers = Vec::new();
        for (i, ent) in entities.iter().enumerate() {
            if !dynamic(ent) {
                continue;
            }
            let Some(frame) = frames[&i] else {
                continue;
            };
            let parent = ent
                .parent_id
                .and_then(|id| ids.get(&id))
                .and_then(|p| frames[p])
                .unwrap_or(Frame::ROOT);
            if parent.world.determinant() == 0.0 {
                continue;
            }
            let parent_inv = parent.world.inverse();
            if !parent_inv.is_finite() {
                continue;
            }
            let rb = ent.rigidbody.as_ref().unwrap();
            let mut vel = self.velocity(ent.id);
            if rb.use_gravity {
                vel += self.gravity * dt;
            }
            vel *= (1.0 - rb.drag.max(0.0) * dt).clamp(0.0, 1.0);
            if !vel.is_finite() {
                continue;
            }
            let col = ent.box_collider.as_ref();
            let (center, size) = col.map_or((Vec3::ZERO, Vec3::ONE), |c| (c.center, c.size));
            let Some(shape) = SceneBox::new(frame.world, center, size) else {
                continue;
            };
            if col.is_some_and(|c| !c.is_trigger) {
                movers.push(Mover::new(i, ent.id, shape, vel, rb.mass));
                displacements.insert(i, (Vec3::ZERO, parent_inv, parent.mover));
            } else {
                let delta = if col.is_some() {
                    vel * dt
                } else {
                    self.solids.move_body(
                        shape,
                        &mut vel,
                        dt,
                        self.ground_y,
                        false,
                        &mut candidates,
                    )
                };
                displacements.insert(i, (delta, parent_inv, parent.mover));
                self.velocities.insert(ent.id, vel);
            }
        }
        scene_pairs::advance(
            &mut movers,
            &self.solids,
            self.ground_y,
            dt,
            &mut candidates,
        );
        for b in movers {
            displacements.get_mut(&b.index).unwrap().0 = b.shape.center - b.start;
            self.velocities.insert(b.id, b.velocity);
        }
        for (&i, &(world_delta, parent_inv, ancestor)) in &displacements {
            // Both velocities and contacts are in world space. An independently
            // simulated child must not receive its parent's translation twice.
            let inherited = ancestor
                .and_then(|j| displacements.get(&j))
                .map_or(Vec3::ZERO, |d| d.0);
            scene.entities[i].position += parent_inv.transform_vector3(world_delta - inherited);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cairn_scene::scene::{BoxColliderComponent, RigidbodyComponent};

    #[test]
    fn physics_world_drops_body_and_clamps_to_ground() {
        let mut scene = Scene::default_demo();
        // Clear of the solid stone base at the origin.
        let id = scene.add_cube("FallingBox", Vec3::new(8.0, 5.0, 0.0));
        if let Some(ent) = scene.entities.iter_mut().find(|e| e.id == id) {
            ent.rigidbody = Some(RigidbodyComponent::default());
            ent.box_collider = Some(BoxColliderComponent::default());
        }
        let mut physics = PhysicsWorld::new();
        for _ in 0..120 {
            physics.step(&mut scene, 1.0 / 60.0);
        }
        let body = scene.entities.iter().find(|e| e.id == id).unwrap();
        assert!((body.position.y - 0.5).abs() < 1e-3);
        assert_eq!(physics.velocity(id).y, 0.0);
    }
}
