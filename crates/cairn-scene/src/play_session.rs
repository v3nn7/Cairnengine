//! Play-mode step: grounded movement, trigger damage, checkpoints, and spawners.
//!
//! The session mutates a [`Scene`] in place. The editor keeps a backup taken
//! before play and restores it on stop, so spawned entities do not persist.

use crate::scene::{MeshKind, Scene};
use cairn_components::comp_checkpoint::{CheckpointComponent, RespawnState, SpawnTransform};
use cairn_components::comp_health::DamageRequest;
use cairn_components::comp_spawner::{SpawnEntry, SpawnWave, SpawnerComponent};
use cairn_components::comp_trigger::TriggerCandidate;
use glam::{EulerRot, Quat, Vec3};

#[path = "walk_motion.rs"]
mod walk_motion;
use walk_motion::WalkMotion;

// Plain Rust fn pointer boundary: no renderer or engine-only data escapes.
// First value is next velocity, second is integrated horizontal displacement.
pub type WalkDriver = fn([f32; 2], [f32; 2], f32) -> ([f32; 2], [f32; 2]);

const EYE_HEIGHT: f32 = 1.7;
const WALK_SPEED: f32 = 5.0;
const GRAVITY: f32 = 20.0;
const JUMP_SPEED: f32 = 7.0;
const LOOK_SENSITIVITY: f32 = 0.003;
const PLAYER_HALF_W: f32 = 0.32;
const STEP_SNAP: f32 = 0.2;
const RESPAWN_INVULN: f32 = 0.75;

/// Keys and look deltas for one play-mode tick.
#[derive(Debug, Clone, Copy)]
pub struct PlayInput {
    pub forward: bool,
    pub backward: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub look_dx: f32,
    pub look_dy: f32,
    pub dt: f32,
}

impl Default for PlayInput {
    fn default() -> Self {
        Self {
            forward: false,
            backward: false,
            left: false,
            right: false,
            jump: false,
            look_dx: 0.0,
            look_dy: 0.0,
            dt: 0.0,
        }
    }
}

/// Notable transitions produced by [`PlaySession::step`].
#[derive(Debug, Clone, PartialEq)]
pub enum PlayEvent {
    Checkpoint { name: String },
    Respawned { hp: f32 },
    Spawned { count: u32 },
}

/// Runtime play state that is not stored on the scene itself.
#[derive(Debug, Clone)]
pub struct PlaySession {
    pub player_id: Option<u64>,
    entry_position: Vec3,
    entry_yaw: f32,
    entry_pitch: f32,
    yaw: f32,
    pitch: f32,
    velocity_y: f32,
    grounded: bool,
    smooth_walk: Option<WalkMotion>,
    runtime_timeline: Option<crate::timeline::Timeline>,
    pub(crate) runtime_actors:
        std::collections::BTreeMap<u64, crate::actor_animation::PlayingActor>,
    respawn: RespawnState,
}

impl PlaySession {
    /// Play clock for samplers bound to the scene's authored timeline.
    pub fn timeline_time(&self) -> Option<f32> {
        self.runtime_timeline.as_ref().map(|clip| clip.current_time)
    }

    /// Captures the main-camera entity as the player and records the entry spawn.
    pub fn begin(scene: &Scene) -> Self {
        let player = scene
            .entities
            .iter()
            .find(|e| e.camera_component.as_ref().is_some_and(|c| c.is_main));
        let (player_id, position, yaw, pitch) = if let Some(ent) = player {
            let (pos, rot) = world_pos_rot(scene, ent.id);
            let (yaw, pitch, _) = rot.to_euler(EulerRot::YXZ);
            (Some(ent.id), pos, yaw, pitch)
        } else {
            (None, Vec3::new(0.0, EYE_HEIGHT, 0.0), 0.0, 0.0)
        };

        let mut respawn = RespawnState::new(SpawnTransform::from_position(position));
        for ent in &scene.entities {
            if ent.checkpoint.is_some() {
                respawn.add_checkpoint(checkpoint_from_entity(scene, ent.id));
            }
        }

        Self {
            player_id,
            entry_position: position,
            entry_yaw: yaw,
            entry_pitch: pitch,
            yaw,
            pitch,
            velocity_y: 0.0,
            grounded: true,
            // Optional scene-authoring preset. Old cameras retain immediate
            // key-to-motion semantics, and no new serialized field is needed.
            smooth_walk: player
                .filter(|e| matches!(e.tag.as_str(), "CinematicWalk" | "SmoothWalk"))
                .map(|_| WalkMotion::default()),
            // On-disk scenes are validated on load. Programmatically constructed invalid
            // graphs have no effect on existing PlaySession callers or movement.
            runtime_actors: crate::actor_animation::bind(scene).unwrap_or_default(),
            runtime_timeline: scene
                .play_timeline
                .as_ref()
                .filter(|clip| clip.validate().is_ok())
                .cloned(),
            respawn,
        }
    }

