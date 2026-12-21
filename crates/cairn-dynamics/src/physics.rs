//! Lightweight 3D physics stepper (`PhysicsWorld`) driving `RigidbodyComponent` and ground/AABB collisions.

use cairn_scene::scene::Scene;
use glam::Vec3;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct PhysicsWorld {
    pub gravity: Vec3,
    pub ground_y: f32,
    velocities: BTreeMap<u64, Vec3>,
}

impl Default for PhysicsWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl PhysicsWorld {
    pub fn new() -> Self {
        Self {
            gravity: Vec3::new(0.0, -9.81, 0.0),
            ground_y: 0.0,
            velocities: BTreeMap::new(),
        }
    }

    pub fn velocity(&self, entity_id: u64) -> Vec3 {
        self.velocities
            .get(&entity_id)
            .copied()
            .unwrap_or(Vec3::ZERO)
    }

    pub fn set_velocity(&mut self, entity_id: u64, velocity: Vec3) {
        self.velocities.insert(entity_id, velocity);
    }

    pub fn clear(&mut self) {
        self.velocities.clear();
    }

    /// Advances all non-kinematic `RigidbodyComponent` entities in `scene` by `dt` seconds.
    pub fn step(&mut self, scene: &mut Scene, dt: f32) {
        let dt = dt.clamp(0.0, 0.1);
        if dt <= 0.0 {
            return;
        }
        for ent in &mut scene.entities {
            if ent.is_static {
                continue;
            }
            let Some(rb) = &ent.rigidbody else {
                continue;
            };
            if rb.is_kinematic {
                continue;
            }
            let mut vel = self.velocities.get(&ent.id).copied().unwrap_or(Vec3::ZERO);
            if rb.use_gravity {
                vel += self.gravity * dt;
            }
            let drag_factor = (1.0 - rb.drag.max(0.0) * dt).clamp(0.0, 1.0);
            vel *= drag_factor;
            ent.position += vel * dt;

            // Ground plane collision using BoxCollider half-extent (or entity scale Y * 0.5)
            let half_h = if let Some(col) = &ent.box_collider {
                (col.size.y * ent.scale.y).abs() * 0.5
            } else {
                ent.scale.y.abs() * 0.5
            };
            let min_y = self.ground_y + half_h;
            if ent.position.y < min_y {
                ent.position.y = min_y;
                if vel.y < 0.0 {
                    vel.y = 0.0;
                }
                vel.x *= 0.9;
                vel.z *= 0.9;
            }
            self.velocities.insert(ent.id, vel);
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
        let id = scene.add_cube("FallingBox", Vec3::new(0.0, 5.0, 0.0));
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
