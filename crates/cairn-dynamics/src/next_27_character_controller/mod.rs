//! Scene adapter and jump integration for [crate::character_controller].
//! See INTEGRATION.md for the PlaySession hook and coordinate conventions.

mod geometry;
mod scene_world;

use crate::character_controller::{
    CharacterController, CharacterControllerConfig, GroundState, MoveReport, horizontalize,
};
use cairn_scene::scene::Scene;
use glam::{Mat4, Vec3};
pub use scene_world::SceneCollisionWorld;
use scene_world::WalkingWorld;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CharacterSettings {
    pub capsule: CharacterControllerConfig,
    /// Entity origin above the capsule's feet. Use zero for a foot pivot.
    pub eye_height: f32,
    /// Acceleration magnitude along -up, in world units per second squared.
    pub gravity: f32,
    pub jump_speed: f32,
    /// World Y of the optional Play-mode floor. Use None for open pits.
    pub ground_y: Option<f32>,
}

impl Default for CharacterSettings {
    fn default() -> Self {
        Self {
            capsule: CharacterControllerConfig {
                radius: 0.32,
                half_height: 0.58,
                snap_distance: 0.2,
                skin_width: 0.005,
                ..Default::default()
            },
            eye_height: 1.7,
            gravity: 20.0,
            jump_speed: 7.0,
            ground_y: Some(0.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharacterError {
    InvalidSettings,
    InvalidInput,
    MissingEntity,
    InvalidTransform,
}

impl std::fmt::Display for CharacterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidSettings => "invalid character settings",
            Self::InvalidInput => "expected finite velocity and positive finite dt",
            Self::MissingEntity => "character entity is missing",
            Self::InvalidTransform => "invalid character or parent transform",
        })
    }
}

impl std::error::Error for CharacterError {}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CharacterFrame {
    /// Capsule coordinates in world space, including all substeps.
    pub movement: MoveReport,
    pub vertical_speed: f32,
    pub jumped: bool,
    pub landed: bool,
}

/// Keep one instance per controlled entity across ticks. Only the entity's
/// local position is written. Look, health and triggers remain in PlaySession.
#[derive(Debug, Clone)]
pub struct SceneCharacter {
    settings: CharacterSettings,
    world: SceneCollisionWorld,
    controller: CharacterController,
    entity: Option<u64>,
    parent_id: Option<u64>,
    last_local: Vec3,
    vertical_speed: f32,
    jump_down: bool,
}

impl Default for SceneCharacter {
    fn default() -> Self {
        Self::new(CharacterSettings::default()).expect("valid default character settings")
    }
}

impl SceneCharacter {
    pub fn new(settings: CharacterSettings) -> Result<Self, CharacterError> {
        if !settings.capsule.is_valid()
            || !settings.capsule.total_height().is_finite()
            || !settings.capsule.up.length_squared().is_finite()
            || !settings.eye_height.is_finite()
            || !settings.gravity.is_finite()
            || settings.gravity < 0.0
            || !settings.jump_speed.is_finite()
            || settings.jump_speed < 0.0
            || settings.ground_y.is_some_and(|y| !y.is_finite())
        {
            return Err(CharacterError::InvalidSettings);
        }
        Ok(Self {
            settings,
            world: SceneCollisionWorld::new(settings.ground_y),
            controller: CharacterController::new(settings.capsule, Vec3::ZERO),
            entity: None,
            parent_id: None,
            last_local: Vec3::ZERO,
            vertical_speed: 0.0,
            jump_down: false,
        })
    }

    /// Forget previous momentum and button state on respawn or session reset.
    pub fn reset(&mut self) {
        self.entity = None;
        self.vertical_speed = 0.0;
        self.jump_down = false;
    }