    /// Optional leaf gameplay policy. Legacy callers keep the frozen default.
    /// The driver receives horizontal velocity, requested velocity and seconds;
    /// it returns next velocity and integrated displacement. Physics and
    /// scene writes remain in PlaySession. This only affects SmoothWalk cameras.
    pub fn begin_with_walk_driver(scene: &Scene, driver: WalkDriver) -> Self {
        let mut session = Self::begin(scene);
        if let Some(motion) = &mut session.smooth_walk {
            motion.set_driver(driver);
        }
        session
    }

    /// Reads the player health pool, if the player entity has one.
    pub fn player_hp(&self, scene: &Scene) -> Option<(f32, f32)> {
        let id = self.player_id?;
        let health = scene
            .entities
            .iter()
            .find(|e| e.id == id)?
            .health
            .as_ref()?;
        Some((health.hp, health.max_hp))
    }

    /// Advances movement, triggers, checkpoints, death, and spawners by `input.dt`.
    pub fn step(&mut self, scene: &mut Scene, input: PlayInput) -> Vec<PlayEvent> {
        let dt = if input.dt.is_finite() && input.dt > 0.0 {
            input.dt
        } else {
            0.0
        };
        // Evaluate before physics observes the animated node hierarchy; leave the saved clip untouched.
        if let Some(clip) = self.runtime_timeline.as_mut().filter(|clip| clip.playing) {
            clip.advance(dt);
            clip.apply_to_entities(&mut scene.entities);
        }
        if dt > 0. {
            for actor in self.runtime_actors.values_mut() {
                actor.tick(dt, &mut scene.entities);
            }
        }
        let mut events = Vec::new();

        if let Some(player_id) = self.player_id {
            self.sync_checkpoints(scene);
            self.move_player(scene, player_id, input, dt);
            let player_pos = scene.world_position(player_id);
            let before_cp = self.respawn.active_checkpoint_id;
            self.apply_triggers(scene, player_id, player_pos, dt);
            self.respawn.update(player_pos, None);
            if self.respawn.active_checkpoint_id != before_cp {
                let name = self
                    .respawn
                    .active_checkpoint()
                    .map(|c| {
                        if c.name.is_empty() {
                            format!("Checkpoint {}", c.order)
                        } else {
                            c.name.clone()
                        }
                    })
                    .unwrap_or_else(|| "Checkpoint".to_string());
                events.push(PlayEvent::Checkpoint { name });
            }
            if self.kill_and_respawn(scene, player_id) {
                let hp = self.player_hp(scene).map(|(hp, _)| hp).unwrap_or(0.0);
                events.push(PlayEvent::Respawned { hp });
            }
        }

        let spawned = tick_spawners(scene, dt);
        if spawned > 0 {
            events.push(PlayEvent::Spawned { count: spawned });
        }
        events
    }

    fn sync_checkpoints(&mut self, scene: &Scene) {
        for ent in &scene.entities {
            if ent.checkpoint.is_none() {
                continue;
            }
            let fresh = checkpoint_from_entity(scene, ent.id);
            let id = fresh.id;
            let spawn = fresh.spawn_transform;
            if self.respawn.get(id).is_some() {
                if let Some(slot) = self.respawn.get_mut(id) {
                    slot.order = fresh.order;
                    slot.activation_radius = fresh.activation_radius;
                    slot.enabled = fresh.enabled;
                    slot.one_shot = fresh.one_shot;
                    slot.requires_strict_order = fresh.requires_strict_order;
                    slot.trigger_position = fresh.trigger_position;
                    slot.spawn_transform = spawn;
                    slot.name = fresh.name.clone();
                }
                if self.respawn.active_checkpoint_id == Some(id) {
                    self.respawn.set_active_spawn_override(spawn);
                }
            } else {
                self.respawn.add_checkpoint(fresh);
            }
        }
    }

