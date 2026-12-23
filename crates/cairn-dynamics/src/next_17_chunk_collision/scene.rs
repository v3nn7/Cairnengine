//! Bridge to the same PhysicsWorld::step used by editor Play and Player.
//! Static proxy entities only exist in Scene during this exclusive borrow.

use super::{Batch, ChunkCollision, ChunkPos};
use crate::PhysicsWorld;
use cairn_scene::scene::{BoxColliderComponent, Entity, MeshKind, Scene};
use glam::Vec3;
use std::collections::{BTreeMap, HashSet};

pub(super) fn proxy(recycled: Option<Entity>, min: [u8; 3], max: [u8; 3]) -> Entity {
    let lo = Vec3::from_array(min.map(f32::from));
    let hi = Vec3::from_array(max.map(f32::from));
    let mut entity = recycled.unwrap_or_else(|| Entity::new(0, "", Vec3::ZERO, MeshKind::Cube));
    entity.visible = false;
    entity.has_mesh_renderer = false;
    entity.is_static = true;
    entity.box_collider = Some(BoxColliderComponent {
        center: (lo + hi) * 0.5,
        size: hi - lo,
        is_trigger: false,
    });
    entity
}

impl<P> ChunkCollision<P> {
    /// Call in place of world.step, with the same integer world-cell anchor as
    /// rendering. Authored positions and ground_y must already use this frame.
    pub fn step(&mut self, world: &mut PhysicsWorld, scene: &mut Scene, anchor: [i32; 3], dt: f32) {
        if self.live.is_empty() || !scene.entities.iter().any(|e| e.rigidbody.is_some()) {
            world.step(scene, dt);
            return;
        }

        self.with_proxies(scene, anchor, false, |scene| world.step(scene, dt));
    }

    /// Temporarily lend the same published terrain colliders to a character
    /// capsule query. Proxies are visible only during this exclusive query,
    /// have no renderer and never leave the returned scene.
    pub fn step_character(
        &mut self,
        scene: &mut Scene,
        anchor: [i32; 3],
        motor: &mut crate::next_27_character_controller::SceneCharacter,
        entity: u64,
        velocity: Vec3,
        jump_down: bool,
        dt: f32,
    ) -> Result<
        crate::next_27_character_controller::CharacterFrame,
        crate::next_27_character_controller::CharacterError,
    > {
        self.with_proxies(scene, anchor, true, |scene| {
            motor.step(scene, entity, velocity, jump_down, dt)
        })
    }
    fn with_proxies<T>(
        &mut self,
        scene: &mut Scene,
        anchor: [i32; 3],
        query_visible: bool,
        query: impl FnOnce(&mut Scene) -> T,
    ) -> T {
        // Also reserve dangling parent references. Accidentally satisfying one
        // would move an authored child into a terrain proxy's coordinate system.
        // Only IDs in the highest possible proxy range can conflict.
        let lowest = u64::MAX
            .saturating_sub(self.live_boxes as u64)
            .saturating_sub((scene.entities.len() as u64).saturating_mul(2));
        let used: HashSet<_> = scene
            .entities
            .iter()
            .flat_map(|entity| std::iter::once(entity.id).chain(entity.parent_id))
            .filter(|&id| id >= lowest)
            .collect();
        let mut ids = (1..=u64::MAX).rev().filter(|id| !used.contains(id));
        let start = scene.entities.len();
        scene.entities.reserve(self.live_boxes);
        for batch in self.live.values_mut() {
            // Subtract in wide integers before f32 conversion at distant chunks.
            let position = Vec3::from_array(std::array::from_fn(|i| {
                (i64::from(batch.info.origin[i]) - i64::from(anchor[i])) as f32
            }));
            for entity in &mut batch.proxies {
                entity.id = ids.next().expect("scene proxy ID space exhausted");
                entity.position = position;
                entity.visible = query_visible;
            }
            scene.entities.append(&mut batch.proxies);
        }
        let lease = SceneLease {
            scene,
            start,
            live: &mut self.live,
        };
        query(lease.scene)
    }
}

// PhysicsWorld updates positions in place and preserves ordering. Move the
// suffix back into its original allocations even if the step unwinds.
struct SceneLease<'a> {
    scene: &'a mut Scene,
    start: usize,
    live: &'a mut BTreeMap<ChunkPos, Batch>,
}

impl Drop for SceneLease<'_> {
    fn drop(&mut self) {
        let mut proxies = self.scene.entities.drain(self.start..);
        for batch in self.live.values_mut() {
            batch
                .proxies
                .extend(proxies.by_ref().take(batch.info.boxes));
            for proxy in &mut batch.proxies {
                proxy.visible = false;
            }
            debug_assert_eq!(batch.proxies.len(), batch.info.boxes);
        }
    }
}