    /// Advance one Play frame. Pass world-space desired velocity in units
    /// per second and the held jump button. Vertical input is discarded.
    pub fn step(
        &mut self,
        scene: &mut Scene,
        entity: u64,
        velocity: Vec3,
        jump_down: bool,
        dt: f32,
    ) -> Result<CharacterFrame, CharacterError> {
        if !dt.is_finite()
            || dt <= 0.0
            || !velocity.is_finite()
            || !velocity.length_squared().is_finite()
        {
            return Err(CharacterError::InvalidInput);
        }
        let i = scene
            .entities
            .iter()
            .position(|e| e.id == entity)
            .ok_or(CharacterError::MissingEntity)?;
        let e = &scene.entities[i];
        let parent = match e.parent_id {
            None => Mat4::IDENTITY,
            Some(id)
                if scene.is_descendant(id, entity)
                    || !scene.entities.iter().any(|p| p.id == id) =>
            {
                return Err(CharacterError::InvalidTransform);
            }
            Some(id) => scene.world_matrix(id),
        };
        if !parent.is_finite() || parent.determinant().abs() < 1e-12 {
            return Err(CharacterError::InvalidTransform);
        }
        let inverse = parent.inverse();
        let origin = parent.transform_point3(e.position);
        if !origin.is_finite() || !inverse.is_finite() {
            return Err(CharacterError::InvalidTransform);
        }

        let cfg = self.settings.capsule;
        let up = cfg.normalized_up();
        let feet = origin - up * self.settings.eye_height;
        // Direct local edits and reparenting teleport the player. A moving
        // ancestor changes the world pose while preserving jump momentum.
        let parent_id = e.parent_id;
        let fresh = self.entity != Some(entity)
            || self.parent_id != parent_id
            || !e.position.abs_diff_eq(self.last_local, 1e-4);
        let mut body = if fresh {
            CharacterController::from_feet_position(cfg, feet)
        } else {
            let mut body = self.controller.clone();
            if !feet.abs_diff_eq(body.feet_position(), 1e-4) {
                body.set_feet_position(feet);
            }
            body
        };
        let mut speed = if fresh { 0.0 } else { self.vertical_speed };
        let start = body.position;
        let was_grounded = body.is_grounded();
        self.world.refresh(scene, Some(entity));
        let mut report = MoveReport::default();

        // Probe even before the first jump. Recheck resting support after a
        // platform was moved or removed, but never snap a rising character.
        if fresh || was_grounded {
            let probe = if fresh {
                body.move_and_slide(&self.world, Vec3::ZERO)
            } else {
                self.walk(&mut body, Vec3::ZERO)
            };
            merge(&mut report, probe);
        }
        let jumped = jump_down
            && (!self.jump_down || self.entity != Some(entity))
            && body.is_grounded()
            && self.settings.jump_speed > 0.0;
        if jumped {
            speed = self.settings.jump_speed;
            body.ground_state = GroundState::Airborne;
            body.ground_normal = None;
        }

        // Preserve elapsed time for low-rate Play and replay ticks. Cap the
        // work after a long pause, retaining continuous collision queries.
        let count = (dt * 60.0).ceil().clamp(1.0, 120.0) as u32;
        let h = dt / count as f32;
        let horizontal = horizontalize(velocity, up) * h;
        if !horizontal.length_squared().is_finite() {
            return Err(CharacterError::InvalidInput);
        }
        let mut landed = false;
        for _ in 0..count {
            if body.is_grounded() {
                speed = 0.0;
                let walk = self.walk(&mut body, horizontal);
                merge(&mut report, walk);
            } else {
                // Resolve air steering separately so an inward horizontal
                // velocity cannot project gravity up an unwalkable ramp.
                if horizontal.length_squared() > 0.0 {
                    let steer = body.move_and_slide(&self.world, horizontal);
                    merge(&mut report, steer);
                }
                speed -= self.settings.gravity * h;
                let fall = body.move_and_slide(&self.world, up * (speed * h));
                if (fall.hit_ceiling && speed > 0.0) || body.is_grounded() {
                    speed = 0.0;
                }
                landed |= body.is_grounded();
                merge(&mut report, fall);
            }
        }
        let local = inverse.transform_point3(body.feet_position() + up * self.settings.eye_height);
        if !local.is_finite() || !speed.is_finite() {
            return Err(CharacterError::InvalidTransform);
        }
        scene.entities[i].position = local;
        self.entity = Some(entity);
        self.parent_id = parent_id;
        self.last_local = local;
        self.controller = body;
        self.vertical_speed = speed;
        self.jump_down = jump_down;
        report.applied_motion = report.position - start;
        Ok(CharacterFrame {
            movement: report,
            vertical_speed: speed,
            jumped,
            landed,
        })
    }

    fn walk(&self, body: &mut CharacterController, motion: Vec3) -> MoveReport {
        let cfg = body.config;
        let world = WalkingWorld {
            world: &self.world,
            start: body.capsule(),
            step_height: cfg.step_height,
            skin: cfg.skin_width,
        };
        body.move_and_slide(&world, motion)
    }
}

fn merge(total: &mut MoveReport, mut next: MoveReport) {
    // Keep final contacts, but retain transient impacts from earlier sweeps.
    next.hit_wall |= total.hit_wall;
    next.hit_ceiling |= total.hit_ceiling;
    next.snapped_to_ground |= total.snapped_to_ground;
    next.stepped_up = total.stepped_up || (next.stepped_up && next.step_up_amount > geometry::EPS);
    next.step_up_amount += total.step_up_amount;
    next.slide_iterations += total.slide_iterations;
    *total = next;
}

#[cfg(test)]
mod tests;