    fn move_player(&mut self, scene: &mut Scene, player_id: u64, input: PlayInput, dt: f32) {
        self.yaw += input.look_dx * LOOK_SENSITIVITY;
        self.pitch = (self.pitch - input.look_dy * LOOK_SENSITIVITY)
            .clamp(-89.0_f32.to_radians(), 89.0_f32.to_radians());

        let (sy, cy) = self.yaw.sin_cos();
        let forward = Vec3::new(cy, 0.0, sy);
        let right = Vec3::new(-sy, 0.0, cy);
        let mut wish = Vec3::ZERO;
        if input.forward {
            wish += forward;
        }
        if input.backward {
            wish -= forward;
        }
        if input.right {
            wish += right;
        }
        if input.left {
            wish -= right;
        }
        if wish.length_squared() > 1.0 {
            wish = wish.normalize();
        }

        let mut pos = scene.world_position(player_id);
        if let Some(motion) = &mut self.smooth_walk {
            // Match LocalPlay's bounded frame delta. The existing collision
            // solver is evaluated in small steps to avoid carrying momentum
            // through a thin wall after a long render frame.
            let dt_walk = dt.min(0.1);
            if dt_walk > 0.0 {
                if self.grounded && input.jump {
                    self.velocity_y = JUMP_SPEED;
                    self.grounded = false;
                }
                let steps = (dt_walk * 120.0).ceil().max(1.0) as u32;
                let sub_dt = dt_walk / steps as f32;
                let target = [wish.x * WALK_SPEED, wish.z * WALK_SPEED];
                for _ in 0..steps {
                    let prev_y = pos.y;
                    let old_vy = self.velocity_y;
                    self.velocity_y -= GRAVITY * sub_dt;
                    pos.y += (old_vy + self.velocity_y) * (0.5 * sub_dt);
                    let [dx, dz] = motion.advance(target, sub_dt);
                    pos.x += dx;
                    pos.z += dz;
                    let intended = pos;
                    pos = resolve_player_collision_excluding(
                        pos,
                        prev_y,
                        EYE_HEIGHT,
                        &mut self.velocity_y,
                        &mut self.grounded,
                        scene,
                        Some(player_id),
                    );
                    // Contact removes momentum into the wall, not along it.
                    // The push-out solver remains the only source of position.
                    motion.cancel_blocked_axes([pos.x - intended.x, pos.z - intended.z]);
                }
            }
        } else {
            // Deliberately retain exact legacy movement for untagged scenes.
            let prev_y = pos.y;
            if self.grounded && input.jump {
                self.velocity_y = JUMP_SPEED;
                self.grounded = false;
            }
            self.velocity_y -= GRAVITY * dt;
            pos.y += self.velocity_y * dt;
            pos += wish * WALK_SPEED * dt;
            pos = resolve_player_collision_excluding(
                pos,
                prev_y,
                EYE_HEIGHT,
                &mut self.velocity_y,
                &mut self.grounded,
                scene,
                Some(player_id),
            );
        }

        if let Some(ent) = scene.entities.iter_mut().find(|e| e.id == player_id) {
            ent.position = pos;
            ent.rotation_deg.y = self.yaw.to_degrees();
            ent.rotation_deg.x = self.pitch.to_degrees();
            if let Some(health) = ent.health.as_mut() {
                health.tick(dt);
            }
        }
    }

    fn apply_triggers(&mut self, scene: &mut Scene, player_id: u64, player_pos: Vec3, dt: f32) {
        let trigger_ids: Vec<u64> = scene
            .entities
            .iter()
            .filter(|e| e.trigger.is_some() && e.id != player_id)
            .map(|e| e.id)
            .collect();
        let candidate = TriggerCandidate::new(player_id, player_pos, 1);

        for id in trigger_ids {
            let (origin, rotation) = world_pos_rot(scene, id);
            let Some(trigger) = scene
                .entities
                .iter_mut()
                .find(|e| e.id == id)
                .and_then(|e| e.trigger.as_mut())
            else {
                continue;
            };
            let dps = trigger.damage_per_second.max(0.0);
            let diff = trigger.update(origin, rotation, &[candidate]);
            let overlapping = !diff.entered.is_empty() || !diff.stayed.is_empty();
            let entered = !diff.entered.is_empty();
            if entered {
                self.respawn.try_activate_by_id(id, None);
            }
            if overlapping
                && dps > 0.0
                && dt > 0.0
                && let Some(health) = scene
                    .entities
                    .iter_mut()
                    .find(|e| e.id == player_id)
                    .and_then(|e| e.health.as_mut())
            {
                health.apply_damage(DamageRequest::physical(dps * dt).with_source(id));
            }
        }
    }

