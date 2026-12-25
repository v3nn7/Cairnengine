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
    cosmetic_walk: WalkView,
    view_decor: Vec<ViewDecor>,
}

/// Optional cinematic lens movement, derived solely from actual horizontal travel.
/// Never affects the simulated entity, controls, or collision.
#[derive(Default)]
struct WalkView {
    phase: f32,
    amount: f32,
    active: bool,
}
impl WalkView {
    fn tick(&mut self, distance: f32, dt: f32, enabled: bool) {
        self.active = enabled;
        if !enabled {
            self.phase = 0.;
            self.amount = 0.;
            return;
        }
        let dt = dt.clamp(0., 0.1);
        if dt <= 0. { return; }
        let moved = if distance.is_finite() && distance <= 0.8 { distance.max(0.) } else { 0. };
        self.phase = (self.phase + moved * 4.8).rem_euclid(std::f32::consts::TAU);
        let target = (moved / dt / 4.5).clamp(0., 1.);
        self.amount += (target - self.amount) * (1. - (-dt * 8.).exp());
    }
    fn angles(&self) -> (f32, f32) {
        if !self.active { return (0., 0.); }
        (self.phase.sin() * self.amount * 0.0045,
         (self.phase * 2.).cos() * self.amount * 0.006)
    }
}
/// A static, scenery-only decoration authored in camera coordinates. The
/// renderer receives ordinary scene meshes. Nothing here changes controls,
/// player physics, input, interactions, or world collision. Roots and all
/// descendants must be purely visual and dynamic (not baked scenery).
struct ViewDecor {
    id: u64,
    local_position: Vec3,
    local_rotation: glam::Quat,
}
fn inert_decor(e: &cairn_scene::scene::Entity) -> bool {
    !e.is_static
        && e.rigidbody.is_none()
        && e.box_collider.is_none()
        && e.light.is_none()
        && e.camera_component.is_none()
        && e.script.is_none()
        && e.audio_source.is_none()
        && e.health.is_none()
        && e.trigger.is_none()
        && e.checkpoint.is_none()
        && e.spawner.is_none()
        && e.post_process_volume.is_none()
        && e.extra_components.is_empty()
        && e.position.is_finite()
        && e.rotation_deg.is_finite()
        && e.scale.is_finite()
}
impl ViewDecor {
    fn collect(scene: &Scene) -> Vec<Self> {
        scene.entities.iter().filter_map(|root| {
            if root.tag != "ViewDecor" || root.parent_id.is_some() || !inert_decor(root) {
                return None;
            }
            // Validate every member of the hierarchy so even an accidental
            // collider or script under a decorative root forbids attachment.
            let mut ids = std::collections::BTreeSet::from([root.id]);
            let mut stack = vec![root.id];
            while let Some(parent) = stack.pop() {
                for child in scene.entities.iter().filter(|e| e.parent_id == Some(parent)) {
                    if !inert_decor(child) || !ids.insert(child.id) { return None; }
                    stack.push(child.id);
                }
            }
            // All authored camera-space units are ordinary scene units.
            // A root must be in front of the camera (camera-space -Z).
            if root.position.z >= 0. || root.position.length_squared() > 25. {
                return None;
            }
            Some(Self {
                id: root.id,
                local_position: root.position,
                local_rotation: glam::Quat::from_euler(
                    glam::EulerRot::YXZ,
                    root.rotation_deg.y.to_radians(),
                    root.rotation_deg.x.to_radians(),
                    root.rotation_deg.z.to_radians(),
                ),
            })
        }).collect()
    }
    fn place(&self, scene: &mut Scene, camera: &FlyCamera) {
        // Use the actual FlyCamera basis; the authored camera entity uses a
        // different yaw convention. This also follows optional view sway.
        let basis = glam::Quat::from_mat3(&glam::Mat3::from_cols(
            camera.right(), camera.up(), -camera.forward(),
        ));
        let position = camera.position + basis * self.local_position;
        let orientation = basis * self.local_rotation;
        let (y, x, z) = orientation.to_euler(glam::EulerRot::YXZ);
        if let Some(e) = scene.entities.iter_mut().find(|e| e.id == self.id && inert_decor(e)) {
            e.position = position;
            e.rotation_deg = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
        }
    }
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
            session: PlaySession::begin_with_walk_driver(scene, cairn_gameplay::walk_policy::step),
            physics,
            remainder: 0.,
            articulated_remainder: 0.,
            articulation,
            managed,
            elapsed: 0.,
            checkpoint_active: false,
            settings: settings.clone(),
            cosmetic_walk: WalkView::default(),
            view_decor: ViewDecor::collect(scene),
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
        let before = self.session.player_id.map(|id| scene.world_position(id));
        let events = self.session.step(scene, input);
        if let (Some(id), Some(before)) = (self.session.player_id, before) {
            let after = scene.world_position(id);
            let delta = after - before;
            let enabled = scene.entities.iter().any(|e| e.id == id && e.tag == "CinematicWalk");
            self.cosmetic_walk.tick(glam::Vec2::new(delta.x, delta.z).length(), input.dt, enabled);
        }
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
        if !self.view_decor.is_empty() {
            let mut view = FlyCamera::default();
            if self.sync_camera(scene, &mut view) {
                for prop in &self.view_decor {
                    prop.place(scene, &view);
                }
            }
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
        if self.cosmetic_walk.active {
            let (yaw_offset, pitch_offset) = self.cosmetic_walk.angles();
            camera.yaw += yaw_offset;
            camera.pitch = (camera.pitch + pitch_offset).clamp(-89_f32.to_radians(), 89_f32.to_radians());
        }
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
    fn cosmetic_walk_is_bounded_and_opt_in() {
        let mut view = WalkView::default();
        for _ in 0..120 { view.tick(0.08, 1./60., true); }
        let (yaw, pitch) = view.angles();
        assert!(yaw.abs() <= 0.0045 && pitch.abs() <= 0.006);
        assert!(yaw.abs() + pitch.abs() > 0.0001);
        for _ in 0..120 { view.tick(0., 1./60., true); }
        assert!(view.angles().0.abs() + view.angles().1.abs() < 0.00001);
        view.tick(1.0, 1./60., false);
        assert_eq!(view.angles(), (0., 0.));
    }
    #[test]
    fn static_decoration_tracks_view_basis_without_moving_camera() -> Result<()> {
        let mut scene = Scene::default_demo();
        scene.entities.clear();
        let player = scene.add_empty("Camera", None);
        let decor = scene.add_entity_with_mesh(
            "Neutral notebook",
            Vec3::new(0.26, -0.22, -0.65),
            MeshKind::Cube,
            None,
        );
        let offset = Vec3::new(0.26, -0.22, -0.65);
        {
            let p = scene.entities.iter_mut().find(|e| e.id == player).unwrap();
            p.position = Vec3::new(0., 1.7, 0.);
            p.camera_component = Some(CameraComponent::default());
            let e = scene.entities.iter_mut().find(|e| e.id == decor).unwrap();
            e.tag = "ViewDecor".to_string();
        }
        let mut runtime = LocalPlay::begin(&scene, Path::new("."), &Default::default(), false)?;
        assert_eq!(runtime.view_decor.len(), 1);
        for turns in [0., 110., -400., 800.] {
            runtime.step(&mut scene, PlayInput {
                forward: true, dt: 1./60., look_dx: turns, look_dy: 6.,
                ..Default::default()
            })?;
            let mut cam = FlyCamera::default();
            assert!(runtime.sync_camera(&scene, &mut cam));
            let local = scene.world_position(decor) - cam.position;
            assert!((local.dot(cam.right()) - offset.x).abs() < 1e-4);
            assert!((local.dot(cam.up()) - offset.y).abs() < 1e-4);
            assert!((local.dot(-cam.forward()) - offset.z).abs() < 1e-4);
            assert_eq!(cam.position, scene.world_position(player));
        }
        Ok(())
    }
    #[test]
    fn decoration_rejects_nonvisual_descendant() {
        let mut scene = Scene::default_demo();
        scene.entities.clear();
        let root = scene.add_empty("Neutral prop", None);
        let child = scene.add_entity_with_mesh("Solid child", Vec3::ZERO, MeshKind::Cube, Some(root));
        let e = scene.entities.iter_mut().find(|e| e.id == root).unwrap();
        e.position = Vec3::new(0., -0.2, -0.6);
        e.tag = "ViewDecor".to_string();
        let e = scene.entities.iter_mut().find(|e| e.id == child).unwrap();
        e.box_collider = Some(BoxColliderComponent::default());
        assert!(ViewDecor::collect(&scene).is_empty());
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
