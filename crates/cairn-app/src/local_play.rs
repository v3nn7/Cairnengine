//! Shared local Player lifecycle, used unchanged by windowed and headless simulation.
use super::{managed_play::ManagedPlay, sim_articulation::SimArticulation};
use anyhow::Result;
use cairn_dynamics::PhysicsWorld;
use cairn_scene::{FlyCamera, PlayEvent, PlayInput, PlaySession, Scene};
use cairn_tools::project_settings::ProjectSettings;
use glam::Vec3;
use std::path::Path;

pub(super) struct LocalPlay {
    session: PlaySession,
    physics: PhysicsWorld,
    remainder: f64,
    articulated_remainder: f64,
    articulation: Option<SimArticulation>,
    managed: Option<ManagedPlay>,
    elapsed: f32,
    checkpoint_active: bool,
    settings: ProjectSettings,
}
impl LocalPlay {
    pub(super) fn begin(
        scene: &Scene,
        root: &Path,
        settings: &ProjectSettings,
        trust: bool,
    ) -> Result<Self> {
        let mut physics = PhysicsWorld::new();
        physics.gravity = settings.physics.gravity.into();
        let articulation = SimArticulation::load(scene, root)?;
        let managed = ManagedPlay::begin(scene, root, trust)?;
        Ok(Self {
            session: PlaySession::begin(scene),
            physics,
            remainder: 0.,
            articulated_remainder: 0.,
            articulation,
            managed,
            elapsed: 0.,
            checkpoint_active: false,
            settings: settings.clone(),
        })
    }
    pub(super) fn step(
        &mut self,
        scene: &mut Scene,
        mut input: PlayInput,
    ) -> Result<Vec<PlayEvent>> {
        input.dt = if input.dt.is_finite() {
            input.dt.clamp(0., 0.1)
        } else {
            0.
        };
        self.elapsed += input.dt;
        // Match editor: scripts update first, before timelines, movement and simulation.
        if let Some(scripts) = &mut self.managed {
            scripts.tick(scene, input, self.elapsed)?;
        }
        let events = self.session.step(scene, input);
        self.checkpoint_active |= events
            .iter()
            .any(|e| matches!(e, PlayEvent::Checkpoint { .. }));
        // The player controller owns its vertical motion and collision. The prop
        // solver sees it as kinematic for the duration of this step, not permanently.
        let controlled = self.session.player_id.and_then(|id| {
            scene
                .entities
                .iter()
                .position(|e| e.id == id && e.rigidbody.as_ref().is_some_and(|r| !r.is_kinematic))
        });
        if let Some(i) = controlled {
            scene.entities[i].rigidbody.as_mut().unwrap().is_kinematic = true;
        }
        if let Some(rig) = &mut self.articulation {
            // Its PhysicsRuntime is authored at 60 Hz. Do not accelerate it
            // when the game renders above 60 FPS or change its established dt.
            let phase = self.articulated_remainder + f64::from(input.dt) * 60.;
            let steps = phase.floor().min(8.) as u8;
            self.articulated_remainder = phase.fract();
            for _ in 0..steps {
                rig.step(scene)?;
            }
            rig.guard(scene, true);
        }
        for _ in 0..self.settings.physics.steps(&mut self.remainder, input.dt) {
            self.physics.step(scene, self.settings.physics.dt());
        }
        if let Some(rig) = &self.articulation {
            rig.guard(scene, false);
        }
        if let Some(i) = controlled {
            scene.entities[i].rigidbody.as_mut().unwrap().is_kinematic = false;
        }
        Ok(events)
    }
    pub(super) fn sync_camera(&self, scene: &Scene, camera: &mut FlyCamera) -> bool {
        let Some(id) = self.session.player_id else {
            return false;
        };
        let Some(e) = scene.entities.iter().find(|e| e.id == id) else {
            return false;
        };
        let Some(c) = &e.camera_component else {
            return false;
        };
        camera.position = scene.world_position(id);
        // Keep the existing PlaySession/FlyCamera yaw convention as in editor Play.
        camera.yaw = e.rotation_deg.y.to_radians();
        camera.pitch = e.rotation_deg.x.to_radians();
        camera.fov_y_radians = c.fov_deg.clamp(15., 120.).to_radians();
        camera.near = c.near.max(0.01);
        camera.far = c.far.max(camera.near + 0.01);
        camera.is_2d = false;
        true
    }
    pub(super) fn player_id(&self) -> Option<u64> {
        self.session.player_id
    }
    pub(super) fn player_hp(&self, scene: &Scene) -> Option<(f32, f32)> {
        self.session.player_hp(scene)
    }
    pub(super) fn checkpoint_active(&self) -> bool {
        self.checkpoint_active
    }
    pub(super) fn velocity(&self, id: u64) -> Vec3 {
        self.articulation
            .as_ref()
            .and_then(|r| r.velocity(id))
            .unwrap_or_else(|| self.physics.velocity(id))
    }
    pub(super) fn articulation_report(&self, scene: &Scene) -> Option<serde_json::Value> {
        self.articulation.as_ref().map(|r| r.report(scene))
    }
    pub(super) fn managed_report(&self, scene: &Scene) -> Option<serde_json::Value> {
        self.managed.as_ref().map(|m| m.report(scene))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use cairn_scene::scene::{BoxColliderComponent, CameraComponent, MeshKind, RigidbodyComponent};
    #[test]
    fn actual_player_moves_camera_and_props_without_gpu() -> Result<()> {
        let mut scene = Scene::default_demo();
        scene.entities.retain(|e| e.id == 1);
        let id = scene.add_empty("Player", None);
        {
            let e = scene.entities.iter_mut().find(|e| e.id == id).unwrap();
            e.position = Vec3::new(0., 1.7, 0.);
            e.camera_component = Some(CameraComponent {
                fov_deg: 75.,
                near: 0.2,
                far: 300.,
                is_main: true,
            });
        }
        let prop =
            scene.add_entity_with_mesh("Falling prop", Vec3::new(4., 4., 0.), MeshKind::Cube, None);
        {
            let e = scene.entities.iter_mut().find(|e| e.id == prop).unwrap();
            e.box_collider = Some(BoxColliderComponent::default());
            e.rigidbody = Some(RigidbodyComponent::default());
        }
        let mut runtime =
            LocalPlay::begin(&scene, Path::new("."), &ProjectSettings::default(), false)?;
        let mut cam = FlyCamera::default();
        for _ in 0..30 {
            runtime.step(
                &mut scene,
                PlayInput {
                    forward: true,
                    dt: 1. / 60.,
                    ..PlayInput::default()
                },
            )?;
            assert!(runtime.sync_camera(&scene, &mut cam));
        }
        assert_eq!(cam.position, scene.world_position(id));
        assert!(cam.position.x > 2., "{:?}", cam.position);
        assert!(scene.world_position(prop).y < 3.6);
        assert!((cam.fov_y_radians - 75_f32.to_radians()).abs() < 1e-5);
        assert!((cam.near - 0.2).abs() < 1e-5);
        Ok(())
    }
    #[test]
    fn no_authored_camera_keeps_flycam_but_runs_simulation() -> Result<()> {
        let mut scene = Scene::default_demo();
        scene
            .entities
            .iter_mut()
            .for_each(|e| e.camera_component = None);
        let mut runtime = LocalPlay::begin(&scene, Path::new("."), &Default::default(), false)?;
        runtime.step(
            &mut scene,
            PlayInput {
                dt: 1. / 60.,
                ..Default::default()
            },
        )?;
        let mut cam = FlyCamera::default();
        assert!(!runtime.sync_camera(&scene, &mut cam));
        Ok(())
    }
}