    /// Returns true when the player died and was moved back to a spawn point.
    fn kill_and_respawn(&mut self, scene: &mut Scene, player_id: u64) -> bool {
        let dead = scene
            .entities
            .iter()
            .find(|e| e.id == player_id)
            .and_then(|e| e.health.as_ref())
            .is_some_and(|h| !h.alive || h.hp <= 0.0);
        if !dead {
            return false;
        }
        let spawn = if self.respawn.active_checkpoint_id.is_some() {
            self.respawn.respawn(None)
        } else {
            self.respawn.respawn_count = self.respawn.respawn_count.saturating_add(1);
            SpawnTransform::new(
                self.entry_position,
                Quat::from_euler(EulerRot::YXZ, self.entry_yaw, self.entry_pitch, 0.0),
            )
        };
        let (yaw, pitch, _) = spawn.rotation.to_euler(EulerRot::YXZ);
        self.yaw = yaw;
        self.pitch = pitch;
        self.velocity_y = 0.0;
        self.grounded = true;
        if let Some(motion) = &mut self.smooth_walk {
            motion.reset();
        }
        if let Some(ent) = scene.entities.iter_mut().find(|e| e.id == player_id) {
            ent.position = spawn.position;
            ent.rotation_deg.y = yaw.to_degrees();
            ent.rotation_deg.x = pitch.to_degrees();
            if let Some(health) = ent.health.as_mut() {
                let max_hp = health.max_hp.max(1.0);
                if !health.alive {
                    health.revive(max_hp);
                }
                health.hp = max_hp;
                health.alive = true;
                health.grant_invulnerability(RESPAWN_INVULN);
            }
        }
        true
    }
}

fn checkpoint_from_entity(scene: &Scene, id: u64) -> CheckpointComponent {
    let (pos, rot) = world_pos_rot(scene, id);
    let source = scene
        .entities
        .iter()
        .find(|e| e.id == id)
        .and_then(|e| e.checkpoint.as_ref());
    let mut cp = source
        .cloned()
        .unwrap_or_else(|| CheckpointComponent::new(id, 0, SpawnTransform::from_position(pos)));
    cp.id = id;
    if cp.name.is_empty()
        && let Some(ent) = scene.entities.iter().find(|e| e.id == id)
    {
        cp.name = ent.name.clone();
    }
    cp.trigger_position = pos;
    cp.spawn_transform = SpawnTransform::new(pos, rot);
    cp
}

fn world_pos_rot(scene: &Scene, id: u64) -> (Vec3, Quat) {
    let (_, rot, pos) = scene.world_matrix(id).to_scale_rotation_translation();
    (pos, rot)
}

fn tick_spawners(scene: &mut Scene, dt: f32) -> u32 {
    let ids: Vec<u64> = scene
        .entities
        .iter()
        .filter(|e| e.spawner.is_some())
        .map(|e| e.id)
        .collect();
    let mut spawned = 0u32;
    for id in ids {
        let origin = scene.world_position(id);
        let events = {
            let Some(spawner) = scene
                .entities
                .iter_mut()
                .find(|e| e.id == id)
                .and_then(|e| e.spawner.as_mut())
            else {
                continue;
            };
            spawner.origin = origin;
            spawner.tick(dt)
        };
        for event in events {
            instantiate_spawn(
                scene,
                id,
                &event.prefab_id,
                event.world_position,
                event.yaw_radians,
                event.spawn_sequence,
            );
            spawned = spawned.saturating_add(1);
        }
    }
    spawned
}

