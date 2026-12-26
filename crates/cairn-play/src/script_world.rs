//! [`ScriptWorld`] over a running [`Scene`]: entity access and raycasts for C# behaviours.
//!
//! Writes reach the scene immediately, so scripts read back what they wrote. A journal
//! restores the touched entities when the pass fails.
use cairn_dynamics::raycast::{Aabb, Ray, ray_aabb};
use cairn_scene::Prefab;
use cairn_scene::scene::{Entity, MeshKind, Scene};
use cairn_script_core::managed::{
    Delta, Denied, EntityState, EntityWrite, FLAG_ALIVE, FLAG_COLLIDER, FLAG_HEALTH,
    FLAG_RIGIDBODY, FLAG_TRIGGER, FLAG_VISIBLE, RayHit, RayQuery, ScriptWorld, SpawnKind,
    TextField,
};
use glam::{Mat4, Vec3};
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Same bound as the parent walks in `Scene`.
const MAX_DEPTH: usize = 64;

/// One transactional script pass. Finish with [`Self::commit`] or [`Self::rollback`].
pub struct SceneWorld<'a> {
    scene: &'a mut Scene,
    /// Entity positions in `scene.entities`. Built on first use; a pass only appends.
    index: OnceCell<HashMap<u64, usize>>,
    saved: BTreeMap<u64, Entity>,
    first_spawned: usize,
    destroyed: Vec<u64>,
    /// `destroyed` with all descendants. Hidden from scripts, removed on commit.
    dead: BTreeSet<u64>,
}
impl<'a> SceneWorld<'a> {
    pub fn new(scene: &'a mut Scene) -> Self {
        Self {
            first_spawned: scene.entities.len(),
            scene,
            index: OnceCell::new(),
            saved: BTreeMap::new(),
            destroyed: Vec::new(),
            dead: BTreeSet::new(),
        }
    }
    /// Applies the returned transform deltas, then removes destroyed entities.
    pub fn commit(self, deltas: &[(u64, Delta)]) {
        for (id, d) in deltas {
            if let Some(i) = self.slot(*id) {
                let e = &mut self.scene.entities[i];
                e.position += Vec3::from_array(d.position_offset);
                e.rotation_deg += Vec3::from_array(d.rotation_offset);
                e.scale *= Vec3::from_array(d.scale_mul);
            }
        }
        for id in self.destroyed {
            self.scene.delete_entity_recursive(id);
        }
    }
    /// Undoes every write, spawn and pending removal of this pass.
    pub fn rollback(self) {
        self.scene.entities.truncate(self.first_spawned);
        for e in &mut self.scene.entities {
            if let Some(old) = self.saved.get(&e.id) {
                e.clone_from(old);
            }
        }
    }
    fn slot(&self, id: u64) -> Option<usize> {
        if self.dead.contains(&id) {
            return None;
        }
        let entities = &self.scene.entities;
        self.index
            .get_or_init(|| {
                entities
                    .iter()
                    .enumerate()
                    .map(|(i, e)| (e.id, i))
                    .collect()
            })
            .get(&id)
            .copied()
    }
    fn entity(&self, id: u64) -> Option<&Entity> {
        Some(&self.scene.entities[self.slot(id)?])
    }
    fn chain<'b>(&'b self, first: &'b Entity) -> impl Iterator<Item = &'b Entity> {
        std::iter::successors(Some(first), |e| self.entity(e.parent_id?)).take(MAX_DEPTH)
    }
    fn world_matrix(&self, e: &Entity) -> Mat4 {
        self.chain(e)
            .fold(Mat4::IDENTITY, |child, e| e.model_matrix() * child)
    }
    /// Solid parts match player collision: a box collider, else a visible cube mesh.
    fn solid(&self, e: &Entity, triggers: bool) -> Option<Aabb> {
        let (center, size) = match &e.box_collider {
            Some(c) if c.is_trigger && !triggers => return None,
            Some(c) => (c.center, c.size),
            None if e.has_mesh_renderer && e.mesh == MeshKind::Cube => (Vec3::ZERO, Vec3::ONE),
            None => return None,
        };
        Some(Aabb::from_center_half_extents(center, size * 0.5))
    }
}
impl ScriptWorld for SceneWorld<'_> {
    fn exists(&self, id: u64) -> bool {
        self.slot(id).is_some()
    }
    fn state(&self, id: u64) -> Option<EntityState> {
        let e = self.entity(id)?;
        let trigger = e.trigger.is_some() || e.box_collider.as_ref().is_some_and(|c| c.is_trigger);
        let flags = [
            (e.visible, FLAG_VISIBLE),
            (e.health.is_some(), FLAG_HEALTH),
            (e.health.as_ref().is_some_and(|h| h.is_alive()), FLAG_ALIVE),
            (e.rigidbody.is_some(), FLAG_RIGIDBODY),
            (e.box_collider.is_some(), FLAG_COLLIDER),
            (trigger, FLAG_TRIGGER),
        ];
        Some(EntityState {
            parent: e.parent_id.unwrap_or(0),
            flags: flags.iter().filter(|(on, _)| *on).map(|(_, f)| f).sum(),
            health: e.health.as_ref().map_or(0., |h| h.hp),
            max_health: e.health.as_ref().map_or(0., |h| h.max_hp),
            position: e.position.to_array(),
            rotation: e.rotation_deg.to_array(),
            scale: e.scale.to_array(),
            world_position: self.world_matrix(e).w_axis.truncate().to_array(),
            color: e.color,
            opacity: e.opacity,
        })
    }
    fn text(&self, id: u64, field: TextField) -> Option<&str> {
        self.entity(id).map(|e| label(e, field))
    }
    fn find(&self, field: TextField, value: &str) -> Vec<u64> {
        self.scene
            .entities
            .iter()
            .filter(|e| label(e, field) == value && !self.dead.contains(&e.id))
            .map(|e| e.id)
            .collect()
    }
    fn write(&mut self, id: u64, write: EntityWrite) -> Result<(), Denied> {
        let i = self.slot(id).ok_or(Denied::NotFound)?;
        let e = &mut self.scene.entities[i];
        if matches!(write, EntityWrite::Health(_) | EntityWrite::Damage(_)) && e.health.is_none() {
            return Err(Denied::Invalid);
        }
        if i < self.first_spawned {
            self.saved.entry(id).or_insert_with(|| e.clone());
        }
        match write {
            EntityWrite::Position(v) => e.position = v.into(),
            EntityWrite::Rotation(v) => e.rotation_deg = v.into(),
            EntityWrite::Scale(v) => e.scale = v.into(),
            EntityWrite::Color(v) => e.color = v,
            EntityWrite::Visible(v) => e.visible = v,
            EntityWrite::Opacity(v) => e.opacity = v,
            EntityWrite::Health(hp) => {
                let h = e.health.as_mut().unwrap();
                h.hp = hp.min(h.max_hp);
                h.alive = h.hp > 0.;
            }
            EntityWrite::Damage(amount) => {
                e.health.as_mut().unwrap().take_damage(amount);
            }
        }
        Ok(())
    }
    fn spawn(&mut self, kind: SpawnKind<'_>, position: [f32; 3]) -> Result<u64, Denied> {
        let position = Vec3::from_array(position);
        let before = self.scene.entities.len();
        let id = match kind {
            SpawnKind::Empty(name) => {
                let id = self.scene.add_empty(name, None);
                self.scene.entities[before].position = position;
                id
            }
            SpawnKind::Cube(name) => self.scene.add_cube(name, position),
            SpawnKind::CopyOf(source) => {
                let e = self.entity(source).ok_or(Denied::NotFound)?;
                let (parent, offset) = (e.parent_id, position - e.position);
                let mut copy =
                    Prefab::from_scene(self.scene, source, "").ok_or(Denied::NotFound)?;
                // A child destroyed earlier in this pass must not come back.
                copy.entities.retain(|e| !self.dead.contains(&e.id));
                copy.instantiate(self.scene, parent, offset)
                    .ok_or(Denied::Invalid)?
            }
        };
        if let Some(index) = self.index.get_mut() {
            let added = self.scene.entities.iter().enumerate().skip(before);
            index.extend(added.map(|(i, e)| (e.id, i)));
        }
        Ok(id)
    }
    fn destroy(&mut self, id: u64) -> Result<(), Denied> {
        self.slot(id).ok_or(Denied::NotFound)?;
        self.destroyed.push(id);
        let mut stack = vec![id];
        while let Some(id) = stack.pop() {
            if self.dead.insert(id) {
                let children = self.scene.entities.iter();
                stack.extend(children.filter(|e| e.parent_id == Some(id)).map(|e| e.id));
            }
        }
        Ok(())
    }
    fn raycast(&self, query: &RayQuery) -> Option<RayHit> {
        let ray = Ray::new(query.origin.into(), query.direction.into());
        let mut best: Option<RayHit> = None;
        for e in &self.scene.entities {
            if self.dead.contains(&e.id) {
                continue;
            }
            let Some(bounds) = self.solid(e, query.include_triggers != 0) else {
                continue;
            };
            if self.chain(e).any(|e| !e.visible || e.id == query.ignore) {
                continue;
            }
            let world = self.world_matrix(e);
            let inverse = world.inverse();
            if !inverse.is_finite() {
                continue; // Flattened to zero size.
            }
            // The local direction keeps its length, so `t` stays a world distance.
            let local = Ray::new_raw(
                inverse.transform_point3(ray.origin),
                inverse.transform_vector3(ray.dir),
            );
            let inside = local.origin.cmpge(bounds.min) & local.origin.cmple(bounds.max);
            if inside.all() {
                continue;
            }
            let Some(hit) = ray_aabb(local, bounds) else {
                continue;
            };
            if hit.t <= query.max_distance && best.is_none_or(|b| hit.t < b.distance) {
                let normal = inverse.transpose().transform_vector3(hit.normal);
                best = Some(RayHit {
                    entity: e.id,
                    point: ray.at(hit.t).to_array(),
                    normal: normal.normalize_or_zero().to_array(),
                    distance: hit.t,
                });
            }
        }
        best
    }
}
fn label(e: &Entity, field: TextField) -> &str {
    match field {
        TextField::Name => &e.name,
        TextField::Tag => &e.tag,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cairn_scene::scene::BoxColliderComponent;

    fn empty() -> Scene {
        let mut scene = Scene::default_demo();
        scene.entities.clear();
        scene
    }
    fn ray(origin: Vec3, direction: Vec3) -> RayQuery {
        RayQuery {
            ignore: 0,
            origin: origin.to_array(),
            direction: direction.to_array(),
            max_distance: f32::INFINITY,
            include_triggers: 0,
        }
    }
    #[test]
    fn raycast_returns_the_closest_solid_in_world_units() {
        let mut scene = empty();
        let near = scene.add_cube("Near", Vec3::new(5., 0., 0.));
        let far = scene.add_cube("Far", Vec3::new(20., 0., 0.));
        scene.entities[0].scale = Vec3::splat(2.);
        let world = SceneWorld::new(&mut scene);
        // Direction length must not change the distance.
        let hit = world.raycast(&ray(Vec3::ZERO, Vec3::X * 9.)).unwrap();
        assert_eq!((hit.entity, hit.normal), (near, [-1., 0., 0.]));
        assert!((hit.distance - 4.).abs() < 1e-4 && (hit.point[0] - 4.).abs() < 1e-4);
        let mut q = ray(Vec3::ZERO, Vec3::X);
        q.max_distance = 3.9;
        assert_eq!(world.raycast(&q), None);
        q.max_distance = 100.;
        q.ignore = near;
        assert_eq!(world.raycast(&q).unwrap().entity, far);
        // From inside a box the ray continues to the next one.
        let inside = ray(Vec3::new(5., 0., 0.), Vec3::X);
        assert_eq!(world.raycast(&inside).unwrap().entity, far);
    }
    #[test]
    fn raycast_handles_rotation_parents_triggers_and_visibility() {
        let mut scene = empty();
        let root = scene.add_empty("Root", None);
        let wall = scene.add_cube("Wall", Vec3::new(0., 0., -5.));
        scene.entities[0].rotation_deg.y = -90.;
        scene.entities[1].parent_id = Some(root);
        let expected = scene.world_position(wall);
        let query = ray(Vec3::ZERO, expected);
        let hit = SceneWorld::new(&mut scene).raycast(&query).unwrap();
        assert_eq!(hit.entity, wall);
        assert!((hit.distance - 4.5).abs() < 1e-3);
        assert!((Vec3::from(hit.normal) + expected.normalize()).length() < 1e-3);
        scene.entities[1].box_collider = Some(BoxColliderComponent {
            is_trigger: true,
            ..Default::default()
        });
        assert!(SceneWorld::new(&mut scene).raycast(&query).is_none());
        let with_triggers = RayQuery {
            include_triggers: 1,
            ..query
        };
        assert!(
            SceneWorld::new(&mut scene)
                .raycast(&with_triggers)
                .is_some()
        );
        scene.entities[0].visible = false;
        assert!(
            SceneWorld::new(&mut scene)
                .raycast(&with_triggers)
                .is_none()
        );
    }
    #[test]
    fn rollback_restores_the_scene_and_commit_keeps_changes() {
        let mut scene = empty();
        let a = scene.add_cube("A", Vec3::ZERO);
        let b = scene.add_cube("B", Vec3::X);
        scene.entities[1].parent_id = Some(a);
        let script = |world: &mut SceneWorld<'_>| {
            let position = [3., 0., 0.];
            world.write(a, EntityWrite::Position(position)).unwrap();
            // Children follow at once, and the script reads its own write.
            assert_eq!(world.state(b).unwrap().world_position, [4., 0., 0.]);
            let copy = world.spawn(SpawnKind::CopyOf(a), [9., 0., 0.]).unwrap();
            assert_eq!(world.state(copy).unwrap().position, [9., 0., 0.]);
            assert_eq!(world.find(TextField::Name, "B").len(), 2);
            world.destroy(a).unwrap();
            assert!(!world.exists(a) && !world.exists(b));
            assert_eq!(world.destroy(a), Err(Denied::NotFound));
            assert_eq!(world.find(TextField::Name, "B").len(), 1);
            copy
        };
        let mut world = SceneWorld::new(&mut scene);
        script(&mut world);
        world.rollback();
        assert_eq!(scene.entities.len(), 2);
        assert_eq!(scene.entities[0].position, Vec3::ZERO);
        let mut world = SceneWorld::new(&mut scene);
        let copy = script(&mut world);
        world.commit(&[(
            copy,
            Delta {
                position_offset: [1., 0., 0.],
                ..Default::default()
            },
        )]);
        assert_eq!(scene.entities.len(), 2);
        assert_eq!(scene.world_position(copy), Vec3::X * 10.);
    }
    #[test]
    fn health_writes_need_the_component() {
        let mut scene = empty();
        let id = scene.add_cube("Enemy", Vec3::ZERO);
        let mut world = SceneWorld::new(&mut scene);
        assert_eq!(
            world.write(id, EntityWrite::Damage(1.)),
            Err(Denied::Invalid)
        );
        world.rollback();
        scene.entities[0].health = Some(cairn_components::comp_health::HealthComponent::new(50.));
        let mut world = SceneWorld::new(&mut scene);
        world.write(id, EntityWrite::Damage(20.)).unwrap();
        assert_eq!(world.state(id).unwrap().health, 30.);
        world.write(id, EntityWrite::Health(0.)).unwrap();
        assert_eq!(world.state(id).unwrap().flags & FLAG_ALIVE, 0);
        world.write(id, EntityWrite::Health(999.)).unwrap();
        assert_eq!(world.state(id).unwrap().health, 50.);
    }
}