fn instantiate_spawn(
    scene: &mut Scene,
    spawner_id: u64,
    prefab_id: &str,
    position: Vec3,
    yaw_radians: f32,
    sequence: u64,
) {
    let template = scene
        .entities
        .iter()
        .find(|e| e.name == prefab_id && e.id != spawner_id)
        .cloned();
    let name = format!("{prefab_id} #{sequence}");
    let id = scene.add_cube(name, position);
    let Some(ent) = scene.entities.iter_mut().find(|e| e.id == id) else {
        return;
    };
    ent.rotation_deg.y = yaw_radians.to_degrees();
    if let Some(template) = template {
        ent.scale = template.scale;
        ent.color = template.color;
        ent.mesh = template.mesh;
        ent.mesh_path = template.mesh_path.clone();
        ent.roughness = template.roughness;
        ent.metallic = template.metallic;
        ent.ao = template.ao;
        ent.normal_map = template.normal_map;
        ent.opacity = template.opacity;
        ent.has_mesh_renderer = template.has_mesh_renderer;
        ent.rotation_deg.x = template.rotation_deg.x;
        ent.rotation_deg.z = template.rotation_deg.z;
        ent.rotation_deg.y += template.rotation_deg.y;
        ent.box_collider = template.box_collider.clone();
        ent.rigidbody = template.rigidbody.clone();
    } else {
        ent.color = [0.90, 0.42, 0.34];
        ent.mesh = MeshKind::Cube;
    }
}

/// Pushes an eye-height position out of solid cubes and box colliders.
pub fn resolve_player_collision(
    pos: Vec3,
    prev_y: f32,
    eye_height: f32,
    vel_y: &mut f32,
    grounded: &mut bool,
    scene: &Scene,
) -> Vec3 {
    resolve_player_collision_excluding(pos, prev_y, eye_height, vel_y, grounded, scene, None)
}

fn resolve_player_collision_excluding(
    mut pos: Vec3,
    prev_y: f32,
    eye_height: f32,
    vel_y: &mut f32,
    grounded: &mut bool,
    scene: &Scene,
    exclude: Option<u64>,
) -> Vec3 {
    let prev_feet = prev_y - eye_height;
    // The tree jitter grid is also a broad phase. Only the nine neighbouring
    // cells can touch the capsule, regardless of the total forest population.
    if let Some(f) = scene.forest.map(|f| f.bounded()) {
        let ix = (pos.x / 4.).floor() as i32;
        let iz = (pos.z / 4.).floor() as i32;
        for dx in -1..=1 {
            for dz in -1..=1 {
                if let Some([x, y, z, h]) = f.tree(ix.saturating_add(dx), iz.saturating_add(dz))
                    && pos.y > y
                    && pos.y - eye_height < y + h * 0.78
                {
                    let delta = Vec3::new(pos.x - x, 0., pos.z - z);
                    let radius = PLAYER_HALF_W + 0.014 * h;
                    if delta.length_squared() < radius * radius {
                        pos += delta.try_normalize().unwrap_or(Vec3::X) * radius - delta;
                    }
                }
            }
        }
    }
    let mut support_y = scene.forest.map_or(0.0, |f| f.ground(pos.x, pos.z));

    for ent in &scene.entities {
        if Some(ent.id) == exclude || !scene.is_effectively_visible(ent.id) {
            continue;
        }
        let (center, half) = if let Some(col) = &ent.box_collider {
            if col.is_trigger {
                continue;
            }
            let world = scene.world_position(ent.id);
            let half = (col.size * ent.scale).abs() * 0.5;
            (world + col.center * ent.scale, half)
        } else if ent.has_mesh_renderer && ent.mesh == MeshKind::Cube {
            let world = scene.world_position(ent.id);
            (world, ent.scale.abs() * 0.5)
        } else {
            continue;
        };
        if half.x <= 0.0 || half.y <= 0.0 || half.z <= 0.0 {
            continue;
        }
        let min_x = center.x - half.x;
        let max_x = center.x + half.x;
        let min_z = center.z - half.z;
        let max_z = center.z + half.z;
        let box_bot = center.y - half.y;
        let box_top = center.y + half.y;

        let overlap_x = (pos.x + PLAYER_HALF_W > min_x) && (pos.x - PLAYER_HALF_W < max_x);
        let overlap_z = (pos.z + PLAYER_HALF_W > min_z) && (pos.z - PLAYER_HALF_W < max_z);
        if !overlap_x || !overlap_z {
            continue;
        }
        if prev_feet >= box_top - STEP_SNAP && *vel_y <= 0.0 {
            support_y = support_y.max(box_top);
            continue;
        }
        let feet = pos.y - eye_height;
        let head = pos.y + 0.1;
        if head > box_bot && feet < box_top {
            let push_left = (pos.x + PLAYER_HALF_W) - min_x;
            let push_right = max_x - (pos.x - PLAYER_HALF_W);
            let push_back = (pos.z + PLAYER_HALF_W) - min_z;
            let push_front = max_z - (pos.z - PLAYER_HALF_W);
            let min_push = push_left.min(push_right).min(push_back).min(push_front);
            if (min_push - push_left).abs() < 1e-4 {
                pos.x -= push_left;
            } else if (min_push - push_right).abs() < 1e-4 {
                pos.x += push_right;
            } else if (min_push - push_back).abs() < 1e-4 {
                pos.z -= push_back;
            } else {
                pos.z += push_front;
            }
        }
    }

    if pos.y - eye_height <= support_y {
        pos.y = support_y + eye_height;
        *vel_y = 0.0;
        *grounded = true;
    } else {
        *grounded = false;
    }
    pos
}

/// Builds a spawner that emits `count` copies of `prefab_id` with no cooldown.
pub fn spawner_for_prefab(prefab_id: &str, count: u32, origin: Vec3) -> SpawnerComponent {
    let mut spawner = SpawnerComponent::default().with_origin(origin);
    spawner.cooldown_seconds = 0.0;
    spawner.max_active = count.max(1);
    spawner.add_wave(SpawnWave::new(
        "Wave",
        vec![SpawnEntry::new(prefab_id, count)],
    ));
    spawner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Scene;
    use cairn_components::comp_health::HealthComponent;
    use cairn_components::comp_trigger::{TriggerShape, TriggerVolumeComponent};

    fn bare_scene() -> Scene {
        let mut scene = Scene::default_demo();
        for id in [1u64, 2, 3, 4, 5, 7] {
            scene.delete_entity_recursive(id);
        }
        if let Some(cam) = scene.entities.iter_mut().find(|e| e.id == 6) {
            cam.position = Vec3::new(0.0, 1.7, 0.0);
            cam.rotation_deg = Vec3::ZERO;
            cam.health = Some(HealthComponent::new(100.0));
        }
        scene
    }

    fn player(scene: &Scene) -> &crate::scene::Entity {
        scene.entities.iter().find(|e| e.id == 6).unwrap()
    }

    #[test]
    fn damage_trigger_kills_and_respawns_at_entry() {
        let mut scene = bare_scene();
        let hurt = scene.add_cube("Hurt", Vec3::new(0.0, 1.0, 0.0));
        if let Some(ent) = scene.entities.iter_mut().find(|e| e.id == hurt) {
            let mut trigger = TriggerVolumeComponent::new(TriggerShape::Box {
                half_extents: Vec3::splat(3.0),
            });
            trigger.damage_per_second = 40.0;
            ent.trigger = Some(trigger);
        }
        let mut session = PlaySession::begin(&scene);
        session.step(
            &mut scene,
            PlayInput {
                dt: 1.0,
                ..PlayInput::default()
            },
        );
        assert!((player(&scene).health.as_ref().unwrap().hp - 60.0).abs() < 0.2);
        session.step(
            &mut scene,
            PlayInput {
                dt: 2.0,
                ..PlayInput::default()
            },
        );
        let hp = player(&scene).health.as_ref().unwrap().hp;
        assert!((hp - 100.0).abs() < 0.01, "hp after death was {hp}");
        assert!(player(&scene).position.distance(Vec3::new(0.0, 1.7, 0.0)) < 0.05);
    }

    #[test]
    fn checkpoint_becomes_respawn_after_player_reaches_it() {
        let mut scene = bare_scene();
        let cp = scene.add_empty("Camp", None);
        if let Some(ent) = scene.entities.iter_mut().find(|e| e.id == cp) {
            ent.position = Vec3::new(6.0, 1.7, 0.0);
            ent.checkpoint = Some(
                CheckpointComponent::new(cp, 1, SpawnTransform::from_position(ent.position))
                    .with_radius(2.0)
                    .with_name("Camp"),
            );
        }
        let hurt = scene.add_cube("Hurt Far", Vec3::new(12.0, 1.0, 0.0));
        if let Some(ent) = scene.entities.iter_mut().find(|e| e.id == hurt) {
            let mut trigger = TriggerVolumeComponent::new(TriggerShape::Box {
                half_extents: Vec3::splat(2.0),
            });
            trigger.damage_per_second = 500.0;
            ent.trigger = Some(trigger);
        }
        let mut session = PlaySession::begin(&scene);
        let walk = PlayInput {
            forward: true,
            dt: 1.0,
            ..PlayInput::default()
        };
        session.step(&mut scene, walk);
        session.step(&mut scene, walk);
        assert!(
            session.respawn.active_checkpoint_id == Some(cp),
            "expected camp checkpoint, got {:?}",
            session.respawn.active_checkpoint_id
        );
        session.step(&mut scene, walk);
        let hp = player(&scene).health.as_ref().unwrap().hp;
        assert!((hp - 100.0).abs() < 0.01);
        let pos = player(&scene).position;
        assert!(
            (pos.x - 6.0).abs() < 0.2 && (pos.z).abs() < 0.2,
            "respawn position was {pos:?}"
        );
    }

    #[test]
    fn spawner_clones_named_prefab() {
        let mut scene = bare_scene();
        let gem = scene.add_cube("Gem", Vec3::new(20.0, 1.0, 20.0));
        if let Some(ent) = scene.entities.iter_mut().find(|e| e.id == gem) {
            ent.color = [0.1, 0.9, 0.3];
            ent.scale = Vec3::splat(0.4);
        }
        let sid = scene.add_empty("Nest", None);
        if let Some(ent) = scene.entities.iter_mut().find(|e| e.id == sid) {
            ent.position = Vec3::new(2.0, 0.0, 0.0);
            ent.spawner = Some(spawner_for_prefab("Gem", 2, ent.position));
        }
        let mut session = PlaySession::begin(&scene);
        session.step(
            &mut scene,
            PlayInput {
                dt: 0.5,
                ..PlayInput::default()
            },
        );
        let clones: Vec<_> = scene
            .entities
            .iter()
            .filter(|e| e.name.starts_with("Gem #"))
            .collect();
        assert_eq!(clones.len(), 2);
        assert!(clones.iter().all(|e| (e.scale.x - 0.4).abs() < 1e-4));
        assert!(clones.iter().all(|e| e.color[1] > 0.8));
    }

    fn smooth_scene() -> Scene {
        let mut scene = bare_scene();
        scene.entities.iter_mut().find(|e| e.id == 6).unwrap().tag = "CinematicWalk".to_owned();
        scene
    }

    fn forward_input(dt: f32) -> PlayInput {
        PlayInput {
            forward: true,
            dt,
            ..PlayInput::default()
        }
    }

    #[test]
    fn untagged_camera_keeps_legacy_start_and_stop() {
        let mut scene = bare_scene();
        let mut session = PlaySession::begin(&scene);
        assert!(session.smooth_walk.is_none());
        session.step(&mut scene, forward_input(1.0 / 60.0));
        assert!((player(&scene).position.x - WALK_SPEED / 60.0).abs() < 1e-5);
        let before = player(&scene).position;
        session.step(
            &mut scene,
            PlayInput {
                dt: 1.0 / 60.0,
                ..Default::default()
            },
        );
        assert!(player(&scene).position.distance(before) < 1e-5);
    }

    #[test]
    fn smooth_walk_accelerates_and_stops_without_permanent_drift() {
        let mut scene = smooth_scene();
        let mut session = PlaySession::begin(&scene);
        assert!(session.smooth_walk.is_some());
        session.step(&mut scene, forward_input(1.0 / 60.0));
        let first = player(&scene).position.x;
        assert!(first > 0.0 && first < WALK_SPEED / 60.0 * 0.3);
        for _ in 0..30 {
            session.step(&mut scene, forward_input(1.0 / 60.0));
        }
        let before = player(&scene).position.x;
        session.step(&mut scene, forward_input(1.0 / 60.0));
        assert!((player(&scene).position.x - before - WALK_SPEED / 60.0).abs() < 1e-4);
        let before = player(&scene).position.x;
        for _ in 0..30 {
            session.step(
                &mut scene,
                PlayInput {
                    dt: 1.0 / 60.0,
                    ..Default::default()
                },
            );
        }
        let stop = player(&scene).position.x;
        assert!(stop > before && stop - before < 0.40);
        for _ in 0..30 {
            session.step(
                &mut scene,
                PlayInput {
                    dt: 1.0 / 60.0,
                    ..Default::default()
                },
            );
        }
        assert!((player(&scene).position.x - stop).abs() < 1e-4);
    }

    #[test]
    fn smooth_walk_open_ground_is_nearly_rate_independent() {
        fn travel(hz: usize) -> f32 {
            let mut scene = smooth_scene();
            let mut session = PlaySession::begin(&scene);
            let dt = 1.0 / hz as f32;
            for _ in 0..hz {
                session.step(&mut scene, forward_input(dt));
            }
            for _ in 0..hz {
                session.step(
                    &mut scene,
                    PlayInput {
                        dt,
                        ..Default::default()
                    },
                );
            }
            player(&scene).position.x
        }
        let slow = travel(30);
        assert!((slow - travel(60)).abs() < 0.003);
        assert!((slow - travel(144)).abs() < 0.003);
    }

    #[test]
    fn smooth_walk_wall_contact_and_jump_still_use_collision() {
        let mut scene = smooth_scene();
        let wall = scene.add_cube("Wall", Vec3::new(2.0, 1.5, 0.0));
        scene
            .entities
            .iter_mut()
            .find(|e| e.id == wall)
            .unwrap()
            .scale = Vec3::new(0.2, 3.0, 5.0);
        let mut session = PlaySession::begin(&scene);
        for _ in 0..30 {
            session.step(&mut scene, forward_input(0.1));
        }
        let at_wall = player(&scene).position.x;
        assert!(
            at_wall > 1.50 && at_wall <= 1.581,
            "wall position {at_wall}"
        );
        for _ in 0..20 {
            session.step(
                &mut scene,
                PlayInput {
                    dt: 0.05,
                    ..Default::default()
                },
            );
        }
        assert!((player(&scene).position.x - at_wall).abs() < 0.002);
        session.step(
            &mut scene,
            PlayInput {
                jump: true,
                dt: 1.0 / 60.0,
                ..Default::default()
            },
        );
        assert!(player(&scene).position.y > EYE_HEIGHT + 0.05);
        for _ in 0..60 {
            session.step(
                &mut scene,
                PlayInput {
                    dt: 1.0 / 60.0,
                    ..Default::default()
                },
            );
        }
        assert!((player(&scene).position.y - EYE_HEIGHT).abs() < 1e-4);
        assert!(session.grounded);
    }

    #[test]
    fn smooth_walk_respawn_clears_previous_momentum() {
        let mut scene = smooth_scene();
        let mut session = PlaySession::begin(&scene);
        for _ in 0..30 {
            session.step(&mut scene, forward_input(1.0 / 60.0));
        }
        let health = scene
            .entities
            .iter_mut()
            .find(|e| e.id == 6)
            .unwrap()
            .health
            .as_mut()
            .unwrap();
        health.hp = 0.0;
        session.step(
            &mut scene,
            PlayInput {
                dt: 1.0 / 60.0,
                ..Default::default()
            },
        );
        let after = player(&scene).position;
        session.step(
            &mut scene,
            PlayInput {
                dt: 1.0 / 60.0,
                ..Default::default()
            },
        );
        assert!(player(&scene).position.distance(after) < 1e-4);
    }

    #[test]
    fn forest_collision_follows_the_bed_and_pushes_out_of_trunks() {
        let mut scene = Scene::default_demo();
        scene.entities.clear();
        let f = crate::ForestSettings::default();
        scene.forest = Some(f);
        let settle = |x: f32, z: f32| {
            let y = f.ground(x, z) + 1.05;
            let mut grounded = false;
            let mut velocity = -2.;
            let p = resolve_player_collision(
                Vec3::new(x, y, z),
                y + 0.1,
                1.7,
                &mut velocity,
                &mut grounded,
                &scene,
            );
            assert!(grounded && velocity == 0.);
            assert!((p.y - f.ground(p.x, p.z) - 1.7).abs() < 1e-4);
            p
        };
        assert!(settle(55., 0.).y < crate::forest::RIVER_LEVEL + 1.7);
        let [x, _, z, _] = (5..40).find_map(|i| f.tree(i, 2)).unwrap();
        let p = settle(x, z);
        assert!((p.x - x).hypot(p.z - z) > PLAYER_HALF_W);
    }

    #[test]
    fn player_collision_pushes_out_of_demo_cairn() {
        let scene = Scene::default_demo();
        let mut vel_y = 0.0;
        let mut grounded = false;
        let pushed = resolve_player_collision(
            Vec3::new(1.25, 1.7, 0.0),
            1.7,
            1.7,
            &mut vel_y,
            &mut grounded,
            &scene,
        );
        assert!(pushed.x >= 1.1 + 0.31);
        assert!(grounded);
    }
}
